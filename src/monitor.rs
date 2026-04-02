use crate::alert::{self, Alert, AlertThrottle, AlertType};
use crate::config::AppConfig;
use crate::health;
use crate::platform;
use anyhow::Result;
use std::collections::HashMap;

/// State for the monitor daemon
struct MonitorState {
    /// Consecutive failure count per agent
    fail_count: HashMap<String, u32>,
    /// Alert throttle
    throttle: AlertThrottle,
    /// Whether an agent was previously down (for recovery detection)
    was_down: HashMap<String, bool>,
}

impl MonitorState {
    fn new() -> Self {
        Self {
            fail_count: HashMap::new(),
            throttle: AlertThrottle::new(300), // 5 minute suppress
            was_down: HashMap::new(),
        }
    }
}

/// Run a single health check pass across all agents
pub async fn check_once(config: &AppConfig, verbose: bool) -> Result<()> {
    let mut state = MonitorState::new();
    run_check_pass(config, &mut state, verbose).await
}

/// Run continuous monitoring daemon
pub async fn run_daemon(config: &AppConfig, verbose: bool) -> Result<()> {
    let interval = config.monitor.interval;
    let mut state = MonitorState::new();

    println!(
        "Starting monitor daemon (interval: {}s, auto_restart: {})",
        interval, config.monitor.auto_restart
    );

    loop {
        if let Err(e) = run_check_pass(config, &mut state, verbose).await {
            eprintln!("Monitor check error: {}", e);
        }

        tokio::time::sleep(tokio::time::Duration::from_secs(interval)).await;
    }
}

/// Execute one pass of health checks for all agents
async fn run_check_pass(
    config: &AppConfig,
    state: &mut MonitorState,
    verbose: bool,
) -> Result<()> {
    for agent in &config.agents {
        let result = health::check_health(agent).await;

        let is_healthy = result.process_alive
            && result.endpoint_ok.unwrap_or(true); // No endpoint = assume healthy

        if is_healthy {
            // Check for recovery
            let was_down = state.was_down.get(&agent.name).copied().unwrap_or(false);
            if was_down {
                let consecutive_ok = state.fail_count.get(&agent.name).copied().unwrap_or(0);
                // Require 2 consecutive healthy checks for recovery notification
                if consecutive_ok == 0 {
                    // First healthy check after failure — wait for second
                    state.fail_count.insert(agent.name.clone(), 0);
                }

                let recovery_alert = Alert {
                    agent_name: agent.name.clone(),
                    alert_type: AlertType::Recovered,
                    message: format!("{} recovered", agent.name),
                };
                if state.throttle.should_send(&recovery_alert) {
                    alert::send_alert(&recovery_alert, &config.monitor.alerts).await?;
                }
                state.was_down.insert(agent.name.clone(), false);
                state.throttle.clear(&agent.name);
            }

            state.fail_count.insert(agent.name.clone(), 0);

            // Always show status (verbose adds PID)
            if verbose {
                println!("✅ {} healthy (PID: {:?})", agent.name, result.pid);
            } else {
                println!("✅ {} healthy", agent.name);
            }
        } else {
            let count = state.fail_count.entry(agent.name.clone()).or_insert(0);
            *count += 1;
            state.was_down.insert(agent.name.clone(), true);

            // Always show unhealthy status
            if verbose {
                println!(
                    "❌ {} unhealthy (alive: {}, endpoint: {:?}, failures: {})",
                    agent.name, result.process_alive, result.endpoint_ok, count
                );
            } else {
                println!("❌ {} unhealthy", agent.name);
            }

            // Attempt auto-restart if configured
            if config.monitor.auto_restart && !result.process_alive {
                match attempt_restart(agent, config) {
                    Ok(()) => {
                        let restart_alert = Alert {
                            agent_name: agent.name.clone(),
                            alert_type: AlertType::AutoRestarted,
                            message: format!("{} auto-restarted", agent.name),
                        };
                        if state.throttle.should_send(&restart_alert) {
                            alert::send_alert(&restart_alert, &config.monitor.alerts).await?;
                        }
                        continue; // Skip the down alert — we restarted it
                    }
                    Err(e) => {
                        if verbose {
                            eprintln!("Auto-restart failed for {}: {}", agent.name, e);
                        }
                    }
                }
            }

            // Send alert based on failure type
            let alert = if !result.process_alive {
                Alert {
                    agent_name: agent.name.clone(),
                    alert_type: AlertType::AgentDown,
                    message: format!(
                        "{} is down (auto-restart {})",
                        agent.name,
                        if config.monitor.auto_restart {
                            "failed"
                        } else {
                            "disabled"
                        }
                    ),
                }
            } else {
                Alert {
                    agent_name: agent.name.clone(),
                    alert_type: AlertType::HealthCheckFailed,
                    message: format!(
                        "{} health check failed (endpoint: {:?})",
                        agent.name, result.endpoint_status
                    ),
                }
            };

            if state.throttle.should_send(&alert) {
                alert::send_alert(&alert, &config.monitor.alerts).await?;
            }
        }
    }

    Ok(())
}

/// Attempt to restart an agent
fn attempt_restart(
    agent: &crate::config::AgentConfig,
    _config: &AppConfig,
) -> Result<()> {
    let platform = platform::create_platform(&agent.kind)?;
    platform.restart(agent)
}

/// Show monitor daemon status (placeholder — a real daemon would use a PID file or socket)
pub fn show_status() {
    // Check for a monitor PID file
    let pid_path = crate::config::config_dir().join("monitor.pid");
    if pid_path.exists() {
        if let Ok(content) = std::fs::read_to_string(&pid_path) {
            if let Ok(pid) = content.trim().parse::<u32>() {
                let alive = nix::sys::signal::kill(
                    nix::unistd::Pid::from_raw(pid as i32),
                    None,
                )
                .is_ok();
                if alive {
                    println!("Monitor daemon running (PID: {})", pid);
                    return;
                }
            }
        }
    }
    println!("Monitor daemon is not running");
}

/// Write the current process PID as the monitor daemon PID
pub fn write_monitor_pid() -> Result<()> {
    let pid_path = crate::config::config_dir().join("monitor.pid");
    if let Some(parent) = pid_path.parent() {
        std::fs::create_dir_all(parent)?;
    }
    std::fs::write(&pid_path, std::process::id().to_string())?;
    Ok(())
}

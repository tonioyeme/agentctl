use super::{format_uptime, get_process_info, AgentStatus, Platform};
use crate::config::AgentConfig;
use anyhow::{Context, Result};
use std::process::Command;

/// Linux systemd platform adapter
pub struct SystemdPlatform;

impl SystemdPlatform {
    pub fn new() -> Self {
        Self
    }

    fn unit_name(agent: &AgentConfig) -> Result<&str> {
        agent
            .unit
            .as_deref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no systemd unit name", agent.name))
    }
}

impl Platform for SystemdPlatform {
    fn start(&self, agent: &AgentConfig) -> Result<()> {
        let unit = Self::unit_name(agent)?;
        let output = Command::new("systemctl")
            .args(["--user", "start", unit])
            .output()
            .context("Failed to execute systemctl start")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!(
                "systemctl start failed for '{}': {}",
                agent.name,
                stderr.trim()
            );
        }
        Ok(())
    }

    fn stop(&self, agent: &AgentConfig) -> Result<()> {
        let unit = Self::unit_name(agent)?;
        let output = Command::new("systemctl")
            .args(["--user", "stop", unit])
            .output()
            .context("Failed to execute systemctl stop")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.contains("not loaded") && !stderr.contains("not found") {
                anyhow::bail!(
                    "systemctl stop failed for '{}': {}",
                    agent.name,
                    stderr.trim()
                );
            }
        }
        Ok(())
    }

    fn restart(&self, agent: &AgentConfig) -> Result<()> {
        let unit = Self::unit_name(agent)?;
        let output = Command::new("systemctl")
            .args(["--user", "restart", unit])
            .output()
            .context("Failed to execute systemctl restart")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!(
                "systemctl restart failed for '{}': {}",
                agent.name,
                stderr.trim()
            );
        }
        Ok(())
    }

    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus> {
        let unit = Self::unit_name(agent)?;
        let output = Command::new("systemctl")
            .args(["--user", "show", unit, "--property=ActiveState,MainPID,ExecMainStatus"])
            .output()
            .context("Failed to execute systemctl show")?;

        if !output.status.success() {
            return Ok(AgentStatus {
                name: agent.name.clone(),
                running: false,
                pid: None,
                uptime: None,
                cpu: None,
                mem: None,
                exit_code: None,
            });
        }

        let stdout = String::from_utf8_lossy(&output.stdout);
        let mut running = false;
        let mut pid: Option<u32> = None;
        let mut exit_code: Option<i32> = None;

        for line in stdout.lines() {
            if let Some(val) = line.strip_prefix("ActiveState=") {
                running = val == "active";
            } else if let Some(val) = line.strip_prefix("MainPID=") {
                if let Ok(p) = val.parse::<u32>() {
                    if p > 0 {
                        pid = Some(p);
                    }
                }
            } else if let Some(val) = line.strip_prefix("ExecMainStatus=") {
                exit_code = val.parse().ok();
            }
        }

        let (cpu, mem) = pid.and_then(get_process_info).unzip();
        let uptime = if running {
            get_systemd_uptime(unit)
        } else {
            None
        };

        Ok(AgentStatus {
            name: agent.name.clone(),
            running,
            pid,
            uptime: uptime.map(format_uptime),
            cpu,
            mem,
            exit_code,
        })
    }

    fn pid(&self, agent: &AgentConfig) -> Result<Option<u32>> {
        let status = self.status(agent)?;
        Ok(status.pid)
    }
}

/// Get uptime for a systemd unit
fn get_systemd_uptime(unit: &str) -> Option<u64> {
    let output = Command::new("systemctl")
        .args([
            "--user",
            "show",
            unit,
            "--property=ActiveEnterTimestampMonotonic",
        ])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    for line in stdout.lines() {
        if let Some(val) = line.strip_prefix("ActiveEnterTimestampMonotonic=") {
            if let Ok(monotonic_us) = val.parse::<u64>() {
                // This is a rough calculation — get current monotonic time from /proc
                let proc_uptime = std::fs::read_to_string("/proc/uptime").ok()?;
                let system_uptime_secs: f64 =
                    proc_uptime.split_whitespace().next()?.parse().ok()?;
                let service_start_secs = monotonic_us / 1_000_000;
                let uptime = system_uptime_secs as u64 - service_start_secs;
                return Some(uptime);
            }
        }
    }
    None
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_unit_name_missing() {
        let agent = AgentConfig {
            name: "test".to_string(),
            kind: "systemd".to_string(),
            plist: None,
            unit: None,
            command: None,
            workdir: None,
            log_out: None,
            log_err: None,
                    log_app: None,
            config: None,
            health_endpoint: None,
            usage_endpoint: None,
            env: None,
            auth: None,
        };
        assert!(SystemdPlatform::unit_name(&agent).is_err());
    }

    #[test]
    fn test_unit_name_present() {
        let agent = AgentConfig {
            name: "test".to_string(),
            kind: "systemd".to_string(),
            plist: None,
            unit: Some("test.service".to_string()),
            command: None,
            workdir: None,
            log_out: None,
            log_err: None,
                    log_app: None,
            config: None,
            health_endpoint: None,
            usage_endpoint: None,
            env: None,
            auth: None,
        };
        assert_eq!(SystemdPlatform::unit_name(&agent).unwrap(), "test.service");
    }
}

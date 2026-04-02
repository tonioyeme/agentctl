use super::{format_uptime, get_process_info, AgentStatus, Platform};
use crate::config::AgentConfig;
use anyhow::{Context, Result};
use std::process::Command;

/// macOS launchd platform adapter
pub struct LaunchdPlatform;

impl LaunchdPlatform {
    pub fn new() -> Self {
        Self
    }

    fn uid() -> u32 {
        nix::unistd::getuid().as_raw()
    }

    fn service_target(agent: &AgentConfig) -> Result<String> {
        let plist = agent
            .plist
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no plist label", agent.name))?;
        Ok(format!("gui/{}/{}", Self::uid(), plist))
    }

    /// Parse `launchctl print` output to extract status information
    fn parse_print_output(output: &[u8], agent_name: &str) -> AgentStatus {
        let stdout = String::from_utf8_lossy(output);
        let mut pid: Option<u32> = None;
        let mut state_running = false;
        let mut exit_code: Option<i32> = None;

        for line in stdout.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with("pid = ") {
                if let Some(val) = trimmed.strip_prefix("pid = ") {
                    if let Ok(p) = val.trim().parse::<u32>() {
                        if p > 0 {
                            pid = Some(p);
                        }
                    }
                }
            } else if trimmed.starts_with("state = ") {
                if let Some(val) = trimmed.strip_prefix("state = ") {
                    state_running = val.trim() == "running";
                }
            } else if trimmed.starts_with("last exit code = ") {
                if let Some(val) = trimmed.strip_prefix("last exit code = ") {
                    exit_code = val.trim().parse().ok();
                }
            }
        }

        // A valid PID means the process is actually running, regardless of
        // launchd's reported state (e.g. "spawn scheduled" still has a PID).
        let running = pid.is_some() || state_running;

        let (cpu, mem) = pid.and_then(get_process_info).unzip();
        let uptime = pid.and_then(get_process_uptime);

        AgentStatus {
            name: agent_name.to_string(),
            running,
            pid,
            uptime: uptime.map(format_uptime),
            cpu,
            mem,
            exit_code,
        }
    }
}

impl Platform for LaunchdPlatform {
    fn start(&self, agent: &AgentConfig) -> Result<()> {
        let target = Self::service_target(agent)?;
        let output = Command::new("launchctl")
            .args(["kickstart", &target])
            .output()
            .context("Failed to execute launchctl kickstart")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            // "already running" is not an error
            if !stderr.contains("already") {
                anyhow::bail!(
                    "launchctl kickstart failed for '{}': {}",
                    agent.name,
                    stderr.trim()
                );
            }
        }
        Ok(())
    }

    fn stop(&self, agent: &AgentConfig) -> Result<()> {
        let target = Self::service_target(agent)?;
        let output = Command::new("launchctl")
            .args(["kill", "SIGTERM", &target])
            .output()
            .context("Failed to execute launchctl kill")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            if !stderr.contains("No such process") && !stderr.contains("Could not find") {
                anyhow::bail!(
                    "launchctl kill failed for '{}': {}",
                    agent.name,
                    stderr.trim()
                );
            }
        }
        Ok(())
    }

    fn restart(&self, agent: &AgentConfig) -> Result<()> {
        let target = Self::service_target(agent)?;
        let output = Command::new("launchctl")
            .args(["kickstart", "-k", &target])
            .output()
            .context("Failed to execute launchctl kickstart -k")?;

        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr);
            anyhow::bail!(
                "launchctl restart failed for '{}': {}",
                agent.name,
                stderr.trim()
            );
        }
        Ok(())
    }

    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus> {
        let target = Self::service_target(agent)?;
        let output = Command::new("launchctl")
            .args(["print", &target])
            .output()
            .context("Failed to execute launchctl print")?;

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

        Ok(Self::parse_print_output(&output.stdout, &agent.name))
    }

    fn pid(&self, agent: &AgentConfig) -> Result<Option<u32>> {
        let status = self.status(agent)?;
        Ok(status.pid)
    }
}

/// Get process uptime by checking its start time
fn get_process_uptime(pid: u32) -> Option<u64> {
    let output = Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "etime="])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let etime = String::from_utf8_lossy(&output.stdout).trim().to_string();
    parse_etime(&etime)
}

/// Parse ps etime format: [[dd-]hh:]mm:ss
fn parse_etime(etime: &str) -> Option<u64> {
    let mut total_seconds: u64 = 0;
    let parts: Vec<&str> = etime.split('-').collect();

    let (days, time_part) = if parts.len() == 2 {
        (parts[0].parse::<u64>().unwrap_or(0), parts[1])
    } else {
        (0, parts[0])
    };

    total_seconds += days * 86400;

    let time_parts: Vec<&str> = time_part.split(':').collect();
    match time_parts.len() {
        3 => {
            total_seconds += time_parts[0].parse::<u64>().unwrap_or(0) * 3600;
            total_seconds += time_parts[1].parse::<u64>().unwrap_or(0) * 60;
            total_seconds += time_parts[2].parse::<u64>().unwrap_or(0);
        }
        2 => {
            total_seconds += time_parts[0].parse::<u64>().unwrap_or(0) * 60;
            total_seconds += time_parts[1].parse::<u64>().unwrap_or(0);
        }
        1 => {
            total_seconds += time_parts[0].parse::<u64>().unwrap_or(0);
        }
        _ => return None,
    }

    Some(total_seconds)
}

/// Discovery status for a launchd agent
#[derive(Debug, Clone, PartialEq)]
pub enum DiscoveryStatus {
    /// Running under launchd management
    Running { pid: Option<u32> },
    /// Not running via launchd, but a matching process found (manual/pnpm/etc.)
    Unmanaged { pid: u32 },
    /// Not running at all
    Stopped,
}

/// Scan ~/Library/LaunchAgents for agent-like plist files
pub fn discover_launchd_agents() -> Vec<(String, DiscoveryStatus)> {
    let mut agents = Vec::new();
    let launch_agents = dirs::home_dir()
        .map(|h| h.join("Library/LaunchAgents"))
        .unwrap_or_default();

    if !launch_agents.exists() {
        return agents;
    }

    let uid = LaunchdPlatform::uid();
    let entries = match std::fs::read_dir(&launch_agents) {
        Ok(e) => e,
        Err(_) => return agents,
    };

    for entry in entries.flatten() {
        let path = entry.path();
        if path.extension().and_then(|e| e.to_str()) != Some("plist") {
            continue;
        }

        let filename = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_string();

        // Check if agent-like (heuristic: contains common agent-related keywords)
        let lower = filename.to_lowercase();
        let is_agent_like = lower.contains("claw")
            || lower.contains("agent")
            || lower.contains("bot")
            || lower.contains("claude")
            || lower.contains("openai")
            || lower.contains("anthropic");

        if !is_agent_like {
            continue;
        }

        // Check if running via launchd
        let target = format!("gui/{}/{}", uid, filename);
        let output = Command::new("launchctl")
            .args(["print", &target])
            .output();

        let status = match output {
            Ok(out) if out.status.success() => {
                let parsed = LaunchdPlatform::parse_print_output(&out.stdout, &filename);
                if parsed.running {
                    DiscoveryStatus::Running { pid: parsed.pid }
                } else {
                    // launchd knows about it but it's not running — check for unmanaged process
                    find_unmanaged_process(&path)
                }
            }
            _ => {
                // Not loaded in launchd — check for unmanaged process
                find_unmanaged_process(&path)
            }
        };

        agents.push((filename, status));
    }

    agents
}

/// Metadata extracted from a launchd plist file
#[derive(Debug, Clone, Default)]
pub struct PlistMetadata {
    pub log_out: Option<String>,
    pub log_err: Option<String>,
    pub workdir: Option<String>,
    pub port: Option<u16>,
    pub config_path: Option<String>,
    pub program_args: Vec<String>,
}

/// Read a plist file and convert it to a serde_json::Value using plutil
fn read_plist_json(plist_path: &std::path::Path) -> Option<serde_json::Value> {
    let output = Command::new("/usr/bin/plutil")
        .args([
            "-convert",
            "json",
            "-o",
            "-",
            &plist_path.display().to_string(),
        ])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let json_str = String::from_utf8_lossy(&output.stdout);
    serde_json::from_str(&json_str).ok()
}

/// Extract metadata from a parsed plist JSON value
pub fn extract_metadata_from_json(parsed: &serde_json::Value) -> PlistMetadata {
    let mut meta = PlistMetadata::default();

    // StandardOutPath → log_out
    if let Some(v) = parsed.get("StandardOutPath").and_then(|v| v.as_str()) {
        meta.log_out = Some(v.to_string());
    }

    // StandardErrorPath → log_err
    if let Some(v) = parsed.get("StandardErrorPath").and_then(|v| v.as_str()) {
        meta.log_err = Some(v.to_string());
    }

    // WorkingDirectory → workdir
    if let Some(v) = parsed.get("WorkingDirectory").and_then(|v| v.as_str()) {
        meta.workdir = Some(v.to_string());
    }

    // Extract ProgramArguments
    if let Some(args) = parsed.get("ProgramArguments").and_then(|v| v.as_array()) {
        let args_str: Vec<String> = args.iter().filter_map(|v| v.as_str()).map(String::from).collect();

        // Look for --port <N>
        for (i, arg) in args_str.iter().enumerate() {
            if arg == "--port" {
                if let Some(port_str) = args_str.get(i + 1) {
                    if let Ok(port) = port_str.parse::<u16>() {
                        meta.port = Some(port);
                    }
                }
            }
            // Look for --config <path>
            if arg == "--config" {
                if let Some(config_val) = args_str.get(i + 1) {
                    meta.config_path = Some(config_val.clone());
                }
            }
        }

        meta.program_args = args_str;
    }

    // Also check EnvironmentVariables for port hints
    if meta.port.is_none() {
        if let Some(env) = parsed.get("EnvironmentVariables").and_then(|v| v.as_object()) {
            // Check common port env vars
            for key in &["PORT", "OPENCLAW_GATEWAY_PORT", "GATEWAY_PORT"] {
                if let Some(val) = env.get(*key).and_then(|v| v.as_str()) {
                    if let Ok(port) = val.parse::<u16>() {
                        meta.port = Some(port);
                        break;
                    }
                }
            }
        }
    }

    meta
}

/// Parse a plist file and extract useful metadata for AgentConfig
pub fn parse_plist_metadata(label: &str) -> Option<PlistMetadata> {
    let plist_path = dirs::home_dir()?.join(format!("Library/LaunchAgents/{}.plist", label));

    if !plist_path.exists() {
        return None;
    }

    let parsed = read_plist_json(&plist_path)?;
    Some(extract_metadata_from_json(&parsed))
}

/// Try to find a running process that matches the plist's program/port config.
/// Parses the plist to extract the program path and any --port argument,
/// then checks if a matching process is running outside of launchd.
fn find_unmanaged_process(plist_path: &std::path::Path) -> DiscoveryStatus {
    let parsed = match read_plist_json(plist_path) {
        Some(v) => v,
        None => return DiscoveryStatus::Stopped,
    };

    // Extract port from ProgramArguments (look for --port <N>)
    if let Some(args) = parsed.get("ProgramArguments").and_then(|v| v.as_array()) {
        let args_str: Vec<&str> = args.iter().filter_map(|v| v.as_str()).collect();

        // Check for --port argument
        for (i, arg) in args_str.iter().enumerate() {
            if *arg == "--port" {
                if let Some(port_str) = args_str.get(i + 1) {
                    if let Ok(port) = port_str.parse::<u16>() {
                        if let Some(pid) = find_pid_on_port(port) {
                            return DiscoveryStatus::Unmanaged { pid };
                        }
                    }
                }
            }
        }

        // Fallback: check if the program binary itself is running
        // Use the last component of the program path for matching
        if let Some(program) = args_str.first() {
            let program_name = std::path::Path::new(program)
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("");

            // For node/python, use the script path's parent directory name as identifier
            if matches!(program_name, "node" | "python" | "python3") {
                if let Some(script) = args_str.get(1) {
                    if let Some(pid) = find_pid_by_cmdline(script) {
                        return DiscoveryStatus::Unmanaged { pid };
                    }
                }
            }
        }
    }

    DiscoveryStatus::Stopped
}

/// Find a PID listening on a specific port using lsof
fn find_pid_on_port(port: u16) -> Option<u32> {
    let output = Command::new("lsof")
        .args(["-i", &format!(":{}", port), "-t", "-sTCP:LISTEN"])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    // lsof -t returns PIDs, one per line; take the first
    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .and_then(|line| line.trim().parse::<u32>().ok())
}

/// Find a PID whose command line contains the given string
fn find_pid_by_cmdline(needle: &str) -> Option<u32> {
    let output = Command::new("pgrep")
        .args(["-f", needle])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    String::from_utf8_lossy(&output.stdout)
        .lines()
        .next()
        .and_then(|line| line.trim().parse::<u32>().ok())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_parse_etime_minutes_seconds() {
        assert_eq!(parse_etime("05:30"), Some(330));
    }

    #[test]
    fn test_parse_etime_hours() {
        assert_eq!(parse_etime("01:05:30"), Some(3930));
    }

    #[test]
    fn test_parse_etime_days() {
        assert_eq!(parse_etime("3-02:05:30"), Some(266730));
    }

    #[test]
    fn test_service_target() {
        let agent = AgentConfig {
            name: "test".to_string(),
            kind: "launchd".to_string(),
            plist: Some("com.test.agent".to_string()),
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
        let target = LaunchdPlatform::service_target(&agent).unwrap();
        assert!(target.starts_with("gui/"));
        assert!(target.ends_with("/com.test.agent"));
    }

    #[test]
    fn test_parse_print_output_running() {
        let output = b"com.rustclaw.agent = {\n\tstate = running\n\tpid = 12345\n\tlast exit code = 0\n}\n";
        let status = LaunchdPlatform::parse_print_output(output, "rustclaw");
        assert!(status.running);
        assert_eq!(status.pid, Some(12345));
        assert_eq!(status.exit_code, Some(0));
    }

    #[test]
    fn test_parse_print_output_stopped() {
        let output = b"com.rustclaw.agent = {\n\tstate = not running\n\tlast exit code = 1\n}\n";
        let status = LaunchdPlatform::parse_print_output(output, "rustclaw");
        assert!(!status.running);
        assert_eq!(status.pid, None);
        assert_eq!(status.exit_code, Some(1));
    }

    #[test]
    fn test_parse_print_output_spawn_scheduled_with_pid() {
        // launchd sometimes reports "spawn scheduled" but the process has a valid PID
        let output = b"ai.openclaw.gateway = {\n\tstate = spawn scheduled\n\tpid = 89007\n}\n";
        let status = LaunchdPlatform::parse_print_output(output, "openclaw");
        assert!(status.running);
        assert_eq!(status.pid, Some(89007));
    }

    #[test]
    fn test_extract_metadata_from_plist_json() {
        let json: serde_json::Value = serde_json::json!({
            "Label": "ai.openclaw.gateway",
            "ProgramArguments": [
                "/usr/local/bin/node",
                "/opt/openclaw/gateway/index.js",
                "--port", "8080",
                "--config", "/etc/openclaw/gateway.json"
            ],
            "StandardOutPath": "/var/log/openclaw/gateway.out.log",
            "StandardErrorPath": "/var/log/openclaw/gateway.err.log",
            "WorkingDirectory": "/opt/openclaw/gateway"
        });

        let meta = extract_metadata_from_json(&json);
        assert_eq!(meta.log_out.as_deref(), Some("/var/log/openclaw/gateway.out.log"));
        assert_eq!(meta.log_err.as_deref(), Some("/var/log/openclaw/gateway.err.log"));
        assert_eq!(meta.workdir.as_deref(), Some("/opt/openclaw/gateway"));
        assert_eq!(meta.port, Some(8080));
        assert_eq!(meta.config_path.as_deref(), Some("/etc/openclaw/gateway.json"));
        assert_eq!(meta.program_args.len(), 6);
    }

    #[test]
    fn test_extract_metadata_minimal_plist() {
        let json: serde_json::Value = serde_json::json!({
            "Label": "com.example.agent",
            "ProgramArguments": ["/usr/local/bin/myagent"]
        });

        let meta = extract_metadata_from_json(&json);
        assert_eq!(meta.log_out, None);
        assert_eq!(meta.log_err, None);
        assert_eq!(meta.workdir, None);
        assert_eq!(meta.port, None);
        assert_eq!(meta.config_path, None);
        assert_eq!(meta.program_args.len(), 1);
    }

    #[test]
    fn test_extract_metadata_port_from_env_var() {
        let json: serde_json::Value = serde_json::json!({
            "Label": "ai.openclaw.gateway",
            "ProgramArguments": ["/usr/local/bin/gateway"],
            "EnvironmentVariables": {
                "OPENCLAW_GATEWAY_PORT": "9090",
                "NODE_ENV": "production"
            }
        });

        let meta = extract_metadata_from_json(&json);
        assert_eq!(meta.port, Some(9090));
        // No --config in args
        assert_eq!(meta.config_path, None);
    }

    #[test]
    fn test_extract_metadata_port_arg_takes_priority_over_env() {
        let json: serde_json::Value = serde_json::json!({
            "Label": "ai.openclaw.gateway",
            "ProgramArguments": ["/usr/local/bin/gateway", "--port", "8080"],
            "EnvironmentVariables": {
                "OPENCLAW_GATEWAY_PORT": "9090"
            }
        });

        let meta = extract_metadata_from_json(&json);
        // --port arg should win
        assert_eq!(meta.port, Some(8080));
    }

    #[test]
    fn test_extract_metadata_empty_json() {
        let json: serde_json::Value = serde_json::json!({});
        let meta = extract_metadata_from_json(&json);
        assert_eq!(meta.log_out, None);
        assert_eq!(meta.log_err, None);
        assert_eq!(meta.workdir, None);
        assert_eq!(meta.port, None);
        assert_eq!(meta.config_path, None);
        assert!(meta.program_args.is_empty());
    }
}

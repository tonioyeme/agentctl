pub mod launchd;
pub mod process;
pub mod systemd;

use crate::config::AgentConfig;
use anyhow::Result;
use serde::Serialize;

/// Agent process status
#[derive(Debug, Clone, Serialize)]
pub struct AgentStatus {
    pub name: String,
    pub running: bool,
    pub pid: Option<u32>,
    pub uptime: Option<String>,
    pub cpu: Option<String>,
    pub mem: Option<String>,
    pub exit_code: Option<i32>,
}

/// Platform adapter trait for process lifecycle management
pub trait Platform {
    fn start(&self, agent: &AgentConfig) -> Result<()>;
    fn stop(&self, agent: &AgentConfig) -> Result<()>;
    fn restart(&self, agent: &AgentConfig) -> Result<()>;
    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus>;
    fn pid(&self, agent: &AgentConfig) -> Result<Option<u32>>;
}

/// Create the appropriate platform adapter for an agent
pub fn create_platform(kind: &str) -> Result<Box<dyn Platform>> {
    match kind {
        "launchd" => Ok(Box::new(launchd::LaunchdPlatform::new())),
        "systemd" => Ok(Box::new(systemd::SystemdPlatform::new())),
        "process" => Ok(Box::new(process::ProcessPlatform::new())),
        other => anyhow::bail!("Unknown platform kind: '{}'", other),
    }
}

/// Get process info (CPU and memory) for a given PID
pub fn get_process_info(pid: u32) -> Option<(String, String)> {
    let output = std::process::Command::new("ps")
        .args(["-p", &pid.to_string(), "-o", "%cpu=,rss="])
        .output()
        .ok()?;

    if !output.status.success() {
        return None;
    }

    let stdout = String::from_utf8_lossy(&output.stdout);
    let parts: Vec<&str> = stdout.split_whitespace().collect();
    if parts.len() >= 2 {
        let cpu = format!("{}%", parts[0]);
        let rss_kb: u64 = parts[1].parse().unwrap_or(0);
        let mem = if rss_kb >= 1024 {
            format!("{}MB", rss_kb / 1024)
        } else {
            format!("{}KB", rss_kb)
        };
        Some((cpu, mem))
    } else {
        None
    }
}

/// Format uptime from seconds into a human-readable string
pub fn format_uptime(seconds: u64) -> String {
    let days = seconds / 86400;
    let hours = (seconds % 86400) / 3600;
    let mins = (seconds % 3600) / 60;

    if days > 0 {
        format!("{}d {}h", days, hours)
    } else if hours > 0 {
        format!("{}h {}m", hours, mins)
    } else {
        format!("{}m", mins)
    }
}

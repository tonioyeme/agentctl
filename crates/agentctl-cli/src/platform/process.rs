use super::{format_uptime, get_process_info, AgentStatus, Platform};
use crate::config::{expand_path, AgentConfig};
use anyhow::{Context, Result};
use std::path::PathBuf;
use std::process::Command;

/// Raw process management platform (fallback for dev/custom agents)
pub struct ProcessPlatform;

impl ProcessPlatform {
    pub fn new() -> Self {
        Self
    }

    /// PID file location for a given agent
    fn pid_file(agent: &AgentConfig) -> PathBuf {
        crate::config::config_dir().join(format!("pids/{}.pid", agent.name))
    }

    /// Read PID from file
    fn read_pid(agent: &AgentConfig) -> Option<u32> {
        let pid_path = Self::pid_file(agent);
        std::fs::read_to_string(&pid_path)
            .ok()
            .and_then(|s| s.trim().parse().ok())
    }

    /// Write PID to file
    fn write_pid(agent: &AgentConfig, pid: u32) -> Result<()> {
        let pid_path = Self::pid_file(agent);
        if let Some(parent) = pid_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        std::fs::write(&pid_path, pid.to_string())
            .with_context(|| format!("Failed to write PID file: {}", pid_path.display()))?;
        Ok(())
    }

    /// Remove PID file
    fn remove_pid(agent: &AgentConfig) {
        let pid_path = Self::pid_file(agent);
        let _ = std::fs::remove_file(pid_path);
    }

    /// Check if a PID is alive
    fn is_alive(pid: u32) -> bool {
        // Use kill(pid, 0) to check if process exists
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            None, // signal 0 = just check
        )
        .is_ok()
    }
}

impl Platform for ProcessPlatform {
    fn start(&self, agent: &AgentConfig) -> Result<()> {
        // Check if already running
        if let Some(pid) = Self::read_pid(agent) {
            if Self::is_alive(pid) {
                anyhow::bail!("Agent '{}' already running (PID {})", agent.name, pid);
            }
            // Stale PID file
            Self::remove_pid(agent);
        }

        let command = agent
            .command
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no command configured", agent.name))?;

        if command.is_empty() {
            anyhow::bail!("Agent '{}' has empty command", agent.name);
        }

        let mut cmd = Command::new(&command[0]);
        if command.len() > 1 {
            cmd.args(&command[1..]);
        }

        // Set working directory
        if let Some(workdir) = &agent.workdir {
            cmd.current_dir(expand_path(workdir));
        }

        // Set environment variables
        if let Some(env) = &agent.env {
            for (key, value) in env {
                cmd.env(key, value);
            }
        }

        // Redirect stdout/stderr to log files
        let stdout_file = if let Some(log_path) = agent.log_out_path() {
            if let Some(parent) = log_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            Some(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&log_path)
                    .with_context(|| format!("Failed to open log: {}", log_path.display()))?,
            )
        } else {
            None
        };

        let stderr_file = if let Some(log_path) = agent.log_err_path() {
            if let Some(parent) = log_path.parent() {
                std::fs::create_dir_all(parent)?;
            }
            Some(
                std::fs::OpenOptions::new()
                    .create(true)
                    .append(true)
                    .open(&log_path)
                    .with_context(|| format!("Failed to open err log: {}", log_path.display()))?,
            )
        } else {
            None
        };

        if let Some(f) = stdout_file {
            cmd.stdout(f);
        }
        if let Some(f) = stderr_file {
            cmd.stderr(f);
        }

        // Spawn as daemon
        let child = cmd
            .spawn()
            .with_context(|| format!("Failed to spawn agent '{}'", agent.name))?;

        Self::write_pid(agent, child.id())?;

        Ok(())
    }

    fn stop(&self, agent: &AgentConfig) -> Result<()> {
        let pid = Self::read_pid(agent)
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no PID file (not running?)", agent.name))?;

        if !Self::is_alive(pid) {
            Self::remove_pid(agent);
            return Ok(());
        }

        // Send SIGTERM
        nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGTERM,
        )
        .with_context(|| format!("Failed to send SIGTERM to PID {}", pid))?;

        // Wait up to 5 seconds for graceful shutdown
        for _ in 0..50 {
            if !Self::is_alive(pid) {
                Self::remove_pid(agent);
                return Ok(());
            }
            std::thread::sleep(std::time::Duration::from_millis(100));
        }

        // Force kill
        let _ = nix::sys::signal::kill(
            nix::unistd::Pid::from_raw(pid as i32),
            nix::sys::signal::Signal::SIGKILL,
        );

        Self::remove_pid(agent);
        Ok(())
    }

    fn restart(&self, agent: &AgentConfig) -> Result<()> {
        let _ = self.stop(agent); // ignore errors (might not be running)
        std::thread::sleep(std::time::Duration::from_millis(500));
        self.start(agent)
    }

    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus> {
        let pid = Self::read_pid(agent);
        let running = pid.map(Self::is_alive).unwrap_or(false);
        let active_pid = if running { pid } else { None };

        let (cpu, mem) = active_pid.and_then(get_process_info).unzip();

        // Get uptime from PID file modification time
        let uptime = if running {
            let pid_path = Self::pid_file(agent);
            pid_path
                .metadata()
                .ok()
                .and_then(|m| m.modified().ok())
                .and_then(|t| t.elapsed().ok())
                .map(|d| format_uptime(d.as_secs()))
        } else {
            None
        };

        Ok(AgentStatus {
            name: agent.name.clone(),
            running,
            pid: active_pid,
            uptime,
            cpu,
            mem,
            exit_code: None,
        })
    }

    fn pid(&self, agent: &AgentConfig) -> Result<Option<u32>> {
        Ok(Self::read_pid(agent).filter(|&p| Self::is_alive(p)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_pid_file_path() {
        let agent = AgentConfig {
            name: "test-agent".to_string(),
            kind: "process".to_string(),
            plist: None,
            unit: None,
            command: Some(vec!["echo".to_string(), "hi".to_string()]),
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
        let pid_path = ProcessPlatform::pid_file(&agent);
        assert!(pid_path.ends_with("pids/test-agent.pid"));
    }

    #[test]
    fn test_is_alive_current_process() {
        let pid = std::process::id();
        assert!(ProcessPlatform::is_alive(pid));
    }

    #[test]
    fn test_is_alive_nonexistent() {
        // PID 9999999 is almost certainly not running
        assert!(!ProcessPlatform::is_alive(9999999));
    }
}

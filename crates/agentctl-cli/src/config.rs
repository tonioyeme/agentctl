use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::path::{Path, PathBuf};

/// Expand ~ and environment variables in a path string
pub fn expand_path(p: &str) -> PathBuf {
    let expanded = shellexpand::full(p).unwrap_or(std::borrow::Cow::Borrowed(p));
    PathBuf::from(expanded.as_ref())
}

/// Get the default config directory (~/.agentctl/)
pub fn config_dir() -> PathBuf {
    dirs::home_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join(".agentctl")
}

/// Get the default config file path
pub fn config_path() -> PathBuf {
    config_dir().join("config.toml")
}

/// Get the default auth pool file path
pub fn auth_pool_path() -> PathBuf {
    config_dir().join("auth.toml")
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AppConfig {
    #[serde(default)]
    pub settings: Settings,
    #[serde(default)]
    pub agents: Vec<AgentConfig>,
    #[serde(default)]
    pub monitor: MonitorConfig,
    #[serde(default)]
    pub bot: BotConfig,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct BotConfig {
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub authorized_users: Vec<i64>,
    #[serde(default)]
    pub chat_id: Option<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Settings {
    #[serde(default = "default_platform")]
    pub default_platform: String,
    #[serde(default = "default_log_format")]
    pub log_timestamp_format: String,
    #[serde(default = "default_health_interval")]
    pub health_check_interval: u64,
}

fn default_platform() -> String {
    if cfg!(target_os = "macos") {
        "launchd".to_string()
    } else {
        "systemd".to_string()
    }
}

fn default_log_format() -> String {
    "%H:%M:%S".to_string()
}

fn default_health_interval() -> u64 {
    60
}

impl Default for Settings {
    fn default() -> Self {
        Self {
            default_platform: default_platform(),
            log_timestamp_format: default_log_format(),
            health_check_interval: default_health_interval(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentConfig {
    pub name: String,
    #[serde(default = "default_platform")]
    pub kind: String,
    #[serde(default)]
    pub plist: Option<String>,
    #[serde(default)]
    pub unit: Option<String>,
    #[serde(default)]
    pub command: Option<Vec<String>>,
    #[serde(default)]
    pub workdir: Option<String>,
    #[serde(default)]
    pub log_out: Option<String>,
    #[serde(default)]
    pub log_err: Option<String>,
    /// Application-level log (supports glob, e.g. "/tmp/openclaw/openclaw-*.log")
    #[serde(default)]
    pub log_app: Option<String>,
    #[serde(default)]
    pub config: Option<String>,
    #[serde(default)]
    pub health_endpoint: Option<String>,
    #[serde(default)]
    pub usage_endpoint: Option<String>,
    #[serde(default)]
    pub env: Option<HashMap<String, String>>,
    #[serde(default)]
    pub auth: Option<AgentAuthConfig>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct AgentAuthConfig {
    pub format: String,
    #[serde(default)]
    pub path: Option<String>,
    #[serde(default)]
    pub config_field: Option<String>,
    #[serde(default)]
    pub config_path: Option<String>,
    #[serde(default)]
    pub env_var: Option<String>,
    #[serde(default = "default_reload")]
    pub reload: String,
}

fn default_reload() -> String {
    "none".to_string()
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct MonitorConfig {
    #[serde(default = "default_health_interval")]
    pub interval: u64,
    #[serde(default)]
    pub auto_restart: bool,
    #[serde(default)]
    pub alerts: AlertConfig,
}

impl Default for MonitorConfig {
    fn default() -> Self {
        Self {
            interval: default_health_interval(),
            auto_restart: true,
            alerts: AlertConfig::default(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AlertConfig {
    #[serde(default)]
    pub telegram_bot_token: Option<String>,
    #[serde(default)]
    pub telegram_chat_id: Option<String>,
    #[serde(default)]
    pub log_file: Option<String>,
}

impl AppConfig {
    /// Load config from the given path
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            anyhow::bail!(
                "Config file not found: {}\nRun `agentctl init` to create one.",
                path.display()
            );
        }
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read config: {}", path.display()))?;
        let config: AppConfig = toml::from_str(&content)
            .with_context(|| format!("Failed to parse config: {}", path.display()))?;
        config.validate()?;
        Ok(config)
    }

    /// Load config, returning a default if file doesn't exist
    pub fn load_or_default(path: &Path) -> Self {
        Self::load(path).unwrap_or_else(|_| AppConfig {
            settings: Settings::default(),
            agents: Vec::new(),
            monitor: MonitorConfig::default(),
            bot: BotConfig::default(),
        })
    }

    /// Validate the config
    pub fn validate(&self) -> Result<()> {
        for agent in &self.agents {
            if agent.name.is_empty() {
                anyhow::bail!("Agent name cannot be empty");
            }
            match agent.kind.as_str() {
                "launchd" => {
                    if agent.plist.is_none() {
                        anyhow::bail!("Agent '{}' (launchd) requires 'plist' field", agent.name);
                    }
                }
                "systemd" => {
                    if agent.unit.is_none() {
                        anyhow::bail!("Agent '{}' (systemd) requires 'unit' field", agent.name);
                    }
                }
                "process" => {
                    if agent.command.is_none() {
                        anyhow::bail!(
                            "Agent '{}' (process) requires 'command' field",
                            agent.name
                        );
                    }
                }
                other => {
                    anyhow::bail!(
                        "Agent '{}' has unknown kind: '{}'. Use launchd, systemd, or process.",
                        agent.name,
                        other
                    );
                }
            }
        }
        Ok(())
    }

    /// Save config to disk
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content =
            toml::to_string_pretty(self).context("Failed to serialize config to TOML")?;
        std::fs::write(path, &content)
            .with_context(|| format!("Failed to write config: {}", path.display()))?;
        // Set permissions to 600
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    /// Find an agent by name
    #[allow(dead_code)]
    pub fn find_agent(&self, name: &str) -> Option<&AgentConfig> {
        self.agents.iter().find(|a| a.name == name)
    }
}

impl AgentConfig {
    /// Get the expanded log output path
    pub fn log_out_path(&self) -> Option<PathBuf> {
        self.log_out.as_ref().map(|p| expand_path(p))
    }

    /// Get the expanded log error path
    pub fn log_err_path(&self) -> Option<PathBuf> {
        self.log_err.as_ref().map(|p| expand_path(p))
    }

    /// Get the resolved application log path (supports glob, picks latest match)
    pub fn log_app_path(&self) -> Option<PathBuf> {
        let pattern = self.log_app.as_ref()?;
        let expanded = expand_path(pattern);
        let expanded_str = expanded.to_str().unwrap_or("");

        // If it contains glob chars, find the latest matching file
        if expanded_str.contains('*') || expanded_str.contains('?') {
            let mut matches: Vec<PathBuf> = glob::glob(expanded_str)
                .ok()?
                .filter_map(|e| e.ok())
                .collect();
            // Sort by modification time, latest first
            matches.sort_by(|a, b| {
                let ma = a.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                let mb = b.metadata().and_then(|m| m.modified()).unwrap_or(std::time::SystemTime::UNIX_EPOCH);
                mb.cmp(&ma)
            });
            matches.into_iter().next()
        } else {
            Some(expanded)
        }
    }

    /// Get the expanded config path
    #[allow(dead_code)]
    pub fn config_path(&self) -> Option<PathBuf> {
        self.config.as_ref().map(|p| expand_path(p))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_expand_path_tilde() {
        let home = dirs::home_dir().unwrap();
        let expanded = expand_path("~/test");
        assert_eq!(expanded, home.join("test"));
    }

    #[test]
    fn test_parse_minimal_config() {
        let toml_str = r#"
[settings]
default_platform = "launchd"

[[agents]]
name = "rustclaw"
kind = "launchd"
plist = "com.rustclaw.agent"
"#;
        let config: AppConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.agents.len(), 1);
        assert_eq!(config.agents[0].name, "rustclaw");
        assert_eq!(config.agents[0].plist.as_deref(), Some("com.rustclaw.agent"));
    }

    #[test]
    fn test_parse_full_config() {
        let toml_str = r#"
[settings]
default_platform = "launchd"
log_timestamp_format = "%H:%M:%S"
health_check_interval = 60

[[agents]]
name = "rustclaw"
kind = "launchd"
plist = "com.rustclaw.agent"
log_out = "~/.rustclaw/logs/rustclaw.log"
log_err = "~/.rustclaw/logs/rustclaw.err"
config = "~/rustclaw/rustclaw.yaml"
health_endpoint = "http://localhost:8081/api/health"
usage_endpoint = "http://localhost:8081/api/tokens"

[agents.auth]
format = "auth-profiles-json"
path = "~/.rustclaw/auth-profiles.json"
config_field = "auth_token"
config_path = "~/rustclaw/rustclaw.yaml"
reload = "signal:SIGHUP"

[[agents]]
name = "dev-bot"
kind = "process"
command = ["python", "-m", "mybot"]
workdir = "~/projects/mybot"
log_out = "~/projects/mybot/bot.log"

[agents.auth]
format = "env"
env_var = "OPENAI_API_KEY"
reload = "restart"

[monitor]
interval = 60
auto_restart = true

[monitor.alerts]
telegram_bot_token = "bot123:ABC"
telegram_chat_id = "12345"
"#;
        let config: AppConfig = toml::from_str(toml_str).unwrap();
        assert_eq!(config.agents.len(), 2);
        assert_eq!(config.agents[0].name, "rustclaw");
        assert_eq!(config.agents[1].name, "dev-bot");
        assert!(config.agents[0].auth.is_some());
        assert_eq!(
            config.agents[0].auth.as_ref().unwrap().format,
            "auth-profiles-json"
        );
        assert_eq!(
            config.monitor.alerts.telegram_bot_token.as_deref(),
            Some("bot123:ABC")
        );
    }

    #[test]
    fn test_validate_missing_plist() {
        let config = AppConfig {
            settings: Settings::default(),
            agents: vec![AgentConfig {
                name: "test".to_string(),
                kind: "launchd".to_string(),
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
            }],
            monitor: MonitorConfig::default(),
            bot: BotConfig::default(),
        };
        assert!(config.validate().is_err());
    }

    #[test]
    fn test_validate_missing_command() {
        let config = AppConfig {
            settings: Settings::default(),
            agents: vec![AgentConfig {
                name: "test".to_string(),
                kind: "process".to_string(),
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
            }],
            monitor: MonitorConfig::default(),
            bot: BotConfig::default(),
        };
        assert!(config.validate().is_err());
    }
}

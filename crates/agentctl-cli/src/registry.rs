use crate::config::{AgentConfig, AppConfig};
use anyhow::Result;

/// Agent registry: provides lookups and listing over registered agents.
pub struct Registry<'a> {
    config: &'a AppConfig,
}

impl<'a> Registry<'a> {
    pub fn new(config: &'a AppConfig) -> Self {
        Self { config }
    }

    /// Get all agent configs
    pub fn agents(&self) -> &[AgentConfig] {
        &self.config.agents
    }

    /// Lookup agent by name (case-insensitive)
    pub fn find(&self, name: &str) -> Result<&AgentConfig> {
        self.config
            .agents
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(name))
            .ok_or_else(|| {
                let names: Vec<&str> = self.config.agents.iter().map(|a| a.name.as_str()).collect();
                anyhow::anyhow!(
                    "Agent '{}' not found. Registered agents: {}",
                    name,
                    if names.is_empty() {
                        "(none — run `agentctl init`)".to_string()
                    } else {
                        names.join(", ")
                    }
                )
            })
    }

    /// Find all agents that use a given auth provider
    #[allow(dead_code)]
    pub fn agents_with_provider(&self, _provider: &str) -> Vec<&AgentConfig> {
        self.config
            .agents
            .iter()
            .filter(|a| {
                a.auth
                    .as_ref()
                    .map(|auth| {
                        // Check if the agent's auth path or format is relevant
                        // For now, we include all agents with auth configs
                        auth.format == "auth-profiles-json"
                            || auth.format == "env"
                            || auth.format == "yaml-field"
                            || auth.format == "dotenv"
                            || auth.format == "json-field"
                    })
                    .unwrap_or(false)
            })
            .collect()
    }

    /// Find all agents that have auth configurations
    #[allow(dead_code)]
    pub fn agents_with_auth(&self) -> Vec<&AgentConfig> {
        self.config
            .agents
            .iter()
            .filter(|a| a.auth.is_some())
            .collect()
    }

    /// List all registered agent names
    #[allow(dead_code)]
    pub fn names(&self) -> Vec<&str> {
        self.config.agents.iter().map(|a| a.name.as_str()).collect()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::config::{BotConfig, MonitorConfig, Settings};

    fn test_config() -> AppConfig {
        AppConfig {
            settings: Settings::default(),
            agents: vec![
                AgentConfig {
                    name: "rustclaw".to_string(),
                    kind: "launchd".to_string(),
                    plist: Some("com.rustclaw.agent".to_string()),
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
                    auth: Some(crate::config::AgentAuthConfig {
                        format: "auth-profiles-json".to_string(),
                        path: Some("~/.rustclaw/auth-profiles.json".to_string()),
                        config_field: Some("auth_token".to_string()),
                        config_path: Some("~/rustclaw/rustclaw.yaml".to_string()),
                        env_var: None,
                        reload: "signal:SIGHUP".to_string(),
                    }),
                },
                AgentConfig {
                    name: "openclaw".to_string(),
                    kind: "launchd".to_string(),
                    plist: Some("com.openclaw.gateway".to_string()),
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
                },
            ],
            monitor: MonitorConfig::default(),
            bot: BotConfig::default(),
        }
    }

    #[test]
    fn test_find_agent() {
        let config = test_config();
        let reg = Registry::new(&config);
        assert!(reg.find("rustclaw").is_ok());
        assert!(reg.find("RustClaw").is_ok()); // case-insensitive
        assert!(reg.find("nonexistent").is_err());
    }

    #[test]
    fn test_list_agents() {
        let config = test_config();
        let reg = Registry::new(&config);
        assert_eq!(reg.names(), vec!["rustclaw", "openclaw"]);
    }

    #[test]
    fn test_agents_with_auth() {
        let config = test_config();
        let reg = Registry::new(&config);
        let authed = reg.agents_with_auth();
        assert_eq!(authed.len(), 1);
        assert_eq!(authed[0].name, "rustclaw");
    }
}

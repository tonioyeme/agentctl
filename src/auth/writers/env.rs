use super::AuthWriter;
use crate::auth::Credential;
use crate::config::AgentConfig;
use anyhow::Result;

/// Writer that sets an environment variable (for process-based agents)
///
/// Note: This doesn't actually set a persistent env var — it records the
/// desired value. The process platform adapter reads this when starting the agent.
/// For running agents, the plist/unit file must be updated.
pub struct EnvWriter;

impl AuthWriter for EnvWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let env_var = auth
            .env_var
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' env writer requires env_var", agent.name))?;

        let token = credential
            .token
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Credential has no token"))?;

        // Write to a .env file in the agentctl config dir
        let env_file = crate::config::config_dir().join(format!("env/{}.env", agent.name));
        if let Some(parent) = env_file.parent() {
            std::fs::create_dir_all(parent)?;
        }

        // Read existing env file or create new
        let mut env_vars: Vec<(String, String)> = Vec::new();
        if env_file.exists() {
            let content = std::fs::read_to_string(&env_file)?;
            for line in content.lines() {
                let line = line.trim();
                if line.is_empty() || line.starts_with('#') {
                    continue;
                }
                if let Some((key, value)) = line.split_once('=') {
                    if key.trim() != env_var {
                        env_vars.push((key.trim().to_string(), value.trim().to_string()));
                    }
                }
            }
        }

        env_vars.push((env_var.clone(), token.clone()));

        let content: String = env_vars
            .iter()
            .map(|(k, v)| format!("{}={}", k, v))
            .collect::<Vec<_>>()
            .join("\n");

        std::fs::write(&env_file, content + "\n")?;

        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(&env_file, std::fs::Permissions::from_mode(0o600))?;
        }

        Ok(())
    }

    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let env_var = auth
            .env_var
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' env writer requires env_var", agent.name))?;

        let env_file = crate::config::config_dir().join(format!("env/{}.env", agent.name));
        if !env_file.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&env_file)?;
        for line in content.lines() {
            let line = line.trim();
            if let Some((key, value)) = line.split_once('=') {
                if key.trim() == env_var {
                    return Ok(Some(value.trim().to_string()));
                }
            }
        }

        Ok(None)
    }
}

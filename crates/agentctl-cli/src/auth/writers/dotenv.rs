use super::AuthWriter;
use crate::auth::Credential;
use crate::config::{expand_path, AgentConfig};
use anyhow::{Context, Result};

/// Writer that updates a .env file
pub struct DotenvWriter;

impl AuthWriter for DotenvWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let env_var = auth.env_var.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Agent '{}' dotenv writer requires env_var", agent.name)
        })?;

        let dotenv_path = auth
            .path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' dotenv writer requires path", agent.name))?;

        let token = credential
            .token
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Credential has no token"))?;

        let expanded = expand_path(dotenv_path);

        // Read existing .env file
        let mut lines: Vec<String> = if expanded.exists() {
            std::fs::read_to_string(&expanded)
                .with_context(|| format!("Failed to read: {}", expanded.display()))?
                .lines()
                .map(|l| l.to_string())
                .collect()
        } else {
            Vec::new()
        };

        // Update or add the env var
        let prefix = format!("{}=", env_var);
        let mut found = false;

        for line in &mut lines {
            if line.starts_with(&prefix) || line.starts_with(&format!("export {}=", env_var)) {
                *line = format!("{}={}", env_var, token);
                found = true;
                break;
            }
        }

        if !found {
            lines.push(format!("{}={}", env_var, token));
        }

        if let Some(parent) = expanded.parent() {
            std::fs::create_dir_all(parent)?;
        }

        let output = lines.join("\n");
        let output = if output.is_empty() || output.ends_with('\n') {
            output
        } else {
            output + "\n"
        };

        std::fs::write(&expanded, output)
            .with_context(|| format!("Failed to write: {}", expanded.display()))?;

        Ok(())
    }

    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let env_var = auth.env_var.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Agent '{}' dotenv reader requires env_var", agent.name)
        })?;

        let dotenv_path = auth.path.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Agent '{}' dotenv reader requires path", agent.name)
        })?;

        let expanded = expand_path(dotenv_path);
        if !expanded.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&expanded)?;
        let prefix = format!("{}=", env_var);

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with(&prefix) {
                return Ok(Some(trimmed[prefix.len()..].to_string()));
            }
            // Handle `export VAR=value` format
            let export_prefix = format!("export {}=", env_var);
            if trimmed.starts_with(&export_prefix) {
                return Ok(Some(trimmed[export_prefix.len()..].to_string()));
            }
        }

        Ok(None)
    }
}

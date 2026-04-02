use super::AuthWriter;
use crate::auth::Credential;
use crate::config::{expand_path, AgentConfig};
use anyhow::{Context, Result};

/// Writer that updates a specific field in a YAML config file
pub struct YamlFieldWriter;

impl AuthWriter for YamlFieldWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let field = auth
            .config_field
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' yaml-field writer requires config_field", agent.name))?;

        let config_path = auth
            .config_path
            .as_ref()
            .or(agent.config.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' yaml-field writer requires config_path", agent.name))?;

        let token = credential
            .token
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Credential has no token"))?;

        let expanded = expand_path(config_path);
        if !expanded.exists() {
            anyhow::bail!("Config file not found: {}", expanded.display());
        }

        let content = std::fs::read_to_string(&expanded)
            .with_context(|| format!("Failed to read: {}", expanded.display()))?;

        // Simple line-based YAML update (preserves comments and formatting)
        let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
        let field_prefix = format!("{}:", field);
        let mut found = false;

        for line in &mut lines {
            let trimmed = line.trim_start();
            if trimmed.starts_with(&field_prefix) {
                let indent = line.len() - trimmed.len();
                let indent_str: String = line.chars().take(indent).collect();
                *line = format!("{}{} \"{}\"", indent_str, field_prefix, token);
                found = true;
                break;
            }
        }

        if !found {
            lines.push(format!("{}: \"{}\"", field, token));
        }

        let output = lines.join("\n");
        let output = if content.ends_with('\n') {
            output + "\n"
        } else {
            output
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

        let field = auth
            .config_field
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' yaml-field requires config_field", agent.name))?;

        let config_path = auth
            .config_path
            .as_ref()
            .or(agent.config.as_ref())
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' yaml-field requires config_path", agent.name))?;

        let expanded = expand_path(config_path);
        if !expanded.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&expanded)?;
        let field_prefix = format!("{}:", field);

        for line in content.lines() {
            let trimmed = line.trim();
            if trimmed.starts_with(&field_prefix) {
                let value = trimmed[field_prefix.len()..].trim();
                // Remove quotes
                let value = value.trim_matches('"').trim_matches('\'');
                return Ok(Some(value.to_string()));
            }
        }

        Ok(None)
    }
}

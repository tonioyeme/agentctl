use super::AuthWriter;
use crate::auth::Credential;
use crate::config::{expand_path, AgentConfig};
use anyhow::{Context, Result};
use serde_json::Value;

/// Writer that updates a specific field in a JSON config file
pub struct JsonFieldWriter;

impl AuthWriter for JsonFieldWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let field = auth.config_field.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "Agent '{}' json-field writer requires config_field",
                agent.name
            )
        })?;

        let json_path = auth
            .path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' json-field writer requires path", agent.name))?;

        let token = credential
            .token
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Credential has no token"))?;

        let expanded = expand_path(json_path);

        // Read existing JSON or create empty object
        let mut json: Value = if expanded.exists() {
            let content = std::fs::read_to_string(&expanded)
                .with_context(|| format!("Failed to read: {}", expanded.display()))?;
            serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse: {}", expanded.display()))?
        } else {
            serde_json::json!({})
        };

        // Navigate to nested field using dot notation (e.g., "auth.api_key")
        set_nested_field(&mut json, field, token)?;

        // Write back
        let output = serde_json::to_string_pretty(&json)?;

        if let Some(parent) = expanded.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(&expanded, output)
            .with_context(|| format!("Failed to write: {}", expanded.display()))?;

        Ok(())
    }

    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let field = auth.config_field.as_ref().ok_or_else(|| {
            anyhow::anyhow!(
                "Agent '{}' json-field reader requires config_field",
                agent.name
            )
        })?;

        let json_path = auth.path.as_ref().ok_or_else(|| {
            anyhow::anyhow!("Agent '{}' json-field reader requires path", agent.name)
        })?;

        let expanded = expand_path(json_path);
        if !expanded.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&expanded)?;
        let json: Value = serde_json::from_str(&content)?;

        Ok(get_nested_field(&json, field))
    }
}

/// Set a value at a nested field path (dot-separated)
fn set_nested_field(json: &mut Value, field: &str, value: &str) -> Result<()> {
    let parts: Vec<&str> = field.split('.').collect();
    let mut current = json;

    for (i, part) in parts.iter().enumerate() {
        if i == parts.len() - 1 {
            // Last part: set the value
            current[part] = Value::String(value.to_string());
        } else {
            // Navigate or create intermediate objects
            if !current.get(part).is_some_and(|v| v.is_object()) {
                current[part] = serde_json::json!({});
            }
            current = current.get_mut(part).unwrap();
        }
    }

    Ok(())
}

/// Get a value from a nested field path (dot-separated)
#[allow(dead_code)]
fn get_nested_field(json: &Value, field: &str) -> Option<String> {
    let parts: Vec<&str> = field.split('.').collect();
    let mut current = json;

    for part in &parts {
        current = current.get(part)?;
    }

    current.as_str().map(|s| s.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_set_nested_field() {
        let mut json = serde_json::json!({});
        set_nested_field(&mut json, "auth.api_key", "sk-test").unwrap();
        assert_eq!(json["auth"]["api_key"].as_str(), Some("sk-test"));
    }

    #[test]
    fn test_get_nested_field() {
        let json = serde_json::json!({"auth": {"api_key": "sk-test"}});
        assert_eq!(
            get_nested_field(&json, "auth.api_key"),
            Some("sk-test".to_string())
        );
    }

    #[test]
    fn test_set_simple_field() {
        let mut json = serde_json::json!({"existing": "value"});
        set_nested_field(&mut json, "api_key", "sk-test").unwrap();
        assert_eq!(json["api_key"].as_str(), Some("sk-test"));
        assert_eq!(json["existing"].as_str(), Some("value"));
    }
}

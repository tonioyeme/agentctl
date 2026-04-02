use super::AuthWriter;
use crate::auth::Credential;
use crate::config::{expand_path, AgentConfig};
use anyhow::{Context, Result};
use serde_json::Value;

/// Writer for auth-profiles.json format (RustClaw/OpenClaw)
///
/// Format:
/// ```json
/// {
///   "profiles": {
///     "anthropic": {
///       "default": {"token": "sk-..."},
///       "tonitang273": {"token": "sk-..."}
///     }
///   },
///   "order": {
///     "anthropic": ["default", "tonitang273"]
///   },
///   "lastGood": {
///     "anthropic": "default"
///   },
///   "usageStats": { ... }
/// }
/// ```
///
/// Rules:
/// 1. Move selected credential to front of `order[provider]`
/// 2. Update `lastGood[provider]` to selected credential
/// 3. NEVER touch `usageStats` (agents manage those)
/// 4. Preserve all other profiles (only reorder, never delete)
/// 5. Also update `auth_token` field in agent's main YAML config if configured
pub struct AuthProfilesWriter;

impl AuthWriter for AuthProfilesWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let path = auth
            .path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' auth has no path", agent.name))?;

        let expanded_path = expand_path(path);

        // Read existing file or create empty structure
        let mut json: Value = if expanded_path.exists() {
            let content = std::fs::read_to_string(&expanded_path)
                .with_context(|| format!("Failed to read: {}", expanded_path.display()))?;
            serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse: {}", expanded_path.display()))?
        } else {
            serde_json::json!({
                "profiles": {},
                "order": {},
                "lastGood": {},
                "usageStats": {}
            })
        };

        let provider = &credential.provider;

        // Extract profile name from credential (e.g. "anthropic:default" -> "default")
        let profile_name = credential
            .token
            .as_ref()
            .map(|_| {
                // Try to find matching profile name by token
                if let Some(profiles) = json
                    .get("profiles")
                    .and_then(|p| p.get(provider))
                    .and_then(|p| p.as_object())
                {
                    for (name, data) in profiles {
                        let existing_token = data
                            .get("token")
                            .or_else(|| data.get("apiKey"))
                            .and_then(|v| v.as_str());
                        if existing_token == credential.token.as_deref() {
                            return name.clone();
                        }
                    }
                }
                // If not found in profiles, add it
                "default".to_string()
            })
            .unwrap_or_else(|| "default".to_string());

        // Ensure profiles section exists
        if json.get("profiles").is_none() {
            json["profiles"] = serde_json::json!({});
        }
        if json["profiles"].get(provider).is_none() {
            json["profiles"][provider] = serde_json::json!({});
        }

        // Add/update the profile if not already present
        if json["profiles"][provider].get(&profile_name).is_none() {
            let mut profile_data = serde_json::Map::new();
            if let Some(token) = &credential.token {
                profile_data.insert("token".to_string(), Value::String(token.clone()));
            }
            json["profiles"][provider][&profile_name] = Value::Object(profile_data);
        }

        // Update order: move selected profile to front
        if json.get("order").is_none() {
            json["order"] = serde_json::json!({});
        }

        let order = json["order"]
            .as_object_mut()
            .ok_or_else(|| anyhow::anyhow!("order is not an object"))?;

        let mut order_list: Vec<String> = if let Some(existing) = order.get(provider) {
            existing
                .as_array()
                .map(|arr| {
                    arr.iter()
                        .filter_map(|v| v.as_str().map(|s| s.to_string()))
                        .collect()
                })
                .unwrap_or_default()
        } else {
            Vec::new()
        };

        // Remove profile_name from current position and insert at front
        order_list.retain(|n| n != &profile_name);
        order_list.insert(0, profile_name.clone());

        order.insert(
            provider.clone(),
            Value::Array(order_list.into_iter().map(Value::String).collect()),
        );

        // Update lastGood
        if json.get("lastGood").is_none() {
            json["lastGood"] = serde_json::json!({});
        }
        json["lastGood"][provider] = Value::String(profile_name.clone());

        // NOTE: We explicitly do NOT touch usageStats — agents manage those

        // Write back, preserving formatting
        let output = serde_json::to_string_pretty(&json)
            .context("Failed to serialize auth-profiles.json")?;

        if let Some(parent) = expanded_path.parent() {
            std::fs::create_dir_all(parent)?;
        }

        std::fs::write(&expanded_path, output)
            .with_context(|| format!("Failed to write: {}", expanded_path.display()))?;

        // Also update the auth_token field in the agent's main YAML config if configured
        if let (Some(config_field), Some(config_path)) =
            (&auth.config_field, &auth.config_path)
        {
            if let Some(token) = &credential.token {
                update_yaml_field(config_path, config_field, token)?;
            }
        }

        Ok(())
    }

    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>> {
        let auth = agent
            .auth
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

        let path = auth
            .path
            .as_ref()
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' auth has no path", agent.name))?;

        let expanded = expand_path(path);
        if !expanded.exists() {
            return Ok(None);
        }

        let content = std::fs::read_to_string(&expanded)?;
        let json: Value = serde_json::from_str(&content)?;

        // Find the first profile in the order for the first provider
        if let Some(order) = json.get("order").and_then(|o| o.as_object()) {
            for (provider, order_arr) in order {
                if let Some(arr) = order_arr.as_array() {
                    if let Some(first) = arr.first().and_then(|v| v.as_str()) {
                        // Get the token for this profile
                        if let Some(token) = json
                            .get("profiles")
                            .and_then(|p| p.get(provider))
                            .and_then(|p| p.get(first))
                            .and_then(|p| p.get("token").or_else(|| p.get("apiKey")))
                            .and_then(|v| v.as_str())
                        {
                            return Ok(Some(token.to_string()));
                        }
                    }
                }
            }
        }

        Ok(None)
    }
}

/// Update a field in a YAML config file
fn update_yaml_field(path: &str, field: &str, value: &str) -> Result<()> {
    let expanded = expand_path(path);
    if !expanded.exists() {
        return Ok(()); // Skip if file doesn't exist
    }

    let content = std::fs::read_to_string(&expanded)
        .with_context(|| format!("Failed to read YAML: {}", expanded.display()))?;

    // Simple line-based YAML update (preserves comments and formatting)
    let mut lines: Vec<String> = content.lines().map(|l| l.to_string()).collect();
    let field_prefix = format!("{}:", field);
    let mut found = false;

    for line in &mut lines {
        let trimmed = line.trim_start();
        if trimmed.starts_with(&field_prefix) {
            // Preserve indentation
            let indent = line.len() - trimmed.len();
            let indent_str: String = line.chars().take(indent).collect();
            *line = format!("{}{} \"{}\"", indent_str, field_prefix, value);
            found = true;
            break;
        }
    }

    if !found {
        // Append the field at the end
        lines.push(format!("{}: \"{}\"", field, value));
    }

    let output = lines.join("\n");
    std::fs::write(&expanded, if content.ends_with('\n') { output + "\n" } else { output })
        .with_context(|| format!("Failed to write YAML: {}", expanded.display()))?;

    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use tempfile::TempDir;

    #[test]
    fn test_auth_profiles_roundtrip() {
        let dir = TempDir::new().unwrap();
        let auth_path = dir.path().join("auth-profiles.json");

        // Create initial auth-profiles.json
        let initial = serde_json::json!({
            "profiles": {
                "anthropic": {
                    "default": {"token": "sk-ant-1"},
                    "tonitang273": {"token": "sk-ant-2"},
                    "keychain": {"token": "sk-ant-3"}
                }
            },
            "order": {
                "anthropic": ["default", "tonitang273", "keychain"]
            },
            "lastGood": {
                "anthropic": "default"
            },
            "usageStats": {
                "anthropic": {
                    "default": {"lastUsed": 12345, "errorCount": 0},
                    "tonitang273": {"cooldownUntil": 99999, "errorCount": 1}
                }
            }
        });
        std::fs::write(&auth_path, serde_json::to_string_pretty(&initial).unwrap()).unwrap();

        // Create agent config pointing to the file
        let agent = AgentConfig {
            name: "test".to_string(),
            kind: "process".to_string(),
            plist: None,
            unit: None,
            command: Some(vec!["echo".to_string()]),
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
                path: Some(auth_path.to_str().unwrap().to_string()),
                config_field: None,
                config_path: None,
                env_var: None,
                reload: "none".to_string(),
            }),
        };

        // Write credential (switch to tonitang273)
        let credential = crate::auth::Credential {
            provider: "anthropic".to_string(),
            cred_type: "token".to_string(),
            token: Some("sk-ant-2".to_string()),
            keychain_service: None,
        };

        let writer = AuthProfilesWriter;
        writer.write_credential(&agent, &credential).unwrap();

        // Read back and verify
        let content = std::fs::read_to_string(&auth_path).unwrap();
        let json: Value = serde_json::from_str(&content).unwrap();

        // Verify order: tonitang273 should be first
        let order = json["order"]["anthropic"].as_array().unwrap();
        assert_eq!(order[0].as_str().unwrap(), "tonitang273");

        // Verify lastGood updated
        assert_eq!(json["lastGood"]["anthropic"].as_str().unwrap(), "tonitang273");

        // Verify usageStats preserved (CRITICAL)
        assert!(json["usageStats"]["anthropic"]["default"]["lastUsed"].as_u64().is_some());
        assert_eq!(
            json["usageStats"]["anthropic"]["tonitang273"]["cooldownUntil"].as_u64().unwrap(),
            99999
        );

        // Verify all profiles still present
        assert!(json["profiles"]["anthropic"]["default"].is_object());
        assert!(json["profiles"]["anthropic"]["tonitang273"].is_object());
        assert!(json["profiles"]["anthropic"]["keychain"].is_object());
    }

    #[test]
    fn test_auth_profiles_read_current() {
        let dir = TempDir::new().unwrap();
        let auth_path = dir.path().join("auth-profiles.json");

        let json = serde_json::json!({
            "profiles": {
                "anthropic": {
                    "default": {"token": "sk-ant-1"},
                    "other": {"token": "sk-ant-2"}
                }
            },
            "order": {
                "anthropic": ["default", "other"]
            },
            "lastGood": {},
            "usageStats": {}
        });
        std::fs::write(&auth_path, serde_json::to_string_pretty(&json).unwrap()).unwrap();

        let agent = AgentConfig {
            name: "test".to_string(),
            kind: "process".to_string(),
            plist: None,
            unit: None,
            command: Some(vec!["echo".to_string()]),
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
                path: Some(auth_path.to_str().unwrap().to_string()),
                config_field: None,
                config_path: None,
                env_var: None,
                reload: "none".to_string(),
            }),
        };

        let writer = AuthProfilesWriter;
        let current = writer.read_current(&agent).unwrap();
        assert_eq!(current, Some("sk-ant-1".to_string()));
    }

    #[test]
    fn test_update_yaml_field() {
        let dir = TempDir::new().unwrap();
        let yaml_path = dir.path().join("config.yaml");

        std::fs::write(
            &yaml_path,
            "# Config\nauth_token: \"old-token\"\nport: 8080\n",
        )
        .unwrap();

        update_yaml_field(yaml_path.to_str().unwrap(), "auth_token", "new-token").unwrap();

        let content = std::fs::read_to_string(&yaml_path).unwrap();
        assert!(content.contains("auth_token: \"new-token\""));
        assert!(content.contains("port: 8080"));
        assert!(content.contains("# Config"));
    }
}

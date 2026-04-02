use super::{AuthPool, Credential, UsageStats};
use anyhow::{Context, Result};
use std::path::Path;

impl AuthPool {
    /// Load auth pool from disk
    pub fn load(path: &Path) -> Result<Self> {
        if !path.exists() {
            return Ok(Self::default());
        }
        let content = std::fs::read_to_string(path)
            .with_context(|| format!("Failed to read auth pool: {}", path.display()))?;
        let pool: AuthPool = toml::from_str(&content)
            .with_context(|| format!("Failed to parse auth pool: {}", path.display()))?;
        Ok(pool)
    }

    /// Save auth pool to disk
    pub fn save(&self, path: &Path) -> Result<()> {
        if let Some(parent) = path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let content =
            toml::to_string_pretty(self).context("Failed to serialize auth pool to TOML")?;
        std::fs::write(path, &content)
            .with_context(|| format!("Failed to write auth pool: {}", path.display()))?;
        // Set permissions to 600 (contains secrets)
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            std::fs::set_permissions(path, std::fs::Permissions::from_mode(0o600))?;
        }
        Ok(())
    }

    /// Add a credential to the pool
    pub fn add(&mut self, name: &str, credential: Credential) {
        let provider = credential.provider.clone();
        self.pool.insert(name.to_string(), credential);

        // Add to provider order if not present
        let order = self.order.entry(provider.clone()).or_default();
        if !order.contains(&name.to_string()) {
            order.push(name.to_string());
        }

        // Set as default if first credential for this provider
        self.defaults.entry(provider).or_insert_with(|| name.to_string());
    }

    /// Remove a credential from the pool
    #[allow(dead_code)]
    pub fn remove(&mut self, name: &str) -> Result<()> {
        let cred = self.pool.remove(name)
            .ok_or_else(|| anyhow::anyhow!("Credential '{}' not found in pool", name))?;

        // Remove from order
        if let Some(order) = self.order.get_mut(&cred.provider) {
            order.retain(|n| n != name);
        }

        // Remove from defaults if it was the default
        if self.defaults.get(&cred.provider).map(|s| s.as_str()) == Some(name) {
            // Set next in order as default, or remove
            if let Some(order) = self.order.get(&cred.provider) {
                if let Some(next) = order.first() {
                    self.defaults.insert(cred.provider.clone(), next.clone());
                } else {
                    self.defaults.remove(&cred.provider);
                }
            } else {
                self.defaults.remove(&cred.provider);
            }
        }

        // Remove usage stats
        self.usage_stats.remove(name);

        Ok(())
    }

    /// Get a credential by name
    pub fn get(&self, name: &str) -> Option<&Credential> {
        self.pool.get(name)
    }

    /// Get the default credential for a provider
    pub fn get_default(&self, provider: &str) -> Option<(&str, &Credential)> {
        self.defaults
            .get(provider)
            .and_then(|name| self.pool.get(name).map(|c| (name.as_str(), c)))
    }

    /// Set a credential as the default for its provider
    pub fn set_default(&mut self, name: &str) -> Result<()> {
        let cred = self.pool.get(name)
            .ok_or_else(|| anyhow::anyhow!("Credential '{}' not found in pool", name))?;
        let provider = cred.provider.clone();
        self.defaults.insert(provider.clone(), name.to_string());

        // Move to front of order
        if let Some(order) = self.order.get_mut(&provider) {
            order.retain(|n| n != name);
            order.insert(0, name.to_string());
        }

        Ok(())
    }

    /// Get all credentials for a provider
    #[allow(dead_code)]
    pub fn credentials_for_provider(&self, provider: &str) -> Vec<(&str, &Credential)> {
        // Return in order if available
        if let Some(order) = self.order.get(provider) {
            let mut result: Vec<(&str, &Credential)> = Vec::new();
            for name in order {
                if let Some(cred) = self.pool.get(name) {
                    result.push((name.as_str(), cred));
                }
            }
            // Add any credentials not in the order list
            for (name, cred) in &self.pool {
                if cred.provider == provider && !order.contains(name) {
                    result.push((name.as_str(), cred));
                }
            }
            result
        } else {
            self.pool
                .iter()
                .filter(|(_, c)| c.provider == provider)
                .map(|(n, c)| (n.as_str(), c))
                .collect()
        }
    }

    /// List all unique providers
    pub fn providers(&self) -> Vec<String> {
        let mut providers: Vec<String> = self
            .pool
            .values()
            .map(|c| c.provider.clone())
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();
        providers.sort();
        providers
    }

    /// List all credentials (name, credential) pairs
    pub fn all_credentials(&self) -> Vec<(&str, &Credential)> {
        let mut creds: Vec<(&str, &Credential)> =
            self.pool.iter().map(|(n, c)| (n.as_str(), c)).collect();
        creds.sort_by_key(|(n, _)| n.to_string());
        creds
    }

    /// Import credentials from an auth-profiles.json structure
    pub fn import_from_auth_profiles(&mut self, profiles_json: &serde_json::Value) -> Vec<String> {
        let mut imported = Vec::new();

        // Import profiles — flat structure: key = credential name (e.g. "anthropic:tonitang273"),
        // value = credential data with type, provider, token/access/refresh fields
        if let Some(profiles) = profiles_json.get("profiles").and_then(|v| v.as_object()) {
            for (cred_name, profile_data) in profiles {
                // Extract provider from profile data, or from key prefix before ':'
                let provider = profile_data
                    .get("provider")
                    .and_then(|v| v.as_str())
                    .map(|s| s.to_string())
                    .unwrap_or_else(|| {
                        cred_name
                            .split(':')
                            .next()
                            .unwrap_or(cred_name)
                            .to_string()
                    });

                let cred_type = profile_data
                    .get("type")
                    .and_then(|v| v.as_str())
                    .unwrap_or("token")
                    .to_string();

                // For "token" type: get token or apiKey field
                // For "oauth" type: token may be in access field
                let token = if cred_type == "oauth" {
                    profile_data
                        .get("access")
                        .or_else(|| profile_data.get("token"))
                        .and_then(|v| v.as_str())
                        .filter(|s| *s != "keychain")
                        .map(|s| s.to_string())
                } else {
                    profile_data
                        .get("token")
                        .or_else(|| profile_data.get("apiKey"))
                        .and_then(|v| v.as_str())
                        .map(|s| s.to_string())
                };

                let keychain_service = if cred_type == "oauth" {
                    profile_data
                        .get("access")
                        .and_then(|v| v.as_str())
                        .filter(|s| *s == "keychain")
                        .map(|_| format!("auth-profiles:{}", cred_name))
                } else {
                    None
                };

                let cred = Credential {
                    provider: provider.clone(),
                    cred_type,
                    token,
                    keychain_service,
                };

                self.pool.insert(cred_name.clone(), cred);
                imported.push(cred_name.clone());
            }
        }

        // Import order — keys are provider names, values are arrays of already-full credential names
        if let Some(order) = profiles_json.get("order").and_then(|v| v.as_object()) {
            for (provider, order_arr) in order {
                if let Some(arr) = order_arr.as_array() {
                    let names: Vec<String> = arr
                        .iter()
                        .filter_map(|v| v.as_str())
                        .map(|name| name.to_string())
                        .collect();
                    self.order.insert(provider.clone(), names);
                }
            }
        }

        // Import lastGood as defaults
        if let Some(last_good) = profiles_json.get("lastGood").and_then(|v| v.as_object()) {
            for (provider, name) in last_good {
                if let Some(name_str) = name.as_str() {
                    // If value already contains ':', it's a full credential name
                    let full_name = if name_str.contains(':') {
                        name_str.to_string()
                    } else {
                        format!("{}:{}", provider, name_str)
                    };
                    self.defaults.insert(provider.clone(), full_name);
                }
            }
        }

        // Import usageStats — keys are already full credential names like "anthropic:keychain"
        if let Some(usage) = profiles_json.get("usageStats").and_then(|v| v.as_object()) {
            for (cred_name, stats) in usage {
                let usage_stat = UsageStats {
                    last_used: stats.get("lastUsed").and_then(|v| v.as_u64()),
                    error_count: stats
                        .get("errorCount")
                        .and_then(|v| v.as_u64())
                        .map(|v| v as u32),
                    cooldown_until: stats.get("cooldownUntil").and_then(|v| v.as_u64()),
                };
                self.usage_stats.insert(cred_name.clone(), usage_stat);
            }
        }

        // Ensure defaults are set for providers without lastGood
        for provider in self.providers() {
            if !self.defaults.contains_key(&provider) {
                if let Some(order) = self.order.get(&provider) {
                    if let Some(first) = order.first() {
                        self.defaults.insert(provider, first.clone());
                    }
                }
            }
        }

        imported
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_add_credential() {
        let mut pool = AuthPool::default();
        pool.add(
            "anthropic:default",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-ant-test".to_string()),
                keychain_service: None,
            },
        );

        assert!(pool.get("anthropic:default").is_some());
        assert_eq!(
            pool.defaults.get("anthropic").map(|s| s.as_str()),
            Some("anthropic:default")
        );
        assert!(pool
            .order
            .get("anthropic")
            .unwrap()
            .contains(&"anthropic:default".to_string()));
    }

    #[test]
    fn test_remove_credential() {
        let mut pool = AuthPool::default();
        pool.add(
            "anthropic:a",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-a".to_string()),
                keychain_service: None,
            },
        );
        pool.add(
            "anthropic:b",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-b".to_string()),
                keychain_service: None,
            },
        );

        pool.remove("anthropic:a").unwrap();
        assert!(pool.get("anthropic:a").is_none());
        // Default should switch to 'b'
        assert_eq!(
            pool.defaults.get("anthropic").map(|s| s.as_str()),
            Some("anthropic:b")
        );
    }

    #[test]
    fn test_set_default() {
        let mut pool = AuthPool::default();
        pool.add(
            "anthropic:a",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-a".to_string()),
                keychain_service: None,
            },
        );
        pool.add(
            "anthropic:b",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-b".to_string()),
                keychain_service: None,
            },
        );

        pool.set_default("anthropic:b").unwrap();
        assert_eq!(
            pool.defaults.get("anthropic").map(|s| s.as_str()),
            Some("anthropic:b")
        );
        // Should be first in order
        assert_eq!(
            pool.order.get("anthropic").unwrap().first().map(|s| s.as_str()),
            Some("anthropic:b")
        );
    }

    #[test]
    fn test_import_auth_profiles() {
        // Test with the real flat format from auth-profiles.json
        let json = serde_json::json!({
            "profiles": {
                "anthropic:default": {
                    "type": "token",
                    "provider": "anthropic",
                    "token": "sk-ant-1"
                },
                "anthropic:tonitang273": {
                    "type": "token",
                    "provider": "anthropic",
                    "token": "sk-ant-2"
                }
            },
            "order": {
                "anthropic": ["anthropic:default", "anthropic:tonitang273"]
            },
            "lastGood": {
                "anthropic": "anthropic:default"
            },
            "usageStats": {
                "anthropic:default": {"lastUsed": 12345, "errorCount": 0}
            }
        });

        let mut pool = AuthPool::default();
        let imported = pool.import_from_auth_profiles(&json);

        assert_eq!(imported.len(), 2);
        assert!(pool.get("anthropic:default").is_some());
        assert!(pool.get("anthropic:tonitang273").is_some());
        assert_eq!(
            pool.defaults.get("anthropic").map(|s| s.as_str()),
            Some("anthropic:default")
        );
        assert!(pool.usage_stats.contains_key("anthropic:default"));

        // Verify order was imported correctly (already full names)
        let order = pool.order.get("anthropic").unwrap();
        assert_eq!(order[0], "anthropic:default");
        assert_eq!(order[1], "anthropic:tonitang273");

        // Verify credential details
        let cred = pool.get("anthropic:tonitang273").unwrap();
        assert_eq!(cred.provider, "anthropic");
        assert_eq!(cred.cred_type, "token");
        assert_eq!(cred.token, Some("sk-ant-2".to_string()));
    }

    #[test]
    fn test_import_auth_profiles_oauth() {
        // Test OAuth credentials with keychain access
        let json = serde_json::json!({
            "profiles": {
                "anthropic:keychain": {
                    "type": "oauth",
                    "provider": "anthropic",
                    "access": "keychain",
                    "refresh": "keychain",
                    "expires": 9999999999999u64
                },
                "anthropic:token1": {
                    "type": "token",
                    "provider": "anthropic",
                    "token": "sk-ant-abc"
                }
            },
            "order": {
                "anthropic": ["anthropic:keychain", "anthropic:token1"]
            },
            "lastGood": {
                "anthropic": "anthropic:keychain"
            },
            "usageStats": {
                "anthropic:keychain": {"lastUsed": 1775000762123u64, "errorCount": 1, "cooldownUntil": 1775000800000u64}
            }
        });

        let mut pool = AuthPool::default();
        let imported = pool.import_from_auth_profiles(&json);

        assert_eq!(imported.len(), 2);

        // OAuth credential with keychain should have keychain_service set, no raw token
        let oauth_cred = pool.get("anthropic:keychain").unwrap();
        assert_eq!(oauth_cred.cred_type, "oauth");
        assert_eq!(oauth_cred.provider, "anthropic");
        assert!(oauth_cred.token.is_none()); // "keychain" is not a real token
        assert!(oauth_cred.keychain_service.is_some());

        // Usage stats imported correctly with flat keys
        let stats = pool.usage_stats.get("anthropic:keychain").unwrap();
        assert_eq!(stats.last_used, Some(1775000762123));
        assert_eq!(stats.error_count, Some(1));
        assert_eq!(stats.cooldown_until, Some(1775000800000));
    }

    #[test]
    fn test_roundtrip_toml() {
        let mut pool = AuthPool::default();
        pool.add(
            "anthropic:default",
            Credential {
                provider: "anthropic".to_string(),
                cred_type: "token".to_string(),
                token: Some("sk-ant-test".to_string()),
                keychain_service: None,
            },
        );

        let toml_str = toml::to_string_pretty(&pool).unwrap();
        let loaded: AuthPool = toml::from_str(&toml_str).unwrap();
        assert!(loaded.get("anthropic:default").is_some());
    }
}

use super::writers;
use super::AuthPool;
use crate::config::{expand_path, AgentConfig, AppConfig};
use anyhow::{Context, Result};
use std::path::Path;

/// Sync pool credentials to all relevant agent configs
pub fn sync_to_agents(
    config: &AppConfig,
    pool: &AuthPool,
    credential_name: Option<&str>,
) -> Result<Vec<SyncResult>> {
    let mut results = Vec::new();

    for agent in &config.agents {
        let auth = match &agent.auth {
            Some(a) => a,
            None => continue,
        };

        // Determine which credential to sync
        let (_cred_name, credential) = if let Some(name) = credential_name {
            let cred = pool
                .get(name)
                .ok_or_else(|| anyhow::anyhow!("Credential '{}' not found", name))?;
            (name.to_string(), cred)
        } else {
            // Try to find the default credential that matches this agent's auth format
            // Use the provider from the credential name format "provider:name"
            let mut found = None;
            for provider in pool.providers() {
                if let Some((name, cred)) = pool.get_default(&provider) {
                    found = Some((name.to_string(), cred));
                    break;
                }
            }
            match found {
                Some((name, cred)) => (name, cred),
                None => {
                    results.push(SyncResult {
                        agent_name: agent.name.clone(),
                        success: false,
                        error: Some("No default credential found".to_string()),
                    });
                    continue;
                }
            }
        };

        // Get the appropriate writer
        let writer = writers::create_writer(&auth.format)?;

        // Write credential to agent's config
        match writer.write_credential(agent, credential) {
            Ok(()) => {
                // Handle reload
                if let Err(e) = reload_agent(agent, config) {
                    results.push(SyncResult {
                        agent_name: agent.name.clone(),
                        success: true,
                        error: Some(format!("Written but reload failed: {}", e)),
                    });
                } else {
                    results.push(SyncResult {
                        agent_name: agent.name.clone(),
                        success: true,
                        error: None,
                    });
                }
            }
            Err(e) => {
                results.push(SyncResult {
                    agent_name: agent.name.clone(),
                    success: false,
                    error: Some(format!("Write failed: {}", e)),
                });
            }
        }
    }

    Ok(results)
}

/// Import credentials from an agent's auth config into the pool
#[allow(dead_code)]
pub fn import_from_agent(agent: &AgentConfig, pool: &mut AuthPool) -> Result<Vec<String>> {
    let auth = agent
        .auth
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no auth config", agent.name))?;

    match auth.format.as_str() {
        "auth-profiles-json" => {
            let path = auth
                .path
                .as_ref()
                .ok_or_else(|| anyhow::anyhow!("Agent '{}' auth has no path", agent.name))?;
            let expanded = expand_path(path);
            let content = std::fs::read_to_string(&expanded)
                .with_context(|| format!("Failed to read: {}", expanded.display()))?;
            let json: serde_json::Value = serde_json::from_str(&content)
                .with_context(|| format!("Failed to parse JSON: {}", expanded.display()))?;
            let imported = pool.import_from_auth_profiles(&json);
            Ok(imported)
        }
        _ => {
            anyhow::bail!(
                "Import not supported for auth format '{}' on agent '{}'",
                auth.format,
                agent.name
            );
        }
    }
}

/// Import from a raw auth-profiles.json path
pub fn import_from_path(path: &Path, pool: &mut AuthPool) -> Result<Vec<String>> {
    let content = std::fs::read_to_string(path)
        .with_context(|| format!("Failed to read: {}", path.display()))?;
    let json: serde_json::Value = serde_json::from_str(&content)
        .with_context(|| format!("Failed to parse JSON: {}", path.display()))?;
    let imported = pool.import_from_auth_profiles(&json);
    Ok(imported)
}

/// Reload an agent after config change
fn reload_agent(agent: &AgentConfig, _config: &AppConfig) -> Result<()> {
    let auth = match &agent.auth {
        Some(a) => a,
        None => return Ok(()),
    };

    match auth.reload.as_str() {
        "none" => Ok(()),
        "restart" => {
            let platform = crate::platform::create_platform(&agent.kind)?;
            platform.restart(agent)
        }
        signal_spec if signal_spec.starts_with("signal:") => {
            let sig_name = signal_spec
                .strip_prefix("signal:")
                .ok_or_else(|| anyhow::anyhow!("Invalid signal spec: {}", signal_spec))?;

            let platform = crate::platform::create_platform(&agent.kind)?;
            if let Some(pid) = platform.pid(agent)? {
                let signal = match sig_name {
                    "SIGHUP" => nix::sys::signal::Signal::SIGHUP,
                    "SIGUSR1" => nix::sys::signal::Signal::SIGUSR1,
                    "SIGUSR2" => nix::sys::signal::Signal::SIGUSR2,
                    _ => anyhow::bail!("Unsupported signal: {}", sig_name),
                };
                nix::sys::signal::kill(nix::unistd::Pid::from_raw(pid as i32), signal)
                    .with_context(|| {
                        format!("Failed to send {} to PID {}", sig_name, pid)
                    })?;
                Ok(())
            } else {
                anyhow::bail!("Agent '{}' is not running, cannot send signal", agent.name)
            }
        }
        other => anyhow::bail!("Unknown reload method: '{}'", other),
    }
}

#[derive(Debug, Clone)]
pub struct SyncResult {
    pub agent_name: String,
    pub success: bool,
    pub error: Option<String>,
}

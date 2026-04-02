//! Claude Messages API client with OAuth, stealth headers, and automatic token rotation.

use crate::pool::AuthPool;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::sync::{Arc, Mutex};

/// Claude Messages API client.
pub struct Client {
    http: reqwest::Client,
    pool: Option<Arc<Mutex<AuthPool>>>,
    current_credential: Arc<Mutex<Option<String>>>,
    base_url: String,
}

impl std::fmt::Debug for Client {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Client")
            .field("base_url", &self.base_url)
            .finish_non_exhaustive()
    }
}

/// Claude API message.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Message {
    pub role: String,
    pub content: String,
}

impl Message {
    pub fn user(content: impl Into<String>) -> Self {
        Self {
            role: "user".to_string(),
            content: content.into(),
        }
    }

    pub fn assistant(content: impl Into<String>) -> Self {
        Self {
            role: "assistant".to_string(),
            content: content.into(),
        }
    }
}

/// Claude API request body.
#[derive(Debug, Serialize)]
struct MessagesRequest<'a> {
    model: &'a str,
    messages: &'a [Message],
    max_tokens: u32,
    #[serde(skip_serializing_if = "Option::is_none")]
    system: Option<&'a str>,
}

/// Claude API response.
#[derive(Debug, Deserialize)]
pub struct MessagesResponse {
    pub id: String,
    #[serde(rename = "type")]
    pub response_type: String,
    pub role: String,
    pub content: Vec<ContentBlock>,
    pub model: String,
    pub stop_reason: Option<String>,
    pub usage: Usage,
}

#[derive(Debug, Deserialize)]
pub struct ContentBlock {
    #[serde(rename = "type")]
    pub block_type: String,
    #[serde(default)]
    pub text: String,
}

#[derive(Debug, Deserialize)]
pub struct Usage {
    pub input_tokens: u32,
    pub output_tokens: u32,
}

impl Client {
    /// Create a new client with a single token (no pool/rotation).
    #[allow(dead_code)]
    pub fn with_token(_token: impl Into<String>) -> Self {
        Self {
            http: Self::build_http_client(),
            pool: None,
            current_credential: Arc::new(Mutex::new(None)),
            base_url: "https://api.anthropic.com".to_string(),
        }
    }

    /// Create a client builder.
    pub fn builder() -> ClientBuilder {
        ClientBuilder::new()
    }

    fn build_http_client() -> reqwest::Client {
        reqwest::Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("Failed to build HTTP client")
    }

    /// Send a Messages API request.
    pub async fn message(
        &self,
        model: &str,
        messages: &[Message],
        max_tokens: u32,
    ) -> Result<MessagesResponse> {
        self.message_with_system(model, messages, max_tokens, None)
            .await
    }

    /// Send a Messages API request with system prompt.
    pub async fn message_with_system(
        &self,
        model: &str,
        messages: &[Message],
        max_tokens: u32,
        system: Option<&str>,
    ) -> Result<MessagesResponse> {
        let body = MessagesRequest {
            model,
            messages,
            max_tokens,
            system,
        };

        let mut attempts = 0;
        let max_attempts = if self.pool.is_some() { 3 } else { 1 };

        loop {
            attempts += 1;
            let (token, cred_name) = self.get_current_token()?;

            let response = self
                .http
                .post(format!("{}/v1/messages", self.base_url))
                .header("x-api-key", &token)
                .header("anthropic-version", "2023-06-01")
                .header("content-type", "application/json")
                // Stealth headers (from Pi-AI SDK)
                .header("anthropic-beta", "claude-code-20250219,oauth-2025-04-20")
                .header("user-agent", "claude-cli/2.1.39 (external, cli)")
                .header("x-app", "cli")
                .header("anthropic-dangerous-direct-browser-access", "true")
                .json(&body)
                .send()
                .await
                .context("Failed to send request to Claude API")?;

            let status = response.status();

            if status.is_success() {
                // Success — record usage and return
                if let Some(ref pool) = self.pool {
                    if let Some(ref name) = cred_name {
                        pool.lock().unwrap().record_usage(name, true);
                    }
                }
                let result: MessagesResponse = response
                    .json()
                    .await
                    .context("Failed to parse Claude API response")?;
                return Ok(result);
            } else if status.as_u16() == 429 {
                // Rate limit — record failure and rotate
                tracing::warn!(
                    credential = cred_name.as_deref().unwrap_or("<unknown>"),
                    "Claude API 429 rate limit, rotating credential"
                );

                if let Some(ref pool) = self.pool {
                    let mut pool_guard = pool.lock().unwrap();
                    if let Some(ref name) = cred_name {
                        pool_guard.record_usage(name, false);

                        // Try to get next credential
                        if let Some((next_name, _next_cred)) =
                            pool_guard.next_credential("anthropic", name)
                        {
                            tracing::info!(next = next_name, "Rotating to next credential");
                            *self.current_credential.lock().unwrap() =
                                Some(next_name.to_string());
                            if attempts < max_attempts {
                                continue;
                            }
                        }
                    }
                }

                // Out of credentials or retries
                anyhow::bail!("Claude API rate limit (429) and no more credentials to rotate");
            } else {
                // Other error
                let error_text = response
                    .text()
                    .await
                    .unwrap_or_else(|_| "<failed to read error>".to_string());
                anyhow::bail!("Claude API error {}: {}", status, error_text);
            }
        }
    }

    fn get_current_token(&self) -> Result<(String, Option<String>)> {
        if let Some(ref pool) = self.pool {
            let pool_guard = pool.lock().unwrap();

            // If current_credential is set, use it
            let current_lock = self.current_credential.lock().unwrap();
            if let Some(ref name) = *current_lock {
                if let Some(cred) = pool_guard.get(name) {
                    let token = cred
                        .resolved_token()
                        .ok_or_else(|| anyhow::anyhow!("Credential '{}' has no token", name))?
                        .to_string();
                    return Ok((token, Some(name.clone())));
                }
            }
            drop(current_lock);

            // Otherwise, get default
            if let Some((name, cred)) = pool_guard.get_default("anthropic") {
                let token = cred
                    .resolved_token()
                    .ok_or_else(|| anyhow::anyhow!("Credential '{}' has no token", name))?
                    .to_string();
                *self.current_credential.lock().unwrap() = Some(name.to_string());
                return Ok((token, Some(name.to_string())));
            }

            anyhow::bail!("No anthropic credentials in pool");
        } else {
            // No pool — must have been constructed with with_token (not currently implemented)
            anyhow::bail!("No pool configured and with_token not yet implemented");
        }
    }
}

/// Builder for Claude client.
pub struct ClientBuilder {
    pool: Option<Arc<Mutex<AuthPool>>>,
    base_url: Option<String>,
}

impl ClientBuilder {
    pub fn new() -> Self {
        Self {
            pool: None,
            base_url: None,
        }
    }

    /// Use an auth pool for automatic token rotation.
    pub fn pool(mut self, pool: &AuthPool) -> Self {
        self.pool = Some(Arc::new(Mutex::new(pool.clone())));
        self
    }

    /// Set a custom base URL (e.g., for proxies).
    #[allow(dead_code)]
    pub fn base_url(mut self, url: impl Into<String>) -> Self {
        self.base_url = Some(url.into());
        self
    }

    /// Build the client.
    pub fn build(self) -> Result<Client> {
        let pool = self
            .pool
            .ok_or_else(|| anyhow::anyhow!("Pool is required (use .pool())"))?;

        Ok(Client {
            http: Client::build_http_client(),
            pool: Some(pool),
            current_credential: Arc::new(Mutex::new(None)),
            base_url: self
                .base_url
                .unwrap_or_else(|| "https://api.anthropic.com".to_string()),
        })
    }
}

impl Default for ClientBuilder {
    fn default() -> Self {
        Self::new()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_message_construction() {
        let msg = Message::user("Hello!");
        assert_eq!(msg.role, "user");
        assert_eq!(msg.content, "Hello!");

        let msg = Message::assistant("Hi there");
        assert_eq!(msg.role, "assistant");
    }

    #[tokio::test]
    async fn test_client_requires_pool() {
        let result = Client::builder().build();
        assert!(result.is_err());
        assert!(result.unwrap_err().to_string().contains("Pool is required"));
    }
}

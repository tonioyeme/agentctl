pub mod pool;
pub mod sync;
pub mod test;
pub mod writers;

use serde::{Deserialize, Serialize};
use std::collections::HashMap;

/// A credential in the auth pool
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Credential {
    pub provider: String,
    #[serde(rename = "type")]
    pub cred_type: String,
    #[serde(default)]
    pub token: Option<String>,
    #[serde(default)]
    pub keychain_service: Option<String>,
}

/// Usage statistics for a credential
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct UsageStats {
    #[serde(default)]
    pub last_used: Option<u64>,
    #[serde(default)]
    pub error_count: Option<u32>,
    #[serde(default)]
    pub cooldown_until: Option<u64>,
}

/// The complete auth pool (serialized to ~/.agentctl/auth.toml)
#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AuthPool {
    #[serde(default)]
    pub pool: HashMap<String, Credential>,
    #[serde(default)]
    pub defaults: HashMap<String, String>,
    #[serde(default)]
    pub order: HashMap<String, Vec<String>>,
    #[serde(default)]
    pub usage_stats: HashMap<String, UsageStats>,
}

/// Result of testing a credential against an API
#[derive(Debug, Clone, Serialize)]
pub struct TestResult {
    pub credential_name: String,
    pub provider: String,
    pub success: bool,
    pub status_code: Option<u16>,
    pub error: Option<String>,
    pub latency_ms: u64,
}

//! agentctl-auth — Unified auth pool and LLM API client.
//!
//! Provides:
//! - **AuthPool**: credential management (load/save/add/remove/import from auth-profiles.json)
//! - **Credential testing**: validate API keys against provider endpoints
//! - **Claude client**: Messages API with OAuth stealth headers, token rotation on 429
//!
//! # Quick Start
//!
//! ```no_run
//! use agentctl_auth::{AuthPool, claude};
//!
//! # async fn example() -> anyhow::Result<()> {
//! // Load auth pool
//! let pool = AuthPool::load(&std::path::PathBuf::from("~/.agentctl/auth.toml"))?;
//!
//! // Get default Anthropic credential
//! let (name, cred) = pool.get_default("anthropic").unwrap();
//!
//! // Build a Claude client with token rotation
//! let client = claude::ClientBuilder::new()
//!     .pool(&pool)
//!     .build()?;
//!
//! let response = client.message(
//!     "claude-sonnet-4-20250514",
//!     &[claude::Message::user("Hello!")],
//!     4096,
//! ).await?;
//!
//! println!("Tokens used: {}", response.usage.input_tokens + response.usage.output_tokens);
//! # Ok(())
//! # }
//! ```

pub mod pool;
pub mod credential;
pub mod test_credential;
pub mod claude;
mod import;

pub use credential::{Credential, UsageStats, TestResult};
pub use pool::AuthPool;
pub use test_credential::{test_credential, test_all};

// Re-export key claude types for convenience
pub use claude::{
    Client as ClaudeClient,
    Tool, ToolHandler, ToolOutput, AgentLoopResult,
    Message, ContentBlock, ToolResultBlock,
};

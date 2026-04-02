pub mod auth_profiles;
pub mod dotenv;
pub mod env;
pub mod json_field;
pub mod yaml_field;

use crate::auth::Credential;
use crate::config::AgentConfig;
use anyhow::Result;

/// Trait for writing credentials to different agent config formats
pub trait AuthWriter {
    /// Write a credential to the agent's config
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()>;
    /// Read the current credential from the agent's config
    #[allow(dead_code)]
    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>>;
}

/// Create an AuthWriter for the given format
pub fn create_writer(format: &str) -> Result<Box<dyn AuthWriter>> {
    match format {
        "auth-profiles-json" => Ok(Box::new(auth_profiles::AuthProfilesWriter)),
        "yaml-field" => Ok(Box::new(yaml_field::YamlFieldWriter)),
        "env" => Ok(Box::new(env::EnvWriter)),
        "dotenv" => Ok(Box::new(dotenv::DotenvWriter)),
        "json-field" => Ok(Box::new(json_field::JsonFieldWriter)),
        other => anyhow::bail!("Unknown auth format: '{}'", other),
    }
}

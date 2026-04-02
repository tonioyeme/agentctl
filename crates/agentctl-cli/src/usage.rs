use crate::config::AgentConfig;
use anyhow::Result;
use serde::Serialize;

/// Token usage data for an agent
#[derive(Debug, Clone, Serialize)]
pub struct UsageData {
    pub agent_name: String,
    pub requests: u64,
    pub input_tokens: u64,
    pub output_tokens: u64,
    pub cost_estimate: f64,
}

/// Fetch usage data from an agent's usage endpoint
pub async fn fetch_usage(agent: &AgentConfig) -> Result<UsageData> {
    let endpoint = agent
        .usage_endpoint
        .as_ref()
        .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no usage_endpoint configured", agent.name))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;

    let response = client.get(endpoint).send().await?;

    if !response.status().is_success() {
        anyhow::bail!(
            "Usage endpoint returned HTTP {} for agent '{}'",
            response.status().as_u16(),
            agent.name
        );
    }

    let json: serde_json::Value = response.json().await?;

    // Parse the response — supports common formats
    let requests = json
        .get("requests")
        .or_else(|| json.get("total_requests"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let input_tokens = json
        .get("input_tokens")
        .or_else(|| json.get("prompt_tokens"))
        .or_else(|| json.get("inputTokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    let output_tokens = json
        .get("output_tokens")
        .or_else(|| json.get("completion_tokens"))
        .or_else(|| json.get("outputTokens"))
        .and_then(|v| v.as_u64())
        .unwrap_or(0);

    // Cost estimation: rough pricing for Claude Sonnet
    // Input: $3/MTok, Output: $15/MTok
    let cost_estimate = (input_tokens as f64 * 3.0 / 1_000_000.0)
        + (output_tokens as f64 * 15.0 / 1_000_000.0);

    Ok(UsageData {
        agent_name: agent.name.clone(),
        requests,
        input_tokens,
        output_tokens,
        cost_estimate,
    })
}

/// Fetch usage for all agents that have usage endpoints
pub async fn fetch_all_usage(agents: &[AgentConfig]) -> Vec<UsageData> {
    let mut results = Vec::new();

    for agent in agents {
        if agent.usage_endpoint.is_none() {
            continue;
        }
        match fetch_usage(agent).await {
            Ok(data) => results.push(data),
            Err(e) => {
                results.push(UsageData {
                    agent_name: agent.name.clone(),
                    requests: 0,
                    input_tokens: 0,
                    output_tokens: 0,
                    cost_estimate: 0.0,
                });
                eprintln!("Warning: Failed to fetch usage for {}: {}", agent.name, e);
            }
        }
    }

    results
}

/// Format token counts with commas
pub fn format_tokens(n: u64) -> String {
    let s = n.to_string();
    let mut result = String::new();
    for (i, c) in s.chars().rev().enumerate() {
        if i > 0 && i % 3 == 0 {
            result.push(',');
        }
        result.push(c);
    }
    result.chars().rev().collect()
}

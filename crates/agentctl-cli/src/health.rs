use crate::config::AgentConfig;
use crate::platform;
use serde::Serialize;

/// Health check result for an agent
#[derive(Debug, Clone, Serialize)]
pub struct HealthResult {
    pub agent_name: String,
    pub process_alive: bool,
    pub pid: Option<u32>,
    pub endpoint_ok: Option<bool>,
    pub endpoint_status: Option<u16>,
    pub endpoint_latency_ms: Option<u64>,
    pub error: Option<String>,
}

/// Check health of a single agent
pub async fn check_health(agent: &AgentConfig) -> HealthResult {
    let platform = match platform::create_platform(&agent.kind) {
        Ok(p) => p,
        Err(e) => {
            return HealthResult {
                agent_name: agent.name.clone(),
                process_alive: false,
                pid: None,
                endpoint_ok: None,
                endpoint_status: None,
                endpoint_latency_ms: None,
                error: Some(format!("Platform error: {}", e)),
            };
        }
    };

    // Check if process is alive
    let pid = platform.pid(agent).unwrap_or(None);
    let process_alive = pid.is_some();

    // Check HTTP health endpoint if configured
    let (endpoint_ok, endpoint_status, endpoint_latency_ms) =
        if let Some(endpoint) = &agent.health_endpoint {
            check_endpoint(endpoint).await
        } else {
            (None, None, None)
        };

    HealthResult {
        agent_name: agent.name.clone(),
        process_alive,
        pid,
        endpoint_ok,
        endpoint_status,
        endpoint_latency_ms,
        error: None,
    }
}

/// Check an HTTP health endpoint
async fn check_endpoint(url: &str) -> (Option<bool>, Option<u16>, Option<u64>) {
    let start = std::time::Instant::now();

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build();

    let client = match client {
        Ok(c) => c,
        Err(_) => return (Some(false), None, None),
    };

    match client.get(url).send().await {
        Ok(response) => {
            let status = response.status().as_u16();
            let latency = start.elapsed().as_millis() as u64;
            let ok = (200..400).contains(&status);
            (Some(ok), Some(status), Some(latency))
        }
        Err(_) => {
            let latency = start.elapsed().as_millis() as u64;
            (Some(false), None, Some(latency))
        }
    }
}

/// Check health of all agents
pub async fn check_all_health(agents: &[AgentConfig]) -> Vec<HealthResult> {
    let mut results = Vec::new();
    for agent in agents {
        let result = check_health(agent).await;
        results.push(result);
    }
    results
}

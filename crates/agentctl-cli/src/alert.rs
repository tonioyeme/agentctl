use crate::config::AlertConfig;
use anyhow::Result;
use std::collections::HashMap;
use std::time::Instant;

/// An alert event
#[derive(Debug, Clone)]
pub struct Alert {
    pub agent_name: String,
    pub alert_type: AlertType,
    pub message: String,
}

/// Types of alerts
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
#[allow(dead_code)]
pub enum AlertType {
    AgentDown,
    HealthCheckFailed,
    AuthFailing,
    UsageSpike,
    Recovered,
    AutoRestarted,
}

impl std::fmt::Display for AlertType {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            AlertType::AgentDown => write!(f, "agent_down"),
            AlertType::HealthCheckFailed => write!(f, "health_check_failed"),
            AlertType::AuthFailing => write!(f, "auth_failing"),
            AlertType::UsageSpike => write!(f, "usage_spike"),
            AlertType::Recovered => write!(f, "recovered"),
            AlertType::AutoRestarted => write!(f, "auto_restarted"),
        }
    }
}

impl Alert {
    /// Format alert as emoji-prefixed message
    pub fn formatted(&self) -> String {
        let emoji = match self.alert_type {
            AlertType::AgentDown => "🔴",
            AlertType::HealthCheckFailed => "🔴",
            AlertType::AuthFailing => "⚠️",
            AlertType::UsageSpike => "⚠️",
            AlertType::Recovered => "✅",
            AlertType::AutoRestarted => "ℹ️",
        };
        format!("{} {}", emoji, self.message)
    }
}

/// Alert throttle state — suppresses duplicate alerts
pub struct AlertThrottle {
    /// Map of (agent_name, alert_type) -> last alert time
    last_sent: HashMap<(String, String), Instant>,
    /// Suppress duration in seconds
    suppress_seconds: u64,
}

impl AlertThrottle {
    pub fn new(suppress_seconds: u64) -> Self {
        Self {
            last_sent: HashMap::new(),
            suppress_seconds,
        }
    }

    /// Check if an alert should be sent (not throttled)
    pub fn should_send(&mut self, alert: &Alert) -> bool {
        let key = (alert.agent_name.clone(), alert.alert_type.to_string());
        if let Some(last) = self.last_sent.get(&key) {
            if last.elapsed().as_secs() < self.suppress_seconds {
                return false;
            }
        }
        self.last_sent.insert(key, Instant::now());
        true
    }

    /// Clear throttle for an agent (e.g., on recovery)
    pub fn clear(&mut self, agent_name: &str) {
        self.last_sent
            .retain(|(name, _), _| name != agent_name);
    }
}

/// Route an alert to all configured channels
pub async fn send_alert(alert: &Alert, config: &AlertConfig) -> Result<()> {
    // Always print to stdout
    println!("{}", alert.formatted());

    // Send to Telegram if configured
    if let (Some(token), Some(chat_id)) = (&config.telegram_bot_token, &config.telegram_chat_id) {
        if let Err(e) = send_telegram(token, chat_id, &alert.formatted()).await {
            eprintln!("Telegram alert failed: {}", e);
        }
    }

    // Write to log file if configured
    if let Some(log_path) = &config.log_file {
        if let Err(e) = write_alert_log(log_path, alert) {
            eprintln!("Alert log write failed: {}", e);
        }
    }

    Ok(())
}

/// Send an alert via Telegram Bot API
async fn send_telegram(bot_token: &str, chat_id: &str, message: &str) -> Result<()> {
    let url = format!("https://api.telegram.org/bot{}/sendMessage", bot_token);

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(10))
        .build()?;

    let response = client
        .post(&url)
        .json(&serde_json::json!({
            "chat_id": chat_id,
            "text": message,
            "parse_mode": "HTML",
        }))
        .send()
        .await?;

    if !response.status().is_success() {
        let body = response.text().await.unwrap_or_default();
        anyhow::bail!("Telegram API error: {}", body);
    }

    Ok(())
}

/// Write alert to a log file
fn write_alert_log(path: &str, alert: &Alert) -> Result<()> {
    use std::io::Write;
    let expanded = crate::config::expand_path(path);
    if let Some(parent) = expanded.parent() {
        std::fs::create_dir_all(parent)?;
    }

    let mut file = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open(&expanded)?;

    let timestamp = chrono::Local::now().format("%Y-%m-%d %H:%M:%S");
    writeln!(
        file,
        "[{}] [{}] [{}] {}",
        timestamp, alert.agent_name, alert.alert_type, alert.message
    )?;

    Ok(())
}

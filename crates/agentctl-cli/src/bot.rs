use anyhow::{Context, Result};
use dialoguer::{Confirm, Input};

use crate::config::AppConfig;
use crate::output;

/// Set up a Telegram bot for agentctl alerts
pub async fn setup(token: &str, config_path: &std::path::Path) -> Result<()> {
    output::info("Setting up Telegram bot for agentctl alerts...");

    // 1. Validate the token by calling getMe
    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(15))
        .build()?;

    let me_url = format!("https://api.telegram.org/bot{}/getMe", token);
    let me_resp = client
        .get(&me_url)
        .send()
        .await
        .context("Failed to connect to Telegram API")?;

    if !me_resp.status().is_success() {
        let body = me_resp.text().await.unwrap_or_default();
        anyhow::bail!("Invalid bot token. Telegram API returned: {}", body);
    }

    let me_json: serde_json::Value = me_resp.json().await?;
    let bot_username = me_json
        .get("result")
        .and_then(|r| r.get("username"))
        .and_then(|u| u.as_str())
        .unwrap_or("unknown");

    output::success(&format!("Bot verified: @{}", bot_username));

    // 2. Set bot commands
    let commands_url = format!("https://api.telegram.org/bot{}/setMyCommands", token);
    let commands = serde_json::json!({
        "commands": [
            {"command": "status", "description": "Show status of all agents"},
            {"command": "health", "description": "Run health checks"},
            {"command": "restart", "description": "Restart an agent (usage: /restart <name>)"},
            {"command": "logs", "description": "Show recent logs for an agent"},
            {"command": "usage", "description": "Show token usage statistics"},
            {"command": "auth", "description": "Show auth pool status"},
            {"command": "help", "description": "Show available commands"},
        ]
    });

    let cmd_resp = client.post(&commands_url).json(&commands).send().await;
    match cmd_resp {
        Ok(r) if r.status().is_success() => {
            output::success("Bot commands registered");
        }
        Ok(r) => {
            let body = r.text().await.unwrap_or_default();
            output::warn(&format!("Failed to set bot commands: {}", body));
        }
        Err(e) => {
            output::warn(&format!("Failed to set bot commands: {}", e));
        }
    }

    // 3. Set bot description
    let desc_url = format!(
        "https://api.telegram.org/bot{}/setMyDescription",
        token
    );
    let desc_body = serde_json::json!({
        "description": "agentctl — AI Agent Process Manager. Monitors your AI agent daemons and sends alerts for downtime, auto-restarts, and health check failures."
    });

    let desc_resp = client.post(&desc_url).json(&desc_body).send().await;
    match desc_resp {
        Ok(r) if r.status().is_success() => {
            output::success("Bot description set");
        }
        _ => {
            output::warn("Failed to set bot description (non-critical)");
        }
    }

    // 4. Determine chat_id
    let chat_id = detect_chat_id(token, &client).await?;
    output::success(&format!("Chat ID: {}", chat_id));

    // 5. Send a test message
    let test_url = format!("https://api.telegram.org/bot{}/sendMessage", token);
    let test_body = serde_json::json!({
        "chat_id": &chat_id,
        "text": "✅ agentctl bot configured successfully!\n\nI'll send you alerts when your agents go down or have health issues.\n\nUse /status to check agent status.",
        "parse_mode": "HTML",
    });

    let test_resp = client.post(&test_url).json(&test_body).send().await;
    match test_resp {
        Ok(r) if r.status().is_success() => {
            output::success("Test message sent to Telegram");
        }
        Ok(r) => {
            let body = r.text().await.unwrap_or_default();
            output::warn(&format!(
                "Test message failed (chat_id may be wrong): {}",
                body
            ));
        }
        Err(e) => {
            output::warn(&format!("Test message failed: {}", e));
        }
    }

    // 6. Save to config
    let mut app_config = AppConfig::load_or_default(config_path);
    app_config.monitor.alerts.telegram_bot_token = Some(token.to_string());
    app_config.monitor.alerts.telegram_chat_id = Some(chat_id.clone());
    app_config.save(config_path)?;
    output::success(&format!("Bot token and chat_id saved to {}", config_path.display()));

    println!();
    output::info("Setup complete! The monitor daemon will now send alerts via Telegram.");
    output::info("Start monitoring with: agentctl monitor --daemon");

    Ok(())
}

/// Try to auto-detect chat_id from getUpdates, or ask interactively
async fn detect_chat_id(token: &str, client: &reqwest::Client) -> Result<String> {
    output::info("Detecting chat ID...");
    output::info("Send any message to your bot in Telegram, then press Enter here.");

    // Wait for user to send a message
    let _ = Input::<String>::new()
        .with_prompt("Press Enter after sending a message to the bot")
        .allow_empty(true)
        .interact_text()?;

    // Try getUpdates
    let updates_url = format!(
        "https://api.telegram.org/bot{}/getUpdates?limit=5&timeout=5",
        token
    );
    let resp = client.get(&updates_url).send().await;

    if let Ok(resp) = resp {
        if resp.status().is_success() {
            let json: serde_json::Value = resp.json().await.unwrap_or_default();
            if let Some(updates) = json.get("result").and_then(|r| r.as_array()) {
                // Find the most recent message with a chat id
                for update in updates.iter().rev() {
                    if let Some(chat_id) = update
                        .get("message")
                        .and_then(|m| m.get("chat"))
                        .and_then(|c| c.get("id"))
                        .and_then(|id| id.as_i64())
                    {
                        let chat_id_str = chat_id.to_string();
                        let chat_name = update
                            .get("message")
                            .and_then(|m| m.get("chat"))
                            .and_then(|c| {
                                c.get("first_name")
                                    .or_else(|| c.get("title"))
                                    .and_then(|v| v.as_str())
                            })
                            .unwrap_or("unknown");

                        output::info(&format!(
                            "Found chat: {} (ID: {})",
                            chat_name, chat_id_str
                        ));

                        let confirm = Confirm::new()
                            .with_prompt("Use this chat for alerts?")
                            .default(true)
                            .interact()?;

                        if confirm {
                            return Ok(chat_id_str);
                        }
                    }
                }
            }
        }
    }

    // Fallback: ask manually
    output::warn("Could not auto-detect chat ID.");
    output::info("To find your chat ID:");
    output::info("  1. Send a message to @userinfobot on Telegram");
    output::info("  2. It will reply with your chat ID");

    let chat_id: String = Input::new()
        .with_prompt("Enter your Telegram chat ID")
        .interact_text()?;

    if chat_id.trim().is_empty() {
        anyhow::bail!("Chat ID cannot be empty");
    }

    Ok(chat_id.trim().to_string())
}

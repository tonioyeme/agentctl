use anyhow::{Context, Result};
use dialoguer::{Confirm, Input};

use crate::config::AppConfig;
use crate::output;
use crate::{auth, health, platform, registry, usage};

// ─── Bot Run (Long Polling) ─────────────────────────────────────────────────

/// Run the Telegram bot with long polling
pub async fn run(config: &AppConfig) -> Result<()> {
    let token = config
        .bot
        .token
        .as_deref()
        .or(config.monitor.alerts.telegram_bot_token.as_deref())
        .ok_or_else(|| anyhow::anyhow!(
            "No bot token configured. Set [bot] token in config or run `agentctl bot setup`"
        ))?;

    let client = reqwest::Client::builder()
        .timeout(std::time::Duration::from_secs(60))
        .build()?;

    let base_url = format!("https://api.telegram.org/bot{}", token);

    // Validate token
    let me_resp: serde_json::Value = client
        .get(format!("{}/getMe", base_url))
        .send()
        .await
        .context("Failed to connect to Telegram API")?
        .json()
        .await?;

    let bot_username = me_resp
        .get("result")
        .and_then(|r| r.get("username"))
        .and_then(|u| u.as_str())
        .unwrap_or("unknown");

    output::success(&format!("Bot connected: @{}", bot_username));

    // Send startup notification
    let startup_chat_id = config
        .bot
        .chat_id
        .clone()
        .or(config.monitor.alerts.telegram_chat_id.clone())
        .or_else(|| {
            config
                .bot
                .authorized_users
                .first()
                .map(|id| id.to_string())
        });

    // Register bot command menu
    let commands = serde_json::json!({
        "commands": [
            {"command": "status", "description": "📊 Show all agent status"},
            {"command": "health", "description": "🏥 Health check all agents"},
            {"command": "logs", "description": "📋 View agent logs"},
            {"command": "restart", "description": "🔄 Restart an agent"},
            {"command": "stop", "description": "⏹ Stop an agent"},
            {"command": "start", "description": "▶️ Start an agent"},
            {"command": "usage", "description": "💰 Token usage stats"},
            {"command": "auth", "description": "🔑 Auth profile status"},
            {"command": "help", "description": "❓ Show all commands"}
        ]
    });
    match client
        .post(format!("{}/setMyCommands", base_url))
        .json(&commands)
        .send()
        .await
    {
        Ok(_) => output::success("Bot command menu registered"),
        Err(e) => output::warn(&format!("Failed to set command menu: {}", e)),
    }

    if let Some(chat_id) = &startup_chat_id {
        let _ = send_message(&client, &base_url, chat_id, "🟢 agentctl bot started").await;
    }

    output::info("Bot is running. Press Ctrl+C to stop.");

    let mut offset: i64 = 0;
    let mut backoff_secs: u64 = 1;

    // Graceful shutdown via Ctrl+C
    let shutdown = tokio::signal::ctrl_c();
    tokio::pin!(shutdown);

    loop {
        tokio::select! {
            _ = &mut shutdown => {
                output::info("Shutting down bot...");
                if let Some(chat_id) = &startup_chat_id {
                    let _ = send_message(&client, &base_url, chat_id, "🔴 agentctl bot stopped").await;
                }
                break;
            }
            result = get_updates(&client, &base_url, offset, 30) => {
                match result {
                    Ok(updates) => {
                        backoff_secs = 1; // Reset backoff on success
                        for update in updates {
                            let update_id = update.get("update_id")
                                .and_then(|id| id.as_i64())
                                .unwrap_or(0);
                            offset = update_id + 1;

                            if let Err(e) = handle_update(&client, &base_url, config, &update).await {
                                eprintln!("Error handling update: {:#}", e);
                            }
                        }
                    }
                    Err(e) => {
                        eprintln!("Polling error: {:#}. Retrying in {}s...", e, backoff_secs);
                        tokio::time::sleep(std::time::Duration::from_secs(backoff_secs)).await;
                        backoff_secs = (backoff_secs * 2).min(60);
                    }
                }
            }
        }
    }

    Ok(())
}

/// Fetch updates from Telegram via long polling
async fn get_updates(
    client: &reqwest::Client,
    base_url: &str,
    offset: i64,
    timeout: u64,
) -> Result<Vec<serde_json::Value>> {
    let url = format!(
        "{}/getUpdates?offset={}&timeout={}&allowed_updates=[\"message\",\"callback_query\"]",
        base_url, offset, timeout
    );

    let resp: serde_json::Value = client
        .get(&url)
        .send()
        .await
        .context("Failed to poll Telegram")?
        .json()
        .await
        .context("Failed to parse Telegram response")?;

    if resp.get("ok").and_then(|v| v.as_bool()) != Some(true) {
        let desc = resp
            .get("description")
            .and_then(|d| d.as_str())
            .unwrap_or("Unknown error");
        anyhow::bail!("Telegram API error: {}", desc);
    }

    Ok(resp
        .get("result")
        .and_then(|r| r.as_array())
        .cloned()
        .unwrap_or_default())
}

/// Handle a single update (message or callback_query)
async fn handle_update(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    update: &serde_json::Value,
) -> Result<()> {
    // Handle callback queries (inline keyboard button presses)
    if let Some(callback) = update.get("callback_query") {
        return handle_callback_query(client, base_url, config, callback).await;
    }

    // Handle messages
    if let Some(message) = update.get("message") {
        let chat_id = message
            .get("chat")
            .and_then(|c| c.get("id"))
            .and_then(|id| id.as_i64())
            .unwrap_or(0);

        let user_id = message
            .get("from")
            .and_then(|f| f.get("id"))
            .and_then(|id| id.as_i64())
            .unwrap_or(0);

        // Authorization check
        if !config.bot.authorized_users.is_empty()
            && !config.bot.authorized_users.contains(&user_id)
        {
            let _ = send_message(
                client,
                base_url,
                &chat_id.to_string(),
                "⛔ Unauthorized. Your user ID is not in the authorized list.",
            )
            .await;
            return Ok(());
        }

        let text = message
            .get("text")
            .and_then(|t| t.as_str())
            .unwrap_or("");

        let chat_id_str = chat_id.to_string();
        handle_command(client, base_url, config, &chat_id_str, text).await?;
    }

    Ok(())
}

/// Handle a text command from a message
async fn handle_command(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
    text: &str,
) -> Result<()> {
    // Strip bot username suffix (e.g. /status@mybot_bot -> /status)
    let text = text.split('@').next().unwrap_or(text);
    let parts: Vec<&str> = text.split_whitespace().collect();
    let cmd = parts.first().copied().unwrap_or("");
    let arg = parts.get(1).copied();

    match cmd {
        "/start" if arg.is_none() => {
            let msg = "👋 Welcome to <b>agentctl</b> bot!\n\n\
                       I can help you manage your AI agent daemons.\n\
                       Use /help to see available commands.";
            send_html(client, base_url, chat_id, msg).await?;
        }
        "/help" => {
            cmd_help(client, base_url, chat_id).await?;
        }
        "/status" => {
            cmd_status(client, base_url, config, chat_id).await?;
        }
        "/health" => {
            cmd_health(client, base_url, config, chat_id).await?;
        }
        "/restart" => {
            if let Some(name) = arg {
                cmd_confirm_action(client, base_url, chat_id, "restart", name).await?;
            } else {
                send_html(client, base_url, chat_id, "Usage: <code>/restart &lt;agent&gt;</code>").await?;
            }
        }
        "/stop" => {
            if let Some(name) = arg {
                cmd_confirm_action(client, base_url, chat_id, "stop", name).await?;
            } else {
                send_html(client, base_url, chat_id, "Usage: <code>/stop &lt;agent&gt;</code>").await?;
            }
        }
        "/start" => {
            if let Some(name) = arg {
                cmd_start_agent(client, base_url, config, chat_id, name).await?;
            } else {
                send_html(client, base_url, chat_id, "Usage: <code>/start &lt;agent&gt;</code>").await?;
            }
        }
        "/logs" => {
            if let Some(name) = arg {
                cmd_logs(client, base_url, config, chat_id, name).await?;
            } else {
                send_html(client, base_url, chat_id, "Usage: <code>/logs &lt;agent&gt;</code>").await?;
            }
        }
        "/usage" => {
            cmd_usage(client, base_url, config, chat_id).await?;
        }
        "/auth" => {
            cmd_auth(client, base_url, chat_id).await?;
        }
        _ => {
            if cmd.starts_with('/') {
                send_html(
                    client,
                    base_url,
                    chat_id,
                    "❓ Unknown command. Use /help to see available commands.",
                )
                .await?;
            }
            // Ignore non-command messages
        }
    }

    Ok(())
}

/// Handle callback query (inline keyboard response)
async fn handle_callback_query(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    callback: &serde_json::Value,
) -> Result<()> {
    let callback_id = callback
        .get("id")
        .and_then(|id| id.as_str())
        .unwrap_or("");

    let user_id = callback
        .get("from")
        .and_then(|f| f.get("id"))
        .and_then(|id| id.as_i64())
        .unwrap_or(0);

    let chat_id = callback
        .get("message")
        .and_then(|m| m.get("chat"))
        .and_then(|c| c.get("id"))
        .and_then(|id| id.as_i64())
        .map(|id| id.to_string())
        .unwrap_or_default();

    let message_id = callback
        .get("message")
        .and_then(|m| m.get("message_id"))
        .and_then(|id| id.as_i64())
        .unwrap_or(0);

    let data = callback
        .get("data")
        .and_then(|d| d.as_str())
        .unwrap_or("");

    // Authorization check
    if !config.bot.authorized_users.is_empty()
        && !config.bot.authorized_users.contains(&user_id)
    {
        answer_callback(client, base_url, callback_id, "⛔ Unauthorized").await?;
        return Ok(());
    }

    let parts: Vec<&str> = data.split(':').collect();

    match parts.as_slice() {
        ["restart", name] => {
            // Acknowledged
            answer_callback(client, base_url, callback_id, "⏳ Restarting...").await?;
            edit_message(client, base_url, &chat_id, message_id, &format!("🔄 Restarting <b>{}</b>...", escape_html(name))).await?;

            match do_agent_action(config, name, "restart") {
                Ok(()) => {
                    edit_message(client, base_url, &chat_id, message_id, &format!("✅ <b>{}</b> restarted successfully", escape_html(name))).await?;
                }
                Err(e) => {
                    edit_message(client, base_url, &chat_id, message_id, &format!("❌ Failed to restart <b>{}</b>: {}", escape_html(name), escape_html(&e.to_string()))).await?;
                }
            }
        }
        ["stop", name] => {
            answer_callback(client, base_url, callback_id, "⏳ Stopping...").await?;
            edit_message(client, base_url, &chat_id, message_id, &format!("🛑 Stopping <b>{}</b>...", escape_html(name))).await?;

            match do_agent_action(config, name, "stop") {
                Ok(()) => {
                    edit_message(client, base_url, &chat_id, message_id, &format!("✅ <b>{}</b> stopped", escape_html(name))).await?;
                }
                Err(e) => {
                    edit_message(client, base_url, &chat_id, message_id, &format!("❌ Failed to stop <b>{}</b>: {}", escape_html(name), escape_html(&e.to_string()))).await?;
                }
            }
        }
        ["cancel", action, name] => {
            answer_callback(client, base_url, callback_id, "Cancelled").await?;
            edit_message(
                client,
                base_url,
                &chat_id,
                message_id,
                &format!("🚫 {} <b>{}</b> cancelled", escape_html(action), escape_html(name)),
            )
            .await?;
        }
        _ => {
            answer_callback(client, base_url, callback_id, "Unknown action").await?;
        }
    }

    Ok(())
}

// ─── Command Implementations ────────────────────────────────────────────────

async fn cmd_help(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
) -> Result<()> {
    let msg = "\
<b>📋 agentctl Commands</b>\n\
\n\
/status — Show all agents status\n\
/health — Run health checks\n\
/restart &lt;name&gt; — Restart an agent\n\
/stop &lt;name&gt; — Stop an agent\n\
/start &lt;name&gt; — Start an agent\n\
/logs &lt;name&gt; — Show last 20 log lines\n\
/usage — Show token usage stats\n\
/auth — Show auth pool status\n\
/help — This message";

    send_html(client, base_url, chat_id, msg).await
}

async fn cmd_status(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
) -> Result<()> {
    if config.agents.is_empty() {
        send_html(client, base_url, chat_id, "No agents configured.").await?;
        return Ok(());
    }

    let reg = registry::Registry::new(config);
    let mut lines = Vec::new();
    lines.push("<b>📊 Agent Status</b>".to_string());
    lines.push(String::new());

    for agent in reg.agents() {
        let plat = match platform::create_platform(&agent.kind) {
            Ok(p) => p,
            Err(_) => {
                lines.push(format!("⚠️ <b>{}</b> — platform error", escape_html(&agent.name)));
                continue;
            }
        };

        match plat.status(agent) {
            Ok(status) => {
                let icon = if status.running { "🟢" } else { "🔴" };
                let pid_str = status
                    .pid
                    .map(|p| format!(" (PID {})", p))
                    .unwrap_or_default();
                let uptime_str = status
                    .uptime
                    .as_deref()
                    .map(|u| format!(" ⏱{}", u))
                    .unwrap_or_default();
                let cpu_mem = match (status.cpu.as_deref(), status.mem.as_deref()) {
                    (Some(cpu), Some(mem)) => format!(" 💻{}  📦{}", cpu, mem),
                    _ => String::new(),
                };
                lines.push(format!(
                    "{} <b>{}</b>{}{}{}",
                    icon,
                    escape_html(&agent.name),
                    pid_str,
                    uptime_str,
                    cpu_mem,
                ));
            }
            Err(e) => {
                lines.push(format!(
                    "⚠️ <b>{}</b> — {}",
                    escape_html(&agent.name),
                    escape_html(&e.to_string())
                ));
            }
        }
    }

    send_html(client, base_url, chat_id, &lines.join("\n")).await
}

async fn cmd_health(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
) -> Result<()> {
    if config.agents.is_empty() {
        send_html(client, base_url, chat_id, "No agents configured.").await?;
        return Ok(());
    }

    let results = health::check_all_health(&config.agents).await;
    let mut lines = Vec::new();
    lines.push("<b>🏥 Health Check</b>".to_string());
    lines.push(String::new());

    for r in &results {
        let proc_icon = if r.process_alive { "🟢" } else { "🔴" };
        let pid_str = r.pid.map(|p| format!(" (PID {})", p)).unwrap_or_default();

        let endpoint_str = match r.endpoint_ok {
            Some(true) => {
                let latency = r
                    .endpoint_latency_ms
                    .map(|l| format!(" {}ms", l))
                    .unwrap_or_default();
                format!(" | endpoint ✅{}", latency)
            }
            Some(false) => {
                let status = r
                    .endpoint_status
                    .map(|s| format!(" HTTP {}", s))
                    .unwrap_or_default();
                format!(" | endpoint ❌{}", status)
            }
            None => String::new(),
        };

        let error_str = r
            .error
            .as_deref()
            .map(|e| format!("\n   ⚠️ {}", escape_html(e)))
            .unwrap_or_default();

        lines.push(format!(
            "{} <b>{}</b>{}{}{}",
            proc_icon,
            escape_html(&r.agent_name),
            pid_str,
            endpoint_str,
            error_str,
        ));
    }

    send_html(client, base_url, chat_id, &lines.join("\n")).await
}

async fn cmd_confirm_action(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
    action: &str,
    agent_name: &str,
) -> Result<()> {
    let emoji = if action == "restart" { "🔄" } else { "🛑" };
    let text = format!(
        "{} Are you sure you want to <b>{}</b> <b>{}</b>?",
        emoji,
        escape_html(action),
        escape_html(agent_name)
    );

    let keyboard = serde_json::json!({
        "inline_keyboard": [[
            {
                "text": "✅ Confirm",
                "callback_data": format!("{}:{}", action, agent_name)
            },
            {
                "text": "❌ Cancel",
                "callback_data": format!("cancel:{}:{}", action, agent_name)
            }
        ]]
    });

    let body = serde_json::json!({
        "chat_id": chat_id,
        "text": text,
        "parse_mode": "HTML",
        "reply_markup": keyboard,
    });

    client
        .post(format!("{}/sendMessage", base_url))
        .json(&body)
        .send()
        .await
        .context("Failed to send confirmation message")?;

    Ok(())
}

async fn cmd_start_agent(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
    agent_name: &str,
) -> Result<()> {
    send_html(
        client,
        base_url,
        chat_id,
        &format!("▶️ Starting <b>{}</b>...", escape_html(agent_name)),
    )
    .await?;

    match do_agent_action(config, agent_name, "start") {
        Ok(()) => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!("✅ <b>{}</b> started", escape_html(agent_name)),
            )
            .await?;
        }
        Err(e) => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!(
                    "❌ Failed to start <b>{}</b>: {}",
                    escape_html(agent_name),
                    escape_html(&e.to_string())
                ),
            )
            .await?;
        }
    }

    Ok(())
}

async fn cmd_logs(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
    agent_name: &str,
) -> Result<()> {
    let reg = registry::Registry::new(config);
    let agent = match reg.find(agent_name) {
        Ok(a) => a,
        Err(e) => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!("❌ {}", escape_html(&e.to_string())),
            )
            .await?;
            return Ok(());
        }
    };

    let log_path = match agent.log_out_path() {
        Some(p) if p.exists() => p,
        Some(p) => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!("❌ Log file not found: {}", escape_html(&p.display().to_string())),
            )
            .await?;
            return Ok(());
        }
        None => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!(
                    "❌ No log file configured for <b>{}</b>",
                    escape_html(agent_name)
                ),
            )
            .await?;
            return Ok(());
        }
    };

    // Get last 20 lines via tail
    let output = std::process::Command::new("tail")
        .args(["-n", "20", log_path.to_str().unwrap_or("")])
        .output();

    match output {
        Ok(out) => {
            let log_text = String::from_utf8_lossy(&out.stdout);
            let truncated = if log_text.len() > 3500 {
                format!("…{}", &log_text[log_text.len() - 3500..])
            } else {
                log_text.to_string()
            };

            let msg = format!(
                "<b>📝 Logs: {}</b> (last 20 lines)\n\n<pre>{}</pre>",
                escape_html(agent_name),
                escape_html(&truncated)
            );
            send_html(client, base_url, chat_id, &msg).await?;
        }
        Err(e) => {
            send_html(
                client,
                base_url,
                chat_id,
                &format!("❌ Failed to read logs: {}", escape_html(&e.to_string())),
            )
            .await?;
        }
    }

    Ok(())
}

async fn cmd_usage(
    client: &reqwest::Client,
    base_url: &str,
    config: &AppConfig,
    chat_id: &str,
) -> Result<()> {
    let agents_with_usage: Vec<&crate::config::AgentConfig> = config
        .agents
        .iter()
        .filter(|a| a.usage_endpoint.is_some())
        .collect();

    if agents_with_usage.is_empty() {
        send_html(
            client,
            base_url,
            chat_id,
            "No agents have usage endpoints configured.",
        )
        .await?;
        return Ok(());
    }

    let results = usage::fetch_all_usage(&config.agents).await;

    let mut lines = Vec::new();
    lines.push("<b>📈 Token Usage</b>".to_string());
    lines.push(String::new());

    for u in &results {
        lines.push(format!(
            "<b>{}</b>\n  Requests: {}\n  Input: {} tokens\n  Output: {} tokens\n  Cost: ${:.4}",
            escape_html(&u.agent_name),
            usage::format_tokens(u.requests),
            usage::format_tokens(u.input_tokens),
            usage::format_tokens(u.output_tokens),
            u.cost_estimate,
        ));
    }

    send_html(client, base_url, chat_id, &lines.join("\n\n")).await
}

async fn cmd_auth(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
) -> Result<()> {
    let auth_path = crate::config::auth_pool_path();
    let pool = auth::AuthPool::load(&auth_path)?;
    let creds = pool.all_credentials();

    if creds.is_empty() {
        send_html(
            client,
            base_url,
            chat_id,
            "🔑 No credentials in auth pool.",
        )
        .await?;
        return Ok(());
    }

    let mut lines = Vec::new();
    lines.push("<b>🔑 Auth Pool</b>".to_string());
    lines.push(String::new());

    for (name, cred) in &creds {
        let is_default = pool
            .get_default(&cred.provider)
            .map(|(dn, _)| dn == *name)
            .unwrap_or(false);

        let default_marker = if is_default { " ★" } else { "" };
        let token_preview = cred
            .token
            .as_ref()
            .map(|t| mask_token(t))
            .unwrap_or_else(|| "—".to_string());

        lines.push(format!(
            "<b>{}</b>{}\n  Provider: {}\n  Token: <code>{}</code>",
            escape_html(name),
            default_marker,
            escape_html(&cred.provider),
            escape_html(&token_preview),
        ));
    }

    send_html(client, base_url, chat_id, &lines.join("\n\n")).await
}

// ─── Agent Actions ──────────────────────────────────────────────────────────

/// Perform an agent action (start/stop/restart) synchronously
fn do_agent_action(config: &AppConfig, agent_name: &str, action: &str) -> Result<()> {
    let reg = registry::Registry::new(config);
    let agent = reg.find(agent_name)?;
    let plat = platform::create_platform(&agent.kind)?;

    match action {
        "start" => plat.start(agent)?,
        "stop" => plat.stop(agent)?,
        "restart" => plat.restart(agent)?,
        other => anyhow::bail!("Unknown action: {}", other),
    }

    Ok(())
}

// ─── Telegram API Helpers ───────────────────────────────────────────────────

/// Send a plain text message
async fn send_message(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
    text: &str,
) -> Result<()> {
    let body = serde_json::json!({
        "chat_id": chat_id,
        "text": text,
    });

    client
        .post(format!("{}/sendMessage", base_url))
        .json(&body)
        .send()
        .await
        .context("Failed to send message")?;

    Ok(())
}

/// Send an HTML-formatted message
async fn send_html(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
    html: &str,
) -> Result<()> {
    let body = serde_json::json!({
        "chat_id": chat_id,
        "text": html,
        "parse_mode": "HTML",
    });

    client
        .post(format!("{}/sendMessage", base_url))
        .json(&body)
        .send()
        .await
        .context("Failed to send HTML message")?;

    Ok(())
}

/// Edit an existing message
async fn edit_message(
    client: &reqwest::Client,
    base_url: &str,
    chat_id: &str,
    message_id: i64,
    html: &str,
) -> Result<()> {
    let body = serde_json::json!({
        "chat_id": chat_id,
        "message_id": message_id,
        "text": html,
        "parse_mode": "HTML",
    });

    client
        .post(format!("{}/editMessageText", base_url))
        .json(&body)
        .send()
        .await
        .context("Failed to edit message")?;

    Ok(())
}

/// Answer a callback query
async fn answer_callback(
    client: &reqwest::Client,
    base_url: &str,
    callback_id: &str,
    text: &str,
) -> Result<()> {
    let body = serde_json::json!({
        "callback_query_id": callback_id,
        "text": text,
    });

    client
        .post(format!("{}/answerCallbackQuery", base_url))
        .json(&body)
        .send()
        .await
        .context("Failed to answer callback query")?;

    Ok(())
}

/// Escape HTML special characters for Telegram HTML mode
fn escape_html(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

/// Mask a token for display: show first 8 and last 4 chars
fn mask_token(token: &str) -> String {
    let len = token.len();
    if len <= 12 {
        "****".to_string()
    } else {
        format!("{}...{}", &token[..8], &token[len - 4..])
    }
}

// ─── Bot Setup ──────────────────────────────────────────────────────────────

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
            {"command": "stop", "description": "Stop an agent (usage: /stop <name>)"},
            {"command": "start", "description": "Start an agent (usage: /start <name>)"},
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

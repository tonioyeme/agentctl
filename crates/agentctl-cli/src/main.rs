mod alert;
mod auth;
mod bot;
mod config;
mod health;
mod logs;
mod monitor;
mod output;
mod platform;
mod registry;
mod usage;

use anyhow::Result;
use clap::{Parser, Subcommand};
use serde::Serialize;
use std::path::{Path, PathBuf};
use tabled::Tabled;

// ─── CLI Definition ─────────────────────────────────────────────────────────

#[derive(Parser)]
#[command(
    name = "agentctl",
    about = "AI Agent Process Manager — like pm2/supervisord for local AI agent daemons",
    version
)]
struct Cli {
    /// Path to config file
    #[arg(short, long, global = true)]
    config: Option<PathBuf>,

    /// Verbose output
    #[arg(short, long, global = true)]
    verbose: bool,

    /// Output in JSON format
    #[arg(long, global = true)]
    json: bool,

    #[command(subcommand)]
    command: Commands,
}

#[derive(Subcommand)]
enum Commands {
    /// Start an agent
    Start {
        /// Agent name
        agent: String,
    },
    /// Stop an agent
    Stop {
        /// Agent name
        agent: String,
    },
    /// Restart an agent
    Restart {
        /// Agent name
        agent: String,
    },
    /// Show status of an agent (or all agents)
    Status {
        /// Agent name (optional; shows all if omitted)
        agent: Option<String>,
    },
    /// List all registered agents
    List,
    /// Auth credential management
    Auth {
        #[command(subcommand)]
        command: AuthCommands,
    },
    /// View agent logs
    Logs {
        /// Agent name (omit for all)
        agent: Option<String>,

        /// Follow log output (tail -f)
        #[arg(short, long)]
        follow: bool,

        /// Show logs from all agents
        #[arg(long)]
        all: bool,

        /// Number of lines to show
        #[arg(short = 'n', long, default_value = "50")]
        lines: usize,
    },
    /// Run health checks
    Health {
        /// Agent name (optional; checks all if omitted)
        agent: Option<String>,
    },
    /// Monitor daemon
    Monitor {
        /// Run as a continuous daemon
        #[arg(long)]
        daemon: bool,

        /// Run a single check pass
        #[arg(long)]
        once: bool,

        /// Show monitor daemon status
        #[arg(long)]
        status: bool,
    },
    /// Initialize agentctl configuration
    Init,
    /// Configuration management
    Config {
        #[command(subcommand)]
        command: ConfigCommands,
    },
    /// Telegram bot setup
    Bot {
        #[command(subcommand)]
        command: BotCommands,
    },
    /// Show token usage statistics
    Usage {
        /// Agent name (optional; shows all if omitted)
        agent: Option<String>,
    },
}

#[derive(Subcommand)]
enum AuthCommands {
    /// List all credentials in the auth pool
    List,
    /// Add a credential (name format: provider:profile, e.g. anthropic:default)
    Add {
        /// Credential name (e.g. anthropic:default)
        name: String,
        /// API token value
        token: String,
    },
    /// Set a credential as the default for its provider
    Use {
        /// Credential name
        name: String,
    },
    /// Test credentials against provider APIs
    Test {
        /// Specific credential name to test (tests all if omitted)
        name: Option<String>,
    },
    /// Sync pool credentials to agent configs
    Sync,
    /// Import credentials from an auth-profiles.json file
    Import {
        /// Path to auth-profiles.json
        path: PathBuf,
    },
}

#[derive(Subcommand)]
enum ConfigCommands {
    /// Open config file in $EDITOR
    Edit,
    /// Show the resolved configuration
    Show,
    /// Interactively add a new agent
    AddAgent,
}

#[derive(Subcommand)]
enum BotCommands {
    /// Set up Telegram bot for alerts
    Setup {
        /// Telegram bot token
        #[arg(long)]
        token: String,
    },
    /// Run the Telegram bot (long polling)
    Run,
}

// ─── Display Wrappers (for tabled) ─────────────────────────────────────────

#[derive(Tabled, Serialize)]
struct StatusRow {
    #[tabled(rename = "")]
    status: String,
    #[tabled(rename = "Agent")]
    name: String,
    #[tabled(rename = "PID")]
    pid: String,
    #[tabled(rename = "Uptime")]
    uptime: String,
    #[tabled(rename = "CPU")]
    cpu: String,
    #[tabled(rename = "Mem")]
    mem: String,
}

impl From<&platform::AgentStatus> for StatusRow {
    fn from(s: &platform::AgentStatus) -> Self {
        Self {
            status: output::status_icon(s.running).to_string(),
            name: s.name.clone(),
            pid: output::dash_u32(s.pid),
            uptime: s.uptime.clone().unwrap_or_else(|| "—".to_string()),
            cpu: s.cpu.clone().unwrap_or_else(|| "—".to_string()),
            mem: s.mem.clone().unwrap_or_else(|| "—".to_string()),
        }
    }
}

#[derive(Tabled, Serialize)]
struct HealthRow {
    #[tabled(rename = "")]
    process_icon: String,
    #[tabled(rename = "Agent")]
    agent_name: String,
    #[tabled(rename = "PID")]
    pid: String,
    #[tabled(rename = "Endpoint")]
    endpoint: String,
    #[tabled(rename = "Status")]
    endpoint_status: String,
    #[tabled(rename = "Latency")]
    latency: String,
    #[tabled(rename = "Error")]
    error: String,
}

impl From<&health::HealthResult> for HealthRow {
    fn from(h: &health::HealthResult) -> Self {
        Self {
            process_icon: output::health_icon(Some(h.process_alive)).to_string(),
            agent_name: h.agent_name.clone(),
            pid: output::dash_u32(h.pid),
            endpoint: output::health_icon(h.endpoint_ok).to_string(),
            endpoint_status: h
                .endpoint_status
                .map(|s| s.to_string())
                .unwrap_or_else(|| "—".to_string()),
            latency: h
                .endpoint_latency_ms
                .map(|l| format!("{}ms", l))
                .unwrap_or_else(|| "—".to_string()),
            error: h.error.clone().unwrap_or_default(),
        }
    }
}

#[derive(Tabled, Serialize)]
struct CredentialRow {
    #[tabled(rename = "Name")]
    name: String,
    #[tabled(rename = "Provider")]
    provider: String,
    #[tabled(rename = "Type")]
    cred_type: String,
    #[tabled(rename = "Token")]
    token_preview: String,
    #[tabled(rename = "Default")]
    is_default: String,
}

#[derive(Tabled, Serialize)]
struct TestResultRow {
    #[tabled(rename = "")]
    icon: String,
    #[tabled(rename = "Credential")]
    credential_name: String,
    #[tabled(rename = "Provider")]
    provider: String,
    #[tabled(rename = "Status")]
    status: String,
    #[tabled(rename = "Latency")]
    latency: String,
    #[tabled(rename = "Error")]
    error: String,
}

impl From<&auth::TestResult> for TestResultRow {
    fn from(t: &auth::TestResult) -> Self {
        Self {
            icon: output::health_icon(Some(t.success)).to_string(),
            credential_name: t.credential_name.clone(),
            provider: t.provider.clone(),
            status: t
                .status_code
                .map(|s| format!("HTTP {}", s))
                .unwrap_or_else(|| "—".to_string()),
            latency: format!("{}ms", t.latency_ms),
            error: t.error.clone().unwrap_or_default(),
        }
    }
}

#[derive(Tabled, Serialize)]
struct UsageRow {
    #[tabled(rename = "Agent")]
    agent_name: String,
    #[tabled(rename = "Requests")]
    requests: String,
    #[tabled(rename = "Input Tokens")]
    input_tokens: String,
    #[tabled(rename = "Output Tokens")]
    output_tokens: String,
    #[tabled(rename = "Cost")]
    cost: String,
}

impl From<&usage::UsageData> for UsageRow {
    fn from(u: &usage::UsageData) -> Self {
        Self {
            agent_name: u.agent_name.clone(),
            requests: usage::format_tokens(u.requests),
            input_tokens: usage::format_tokens(u.input_tokens),
            output_tokens: usage::format_tokens(u.output_tokens),
            cost: format!("${:.4}", u.cost_estimate),
        }
    }
}

#[derive(Tabled, Serialize)]
struct AgentListRow {
    #[tabled(rename = "Name")]
    name: String,
    #[tabled(rename = "Kind")]
    kind: String,
    #[tabled(rename = "Plist / Unit")]
    service: String,
    #[tabled(rename = "Health Endpoint")]
    health: String,
    #[tabled(rename = "Auth")]
    auth: String,
}

#[derive(Tabled, Serialize)]
struct SyncResultRow {
    #[tabled(rename = "")]
    icon: String,
    #[tabled(rename = "Agent")]
    agent_name: String,
    #[tabled(rename = "Error")]
    error: String,
}

// ─── Main ───────────────────────────────────────────────────────────────────

#[tokio::main]
async fn main() {
    let cli = Cli::parse();

    if let Err(e) = run(cli).await {
        output::error(&format!("{:#}", e));
        std::process::exit(1);
    }
}

async fn run(cli: Cli) -> Result<()> {
    let config_path = cli
        .config
        .clone()
        .unwrap_or_else(config::config_path);

    match cli.command {
        Commands::Start { agent } => cmd_start(&config_path, &agent)?,
        Commands::Stop { agent } => cmd_stop(&config_path, &agent)?,
        Commands::Restart { agent } => cmd_restart(&config_path, &agent)?,
        Commands::Status { agent } => cmd_status(&config_path, agent.as_deref(), cli.json).await?,
        Commands::List => cmd_list(&config_path, cli.json)?,
        Commands::Auth { command } => cmd_auth(&config_path, command, cli.json).await?,
        Commands::Logs {
            agent,
            follow,
            all,
            lines,
        } => cmd_logs(&config_path, agent.as_deref(), follow, all, lines)?,
        Commands::Health { agent } => cmd_health(&config_path, agent.as_deref(), cli.json).await?,
        Commands::Monitor {
            daemon,
            once,
            status,
        } => cmd_monitor(&config_path, daemon, once, status, cli.verbose).await?,
        Commands::Init => cmd_init(&config_path)?,
        Commands::Config { command } => cmd_config(&config_path, command, cli.json)?,
        Commands::Bot { command } => cmd_bot(&config_path, command).await?,
        Commands::Usage { agent } => cmd_usage(&config_path, agent.as_deref(), cli.json).await?,
    }

    Ok(())
}

// ─── Process Management Commands ────────────────────────────────────────────

fn cmd_start(config_path: &Path, agent_name: &str) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);
    let agent = reg.find(agent_name)?;
    let plat = platform::create_platform(&agent.kind)?;

    output::info(&format!("Starting {}...", agent.name));
    plat.start(agent)?;
    output::success(&format!("{} started", agent.name));
    Ok(())
}

fn cmd_stop(config_path: &Path, agent_name: &str) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);
    let agent = reg.find(agent_name)?;
    let plat = platform::create_platform(&agent.kind)?;

    output::info(&format!("Stopping {}...", agent.name));
    plat.stop(agent)?;
    output::success(&format!("{} stopped", agent.name));
    Ok(())
}

fn cmd_restart(config_path: &Path, agent_name: &str) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);
    let agent = reg.find(agent_name)?;
    let plat = platform::create_platform(&agent.kind)?;

    output::info(&format!("Restarting {}...", agent.name));
    plat.restart(agent)?;
    output::success(&format!("{} restarted", agent.name));
    Ok(())
}

async fn cmd_status(
    config_path: &Path,
    agent_name: Option<&str>,
    json: bool,
) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);

    let agents_to_check: Vec<&config::AgentConfig> = if let Some(name) = agent_name {
        vec![reg.find(name)?]
    } else {
        reg.agents().iter().collect()
    };

    let mut statuses: Vec<platform::AgentStatus> = Vec::new();
    for agent in &agents_to_check {
        let plat = platform::create_platform(&agent.kind)?;
        match plat.status(agent) {
            Ok(s) => statuses.push(s),
            Err(e) => {
                statuses.push(platform::AgentStatus {
                    name: agent.name.clone(),
                    running: false,
                    pid: None,
                    uptime: None,
                    cpu: None,
                    mem: None,
                    exit_code: None,
                });
                if !json {
                    output::warn(&format!("Failed to get status for {}: {}", agent.name, e));
                }
            }
        }
    }

    if json {
        println!("{}", serde_json::to_string_pretty(&statuses)?);
    } else {
        let rows: Vec<StatusRow> = statuses.iter().map(StatusRow::from).collect();
        output::print_output(&rows, false);
    }

    Ok(())
}

fn cmd_list(config_path: &Path, json: bool) -> Result<()> {
    let cfg = config::AppConfig::load_or_default(config_path);

    if cfg.agents.is_empty() {
        if json {
            println!("[]");
        } else {
            output::info("No agents configured. Run `agentctl init` to get started.");
        }
        return Ok(());
    }

    let rows: Vec<AgentListRow> = cfg
        .agents
        .iter()
        .map(|a| AgentListRow {
            name: a.name.clone(),
            kind: a.kind.clone(),
            service: a
                .plist
                .clone()
                .or_else(|| a.unit.clone())
                .or_else(|| {
                    a.command
                        .as_ref()
                        .map(|c| c.join(" "))
                })
                .unwrap_or_else(|| "—".to_string()),
            health: a
                .health_endpoint
                .clone()
                .unwrap_or_else(|| "—".to_string()),
            auth: if a.auth.is_some() { "✓".to_string() } else { "—".to_string() },
        })
        .collect();

    output::print_output(&rows, json);
    Ok(())
}

// ─── Auth Commands ──────────────────────────────────────────────────────────

async fn cmd_auth(config_path: &Path, command: AuthCommands, json: bool) -> Result<()> {
    let auth_path = config::auth_pool_path();

    match command {
        AuthCommands::List => {
            let pool = auth::AuthPool::load(&auth_path)?;
            let creds = pool.all_credentials();

            if creds.is_empty() {
                if json {
                    println!("[]");
                } else {
                    output::info("No credentials in pool. Use `agentctl auth add` or `agentctl auth import`.");
                }
                return Ok(());
            }

            let rows: Vec<CredentialRow> = creds
                .iter()
                .map(|(name, cred)| {
                    let is_default = pool
                        .get_default(&cred.provider)
                        .map(|(dn, _)| dn == *name)
                        .unwrap_or(false);
                    CredentialRow {
                        name: name.to_string(),
                        provider: cred.provider.clone(),
                        cred_type: cred.cred_type.clone(),
                        token_preview: cred
                            .token
                            .as_ref()
                            .map(|t| mask_token(t))
                            .unwrap_or_else(|| "—".to_string()),
                        is_default: if is_default {
                            "★".to_string()
                        } else {
                            "".to_string()
                        },
                    }
                })
                .collect();

            output::print_output(&rows, json);
        }

        AuthCommands::Add { name, token } => {
            let mut pool = auth::AuthPool::load(&auth_path)?;

            // Auto-detect provider from name prefix (e.g. "anthropic:default" → "anthropic")
            let provider = if let Some(idx) = name.find(':') {
                name[..idx].to_string()
            } else {
                // Try to detect from token prefix
                if token.starts_with("sk-ant-") {
                    "anthropic".to_string()
                } else if token.starts_with("sk-") {
                    "openai".to_string()
                } else {
                    "unknown".to_string()
                }
            };

            let credential = auth::Credential {
                provider: provider.clone(),
                cred_type: "token".to_string(),
                token: Some(token),
                keychain_service: None,
            };

            pool.add(&name, credential);
            pool.save(&auth_path)?;
            output::success(&format!(
                "Added credential '{}' (provider: {})",
                name, provider
            ));
        }

        AuthCommands::Use { name } => {
            let mut pool = auth::AuthPool::load(&auth_path)?;
            pool.set_default(&name)?;
            pool.save(&auth_path)?;
            output::success(&format!("Set '{}' as default", name));
        }

        AuthCommands::Test { name } => {
            let pool = auth::AuthPool::load(&auth_path)?;

            let results = if let Some(name) = name {
                let cred = pool
                    .get(&name)
                    .ok_or_else(|| anyhow::anyhow!("Credential '{}' not found", name))?;
                output::info(&format!("Testing {}...", name));
                vec![auth::test_credential(&name, cred).await]
            } else {
                output::info("Testing all credentials...");
                auth::test_all(&pool).await
            };

            if json {
                println!("{}", serde_json::to_string_pretty(&results)?);
            } else {
                let rows: Vec<TestResultRow> = results.iter().map(TestResultRow::from).collect();
                output::print_output(&rows, false);
            }
        }

        AuthCommands::Sync => {
            let cfg = config::AppConfig::load(config_path)?;
            let pool = auth::AuthPool::load(&auth_path)?;

            output::info("Syncing credentials to agents...");
            let results = auth::sync::sync_to_agents(&cfg, &pool, None)?;

            if json {
                // SyncResult doesn't derive Serialize, print manually
                let json_results: Vec<serde_json::Value> = results
                    .iter()
                    .map(|r| {
                        serde_json::json!({
                            "agent_name": r.agent_name,
                            "success": r.success,
                            "error": r.error,
                        })
                    })
                    .collect();
                println!("{}", serde_json::to_string_pretty(&json_results)?);
            } else {
                let rows: Vec<SyncResultRow> = results
                    .iter()
                    .map(|r| SyncResultRow {
                        icon: output::health_icon(Some(r.success)).to_string(),
                        agent_name: r.agent_name.clone(),
                        error: r.error.clone().unwrap_or_default(),
                    })
                    .collect();
                output::print_output(&rows, false);
            }
        }

        AuthCommands::Import { path } => {
            let mut pool = auth::AuthPool::load(&auth_path)?;
            let imported = auth::sync::import_from_path(&path, &mut pool)?;
            pool.save(&auth_path)?;
            output::success(&format!("Imported {} credentials:", imported.len()));
            for name in &imported {
                println!("  • {}", name);
            }
        }
    }

    Ok(())
}

// ─── Logs Command ───────────────────────────────────────────────────────────

fn cmd_logs(
    config_path: &Path,
    agent_name: Option<&str>,
    follow: bool,
    all: bool,
    lines: usize,
) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);

    if all || (agent_name.is_none() && !follow) {
        let agents: Vec<&config::AgentConfig> = reg.agents().iter().collect();
        logs::interleave_logs(&agents, follow)?;
    } else if let Some(name) = agent_name {
        let agent = reg.find(name)?;
        if follow {
            logs::follow_logs(agent)?;
        } else {
            logs::show_logs(agent, lines)?;
        }
    } else {
        anyhow::bail!("Specify an agent name or use --all");
    }

    Ok(())
}

// ─── Health Command ─────────────────────────────────────────────────────────

async fn cmd_health(
    config_path: &Path,
    agent_name: Option<&str>,
    json: bool,
) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);

    let results = if let Some(name) = agent_name {
        let agent = reg.find(name)?;
        vec![health::check_health(agent).await]
    } else {
        health::check_all_health(reg.agents()).await
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        let rows: Vec<HealthRow> = results.iter().map(HealthRow::from).collect();
        output::print_output(&rows, false);
    }

    Ok(())
}

// ─── Monitor Command ────────────────────────────────────────────────────────

async fn cmd_monitor(
    config_path: &Path,
    daemon: bool,
    once: bool,
    status: bool,
    verbose: bool,
) -> Result<()> {
    if status {
        monitor::show_status();
        return Ok(());
    }

    let cfg = config::AppConfig::load(config_path)?;

    if daemon {
        monitor::write_monitor_pid()?;
        monitor::run_daemon(&cfg, verbose).await?;
    } else if once {
        monitor::check_once(&cfg, verbose).await?;
    } else {
        // Default to single check
        monitor::check_once(&cfg, verbose).await?;
    }

    Ok(())
}

// ─── Init Command ───────────────────────────────────────────────────────────

/// Derive a meaningful short name from a reverse-DNS plist label.
///
/// Examples:
/// - `com.rustclaw.agent` → `rustclaw`
/// - `ai.openclaw.gateway` → `openclaw`
/// - `com.google.keystone.agent` → `google`
/// - `com.docker` → `docker`
/// - `myapp` → `myapp`
fn derive_short_name(label: &str) -> String {
    const GENERIC_PREFIXES: &[&str] = &["com", "ai", "io", "org", "net", "dev", "me", "app"];
    const GENERIC_SUFFIXES: &[&str] = &["agent", "gateway", "service", "daemon", "server"];

    let segments: Vec<&str> = label.split('.').collect();

    // Filter out generic prefixes and generic suffixes to find the unique "identity" segment
    let unique: Vec<&str> = segments
        .iter()
        .copied()
        .filter(|s| {
            let lower = s.to_lowercase();
            !GENERIC_PREFIXES.contains(&lower.as_str())
                && !GENERIC_SUFFIXES.contains(&lower.as_str())
        })
        .collect();

    let name = if let Some(seg) = unique.last() {
        // Use the last unique segment (e.g. "keystone" in "com.google.keystone.agent")
        *seg
    } else if segments.len() >= 2 {
        // All segments are generic — use second-to-last as best guess
        segments[segments.len() - 2]
    } else {
        // Single segment, nothing else to do
        segments.last().unwrap_or(&label)
    };

    name.to_lowercase()
}

fn cmd_init(config_path: &Path) -> Result<()> {
    use dialoguer::{Confirm, MultiSelect};

    let dir = config::config_dir();

    if config_path.exists() {
        let overwrite = Confirm::new()
            .with_prompt(format!(
                "Config already exists at {}. Overwrite?",
                config_path.display()
            ))
            .default(false)
            .interact()?;

        if !overwrite {
            output::info("Cancelled.");
            return Ok(());
        }
    }

    // Create config directory
    std::fs::create_dir_all(&dir)?;
    output::info(&format!("Created {}", dir.display()));

    // Discover launchd agents
    output::info("Discovering launchd agents...");
    let discovered = platform::launchd::discover_launchd_agents();

    let mut agents: Vec<config::AgentConfig> = Vec::new();

    if !discovered.is_empty() {
        use platform::launchd::DiscoveryStatus;

        let labels: Vec<String> = discovered
            .iter()
            .map(|(label, status)| {
                let status_str = match status {
                    DiscoveryStatus::Running { pid } => format!(
                        "● running (PID {})",
                        pid.map(|p| p.to_string())
                            .unwrap_or_else(|| "?".to_string())
                    ),
                    DiscoveryStatus::Unmanaged { pid } => {
                        format!("● running outside launchd (PID {})", pid)
                    }
                    DiscoveryStatus::Stopped => "○ stopped".to_string(),
                };
                format!("{} [{}]", label, status_str)
            })
            .collect();

        let selections = MultiSelect::new()
            .with_prompt("Select agents to manage (space to toggle, enter to confirm)")
            .items(&labels)
            .interact()?;

        for idx in selections {
            let (label, _) = &discovered[idx];
            // Derive a short name from the label
            let short_name = derive_short_name(label);

            // Extract metadata from plist (log paths, workdir, port, config)
            let meta = platform::launchd::parse_plist_metadata(label)
                .unwrap_or_default();

            agents.push(config::AgentConfig {
                name: short_name,
                kind: "launchd".to_string(),
                plist: Some(label.clone()),
                unit: None,
                command: None,
                workdir: meta.workdir,
                log_out: meta.log_out,
                log_err: meta.log_err,
                    log_app: None,
                config: meta.config_path,
                health_endpoint: meta.port.map(|p| format!("http://localhost:{}", p)),
                usage_endpoint: None,
                env: None,
                auth: None,
            });
        }
    } else {
        output::info("No agent-like launchd services found.");
    }

    // Discover auth profiles
    output::info("Scanning for auth-profiles.json files...");
    let auth_profiles = logs::discover_auth_profiles();

    let mut pool = auth::AuthPool::default();

    if !auth_profiles.is_empty() {
        let paths: Vec<String> = auth_profiles
            .iter()
            .map(|p| p.display().to_string())
            .collect();

        let import = Confirm::new()
            .with_prompt(format!(
                "Found {} auth profile(s). Import them?",
                paths.len()
            ))
            .default(true)
            .interact()?;

        if import {
            for path in &auth_profiles {
                match auth::sync::import_from_path(path, &mut pool) {
                    Ok(imported) => {
                        output::success(&format!(
                            "Imported {} credentials from {}",
                            imported.len(),
                            path.display()
                        ));
                    }
                    Err(e) => {
                        output::warn(&format!("Failed to import {}: {}", path.display(), e));
                    }
                }
            }
        }
    }

    // Save config
    let app_config = config::AppConfig {
        settings: config::Settings::default(),
        agents,
        monitor: config::MonitorConfig::default(),
        bot: config::BotConfig::default(),
    };

    app_config.save(config_path)?;
    output::success(&format!("Config written to {}", config_path.display()));

    // Save auth pool
    let auth_path = config::auth_pool_path();
    pool.save(&auth_path)?;
    output::success(&format!("Auth pool written to {}", auth_path.display()));

    println!();
    output::info("Next steps:");
    output::info("  agentctl list             — see registered agents");
    output::info("  agentctl status           — check agent status");
    output::info("  agentctl config edit      — customize configuration");
    output::info("  agentctl auth list        — see imported credentials");

    Ok(())
}

// ─── Config Commands ────────────────────────────────────────────────────────

fn cmd_config(config_path: &PathBuf, command: ConfigCommands, json: bool) -> Result<()> {
    match command {
        ConfigCommands::Edit => {
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vim".to_string());

            if !config_path.exists() {
                // Create a default config if it doesn't exist
                let default = config::AppConfig {
                    settings: config::Settings::default(),
                    agents: Vec::new(),
                    monitor: config::MonitorConfig::default(),
                    bot: config::BotConfig::default(),
                };
                default.save(config_path)?;
                output::info(&format!("Created default config at {}", config_path.display()));
            }

            let status = std::process::Command::new(&editor)
                .arg(config_path)
                .status()?;

            if !status.success() {
                anyhow::bail!("Editor exited with error");
            }

            // Validate after editing
            match config::AppConfig::load(config_path) {
                Ok(_) => output::success("Config is valid"),
                Err(e) => output::warn(&format!("Config may have issues: {}", e)),
            }
        }

        ConfigCommands::Show => {
            let cfg = config::AppConfig::load_or_default(config_path);
            if json {
                println!("{}", serde_json::to_string_pretty(&cfg)?);
            } else {
                let toml_str = toml::to_string_pretty(&cfg)?;
                println!("{}", toml_str);
            }
        }

        ConfigCommands::AddAgent => {
            cmd_add_agent(config_path)?;
        }
    }

    Ok(())
}

fn cmd_add_agent(config_path: &Path) -> Result<()> {
    use dialoguer::{Input, Select};

    let mut cfg = config::AppConfig::load_or_default(config_path);

    let name: String = Input::new()
        .with_prompt("Agent name")
        .interact_text()?;

    if name.is_empty() {
        anyhow::bail!("Agent name cannot be empty");
    }

    let kinds = &["launchd", "systemd", "process"];
    let kind_idx = Select::new()
        .with_prompt("Platform kind")
        .items(kinds)
        .default(0)
        .interact()?;
    let kind = kinds[kind_idx].to_string();

    let plist = if kind == "launchd" {
        let p: String = Input::new()
            .with_prompt("Plist label (e.g. com.myagent.service)")
            .interact_text()?;
        Some(p)
    } else {
        None
    };

    let unit = if kind == "systemd" {
        let u: String = Input::new()
            .with_prompt("Systemd unit name (e.g. myagent.service)")
            .interact_text()?;
        Some(u)
    } else {
        None
    };

    let command = if kind == "process" {
        let c: String = Input::new()
            .with_prompt("Command (e.g. python -m mybot)")
            .interact_text()?;
        Some(c.split_whitespace().map(String::from).collect::<Vec<_>>())
    } else {
        None
    };

    let log_out: String = Input::new()
        .with_prompt("Log output path (optional)")
        .allow_empty(true)
        .interact_text()?;

    let health_endpoint: String = Input::new()
        .with_prompt("Health endpoint URL (optional)")
        .allow_empty(true)
        .interact_text()?;

    let agent = config::AgentConfig {
        name: name.clone(),
        kind,
        plist,
        unit,
        command,
        workdir: None,
        log_out: if log_out.is_empty() { None } else { Some(log_out) },
        log_err: None,
                    log_app: None,
        config: None,
        health_endpoint: if health_endpoint.is_empty() {
            None
        } else {
            Some(health_endpoint)
        },
        usage_endpoint: None,
        env: None,
        auth: None,
    };

    cfg.agents.push(agent);
    cfg.save(config_path)?;
    output::success(&format!("Agent '{}' added to config", name));

    Ok(())
}

// ─── Bot Command ────────────────────────────────────────────────────────────

async fn cmd_bot(config_path: &Path, command: BotCommands) -> Result<()> {
    match command {
        BotCommands::Setup { token } => {
            bot::setup(&token, config_path).await?;
        }
        BotCommands::Run => {
            let config = config::AppConfig::load(config_path)?;
            bot::run(&config).await?;
        }
    }
    Ok(())
}

// ─── Usage Command ──────────────────────────────────────────────────────────

async fn cmd_usage(
    config_path: &Path,
    agent_name: Option<&str>,
    json: bool,
) -> Result<()> {
    let cfg = config::AppConfig::load(config_path)?;
    let reg = registry::Registry::new(&cfg);

    let results = if let Some(name) = agent_name {
        let agent = reg.find(name)?;
        vec![usage::fetch_usage(agent).await?]
    } else {
        usage::fetch_all_usage(reg.agents()).await
    };

    if json {
        println!("{}", serde_json::to_string_pretty(&results)?);
    } else {
        let rows: Vec<UsageRow> = results.iter().map(UsageRow::from).collect();
        output::print_output(&rows, false);
    }

    Ok(())
}

// ─── Helpers ────────────────────────────────────────────────────────────────

/// Mask a token for display: show first 8 and last 4 chars
fn mask_token(token: &str) -> String {
    let len = token.len();
    if len <= 12 {
        "****".to_string()
    } else {
        format!("{}...{}", &token[..8], &token[len - 4..])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_derive_short_name() {
        assert_eq!(derive_short_name("com.rustclaw.agent"), "rustclaw");
        assert_eq!(derive_short_name("ai.openclaw.gateway"), "openclaw");
        assert_eq!(derive_short_name("com.docker"), "docker");
        assert_eq!(derive_short_name("com.google.keystone.agent"), "keystone");
        assert_eq!(derive_short_name("org.mozilla.firefox"), "firefox");
        assert_eq!(derive_short_name("myapp"), "myapp");
        assert_eq!(derive_short_name("io.containerd"), "containerd");
    }
}

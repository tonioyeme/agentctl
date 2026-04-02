# agentctl — AI Agent Process Manager

> Like pm2/supervisord, but purpose-built for managing local AI agent daemons.

## 1. Problem

Running multiple AI agents locally (RustClaw, OpenClaw, custom agents) means managing:
- Multiple launchd/systemd services with different configs
- Scattered log files across `~/.rustclaw/`, `~/.openclaw/`, etc.
- Duplicate auth profiles (same tokens copied to N config files)
- No unified view of health, uptime, or API usage
- Manual `launchctl` / `systemctl` commands for each agent

The existing `auth-switch` script solves one piece (token switching) but is fragile, hardcoded to two agents, and doesn't generalize.

**agentctl** unifies all of this into one CLI.

## 2. Architecture

```
┌─────────────────────────────────────────────────────┐
│                   agentctl CLI                       │
│  start | stop | restart | status | logs | auth       │
│  health | usage | monitor | config                   │
└──────────────┬──────────────────┬───────────────────┘
               │                  │
     ┌─────────▼─────────┐  ┌────▼──────────────┐
     │  Agent Registry    │  │  Auth Pool        │
     │  (~/.agentctl/     │  │  (~/.agentctl/    │
     │   config.toml)     │  │   auth.toml)      │
     └─────────┬─────────┘  └────┬──────────────┘
               │                  │
     ┌─────────▼──────────────────▼───────────────┐
     │            Platform Adapters                │
     │  ┌──────────┐  ┌───────────┐  ┌─────────┐  │
     │  │ launchd  │  │ systemd   │  │ process  │  │
     │  │ (macOS)  │  │ (Linux)   │  │ (manual) │  │
     │  └──────────┘  └───────────┘  └─────────┘  │
     └─────────────────────────────────────────────┘
```

### 2.1 Core Components

**Agent Registry** — Config-driven list of managed agents. Each agent declares:
- How to start/stop it (launchd plist, systemd unit, or raw command)
- Where its logs are
- Where its auth config lives (if any)
- Optional: health endpoint, usage endpoint

**Auth Pool** — Centralized credential store. Agents reference credentials from the pool instead of managing their own. agentctl syncs pool changes to each agent's native auth format.

**Platform Adapters** — Abstraction over init systems:
- `launchd` — macOS: `launchctl kickstart/kill`, plist management
- `systemd` — Linux: `systemctl start/stop/restart`, unit files
- `process` — Fallback: direct process spawn with PID tracking (for dev/testing)

### 2.2 Design Principles

1. **Non-invasive** — agentctl never modifies agent source code. It wraps around existing configs and init systems.
2. **Config-driven** — All agent details in `~/.agentctl/config.toml`. No hardcoded paths or agent names.
3. **Additive** — Works alongside existing launchd/systemd setups. Doesn't replace them, just provides a unified interface.
4. **Offline-first** — No network dependencies for core process management. Network only needed for health checks and auth testing.

## 3. CLI Interface

```
agentctl — AI Agent Process Manager

USAGE:
    agentctl <COMMAND> [OPTIONS]

PROCESS MANAGEMENT:
    agentctl start <agent>          Start an agent daemon
    agentctl stop <agent>           Stop an agent daemon
    agentctl restart <agent>        Restart an agent daemon
    agentctl status [agent]         Show status of one or all agents
    agentctl list                   List all registered agents

AUTH MANAGEMENT:
    agentctl auth list              Show all credentials and which agents use them
    agentctl auth add <name> <token>  Add a new credential to the pool
    agentctl auth use <name>        Switch all agents to a credential
    agentctl auth test [name]       Test if credential(s) work against the API
    agentctl auth sync              Push pool credentials to all agent configs
    agentctl auth import <path>     Import from existing auth-profiles.json

LOG MANAGEMENT:
    agentctl logs <agent>           Show recent logs
    agentctl logs <agent> -f        Follow/tail logs in real-time
    agentctl logs --all             Interleave all agent logs (color-coded)

MONITORING:
    agentctl health [agent]         Check agent health (process alive + endpoint)
    agentctl usage [agent]          Show API token usage and cost estimates
    agentctl monitor --daemon       Start continuous monitoring with alerts
    agentctl monitor --once         Single health check pass (for cron/launchd)
    agentctl monitor status         Show monitor daemon status

CONFIGURATION:
    agentctl init                   Interactive setup (discover existing agents)
    agentctl config edit            Open config in $EDITOR
    agentctl config show            Print resolved config
    agentctl config add-agent       Interactive agent registration

BOT SETUP:
    agentctl bot setup --token <t>  Configure Telegram bot (commands, description, test)

GLOBAL OPTIONS:
    -c, --config <path>     Config file (default: ~/.agentctl/config.toml)
    -v, --verbose           Verbose output
    --json                  JSON output (for scripting)
    --version               Print version
```

### 3.1 Command Details

#### `agentctl status`

```
$ agentctl status
 AGENT       STATUS    PID    UPTIME     CPU   MEM
 rustclaw    ● run     1234   3d 2h      0.1%  45MB
 openclaw    ● run     5678   1d 14h     0.3%  120MB
 mybot       ○ stop    —      —          —     —
```

#### `agentctl auth list`

```
$ agentctl auth list
 CREDENTIAL              PROVIDER    TYPE    STATUS   AGENTS
 anthropic:default       anthropic   token   ✅ ok    rustclaw, openclaw
 anthropic:tonitang273   anthropic   token   ❌ 401   —
 anthropic:keychain      anthropic   oauth   ⚠️ ?     rustclaw
 openai:default          openai      token   ✅ ok    mybot

 Active: anthropic:default (rustclaw, openclaw)
```

#### `agentctl logs --all`

```
$ agentctl logs --all -f
[rustclaw  ] 10:02:43 INFO  Processing message from potato
[openclaw  ] 10:02:44 INFO  Gateway request: /v1/messages
[rustclaw  ] 10:02:45 INFO  LLM response streamed (1.2s, 340 tokens)
```

Color-coded by agent name. Timestamps normalized.

#### `agentctl health`

```
$ agentctl health
 AGENT       PROCESS   ENDPOINT          LATENCY   LAST CHECK
 rustclaw    ✅ alive   ✅ 200 OK         12ms      just now
 openclaw    ✅ alive   ✅ 200 OK         8ms       just now
 mybot       ❌ dead    ❌ unreachable    —         just now
```

#### `agentctl usage`

```
$ agentctl usage --period 24h
 AGENT       REQUESTS   INPUT TOK   OUTPUT TOK   COST (est)
 rustclaw    47         125,340     43,210       $2.84
 openclaw    312        890,100     234,500      $18.42
 TOTAL       359        1,015,440  277,710      $21.26
```

## 4. Configuration

### 4.1 Main Config: `~/.agentctl/config.toml`

```toml
[settings]
default_platform = "launchd"    # "launchd" | "systemd" | "process"
log_timestamp_format = "%H:%M:%S"
health_check_interval = 60      # seconds, for `agentctl watch` (future)

[[agents]]
name = "rustclaw"
kind = "launchd"
plist = "com.rustclaw.agent"
log_out = "~/.rustclaw/logs/rustclaw.log"
log_err = "~/.rustclaw/logs/rustclaw.err"
config = "~/rustclaw/rustclaw.yaml"
health_endpoint = "http://localhost:8081/api/health"
usage_endpoint = "http://localhost:8081/api/tokens"

  [agents.auth]
  format = "auth-profiles-json"             # how agent stores credentials
  path = "~/.rustclaw/auth-profiles.json"   # where agent reads credentials
  config_field = "auth_token"               # field in agent's main config to update
  config_path = "~/rustclaw/rustclaw.yaml"  # agent's main config file
  reload = "signal:SIGHUP"                  # how to notify agent of config change

[[agents]]
name = "openclaw"
kind = "launchd"
plist = "com.openclaw.gateway"
log_out = "~/.openclaw/logs/gateway.log"
config = "~/.openclaw/agents/main/agent/config.yaml"

  [agents.auth]
  format = "auth-profiles-json"
  path = "~/.openclaw/agents/main/agent/auth-profiles.json"
  reload = "restart"                        # must restart to pick up new auth

[[agents]]
name = "dev-bot"
kind = "process"
command = ["python", "-m", "mybot", "--config", "./bot.yaml"]
workdir = "~/projects/mybot"
log_out = "~/projects/mybot/bot.log"
env = { OPENAI_API_KEY = "${auth:openai:default}" }

  [agents.auth]
  format = "env"                            # credential injected via env var
  env_var = "OPENAI_API_KEY"
```

### 4.2 Auth Pool: `~/.agentctl/auth.toml`

The auth pool is the **single source of truth** for all credentials. It mirrors the existing `auth-profiles.json` structure (profiles + order + usageStats) so import is lossless.

```toml
[pool]

  [pool."anthropic:default"]
  provider = "anthropic"
  type = "token"
  token = "sk-ant-..."

  [pool."anthropic:tonitang273"]
  provider = "anthropic"
  type = "token"
  token = "sk-ant-..."

  [pool."anthropic:keychain"]
  provider = "anthropic"
  type = "oauth"
  keychain_service = "com.anthropic.claude"  # macOS Keychain reference

  [pool."openai:default"]
  provider = "openai"
  type = "token"
  token = "sk-..."

[defaults]
anthropic = "anthropic:default"   # default credential per provider
openai = "openai:default"

# Fallback order per provider (used by `auth use --all` or auto-rotation)
[order]
anthropic = ["anthropic:tonitang273", "anthropic:keychain", "anthropic:default"]
openai = ["openai:default"]

# Synced from agent usage stats on `auth sync` / `auth import`
[usage_stats]
  [usage_stats."anthropic:keychain"]
  last_used = 1775000762123
  error_count = 0

  [usage_stats."anthropic:tonitang273"]
  cooldown_until = 1775049093813
  error_count = 1
```

### 4.3 Auth Sync Formats

agentctl needs to write credentials into each agent's native format. Supported formats:

| Format | Description | Example |
|--------|-------------|---------|
| `auth-profiles-json` | OpenClaw/RustClaw JSON format with profiles, order, usageStats | `auth-profiles.json` |
| `yaml-field` | Update a specific field in a YAML config | `rustclaw.yaml` → `auth_token: ...` |
| `env` | Set environment variable (via plist/unit env or .env file) | `OPENAI_API_KEY=...` |
| `json-field` | Update a specific field in a JSON config | `config.json` → `api_key: ...` |
| `dotenv` | Write to a `.env` file | `.env` → `API_KEY=...` |

New formats can be added by implementing the `AuthWriter` trait.

### 4.4 Agent Discovery (`agentctl init`)

Interactive setup that auto-discovers existing agents:

```
$ agentctl init
🔍 Scanning for AI agents...

Found launchd services:
  ✅ com.rustclaw.agent (running, PID 1234)
  ✅ com.openclaw.gateway (running, PID 5678)

Found auth profiles:
  📄 ~/.rustclaw/auth-profiles.json (3 profiles)
  📄 ~/.openclaw/agents/main/agent/auth-profiles.json (4 profiles)

Register com.rustclaw.agent as "rustclaw"? [Y/n] y
  Log path [~/.rustclaw/logs/rustclaw.log]:
  Health endpoint [http://localhost:8081/api/health]:
  Auth config [~/.rustclaw/auth-profiles.json]:

Import 5 unique credentials into auth pool? [Y/n] y

✅ Config written to ~/.agentctl/config.toml
✅ Auth pool written to ~/.agentctl/auth.toml
```

Discovery searches:
1. `~/Library/LaunchAgents/*.plist` — scan for agent-like services
2. `~/.*/auth-profiles.json` — find auth configs
3. `/etc/systemd/user/*.service` — Linux systemd units
4. Common locations: `~/.rustclaw/`, `~/.openclaw/`, `~/.clawd/`

## 5. Internal Architecture (Rust)

```
src/
├── main.rs                 # CLI entry (clap)
├── config.rs               # Config loading & validation (~ expansion, defaults)
├── registry.rs             # Agent registry (list, lookup, validate)
├── auth/
│   ├── mod.rs              # Auth pool management
│   ├── pool.rs             # Credential CRUD + order + usage_stats
│   ├── sync.rs             # Push credentials to agents (bidirectional)
│   ├── test.rs             # Credential testing (Anthropic, OpenAI API calls)
│   └── writers/
│       ├── mod.rs           # AuthWriter trait
│       ├── auth_profiles.rs # auth-profiles.json format (preserves order, usageStats)
│       ├── yaml_field.rs    # YAML field update
│       ├── env.rs           # Environment variable
│       └── dotenv.rs        # .env file
├── platform/
│   ├── mod.rs              # Platform trait (start/stop/restart/status)
│   ├── launchd.rs          # macOS launchd adapter
│   ├── systemd.rs          # Linux systemd adapter
│   └── process.rs          # Raw process management (fallback)
├── logs.rs                 # Log tailing & interleaving
├── health.rs               # Health checking (process + HTTP endpoint)
├── monitor.rs              # Continuous monitoring daemon + alert routing
├── alert.rs                # Alert channels (Telegram Bot API, file log, stdout)
├── usage.rs                # Token usage aggregation
└── output.rs               # Formatting (table, JSON, color)
```

### 5.1 Key Traits

```rust
/// Platform adapter for process lifecycle management
trait Platform {
    fn start(&self, agent: &AgentConfig) -> Result<()>;
    fn stop(&self, agent: &AgentConfig) -> Result<()>;
    fn restart(&self, agent: &AgentConfig) -> Result<()>;
    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus>;
    fn pid(&self, agent: &AgentConfig) -> Result<Option<u32>>;
}

/// Auth credential writer for different agent config formats
trait AuthWriter {
    fn write_credential(&self, agent: &AgentConfig, credential: &Credential) -> Result<()>;
    fn read_current(&self, agent: &AgentConfig) -> Result<Option<String>>;
}

/// Usage data source (agent exposes usage via HTTP or file)
trait UsageSource {
    fn fetch_usage(&self, agent: &AgentConfig, period: Duration) -> Result<UsageData>;
}
```

### 5.2 Dependencies

```toml
[dependencies]
clap = { version = "4", features = ["derive"] }
serde = { version = "1", features = ["derive"] }
toml = "0.8"
serde_json = "1"
serde_yaml = "0.9"
reqwest = { version = "0.12", default-features = false, features = ["json", "rustls-tls"] }
tokio = { version = "1", features = ["rt", "macros"] }  # Only for auth test HTTP calls
colored = "2"                   # Terminal colors
tabled = "0.17"                 # Table formatting
nix = { version = "0.29", features = ["signal", "process"] }  # Unix process ops
dirs = "5"                      # XDG/home directory resolution
shellexpand = "3"               # ~ and $VAR expansion in config paths
plist = "1"                     # Parse launchd plist files for discovery
anyhow = "1"                    # Error handling
```

Note: No `notify` crate needed — `logs -f` uses simple `tail -f` via `std::process::Command` or periodic file polling. Keeps the dependency tree small.

### 5.3 Platform Adapter: launchd (macOS)

```rust
impl Platform for LaunchdPlatform {
    fn start(&self, agent: &AgentConfig) -> Result<()> {
        // launchctl kickstart gui/{uid}/{plist_label}
        let uid = nix::unistd::getuid();
        Command::new("launchctl")
            .args(["kickstart", &format!("gui/{uid}/{}", agent.plist)])
            .status()?;
        Ok(())
    }

    fn stop(&self, agent: &AgentConfig) -> Result<()> {
        // launchctl kill SIGTERM gui/{uid}/{plist_label}
        let uid = nix::unistd::getuid();
        Command::new("launchctl")
            .args(["kill", "SIGTERM", &format!("gui/{uid}/{}", agent.plist)])
            .status()?;
        Ok(())
    }

    fn restart(&self, agent: &AgentConfig) -> Result<()> {
        // launchctl kickstart -k (kill + restart)
        let uid = nix::unistd::getuid();
        Command::new("launchctl")
            .args(["kickstart", "-k", &format!("gui/{uid}/{}", agent.plist)])
            .status()?;
        Ok(())
    }

    fn status(&self, agent: &AgentConfig) -> Result<AgentStatus> {
        // launchctl print gui/{uid}/{plist_label}
        // Parse output for PID, exit status, state
        let uid = nix::unistd::getuid();
        let output = Command::new("launchctl")
            .args(["print", &format!("gui/{uid}/{}", agent.plist)])
            .output()?;
        parse_launchctl_print(&output.stdout)
    }
}
```

### 5.4 Auth Sync Flow

Sync is **bidirectional**:
- `auth use` / `auth sync` → **pool → agents** (push)
- `auth import` → **agents → pool** (pull)

```
agentctl auth use <name>
    │
    ├─ 1. Validate credential exists in pool
    ├─ 2. Test credential against provider API (optional, --no-test to skip)
    ├─ 3. For each agent that uses this provider:
    │      ├─ Resolve AuthWriter for agent's auth.format
    │      ├─ writer.write_credential(agent, credential)
    │      │     ├─ auth-profiles-json: update order (move to front), preserve usageStats
    │      │     ├─ yaml-field: update YAML field in agent config
    │      │     └─ env: update plist/unit env vars
    │      └─ Reload agent:
    │            ├─ signal:SIGHUP → send signal (hot reload)
    │            ├─ restart → full restart via Platform
    │            └─ none → just write, agent watches config
    └─ 4. Report results per agent
```

**Auth-profiles-json writer details:** The existing format has `profiles`, `order`, `lastGood`, and `usageStats` fields. The writer must:
1. Move the selected credential to front of `order[provider]`
2. Update `lastGood[provider]` to the selected credential
3. Preserve `usageStats` (never overwrite — agents manage these)
4. Preserve all other profiles (only reorder, never delete)
5. Also update `auth_token` field in `rustclaw.yaml` (same as `auth-switch` does today)

## 6. Migration Path

### 6.1 From `auth-switch` script

`agentctl auth import` reads existing `auth-profiles.json` files and populates the auth pool:

```
$ agentctl auth import ~/.rustclaw/auth-profiles.json
Imported 3 credentials: anthropic:default, anthropic:tonitang273, anthropic:keychain
```

The old `auth-switch` script can be aliased:
```bash
alias auth-switch='agentctl auth'
```

### 6.2 From raw launchctl

Existing plist files stay untouched. agentctl wraps `launchctl` commands — it doesn't manage plist files directly (unless `agentctl install` is added later).

## 7. Implementation Checklist (v1.0 — All Features)

### Core
- [ ] Config format & loading (`~/.agentctl/config.toml` + `auth.toml`)
- [ ] Agent registry (list, lookup, validate)
- [ ] `agentctl init` — auto-discovery of launchd services + auth-profiles.json

### Process Management
- [ ] launchd platform adapter (start/stop/restart/status via `launchctl`)
- [ ] systemd platform adapter (start/stop/restart/status via `systemctl`)
- [ ] process adapter (raw spawn + PID file tracking, for dev/custom agents)
- [ ] `agentctl status` — table with PID, uptime, CPU, mem
- [ ] `agentctl start/stop/restart <agent>`

### Auth Management
- [ ] Auth pool CRUD (list/add/remove) with order + usage_stats
- [ ] `agentctl auth use <name>` — switch + sync to all agents
- [ ] `agentctl auth test [name]` — validate credentials against provider APIs
- [ ] `agentctl auth sync` — push pool → agent configs
- [ ] `agentctl auth import <path>` — pull agent configs → pool
- [ ] AuthWriter: `auth-profiles-json` (preserves order, lastGood, usageStats)
- [ ] AuthWriter: `yaml-field`
- [ ] AuthWriter: `env` (plist/unit env vars)
- [ ] AuthWriter: `dotenv` (.env file)
- [ ] AuthWriter: `json-field`

### Logs
- [ ] `agentctl logs <agent>` — show recent logs
- [ ] `agentctl logs <agent> -f` — follow/tail
- [ ] `agentctl logs --all` — interleaved multi-agent logs, color-coded

### Monitoring & Alerts
- [ ] `agentctl health [agent]` — process alive + HTTP endpoint check
- [ ] `agentctl usage [agent]` — token usage aggregation + cost estimates
- [ ] `agentctl monitor --daemon` — continuous health monitoring loop
- [ ] `agentctl monitor --once` — single check pass (for launchd/cron scheduling)
- [ ] Alert router — Telegram Bot API + file log + stdout
- [ ] Alert throttling (suppress repeats, recovery notifications)
- [ ] Auto-restart on failure (before alerting)

### Bot Setup
- [ ] `agentctl bot setup --token <token>` — configure a Telegram bot after creation
  - `setWebhook` (if needed)
  - `setMyCommands`
  - `setBotDescription`
  - Write token into agentctl config
  - Send test message to verify

### Output
- [ ] `--json` flag on all commands (for scripting / RustClaw skill integration)
- [ ] Colored table output for terminal
- [ ] `agentctl config show` — print resolved config
- [ ] `agentctl config edit` — open in $EDITOR

### Future (post v1.0)
- [ ] `agentctl dashboard` — TUI with live status (ratatui)
- [ ] `agentctl install <agent>` — generate plist/unit file from config
- [ ] `agentctl update <agent>` — pull & rebuild agent binary
- [ ] Agent groups (start/stop groups together)
- [ ] Credential rotation — automatic token refresh scheduling
- [ ] `agentctl proxy` — local auth proxy (agents call localhost, proxy injects real token)

## 8. Scope Clarification

### What agentctl manages
agentctl manages **top-level agent daemons** — independent processes like RustClaw, OpenClaw gateway, custom bots. Each is a separate OS-level service (launchd/systemd/process).

### What agentctl does NOT manage
**Sub-agents** (specialists/workers spawned by a main agent) inherit auth from their parent agent internally. For example, RustClaw's coder/researcher specialists use the same token pool as the main RustClaw process. This is entirely within the agent framework and invisible to agentctl.

## 9. Open Questions

1. **Auth pool storage** — Plain TOML with tokens in cleartext? Or encrypt with macOS Keychain / `age`? MVP: cleartext with `chmod 600`. Later: Keychain integration.

2. **Usage data source** — Not all agents expose HTTP usage endpoints. Alternative: parse log files for API call patterns. Or: agentctl proxy that intercepts and counts.

3. **Agent config hot-reload** — Some agents watch their config files (RustClaw does). Others need restart. The `reload` field handles this, but it requires the user to know their agent's behavior.

4. **Multi-provider auth** — An agent may use multiple providers simultaneously (e.g. Anthropic for main LLM + OpenAI for embeddings). `auth use` switches one provider at a time: `agentctl auth use anthropic:tonitang273` only affects Anthropic credentials. Per-agent provider mapping is defined in the agent's own config, not in agentctl.

## 10. Monitor & Alert System

### 10.1 Health Checks

`agentctl monitor` runs as a lightweight daemon (or launchd periodic task) that checks:

| Check | Method | Frequency |
|-------|--------|-----------|
| Process alive | PID exists, launchctl print | 30s |
| HTTP health | GET `health_endpoint` | 60s |
| Auth validity | Test current credential against API | 5min |
| Token usage | Query agent usage API, detect spikes | 5min |
| Auto-restart count | launchd restart count exceeding threshold | 60s |

### 10.2 Alert Channels

```toml
# ~/.agentctl/config.toml

[monitor]
interval = 60                      # base check interval in seconds
auto_restart = true                 # attempt restart on failure before alerting

[monitor.alerts]
telegram_bot_token = "bot123:ABC..."
telegram_chat_id = "7539582820"    # potato's Telegram user ID
# Future: webhook, email, desktop notification
```

**Alert events:**
- 🔴 `{agent} is down` — process not running, auto-restart failed
- 🔴 `{agent} health check failed` — HTTP endpoint not responding for >2 checks
- ⚠️ `{agent} auth failing` — credential returning 401/403, auto-switched to fallback
- ⚠️ `{agent} usage spike` — token consumption >2x normal rate
- ✅ `{agent} recovered` — came back after an alert (clear notification)
- ℹ️ `{agent} auto-restarted` — was down, agentctl restarted it successfully

**Alert throttling:**
- Same alert type for same agent: suppress repeats for 5 minutes
- Recovery notification after 2 consecutive healthy checks

### 10.3 Telegram Integration

Two modes of interaction:

**A. Push alerts (agentctl → Telegram)**

agentctl directly calls Telegram Bot API. It uses its **own bot token** (not RustClaw's bot), so alerts work even if RustClaw is the one that's down.

```
agentctl monitor --daemon          # run as background daemon
agentctl monitor --once            # single check (for launchd plist scheduling)
```

**B. Interactive commands (Telegram → agentctl via RustClaw)**

A RustClaw skill (`skills/agentctl/SKILL.md`) that lets you control agentctl from Telegram:

```
User: "agent status"          →  exec `agentctl status --json` → formatted reply
User: "restart openclaw"      →  exec `agentctl restart openclaw` → confirm
User: "auth status"           →  exec `agentctl auth list --json` → formatted reply
User: "switch to tonitang273" →  exec `agentctl auth use anthropic:tonitang273` → report
```

Trigger patterns: `agent status`, `agent restart`, `auth status`, `auth switch`, `auth list`

### 10.4 Monitor Architecture

```
┌──────────────────────────────────────────────────────────┐
│                   agentctl monitor                        │
│                                                          │
│  ┌─────────┐  ┌─────────┐  ┌─────────┐  ┌───────────┐  │
│  │ Process  │  │  HTTP   │  │  Auth   │  │  Usage    │  │
│  │ Checker  │  │ Checker │  │ Checker │  │ Checker   │  │
│  └────┬─────┘  └────┬────┘  └────┬────┘  └─────┬─────┘  │
│       └──────────────┴───────────┴──────────────┘        │
│                          │                                │
│                   ┌──────▼──────┐                         │
│                   │ Alert Router │                        │
│                   └──────┬──────┘                         │
│                          │                                │
│              ┌───────────┼───────────┐                    │
│              ▼           ▼           ▼                    │
│       ┌──────────┐ ┌─────────┐ ┌─────────┐              │
│       │ Telegram │ │  File   │ │ Stdout  │              │
│       │ Bot API  │ │  Log    │ │ (--once)│              │
│       └──────────┘ └─────────┘ └─────────┘              │
└──────────────────────────────────────────────────────────┘
```

### 10.5 Implementation Note

The monitor should use a **separate bot token** from RustClaw. If RustClaw is down, you still need to receive alerts. agentctl's bot only sends messages — it doesn't need to receive or handle conversations.

pub mod command;
pub mod event;
pub mod ui;

use crate::auth::{self, AuthPool};
use crate::config::{self, AgentConfig, AppConfig};
use crate::health::{self, HealthResult};
use crate::platform::{self, AgentStatus};
use anyhow::Result;
use crossterm::{
    event::{self as ct_event, DisableMouseCapture, EnableMouseCapture},
    execute,
    terminal::{disable_raw_mode, enable_raw_mode, EnterAlternateScreen, LeaveAlternateScreen},
};
use ratatui::prelude::*;
use std::io;
use std::path::PathBuf;
use std::time::{Duration, Instant};

/// Active view in the TUI
#[derive(Debug, Clone, PartialEq)]
pub enum View {
    AgentList,
    AgentDetail,
    Logs,
    Health,
}

/// Dialog state for confirmations
#[derive(Debug, Clone)]
pub struct ConfirmDialog {
    pub title: String,
    pub message: String,
    pub action: ConfirmAction,
}

#[derive(Debug, Clone)]
pub enum ConfirmAction {
    Start(String),
    Stop(String),
    Restart(String),
}

/// Toast notification
#[derive(Debug, Clone)]
pub struct Toast {
    pub message: String,
    pub is_error: bool,
    pub expires: Instant,
}

/// Main TUI application state
pub struct App {
    pub config: AppConfig,
    pub config_path: PathBuf,
    pub statuses: Vec<AgentStatus>,
    pub health_results: Vec<HealthResult>,
    pub auth_pool: AuthPool,
    pub log_lines: Vec<String>,

    pub view: View,
    pub selected_agent: usize,
    pub show_help: bool,
    pub show_command_palette: bool,
    pub command_input: String,
    pub command_selected: usize,
    pub confirm_dialog: Option<ConfirmDialog>,
    pub toast: Option<Toast>,

    pub should_quit: bool,
    pub last_refresh: Instant,
    pub log_scroll: u16,
}

impl App {
    pub fn new(config_path: PathBuf) -> Result<Self> {
        let config = AppConfig::load(&config_path)?;
        let auth_path = config::auth_pool_path();
        let auth_pool = AuthPool::load(&auth_path).unwrap_or_default();

        Ok(Self {
            config,
            config_path,
            statuses: Vec::new(),
            health_results: Vec::new(),
            auth_pool,
            log_lines: Vec::new(),
            view: View::AgentList,
            selected_agent: 0,
            show_help: false,
            show_command_palette: false,
            command_input: String::new(),
            command_selected: 0,
            confirm_dialog: None,
            toast: None,
            should_quit: false,
            last_refresh: Instant::now() - Duration::from_secs(10), // force immediate refresh
            log_scroll: 0,
        })
    }

    /// Refresh agent statuses
    pub fn refresh_statuses(&mut self) {
        let mut statuses = Vec::new();
        for agent in &self.config.agents {
            match platform::create_platform(&agent.kind) {
                Ok(plat) => match plat.status(agent) {
                    Ok(s) => statuses.push(s),
                    Err(_) => statuses.push(AgentStatus {
                        name: agent.name.clone(),
                        running: false,
                        pid: None,
                        uptime: None,
                        cpu: None,
                        mem: None,
                        exit_code: None,
                    }),
                },
                Err(_) => statuses.push(AgentStatus {
                    name: agent.name.clone(),
                    running: false,
                    pid: None,
                    uptime: None,
                    cpu: None,
                    mem: None,
                    exit_code: None,
                }),
            }
        }
        self.statuses = statuses;
        self.last_refresh = Instant::now();
    }

    /// Get the currently selected agent config
    pub fn selected_agent_config(&self) -> Option<&AgentConfig> {
        self.config.agents.get(self.selected_agent)
    }

    /// Get the currently selected agent's status
    pub fn selected_agent_status(&self) -> Option<&AgentStatus> {
        self.statuses.get(self.selected_agent)
    }

    /// Load logs for the selected agent
    pub fn load_agent_logs(&mut self) {
        self.log_lines.clear();
        if let Some(agent) = self.selected_agent_config() {
            if let Some(log_path) = agent.log_out_path() {
                if log_path.exists() {
                    if let Ok(output) = std::process::Command::new("tail")
                        .args(["-n", "100", log_path.to_str().unwrap_or("")])
                        .output()
                    {
                        let content = String::from_utf8_lossy(&output.stdout);
                        self.log_lines = content.lines().map(|l| l.to_string()).collect();
                    }
                }
            }
        }
        self.log_scroll = 0;
    }

    /// Execute a confirmed action
    pub fn execute_action(&mut self, action: &ConfirmAction) {
        let result = match action {
            ConfirmAction::Start(name) => self.do_agent_action(name, "start"),
            ConfirmAction::Stop(name) => self.do_agent_action(name, "stop"),
            ConfirmAction::Restart(name) => self.do_agent_action(name, "restart"),
        };

        match result {
            Ok(msg) => self.show_toast(&msg, false),
            Err(e) => self.show_toast(&format!("Error: {}", e), true),
        }

        // Force refresh after action
        self.last_refresh = Instant::now() - Duration::from_secs(10);
    }

    fn do_agent_action(&self, agent_name: &str, action: &str) -> Result<String> {
        let agent = self
            .config
            .agents
            .iter()
            .find(|a| a.name.eq_ignore_ascii_case(agent_name))
            .ok_or_else(|| anyhow::anyhow!("Agent '{}' not found", agent_name))?;

        let plat = platform::create_platform(&agent.kind)?;

        match action {
            "start" => {
                plat.start(agent)?;
                Ok(format!("{} started", agent.name))
            }
            "stop" => {
                plat.stop(agent)?;
                Ok(format!("{} stopped", agent.name))
            }
            "restart" => {
                plat.restart(agent)?;
                Ok(format!("{} restarted", agent.name))
            }
            _ => anyhow::bail!("Unknown action: {}", action),
        }
    }

    pub fn show_toast(&mut self, message: &str, is_error: bool) {
        self.toast = Some(Toast {
            message: message.to_string(),
            is_error,
            expires: Instant::now() + Duration::from_secs(3),
        });
    }

    /// Clean up expired toast
    pub fn tick(&mut self) {
        if let Some(toast) = &self.toast {
            if Instant::now() >= toast.expires {
                self.toast = None;
            }
        }
    }
}

/// Run the TUI application
pub async fn run_tui(config_path: &PathBuf) -> Result<()> {
    let config_path = config_path.clone();
    // Install panic hook to restore terminal
    let original_hook = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |panic_info| {
        let _ = disable_raw_mode();
        let _ = execute!(io::stdout(), LeaveAlternateScreen, DisableMouseCapture);
        original_hook(panic_info);
    }));

    enable_raw_mode()?;
    let mut stdout = io::stdout();
    execute!(stdout, EnterAlternateScreen, EnableMouseCapture)?;
    let backend = CrosstermBackend::new(stdout);
    let mut terminal = Terminal::new(backend)?;

    let mut app = App::new(config_path)?;

    // Initial refresh
    app.refresh_statuses();

    // Run initial health check
    app.health_results = health::check_all_health(&app.config.agents).await;

    loop {
        terminal.draw(|f| ui::render(f, &app))?;

        // Poll for events with 250ms timeout
        if ct_event::poll(Duration::from_millis(250))? {
            let event = ct_event::read()?;
            event::handle_event(&mut app, event);
        }

        // Auto-refresh every 5 seconds
        if app.last_refresh.elapsed() >= Duration::from_secs(5) {
            app.refresh_statuses();
        }

        app.tick();

        if app.should_quit {
            break;
        }
    }

    // Restore terminal
    disable_raw_mode()?;
    execute!(
        terminal.backend_mut(),
        LeaveAlternateScreen,
        DisableMouseCapture
    )?;
    terminal.show_cursor()?;

    Ok(())
}

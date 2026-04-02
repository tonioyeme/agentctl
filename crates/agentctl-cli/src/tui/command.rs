use super::{App, ConfirmAction, ConfirmDialog, View};
use fuzzy_matcher::skim::SkimMatcherV2;
use fuzzy_matcher::FuzzyMatcher;

/// A command in the palette
#[derive(Debug, Clone)]
pub struct Command {
    pub label: String,
    pub description: String,
    pub action: CommandAction,
}

/// What a command does when executed
#[derive(Debug, Clone)]
pub enum CommandAction {
    StartAgent(String),
    StopAgent(String),
    RestartAgent(String),
    ViewLogs(String),
    ViewHealth,
    ViewAgentList,
    ViewAgentDetail,
    RunHealthChecks,
    RefreshStatus,
    OpenEditor,
    Quit,
}

/// Build the full command list based on current app state
fn build_commands(app: &App) -> Vec<Command> {
    let mut commands = vec![];

    // Agent-specific commands
    for agent in &app.config.agents {
        let name = &agent.name;

        commands.push(Command {
            label: format!("start {}", name),
            description: format!("Start the {} agent", name),
            action: CommandAction::StartAgent(name.clone()),
        });

        commands.push(Command {
            label: format!("stop {}", name),
            description: format!("Stop the {} agent", name),
            action: CommandAction::StopAgent(name.clone()),
        });

        commands.push(Command {
            label: format!("restart {}", name),
            description: format!("Restart the {} agent", name),
            action: CommandAction::RestartAgent(name.clone()),
        });

        commands.push(Command {
            label: format!("logs {}", name),
            description: format!("View logs for {}", name),
            action: CommandAction::ViewLogs(name.clone()),
        });
    }

    // Global commands
    commands.push(Command {
        label: "status".into(),
        description: "View agent list with status".into(),
        action: CommandAction::ViewAgentList,
    });

    commands.push(Command {
        label: "health".into(),
        description: "Run health checks on all agents".into(),
        action: CommandAction::RunHealthChecks,
    });

    commands.push(Command {
        label: "auth".into(),
        description: "View health & auth panel".into(),
        action: CommandAction::ViewHealth,
    });

    commands.push(Command {
        label: "refresh".into(),
        description: "Refresh agent statuses".into(),
        action: CommandAction::RefreshStatus,
    });

    commands.push(Command {
        label: "config edit".into(),
        description: "Open config in $EDITOR".into(),
        action: CommandAction::OpenEditor,
    });

    commands.push(Command {
        label: "quit".into(),
        description: "Exit agentctl TUI".into(),
        action: CommandAction::Quit,
    });

    commands
}

/// Get filtered commands based on search input
pub fn get_filtered_commands(query: &str, app: &App) -> Vec<Command> {
    let commands = build_commands(app);

    if query.is_empty() {
        return commands;
    }

    let matcher = SkimMatcherV2::default();

    let mut scored: Vec<(i64, Command)> = commands
        .into_iter()
        .filter_map(|cmd| {
            let search_str = format!("{} {}", cmd.label, cmd.description);
            matcher
                .fuzzy_match(&search_str, query)
                .map(|score| (score, cmd))
        })
        .collect();

    scored.sort_by(|a, b| b.0.cmp(&a.0));
    scored.into_iter().map(|(_, cmd)| cmd).collect()
}

/// Execute a command action
pub fn execute_command(app: &mut App, action: &CommandAction) {
    match action {
        CommandAction::StartAgent(name) => {
            app.confirm_dialog = Some(ConfirmDialog {
                title: "Start Agent".into(),
                message: format!("Start {}?", name),
                action: ConfirmAction::Start(name.clone()),
            });
        }
        CommandAction::StopAgent(name) => {
            app.confirm_dialog = Some(ConfirmDialog {
                title: "Stop Agent".into(),
                message: format!("Stop {}?", name),
                action: ConfirmAction::Stop(name.clone()),
            });
        }
        CommandAction::RestartAgent(name) => {
            app.confirm_dialog = Some(ConfirmDialog {
                title: "Restart Agent".into(),
                message: format!("Restart {}?", name),
                action: ConfirmAction::Restart(name.clone()),
            });
        }
        CommandAction::ViewLogs(name) => {
            // Find agent index
            if let Some(idx) = app.config.agents.iter().position(|a| a.name == *name) {
                app.selected_agent = idx;
                app.load_agent_logs();
                app.view = View::Logs;
            }
        }
        CommandAction::ViewHealth => {
            app.view = View::Health;
        }
        CommandAction::ViewAgentList => {
            app.view = View::AgentList;
        }
        CommandAction::ViewAgentDetail => {
            app.view = View::AgentDetail;
        }
        CommandAction::RunHealthChecks => {
            app.view = View::Health;
            app.show_toast("Running health checks...", false);
            let agents = app.config.agents.clone();
            let rt = tokio::runtime::Handle::current();
            let results = rt.block_on(async { crate::health::check_all_health(&agents).await });
            app.health_results = results;
            app.show_toast("Health checks complete", false);
        }
        CommandAction::RefreshStatus => {
            app.refresh_statuses();
            app.show_toast("Status refreshed", false);
        }
        CommandAction::OpenEditor => {
            let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vim".to_string());
            app.show_toast(
                &format!("Run: {} {}", editor, app.config_path.display()),
                false,
            );
        }
        CommandAction::Quit => {
            app.should_quit = true;
        }
    }
}

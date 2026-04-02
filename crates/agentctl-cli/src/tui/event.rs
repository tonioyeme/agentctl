use super::{App, ConfirmAction, ConfirmDialog, View};
use crossterm::event::{Event, KeyCode, KeyEvent, KeyModifiers};

/// Handle a crossterm event
pub fn handle_event(app: &mut App, event: Event) {
    if let Event::Key(key) = event {
        // Confirm dialog takes priority
        if app.confirm_dialog.is_some() {
            handle_confirm_key(app, key);
            return;
        }

        // Command palette takes priority
        if app.show_command_palette {
            handle_command_palette_key(app, key);
            return;
        }

        // Help overlay
        if app.show_help {
            handle_help_key(app, key);
            return;
        }

        // View-specific handling
        match &app.view {
            View::AgentList => handle_agent_list_key(app, key),
            View::AgentDetail => handle_agent_detail_key(app, key),
            View::Logs => handle_logs_key(app, key),
            View::Health => handle_health_key(app, key),
        }
    }
}

fn handle_confirm_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Char('y') | KeyCode::Char('Y') => {
            if let Some(dialog) = app.confirm_dialog.take() {
                app.execute_action(&dialog.action);
            }
        }
        KeyCode::Char('n') | KeyCode::Char('N') | KeyCode::Esc => {
            app.confirm_dialog = None;
        }
        _ => {}
    }
}

fn handle_command_palette_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.show_command_palette = false;
            app.command_input.clear();
            app.command_selected = 0;
        }
        KeyCode::Enter => {
            let commands = super::command::get_filtered_commands(&app.command_input, app);
            if let Some(cmd) = commands.get(app.command_selected) {
                let action = cmd.action.clone();
                app.show_command_palette = false;
                app.command_input.clear();
                app.command_selected = 0;
                super::command::execute_command(app, &action);
            }
        }
        KeyCode::Up => {
            if app.command_selected > 0 {
                app.command_selected -= 1;
            }
        }
        KeyCode::Down => {
            let commands = super::command::get_filtered_commands(&app.command_input, app);
            if app.command_selected + 1 < commands.len() {
                app.command_selected += 1;
            }
        }
        KeyCode::Backspace => {
            app.command_input.pop();
            app.command_selected = 0;
        }
        KeyCode::Char(c) => {
            app.command_input.push(c);
            app.command_selected = 0;
        }
        _ => {}
    }
}

fn handle_help_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc | KeyCode::Char('?') | KeyCode::Char('q') => {
            app.show_help = false;
        }
        _ => {}
    }
}

fn handle_agent_list_key(app: &mut App, key: KeyEvent) {
    match key.code {
        // Quit
        KeyCode::Char('q') => app.should_quit = true,
        KeyCode::Char('c') if key.modifiers.contains(KeyModifiers::CONTROL) => {
            app.should_quit = true;
        }

        // Navigation
        KeyCode::Char('j') | KeyCode::Down => {
            if !app.statuses.is_empty() && app.selected_agent < app.statuses.len() - 1 {
                app.selected_agent += 1;
            }
        }
        KeyCode::Char('k') | KeyCode::Up => {
            if app.selected_agent > 0 {
                app.selected_agent -= 1;
            }
        }

        // Enter detail view
        KeyCode::Enter => {
            if !app.config.agents.is_empty() {
                app.load_agent_logs();
                app.view = View::AgentDetail;
            }
        }

        // Actions
        KeyCode::Char('s') => action_start(app),
        KeyCode::Char('x') => action_stop(app),
        KeyCode::Char('r') => action_restart(app),
        KeyCode::Char('l') => {
            app.load_agent_logs();
            app.view = View::Logs;
        }
        KeyCode::Char('h') => {
            app.view = View::Health;
        }

        // Overlays
        KeyCode::Char('/') => {
            app.show_command_palette = true;
            app.command_input.clear();
            app.command_selected = 0;
        }
        KeyCode::Char('?') => {
            app.show_help = true;
        }

        // Edit config
        KeyCode::Char('e') => {
            open_editor(app);
        }

        _ => {}
    }
}

fn handle_agent_detail_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.view = View::AgentList;
        }
        KeyCode::Char('q') => app.should_quit = true,

        // Actions on selected agent
        KeyCode::Char('s') => action_start(app),
        KeyCode::Char('x') => action_stop(app),
        KeyCode::Char('r') => action_restart(app),

        // Switch to logs/health
        KeyCode::Char('l') | KeyCode::Tab => {
            app.load_agent_logs();
            app.view = View::Logs;
        }
        KeyCode::Char('h') => {
            app.view = View::Health;
        }

        // Command palette
        KeyCode::Char('/') => {
            app.show_command_palette = true;
            app.command_input.clear();
            app.command_selected = 0;
        }
        KeyCode::Char('?') => {
            app.show_help = true;
        }

        _ => {}
    }
}

fn handle_logs_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.view = View::AgentDetail;
        }
        KeyCode::Char('q') => app.should_quit = true,

        // Scroll
        KeyCode::Up | KeyCode::Char('k') => {
            if app.log_scroll > 1 {
                app.log_scroll -= 1;
            } else {
                app.log_scroll = 1; // 1 means "not at bottom"
            }
        }
        KeyCode::Down | KeyCode::Char('j') => {
            app.log_scroll = app.log_scroll.saturating_add(1);
        }

        // Refresh
        KeyCode::Char('r') => {
            app.load_agent_logs();
        }

        _ => {}
    }
}

fn handle_health_key(app: &mut App, key: KeyEvent) {
    match key.code {
        KeyCode::Esc => {
            app.view = View::AgentList;
        }
        KeyCode::Char('q') => app.should_quit = true,

        // Refresh health (spawn async task — for now, synchronous is fine since it's quick)
        KeyCode::Char('r') => {
            // We'll mark for refresh — actual check happens in the run loop
            app.show_toast("Running health checks...", false);
            // Synchronous health check using a blocking approach
            let agents = app.config.agents.clone();
            let rt = tokio::runtime::Handle::current();
            match rt.block_on(async { crate::health::check_all_health(&agents).await }) {
                results => {
                    app.health_results = results;
                    app.show_toast("Health checks complete", false);
                }
            }
        }

        _ => {}
    }
}

// ─── Action Helpers ─────────────────────────────────────────────────────

fn action_start(app: &mut App) {
    if let Some(agent) = app.selected_agent_config() {
        let name = agent.name.clone();
        app.confirm_dialog = Some(ConfirmDialog {
            title: "Start Agent".into(),
            message: format!("Start {}?", name),
            action: ConfirmAction::Start(name),
        });
    }
}

fn action_stop(app: &mut App) {
    if let Some(agent) = app.selected_agent_config() {
        let name = agent.name.clone();
        app.confirm_dialog = Some(ConfirmDialog {
            title: "Stop Agent".into(),
            message: format!("Stop {}?", name),
            action: ConfirmAction::Stop(name),
        });
    }
}

fn action_restart(app: &mut App) {
    if let Some(agent) = app.selected_agent_config() {
        let name = agent.name.clone();
        app.confirm_dialog = Some(ConfirmDialog {
            title: "Restart Agent".into(),
            message: format!("Restart {}?", name),
            action: ConfirmAction::Restart(name),
        });
    }
}

fn open_editor(app: &mut App) {
    let editor = std::env::var("EDITOR").unwrap_or_else(|_| "vim".to_string());

    // We need to restore terminal, run editor, then re-enter
    // For simplicity, just show a toast
    app.show_toast(&format!("Run: {} {}", editor, app.config_path.display()), false);
}

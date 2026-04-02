use super::{App, View};
use ratatui::prelude::*;
use ratatui::widgets::*;

/// Main render function
pub fn render(f: &mut Frame, app: &App) {
    // Check for overlays first
    if app.show_help {
        render_help_overlay(f, app);
        return;
    }

    if app.show_command_palette {
        render_with_command_palette(f, app);
        return;
    }

    if app.confirm_dialog.is_some() {
        render_with_confirm(f, app);
        return;
    }

    match &app.view {
        View::AgentList => render_agent_list(f, app),
        View::AgentDetail => render_agent_detail(f, app),
        View::Logs => render_logs_view(f, app),
        View::Health => render_health_view(f, app),
    }

    // Render toast on top if present
    if let Some(toast) = &app.toast {
        render_toast(f, toast);
    }
}

/// Render the main agent list view
fn render_agent_list(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3), // Title
            Constraint::Min(5),   // Agent table
            Constraint::Length(1), // Status bar
        ])
        .split(f.area());

    // Title
    let title = Paragraph::new("  agentctl — AI Agent Process Manager")
        .style(Style::default().fg(Color::Cyan).bold())
        .block(Block::default().borders(Borders::BOTTOM).border_style(Style::default().fg(Color::DarkGray)));
    f.render_widget(title, chunks[0]);

    // Agent table
    let header = Row::new(vec!["", "Agent", "PID", "Uptime", "CPU", "Mem"])
        .style(Style::default().fg(Color::Yellow).bold())
        .bottom_margin(1);

    let rows: Vec<Row> = app
        .statuses
        .iter()
        .enumerate()
        .map(|(i, s)| {
            let status_icon = if s.running { "● " } else { "○ " };
            let style = if i == app.selected_agent {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else if s.running {
                Style::default().fg(Color::Green)
            } else {
                Style::default().fg(Color::Red)
            };

            Row::new(vec![
                status_icon.to_string(),
                s.name.clone(),
                s.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".into()),
                s.uptime.clone().unwrap_or_else(|| "—".into()),
                s.cpu.clone().unwrap_or_else(|| "—".into()),
                s.mem.clone().unwrap_or_else(|| "—".into()),
            ])
            .style(style)
        })
        .collect();

    let widths = [
        Constraint::Length(3),
        Constraint::Min(15),
        Constraint::Length(8),
        Constraint::Length(10),
        Constraint::Length(8),
        Constraint::Length(8),
    ];

    let table = Table::new(rows, widths)
        .header(header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(" Agents ")
                .title_style(Style::default().fg(Color::White).bold()),
        )
        .row_highlight_style(Style::default().bg(Color::DarkGray));

    f.render_widget(table, chunks[1]);

    // Status bar
    let status = render_status_bar(app);
    f.render_widget(status, chunks[2]);
}

/// Render agent detail view
fn render_agent_detail(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),  // Title
            Constraint::Length(8),  // Info panel
            Constraint::Min(5),    // Logs
            Constraint::Length(1),  // Status bar
        ])
        .split(f.area());

    let agent_name = app
        .selected_agent_config()
        .map(|a| a.name.as_str())
        .unwrap_or("?");

    // Title
    let title = Paragraph::new(format!("  Agent: {}", agent_name))
        .style(Style::default().fg(Color::Cyan).bold())
        .block(Block::default().borders(Borders::BOTTOM).border_style(Style::default().fg(Color::DarkGray)));
    f.render_widget(title, chunks[0]);

    // Info panel
    let status = app.selected_agent_status();
    let agent = app.selected_agent_config();

    let mut info_lines = vec![];
    if let Some(s) = status {
        let status_str = if s.running { "● Running" } else { "○ Stopped" };
        info_lines.push(Line::from(vec![
            Span::styled("  Status: ", Style::default().fg(Color::Yellow)),
            Span::styled(
                status_str,
                Style::default().fg(if s.running { Color::Green } else { Color::Red }),
            ),
        ]));

        if let Some(pid) = s.pid {
            info_lines.push(Line::from(vec![
                Span::styled("  PID:    ", Style::default().fg(Color::Yellow)),
                Span::raw(pid.to_string()),
            ]));
        }

        if let Some(uptime) = &s.uptime {
            info_lines.push(Line::from(vec![
                Span::styled("  Uptime: ", Style::default().fg(Color::Yellow)),
                Span::raw(uptime.clone()),
            ]));
        }

        if let (Some(cpu), Some(mem)) = (&s.cpu, &s.mem) {
            info_lines.push(Line::from(vec![
                Span::styled("  CPU:    ", Style::default().fg(Color::Yellow)),
                Span::raw(format!("{}  Mem: {}", cpu, mem)),
            ]));
        }
    }

    if let Some(a) = agent {
        info_lines.push(Line::from(vec![
            Span::styled("  Kind:   ", Style::default().fg(Color::Yellow)),
            Span::raw(a.kind.clone()),
        ]));

        if let Some(ep) = &a.health_endpoint {
            info_lines.push(Line::from(vec![
                Span::styled("  Health: ", Style::default().fg(Color::Yellow)),
                Span::raw(ep.clone()),
            ]));
        }
    }

    let info = Paragraph::new(info_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .title(" Info ")
            .title_style(Style::default().fg(Color::White).bold()),
    );
    f.render_widget(info, chunks[1]);

    // Logs panel
    render_log_panel(f, app, chunks[2]);

    // Status bar
    let status = Paragraph::new(
        " Esc=back  s=start  x=stop  r=restart  l=logs  h=health  /=command  ?=help",
    )
    .style(Style::default().bg(Color::DarkGray).fg(Color::White));
    f.render_widget(status, chunks[3]);

    // Toast
    if let Some(toast) = &app.toast {
        render_toast(f, toast);
    }
}

/// Render logs view
fn render_logs_view(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Min(5),
            Constraint::Length(1),
        ])
        .split(f.area());

    let agent_name = app
        .selected_agent_config()
        .map(|a| a.name.as_str())
        .unwrap_or("?");

    let title = Paragraph::new(format!("  Logs: {}", agent_name))
        .style(Style::default().fg(Color::Cyan).bold())
        .block(Block::default().borders(Borders::BOTTOM).border_style(Style::default().fg(Color::DarkGray)));
    f.render_widget(title, chunks[0]);

    render_log_panel(f, app, chunks[1]);

    let status = Paragraph::new(" Esc=back  ↑/↓=scroll  r=refresh")
        .style(Style::default().bg(Color::DarkGray).fg(Color::White));
    f.render_widget(status, chunks[2]);
}

/// Render health view
fn render_health_view(f: &mut Frame, app: &App) {
    let chunks = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Length(3),
            Constraint::Percentage(50),
            Constraint::Percentage(50),
            Constraint::Length(1),
        ])
        .split(f.area());

    let title = Paragraph::new("  Health & Auth")
        .style(Style::default().fg(Color::Cyan).bold())
        .block(Block::default().borders(Borders::BOTTOM).border_style(Style::default().fg(Color::DarkGray)));
    f.render_widget(title, chunks[0]);

    // Health results
    let health_rows: Vec<Row> = app
        .health_results
        .iter()
        .map(|h| {
            let icon = if h.process_alive { "✅" } else { "❌" };
            let endpoint = match h.endpoint_ok {
                Some(true) => "✅",
                Some(false) => "❌",
                None => "—",
            };
            let latency = h
                .endpoint_latency_ms
                .map(|l| format!("{}ms", l))
                .unwrap_or_else(|| "—".into());

            Row::new(vec![
                icon.to_string(),
                h.agent_name.clone(),
                h.pid.map(|p| p.to_string()).unwrap_or_else(|| "—".into()),
                endpoint.to_string(),
                latency,
            ])
        })
        .collect();

    let health_header = Row::new(vec!["", "Agent", "PID", "Endpoint", "Latency"])
        .style(Style::default().fg(Color::Yellow).bold())
        .bottom_margin(1);

    let health_widths = [
        Constraint::Length(3),
        Constraint::Min(15),
        Constraint::Length(8),
        Constraint::Length(10),
        Constraint::Length(10),
    ];

    let health_table = Table::new(health_rows, health_widths)
        .header(health_header)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(" Health Checks ")
                .title_style(Style::default().fg(Color::White).bold()),
        );

    if app.health_results.is_empty() {
        let msg = Paragraph::new("  Press 'r' to run health checks")
            .style(Style::default().fg(Color::DarkGray))
            .block(
                Block::default()
                    .borders(Borders::ALL)
                    .border_style(Style::default().fg(Color::DarkGray))
                    .title(" Health Checks ")
                    .title_style(Style::default().fg(Color::White).bold()),
            );
        f.render_widget(msg, chunks[1]);
    } else {
        f.render_widget(health_table, chunks[1]);
    }

    // Auth pool info
    let mut auth_lines = vec![];
    let providers = app.auth_pool.providers();
    if providers.is_empty() {
        auth_lines.push(Line::from("  No credentials in auth pool"));
    } else {
        for provider in &providers {
            let default = app
                .auth_pool
                .get_default(provider)
                .map(|(name, _)| name.to_string())
                .unwrap_or_else(|| "—".into());

            auth_lines.push(Line::from(vec![
                Span::styled(
                    format!("  {} ", provider),
                    Style::default().fg(Color::Yellow).bold(),
                ),
                Span::styled(format!("→ {}", default), Style::default().fg(Color::Green)),
            ]));
        }
    }

    let auth_panel = Paragraph::new(auth_lines).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray))
            .title(" Auth Pool ")
            .title_style(Style::default().fg(Color::White).bold()),
    );
    f.render_widget(auth_panel, chunks[2]);

    let status = Paragraph::new(" Esc=back  r=refresh health")
        .style(Style::default().bg(Color::DarkGray).fg(Color::White));
    f.render_widget(status, chunks[3]);
}

/// Render the log panel widget
fn render_log_panel(f: &mut Frame, app: &App, area: Rect) {
    let log_text: Vec<Line> = if app.log_lines.is_empty() {
        vec![Line::from("  (no logs available)")]
    } else {
        app.log_lines
            .iter()
            .map(|l| Line::from(l.as_str()))
            .collect()
    };

    let visible_height = area.height.saturating_sub(2) as usize;
    let total = log_text.len();
    let scroll = if total > visible_height {
        let max_scroll = (total - visible_height) as u16;
        if app.log_scroll > max_scroll {
            max_scroll
        } else {
            // Auto-scroll to bottom when scroll is 0
            if app.log_scroll == 0 {
                max_scroll
            } else {
                app.log_scroll
            }
        }
    } else {
        0
    };

    let logs = Paragraph::new(log_text)
        .scroll((scroll, 0))
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::DarkGray))
                .title(" Logs ")
                .title_style(Style::default().fg(Color::White).bold()),
        );

    f.render_widget(logs, area);
}

/// Render status bar
fn render_status_bar(app: &App) -> Paragraph<'static> {
    let agents_total = app.config.agents.len();
    let agents_running = app.statuses.iter().filter(|s| s.running).count();
    let left = format!(
        " {}/{} agents running",
        agents_running, agents_total
    );
    let right = " j/k=nav  Enter=detail  s=start  x=stop  r=restart  /=command  ?=help  q=quit";

    Paragraph::new(format!("{}  │{}", left, right))
        .style(Style::default().bg(Color::DarkGray).fg(Color::White))
}

/// Render help overlay
fn render_help_overlay(f: &mut Frame, _app: &App) {
    let area = centered_rect(60, 70, f.area());
    f.render_widget(Clear, area);

    let help_text = vec![
        Line::from(""),
        Line::from(vec![
            Span::styled("  Navigation", Style::default().fg(Color::Yellow).bold()),
        ]),
        Line::from("    j / ↓          Move down"),
        Line::from("    k / ↑          Move up"),
        Line::from("    Enter          Agent detail view"),
        Line::from("    Esc            Back / Close"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Actions", Style::default().fg(Color::Yellow).bold()),
        ]),
        Line::from("    s              Start selected agent"),
        Line::from("    x              Stop selected agent"),
        Line::from("    r              Restart selected agent"),
        Line::from("    l              Logs view"),
        Line::from("    h              Health & Auth view"),
        Line::from("    e              Open config in $EDITOR"),
        Line::from(""),
        Line::from(vec![
            Span::styled("  Other", Style::default().fg(Color::Yellow).bold()),
        ]),
        Line::from("    /              Command palette"),
        Line::from("    ?              This help"),
        Line::from("    q              Quit"),
        Line::from(""),
    ];

    let help = Paragraph::new(help_text).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Help ")
            .title_style(Style::default().fg(Color::Cyan).bold()),
    );

    f.render_widget(help, area);
}

/// Render with command palette overlay
fn render_with_command_palette(f: &mut Frame, app: &App) {
    // Render the background view first
    match &app.view {
        View::AgentList => render_agent_list_bg(f, app),
        View::AgentDetail => render_agent_detail(f, app),
        _ => render_agent_list_bg(f, app),
    }

    // Command palette overlay
    let area = centered_rect(50, 50, f.area());
    f.render_widget(Clear, area);

    let inner_chunks = Layout::default()
        .direction(Direction::Vertical)
        .margin(1)
        .constraints([
            Constraint::Length(3), // Input
            Constraint::Min(3),   // Results
        ])
        .split(area);

    // Input field
    let input = Paragraph::new(format!(" > {}", app.command_input)).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::Cyan))
            .title(" Command Palette ")
            .title_style(Style::default().fg(Color::Cyan).bold()),
    );
    f.render_widget(input, inner_chunks[0]);

    // Filtered commands
    let commands = super::command::get_filtered_commands(&app.command_input, app);
    let items: Vec<ListItem> = commands
        .iter()
        .enumerate()
        .map(|(i, cmd)| {
            let style = if i == app.command_selected {
                Style::default().bg(Color::DarkGray).fg(Color::White)
            } else {
                Style::default()
            };
            ListItem::new(format!("  {} — {}", cmd.label, cmd.description)).style(style)
        })
        .collect();

    let list = List::new(items).block(
        Block::default()
            .borders(Borders::ALL)
            .border_style(Style::default().fg(Color::DarkGray)),
    );
    f.render_widget(list, inner_chunks[1]);

    // Render outer block
    let outer = Block::default()
        .borders(Borders::ALL)
        .border_style(Style::default().fg(Color::Cyan));
    f.render_widget(outer, area);
}

/// Render with confirm dialog overlay
fn render_with_confirm(f: &mut Frame, app: &App) {
    // Background
    match &app.view {
        View::AgentList => render_agent_list_bg(f, app),
        View::AgentDetail => render_agent_detail(f, app),
        _ => render_agent_list_bg(f, app),
    }

    if let Some(dialog) = &app.confirm_dialog {
        let area = centered_rect(40, 20, f.area());
        f.render_widget(Clear, area);

        let text = vec![
            Line::from(""),
            Line::from(format!("  {}", dialog.message)),
            Line::from(""),
            Line::from(vec![
                Span::styled("  [Y]es  ", Style::default().fg(Color::Green).bold()),
                Span::styled("  [N]o  ", Style::default().fg(Color::Red).bold()),
            ]),
        ];

        let confirm = Paragraph::new(text).block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(Style::default().fg(Color::Yellow))
                .title(format!(" {} ", dialog.title))
                .title_style(Style::default().fg(Color::Yellow).bold()),
        );

        f.render_widget(confirm, area);
    }
}

/// Render agent list without status bar (for background behind overlays)
fn render_agent_list_bg(f: &mut Frame, app: &App) {
    render_agent_list(f, app);
}

/// Render toast notification
fn render_toast(f: &mut Frame, toast: &super::Toast) {
    let area = f.area();
    let toast_area = Rect {
        x: area.width.saturating_sub(42),
        y: 1,
        width: 40.min(area.width),
        height: 3,
    };

    f.render_widget(Clear, toast_area);

    let style = if toast.is_error {
        Style::default().fg(Color::Red)
    } else {
        Style::default().fg(Color::Green)
    };

    let toast_widget = Paragraph::new(format!(" {} ", toast.message))
        .style(style)
        .block(
            Block::default()
                .borders(Borders::ALL)
                .border_style(style),
        );

    f.render_widget(toast_widget, toast_area);
}

/// Helper to create a centered rectangle
fn centered_rect(percent_x: u16, percent_y: u16, area: Rect) -> Rect {
    let popup_layout = Layout::default()
        .direction(Direction::Vertical)
        .constraints([
            Constraint::Percentage((100 - percent_y) / 2),
            Constraint::Percentage(percent_y),
            Constraint::Percentage((100 - percent_y) / 2),
        ])
        .split(area);

    Layout::default()
        .direction(Direction::Horizontal)
        .constraints([
            Constraint::Percentage((100 - percent_x) / 2),
            Constraint::Percentage(percent_x),
            Constraint::Percentage((100 - percent_x) / 2),
        ])
        .split(popup_layout[1])[1]
}

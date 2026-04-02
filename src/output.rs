use colored::Colorize;
use serde::Serialize;
use tabled::settings::Style;
use tabled::{Table, Tabled};

/// Print data as JSON or a formatted table
pub fn print_output<T: Serialize + Tabled>(data: &[T], json: bool) {
    if json {
        match serde_json::to_string_pretty(data) {
            Ok(s) => println!("{}", s),
            Err(e) => eprintln!("JSON serialization error: {}", e),
        }
    } else if data.is_empty() {
        println!("{}", "(no data)".dimmed());
    } else {
        let table = Table::new(data).with(Style::rounded()).to_string();
        println!("{}", table);
    }
}

/// Print a single item as JSON or key-value pairs
#[allow(dead_code)]
pub fn print_single<T: Serialize>(data: &T, json: bool) {
    if json {
        match serde_json::to_string_pretty(data) {
            Ok(s) => println!("{}", s),
            Err(e) => eprintln!("JSON serialization error: {}", e),
        }
    } else {
        // Fallback: print as JSON anyway (caller should format manually for non-json)
        match serde_json::to_string_pretty(data) {
            Ok(s) => println!("{}", s),
            Err(e) => eprintln!("Serialization error: {}", e),
        }
    }
}

/// Print a success message
pub fn success(msg: &str) {
    println!("{} {}", "✅".green(), msg);
}

/// Print an error message
pub fn error(msg: &str) {
    eprintln!("{} {}", "❌".red(), msg);
}

/// Print a warning message
pub fn warn(msg: &str) {
    eprintln!("{} {}", "⚠️".yellow(), msg);
}

/// Print an info message
pub fn info(msg: &str) {
    println!("{} {}", "ℹ️".blue(), msg);
}

/// Status indicator for running/stopped
pub fn status_icon(running: bool) -> &'static str {
    if running {
        "● run"
    } else {
        "○ stop"
    }
}

/// Health indicator
pub fn health_icon(ok: Option<bool>) -> &'static str {
    match ok {
        Some(true) => "✅",
        Some(false) => "❌",
        None => "—",
    }
}

/// Format an optional string for display
#[allow(dead_code)]
pub fn dash(val: &Option<String>) -> &str {
    val.as_deref().unwrap_or("—")
}

/// Format an optional u32 for display
pub fn dash_u32(val: Option<u32>) -> String {
    val.map(|v| v.to_string()).unwrap_or_else(|| "—".to_string())
}

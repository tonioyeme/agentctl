use crate::config::AgentConfig;
use anyhow::{Context, Result};
use colored::Colorize;
use std::io::{BufRead, BufReader};
use std::process::{Command, Stdio};

/// Show recent log lines for an agent
pub fn show_logs(agent: &AgentConfig, lines: usize) -> Result<()> {
    let log_path = agent
        .log_out_path()
        .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no log_out configured", agent.name))?;

    if !log_path.exists() {
        anyhow::bail!("Log file not found: {}", log_path.display());
    }

    let output = Command::new("tail")
        .args(["-n", &lines.to_string(), log_path.to_str().unwrap_or("")])
        .output()
        .context("Failed to run tail")?;

    print!("{}", String::from_utf8_lossy(&output.stdout));

    // Also show app log if configured (e.g. application-level log with glob)
    if let Some(app_path) = agent.log_app_path() {
        if app_path.exists() {
            let app_output = Command::new("tail")
                .args(["-n", &lines.to_string(), app_path.to_str().unwrap_or("")])
                .output()
                .context("Failed to run tail on app log")?;

            let app_content = String::from_utf8_lossy(&app_output.stdout);
            if !app_content.is_empty() {
                eprintln!("{}", format!("--- app log: {} ---", app_path.display()).dimmed());
                eprint!("{}", app_content);
            }
        }
    }

    // Also show error log if it exists
    if let Some(err_path) = agent.log_err_path() {
        if err_path.exists() {
            let err_output = Command::new("tail")
                .args(["-n", &lines.to_string(), err_path.to_str().unwrap_or("")])
                .output()
                .context("Failed to run tail on error log")?;

            let stderr_content = String::from_utf8_lossy(&err_output.stdout);
            if !stderr_content.is_empty() {
                eprintln!("{}", "--- stderr ---".dimmed());
                eprint!("{}", stderr_content);
            }
        }
    }

    Ok(())
}

/// Follow (tail -f) logs for a single agent
pub fn follow_logs(agent: &AgentConfig) -> Result<()> {
    // Prefer log_app if available (more useful for app-level logs), fall back to log_out
    let log_path = agent
        .log_app_path()
        .or_else(|| agent.log_out_path())
        .ok_or_else(|| anyhow::anyhow!("Agent '{}' has no log configured", agent.name))?;

    if !log_path.exists() {
        anyhow::bail!("Log file not found: {}", log_path.display());
    }

    let mut child = Command::new("tail")
        .args(["-f", "-n", "50", log_path.to_str().unwrap_or("")])
        .stdout(Stdio::piped())
        .spawn()
        .context("Failed to spawn tail -f")?;

    let stdout = child.stdout.take().unwrap();
    let reader = BufReader::new(stdout);

    let prefix = format!("[{}]", agent.name);
    for line in reader.lines() {
        match line {
            Ok(line) => println!("{} {}", prefix.cyan(), line),
            Err(_) => break,
        }
    }

    let _ = child.wait();
    Ok(())
}

/// Interleave logs from all agents, color-coded by agent name
pub fn interleave_logs(agents: &[&AgentConfig], follow: bool) -> Result<()> {
    if agents.is_empty() {
        anyhow::bail!("No agents configured");
    }

    let colors = [
        "cyan", "green", "yellow", "magenta", "blue", "red", "white",
    ];

    if follow {
        // Spawn tail -f for each agent and interleave output
        let mut children = Vec::new();

        for (i, agent) in agents.iter().enumerate() {
            let log_path = match agent.log_out_path() {
                Some(p) if p.exists() => p,
                _ => continue,
            };

            let child = Command::new("tail")
                .args(["-f", "-n", "20", log_path.to_str().unwrap_or("")])
                .stdout(Stdio::piped())
                .spawn()
                .with_context(|| format!("Failed to tail {}", agent.name))?;

            children.push((agent.name.clone(), child, i % colors.len()));
        }

        // Read from all children in a simple round-robin fashion
        // (A proper implementation would use select/poll, but this works for a CLI tool)
        use std::io::Read;
        let mut buffers: Vec<(String, Vec<u8>)> = children
            .iter()
            .map(|(name, _, _)| (name.clone(), Vec::new()))
            .collect();

        loop {
            let mut any_data = false;
            for (idx, (_, child, color_idx)) in children.iter_mut().enumerate() {
                if let Some(stdout) = child.stdout.as_mut() {
                    let mut buf = [0u8; 4096];
                    // Non-blocking read would be better, but for simplicity
                    // we'll just check each child
                    match stdout.read(&mut buf) {
                        Ok(0) => {}
                        Ok(n) => {
                            any_data = true;
                            buffers[idx].1.extend_from_slice(&buf[..n]);

                            // Process complete lines
                            while let Some(newline_pos) =
                                buffers[idx].1.iter().position(|&b| b == b'\n')
                            {
                                let line_bytes: Vec<u8> =
                                    buffers[idx].1.drain(..=newline_pos).collect();
                                let line =
                                    String::from_utf8_lossy(&line_bytes).trim_end().to_string();
                                let prefix = format!("[{:<10}]", buffers[idx].0);
                                let colored_prefix = match colors[*color_idx] {
                                    "cyan" => prefix.cyan().to_string(),
                                    "green" => prefix.green().to_string(),
                                    "yellow" => prefix.yellow().to_string(),
                                    "magenta" => prefix.magenta().to_string(),
                                    "blue" => prefix.blue().to_string(),
                                    "red" => prefix.red().to_string(),
                                    _ => prefix.white().to_string(),
                                };
                                println!("{} {}", colored_prefix, line);
                            }
                        }
                        Err(_) => {}
                    }
                }
            }

            if !any_data {
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
        }
    } else {
        // Show recent logs from each agent, interleaved by timestamp
        for (i, agent) in agents.iter().enumerate() {
            let log_path = match agent.log_out_path() {
                Some(p) if p.exists() => p,
                _ => continue,
            };

            let output = Command::new("tail")
                .args(["-n", "20", log_path.to_str().unwrap_or("")])
                .output()?;

            let prefix = format!("[{:<10}]", agent.name);
            let color_idx = i % colors.len();
            let colored_prefix = match colors[color_idx] {
                "cyan" => prefix.cyan().to_string(),
                "green" => prefix.green().to_string(),
                "yellow" => prefix.yellow().to_string(),
                "magenta" => prefix.magenta().to_string(),
                "blue" => prefix.blue().to_string(),
                "red" => prefix.red().to_string(),
                _ => prefix.white().to_string(),
            };

            for line in String::from_utf8_lossy(&output.stdout).lines() {
                println!("{} {}", colored_prefix, line);
            }
        }
        Ok(())
    }
}

/// Discover auth-profiles.json files in home directory
pub fn discover_auth_profiles() -> Vec<std::path::PathBuf> {
    let mut profiles = Vec::new();
    let home = match dirs::home_dir() {
        Some(h) => h,
        None => return profiles,
    };

    // Check common locations
    let candidates = [
        ".rustclaw/auth-profiles.json",
        ".openclaw/agents/main/agent/auth-profiles.json",
        ".clawd/auth-profiles.json",
    ];

    for candidate in &candidates {
        let path = home.join(candidate);
        if path.exists() {
            profiles.push(path);
        }
    }

    // Also scan ~/.*/auth-profiles.json using glob
    let pattern = format!("{}/.*/auth-profiles.json", home.display());
    if let Ok(paths) = glob::glob(&pattern) {
        for entry in paths.flatten() {
            if !profiles.contains(&entry) {
                profiles.push(entry);
            }
        }
    }

    profiles
}

use anyhow::Result;
use console::{measure_text_width, Style};
use dialoguer::Select;
use std::process::Command;
use vibe_core::ui::theme;

use crate::ai;
use crate::config::LoadedConfig;
use crate::i18n::t;
use crate::safety::risk_analyzer::{analyze_risk, RiskAnalysis, RiskLevel};
use crate::ui::{CliUi, Tone};

#[derive(Debug, Clone, PartialEq, Eq)]
struct ParsedAiResponse {
    message: String,
    command: Option<String>,
}

fn localize_reason(reason: &str, language: &str) -> String {
    if !language.starts_with("zh") {
        return reason.to_string();
    }

    match reason {
        "Deletes files or directories" => "Deletes files or directories".to_string(),
        "Deletes directories" => "Deletes directories".to_string(),
        "Formats a disk or partition" => "Formats a disk or partition".to_string(),
        "Changes disk partitions" => "Changes disk partitions".to_string(),
        "Deletes Windows registry keys" => "Deletes Windows registry keys".to_string(),
        "Shuts down or restarts the machine" => "Shuts down or restarts the machine".to_string(),
        "Force-stops running processes" => "Force-stops running processes".to_string(),
        "Discards local git changes" => "Discards local git changes".to_string(),
        "Installs or modifies system packages" => {
            "Installs or modifies system packages".to_string()
        }
        "Installs or updates packages" => "Installs or updates packages".to_string(),
        "Writes data to a file" => "Writes data to a file".to_string(),
        "Copies files" => "Copies files".to_string(),
        "Moves or renames files" => "Moves or renames files".to_string(),
        "Redirects output into a file" => "Redirects output into a file".to_string(),
        "Read-only or low-impact command" => "Read-only or low-impact command".to_string(),
        _ => reason.to_string(),
    }
}

fn risk_level_label(level: &RiskLevel, language: &str) -> String {
    match level {
        RiskLevel::Critical => t("high_risk", language),
        RiskLevel::High => t("high_risk", language),
        RiskLevel::Medium => t("medium_risk", language),
        RiskLevel::Low => t("low_risk", language),
    }
}

fn clip_block(raw: &str, max_lines: usize, max_chars: usize) -> String {
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return String::new();
    }

    let mut joined = trimmed
        .lines()
        .take(max_lines)
        .map(str::trim_end)
        .collect::<Vec<_>>()
        .join("\n");
    if trimmed.lines().count() > max_lines {
        joined.push_str("\n...[truncated]");
    }

    if joined.chars().count() <= max_chars {
        return joined;
    }

    let mut clipped = String::new();
    for ch in joined.chars() {
        if clipped.chars().count() + 1 >= max_chars {
            break;
        }
        clipped.push(ch);
    }
    clipped.push('…');
    clipped
}

fn build_output_panel_body(stdout: &str, stderr: &str, language: &str) -> String {
    let stdout_label = t("stdout_label", language);
    let stderr_label = t("stderr_label", language);
    let no_output = t("no_output", language);
    let clipped_stdout = clip_block(stdout, 18, 2800);
    let clipped_stderr = clip_block(stderr, 18, 2800);

    if clipped_stdout.is_empty() && clipped_stderr.is_empty() {
        return no_output;
    }

    let mut sections = Vec::new();
    if !clipped_stdout.is_empty() {
        sections.push(format!("{stdout_label}:\n{clipped_stdout}"));
    }
    if !clipped_stderr.is_empty() {
        sections.push(format!("{stderr_label}:\n{clipped_stderr}"));
    }
    sections.join("\n\n")
}

fn active_model_label(config: &LoadedConfig) -> String {
    let settings = config.resolve_ai_settings();
    format!("{}/{}", settings.provider, settings.model)
}

fn paint(ui: &CliUi, text: &str, color: u8, bold: bool) -> String {
    if !ui.color_enabled {
        return text.to_string();
    }

    let style = if bold {
        Style::new().color256(color).bold()
    } else {
        Style::new().color256(color)
    };
    style.apply_to(text).to_string()
}

fn render_prompt_line(ui: &CliUi, prompt: &str, config: &LoadedConfig) {
    let workspace = config
        .project_root
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or("workspace");
    let shell = paint(
        ui,
        &format!("user@vc:{workspace} $"),
        theme::colors::MUTED,
        false,
    );
    let vc = paint(ui, "vc", theme::colors::SUCCESS, true);
    let body = if prompt.trim().contains(' ') {
        format!("\"{}\"", prompt.trim())
    } else {
        prompt.trim().to_string()
    };
    let body = paint(ui, &body, theme::colors::STRING, false);
    println!("  {} {} {}", shell, vc, body);
    println!();
}

fn render_tool_call(
    ui: &CliUi,
    name: &str,
    state: &str,
    state_color: u8,
    details: &[(&str, String)],
) {
    let title = paint(ui, &format!("┌─ [*] {name}"), theme::colors::INFO, true);
    let state = paint(ui, state, state_color, true);
    println!("  {} {}", title, state);

    let label_width = details
        .iter()
        .map(|(label, _)| measure_text_width(label))
        .max()
        .unwrap_or(0);
    for (label, value) in details {
        let padded = format!(
            "{}{}",
            label,
            " ".repeat(label_width.saturating_sub(measure_text_width(label)))
        );
        for (index, line) in value.lines().enumerate() {
            if index == 0 {
                println!(
                    "  {} {} {}",
                    paint(ui, "│", theme::colors::MUTED, false),
                    paint(ui, &padded, theme::colors::MUTED, true),
                    line
                );
            } else {
                println!(
                    "  {} {} {}",
                    paint(ui, "│", theme::colors::MUTED, false),
                    " ".repeat(label_width),
                    line
                );
            }
        }
    }
    println!("  {}", paint(ui, "└─", theme::colors::MUTED, false));
    println!();
}

fn build_local_execution_summary(
    command: &str,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
    language: &str,
) -> String {
    let primary = if exit_code == 0 {
        stdout
    } else if !stderr.trim().is_empty() {
        stderr
    } else {
        stdout
    };
    let excerpt = clip_block(
        primary
            .lines()
            .find(|line| !line.trim().is_empty())
            .unwrap_or_default(),
        1,
        160,
    );

    if exit_code == 0 {
        if excerpt.is_empty() {
            format!("The command succeeded (exit code {exit_code}).\n`{command}` completed without readable output.")
        } else {
            format!("The command succeeded (exit code {exit_code}).\nKey result: {excerpt}")
        }
    } else {
        let detail = crate::error::humanizer::humanize_error(primary, language);
        format!("The command failed (exit code {exit_code}).\n{detail}")
    }
}

async fn interpret_execution_result(
    ui: &CliUi,
    input: &str,
    command: &str,
    exit_code: i32,
    stdout: &str,
    stderr: &str,
    config: &LoadedConfig,
) -> String {
    let fallback =
        build_local_execution_summary(command, exit_code, stdout, stderr, config.language());
    let provider = match ai::get_provider(config) {
        Ok(provider) => provider,
        Err(_) => return fallback,
    };

    let interpreting = t("interpreting_result", config.language());
    match ui
        .run_with_spinner_async(&interpreting, "ai", || async {
            provider
                .interpret_command_result(
                    input,
                    command,
                    exit_code,
                    stdout,
                    stderr,
                    config.language(),
                )
                .await
        })
        .await
    {
        Ok(summary) if !summary.trim().is_empty() => summary,
        _ => fallback,
    }
}

fn run_shell_command(command: &str) -> std::io::Result<std::process::Output> {
    if cfg!(target_os = "windows") {
        Command::new("powershell")
            .args(["-NoProfile", "-Command", command])
            .output()
    } else {
        Command::new("sh").args(["-lc", command]).output()
    }
}

fn render_preview(ui: &CliUi, command: &str, analysis: &RiskAnalysis, language: &str) {
    let risk_level = t("risk_level_label", language);
    let risk_reason = t("risk_reason_label", language);
    let reasons = analysis
        .reasons
        .iter()
        .map(|reason| localize_reason(reason, language))
        .collect::<Vec<_>>();
    let reasons = if reasons.is_empty() {
        t("not_set", language)
    } else {
        reasons.join("\n")
    };

    ui.panel(&t("preview", language), command, "status", Tone::Accent);
    ui.key_values(
        &t("risk_assessment", language),
        &[
            (
                risk_level.as_str(),
                risk_level_label(&analysis.level, language),
            ),
            (risk_reason.as_str(), reasons),
        ],
        "warning",
    );
}

/// Check if the response contains an executable command
fn is_executable_command(response: &str) -> bool {
    let trimmed = response.trim();

    // Empty responses are not commands
    if trimmed.is_empty() {
        return false;
    }

    // Check if it looks like explanatory text (contains multiple sentences or paragraphs)
    let has_multiple_sentences = trimmed.matches('.').count() > 1
        || trimmed.matches('?').count() > 0
        || trimmed.contains('\n');

    // If it has multiple sentences or questions, it's likely an explanation, not a command
    if has_multiple_sentences && trimmed.len() > 100 {
        return false;
    }

    // Check for common command patterns
    let common_commands = [
        "cd ",
        "ls",
        "dir",
        "git ",
        "npm ",
        "cargo ",
        "docker ",
        "kubectl ",
        "python ",
        "node ",
        "go ",
        "rustc ",
        "gcc ",
        "make ",
        "cmake ",
        "curl ",
        "wget ",
        "ssh ",
        "scp ",
        "rsync ",
        "tar ",
        "zip ",
        "unzip ",
        "grep ",
        "find ",
        "sed ",
        "awk ",
        "cat ",
        "echo ",
        "rm ",
        "mv ",
        "cp ",
        "mkdir ",
        "touch ",
        "chmod ",
        "chown ",
        "ps ",
        "kill ",
        "top ",
        "htop ",
        "systemctl ",
        "service ",
        "apt ",
        "yum ",
        "brew ",
        "choco ",
        "winget ",
        "powershell ",
        "pwsh ",
        "bash ",
        "sh ",
        "zsh ",
        "fish ",
        "code ",
        "start ",
        "notepad ",
        "type ",
        "copy ",
        "move ",
        "del ",
    ];

    let lower = trimmed.to_lowercase();
    for cmd in &common_commands {
        if lower.starts_with(cmd) || lower.contains(&format!(" {}", cmd)) {
            return true;
        }
    }

    let first_token = trimmed.split_whitespace().next().unwrap_or("");
    let looks_like_powershell_cmdlet = first_token.contains('-')
        && first_token
            .chars()
            .all(|ch| ch.is_ascii_alphanumeric() || ch == '-' || ch == '_');
    if looks_like_powershell_cmdlet {
        return true;
    }

    if first_token.starts_with(".\\")
        || first_token.starts_with("./")
        || first_token.contains(":\\")
        || first_token.ends_with(".ps1")
        || first_token.ends_with(".cmd")
        || first_token.ends_with(".bat")
        || first_token.ends_with(".exe")
    {
        return true;
    }

    // Check for shell operators that indicate it's a command
    if trimmed.contains('|')
        || trimmed.contains('>')
        || trimmed.contains('<')
        || trimmed.contains("&&")
        || trimmed.contains("||")
    {
        return true;
    }

    false
}

fn strip_command_marker(line: &str) -> Option<&str> {
    let trimmed = line
        .trim()
        .trim_start_matches(|ch: char| matches!(ch, '-' | '*' | '•'))
        .trim();
    for marker in ["Command:", "command:", "COMMAND:", "Command:", "Command:"] {
        if let Some(rest) = trimmed.strip_prefix(marker) {
            return Some(rest.trim());
        }
    }
    None
}

fn normalize_command_candidate(candidate: &str) -> Option<String> {
    let command = candidate
        .lines()
        .map(str::trim)
        .filter(|line| !line.is_empty())
        .collect::<Vec<_>>()
        .join(" ");
    let command = command.trim_matches('`').trim().to_string();
    if command.is_empty() || !is_executable_command(&command) {
        return None;
    }
    Some(command)
}

fn parse_ai_response(response: &str) -> ParsedAiResponse {
    let trimmed = response.trim();
    if trimmed.is_empty() {
        return ParsedAiResponse {
            message: String::new(),
            command: None,
        };
    }

    let paragraphs = trimmed
        .split("\n\n")
        .map(str::trim)
        .filter(|section| !section.is_empty())
        .collect::<Vec<_>>();

    if let Some(last_paragraph) = paragraphs.last() {
        let lines = last_paragraph
            .lines()
            .map(str::trim)
            .filter(|line| !line.is_empty())
            .collect::<Vec<_>>();

        if let Some((marker_index, inline_command)) = lines
            .iter()
            .enumerate()
            .find_map(|(index, line)| strip_command_marker(line).map(|command| (index, command)))
        {
            let mut message_sections = paragraphs[..paragraphs.len().saturating_sub(1)]
                .iter()
                .map(|section| (*section).to_string())
                .collect::<Vec<_>>();
            let leading_text = lines[..marker_index].join("\n");
            if !leading_text.trim().is_empty() {
                message_sections.push(leading_text);
            }

            let command_text = if inline_command.is_empty() {
                lines
                    .iter()
                    .skip(marker_index + 1)
                    .copied()
                    .collect::<Vec<_>>()
                    .join(" ")
            } else {
                inline_command.to_string()
            };

            return ParsedAiResponse {
                message: message_sections.join("\n\n"),
                command: normalize_command_candidate(&command_text),
            };
        }

        if let Some(command) = normalize_command_candidate(last_paragraph) {
            let message = paragraphs[..paragraphs.len().saturating_sub(1)].join("\n\n");
            if !message.trim().is_empty() {
                return ParsedAiResponse {
                    message,
                    command: Some(command),
                };
            }
        }
    }

    if let Some(command) = normalize_command_candidate(trimmed) {
        return ParsedAiResponse {
            message: String::new(),
            command: Some(command),
        };
    }

    ParsedAiResponse {
        message: trimmed.to_string(),
        command: None,
    }
}

pub async fn preview_and_execute(
    input: &str,
    initial_command: &str,
    config: &LoadedConfig,
) -> Result<()> {
    let ui = CliUi::default();
    let command = initial_command.trim().to_string();
    if command.is_empty() {
        anyhow::bail!("AI returned an empty command");
    }

    // Check if this is actually an executable command
    if !is_executable_command(&command) {
        // If it's not a command, just display the response as information
        ui.panel(
            &t("ai_response", config.language()),
            &command,
            "ai",
            Tone::Info,
        );
        return Ok(());
    }

    loop {
        let analysis = analyze_risk(&command);
        render_tool_call(
            &ui,
            "shell::preview()",
            "READY",
            theme::colors::WARNING,
            &[
                ("command", command.clone()),
                (
                    "risk",
                    format!(
                        "{} / {}",
                        risk_level_label(&analysis.level, config.language()),
                        analysis.reasons.len()
                    ),
                ),
            ],
        );
        render_preview(&ui, &command, &analysis, config.language());

        let auto_execute =
            !config.global.general.confirm_before_execute && analysis.level == RiskLevel::Low;
        let action = if auto_execute {
            0
        } else {
            let execute_once = t("execute_once", config.language());
            let execute_always = t("execute_always", config.language());
            let cancel = t("cancel", config.language());
            let actions = [execute_once, execute_always, cancel];
            Select::new()
                .with_prompt(t("choose_action", config.language()))
                .items(&actions)
                .default(0)
                .interact()?
        };

        match action {
            0 => {
                // Execute only 1 time
                match ui.run_with_spinner(
                    &t("executing_command", config.language()),
                    "status",
                    || run_shell_command(&command),
                ) {
                    Ok(output) => {
                        let exit_code = output.status.code().unwrap_or(1);
                        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                        render_tool_call(
                            &ui,
                            "powershell::execute()",
                            if output.status.success() {
                                "OK done"
                            } else {
                                "WARN failed"
                            },
                            if output.status.success() {
                                theme::colors::SUCCESS
                            } else {
                                theme::colors::WARNING
                            },
                            &[
                                ("command", command.clone()),
                                ("exit", exit_code.to_string()),
                            ],
                        );
                        let status_label = t("status_label", config.language());
                        let exit_code_label = t("exit_code_label", config.language());
                        let status_value = if output.status.success() {
                            t("status_ok", config.language())
                        } else {
                            t("status_failed", config.language())
                        };
                        ui.key_values(
                            &t("execution_status", config.language()),
                            &[
                                (status_label.as_str(), status_value),
                                (exit_code_label.as_str(), exit_code.to_string()),
                            ],
                            "status",
                        );
                        ui.panel(
                            &t("execution_output", config.language()),
                            &build_output_panel_body(&stdout, &stderr, config.language()),
                            "list",
                            if output.status.success() {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                        );

                        let summary = interpret_execution_result(
                            &ui, input, &command, exit_code, &stdout, &stderr, config,
                        )
                        .await;
                        render_tool_call(
                            &ui,
                            "ai::interpret_command_result()",
                            "OK done",
                            theme::colors::AI,
                            &[("model", active_model_label(config))],
                        );
                        ui.panel(
                            &t("result_interpretation", config.language()),
                            &summary,
                            "ai",
                            if output.status.success() {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                        );

                        crate::db::history::add_history(input, &command, exit_code)?;
                        return Ok(());
                    }
                    Err(error) => {
                        let message = crate::error::humanizer::humanize_error(
                            &error.to_string(),
                            config.language(),
                        );
                        render_tool_call(
                            &ui,
                            "powershell::execute()",
                            "ERR failed",
                            theme::colors::ERROR,
                            &[("command", command.clone())],
                        );
                        let status_label = t("status_label", config.language());
                        let exit_code_label = t("exit_code_label", config.language());
                        ui.key_values(
                            &t("execution_status", config.language()),
                            &[
                                (status_label.as_str(), t("status_failed", config.language())),
                                (exit_code_label.as_str(), "1".to_string()),
                            ],
                            "error",
                        );
                        ui.panel(
                            &t("result_interpretation", config.language()),
                            &message,
                            "error",
                            Tone::Error,
                        );
                        crate::db::history::add_history(input, &command, 1)?;
                        return Ok(());
                    }
                }
            }
            1 => {
                // Execute always - disable confirmation for future low-risk commands
                ui.status_line(
                    &t("auto_execute_enabled", config.language()),
                    "status",
                    Tone::Info,
                );

                // Execute the command
                match ui.run_with_spinner(
                    &t("executing_command", config.language()),
                    "status",
                    || run_shell_command(&command),
                ) {
                    Ok(output) => {
                        let exit_code = output.status.code().unwrap_or(1);
                        let stdout = String::from_utf8_lossy(&output.stdout).to_string();
                        let stderr = String::from_utf8_lossy(&output.stderr).to_string();
                        render_tool_call(
                            &ui,
                            "powershell::execute()",
                            if output.status.success() {
                                "OK done"
                            } else {
                                "WARN failed"
                            },
                            if output.status.success() {
                                theme::colors::SUCCESS
                            } else {
                                theme::colors::WARNING
                            },
                            &[
                                ("command", command.clone()),
                                ("exit", exit_code.to_string()),
                            ],
                        );
                        let status_label = t("status_label", config.language());
                        let exit_code_label = t("exit_code_label", config.language());
                        let status_value = if output.status.success() {
                            t("status_ok", config.language())
                        } else {
                            t("status_failed", config.language())
                        };
                        ui.key_values(
                            &t("execution_status", config.language()),
                            &[
                                (status_label.as_str(), status_value),
                                (exit_code_label.as_str(), exit_code.to_string()),
                            ],
                            "status",
                        );
                        ui.panel(
                            &t("execution_output", config.language()),
                            &build_output_panel_body(&stdout, &stderr, config.language()),
                            "list",
                            if output.status.success() {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                        );

                        let summary = interpret_execution_result(
                            &ui, input, &command, exit_code, &stdout, &stderr, config,
                        )
                        .await;
                        render_tool_call(
                            &ui,
                            "ai::interpret_command_result()",
                            "OK done",
                            theme::colors::AI,
                            &[("model", active_model_label(config))],
                        );
                        ui.panel(
                            &t("result_interpretation", config.language()),
                            &summary,
                            "ai",
                            if output.status.success() {
                                Tone::Success
                            } else {
                                Tone::Warning
                            },
                        );

                        crate::db::history::add_history(input, &command, exit_code)?;
                        return Ok(());
                    }
                    Err(error) => {
                        let message = crate::error::humanizer::humanize_error(
                            &error.to_string(),
                            config.language(),
                        );
                        render_tool_call(
                            &ui,
                            "powershell::execute()",
                            "ERR failed",
                            theme::colors::ERROR,
                            &[("command", command.clone())],
                        );
                        let status_label = t("status_label", config.language());
                        let exit_code_label = t("exit_code_label", config.language());
                        ui.key_values(
                            &t("execution_status", config.language()),
                            &[
                                (status_label.as_str(), t("status_failed", config.language())),
                                (exit_code_label.as_str(), "1".to_string()),
                            ],
                            "error",
                        );
                        ui.panel(
                            &t("result_interpretation", config.language()),
                            &message,
                            "error",
                            Tone::Error,
                        );
                        crate::db::history::add_history(input, &command, 1)?;
                        return Ok(());
                    }
                }
            }
            _ => {
                ui.status_line(
                    &t("execution_cancelled", config.language()),
                    "warning",
                    Tone::Warning,
                );
                return Ok(());
            }
        }
    }
}

pub async fn execute(prompt: &str, config: &LoadedConfig) -> Result<()> {
    let ui = CliUi::default();
    render_prompt_line(&ui, prompt, config);
    let provider = ai::get_provider(config)?;
    let generating = t("generating_command", config.language());
    let generated_response = ui
        .run_with_spinner_async(&generating, "ai", || async {
            provider.generate_command(prompt, config.language()).await
        })
        .await?;
    render_tool_call(
        &ui,
        "ai::generate_command()",
        "OK done",
        theme::colors::AI,
        &[("model", active_model_label(config))],
    );

    let parsed = parse_ai_response(&generated_response);
    if !parsed.message.trim().is_empty() {
        ui.panel(
            &t("ai_response", config.language()),
            &parsed.message,
            "ai",
            Tone::Info,
        );
    }

    if let Some(command) = parsed.command {
        preview_and_execute(prompt, &command, config).await
    } else {
        ui.status_line(
            &t("no_command_suggested", config.language()),
            "warning",
            Tone::Warning,
        );
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn local_summary_reports_success() {
        let summary = build_local_execution_summary("Get-ChildItem", 0, "file.txt", "", "en");
        assert!(summary.contains("succeeded"));
        assert!(summary.contains("file.txt"));
    }

    #[test]
    fn local_summary_reports_failure() {
        let summary = build_local_execution_summary("bad", 1, "", "not found", "en");
        assert!(summary.contains("failed"));
    }

    #[test]
    fn parse_ai_response_extracts_marked_command() {
        let parsed = parse_ai_response(
            "This will list files in the current directory.\n\nCommand: Get-ChildItem -Force",
        );
        assert_eq!(
            parsed,
            ParsedAiResponse {
                message: "This will list files in the current directory.".to_string(),
                command: Some("Get-ChildItem -Force".to_string()),
            }
        );
    }

    #[test]
    fn parse_ai_response_keeps_prose_without_command() {
        let parsed =
            parse_ai_response("You should review the logs manually before changing anything.");
        assert_eq!(parsed.command, None);
        assert!(parsed.message.contains("review the logs manually"));
    }

    #[test]
    fn parse_ai_response_supports_legacy_command_only_output() {
        let parsed = parse_ai_response("Get-ChildItem -Force");
        assert_eq!(parsed.message, "");
        assert_eq!(parsed.command.as_deref(), Some("Get-ChildItem -Force"));
    }
}

use anyhow::{anyhow, bail, Context, Result};
use dialoguer::{Confirm, Select};
use serde::Deserialize;
use serde_json::Value;
use std::fs;
use std::io::{self, IsTerminal};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::time::{SystemTime, UNIX_EPOCH};

use crate::cli::DoctorCommands;
use crate::config::LoadedConfig;
use crate::i18n::{t, tf};
use crate::ui::{CliUi, Tone};

const PRIMARY_COMMAND: &str = "vibecommand";
const MARKER_START: &str = "# >>> VibeCommand shortcuts >>>";
const MARKER_END: &str = "# <<< VibeCommand shortcuts <<<";
const SHORTCUT_CANDIDATES: [&str; 3] = ["vc", "vc-cli", "vbc"];

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "PascalCase")]
struct PowerShellCommandInfo {
    #[serde(default)]
    command_type: Value,
    #[serde(default)]
    definition: String,
    #[serde(default)]
    path: String,
}

#[derive(Debug, Clone)]
struct ConflictInfo {
    command: PowerShellCommandInfo,
    display_name: String,
    recommended_command: Option<String>,
}

#[derive(Debug, Clone)]
enum ShortcutResolution {
    Free,
    OwnedByVibeCommand { source: String },
    Conflict(ConflictInfo),
}

#[derive(Debug, Clone)]
struct ShortcutCandidate {
    name: &'static str,
    resolution: ShortcutResolution,
}

#[derive(Debug, Clone)]
struct PreserveAlias {
    name: String,
    target_path: PathBuf,
}

#[derive(Debug, Clone)]
struct ShortcutPlan {
    shortcut_name: String,
    launcher_path: PathBuf,
    preserve_alias: Option<PreserveAlias>,
}

#[derive(Debug, Clone, Copy)]
enum ShortcutMode {
    Startup,
    Manual,
}

#[derive(Debug, Clone)]
struct PowerShellContext {
    executable: String,
    profile_path: PathBuf,
    profile_content: String,
}

impl PowerShellContext {
    fn load() -> Result<Self> {
        let executable = select_powershell()?;
        let profile_path = query_profile_path(&executable)?;
        let profile_content = fs::read_to_string(&profile_path).unwrap_or_default();
        Ok(Self {
            executable,
            profile_path,
            profile_content,
        })
    }

    fn run_no_profile(&self, script: &str) -> Result<String> {
        let output = Command::new(&self.executable)
            .args(["-NoProfile", "-Command", script])
            .output()
            .with_context(|| format!("failed to run {}", self.executable))?;
        if !output.status.success() {
            let stderr = String::from_utf8_lossy(&output.stderr).trim().to_string();
            bail!("PowerShell command failed: {}", stderr);
        }
        Ok(String::from_utf8_lossy(&output.stdout).trim().to_string())
    }

    fn resolve_external_command(&self, name: &str) -> Result<Option<PowerShellCommandInfo>> {
        let script = format!(
            "$cmd = Get-Command '{}' -ErrorAction SilentlyContinue | Select-Object -First 1 CommandType,Definition,Path; if ($null -ne $cmd) {{ $cmd | ConvertTo-Json -Compress }}",
            escape_ps_single_quote(name)
        );
        let raw = self.run_no_profile(&script)?;
        if raw.trim().is_empty() {
            return Ok(None);
        }
        Ok(Some(serde_json::from_str(&raw)?))
    }

    fn capture_banner(&self, path: &Path) -> String {
        let literal = escape_ps_path(path);
        let script = format!(
            "$lines = & '{}' --version 2>&1 | Select-Object -First 6; if ($null -ne $lines) {{ $lines -join \"`n\" }}",
            literal
        );
        self.run_no_profile(&script).unwrap_or_default()
    }

    fn has_managed_alias(&self, alias: &str) -> bool {
        managed_block(&self.profile_content)
            .map(|block| profile_mentions_command(block, alias))
            .unwrap_or(false)
    }

    fn profile_mentions(&self, command_name: &str) -> bool {
        profile_mentions_command(&self.profile_content, command_name)
    }
}

pub fn invoked_command_name() -> String {
    std::env::current_exe()
        .ok()
        .and_then(|path| {
            path.file_stem()
                .and_then(|stem| stem.to_str())
                .map(|stem| stem.to_ascii_lowercase())
        })
        .unwrap_or_else(|| PRIMARY_COMMAND.to_string())
}

pub fn should_run_startup_shortcut_setup(config: &LoadedConfig) -> bool {
    cfg!(windows)
        && invoked_command_name() == PRIMARY_COMMAND
        && !config.global.shortcut_setup_completed
        && io::stdin().is_terminal()
        && io::stdout().is_terminal()
}

pub fn maybe_run_startup_shortcut_setup(config: &mut LoadedConfig) -> Result<()> {
    run_shortcut_doctor(config, ShortcutMode::Startup)
}

pub fn execute(config: &mut LoadedConfig, action: Option<&DoctorCommands>) -> Result<()> {
    match action {
        Some(DoctorCommands::Rollback) => rollback_shortcut_setup(config),
        None => run_shortcut_doctor(config, ShortcutMode::Manual),
    }
}

fn run_shortcut_doctor(config: &mut LoadedConfig, mode: ShortcutMode) -> Result<()> {
    let ui = CliUi::default();
    if !cfg!(windows) {
        ui.status_line(
            &t("shortcut_windows_only", config.language()),
            "warning",
            Tone::Warning,
        );
        if matches!(mode, ShortcutMode::Startup) {
            config.mark_shortcut_setup_completed();
            config.save_global()?;
        }
        return Ok(());
    }

    let shell = PowerShellContext::load()?;
    let candidates = scan_shortcuts(&shell)?;
    render_scan_summary(&ui, &candidates, &shell.profile_path, config.language());

    let preferred = candidates
        .iter()
        .find(|candidate| candidate.name == "vc")
        .ok_or_else(|| anyhow!("preferred shortcut not found"))?;

    match &preferred.resolution {
        ShortcutResolution::OwnedByVibeCommand { .. } => {
            ui.status_line(
                &t("shortcut_already_active", config.language()),
                "success",
                Tone::Success,
            );
            if matches!(mode, ShortcutMode::Startup) {
                config.mark_shortcut_setup_completed();
                config.save_global()?;
            }
            Ok(())
        }
        ShortcutResolution::Free => {
            prompt_assign_preferred_shortcut(&ui, &shell, config, mode, "vc".to_string(), None)
        }
        ShortcutResolution::Conflict(conflict) => {
            let alternative = candidates.iter().find(|candidate| {
                candidate.name != "vc" && matches!(candidate.resolution, ShortcutResolution::Free)
            });
            prompt_resolve_conflict(&ui, &shell, config, mode, conflict, alternative)
        }
    }
}

fn prompt_assign_preferred_shortcut(
    ui: &CliUi,
    shell: &PowerShellContext,
    config: &mut LoadedConfig,
    mode: ShortcutMode,
    shortcut_name: String,
    preserve_alias: Option<PreserveAlias>,
) -> Result<()> {
    let prompt = tf(
        "shortcut_assign_prompt",
        config.language(),
        &[("shortcut", shortcut_name.as_str())],
    );
    let assign = Confirm::new()
        .with_prompt(prompt)
        .default(true)
        .interact()?;
    if !assign {
        ui.status_line(
            &t("shortcut_setup_skipped", config.language()),
            "info",
            Tone::Info,
        );
        if matches!(mode, ShortcutMode::Startup) {
            config.mark_shortcut_setup_completed();
            config.save_global()?;
        }
        return Ok(());
    }

    let plan = ShortcutPlan {
        shortcut_name,
        launcher_path: current_launcher_path()?,
        preserve_alias,
    };
    preview_and_apply_plan(ui, shell, config, plan)
}

fn prompt_resolve_conflict(
    ui: &CliUi,
    shell: &PowerShellContext,
    config: &mut LoadedConfig,
    mode: ShortcutMode,
    conflict: &ConflictInfo,
    alternative: Option<&ShortcutCandidate>,
) -> Result<()> {
    ui.key_values(
        &t("shortcut_conflict_details", config.language()),
        &[
            (
                t("shortcut_owner_label", config.language()).as_str(),
                conflict.display_name.clone(),
            ),
            (
                t("shortcut_source_label", config.language()).as_str(),
                command_source(&conflict.command),
            ),
            (
                t("shortcut_recommended_label", config.language()).as_str(),
                conflict
                    .recommended_command
                    .clone()
                    .unwrap_or_else(|| t("not_set", config.language())),
            ),
        ],
        "warning",
    );

    let mut options = vec![t("shortcut_option_takeover", config.language())];
    options.push(t("shortcut_option_keep_current", config.language()));
    if let Some(candidate) = alternative {
        options.push(tf(
            "shortcut_option_alternative",
            config.language(),
            &[("shortcut", candidate.name)],
        ));
    }

    let selection = Select::new()
        .with_prompt(t("shortcut_choose_resolution", config.language()))
        .items(&options)
        .default(0)
        .interact()?;

    match selection {
        0 => {
            let preserve_alias = build_preserve_alias(shell, conflict)?;
            prompt_assign_preferred_shortcut(
                ui,
                shell,
                config,
                mode,
                "vc".to_string(),
                preserve_alias,
            )
        }
        1 => {
            ui.status_line(
                &t("shortcut_setup_skipped", config.language()),
                "info",
                Tone::Info,
            );
            if matches!(mode, ShortcutMode::Startup) {
                config.mark_shortcut_setup_completed();
                config.save_global()?;
            }
            Ok(())
        }
        _ => {
            let alternative = alternative.ok_or_else(|| anyhow!("alternative shortcut missing"))?;
            prompt_assign_preferred_shortcut(
                ui,
                shell,
                config,
                mode,
                alternative.name.to_string(),
                None,
            )
        }
    }
}

fn preview_and_apply_plan(
    ui: &CliUi,
    shell: &PowerShellContext,
    config: &mut LoadedConfig,
    plan: ShortcutPlan,
) -> Result<()> {
    let backup_path = build_backup_path(&shell.profile_path)?;
    ui.key_values(
        &t("shortcut_preview_meta", config.language()),
        &[
            (
                t("shortcut_profile_label", config.language()).as_str(),
                shell.profile_path.display().to_string(),
            ),
            (
                t("shortcut_backup_label", config.language()).as_str(),
                backup_path.display().to_string(),
            ),
        ],
        "config",
    );
    ui.panel(
        &t("shortcut_preview_title", config.language()),
        &build_shortcut_block(&plan),
        "preview",
        Tone::Accent,
    );

    let confirmed = Confirm::new()
        .with_prompt(t("shortcut_apply_confirm", config.language()))
        .default(true)
        .interact()?;
    if !confirmed {
        ui.status_line(
            &t("shortcut_setup_skipped", config.language()),
            "info",
            Tone::Info,
        );
        return Ok(());
    }

    apply_shortcut_plan(shell, &plan, &backup_path)?;
    config.mark_shortcut_setup_completed();
    config.record_shortcut_backup(&shell.profile_path, Some(&backup_path));
    config.save_global()?;
    ui.status_line(
        &tf(
            "shortcut_apply_success",
            config.language(),
            &[("shortcut", plan.shortcut_name.as_str())],
        ),
        "success",
        Tone::Success,
    );
    Ok(())
}

fn rollback_shortcut_setup(config: &mut LoadedConfig) -> Result<()> {
    let ui = CliUi::default();
    if !cfg!(windows) {
        ui.status_line(
            &t("shortcut_windows_only", config.language()),
            "warning",
            Tone::Warning,
        );
        return Ok(());
    }

    if config.global.shortcut_profile_path.trim().is_empty()
        || config.global.shortcut_backup_path.trim().is_empty()
    {
        ui.status_line(
            &t("shortcut_no_backup", config.language()),
            "warning",
            Tone::Warning,
        );
        return Ok(());
    }

    let profile_path = PathBuf::from(config.global.shortcut_profile_path.clone());
    let backup_path = PathBuf::from(config.global.shortcut_backup_path.clone());
    if !backup_path.exists() {
        ui.status_line(
            &t("shortcut_no_backup", config.language()),
            "warning",
            Tone::Warning,
        );
        return Ok(());
    }

    ui.key_values(
        &t("shortcut_rollback_title", config.language()),
        &[
            (
                t("shortcut_profile_label", config.language()).as_str(),
                profile_path.display().to_string(),
            ),
            (
                t("shortcut_backup_label", config.language()).as_str(),
                backup_path.display().to_string(),
            ),
        ],
        "warning",
    );

    let confirmed = Confirm::new()
        .with_prompt(t("shortcut_rollback_confirm", config.language()))
        .default(false)
        .interact()?;
    if !confirmed {
        ui.status_line(
            &t("shortcut_setup_skipped", config.language()),
            "info",
            Tone::Info,
        );
        return Ok(());
    }

    let backup_content = fs::read_to_string(&backup_path)
        .with_context(|| format!("failed to read backup {}", backup_path.display()))?;
    if let Some(parent) = profile_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }
    fs::write(&profile_path, backup_content)
        .with_context(|| format!("failed to restore {}", profile_path.display()))?;
    config.reset_shortcut_setup();
    config.save_global()?;
    ui.status_line(
        &t("shortcut_rollback_done", config.language()),
        "success",
        Tone::Success,
    );
    Ok(())
}

fn apply_shortcut_plan(
    shell: &PowerShellContext,
    plan: &ShortcutPlan,
    backup_path: &Path,
) -> Result<()> {
    if let Some(parent) = shell.profile_path.parent() {
        fs::create_dir_all(parent)
            .with_context(|| format!("failed to create {}", parent.display()))?;
    }

    fs::write(backup_path, &shell.profile_content)
        .with_context(|| format!("failed to create backup {}", backup_path.display()))?;

    let mut updated = strip_managed_block(&shell.profile_content);
    if !updated.trim().is_empty() {
        updated = updated.trim_end().to_string();
        updated.push_str("\r\n\r\n");
    }
    updated.push_str(&build_shortcut_block(plan));
    updated.push_str("\r\n");

    fs::write(&shell.profile_path, updated)
        .with_context(|| format!("failed to update {}", shell.profile_path.display()))?;
    Ok(())
}

fn scan_shortcuts(shell: &PowerShellContext) -> Result<Vec<ShortcutCandidate>> {
    SHORTCUT_CANDIDATES
        .iter()
        .map(|name| scan_shortcut(shell, name))
        .collect()
}

fn scan_shortcut(shell: &PowerShellContext, name: &'static str) -> Result<ShortcutCandidate> {
    if shell.has_managed_alias(name) {
        return Ok(ShortcutCandidate {
            name,
            resolution: ShortcutResolution::OwnedByVibeCommand {
                source: shell.profile_path.display().to_string(),
            },
        });
    }

    if shell.profile_mentions(name) {
        return Ok(ShortcutCandidate {
            name,
            resolution: ShortcutResolution::Conflict(ConflictInfo {
                command: PowerShellCommandInfo {
                    command_type: Value::String("Profile".to_string()),
                    definition: shell.profile_path.display().to_string(),
                    path: String::new(),
                },
                display_name: "PowerShell profile".to_string(),
                recommended_command: None,
            }),
        });
    }

    let Some(command) = shell.resolve_external_command(name)? else {
        return Ok(ShortcutCandidate {
            name,
            resolution: ShortcutResolution::Free,
        });
    };

    if is_vibecommand_command(&command)? {
        return Ok(ShortcutCandidate {
            name,
            resolution: ShortcutResolution::OwnedByVibeCommand {
                source: command_source(&command),
            },
        });
    }

    let (display_name, recommended_command) = classify_conflict(shell, &command);
    Ok(ShortcutCandidate {
        name,
        resolution: ShortcutResolution::Conflict(ConflictInfo {
            command,
            display_name,
            recommended_command,
        }),
    })
}

fn render_scan_summary(
    ui: &CliUi,
    candidates: &[ShortcutCandidate],
    profile_path: &Path,
    language: &str,
) {
    ui.section(&t("shortcut_setup_title", language), "config");
    ui.note(&t("shortcut_setup_intro", language), Tone::Muted);
    ui.note(
        &tf(
            "shortcut_profile_note",
            language,
            &[("path", &profile_path.display().to_string())],
        ),
        Tone::Muted,
    );

    let rows = candidates
        .iter()
        .map(|candidate| {
            vec![
                candidate.name.to_string(),
                shortcut_status_text(candidate, language),
                shortcut_source_text(candidate, language),
            ]
        })
        .collect::<Vec<_>>();
    ui.table(
        &t("shortcut_status_title", language),
        &[
            t("shortcut_alias_column", language).as_str(),
            t("shortcut_status_column", language).as_str(),
            t("shortcut_source_column", language).as_str(),
        ],
        &rows,
        "list",
    );
}

fn shortcut_status_text(candidate: &ShortcutCandidate, language: &str) -> String {
    match &candidate.resolution {
        ShortcutResolution::Free => t("shortcut_status_free", language),
        ShortcutResolution::OwnedByVibeCommand { .. } => t("shortcut_status_owned", language),
        ShortcutResolution::Conflict(conflict) => tf(
            "shortcut_status_conflict",
            language,
            &[("tool", conflict.display_name.as_str())],
        ),
    }
}

fn shortcut_source_text(candidate: &ShortcutCandidate, language: &str) -> String {
    match &candidate.resolution {
        ShortcutResolution::Free => t("not_set", language),
        ShortcutResolution::OwnedByVibeCommand { source } => source.clone(),
        ShortcutResolution::Conflict(conflict) => command_source(&conflict.command),
    }
}

fn build_preserve_alias(
    shell: &PowerShellContext,
    conflict: &ConflictInfo,
) -> Result<Option<PreserveAlias>> {
    let Some(command_name) = conflict.recommended_command.as_deref() else {
        return Ok(None);
    };
    if shell.profile_mentions(command_name)
        || shell.resolve_external_command(command_name)?.is_some()
    {
        return Ok(None);
    }
    let source = command_source_path(&conflict.command)?;
    Ok(Some(PreserveAlias {
        name: command_name.to_string(),
        target_path: source,
    }))
}

fn build_shortcut_block(plan: &ShortcutPlan) -> String {
    let mut lines = vec![
        MARKER_START.to_string(),
        format!(
            "function {} {{ & '{}' @args }}",
            plan.shortcut_name,
            escape_ps_path(&plan.launcher_path)
        ),
    ];
    if let Some(alias) = &plan.preserve_alias {
        lines.push(format!(
            "function {} {{ & '{}' @args }}",
            alias.name,
            escape_ps_path(&alias.target_path)
        ));
    }
    lines.push(MARKER_END.to_string());
    lines.join("\r\n")
}

fn strip_managed_block(content: &str) -> String {
    let mut lines = Vec::new();
    let mut skipping = false;
    for line in content.lines() {
        let trimmed = line.trim();
        if trimmed == MARKER_START {
            skipping = true;
            continue;
        }
        if trimmed == MARKER_END {
            skipping = false;
            continue;
        }
        if !skipping {
            lines.push(line);
        }
    }
    lines.join("\r\n").trim().to_string()
}

fn managed_block(content: &str) -> Option<&str> {
    let start = content.find(MARKER_START)?;
    let end = content.find(MARKER_END)?;
    Some(&content[start..end + MARKER_END.len()])
}

fn profile_mentions_command(content: &str, command_name: &str) -> bool {
    let content = content.to_ascii_lowercase();
    let command_name = command_name.to_ascii_lowercase();
    content.contains(&format!("function {} ", command_name))
        || content.contains(&format!("set-alias {}", command_name))
}

fn command_source(command: &PowerShellCommandInfo) -> String {
    if !command.path.trim().is_empty() {
        command.path.clone()
    } else {
        command.definition.clone()
    }
}

fn command_source_path(command: &PowerShellCommandInfo) -> Result<PathBuf> {
    if !command.path.trim().is_empty() {
        return Ok(PathBuf::from(command.path.clone()));
    }
    bail!("conflicting command does not expose a reusable path")
}

fn classify_conflict(
    shell: &PowerShellContext,
    command: &PowerShellCommandInfo,
) -> (String, Option<String>) {
    let banner = if command.path.trim().is_empty() {
        String::new()
    } else {
        shell.capture_banner(Path::new(&command.path))
    };
    let search_blob = format!(
        "{}\n{}\n{}\n{}",
        command.path, command.definition, command.command_type, banner
    )
    .to_ascii_lowercase();

    if search_blob.contains("vercel") {
        return ("Vercel CLI".to_string(), Some("vercel".to_string()));
    }
    if search_blob.contains("github cli") {
        return ("GitHub CLI".to_string(), Some("gh".to_string()));
    }
    if search_blob.contains("aws cli") {
        return ("AWS CLI".to_string(), Some("aws".to_string()));
    }

    let display_name = banner
        .lines()
        .map(str::trim)
        .find(|line| {
            let lower = line.to_ascii_lowercase();
            !line.is_empty()
                && !lower.starts_with("(node:")
                && !lower.contains("deprecationwarning")
                && !lower.starts_with("warning:")
        })
        .map(|line| line.to_string())
        .or_else(|| {
            Path::new(&command_source(command))
                .file_stem()
                .and_then(|stem| stem.to_str())
                .map(|stem| stem.to_string())
        })
        .unwrap_or_else(|| "Unknown CLI".to_string());

    (display_name, None)
}

fn is_vibecommand_command(command: &PowerShellCommandInfo) -> Result<bool> {
    let current = current_launcher_path()?;
    let current = current.canonicalize().unwrap_or(current);
    let sibling_dir = current.parent().map(Path::to_path_buf);
    let mut owned_paths = vec![current.clone()];
    if let Some(dir) = sibling_dir {
        owned_paths.push(dir.join("vc.exe"));
        owned_paths.push(dir.join("vibecommand.exe"));
    }

    let path_owned = if command.path.trim().is_empty() {
        false
    } else {
        let resolved = PathBuf::from(&command.path);
        let resolved = resolved.canonicalize().unwrap_or(resolved);
        owned_paths.into_iter().any(|path| {
            let path = path.canonicalize().unwrap_or(path);
            path == resolved
        })
    };

    let lower = format!("{}\n{}", command.definition, command.path).to_ascii_lowercase();
    Ok(path_owned || lower.contains("vibecommand"))
}

fn current_launcher_path() -> Result<PathBuf> {
    std::env::current_exe().context("failed to locate current executable")
}

fn build_backup_path(profile_path: &Path) -> Result<PathBuf> {
    let file_name = profile_path
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| anyhow!("invalid profile path"))?;
    let stamp = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map(|duration| duration.as_secs())
        .unwrap_or_default();
    Ok(profile_path.with_file_name(format!("{file_name}.vibecommand-backup-{stamp}")))
}

fn select_powershell() -> Result<String> {
    for candidate in ["pwsh", "powershell"] {
        let result = Command::new(candidate)
            .args([
                "-NoProfile",
                "-Command",
                "$PSVersionTable.PSVersion.ToString()",
            ])
            .output();
        if result.is_ok() {
            return Ok(candidate.to_string());
        }
    }
    bail!("PowerShell is not available")
}

fn query_profile_path(executable: &str) -> Result<PathBuf> {
    let output = Command::new(executable)
        .args(["-NoProfile", "-Command", "$PROFILE.CurrentUserCurrentHost"])
        .output()
        .with_context(|| format!("failed to query profile path via {}", executable))?;
    if !output.status.success() {
        bail!("failed to determine PowerShell profile path");
    }
    let raw = String::from_utf8_lossy(&output.stdout).trim().to_string();
    if raw.is_empty() {
        bail!("PowerShell profile path is empty");
    }
    Ok(PathBuf::from(raw))
}

fn escape_ps_single_quote(value: &str) -> String {
    value.replace('\'', "''")
}

fn escape_ps_path(path: &Path) -> String {
    escape_ps_single_quote(&path.display().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn strip_managed_block_removes_only_vibecommand_section() {
        let input = "line1\r\n# >>> VibeCommand shortcuts >>>\r\nfunction vc { test }\r\n# <<< VibeCommand shortcuts <<<\r\nline2";
        assert_eq!(strip_managed_block(input), "line1\r\nline2");
    }

    #[test]
    fn build_shortcut_block_includes_preserve_alias_when_needed() {
        let plan = ShortcutPlan {
            shortcut_name: "vc".to_string(),
            launcher_path: PathBuf::from("C:\\tools\\vibecommand.exe"),
            preserve_alias: Some(PreserveAlias {
                name: "vercel".to_string(),
                target_path: PathBuf::from("C:\\Users\\me\\AppData\\Local\\pnpm\\vc.ps1"),
            }),
        };

        let block = build_shortcut_block(&plan);
        assert!(block.contains("function vc"));
        assert!(block.contains("function vercel"));
        assert!(block.contains(MARKER_START));
        assert!(block.contains(MARKER_END));
    }
}

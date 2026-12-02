pub mod ai;
pub mod catalog;
pub mod cli;
pub mod commands;
pub mod config;
pub mod db;
pub mod error;
pub mod i18n;
mod notice;
pub mod onboarding;
pub mod safety;
pub mod ui;

use clap::{CommandFactory, Parser};
use cli::{Cli, Commands};
use serde_json::{json, Value};
use std::time::{SystemTime, UNIX_EPOCH};

const TOOL_VERSION: &str = env!("CARGO_PKG_VERSION");

pub fn main_entry() -> anyhow::Result<()> {
    if notice::worker_entry() {
        return Ok(());
    }
    run_entry(Cli::parse())
}

pub fn agent_entry() -> anyhow::Result<()> {
    if notice::worker_entry() {
        return Ok(());
    }
    let vc = format!("vc{}", std::env::consts::EXE_SUFFIX);
    let args = [vc.into(), "agent".into()]
        .into_iter()
        .chain(std::env::args_os().skip(1));
    run_entry(Cli::parse_from(args))
}

#[tokio::main]
async fn run_entry(cli: Cli) -> anyhow::Result<()> {
    // Update checks must work without project config, AI onboarding or shell setup,
    // including the failure path (which otherwise reloads config to format errors).
    if let Some(Commands::Update(args)) = &cli.command {
        if !commands::update::execute(
            args,
            cli.json,
            cli.non_interactive,
            cli.request_id.as_deref(),
        )
        .await?
        {
            std::process::exit(1);
        }
        return Ok(());
    }
    if let Err(error) = run(cli).await {
        let language = config::LoadedConfig::load()
            .map(|cfg| cfg.language().to_string())
            .unwrap_or_else(|_| "en".to_string());
        eprintln!(
            "{}",
            error::humanizer::humanize_error(&error.to_string(), &language)
        );
        std::process::exit(1);
    }
    Ok(())
}

async fn run(cli: Cli) -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .init();

    if matches!(cli.command, Some(Commands::Capabilities)) {
        return print_capabilities(cli.request_id.as_deref());
    }

    if !cli.json && !cli.non_interactive && cli.request_id.is_none() {
        notice::startup();
    }

    if cli.command.is_none() && cli.ask.is_empty() {
        Cli::command().print_help()?;
        println!();
        return Ok(());
    }

    let mut cfg = config::LoadedConfig::load()?;

    let should_force_onboarding = !cfg.global.onboarding_completed
        && !matches!(
            cli.command,
            Some(
                Commands::Capabilities
                    | Commands::Config { .. }
                    | Commands::Setup
                    | Commands::Init
                    | Commands::Doctor { .. }
                    | Commands::Lang { .. }
            )
        );

    if should_force_onboarding {
        onboarding::run_onboarding(&mut cfg)?;
    }

    if commands::doctor::should_run_startup_shortcut_setup(&cfg)
        && !matches!(cli.command, Some(Commands::Doctor { .. }))
    {
        commands::doctor::maybe_run_startup_shortcut_setup(&mut cfg)?;
    }

    match &cli.command {
        Some(Commands::Capabilities) => unreachable!("capabilities handled before configuration"),
        Some(Commands::Doctor { action }) => {
            commands::doctor::execute(&mut cfg, action.as_ref())?;
        }
        Some(Commands::Explain { command }) => {
            commands::explain::execute(&command.join(" "), &cfg).await?;
        }
        Some(Commands::History { action, limit }) => {
            commands::history::execute(action.as_ref(), *limit, &cfg).await?;
        }
        Some(Commands::Config {
            show,
            list_profiles,
            configure_ai,
            ai_profile,
            ai_use,
            ai_new,
            ai_provider,
            ai_model,
            ai_key,
            ai_base_url,
            language,
        }) => {
            commands::config::execute(
                &mut cfg,
                *show,
                *list_profiles,
                *configure_ai,
                ai_profile.as_deref(),
                ai_use.as_deref(),
                *ai_new,
                ai_provider.as_deref(),
                ai_model.as_deref(),
                ai_key.as_deref(),
                ai_base_url.as_deref(),
                language.as_deref(),
            )?;
        }
        Some(Commands::Lang {
            language,
            list_languages,
        }) => {
            commands::config::execute_lang(&mut cfg, language.as_deref(), *list_languages)?;
        }
        Some(Commands::Agent { task }) => {
            commands::agent::execute(&task.join(" "), &cfg).await?;
        }
        Some(Commands::Setup) | Some(Commands::Init) => {
            onboarding::run_onboarding(&mut cfg)?;
        }
        Some(Commands::Update(_)) => unreachable!("update handled before configuration"),
        None => {
            if cli.ask.is_empty() {
                commands::agent::execute("", &cfg).await?;
            } else {
                commands::ask::execute(&cli.ask.join(" "), &cfg).await?;
            }
        }
    }

    Ok(())
}

fn print_capabilities(request_id: Option<&str>) -> anyhow::Result<()> {
    let schema = |properties: Value, required: Vec<&str>| {
        json!({
            "type": "object",
            "properties": properties,
            "required": required,
            "additionalProperties": false
        })
    };
    let command = |name: &str, arguments_schema: Value| {
        json!({
            "name": name,
            "readOnly": true,
            "supportsDryRun": false,
            "supportsStream": false,
            "supportsCancel": false,
            "argumentsSchema": arguments_schema,
            "riskLevel": "low",
            "requiresProject": false,
            "requiresNetwork": false,
            "requiresIdentity": false
        })
    };
    let data = json!({
        "protocolVersion": "1.0",
        "tool": "vc",
        "toolVersion": TOOL_VERSION,
        "commands": [
            command("doctor", schema(json!({}), vec![])),
            command("explain", schema(json!({
                "command": {"type": "array", "items": {"type": "string"}}
            }), vec!["command"]))
        ],
        "dependencies": [],
        "minimumGuiVersion": "0.1.0"
    });
    print_envelope(request_id, data, Value::Null)
}

fn print_envelope(request_id: Option<&str>, data: Value, error: Value) -> anyhow::Result<()> {
    let generated_id = format!(
        "vc-{}",
        SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_nanos()
    );
    println!(
        "{}",
        serde_json::to_string(&json!({
            "protocolVersion": "1.0",
            "tool": "vc",
            "toolVersion": TOOL_VERSION,
            "requestId": request_id.unwrap_or(&generated_id),
            "ok": error.is_null(),
            "data": data,
            "warnings": [],
            "error": error
        }))?
    );
    Ok(())
}

pub mod ai;
pub mod cli;
pub mod commands;
pub mod config;
pub mod db;
pub mod error;
pub mod i18n;
pub mod onboarding;
pub mod safety;
pub mod ui;

use clap::{CommandFactory, Parser};
use cli::{Cli, Commands};

#[tokio::main]
pub async fn main_entry() -> anyhow::Result<()> {
    if let Err(error) = run().await {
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

async fn run() -> anyhow::Result<()> {
    tracing_subscriber::fmt()
        .with_max_level(tracing::Level::WARN)
        .with_ansi(false)
        .init();

    let cli = Cli::parse();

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
                Commands::Config { .. }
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
        Some(Commands::Update { check }) => {
            commands::update::execute(&cfg, *check).await?;
        }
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

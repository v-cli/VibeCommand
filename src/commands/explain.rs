use anyhow::Result;

use crate::ai;
use crate::config::LoadedConfig;
use crate::i18n::t;
use crate::ui::{CliUi, Tone};

pub async fn execute(command: &str, config: &LoadedConfig) -> Result<()> {
    let ui = CliUi::default();
    let provider = ai::get_provider(config)?;
    let explanation = ui
        .run_with_spinner_async(
            &t("explaining_command", config.language()),
            "ai",
            || async { provider.explain_command(command, config.language()).await },
        )
        .await?;
    ui.panel(
        &t("command_heading", config.language()),
        command,
        "status",
        Tone::Accent,
    );
    ui.panel(
        &t("explanation_title", config.language()),
        &explanation,
        "ai",
        Tone::Info,
    );
    Ok(())
}

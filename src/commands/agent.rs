use anyhow::Result;

use crate::ai;
use crate::config::LoadedConfig;
use crate::i18n::t;
use crate::ui::{agent_tui, CliUi, Tone};

pub async fn execute(task: &str, config: &LoadedConfig) -> Result<()> {
    let ui = CliUi::new(Some("VC"));

    ui.status_line(
        &t("agent_initializing", config.language()),
        "status",
        Tone::Info,
    );
    ui.status_line(
        "Loading the AI provider and session runtime",
        "ai",
        Tone::Ai,
    );

    let provider = ai::get_provider(config)?;

    ui.status_line(
        "Agent TUI is ready and will now take over the terminal",
        "status",
        Tone::Success,
    );

    agent_tui::run(task, provider.as_ref(), config).await
}

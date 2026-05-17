use crate::commands::config::run_ai_setup_wizard;
use crate::config::LoadedConfig;
use crate::i18n;
use crate::ui::{CliUi, Tone};
use anyhow::Result;
use dialoguer::{Confirm, Select};

pub fn run_onboarding(config: &mut LoadedConfig) -> Result<()> {
    let ui = CliUi::default();
    ui.section(&i18n::t("onboarding_title", "en"), "config");
    ui.note(&i18n::t("onboarding_intro", "en"), Tone::Muted);
    println!();

    let language_options = vibe_core::i18n::I18n::supported_languages();
    let langs = vec![
        "English (en)",
        "Deutsch (de)",
        "Español (es)",
        "Français (fr)",
        "日本語 (ja)",
        "한국어 (ko)",
        "Русский (ru)",
        "简体中文 (zh-CN)",
        "繁體中文 (zh-TW)",
    ];
    let lang_selection = Select::new()
        .with_prompt(i18n::t("choose_language", "en"))
        .items(&langs)
        .default(0)
        .interact()?;

    let language = language_options
        .get(lang_selection)
        .copied()
        .unwrap_or("en")
        .to_string();
    config.set_language(&language);

    if Confirm::new()
        .with_prompt(i18n::t("configure_ai_now", config.language()))
        .default(true)
        .interact()?
    {
        run_ai_setup_wizard(config, None)?;
    }

    config.mark_onboarding_completed();
    config.save_all()?;

    ui.status_line(
        &i18n::t("onboarding_complete", config.language()),
        "success",
        Tone::Success,
    );
    println!();

    Ok(())
}

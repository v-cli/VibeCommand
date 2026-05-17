use anyhow::Result;
use serde::Deserialize;

use crate::config::LoadedConfig;
use crate::i18n::tf;
use crate::ui::{CliUi, Tone};

const BUILD_VERSION: &str = include_str!(concat!(env!("CARGO_MANIFEST_DIR"), "/VERSION"));

#[derive(Debug, Deserialize)]
struct UpdateManifest {
    version: String,
    download_url: Option<String>,
    notes: Option<String>,
}

pub async fn execute(_config: &LoadedConfig, check: bool) -> Result<()> {
    let current_build = BUILD_VERSION.trim();
    let language = _config.language();
    let ui = CliUi::default();
    ui.status_line(
        &tf(
            "current_version",
            language,
            &[
                ("version", env!("CARGO_PKG_VERSION")),
                ("build", current_build),
            ],
        ),
        "status",
        Tone::Info,
    );

    let manifest_url = match std::env::var("VC_UPDATE_MANIFEST_URL") {
        Ok(value) if !value.trim().is_empty() => value,
        _ => {
            ui.status_line(
                &crate::i18n::t("update_source_missing", language),
                "warning",
                Tone::Warning,
            );
            if !check {
                ui.status_line(
                    &crate::i18n::t("set_update_source", language),
                    "info",
                    Tone::Info,
                );
            }
            return Ok(());
        }
    };

    let manifest = ui
        .run_with_spinner_async(
            &crate::i18n::t("checking_for_updates", language),
            "status",
            || async {
                reqwest::get(&manifest_url)
                    .await?
                    .json::<UpdateManifest>()
                    .await
            },
        )
        .await?;
    if manifest.version.trim() == current_build
        || manifest.version.trim() == env!("CARGO_PKG_VERSION")
    {
        ui.status_line(
            &crate::i18n::t("already_latest", language),
            "success",
            Tone::Success,
        );
        return Ok(());
    }

    ui.status_line(
        &tf(
            "update_available",
            language,
            &[("version", manifest.version.as_str())],
        ),
        "info",
        Tone::Info,
    );
    if let Some(notes) = manifest.notes.as_deref() {
        ui.panel(
            &crate::i18n::t("update_notes_title", language),
            notes,
            "info",
            Tone::Info,
        );
    }
    if let Some(download_url) = manifest.download_url.as_deref() {
        ui.status_line(
            &tf("download", language, &[("url", download_url)]),
            "info",
            Tone::Info,
        );
    }

    if !check {
        ui.status_line(
            &crate::i18n::t("auto_update_not_configured", language),
            "warning",
            Tone::Warning,
        );
    }

    Ok(())
}

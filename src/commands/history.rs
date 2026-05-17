use crate::cli::HistoryCommands;
use crate::config::LoadedConfig;
use crate::db::history::{clear_history, get_history, get_history_item, search_history};
use crate::i18n::{t, tf};
use crate::ui::{CliUi, Tone};
use anyhow::Result;

fn print_history(items: &[crate::db::history::HistoryItem], language: &str) {
    let ui = CliUi::default();
    if items.is_empty() {
        ui.status_line(&t("history_none", language), "warning", Tone::Warning);
        return;
    }

    let id_label = t("id_label", language);
    let status_label = t("status_label", language);
    let created_at_label = t("created_at_label", language);
    let input_label = t("input_label", language);
    let command_label = t("command_label", language);
    let rows = items
        .iter()
        .map(|item| {
            vec![
                item.id.to_string(),
                if item.exit_code == 0 {
                    t("status_ok", language)
                } else {
                    t("status_failed", language)
                },
                item.created_at.clone(),
                item.input.clone(),
                item.command.clone(),
            ]
        })
        .collect::<Vec<_>>();
    ui.table(
        &t("history_title", language),
        &[
            id_label.as_str(),
            status_label.as_str(),
            created_at_label.as_str(),
            input_label.as_str(),
            command_label.as_str(),
        ],
        &rows,
        "list",
    );
}

pub async fn execute(
    action: Option<&HistoryCommands>,
    limit: usize,
    config: &LoadedConfig,
) -> Result<()> {
    let ui = CliUi::default();
    match action {
        Some(HistoryCommands::Search { query }) => {
            let query = query.join(" ");
            let items = search_history(&query, limit)?;
            print_history(&items, config.language());
        }
        Some(HistoryCommands::Run { id }) => {
            if let Some(item) = get_history_item(*id)? {
                crate::commands::ask::preview_and_execute(&item.input, &item.command, config)
                    .await?;
            } else {
                ui.status_line(
                    &tf(
                        "history_item_not_found",
                        config.language(),
                        &[("id", &id.to_string())],
                    ),
                    "warning",
                    Tone::Warning,
                );
            }
        }
        Some(HistoryCommands::Clear) => {
            let count = clear_history()?;
            ui.status_line(
                &tf(
                    "history_cleared",
                    config.language(),
                    &[("count", &count.to_string())],
                ),
                "save",
                Tone::Success,
            );
        }
        None => {
            let history = get_history(limit)?;
            print_history(&history, config.language());
        }
    }

    Ok(())
}

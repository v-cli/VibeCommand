use anyhow::{bail, Result};
use dialoguer::{Confirm, Input, Password, Select};

use crate::config::{
    default_profile_seed, find_ai_profile, mask_secret, provider_defaults, validate_language,
    LoadedConfig, PROVIDERS,
};
use crate::i18n::{t, tf};
use crate::ui::{CliUi, Tone};

fn provider_labels() -> Vec<String> {
    PROVIDERS
        .iter()
        .map(|provider| {
            let defaults = provider_defaults(provider);
            format!("{provider} - {}", defaults.note)
        })
        .collect()
}

const SUPPORTED_LANGUAGE_LABELS: [(&str, &str); 9] = [
    ("en", "English"),
    ("de", "Deutsch"),
    ("es", "Español"),
    ("fr", "Français"),
    ("ja", "日本語"),
    ("ko", "한국어"),
    ("ru", "Русский"),
    ("zh-CN", "简体中文"),
    ("zh-TW", "繁體中文"),
];

pub fn execute_lang(
    config: &mut LoadedConfig,
    language: Option<&str>,
    list_languages: bool,
) -> Result<()> {
    let ui = CliUi::default();
    let current_language = config.language().to_string();
    ui.section(&t("language_section", &current_language), "lang");

    if list_languages {
        ui.status_line(
            &t("supported_languages", &current_language),
            "list",
            Tone::Info,
        );
        for (index, (code, name)) in SUPPORTED_LANGUAGE_LABELS.iter().enumerate() {
            ui.note(
                &format!("  {}. {} ({})", index + 1, name, code),
                Tone::Muted,
            );
        }
        return Ok(());
    }

    if let Some(language) = language {
        let normalized_language = vibe_core::i18n::I18n::normalize_language(language);
        validate_language(&normalized_language)?;
        config.set_language(&normalized_language);
        config.save_global()?;
        ui.status_line(
            &tf(
                "language_updated",
                config.language(),
                &[("language", &normalized_language)],
            ),
            "lang",
            Tone::Success,
        );
    } else {
        ui.status_line(
            &tf(
                "current_language",
                &current_language,
                &[("language", &current_language)],
            ),
            "lang",
            Tone::Info,
        );
        ui.note(&t("language_usage", &current_language), Tone::Muted);
    }

    Ok(())
}

fn provider_index(provider: &str) -> usize {
    PROVIDERS
        .iter()
        .position(|candidate| *candidate == provider)
        .unwrap_or(0)
}

pub fn run_ai_setup_wizard(
    config: &mut LoadedConfig,
    profile_query: Option<&str>,
) -> Result<Option<String>> {
    let current_settings = config.resolve_ai_settings();
    let existing_profile = profile_query
        .map(|query| find_ai_profile(&config.ai_profiles(), query))
        .transpose()?;
    let seed_profile = existing_profile
        .clone()
        .or_else(|| config.active_profile())
        .unwrap_or_else(|| default_profile_seed(&current_settings));

    let labels = provider_labels();
    let provider_selection = Select::new()
        .with_prompt(t("choose_ai_provider", config.language()))
        .items(&labels)
        .default(provider_index(&seed_profile.provider))
        .interact()?;
    let provider = PROVIDERS[provider_selection];
    let defaults = provider_defaults(provider);

    let keep_existing_profile_values = seed_profile.provider == provider;
    let force_openai_provider_defaults = provider == "openai";
    let model_default = if keep_existing_profile_values && !force_openai_provider_defaults {
        seed_profile.model.clone()
    } else {
        defaults.model.to_string()
    };
    let base_url_default = if keep_existing_profile_values && !force_openai_provider_defaults {
        seed_profile.base_url.clone()
    } else {
        defaults.base_url.to_string()
    };

    let model: String = Input::new()
        .with_prompt(t("model", config.language()))
        .default(model_default)
        .interact_text()?;
    let base_url: String = Input::new()
        .with_prompt(t("base_url", config.language()))
        .default(base_url_default)
        .interact_text()?;

    let key_prompt = if existing_profile
        .as_ref()
        .is_some_and(|profile| !profile.api_key.trim().is_empty())
    {
        tf(
            "api_key_keep_current",
            config.language(),
            &[("value", &mask_secret(&seed_profile.api_key))],
        )
    } else {
        tf(
            "api_key_env_hint",
            config.language(),
            &[("env_key", defaults.env_key)],
        )
    };

    let input_api_key = Password::new()
        .with_prompt(key_prompt)
        .allow_empty_password(true)
        .interact()?;
    let api_key = if input_api_key.trim().is_empty() {
        if keep_existing_profile_values {
            seed_profile.api_key.clone()
        } else {
            String::new()
        }
    } else {
        input_api_key
    };

    let saved_profile = if let Some(existing) = existing_profile {
        config.update_ai_profile(
            &existing.id,
            Some(provider),
            Some(&model),
            Some(&base_url),
            Some(&api_key),
        )?
    } else {
        config.create_ai_profile(provider, &model, &base_url, &api_key, true)?
    };

    config.save_all()?;
    Ok(Some(saved_profile.name))
}

fn show_config(config: &LoadedConfig) {
    let ui = CliUi::default();
    let settings = config.resolve_ai_settings();
    let profiles = config.ai_profiles();

    let project_root = t("project_root", config.language());
    let language = t("language", config.language());
    let active_ai_profile = t("active_ai_profile", config.language());
    let effective_provider = t("effective_provider", config.language());
    let effective_model = t("effective_model", config.language());
    let effective_base_url = t("effective_base_url", config.language());
    let effective_protocol = t("effective_protocol", config.language());
    let key_source = t("key_source", config.language());
    let ai_key = t("ai_key", config.language());
    let current_key = if settings.api_key.trim().is_empty() {
        t("not_set", config.language())
    } else {
        mask_secret(&settings.api_key)
    };
    ui.key_values(
        &t("current_configuration", config.language()),
        &[
            (
                project_root.as_str(),
                config.project_root.display().to_string(),
            ),
            (language.as_str(), config.language().to_string()),
            (
                active_ai_profile.as_str(),
                settings
                    .active_profile_name
                    .clone()
                    .unwrap_or_else(|| t("not_set", config.language())),
            ),
            (effective_provider.as_str(), settings.provider.clone()),
            (effective_model.as_str(), settings.model.clone()),
            (effective_base_url.as_str(), settings.base_url.clone()),
            (
                effective_protocol.as_str(),
                settings.api_format.as_str().to_string(),
            ),
            (key_source.as_str(), settings.key_source.clone()),
            (ai_key.as_str(), current_key),
        ],
        "config",
    );

    if profiles.is_empty() {
        ui.status_line(
            &t("saved_ai_profiles_none", config.language()),
            "warning",
            Tone::Warning,
        );
        return;
    }

    ui.section(&t("saved_ai_profiles", config.language()), "list");
    for profile in profiles {
        let current_marker = if settings.active_profile_id.as_deref() == Some(profile.id.as_str()) {
            format!("[{}]", t("state_current", config.language()))
        } else {
            format!("[{}]", t("state_inactive", config.language()))
        };
        let defaults = provider_defaults(&profile.provider);
        let key_display = if profile.api_key.trim().is_empty() {
            format!("{} {}", t("not_set", config.language()), defaults.env_key)
        } else {
            mask_secret(&profile.api_key)
        };
        ui.key_values(
            &format!("{current_marker} {}", profile.name),
            &[
                ("provider", profile.provider),
                ("model", profile.model),
                ("base_url", profile.base_url),
                ("key", key_display),
            ],
            "ai",
        );
    }
}

fn list_profiles(config: &LoadedConfig) {
    let ui = CliUi::default();
    let settings = config.resolve_ai_settings();
    let profiles = config.ai_profiles();
    if profiles.is_empty() {
        ui.status_line(
            &t("saved_ai_profiles_none", config.language()),
            "warning",
            Tone::Warning,
        );
        return;
    }

    ui.section(&t("ai_profile_list", config.language()), "list");
    for profile in profiles {
        let current = settings.active_profile_id.as_deref() == Some(profile.id.as_str());
        let state = if current {
            t("state_current", config.language())
        } else {
            t("state_inactive", config.language())
        };
        let defaults = provider_defaults(&profile.provider);
        let key_display = if profile.api_key.trim().is_empty() {
            format!("{} {}", t("not_set", config.language()), defaults.env_key)
        } else {
            mask_secret(&profile.api_key)
        };
        ui.key_values(
            &format!("[{state}] {}", profile.name),
            &[
                ("provider", profile.provider),
                ("model", profile.model),
                ("base_url", profile.base_url),
                ("key", key_display),
            ],
            "ai",
        );
    }
}

pub fn execute(
    config: &mut LoadedConfig,
    show: bool,
    list_profiles_flag: bool,
    configure_ai: bool,
    ai_profile: Option<&str>,
    ai_use: Option<&str>,
    ai_new: bool,
    ai_provider: Option<&str>,
    ai_model: Option<&str>,
    ai_key: Option<&str>,
    ai_base_url: Option<&str>,
    language: Option<&str>,
) -> Result<()> {
    let ui = CliUi::default();
    let mut updated = false;

    if let Some(language) = language {
        let normalized_language = vibe_core::i18n::I18n::normalize_language(language);
        validate_language(&normalized_language)?;
        config.set_language(&normalized_language);
        config.save_global()?;
        ui.status_line(
            &tf(
                "language_updated",
                config.language(),
                &[("language", &normalized_language)],
            ),
            "lang",
            Tone::Success,
        );
        updated = true;
    }

    if let Some(profile_query) = ai_use {
        let profile = config.switch_ai_profile(profile_query)?;
        config.save_project()?;
        ui.status_line(
            &tf(
                "switched_to",
                config.language(),
                &[("name", profile.name.as_str())],
            ),
            "save",
            Tone::Success,
        );
        updated = true;
    }

    if configure_ai {
        if let Some(profile_name) = run_ai_setup_wizard(config, ai_profile)? {
            ui.status_line(
                &tf(
                    "saved_profile",
                    config.language(),
                    &[("name", profile_name.as_str())],
                ),
                "save",
                Tone::Success,
            );
            updated = true;
        }
    }

    let ai_field_updates =
        ai_provider.is_some() || ai_model.is_some() || ai_key.is_some() || ai_base_url.is_some();
    if ai_field_updates {
        if ai_new && ai_profile.is_some() {
            bail!("--ai-new cannot be used with --ai-profile");
        }

        let current_settings = config.resolve_ai_settings();
        let current_profile = config.active_profile();
        let target_profile = ai_profile
            .map(|query| find_ai_profile(&config.ai_profiles(), query))
            .transpose()?;

        let (provider, model, base_url, api_key) = if ai_new {
            let seed_profile = current_profile
                .clone()
                .unwrap_or_else(|| default_profile_seed(&current_settings));
            let next_provider = ai_provider
                .map(str::to_string)
                .unwrap_or_else(|| seed_profile.provider.clone());
            let provider_defaults = provider_defaults(&next_provider);
            let use_provider_defaults = next_provider != seed_profile.provider;
            let model = ai_model.unwrap_or(if use_provider_defaults {
                provider_defaults.model
            } else {
                seed_profile.model.as_str()
            });
            let base_url = ai_base_url.unwrap_or(if use_provider_defaults {
                provider_defaults.base_url
            } else {
                seed_profile.base_url.as_str()
            });
            let api_key = ai_key.unwrap_or(if use_provider_defaults {
                ""
            } else {
                seed_profile.api_key.as_str()
            });
            (
                next_provider,
                model.to_string(),
                base_url.to_string(),
                api_key.to_string(),
            )
        } else {
            let base_profile = target_profile
                .clone()
                .or(current_profile.clone())
                .unwrap_or_else(|| default_profile_seed(&current_settings));
            let next_provider = ai_provider
                .map(str::to_string)
                .unwrap_or_else(|| base_profile.provider.clone());
            let provider_defaults = provider_defaults(&next_provider);
            let use_provider_defaults = next_provider != base_profile.provider;
            let model = ai_model.unwrap_or(if use_provider_defaults {
                provider_defaults.model
            } else {
                base_profile.model.as_str()
            });
            let base_url = ai_base_url.unwrap_or(if use_provider_defaults {
                provider_defaults.base_url
            } else {
                base_profile.base_url.as_str()
            });
            let api_key = ai_key.unwrap_or(if use_provider_defaults {
                ""
            } else {
                base_profile.api_key.as_str()
            });
            (
                next_provider,
                model.to_string(),
                base_url.to_string(),
                api_key.to_string(),
            )
        };

        if ai_new {
            let profile = config.create_ai_profile(&provider, &model, &base_url, &api_key, true)?;
            config.save_all()?;
            ui.status_line(
                &tf(
                    "added_switched_profile",
                    config.language(),
                    &[("name", profile.name.as_str())],
                ),
                "save",
                Tone::Success,
            );
        } else {
            let target_query = ai_profile
                .map(str::to_string)
                .or_else(|| current_profile.map(|profile| profile.id))
                .filter(|value| !value.trim().is_empty());
            if let Some(target_query) = target_query {
                let profile = config.update_ai_profile(
                    &target_query,
                    Some(&provider),
                    Some(&model),
                    Some(&base_url),
                    Some(&api_key),
                )?;
                config.save_all()?;
                ui.status_line(
                    &tf(
                        "updated_profile",
                        config.language(),
                        &[("name", profile.name.as_str())],
                    ),
                    "save",
                    Tone::Success,
                );
            } else {
                let profile =
                    config.create_ai_profile(&provider, &model, &base_url, &api_key, true)?;
                config.save_all()?;
                ui.status_line(
                    &tf(
                        "added_switched_profile",
                        config.language(),
                        &[("name", profile.name.as_str())],
                    ),
                    "save",
                    Tone::Success,
                );
            }
        }
        updated = true;
    }

    if !updated && !show && !list_profiles_flag {
        show_config(config);
        return Ok(());
    }

    if list_profiles_flag {
        list_profiles(config);
    } else if show {
        show_config(config);
    } else if !updated
        && Confirm::new()
            .with_prompt(t("show_current_configuration", config.language()))
            .default(true)
            .interact()?
    {
        show_config(config);
    }

    Ok(())
}

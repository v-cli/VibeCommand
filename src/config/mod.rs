pub mod schema;

use anyhow::{anyhow, bail, Result};
use schema::{AiProfile, AppConfig, ProjectConfig};
use std::path::{Path, PathBuf};

// Re-export AI provider types from vibe-core (single source of truth).
pub use vibe_core::config::provider::ApiFormat;
pub use vibe_core::config::provider::PROVIDERS;
use vibe_core::config::ConfigManager;

pub const APP_NAME: &str = "vc";
pub const VIBE_DIR: &str = ".vibe";
pub const MAX_AI_PROFILES: u8 = 99;

/// VC-local provider defaults struct.
///
/// Wraps the vibe-core `ProviderConfig` fields for backward compatibility
/// with vc's existing profile management code.
#[derive(Debug, Clone)]
pub struct ProviderDefaults {
    pub model: &'static str,
    pub base_url: &'static str,
    pub api_format: ApiFormat,
    pub env_key: &'static str,
    pub note: &'static str,
}

#[derive(Debug, Clone)]
pub struct ResolvedAiSettings {
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
    pub api_format: ApiFormat,
    pub env_key: String,
    pub key_source: String,
    pub active_profile_id: Option<String>,
    pub active_profile_name: Option<String>,
}

#[derive(Debug, Clone)]
pub struct LoadedConfig {
    pub global: AppConfig,
    pub project: ProjectConfig,
    pub project_root: PathBuf,
}

/// Returns the default settings for a given AI provider.
pub fn provider_defaults(provider: &str) -> ProviderDefaults {
    let normalized = normalize_provider(provider);
    let core_config = vibe_core::config::provider::ProviderDefaults::for_provider(&normalized);

    let model: &'static str = Box::leak(core_config.default_model.into_boxed_str());
    let base_url: &'static str = Box::leak(core_config.api_base.into_boxed_str());
    let env_key: &'static str = Box::leak(core_config.api_key_env.into_boxed_str());
    let note: &'static str = Box::leak(core_config.note.into_boxed_str());

    ProviderDefaults {
        model,
        base_url,
        api_format: core_config.api_format,
        env_key,
        note,
    }
}

pub fn normalize_provider(provider: &str) -> String {
    vibe_core::config::provider::normalize_provider(provider)
}

pub fn compose_ai_profile_name(profile_id: &str, provider: &str, model: &str) -> String {
    format!("{profile_id}({provider}/{model})")
}

pub fn build_ai_profile(
    provider: &str,
    model: Option<&str>,
    base_url: Option<&str>,
    api_key: Option<&str>,
    profile_id: &str,
) -> AiProfile {
    let provider = normalize_provider(provider);
    let defaults = provider_defaults(&provider);
    let model = model.unwrap_or(defaults.model).trim();
    let base_url = base_url.unwrap_or(defaults.base_url).trim();
    let api_key = api_key.unwrap_or("").trim();

    AiProfile {
        id: profile_id.to_string(),
        name: compose_ai_profile_name(profile_id, &provider, model),
        provider,
        model: model.to_string(),
        base_url: base_url.to_string(),
        api_key: api_key.to_string(),
    }
}

fn parse_profile_number(raw_id: &str) -> Option<u8> {
    let suffix = raw_id.strip_prefix("API-")?;
    if suffix.len() != 2 {
        return None;
    }
    suffix
        .parse::<u8>()
        .ok()
        .filter(|value| *value <= MAX_AI_PROFILES)
}

fn normalize_profile(profile: &AiProfile) -> Option<AiProfile> {
    let profile_id = if parse_profile_number(&profile.id).is_some() {
        profile.id.clone()
    } else {
        let name = profile.name.trim();
        let prefix = name.split('(').next().unwrap_or("").trim();
        if parse_profile_number(prefix).is_some() {
            prefix.to_string()
        } else {
            return None;
        }
    };

    Some(build_ai_profile(
        &profile.provider,
        Some(&profile.model),
        Some(&profile.base_url),
        Some(&profile.api_key),
        &profile_id,
    ))
}

fn build_legacy_profile(global: &AppConfig) -> Option<AiProfile> {
    if global.ai_provider.trim().is_empty()
        && global.ai_model.trim().is_empty()
        && global.ai_base_url.trim().is_empty()
        && global.ai_api_key.trim().is_empty()
        && global.api_key.trim().is_empty()
    {
        return None;
    }

    let provider = if global.ai_provider.trim().is_empty() {
        "anthropic"
    } else {
        global.ai_provider.as_str()
    };

    Some(build_ai_profile(
        provider,
        if global.ai_model.trim().is_empty() {
            None
        } else {
            Some(global.ai_model.as_str())
        },
        if global.ai_base_url.trim().is_empty() {
            None
        } else {
            Some(global.ai_base_url.as_str())
        },
        Some(if global.ai_api_key.trim().is_empty() {
            global.api_key.as_str()
        } else {
            global.ai_api_key.as_str()
        }),
        "API-01",
    ))
}

pub fn global_config_path() -> PathBuf {
    ConfigManager::new(APP_NAME)
        .global_config_path()
        .unwrap_or_else(|| PathBuf::from(".vibe").join(format!("{APP_NAME}.toml")))
}

fn legacy_global_config_path() -> PathBuf {
    dirs::config_dir()
        .unwrap_or_else(|| PathBuf::from("."))
        .join("vibecommand")
        .join("config.toml")
}

pub fn project_config_path(project_root: &Path) -> PathBuf {
    ConfigManager::new(APP_NAME).project_config_path(project_root)
}

fn legacy_project_config_path(project_root: &Path) -> PathBuf {
    project_root.join(".vc").join("config.toml")
}

pub fn find_project_root() -> PathBuf {
    let cwd = std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."));

    if let Some(root) = vibe_core::config::paths::discover_project_root(&cwd) {
        return root;
    }

    let mut current = cwd.as_path();
    loop {
        let has_marker = project_config_path(current).exists()
            || legacy_project_config_path(current).exists()
            || current.join(".git").exists()
            || current.join("Cargo.toml").exists()
            || current.join("package.json").exists()
            || current.join("pyproject.toml").exists();
        if has_marker {
            return current.to_path_buf();
        }

        match current.parent() {
            Some(parent) => current = parent,
            None => return cwd,
        }
    }
}

impl LoadedConfig {
    pub fn load() -> Result<Self> {
        let project_root = find_project_root();

        // Project config: Migrate from legacy directory if needed
        let legacy_project_dir = project_root.join(".vc");
        let new_project_dir = project_root.join(VIBE_DIR).join(APP_NAME);
        let _ =
            vibe_core::config::legacy::migrate_legacy_config(&legacy_project_dir, &new_project_dir);

        // Global config: Load using fallback
        let new_global_path = global_config_path();
        let global = if new_global_path.exists() {
            ConfigManager::load_toml::<AppConfig>(&new_global_path).unwrap_or_default()
        } else {
            let legacy_path = legacy_global_config_path();
            if legacy_path.exists() {
                ConfigManager::load_toml::<AppConfig>(&legacy_path).unwrap_or_default()
            } else {
                AppConfig::default()
            }
        };

        // Project config: Load using ConfigManager
        let project_path = project_config_path(&project_root);
        let project = if project_path.exists() {
            ConfigManager::load_toml::<ProjectConfig>(&project_path).unwrap_or_default()
        } else {
            ProjectConfig::default()
        };

        Ok(Self {
            global,
            project,
            project_root,
        })
    }

    pub fn language(&self) -> &str {
        self.global.general.language.as_str()
    }

    pub fn ai_profiles(&self) -> Vec<AiProfile> {
        let mut profiles = self
            .global
            .ai_profiles
            .iter()
            .filter_map(normalize_profile)
            .collect::<Vec<_>>();
        if profiles.is_empty() {
            if let Some(profile) = build_legacy_profile(&self.global) {
                profiles.push(profile);
            }
        }
        profiles.sort_by(|left, right| left.id.cmp(&right.id));
        profiles
    }

    pub fn ensure_profile_storage(&mut self) {
        if !self.global.ai_profiles.is_empty() {
            return;
        }
        let profiles = self.ai_profiles();
        if profiles.is_empty() {
            return;
        }
        self.global.ai_profiles = profiles.clone();
        if self.project.active_profile_id.trim().is_empty() {
            self.set_active_project_profile(&profiles[0]);
        }
    }

    pub fn active_profile(&self) -> Option<AiProfile> {
        let profiles = self.ai_profiles();
        if profiles.is_empty() {
            return None;
        }

        let query = std::env::var("VC_AI_PROFILE")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .or_else(|| {
                let value = self.project.active_profile_id.trim();
                if value.is_empty() {
                    None
                } else {
                    Some(value.to_string())
                }
            });

        if let Some(query) = query {
            if let Ok(profile) = find_ai_profile(&profiles, &query) {
                return Some(profile);
            }
        }

        profiles.first().cloned()
    }

    pub fn resolve_ai_settings(&self) -> ResolvedAiSettings {
        let active_profile = self.active_profile();

        let profile_provider = active_profile
            .as_ref()
            .map(|profile| profile.provider.as_str())
            .unwrap_or_default();
        let provider = std::env::var("VC_AI_PROVIDER")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                if !profile_provider.is_empty() {
                    profile_provider.to_string()
                } else if !self.project.ai_provider.trim().is_empty() {
                    self.project.ai_provider.clone()
                } else if !self.global.ai_provider.trim().is_empty() {
                    self.global.ai_provider.clone()
                } else {
                    "anthropic".to_string()
                }
            });
        let provider = normalize_provider(&provider);
        let defaults = provider_defaults(&provider);

        let model = std::env::var("VC_AI_MODEL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                active_profile
                    .as_ref()
                    .map(|profile| profile.model.clone())
                    .filter(|value| !value.trim().is_empty())
                    .or_else(|| {
                        if !self.project.ai_model.trim().is_empty() {
                            Some(self.project.ai_model.clone())
                        } else if !self.global.ai_model.trim().is_empty() {
                            Some(self.global.ai_model.clone())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| defaults.model.to_string())
            });

        let base_url = std::env::var("VC_AI_BASE_URL")
            .ok()
            .filter(|value| !value.trim().is_empty())
            .unwrap_or_else(|| {
                active_profile
                    .as_ref()
                    .map(|profile| profile.base_url.clone())
                    .filter(|value| !value.trim().is_empty())
                    .or_else(|| {
                        if !self.project.ai_base_url.trim().is_empty() {
                            Some(self.project.ai_base_url.clone())
                        } else if !self.global.ai_base_url.trim().is_empty() {
                            Some(self.global.ai_base_url.clone())
                        } else {
                            None
                        }
                    })
                    .unwrap_or_else(|| defaults.base_url.to_string())
            });

        let mut key_source = "missing".to_string();
        let api_key = if let Some(profile) = active_profile
            .as_ref()
            .filter(|profile| !profile.api_key.trim().is_empty())
        {
            key_source = format!("profile {}", profile.id);
            profile.api_key.clone()
        } else if !self.global.ai_api_key.trim().is_empty() {
            key_source = "global ai_api_key".to_string();
            self.global.ai_api_key.clone()
        } else if !self.global.api_key.trim().is_empty() {
            key_source = "global api_key".to_string();
            self.global.api_key.clone()
        } else if let Ok(value) = std::env::var("VC_AI_API_KEY") {
            if !value.trim().is_empty() {
                key_source = "VC_AI_API_KEY".to_string();
                value
            } else {
                String::new()
            }
        } else if provider == "gemini" {
            if let Ok(value) = std::env::var("GOOGLE_API_KEY") {
                if !value.trim().is_empty() {
                    key_source = "GOOGLE_API_KEY".to_string();
                    value
                } else {
                    String::new()
                }
            } else if let Ok(value) = std::env::var(defaults.env_key) {
                if !value.trim().is_empty() {
                    key_source = defaults.env_key.to_string();
                    value
                } else {
                    String::new()
                }
            } else {
                String::new()
            }
        } else if let Ok(value) = std::env::var(defaults.env_key) {
            if !value.trim().is_empty() {
                key_source = defaults.env_key.to_string();
                value
            } else {
                String::new()
            }
        } else {
            String::new()
        };

        ResolvedAiSettings {
            provider,
            model,
            base_url,
            api_key,
            api_format: defaults.api_format,
            env_key: defaults.env_key.to_string(),
            key_source,
            active_profile_id: active_profile.as_ref().map(|profile| profile.id.clone()),
            active_profile_name: active_profile.as_ref().map(|profile| profile.name.clone()),
        }
    }

    pub fn set_language(&mut self, language: &str) {
        self.global.general.language = language.to_string();
    }

    pub fn mark_onboarding_completed(&mut self) {
        self.global.onboarding_completed = true;
    }

    pub fn mark_shortcut_setup_completed(&mut self) {
        self.global.shortcut_setup_completed = true;
    }

    pub fn record_shortcut_backup(&mut self, profile_path: &Path, backup_path: Option<&Path>) {
        self.global.shortcut_profile_path = profile_path.display().to_string();
        self.global.shortcut_backup_path = backup_path
            .map(|path| path.display().to_string())
            .unwrap_or_default();
    }

    pub fn clear_shortcut_backup(&mut self) {
        self.global.shortcut_profile_path.clear();
        self.global.shortcut_backup_path.clear();
    }

    pub fn reset_shortcut_setup(&mut self) {
        self.global.shortcut_setup_completed = false;
        self.clear_shortcut_backup();
    }

    pub fn save_global(&self) -> Result<()> {
        ConfigManager::save_toml(&global_config_path(), &self.global)
    }

    pub fn save_project(&self) -> Result<()> {
        ConfigManager::save_toml(&project_config_path(&self.project_root), &self.project)
    }

    pub fn save_all(&self) -> Result<()> {
        self.save_global()?;
        self.save_project()?;
        Ok(())
    }

    pub fn create_ai_profile(
        &mut self,
        provider: &str,
        model: &str,
        base_url: &str,
        api_key: &str,
        make_active: bool,
    ) -> Result<AiProfile> {
        self.ensure_profile_storage();
        let profiles = self.ai_profiles();
        let next_id = build_next_ai_profile_id(&profiles)?;
        let profile = build_ai_profile(
            provider,
            Some(model),
            Some(base_url),
            Some(api_key),
            &next_id,
        );
        self.global.ai_profiles = {
            let mut next_profiles = profiles;
            next_profiles.push(profile.clone());
            next_profiles.sort_by(|left, right| left.id.cmp(&right.id));
            next_profiles
        };
        if make_active {
            self.set_active_project_profile(&profile);
        }
        Ok(profile)
    }

    pub fn update_ai_profile(
        &mut self,
        profile_query: &str,
        provider: Option<&str>,
        model: Option<&str>,
        base_url: Option<&str>,
        api_key: Option<&str>,
    ) -> Result<AiProfile> {
        self.ensure_profile_storage();
        let profiles = self.ai_profiles();
        let current = find_ai_profile(&profiles, profile_query)?;
        let updated = build_ai_profile(
            provider.unwrap_or(current.provider.as_str()),
            Some(model.unwrap_or(current.model.as_str())),
            Some(base_url.unwrap_or(current.base_url.as_str())),
            Some(api_key.unwrap_or(current.api_key.as_str())),
            &current.id,
        );
        self.global.ai_profiles = profiles
            .into_iter()
            .map(|profile| {
                if profile.id == current.id {
                    updated.clone()
                } else {
                    profile
                }
            })
            .collect();
        if self.project.active_profile_id == updated.id {
            self.set_active_project_profile(&updated);
        }
        Ok(updated)
    }

    pub fn switch_ai_profile(&mut self, profile_query: &str) -> Result<AiProfile> {
        let profile = find_ai_profile(&self.ai_profiles(), profile_query)?;
        self.set_active_project_profile(&profile);
        Ok(profile)
    }

    fn set_active_project_profile(&mut self, profile: &AiProfile) {
        self.project.active_profile_id = profile.id.clone();
        self.project.ai_provider = profile.provider.clone();
        self.project.ai_model = profile.model.clone();
        self.project.ai_base_url = profile.base_url.clone();
    }
}

pub fn find_ai_profile(profiles: &[AiProfile], profile_query: &str) -> Result<AiProfile> {
    let query = profile_query.trim();
    if query.is_empty() {
        bail!("empty AI profile query");
    }

    if let Some(profile) = profiles
        .iter()
        .find(|profile| profile.id == query || profile.name == query)
    {
        return Ok(profile.clone());
    }

    let prefix_matches = profiles
        .iter()
        .filter(|profile| profile.id.starts_with(query) || profile.name.starts_with(query))
        .cloned()
        .collect::<Vec<_>>();

    match prefix_matches.as_slice() {
        [] => bail!("AI profile not found: {query}"),
        [profile] => Ok(profile.clone()),
        profiles => {
            let names = profiles
                .iter()
                .map(|profile| profile.name.clone())
                .collect::<Vec<_>>()
                .join(", ");
            bail!("AI profile prefix is ambiguous: {query} ({names})");
        }
    }
}

pub fn build_next_ai_profile_id(profiles: &[AiProfile]) -> Result<String> {
    let next = profiles
        .iter()
        .filter_map(|profile| parse_profile_number(&profile.id))
        .max()
        .unwrap_or(0)
        .saturating_add(1);

    if next == 0 || next > MAX_AI_PROFILES {
        bail!("AI profile limit reached ({MAX_AI_PROFILES})");
    }

    Ok(format!("API-{next:02}"))
}

pub fn default_profile_seed(settings: &ResolvedAiSettings) -> AiProfile {
    let profile_id = settings.active_profile_id.as_deref().unwrap_or("API-01");
    build_ai_profile(
        &settings.provider,
        Some(&settings.model),
        Some(&settings.base_url),
        Some(&settings.api_key),
        profile_id,
    )
}

pub fn mask_secret(value: &str) -> String {
    let trimmed = value.trim();
    if trimmed.is_empty() {
        return "(not set)".to_string();
    }

    let length = trimmed.chars().count();
    if length <= 6 {
        return "*".repeat(length);
    }

    let head = trimmed.chars().take(4).collect::<String>();
    let tail = trimmed
        .chars()
        .rev()
        .take(2)
        .collect::<String>()
        .chars()
        .rev()
        .collect::<String>();
    format!("{head}***{tail}")
}

pub fn validate_language(language: &str) -> Result<&str> {
    if vibe_core::i18n::I18n::validate_language(language) {
        Ok(language)
    } else {
        Err(anyhow!("unsupported language: {language}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn next_profile_id_uses_highest_existing_id() {
        let profiles = vec![
            build_ai_profile("openai_chat", None, None, None, "API-01"),
            build_ai_profile("gemini", None, None, None, "API-08"),
        ];
        assert_eq!(build_next_ai_profile_id(&profiles).unwrap(), "API-09");
    }

    #[test]
    fn provider_defaults_normalize_openai_responses() {
        let defaults = provider_defaults("openai_responses");
        assert_eq!(defaults.model, "gpt-4o");
        assert_eq!(defaults.base_url, "https://api.openai.com");
        assert_eq!(defaults.api_format, ApiFormat::OpenAiResponses);
    }

    #[test]
    fn find_profile_supports_prefix_queries() {
        let profiles = vec![
            build_ai_profile("openai_chat", None, None, None, "API-01"),
            build_ai_profile("gemini", None, None, None, "API-02"),
        ];
        let profile = find_ai_profile(&profiles, "API-0").unwrap_err();
        assert!(profile.to_string().contains("ambiguous"));
        let profile = find_ai_profile(&profiles, "API-02").unwrap();
        assert_eq!(profile.provider, "gemini");
    }
}

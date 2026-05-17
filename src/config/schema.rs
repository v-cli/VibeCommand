use serde::{Deserialize, Serialize};

fn default_language() -> String {
    "en".to_string()
}

fn default_confirm_before_execute() -> bool {
    true
}

fn default_history_size() -> usize {
    200
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct AppConfig {
    #[serde(default)]
    pub onboarding_completed: bool,
    #[serde(default)]
    pub shortcut_setup_completed: bool,
    #[serde(default)]
    pub shortcut_profile_path: String,
    #[serde(default)]
    pub shortcut_backup_path: String,
    #[serde(default)]
    pub general: GeneralConfig,
    #[serde(default)]
    pub ai_profiles: Vec<AiProfile>,
    #[serde(default)]
    pub ai_provider: String,
    #[serde(default)]
    pub ai_model: String,
    #[serde(default)]
    pub ai_base_url: String,
    #[serde(default)]
    pub ai_api_key: String,
    #[serde(default)]
    pub api_key: String,
}

#[derive(Debug, Clone, Serialize, Deserialize, Default)]
pub struct ProjectConfig {
    #[serde(default)]
    pub active_profile_id: String,
    #[serde(default)]
    pub ai_provider: String,
    #[serde(default)]
    pub ai_model: String,
    #[serde(default)]
    pub ai_base_url: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GeneralConfig {
    #[serde(default = "default_language")]
    pub language: String,
    #[serde(default = "default_confirm_before_execute")]
    pub confirm_before_execute: bool,
    #[serde(default = "default_history_size")]
    pub history_size: usize,
}

impl Default for GeneralConfig {
    fn default() -> Self {
        Self {
            language: default_language(),
            confirm_before_execute: default_confirm_before_execute(),
            history_size: default_history_size(),
        }
    }
}

#[derive(Debug, Clone, Serialize, Deserialize, PartialEq, Eq)]
pub struct AiProfile {
    pub id: String,
    pub name: String,
    pub provider: String,
    pub model: String,
    pub base_url: String,
    pub api_key: String,
}

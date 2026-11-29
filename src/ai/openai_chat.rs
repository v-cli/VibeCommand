use super::normalize_base_url;
use super::provider::AiProvider;
use crate::config::ResolvedAiSettings;
use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

pub struct OpenAiChatProvider {
    settings: ResolvedAiSettings,
    client: Client,
}

impl OpenAiChatProvider {
    pub fn new(settings: ResolvedAiSettings) -> Self {
        Self {
            settings,
            client: Client::new(),
        }
    }

    async fn call_api(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        let mut messages = Vec::new();
        messages.push(json!({"role": "system", "content": system_prompt}));
        messages.push(json!({"role": "user", "content": prompt}));

        let payload = json!({
            "model": self.settings.model,
            "messages": messages,
            "max_tokens": 1024,
        });

        let request = self
            .client
            .post(normalize_base_url(
                &self.settings.base_url,
                "/v1/chat/completions",
            ))
            .json(&payload)
            .header("Content-Type", "application/json");
        let request = if self.settings.api_key.trim().is_empty() {
            request
        } else {
            request.header("Authorization", format!("Bearer {}", self.settings.api_key))
        };

        let resp = request.send().await?.json::<serde_json::Value>().await?;

        if let Some(choices) = resp.get("choices").and_then(|v| v.as_array()) {
            if let Some(first) = choices.first() {
                if let Some(msg) = first.get("message") {
                    if let Some(content) = msg.get("content") {
                        if let Some(text) = content.as_str() {
                            return Ok(text.trim().to_string());
                        }
                        if let Some(items) = content.as_array() {
                            let merged = items
                                .iter()
                                .filter_map(|item| {
                                    item.get("text").and_then(|value| value.as_str())
                                })
                                .map(str::trim)
                                .filter(|value| !value.is_empty())
                                .collect::<Vec<_>>()
                                .join("\n");
                            if !merged.trim().is_empty() {
                                return Ok(merged);
                            }
                        }
                    }
                }
            }
        }

        if let Some(error) = resp.get("error") {
            anyhow::bail!("API Error: {}", error);
        }

        anyhow::bail!("Unexpected API response format: {}", resp)
    }
}

#[async_trait(?Send)]
impl AiProvider for OpenAiChatProvider {
    async fn complete(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        self.call_api(prompt, system_prompt).await
    }
}

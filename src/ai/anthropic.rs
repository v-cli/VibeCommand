use super::normalize_base_url;
use super::provider::AiProvider;
use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

use crate::config::ResolvedAiSettings;

pub struct AnthropicProvider {
    settings: ResolvedAiSettings,
    client: Client,
}

impl AnthropicProvider {
    pub fn new(settings: ResolvedAiSettings) -> Self {
        Self {
            settings,
            client: Client::new(),
        }
    }

    async fn call_api(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        let payload = json!({
            "model": self.settings.model,
            "max_tokens": 1024,
            "system": system_prompt,
            "messages": [
                {
                    "role": "user",
                    "content": prompt,
                }
            ],
        });

        let request = self
            .client
            .post(normalize_base_url(&self.settings.base_url, "/v1/messages"))
            .json(&payload)
            .header("Content-Type", "application/json")
            .header("anthropic-version", "2023-06-01");
        let request = if self.settings.api_key.trim().is_empty() {
            request
        } else {
            request.header("x-api-key", self.settings.api_key.as_str())
        };

        let response = request.send().await?.json::<serde_json::Value>().await?;
        if let Some(contents) = response.get("content").and_then(|value| value.as_array()) {
            let text = contents
                .iter()
                .filter_map(|item| item.get("text").and_then(|value| value.as_str()))
                .map(str::trim)
                .filter(|value| !value.is_empty())
                .collect::<Vec<_>>()
                .join("\n");
            if !text.trim().is_empty() {
                return Ok(text);
            }
        }
        if let Some(error) = response.get("error") {
            anyhow::bail!("API Error: {}", error);
        }
        anyhow::bail!("Unexpected API response format: {}", response)
    }
}

#[async_trait(?Send)]
impl AiProvider for AnthropicProvider {
    async fn complete(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        self.call_api(prompt, system_prompt).await
    }
}

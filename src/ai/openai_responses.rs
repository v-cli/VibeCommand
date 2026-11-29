use super::normalize_base_url;
use super::provider::AiProvider;
use crate::config::ResolvedAiSettings;
use anyhow::Result;
use async_trait::async_trait;
use reqwest::Client;
use serde_json::json;

pub struct OpenAiResponsesProvider {
    settings: ResolvedAiSettings,
    client: Client,
}

impl OpenAiResponsesProvider {
    pub fn new(settings: ResolvedAiSettings) -> Self {
        Self {
            settings,
            client: Client::new(),
        }
    }

    async fn call_api(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        let mut payload = json!({
            "model": self.settings.model,
            "input": prompt,
            "max_output_tokens": 1024,
        });

        payload["instructions"] = json!(system_prompt);

        let request = self
            .client
            .post(normalize_base_url(&self.settings.base_url, "/v1/responses"))
            .json(&payload)
            .header("Content-Type", "application/json");
        let request = if self.settings.api_key.trim().is_empty() {
            request
        } else {
            request.header("Authorization", format!("Bearer {}", self.settings.api_key))
        };

        let resp = request.send().await?.json::<serde_json::Value>().await?;

        if let Some(text) = resp.get("output_text").and_then(|v| v.as_str()) {
            if !text.trim().is_empty() {
                return Ok(text.trim().to_string());
            }
        }

        if let Some(outputs) = resp.get("output").and_then(|v| v.as_array()) {
            for item in outputs {
                if let Some(contents) = item.get("content").and_then(|v| v.as_array()) {
                    for content in contents {
                        if let Some(text) = content.get("text").and_then(|v| v.as_str()) {
                            if !text.trim().is_empty() {
                                return Ok(text.trim().to_string());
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
impl AiProvider for OpenAiResponsesProvider {
    async fn complete(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        self.call_api(prompt, system_prompt).await
    }
}

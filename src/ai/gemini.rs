use super::build_gemini_endpoint;
use super::provider::AiProvider;
use anyhow::Result;
use async_trait::async_trait;
use reqwest::{Client, Url};
use serde_json::json;

use crate::config::ResolvedAiSettings;

pub struct GeminiProvider {
    settings: ResolvedAiSettings,
    client: Client,
}

impl GeminiProvider {
    pub fn new(settings: ResolvedAiSettings) -> Self {
        Self {
            settings,
            client: Client::new(),
        }
    }

    async fn call_api_once(
        &self,
        endpoint: &str,
        payload: &serde_json::Value,
        use_query_key: bool,
    ) -> Result<serde_json::Value> {
        let api_key = self.settings.api_key.trim();
        let mut request = if use_query_key && !api_key.is_empty() {
            let mut url = Url::parse(endpoint)?;
            url.query_pairs_mut().append_pair("key", api_key);
            self.client.post(url)
        } else {
            self.client.post(endpoint)
        };

        request = request
            .json(payload)
            .header("Content-Type", "application/json");

        if !use_query_key && !api_key.is_empty() {
            request = request.header("x-goog-api-key", api_key);
        }

        let response = request.send().await?;
        let status = response.status();
        let body = response.text().await?;
        let parsed = serde_json::from_str::<serde_json::Value>(&body)
            .unwrap_or_else(|_| json!({ "raw": body }));

        if status.is_success() {
            return Ok(parsed);
        }

        anyhow::bail!("Gemini API Error (status {}): {}", status, parsed);
    }

    async fn call_api(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        let payload = json!({
            "contents": [
                {
                    "role": "user",
                    "parts": [{"text": prompt}],
                }
            ],
            "system_instruction": {
                "parts": [{"text": system_prompt}]
            },
            "generationConfig": {
                "maxOutputTokens": 1024,
            }
        });

        let endpoint = build_gemini_endpoint(&self.settings.base_url, &self.settings.model);
        let response = match self.call_api_once(&endpoint, &payload, false).await {
            Ok(response) => response,
            Err(error) => {
                let error_text = error.to_string().to_lowercase();
                let should_retry_with_query = !self.settings.api_key.trim().is_empty()
                    && (error_text.contains("status 400")
                        || error_text.contains("status 401")
                        || error_text.contains("status 403")
                        || error_text.contains("api key")
                        || error_text.contains("unauthorized")
                        || error_text.contains("forbidden"));
                if should_retry_with_query {
                    self.call_api_once(&endpoint, &payload, true).await?
                } else {
                    return Err(error);
                }
            }
        };

        if let Some(candidates) = response
            .get("candidates")
            .and_then(|value| value.as_array())
        {
            for candidate in candidates {
                if let Some(parts) = candidate
                    .get("content")
                    .and_then(|value| value.get("parts"))
                    .and_then(|value| value.as_array())
                {
                    let text = parts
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
            }
        }

        if let Some(error) = response.get("error") {
            anyhow::bail!("API Error: {}", error);
        }
        anyhow::bail!("Unexpected API response format: {}", response)
    }
}

#[async_trait(?Send)]
impl AiProvider for GeminiProvider {
    async fn complete(&self, prompt: &str, system_prompt: &str) -> Result<String> {
        self.call_api(prompt, system_prompt).await
    }
}

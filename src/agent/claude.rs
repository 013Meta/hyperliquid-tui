//! Claude Messages API client — simple non-streaming HTTP.

use anyhow::{Context, Result};
use reqwest::Client;

use super::types::{MessagesRequest, MessagesResponse};

const MESSAGES_URL: &str = "https://api.anthropic.com/v1/messages";
const API_VERSION: &str = "2023-06-01";

pub struct ClaudeClient {
    http: Client,
    api_key: String,
    pub model: String,
    pub max_tokens: u32,
}

impl ClaudeClient {
    pub fn new(api_key: String, model: String, max_tokens: u32) -> Self {
        let http = Client::builder()
            .timeout(std::time::Duration::from_secs(120))
            .build()
            .expect("failed to build HTTP client");

        Self {
            http,
            api_key,
            model,
            max_tokens,
        }
    }

    /// Send a messages request to Claude and get the response.
    pub async fn send(&self, request: &MessagesRequest) -> Result<MessagesResponse> {
        let resp = self
            .http
            .post(MESSAGES_URL)
            .header("x-api-key", &self.api_key)
            .header("anthropic-version", API_VERSION)
            .header("content-type", "application/json")
            .json(request)
            .send()
            .await
            .context("Claude API request failed")?;

        let status = resp.status();
        let text = resp.text().await?;

        if !status.is_success() {
            anyhow::bail!("Claude API returned {status}: {text}");
        }

        serde_json::from_str(&text).context("failed to parse Claude API response")
    }
}

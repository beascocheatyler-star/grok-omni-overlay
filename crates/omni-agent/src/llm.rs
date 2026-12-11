//! Minimal OpenAI-compatible chat-completions client for the xAI API.
//! Docs: https://docs.x.ai/docs/api-reference#chat-completions
//!       https://docs.x.ai/docs/guides/function-calling

use anyhow::{bail, Context, Result};
use serde_json::{json, Value};
use std::time::Duration;

pub struct Llm {
    http: reqwest::Client,
    base_url: String,
    key: String,
    pub model: String,
}

impl Llm {
    pub fn new(base_url: &str, key: String, model: String) -> Result<Self> {
        Ok(Self {
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(600))
                .user_agent(concat!("grok-omni-agent/", env!("CARGO_PKG_VERSION")))
                .build()?,
            base_url: base_url.trim_end_matches('/').to_string(),
            key,
            model,
        })
    }

    /// One chat-completions round. Returns the assistant message object.
    pub async fn chat(&self, messages: &[Value], tools: &Value) -> Result<Value> {
        let body = json!({
            "model": self.model,
            "messages": messages,
            "tools": tools,
            "tool_choice": "auto",
        });
        let mut attempt = 0;
        loop {
            attempt += 1;
            let resp = self
                .http
                .post(format!("{}/chat/completions", self.base_url))
                .bearer_auth(&self.key)
                .json(&body)
                .send()
                .await
                .context("calling xAI API")?;
            let status = resp.status();
            let text = resp.text().await.unwrap_or_default();
            if status.is_success() {
                let v: Value = serde_json::from_str(&text).context("xAI API returned non-JSON")?;
                let msg = v["choices"][0]["message"].clone();
                if msg.is_null() {
                    bail!("xAI API response had no message: {text}");
                }
                return Ok(msg);
            }
            if (status.as_u16() == 429 || status.is_server_error()) && attempt < 4 {
                tokio::time::sleep(Duration::from_secs(2u64.pow(attempt))).await;
                continue;
            }
            if status.as_u16() == 401 || status.as_u16() == 403 {
                bail!("xAI API {status}: check your key (omni-agent key set). Note: a SuperGrok subscription does NOT include API credits; API billing is separate at https://console.x.ai\n{text}");
            }
            bail!("xAI API {status}: {text}");
        }
    }

    pub async fn models(&self) -> Result<Vec<String>> {
        let v: Value = self
            .http
            .get(format!("{}/models", self.base_url))
            .bearer_auth(&self.key)
            .send()
            .await?
            .error_for_status()?
            .json()
            .await?;
        Ok(v["data"]
            .as_array()
            .map(|a| a.iter().filter_map(|m| m["id"].as_str().map(String::from)).collect())
            .unwrap_or_default())
    }
}

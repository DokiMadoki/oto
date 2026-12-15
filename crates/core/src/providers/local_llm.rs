use crate::error::CoreError;
use reqwest::Client;
use serde::{Deserialize, Serialize};

/// Validate a local or TLS-protected OpenAI-compatible base URL.
/// Allows `http://localhost`, `http://127.0.0.1`, `http://[::1]`, or any `https://` URL.
pub fn validate_local_llm_url(base_url: &str) -> Result<String, CoreError> {
    let trimmed = base_url.trim().trim_end_matches('/');
    if trimmed.is_empty() {
        return Err(CoreError::InvalidConfig(
            "Local LLM base URL cannot be empty".to_string(),
        ));
    }

    let parsed = reqwest::Url::parse(trimmed)
        .map_err(|e| CoreError::InvalidConfig(format!("Invalid Local LLM URL: {e}")))?;

    let scheme = parsed.scheme();
    let host = parsed.host_str().unwrap_or_default().to_ascii_lowercase();
    let is_loopback = matches!(host.as_str(), "localhost" | "127.0.0.1" | "::1" | "[::1]");

    if scheme == "https" || (scheme == "http" && is_loopback) {
        Ok(trimmed.to_string())
    } else {
        Err(CoreError::InvalidConfig(
            "Local LLM URL must use http://localhost (127.0.0.1 / [::1]) or https://".to_string(),
        ))
    }
}

#[derive(Serialize)]
struct LocalChatRequest<'a> {
    model: &'a str,
    temperature: f32,
    messages: Vec<LocalChatMessage<'a>>,
}

#[derive(Serialize)]
struct LocalChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct LocalChatResponse {
    choices: Option<Vec<LocalChatChoice>>,
}

#[derive(Deserialize)]
struct LocalChatChoice {
    message: Option<LocalReplyMessage>,
}

#[derive(Deserialize)]
struct LocalReplyMessage {
    content: Option<String>,
}

#[derive(Deserialize)]
struct OpenAiModelsResp {
    data: Option<Vec<OpenAiModelEntry>>,
}

#[derive(Deserialize)]
struct OpenAiModelEntry {
    id: String,
}

#[derive(Deserialize)]
struct OllamaTagsResp {
    models: Option<Vec<OllamaTagEntry>>,
}

#[derive(Deserialize)]
struct OllamaTagEntry {
    name: String,
}

/// Complete a prompt using a local OpenAI-compatible chat endpoint (Ollama / LM Studio / llama.cpp).
pub async fn chat_local_llm(
    client: &Client,
    base_url: &str,
    model: &str,
    prompt: &str,
) -> Result<String, CoreError> {
    let base = validate_local_llm_url(base_url)?;
    let chosen_model = if model.trim().is_empty() {
        "llama3.2:3b"
    } else {
        model.trim()
    };

    let url = format!("{base}/chat/completions");
    let req = LocalChatRequest {
        model: chosen_model,
        temperature: 0.2,
        messages: vec![LocalChatMessage {
            role: "user",
            content: prompt,
        }],
    };

    let resp = client.post(&url).json(&req).send().await?;
    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "Local LLM",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    let parsed: LocalChatResponse =
        serde_json::from_str(&body).map_err(|e| CoreError::Parse(e.to_string()))?;

    parsed
        .choices
        .and_then(|mut c| c.pop())
        .and_then(|c| c.message)
        .and_then(|m| m.content)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::Parse("Empty Local LLM completion response".to_string()))
}

/// Probe a local OpenAI-compatible server and return available model IDs.
pub async fn list_local_llm_models(
    client: &Client,
    base_url: &str,
) -> Result<Vec<String>, CoreError> {
    let base = validate_local_llm_url(base_url)?;
    let models_url = format!("{base}/models");

    if let Ok(resp) = client.get(&models_url).send().await {
        if resp.status().is_success() {
            if let Ok(parsed) = resp.json::<OpenAiModelsResp>().await {
                let ids: Vec<String> = parsed
                    .data
                    .unwrap_or_default()
                    .into_iter()
                    .map(|m| m.id)
                    .filter(|s| !s.trim().is_empty())
                    .collect();
                if !ids.is_empty() {
                    return Ok(ids);
                }
            }
        }
    }

    if let Some(root) = base.strip_suffix("/v1") {
        let tags_url = format!("{root}/api/tags");
        let resp = client.get(&tags_url).send().await?;
        let status = resp.status();
        if !status.is_success() {
            let body = resp.text().await.unwrap_or_default();
            return Err(CoreError::Provider {
                provider: "Local LLM",
                status: status.as_u16(),
                message: body.chars().take(200).collect(),
            });
        }
        let parsed: OllamaTagsResp = resp
            .json()
            .await
            .map_err(|e| CoreError::Parse(e.to_string()))?;
        let names: Vec<String> = parsed
            .models
            .unwrap_or_default()
            .into_iter()
            .map(|m| m.name)
            .filter(|s| !s.trim().is_empty())
            .collect();
        return Ok(names);
    }

    Err(CoreError::Provider {
        provider: "Local LLM",
        status: 404,
        message: "Could not list models from /models".to_string(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn validates_local_llm_urls_strictly() {
        assert_eq!(
            validate_local_llm_url("http://localhost:11434/v1/").unwrap(),
            "http://localhost:11434/v1"
        );
        assert_eq!(
            validate_local_llm_url("http://127.0.0.1:1234/v1").unwrap(),
            "http://127.0.0.1:1234/v1"
        );
        assert_eq!(
            validate_local_llm_url("http://[::1]:8080/v1").unwrap(),
            "http://[::1]:8080/v1"
        );
        assert!(validate_local_llm_url("https://llm.example.com/v1").is_ok());
        assert!(validate_local_llm_url("http://example.com/v1").is_err());
        assert!(validate_local_llm_url("ftp://localhost/v1").is_err());
        assert!(validate_local_llm_url("").is_err());
    }
}

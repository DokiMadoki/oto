use crate::error::CoreError;
use reqwest::{multipart, Client};
use serde::{Deserialize, Serialize};

const OPENAI_TRANSCRIBE_URL: &str = "https://api.openai.com/v1/audio/transcriptions";
const OPENAI_TRANSLATE_URL: &str = "https://api.openai.com/v1/audio/translations";
const OPENAI_CHAT_URL: &str = "https://api.openai.com/v1/chat/completions";

pub async fn transcribe_openai(
    client: &Client,
    api_key: &str,
    model: &str,
    wav_bytes: &[u8],
    language: Option<&str>,
    prompt_hint: &str,
) -> Result<String, CoreError> {
    let file_part = multipart::Part::bytes(wav_bytes.to_vec())
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| CoreError::Parse(e.to_string()))?;

    let chosen_model = if model.trim().is_empty() {
        "gpt-4o-mini-transcribe"
    } else {
        model.trim()
    };

    let mut form = multipart::Form::new()
        .text("model", chosen_model.to_string())
        .text("response_format", "text")
        .part("file", file_part);

    if let Some(lang) = language {
        if !lang.is_empty() {
            form = form.text("language", lang.to_string());
        }
    }
    if !prompt_hint.trim().is_empty() {
        form = form.text("prompt", prompt_hint.trim().to_string());
    }

    let resp = client
        .post(OPENAI_TRANSCRIBE_URL)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "OpenAI",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    Ok(body.trim().to_string())
}

/// Translate spoken audio directly into English via OpenAI Whisper `/audio/translations`.
pub async fn translate_openai(
    client: &Client,
    api_key: &str,
    wav_bytes: &[u8],
    prompt_hint: &str,
) -> Result<String, CoreError> {
    let file_part = multipart::Part::bytes(wav_bytes.to_vec())
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| CoreError::Parse(e.to_string()))?;

    let mut form = multipart::Form::new()
        .text("model", "whisper-1")
        .text("response_format", "text")
        .part("file", file_part);

    if !prompt_hint.trim().is_empty() {
        form = form.text("prompt", prompt_hint.trim().to_string());
    }

    let resp = client
        .post(OPENAI_TRANSLATE_URL)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "OpenAI",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    Ok(body.trim().to_string())
}

#[derive(Serialize)]
struct OpenAiChatRequest<'a> {
    model: &'a str,
    temperature: f32,
    messages: Vec<OpenAiMessage<'a>>,
}

#[derive(Serialize)]
struct OpenAiMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct OpenAiChatResponse {
    choices: Option<Vec<OpenAiChoice>>,
}

#[derive(Deserialize)]
struct OpenAiChoice {
    message: Option<OpenAiReplyMessage>,
}

#[derive(Deserialize)]
struct OpenAiReplyMessage {
    content: Option<String>,
}

pub async fn chat_openai(
    client: &Client,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, CoreError> {
    let req = OpenAiChatRequest {
        model: if model.trim().is_empty() {
            "gpt-4o-mini"
        } else {
            model.trim()
        },
        temperature: 0.2,
        messages: vec![OpenAiMessage {
            role: "user",
            content: prompt,
        }],
    };

    let resp = client
        .post(OPENAI_CHAT_URL)
        .bearer_auth(api_key)
        .json(&req)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "OpenAI",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    let parsed: OpenAiChatResponse =
        serde_json::from_str(&body).map_err(|e| CoreError::Parse(e.to_string()))?;

    parsed
        .choices
        .and_then(|mut c| c.pop())
        .and_then(|c| c.message)
        .and_then(|m| m.content)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::Parse("Empty OpenAI completion response".to_string()))
}

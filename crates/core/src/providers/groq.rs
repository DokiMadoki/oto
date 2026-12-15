use crate::error::CoreError;
use reqwest::{multipart, Client};
use serde::{Deserialize, Serialize};

const GROQ_TRANSCRIBE_URL: &str = "https://api.groq.com/openai/v1/audio/transcriptions";
const GROQ_TRANSLATE_URL: &str = "https://api.groq.com/openai/v1/audio/translations";
const GROQ_CHAT_URL: &str = "https://api.groq.com/openai/v1/chat/completions";

pub async fn transcribe_groq(
    client: &Client,
    api_key: &str,
    wav_bytes: &[u8],
    language: Option<&str>,
    prompt_hint: &str,
) -> Result<String, CoreError> {
    let file_part = multipart::Part::bytes(wav_bytes.to_vec())
        .file_name("audio.wav")
        .mime_str("audio/wav")
        .map_err(|e| CoreError::Parse(e.to_string()))?;

    let mut form = multipart::Form::new()
        .text("model", "whisper-large-v3-turbo")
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
        .post(GROQ_TRANSCRIBE_URL)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "Groq",
            status: status.as_u16(),
            message: truncate_msg(&body),
        });
    }

    Ok(body.trim().to_string())
}

/// Translate spoken audio directly into English via Groq Whisper `/audio/translations`.
pub async fn translate_groq(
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
        .text("model", "whisper-large-v3")
        .text("response_format", "text")
        .part("file", file_part);

    if !prompt_hint.trim().is_empty() {
        form = form.text("prompt", prompt_hint.trim().to_string());
    }

    let resp = client
        .post(GROQ_TRANSLATE_URL)
        .bearer_auth(api_key)
        .multipart(form)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "Groq",
            status: status.as_u16(),
            message: truncate_msg(&body),
        });
    }

    Ok(body.trim().to_string())
}

#[derive(Serialize)]
struct ChatRequest<'a> {
    model: &'a str,
    temperature: f32,
    max_completion_tokens: u32,
    messages: Vec<ChatMessage<'a>>,
}

#[derive(Serialize)]
struct ChatMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct ChatResponse {
    choices: Option<Vec<ChatChoice>>,
    error: Option<ApiErrorObj>,
}

#[derive(Deserialize)]
struct ChatChoice {
    message: Option<ChatReplyMessage>,
}

#[derive(Deserialize)]
struct ChatReplyMessage {
    content: Option<String>,
}

#[derive(Deserialize)]
struct ApiErrorObj {
    message: Option<String>,
}

pub async fn chat_groq(
    client: &Client,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, CoreError> {
    let req = ChatRequest {
        model: if model.trim().is_empty() {
            "llama-3.1-8b-instant"
        } else {
            model.trim()
        },
        temperature: 0.2,
        max_completion_tokens: 2048,
        messages: vec![ChatMessage {
            role: "user",
            content: prompt,
        }],
    };

    let resp = client
        .post(GROQ_CHAT_URL)
        .bearer_auth(api_key)
        .json(&req)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "Groq",
            status: status.as_u16(),
            message: truncate_msg(&body),
        });
    }

    let parsed: ChatResponse =
        serde_json::from_str(&body).map_err(|e| CoreError::Parse(e.to_string()))?;
    if let Some(err) = parsed.error {
        return Err(CoreError::Provider {
            provider: "Groq",
            status: status.as_u16(),
            message: err.message.unwrap_or_else(|| "Unknown error".to_string()),
        });
    }

    parsed
        .choices
        .and_then(|mut c| c.pop())
        .and_then(|c| c.message)
        .and_then(|m| m.content)
        .map(|s| s.trim().to_string())
        .filter(|s| !s.is_empty())
        .ok_or_else(|| CoreError::Parse("Empty Groq completion response".to_string()))
}

fn truncate_msg(s: &str) -> String {
    s.chars().take(240).collect()
}

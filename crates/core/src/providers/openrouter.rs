use crate::error::CoreError;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::Client;
use serde::{Deserialize, Serialize};

const OPENROUTER_CHAT_URL: &str = "https://openrouter.ai/api/v1/chat/completions";
const DEFAULT_STT_MODEL: &str = "google/gemini-2.5-flash";
const DEFAULT_LLM_MODEL: &str = "google/gemini-2.5-flash-lite";

#[derive(Serialize)]
struct OpenRouterAudioReq<'a> {
    model: &'a str,
    temperature: f32,
    messages: Vec<AudioMessage<'a>>,
}

#[derive(Serialize)]
struct AudioMessage<'a> {
    role: &'a str,
    content: Vec<AudioContentPart<'a>>,
}

#[derive(Serialize)]
#[serde(tag = "type", rename_all = "snake_case")]
enum AudioContentPart<'a> {
    Text { text: &'a str },
    InputAudio { input_audio: InputAudioPayload<'a> },
}

#[derive(Serialize)]
struct InputAudioPayload<'a> {
    data: &'a str,
    format: &'a str,
}

#[derive(Serialize)]
struct OpenRouterChatReq<'a> {
    model: &'a str,
    temperature: f32,
    max_tokens: u32,
    messages: Vec<TextMessage<'a>>,
}

#[derive(Serialize)]
struct TextMessage<'a> {
    role: &'a str,
    content: &'a str,
}

#[derive(Deserialize)]
struct OpenRouterResponse {
    choices: Option<Vec<OpenRouterChoice>>,
    error: Option<OpenRouterErrorObj>,
}

#[derive(Deserialize)]
struct OpenRouterChoice {
    message: Option<OpenRouterReplyMessage>,
}

#[derive(Deserialize)]
struct OpenRouterReplyMessage {
    content: Option<serde_json::Value>,
}

#[derive(Deserialize)]
struct OpenRouterErrorObj {
    message: Option<String>,
}

fn resolve_model<'a>(model: &'a str, fallback: &'a str) -> &'a str {
    let trimmed = model.trim();
    if trimmed.is_empty() {
        fallback
    } else {
        trimmed
    }
}

fn build_audio_request<'a>(
    model: &'a str,
    instruction: &'a str,
    encoded_audio: &'a str,
) -> OpenRouterAudioReq<'a> {
    OpenRouterAudioReq {
        model: resolve_model(model, DEFAULT_STT_MODEL),
        temperature: 0.0,
        messages: vec![AudioMessage {
            role: "user",
            content: vec![
                AudioContentPart::Text { text: instruction },
                AudioContentPart::InputAudio {
                    input_audio: InputAudioPayload {
                        data: encoded_audio,
                        format: "wav",
                    },
                },
            ],
        }],
    }
}

pub async fn transcribe_openrouter(
    client: &Client,
    api_key: &str,
    model: &str,
    wav_bytes: &[u8],
    language: Option<&str>,
    prompt_hint: &str,
) -> Result<String, CoreError> {
    let encoded_audio = B64.encode(wav_bytes);
    let lang_note = match language {
        Some(l) if !l.is_empty() => format!("The spoken language is '{l}'. "),
        _ => String::new(),
    };
    let hint_note = if prompt_hint.trim().is_empty() {
        String::new()
    } else {
        format!("Context/vocabulary hints: {}. ", prompt_hint.trim())
    };
    let instruction = format!(
        "Transcribe this audio recording verbatim. {lang_note}{hint_note}Return ONLY the exact spoken words with no commentary, timestamps, or speaker labels. If there is no speech, return an empty string."
    );

    let req = build_audio_request(model, &instruction, &encoded_audio);
    send_openrouter(client, api_key, &req).await
}

pub async fn chat_openrouter(
    client: &Client,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, CoreError> {
    let req = OpenRouterChatReq {
        model: resolve_model(model, DEFAULT_LLM_MODEL),
        temperature: 0.2,
        max_tokens: 2048,
        messages: vec![TextMessage {
            role: "user",
            content: prompt,
        }],
    };
    send_openrouter(client, api_key, &req).await
}

async fn send_openrouter<T: Serialize>(
    client: &Client,
    api_key: &str,
    payload: &T,
) -> Result<String, CoreError> {
    let resp = client
        .post(OPENROUTER_CHAT_URL)
        .bearer_auth(api_key)
        .header("HTTP-Referer", "https://oto.local")
        .header("X-Title", "Oto")
        .json(payload)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "OpenRouter",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    let parsed: OpenRouterResponse =
        serde_json::from_str(&body).map_err(|e| CoreError::Parse(e.to_string()))?;
    if let Some(err) = parsed.error {
        return Err(CoreError::Provider {
            provider: "OpenRouter",
            status: status.as_u16(),
            message: err.message.unwrap_or_else(|| "Unknown error".to_string()),
        });
    }

    let content = parsed
        .choices
        .and_then(|mut c| c.pop())
        .and_then(|c| c.message)
        .and_then(|m| m.content);

    let text = match content {
        Some(serde_json::Value::String(s)) => s,
        Some(serde_json::Value::Array(parts)) => parts
            .into_iter()
            .filter_map(|p| p.get("text").and_then(|v| v.as_str()).map(str::to_string))
            .collect::<Vec<_>>()
            .join(""),
        _ => String::new(),
    };

    Ok(text.trim().to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn builds_valid_input_audio_payload_and_model_fallback() {
        let req = build_audio_request("", "Transcribe audio", "UklGRg==");
        let json = serde_json::to_value(&req).expect("serialize OpenRouter audio req");
        assert_eq!(json["model"], DEFAULT_STT_MODEL);
        assert_eq!(json["messages"][0]["content"][1]["type"], "input_audio");
        assert_eq!(
            json["messages"][0]["content"][1]["input_audio"]["format"],
            "wav"
        );
        assert_eq!(
            json["messages"][0]["content"][1]["input_audio"]["data"],
            "UklGRg=="
        );
        assert_eq!(resolve_model("  ", DEFAULT_LLM_MODEL), DEFAULT_LLM_MODEL);
        assert_eq!(
            resolve_model("anthropic/claude-sonnet-4", DEFAULT_LLM_MODEL),
            "anthropic/claude-sonnet-4"
        );
    }
}

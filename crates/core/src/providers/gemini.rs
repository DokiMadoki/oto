use crate::error::CoreError;
use base64::{engine::general_purpose::STANDARD as B64, Engine};
use reqwest::Client;
use serde::{Deserialize, Serialize};

#[derive(Serialize)]
struct GeminiRequest<'a> {
    contents: Vec<GeminiContent<'a>>,
    #[serde(rename = "generationConfig")]
    generation_config: GeminiGenConfig,
}

#[derive(Serialize)]
struct GeminiContent<'a> {
    parts: Vec<GeminiPart<'a>>,
}

#[derive(Serialize)]
#[serde(untagged)]
enum GeminiPart<'a> {
    Text {
        text: &'a str,
    },
    InlineAudio {
        #[serde(rename = "inline_data")]
        inline_data: GeminiInlineData<'a>,
    },
}

#[derive(Serialize)]
struct GeminiInlineData<'a> {
    mime_type: &'a str,
    data: &'a str,
}

#[derive(Serialize)]
struct GeminiGenConfig {
    temperature: f32,
}

#[derive(Deserialize)]
struct GeminiResponse {
    candidates: Option<Vec<GeminiCandidate>>,
}

#[derive(Deserialize)]
struct GeminiCandidate {
    content: Option<GeminiReplyContent>,
}

#[derive(Deserialize)]
struct GeminiReplyContent {
    parts: Option<Vec<GeminiReplyPart>>,
}

#[derive(Deserialize)]
struct GeminiReplyPart {
    text: Option<String>,
}

pub async fn transcribe_gemini(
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

    let chosen_model = if model.trim().is_empty() {
        "gemini-2.5-flash"
    } else {
        model.trim()
    };

    let req = GeminiRequest {
        contents: vec![GeminiContent {
            parts: vec![
                GeminiPart::Text { text: &instruction },
                GeminiPart::InlineAudio {
                    inline_data: GeminiInlineData {
                        mime_type: "audio/wav",
                        data: &encoded_audio,
                    },
                },
            ],
        }],
        generation_config: GeminiGenConfig { temperature: 0.0 },
    };

    call_gemini(client, api_key, chosen_model, &req).await
}

pub async fn chat_gemini(
    client: &Client,
    api_key: &str,
    model: &str,
    prompt: &str,
) -> Result<String, CoreError> {
    let chosen_model = if model.trim().is_empty() {
        "gemini-2.5-flash-lite"
    } else {
        model.trim()
    };

    let req = GeminiRequest {
        contents: vec![GeminiContent {
            parts: vec![GeminiPart::Text { text: prompt }],
        }],
        generation_config: GeminiGenConfig { temperature: 0.2 },
    };

    call_gemini(client, api_key, chosen_model, &req).await
}

async fn call_gemini(
    client: &Client,
    api_key: &str,
    model: &str,
    req: &GeminiRequest<'_>,
) -> Result<String, CoreError> {
    // Pass API key strictly via header (`x-goog-api-key`), never in URL query parameters.
    let url = format!(
        "https://generativelanguage.googleapis.com/v1beta/models/{}:generateContent",
        model.trim()
    );
    let resp = client
        .post(url)
        .header("x-goog-api-key", api_key)
        .json(req)
        .send()
        .await?;

    let status = resp.status();
    let body = resp.text().await?;
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "Gemini",
            status: status.as_u16(),
            message: body.chars().take(240).collect(),
        });
    }

    let parsed: GeminiResponse =
        serde_json::from_str(&body).map_err(|e| CoreError::Parse(e.to_string()))?;

    let text = parsed
        .candidates
        .and_then(|mut c| c.pop())
        .and_then(|c| c.content)
        .and_then(|c| c.parts)
        .map(|parts| {
            parts
                .into_iter()
                .filter_map(|p| p.text)
                .collect::<Vec<_>>()
                .join("")
        })
        .unwrap_or_default();

    Ok(text.trim().to_string())
}

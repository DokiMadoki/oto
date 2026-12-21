pub mod gemini;
pub mod groq;
pub mod local;
pub mod local_llm;
pub mod offline;
pub mod openai;
pub mod openrouter;

use crate::config::{AppConfig, LlmProviderKind, SttProviderKind};
use crate::error::CoreError;
use crate::models;
use crate::secrets::{SecretKey, SecretStore};
use reqwest::Client;
use std::path::Path;
use std::time::Duration;

/// Unified HTTP + embedded + local-binary client for STT transcription and LLM cleanup.
#[derive(Clone)]
pub struct AiClient {
    http: Client,
}

impl Default for AiClient {
    fn default() -> Self {
        Self::new()
    }
}

impl AiClient {
    pub fn new() -> Self {
        let http = Client::builder()
            .timeout(Duration::from_secs(180))
            .build()
            .unwrap_or_else(|_| Client::new());
        Self { http }
    }

    pub fn http(&self) -> &Client {
        &self.http
    }

    /// Verify that a stored API key authenticates cleanly with its provider.
    pub async fn test_api_key(
        &self,
        key: SecretKey,
        secrets: &dyn SecretStore,
    ) -> Result<String, CoreError> {
        let api_key = require_key(secrets, key)?;
        let resp = match key {
            SecretKey::GroqApiKey => {
                self.http
                    .get("https://api.groq.com/openai/v1/models")
                    .bearer_auth(&api_key)
                    .send()
                    .await?
            }
            SecretKey::OpenAiApiKey => {
                self.http
                    .get("https://api.openai.com/v1/models")
                    .bearer_auth(&api_key)
                    .send()
                    .await?
            }
            SecretKey::GeminiApiKey => {
                self.http
                    .get("https://generativelanguage.googleapis.com/v1beta/models")
                    .header("x-goog-api-key", &api_key)
                    .send()
                    .await?
            }
            SecretKey::OpenRouterApiKey => {
                self.http
                    .get("https://openrouter.ai/api/v1/auth/key")
                    .bearer_auth(&api_key)
                    .send()
                    .await?
            }
        };

        let status = resp.status();
        let body = resp.text().await.unwrap_or_default();
        if status.is_success() {
            Ok(format!("{} key verified successfully.", key.display_name()))
        } else {
            Err(CoreError::Provider {
                provider: key.display_name(),
                status: status.as_u16(),
                message: body.chars().take(200).collect(),
            })
        }
    }

    /// Transcribe 16 kHz mono WAV audio using the configured STT provider.
    pub async fn transcribe(
        &self,
        config: &AppConfig,
        secrets: &dyn SecretStore,
        wav_bytes: &[u8],
        prompt_hint: &str,
        models_dir: Option<&Path>,
    ) -> Result<String, CoreError> {
        let language = if config.language.trim().eq_ignore_ascii_case("auto") {
            None
        } else {
            Some(config.language.trim())
        };

        let direct_english_translation = config.llm_provider == LlmProviderKind::None
            && config.translate_to.trim().eq_ignore_ascii_case("en");

        match config.stt_provider {
            SttProviderKind::Groq => {
                let key = require_key(secrets, SecretKey::GroqApiKey)?;
                if direct_english_translation {
                    groq::translate_groq(&self.http, &key, wav_bytes, prompt_hint).await
                } else {
                    groq::transcribe_groq(&self.http, &key, wav_bytes, language, prompt_hint).await
                }
            }
            SttProviderKind::OpenAi => {
                let key = require_key(secrets, SecretKey::OpenAiApiKey)?;
                if direct_english_translation {
                    openai::translate_openai(&self.http, &key, wav_bytes, prompt_hint).await
                } else {
                    openai::transcribe_openai(
                        &self.http,
                        &key,
                        &config.openai_stt_model,
                        wav_bytes,
                        language,
                        prompt_hint,
                    )
                    .await
                }
            }
            SttProviderKind::Gemini => {
                let key = require_key(secrets, SecretKey::GeminiApiKey)?;
                gemini::transcribe_gemini(
                    &self.http,
                    &key,
                    &config.gemini_stt_model,
                    wav_bytes,
                    language,
                    prompt_hint,
                )
                .await
            }
            SttProviderKind::OpenRouter => {
                let key = require_key(secrets, SecretKey::OpenRouterApiKey)?;
                openrouter::transcribe_openrouter(
                    &self.http,
                    &key,
                    &config.openrouter_stt_model,
                    wav_bytes,
                    language,
                    prompt_hint,
                )
                .await
            }
            SttProviderKind::Offline => {
                let dir = models_dir.ok_or_else(|| {
                    CoreError::InvalidConfig("Offline models directory not configured".to_string())
                })?;
                let path = models::model_path(dir, &config.offline_model_id).ok_or_else(|| {
                    CoreError::InvalidConfig(format!(
                        "Unknown offline model '{}'",
                        config.offline_model_id
                    ))
                })?;
                offline::transcribe_offline(
                    path,
                    wav_bytes.to_vec(),
                    language.map(str::to_string),
                    prompt_hint.to_string(),
                )
                .await
            }
            SttProviderKind::Local => {
                local::transcribe_local(
                    &config.local_whisper_exe,
                    &config.local_whisper_args,
                    wav_bytes,
                )
                .await
            }
        }
    }

    /// Run an LLM prompt for style cleanup or Command Mode.
    pub async fn complete(
        &self,
        config: &AppConfig,
        secrets: &dyn SecretStore,
        prompt: &str,
        prefer_smart_model: bool,
    ) -> Result<String, CoreError> {
        match config.llm_provider {
            LlmProviderKind::None => Err(CoreError::InvalidConfig(
                "AI cleanup provider is disabled".to_string(),
            )),
            LlmProviderKind::Groq => {
                let key = require_key(secrets, SecretKey::GroqApiKey)?;
                let model = if prefer_smart_model {
                    &config.groq_command_model
                } else {
                    &config.groq_llm_model
                };
                groq::chat_groq(&self.http, &key, model, prompt).await
            }
            LlmProviderKind::OpenAi => {
                let key = require_key(secrets, SecretKey::OpenAiApiKey)?;
                openai::chat_openai(&self.http, &key, &config.openai_llm_model, prompt).await
            }
            LlmProviderKind::Gemini => {
                let key = require_key(secrets, SecretKey::GeminiApiKey)?;
                gemini::chat_gemini(&self.http, &key, &config.gemini_llm_model, prompt).await
            }
            LlmProviderKind::OpenRouter => {
                let key = require_key(secrets, SecretKey::OpenRouterApiKey)?;
                let model = if prefer_smart_model {
                    &config.openrouter_command_model
                } else {
                    &config.openrouter_llm_model
                };
                openrouter::chat_openrouter(&self.http, &key, model, prompt).await
            }
            LlmProviderKind::LocalLlm => {
                local_llm::chat_local_llm(
                    &self.http,
                    &config.local_llm_base_url,
                    &config.local_llm_model,
                    prompt,
                )
                .await
            }
        }
    }

    /// List models available from a local OpenAI-compatible LLM server.
    pub async fn list_local_llm_models(&self, base_url: &str) -> Result<Vec<String>, CoreError> {
        local_llm::list_local_llm_models(&self.http, base_url).await
    }
}

fn require_key(secrets: &dyn SecretStore, key: SecretKey) -> Result<String, CoreError> {
    match secrets.get(key)? {
        Some(v) if !v.trim().is_empty() => Ok(v.trim().to_string()),
        _ => Err(CoreError::MissingApiKey(key.display_name())),
    }
}

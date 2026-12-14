use crate::error::CoreError;
use serde::{Deserialize, Serialize};

/// Supported API secret identifiers stored in the OS credential vault.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SecretKey {
    GroqApiKey,
    OpenAiApiKey,
    GeminiApiKey,
    #[serde(rename = "openrouter_api_key")]
    OpenRouterApiKey,
}

impl SecretKey {
    pub fn storage_name(self) -> &'static str {
        match self {
            Self::GroqApiKey => "groq_api_key",
            Self::OpenAiApiKey => "openai_api_key",
            Self::GeminiApiKey => "gemini_api_key",
            Self::OpenRouterApiKey => "openrouter_api_key",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::GroqApiKey => "Groq",
            Self::OpenAiApiKey => "OpenAI",
            Self::GeminiApiKey => "Gemini",
            Self::OpenRouterApiKey => "OpenRouter",
        }
    }
}

/// Masked status hints exposed to the UI without leaking raw keys.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct SecretStatus {
    pub groq: Option<String>,
    pub openai: Option<String>,
    pub gemini: Option<String>,
    pub openrouter: Option<String>,
}

/// Sanitize an API key pasted by the user (trims quotes, whitespace, and accidental `Bearer `).
pub fn sanitize_api_key(raw: &str) -> String {
    let trimmed = raw.trim().trim_matches('"').trim_matches('\'').trim();
    let lower = trimmed.to_ascii_lowercase();
    if lower.starts_with("bearer ") {
        trimmed[7..].trim().to_string()
    } else {
        trimmed.to_string()
    }
}

/// Non-blocking prefix sanity check so obvious provider mismatches get surfaced early.
pub fn check_key_prefix_warning(key: SecretKey, sanitized: &str) -> Option<String> {
    if sanitized.is_empty() {
        return None;
    }
    match key {
        SecretKey::GroqApiKey if !sanitized.starts_with("gsk_") => Some(
            "Groq keys usually start with 'gsk_'. Double-check you pasted into the right provider."
                .to_string(),
        ),
        SecretKey::OpenRouterApiKey if !sanitized.starts_with("sk-or-") => Some(
            "OpenRouter keys usually start with 'sk-or-'. Double-check you pasted into the right provider."
                .to_string(),
        ),
        SecretKey::OpenAiApiKey
            if sanitized.starts_with("sk-or-") || !sanitized.starts_with("sk-") =>
        {
            Some(
                "OpenAI keys usually start with 'sk-' (not 'sk-or-'). Double-check the provider row."
                    .to_string(),
            )
        }
        SecretKey::GeminiApiKey if !sanitized.starts_with("AIza") => Some(
            "Google Gemini API keys usually start with 'AIza'. Double-check your key."
                .to_string(),
        ),
        _ => None,
    }
}

/// Mask a secret to show only its last 4 characters, e.g. `••••1234`.
pub fn mask_secret(secret: &str) -> String {
    let trimmed = secret.trim();
    let count = trimmed.chars().count();
    if count <= 4 {
        return "••••".to_string();
    }
    let tail: String = trimmed
        .chars()
        .rev()
        .take(4)
        .collect::<Vec<_>>()
        .into_iter()
        .rev()
        .collect();
    format!("••••{tail}")
}

/// Abstract OS-backed secret storage (Windows Credential Manager, macOS Keychain, etc.).
pub trait SecretStore: Send + Sync {
    fn get(&self, key: SecretKey) -> Result<Option<String>, CoreError>;
    fn set(&self, key: SecretKey, value: &str) -> Result<(), CoreError>;
    fn delete(&self, key: SecretKey) -> Result<(), CoreError>;

    fn status(&self) -> SecretStatus {
        let hint = |key: SecretKey| -> Option<String> {
            self.get(key)
                .ok()
                .flatten()
                .map(|s| mask_secret(&s))
        };
        SecretStatus {
            groq: hint(SecretKey::GroqApiKey),
            openai: hint(SecretKey::OpenAiApiKey),
            gemini: hint(SecretKey::GeminiApiKey),
            openrouter: hint(SecretKey::OpenRouterApiKey),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mask_secret_hides_prefix() {
        assert_eq!(mask_secret("gsk_1234567890abcdef"), "••••cdef");
        assert_eq!(mask_secret("abc"), "••••");
    }

    #[test]
    fn sanitizes_bearer_and_warns_on_mismatch() {
        assert_eq!(sanitize_api_key("  Bearer gsk_abc123  "), "gsk_abc123");
        assert_eq!(sanitize_api_key("\"sk-or-v1-xyz\""), "sk-or-v1-xyz");
        assert!(check_key_prefix_warning(SecretKey::GroqApiKey, "sk-or-v1-abc").is_some());
        assert!(check_key_prefix_warning(SecretKey::GroqApiKey, "gsk_abc123").is_none());
        assert!(check_key_prefix_warning(SecretKey::OpenAiApiKey, "sk-or-v1-abc").is_some());
    }
}

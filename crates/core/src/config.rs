use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// Speech-to-text backend provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum SttProviderKind {
    Groq,
    OpenAi,
    Gemini,
    #[serde(rename = "openrouter")]
    OpenRouter,
    Offline,
    Local,
}

impl Default for SttProviderKind {
    fn default() -> Self {
        Self::Groq
    }
}

/// LLM cleanup & Command Mode backend provider.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum LlmProviderKind {
    Groq,
    OpenAi,
    Gemini,
    #[serde(rename = "openrouter")]
    OpenRouter,
    #[serde(rename = "local_llm")]
    LocalLlm,
    None,
}

impl Default for LlmProviderKind {
    fn default() -> Self {
        Self::Groq
    }
}

/// Writing style applied during dictation cleanup.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum StyleMode {
    Clean,
    Email,
    Chat,
    Prompt,
    Notes,
    Custom,
    Raw,
}

impl Default for StyleMode {
    fn default() -> Self {
        Self::Clean
    }
}

impl StyleMode {
    pub fn id(self) -> &'static str {
        match self {
            Self::Clean => "clean",
            Self::Email => "email",
            Self::Chat => "chat",
            Self::Prompt => "prompt",
            Self::Notes => "notes",
            Self::Custom => "custom",
            Self::Raw => "raw",
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::Clean => "Clean",
            Self::Email => "Email",
            Self::Chat => "Chat",
            Self::Prompt => "AI Prompt",
            Self::Notes => "Notes",
            Self::Custom => "Custom",
            Self::Raw => "Raw",
        }
    }

    pub fn description(self) -> &'static str {
        match self {
            Self::Clean => "Removes filler words and repeats, fixes punctuation. Keeps your voice.",
            Self::Email => "Polished, friendly, and professional paragraphs ready to send.",
            Self::Chat => "Short and casual for Slack, Discord, Teams, or texts.",
            Self::Prompt => "Structured, exact instructions for AI coding tools and chat assistants.",
            Self::Notes => "Concise bullet-point notes you can scan later.",
            Self::Custom => "Uses your custom instructions below.",
            Self::Raw => "Exact transcription output with no AI rewriting.",
        }
    }

    pub fn system_prompt(self) -> &'static str {
        match self {
            Self::Clean => "Clean up this dictated text: remove filler words (um, uh, like, you know), false starts and repetitions, fix punctuation, capitalization and obvious mis-hearings. Keep the speaker's wording, tone and meaning. If the speaker corrects themselves (\"no wait, I mean...\"), keep only the correction.",
            Self::Email => "Turn this dictated text into a polished, friendly, professional email body. Use short paragraphs. Keep every fact and request. Do not invent a subject, names, or a signature that were not said.",
            Self::Chat => "Turn this dictated text into a short, casual chat message for Slack or a text. Lowercase is fine, no greeting or sign-off, keep it brief and natural.",
            Self::Prompt => "Turn this dictated text into a clear, well-structured prompt for an AI coding assistant. Keep every requirement, file name, and technical term exactly. Use short paragraphs or a numbered list of steps where it helps. Do not add requirements that were not said.",
            Self::Notes => "Turn this dictated text into concise bullet-point notes using \"- \" bullets. Keep every fact, number, name, and action item.",
            Self::Custom | Self::Raw => "",
        }
    }

    pub fn all() -> [StyleMode; 7] {
        [
            Self::Clean,
            Self::Email,
            Self::Chat,
            Self::Prompt,
            Self::Notes,
            Self::Custom,
            Self::Raw,
        ]
    }
}

/// Custom spelling replacement entry.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DictEntry {
    pub from: String,
    pub to: String,
}

/// Voice-triggered text expansion snippet.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Snippet {
    pub trigger: String,
    pub text: String,
}

fn default_true() -> bool {
    true
}

/// User-defined named custom writing style preset.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CustomStylePreset {
    pub id: String,
    pub name: String,
    pub instructions: String,
    #[serde(default = "default_true")]
    pub in_cycle: bool,
}

/// Per-application automatic style rule matched against process name or window title.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AppStyleRule {
    pub id: String,
    pub name: String,
    pub match_pattern: String,
    pub mode: StyleMode,
    #[serde(default)]
    pub custom_style_id: Option<String>,
    pub enabled: bool,
}

/// Application configuration. Intentionally contains NO API key or secret fields.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct AppConfig {
    pub stt_provider: SttProviderKind,
    pub llm_provider: LlmProviderKind,
    pub groq_llm_model: String,
    pub groq_command_model: String,
    pub openai_stt_model: String,
    pub openai_llm_model: String,
    pub gemini_stt_model: String,
    pub gemini_llm_model: String,
    pub openrouter_stt_model: String,
    pub openrouter_llm_model: String,
    pub openrouter_command_model: String,
    pub local_llm_base_url: String,
    pub local_llm_model: String,
    pub local_whisper_exe: String,
    pub local_whisper_args: Vec<String>,
    pub language: String,
    pub translate_to: String,
    pub hold_keys: Vec<String>,
    pub undo_paste_keys: Vec<String>,
    pub mic_name: Option<String>,
    pub mode: StyleMode,
    pub active_custom_style_id: Option<String>,
    pub excluded_cycle_styles: Vec<String>,
    pub custom_instructions: String,
    pub wake_name: String,
    pub hands_free: bool,
    pub auto_paste: bool,
    pub restore_clipboard: bool,
    pub trim_silence: bool,
    pub vad_threshold: f32,
    pub noise_gate: bool,
    pub auto_gain: bool,
    pub auto_pause_media: bool,
    pub context_aware_cleanup: bool,
    pub include_clipboard_context: bool,
    pub sound_cues: bool,
    pub auto_app_styles: bool,
    pub launch_at_startup: bool,
    pub offline_model_id: String,
    pub theme: String,
    pub style_cycle_keys: Vec<String>,
    pub pill_position: Option<(i32, i32)>,
    pub update_repo: String,
}

impl Default for AppConfig {
    fn default() -> Self {
        Self {
            stt_provider: SttProviderKind::Groq,
            llm_provider: LlmProviderKind::Groq,
            groq_llm_model: "llama-3.1-8b-instant".to_string(),
            groq_command_model: "llama-3.3-70b-versatile".to_string(),
            openai_stt_model: "gpt-4o-mini-transcribe".to_string(),
            openai_llm_model: "gpt-4o-mini".to_string(),
            gemini_stt_model: "gemini-2.5-flash".to_string(),
            gemini_llm_model: "gemini-2.5-flash-lite".to_string(),
            openrouter_stt_model: "google/gemini-2.5-flash".to_string(),
            openrouter_llm_model: "google/gemini-2.5-flash-lite".to_string(),
            openrouter_command_model: "google/gemini-2.5-flash".to_string(),
            local_llm_base_url: "http://localhost:11434/v1".to_string(),
            local_llm_model: "llama3.2:3b".to_string(),
            local_whisper_exe: "whisper-cli".to_string(),
            local_whisper_args: vec![
                "-m".to_string(),
                "path/to/ggml-base.en.bin".to_string(),
                "-f".to_string(),
                "{file}".to_string(),
                "-nt".to_string(),
                "-np".to_string(),
            ],
            language: "en".to_string(),
            translate_to: String::new(),
            hold_keys: vec!["ControlLeft".to_string(), "AltLeft".to_string()],
            undo_paste_keys: vec![
                "AltLeft".to_string(),
                "ShiftLeft".to_string(),
                "KeyZ".to_string(),
            ],
            mic_name: None,
            mode: StyleMode::Clean,
            active_custom_style_id: None,
            excluded_cycle_styles: Vec::new(),
            custom_instructions: "Write concisely with clear sentences and no filler.".to_string(),
            wake_name: "Oto".to_string(),
            hands_free: true,
            auto_paste: true,
            restore_clipboard: true,
            trim_silence: true,
            vad_threshold: 0.012,
            noise_gate: false,
            auto_gain: false,
            auto_pause_media: false,
            context_aware_cleanup: false,
            include_clipboard_context: false,
            sound_cues: true,
            auto_app_styles: true,
            launch_at_startup: false,
            offline_model_id: "base.en".to_string(),
            theme: "moonlit-engawa".to_string(),
            style_cycle_keys: vec![
                "AltLeft".to_string(),
                "ShiftLeft".to_string(),
                "KeyO".to_string(),
            ],
            pill_position: None,
            update_repo: "DokiMadoki/oto".to_string(),
        }
    }
}

/// Default retention period for unarchived saved meeting audio files.
pub const AUDIO_RETENTION_DAYS: i64 = 15;
pub const AUDIO_RETENTION_MS: i64 = AUDIO_RETENTION_DAYS * 86_400_000;

/// Completed dictation entry stored in local history.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct HistoryEntry {
    pub id: String,
    pub timestamp_ms: i64,
    pub raw: String,
    pub output: String,
    pub words: usize,
    pub raw_words: usize,
    pub duration_secs: f64,
    pub mode: StyleMode,
    #[serde(default)]
    pub custom_style_name: Option<String>,
    pub app_name: Option<String>,
    pub stt_provider: SttProviderKind,
    #[serde(default)]
    pub pinned: bool,
    /// Safe relative filename inside the local recordings folder (never a full path).
    #[serde(default)]
    pub audio_file: Option<String>,
    /// When true, the saved audio file is exempted from 15-day auto-deletion.
    #[serde(default)]
    pub archived: bool,
}

/// Returns true when an entry's saved audio file is past the retention window and not archived.
pub fn is_audio_expired(entry: &HistoryEntry, now_ms: i64) -> bool {
    !entry.archived
        && entry.audio_file.is_some()
        && now_ms.saturating_sub(entry.timestamp_ms) >= AUDIO_RETENTION_MS
}

/// Audio usage entry for tracking provider quotas.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct UsageRecord {
    pub timestamp_ms: i64,
    pub duration_secs: f64,
    pub provider: SttProviderKind,
}

/// Full non-secret application state persisted on disk.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct PersistedState {
    pub config: AppConfig,
    pub dictionary: Vec<DictEntry>,
    pub snippets: Vec<Snippet>,
    pub app_rules: Vec<AppStyleRule>,
    #[serde(default)]
    pub custom_styles: Vec<CustomStylePreset>,
    pub history: Vec<HistoryEntry>,
    pub usage: Vec<UsageRecord>,
}

impl Default for PersistedState {
    fn default() -> Self {
        Self {
            config: AppConfig::default(),
            dictionary: vec![
                DictEntry {
                    from: "claude code".to_string(),
                    to: "Claude Code".to_string(),
                },
                DictEntry {
                    from: "n eight n".to_string(),
                    to: "n8n".to_string(),
                },
                DictEntry {
                    from: "tauri".to_string(),
                    to: "Tauri".to_string(),
                },
            ],
            snippets: vec![Snippet {
                trigger: "my booking link".to_string(),
                text: "You can grab a time that works for you here: https://cal.com/your-link"
                    .to_string(),
            }],
            app_rules: default_app_rules(),
            custom_styles: Vec::new(),
            history: Vec::new(),
            usage: Vec::new(),
        }
    }
}

pub fn default_app_rules() -> Vec<AppStyleRule> {
    vec![
        AppStyleRule {
            id: Uuid::new_v4().to_string(),
            name: "Messaging Apps".to_string(),
            match_pattern: "slack|discord|whatsapp|telegram|teams".to_string(),
            mode: StyleMode::Chat,
            custom_style_id: None,
            enabled: true,
        },
        AppStyleRule {
            id: Uuid::new_v4().to_string(),
            name: "Email Clients".to_string(),
            match_pattern: "outlook|thunderbird|gmail|mail".to_string(),
            mode: StyleMode::Email,
            custom_style_id: None,
            enabled: true,
        },
        AppStyleRule {
            id: Uuid::new_v4().to_string(),
            name: "Code & AI Tools".to_string(),
            match_pattern: "code.exe|cursor|windsurf|windowsterminal|wezterm|chatgpt|claude"
                .to_string(),
            mode: StyleMode::Prompt,
            custom_style_id: None,
            enabled: true,
        },
        AppStyleRule {
            id: Uuid::new_v4().to_string(),
            name: "Notes & Docs".to_string(),
            match_pattern: "obsidian|notion|onenote|logseq".to_string(),
            mode: StyleMode::Notes,
            custom_style_id: None,
            enabled: true,
        },
    ]
}

/// Versioned export/import bundle excluding all secrets.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct BackupBundle {
    pub schema_version: u32,
    pub exported_at: i64,
    pub config: AppConfig,
    pub dictionary: Vec<DictEntry>,
    pub snippets: Vec<Snippet>,
    pub app_rules: Vec<AppStyleRule>,
    #[serde(default)]
    pub custom_styles: Vec<CustomStylePreset>,
    pub history: Vec<HistoryEntry>,
}

impl BackupBundle {
    pub const CURRENT_SCHEMA_VERSION: u32 = 1;

    pub fn from_state(state: &PersistedState, exported_at: i64) -> Self {
        Self {
            schema_version: Self::CURRENT_SCHEMA_VERSION,
            exported_at,
            config: state.config.clone(),
            dictionary: state.dictionary.clone(),
            snippets: state.snippets.clone(),
            app_rules: state.app_rules.clone(),
            custom_styles: state.custom_styles.clone(),
            history: state.history.clone(),
        }
    }

    pub fn apply_to_state(self, state: &mut PersistedState) {
        state.config = self.config;
        state.dictionary = self.dictionary;
        state.snippets = self.snippets;
        state.app_rules = self.app_rules;
        state.custom_styles = self.custom_styles;
        state.history = self.history;
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn persisted_state_and_backup_never_contain_secret_fields() {
        let state = PersistedState::default();
        let state_json = serde_json::to_string(&state).expect("serialize state");
        let lower_state = state_json.to_lowercase();
        assert!(!lower_state.contains("api_key"));
        assert!(!lower_state.contains("groq_key"));
        assert!(!lower_state.contains("openai_key"));
        assert!(!lower_state.contains("gemini_key"));
        assert!(!lower_state.contains("openrouter_key"));

        let bundle = BackupBundle::from_state(&state, 1_700_000_000_000);
        let bundle_json = serde_json::to_string(&bundle).expect("serialize bundle");
        let lower_bundle = bundle_json.to_lowercase();
        assert!(!lower_bundle.contains("api_key"));
        assert!(!lower_bundle.contains("groq_key"));
        assert!(!lower_bundle.contains("openai_key"));
        assert!(!lower_bundle.contains("gemini_key"));
        assert!(!lower_bundle.contains("openrouter_key"));
        assert_eq!(bundle.schema_version, BackupBundle::CURRENT_SCHEMA_VERSION);
    }

    #[test]
    fn audio_retention_expires_unarchived_only_after_15_days() {
        let now_ms = 2_000_000_000_000i64;
        let base = HistoryEntry {
            id: "mtg-1".to_string(),
            timestamp_ms: now_ms - AUDIO_RETENTION_MS + 1_000,
            raw: "hello".to_string(),
            output: "Hello.".to_string(),
            words: 1,
            raw_words: 1,
            duration_secs: 2.0,
            mode: StyleMode::Notes,
            custom_style_name: Some("Meeting Notes".to_string()),
            app_name: Some("Meeting Recording".to_string()),
            stt_provider: SttProviderKind::Groq,
            pinned: false,
            audio_file: Some("mtg-1.wav".to_string()),
            archived: false,
        };
        assert!(!is_audio_expired(&base, now_ms));

        let mut old = base.clone();
        old.timestamp_ms = now_ms - AUDIO_RETENTION_MS;
        assert!(is_audio_expired(&old, now_ms));

        let mut archived_old = old.clone();
        archived_old.archived = true;
        assert!(!is_audio_expired(&archived_old, now_ms));

        let mut no_audio = old;
        no_audio.audio_file = None;
        assert!(!is_audio_expired(&no_audio, now_ms));
    }
}

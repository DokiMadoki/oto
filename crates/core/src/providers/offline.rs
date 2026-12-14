use crate::error::CoreError;
use std::path::PathBuf;

#[cfg(feature = "embedded-whisper")]
mod inner {
    use super::*;
    use crate::audio::decode_wav_16k_f32;
    use std::sync::{Mutex, OnceLock};
    use whisper_rs::{FullParams, SamplingStrategy, WhisperContext, WhisperContextParameters};

    static CACHED_CTX: OnceLock<Mutex<Option<(PathBuf, WhisperContext)>>> = OnceLock::new();

    fn cache_slot() -> &'static Mutex<Option<(PathBuf, WhisperContext)>> {
        CACHED_CTX.get_or_init(|| Mutex::new(None))
    }

    pub fn clear_cached_model() {
        if let Ok(mut guard) = cache_slot().lock() {
            *guard = None;
        }
    }

    pub async fn transcribe_offline(
        model_path: PathBuf,
        wav_bytes: Vec<u8>,
        language: Option<String>,
        prompt_hint: String,
    ) -> Result<String, CoreError> {
        if !model_path.exists() {
            return Err(CoreError::InvalidConfig(format!(
                "Offline Whisper model not found at {}. Download a model in Settings first.",
                model_path.display()
            )));
        }
        let samples = decode_wav_16k_f32(&wav_bytes)?;
        if samples.is_empty() {
            return Ok(String::new());
        }

        tokio::task::spawn_blocking(move || {
            let mut guard = cache_slot()
                .lock()
                .map_err(|_| CoreError::LocalCommand("whisper context lock poisoned".to_string()))?;

            let needs_load = match guard.as_ref() {
                Some((cached_path, _)) => cached_path != &model_path,
                None => true,
            };

            if needs_load {
                let path_str = model_path.to_str().ok_or_else(|| {
                    CoreError::InvalidConfig("Model path contains invalid UTF-8".to_string())
                })?;
                let mut ctx_params = WhisperContextParameters::default();
                ctx_params.use_gpu(cfg!(feature = "whisper-vulkan"));
                let ctx = WhisperContext::new_with_params(path_str, ctx_params)
                    .map_err(|e| CoreError::LocalCommand(format!("Failed to load model: {e}")))?;
                *guard = Some((model_path, ctx));
            }

            let (_, ctx) = guard.as_ref().expect("context populated");
            let mut state = ctx
                .create_state()
                .map_err(|e| CoreError::LocalCommand(format!("Failed to create whisper state: {e}")))?;

            let mut params = FullParams::new(SamplingStrategy::Greedy { best_of: 1 });
            params.set_print_special(false);
            params.set_print_progress(false);
            params.set_print_realtime(false);
            params.set_print_timestamps(false);
            params.set_language(language.as_deref());
            if !prompt_hint.trim().is_empty() {
                params.set_initial_prompt(prompt_hint.trim());
            }

            state
                .full(params, &samples)
                .map_err(|e| CoreError::LocalCommand(format!("Whisper inference failed: {e}")))?;

            let mut out = String::new();
            for segment in state.as_iter() {
                if let Ok(text) = segment.to_str_lossy() {
                    out.push_str(&text);
                }
            }
            Ok(out.trim().to_string())
        })
        .await
        .map_err(|e| CoreError::LocalCommand(format!("Offline whisper task panicked: {e}")))?
    }
}

#[cfg(not(feature = "embedded-whisper"))]
mod inner {
    use super::*;

    pub fn clear_cached_model() {}

    pub async fn transcribe_offline(
        _model_path: PathBuf,
        _wav_bytes: Vec<u8>,
        _language: Option<String>,
        _prompt_hint: String,
    ) -> Result<String, CoreError> {
        Err(CoreError::InvalidConfig(
            "Embedded offline Whisper was not compiled into this build".to_string(),
        ))
    }
}

pub fn offline_gpu_enabled() -> bool {
    cfg!(feature = "whisper-vulkan")
}

pub use inner::{clear_cached_model, transcribe_offline};

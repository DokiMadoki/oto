use crate::error::CoreError;
use regex::Regex;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;
use std::time::Duration;
use tokio::process::Command;
use uuid::Uuid;

struct TempFileGuard(PathBuf);

impl Drop for TempFileGuard {
    fn drop(&mut self) {
        let _ = std::fs::remove_file(&self.0);
    }
}

/// Resolve `{file}` placeholders in the local whisper argument array without touching a shell.
pub fn resolve_local_args(args_template: &[String], wav_path: &Path) -> Vec<String> {
    let path_str = wav_path.to_string_lossy();
    let mut out: Vec<String> = args_template
        .iter()
        .map(|a| a.replace("{file}", &path_str))
        .collect();
    if !args_template.iter().any(|a| a.contains("{file}")) {
        out.push(path_str.into_owned());
    }
    out
}

/// Strip Whisper CLI timestamp brackets `[00:00.000 --> 00:02.000]` and collapse whitespace.
pub fn clean_whisper_stdout(raw: &str) -> String {
    static TS_RE: OnceLock<Regex> = OnceLock::new();
    static WS_RE: OnceLock<Regex> = OnceLock::new();
    let ts_re = TS_RE.get_or_init(|| Regex::new(r"\[[\d:.\s\->]+\]").unwrap());
    let ws_re = WS_RE.get_or_init(|| Regex::new(r"\s+").unwrap());

    let no_ts = ts_re.replace_all(raw, " ");
    ws_re.replace_all(&no_ts, " ").trim().to_string()
}

/// Run local Whisper executable directly (never via a system shell).
pub async fn transcribe_local(
    exe: &str,
    args_template: &[String],
    wav_bytes: &[u8],
) -> Result<String, CoreError> {
    let exe_trimmed = exe.trim();
    if exe_trimmed.is_empty() {
        return Err(CoreError::InvalidConfig(
            "Local Whisper executable path is empty".to_string(),
        ));
    }

    let tmp_path = std::env::temp_dir().join(format!("voiceflow-{}.wav", Uuid::new_v4()));
    tokio::fs::write(&tmp_path, wav_bytes).await?;
    let _guard = TempFileGuard(tmp_path.clone());

    let resolved_args = resolve_local_args(args_template, &tmp_path);

    let mut cmd = Command::new(exe_trimmed);
    cmd.args(&resolved_args);
    #[cfg(windows)]
    {
        const CREATE_NO_WINDOW: u32 = 0x0800_0000;
        cmd.creation_flags(CREATE_NO_WINDOW);
    }

    let output = tokio::time::timeout(Duration::from_secs(180), cmd.output())
        .await
        .map_err(|_| CoreError::LocalCommand("Local Whisper timed out after 180s".to_string()))??;

    let stdout = String::from_utf8_lossy(&output.stdout);
    let stderr = String::from_utf8_lossy(&output.stderr);
    let cleaned = clean_whisper_stdout(&stdout);

    if !output.status.success() && cleaned.is_empty() {
        let msg = if stderr.trim().is_empty() {
            format!("Exited with status {}", output.status)
        } else {
            stderr.trim().chars().take(240).collect()
        };
        return Err(CoreError::LocalCommand(msg));
    }

    Ok(cleaned)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn resolves_args_array_safely_without_shell() {
        let template = vec![
            "-m".to_string(),
            "C:\\models\\ggml base.bin".to_string(),
            "-f".to_string(),
            "{file}".to_string(),
            "-nt".to_string(),
        ];
        let p = Path::new("C:\\Temp\\test audio.wav");
        let resolved = resolve_local_args(&template, p);
        assert_eq!(resolved[1], "C:\\models\\ggml base.bin");
        assert_eq!(resolved[3], "C:\\Temp\\test audio.wav");
        assert_eq!(resolved.len(), 5);
    }

    #[test]
    fn cleans_whisper_timestamps() {
        let raw = "[00:00.000 --> 00:02.100]  Hello   world.\n[00:02.100 --> 00:04.000]  Testing.";
        assert_eq!(clean_whisper_stdout(raw), "Hello world. Testing.");
    }
}

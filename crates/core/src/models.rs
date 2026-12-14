use crate::error::CoreError;
use futures_util::StreamExt;
use reqwest::Client;
use serde::{Deserialize, Serialize};
use std::path::{Path, PathBuf};
use tokio::io::AsyncWriteExt;

/// Metadata for a curated GGML Whisper model downloadable inside Oto.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineModelSpec {
    pub id: String,
    pub name: String,
    pub filename: String,
    pub size_mb: u32,
    pub description: String,
    pub url: String,
    pub multilingual: bool,
}

/// On-disk installation state of a curated model.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct OfflineModelStatus {
    pub spec: OfflineModelSpec,
    pub installed: bool,
    pub path: Option<String>,
    pub bytes_on_disk: u64,
}

pub fn catalog() -> Vec<OfflineModelSpec> {
    vec![
        OfflineModelSpec {
            id: "tiny.en".to_string(),
            name: "Tiny English (Q5)".to_string(),
            filename: "ggml-tiny.en-q5_1.bin".to_string(),
            size_mb: 32,
            description: "Ultra-fast lightweight English dictation (~32 MB).".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-tiny.en-q5_1.bin"
                .to_string(),
            multilingual: false,
        },
        OfflineModelSpec {
            id: "base.en".to_string(),
            name: "Base English".to_string(),
            filename: "ggml-base.en.bin".to_string(),
            size_mb: 148,
            description: "Recommended balance of speed and English accuracy (~148 MB).".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-base.en.bin"
                .to_string(),
            multilingual: false,
        },
        OfflineModelSpec {
            id: "small.en".to_string(),
            name: "Small English (Q5)".to_string(),
            filename: "ggml-small.en-q5_1.bin".to_string(),
            size_mb: 190,
            description: "Higher accuracy English model, great on modern CPUs (~190 MB)."
                .to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-small.en-q5_1.bin"
                .to_string(),
            multilingual: false,
        },
        OfflineModelSpec {
            id: "large-v3-turbo".to_string(),
            name: "Large v3 Turbo (Q5)".to_string(),
            filename: "ggml-large-v3-turbo-q5_0.bin".to_string(),
            size_mb: 574,
            description: "Top-tier multilingual accuracy & accents (~574 MB).".to_string(),
            url: "https://huggingface.co/ggerganov/whisper.cpp/resolve/main/ggml-large-v3-turbo-q5_0.bin"
                .to_string(),
            multilingual: true,
        },
    ]
}

pub fn find_spec(model_id: &str) -> Option<OfflineModelSpec> {
    catalog().into_iter().find(|m| m.id == model_id)
}

/// Resolve the local file path for a curated model ID without allowing path traversal.
pub fn model_path(models_dir: &Path, model_id: &str) -> Option<PathBuf> {
    let spec = find_spec(model_id)?;
    if spec.filename.contains("..") || spec.filename.contains('/') || spec.filename.contains('\\') {
        return None;
    }
    Some(models_dir.join(spec.filename))
}

pub fn list_model_statuses(models_dir: &Path) -> Vec<OfflineModelStatus> {
    catalog()
        .into_iter()
        .map(|spec| {
            let candidate = models_dir.join(&spec.filename);
            let meta = std::fs::metadata(&candidate).ok();
            let installed = meta.as_ref().map(|m| m.is_file() && m.len() > 1_000_000).unwrap_or(false);
            let bytes_on_disk = if installed {
                meta.map(|m| m.len()).unwrap_or(0)
            } else {
                0
            };
            OfflineModelStatus {
                spec,
                installed,
                path: if installed {
                    Some(candidate.to_string_lossy().into_owned())
                } else {
                    None
                },
                bytes_on_disk,
            }
        })
        .collect()
}

pub async fn download_model<F>(
    client: &Client,
    models_dir: &Path,
    model_id: &str,
    mut on_progress: F,
) -> Result<PathBuf, CoreError>
where
    F: FnMut(u64, u64),
{
    let spec = find_spec(model_id)
        .ok_or_else(|| CoreError::InvalidConfig(format!("Unknown offline model: {model_id}")))?;
    tokio::fs::create_dir_all(models_dir).await?;

    let final_path = models_dir.join(&spec.filename);
    let part_path = models_dir.join(format!("{}.part", spec.filename));

    let resp = client.get(&spec.url).send().await?;
    let status = resp.status();
    if !status.is_success() {
        return Err(CoreError::Provider {
            provider: "HuggingFace",
            status: status.as_u16(),
            message: format!("Failed to download {}", spec.filename),
        });
    }

    let total = resp
        .content_length()
        .unwrap_or((spec.size_mb as u64) * 1024 * 1024);

    let mut file = tokio::fs::File::create(&part_path).await?;
    let mut stream = resp.bytes_stream();
    let mut downloaded: u64 = 0;
    let mut last_reported: u64 = 0;

    while let Some(chunk_res) = stream.next().await {
        let chunk = match chunk_res {
            Ok(c) => c,
            Err(e) => {
                drop(file);
                let _ = tokio::fs::remove_file(&part_path).await;
                return Err(CoreError::Network(e));
            }
        };
        if let Err(e) = file.write_all(&chunk).await {
            drop(file);
            let _ = tokio::fs::remove_file(&part_path).await;
            return Err(CoreError::Io(e));
        }
        downloaded += chunk.len() as u64;
        if downloaded - last_reported >= 262_144 || downloaded >= total {
            last_reported = downloaded;
            on_progress(downloaded, total);
        }
    }

    file.flush().await?;
    drop(file);

    if final_path.exists() {
        let _ = tokio::fs::remove_file(&final_path).await;
    }
    tokio::fs::rename(&part_path, &final_path).await?;
    on_progress(downloaded, total.max(downloaded));
    Ok(final_path)
}

pub fn delete_model(models_dir: &Path, model_id: &str) -> Result<(), CoreError> {
    let Some(path) = model_path(models_dir, model_id) else {
        return Err(CoreError::InvalidConfig(format!(
            "Unknown offline model: {model_id}"
        )));
    };
    if path.exists() {
        std::fs::remove_file(&path)?;
    }
    let part = PathBuf::from(format!("{}.part", path.to_string_lossy()));
    if part.exists() {
        let _ = std::fs::remove_file(part);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn catalog_paths_are_safe_and_complete() {
        let models = catalog();
        assert_eq!(models.len(), 4);
        let base = Path::new("C:\\models");
        for spec in &models {
            let resolved = model_path(base, &spec.id).expect("valid model path");
            assert_eq!(resolved.parent(), Some(base));
            assert!(spec.url.starts_with("https://huggingface.co/"));
        }
        assert!(model_path(base, "../evil").is_none());
    }
}

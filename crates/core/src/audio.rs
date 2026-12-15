use crate::error::CoreError;
use std::fs::File;
use std::path::Path;
use symphonia::core::audio::SampleBuffer;
use symphonia::core::codecs::{DecoderOptions, CODEC_TYPE_NULL};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::FormatOptions;
use symphonia::core::io::MediaSourceStream;
use symphonia::core::meta::MetadataOptions;
use symphonia::core::probe::Hint;

/// Target sample rate for Whisper and speech APIs.
pub const TARGET_SAMPLE_RATE: u32 = 16_000;

/// Options controlling VAD silence trimming, noise gating, and automatic gain normalization.
#[derive(Debug, Clone, Copy)]
pub struct AudioProcessingOptions {
    pub trim_silence: bool,
    pub vad_threshold: f32,
    pub noise_gate: bool,
    pub auto_gain: bool,
}

impl Default for AudioProcessingOptions {
    fn default() -> Self {
        Self {
            trim_silence: true,
            vad_threshold: 0.012,
            noise_gate: false,
            auto_gain: false,
        }
    }
}

/// Trim leading and trailing silence from a mono PCM float slice using 20ms RMS frames.
/// Returns `&[]` if no frame exceeds `threshold_rms`.
pub fn trim_silence_mono(
    mono: &[f32],
    sample_rate: u32,
    threshold_rms: f32,
    pad_ms: u32,
) -> &[f32] {
    if mono.is_empty() || sample_rate == 0 {
        return &[];
    }
    let frame_len = ((sample_rate as usize) / 50).max(1); // 20 ms
    let mut first_active: Option<usize> = None;
    let mut last_active: usize = 0;

    for (idx, chunk) in mono.chunks(frame_len).enumerate() {
        let sum_sq: f32 = chunk
            .iter()
            .map(|&s| {
                let v = if s.is_finite() { s } else { 0.0 };
                v * v
            })
            .sum();
        let rms = (sum_sq / chunk.len() as f32).sqrt();
        if rms >= threshold_rms {
            if first_active.is_none() {
                first_active = Some(idx);
            }
            last_active = idx;
        }
    }

    let Some(first_idx) = first_active else {
        return &[];
    };

    let pad_samples = ((sample_rate as u64 * pad_ms as u64) / 1000) as usize;
    let start_sample = (first_idx * frame_len).saturating_sub(pad_samples);
    let end_sample = (((last_active + 1) * frame_len) + pad_samples).min(mono.len());

    if start_sample >= end_sample {
        &[]
    } else {
        &mono[start_sample..end_sample]
    }
}

/// Attenuate 20 ms frames below `threshold_rms * 0.75` toward 0.08 gain to reduce background hum.
pub fn apply_soft_noise_gate(mono: &mut [f32], sample_rate: u32, threshold_rms: f32) {
    if mono.is_empty() || sample_rate == 0 || threshold_rms <= 0.0 {
        return;
    }
    let gate_thresh = threshold_rms * 0.75;
    let frame_len = ((sample_rate as usize) / 50).max(1);
    let mut gain = 1.0f32;
    for chunk in mono.chunks_mut(frame_len) {
        let sum_sq: f32 = chunk
            .iter()
            .map(|&s| {
                let v = if s.is_finite() { s } else { 0.0 };
                v * v
            })
            .sum();
        let rms = (sum_sq / chunk.len() as f32).sqrt();
        let target = if rms < gate_thresh { 0.08 } else { 1.0 };
        gain += (target - gain) * 0.35;
        for s in chunk.iter_mut() {
            if s.is_finite() {
                *s *= gain;
            } else {
                *s = 0.0;
            }
        }
    }
}

/// Normalize speech RMS toward ~0.14 with a soft peak limiter to avoid harsh clipping.
pub fn apply_auto_gain(mono: &mut [f32]) {
    if mono.is_empty() {
        return;
    }
    let mut sum_sq = 0.0f64;
    let mut active_count = 0usize;
    for &s in mono.iter() {
        if s.is_finite() && s.abs() > 0.004 {
            let v = s as f64;
            sum_sq += v * v;
            active_count += 1;
        }
    }
    if active_count == 0 {
        return;
    }
    let rms = (sum_sq / active_count as f64).sqrt() as f32;
    if rms <= 0.002 {
        return;
    }
    let gain = (0.14 / rms).clamp(0.5, 6.0);
    for s in mono.iter_mut() {
        if !s.is_finite() {
            *s = 0.0;
            continue;
        }
        let boosted = *s * gain;
        let abs = boosted.abs();
        *s = if abs > 0.88 {
            boosted.signum() * (0.88 + (abs - 0.88) / (1.0 + (abs - 0.88) * 4.0))
                .min(0.99)
        } else {
            boosted
        };
    }
}

fn downmix_to_mono(samples: &[f32], channels: u16) -> Vec<f32> {
    let ch = channels.max(1) as usize;
    let mono_len = samples.len() / ch;
    let mut mono = Vec::with_capacity(mono_len);
    if ch == 1 {
        mono.extend_from_slice(samples);
    } else {
        for frame in samples.chunks_exact(ch) {
            let sum: f32 = frame.iter().copied().sum();
            mono.push(sum / ch as f32);
        }
    }
    mono
}

/// Resample interleaved PCM float samples to 16 kHz mono f32.
pub fn resample_to_16k_mono(samples: &[f32], source_rate: u32, channels: u16) -> Vec<f32> {
    if samples.is_empty() {
        return Vec::new();
    }
    let src_rate = source_rate.max(1);
    let mono = downmix_to_mono(samples, channels);
    if mono.is_empty() || src_rate == TARGET_SAMPLE_RATE {
        return mono;
    }

    let ratio = src_rate as f64 / TARGET_SAMPLE_RATE as f64;
    let out_len = ((mono.len() as f64) / ratio).floor() as usize;
    let mut out = Vec::with_capacity(out_len);
    for i in 0..out_len {
        let start_f = i as f64 * ratio;
        let end_f = (i + 1) as f64 * ratio;
        let start = (start_f.floor() as usize).min(mono.len() - 1);
        let end = (end_f.floor() as usize).clamp(start + 1, mono.len());
        if ratio >= 1.0 {
            let mut acc = 0.0f32;
            for &s in &mono[start..end] {
                acc += s;
            }
            out.push(acc / (end - start) as f32);
        } else {
            let idx0 = start;
            let idx1 = (idx0 + 1).min(mono.len() - 1);
            let frac = (start_f - idx0 as f64) as f32;
            out.push(mono[idx0] * (1.0 - frac) + mono[idx1] * frac);
        }
    }
    out
}

fn encode_mono_16k_wav(mono_16k: &[f32], opts: AudioProcessingOptions) -> Vec<u8> {
    let mut buf = mono_16k.to_vec();
    let threshold = opts.vad_threshold.clamp(0.002, 0.08);
    if opts.noise_gate {
        apply_soft_noise_gate(&mut buf, TARGET_SAMPLE_RATE, threshold);
    }
    if opts.auto_gain {
        apply_auto_gain(&mut buf);
    }

    let active_mono: &[f32] = if opts.trim_silence {
        trim_silence_mono(&buf, TARGET_SAMPLE_RATE, threshold, 220)
    } else {
        &buf
    };

    let pcm: Vec<i16> = active_mono.iter().map(|&s| float_to_i16(s)).collect();
    let data_bytes = (pcm.len() * 2) as u32;
    let mut wav = Vec::with_capacity(44 + data_bytes as usize);

    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes()); // PCM fmt chunk size
    wav.extend_from_slice(&1u16.to_le_bytes()); // PCM format
    wav.extend_from_slice(&1u16.to_le_bytes()); // Mono
    wav.extend_from_slice(&TARGET_SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(TARGET_SAMPLE_RATE * 2).to_le_bytes()); // Byte rate
    wav.extend_from_slice(&2u16.to_le_bytes()); // Block align
    wav.extend_from_slice(&16u16.to_le_bytes()); // Bits per sample
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());

    for sample in pcm {
        wav.extend_from_slice(&sample.to_le_bytes());
    }

    wav
}

/// Encode interleaved float PCM samples into a 16 kHz mono 16-bit PCM WAV buffer.
pub fn encode_wav_16k_mono(samples: &[f32], source_rate: u32, channels: u16) -> Vec<u8> {
    encode_wav_16k_mono_with_trim(samples, source_rate, channels, false)
}

/// Encode interleaved float PCM samples into a 16 kHz mono 16-bit PCM WAV buffer,
/// optionally trimming leading and trailing silence via VAD.
pub fn encode_wav_16k_mono_with_trim(
    samples: &[f32],
    source_rate: u32,
    channels: u16,
    trim_silence: bool,
) -> Vec<u8> {
    encode_wav_16k_mono_processed(
        samples,
        source_rate,
        channels,
        AudioProcessingOptions {
            trim_silence,
            ..AudioProcessingOptions::default()
        },
    )
}

/// Encode interleaved float PCM samples into a 16 kHz mono 16-bit PCM WAV buffer with configurable DSP.
pub fn encode_wav_16k_mono_processed(
    samples: &[f32],
    source_rate: u32,
    channels: u16,
    opts: AudioProcessingOptions,
) -> Vec<u8> {
    let mono_16k = resample_to_16k_mono(samples, source_rate, channels);
    encode_mono_16k_wav(&mono_16k, opts)
}

/// Mix microphone and system loopback streams into a single 16 kHz mono 16-bit PCM WAV buffer.
pub fn mix_mono_streams_to_wav_16k(
    mic_samples: &[f32],
    mic_rate: u32,
    mic_ch: u16,
    sys_samples: &[f32],
    sys_rate: u32,
    sys_ch: u16,
    opts: AudioProcessingOptions,
) -> Vec<u8> {
    let mic_16k = resample_to_16k_mono(mic_samples, mic_rate, mic_ch);
    let sys_16k = resample_to_16k_mono(sys_samples, sys_rate, sys_ch);
    let total_len = mic_16k.len().max(sys_16k.len());
    let mut mixed = Vec::with_capacity(total_len);
    for i in 0..total_len {
        let m = mic_16k.get(i).copied().unwrap_or(0.0) * 0.85;
        let s = sys_16k.get(i).copied().unwrap_or(0.0) * 0.75;
        let sum = (m + s).clamp(-0.99, 0.99);
        mixed.push(sum);
    }
    encode_mono_16k_wav(&mixed, opts)
}

/// Extract normalized `-1.0..=1.0` f32 PCM samples from a 16-bit PCM WAV buffer.
pub fn decode_wav_16k_f32(wav_bytes: &[u8]) -> Result<Vec<f32>, CoreError> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err(CoreError::Parse("Invalid WAV header".to_string()));
    }
    let pcm_bytes = &wav_bytes[44..];
    let mut out = Vec::with_capacity(pcm_bytes.len() / 2);
    for pair in pcm_bytes.chunks_exact(2) {
        let sample = i16::from_le_bytes([pair[0], pair[1]]);
        out.push(sample as f32 / 32768.0);
    }
    Ok(out)
}

#[inline]
fn float_to_i16(s: f32) -> i16 {
    let clamped = if s.is_finite() {
        s.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    (clamped * i16::MAX as f32) as i16
}

/// Compute a normalized RMS energy value in `0.0..=1.0` for live waveform rendering.
pub fn compute_rms(samples: &[f32]) -> f32 {
    if samples.is_empty() {
        return 0.0;
    }
    let sum_sq: f32 = samples
        .iter()
        .map(|&s| {
            let v = if s.is_finite() { s } else { 0.0 };
            v * v
        })
        .sum();
    let rms = (sum_sq / samples.len() as f32).sqrt();
    (rms * 3.2).clamp(0.0, 1.0)
}

/// Calculate duration in seconds for a 16 kHz mono 16-bit WAV buffer.
pub fn wav_duration_secs(wav_bytes: &[u8]) -> f64 {
    if wav_bytes.len() <= 44 {
        return 0.0;
    }
    (wav_bytes.len() - 44) as f64 / (TARGET_SAMPLE_RATE as f64 * 2.0)
}

fn build_wav_16k_from_pcm_bytes(pcm_bytes: &[u8]) -> Vec<u8> {
    let data_bytes = pcm_bytes.len() as u32;
    let mut wav = Vec::with_capacity(44 + pcm_bytes.len());
    wav.extend_from_slice(b"RIFF");
    wav.extend_from_slice(&(36 + data_bytes).to_le_bytes());
    wav.extend_from_slice(b"WAVE");
    wav.extend_from_slice(b"fmt ");
    wav.extend_from_slice(&16u32.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&1u16.to_le_bytes());
    wav.extend_from_slice(&TARGET_SAMPLE_RATE.to_le_bytes());
    wav.extend_from_slice(&(TARGET_SAMPLE_RATE * 2).to_le_bytes());
    wav.extend_from_slice(&2u16.to_le_bytes());
    wav.extend_from_slice(&16u16.to_le_bytes());
    wav.extend_from_slice(b"data");
    wav.extend_from_slice(&data_bytes.to_le_bytes());
    wav.extend_from_slice(pcm_bytes);
    wav
}

/// Decode an audio file (`.wav`, `.mp3`, `.m4a`, `.ogg`, `.flac`, etc.) into a 16 kHz mono 16-bit WAV buffer.
pub fn decode_audio_file_to_wav_16k(
    path: &Path,
    trim_silence: bool,
) -> Result<(Vec<u8>, f64), CoreError> {
    let file = File::open(path)
        .map_err(|e| CoreError::InvalidConfig(format!("Cannot open audio file: {e}")))?;
    let mss = MediaSourceStream::new(Box::new(file), Default::default());

    let mut hint = Hint::new();
    if let Some(ext) = path.extension().and_then(|e| e.to_str()) {
        hint.with_extension(ext);
    }

    let probed = symphonia::default::get_probe()
        .format(
            &hint,
            mss,
            &FormatOptions::default(),
            &MetadataOptions::default(),
        )
        .map_err(|e| CoreError::Parse(format!("Unsupported or unreadable audio file: {e}")))?;

    let mut format = probed.format;
    let track = format
        .tracks()
        .iter()
        .find(|t| t.codec_params.codec != CODEC_TYPE_NULL)
        .ok_or_else(|| CoreError::Parse("No audio track found in file".to_string()))?;
    let track_id = track.id;

    let mut decoder = symphonia::default::get_codecs()
        .make(&track.codec_params, &DecoderOptions::default())
        .map_err(|e| CoreError::Parse(format!("Unsupported audio codec: {e}")))?;

    let mut interleaved: Vec<f32> = Vec::new();
    let mut source_rate: u32 = track.codec_params.sample_rate.unwrap_or(TARGET_SAMPLE_RATE);
    let mut channels: u16 = track
        .codec_params
        .channels
        .map(|c| c.count() as u16)
        .unwrap_or(1);

    loop {
        let packet = match format.next_packet() {
            Ok(p) => p,
            Err(SymphoniaError::IoError(err))
                if err.kind() == std::io::ErrorKind::UnexpectedEof =>
            {
                break;
            }
            Err(SymphoniaError::ResetRequired) => {
                decoder.reset();
                continue;
            }
            Err(err) => {
                return Err(CoreError::Parse(format!("Audio stream read error: {err}")));
            }
        };

        if packet.track_id() != track_id {
            continue;
        }

        let decoded = match decoder.decode(&packet) {
            Ok(d) => d,
            Err(SymphoniaError::DecodeError(_)) => continue,
            Err(SymphoniaError::IoError(_)) => break,
            Err(err) => {
                return Err(CoreError::Parse(format!("Audio decode error: {err}")));
            }
        };

        let spec = *decoded.spec();
        source_rate = spec.rate.max(1);
        channels = spec.channels.count().max(1) as u16;
        let frames = decoded.capacity() as u64;
        if frames == 0 {
            continue;
        }
        let mut sample_buf = SampleBuffer::<f32>::new(frames, spec);
        sample_buf.copy_interleaved_ref(decoded);
        interleaved.extend_from_slice(sample_buf.samples());
    }

    if interleaved.is_empty() {
        return Err(CoreError::Parse("Audio file contained no playable samples".to_string()));
    }

    let wav = encode_wav_16k_mono_with_trim(&interleaved, source_rate, channels, trim_silence);
    let duration_secs = wav_duration_secs(&wav);
    Ok((wav, duration_secs))
}

/// Split a 16 kHz mono 16-bit WAV buffer into valid chunks no longer than `max_chunk_secs`.
pub fn split_wav_16k_chunks(
    wav_bytes: &[u8],
    max_chunk_secs: usize,
) -> Result<Vec<Vec<u8>>, CoreError> {
    if wav_bytes.len() < 44 || &wav_bytes[0..4] != b"RIFF" || &wav_bytes[8..12] != b"WAVE" {
        return Err(CoreError::Parse("Invalid WAV header".to_string()));
    }
    let pcm_bytes = &wav_bytes[44..];
    let max_bytes = (max_chunk_secs.max(1) * TARGET_SAMPLE_RATE as usize * 2).max(2);
    if pcm_bytes.len() <= max_bytes {
        return Ok(vec![wav_bytes.to_vec()]);
    }
    let aligned_max = max_bytes - (max_bytes % 2);
    let mut chunks = Vec::new();
    for slice in pcm_bytes.chunks(aligned_max) {
        let even_len = slice.len() - (slice.len() % 2);
        if even_len > 0 {
            chunks.push(build_wav_16k_from_pcm_bytes(&slice[..even_len]));
        }
    }
    Ok(chunks)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn encodes_valid_16k_mono_wav_from_48k_stereo() {
        let mut stereo = Vec::with_capacity(48_000 * 2);
        for i in 0..48_000 {
            let val = ((i as f32) * 0.01).sin() * 0.5;
            stereo.push(val);
            stereo.push(val);
        }
        let wav = encode_wav_16k_mono(&stereo, 48_000, 2);
        assert_eq!(&wav[0..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(&wav[12..16], b"fmt ");
        assert_eq!(&wav[36..40], b"data");

        let data_len = u32::from_le_bytes(wav[40..44].try_into().unwrap()) as usize;
        assert_eq!(data_len, 16_000 * 2);
        assert_eq!(wav.len(), 44 + 32_000);
        assert!((wav_duration_secs(&wav) - 1.0).abs() < 1e-6);

        let decoded = decode_wav_16k_f32(&wav).expect("decode wav");
        assert_eq!(decoded.len(), 16_000);
        assert!(decoded.iter().any(|&s| s.abs() > 0.1));
    }

    #[test]
    fn trims_pure_silence_and_preserves_speech_with_padding() {
        let silent = vec![0.0f32; 16_000];
        assert!(trim_silence_mono(&silent, 16_000, 0.012, 220).is_empty());

        // 1s silence + 0.5s tone + 1s silence
        let mut audio = vec![0.0f32; 16_000];
        for i in 0..8_000 {
            audio.push(((i as f32) * 0.05).sin() * 0.4);
        }
        audio.extend(vec![0.0f32; 16_000]);

        let trimmed = trim_silence_mono(&audio, 16_000, 0.012, 220);
        // Expected roughly 0.5s + 2 * 0.22s = 0.94s (~15,040 samples)
        assert!(trimmed.len() >= 14_000 && trimmed.len() <= 16_500);
    }

    #[test]
    fn compute_rms_handles_empty_and_loud() {
        assert_eq!(compute_rms(&[]), 0.0);
        assert_eq!(compute_rms(&[0.0, 0.0]), 0.0);
        assert_eq!(compute_rms(&[1.0, -1.0]), 1.0);
    }

    #[test]
    fn decodes_wav_file_and_splits_chunks_cleanly() {
        let mut samples = Vec::with_capacity(16_000 * 3);
        for i in 0..(16_000 * 3) {
            samples.push(((i as f32) * 0.04).sin() * 0.35);
        }
        let wav = encode_wav_16k_mono(&samples, 16_000, 1);

        let tmp = std::env::temp_dir().join(format!(
            "oto_audio_test_{}.wav",
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::write(&tmp, &wav).expect("write temp wav");
        let (decoded_wav, dur) =
            decode_audio_file_to_wav_16k(&tmp, false).expect("decode temp wav");
        let _ = std::fs::remove_file(&tmp);

        assert!((dur - 3.0).abs() < 0.05);
        assert_eq!(&decoded_wav[0..4], b"RIFF");

        let chunks = split_wav_16k_chunks(&decoded_wav, 1).expect("split chunks");
        assert_eq!(chunks.len(), 3);
        for chunk in &chunks {
            assert_eq!(&chunk[0..4], b"RIFF");
            assert!((wav_duration_secs(chunk) - 1.0).abs() < 0.05);
        }
    }

    #[test]
    fn noise_gate_and_auto_gain_process_cleanly() {
        let mut quiet = vec![0.002f32; 1600];
        apply_soft_noise_gate(&mut quiet, 16_000, 0.012);
        assert!(quiet.iter().all(|&s| s.abs() < 0.0018));

        let mut speech = (0..3200)
            .map(|i| ((i as f32) * 0.05).sin() * 0.02)
            .collect::<Vec<_>>();
        apply_auto_gain(&mut speech);
        let after = compute_rms(&speech);
        assert!(after > 0.2);
    }

    #[test]
    fn mixes_mic_and_system_audio_to_16k_wav() {
        let mic = vec![0.25f32; 48_000];
        let sys = vec![0.20f32; 48_000 * 2];
        let wav = mix_mono_streams_to_wav_16k(
            &mic,
            48_000,
            1,
            &sys,
            48_000,
            2,
            AudioProcessingOptions {
                trim_silence: false,
                ..AudioProcessingOptions::default()
            },
        );
        assert_eq!(&wav[0..4], b"RIFF");
        assert!((wav_duration_secs(&wav) - 1.0).abs() < 0.02);
        let decoded = decode_wav_16k_f32(&wav).unwrap();
        assert!(decoded[100] > 0.30);
    }
}

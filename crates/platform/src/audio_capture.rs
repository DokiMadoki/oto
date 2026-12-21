use crate::{AudioDeviceInfo, PlatformError, RecordedAudio};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, Stream, StreamConfig};
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use voice_flow_core::audio::{
    compute_rms, encode_wav_16k_mono_processed, mix_mono_streams_to_wav_16k, wav_duration_secs,
    AudioProcessingOptions,
};

type LevelCb = Arc<dyn Fn(f32) + Send + Sync>;
type ErrCb = Arc<dyn Fn(String) + Send + Sync>;

/// Compute how many zero-filled silence frames to prepend so a sparse stream
/// (such as Windows WASAPI loopback, which stops emitting callbacks during silence)
/// stays aligned with wall-clock time.
fn compute_silence_pad_frames(
    elapsed: Duration,
    sample_rate: u32,
    current_frames: usize,
    chunk_frames: usize,
) -> usize {
    if sample_rate == 0 {
        return 0;
    }
    let elapsed_frames = (elapsed.as_secs_f64() * sample_rate as f64).round() as usize;
    let expected_start = elapsed_frames.saturating_sub(chunk_frames);
    // Allow normal callback scheduling jitter (~125 ms) without inserting micro-gaps.
    let jitter_frames = (sample_rate as usize / 8).max(1);
    if expected_start > current_frames.saturating_add(jitter_frames) {
        let gap = expected_start - current_frames;
        // Safety cap: never allocate more than 2 hours of silence in one jump.
        gap.min(sample_rate as usize * 7200)
    } else {
        0
    }
}

struct LevelMixer {
    mic_bits: AtomicU32,
    sys_bits: AtomicU32,
    last_emit: Mutex<Instant>,
    cb: LevelCb,
}

impl LevelMixer {
    fn new(cb: LevelCb) -> Arc<Self> {
        Arc::new(Self {
            mic_bits: AtomicU32::new(0.0f32.to_bits()),
            sys_bits: AtomicU32::new(0.0f32.to_bits()),
            last_emit: Mutex::new(Instant::now()),
            cb,
        })
    }

    fn update(&self, is_system: bool, level: f32) {
        let bits = level.to_bits();
        if is_system {
            self.sys_bits.store(bits, Ordering::Relaxed);
        } else {
            self.mic_bits.store(bits, Ordering::Relaxed);
        }
        if let Ok(mut last) = self.last_emit.try_lock() {
            if last.elapsed() >= Duration::from_millis(33) {
                *last = Instant::now();
                let mic = f32::from_bits(self.mic_bits.load(Ordering::Relaxed));
                let sys = f32::from_bits(self.sys_bits.load(Ordering::Relaxed));
                (self.cb)(mic.max(sys));
            }
        }
    }
}

enum AudioCmd {
    Start {
        mic_name: Option<String>,
        capture_system_audio: bool,
        level_cb: LevelCb,
        err_cb: Option<ErrCb>,
        reply: Sender<Result<(), PlatformError>>,
    },
    Stop {
        options: AudioProcessingOptions,
        reply: Sender<Result<RecordedAudio, PlatformError>>,
    },
    Cancel {
        reply: Sender<()>,
    },
}

/// Dedicated-thread CPAL microphone recorder (keeps `!Send` `cpal::Stream` safely isolated).
pub struct AudioRecorder {
    tx: Sender<AudioCmd>,
}

impl Default for AudioRecorder {
    fn default() -> Self {
        Self::new()
    }
}

impl AudioRecorder {
    pub fn new() -> Self {
        let (tx, rx) = mpsc::channel::<AudioCmd>();
        thread::Builder::new()
            .name("voiceflow-audio".to_string())
            .spawn(move || audio_worker(rx))
            .expect("spawn audio worker thread");
        Self { tx }
    }

    pub fn list_input_devices() -> Result<Vec<AudioDeviceInfo>, PlatformError> {
        let host = cpal::default_host();
        let default_name = host
            .default_input_device()
            .and_then(|d| d.name().ok());
        let devices = host
            .input_devices()
            .map_err(|e| PlatformError::Audio(format!("failed to enumerate mics: {e}")))?;

        let mut list = Vec::new();
        for dev in devices {
            if let Ok(name) = dev.name() {
                let is_default = default_name.as_deref() == Some(name.as_str());
                list.push(AudioDeviceInfo { name, is_default });
            }
        }
        Ok(list)
    }

    pub fn start(
        &self,
        mic_name: Option<String>,
        capture_system_audio: bool,
        level_cb: LevelCb,
        err_cb: Option<ErrCb>,
    ) -> Result<(), PlatformError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Start {
                mic_name,
                capture_system_audio,
                level_cb,
                err_cb,
                reply: reply_tx,
            })
            .map_err(|_| PlatformError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| PlatformError::Audio("audio worker dropped reply".to_string()))?
    }

    pub fn stop(&self, options: AudioProcessingOptions) -> Result<RecordedAudio, PlatformError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Stop {
                options,
                reply: reply_tx,
            })
            .map_err(|_| PlatformError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| PlatformError::Audio("audio worker dropped reply".to_string()))?
    }

    pub fn cancel(&self) {
        let (reply_tx, reply_rx) = mpsc::channel();
        if self.tx.send(AudioCmd::Cancel { reply: reply_tx }).is_ok() {
            let _ = reply_rx.recv();
        }
    }
}

struct StreamCapture {
    stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    channels: u16,
}

struct ActiveCapture {
    mic: StreamCapture,
    loopback: Option<StreamCapture>,
}

fn audio_worker(rx: mpsc::Receiver<AudioCmd>) {
    let mut active: Option<ActiveCapture> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            AudioCmd::Start {
                mic_name,
                capture_system_audio,
                level_cb,
                err_cb,
                reply,
            } => {
                // Drop any stale stream before starting a fresh recording.
                active.take();
                let res = begin_capture(mic_name, capture_system_audio, level_cb, err_cb).map(|cap| {
                    active = Some(cap);
                });
                let _ = reply.send(res);
            }
            AudioCmd::Stop { options, reply } => {
                let res = match active.take() {
                    Some(cap) => {
                        drop(cap.mic.stream);
                        let mic_samples = cap
                            .mic
                            .samples
                            .lock()
                            .map(|mut g| std::mem::take(&mut *g))
                            .unwrap_or_default();
                        let wav_bytes = if let Some(lb) = cap.loopback {
                            drop(lb.stream);
                            let sys_samples = lb
                                .samples
                                .lock()
                                .map(|mut g| std::mem::take(&mut *g))
                                .unwrap_or_default();
                            mix_mono_streams_to_wav_16k(
                                &mic_samples,
                                cap.mic.sample_rate,
                                cap.mic.channels,
                                &sys_samples,
                                lb.sample_rate,
                                lb.channels,
                                options,
                            )
                        } else {
                            encode_wav_16k_mono_processed(
                                &mic_samples,
                                cap.mic.sample_rate,
                                cap.mic.channels,
                                options,
                            )
                        };
                        let duration_secs = wav_duration_secs(&wav_bytes);
                        Ok(RecordedAudio {
                            wav_bytes,
                            duration_secs,
                        })
                    }
                    None => Err(PlatformError::Audio(
                        "no active recording to stop".to_string(),
                    )),
                };
                let _ = reply.send(res);
            }
            AudioCmd::Cancel { reply } => {
                active.take();
                let _ = reply.send(());
            }
        }
    }
}

fn open_stream_capture(
    device: cpal::Device,
    config: StreamConfig,
    sample_format: SampleFormat,
    level_mixer: Arc<LevelMixer>,
    is_system: bool,
    clock_start: Option<Instant>,
    err_cb: Option<ErrCb>,
) -> Result<StreamCapture, PlatformError> {
    let sample_rate = config.sample_rate.0;
    let channels = config.channels;
    let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(
        sample_rate as usize * channels as usize * 10,
    )));

    let samples_ref = Arc::clone(&samples);
    let label = if is_system { "system audio" } else { "microphone" };
    let err_reported = Arc::new(std::sync::atomic::AtomicBool::new(false));
    let err_reported_ref = Arc::clone(&err_reported);

    let err_fn = move |err| {
        eprintln!("cpal {label} capture stream error: {err}");
        if !err_reported_ref.swap(true, Ordering::Relaxed) {
            if let Some(ref cb) = err_cb {
                cb(format!("{label} stream error: {err}"));
            }
        }
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| {
                push_samples(
                    data,
                    &samples_ref,
                    sample_rate,
                    channels,
                    clock_start,
                    &level_mixer,
                    is_system,
                );
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                push_samples(
                    &converted,
                    &samples_ref,
                    sample_rate,
                    channels,
                    clock_start,
                    &level_mixer,
                    is_system,
                );
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                push_samples(
                    &converted,
                    &samples_ref,
                    sample_rate,
                    channels,
                    clock_start,
                    &level_mixer,
                    is_system,
                );
            },
            err_fn,
            None,
        ),
        SampleFormat::I32 => device.build_input_stream(
            &config,
            move |data: &[i32], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                push_samples(
                    &converted,
                    &samples_ref,
                    sample_rate,
                    channels,
                    clock_start,
                    &level_mixer,
                    is_system,
                );
            },
            err_fn,
            None,
        ),
        SampleFormat::F64 => device.build_input_stream(
            &config,
            move |data: &[f64], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s as f32).collect();
                push_samples(
                    &converted,
                    &samples_ref,
                    sample_rate,
                    channels,
                    clock_start,
                    &level_mixer,
                    is_system,
                );
            },
            err_fn,
            None,
        ),
        other => {
            return Err(PlatformError::Audio(format!(
                "unsupported audio sample format: {other:?}"
            )))
        }
    }
    .map_err(|e| PlatformError::Audio(format!("failed to open {label} stream: {e}")))?;

    stream
        .play()
        .map_err(|e| PlatformError::Audio(format!("failed to start {label} stream: {e}")))?;

    Ok(StreamCapture {
        stream,
        samples,
        sample_rate,
        channels,
    })
}

fn begin_capture(
    mic_name: Option<String>,
    capture_system_audio: bool,
    level_cb: LevelCb,
    err_cb: Option<ErrCb>,
) -> Result<ActiveCapture, PlatformError> {
    let host = cpal::default_host();
    let device = match mic_name
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        Some(target) => host
            .input_devices()
            .map_err(|e| PlatformError::Audio(e.to_string()))?
            .find(|d| d.name().ok().as_deref() == Some(target))
            .or_else(|| host.default_input_device()),
        None => host.default_input_device(),
    }
    .ok_or_else(|| PlatformError::Audio("no input microphone device available".to_string()))?;

    let default_cfg = device
        .default_input_config()
        .map_err(|e| PlatformError::Audio(format!("unsupported mic config: {e}")))?;

    let sample_format = default_cfg.sample_format();
    let config: StreamConfig = default_cfg.into();
    let level_mixer = LevelMixer::new(level_cb);
    let stream_start = Instant::now();

    let mic = open_stream_capture(
        device,
        config,
        sample_format,
        Arc::clone(&level_mixer),
        false,
        None,
        err_cb.clone(),
    )?;

    let loopback = if capture_system_audio {
        #[cfg(windows)]
        {
            let out_dev = host.default_output_device().ok_or_else(|| {
                PlatformError::Audio("no output device available for loopback".to_string())
            })?;
            let out_cfg = out_dev.default_output_config().map_err(|e| {
                PlatformError::Audio(format!("unsupported output loopback config: {e}"))
            })?;
            let out_fmt = out_cfg.sample_format();
            let out_stream_cfg: StreamConfig = out_cfg.into();
            // Align loopback to wall clock so Windows WASAPI silence gaps stay synchronized with mic.
            Some(open_stream_capture(
                out_dev,
                out_stream_cfg,
                out_fmt,
                level_mixer,
                true,
                Some(stream_start),
                err_cb,
            )?)
        }
        #[cfg(not(windows))]
        {
            return Err(PlatformError::Unsupported(
                "system audio loopback is only supported on Windows",
            ));
        }
    } else {
        None
    };

    Ok(ActiveCapture { mic, loopback })
}

fn push_samples(
    chunk: &[f32],
    samples: &Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    channels: u16,
    clock_start: Option<Instant>,
    level_mixer: &LevelMixer,
    is_system: bool,
) {
    if let Ok(mut buf) = samples.lock() {
        if let Some(start) = clock_start {
            let ch = channels.max(1) as usize;
            let current_frames = buf.len() / ch;
            let chunk_frames = chunk.len() / ch;
            let pad_frames =
                compute_silence_pad_frames(start.elapsed(), sample_rate, current_frames, chunk_frames);
            if pad_frames > 0 {
                let new_len = buf.len() + pad_frames * ch;
                buf.resize(new_len, 0.0);
            }
        }
        buf.extend_from_slice(chunk);
    }
    let lvl = compute_rms(chunk);
    level_mixer.update(is_system, lvl);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn silence_pad_aligns_sparse_loopback_without_triggering_on_jitter() {
        // Normal contiguous 10ms callback at 48kHz with 30ms scheduling jitter -> 0 pad.
        let pad_jitter = compute_silence_pad_frames(
            Duration::from_millis(1030),
            48_000,
            48_000,
            480,
        );
        assert_eq!(pad_jitter, 0);

        // 5-second silence gap on loopback -> inserts ~5s of silence frames.
        let pad_gap = compute_silence_pad_frames(
            Duration::from_millis(6010),
            48_000,
            48_000,
            480,
        );
        assert_eq!(pad_gap, 5 * 48_000);
    }
}

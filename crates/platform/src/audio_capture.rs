use crate::{AudioDeviceInfo, PlatformError, RecordedAudio};
use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{Sample, SampleFormat, Stream, StreamConfig};
use std::sync::mpsc::{self, Sender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};
use voice_flow_core::audio::{compute_rms, encode_wav_16k_mono_with_trim, wav_duration_secs};

type LevelCb = Arc<dyn Fn(f32) + Send + Sync>;

enum AudioCmd {
    Start {
        mic_name: Option<String>,
        level_cb: LevelCb,
        reply: Sender<Result<(), PlatformError>>,
    },
    Stop {
        trim_silence: bool,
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

    pub fn start(&self, mic_name: Option<String>, level_cb: LevelCb) -> Result<(), PlatformError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Start {
                mic_name,
                level_cb,
                reply: reply_tx,
            })
            .map_err(|_| PlatformError::Audio("audio worker stopped".to_string()))?;
        reply_rx
            .recv()
            .map_err(|_| PlatformError::Audio("audio worker dropped reply".to_string()))?
    }

    pub fn stop(&self, trim_silence: bool) -> Result<RecordedAudio, PlatformError> {
        let (reply_tx, reply_rx) = mpsc::channel();
        self.tx
            .send(AudioCmd::Stop {
                trim_silence,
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

struct ActiveCapture {
    stream: Stream,
    samples: Arc<Mutex<Vec<f32>>>,
    sample_rate: u32,
    channels: u16,
}

fn audio_worker(rx: mpsc::Receiver<AudioCmd>) {
    let mut active: Option<ActiveCapture> = None;

    while let Ok(cmd) = rx.recv() {
        match cmd {
            AudioCmd::Start {
                mic_name,
                level_cb,
                reply,
            } => {
                // Drop any stale stream before starting a fresh recording.
                active.take();
                let res = begin_capture(mic_name, level_cb).map(|cap| {
                    active = Some(cap);
                });
                let _ = reply.send(res);
            }
            AudioCmd::Stop { trim_silence, reply } => {
                let res = match active.take() {
                    Some(cap) => {
                        drop(cap.stream);
                        let raw_samples = cap
                            .samples
                            .lock()
                            .map(|g| g.clone())
                            .unwrap_or_default();
                        let wav_bytes = encode_wav_16k_mono_with_trim(
                            &raw_samples,
                            cap.sample_rate,
                            cap.channels,
                            trim_silence,
                        );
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

fn begin_capture(
    mic_name: Option<String>,
    level_cb: LevelCb,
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
    let sample_rate = config.sample_rate.0;
    let channels = config.channels;
    let samples = Arc::new(Mutex::new(Vec::<f32>::with_capacity(
        sample_rate as usize * channels as usize * 10,
    )));
    let last_emit = Arc::new(Mutex::new(Instant::now()));

    let samples_ref = Arc::clone(&samples);
    let last_emit_ref = Arc::clone(&last_emit);
    let cb_ref = Arc::clone(&level_cb);

    let err_fn = |err| {
        eprintln!("cpal input stream error: {err}");
    };

    let stream = match sample_format {
        SampleFormat::F32 => device.build_input_stream(
            &config,
            move |data: &[f32], _| {
                push_samples(data, &samples_ref, &last_emit_ref, &cb_ref);
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_input_stream(
            &config,
            move |data: &[i16], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                push_samples(&converted, &samples_ref, &last_emit_ref, &cb_ref);
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_input_stream(
            &config,
            move |data: &[u16], _| {
                let converted: Vec<f32> = data.iter().map(|&s| s.to_sample::<f32>()).collect();
                push_samples(&converted, &samples_ref, &last_emit_ref, &cb_ref);
            },
            err_fn,
            None,
        ),
        other => {
            return Err(PlatformError::Audio(format!(
                "unsupported microphone sample format: {other:?}"
            )))
        }
    }
    .map_err(|e| PlatformError::Audio(format!("failed to open mic stream: {e}")))?;

    stream
        .play()
        .map_err(|e| PlatformError::Audio(format!("failed to start mic stream: {e}")))?;

    Ok(ActiveCapture {
        stream,
        samples,
        sample_rate,
        channels,
    })
}

fn push_samples(
    chunk: &[f32],
    samples: &Arc<Mutex<Vec<f32>>>,
    last_emit: &Arc<Mutex<Instant>>,
    level_cb: &LevelCb,
) {
    if let Ok(mut buf) = samples.lock() {
        buf.extend_from_slice(chunk);
    }
    if let Ok(mut last) = last_emit.lock() {
        if last.elapsed() >= Duration::from_millis(33) {
            *last = Instant::now();
            let lvl = compute_rms(chunk);
            level_cb(lvl);
        }
    }
}

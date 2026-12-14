let audioCtx: AudioContext | null = null;

function ctx(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  if (!audioCtx) {
    const Ctor = window.AudioContext;
    if (!Ctor) return null;
    audioCtx = new Ctor();
  }
  if (audioCtx.state === 'suspended') {
    void audioCtx.resume().catch(() => {});
  }
  return audioCtx;
}

function tone(freq: number, durationMs: number, gainPeak = 0.045, delayMs = 0): void {
  const c = ctx();
  if (!c) return;
  const now = c.currentTime + delayMs / 1000;
  const osc = c.createOscillator();
  const gain = c.createGain();
  osc.type = 'sine';
  osc.frequency.setValueAtTime(freq, now);

  gain.gain.setValueAtTime(0.0001, now);
  gain.gain.exponentialRampToValueAtTime(gainPeak, now + 0.015);
  gain.gain.exponentialRampToValueAtTime(0.0001, now + durationMs / 1000);

  osc.connect(gain);
  gain.connect(c.destination);
  osc.start(now);
  osc.stop(now + durationMs / 1000 + 0.02);
}

export function playStartCue(): void {
  tone(520, 75, 0.04, 0);
  tone(740, 90, 0.04, 55);
}

export function playStopCue(): void {
  tone(640, 70, 0.035, 0);
  tone(440, 90, 0.035, 50);
}

export function playDoneCue(): void {
  tone(784, 85, 0.035, 0);
}

export function playErrorCue(): void {
  tone(260, 140, 0.045, 0);
}

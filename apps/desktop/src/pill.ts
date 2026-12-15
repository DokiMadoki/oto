import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ArtThemeId, BRAND, normalizeTheme } from './brand';
import { ArtSceneState, RenderPhase } from './art-renderer';

interface DictationStatePayload {
  phase: RenderPhase;
  isMeeting?: boolean;
  startedAtMs?: number | null;
}

interface BootstrapThemeView {
  persisted: {
    config: {
      theme: string;
    };
  };
}

const pillFrame = document.getElementById('pillFrame') as HTMLDivElement;
const pillCanvas = document.getElementById('pillCanvas') as HTMLCanvasElement;
const pillActs = document.getElementById('pillActs') as HTMLDivElement;
const pillStopBtn = document.getElementById('pillStopBtn') as HTMLButtonElement;
const pillCancelBtn = document.getElementById('pillCancelBtn') as HTMLButtonElement;
const scene = new ArtSceneState();

let theme: ArtThemeId = BRAND.defaultTheme;
let phase: RenderPhase = 'idle';
let liveLevel = 0;
let toastLabel: string | null = null;
let toastUntil = 0;
let startedAtMs: number | null = null;
let isMeeting = false;
let dragMode = false;

function applyPillTheme(raw: string): void {
  theme = normalizeTheme(raw);
  pillFrame.dataset.theme = theme;
}

function formatElapsed(ms: number): string {
  const totalSec = Math.max(0, Math.floor(ms / 1000));
  const mins = Math.floor(totalSec / 60);
  const secs = totalSec % 60;
  return `${mins}:${secs.toString().padStart(2, '0')}`;
}

pillStopBtn.onclick = (e) => {
  e.stopPropagation();
  void invoke('stop_manual_recording');
};

pillCancelBtn.onclick = (e) => {
  e.stopPropagation();
  void invoke('cancel_recording');
};

void listen<number>('audio-level', (ev) => {
  liveLevel = Math.max(0, Math.min(1, ev.payload));
});

void listen<DictationStatePayload>('dictation-state', (ev) => {
  phase = ev.payload.phase;
  isMeeting = Boolean(ev.payload.isMeeting);
  startedAtMs = ev.payload.startedAtMs ?? null;
  pillActs.classList.toggle('on', phase === 'recording' && !dragMode);
  if (phase !== 'idle') {
    toastLabel = null;
  } else {
    liveLevel = 0;
  }
});

void listen<boolean>('pill-drag-mode', (ev) => {
  dragMode = Boolean(ev.payload);
  pillFrame.classList.toggle('drag-mode', dragMode);
  if (dragMode) {
    pillFrame.setAttribute('data-tauri-drag-region', '');
    pillCanvas.setAttribute('data-tauri-drag-region', '');
  } else {
    pillFrame.removeAttribute('data-tauri-drag-region');
    pillCanvas.removeAttribute('data-tauri-drag-region');
  }
  pillActs.classList.toggle('on', phase === 'recording' && !dragMode);
});

void listen<{ label: string }>('pill-toast', (ev) => {
  toastLabel = ev.payload.label;
  toastUntil = performance.now() + 1800;
  if (phase === 'idle') {
    scene.drawPillToast(pillCanvas, theme, toastLabel);
  }
});

void listen<BootstrapThemeView>('state-updated', (ev) => {
  applyPillTheme(ev.payload.persisted.config.theme);
});

async function bootPill(): Promise<void> {
  try {
    const bs = await invoke<BootstrapThemeView>('get_bootstrap_state');
    applyPillTheme(bs.persisted.config.theme);
  } catch {
    applyPillTheme(BRAND.defaultTheme);
  }

  const tick = (now: number) => {
    if (toastLabel && now < toastUntil && phase === 'idle') {
      scene.drawPillToast(pillCanvas, theme, toastLabel);
    } else {
      toastLabel = null;
      const energy = scene.updateEnergy(liveLevel, phase, now);
      const timerLabel =
        phase === 'recording' && startedAtMs ? formatElapsed(Date.now() - startedAtMs) : null;
      scene.drawPill(pillCanvas, theme, phase, energy, now, timerLabel, isMeeting);
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

void bootPill();

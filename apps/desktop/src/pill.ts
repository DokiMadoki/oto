import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { ArtThemeId, BRAND, normalizeTheme } from './brand';
import { ArtSceneState, RenderPhase } from './art-renderer';

interface DictationStatePayload {
  phase: RenderPhase;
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
const scene = new ArtSceneState();

let theme: ArtThemeId = BRAND.defaultTheme;
let phase: RenderPhase = 'idle';
let liveLevel = 0;
let toastLabel: string | null = null;
let toastUntil = 0;

function applyPillTheme(raw: string): void {
  theme = normalizeTheme(raw);
  pillFrame.dataset.theme = theme;
}

void listen<number>('audio-level', (ev) => {
  liveLevel = Math.max(0, Math.min(1, ev.payload));
});

void listen<DictationStatePayload>('dictation-state', (ev) => {
  phase = ev.payload.phase;
  if (phase !== 'idle') {
    toastLabel = null;
  } else {
    liveLevel = 0;
  }
});

void listen<{ label: string }>('pill-toast', (ev) => {
  toastLabel = ev.payload.label;
  toastUntil = performance.now() + 1350;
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
      scene.drawPill(pillCanvas, theme, phase, energy, now);
    }
    requestAnimationFrame(tick);
  };
  requestAnimationFrame(tick);
}

void bootPill();

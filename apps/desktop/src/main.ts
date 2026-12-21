import './theme.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open, save } from '@tauri-apps/plugin-dialog';
import { ART_THEMES, ArtThemeId, BRAND, normalizeTheme } from './brand';
import { ArtSceneState } from './art-renderer';
import { playDoneCue, playErrorCue, playStartCue, playStopCue } from './audio-cues';
import { diffWords } from './diff';

type SttProvider = 'groq' | 'open_ai' | 'gemini' | 'openrouter' | 'offline' | 'local';
type LlmProvider = 'groq' | 'open_ai' | 'gemini' | 'openrouter' | 'local_llm' | 'none';
type StyleMode = 'clean' | 'email' | 'chat' | 'prompt' | 'notes' | 'custom' | 'raw';

interface DictEntry {
  from: string;
  to: string;
}

interface Snippet {
  trigger: string;
  text: string;
}

interface CustomStylePreset {
  id: string;
  name: string;
  instructions: string;
  in_cycle: boolean;
}

interface AppStyleRule {
  id: string;
  name: string;
  match_pattern: string;
  mode: StyleMode;
  custom_style_id?: string | null;
  enabled: boolean;
}

interface AppConfig {
  stt_provider: SttProvider;
  llm_provider: LlmProvider;
  groq_llm_model: string;
  groq_command_model: string;
  openai_stt_model: string;
  openai_llm_model: string;
  gemini_stt_model: string;
  gemini_llm_model: string;
  openrouter_stt_model: string;
  openrouter_llm_model: string;
  openrouter_command_model: string;
  local_llm_base_url: string;
  local_llm_model: string;
  local_whisper_exe: string;
  local_whisper_args: string[];
  language: string;
  translate_to: string;
  hold_keys: string[];
  undo_paste_keys: string[];
  mic_name: string | null;
  mode: StyleMode;
  active_custom_style_id?: string | null;
  excluded_cycle_styles: string[];
  custom_instructions: string;
  wake_name: string;
  hands_free: boolean;
  auto_paste: boolean;
  restore_clipboard: boolean;
  trim_silence: boolean;
  vad_threshold: number;
  noise_gate: boolean;
  auto_gain: boolean;
  auto_pause_media: boolean;
  context_aware_cleanup: boolean;
  include_clipboard_context: boolean;
  sound_cues: boolean;
  auto_app_styles: boolean;
  launch_at_startup: boolean;
  offline_model_id: string;
  theme: string;
  style_cycle_keys: string[];
  pill_position?: [number, number] | null;
  update_repo: string;
}

interface HistoryEntry {
  id: string;
  timestamp_ms: number;
  raw: string;
  output: string;
  words: number;
  raw_words: number;
  duration_secs: number;
  mode: StyleMode;
  custom_style_name?: string | null;
  app_name: string | null;
  stt_provider: SttProvider;
  pinned?: boolean;
  audio_file?: string | null;
  archived?: boolean;
}

interface UsageRecord {
  timestamp_ms: number;
  duration_secs: number;
  provider: SttProvider;
}

interface PersistedState {
  config: AppConfig;
  dictionary: DictEntry[];
  snippets: Snippet[];
  app_rules: AppStyleRule[];
  custom_styles: CustomStylePreset[];
  history: HistoryEntry[];
  usage: UsageRecord[];
}

interface SecretStatus {
  groq: string | null;
  openai: string | null;
  gemini: string | null;
  openrouter: string | null;
}

interface AudioDeviceInfo {
  name: string;
  is_default: boolean;
}

interface OfflineModelSpec {
  id: string;
  name: string;
  filename: string;
  size_mb: number;
  description: string;
  url: string;
  multilingual: boolean;
}

interface OfflineModelStatus {
  spec: OfflineModelSpec;
  installed: boolean;
  path: string | null;
  bytes_on_disk: number;
}

interface ModelProgressPayload {
  modelId: string;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
}

interface SaveKeyResponse {
  secrets: SecretStatus;
  warning: string | null;
}

interface BootstrapState {
  persisted: PersistedState;
  secrets: SecretStatus;
  microphones: AudioDeviceInfo[];
  hookStatus: { ok: boolean; message: string };
  logs: string[];
  dataDir: string;
  autostartEnabled: boolean;
  offlineModels: OfflineModelStatus[];
  offlineGpuEnabled: boolean;
  audioRetentionDays: number;
  appVersion: string;
}

interface UpdateCheckResult {
  configured: boolean;
  currentVersion: string;
  latestVersion: string | null;
  updateAvailable: boolean;
  releaseUrl: string | null;
  installerUrl: string | null;
  installerName: string | null;
  checksumsUrl: string | null;
  notes: string | null;
}

interface UpdateProgressPayload {
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  stage: string;
}

interface AudioImportProgressPayload {
  index: number;
  total: number;
  fileName: string;
  status: string;
}

interface DictationStatusPayload {
  phase: 'idle' | 'recording' | 'processing';
  message: string;
  activeApp: { process_name: string; window_title: string } | null;
  effectiveMode: StyleMode | null;
  activeStyleLabel: string | null;
  ruleName: string | null;
  locked: boolean;
  isMeeting: boolean;
  startedAtMs: number | null;
  lastOutput: string | null;
}

const MODES: Array<{ id: StyleMode; label: string; desc: string }> = [
  { id: 'clean', label: 'Clean', desc: 'Removes ums and repeats, fixes punctuation. Keeps your voice.' },
  { id: 'email', label: 'Email', desc: 'Polished, friendly, and professional paragraphs ready to send.' },
  { id: 'chat', label: 'Chat', desc: 'Short and casual for Slack, Discord, Teams, or texts.' },
  { id: 'prompt', label: 'AI Prompt', desc: 'Structured, exact instructions for AI coding tools and assistants.' },
  { id: 'notes', label: 'Notes', desc: 'Concise bullet-point notes you can scan later.' },
  { id: 'custom', label: 'Custom', desc: 'Uses your custom instructions below.' },
  { id: 'raw', label: 'Raw', desc: 'Exact transcription output with no AI rewriting.' },
];

const KEY_LABELS: Record<string, string> = {
  BracketLeft: '[',
  BracketRight: ']',
  Semicolon: ';',
  Quote: "'",
  Comma: ',',
  Period: '.',
  Slash: '/',
  Backslash: '\\',
  Minus: '-',
  Equal: '=',
  Backquote: '`',
};

function keyDisplayName(code: string): string {
  const m = /^(Control|Alt|Shift|Meta)(Left|Right)$/.exec(code);
  if (m) {
    const mod = m[1] === 'Meta' ? 'Win' : m[1] === 'Control' ? 'Ctrl' : m[1];
    return `${m[2]} ${mod}`;
  }
  return KEY_LABELS[code] || code.replace(/^(Key|Digit)/, '');
}

function esc(s: string | null | undefined): string {
  return String(s ?? '').replace(/[&<>"']/g, (c) =>
    ({ '&': '&amp;', '<': '&lt;', '>': '&gt;', '"': '&quot;', "'": '&#39;' }[c] || c)
  );
}

function $<T extends HTMLElement = HTMLElement>(sel: string): T {
  const el = document.querySelector<T>(sel);
  if (!el) throw new Error(`Missing DOM element: ${sel}`);
  return el;
}

let state: BootstrapState | null = null;
let currentPhase: 'idle' | 'recording' | 'processing' = 'idle';
let currentIsMeeting = false;
let lastWasMeeting = false;
let activeTheme: ArtThemeId = BRAND.defaultTheme;
let liveAudioLevel = 0;
let pinnedOnlyFilter = false;
let pillDragActive = false;
let showAllEnginePanels = false;
let selectedNoteId: string | null = null;
let notesFilter: 'all' | 'meetings' | 'notes' | 'pinned' | 'archived' = 'all';
let noteReaderTab: 'notes' | 'transcript' = 'notes';
const expandedDiffIds = new Set<string>();
const expandedEntryIds = new Set<string>();
const downloadingModels = new Map<string, number>();
const artScene = new ArtSceneState();

function parseStyleSelection(val: string): { mode: StyleMode; custom_style_id: string | null } {
  if (val.startsWith('custom:')) {
    return { mode: 'custom', custom_style_id: val.slice('custom:'.length) };
  }
  return { mode: val as StyleMode, custom_style_id: null };
}

function encodeStyleSelection(mode: StyleMode, customId?: string | null): string {
  if (mode === 'custom' && customId) return `custom:${customId}`;
  return mode;
}

function buildStyleOptionsHtml(
  selectedMode: StyleMode,
  selectedCustomId: string | null | undefined,
  customStyles: CustomStylePreset[]
): string {
  const selectedVal = encodeStyleSelection(selectedMode, selectedCustomId);
  const builtIn = MODES.map(
    (m) =>
      `<option value="${m.id}" ${selectedVal === m.id ? 'selected' : ''}>${esc(m.label)}</option>`
  ).join('');
  if (!customStyles.length) return builtIn;
  const customOpts = customStyles
    .map((cs) => {
      const val = `custom:${cs.id}`;
      return `<option value="${esc(val)}" ${selectedVal === val ? 'selected' : ''}>★ ${esc(cs.name)}</option>`;
    })
    .join('');
  return builtIn + customOpts;
}

function applyTheme(rawTheme: string): void {
  activeTheme = normalizeTheme(rawTheme);
  document.documentElement.setAttribute('data-theme', activeTheme);
}

function renderThemePills(): void {
  const box = $('#themePills');
  box.innerHTML = ART_THEMES.map(
    (t) =>
      `<button type="button" class="theme-pill-btn" data-pick-theme="${t.id}" aria-pressed="${
        activeTheme === t.id
      }" title="${esc(t.label)}">${esc(t.shortLabel)}</button>`
  ).join('');
}

function startArtLoop(): void {
  const canvas = $<HTMLCanvasElement>('#artCanvas');
  const frame = (now: number) => {
    const energy = artScene.updateEnergy(liveAudioLevel, currentPhase, now);
    artScene.drawConsole(canvas, activeTheme, currentPhase, energy, now);
    requestAnimationFrame(frame);
  };
  requestAnimationFrame(frame);
}

function hasRequiredKey(bs: BootstrapState): boolean {
  const stt = bs.persisted.config.stt_provider;
  if (stt === 'groq') return Boolean(bs.secrets.groq);
  if (stt === 'open_ai') return Boolean(bs.secrets.openai);
  if (stt === 'gemini') return Boolean(bs.secrets.gemini);
  if (stt === 'openrouter') return Boolean(bs.secrets.openrouter);
  if (stt === 'offline') {
    const id = bs.persisted.config.offline_model_id;
    return bs.offlineModels.some((m) => m.spec.id === id && m.installed);
  }
  return Boolean(bs.persisted.config.local_whisper_exe.trim());
}

function renderBanner(bs: BootstrapState): void {
  const box = $('#banner');
  if (!hasRequiredKey(bs)) {
    const micCount = bs.microphones.length;
    const defaultMic = bs.microphones.find((m) => m.is_default)?.name ?? bs.microphones[0]?.name;
    const micText = micCount
      ? `${micCount} device${micCount === 1 ? '' : 's'} detected${defaultMic ? ` (${esc(defaultMic)})` : ''}.`
      : 'No input microphone detected yet.';
    const keys = bs.persisted.config.hold_keys.map(keyDisplayName).join(' + ');
    const baseDlPct = downloadingModels.get('base.en');
    const baseInstalled = bs.offlineModels.some((m) => m.spec.id === 'base.en' && m.installed);
    const offlineBtnLabel =
      baseDlPct !== undefined
        ? `Downloading (${baseDlPct}%)…`
        : baseInstalled
          ? 'Use Offline Whisper'
          : 'Download Offline (~142 MB)';

    box.innerHTML = `<div class="onboard-card">
      <div class="onboard-head">
        <div>
          <strong style="font-size:15.5px">Welcome to Oto — 3 steps to your first dictation</strong>
          <div class="small mute">Your API keys stay encrypted in Windows Credential Manager and never touch disk in plain text.</div>
        </div>
        <button class="primary" id="bannerGoSettings" type="button">Open Settings</button>
      </div>
      <div class="onboard-steps">
        <div class="onboard-step ${micCount ? 'done' : ''}">
          <strong>1. Microphone</strong>
          <div class="small mute">${micText}</div>
        </div>
        <div class="onboard-step">
          <strong>2. Speech Engine</strong>
          <div class="small mute">Add a free Groq key in Settings, or run 100% offline with built-in Whisper.</div>
          <div style="display:flex;gap:6px;flex-wrap:wrap">
            <button id="onboardAddKeyBtn" type="button">Add API Key</button>
            <button id="onboardOfflineBtn" type="button" ${baseDlPct !== undefined ? 'disabled' : ''}>${offlineBtnLabel}</button>
          </div>
        </div>
        <div class="onboard-step">
          <strong>3. Speak &amp; Paste</strong>
          <div class="small mute">Hold <code>${esc(keys)}</code> anywhere (or click the mic below) to dictate at your cursor.</div>
        </div>
      </div>
    </div>`;

    $('#bannerGoSettings').onclick = () => {
      switchView('settings');
      switchSettingsTab('engines');
    };
    $('#onboardAddKeyBtn').onclick = () => {
      switchView('settings');
      switchSettingsTab('engines');
      setTimeout(() => document.getElementById('keyGroqInput')?.focus(), 60);
    };
    $('#onboardOfflineBtn').onclick = async () => {
      if (baseInstalled) {
        await saveConfigPatch({ stt_provider: 'offline', offline_model_id: 'base.en', llm_provider: 'none' });
        return;
      }
      downloadingModels.set('base.en', 0);
      renderBanner(bs);
      try {
        await invoke<BootstrapState>('download_offline_model', { modelId: 'base.en' });
        downloadingModels.delete('base.en');
        await saveConfigPatch({ stt_provider: 'offline', offline_model_id: 'base.en', llm_provider: 'none' });
      } catch (err) {
        downloadingModels.delete('base.en');
        if (state) renderBanner(state);
        $('#logsBox').textContent = `Offline setup error: ${String(err)}\n` + $('#logsBox').textContent;
      }
    };
    document.getElementById('mainPane')?.classList.add('has-banner');
    return;
  }
  if (!bs.hookStatus.ok) {
    box.innerHTML = `<div class="banner">
      <p><b>Keyboard hook notice:</b> ${esc(bs.hookStatus.message)}</p>
      <button id="bannerGoSettings" type="button">Check Settings</button>
    </div>`;
    $('#bannerGoSettings').onclick = () => {
      switchView('settings');
      switchSettingsTab('system');
    };
    document.getElementById('mainPane')?.classList.add('has-banner');
    return;
  }
  box.innerHTML = '';
  document.getElementById('mainPane')?.classList.remove('has-banner');
}

function renderSidebarStatus(bs: BootstrapState): void {
  const ok = hasRequiredKey(bs);
  $('#engDot').classList.toggle('on', ok);
  const labels: Record<SttProvider, string> = {
    groq: ok ? 'Groq Whisper' : 'Add Groq key',
    open_ai: ok ? 'OpenAI STT' : 'Add OpenAI key',
    gemini: ok ? 'Gemini Audio' : 'Add Gemini key',
    openrouter: ok ? 'OpenRouter STT' : 'Add OpenRouter key',
    offline: ok ? `Offline (${bs.persisted.config.offline_model_id})` : 'Download model',
    local: ok ? 'Local Whisper' : 'Set Local CLI',
  };
  $('#engLbl').textContent = labels[bs.persisted.config.stt_provider];
  const keys = bs.persisted.config.hold_keys.map(keyDisplayName).join(' + ');
  $('#keyLbl').textContent = bs.hookStatus.ok ? `Hold ${keys}` : 'Hook inactive';

  const translateBadge = $('#translateBadge');
  const tr = bs.persisted.config.translate_to?.trim();
  if (tr) {
    translateBadge.textContent = `→ ${tr.toUpperCase()}`;
    translateBadge.style.display = 'inline-block';
  } else {
    translateBadge.style.display = 'none';
  }
}

function renderUsageAndStats(bs: BootstrapState): void {
  const now = Date.now();
  const usage = bs.persisted.usage.filter((u) => u.timestamp_ms > now - 86_400_000);
  const hourUsed = usage.filter((u) => u.timestamp_ms > now - 3_600_000).reduce((a, b) => a + b.duration_secs, 0);
  const dayUsed = usage.reduce((a, b) => a + b.duration_secs, 0);

  const fmt = (s: number) => (s >= 60 ? `${(s / 60).toFixed(1)} min` : `${Math.round(s)} s`);
  const uhPct = Math.min(100, (hourUsed / 7200) * 100);
  const udPct = Math.min(100, (dayUsed / 28800) * 100);

  $('#uhBar').style.width = `${uhPct}%`;
  $('#uhBar').classList.toggle('hi', uhPct >= 80);
  $('#uhTxt').textContent = `${fmt(hourUsed)} / 120.0 min`;

  $('#udBar').style.width = `${udPct}%`;
  $('#udBar').classList.toggle('hi', udPct >= 80);
  $('#udTxt').textContent = `${fmt(dayUsed)} / 480.0 min`;

  const d = new Date();
  d.setHours(0, 0, 0, 0);
  d.setDate(d.getDate() - ((d.getDay() + 6) % 7));
  const weekStart = d.getTime();
  const hist = bs.persisted.history;
  const weekWords = hist.filter((h) => h.timestamp_ms >= weekStart).reduce((a, b) => a + b.words, 0);
  const totalRawWords = hist.reduce((a, b) => a + b.raw_words, 0);
  const totalSecs = hist.reduce((a, b) => a + b.duration_secs, 0);
  const savedMins = Math.max(0, hist.reduce((a, b) => a + b.words / 40 - b.duration_secs / 60, 0));

  $('#sWords').textContent = weekWords.toLocaleString();
  $('#sWpm').textContent = totalSecs > 3 ? String(Math.round(totalRawWords / (totalSecs / 60))) : '0';
  $('#sSaved').textContent = savedMins >= 60 ? `${(savedMins / 60).toFixed(1)}h` : `${Math.round(savedMins)}m`;
  $('#sCount').textContent = String(hist.length);
}

function formatWhen(ms: number): string {
  const d = new Date(ms);
  return `${d.toLocaleDateString(undefined, { month: 'short', day: 'numeric' })} · ${d.toLocaleTimeString(undefined, { hour: 'numeric', minute: '2-digit' })}`;
}

function isMeetingRecordingEntry(h: HistoryEntry): boolean {
  return h.app_name === 'Meeting Recording' || h.custom_style_name === 'Meeting Notes';
}

function isNoteOrMeetingEntry(h: HistoryEntry): boolean {
  if (isMeetingRecordingEntry(h) || h.mode === 'notes') return true;
  return /\.(wav|mp3|m4a|ogg|flac|aac|opus)$/i.test(h.app_name ?? '');
}

function formatDurationCompact(secs: number): string {
  const whole = Math.max(0, Math.round(secs));
  if (whole < 60) return `${secs.toFixed(1)}s`;
  const hrs = Math.floor(whole / 3600);
  const mins = Math.floor((whole % 3600) / 60);
  const rem = whole % 60;
  return hrs > 0 ? `${hrs}h ${mins}m ${rem}s` : `${mins}m ${rem}s`;
}

function deriveNoteTitle(h: HistoryEntry): string {
  const firstHeading = h.output
    .split(/\r?\n/)
    .map((l) => l.trim())
    .find((l) => /^#{1,3}\s+\S/.test(l));
  if (firstHeading) {
    const clean = firstHeading.replace(/^#{1,3}\s+/, '').trim();
    if (!/^summary$/i.test(clean)) return clean;
  }
  if (isMeetingRecordingEntry(h)) {
    return `Meeting · ${formatWhen(h.timestamp_ms)}`;
  }
  if (h.app_name && /\.(wav|mp3|m4a|ogg|flac|aac|opus)$/i.test(h.app_name)) {
    return h.app_name;
  }
  const plain = h.output.replace(/^#{1,6}\s+/gm, '').replace(/\s+/g, ' ').trim();
  if (!plain) return `Note · ${formatWhen(h.timestamp_ms)}`;
  return plain.length > 64 ? `${plain.slice(0, 61)}…` : plain;
}

function formatInlineMd(escaped: string): string {
  return escaped
    .replace(/`([^`]+)`/g, '<code>$1</code>')
    .replace(/\*\*([^*]+)\*\*/g, '<strong>$1</strong>')
    .replace(/\*([^*]+)\*/g, '<em>$1</em>');
}

function renderMarkdownSafe(md: string): string {
  const lines = esc(md).split(/\r?\n/);
  const out: string[] = [];
  let inUl = false;
  let inOl = false;

  const closeLists = () => {
    if (inUl) {
      out.push('</ul>');
      inUl = false;
    }
    if (inOl) {
      out.push('</ol>');
      inOl = false;
    }
  };

  for (const rawLine of lines) {
    const line = rawLine.trim();
    if (!line) {
      closeLists();
      continue;
    }
    const h3 = /^###\s+(.+)$/.exec(line);
    if (h3) {
      closeLists();
      out.push(`<h3>${formatInlineMd(h3[1])}</h3>`);
      continue;
    }
    const h2 = /^##\s+(.+)$/.exec(line);
    if (h2) {
      closeLists();
      out.push(`<h2>${formatInlineMd(h2[1])}</h2>`);
      continue;
    }
    const h1 = /^#\s+(.+)$/.exec(line);
    if (h1) {
      closeLists();
      out.push(`<h1>${formatInlineMd(h1[1])}</h1>`);
      continue;
    }
    const task = /^[-*]\s+\[( |x|X)\]\s+(.+)$/.exec(line);
    if (task) {
      if (inOl) {
        out.push('</ol>');
        inOl = false;
      }
      if (!inUl) {
        out.push('<ul class="notes-tasks">');
        inUl = true;
      }
      const checked = task[1].toLowerCase() === 'x';
      out.push(
        `<li class="notes-task${checked ? ' done' : ''}"><span class="notes-check" aria-hidden="true">${checked ? '☑' : '☐'}</span><span>${formatInlineMd(task[2])}</span></li>`
      );
      continue;
    }
    const ul = /^[-*]\s+(.+)$/.exec(line);
    if (ul) {
      if (inOl) {
        out.push('</ol>');
        inOl = false;
      }
      if (!inUl) {
        out.push('<ul>');
        inUl = true;
      }
      out.push(`<li>${formatInlineMd(ul[1])}</li>`);
      continue;
    }
    const ol = /^\d+\.\s+(.+)$/.exec(line);
    if (ol) {
      if (inUl) {
        out.push('</ul>');
        inUl = false;
      }
      if (!inOl) {
        out.push('<ol>');
        inOl = true;
      }
      out.push(`<li>${formatInlineMd(ol[1])}</li>`);
      continue;
    }
    closeLists();
    out.push(`<p>${formatInlineMd(line)}</p>`);
  }
  closeLists();
  return out.join('');
}

function entryHtml(h: HistoryEntry, customStyles: CustomStylePreset[], allowDiff: boolean): string {
  const modeObj = MODES.find((m) => m.id === h.mode);
  const styleLabel = h.custom_style_name?.trim() || modeObj?.label || h.mode;
  const appTag = h.app_name ? ` · ${esc(h.app_name)}` : '';
  const selectedCustom = h.custom_style_name
    ? customStyles.find((c) => c.name === h.custom_style_name)?.id ?? null
    : null;
  const repolishOpts = buildStyleOptionsHtml(h.mode, selectedCustom, customStyles);
  const showDiff = allowDiff && expandedDiffIds.has(h.id);
  const isLong = h.output.length > 360 || h.output.split('\n').length > 5;
  const isExpanded = expandedEntryIds.has(h.id);

  let diffHtml = '';
  if (showDiff) {
    const { segments, suggestions } = diffWords(h.raw, h.output);
    const segMarkup = segments
      .map((s) => {
        if (s.op === 'del') return `<span class="diff-del">${esc(s.text)}</span>`;
        if (s.op === 'ins') return `<span class="diff-ins">${esc(s.text)}</span>`;
        return `<span>${esc(s.text)}</span>`;
      })
      .join(' ');
    const suggMarkup = suggestions.length
      ? `<div class="dict-suggest-row"><span class="small mute">Add to Dictionary:</span>${suggestions
          .map(
            (sg) =>
              `<button type="button" class="dict-suggest-btn" data-dict-add-from="${esc(sg.from)}" data-dict-add-to="${esc(sg.to)}">+ “${esc(sg.from)}” → “${esc(sg.to)}”</button>`
          )
          .join('')}</div>`
      : '';
    diffHtml = `<div class="diff-box">
      <div class="diff-line">${segMarkup || esc(h.output)}</div>
      <div class="small mute">Raw: ${esc(h.raw)}</div>
      ${suggMarkup}
    </div>`;
  }

  const footHtml = allowDiff
    ? `<div class="entry-foot">
      <div class="entry-foot-left">
        <span class="entry-foot-label">Re-polish</span>
        <select class="repolish-sel" data-repolish-id="${esc(h.id)}" title="Re-polish raw speech in another style" aria-label="Re-polish style">${repolishOpts}</select>
        <button type="button" class="entry-btn ghost" data-repolish-paste-id="${esc(h.id)}" title="Re-polish into selected style and paste in 3s">Polish &amp; Paste</button>
      </div>
      <div class="entry-foot-right">
        <button type="button" class="entry-btn ghost${showDiff ? ' active' : ''}" data-diff-id="${esc(h.id)}" title="Compare Raw vs Polished &amp; learn dictionary words">${showDiff ? 'Hide diff' : 'Diff'}</button>
        <button type="button" class="entry-btn ghost" data-export-sub-id="${esc(h.id)}" title="Export as SRT/VTT/Markdown">Export…</button>
      </div>
    </div>`
    : '';

  return `<div class="entry${h.pinned ? ' is-pinned' : ''}">
    <div class="entry-top">
      <div class="entry-meta">
        <span class="entry-tag">${esc(styleLabel)}</span>
        <span class="meta">${esc(formatWhen(h.timestamp_ms))}${appTag} · ${h.words} words · ${formatDurationCompact(h.duration_secs)}</span>
      </div>
      <div class="entry-quick">
        <button type="button" class="entry-btn icon-act pin-btn ${h.pinned ? 'pinned' : ''}" data-pin-id="${esc(h.id)}" title="${h.pinned ? 'Unpin' : 'Pin entry'}" aria-label="${h.pinned ? 'Unpin' : 'Pin'}">${h.pinned ? '★' : '☆'}</button>
        <button type="button" class="entry-btn" data-copy-id="${esc(h.id)}">Copy</button>
        <button type="button" class="entry-btn" data-repaste-id="${esc(h.id)}" title="Paste into another app after 3s">Re-paste</button>
        <button type="button" class="entry-btn icon-act del-btn" data-del-id="${esc(h.id)}" title="Delete entry" aria-label="Delete">✕</button>
      </div>
    </div>
    <p class="entry-body${isLong && !isExpanded ? ' clamped' : ''}">${esc(h.output)}</p>
    ${isLong ? `<button type="button" class="entry-expand-btn" data-expand-id="${esc(h.id)}">${isExpanded ? 'Show less' : 'Show more'}</button>` : ''}
    ${diffHtml}
    ${footHtml}
  </div>`;
}

function formatAudioRetention(h: HistoryEntry, retentionDays: number): { label: string; archived: boolean } | null {
  if (!h.audio_file) {
    return isMeetingRecordingEntry(h) ? { label: 'Audio deleted', archived: false } : null;
  }
  if (h.archived) {
    return { label: 'Audio archived', archived: true };
  }
  const days = Math.max(1, retentionDays || 15);
  const remainingMs = days * 86_400_000 - (Date.now() - h.timestamp_ms);
  const daysLeft = Math.max(0, Math.ceil(remainingMs / 86_400_000));
  const label = daysLeft === 0 ? 'Audio expires today' : `Audio deletes in ${daysLeft}d`;
  return { label, archived: false };
}

function renderNotesWorkspace(bs: BootstrapState, notes: HistoryEntry[]): void {
  const q = $<HTMLInputElement>('#notesSearch').value.trim().toLowerCase();
  const filtered = notes
    .filter((h) => {
      if (notesFilter === 'meetings' && !isMeetingRecordingEntry(h)) return false;
      if (notesFilter === 'notes' && isMeetingRecordingEntry(h)) return false;
      if (notesFilter === 'pinned' && !h.pinned) return false;
      if (notesFilter === 'archived' && !h.archived) return false;
      if (!q) return true;
      return (
        h.output.toLowerCase().includes(q) ||
        h.raw.toLowerCase().includes(q) ||
        (h.app_name ?? '').toLowerCase().includes(q)
      );
    })
    .sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)));

  $('#notesList').innerHTML = filtered.length
    ? filtered
        .map((h) => {
          const isMtg = isMeetingRecordingEntry(h);
          const badge = isMtg ? 'Meeting' : h.app_name && /\.\w+$/.test(h.app_name) ? 'Audio' : 'Notes';
          const title = deriveNoteTitle(h);
          const preview = h.output.replace(/^#{1,6}\s+/gm, '').replace(/\s+/g, ' ').trim();
          const active = h.id === selectedNoteId;
          const archBadge = h.archived ? '<span class="note-badge arch">Archived</span>' : '';
          return `<button type="button" class="note-item${active ? ' on' : ''}${h.pinned ? ' is-pinned' : ''}${h.archived ? ' is-archived' : ''}" data-select-note-id="${esc(h.id)}">
            <div class="note-item-top">
              <span style="display:flex;gap:4px;align-items:center"><span class="note-badge${isMtg ? ' mtg' : ''}">${badge}</span>${archBadge}</span>
              <span class="note-item-meta">${esc(formatDurationCompact(h.duration_secs))}</span>
            </div>
            <div class="note-item-title">${h.pinned ? '★ ' : ''}${esc(title)}</div>
            <div class="note-item-preview">${esc(preview)}</div>
            <div class="note-item-foot">${esc(formatWhen(h.timestamp_ms))} · ${h.words} words</div>
          </button>`;
        })
        .join('')
    : `<div class="empty">${q || notesFilter !== 'all' ? 'No matching meetings or notes.' : 'No meetings or notes yet. Click Record Meeting or drop an audio file to create structured notes.'}</div>`;

  let selected = notes.find((h) => h.id === selectedNoteId) ?? filtered[0] ?? notes[0] ?? null;
  if (filtered.length && (!selected || !filtered.some((f) => f.id === selected?.id))) {
    selected = filtered[0];
  }
  selectedNoteId = selected?.id ?? null;

  const reader = $('#notesReader');
  if (!selected) {
    reader.innerHTML = `<div class="notes-reader-empty">
      <h3>No meeting or note selected</h3>
      <p class="small mute">Record a live meeting (mic + system audio), switch to <b>Notes</b> style, or drop an audio recording here to view structured notes and full transcripts.</p>
    </div>`;
    return;
  }

  const isMtg = isMeetingRecordingEntry(selected);
  const title = deriveNoteTitle(selected);
  const hasLlm = bs.persisted.config.llm_provider !== 'none';
  const hasRaw = Boolean(selected.raw?.trim());
  const hasAudio = Boolean(selected.audio_file);
  const audioInfo = formatAudioRetention(selected, bs.audioRetentionDays);
  const audioBadgeHtml = audioInfo
    ? `<span class="badge notes-audio-badge${audioInfo.archived ? ' ok' : ''}">${esc(audioInfo.label)}</span>`
    : '';
  const bodyHtml =
    noteReaderTab === 'transcript'
      ? `<div class="notes-transcript">${hasRaw ? esc(selected.raw) : '<span class="mute">No transcript available yet.</span>'}</div>`
      : `<div class="notes-md">${renderMarkdownSafe(selected.output)}</div>`;

  reader.innerHTML = `<div class="notes-reader-head">
      <div class="notes-reader-titleblock">
        <div class="notes-reader-badges">
          <span class="entry-tag">${isMtg ? 'Meeting Notes' : esc(selected.custom_style_name?.trim() || 'Notes')}</span>
          ${audioBadgeHtml}
          <span class="meta">${esc(formatWhen(selected.timestamp_ms))} · ${formatDurationCompact(selected.duration_secs)} · ${selected.words} / ${selected.raw_words} words</span>
        </div>
        <h2>${esc(title)}</h2>
      </div>
      <div class="notes-reader-actions">
        <div class="notes-tabs" role="tablist">
          <button type="button" data-note-tab="notes" aria-selected="${noteReaderTab === 'notes'}">Notes</button>
          <button type="button" data-note-tab="transcript" aria-selected="${noteReaderTab === 'transcript'}">Transcript</button>
        </div>
        <button type="button" class="entry-btn ghost arch-btn${selected.archived ? ' archived' : ''}" data-archive-id="${esc(selected.id)}" title="${selected.archived ? 'Unarchive (re-enable 15-day audio auto-delete)' : 'Archive (keep audio file past 15 days)'}">${selected.archived ? 'Unarchive' : 'Archive'}</button>
        ${hasAudio ? `<button type="button" class="entry-btn ghost" data-retranscribe-id="${esc(selected.id)}" title="Re-run transcription on saved meeting audio">Re-transcribe</button>` : ''}
        ${hasAudio ? `<button type="button" class="entry-btn ghost" data-save-audio-id="${esc(selected.id)}" title="Save a copy of the recorded .wav audio file">Save Audio…</button>` : ''}
        <button type="button" class="entry-btn ghost" data-resummarize-id="${esc(selected.id)}" ${hasLlm && hasRaw ? '' : 'disabled'} title="${!hasRaw ? 'No transcript available to summarize' : hasLlm ? 'Regenerate structured Markdown notes from raw transcript' : 'Enable an LLM provider in Settings first'}">Re-summarize</button>
        <button type="button" class="entry-btn" data-copy-note-id="${esc(selected.id)}">Copy</button>
        <button type="button" class="entry-btn ghost" data-export-sub-id="${esc(selected.id)}" title="Export as Markdown, Text, SRT, or VTT">Export…</button>
        <button type="button" class="entry-btn icon-act pin-btn ${selected.pinned ? 'pinned' : ''}" data-pin-id="${esc(selected.id)}" title="${selected.pinned ? 'Unpin' : 'Pin'}">${selected.pinned ? '★' : '☆'}</button>
        <button type="button" class="entry-btn icon-act del-btn" data-del-id="${esc(selected.id)}" title="Delete">✕</button>
      </div>
    </div>
    <div class="notes-reader-body">${bodyHtml}</div>`;
}

function renderHistory(bs: BootstrapState): void {
  const customStyles = bs.persisted.custom_styles ?? [];
  const dictations = bs.persisted.history.filter((h) => !isNoteOrMeetingEntry(h));
  const notes = bs.persisted.history.filter(isNoteOrMeetingEntry);

  const navCount = $('#notesNavCount');
  navCount.textContent = String(notes.length);
  navCount.style.display = notes.length > 0 ? 'inline-flex' : 'none';

  const total = dictations.length;
  const recent = dictations.slice(0, 7);
  $<HTMLButtonElement>('#repasteLastBtn').disabled = bs.persisted.history.length === 0;
  $<HTMLButtonElement>('#undoLastBtn').disabled = bs.persisted.history.length === 0;
  $('#recentCountBadge').textContent =
    total > recent.length ? `Last ${recent.length} of ${total}` : String(total);
  $('#goFullHistoryBtn').textContent =
    total > 0 ? `View full history (${total}) →` : 'View full history →';
  $('#recentList').innerHTML = recent.length
    ? recent.map((h) => entryHtml(h, customStyles, false)).join('')
    : '<div class="empty">Nothing dictated yet. Hold your talk key or press the mic button above.</div>';

  const q = $<HTMLInputElement>('#histSearch').value.trim().toLowerCase();
  const filtered = dictations
    .filter((h) => {
      if (pinnedOnlyFilter && !h.pinned) return false;
      return !q || h.output.toLowerCase().includes(q) || h.raw.toLowerCase().includes(q);
    })
    .sort((a, b) => Number(Boolean(b.pinned)) - Number(Boolean(a.pinned)));
  $('#histList').innerHTML = filtered.length
    ? filtered.map((h) => entryHtml(h, customStyles, true)).join('')
    : `<div class="empty">${q || pinnedOnlyFilter ? 'No matching dictations.' : 'No dictation history yet. Meetings & notes live in the Meetings & Notes tab.'}</div>`;

  renderNotesWorkspace(bs, notes);
}

function renderStylesAndRules(bs: BootstrapState): void {
  const curMode = bs.persisted.config.mode;
  const curCustomId = bs.persisted.config.active_custom_style_id ?? null;
  const excluded = new Set(bs.persisted.config.excluded_cycle_styles ?? []);
  const customStyles = bs.persisted.custom_styles ?? [];

  const builtInChips = MODES.map(
    (m) =>
      `<button type="button" class="chip" data-pick-mode="${m.id}" aria-pressed="${
        curMode === m.id && !(m.id === 'custom' && curCustomId)
      }">${m.label}</button>`
  ).join('');
  const customChips = customStyles
    .map(
      (cs) =>
        `<button type="button" class="chip" data-pick-custom="${esc(cs.id)}" aria-pressed="${
          curMode === 'custom' && curCustomId === cs.id
        }">★ ${esc(cs.name)}</button>`
    )
    .join('');
  $('#quickChips').innerHTML = builtInChips + customChips;

  $('#modeCards').innerHTML = MODES.map(
    (m) => `<div class="mode-card">
      <button type="button" class="mode" data-pick-mode="${m.id}" aria-pressed="${
        curMode === m.id && !(m.id === 'custom' && curCustomId)
      }"><b>${m.label}</b><span>${m.desc}</span></button>
      <label class="mode-cycle-tog"><input type="checkbox" data-cycle-toggle="${m.id}" ${
        !excluded.has(m.id) ? 'checked' : ''
      } />Include in Quick-Style cycle</label>
    </div>`
  ).join('');

  $<HTMLTextAreaElement>('#customTxt').value = bs.persisted.config.custom_instructions;
  $<HTMLInputElement>('#wakeInput').value = bs.persisted.config.wake_name;
  $('#wakePreview').textContent = bs.persisted.config.wake_name || BRAND.defaultWakeName;

  $('#customStyleRows').innerHTML = customStyles.length
    ? customStyles
        .map(
          (cs, idx) => `<div class="row row-custom-style">
            <input type="checkbox" data-cs-idx="${idx}" data-cs-field="in_cycle" title="Include in Quick-Style cycle" ${
              cs.in_cycle ? 'checked' : ''
            } />
            <input value="${esc(cs.name)}" data-cs-idx="${idx}" data-cs-field="name" />
            <input value="${esc(cs.instructions)}" data-cs-idx="${idx}" data-cs-field="instructions" />
            <button type="button" class="${
              curMode === 'custom' && curCustomId === cs.id ? 'primary' : ''
            }" data-pick-custom="${esc(cs.id)}">${
              curMode === 'custom' && curCustomId === cs.id ? 'Active' : 'Use'
            }</button>
            <button type="button" data-cs-del="${idx}">Remove</button>
          </div>`
        )
        .join('')
    : '<div class="empty">No named custom styles yet.</div>';

  const ruleModeSel = $<HTMLSelectElement>('#ruleMode');
  const prevRuleVal = ruleModeSel.value || 'clean';
  ruleModeSel.innerHTML = buildStyleOptionsHtml('clean', null, customStyles);
  ruleModeSel.value = prevRuleVal;

  const dropSel = $<HTMLSelectElement>('#dropAudioModeSel');
  const prevDropVal = dropSel.value || 'notes';
  dropSel.innerHTML = buildStyleOptionsHtml('notes', null, customStyles);
  dropSel.value = prevDropVal;

  $('#ruleRows').innerHTML = bs.persisted.app_rules.length
    ? bs.persisted.app_rules
        .map(
          (r, idx) => `<div class="row row-rule">
            <input type="checkbox" data-rule-idx="${idx}" data-rule-field="enabled" ${r.enabled ? 'checked' : ''} />
            <input value="${esc(r.name)}" data-rule-idx="${idx}" data-rule-field="name" />
            <input value="${esc(r.match_pattern)}" data-rule-idx="${idx}" data-rule-field="match_pattern" />
            <select data-rule-idx="${idx}" data-rule-field="mode">
              ${buildStyleOptionsHtml(r.mode, r.custom_style_id, customStyles)}
            </select>
            <button type="button" data-rule-del="${idx}">Remove</button>
          </div>`
        )
        .join('')
    : '<div class="empty">No per-app rules configured.</div>';
}

function renderDictAndSnippets(bs: BootstrapState): void {
  $('#dictRows').innerHTML = bs.persisted.dictionary.length
    ? bs.persisted.dictionary
        .map(
          (d, i) => `<div class="row">
            <input value="${esc(d.from)}" data-dict-idx="${i}" data-dict-field="from" />
            <input value="${esc(d.to)}" data-dict-idx="${i}" data-dict-field="to" />
            <button type="button" data-dict-del="${i}">Remove</button>
          </div>`
        )
        .join('')
    : '<div class="empty">No dictionary words yet.</div>';

  $('#snipRows').innerHTML = bs.persisted.snippets.length
    ? bs.persisted.snippets
        .map(
          (s, i) => `<div class="row">
            <input value="${esc(s.trigger)}" data-snip-idx="${i}" data-snip-field="trigger" />
            <input value="${esc(s.text)}" data-snip-idx="${i}" data-snip-field="text" />
            <button type="button" data-snip-del="${i}">Remove</button>
          </div>`
        )
        .join('')
    : '<div class="empty">No snippets yet.</div>';
}

function renderOfflineModels(bs: BootstrapState): void {
  const activeId = bs.persisted.config.offline_model_id;
  const list = $('#offlineModelsList');
  list.innerHTML = bs.offlineModels
    .map((m) => {
      const id = m.spec.id;
      const isSelected = activeId === id;
      const pct = downloadingModels.get(id);
      const isDownloading = pct !== undefined;
      const statusBadge = isDownloading
        ? `<span class="badge accent">${pct}%</span>`
        : m.installed
          ? `<span class="badge ok">Installed (${(m.bytes_on_disk / (1024 * 1024)).toFixed(0)} MB)</span>`
          : `<span class="badge">~${m.spec.size_mb} MB</span>`;

      const selectBtn = `<button type="button" class="${isSelected ? 'primary' : ''}" data-model-select="${esc(id)}">${isSelected ? 'Selected' : 'Use'}</button>`;
      const actionBtn = isDownloading
        ? `<button type="button" disabled>Downloading…</button>`
        : m.installed
          ? `<button type="button" data-model-del="${esc(id)}">Delete</button>`
          : `<button type="button" data-model-dl="${esc(id)}">Download</button>`;

      return `<div class="model-card ${isSelected ? 'active' : ''}">
        <div class="model-top">
          <strong>${esc(m.spec.name)}</strong>
          ${statusBadge}
        </div>
        <div class="small mute">${esc(m.spec.description)}</div>
        <div class="model-acts">${selectBtn}${actionBtn}</div>
      </div>`;
    })
    .join('');
}

function renderSettings(bs: BootstrapState): void {
  const c = bs.persisted.config;
  $<HTMLSelectElement>('#sttProvider').value = c.stt_provider;
  $<HTMLSelectElement>('#llmProvider').value = c.llm_provider;
  $<HTMLSelectElement>('#langSel').value = c.language;
  $<HTMLSelectElement>('#translateSel').value = c.translate_to || '';
  $<HTMLSelectElement>('#themeSel').value = normalizeTheme(c.theme);
  $<HTMLInputElement>('#groqLlmModel').value = c.groq_llm_model;
  $<HTMLInputElement>('#groqCmdModel').value = c.groq_command_model;
  $<HTMLInputElement>('#openaiSttModel').value = c.openai_stt_model;
  $<HTMLInputElement>('#openaiLlmModel').value = c.openai_llm_model;
  $<HTMLInputElement>('#geminiSttModel').value = c.gemini_stt_model;
  $<HTMLInputElement>('#geminiLlmModel').value = c.gemini_llm_model;
  $<HTMLInputElement>('#openrouterSttModel').value = c.openrouter_stt_model;
  $<HTMLInputElement>('#openrouterLlmModel').value = c.openrouter_llm_model;
  $<HTMLInputElement>('#openrouterCmdModel').value = c.openrouter_command_model;
  $<HTMLInputElement>('#localLlmBaseUrl').value = c.local_llm_base_url || 'http://localhost:11434/v1';
  $<HTMLInputElement>('#localLlmModel').value = c.local_llm_model || 'llama3.2:3b';
  $<HTMLInputElement>('#localExe').value = c.local_whisper_exe;
  $<HTMLInputElement>('#localArgs').value = c.local_whisper_args.join(' ');

  const setBadge = (id: string, val: string | null) => {
    const el = $(id);
    el.textContent = val ? `Saved (${val})` : 'Not set';
    el.classList.toggle('ok', Boolean(val));
  };
  setBadge('#keyGroqBadge', bs.secrets.groq);
  setBadge('#keyOpenaiBadge', bs.secrets.openai);
  setBadge('#keyGeminiBadge', bs.secrets.gemini);
  setBadge('#keyOpenrouterBadge', bs.secrets.openrouter);

  $('#keyCaptureBtn').textContent = c.hold_keys.map(keyDisplayName).join(' + ');
  $('#styleKeyCaptureBtn').textContent = c.style_cycle_keys.length
    ? c.style_cycle_keys.map(keyDisplayName).join(' + ')
    : 'Disabled';
  $('#undoKeyCaptureBtn').textContent = c.undo_paste_keys?.length
    ? c.undo_paste_keys.map(keyDisplayName).join(' + ')
    : 'Disabled';

  const vadVal = Number(c.vad_threshold ?? 0.012);
  $<HTMLInputElement>('#vadThresholdRange').value = vadVal.toFixed(3);
  $('#vadThresholdLbl').textContent = vadVal.toFixed(3);

  const gpuBadge = $('#offlineGpuBadge');
  gpuBadge.textContent = bs.offlineGpuEnabled ? 'Vulkan GPU Accelerated' : 'CPU Inference';
  gpuBadge.classList.toggle('ok', bs.offlineGpuEnabled);

  $<HTMLInputElement>('#updateRepoInput').value = c.update_repo || '';
  $('#appVersionLbl').textContent = `v${bs.appVersion}`;

  const micSel = $<HTMLSelectElement>('#micSel');
  const currentMic = c.mic_name || '';
  const options = ['<option value="">System default</option>'];
  for (const m of bs.microphones) {
    const label = m.is_default ? `${m.name} (Default)` : m.name;
    options.push(`<option value="${esc(m.name)}">${esc(label)}</option>`);
  }
  if (currentMic && !bs.microphones.some((m) => m.name === currentMic)) {
    options.push(`<option value="${esc(currentMic)}">${esc(currentMic)} (disconnected)</option>`);
  }
  micSel.innerHTML = options.join('');
  micSel.value = currentMic;

  $<HTMLInputElement>('#chkHandsFree').checked = c.hands_free;
  $<HTMLInputElement>('#chkAutoPaste').checked = c.auto_paste;
  $<HTMLInputElement>('#chkRestoreClip').checked = c.restore_clipboard;
  $<HTMLInputElement>('#chkTrimSilence').checked = c.trim_silence;
  $<HTMLInputElement>('#chkNoiseGate').checked = Boolean(c.noise_gate);
  $<HTMLInputElement>('#chkAutoGain').checked = Boolean(c.auto_gain);
  $<HTMLInputElement>('#chkAutoPauseMedia').checked = Boolean(c.auto_pause_media);
  $<HTMLInputElement>('#chkContextAware').checked = Boolean(c.context_aware_cleanup);
  $<HTMLInputElement>('#chkClipboardContext').checked = Boolean(c.include_clipboard_context);
  $<HTMLInputElement>('#chkSoundCues').checked = c.sound_cues;
  $<HTMLInputElement>('#chkAutoApp').checked = c.auto_app_styles;
  $<HTMLInputElement>('#chkAutostart').checked = bs.autostartEnabled;
  renderOfflineModels(bs);

  $('#dataDirLbl').textContent = `Config folder: ${bs.dataDir}`;
  $('#hookStatusLbl').textContent = `Global hotkey status: ${bs.hookStatus.message}`;
  $('#logsBox').textContent = bs.logs.length ? bs.logs.join('\n') : 'No diagnostic events yet.';
  syncEnginePanels(c.stt_provider, c.llm_provider);
}

type SettingsTabId = 'general' | 'engines' | 'audio' | 'system';

function switchSettingsTab(tab: SettingsTabId): void {
  document.querySelectorAll('#settingsTabs button[data-set-tab]').forEach((btn) => {
    btn.setAttribute('aria-selected', String((btn as HTMLElement).dataset.setTab === tab));
  });
  document.querySelectorAll('#v-settings .set-panel').forEach((panel) => {
    panel.classList.toggle('on', panel.id === `st-${tab}`);
  });
}

function syncEnginePanels(stt: SttProvider, llm: LlmProvider): void {
  document.querySelectorAll<HTMLElement>('[data-engine-panel]').forEach((el) => {
    const id = el.dataset.enginePanel;
    const active = showAllEnginePanels || id === stt || id === llm;
    el.classList.toggle('on', active);
  });
  const btn = document.getElementById('toggleAllProvidersBtn');
  if (btn) {
    btn.textContent = showAllEnginePanels ? 'Show active only' : 'Show all providers';
  }
}

function renderAll(bs: BootstrapState): void {
  state = bs;
  applyTheme(bs.persisted.config.theme);
  renderThemePills();
  renderBanner(bs);
  renderSidebarStatus(bs);
  renderUsageAndStats(bs);
  renderHistory(bs);
  renderStylesAndRules(bs);
  renderDictAndSnippets(bs);
  renderSettings(bs);
}

const VIEW_TITLES: Record<string, string> = {
  home: 'Home',
  notes: 'Meetings & Notes',
  history: 'History',
  styles: 'Styles & Rules',
  dict: 'Dictionary',
  snips: 'Snippets',
  settings: 'Settings',
};

function switchView(viewId: string): void {
  document.querySelectorAll('#nav button').forEach((btn) => {
    btn.setAttribute('aria-current', String((btn as HTMLElement).dataset.v === viewId));
  });
  document.querySelectorAll('.view').forEach((sec) => {
    sec.classList.toggle('on', sec.id === `v-${viewId}`);
  });
  const titleEl = document.getElementById('tbViewTitle');
  if (titleEl) {
    titleEl.textContent = VIEW_TITLES[viewId] ?? 'Oto';
  }
  const pane = document.getElementById('mainPane');
  pane?.classList.toggle('home-active', viewId === 'home');
  pane?.classList.toggle('notes-active', viewId === 'notes');
}

async function saveConfigPatch(patch: Partial<AppConfig>): Promise<void> {
  if (!state) return;
  const next: AppConfig = { ...state.persisted.config, ...patch };
  const bs = await invoke<BootstrapState>('update_config', { config: next });
  renderAll(bs);
}

function wireEvents(): void {
  $('#brandName').textContent = BRAND.appName;
  document.title = BRAND.appName;

  const MAXIMIZE_ICON_SVG =
    '<svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true"><rect x="1.75" y="1.75" width="8.5" height="8.5" rx="0.75" stroke="currentColor" stroke-width="1.2" /></svg>';
  const RESTORE_ICON_SVG =
    '<svg viewBox="0 0 12 12" width="12" height="12" fill="none" aria-hidden="true"><rect x="1.75" y="3.5" width="6.75" height="6.75" rx="0.6" stroke="currentColor" stroke-width="1.2" /><path d="M3.75 3.5V2.35a0.6 0.6 0 0 1 0.6-0.6h5.3a0.6 0.6 0 0 1 0.6 0.6v5.3a0.6 0.6 0 0 1-0.6 0.6H8.5" stroke="currentColor" stroke-width="1.2" /></svg>';

  const appWin = getCurrentWindow();
  const maxBtn = $('#winMaxBtn');
  const syncMaxGlyph = async () => {
    try {
      const isMax = await appWin.isMaximized();
      maxBtn.innerHTML = isMax ? RESTORE_ICON_SVG : MAXIMIZE_ICON_SVG;
      maxBtn.title = isMax ? 'Restore' : 'Maximize';
      maxBtn.setAttribute('aria-label', isMax ? 'Restore' : 'Maximize');
    } catch {
      // Ignore on unsupported platforms
    }
  };
  void syncMaxGlyph();
  void appWin.onResized(() => {
    void syncMaxGlyph();
  });

  $('#winMinBtn').onclick = () => {
    void appWin.minimize();
  };
  maxBtn.onclick = async () => {
    await appWin.toggleMaximize();
    await syncMaxGlyph();
  };
  $('#winCloseBtn').onclick = () => {
    void appWin.hide();
  };
  document.querySelector('.titlebar')?.addEventListener('dblclick', (e) => {
    if ((e.target as HTMLElement).closest('button')) return;
    void appWin.toggleMaximize();
  });

  $('#nav').addEventListener('click', (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-v]');
    if (btn?.dataset.v) switchView(btn.dataset.v);
  });

  $('#settingsTabs').addEventListener('click', (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('button[data-set-tab]');
    const tab = btn?.dataset.setTab as SettingsTabId | undefined;
    if (tab) switchSettingsTab(tab);
  });

  $('#toggleAllProvidersBtn').onclick = () => {
    showAllEnginePanels = !showAllEnginePanels;
    if (state) {
      syncEnginePanels(state.persisted.config.stt_provider, state.persisted.config.llm_provider);
    }
  };

  $('#goNotesBtn').onclick = () => switchView('notes');
  $('#goFullHistoryBtn').onclick = () => switchView('history');

  $('#talkBtn').onclick = async () => {
    if (currentPhase === 'processing') return;
    if (currentPhase === 'recording') {
      await invoke('stop_manual_recording');
    } else {
      await invoke('start_manual_recording');
    }
  };

  const toggleMeetingRecording = async () => {
    if (currentPhase === 'processing') return;
    if (currentPhase === 'recording') {
      await invoke('stop_manual_recording');
    } else {
      await invoke('start_meeting_recording');
    }
  };
  $('#notesMeetingBtn').onclick = toggleMeetingRecording;

  $('#notesSearch').addEventListener('input', () => {
    if (state) renderHistory(state);
  });

  $('#notesFilters').addEventListener('click', (e) => {
    const btn = (e.target as HTMLElement).closest<HTMLButtonElement>('[data-notes-filter]');
    const nextFilter = btn?.dataset.notesFilter as 'all' | 'meetings' | 'notes' | 'pinned' | 'archived' | undefined;
    if (!nextFilter) return;
    notesFilter = nextFilter;
    document.querySelectorAll('#notesFilters [data-notes-filter]').forEach((b) => {
      b.setAttribute('aria-pressed', String((b as HTMLElement).dataset.notesFilter === notesFilter));
    });
    if (state) renderHistory(state);
  });

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && currentPhase === 'recording') {
      void invoke('cancel_recording');
    }
  });

  $('#histSearch').addEventListener('input', () => {
    if (state) renderHistory(state);
  });

  $('#pinFilterBtn').onclick = () => {
    pinnedOnlyFilter = !pinnedOnlyFilter;
    $('#pinFilterBtn').setAttribute('aria-pressed', String(pinnedOnlyFilter));
    if (state) renderHistory(state);
  };

  $('#exportHistMdBtn').onclick = async () => {
    const target = await save({
      defaultPath: 'oto-history.md',
      filters: [{ name: 'Markdown', extensions: ['md'] }],
    });
    if (target) {
      await invoke('export_history_file', { path: target, format: 'md', entryId: null });
    }
  };

  $('#exportHistTxtBtn').onclick = async () => {
    const target = await save({
      defaultPath: 'oto-history.txt',
      filters: [{ name: 'Text', extensions: ['txt'] }],
    });
    if (target) {
      await invoke('export_history_file', { path: target, format: 'txt', entryId: null });
    }
  };

  $('#clearHistBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('clear_history');
    renderAll(bs);
  };

  $('#undoLastBtn').onclick = async () => {
    $('#liveTxt').textContent = 'Click into your target app — sending Ctrl+Z in 3 seconds…';
    await invoke('trigger_undo_paste', { delayMs: 3000 });
  };

  $('#repasteLastBtn').onclick = async () => {
    const latest =
      state?.persisted.history.find((h) => !isNoteOrMeetingEntry(h)) ?? state?.persisted.history[0];
    if (!latest) return;
    $('#liveTxt').textContent = 'Click into your target app — re-pasting latest in 3 seconds…';
    await invoke('repaste_text', { text: latest.output, delayMs: 3000 });
  };

  document.addEventListener('click', async (e) => {
    const target = e.target as HTMLElement;

    const themeBtn = target.closest<HTMLElement>('[data-pick-theme]');
    if (themeBtn?.dataset.pickTheme) {
      await saveConfigPatch({ theme: themeBtn.dataset.pickTheme });
      return;
    }

    const modeBtn = target.closest<HTMLElement>('[data-pick-mode]');
    if (modeBtn?.dataset.pickMode) {
      await saveConfigPatch({
        mode: modeBtn.dataset.pickMode as StyleMode,
        active_custom_style_id: null,
      });
      return;
    }

    const customBtn = target.closest<HTMLElement>('[data-pick-custom]');
    if (customBtn?.dataset.pickCustom) {
      await saveConfigPatch({
        mode: 'custom',
        active_custom_style_id: customBtn.dataset.pickCustom,
      });
      return;
    }

    const selectNoteBtn = target.closest<HTMLElement>('[data-select-note-id]');
    if (selectNoteBtn?.dataset.selectNoteId && state) {
      selectedNoteId = selectNoteBtn.dataset.selectNoteId;
      noteReaderTab = 'notes';
      renderHistory(state);
      return;
    }

    const noteTabBtn = target.closest<HTMLElement>('[data-note-tab]');
    if (noteTabBtn?.dataset.noteTab && state) {
      noteReaderTab = noteTabBtn.dataset.noteTab === 'transcript' ? 'transcript' : 'notes';
      renderHistory(state);
      return;
    }

    const archiveBtn = target.closest<HTMLButtonElement>('[data-archive-id]');
    if (archiveBtn?.dataset.archiveId) {
      const id = archiveBtn.dataset.archiveId;
      try {
        const bs = await invoke<BootstrapState>('toggle_archive_history_item', { id });
        renderAll(bs);
      } catch (err) {
        $('#dropAudioStatus').style.color = 'var(--danger)';
        $('#dropAudioStatus').textContent = String(err);
      }
      return;
    }

    const saveAudioBtn = target.closest<HTMLButtonElement>('[data-save-audio-id]');
    if (saveAudioBtn?.dataset.saveAudioId) {
      const id = saveAudioBtn.dataset.saveAudioId;
      const targetPath = await save({
        defaultPath: 'oto-meeting.wav',
        filters: [{ name: 'WAV Audio (.wav)', extensions: ['wav'] }],
      });
      if (targetPath) {
        try {
          await invoke('save_meeting_audio', { id, path: targetPath });
          $('#dropAudioStatus').style.color = 'var(--ok)';
          $('#dropAudioStatus').textContent = 'Saved meeting audio copy.';
        } catch (err) {
          $('#dropAudioStatus').style.color = 'var(--danger)';
          $('#dropAudioStatus').textContent = String(err);
        }
      }
      return;
    }

    const retranscribeBtn = target.closest<HTMLButtonElement>('[data-retranscribe-id]');
    if (retranscribeBtn?.dataset.retranscribeId) {
      const id = retranscribeBtn.dataset.retranscribeId;
      retranscribeBtn.disabled = true;
      retranscribeBtn.textContent = 'Transcribing…';
      $('#dropAudioStatus').style.color = 'var(--muted)';
      $('#dropAudioStatus').textContent = 'Re-transcribing saved meeting audio…';
      try {
        const bs = await invoke<BootstrapState>('retranscribe_meeting_item', { id });
        selectedNoteId = id;
        noteReaderTab = 'notes';
        renderAll(bs);
        $('#dropAudioStatus').style.color = 'var(--ok)';
        $('#dropAudioStatus').textContent = 'Meeting re-transcribed successfully.';
      } catch (err) {
        retranscribeBtn.disabled = false;
        retranscribeBtn.textContent = 'Re-transcribe';
        $('#dropAudioStatus').style.color = 'var(--danger)';
        $('#dropAudioStatus').textContent = String(err);
        $('#logsBox').textContent = `Meeting re-transcribe error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    const resummarizeBtn = target.closest<HTMLButtonElement>('[data-resummarize-id]');
    if (resummarizeBtn?.dataset.resummarizeId) {
      const id = resummarizeBtn.dataset.resummarizeId;
      resummarizeBtn.disabled = true;
      resummarizeBtn.textContent = 'Summarizing…';
      try {
        const bs = await invoke<BootstrapState>('resummarize_meeting_item', { id });
        selectedNoteId = id;
        noteReaderTab = 'notes';
        renderAll(bs);
      } catch (err) {
        resummarizeBtn.disabled = false;
        resummarizeBtn.textContent = 'Re-summarize';
        $('#dropAudioStatus').style.color = 'var(--danger)';
        $('#dropAudioStatus').textContent = String(err);
        $('#logsBox').textContent = `Meeting summarize error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    const copyNoteBtn = target.closest<HTMLButtonElement>('[data-copy-note-id]');
    if (copyNoteBtn?.dataset.copyNoteId && state) {
      const entry = state.persisted.history.find((h) => h.id === copyNoteBtn.dataset.copyNoteId);
      if (entry) {
        const text = noteReaderTab === 'transcript' ? entry.raw : entry.output;
        await navigator.clipboard.writeText(text);
        copyNoteBtn.textContent = 'Copied';
        setTimeout(() => {
          copyNoteBtn.textContent = 'Copy';
        }, 1200);
      }
      return;
    }

    const expandBtn = target.closest<HTMLElement>('[data-expand-id]');
    if (expandBtn?.dataset.expandId && state) {
      const id = expandBtn.dataset.expandId;
      if (expandedEntryIds.has(id)) expandedEntryIds.delete(id);
      else expandedEntryIds.add(id);
      renderHistory(state);
      return;
    }

    const pinBtn = target.closest<HTMLElement>('[data-pin-id]');
    if (pinBtn?.dataset.pinId) {
      const bs = await invoke<BootstrapState>('toggle_pin_history_item', { id: pinBtn.dataset.pinId });
      renderAll(bs);
      return;
    }

    const diffBtn = target.closest<HTMLElement>('[data-diff-id]');
    if (diffBtn?.dataset.diffId && state) {
      const id = diffBtn.dataset.diffId;
      if (expandedDiffIds.has(id)) expandedDiffIds.delete(id);
      else expandedDiffIds.add(id);
      renderHistory(state);
      return;
    }

    const dictSuggBtn = target.closest<HTMLButtonElement>('[data-dict-add-from]');
    if (dictSuggBtn?.dataset.dictAddFrom && dictSuggBtn.dataset.dictAddTo) {
      const bs = await invoke<BootstrapState>('add_dictionary_entry', {
        from: dictSuggBtn.dataset.dictAddFrom,
        to: dictSuggBtn.dataset.dictAddTo,
      });
      renderAll(bs);
      return;
    }

    const repolishPasteBtn = target.closest<HTMLButtonElement>('[data-repolish-paste-id]');
    if (repolishPasteBtn?.dataset.repolishPasteId) {
      const id = repolishPasteBtn.dataset.repolishPasteId;
      const sel =
        repolishPasteBtn.closest('.entry')?.querySelector<HTMLSelectElement>('select[data-repolish-id]') ??
        document.querySelector<HTMLSelectElement>(`select[data-repolish-id="${CSS.escape(id)}"]`);
      const parsed = parseStyleSelection(sel?.value ?? 'clean');
      repolishPasteBtn.textContent = 'Pasting in 3s…';
      repolishPasteBtn.disabled = true;
      try {
        const bs = await invoke<BootstrapState>('repolish_history_item', {
          id,
          mode: parsed.mode,
          customStyleId: parsed.custom_style_id,
          repasteDelayMs: 3000,
        });
        renderAll(bs);
      } catch (err) {
        repolishPasteBtn.disabled = false;
        repolishPasteBtn.textContent = 'Polish & Paste';
        $('#logsBox').textContent = `Re-polish error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    const exportSubBtn = target.closest<HTMLButtonElement>('[data-export-sub-id]');
    if (exportSubBtn?.dataset.exportSubId) {
      const entryId = exportSubBtn.dataset.exportSubId;
      const targetPath = await save({
        defaultPath: 'oto-transcript.srt',
        filters: [
          { name: 'SubRip Subtitles (.srt)', extensions: ['srt'] },
          { name: 'WebVTT Subtitles (.vtt)', extensions: ['vtt'] },
          { name: 'Markdown (.md)', extensions: ['md'] },
          { name: 'Plain Text (.txt)', extensions: ['txt'] },
        ],
      });
      if (targetPath) {
        const ext = targetPath.split('.').pop()?.toLowerCase() ?? 'txt';
        const fmt = ['srt', 'vtt', 'md', 'txt'].includes(ext) ? ext : 'txt';
        await invoke('export_history_file', { path: targetPath, format: fmt, entryId });
      }
      return;
    }

    const copyBtn = target.closest<HTMLButtonElement>('[data-copy-id]');
    if (copyBtn?.dataset.copyId && state) {
      const entry = state.persisted.history.find((h) => h.id === copyBtn.dataset.copyId);
      if (entry) {
        await navigator.clipboard.writeText(entry.output);
        copyBtn.textContent = 'Copied';
        setTimeout(() => {
          copyBtn.textContent = 'Copy';
        }, 1200);
      }
      return;
    }

    const repasteBtn = target.closest<HTMLButtonElement>('[data-repaste-id]');
    if (repasteBtn?.dataset.repasteId && state) {
      const entry = state.persisted.history.find((h) => h.id === repasteBtn.dataset.repasteId);
      if (entry) {
        repasteBtn.textContent = 'In 3s…';
        await invoke('repaste_text', { text: entry.output, delayMs: 3000 });
        setTimeout(() => {
          repasteBtn.textContent = 'Re-paste';
        }, 3000);
      }
      return;
    }

    const modelSelBtn = target.closest<HTMLElement>('[data-model-select]');
    if (modelSelBtn?.dataset.modelSelect) {
      await saveConfigPatch({ offline_model_id: modelSelBtn.dataset.modelSelect });
      return;
    }

    const modelDlBtn = target.closest<HTMLElement>('[data-model-dl]');
    if (modelDlBtn?.dataset.modelDl) {
      const id = modelDlBtn.dataset.modelDl;
      downloadingModels.set(id, 0);
      if (state) renderOfflineModels(state);
      try {
        const bs = await invoke<BootstrapState>('download_offline_model', { modelId: id });
        downloadingModels.delete(id);
        await saveConfigPatch({ offline_model_id: id });
        renderAll(bs);
      } catch (err) {
        downloadingModels.delete(id);
        if (state) renderOfflineModels(state);
        $('#logsBox').textContent = `Model download error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    const modelDelBtn = target.closest<HTMLElement>('[data-model-del]');
    if (modelDelBtn?.dataset.modelDel) {
      const bs = await invoke<BootstrapState>('delete_offline_model', { modelId: modelDelBtn.dataset.modelDel });
      renderAll(bs);
      return;
    }

    const delHist = target.closest<HTMLElement>('[data-del-id]');
    if (delHist?.dataset.delId) {
      const bs = await invoke<BootstrapState>('delete_history_item', { id: delHist.dataset.delId });
      renderAll(bs);
      return;
    }

    const delRule = target.closest<HTMLElement>('[data-rule-del]');
    if (delRule?.dataset.ruleDel !== undefined && state) {
      const rules = [...state.persisted.app_rules];
      rules.splice(Number(delRule.dataset.ruleDel), 1);
      const bs = await invoke<BootstrapState>('save_app_rules', { appRules: rules });
      renderAll(bs);
      return;
    }

    const delCs = target.closest<HTMLElement>('[data-cs-del]');
    if (delCs?.dataset.csDel !== undefined && state) {
      const list = [...(state.persisted.custom_styles ?? [])];
      list.splice(Number(delCs.dataset.csDel), 1);
      const bs = await invoke<BootstrapState>('save_custom_styles', { customStyles: list });
      renderAll(bs);
      return;
    }

    const delDict = target.closest<HTMLElement>('[data-dict-del]');
    if (delDict?.dataset.dictDel !== undefined && state) {
      const dict = [...state.persisted.dictionary];
      dict.splice(Number(delDict.dataset.dictDel), 1);
      const bs = await invoke<BootstrapState>('save_dictionary', { dictionary: dict });
      renderAll(bs);
      return;
    }

    const delSnip = target.closest<HTMLElement>('[data-snip-del]');
    if (delSnip?.dataset.snipDel !== undefined && state) {
      const snips = [...state.persisted.snippets];
      snips.splice(Number(delSnip.dataset.snipDel), 1);
      const bs = await invoke<BootstrapState>('save_snippets', { snippets: snips });
      renderAll(bs);
    }
  });

  document.addEventListener('change', async (e) => {
    const el = e.target as HTMLInputElement | HTMLSelectElement;
    if (!state) return;

    if (el.dataset.repolishId) {
      const id = el.dataset.repolishId;
      const parsed = parseStyleSelection(el.value);
      el.disabled = true;
      try {
        const bs = await invoke<BootstrapState>('repolish_history_item', {
          id,
          mode: parsed.mode,
          customStyleId: parsed.custom_style_id,
          repasteDelayMs: null,
        });
        renderAll(bs);
      } catch (err) {
        el.disabled = false;
        $('#logsBox').textContent = `Re-polish error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    if (el.dataset.cycleToggle) {
      const modeId = el.dataset.cycleToggle;
      const included = (el as HTMLInputElement).checked;
      const cur = new Set(state.persisted.config.excluded_cycle_styles ?? []);
      if (included) cur.delete(modeId);
      else cur.add(modeId);
      await saveConfigPatch({ excluded_cycle_styles: Array.from(cur) });
      return;
    }

    if (el.dataset.csIdx !== undefined && el.dataset.csField) {
      const idx = Number(el.dataset.csIdx);
      const field = el.dataset.csField;
      const list = (state.persisted.custom_styles ?? []).map((c) => ({ ...c }));
      if (field === 'in_cycle') list[idx].in_cycle = (el as HTMLInputElement).checked;
      else if (field === 'name') list[idx].name = el.value;
      else if (field === 'instructions') list[idx].instructions = el.value;
      const bs = await invoke<BootstrapState>('save_custom_styles', { customStyles: list });
      renderAll(bs);
      return;
    }

    if (el.dataset.ruleIdx !== undefined && el.dataset.ruleField) {
      const idx = Number(el.dataset.ruleIdx);
      const field = el.dataset.ruleField;
      const rules = state.persisted.app_rules.map((r) => ({ ...r }));
      if (field === 'enabled') rules[idx].enabled = (el as HTMLInputElement).checked;
      else if (field === 'name') rules[idx].name = el.value;
      else if (field === 'match_pattern') rules[idx].match_pattern = el.value;
      else if (field === 'mode') {
        const parsed = parseStyleSelection(el.value);
        rules[idx].mode = parsed.mode;
        rules[idx].custom_style_id = parsed.custom_style_id;
      }
      const bs = await invoke<BootstrapState>('save_app_rules', { appRules: rules });
      renderAll(bs);
      return;
    }

    if (el.dataset.dictIdx !== undefined && el.dataset.dictField) {
      const idx = Number(el.dataset.dictIdx);
      const dict = state.persisted.dictionary.map((d) => ({ ...d }));
      if (el.dataset.dictField === 'from') dict[idx].from = el.value;
      else dict[idx].to = el.value;
      const bs = await invoke<BootstrapState>('save_dictionary', { dictionary: dict });
      renderAll(bs);
      return;
    }

    if (el.dataset.snipIdx !== undefined && el.dataset.snipField) {
      const idx = Number(el.dataset.snipIdx);
      const snips = state.persisted.snippets.map((s) => ({ ...s }));
      if (el.dataset.snipField === 'trigger') snips[idx].trigger = el.value;
      else snips[idx].text = el.value;
      const bs = await invoke<BootstrapState>('save_snippets', { snippets: snips });
      renderAll(bs);
    }
  });

  $('#customStyleForm').onsubmit = async (e) => {
    e.preventDefault();
    if (!state) return;
    const name = $<HTMLInputElement>('#csName').value.trim();
    const instructions = $<HTMLInputElement>('#csInstr').value.trim();
    const in_cycle = $<HTMLInputElement>('#csInCycle').checked;
    if (!name || !instructions) return;
    const list = [
      { id: crypto.randomUUID(), name, instructions, in_cycle },
      ...(state.persisted.custom_styles ?? []),
    ];
    $<HTMLInputElement>('#csName').value = '';
    $<HTMLInputElement>('#csInstr').value = '';
    const bs = await invoke<BootstrapState>('save_custom_styles', { customStyles: list });
    renderAll(bs);
  };

  $('#ruleForm').onsubmit = async (e) => {
    e.preventDefault();
    if (!state) return;
    const name = $<HTMLInputElement>('#ruleName').value.trim();
    const match_pattern = $<HTMLInputElement>('#rulePat').value.trim();
    const parsed = parseStyleSelection($<HTMLSelectElement>('#ruleMode').value);
    if (!name || !match_pattern) return;
    const rules = [
      {
        id: crypto.randomUUID(),
        name,
        match_pattern,
        mode: parsed.mode,
        custom_style_id: parsed.custom_style_id,
        enabled: true,
      },
      ...state.persisted.app_rules,
    ];
    $<HTMLInputElement>('#ruleName').value = '';
    $<HTMLInputElement>('#rulePat').value = '';
    const bs = await invoke<BootstrapState>('save_app_rules', { appRules: rules });
    renderAll(bs);
  };

  $('#dictForm').onsubmit = async (e) => {
    e.preventDefault();
    if (!state) return;
    const from = $<HTMLInputElement>('#dictFrom').value.trim();
    const to = $<HTMLInputElement>('#dictTo').value.trim();
    if (!from || !to) return;
    const dict = [{ from, to }, ...state.persisted.dictionary];
    $<HTMLInputElement>('#dictFrom').value = '';
    $<HTMLInputElement>('#dictTo').value = '';
    const bs = await invoke<BootstrapState>('save_dictionary', { dictionary: dict });
    renderAll(bs);
  };

  $('#snipForm').onsubmit = async (e) => {
    e.preventDefault();
    if (!state) return;
    const trigger = $<HTMLInputElement>('#snipTrig').value.trim();
    const text = $<HTMLInputElement>('#snipText').value;
    if (!trigger || !text) return;
    const snips = [{ trigger, text }, ...state.persisted.snippets];
    $<HTMLInputElement>('#snipTrig').value = '';
    $<HTMLInputElement>('#snipText').value = '';
    const bs = await invoke<BootstrapState>('save_snippets', { snippets: snips });
    renderAll(bs);
  };

  $('#customTxt').onchange = () => saveConfigPatch({ custom_instructions: $<HTMLTextAreaElement>('#customTxt').value });
  $('#wakeInput').onchange = () => saveConfigPatch({ wake_name: $<HTMLInputElement>('#wakeInput').value.trim() || BRAND.defaultWakeName });

  $('#sttProvider').onchange = () => saveConfigPatch({ stt_provider: $<HTMLSelectElement>('#sttProvider').value as SttProvider });
  $('#llmProvider').onchange = () => saveConfigPatch({ llm_provider: $<HTMLSelectElement>('#llmProvider').value as LlmProvider });
  $('#langSel').onchange = () => saveConfigPatch({ language: $<HTMLSelectElement>('#langSel').value });
  $('#translateSel').onchange = () => saveConfigPatch({ translate_to: $<HTMLSelectElement>('#translateSel').value });
  $('#themeSel').onchange = () => saveConfigPatch({ theme: $<HTMLSelectElement>('#themeSel').value });

  $('#groqLlmModel').onchange = () => saveConfigPatch({ groq_llm_model: $<HTMLInputElement>('#groqLlmModel').value.trim() });
  $('#groqCmdModel').onchange = () => saveConfigPatch({ groq_command_model: $<HTMLInputElement>('#groqCmdModel').value.trim() });
  $('#openaiSttModel').onchange = () => saveConfigPatch({ openai_stt_model: $<HTMLInputElement>('#openaiSttModel').value.trim() });
  $('#openaiLlmModel').onchange = () => saveConfigPatch({ openai_llm_model: $<HTMLInputElement>('#openaiLlmModel').value.trim() });
  $('#geminiSttModel').onchange = () => saveConfigPatch({ gemini_stt_model: $<HTMLInputElement>('#geminiSttModel').value.trim() });
  $('#geminiLlmModel').onchange = () => saveConfigPatch({ gemini_llm_model: $<HTMLInputElement>('#geminiLlmModel').value.trim() });
  $('#openrouterSttModel').onchange = () => saveConfigPatch({ openrouter_stt_model: $<HTMLInputElement>('#openrouterSttModel').value.trim() });
  $('#openrouterLlmModel').onchange = () => saveConfigPatch({ openrouter_llm_model: $<HTMLInputElement>('#openrouterLlmModel').value.trim() });
  $('#openrouterCmdModel').onchange = () => saveConfigPatch({ openrouter_command_model: $<HTMLInputElement>('#openrouterCmdModel').value.trim() });
  $('#localLlmBaseUrl').onchange = () => saveConfigPatch({ local_llm_base_url: $<HTMLInputElement>('#localLlmBaseUrl').value.trim() });
  $('#localLlmModel').onchange = () => saveConfigPatch({ local_llm_model: $<HTMLInputElement>('#localLlmModel').value.trim() });
  $('#testLocalLlmBtn').onclick = async () => {
    const baseUrl = $<HTMLInputElement>('#localLlmBaseUrl').value.trim();
    await saveConfigPatch({ local_llm_base_url: baseUrl });
    const statusEl = $('#localLlmStatus');
    statusEl.style.color = 'var(--muted)';
    statusEl.textContent = 'Connecting to local endpoint…';
    try {
      const models = await invoke<string[]>('test_local_llm', { baseUrl });
      const dl = $<HTMLDataListElement>('#localLlmModelList');
      dl.innerHTML = models.map((m) => `<option value="${esc(m)}"></option>`).join('');
      if (models.length && !$<HTMLInputElement>('#localLlmModel').value.trim()) {
        $<HTMLInputElement>('#localLlmModel').value = models[0];
        await saveConfigPatch({ local_llm_model: models[0] });
      }
      statusEl.style.color = 'var(--ok)';
      statusEl.textContent = models.length
        ? `Connected — found ${models.length} model(s): ${models.slice(0, 5).join(', ')}`
        : 'Connected, but no models reported.';
    } catch (err) {
      statusEl.style.color = 'var(--danger)';
      statusEl.textContent = String(err);
    }
  };
  $('#localExe').onchange = () => saveConfigPatch({ local_whisper_exe: $<HTMLInputElement>('#localExe').value.trim() });
  $('#localArgs').onchange = () => {
    const raw = $<HTMLInputElement>('#localArgs').value.trim();
    const args = raw ? raw.split(/\s+/) : [];
    void saveConfigPatch({ local_whisper_args: args });
  };

  const setKeyFeedback = (msg: string, isErr = false) => {
    const fb = $('#keyFeedback');
    fb.textContent = msg;
    fb.style.color = isErr ? 'var(--danger)' : 'var(--ok)';
  };

  const wireKeyControls = (
    provider: 'groq_api_key' | 'open_ai_api_key' | 'gemini_api_key' | 'openrouter_api_key',
    inputSel: string,
    saveSel: string,
    testSel: string,
    clearSel: string
  ) => {
    $(saveSel).onclick = async () => {
      const input = $<HTMLInputElement>(inputSel);
      const val = input.value.trim();
      if (!val) return;
      try {
        const res = await invoke<SaveKeyResponse>('set_api_key', { provider, value: val });
        input.value = '';
        if (res.warning) {
          setKeyFeedback(`Saved, but heads up: ${res.warning}`, true);
        } else {
          setKeyFeedback('API key saved securely in Windows Credential Manager.');
        }
      } catch (err) {
        setKeyFeedback(`Failed to save key: ${String(err)}`, true);
      }
    };
    $(testSel).onclick = async () => {
      setKeyFeedback('Testing key…');
      try {
        const msg = await invoke<string>('test_api_key', { provider });
        setKeyFeedback(`✓ ${msg}`);
      } catch (err) {
        setKeyFeedback(`✗ ${String(err)}`, true);
      }
    };
    $(clearSel).onclick = async () => {
      try {
        await invoke('clear_api_key', { provider });
        setKeyFeedback('Key removed from Windows Credential Manager.');
      } catch (err) {
        setKeyFeedback(`Failed to clear key: ${String(err)}`, true);
      }
    };
  };
  wireKeyControls('groq_api_key', '#keyGroqInput', '#saveGroqKey', '#testGroqKey', '#clearGroqKey');
  wireKeyControls('open_ai_api_key', '#keyOpenaiInput', '#saveOpenaiKey', '#testOpenaiKey', '#clearOpenaiKey');
  wireKeyControls('gemini_api_key', '#keyGeminiInput', '#saveGeminiKey', '#testGeminiKey', '#clearGeminiKey');
  wireKeyControls('openrouter_api_key', '#keyOpenrouterInput', '#saveOpenrouterKey', '#testOpenrouterKey', '#clearOpenrouterKey');

  $('#micSel').onchange = () => saveConfigPatch({ mic_name: $<HTMLSelectElement>('#micSel').value || null });
  $('#updateRepoInput').onchange = () => saveConfigPatch({ update_repo: $<HTMLInputElement>('#updateRepoInput').value.trim() });
  $('#checkUpdatesBtn').onclick = async () => {
    const statusEl = $('#updateStatusLbl');
    const actionRow = $('#updateActionRow');
    actionRow.style.display = 'none';
    actionRow.innerHTML = '';
    const repo = $<HTMLInputElement>('#updateRepoInput').value.trim();
    if (state && repo !== state.persisted.config.update_repo) {
      await saveConfigPatch({ update_repo: repo });
    }
    statusEl.style.color = 'var(--muted)';
    statusEl.textContent = 'Checking GitHub Releases…';
    try {
      const res = await invoke<UpdateCheckResult>('check_for_updates');
      if (!res.configured) {
        statusEl.textContent = res.notes ?? 'Enter owner/repo above to check GitHub Releases.';
      } else if (res.updateAvailable && res.latestVersion) {
        statusEl.style.color = 'var(--ok)';
        statusEl.textContent = `Update available: v${res.latestVersion} (installed v${res.currentVersion})`;
        if (res.releaseUrl && res.releaseUrl.startsWith('https://github.com/')) {
          const link = document.createElement('a');
          link.href = res.releaseUrl;
          link.target = '_blank';
          link.rel = 'noopener noreferrer';
          link.textContent = ' — Open release page';
          link.style.color = 'var(--accent)';
          statusEl.appendChild(link);
        }
        if (res.installerUrl && res.installerName) {
          actionRow.style.display = 'flex';
          const installBtn = document.createElement('button');
          installBtn.type = 'button';
          installBtn.className = 'primary';
          installBtn.textContent = `Download & Install v${res.latestVersion}`;
          installBtn.onclick = async () => {
            installBtn.disabled = true;
            statusEl.style.color = 'var(--muted)';
            statusEl.textContent = 'Starting download…';
            try {
              await invoke('download_and_install_update', {
                installerUrl: res.installerUrl,
                installerName: res.installerName,
                checksumsUrl: res.checksumsUrl,
              });
            } catch (err) {
              installBtn.disabled = false;
              statusEl.style.color = 'var(--danger)';
              statusEl.textContent = String(err);
            }
          };
          actionRow.appendChild(installBtn);
        }
      } else {
        statusEl.style.color = 'var(--ok)';
        statusEl.textContent = `You are up to date (v${res.currentVersion}).`;
      }
    } catch (err) {
      statusEl.style.color = 'var(--danger)';
      statusEl.textContent = String(err);
    }
  };
  $('#chkHandsFree').onchange = () => saveConfigPatch({ hands_free: $<HTMLInputElement>('#chkHandsFree').checked });
  $('#chkAutoPaste').onchange = () => saveConfigPatch({ auto_paste: $<HTMLInputElement>('#chkAutoPaste').checked });
  $('#chkRestoreClip').onchange = () => saveConfigPatch({ restore_clipboard: $<HTMLInputElement>('#chkRestoreClip').checked });
  $('#chkTrimSilence').onchange = () => saveConfigPatch({ trim_silence: $<HTMLInputElement>('#chkTrimSilence').checked });
  $('#chkNoiseGate').onchange = () => saveConfigPatch({ noise_gate: $<HTMLInputElement>('#chkNoiseGate').checked });
  $('#chkAutoGain').onchange = () => saveConfigPatch({ auto_gain: $<HTMLInputElement>('#chkAutoGain').checked });
  $('#chkAutoPauseMedia').onchange = () => saveConfigPatch({ auto_pause_media: $<HTMLInputElement>('#chkAutoPauseMedia').checked });
  $('#chkContextAware').onchange = () => saveConfigPatch({ context_aware_cleanup: $<HTMLInputElement>('#chkContextAware').checked });
  $('#chkClipboardContext').onchange = () => saveConfigPatch({ include_clipboard_context: $<HTMLInputElement>('#chkClipboardContext').checked });
  $('#chkSoundCues').onchange = () => saveConfigPatch({ sound_cues: $<HTMLInputElement>('#chkSoundCues').checked });
  $('#chkAutoApp').onchange = () => saveConfigPatch({ auto_app_styles: $<HTMLInputElement>('#chkAutoApp').checked });
  $('#vadThresholdRange').oninput = () => {
    $('#vadThresholdLbl').textContent = Number($<HTMLInputElement>('#vadThresholdRange').value).toFixed(3);
  };
  $('#vadThresholdRange').onchange = () =>
    saveConfigPatch({ vad_threshold: Number($<HTMLInputElement>('#vadThresholdRange').value) });
  $('#pillDragBtn').onclick = async () => {
    pillDragActive = !pillDragActive;
    $('#pillDragBtn').textContent = pillDragActive ? 'Lock pill position' : 'Reposition pill';
    $('#pillDragBtn').classList.toggle('primary', pillDragActive);
    await invoke('set_pill_drag_mode', { enabled: pillDragActive });
  };
  $('#pillResetPosBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('reset_pill_position');
    renderAll(bs);
  };
  $('#chkAutostart').onchange = async () => {
    const enabled = $<HTMLInputElement>('#chkAutostart').checked;
    const bs = await invoke<BootstrapState>('set_autostart', { enabled });
    renderAll(bs);
  };

  $('#refreshMicsBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('get_bootstrap_state');
    renderAll(bs);
  };

  $('#testPasteBtn').onclick = async () => {
    $('#liveTxt').textContent = 'Click into another app — test pasting in 3 seconds…';
    await invoke('test_paste');
  };

  $('#exportBackupBtn').onclick = async () => {
    const target = await save({
      defaultPath: 'oto-backup.json',
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (target) {
      await invoke('export_backup', { path: target });
    }
  };

  $('#importBackupBtn').onclick = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'JSON', extensions: ['json'] }],
    });
    if (typeof selected === 'string') {
      const bs = await invoke<BootstrapState>('import_backup', { path: selected });
      renderAll(bs);
    }
  };

  // Audio file Drop-to-Notes multi-file import + drag-and-drop
  const dropAudioModeSel = $<HTMLSelectElement>('#dropAudioModeSel');

  const importAudioFiles = async (paths: string[]) => {
    const statusEl = $('#dropAudioStatus');
    const importBtn = $<HTMLButtonElement>('#importAudioBtn');
    const parsed = parseStyleSelection(dropAudioModeSel.value || 'notes');
    statusEl.textContent = `Decoding and transcribing ${paths.length} file${paths.length === 1 ? '' : 's'}…`;
    statusEl.style.color = 'var(--muted)';
    importBtn.disabled = true;
    try {
      const entries = await invoke<HistoryEntry[]>('transcribe_audio_files', {
        paths,
        mode: parsed.mode,
        customStyleId: parsed.custom_style_id,
      });
      const last = entries[entries.length - 1];
      const totalWords = entries.reduce((acc, e) => acc + e.words, 0);
      statusEl.style.color = 'var(--ok)';
      statusEl.textContent = `Transcribed ${entries.length} file${entries.length === 1 ? '' : 's'} (${totalWords} words).`;
      if (last) {
        selectedNoteId = last.id;
        noteReaderTab = 'notes';
        if (state) renderHistory(state);
        $('#liveTxt').textContent =
          last.output.length > 220
            ? `${last.output.slice(0, 220)}… (see Meetings & Notes)`
            : last.output;
      }
    } catch (err) {
      statusEl.style.color = 'var(--danger)';
      statusEl.textContent = String(err);
    } finally {
      importBtn.disabled = false;
    }
  };

  $('#importAudioBtn').onclick = async () => {
    const selected = await open({
      multiple: true,
      filters: [{ name: 'Audio files', extensions: ['wav', 'mp3', 'm4a', 'ogg', 'flac'] }],
    });
    if (Array.isArray(selected) && selected.length) {
      await importAudioFiles(selected);
    } else if (typeof selected === 'string') {
      await importAudioFiles([selected]);
    }
  };

  const dropOverlay = $('#dropOverlay');
  void appWin.onDragDropEvent((event) => {
    if (event.payload.type === 'enter' || event.payload.type === 'over') {
      dropOverlay.classList.add('on');
    } else if (event.payload.type === 'leave') {
      dropOverlay.classList.remove('on');
    } else if (event.payload.type === 'drop') {
      dropOverlay.classList.remove('on');
      const files = event.payload.paths.filter((p) => /\.(wav|mp3|m4a|ogg|flac)$/i.test(p));
      if (files.length) {
        switchView('notes');
        void importAudioFiles(files);
      } else {
        $('#dropAudioStatus').style.color = 'var(--danger)';
        $('#dropAudioStatus').textContent = 'Unsupported file type. Drop .wav, .mp3, .m4a, .ogg, or .flac.';
      }
    }
  });

  // Key capture with OS hook temporarily paused so bound keys don't trigger recording.
  const isMod = (code: string) => /^(Control|Alt|Shift|Meta)(Left|Right)$/.test(code);
  const startKeyCapture = async (
    btn: HTMLElement,
    fallbackText: () => string,
    onCommit: (keys: string[]) => Promise<void>
  ) => {
    const captured = new Set<string>();
    let finished = false;
    btn.textContent = 'Press key or combo now (Esc to cancel)…';
    await invoke('pause_hotkey_listener', { paused: true });

    const cleanup = async (commit: boolean) => {
      if (finished) return;
      finished = true;
      window.removeEventListener('keydown', onDown, true);
      window.removeEventListener('keyup', onUp, true);
      await invoke('pause_hotkey_listener', { paused: false });
      if (commit && captured.size > 0) {
        await onCommit(Array.from(captured).slice(0, 3));
      } else {
        btn.textContent = fallbackText();
      }
    };

    const onDown = (ev: KeyboardEvent) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (ev.repeat) return;
      if (ev.code === 'Escape') {
        captured.clear();
        void cleanup(false);
        return;
      }
      captured.add(ev.code);
      btn.textContent = Array.from(captured).map(keyDisplayName).join(' + ');
      if (!isMod(ev.code)) {
        setTimeout(() => void cleanup(true), 120);
      }
    };

    const onUp = (ev: KeyboardEvent) => {
      ev.preventDefault();
      ev.stopPropagation();
      if (captured.size > 0 && Array.from(captured).every(isMod)) {
        void cleanup(true);
      }
    };

    window.addEventListener('keydown', onDown, true);
    window.addEventListener('keyup', onUp, true);
  };

  $('#keyCaptureBtn').onclick = () =>
    startKeyCapture(
      $('#keyCaptureBtn'),
      () => state?.persisted.config.hold_keys.map(keyDisplayName).join(' + ') ?? 'Left Ctrl + Left Alt',
      async (keys) => {
        try {
          const bs = await invoke<BootstrapState>('set_talk_keys', { keys });
          renderAll(bs);
        } catch (err) {
          $('#logsBox').textContent = `Talk shortcut error: ${String(err)}\n` + $('#logsBox').textContent;
          $('#keyCaptureBtn').textContent =
            state?.persisted.config.hold_keys.map(keyDisplayName).join(' + ') ?? 'Left Ctrl + Left Alt';
        }
      }
    );

  $('#styleKeyCaptureBtn').onclick = () =>
    startKeyCapture(
      $('#styleKeyCaptureBtn'),
      () =>
        state?.persisted.config.style_cycle_keys.length
          ? state.persisted.config.style_cycle_keys.map(keyDisplayName).join(' + ')
          : 'Disabled',
      async (keys) => {
        try {
          const bs = await invoke<BootstrapState>('set_style_cycle_keys', { keys });
          renderAll(bs);
        } catch (err) {
          $('#logsBox').textContent = `Quick-style shortcut error: ${String(err)}\n` + $('#logsBox').textContent;
          $('#styleKeyCaptureBtn').textContent =
            state?.persisted.config.style_cycle_keys.length
              ? state.persisted.config.style_cycle_keys.map(keyDisplayName).join(' + ')
              : 'Disabled';
        }
      }
    );

  $('#clearStyleKeyBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('set_style_cycle_keys', { keys: [] });
    renderAll(bs);
  };

  $('#undoKeyCaptureBtn').onclick = () =>
    startKeyCapture(
      $('#undoKeyCaptureBtn'),
      () =>
        state?.persisted.config.undo_paste_keys?.length
          ? state.persisted.config.undo_paste_keys.map(keyDisplayName).join(' + ')
          : 'Disabled',
      async (keys) => {
        try {
          const bs = await invoke<BootstrapState>('set_undo_paste_keys', { keys });
          renderAll(bs);
        } catch (err) {
          $('#logsBox').textContent = `Undo shortcut error: ${String(err)}\n` + $('#logsBox').textContent;
          $('#undoKeyCaptureBtn').textContent =
            state?.persisted.config.undo_paste_keys?.length
              ? state.persisted.config.undo_paste_keys.map(keyDisplayName).join(' + ')
              : 'Disabled';
        }
      }
    );

  $('#clearUndoKeyBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('set_undo_paste_keys', { keys: [] });
    renderAll(bs);
  };
}

async function boot(): Promise<void> {
  wireEvents();
  startArtLoop();

  await listen<number>('audio-level', (ev) => {
    liveAudioLevel = Math.max(0, Math.min(1, ev.payload));
  });

  await listen<DictationStatusPayload>('dictation-state', (ev) => {
    const prevPhase = currentPhase;
    const p = ev.payload;
    currentPhase = p.phase;
    currentIsMeeting = Boolean(p.isMeeting);
    if (p.phase !== 'idle' && p.isMeeting) {
      lastWasMeeting = true;
    }

    const talkBtn = $('#talkBtn');
    talkBtn.classList.toggle('rec', p.phase === 'recording');
    talkBtn.classList.toggle('busy', p.phase === 'processing');

    const notesMeetingBtn = document.querySelector<HTMLButtonElement>('#notesMeetingBtn');
    if (notesMeetingBtn) {
      notesMeetingBtn.classList.toggle('rec', p.phase === 'recording' && currentIsMeeting);
      notesMeetingBtn.textContent =
        p.phase === 'recording' && currentIsMeeting ? 'Stop Meeting' : 'Record Meeting';
      notesMeetingBtn.disabled =
        p.phase === 'processing' || (p.phase === 'recording' && !currentIsMeeting);
    }

    $('#stateTxt').textContent =
      p.phase === 'recording'
        ? currentIsMeeting
          ? 'Recording meeting…'
          : p.locked
            ? 'Listening (locked)'
            : 'Listening…'
        : p.phase === 'processing'
          ? 'Working…'
          : 'Ready to listen';

    if (p.lastOutput) {
      const finishedMeeting = prevPhase === 'processing' && p.phase === 'idle' && lastWasMeeting;
      if (finishedMeeting || p.lastOutput.length > 240) {
        $('#liveTxt').textContent = finishedMeeting
          ? 'Meeting notes saved — open Meetings & Notes to read.'
          : `${p.lastOutput.slice(0, 220)}…`;
      } else {
        $('#liveTxt').textContent = p.lastOutput;
      }
      if (finishedMeeting) {
        lastWasMeeting = false;
        const latestNote =
          state?.persisted.history.find(isMeetingRecordingEntry) ??
          state?.persisted.history.find(isNoteOrMeetingEntry);
        if (latestNote) selectedNoteId = latestNote.id;
        noteReaderTab = 'notes';
        $('#dropAudioStatus').style.color = 'var(--ok)';
        $('#dropAudioStatus').textContent = `Meeting notes saved. Audio auto-deletes in ${state?.audioRetentionDays ?? 15} days unless archived.`;
        switchView('notes');
      }
    } else if (p.message) {
      $('#liveTxt').textContent = p.message;
      const isMeetingRelated = currentIsMeeting || lastWasMeeting || /meeting|loopback|system audio/i.test(p.message);
      if (isMeetingRelated) {
        const statusEl = $('#dropAudioStatus');
        const isErr = p.phase === 'idle' && /failed|error|silence|too short|no speech/i.test(p.message);
        statusEl.style.color = isErr ? 'var(--danger)' : 'var(--muted)';
        statusEl.textContent = p.message;
      }
      if (p.phase === 'idle') lastWasMeeting = false;
    } else if (p.phase === 'idle') {
      lastWasMeeting = false;
    }

    const appBadge = $('#appBadge');
    if (p.activeApp?.process_name) {
      const modeName =
        p.activeStyleLabel ??
        MODES.find((m) => m.id === p.effectiveMode)?.label ??
        p.effectiveMode ??
        '';
      appBadge.textContent = p.ruleName ? `${p.activeApp.process_name} → ${modeName}` : p.activeApp.process_name;
      appBadge.classList.toggle('accent', Boolean(p.ruleName));
      appBadge.style.display = 'inline-block';
    } else if (currentIsMeeting && p.phase !== 'idle') {
      appBadge.textContent = 'Mic + System Audio';
      appBadge.classList.add('accent');
      appBadge.style.display = 'inline-block';
    } else if (p.phase === 'idle') {
      appBadge.style.display = 'none';
    }

    const cuesOn = state?.persisted.config.sound_cues ?? true;
    if (cuesOn) {
      if (prevPhase !== 'recording' && p.phase === 'recording') playStartCue();
      else if (prevPhase === 'recording' && p.phase === 'processing') playStopCue();
      else if (prevPhase === 'processing' && p.phase === 'idle' && p.lastOutput) playDoneCue();
      else if (p.phase === 'idle' && /failed|error/i.test(p.message)) playErrorCue();
    }

    if (p.phase === 'idle') {
      liveAudioLevel = 0;
    }
  });

  await listen<BootstrapState>('state-updated', (ev) => {
    renderAll(ev.payload);
  });

  await listen<ModelProgressPayload>('model-download-progress', (ev) => {
    downloadingModels.set(ev.payload.modelId, ev.payload.percent);
    if (state) renderOfflineModels(state);
  });

  await listen<AudioImportProgressPayload>('audio-import-progress', (ev) => {
    $('#dropAudioStatus').style.color = 'var(--muted)';
    $('#dropAudioStatus').textContent = ev.payload.status;
  });

  await listen<UpdateProgressPayload>('update-download-progress', (ev) => {
    $('#updateStatusLbl').style.color = 'var(--muted)';
    $('#updateStatusLbl').textContent = `${ev.payload.stage} (${ev.payload.percent}%)`;
  });

  await listen<string>('log-entry', (ev) => {
    if (!state) return;
    state.logs.unshift(ev.payload);
    state.logs.length = Math.min(state.logs.length, 50);
    $('#logsBox').textContent = state.logs.join('\n');
  });

  const initial = await invoke<BootstrapState>('get_bootstrap_state');
  renderAll(initial);
}

void boot();

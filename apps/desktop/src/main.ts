import './theme.css';
import { invoke } from '@tauri-apps/api/core';
import { listen } from '@tauri-apps/api/event';
import { getCurrentWindow } from '@tauri-apps/api/window';
import { open, save } from '@tauri-apps/plugin-dialog';
import { ART_THEMES, ArtThemeId, BRAND, normalizeTheme } from './brand';
import { ArtSceneState } from './art-renderer';
import { playDoneCue, playErrorCue, playStartCue, playStopCue } from './audio-cues';

type SttProvider = 'groq' | 'open_ai' | 'gemini' | 'openrouter' | 'offline' | 'local';
type LlmProvider = 'groq' | 'open_ai' | 'gemini' | 'openrouter' | 'none';
type StyleMode = 'clean' | 'email' | 'chat' | 'prompt' | 'notes' | 'custom' | 'raw';

interface DictEntry {
  from: string;
  to: string;
}

interface Snippet {
  trigger: string;
  text: string;
}

interface AppStyleRule {
  id: string;
  name: string;
  match_pattern: string;
  mode: StyleMode;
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
  local_whisper_exe: string;
  local_whisper_args: string[];
  language: string;
  hold_keys: string[];
  mic_name: string | null;
  mode: StyleMode;
  custom_instructions: string;
  wake_name: string;
  hands_free: boolean;
  auto_paste: boolean;
  restore_clipboard: boolean;
  trim_silence: boolean;
  sound_cues: boolean;
  auto_app_styles: boolean;
  launch_at_startup: boolean;
  offline_model_id: string;
  theme: string;
  style_cycle_keys: string[];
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
  app_name: string | null;
  stt_provider: SttProvider;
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
  appVersion: string;
}

interface UpdateCheckResult {
  configured: boolean;
  currentVersion: string;
  latestVersion: string | null;
  updateAvailable: boolean;
  releaseUrl: string | null;
  notes: string | null;
}

interface DictationStatusPayload {
  phase: 'idle' | 'recording' | 'processing';
  message: string;
  activeApp: { process_name: string; window_title: string } | null;
  effectiveMode: StyleMode | null;
  ruleName: string | null;
  locked: boolean;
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
let activeTheme: ArtThemeId = BRAND.defaultTheme;
let liveAudioLevel = 0;
const downloadingModels = new Map<string, number>();
const artScene = new ArtSceneState();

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

    $('#bannerGoSettings').onclick = () => switchView('settings');
    $('#onboardAddKeyBtn').onclick = () => {
      switchView('settings');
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
    return;
  }
  if (!bs.hookStatus.ok) {
    box.innerHTML = `<div class="banner">
      <p><b>Keyboard hook notice:</b> ${esc(bs.hookStatus.message)}</p>
      <button id="bannerGoSettings" type="button">Check Settings</button>
    </div>`;
    $('#bannerGoSettings').onclick = () => switchView('settings');
    return;
  }
  box.innerHTML = '';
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

function entryHtml(h: HistoryEntry): string {
  const modeObj = MODES.find((m) => m.id === h.mode);
  const appTag = h.app_name ? ` · ${esc(h.app_name)}` : '';
  const repolishOpts = MODES.map(
    (m) => `<option value="${m.id}" ${m.id === h.mode ? 'selected' : ''}>${esc(m.label)}</option>`
  ).join('');
  return `<div class="entry">
    <p>${esc(h.output)}</p>
    <div class="acts">
      <select class="repolish-sel" data-repolish-id="${esc(h.id)}" title="Re-polish raw speech in another style" aria-label="Re-polish style">${repolishOpts}</select>
      <button type="button" data-copy-id="${esc(h.id)}">Copy</button>
      <button type="button" data-repaste-id="${esc(h.id)}" title="Paste into another app after 3s">Re-paste</button>
      <button type="button" data-del-id="${esc(h.id)}" aria-label="Delete">✕</button>
    </div>
    <div class="meta">${esc(formatWhen(h.timestamp_ms))} · ${esc(modeObj?.label ?? h.mode)}${appTag} · ${h.words} words · ${h.duration_secs.toFixed(1)}s</div>
  </div>`;
}

function renderHistory(bs: BootstrapState): void {
  const recent = bs.persisted.history.slice(0, 4);
  $<HTMLButtonElement>('#repasteLastBtn').disabled = bs.persisted.history.length === 0;
  $('#recentList').innerHTML = recent.length
    ? recent.map(entryHtml).join('')
    : '<div class="empty">Nothing dictated yet. Hold your talk key or press the mic button above.</div>';

  const q = $<HTMLInputElement>('#histSearch').value.trim().toLowerCase();
  const filtered = bs.persisted.history.filter(
    (h) => !q || h.output.toLowerCase().includes(q) || h.raw.toLowerCase().includes(q)
  );
  $('#histList').innerHTML = filtered.length
    ? filtered.map(entryHtml).join('')
    : `<div class="empty">${q ? 'No matching dictations.' : 'No history yet.'}</div>`;
}

function renderStylesAndRules(bs: BootstrapState): void {
  const curMode = bs.persisted.config.mode;
  $('#quickChips').innerHTML = MODES.map(
    (m) => `<button type="button" class="chip" data-pick-mode="${m.id}" aria-pressed="${curMode === m.id}">${m.label}</button>`
  ).join('');

  $('#modeCards').innerHTML = MODES.map(
    (m) => `<button type="button" class="mode" data-pick-mode="${m.id}" aria-pressed="${curMode === m.id}"><b>${m.label}</b><span>${m.desc}</span></button>`
  ).join('');

  $<HTMLTextAreaElement>('#customTxt').value = bs.persisted.config.custom_instructions;
  $<HTMLInputElement>('#wakeInput').value = bs.persisted.config.wake_name;
  $('#wakePreview').textContent = bs.persisted.config.wake_name || BRAND.defaultWakeName;

  const ruleModeSel = $<HTMLSelectElement>('#ruleMode');
  if (!ruleModeSel.options.length) {
    ruleModeSel.innerHTML = MODES.map((m) => `<option value="${m.id}">${m.label}</option>`).join('');
  }

  $('#ruleRows').innerHTML = bs.persisted.app_rules.length
    ? bs.persisted.app_rules
        .map(
          (r, idx) => `<div class="row row-rule">
            <input type="checkbox" data-rule-idx="${idx}" data-rule-field="enabled" ${r.enabled ? 'checked' : ''} />
            <input value="${esc(r.name)}" data-rule-idx="${idx}" data-rule-field="name" />
            <input value="${esc(r.match_pattern)}" data-rule-idx="${idx}" data-rule-field="match_pattern" />
            <select data-rule-idx="${idx}" data-rule-field="mode">
              ${MODES.map((m) => `<option value="${m.id}" ${r.mode === m.id ? 'selected' : ''}>${m.label}</option>`).join('')}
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
  $<HTMLInputElement>('#chkSoundCues').checked = c.sound_cues;
  $<HTMLInputElement>('#chkAutoApp').checked = c.auto_app_styles;
  $<HTMLInputElement>('#chkAutostart').checked = bs.autostartEnabled;
  renderOfflineModels(bs);

  $('#dataDirLbl').textContent = `Config folder: ${bs.dataDir}`;
  $('#hookStatusLbl').textContent = `Global hotkey status: ${bs.hookStatus.message}`;
  $('#logsBox').textContent = bs.logs.length ? bs.logs.join('\n') : 'No diagnostic events yet.';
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

  const appWin = getCurrentWindow();
  const maxBtn = $('#winMaxBtn');
  const syncMaxGlyph = async () => {
    try {
      const isMax = await appWin.isMaximized();
      maxBtn.textContent = isMax ? '\u2750' : '\u25A1';
      maxBtn.title = isMax ? 'Restore' : 'Maximize';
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

  $('#talkBtn').onclick = async () => {
    if (currentPhase === 'processing') return;
    if (currentPhase === 'recording') {
      await invoke('stop_manual_recording');
    } else {
      await invoke('start_manual_recording');
    }
  };

  document.addEventListener('keydown', (e) => {
    if (e.key === 'Escape' && currentPhase === 'recording') {
      void invoke('cancel_recording');
    }
  });

  $('#histSearch').addEventListener('input', () => {
    if (state) renderHistory(state);
  });

  $('#clearHistBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('clear_history');
    renderAll(bs);
  };

  $('#repasteLastBtn').onclick = async () => {
    const latest = state?.persisted.history[0];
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
      await saveConfigPatch({ mode: modeBtn.dataset.pickMode as StyleMode });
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
      const mode = el.value as StyleMode;
      el.disabled = true;
      try {
        const bs = await invoke<BootstrapState>('repolish_history_item', { id, mode });
        renderAll(bs);
      } catch (err) {
        el.disabled = false;
        $('#logsBox').textContent = `Re-polish error: ${String(err)}\n` + $('#logsBox').textContent;
      }
      return;
    }

    if (el.dataset.ruleIdx !== undefined && el.dataset.ruleField) {
      const idx = Number(el.dataset.ruleIdx);
      const field = el.dataset.ruleField;
      const rules = state.persisted.app_rules.map((r) => ({ ...r }));
      if (field === 'enabled') rules[idx].enabled = (el as HTMLInputElement).checked;
      else if (field === 'name') rules[idx].name = el.value;
      else if (field === 'match_pattern') rules[idx].match_pattern = el.value;
      else if (field === 'mode') rules[idx].mode = el.value as StyleMode;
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

  $('#ruleForm').onsubmit = async (e) => {
    e.preventDefault();
    if (!state) return;
    const name = $<HTMLInputElement>('#ruleName').value.trim();
    const match_pattern = $<HTMLInputElement>('#rulePat').value.trim();
    const mode = $<HTMLSelectElement>('#ruleMode').value as StyleMode;
    if (!name || !match_pattern) return;
    const rules = [
      { id: crypto.randomUUID(), name, match_pattern, mode, enabled: true },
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
  $('#chkSoundCues').onchange = () => saveConfigPatch({ sound_cues: $<HTMLInputElement>('#chkSoundCues').checked });
  $('#chkAutoApp').onchange = () => saveConfigPatch({ auto_app_styles: $<HTMLInputElement>('#chkAutoApp').checked });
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

  // Audio file Drop-to-Notes import + drag-and-drop
  const dropAudioModeSel = $<HTMLSelectElement>('#dropAudioModeSel');
  dropAudioModeSel.innerHTML = MODES.map(
    (m) => `<option value="${m.id}" ${m.id === 'notes' ? 'selected' : ''}>${m.label}</option>`
  ).join('');

  const importAudioFile = async (path: string) => {
    const statusEl = $('#dropAudioStatus');
    const importBtn = $<HTMLButtonElement>('#importAudioBtn');
    const mode = dropAudioModeSel.value as StyleMode;
    statusEl.textContent = 'Decoding and transcribing audio file…';
    statusEl.style.color = 'var(--muted)';
    importBtn.disabled = true;
    try {
      const entry = await invoke<HistoryEntry>('transcribe_audio_file', { path, mode });
      statusEl.style.color = 'var(--ok)';
      statusEl.textContent = `Transcribed ${entry.words} words into ${MODES.find((m) => m.id === mode)?.label ?? mode}.`;
      $('#liveTxt').textContent = entry.output;
    } catch (err) {
      statusEl.style.color = 'var(--danger)';
      statusEl.textContent = String(err);
    } finally {
      importBtn.disabled = false;
    }
  };

  $('#importAudioBtn').onclick = async () => {
    const selected = await open({
      multiple: false,
      filters: [{ name: 'Audio files', extensions: ['wav', 'mp3', 'm4a', 'ogg', 'flac'] }],
    });
    if (typeof selected === 'string') {
      await importAudioFile(selected);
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
      const file = event.payload.paths.find((p) => /\.(wav|mp3|m4a|ogg|flac)$/i.test(p));
      if (file) {
        switchView('home');
        void importAudioFile(file);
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
        const bs = await invoke<BootstrapState>('set_talk_keys', { keys });
        renderAll(bs);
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
        const bs = await invoke<BootstrapState>('set_style_cycle_keys', { keys });
        renderAll(bs);
      }
    );

  $('#clearStyleKeyBtn').onclick = async () => {
    const bs = await invoke<BootstrapState>('set_style_cycle_keys', { keys: [] });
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

    const talkBtn = $('#talkBtn');
    talkBtn.classList.toggle('rec', p.phase === 'recording');
    talkBtn.classList.toggle('busy', p.phase === 'processing');

    $('#stateTxt').textContent =
      p.phase === 'recording' ? (p.locked ? 'Listening (locked)' : 'Listening…') : p.phase === 'processing' ? 'Working…' : 'Ready to listen';

    if (p.lastOutput) {
      $('#liveTxt').textContent = p.lastOutput;
    } else if (p.message) {
      $('#liveTxt').textContent = p.message;
    }

    const appBadge = $('#appBadge');
    if (p.activeApp?.process_name) {
      const modeName = MODES.find((m) => m.id === p.effectiveMode)?.label ?? p.effectiveMode ?? '';
      appBadge.textContent = p.ruleName ? `${p.activeApp.process_name} → ${modeName}` : p.activeApp.process_name;
      appBadge.classList.toggle('accent', Boolean(p.ruleName));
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

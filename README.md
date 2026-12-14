<p align="center">
  <img src="assets/brand/readme-banner.png" alt="Oto — Hardened Cross-Platform Voice Dictation" width="100%" />
</p>

# Oto — Hardened Cross-Platform Voice Dictation

A fast, security-hardened voice dictation desktop app built from scratch with a **Rust Cargo Workspace + Tauri v2**, featuring three 2000–2018 anime art-directed themes (**Moonlit Engawa**, **August Sky**, and **Dim Classroom Dusk**) inside a custom frameless merged titlebar with live audio-reactive canvas visuals and a transparent `188×46` floating pill.

Hold your talk key (or double-tap for hands-free), speak, and release — cleaned text lands at your cursor in any Windows app while preserving your clipboard.

## Highlights

* **Artistic Themes & Custom Frameless Window:**
  * **Moonlit Engawa** *(Spirited Away / Natsume's Book of Friends)* — midnight porch eaves, swaying *chōchin* lantern, silver-rimmed bamboo, pond reflections & fireflies
  * **August Sky** *(Summer Wars / Hyouka / Your Name)* — deep summer sky, sculpted *nyūdōgumo* cumulus clouds & singing utility powerlines
  * **Dim Classroom Dusk** *(Clannad / Toradora! / Hyouka)* — molten 5 PM sunset clouds, volumetric sunbeams, rim-lit sliding *mado* window frames & 3-layer billowing curtains
  * **Windows 11 DWM Chrome:** Rounded corners, light/dark sync, and a theme-matched 1px outer border (`DwmSetWindowAttribute`) paired with a merged sidebar/header drag bar
* **6 Speech-to-Text + 4 Cleanup Backends:**
  * **Groq Whisper**, **OpenAI**, **Google Gemini**, and **OpenRouter** (any model slug)
  * **Built-in Offline Whisper** (`whisper-rs` + curated Hugging Face model downloader, with optional **Vulkan GPU acceleration** via `--features whisper-vulkan`)
  * **Local Whisper CLI** (shell-free direct `Command` spawn)
* **Productivity Features:**
  * **One-Click Re-polish:** Switch any history entry's saved raw speech between `Clean`, `Email`, `Chat`, `AI Prompt`, `Notes`, `Custom`, and `Raw`
  * **Global Quick-Style Hotkey:** Cycle writing styles from anywhere (`Left Alt + Left Shift + O` by default) with a brief floating-pill mode toast
  * **Audio File Drop-to-Notes:** Drag and drop `.wav`, `.mp3`, `.m4a`, `.ogg`, or `.flac` recordings onto Oto (pure-Rust `symphonia` decoder + automatic 7-minute WAV chunking)
  * **Command Mode (`"Hey Oto, ..."`):** Rewrite highlighted text or generate text on command
  * **Per-App Auto-Styles, Custom Dictionary, Voice Snippets, First-Run 3-Step Setup, & GitHub Releases Update Checker**

## Workspace Architecture

* **`crates/core`** — OS-independent Rust engine (16 kHz mono WAV encoding, VAD silence trimming, Symphonia multi-format decoding & chunking, typed HTTPS `reqwest` API clients, embedded `whisper-rs`, and cleanup/command pipeline)
* **`crates/platform`** — Native OS layer (`WH_KEYBOARD_LL` talk-key & quick-style listener, `cpal` mic capture, `SendInput` paste/copy injection, `GetForegroundWindow` app rules, `arboard` clipboard snapshot/restore, Win32 DWM border theming, and Linux stub)
* **`apps/desktop`** — Tauri v2 shell (`Oto.exe`), Vite TypeScript frontend, Windows Credential Manager storage (`keyring`), and transparent floating dictation pill

## Security Guarantees

* **Zero PowerShell / runtime C# compilation:** No `powershell.exe -ExecutionPolicy Bypass` or runtime `Add-Type`.
* **Zero shell command injection:** No `curl` via shell; all API calls use typed Rust `reqwest` requests (`rustls`) and direct binary argument arrays for external CLI tools.
* **Encrypted API key storage:** Keys live in **Windows Credential Manager / DPAPI** via `keyring` and are never written to `state.json` or exported backups.
* **Strict Tauri v2 isolation & CSP:** Narrow typed `#[tauri::command]` surface with scoped window permissions and no arbitrary shell/filesystem plugins exposed to the frontend.

## Development & Build

Run from `apps/desktop`:

```powershell
# Typecheck & bundle frontend
npm.cmd run typecheck
npm.cmd run build

# Run workspace unit tests
cargo test --workspace

# Launch desktop app in dev mode
npm.cmd run tauri dev

# Build Oto.exe + Windows NSIS installer (bundle output: target\release\bundle\nsis\)
npm.cmd run tauri build

# Or build with Vulkan GPU acceleration (requires Vulkan SDK)
npm.cmd run tauri build -- --features whisper-vulkan
```

For automated GitHub Actions builds (NSIS installer, portable `.zip` with bundled MSVC CRT DLLs, Vulkan GPU support, and `SHA256SUMS.txt`), see [docs/RELEASING.md](docs/RELEASING.md).

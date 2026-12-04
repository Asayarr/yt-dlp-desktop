# yt-dlp-desktop

[简体中文](./README.zh-CN.md) | **English**

> **Vibe Coding Notice**: This is a **vibe coding** project built collaboratively by [@Asayarr](https://github.com/Asayarr) with AI assistance (**Google Antigravity**).

A lightweight Windows desktop GUI (`.exe`) built on top of the official [yt-dlp](https://github.com/yt-dlp/yt-dlp) engine with **Tauri 2 + React + TypeScript + Rust**. Its core goal is **zero-CLI environment setup** so anyone can run `yt-dlp` reliably out of the box.

---

## Key Features

- **One-Click Environment Setup Wizard** (isolated in `%LOCALAPPDATA%\yt-dlp-desktop\tools\`, never pollutes system `PATH`, requires no Administrator privileges):
  - **yt-dlp** official standalone executable (bundles `yt-dlp-ejs` challenge solver scripts).
  - **FFmpeg + FFprobe** for 1080p/4K stream merging and audio extraction (`MP3` / `M4A` / `Opus`).
  - **JavaScript Runtime (`Deno` / `Node.js`)** automatically configured via `--js-runtimes` to solve YouTube's **`n` signature / EJS challenges** so >360p formats unlock reliably.
  - **Firefox & YouTube Login Session Detection**: checks Firefox installation and detects active YouTube/Google login sessions to pass `--cookies-from-browser firefox` when needed, with one-click *"Open YouTube Sign-In in Firefox"* and auto-polling.
- **Resilient Multi-Mirror Downloads + Official SHA-256 Verification**:
  - Concurrent latency probing across official sources, GitHub release proxy mirrors (user-editable), and static mirrors (`gyan.dev`, `npmmirror`).
  - Automatic source fallback & HTTP `Range` resume on timeout, truncation, or mirror failure.
  - **Strict integrity check**: binaries downloaded through third-party mirrors are verified against **official SHA-256 checksums** before installation.
- **Real `n`-Challenge Self-Test**: verifies end-to-end extraction against a real YouTube clip and confirms >360p streams are available.
- **Anti-Rotation Cookie Batch Guard (v0.2.0)**:
  - YouTube rotates session cookies after consecutive requests, quickly invalidating static `yt-dlp` snapshots with `"cookies are no longer valid"` / `HTTP 403` / bot checks.
  - By default, when Firefox cookies are enabled, the queue runs **serially in batches of 3** (configurable) and **automatically reopens YouTube in Firefox before each batch** (minimized & gracefully closed via `WM_CLOSE` when Firefox was idle, or in a background tab `--url-background` when Firefox is already running) to keep `cookies.sqlite` fresh.
  - **Auto Self-Healing**: if a download still hits rotated cookies / `403` / bot check mid-batch, the queue automatically triggers a Firefox cookie refresh and retries the task once.
- **Parse, Batch URLs, Playlist Expansion & Queue**:
  - Paste a single URL, **multiple URLs (one per line)**, or **expand a YouTube playlist** (`--flat-playlist`) to select and enqueue episodes in bulk.
  - Configurable concurrency, real-time progress/speed/ETA, cancel (process-tree kill), retry, and actionable error classification with one-click repair shortcuts.
- **Bilingual UI**: Simplified Chinese (`zh-CN`, default) & English (`en`), with automatic light/dark theme support.

---

## System Requirements

- **OS**: Windows 10 (64-bit) or Windows 11 (uses built-in Microsoft Edge WebView2 runtime).
- **Optional**: [Mozilla Firefox](https://www.mozilla.org/firefox/new/) if you want to pass browser login cookies for age-restricted, member-only, or bot-checked YouTube videos.

---

## Cookie Privacy & Anti-Ban Best Practices

- **Privacy**: `yt-dlp-desktop` only inspects cookie **names and expiration timestamps** (`SELECT name, expiry`) on a temporary read-only copy of Firefox's `cookies.sqlite` to check whether a login session exists. It **never** reads, logs, stores, or uploads cookie values.
- **Why Batch-of-3 Refresh Matters**: YouTube actively rotates session cookies during consecutive requests. Keeping **one fixed, stable secondary account** signed into Firefox and letting the app refresh YouTube every **3 downloads** avoids stale-cookie `403` errors—whereas **switching Google accounts frequently** on the same environment/IP is much more likely to trigger Google's anomaly detection. You can adjust batch size or disable cookies anytime in **Settings**.

---

## Build from Source

### Prerequisites
- [Node.js](https://nodejs.org/) >= 20
- [Rust](https://rustup.rs/) stable (`x86_64-pc-windows-msvc`) + Visual Studio C++ Build Tools

### Commands
```powershell
# Install frontend dependencies
npm install

# Run in development mode
npm run tauri dev

# Run frontend & Rust unit tests
npm run test
cd src-tauri; cargo test --lib

# Build release .exe and NSIS installer
npm run tauri build
```

Release artifacts are generated under:
- Portable executable: `src-tauri/target/release/yt-dlp-desktop.exe`
- NSIS installer: `src-tauri/target/release/bundle/nsis/yt-dlp-desktop_0.2.0_x64-setup.exe`

---

## Disclaimer & Credits

- This tool is provided for personal learning and downloading content you own or have permission to download. Please respect copyright laws and platform Terms of Service.
- Powered by [yt-dlp](https://github.com/yt-dlp/yt-dlp), [FFmpeg](https://ffmpeg.org/), [Deno](https://deno.com/), and [Tauri](https://tauri.app/). FFmpeg and other external binaries are downloaded on demand by the user and are not bundled in this repository or installer.
- License: [MIT](./LICENSE)

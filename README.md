<p align="center">
  <img src="docs/assets/btype-icon.png" alt="Btype" width="112" height="112" />
</p>

<h1 align="center">Btype</h1>

<p align="center">
  <strong>100% offline, real-time Persian &amp; English voice-to-text for Linux and Windows.</strong><br />
  Live streaming speech recognition · Zero-clipboard direct typing · Native Persian ZWNJ (نیم‌فاصله) · 60 Hz WebGL2 Liquid Ring overlay
</p>

<p align="center">
  <a href="https://github.com/AzadiyanDev/Btype/releases/latest"><strong>Download Latest Release (Linux &amp; Windows)</strong></a>
  &nbsp;·&nbsp;
  <a href="#installation">Installation</a>
  &nbsp;·&nbsp;
  <a href="#features">Features</a>
  &nbsp;·&nbsp;
  <a href="#building-from-source">Build from Source</a>
</p>

---

<p align="center">
  <img src="docs/screenshots/studio-dark.png" alt="Btype Studio (Dark — English)" width="49%" />
  <img src="docs/screenshots/studio-light-rtl.png" alt="Btype Studio (Light — Persian RTL)" width="49%" />
</p>

## Why Btype?

Most desktop voice-to-text tools either ship your audio to the cloud, lag behind record-then-transcribe queues, corrupt Persian half-spaces (`نیم‌فاصله`), or flood your clipboard history on every dictated word.

**Btype** runs completely on-device in Rust using quantized Telegram [TinyASR](https://github.com/dkaraush/tinyasr) models (both **Persian** and **Bilingual English + Persian** bundled inside every installer) and streams finalized words directly to your cursor with **zero clipboard writes** on Windows (`SendInput`), Wayland (`wtype` / native `IBus`), and X11 (`IBus`).

---

## Features

- **100% Offline & Private** — Zero outbound network calls, zero accounts, zero telemetry. Both **Persian (`fa.tzf.gz`, 5.5 FLEURS WER)**, **Bilingual English + Persian (`en-fa.tzf.gz`)**, and **Silero VAD** are bundled right inside the installer and route automatically when you switch between `FA`, `EN`, and `Auto`.
- **Zero-Clipboard Direct Typing (`Auto-Type`)**
  - **Linux (GNOME Wayland & X11):** Dynamic `IBus` engine (`IBus.Engine.commit_text()`) inserts full Unicode Persian, ZWNJ (`U+200C`), English, and mixed BiDi text straight into GTK, Qt, Electron, Chrome, Firefox, and terminals without ever touching your clipboard or polluting `clipboard-indicator` / Klipper / CopyQ.
  - **Linux (Hyprland / Sway / wlroots):** Native `wtype` (`zwp_virtual_keyboard_v1`).
  - **Windows 10/11:** Native Win32 `SendInput` (`KEYEVENTF_UNICODE`) with terminal-aware fallback.
  - **Explicit `Clipboard-Safe` fallback:** Preserves images/files, attaches history-exclusion hints (`x-kde-passwordManagerHint` / Win32 clipboard-history flags), and restores your clipboard safely.
- **First-Class Persian Typography & Bilingual UI**
  - Microsecond idempotent ZWNJ (`نیم‌فاصله`) normalization (`می شود` → `می‌شود`, `خانه ها` → `خانه‌ها`, silent-ه «است» guard).
  - Persian & English spoken punctuation and formatting commands (`نقطه`, `ویرگول`, `خط جدید`, `comma`, `new line`) + custom replacement rules (`گیت هاب` → `GitHub`).
  - Full interface switching between **English (LTR)** and **Persian (`فارسی`, RTL)** plus **Dark**, **Light**, and **System** themes.
- **60 Hz WebGL2 Liquid Ring Overlay** — Frameless, click-through, audio-reactive floating ring (`Crimson Liquid`, `Obsidian Mercury`, `Cyan Pulse`) with optional live captions and zero-CPU idle sleep.
- **Right Alt Push-to-Talk & Global Shortcuts** — Hold **Right Alt** on Linux (or press **Alt+Space** toggle on Linux/Windows) from any application, plus `$XDG_RUNTIME_DIR/btype.sock` (`btype --toggle`) for Sway/Hyprland/GNOME custom keybinds.
- **Local FTS5 Transcript History** — Instant Persian/Arabic-folded search, language filters, `.txt`/`.md`/`.json` export, and configurable retention.

---

## Screenshots

<p align="center">
  <img src="docs/screenshots/history-dark.png" alt="Btype History & Bilingual Search" width="49%" />
  <img src="docs/screenshots/audio-text-dark.png" alt="Btype Audio Calibration & Persian Typography" width="49%" />
</p>
<p align="center">
  <img src="docs/screenshots/overlay-dark.png" alt="Btype Liquid Ring Overlay Settings" width="49%" />
  <img src="docs/screenshots/shortcuts-dark.png" alt="Btype Shortcuts & Zero-Clipboard Text Output" width="49%" />
</p>

---

## Installation

Download the ready-to-use installer for your OS from [**Releases**](https://github.com/AzadiyanDev/Btype/releases/latest) — all offline Persian + English models and dependencies are preconfigured:

### Linux — Fedora / RHEL / Nobara (`.rpm`)
```bash
sudo dnf install ./Btype-*.x86_64.rpm
```
`dnf` automatically pulls in all runtime dependencies (`python3-gobject-base`, `ibus-libs`, `wl-clipboard`, `xclip`, `ydotool`, `libayatana-appindicator-gtk3`) and the package post-install script grants your user `/dev/input` (`input` group) access for **Right Alt** Push-to-Talk.

> **Note:** If your user was newly added to the `input` group during installation, log out and back in once for **Right Alt** Push-to-Talk to activate on Wayland.

### Linux — Ubuntu / Debian / Pop!_OS (`.deb`)
```bash
sudo apt install ./Btype_*_amd64.deb
```
`apt` installs all dependencies (`python3-gi`, `gir1.2-ibus-1.0`, `wl-clipboard`, `xclip`, `ydotool`, WebKitGTK) automatically in one command.

### Linux — Universal (`.AppImage`)
```bash
chmod +x Btype_*_amd64.AppImage
./Btype_*_amd64.AppImage
```

### Windows 10 / 11 (`.exe` / `.msi`)
1. Download `Btype_*_x64-setup.exe` (recommended) or `Btype_*_x64_en-US.msi` from [**Releases**](https://github.com/AzadiyanDev/Btype/releases/latest).
2. Run the installer — WebView2 Runtime (if missing) and all offline Persian + English speech models are installed automatically.
3. Launch **Btype** from the Start Menu and press **Alt+Space** anywhere to dictate.

---

## Default Shortcuts

| Action | Linux Default | Windows Default |
| :--- | :--- | :--- |
| **Push-to-Talk** (hold while speaking) | `Right Alt` (`AltRight`) | Configurable in Settings |
| **Toggle Dictation** (press to start/stop) | `Alt+Space` | `Alt+Space` |
| **CLI Trigger** (Wayland compositors) | `btype --toggle` / `--start` / `--stop` | — |

You can switch between **Push-to-Talk** and **Toggle** or rebind keys anytime under **Shortcuts & Typing**.

---

## Architecture

- **`crates/voice-core`** — Lock-free `cpal` audio capture, 48 kHz RNNoise suppression, 60 Hz FFT telemetry, Silero VAD + `TinyASR` INT4 Zipformer streaming engine, live prefix stabilizer, and Persian ZWNJ / voice-command / custom-replacement post-processor.
- **`apps/desktop/src-tauri`** — Tauri v2 native backend, automatic bilingual `fa.tzf.gz` / `en-fa.tzf.gz` model router, zero-clipboard `IBus` / `wtype` / `SendInput` sequential injector worker, global hotkeys + Right Alt evdev monitor, tray icon, and SQLite WAL + FTS5 history store.
- **`apps/desktop/src`** — React 19 + TypeScript + Tailwind v4 Studio UI (100% self-hosted `Onest`, `Vazirmatn`, `JetBrains Mono`) and a lightweight standalone `overlay.html` (`< 30 KB` gz) powered by a two-pass WebGL2 metaball `LiquidRingEngine`.

---

## Building from Source

### Prerequisites
- Rust `1.80+` (`rustup`)
- Node.js `20+` & `pnpm`
- Linux system dev libs (`webkit2gtk4.1-devel`, `libayatana-appindicator-gtk3-devel`, `alsa-lib-devel`, `libXtst-devel` on Fedora; `libwebkit2gtk-4.1-dev`, `libayatana-appindicator3-dev`, `libasound2-dev`, `libxtst-dev` on Ubuntu/Debian)

### Steps
```bash
git clone https://github.com/AzadiyanDev/Btype.git
cd Btype

# 1. Fetch offline Persian, Bilingual English+Persian, and Silero VAD models
./scripts/fetch-models.sh        # Linux / macOS
# .\scripts\fetch-models.ps1     # Windows PowerShell

# 2. Install frontend dependencies
pnpm --dir apps/desktop install

# 3. Run in development mode
pnpm --dir apps/desktop tauri dev

# 4. Build native release installers (bundles all models offline)
pnpm --dir apps/desktop tauri build
```

---

## License

Code is dual-licensed under [MIT](LICENSE) or Apache-2.0. Bundled [TinyASR](https://github.com/dkaraush/tinyasr) speech recognition models are licensed under Apache-2.0.

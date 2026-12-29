# Product

<!-- impeccable:product-schema 1 -->

## Platform

web

## Users

Bilingual Persian and English desktop users (developers, writers, researchers, and everyday knowledge workers) on Linux (X11 & Wayland) and Windows 10/11 who dictate messages, notes, documentation, and code comments across applications without switching hands off their workflow or sending audio to the cloud.

## Product Purpose

Btype is an ultra-fast, 100% offline real-time Persian & English voice-to-text desktop application. Instead of record-wait-transcribe, it streams live tentative speech drafts to a floating WebGL2 audio-reactive Liquid Ring overlay and injects finalized words directly at the active OS cursor with zero clipboard pollution while preserving a searchable local transcript archive.

Success means dictation starts instantaneously via global shortcut or Studio, feels calm and uncluttered during long daily use, handles Persian (RTL, ZWNJ/نیم‌فاصله, mixed English terms) and English effortlessly, and keeps background overhead minimal.

## Positioning

100% local, zero-telemetry streaming voice-to-text built in Rust with native Persian typography normalization (microsecond idempotent ZWNJ rules, UAX #9 BiDi isolation) paired with a frameless, 60 Hz audio-reactive WebGL2 Liquid Ring overlay. No cloud accounts, no model-management clutter in the UI.

## Operating Context

Runs silently in the system tray on Linux (X11 & Wayland) and Windows; users summon dictation anywhere via global hotkey (Right Alt push-to-talk on Linux, Alt+Space toggle) or open the desktop Studio window (`960 × 640` default, min `820 × 540`) to dictate live, review/search/export transcript history, tune microphone/VAD/Persian formatting, configure the floating overlay, and manage shortcuts/typing/privacy preferences.

## Capabilities and Constraints

- **100% Offline:** Strict Tauri CSP (`default-src 'self'`); all fonts, icons, audio DSP, STT inference, and SQLite FTS5 history run strictly locally with zero outbound network requests.
- **No Model Picker UI:** The user explicitly requested removing the model-selection/model-pack UI completely; the engine loads automatically in the background.
- **Bundle & Performance Budgets:** `overlay.html < 40 KB` gz (zero heavy UI/motion/icon deps), `index.html < 180 KB` gz; 60 Hz audio telemetry uses imperative DOM/WebGL reads with zero React re-renders.
- **First-Class Persian RTL & BiDi:** Auto-detect paragraph direction via UAX #9 first-strong character, `<bdi>` isolation for mixed scripts, never apply CSS `italic` to Persian/Arabic cursive text, preserve `\u200C` (ZWNJ), support full Studio UI localization in English (LTR) and Persian (RTL).
- **Accessibility & Motion:** Respect `prefers-reduced-motion` and `prefers-reduced-transparency`; WCAG AA contrast (≥ 4.5:1) across both dark and light appearances.

## Brand Commitments

- **Product Name:** Btype (zero prototype badges such as `MVP`).
- **Signature Artifact:** The frameless 60 Hz audio-reactive WebGL2 Liquid Ring (`Crimson Liquid` flagship default, plus `Obsidian Mercury` and `Neon Cyan`). Everything around it stays quiet and architectural so the liquid ring remains the unmistakable focal craft element.

## Evidence on Hand

- Live Rust core (`crates/voice-core`) with RNNoise 48 kHz DSP, 60 Hz FFT telemetry, Silero/fast VAD, Persian ZWNJ post-processor, and SQLite FTS5 history (`apps/desktop/src-tauri`).
- Live WebGL2 `LiquidRingEngine` (`apps/desktop/src/liquid/`) and browser preview runtime (`apps/desktop/src/shared/ipc.ts`) with realistic bilingual Persian/English transcript data.

## Product Principles

1. **Tool disappears into the task:** Quiet chrome, calm spacing, clear hierarchy, and predictable controls so daily dictation feels effortless.
2. **One luminous centerpiece:** Let the WebGL2 Liquid Ring carry visual richness; eliminate competing glows, neon borders, and decorative gradients from chrome.
3. **First-class bilingual craft:** Treat Persian RTL and English LTR as equal citizens in both transcripts and interface controls.
4. **Honest, complete settings without clutter:** Expose every meaningful audio, formatting, overlay, shortcut, typing, and privacy control in crisp grouped sections without burying users in developer jargon or model management.
5. **Local-first speed and restraint:** Fast transitions, strict offline assets, minimal footprint.

## Accessibility & Inclusion

- WCAG AA contrast (≥ 4.5:1 body/secondary text, ≥ 3:1 large text and UI controls) in both Dark and Light themes.
- Full keyboard navigation, visible focus rings, ARIA labels/roles (`switch`, `tablist`, `radiogroup`, `live` regions), reduced motion, and reduced transparency compliance.

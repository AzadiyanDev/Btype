---
name: Btype Desktop Studio
description: Ultra-quiet matte graphite voice-to-text console anchored by a single luminous WebGL2 Liquid Ring
colors:
  graphite-rail: "#0c0c0e"
  graphite-canvas: "#111113"
  graphite-surface: "#17171a"
  graphite-raised: "#202024"
  graphite-elevated: "#27272c"
  paper-rail: "#f0f0f2"
  paper-canvas: "#f7f7f8"
  paper-surface: "#ffffff"
  paper-raised: "#f2f2f5"
  alabaster-ink: "#ededef"
  ash-secondary: "#a1a1aa"
  pewter-muted: "#90909b"
  charcoal-ink: "#141418"
  slate-secondary: "#4c4c56"
  nickel-muted: "#5d5d68"
  crimson-live: "#d90429"
  crimson-hover: "#e91b3e"
  crimson-light: "#c40425"
  crimson-ink: "#ff5c77"
  emerald-ready: "#4cc38a"
  amber-processing: "#e5a84b"
  vermilion-danger: "#e5484d"
typography:
  page-title:
    fontFamily: "Onest, Vazirmatn, system-ui, -apple-system, sans-serif"
    fontSize: "1rem"
    fontWeight: 600
    lineHeight: 1.4
  section-heading:
    fontFamily: "Onest, Vazirmatn, system-ui, -apple-system, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 500
    lineHeight: 1.45
  body:
    fontFamily: "Onest, Vazirmatn, system-ui, -apple-system, sans-serif"
    fontSize: "0.875rem"
    fontWeight: 400
    lineHeight: 1.5
  body-persian:
    fontFamily: "Vazirmatn, Onest, system-ui, sans-serif"
    fontSize: "0.9375rem"
    fontWeight: 400
    lineHeight: 1.75
    letterSpacing: "0em"
  label:
    fontFamily: "Onest, Vazirmatn, system-ui, -apple-system, sans-serif"
    fontSize: "0.8125rem"
    fontWeight: 500
    lineHeight: 1.4
  mono-telemetry:
    fontFamily: "JetBrains Mono, ui-monospace, SFMono-Regular, monospace"
    fontSize: "0.75rem"
    fontWeight: 500
    lineHeight: 1.4
rounded:
  sm: "6px"
  md: "8px"
  lg: "12px"
  pill: "9999px"
spacing:
  xs: "4px"
  sm: "8px"
  md: "12px"
  lg: "16px"
  xl: "24px"
components:
  button-primary:
    backgroundColor: "{colors.crimson-live}"
    textColor: "#ffffff"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 16px"
    height: "36px"
  button-primary-hover:
    backgroundColor: "{colors.crimson-hover}"
  button-secondary:
    backgroundColor: "{colors.graphite-raised}"
    textColor: "{colors.alabaster-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 12px"
    height: "32px"
  button-destructive:
    backgroundColor: "transparent"
    textColor: "{colors.vermilion-danger}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 12px"
    height: "32px"
  switch-on:
    backgroundColor: "{colors.alabaster-ink}"
    textColor: "{colors.graphite-canvas}"
    rounded: "{rounded.pill}"
    width: "44px"
    height: "24px"
  switch-off:
    backgroundColor: "{colors.graphite-elevated}"
    textColor: "{colors.ash-secondary}"
    rounded: "{rounded.pill}"
    width: "44px"
    height: "24px"
  nav-item-active:
    backgroundColor: "{colors.graphite-raised}"
    textColor: "{colors.alabaster-ink}"
    typography: "{typography.label}"
    rounded: "{rounded.md}"
    padding: "0 10px"
    height: "36px"
  setting-group:
    backgroundColor: "{colors.graphite-surface}"
    textColor: "{colors.alabaster-ink}"
    rounded: "{rounded.lg}"
    padding: "14px 16px"
  kbd-chip:
    backgroundColor: "{colors.graphite-raised}"
    textColor: "{colors.ash-secondary}"
    typography: "{typography.mono-telemetry}"
    rounded: "{rounded.sm}"
    padding: "0 6px"
    height: "20px"
---

# Design System: Btype Desktop Studio

## Overview

**Creative North Star: "The Matte Graphite Acoustic Console"**

Btype Desktop Studio is a quiet, architectural voice-to-text instrument designed for uninterrupted daily bilingual dictation. Rather than dressing desktop chrome in glowing cards, gradients, or diagnostic clutter, the interface recedes into neutral matte graphite (or daylight paper in Light appearance) divided by razor-thin 1px hairlines. Every surface exists to give visual oxygen to a single luminous centerpiece: the 60 Hz audio-reactive WebGL2 Crimson Liquid Ring.

Both English (LTR) and Persian (RTL) operate as first-class citizens across every view. Directional controls mirror cleanly through CSS logical properties (`ps-*`, `pe-*`, `ms-*`, `me-*`, `border-s`, `border-e`, `rtl-flip`), numerals stay script-consistent inside Persian UI chrome, and tentative Persian speech drafts use a subtle dotted underline with strictly upright cursive glyphs—never CSS `italic`.

We explicitly reject neon-glow AI templates, multi-level nested card stacks, glassmorphism on standard Studio chrome, glossy orb swatches, prototype badges, and model-management walls.

**Key Characteristics:**
- Pure neutral graphite hierarchy in Dark appearance (`#0c0c0e` → `#111113` → `#17171a` → `#202024`) paired with crisp daylight paper in Light appearance (`#f0f0f2` → `#f7f7f8` → `#ffffff` → `#f2f2f5`).
- Strict Crimson reservation: accent red appears only on the Liquid Ring, the primary dictation CTA, and live active dictation indicators—never on passive Settings switches or static selectors.
- Flat hairline-divided settings groups and flush internal option grids with zero nested bordered cards.
- 100% offline self-hosted variable typography (`Onest`, `Vazirmatn`, `JetBrains Mono`) with WCAG AA ≥ 5.0:1 text legibility across every interactive surface.
- Calm, hardware-like motion (`140–150ms` ease-out) that honors `prefers-reduced-motion` and keeps 60 Hz audio telemetry strictly off the React render loop.

## Colors

A disciplined monochrome graphite palette with a single high-energy crimson voice reserved exclusively for live dictation and the Liquid Ring.

### Primary
- **Crimson Live** (`#d90429` dark / `#c40425` light): Primary Start/Stop Dictation CTA fill, active live dictation status dot, live VU bar on the Studio control strip, and the flagship Crimson Liquid Ring.
- **Crimson Hover** (`#e91b3e` dark / `#d90429` light): Hover state for the primary dictation button.
- **Crimson Ink** (`#ff5c77` dark / `#b50321` light): High-contrast focus ring outline (`:focus-visible`) and caret color.

### Neutral
- **Graphite Rail** (`#0c0c0e` dark / **Paper Rail** `#f0f0f2` light): Recessed left/right navigation rail ground.
- **Graphite Canvas** (`#111113` dark / **Paper Canvas** `#f7f7f8` light): Main Studio and Settings page backdrop.
- **Graphite Surface** (`#17171a` dark / **Paper Surface** `#ffffff` light): Control strip, flat `SettingGroup` containers, and History detail inspector.
- **Graphite Raised** (`#202024` dark / **Paper Raised** `#f2f2f5` light): Active navigation pill (`#ffffff` in light mode via `--bg-nav-active`), secondary button fill, selected option cells, keycap chips, and slider tracks.
- **Graphite Elevated** (`#27272c` dark / `#ffffff` light): Popover menus, floating toast stack, and unchecked dark switch tracks.
- **Alabaster Ink** (`#ededef` dark / **Charcoal Ink** `#141418` light): Primary copy, active headings, checked neutral switch tracks, active slider fill, and active option dots.
- **Ash Secondary** (`#a1a1aa` dark / **Slate Secondary** `#4c4c56` light): Navigation links, section titles, secondary metadata, and non-active controls.
- **Pewter Muted** (`#90909b` dark / **Nickel Muted** `#5d5d68` light): Supporting descriptions, timestamps, hints, and empty-state guidance (verified ≥ 5.0:1 WCAG AA even on raised `#202024` surfaces).

### Semantic Status
- **Emerald Ready** (`#4cc38a` dark / `#15803d` light): Ready readiness dot, microphone speech-detected calibration dot, and copy-confirmation checkmarks.
- **Amber Processing** (`#e5a84b` dark / `#a16207` light): Finalizing pipeline state and RNNoise auto-bypass indicator.
- **Vermilion Danger** (`#e5484d` dark / `#c62828` light): Isolated destructive actions (`Clear history`, `Reset defaults`, `Delete`) and input peak clipping dot.

### Named Rules
**The Crimson Reservation Rule.** Crimson (`#d90429` / `#c40425`) belongs strictly to the Liquid Ring, the primary dictation CTA, and live speaking/listening telemetry. All passive Settings toggles, selected radio cells, calibration sliders, and anchor pins use neutral monochrome ink (`#ededef` / `#141418`) so crimson never loses urgency.

**The Five-to-One Contrast Floor Rule.** Every text token—including muted helper lines and metadata rendered over `#202024` raised selections—must maintain at least `4.5:1` WCAG AA contrast (dark muted ink sits at `#90909b`, yielding `5.09:1` on `#202024`).

## Typography

**UI Sans / Bilingual Persian / Telemetry Mono Fonts:** `Onest` (Latin UI chrome and English copy), `Vazirmatn` (Persian UI chrome, RTL headings, and Persian transcripts), and `JetBrains Mono` (latency `ms`, timestamps, counts, CLI commands, and shortcut keycaps)—all 100% self-hosted `.woff2` files with zero external CDN requests.

### Hierarchy
- **Page Title** (`600`, `16px`, line-height `1.4`): Single-line sticky view header (`Studio`, `History`, `Audio & Text`, `Overlay`, `Shortcuts & Typing`, `General`).
- **Section Heading** (`500`, `13px`, line-height `1.45`, secondary ink): Sentence-case group labels directly above each flat hairline `SettingGroup` (never uppercase tracked eyebrows).
- **Body** (`400`, `14px`, line-height `1.5`): Standard Latin UI copy and row controls; row labels step to `13.5px` weight `500` and helper descriptions to `12.5px` muted ink.
- **Body Persian** (`400`, `15px`, line-height `1.75–1.8`, `letter-spacing: 0`): Live transcript workbench and detail inspector paragraphs with UAX #9 `unicode-bidi: plaintext` and `<bdi>` isolation for mixed Latin technical terms.
- **Label** (`500`, `12px–13px`, line-height `1.4`): Buttons, segmented controls, and navigation items.
- **Mono Telemetry** (`500`, `11px–12.5px`, `font-variant-numeric: tabular-nums`): Keycap chips (`11px`), timestamps/counts (`11.5px`), and acoustic/latency readouts (`12px–12.5px`).

### Named Rules
**The Upright Persian Rule.** Never apply CSS `italic` or non-zero `letter-spacing` to Persian or Arabic cursive glyphs (`Vazirmatn`). Tentative streaming Persian drafts use muted ink paired with a dotted underline (`text-underline-offset: 5px`).

## Layout

- **Window Frame:** Desktop Studio opens at `960 × 640 px` (minimum `820 × 540 px`) with zero outer viewport scrolling (`h-screen w-screen overflow-hidden`).
- **Navigation Rail:** Fixed `208px` (`w-52`) rail divided into primary workspace views (`Studio`, `History`) and a hairline-separated Settings group (`Audio & Text`, `Overlay`, `Shortcuts & Typing`, `General`), collapsing smoothly to a `64px` (`w-16`) icon rail at `<= 840px`.
- **Studio Zero-Scroll Split:** Top calm unprinted stage (`248px` height hosting the `212px` WebGL2 Liquid Ring + single quiet caption line beneath it), middle single-row control strip (`56px` min-height, wrapping cleanly below `520px`), and bottom full-bleed bilingual Transcript Workbench filling all remaining height.
- **Settings Measure & Rhythm:** Centered single column (`max-w-3xl`, `24px` outer padding, `24px` vertical gap between `SettingGroup` blocks, `14px 16px` row padding) on a strict `4px` spacing grid using `gap-*` everywhere.
- **History Split:** Full-width virtualized tabular list (`@tanstack/react-virtual`) paired with a `320px` (`w-80`) hairline-separated `Details` inspector on selection.

## Elevation & Depth

Btype Studio is intentionally flat and architectural, establishing depth through **tonal surface steps** and **1px hairlines** rather than drop shadows or blur:
- **Hairline Borders:** `1px solid rgba(237, 237, 240, 0.08)` (dark) and `rgba(20, 20, 24, 0.09)` (light), stepping to `0.16` / `0.18` on hover and selection.
- **Active Nav Highlight:** Subtle top inner rim (`inset 0 1px 0 rgba(255, 255, 255, 0.06)` dark / `0.7` light) on the active rail pill only.
- **Popover & Toast Shadow Vocabulary:** `0 12px 32px rgba(0, 0, 0, 0.48)` (dark) and `0 8px 24px rgba(0, 0, 0, 0.08)` (light) reserved strictly for floating overlays (Export menu, toast notifications, and the standalone desktop Overlay `CaptionPill`).
- **Frameless Overlay Exception:** The floating desktop `CaptionPill` uses subtle `backdrop-filter: blur(14px) saturate(120%)` with a solid fallback under `prefers-reduced-transparency: reduce`; the WebGL2 ring wrapper strictly forbids `backdrop-filter`.

### Named Rules
**The Zero Nested Cards Rule.** Never place bordered rounded cards inside a `SettingGroup`. Multi-option selectors (`Ring finish`, `Injection method`) sit flush inside the parent group separated strictly by internal `1px` hairlines (`divide-x` / `divide-y`).

## Shapes

- **Outer Group Containers & Popovers:** `12px` radius (`rounded-xl`) with `1px` hairline border.
- **Interactive Controls (Buttons, Inputs, Selects, Segmented Tracks, Nav Pills):** `8px` radius (`rounded-lg`).
- **Inner Micro-Elements (Segmented Active Pill, Keycap Chips):** `6px` radius (`rounded-md`).
- **Switches, Slider Tracks, Status Dots, and Anchor Pins:** Full pill (`9999px`).
- **Unselected History Rows:** Square edges (`0px` radius) with straight full-width bottom hairlines; `8px` radius applies only to the selected active row box.

## Components

### Primary Dictation Button
High-salience crimson trigger reserved strictly for starting and stopping dictation.
- **Anatomy:** `36px` height, `0 16px` padding, `8px` radius, `Crimson Live` fill with pure `#ffffff` label/icon and an `onAccent` translucent keycap chip (`border: 1px solid rgba(255,255,255,0.3)`, `background: rgba(0,0,0,0.25)`).
- **States:** Hover shifts to `Crimson Hover`; active scales to `0.98`; focus shows `2px` `Crimson Ink` outline with `2px` offset; disabled drops to `40%` opacity.

### Secondary, Ghost & Destructive Buttons
Restrained architectural controls for workbench and settings actions.
- **Anatomy:** `32px` (`sm`) or `36px` (`md`) height, `8px` radius, `13px` medium weight. Secondary uses `Graphite Raised` fill with hairline border; Ghost stays transparent until hover; Destructive uses transparent fill, hairline border, and `Vermilion Danger` ink, visually isolated via a vertical seam or bottom danger group.

### Neutral Monochrome Switch
Precision hardware-style toggle that never competes with Crimson dictation state.
- **Anatomy:** `44 × 24 px` pill track with `20px` circular thumb and RTL-mirrored translation (`translate-x-5 rtl:-translate-x-5`).
- **States:** Checked uses `Alabaster Ink` track with `Graphite Canvas` thumb (dark) or `Charcoal Ink` track with `#ffffff` thumb (light); unchecked uses `Graphite Elevated` track with hairline border and `Ash Secondary` thumb.

### Precision Range Slider
Calibration slider for VAD sensitivity, pause tolerance, opacity, reactivity, caption fade, and clipboard restore delay.
- **Anatomy:** `4px` rounded track with dynamic filled progress segment up to the thumb (`--slider-pct`, RTL-mirrored `to left`) and `14px` monochrome thumb framed by a `2px` surface ring.

### Segmented Control
Compact radio group (`role="radiogroup"`) for 2–5 mutually exclusive options.
- **Anatomy:** `Graphite Canvas` inset tray with `1px` hairline border, `2px` inner padding, `8px` radius, and `28px` active pill in `Graphite Raised`.

### SettingGroup & Flush Option Strip
Flat vertical container grouping related preferences under a single sentence-case heading.
- **Anatomy:** `12px` radius `Graphite Surface` box with `1px` hairline border and `divide-y` row separators (`14px 16px` padding). Multi-column visual selectors (`Ring finish`, `Injection method`) bleed flush edge-to-edge (`-mx-4`) with internal `1px` hairlines and a neutral `6px` active indicator dot.

### Navigation Rail & Readiness Footer
Quiet workspace switcher that collapses cleanly below `840px`.
- **Anatomy:** Flat geometric crimson ring SVG wordmark + `Btype` (no badges), `36px` nav items with `16px` `1.6px`-stroke Lucide icons, hairline group separator, and bottom footer showing readiness dot, `On-device` / `محلی` label, active shortcut keycap, and an explicit synthetic-data note strictly in browser preview mode.

### Signature Component: WebGL2 Liquid Ring Stage
The sole luminous, dimensional element in the product (`LiquidRingEngine`).
- **Anatomy:** `212px` interactive WebGL2 canvas centered inside a `248px` unprinted matte stage with click-to-splash and hold-to-pull physics when idle and 60 Hz audio-reactive metaball dynamics while dictating. Status text (`Click to splash · Hold to pull` or `Active in floating overlay`) always sits quietly beneath the ring—never across it.

## Do's and Don'ts

### Do:
- **Do** reserve Crimson (`#d90429` dark / `#c40425` light) exclusively for the Liquid Ring, active dictation state, and the primary dictation button.
- **Do** use flat `SettingGroup` rows with internal `1px` hairlines (`rgba(237,237,240,0.08)` dark / `rgba(20,20,24,0.09)` light) and neutral monochrome controls (`#ededef` / `#141418`).
- **Do** keep all Studio fonts (`Onest`, `Vazirmatn`, `JetBrains Mono`) bundled locally as `.woff2` with zero external requests and zero CSS `italic` or tracking on Persian text.
- **Do** use CSS logical properties (`ps-*`, `pe-*`, `border-s`, `end-*`, `.rtl-flip`) and consistent localized numerals so English LTR and Persian RTL render with equal craft.
- **Do** keep 60 Hz audio telemetry strictly imperative (`telemetryStore` + refs) with zero React state updates per frame.

### Don't:
- **Don't** place bordered rounded cards inside `SettingGroup` containers or add decorative glow halos, gradient text, or `backdrop-filter` onto standard Studio chrome.
- **Don't** re-introduce model-selection cards, model-pack managers, or RAM/prototype badges (`MVP`) into Studio views or the Sidebar footer.
- **Don't** use literal Unicode arrow/symbol glyphs (`→`, `★`) in place of `lucide-react` icons or leave unselected `border-b` list rows with `rounded-lg` corner hooks.
- **Don't** occlude the WebGL2 Liquid Ring with centered badges or let muted text drop below `4.5:1` WCAG AA contrast on raised (`#202024`) surfaces.
- **Don't** import `motion/react`, `lucide-react`, or Studio modules into the standalone `overlay.html` bundle (`< 40 KB` gzipped budget).

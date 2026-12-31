# Specification: Audio-Reactive WebGL2 Liquid Ring Overlay & Floating Caption Pill

## Purpose

This specification defines VtoT's signature visual experience: a frameless, transparent, always-on-top **WebGL2 Fluid-Metaball Liquid Ring Overlay** grounded in the verified crimson fluid visual reference (`"Blood"` WebGL2 fluid aesthetic), driven at 60 fps by `voice-core` audio telemetry, paired with an optional glassmorphic **Live Floating Caption Pill** supporting auto-RTL/LTR Persian and English text.

---

## Requirements

### Requirement: 2D Viscoelastic Fluid-Metaball Ring Physics Engine
The visual engine (`LiquidRingEngine`, shared between `overlay.html` and Live Studio) SHALL run a zero-allocation CPU Structure-of-Arrays (`Float32Array`) viscoelastic particle simulation coupled to a hollow-ring attractor and surface-tension cohesion, completing physics in `< 0.25 ms/frame`.

#### Particle Topology & Pre-Allocated Buffers (`MAX_PARTICLES = 144`)
- **`RING` (`0..87`, 88 nodes):** Closed viscoelastic loop with base rest radius `R_0 = 0.50` in normalized `[-1.25, 1.25]` simulation space (canvas maps `[-1.0, 1.0]`) and base kernel radius `r_ring = 0.072`.
- **`FILAMENT_BRIDGE` (`88..103`, 16 pooled nodes):** Automatically inserted at stretched ring spans (`2.6 L_0 <= d < 4.2 L_0`) or pointer-pull necks to render glistening thin liquid tendrils before snapping and recoalescing.
- **`SATELLITE_DROPLET` (`104..143`, up to 24 active / 40 pool cap):** Detached glossy spherical beads (`r_drop ∈ [0.028, 0.052]`) launched ~70% outward and ~30% inward into the hollow aperture on speech transients, orbiting ballistically (`< 0.45 s`) before homing smoothly back into the ring via surface tension.
- **Zero Per-Frame GC:** All position, velocity, radius, excitation, lifetime, kind, and 16×16 spatial-hash arrays SHALL be pre-allocated once at engine initialization (`< 8 KB` total).

#### Core Force Laws (`2` substeps/frame, `dt_sub = min(dt, 1/30) * 0.5`)
1. **Asymmetric Hollow-Ring Potential:** Firm inner aperture wall (`k_in = 28.0`) preventing collapse into a solid blob, paired with supple outward stretch (`k_out = 14.0`) and harmonic radius modulation (`breathing` + azimuthal modes `k = 2, 3, 4`).
2. **Yielding Ring-Neighbor Viscoelastic Springs:** Rest length `L_0 = 2π R_0 / 88`; standard cohesion for `d < 2.6 L_0`, capillary thinning + bridge insertion for `2.6 L_0 <= d < 4.2 L_0`, temporary split and recoalescence for `d >= 4.2 L_0`.
3. **Short-Range Capillary Surface Tension, Soft Repulsion & XSPH Viscosity:** Evaluated over 3×3 spatial-hash cells (`h = 0.165`) to create syrupy fluid cohesion, rounded droplets, and sticky merge necks.
4. **Divergence-Free 2D Curl Noise:** Analytic curl advection scaled by audio `mid` energy for organic swirling flow.

#### Scenario: Zero-Allocation Physics Frame Execution
- **GIVEN** `LiquidRingEngine` running at 60 fps with 128 active particles (ring + active satellite droplets)
- **WHEN** `stepPhysics(dt, telemetry)` executes for 600 consecutive frames (10 seconds)
- **THEN** physics step execution SHALL stay `< 0.5 ms` p99 per frame and allocate zero temporary JS objects/arrays in the hot loop.

---

### Requirement: 2-Pass WebGL2 Glossy Liquid & Internal Micro-Grain Shader Pipeline
The renderer SHALL execute in exactly **2 draw calls per frame** using WebGL2 (`alpha: true`, `premultipliedAlpha: true`, `antialias: false`, `powerPreference: "low-power"`, DPR clamped to `min(devicePixelRatio, 2.0)`).

#### Pass 1 — Half-Resolution Density & Flow Field FBO (1 Instanced Draw Call)
- Offscreen FBO resolution: `max(128, round(backingW * 0.5))` with `GL_LINEAR`, `CLAMP_TO_EDGE`.
- **Format Probe Cascade:** Prefer `RGBA16F` (`HALF_FLOAT` via `EXT_color_buffer_float` / `EXT_color_buffer_half_float`, verified via `checkFramebufferStatus === FRAMEBUFFER_COMPLETE`, `uFieldScale = 1.0`); fall back cleanly to `RGBA8` (`uFieldScale = 0.20`, 8-tap Sobel gradient in Pass 2) on constrained drivers.
- **Unified Non-Negative Additive Packing (`gl.blendFunc(ONE, ONE)`):**
  - Instanced quad splats evaluate the C²-continuous compact Wyvill kernel `w = (1 - q)^3` (`q = dot(uv, uv) < 1.0`, zero seam artifacts in `∇φ`).
  - Writes `vec4(w, w*(0.5 + 0.5*vNorm.x), w*(0.5 + 0.5*vNorm.y), w*excitation) * uFieldScale` so velocity recovery is identical on `RGBA16F` and `RGBA8` without negative-value clamping.

#### Pass 2 — Full-Resolution Meniscus Shading & Premultiplied Alpha (1 Full-Screen Triangle)
1. **Early-Out & Analytic Iso-Surface AA:** Discard empty pixels (`phi < uIsoThreshold - 0.14`, skipping ~78% of fragments); smooth edge via `fwidth(phi)` (`uIsoThreshold = 0.85` steady-state) against fully transparent `(0, 0, 0, 0)` desktop background.
2. **Pseudo-3D Dome Normal (`N`):** Derived from screen-space density gradient `∇φ` and thickness dome profile, creating thick curved wet meniscus edges.
3. **Volumetric Crimson Meniscus Absorption:** Depth ramp from deep maroon-black rim AO (`uColorDeep`) → rich ruby meniscus (`uColorMid`) → luminous crimson body (`uColorBright`) → subsurface wrap-diffuse core (`uColorCore`), preserving high contrast over both dark and bright white desktop apps.
4. **Dual-Phase Flow-Advected Internal Micro-Grain Shimmer:** Vlachos dual-phase flowmap advection (`cycle = 1.6 s`, 180° offset phases) sampling 2-octave procedural sparkle grain strictly inside the fluid core (`thickness > 0.06`), modulated by particle `excitation` and `high` band energy — reproducing the fine glittering internal texture of the reference liquid without UV stretching.
5. **Dual-Light Wet Specular & Fresnel Rim:** Sharp rose-white wet highlight (`uSpecPower = 96.0`) from key light + secondary lower bounce rim + Schlick Fresnel (`F0 = 0.045`), tone-mapped with a gentle highlight shoulder and output as premultiplied RGBA (`vec4(rgb * outA, outA)`).

#### Flagship & Parameterized Theme Presets (Zero Shader Recompilation, 300 ms Uniform Crossfade)
| Theme Preset (`overlay.theme`) | Core Ramp (`Deep → Mid → Bright → Core`) | Specular / Grain | Viscosity |
| :--- | :--- | :--- | :--- |
| **`Crimson Liquid`** (`crimson_liquid`, *Default*) | `#38000A → #9E001C → #D90429 → #FF1E42` | `#FFE5EC` / `#FF6B81` | `0.20` |
| **`Obsidian Mercury`** (`obsidian_mercury`) | `#090B0F → #1F2430 → #4B5568 → #8E9BB0` | `#F8FAFC` / `#CBD5E1` | `0.24` |
| **`Neon Cyan`** (`neon_cyan`) | `#002233 → #006B8F → #00B4D8 → #48CAE4` | `#E0FBFC` / `#90E0EF` | `0.14` |

#### Scenario: Transparent Overlay Background Purity
- **GIVEN** the overlay window is rendered over a bright white document editor and over a dark IDE
- **WHEN** Pass 2 composites the liquid ring
- **THEN** all pixels outside the fluid iso-surface SHALL have exact alpha `0.0` (zero rectangular backing box, zero dark halo fringes, zero background starfield in overlay mode) and deep meniscus edge contrast SHALL keep the ring legible over light backgrounds.

---

### Requirement: 60 Hz Audio-Reactive Choreography & 6 Visual Lifecycle States
The overlay renderer SHALL consume 60 Hz `AudioTelemetryDto` imperatively from a mutable store (zero React `useState` re-renders at 60 Hz) with asymmetric attack/release envelopes and drive distinct fluid behavior per state:

| Visual State | Trigger | Liquid Behavior |
| :--- | :--- | :--- |
| **`Hidden`** | Overlay dismissed | `requestAnimationFrame` **completely cancelled** (`0.0%` CPU/GPU); window hidden |
| **`Appearing`** (`320 ms`) | Hotkey / start | Spring coalescence (`s: 0.25 → 1.0` with subtle `1.07` overshoot), `uIsoThreshold: 1.35 → 0.85` as beads fuse into ring |
| **`Listening`** | `state=listening`, `vadActive=false` | Calm organic breathing (`0.38 Hz`), gentle swirl (`0.22 rad/s`), soft waves, no droplet ejection |
| **`Speaking`** | `state=speaking` / `vadActive=true` | `low` → radial swell & elliptical stretch; `mid` → traveling surface waves, local necking & curl eddies; `high` / transients → splash impulses, 1–4 satellite droplets ejected inward/outward, boosted internal micro-grain shimmer (all scaled by user `reactivity ∈ [0.25, 2.0]`) |
| **`Processing`** | `state=processing` / EOU | Tighter vortex contraction (`s → 0.84`), faster spin (`1.65 rad/s`), 3-lobe pulse, `3×` droplet recapture pull |
| **`Dismissing`** (`280 ms`) | Stop / cancel / `state=error` | On `state=error`, briefly flash a `240 ms` damped crimson warning pulse before entering `Dismissing`. Centripetal collapse (`s → 0.18`), `uIsoThreshold: 0.85 → 1.55` dissolving into vanishing beads, fade to `0`, then halt `rAF` & hide window |

#### Scenario: Zero-CPU Idle Suspension & Single-Active-Canvas Invariant
- **GIVEN** the user dismisses the overlay (or switches away from the Live Studio view)
- **WHEN** the `Dismissing` animation finishes (280 ms)
- **THEN** `cancelAnimationFrame` SHALL stop all GPU work immediately, reducing overlay CPU/GPU consumption to `0.0%`
- **AND** at most ONE WebGL2 canvas instance across Overlay and Studio SHALL actively render at any point in time.

#### Scenario: WebGL2 Context Loss & Fallback Recovery
- **GIVEN** a GPU driver reset triggers `webglcontextlost` on the overlay canvas
- **WHEN** the event fires
- **THEN** the engine SHALL call `event.preventDefault()`, preserve CPU particle state, and rebuild shaders/FBO/VBO on `webglcontextrestored`
- **AND** if WebGL2 context creation is unavailable on the host GPU, it SHALL degrade gracefully to a lightweight Canvas2D crimson pulse ring.

---

### Requirement: Floating Live Caption Pill & Overlay Window Ergonomics
Captions default to off and the ring defaults to Compact. When enabled (`overlay.showCaption == true` / Rust `OverlayConfig.show_caption`), a subtle glassmorphic caption pill SHALL appear directly above the liquid ring inside the same frameless transparent overlay window.

#### Visual, BiDi & Ergonomic Rules
- **Window Sizing:** `520 × 330` logical px at Standard ring size (`220 px` ring + `12 px` gap + pill `min-w 140px`, `max-w 480px`, up to 3 visible lines with smooth scroll-up clipping); shrinks to `240 × 240` px when captions are toggled OFF (scaled proportionally for Compact `102 px` and Large `280 px` ring presets).
- **Glassmorphic Pill:** `rgba(12, 12, 16, 0.78)` with `backdrop-filter: blur(16px) saturate(140%)` scoped strictly to the pill DOM node (NEVER on the `<canvas>` wrapper; solid translucent fallback under `prefers-reduced-transparency`), `1px solid rgba(255,255,255,0.10)`, subtle crimson perimeter halo while speaking.
- **Auto-RTL/LTR & BiDi Safety:** Detect direction per active segment via UAX #9 first-strong character (Persian/Arabic → `dir="rtl"`, `Vazirmatn`; Latin → `dir="ltr"`, `Inter`), wrap mixed spans with `unicode-bidi: plaintext` + `<bdi>`, and tokenize on ASCII space `\u0020` ONLY so `\u200C` (ZWNJ) ligatures never break.
- **Committed vs. Draft Styling:**
  - **Committed:** Crisp `#F8FAFC` (`500` weight, `14.5px`, `line-height: 1.65`), subtle `140 ms` word entry (`opacity` + `translateY`).
  - **Draft (LTR):** Muted `rgba(248, 250, 252, 0.58)` + `italic`.
  - **Draft (RTL Persian):** Muted `rgba(248, 250, 252, 0.56)` + `400` weight + subtle dotted crimson underline (`rgba(217, 4, 41, 0.42)`) — strictly **NO CSS `italic`** on Persian script.
- **Auto-Fade & Non-Intrusive Positioning:** Pill auto-fades (`350 ms`) after configurable silence delay (default `3500 ms`). Anchor presets (`overlay.anchor`: `bottom_center` [default, `48 px` safe-area margin], `top_center`, `bottom_right`, `bottom_left`, plus drag-unlock `custom` stored as monitor-relative `(monitorId, xPct, yPct)`).
- **Focus & Click-Through Safety:** Overlay window MUST NEVER steal focus (`WS_EX_NOACTIVATE` on Windows; `KeyboardMode::None` on Wayland `gtk-layer-shell`) and MUST keep `set_ignore_cursor_events(true)` continuously unless the user explicitly enables `"Reposition Overlay"` unlock mode.

#### Scenario: Mixed Persian & English Live Caption Rendering
- **GIVEN** the user speaks `"تست WebGL2 خیلی خوب کار می‌کند"` while `overlay.showCaption` is enabled
- **WHEN** `Committed` words `"تست WebGL2"` and `Draft` words `"خیلی خوب کار می‌کند"` arrive via `vtot://transcript-update`
- **THEN** the pill SHALL select `dir="rtl"` with `Vazirmatn`, render `"WebGL2"` in intact LTR order via `<bdi>`, preserve `\u200C` inside `"می‌کند"`, and style the Persian draft without CSS italicization.

#### Scenario: Continuous voice-reactive liquid ring
- **GIVEN** the Crimson Liquid overlay is listening
- **WHEN** the speaker alternates between speech and silence
- **THEN** the liquid core SHALL remain a continuous ring. The ring surface, thickness and radius SHALL react directly to the audio bands and settle on silence. Reflections orbit the liquid without any external equalizer bars.

### Requirement: Frame-Paced Visibility-Aware WebGL2 & Fast-Path Physics
`LiquidRingEngine` SHALL auto-pause on `document.hidden`, pace rendering to `<= 60 fps`, cap canvas DPR at `<= 2.0`, early-out empty Pass 2 fragments before analytic silk ribbon and dilated aura calculations, execute a fast physics path when no droplets or pointer pull are active, and enforce Single-Active-Canvas and clean window hiding after both `Idle` and `Error` states.

#### Scenario: Idle, Hidden, or Errored Window Suspends Rendering Completely
- **GIVEN** a `LiquidRingEngine` instance is mounted in Studio or Overlay
- **WHEN** `document.hidden` becomes `true`, the overlay is active over any Studio tab, or the overlay finishes dismissing after `Idle` or `Error`
- **THEN** `requestAnimationFrame` SHALL stop immediately (`0.0%` CPU/GPU), at most one canvas SHALL render across the app, and the overlay window SHALL hide cleanly.

### Requirement: Zero-React Vanilla Overlay Bundle & Bounded Zero-Reflow Captions
The frameless `overlay.html` entrypoint SHALL execute as a zero-React Vanilla TypeScript bundle strictly `< 40 KB` gzipped using an overlay-only IPC client, bound caption DOM nodes with zero-reflow bottom pinning, and recover visibility automatically on early-boot `StateChanged` events.

#### Scenario: Overlay Bundle Stays Strictly Under 40 KB Gzipped
- **GIVEN** a production `pnpm build` of `apps/desktop`
- **WHEN** the total gzipped JS and CSS assets loaded by `overlay.html` are measured
- **THEN** the combined payload SHALL be strictly `< 40 KB` gzipped with zero React, Motion, or Studio preview runtime bundled.

### Requirement: Deterministic Overlay Anchor Positioning Across Hide and Show Cycles
The desktop shell SHALL compute and apply the configured overlay anchor geometry before showing the overlay window and re-assert the target anchor position immediately after `overlay.show()` on every show cycle so window managers (including GNOME Mutter / XWayland) NEVER relocate the floating ring to screen center.

#### Scenario: Repeated Dictation Cycles Preserve Bottom-Center Anchor on GNOME Wayland
- **GIVEN** `overlay.anchor` is set to `bottom_center` on Linux GNOME Wayland (XWayland backend)
- **WHEN** the user triggers dictation, finishes (hiding the overlay), and triggers dictation again
- **THEN** the floating Liquid Ring SHALL appear anchored at `bottom_center` with the 48 px safe margin on both first show and every subsequent show without jumping to the middle of the screen.

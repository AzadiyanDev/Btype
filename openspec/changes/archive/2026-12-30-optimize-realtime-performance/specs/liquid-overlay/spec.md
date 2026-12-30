## ADDED Requirements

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

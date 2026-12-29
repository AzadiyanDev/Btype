---
version: 1
slug: "apps-desktop-src-studio-studioapp-tsx"
primary_target: "apps/desktop/src/studio/StudioApp.tsx"
related_targets: ["apps/desktop/src/studio/Sidebar.tsx","apps/desktop/src/overlay/OverlayApp.tsx"]
---

# VtoT Desktop Studio Surface Brief

- **Scope:** Full redesign of VtoT Desktop Studio (`apps/desktop/src/studio/*`, `apps/desktop/src/styles/globals.css`, `apps/desktop/src/overlay/*`) plus complete settings audit & removal of model selection UI.
- **Mode:** Operate
- **Audience:** Bilingual Persian (RTL) & English (LTR) desktop users dictating locally on Linux and Windows.
- **Job:** Start/stop streaming dictation effortlessly, read/edit/copy/archive bilingual transcripts, calibrate microphone & Persian typography, configure the floating Liquid Ring overlay, shortcuts, typing behavior, and app preferences.
- **Constraints:** 100% offline (zero external font/network requests), bundle budgets (`overlay.html < 40 KB` gz, `index.html < 180 KB` gz), 0 React re-renders at 60 Hz telemetry, no model selection UI, full English LTR & Persian RTL support, Dark & Light themes.

## Direction contract

- **THESIS:** Strip VtoT Studio down to an ultra-quiet, hairline-divided matte graphite console where zero chrome competes with the single luminous centerpiece — the 60 Hz WebGL2 Liquid Ring — refusing neon-glow AI templates, nested card stacks, and model-management clutter.
- **OWN-WORLD:** Pure neutral graphite surface hierarchy (canvas `#111113`, sidebar `#0C0C0E`, raised surface `#17171A`, interactive hover `#202024`; matching crisp daylight paper light mode `#F7F7F8` / `#F0F0F2` / `#FFFFFF`), 1px hairlines (`8%` primary ink), three accessible text roles (≥ 4.5:1), Onest + Vazirmatn + JetBrains Mono (100% offline), Crimson (`#D90429` / `#E11D48` high-contrast) reserved strictly for active dictation state, primary action, and the Liquid Ring. Destructive actions stay visually isolated from primary controls.
- **STORY:** User immediately understands readiness and active shortcut, launches or tests live dictation from Studio without vertical scrolling, scans and searches bilingual history in aligned tabular rows, and configures Audio & Text, Overlay, Shortcuts & Typing, and General preferences through flat hairline-grouped rows.
- **FIRST VIEWPORT:** At `960 × 640`, a `212 px` quiet navigation rail (`Studio`, `History`, then `Audio & Text`, `Overlay`, `Shortcuts & Typing`, `General`, plus a calm readiness footer) pairs with a zero-scroll Studio split: a centered calm stage hosting the interactive `248 px` WebGL2 Liquid Ring above a single non-wrapping, collision-free control strip (`Start Dictation` + keycap, live 60 Hz VU meter, latency, language toggle, injection toggle) and an immediately visible, breathable bilingual Transcript Workbench.
- **FORM:** Winning challenger `digital-design-canon-dark-first-developer-console` (fused with VtoT's Crimson Liquid Ring and `brand-identity-canon-saville-catalog-sleeve` zero-double-labeling discipline), seed:4b24884b2bfa020a.
- **FINISH:** "unreviewed and undocumented is unfinished; this build ends with the finish review, the verdict, DESIGN.md, and every shipping raster carrying its provenance"

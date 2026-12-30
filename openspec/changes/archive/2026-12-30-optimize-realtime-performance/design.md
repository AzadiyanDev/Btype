# Technical Design: `optimize-realtime-performance`

## 1. End-to-End Real-Time Architecture

```text
Thread 1 (cpal RT callback)
  --[lock-free HeapRb #1, 0 alloc, SeqCst consumer_parked wake]-->
Thread 2 (vtot-dsp-worker, warm DspChain + TelemetryExtractor, AtomicU64 cfg version)
  ├── 60 Hz AudioTelemetry -> TelemetryMailbox -> TelemetryPump (AtomicBool visibility, 0 GTK round-trips)
  ├── Gated StateChanged (ONLY when frames_emitted > 0) -> EventPump
  └── 16 kHz mono PCM (direct when built_in_vad || PTT, else 300 ms pre-roll)
       --[lock-free HeapRb #2, 640-sample wake + AtomicBool stt_parked unpark]-->
Thread 3 (vtot-stt-worker, TinyAsrEngine beam=1 live + silence rollover <= 10s)
  ├── Frontier-Anchored StreamingStabilizer + 240 ms dwell promotion + LAG_WORDS=0 with tail
  ├── Zero-alloc O(n) PersianPostProcessor (pre-compiled replacements, expanded consonant-ه guard)
  └── Critical send() for Commit/StateChanged/Error; try_send() for pure-draft Partial
       --> EventPump (AtomicBool studio_focused, diffed/async Tray, spawn_blocking History)
            --> Thread 4 (vtot-injector-worker, coalesced Inject bursts, non-dropping EndDictation)
                 ├── Linux GNOME/X11 Tier 1b: Pre-warmed session-pinned IBus (cmd: begin/commit/end, 350 ms read timeout, per-session neg-cache)
                 ├── Linux Wayland Tier 2: Persistent XWayland arboard/x11rb (0 xclip forks, 0 wl-paste focus steals, --key-delay 0, PTT-modifier-safe defer/flush)
                 ├── Linux X11 Tier 2: Persistent x11rb connection + cached keycodes + XTest Alt release
                 └── Windows: Single atomic SendInput batch with interfering-modifier KEYUP + session-scoped clipboard restore
```

## 2. Key Algorithmic Designs

### 2.1 Frontier-Anchored `StreamingStabilizer` (`crates/voice-core/src/stt/stabilizer.rs`)

Instead of checking `injected_words[0..k] == norm_open[0..k]` verbatim, we maintain:
- `injected_words: Vec<String>` — exact post-processed tokens already sent to the OS cursor in the current utterance.
- `injected_norm: Vec<String>` — matching keys produced by `normalize_match_token()` (strip leading/trailing punctuation `،؛؟.,!?:»«"'()[]…`, fold Arabic `ي/ى→ی`, `ك→ک`, strip `\u{200C}` ZWNJ, lowercase).
- `suffix_stability: Vec<u8>` & `suffix_first_seen: Vec<Instant>` — tracked **relative to `frontier`** (starting at `frontier`, NOT index `0`) so retroactive edits before `frontier` NEVER reset stability of upcoming words.
- `committed_prefix_cache: String` — incrementally appended on `Commit` / cleared on `Replace`, making `full_committed_text()` O(utterance_len) instead of O(session_len).

**Frontier Resolution on `Partial { open, tail }`:**
1. Let `k = injected_words.len()`.
2. **Exact prefix (`k <= norm_open.len()` and `injected_words == norm_open[..k]`):** `frontier = k`.
3. **Trailing attachment on last injected word (`k > 0`, `k - 1 < norm_open.len()`, `injected_words[..k-1] == norm_open[..k-1]`):**
   If `norm_open[k - 1]` starts with `injected_words[k - 1]` and is strictly longer (e.g., `"دنیا"` → `"دنیا."` or `"کتاب"` → `"کتاب‌های"`), wait for 2-frame agreement (or dwell), emit ONLY the exact suffix (`&norm_open[k - 1][injected_words[k - 1].len()..]`), update `injected_words[k - 1]` & `injected_norm[k - 1]`, and continue from `frontier = k`.
4. **Fuzzy anchor alignment (handles retroactive punctuation, spelling correction, or ZWNJ token-count shift anywhere before `k`):**
   - Search a bounded window `[k.saturating_sub(4)..=(k + 4).min(norm_open.len())]` for the longest matching suffix anchor of `injected_norm` (try 3-gram, 2-gram, then 1-gram anchor ending at `injected_norm[k - 1]`).
   - Also handle the trailing-attachment variant at the anchor's last word (`norm_open[pos].starts_with(injected_words[k - 1])` or normalized prefix match).
   - If an anchor ends at index `end_idx`, set `frontier = end_idx` (marking `divergence_detected = true` once per utterance so Studio shows the clean text while OS cursor stays strictly append-only) and **immediately resume streaming words at `norm_open[frontier..]`**.
   - Fallback if `norm_open` was completely rewritten: `frontier = k.min(norm_open.len())` (never freezes forever).

**Locking & Dwell Promotion (`poll_dwell_commit`):**
- Effective lag: `lag = if !norm_tail.is_empty() { 0 } else { 1 }` (when `tail` has words, `open` is already >= 320 ms behind live audio, so holding back an extra word in `open` adds pure redundant latency).
- Holdback guard: while `limit > frontier`:
  - Decrement `limit` if `norm_open[limit - 1]` is a holdback prefix (`می`, `نمی`, multi-word voice command starter, literal escape).
  - Decrement `limit` if `limit < norm_open.len()` and `norm_open[limit]` is a Persian suffix (`ها`, `های`, `تر`, `ترین`, `ام`, `است`, ...) or closing punctuation/voice command that could fuse onto `norm_open[limit - 1]`.
  - Also hold back the trailing word if `norm_open[limit - 1]` ends with `"..."` (TinyASR unfinished-pause ellipsis marker, never meant to be committed!).
- A word at `frontier + rel` locks immediately when `suffix_stability[rel] >= 2` OR `now.duration_since(suffix_first_seen[rel]) >= Duration::from_millis(240)`.
- During a pause (`tail.is_empty()` and `vad_silent_ms >= 350`), `poll_dwell_commit()` sets `lag = 0` (still honoring prefix/ellipsis holdback) so the final word of a spoken clause appears smoothly without waiting for `1.6 s` silence or key release.

### 2.2 Proactive Utterance Rollover for No-EOU Models (`crates/voice-core/src/pipeline.rs`)

Because `fa.tzf.gz` and `en-fa.tzf.gz` both report `has_eou == false`, `tinyasr::Session` keeps a single `open` window up to 20 seconds (`CAP = 20 * SR`), causing $O(T^2)$ Zapformer re-decode slowdowns.
- In `run_scoped_stt_session`, track `segment_audio_samples` (samples pushed since the last `Commit` or rollover) and `quiet_samples` (samples elapsed while `dsp_vad_active == false`).
- When `!engine_caps.emits_eou` AND `segment_audio_samples >= 8 * 16_000` (8 s) AND `quiet_samples >= 6 * 640` (240 ms) — or hard ceiling `segment_audio_samples >= 14 * 16_000` during any 120 ms quiet dip:
  - Call `session.finish()`, feed resulting `Commit` into `stabilizer` (preserving session continuity & `full_committed`), drop `session`, and create a fresh `engine.create_session(&session_cfg)` seamlessly.
  - Because `TinyAsrEngine::create_session` only allocates small streaming state (~2 ms, zero weight copies), the speaker experiences zero audio gap while `redecode()` stays bounded under 8–10 seconds!

### 2.3 Session-Pinned IBus + Coalesced PTT-Safe Injection (`apps/desktop/src-tauri/src/injector/`)

1. **`ibus_helper.py` Protocol v2:**
   - Commands: `{"cmd": "begin"}`, `{"cmd": "commit", "text": "..."}`, `{"cmd": "end"}`, `{"cmd": "shutdown"}`.
   - On `begin`: set `self.session_active = True`, cancel `idle_timer`/`end_timer`, capture `saved_prev` once (caching GNOME XKB fallback without blocking `commit`), and asynchronously activate `btype-input` immediately so by the time word #1 locks (~300–500 ms later), `active_engine.is_ready` is ALREADY `True` (`< 2 ms` commit!).
   - While `self.session_active == True`: `IDLE_RESTORE_MS` is disabled (only a 30 s crash watchdog runs); natural 500–2000 ms pauses NEVER tear down `btype-input`.
   - On `end`: set `self.session_active = False`, wait `END_FLUSH_MS = 20 ms`, restore `saved_prev` cleanly.
   - Serialize restore-in-flight (`self.restoring_prev`) so a rapid `begin`/`commit` cancels/chains cleanly after restore without racing.
   - Lower `ACTIVATE_TIMEOUT_MS` from `260 ms` to `130 ms` and if `active_engine` is `enabled` when timeout fires (some toolkits emit `enable` without `focus_in`), verify before failing.
2. **Rust `IbusBridge` (`linux_ibus.rs`):**
   - Pre-spawn on `InjectorWorker` thread startup (eliminates separate `probe_ibus_daemon` Python spawn + 300 ms word-1 cold start).
   - Dedicated reader thread -> `crossbeam_channel::Receiver<String>` so `send_cmd` enforces `recv_timeout(Duration::from_millis(350))`, killing & respawning a hung helper cleanly.
   - Per-session negative cache (`ibus_failed_this_session: bool`, reset on `BeginDictation`): on apps that reject IBus `text-input-v3`, only the first attempt probes (<= 130 ms); every remaining chunk in the session goes straight to Tier 2 with **0 ms IBus penalty**.
3. **Coalesced `InjectorWorker` + Session-Scoped Clipboard + PTT Modifier Safety:**
   - Before executing `WorkerCmd::Inject(mut req)`, drain all consecutive immediately-queued `WorkerCmd::Inject` messages with matching mode/flags via `try_recv()` and concatenate their `text` into one atomic injection.
   - Expose `hotkeys::is_ptt_modifier_held() -> bool` (`AtomicBool` updated in `hotkeys.rs`).
   - On GNOME Wayland:
     - Never fall through from `xclip`/`arboard` to `wl-paste` or `wl-copy --clear` when `use_x_selection() == true` (eliminates focus steals on empty clipboards).
     - Use persistent `XWAYLAND_CLIPBOARD` (`arboard`) + persistent `x11rb` connection for reading text, checking `TARGETS`, and clearing — **0 `xclip` subprocesses**.
     - Pass `--key-delay 0 --key-hold 0` to `ydotool key`.
     - If Tier 1 (`wtype`) and Tier 1b (`IBus`) both fail AND `is_ptt_modifier_held() == true`, buffer the pending Tier-2 text inside `InjectorWorker` (coalesced!) and flush it in ONE atomic paste on `EndDictation` (immediately after `Right Alt` goes up) so `ydotool` NEVER fires a corrupted `Ctrl+Alt+V` that loses words!
     - Snapshot clipboard ONCE per Tier-2 dictation session and restore ONCE on `EndDictation` (or 350 ms idle), instead of snapshot + 180 ms sleep + restore per word!

### 2.4 Zero-React Vanilla TS Overlay & Optimized WebGL2 (`apps/desktop/src/overlay/`, `src/liquid/`)

- Replace `overlayMain.tsx` + `OverlayApp.tsx` + `CaptionPill.tsx` with a lean vanilla TypeScript DOM controller (`overlayMain.ts`, zero React/ReactDOM imports!) using a dedicated `src/shared/overlayIpc.ts` (containing ONLY the 6 overlay IPC hooks, with dev-only preview mocks gated by `import.meta.env.DEV`).
- Expected `overlay.html` gzip size: `~19–24 KB` gz (vs `95.9 KB` gz before — **>75% smaller**, strictly under `< 40 KB` gz!).
- `LiquidRingEngine.ts`:
  - `document.visibilitychange` auto-pause when `document.hidden === true`.
  - 60 fps frame pacing cap (`MIN_FRAME_INTERVAL_MS = 15.5`) so 120/144/165 Hz displays never burn 2.5× GPU/CPU work.
  - Restore DPR cap `Math.min(window.devicePixelRatio || 1, 2)` (with `1.5` floor for compact `<= 140 px` on 1× screens so edges stay crisp while cutting pixel fill rate by 56–75%).
  - `shaders.ts`: Gate analytic silk ribbon trig behind `abs(r - rRing) < 0.26` and 4-tap dilated aura behind `phi > 0.008 || abs(r - rRing) < 0.26`, discarding empty pixels immediately (~70% fragment work saved).
  - `physics.ts`: When `!pointerActive && activeDropletCount === 0`, skip the 16×16 spatial hash rebuild, 3×3 XSPH pairwise loop, and `updateFilamentBridges()` scan, and run 1 analytical substep instead of 2 (>75% CPU reduction).
- `StudioApp.tsx` & Views:
  - Move `btype://transcript-update` into a lightweight `transcriptStore` (external pub/sub) consumed only by `LiveStudioView`, eliminating 15–30 Hz root Studio re-renders.
  - Debounce slider `updateConfig` writes (180 ms + flush on release + monotonic request sequence in `handleUpdateConfig`), and in Rust only call `apply_overlay_geometry()` when geometry-affecting fields actually changed.
  - Remove `motion` package usage from `StudioApp` (replace with crisp CSS transitions respecting `prefers-reduced-motion`), saving ~28 KB gz.
  - Fix `TelemetryStore` single-stage smoothing + zeroing `smoothed` on `idle`; suspend `AudioContext` 250 ms after cues; paginate `HistoryView` + cache `Intl.DateTimeFormat` + hoist day boundaries; fix `ShortcutsTypingView` physical `e.code` mapping & `Super+L` reservation.

## 3. Risks & Mitigations

- **Risk:** `beam = 1` vs `beam = 4` Persian accuracy difference on `fa.tzf.gz`.
  - **Mitigation:** Benchmark `beam = 1`, `beam = 2`, and `beam = 4` directly on `fa.tzf.gz` in release mode on this host CPU during verification; `beam = 1` or `2` is only used if RTF stays `< 0.15` while maintaining full Persian accuracy (and final utterance `finish()` still runs full context).
- **Risk:** Proactive silence rollover splitting mid-sentence if silence threshold is too short.
  - **Mitigation:** Only trigger rollover after `>= 8 s` of open audio AND `>= 360 ms` of silence (or `>= 14 s` + `>= 120 ms` dip), and keep `StreamingStabilizer`'s session state intact so the user sees seamless continuous text with zero visual glitch.
- **Risk:** Vanilla TS overlay breaking existing CSS classes or browser preview mode.
  - **Mitigation:** Preserve exact DOM class names (`.vtot-overlay-stage`, `.vtot-ring-shell`, `.vtot-caption-pill`, `.vtot-caption-viewport`, `.vtot-committed-word`, `.vtot-draft-fa`, `.vtot-draft-ltr`, `.vtot-notice-chip`) and dev-only preview buttons behind `import.meta.env.DEV`, and verify with `tsc --noEmit` + `pnpm build` + gzip size inspection.

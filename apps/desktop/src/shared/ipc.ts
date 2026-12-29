import { Channel, invoke as rawInvoke } from '@tauri-apps/api/core';

/**
 * Wraps Tauri v2 `invoke` so structured Rust `AppError` JSON rejections (`{ code, message }`)
 * are always normalized into real `Error` instances (`err instanceof Error === true`).
 */
async function invoke<T>(cmd: string, args?: Record<string, unknown>): Promise<T> {
  try {
    return await rawInvoke<T>(cmd, args);
  } catch (err) {
    if (err instanceof Error) {
      throw err;
    }
    if (typeof err === 'string') {
      throw new Error(err);
    }
    if (err && typeof err === 'object') {
      const rec = err as Record<string, unknown>;
      const msg = typeof rec.message === 'string' ? rec.message : JSON.stringify(err);
      const code = typeof rec.code === 'string' ? rec.code : null;
      const wrapped = new Error(code ? `[${code}] ${msg}` : msg);
      wrapped.name = code ?? 'IpcError';
      throw wrapped;
    }
    throw new Error('Unexpected backend IPC error');
  }
}
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { foldPersianSearch } from './bidi';
import {
  DEFAULT_APP_CONFIG,
  mergeAppConfig,
  type AppConfig,
  type AppConfigPatch,
  type AudioDeviceInfo,
  type AudioTelemetry,
  type DictationSource,
  type EngineStatus,
  type HistoryExportFormat,
  type HistoryItem,
  type HistoryQuery,
  type InjectionNotice,
  type ModelInfo,
  type OverlayLifecycleEvent,
  type PipelineState,
  type PlatformCapabilities,
  type SaveHistoryInput,
  type TranscriptDelta,
} from './types';

export const EVENT_STATE_CHANGED = 'btype://state-changed';
export const EVENT_TRANSCRIPT_UPDATE = 'btype://transcript-update';
export const EVENT_INJECTION_NOTICE = 'btype://injection-notice';
export const EVENT_CONFIG_UPDATED = 'btype://config-updated';
export const EVENT_OVERLAY_LIFECYCLE = 'btype://overlay-lifecycle';

export function isTauri(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

// ============================================================================
// Browser Preview Fallback Runtime (active strictly when `!isTauri()`)
// ============================================================================

type PreviewEventMap = {
  [EVENT_STATE_CHANGED]: PipelineState;
  [EVENT_TRANSCRIPT_UPDATE]: TranscriptDelta;
  [EVENT_INJECTION_NOTICE]: InjectionNotice;
  [EVENT_CONFIG_UPDATED]: AppConfig;
  [EVENT_OVERLAY_LIFECYCLE]: OverlayLifecycleEvent;
};

type PreviewListeners = {
  [K in keyof PreviewEventMap]: Set<(payload: PreviewEventMap[K]) => void>;
};

const PREVIEW_CONFIG_KEY = 'vtot.preview.config.v1';

class BrowserPreviewRuntime {
  public config: AppConfig;
  public state: PipelineState = 'idle';
  public micTestActive = false;
  public overlayDragUnlocked = false;
  public models: ModelInfo[] = [
    {
      id: 'tinyasr-fa-tzf7',
      name: 'Zapformer Persian (fa.tzf.gz)',
      backend: 'tinyasr',
      path: '~/.local/share/vtot/models/fa.tzf.gz',
      languages: ['fa'],
      diskSizeBytes: 36_840_000,
      estimatedRamMb: 46,
      loaded: true,
    },
    {
      id: 'tinyasr-en-tzf7',
      name: 'Zapformer English (en.tzf.gz)',
      backend: 'tinyasr',
      path: '~/.local/share/vtot/models/en.tzf.gz',
      languages: ['en'],
      diskSizeBytes: 34_120_000,
      estimatedRamMb: 42,
      loaded: false,
    },
    {
      id: 'mock-bilingual',
      name: 'Mock Streaming Engine (Dev)',
      backend: 'mock',
      path: null,
      languages: ['fa', 'en'],
      diskSizeBytes: 0,
      estimatedRamMb: 2,
      loaded: false,
    },
  ];

  public audioDevices: AudioDeviceInfo[] = [
    {
      id: 'default-usb-mic',
      name: 'Studio Condenser USB Microphone',
      isDefault: true,
      defaultSampleRateHz: 48000,
      channels: 1,
    },
    {
      id: 'builtin-array',
      name: 'Built-in Digital Mic Array',
      isDefault: false,
      defaultSampleRateHz: 48000,
      channels: 2,
    },
    {
      id: 'bt-hfp-headset',
      name: 'Bluetooth Hands-Free (HFP 16 kHz)',
      isDefault: false,
      defaultSampleRateHz: 16000,
      channels: 1,
    },
  ];

  public history: HistoryItem[] = [];
  private deletedHistory = new Map<string, HistoryItem>();

  private telemetryCallbacks = new Set<(frame: AudioTelemetry) => void>();
  private telemetryTimer: number | null = null;
  private transcriptTimer: number | null = null;
  private sessionCounter = 0;
  private sessionStartMs = 0;
  private activeSessionId = 'preview-0';
  private simPhase = 0;

  private readonly listeners: PreviewListeners = {
    [EVENT_STATE_CHANGED]: new Set(),
    [EVENT_TRANSCRIPT_UPDATE]: new Set(),
    [EVENT_INJECTION_NOTICE]: new Set(),
    [EVENT_CONFIG_UPDATED]: new Set(),
    [EVENT_OVERLAY_LIFECYCLE]: new Set(),
  };

  constructor() {
    this.config = this.loadConfig();
    this.seedHistory();
  }

  private loadConfig(): AppConfig {
    try {
      const raw = window.localStorage.getItem(PREVIEW_CONFIG_KEY);
      if (raw) {
        const parsed = JSON.parse(raw) as AppConfigPatch;
        return mergeAppConfig(DEFAULT_APP_CONFIG, parsed);
      }
    } catch {
      // Ignore storage access errors in restricted previews
    }
    return mergeAppConfig(DEFAULT_APP_CONFIG, {});
  }

  private persistConfig(): void {
    try {
      window.localStorage.setItem(PREVIEW_CONFIG_KEY, JSON.stringify(this.config));
    } catch {
      // Ignore storage access errors
    }
  }

  private seedHistory(): void {
    const now = Date.now();
    const hour = 3_600_000;
    const day = 86_400_000;
    const samples: Array<Omit<HistoryItem, 'searchFolded' | 'wordCount'>> = [
      {
        id: '0194f000-0001-7000-8000-000000000001',
        createdAtMs: now - 14 * 60_000,
        durationMs: 6400,
        language: 'mixed',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'clipboard_safe',
        rawText: 'تست WebGL2 خیلی خوب کار می کند و متن فارسی بدون مشکل تایپ می شود.',
        formattedText: 'تست WebGL2 خیلی خوب کار می‌کند و متن فارسی بدون مشکل تایپ می‌شود.',
      },
      {
        id: '0194f000-0002-7000-8000-000000000002',
        createdAtMs: now - 2 * hour,
        durationMs: 4200,
        language: 'en',
        modelId: 'tinyasr-en-tzf7',
        injectionMode: 'auto_type',
        rawText: 'Ship the two pass metaball shader with premultiplied alpha.',
        formattedText: 'Ship the two-pass metaball shader with premultiplied alpha.',
      },
      {
        id: '0194f000-0003-7000-8000-000000000003',
        createdAtMs: now - day - 3 * hour,
        durationMs: 9100,
        language: 'fa',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'clipboard_safe',
        rawText: 'سلام، یادداشت جلسه امروز درباره معماری صوتی آفلاین و کاهش مصرف حافظه است.',
        formattedText:
          'سلام، یادداشت جلسه امروز درباره معماری صوتی آفلاین و کاهش مصرف حافظه است.',
      },
      {
        id: '0194f000-0004-7000-8000-000000000004',
        createdAtMs: now - 4 * day,
        durationMs: 5300,
        language: 'mixed',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'overlay_only',
        rawText: 'در Rust از ringbuf برای انتقال قفل آزاد صدا استفاده می کنیم.',
        formattedText: 'در Rust از ringbuf برای انتقال قفل‌آزاد صدا استفاده می‌کنیم.',
      },
    ];

    this.history = samples.map((s) => ({
      ...s,
      searchFolded: foldPersianSearch(s.formattedText),
      wordCount: s.formattedText.trim().split(/\s+/).filter(Boolean).length,
    }));
  }

  public emit<K extends keyof PreviewEventMap>(
    event: K,
    payload: PreviewEventMap[K],
  ): void {
    this.listeners[event].forEach((cb) => cb(payload));
  }

  public on<K extends keyof PreviewEventMap>(
    event: K,
    cb: (payload: PreviewEventMap[K]) => void,
  ): UnlistenFn {
    this.listeners[event].add(cb);
    return () => {
      this.listeners[event].delete(cb);
    };
  }

  public subscribeTelemetry(cb: (frame: AudioTelemetry) => void): () => void {
    this.telemetryCallbacks.add(cb);
    this.ensureTelemetryLoop();
    return () => {
      this.telemetryCallbacks.delete(cb);
      if (this.telemetryCallbacks.size === 0 && this.telemetryTimer !== null) {
        window.clearInterval(this.telemetryTimer);
        this.telemetryTimer = null;
      }
    };
  }

  private ensureTelemetryLoop(): void {
    if (this.telemetryTimer !== null) return;
    this.telemetryTimer = window.setInterval(() => {
      if (this.telemetryCallbacks.size === 0) return;
      const active =
        this.micTestActive ||
        this.state === 'listening' ||
        this.state === 'speaking' ||
        this.state === 'processing';
      if (!active) return;

      this.simPhase += 0.01667;
      const t = this.simPhase;
      const isSpeaking = this.state === 'speaking' || this.micTestActive;
      const syllable = Math.max(0, Math.sin(t * 7.2) * Math.sin(t * 2.3 + 0.6));
      const transient = Math.pow(Math.max(0, Math.sin(t * 15.5) * Math.cos(t * 4.1)), 6);

      const rms = isSpeaking
        ? Math.min(0.95, 0.16 + 0.52 * syllable + 0.24 * transient)
        : this.state === 'processing'
          ? 0.06
          : 0.03 + 0.02 * Math.sin(t * 2.5);
      const low = isSpeaking
        ? Math.min(0.95, 0.18 + 0.58 * syllable)
        : 0.02;
      const mid = isSpeaking
        ? Math.min(0.95, 0.14 + 0.62 * Math.abs(Math.sin(t * 5.8 + 1.0)) * syllable)
        : 0.02;
      const high = isSpeaking
        ? Math.min(0.95, 0.08 + 0.45 * transient + 0.25 * syllable)
        : 0.01;

      const selectedDev = this.audioDevices.find(
        (d) => d.id === this.config.audio.deviceId,
      ) ?? this.audioDevices[0];
      const rnnoiseActive =
        this.config.audio.rnnoiseEnabled &&
        (selectedDev?.defaultSampleRateHz ?? 48000) >= 24000;

      const frame: AudioTelemetry = {
        timestampMs: Date.now(),
        rms,
        low,
        mid,
        high,
        vadActive: isSpeaking && rms > 0.14,
        clipped: rms > 0.92,
        rnnoiseActive,
        state: this.state,
        latencyMs: this.state === 'speaking' ? 148 : 0,
      };
      this.telemetryCallbacks.forEach((cb) => cb(frame));
    }, 16);
  }

  public startDictation(): void {
    if (this.state === 'listening' || this.state === 'speaking') return;
    this.sessionCounter += 1;
    this.activeSessionId = `preview-${this.sessionCounter}`;
    this.sessionStartMs = Date.now();
    this.setState('listening');
    this.emit(EVENT_OVERLAY_LIFECYCLE, { action: 'appear' });

    const lang = this.config.stt.languageMode;
    const steps: Array<{
      committed: string;
      delta: string | null;
      open: string;
      tail: string;
      detected: string;
      latency: number;
    }> =
      lang === 'en'
        ? [
            {
              committed: '',
              delta: null,
              open: 'Streaming offline',
              tail: 'voice to text',
              detected: 'en',
              latency: 132,
            },
            {
              committed: 'Streaming offline',
              delta: 'Streaming offline',
              open: 'voice to text',
              tail: 'with liquid',
              detected: 'en',
              latency: 148,
            },
            {
              committed: 'Streaming offline voice to text',
              delta: ' voice to text',
              open: 'with liquid crimson',
              tail: 'precision.',
              detected: 'en',
              latency: 141,
            },
          ]
        : [
            {
              committed: '',
              delta: null,
              open: 'تست WebGL2',
              tail: 'خیلی خوب',
              detected: 'fa',
              latency: 138,
            },
            {
              committed: 'تست WebGL2',
              delta: 'تست WebGL2',
              open: 'خیلی خوب کار',
              tail: 'می‌کند',
              detected: 'fa',
              latency: 152,
            },
            {
              committed: 'تست WebGL2 خیلی خوب',
              delta: ' خیلی خوب',
              open: 'کار می‌کند و',
              tail: 'دقیق است.',
              detected: 'fa',
              latency: 144,
            },
          ];

    let stepIdx = 0;
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
    }
    this.transcriptTimer = window.setInterval(() => {
      if (this.state !== 'listening' && this.state !== 'speaking') {
        if (this.transcriptTimer !== null) {
          window.clearInterval(this.transcriptTimer);
          this.transcriptTimer = null;
        }
        return;
      }
      if (this.state === 'listening') {
        this.setState('speaking');
      }
      const step = steps[stepIdx];
      if (!step) return;
      this.emit(EVENT_TRANSCRIPT_UPDATE, {
        sessionId: this.activeSessionId,
        utteranceId: 1,
        committedDelta: step.delta,
        fullCommitted: step.committed,
        draftOpen: step.open,
        draftTail: step.tail,
        detectedLanguage: step.detected,
        isReplace: false,
        latencyMs: step.latency,
      });
      stepIdx = (stepIdx + 1) % steps.length;
    }, 950);
  }

  public stopDictation(): void {
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
      this.transcriptTimer = null;
    }
    if (this.state === 'idle') return;
    this.setState('processing');
    const lang = this.config.stt.languageMode;
    const finalText =
      lang === 'en'
        ? 'Streaming offline voice to text with liquid crimson precision.'
        : 'تست WebGL2 خیلی خوب کار می‌کند و دقیق است.';

    window.setTimeout(() => {
      this.emit(EVENT_TRANSCRIPT_UPDATE, {
        sessionId: this.activeSessionId,
        utteranceId: 1,
        committedDelta: null,
        fullCommitted: finalText,
        draftOpen: '',
        draftTail: '',
        detectedLanguage: lang === 'en' ? 'en' : 'fa',
        isReplace: true,
        latencyMs: 136,
      });
      if (this.config.history.saveHistory) {
        this.saveHistory({
          durationMs: Math.max(1200, Date.now() - this.sessionStartMs),
          language: lang === 'en' ? 'en' : 'mixed',
          modelId: this.config.stt.activeModelId,
          injectionMode: this.config.injection.mode,
          rawText: finalText,
          formattedText: finalText,
        });
      }
      this.setState('idle');
      this.emit(EVENT_OVERLAY_LIFECYCLE, { action: 'dismiss' });
    }, 420);
  }

  public cancelDictation(): void {
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
      this.transcriptTimer = null;
    }
    this.setState('idle');
    this.emit(EVENT_OVERLAY_LIFECYCLE, { action: 'dismiss' });
  }

  public setState(next: PipelineState): void {
    this.state = next;
    this.emit(EVENT_STATE_CHANGED, next);
  }

  public updateConfig(patch: AppConfigPatch): AppConfig {
    this.config = mergeAppConfig(this.config, patch);
    this.persistConfig();
    this.emit(EVENT_CONFIG_UPDATED, this.config);
    return this.config;
  }

  public saveHistory(input: SaveHistoryInput): HistoryItem {
    const item: HistoryItem = {
      id: `preview-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      createdAtMs: Date.now(),
      durationMs: input.durationMs,
      language: input.language,
      modelId: input.modelId,
      injectionMode: input.injectionMode,
      rawText: input.rawText,
      formattedText: input.formattedText,
      searchFolded: foldPersianSearch(input.formattedText),
      wordCount: input.formattedText.trim().split(/\s+/).filter(Boolean).length,
    };
    this.history = [item, ...this.history];
    return item;
  }

  public deleteHistory(id: string): void {
    const found = this.history.find((h) => h.id === id);
    if (found) {
      this.deletedHistory.set(id, found);
      this.history = this.history.filter((h) => h.id !== id);
    }
  }

  public restoreHistory(id: string): HistoryItem {
    const item = this.deletedHistory.get(id);
    if (!item) {
      throw new Error(`History item ${id} not found for restore`);
    }
    this.deletedHistory.delete(id);
    this.history = [item, ...this.history].sort((a, b) => b.createdAtMs - a.createdAtMs);
    return item;
  }

  public clearHistory(): number {
    const count = this.history.length;
    this.history = [];
    this.deletedHistory.clear();
    return count;
  }

  public resetConfig(): AppConfig {
    this.config = mergeAppConfig(DEFAULT_APP_CONFIG, {});
    this.persistConfig();
    this.emit(EVENT_CONFIG_UPDATED, this.config);
    return this.config;
  }
}

let previewSingleton: BrowserPreviewRuntime | null = null;
function getPreview(): BrowserPreviewRuntime {
  if (!previewSingleton) {
    previewSingleton = new BrowserPreviewRuntime();
  }
  return previewSingleton;
}

// ============================================================================
// Typed Tauri v2 Commands
// ============================================================================

export async function subscribeTelemetry(
  onFrame: (frame: AudioTelemetry) => void,
): Promise<() => void> {
  if (!isTauri()) {
    return getPreview().subscribeTelemetry(onFrame);
  }
  const channel = new Channel<AudioTelemetry>();
  let active = true;
  channel.onmessage = (msg) => {
    if (active) onFrame(msg);
  };
  await invoke<void>('subscribe_telemetry', { onEvent: channel });
  return () => {
    active = false;
  };
}

export async function startDictation(
  source: DictationSource = 'studio',
): Promise<void> {
  if (!isTauri()) {
    getPreview().startDictation();
    return;
  }
  await invoke<void>('start_dictation', { source });
}

export async function stopDictation(): Promise<void> {
  if (!isTauri()) {
    getPreview().stopDictation();
    return;
  }
  await invoke<void>('stop_dictation');
}

export async function cancelDictation(): Promise<void> {
  if (!isTauri()) {
    getPreview().cancelDictation();
    return;
  }
  await invoke<void>('cancel_dictation');
}

export async function getEngineStatus(): Promise<EngineStatus> {
  if (!isTauri()) {
    const p = getPreview();
    const active = p.models.find((m) => m.loaded) ?? null;
    return {
      backend: active?.backend ?? 'mock',
      activeModelId: active?.id ?? null,
      activeModelName: active?.name ?? null,
      loaded: Boolean(active),
      estimatedRamMb: active?.estimatedRamMb ?? 0,
      state: p.state,
      supportedLanguages: active?.languages ?? ['fa', 'en'],
      rnnoiseActive: p.config.audio.rnnoiseEnabled,
    };
  }
  return invoke<EngineStatus>('get_engine_status');
}

export async function listModels(): Promise<ModelInfo[]> {
  if (!isTauri()) {
    return [...getPreview().models];
  }
  return invoke<ModelInfo[]>('list_models');
}

export async function loadModel(modelId: string): Promise<ModelInfo> {
  if (!isTauri()) {
    const p = getPreview();
    let target: ModelInfo | undefined;
    p.models = p.models.map((m) => {
      const loaded = m.id === modelId;
      const updated = { ...m, loaded };
      if (loaded) target = updated;
      return updated;
    });
    if (!target) throw new Error(`Model not found: ${modelId}`);
    p.updateConfig({ stt: { activeModelId: target.id } });
    return target;
  }
  return invoke<ModelInfo>('load_model', { modelId });
}

export async function unloadModel(): Promise<void> {
  if (!isTauri()) {
    const p = getPreview();
    p.models = p.models.map((m) => ({ ...m, loaded: false }));
    return;
  }
  await invoke<void>('unload_model');
}

export async function importModel(path: string): Promise<ModelInfo> {
  if (!isTauri()) {
    const p = getPreview();
    const trimmed = path.trim();
    const base = trimmed.split(/[/\\]/).pop() || 'custom-model.tzf.gz';
    const created: ModelInfo = {
      id: `custom-${Date.now()}`,
      name: `Imported (${base})`,
      backend: 'tinyasr',
      path: trimmed,
      languages: base.toLowerCase().includes('en') ? ['en'] : ['fa'],
      diskSizeBytes: 35_000_000,
      estimatedRamMb: 44,
      loaded: false,
    };
    p.models = [...p.models, created];
    return created;
  }
  return invoke<ModelInfo>('import_model', { path });
}

export async function listAudioDevices(): Promise<AudioDeviceInfo[]> {
  if (!isTauri()) {
    return [...getPreview().audioDevices];
  }
  return invoke<AudioDeviceInfo[]>('list_audio_devices');
}

export async function setAudioDevice(deviceId: string | null): Promise<void> {
  if (!isTauri()) {
    getPreview().updateConfig({ audio: { deviceId } });
    return;
  }
  await invoke<void>('set_audio_device', { deviceId });
}

export async function startMicTest(): Promise<void> {
  if (!isTauri()) {
    getPreview().micTestActive = true;
    return;
  }
  await invoke<void>('start_mic_test');
}

export async function stopMicTest(): Promise<void> {
  if (!isTauri()) {
    getPreview().micTestActive = false;
    return;
  }
  await invoke<void>('stop_mic_test');
}

export async function getConfig(): Promise<AppConfig> {
  if (!isTauri()) {
    return getPreview().config;
  }
  return invoke<AppConfig>('get_config');
}

export async function updateConfig(patch: AppConfigPatch): Promise<AppConfig> {
  if (!isTauri()) {
    return getPreview().updateConfig(patch);
  }
  return invoke<AppConfig>('update_config', { patch });
}

export async function getPlatformCapabilities(): Promise<PlatformCapabilities> {
  if (!isTauri()) {
    return {
      os: 'linux',
      displayServer: 'wayland',
      activeInjectorTier: 'IBus direct (zero-clipboard)',
      availableInjectorTiers: [
        'ibus_direct',
        'wtype',
        'clipboard_swap + ydotool',
        'clipboard_only',
      ],
      supportsAutoType: true,
      supportsActiveWindowQuery: false,
      waylandPortalStatus: 'available',
      cliTriggerCommand: 'btype --toggle',
      nvidiaDetected: false,
      dmabufDisabled: false,
      defaultClipboardRestoreDelayMs: 180,
    };
  }
  return invoke<PlatformCapabilities>('get_platform_capabilities');
}

export async function listHistory(query: HistoryQuery = {}): Promise<HistoryItem[]> {
  if (!isTauri()) {
    const p = getPreview();
    const foldedQ = foldPersianSearch((query.query ?? '').trim());
    const lang = query.language && query.language !== 'all' ? query.language : null;
    const filtered = p.history.filter((item) => {
      if (lang && item.language !== lang) return false;
      if (!foldedQ) return true;
      const hay = item.searchFolded ?? foldPersianSearch(item.formattedText);
      return hay.includes(foldedQ);
    });
    const offset = query.offset ?? 0;
    const limit = query.limit ?? 500;
    return filtered.slice(offset, offset + limit);
  }
  return invoke<HistoryItem[]>('list_history', { query });
}

export async function saveHistoryItem(
  input: SaveHistoryInput,
): Promise<HistoryItem> {
  if (!isTauri()) {
    return getPreview().saveHistory(input);
  }
  return invoke<HistoryItem>('save_history_item', { input });
}

export async function deleteHistoryItem(id: string): Promise<void> {
  if (!isTauri()) {
    getPreview().deleteHistory(id);
    return;
  }
  await invoke<void>('delete_history_item', { id });
}

export async function restoreHistoryItem(id: string): Promise<HistoryItem> {
  if (!isTauri()) {
    return getPreview().restoreHistory(id);
  }
  return invoke<HistoryItem>('restore_history_item', { id });
}

export async function exportHistory(
  format: HistoryExportFormat,
  query: HistoryQuery = {},
): Promise<string> {
  if (!isTauri()) {
    const items = await listHistory(query);
    if (format === 'json') {
      return JSON.stringify(items, null, 2);
    }
    if (format === 'md') {
      return items
        .map(
          (i) =>
            `### ${new Date(i.createdAtMs).toLocaleString()} (${i.language})\n\n${i.formattedText}\n`,
        )
        .join('\n---\n\n');
    }
    return items
      .map((i) => `[${new Date(i.createdAtMs).toISOString()}] ${i.formattedText}`)
      .join('\n\n');
  }
  return invoke<string>('export_history', { format, query });
}

export async function setOverlayDragMode(unlocked: boolean): Promise<void> {
  if (!isTauri()) {
    getPreview().overlayDragUnlocked = unlocked;
    return;
  }
  await invoke<void>('set_overlay_drag_mode', { unlocked });
}

export async function hideOverlayWindow(): Promise<void> {
  if (!isTauri()) {
    return;
  }
  await invoke<void>('hide_overlay_window');
}

export async function clearHistory(): Promise<number> {
  if (!isTauri()) {
    return getPreview().clearHistory();
  }
  return invoke<number>('clear_history');
}

export async function resetConfig(): Promise<AppConfig> {
  if (!isTauri()) {
    return getPreview().resetConfig();
  }
  return invoke<AppConfig>('reset_config');
}

// ============================================================================
// Typed Tauri v2 Events (`vtot://` namespace)
// ============================================================================

export async function onStateChanged(
  handler: (state: PipelineState) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return getPreview().on(EVENT_STATE_CHANGED, handler);
  }
  return listen<PipelineState>(EVENT_STATE_CHANGED, (e) => handler(e.payload));
}

export async function onTranscriptUpdate(
  handler: (delta: TranscriptDelta) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return getPreview().on(EVENT_TRANSCRIPT_UPDATE, handler);
  }
  return listen<TranscriptDelta>(EVENT_TRANSCRIPT_UPDATE, (e) =>
    handler(e.payload),
  );
}

export async function onInjectionNotice(
  handler: (notice: InjectionNotice) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return getPreview().on(EVENT_INJECTION_NOTICE, handler);
  }
  return listen<InjectionNotice>(EVENT_INJECTION_NOTICE, (e) =>
    handler(e.payload),
  );
}

export async function onConfigUpdated(
  handler: (config: AppConfig) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return getPreview().on(EVENT_CONFIG_UPDATED, handler);
  }
  return listen<AppConfig>(EVENT_CONFIG_UPDATED, (e) => handler(e.payload));
}

export async function onOverlayLifecycle(
  handler: (event: OverlayLifecycleEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return getPreview().on(EVENT_OVERLAY_LIFECYCLE, handler);
  }
  return listen<OverlayLifecycleEvent>(EVENT_OVERLAY_LIFECYCLE, (e) =>
    handler(e.payload),
  );
}

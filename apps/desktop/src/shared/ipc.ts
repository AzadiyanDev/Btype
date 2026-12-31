import { Channel, invoke as rawInvoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import { foldPersianSearch } from './bidi';
import type { BrowserPreviewRuntime } from './browserPreview';
import type {
  AppConfig,
  AppConfigPatch,
  AudioDeviceInfo,
  AudioTelemetry,
  DictationSource,
  EngineStatus,
  HistoryExportFormat,
  HistoryItem,
  HistoryQuery,
  InjectionNotice,
  ModelInfo,
  OverlayLifecycleEvent,
  PipelineState,
  PlatformCapabilities,
  PostProcConfig,
  PostProcPreviewResult,
  SaveHistoryInput,
  ShortcutStatus,
  ShortcutTestEvent,
  SttConfig,
  TranscriptDelta,
  UpdateInfo,
  UpdateProgress,
} from './types';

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
      const msg =
        typeof rec.message === 'string' ? rec.message : JSON.stringify(err);
      const code = typeof rec.code === 'string' ? rec.code : null;
      const wrapped = new Error(code ? `[${code}] ${msg}` : msg);
      wrapped.name = code ?? 'IpcError';
      throw wrapped;
    }
    throw new Error('Unexpected backend IPC error');
  }
}

export const EVENT_STATE_CHANGED = 'btype://state-changed';
export const EVENT_TRANSCRIPT_UPDATE = 'btype://transcript-update';
export const EVENT_INJECTION_NOTICE = 'btype://injection-notice';
export const EVENT_CONFIG_UPDATED = 'btype://config-updated';
export const EVENT_OVERLAY_LIFECYCLE = 'btype://overlay-lifecycle';
export const EVENT_SHORTCUT_STATUS = 'btype://shortcut-status';
export const EVENT_SHORTCUT_TEST_EVENT = 'btype://shortcut-test-event';
export const EVENT_UPDATE_PROGRESS = 'btype://update-progress';

export function isTauri(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

// Lazily loads the browser preview runtime ONLY when running outside Tauri,
// keeping production Tauri initial bundles completely free of mock runtime code.
let previewPromise: Promise<BrowserPreviewRuntime> | null = null;
function loadPreview(): Promise<BrowserPreviewRuntime> {
  if (!previewPromise) {
    previewPromise = import('./browserPreview').then((mod) =>
      mod.getPreviewRuntime(),
    );
  }
  return previewPromise;
}

// ============================================================================
// Typed Tauri v2 Commands
// ============================================================================

let telemetrySubGen = 0;
let telemetrySubChain: Promise<void> = Promise.resolve();
const NOOP_TELEMETRY = (_frame: AudioTelemetry) => {};

export async function subscribeTelemetry(
  onFrame: (frame: AudioTelemetry) => void,
): Promise<() => void> {
  if (!isTauri()) {
    const p = await loadPreview();
    return p.subscribeTelemetry(onFrame);
  }

  const gen = ++telemetrySubGen;
  const channel = new Channel<AudioTelemetry>();
  let active = true;

  channel.onmessage = (msg) => {
    if (active && gen === telemetrySubGen) {
      onFrame(msg);
    }
  };

  // Serialize channel registration with a monotonic generation token so
  // React <StrictMode> mount -> unmount -> mount never lets an older invoke
  // overwrite the active Rust telemetry channel slot out of order.
  const registerTask = telemetrySubChain
    .catch(() => {})
    .then(async () => {
      if (!active || gen !== telemetrySubGen) {
        channel.onmessage = NOOP_TELEMETRY;
        return;
      }
      await invoke<void>('subscribe_telemetry', { onEvent: channel });
      if (!active || gen !== telemetrySubGen) {
        channel.onmessage = NOOP_TELEMETRY;
      }
    });

  telemetrySubChain = registerTask.catch(() => {});
  await registerTask;

  return () => {
    active = false;
    channel.onmessage = NOOP_TELEMETRY;
  };
}

export async function startDictation(
  source: DictationSource = 'studio',
): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).startDictation();
    return;
  }
  await invoke<void>('start_dictation', { source });
}

export async function stopDictation(): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).stopDictation();
    return;
  }
  await invoke<void>('stop_dictation');
}

export async function cancelDictation(): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).cancelDictation();
    return;
  }
  await invoke<void>('cancel_dictation');
}

export async function getEngineStatus(): Promise<EngineStatus> {
  if (!isTauri()) {
    const p = await loadPreview();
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
    return [...(await loadPreview()).models];
  }
  return invoke<ModelInfo[]>('list_models');
}

export async function loadModel(modelId: string): Promise<ModelInfo> {
  if (!isTauri()) {
    const p = await loadPreview();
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
    const p = await loadPreview();
    p.models = p.models.map((m) => ({ ...m, loaded: false }));
    return;
  }
  await invoke<void>('unload_model');
}

export async function importModel(path: string): Promise<ModelInfo> {
  if (!isTauri()) {
    const p = await loadPreview();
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
    return [...(await loadPreview()).audioDevices];
  }
  return invoke<AudioDeviceInfo[]>('list_audio_devices');
}

export async function setAudioDevice(deviceId: string | null): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).updateConfig({ audio: { deviceId } });
    return;
  }
  await invoke<void>('set_audio_device', { deviceId });
}

export async function startMicTest(): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).micTestActive = true;
    return;
  }
  await invoke<void>('start_mic_test');
}

export async function stopMicTest(): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).micTestActive = false;
    return;
  }
  await invoke<void>('stop_mic_test');
}

export async function getConfig(): Promise<AppConfig> {
  if (!isTauri()) {
    return (await loadPreview()).config;
  }
  return invoke<AppConfig>('get_config');
}

export async function updateConfig(patch: AppConfigPatch): Promise<AppConfig> {
  if (!isTauri()) {
    return (await loadPreview()).updateConfig(patch);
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

export async function listHistory(
  query: HistoryQuery = {},
): Promise<HistoryItem[]> {
  if (!isTauri()) {
    const p = await loadPreview();
    const foldedQ = foldPersianSearch((query.query ?? '').trim());
    const lang =
      query.language && query.language !== 'all' ? query.language : null;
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
    return (await loadPreview()).saveHistory(input);
  }
  return invoke<HistoryItem>('save_history_item', { input });
}

export async function deleteHistoryItem(id: string): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).deleteHistory(id);
    return;
  }
  await invoke<void>('delete_history_item', { id });
}

export async function restoreHistoryItem(id: string): Promise<HistoryItem> {
  if (!isTauri()) {
    return (await loadPreview()).restoreHistory(id);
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
      .map(
        (i) => `[${new Date(i.createdAtMs).toISOString()}] ${i.formattedText}`,
      )
      .join('\n\n');
  }
  return invoke<string>('export_history', { format, query });
}

export async function setOverlayDragMode(unlocked: boolean): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).overlayDragUnlocked = unlocked;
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
    return (await loadPreview()).clearHistory();
  }
  return invoke<number>('clear_history');
}

export async function resetConfig(): Promise<AppConfig> {
  if (!isTauri()) {
    return (await loadPreview()).resetConfig();
  }
  return invoke<AppConfig>('reset_config');
}

function buildPostProcPayload(
  overrideConfig?: SttConfig,
): PostProcConfig | null {
  if (!overrideConfig) return null;
  return {
    writingStyle: overrideConfig.writingStyle,
    zwnjEnabled: overrideConfig.zwnjEnabled,
    zwnjAstAfterHe: overrideConfig.zwnjAstAfterHe,
    persianCompoundsEnabled: overrideConfig.persianCompoundsEnabled,
    persianPunctuationEnabled: overrideConfig.persianPunctuationEnabled,
    digitPolicy: overrideConfig.digitPolicy,
    autoCapitalizeEnabled: overrideConfig.autoCapitalizeEnabled,
    englishContractionsEnabled: overrideConfig.englishContractionsEnabled,
    techVocabularyEnabled: overrideConfig.techVocabularyEnabled,
    autoEndPunctuation: overrideConfig.autoEndPunctuation,
    removeFillerWords: overrideConfig.removeFillerWords,
    voiceCommandsEnabled: overrideConfig.voiceCommandsEnabled,
    customReplacements: overrideConfig.customReplacements,
  };
}

export async function previewPostproc(
  text: string,
  overrideConfig?: SttConfig,
): Promise<PostProcPreviewResult> {
  if (!isTauri()) {
    return (await loadPreview()).previewPostproc(text, overrideConfig);
  }
  return invoke<PostProcPreviewResult>('preview_postproc', {
    text,
    config: buildPostProcPayload(overrideConfig),
  });
}

export async function getAutostartEnabled(): Promise<boolean> {
  if (!isTauri()) {
    return (await loadPreview()).getAutostartEnabled();
  }
  return invoke<boolean>('get_autostart_enabled');
}

export async function setAutostartEnabled(enabled: boolean): Promise<boolean> {
  if (!isTauri()) {
    return (await loadPreview()).setAutostartEnabled(enabled);
  }
  return invoke<boolean>('set_autostart_enabled', { enabled });
}

export async function getShortcutStatus(): Promise<ShortcutStatus> {
  if (!isTauri()) {
    return (await loadPreview()).getShortcutStatus();
  }
  return invoke<ShortcutStatus>('get_shortcut_status');
}

export async function retryShortcutRegistration(): Promise<ShortcutStatus> {
  if (!isTauri()) {
    return (await loadPreview()).getShortcutStatus();
  }
  return invoke<ShortcutStatus>('retry_shortcut_registration');
}

export async function setShortcutCapturePaused(paused: boolean): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).setShortcutCapturePaused(paused);
    return;
  }
  await invoke<void>('set_shortcut_capture_paused', { paused });
}

export async function startShortcutTest(): Promise<ShortcutStatus> {
  if (!isTauri()) {
    return (await loadPreview()).startShortcutTest();
  }
  return invoke<ShortcutStatus>('start_shortcut_test');
}

export async function stopShortcutTest(): Promise<void> {
  if (!isTauri()) {
    (await loadPreview()).stopShortcutTest();
    return;
  }
  await invoke<void>('stop_shortcut_test');
}

export async function getUpdateStatus(): Promise<UpdateInfo | null> {
  if (!isTauri()) {
    return (await loadPreview()).getUpdateStatus();
  }
  return invoke<UpdateInfo | null>('get_update_status');
}

export async function checkForUpdates(): Promise<UpdateInfo> {
  if (!isTauri()) {
    return (await loadPreview()).checkForUpdates();
  }
  return invoke<UpdateInfo>('check_for_updates');
}

export async function installUpdate(): Promise<string> {
  if (!isTauri()) {
    return (await loadPreview()).installUpdate();
  }
  return invoke<string>('install_update');
}

// ============================================================================
// Typed Tauri v2 Events (`btype://` namespace)
// ============================================================================

export async function onStateChanged(
  handler: (state: PipelineState) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_STATE_CHANGED, handler);
  }
  return listen<PipelineState>(EVENT_STATE_CHANGED, (e) => handler(e.payload));
}

export async function onTranscriptUpdate(
  handler: (delta: TranscriptDelta) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_TRANSCRIPT_UPDATE, handler);
  }
  return listen<TranscriptDelta>(EVENT_TRANSCRIPT_UPDATE, (e) =>
    handler(e.payload),
  );
}

export async function onInjectionNotice(
  handler: (notice: InjectionNotice) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_INJECTION_NOTICE, handler);
  }
  return listen<InjectionNotice>(EVENT_INJECTION_NOTICE, (e) =>
    handler(e.payload),
  );
}

export async function onConfigUpdated(
  handler: (config: AppConfig) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_CONFIG_UPDATED, handler);
  }
  return listen<AppConfig>(EVENT_CONFIG_UPDATED, (e) => handler(e.payload));
}

export async function onOverlayLifecycle(
  handler: (event: OverlayLifecycleEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_OVERLAY_LIFECYCLE, handler);
  }
  return listen<OverlayLifecycleEvent>(EVENT_OVERLAY_LIFECYCLE, (e) =>
    handler(e.payload),
  );
}

export async function onShortcutStatus(
  handler: (status: ShortcutStatus) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_SHORTCUT_STATUS, handler);
  }
  return listen<ShortcutStatus>(EVENT_SHORTCUT_STATUS, (e) =>
    handler(e.payload),
  );
}

export async function onShortcutTestEvent(
  handler: (event: ShortcutTestEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_SHORTCUT_TEST_EVENT, handler);
  }
  return listen<ShortcutTestEvent>(EVENT_SHORTCUT_TEST_EVENT, (e) =>
    handler(e.payload),
  );
}

export async function onUpdateProgress(
  handler: (progress: UpdateProgress) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    return (await loadPreview()).on(EVENT_UPDATE_PROGRESS, handler);
  }
  return listen<UpdateProgress>(EVENT_UPDATE_PROGRESS, (e) =>
    handler(e.payload),
  );
}

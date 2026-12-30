import { Channel, invoke } from '@tauri-apps/api/core';
import { listen, type UnlistenFn } from '@tauri-apps/api/event';
import {
  DEFAULT_APP_CONFIG,
  type AppConfig,
  type AudioTelemetry,
  type EngineStatus,
  type InjectionNotice,
  type OverlayLifecycleEvent,
  type PipelineState,
  type TranscriptDelta,
} from './types';

const EVENT_STATE_CHANGED = 'btype://state-changed';
const EVENT_TRANSCRIPT_UPDATE = 'btype://transcript-update';
const EVENT_INJECTION_NOTICE = 'btype://injection-notice';
const EVENT_CONFIG_UPDATED = 'btype://config-updated';
const EVENT_OVERLAY_LIFECYCLE = 'btype://overlay-lifecycle';

let overlayTelemetryGen = 0;
let overlayTelemetryChain: Promise<void> = Promise.resolve();
const NOOP_TELEMETRY = (_frame: AudioTelemetry) => {};

export function isTauri(): boolean {
  return (
    typeof window !== 'undefined' &&
    '__TAURI_INTERNALS__' in window &&
    Boolean((window as unknown as Record<string, unknown>).__TAURI_INTERNALS__)
  );
}

const FALLBACK_ENGINE_STATUS: EngineStatus = {
  backend: 'mock',
  activeModelId: null,
  activeModelName: null,
  loaded: false,
  estimatedRamMb: 0,
  state: 'idle',
  supportedLanguages: ['fa', 'en'],
  rnnoiseActive: false,
};

export async function getOverlayConfig(): Promise<AppConfig> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.getConfig();
    }
    return DEFAULT_APP_CONFIG;
  }
  return invoke<AppConfig>('get_config');
}

export async function getOverlayEngineStatus(): Promise<EngineStatus> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.getEngineStatus();
    }
    return FALLBACK_ENGINE_STATUS;
  }
  return invoke<EngineStatus>('get_engine_status');
}

export async function subscribeOverlayTelemetry(
  onFrame: (frame: AudioTelemetry) => void,
): Promise<() => void> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.subscribeTelemetry(onFrame);
    }
    return () => {};
  }

  const gen = ++overlayTelemetryGen;
  const channel = new Channel<AudioTelemetry>();
  let active = true;

  channel.onmessage = (msg) => {
    if (active && gen === overlayTelemetryGen) {
      onFrame(msg);
    }
  };

  const registerTask = overlayTelemetryChain
    .catch(() => {})
    .then(async () => {
      if (!active || gen !== overlayTelemetryGen) {
        channel.onmessage = NOOP_TELEMETRY;
        return;
      }
      await invoke<void>('subscribe_telemetry', { onEvent: channel });
      if (!active || gen !== overlayTelemetryGen) {
        channel.onmessage = NOOP_TELEMETRY;
      }
    });

  overlayTelemetryChain = registerTask.catch(() => {});
  await registerTask;

  return () => {
    active = false;
    channel.onmessage = NOOP_TELEMETRY;
  };
}

export async function hideOverlayWindow(): Promise<void> {
  if (!isTauri()) {
    return;
  }
  await invoke<void>('hide_overlay_window');
}

export async function onOverlayLifecycle(
  handler: (event: OverlayLifecycleEvent) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.onOverlayLifecycle(handler);
    }
    return () => {};
  }
  return listen<OverlayLifecycleEvent>(EVENT_OVERLAY_LIFECYCLE, (e) =>
    handler(e.payload),
  );
}

export async function onStateChanged(
  handler: (state: PipelineState) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.onStateChanged(handler);
    }
    return () => {};
  }
  return listen<PipelineState>(EVENT_STATE_CHANGED, (e) => handler(e.payload));
}

export async function onTranscriptUpdate(
  handler: (delta: TranscriptDelta) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.onTranscriptUpdate(handler);
    }
    return () => {};
  }
  return listen<TranscriptDelta>(EVENT_TRANSCRIPT_UPDATE, (e) =>
    handler(e.payload),
  );
}

export async function onConfigUpdated(
  handler: (config: AppConfig) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.onConfigUpdated(handler);
    }
    return () => {};
  }
  return listen<AppConfig>(EVENT_CONFIG_UPDATED, (e) => handler(e.payload));
}

export async function onInjectionNotice(
  handler: (notice: InjectionNotice) => void,
): Promise<UnlistenFn> {
  if (!isTauri()) {
    if (import.meta.env.DEV) {
      const mod = await import('./ipc');
      return mod.onInjectionNotice(handler);
    }
    return () => {};
  }
  return listen<InjectionNotice>(EVENT_INJECTION_NOTICE, (e) =>
    handler(e.payload),
  );
}

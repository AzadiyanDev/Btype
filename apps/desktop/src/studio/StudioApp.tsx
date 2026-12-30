import { AlertCircle, CheckCircle2, Info, X } from 'lucide-react';
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { getStrings } from '../shared/i18n';
import {
  getConfig,
  getEngineStatus,
  getPlatformCapabilities,
  onConfigUpdated,
  onInjectionNotice,
  onOverlayLifecycle,
  onStateChanged,
  onTranscriptUpdate,
  subscribeTelemetry,
  updateConfig,
} from '../shared/ipc';
import { playErrorCue, playStartCue, playStopCue } from '../shared/soundCues';
import { telemetryStore } from '../shared/telemetryStore';
import { transcriptStore } from '../shared/transcriptStore';
import {
  DEFAULT_APP_CONFIG,
  mergeAppConfig,
  type AppConfig,
  type AppConfigPatch,
  type EngineStatus,
  type PipelineState,
  type PlatformCapabilities,
} from '../shared/types';
import { Sidebar, type StudioTabId } from './Sidebar';
import { LiveStudioView } from './views/LiveStudioView';

const HistoryView = lazy(() =>
  import('./views/HistoryView').then((mod) => ({ default: mod.HistoryView })),
);
const AudioVoiceView = lazy(() =>
  import('./views/AudioVoiceView').then((mod) => ({
    default: mod.AudioVoiceView,
  })),
);
const OverlaySettingsView = lazy(() =>
  import('./views/OverlaySettingsView').then((mod) => ({
    default: mod.OverlaySettingsView,
  })),
);
const ShortcutsTypingView = lazy(() =>
  import('./views/ShortcutsTypingView').then((mod) => ({
    default: mod.ShortcutsTypingView,
  })),
);
const GeneralSettingsView = lazy(() =>
  import('./views/GeneralSettingsView').then((mod) => ({
    default: mod.GeneralSettingsView,
  })),
);

export interface StudioToast {
  id: string;
  tone: 'info' | 'success' | 'warning';
  message: string;
  actionLabel?: string;
  onAction?: () => void;
}

function ViewFallbackSkeleton() {
  return (
    <div className="flex h-full w-full flex-col gap-4 px-6 py-5">
      <div className="h-6 w-36 rounded-lg bg-raised" />
      <div className="h-28 w-full rounded-xl bg-surface" />
      <div className="h-44 w-full rounded-xl bg-surface" />
    </div>
  );
}

export function StudioApp() {
  const [activeTab, setActiveTab] = useState<StudioTabId>('live');
  const [config, setConfig] = useState<AppConfig>(DEFAULT_APP_CONFIG);
  const [engineStatus, setEngineStatus] = useState<EngineStatus | null>(null);
  const [platformCaps, setPlatformCaps] =
    useState<PlatformCapabilities | null>(null);
  const [pipelineState, setPipelineState] = useState<PipelineState>('idle');
  const [overlayVisible, setOverlayVisible] = useState(false);
  const [toasts, setToasts] = useState<StudioToast[]>([]);

  const toastTimersRef = useRef<Map<string, number>>(new Map());
  const prevStateRef = useRef<PipelineState>('idle');
  const soundCuesRef = useRef<boolean>(DEFAULT_APP_CONFIG.audio.soundCuesEnabled);
  const configReqSeqRef = useRef<number>(0);
  const pendingConfigRequestsRef = useRef<number>(0);
  const configQueueRef = useRef<Promise<void>>(Promise.resolve());

  soundCuesRef.current = config.audio.soundCuesEnabled;

  const strings = useMemo(
    () => getStrings(config.ui.language),
    [config.ui.language],
  );

  // Sync root document `lang` and `dir` for true native RTL / LTR mirroring
  useEffect(() => {
    const root = document.documentElement;
    root.lang = config.ui.language;
    root.dir = config.ui.language === 'fa' ? 'rtl' : 'ltr';
  }, [config.ui.language]);

  // Sync root document appearance theme (`dark` | `light` | `system`)
  useEffect(() => {
    const root = document.documentElement;
    if (config.ui.theme !== 'system') {
      root.dataset.theme = config.ui.theme;
      return;
    }
    const mq = window.matchMedia('(prefers-color-scheme: light)');
    const apply = () => {
      root.dataset.theme = mq.matches ? 'light' : 'dark';
    };
    apply();
    mq.addEventListener('change', apply);
    return () => mq.removeEventListener('change', apply);
  }, [config.ui.theme]);

  const dismissToast = useCallback((id: string) => {
    const timer = toastTimersRef.current.get(id);
    if (timer !== undefined) {
      window.clearTimeout(timer);
      toastTimersRef.current.delete(id);
    }
    setToasts((prev) => prev.filter((t) => t.id !== id));
  }, []);

  const pushToast = useCallback(
    (toast: Omit<StudioToast, 'id'>, durationMs = 4500) => {
      const id = `toast-${Date.now()}-${Math.random().toString(36).slice(2, 6)}`;
      setToasts((prev) => [...prev.slice(-3), { ...toast, id }]);
      const timer = window.setTimeout(() => {
        dismissToast(id);
      }, durationMs);
      toastTimersRef.current.set(id, timer);
      return id;
    },
    [dismissToast],
  );

  useEffect(() => {
    let mounted = true;
    const unsubs: Array<() => void> = [];

    void getConfig()
      .then((cfg) => {
        if (mounted) setConfig(cfg);
      })
      .catch(() => {});

    void getEngineStatus()
      .then((status) => {
        if (!mounted) return;
        setEngineStatus(status);
        setPipelineState(status.state);
        prevStateRef.current = status.state;
        const active =
          status.state === 'listening' ||
          status.state === 'speaking' ||
          status.state === 'processing';
        setOverlayVisible(active);
      })
      .catch(() => {});

    void getPlatformCapabilities()
      .then((caps) => {
        if (mounted) setPlatformCaps(caps);
      })
      .catch(() => {});

    void subscribeTelemetry((frame) => {
      telemetryStore.ingest(frame);
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onStateChanged((nextState) => {
      if (!mounted) return;
      const prev = prevStateRef.current;
      prevStateRef.current = nextState;

      if (
        (prev === 'idle' || prev === 'error') &&
        (nextState === 'listening' || nextState === 'speaking')
      ) {
        playStartCue(soundCuesRef.current);
      } else if (
        (prev === 'listening' || prev === 'speaking') &&
        (nextState === 'processing' || nextState === 'idle')
      ) {
        playStopCue(soundCuesRef.current);
      } else if (nextState === 'error' && prev !== 'error') {
        playErrorCue(soundCuesRef.current);
      }

      telemetryStore.setState(nextState);
      setPipelineState(nextState);
      setEngineStatus((cur) => (cur ? { ...cur, state: nextState } : cur));
      if (nextState === 'idle' || nextState === 'error') {
        setOverlayVisible(false);
      }
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onTranscriptUpdate((delta) => {
      if (!mounted) return;
      // Push into external pub/sub store — ZERO root Studio / Sidebar re-renders at 15 Hz
      transcriptStore.push(delta);
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onConfigUpdated((nextCfg) => {
      if (mounted && pendingConfigRequestsRef.current === 0) {
        setConfig(nextCfg);
      }
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onOverlayLifecycle((evt) => {
      if (!mounted) return;
      setOverlayVisible(evt.action === 'appear');
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onInjectionNotice((notice) => {
      if (!mounted) return;
      pushToast(
        {
          tone:
            notice.kind === 'divergence_info' ||
            notice.kind === 'clipboard_preserved_binary'
              ? 'info'
              : 'warning',
          message:
            notice.kind === 'clipboard_preserved_binary'
              ? 'Clipboard kept intact. Copy your transcript from Studio.'
              : notice.message,
        },
        5200,
      );
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    const timersMap = toastTimersRef.current;
    return () => {
      mounted = false;
      for (const unsub of unsubs) unsub();
      timersMap.forEach((timer) => window.clearTimeout(timer));
      timersMap.clear();
    };
  }, [pushToast]);

  const handleUpdateConfig = useCallback(
    (patch: AppConfigPatch): Promise<boolean> => {
      const seq = ++configReqSeqRef.current;
      pendingConfigRequestsRef.current += 1;
      setConfig((prev) => mergeAppConfig(prev, patch));

      const task: Promise<boolean> = configQueueRef.current.then(async () => {
        try {
          const updated = await updateConfig(patch);
          if (seq === configReqSeqRef.current) {
            setConfig(updated);
          }
          return true;
        } catch (err) {
          const msg =
            err instanceof Error ? err.message : 'Failed to save configuration';
          pushToast({ tone: 'warning', message: msg });
          if (seq === configReqSeqRef.current) {
            try {
              const actual = await getConfig();
              setConfig(actual);
            } catch {
              // Keep current UI state if re-read also fails
            }
          }
          return false;
        } finally {
          pendingConfigRequestsRef.current = Math.max(
            0,
            pendingConfigRequestsRef.current - 1,
          );
        }
      });

      configQueueRef.current = task.then(
        () => undefined,
        () => undefined,
      );
      return task;
    },
    [pushToast],
  );

  const handleUpdateConfigVoid = useCallback(
    async (patch: AppConfigPatch): Promise<void> => {
      await handleUpdateConfig(patch);
    },
    [handleUpdateConfig],
  );

  return (
    <div className="flex h-screen w-screen overflow-hidden bg-canvas text-fg">
      <Sidebar
        activeTab={activeTab}
        onSelectTab={setActiveTab}
        pipelineState={pipelineState}
        config={config}
        strings={strings}
      />

      <main className="relative flex min-w-0 flex-1 flex-col overflow-hidden bg-canvas">
        <div
          key={activeTab}
          className="vtot-view-enter flex h-full min-h-0 w-full flex-col overflow-hidden"
        >
          {activeTab === 'live' ? (
            <LiveStudioView
              config={config}
              pipelineState={pipelineState}
              engineStatus={engineStatus}
              paused={overlayVisible}
              strings={strings}
              onUpdateConfig={handleUpdateConfig}
              onPushToast={pushToast}
            />
          ) : activeTab === 'history' ? (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <HistoryView
                pipelineState={pipelineState}
                strings={strings}
                uiLanguage={config.ui.language}
                onPushToast={pushToast}
              />
            </Suspense>
          ) : activeTab === 'audio_voice' ? (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <AudioVoiceView
                config={config}
                pipelineState={pipelineState}
                strings={strings}
                onUpdateConfig={handleUpdateConfig}
                onPushToast={pushToast}
              />
            </Suspense>
          ) : activeTab === 'overlay' ? (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <OverlaySettingsView
                config={config}
                paused={overlayVisible}
                strings={strings}
                onUpdateConfig={handleUpdateConfigVoid}
                onPushToast={pushToast}
              />
            </Suspense>
          ) : activeTab === 'shortcuts_typing' ? (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <ShortcutsTypingView
                config={config}
                platformCaps={platformCaps}
                strings={strings}
                onUpdateConfig={handleUpdateConfigVoid}
                onPushToast={pushToast}
              />
            </Suspense>
          ) : (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <GeneralSettingsView
                config={config}
                strings={strings}
                onUpdateConfig={handleUpdateConfig}
                onConfigReplaced={setConfig}
                onPushToast={pushToast}
              />
            </Suspense>
          )}
        </div>

        {/* Quiet Toast Stack (Logical end-5 bottom-5) */}
        <div
          className="pointer-events-none fixed bottom-5 end-5 z-50 flex max-w-sm flex-col gap-2"
          aria-live="polite"
        >
          {toasts.map((toast) => (
            <div
              key={toast.id}
              className="vtot-toast-enter pointer-events-auto flex items-center gap-2.5 rounded-xl border border-hairline bg-elevated px-3.5 py-2.5 text-[13px] text-fg [box-shadow:var(--shadow-popover)]"
            >
              {toast.tone === 'success' ? (
                <CheckCircle2
                  className="size-4 shrink-0 text-ok"
                  strokeWidth={1.6}
                />
              ) : toast.tone === 'warning' ? (
                <AlertCircle
                  className="size-4 shrink-0 text-danger"
                  strokeWidth={1.6}
                />
              ) : (
                <Info
                  className="size-4 shrink-0 text-fg-secondary"
                  strokeWidth={1.6}
                />
              )}
              <span className="flex-1 leading-snug">{toast.message}</span>
              {toast.actionLabel && toast.onAction ? (
                <button
                  type="button"
                  onClick={() => {
                    toast.onAction?.();
                    dismissToast(toast.id);
                  }}
                  className="cursor-pointer rounded-md bg-raised px-2 py-1 text-[12px] font-medium text-fg transition-colors hover:bg-strong"
                >
                  {toast.actionLabel}
                </button>
              ) : null}
              <button
                type="button"
                onClick={() => dismissToast(toast.id)}
                className="cursor-pointer rounded-md p-0.5 text-fg-muted transition-colors hover:text-fg"
                aria-label={strings.common.dismiss}
              >
                <X className="size-3.5" strokeWidth={1.6} />
              </button>
            </div>
          ))}
        </div>
      </main>
    </div>
  );
}

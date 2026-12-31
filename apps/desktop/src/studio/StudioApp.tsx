import {
  AlertCircle,
  ArrowUpCircle,
  CheckCircle2,
  Info,
  X,
} from 'lucide-react';
import {
  lazy,
  Suspense,
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
} from 'react';
import { Button } from '../components/ui/primitives';
import { getStrings } from '../shared/i18n';
import {
  checkForUpdates,
  getConfig,
  getEngineStatus,
  getPlatformCapabilities,
  getShortcutStatus,
  getUpdateStatus,
  installUpdate,
  isTauri,
  onConfigUpdated,
  onInjectionNotice,
  onOverlayLifecycle,
  onShortcutStatus,
  onStateChanged,
  onTranscriptUpdate,
  onUpdateProgress,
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
  type ShortcutStatus,
  type UpdateInfo,
  type UpdateProgress,
} from '../shared/types';
import { ShortcutSetupModal } from './ShortcutSetupModal';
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
  const [shortcutStatus, setShortcutStatus] = useState<ShortcutStatus | null>(
    null,
  );
  const [shortcutSetupOpen, setShortcutSetupOpen] = useState(false);
  const [configLoaded, setConfigLoaded] = useState(false);
  const [updateInfo, setUpdateInfo] = useState<UpdateInfo | null>(null);
  const [updateProgress, setUpdateProgress] = useState<UpdateProgress | null>(
    null,
  );
  const [updateBusy, setUpdateBusy] = useState<'checking' | 'installing' | null>(
    null,
  );
  const [dismissedUpdateVersion, setDismissedUpdateVersion] = useState<
    string | null
  >(null);
  const [pipelineState, setPipelineState] = useState<PipelineState>('idle');
  const [overlayVisible, setOverlayVisible] = useState(false);
  const [toasts, setToasts] = useState<StudioToast[]>([]);

  const toastTimersRef = useRef<Map<string, number>>(new Map());
  const prevStateRef = useRef<PipelineState>('idle');
  const initialSetupCheckedRef = useRef(false);
  const autoUpdateCheckedRef = useRef(false);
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
        if (!mounted) return;
        setConfig(cfg);
        setConfigLoaded(true);
        if (!initialSetupCheckedRef.current) {
          initialSetupCheckedRef.current = true;
          if (!cfg.shortcuts.setupCompleted) {
            setShortcutSetupOpen(true);
          }
        }
      })
      .catch(() => {});

    void getShortcutStatus()
      .then((status) => {
        if (mounted) setShortcutStatus(status);
      })
      .catch(() => {});

    void getUpdateStatus()
      .then((info) => {
        if (mounted && info) setUpdateInfo(info);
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

    void onShortcutStatus((status) => {
      if (!mounted) return;
      setShortcutStatus(status);
    }).then((unsub) => {
      if (mounted) unsubs.push(unsub);
      else unsub();
    });

    void onUpdateProgress((progress) => {
      if (!mounted) return;
      setUpdateProgress(progress);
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

  const handleCheckUpdates = useCallback(
    async (silent = false) => {
      if (updateBusy) return;
      setUpdateBusy('checking');
      try {
        const info = await checkForUpdates();
        setUpdateInfo(info);
        if (!silent) {
          pushToast({
            tone: info.updateAvailable ? 'info' : 'success',
            message: info.updateAvailable
              ? strings.general.updateAvailableTitle(info.latestVersion)
              : strings.general.upToDateLabel(info.currentVersion),
          });
        }
      } catch (err) {
        if (!silent) {
          pushToast({
            tone: 'warning',
            message:
              err instanceof Error
                ? err.message
                : strings.general.updateCheckFailedToast,
          });
        }
      } finally {
        setUpdateBusy(null);
      }
    },
    [pushToast, strings.general, updateBusy],
  );

  const handleInstallUpdate = useCallback(async () => {
    if (updateBusy) return;
    setUpdateBusy('installing');
    setUpdateProgress({
      stage: 'downloading',
      downloadedBytes: 0,
      totalBytes: updateInfo?.assetSizeBytes ?? 0,
      percent: 0,
      message: strings.general.updateStageDownloading(0),
    });
    try {
      const msg = await installUpdate();
      pushToast({ tone: 'success', message: msg }, 6000);
    } catch (err) {
      setUpdateProgress(null);
      pushToast({
        tone: 'warning',
        message:
          err instanceof Error
            ? err.message
            : strings.general.updateInstallFailedToast,
      });
    } finally {
      setUpdateBusy(null);
    }
  }, [pushToast, strings.general, updateBusy, updateInfo?.assetSizeBytes]);

  // Silent background update check 3.5 s after startup when `updates.autoCheck` is enabled.
  useEffect(() => {
    if (
      !isTauri() ||
      !configLoaded ||
      autoUpdateCheckedRef.current ||
      !config.updates.autoCheck
    ) {
      return;
    }
    let cancelled = false;
    const timer = window.setTimeout(() => {
      if (cancelled || autoUpdateCheckedRef.current) return;
      autoUpdateCheckedRef.current = true;
      void checkForUpdates()
        .then((info) => {
          if (!cancelled) setUpdateInfo(info);
        })
        .catch(() => {});
    }, 3500);
    return () => {
      cancelled = true;
      window.clearTimeout(timer);
    };
  }, [configLoaded, config.updates.autoCheck]);

  const showUpdateBanner =
    Boolean(updateInfo?.updateAvailable) &&
    dismissedUpdateVersion !== updateInfo?.latestVersion;

  const updateStageLabel = useMemo(() => {
    if (!updateProgress) return '';
    switch (updateProgress.stage) {
      case 'downloading':
        return strings.general.updateStageDownloading(updateProgress.percent);
      case 'verifying':
        return strings.general.updateStageVerifying;
      case 'installing':
        return strings.general.updateStageInstalling;
      case 'restarting':
        return strings.general.updateStageRestarting;
      default:
        return updateProgress.message;
    }
  }, [updateProgress, strings.general]);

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
        {showUpdateBanner && updateInfo ? (
          <div className="flex shrink-0 flex-wrap items-center justify-between gap-3 border-b border-hairline bg-surface px-5 py-2.5">
            <div className="flex min-w-0 flex-1 items-center gap-2.5">
              <ArrowUpCircle
                className="size-4 shrink-0 text-accent"
                strokeWidth={1.7}
              />
              <span className="truncate text-[13px] font-medium text-fg">
                {updateBusy === 'installing' && updateStageLabel
                  ? updateStageLabel
                  : strings.general.updateAvailableTitle(
                      updateInfo.latestVersion,
                    )}
              </span>
              {updateBusy === 'installing' && updateProgress ? (
                <div className="h-1.5 w-28 overflow-hidden rounded-full bg-raised">
                  <div
                    className="h-full bg-accent transition-[width] duration-150"
                    style={{ width: `${updateProgress.percent}%` }}
                  />
                </div>
              ) : (
                <span
                  dir="ltr"
                  className="rounded-md border border-hairline bg-raised px-1.5 py-0.5 font-mono-tech text-[11px] text-fg-secondary"
                >
                  v{updateInfo.currentVersion} → v{updateInfo.latestVersion}
                </span>
              )}
            </div>
            <div className="flex shrink-0 items-center gap-2">
              <Button
                variant="primary"
                size="sm"
                disabled={updateBusy !== null}
                onClick={() => void handleInstallUpdate()}
              >
                {updateBusy === 'installing'
                  ? strings.general.updatingBtn
                  : updateInfo.autoInstallSupported
                    ? strings.general.updateNowBtn
                    : strings.general.downloadInstallerBtn}
              </Button>
              {updateBusy !== 'installing' ? (
                <button
                  type="button"
                  onClick={() =>
                    setDismissedUpdateVersion(updateInfo.latestVersion)
                  }
                  className="cursor-pointer rounded-md p-1 text-fg-muted transition-colors hover:bg-raised hover:text-fg"
                  aria-label={strings.common.dismiss}
                >
                  <X className="size-3.5" strokeWidth={1.6} />
                </button>
              ) : null}
            </div>
          </div>
        ) : null}

        <div
          key={activeTab}
          className="vtot-view-enter flex min-h-0 flex-1 w-full flex-col overflow-hidden"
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
                shortcutStatus={shortcutStatus}
                strings={strings}
                onUpdateConfig={handleUpdateConfigVoid}
                onShortcutStatusChange={setShortcutStatus}
                onOpenShortcutSetup={() => setShortcutSetupOpen(true)}
                onPushToast={pushToast}
              />
            </Suspense>
          ) : (
            <Suspense fallback={<ViewFallbackSkeleton />}>
              <GeneralSettingsView
                config={config}
                strings={strings}
                updateInfo={updateInfo}
                updateProgress={updateProgress}
                updateBusy={updateBusy}
                onCheckUpdates={() => void handleCheckUpdates(false)}
                onInstallUpdate={() => void handleInstallUpdate()}
                onUpdateConfig={handleUpdateConfig}
                onConfigReplaced={setConfig}
                onPushToast={pushToast}
              />
            </Suspense>
          )}
        </div>

        {/* First-Launch / On-Demand Shortcut Setup & Live Verification Dialog */}
        <ShortcutSetupModal
          open={shortcutSetupOpen}
          config={config}
          shortcutStatus={shortcutStatus}
          platformCaps={platformCaps}
          strings={strings}
          onUpdateConfig={handleUpdateConfig}
          onStatusChange={setShortcutStatus}
          onPushToast={pushToast}
          onClose={() => setShortcutSetupOpen(false)}
        />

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

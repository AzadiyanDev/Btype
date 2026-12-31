import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Keyboard,
  RefreshCw,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  Kbd,
  PageHeader,
  RangeSlider,
  SegmentedControl,
  Select,
  SettingGroup,
  SettingRow,
  Switch,
} from '../../components/ui/primitives';
import type { StudioStrings } from '../../shared/i18n';
import {
  retryShortcutRegistration,
  setShortcutCapturePaused,
} from '../../shared/ipc';
import {
  captureShortcutFromKeyEvent,
  formatShortcutLabel,
  isAsciiShortcutLabel,
  RESERVED_SHORTCUTS,
} from '../../shared/shortcutKeys';
import { useDebouncedSlider } from '../../shared/useDebouncedSlider';
import type {
  AppConfig,
  AppConfigPatch,
  CommitGranularity,
  DictationMode,
  InjectionMode,
  PlatformCapabilities,
  ShortcutStatus,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface ShortcutsTypingViewProps {
  config: AppConfig;
  platformCaps: PlatformCapabilities | null;
  shortcutStatus: ShortcutStatus | null;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<void>;
  onShortcutStatusChange: (status: ShortcutStatus) => void;
  onOpenShortcutSetup: () => void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const INJECTION_MODES: readonly InjectionMode[] = [
  'auto_type',
  'clipboard_safe',
  'overlay_only',
];

export function ShortcutsTypingView({
  config,
  platformCaps,
  shortcutStatus,
  strings,
  onUpdateConfig,
  onShortcutStatusChange,
  onOpenShortcutSetup,
  onPushToast,
}: ShortcutsTypingViewProps) {
  const [recordingSlot, setRecordingSlot] = useState<'toggle' | 'ptt' | null>(
    null,
  );
  const [conflictMsg, setConflictMsg] = useState<string | null>(null);
  const [copiedCli, setCopiedCli] = useState(false);
  const [copiedFix, setCopiedFix] = useState(false);
  const [retrying, setRetrying] = useState(false);
  const copiedTimerRef = useRef<number | null>(null);
  const copiedFixTimerRef = useRef<number | null>(null);

  const defaultDelayMs = platformCaps?.defaultClipboardRestoreDelayMs ?? 120;
  const effectiveDelayMs =
    config.injection.clipboardRestoreDelayMs ?? defaultDelayMs;

  const restoreDelaySlider = useDebouncedSlider(
    effectiveDelayMs,
    (clipboardRestoreDelayMs) => {
      void onUpdateConfig({ injection: { clipboardRestoreDelayMs } });
    },
  );

  useEffect(() => {
    return () => {
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
        copiedTimerRef.current = null;
      }
      if (copiedFixTimerRef.current !== null) {
        window.clearTimeout(copiedFixTimerRef.current);
        copiedFixTimerRef.current = null;
      }
    };
  }, []);

  useEffect(() => {
    if (!recordingSlot) return;

    void setShortcutCapturePaused(true).catch(() => {});

    const handleKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.code === 'Escape' || e.key === 'Escape') {
        setRecordingSlot(null);
        setConflictMsg(null);
        return;
      }

      const combo = captureShortcutFromKeyEvent(e, {
        allowStandaloneModifier: true,
      });
      if (!combo) return;

      if (RESERVED_SHORTCUTS.has(combo)) {
        setConflictMsg(strings.shortcuts.reservedConflict(combo));
        return;
      }

      setConflictMsg(null);
      setRecordingSlot(null);

      if (recordingSlot === 'toggle') {
        void onUpdateConfig({ shortcuts: { toggleDictation: combo } });
      } else {
        void onUpdateConfig({
          shortcuts: { pushToTalk: combo, mode: 'push_to_talk' },
        });
      }
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => {
      window.removeEventListener('keydown', handleKeyDown, true);
      void setShortcutCapturePaused(false).catch(() => {});
    };
  }, [
    recordingSlot,
    config.shortcuts.pushToTalk,
    config.shortcuts.toggleDictation,
    onUpdateConfig,
    strings.shortcuts,
  ]);

  const handleRetryRegister = async () => {
    setRetrying(true);
    try {
      const next = await retryShortcutRegistration();
      onShortcutStatusChange(next);
    } finally {
      setRetrying(false);
    }
  };

  const handleCopyFix = async (cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedFix(true);
      if (copiedFixTimerRef.current !== null) {
        window.clearTimeout(copiedFixTimerRef.current);
      }
      copiedFixTimerRef.current = window.setTimeout(() => {
        copiedFixTimerRef.current = null;
        setCopiedFix(false);
      }, 1600);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const handleCopyCli = async () => {
    const cmd = platformCaps?.cliTriggerCommand || 'btype --toggle';
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedCli(true);
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      copiedTimerRef.current = window.setTimeout(() => {
        copiedTimerRef.current = null;
        setCopiedCli(false);
      }, 1600);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const modeOptions = useMemo(
    () => [
      { value: 'toggle' as DictationMode, label: strings.shortcuts.modeToggle },
      {
        value: 'push_to_talk' as DictationMode,
        label: strings.shortcuts.modePushToTalk,
      },
    ],
    [strings.shortcuts],
  );

  const isWayland = platformCaps?.displayServer === 'wayland';

  const toggleDisplay =
    recordingSlot === 'toggle'
      ? strings.shortcuts.pressKeys
      : formatShortcutLabel(config.shortcuts.toggleDictation, strings);

  const pttDisplay =
    recordingSlot === 'ptt'
      ? strings.shortcuts.pressKeys
      : formatShortcutLabel(config.shortcuts.pushToTalk, strings);

  const isStatusOk = shortcutStatus?.registered ?? true;
  const isEvdevPermError =
    shortcutStatus?.backend === 'unavailable_evdev_permission';

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader
        title={strings.shortcuts.title}
        actions={
          <Button variant="secondary" size="sm" onClick={onOpenShortcutSetup}>
            <Keyboard className="size-3.5" strokeWidth={1.6} />
            <span>{strings.shortcuts.setupWizardBtn}</span>
          </Button>
        }
      />

      <div className="flex-1 overflow-y-auto px-6 py-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-6">
          {/* Live Shortcut Status Banner */}
          {shortcutStatus ? (
            <div
              className={cn(
                'flex flex-col gap-2.5 rounded-xl border px-4 py-3',
                isStatusOk
                  ? 'border-hairline bg-surface'
                  : 'border-danger/40 bg-danger/5',
              )}
            >
              <div className="flex flex-wrap items-center justify-between gap-2">
                <div className="flex items-center gap-2.5">
                  {isStatusOk ? (
                    <CheckCircle2
                      className="size-4 shrink-0 text-ok"
                      strokeWidth={1.7}
                    />
                  ) : (
                    <AlertTriangle
                      className="size-4 shrink-0 text-danger"
                      strokeWidth={1.7}
                    />
                  )}
                  <span className="text-[13px] font-medium text-fg">
                    {isStatusOk
                      ? strings.shortcuts.statusActive
                      : isEvdevPermError
                        ? strings.shortcuts.statusPermissionNeeded
                        : strings.shortcuts.statusFailed}
                  </span>
                  {shortcutStatus.activeShortcut ? (
                    <Kbd>
                      {formatShortcutLabel(
                        shortcutStatus.activeShortcut,
                        strings,
                      )}
                    </Kbd>
                  ) : null}
                  {config.shortcuts.verifiedAtMs && isStatusOk ? (
                    <span className="rounded-md border border-ok/35 bg-ok/10 px-1.5 py-0.5 text-[11px] font-medium text-ok">
                      {strings.shortcuts.statusVerified}
                    </span>
                  ) : null}
                </div>
                <div className="flex items-center gap-2">
                  <span className="text-[11.5px] text-fg-muted">
                    {strings.shortcuts.backendLabel(shortcutStatus.backend)}
                  </span>
                  {!isStatusOk ? (
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={retrying}
                      onClick={() => void handleRetryRegister()}
                    >
                      <RefreshCw
                        className={cn('size-3.5', retrying && 'animate-spin')}
                        strokeWidth={1.6}
                      />
                      <span>{strings.shortcuts.retryRegister}</span>
                    </Button>
                  ) : null}
                </div>
              </div>

              {!isStatusOk && shortcutStatus.error ? (
                <p className="text-[12px] leading-relaxed text-fg-secondary">
                  {shortcutStatus.error}
                </p>
              ) : null}

              {isEvdevPermError && shortcutStatus.remediation ? (
                <div className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-canvas px-3 py-1.5">
                  <code
                    dir="ltr"
                    className="truncate font-mono-tech text-[11.5px] text-fg-secondary"
                  >
                    {shortcutStatus.remediation}
                  </code>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() =>
                      void handleCopyFix(shortcutStatus.remediation ?? '')
                    }
                  >
                    {copiedFix ? (
                      <Check className="size-3.5 text-ok" strokeWidth={1.6} />
                    ) : (
                      <Copy className="size-3.5" strokeWidth={1.6} />
                    )}
                    <span>
                      {copiedFix
                        ? strings.studio.copied
                        : strings.shortcuts.copyFixCommand}
                    </span>
                  </Button>
                </div>
              ) : null}
            </div>
          ) : null}

          {/* Section 1: Global Shortcuts */}
          <SettingGroup title={strings.shortcuts.hotkeysSection}>
            <SettingRow
              label={strings.shortcuts.triggerMode}
              control={
                <SegmentedControl
                  value={config.shortcuts.mode}
                  options={modeOptions}
                  onChange={(mode) => {
                    if (mode === 'push_to_talk' && !config.shortcuts.pushToTalk) {
                      void onUpdateConfig({
                        shortcuts: {
                          mode,
                          pushToTalk:
                            platformCaps?.os === 'windows'
                              ? 'ControlRight'
                              : 'AltRight',
                        },
                      });
                    } else {
                      void onUpdateConfig({ shortcuts: { mode } });
                    }
                  }}
                  aria-label={strings.shortcuts.triggerMode}
                />
              }
            />

            <SettingRow
              label={strings.shortcuts.toggleKeyTitle}
              description={strings.shortcuts.toggleKeyDesc}
              control={
                <Button
                  variant={recordingSlot === 'toggle' ? 'primary' : 'secondary'}
                  size="sm"
                  dir={
                    recordingSlot === 'toggle'
                      ? undefined
                      : isAsciiShortcutLabel(toggleDisplay)
                        ? 'ltr'
                        : 'auto'
                  }
                  className={
                    recordingSlot === 'toggle' ||
                    !isAsciiShortcutLabel(toggleDisplay)
                      ? undefined
                      : 'font-mono-tech'
                  }
                  onClick={() => {
                    setConflictMsg(null);
                    setRecordingSlot((c) => (c === 'toggle' ? null : 'toggle'));
                  }}
                >
                  {toggleDisplay}
                </Button>
              }
            />

            <SettingRow
              label={strings.shortcuts.pttKeyTitle}
              description={strings.shortcuts.pttKeyDesc}
              control={
                <div className="flex items-center gap-2">
                  <Button
                    variant={recordingSlot === 'ptt' ? 'primary' : 'secondary'}
                    size="sm"
                    dir={
                      recordingSlot === 'ptt' || !config.shortcuts.pushToTalk
                        ? undefined
                        : isAsciiShortcutLabel(pttDisplay)
                          ? 'ltr'
                          : 'auto'
                    }
                    className={
                      recordingSlot === 'ptt' ||
                      !config.shortcuts.pushToTalk ||
                      !isAsciiShortcutLabel(pttDisplay)
                        ? undefined
                        : 'font-mono-tech'
                    }
                    onClick={() => {
                      setConflictMsg(null);
                      setRecordingSlot((c) => (c === 'ptt' ? null : 'ptt'));
                    }}
                  >
                    {pttDisplay}
                  </Button>
                  {config.shortcuts.pushToTalk ? (
                    <Button
                      variant="ghost"
                      size="sm"
                      onClick={() =>
                        void onUpdateConfig({ shortcuts: { pushToTalk: null } })
                      }
                    >
                      {strings.shortcuts.clearBinding}
                    </Button>
                  ) : null}
                </div>
              }
            >
              {conflictMsg ? (
                <p className="text-[12.5px] text-danger">{conflictMsg}</p>
              ) : null}
            </SettingRow>

            <SettingRow
              label={
                isWayland
                  ? strings.shortcuts.waylandPortal
                  : strings.shortcuts.cliTrigger
              }
              description={
                isWayland
                  ? strings.shortcuts.portalStatus(
                      platformCaps?.waylandPortalStatus ?? 'available',
                    )
                  : undefined
              }
              control={
                <div className="flex items-center gap-2">
                  <code
                    dir="ltr"
                    className="rounded-lg border border-hairline bg-canvas px-2.5 py-1.5 font-mono-tech text-[12px] text-fg-secondary"
                  >
                    {platformCaps?.cliTriggerCommand || 'btype --toggle'}
                  </code>
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => void handleCopyCli()}
                  >
                    {copiedCli ? (
                      <Check className="size-3.5 text-ok" strokeWidth={1.6} />
                    ) : (
                      <Copy className="size-3.5" strokeWidth={1.6} />
                    )}
                    <span>
                      {copiedCli
                        ? strings.studio.copied
                        : strings.shortcuts.copyCli}
                    </span>
                  </Button>
                </div>
              }
            />
          </SettingGroup>

          {/* Section 2: Text Output & Injection */}
          <SettingGroup title={strings.shortcuts.typingSection}>
            <SettingRow label={strings.shortcuts.outputMethod} className="pb-0">
              <div className="-mx-4 grid grid-cols-1 divide-y divide-hairline border-t border-hairline sm:grid-cols-3 sm:divide-x sm:divide-y-0 rtl:sm:divide-x-reverse">
                {INJECTION_MODES.map((id) => {
                  const active = config.injection.mode === id;
                  const meta = strings.injectionModes[id];
                  return (
                    <button
                      key={id}
                      type="button"
                      aria-pressed={active}
                      onClick={() =>
                        void onUpdateConfig({ injection: { mode: id } })
                      }
                      className={cn(
                        'flex cursor-pointer flex-col items-start gap-1 px-4 py-3 text-start transition-colors duration-150',
                        active
                          ? 'bg-raised'
                          : 'bg-transparent hover:bg-raised/50',
                      )}
                    >
                      <div className="flex w-full items-center justify-between gap-2">
                        <span className="text-[13px] font-medium text-fg">
                          {meta.label}
                        </span>
                        {active ? (
                          <span
                            className="size-1.5 shrink-0 rounded-full bg-fg"
                            aria-hidden="true"
                          />
                        ) : null}
                      </div>
                      <p className="text-[12px] leading-relaxed text-fg-muted">
                        {meta.desc}
                      </p>
                    </button>
                  );
                })}
              </div>
            </SettingRow>

            <SettingRow
              label={strings.shortcuts.cadenceTitle}
              description={strings.shortcuts.cadenceDesc}
              control={
                <Select
                  value={config.injection.commitGranularity}
                  aria-label={strings.shortcuts.cadenceTitle}
                  containerClassName="w-48"
                  onChange={(e) =>
                    void onUpdateConfig({
                      injection: {
                        commitGranularity: e.target.value as CommitGranularity,
                      },
                    })
                  }
                >
                  <option value="auto">{strings.shortcuts.cadenceAuto}</option>
                  <option value="live_prefix_lock">
                    {strings.shortcuts.cadenceLive}
                  </option>
                  <option value="utterance_commit">
                    {strings.shortcuts.cadenceUtterance}
                  </option>
                </Select>
              }
            />

            <SettingRow
              label={strings.shortcuts.trailingSpaceTitle}
              description={strings.shortcuts.trailingSpaceDesc}
              control={
                <Switch
                  checked={config.injection.appendTrailingSpace}
                  aria-label={strings.shortcuts.trailingSpaceTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      injection: { appendTrailingSpace: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={strings.shortcuts.autoCopyTitle}
              description={strings.shortcuts.autoCopyDesc}
              control={
                <Switch
                  checked={config.injection.autoCopyOnFinish}
                  aria-label={strings.shortcuts.autoCopyTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      injection: { autoCopyOnFinish: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={strings.shortcuts.terminalPasteTitle}
              description={strings.shortcuts.terminalPasteDesc}
              control={
                <Switch
                  checked={config.injection.forceTerminalPaste}
                  aria-label={strings.shortcuts.terminalPasteTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      injection: { forceTerminalPaste: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={strings.shortcuts.restoreDelayTitle}
              description={strings.shortcuts.restoreDelayDesc}
              control={
                <span
                  dir="ltr"
                  className="font-mono-tech text-[12.5px] text-fg-secondary"
                >
                  {restoreDelaySlider.value} ms
                  {config.injection.clipboardRestoreDelayMs === null &&
                  restoreDelaySlider.value === defaultDelayMs
                    ? ` · ${strings.shortcuts.defaultTag}`
                    : ''}
                </span>
              }
            >
              <div className="flex flex-col gap-1.5">
                <RangeSlider
                  min={60}
                  max={400}
                  step={10}
                  value={restoreDelaySlider.value}
                  onChange={(e) =>
                    restoreDelaySlider.setValue(
                      Number.parseInt(e.target.value, 10),
                    )
                  }
                  onPointerUp={restoreDelaySlider.flush}
                  onKeyUp={restoreDelaySlider.flush}
                  onBlur={restoreDelaySlider.flush}
                  aria-label={strings.shortcuts.restoreDelayTitle}
                />
                <div className="flex items-center justify-between text-[11.5px] text-fg-muted">
                  <span dir="ltr" className="font-mono-tech">
                    60 ms
                  </span>
                  {config.injection.clipboardRestoreDelayMs !== null ? (
                    <button
                      type="button"
                      onClick={() => {
                        restoreDelaySlider.cancel();
                        void onUpdateConfig({
                          injection: { clipboardRestoreDelayMs: null },
                        });
                      }}
                      className="cursor-pointer text-fg-secondary underline-offset-2 hover:text-fg hover:underline"
                    >
                      {strings.shortcuts.resetDelay(defaultDelayMs)}
                    </button>
                  ) : null}
                  <span dir="ltr" className="font-mono-tech">
                    400 ms
                  </span>
                </div>
              </div>
            </SettingRow>
          </SettingGroup>

          {/* Section 3: System Environment Readout */}
          <SettingGroup title={strings.shortcuts.envSection}>
            <div className="grid grid-cols-2 gap-x-6 gap-y-3 px-4 py-3.5 text-[12.5px]">
              <div className="flex flex-col gap-0.5">
                <span className="text-fg-muted">
                  {strings.shortcuts.envOsDisplay}
                </span>
                <span dir="ltr" className="font-mono-tech text-fg-secondary">
                  {platformCaps
                    ? `${platformCaps.os} · ${platformCaps.displayServer}`
                    : '—'}
                </span>
              </div>
              <div className="flex flex-col gap-0.5">
                <span className="text-fg-muted">
                  {strings.shortcuts.envInjector}
                </span>
                <span
                  dir="ltr"
                  className="truncate font-mono-tech text-fg-secondary"
                >
                  {platformCaps?.activeInjectorTier ?? '—'}
                </span>
              </div>
              <div className="flex flex-col gap-0.5">
                <span className="text-fg-muted">
                  {strings.shortcuts.envWindowQuery}
                </span>
                <span className="text-fg-secondary">
                  {platformCaps?.supportsActiveWindowQuery
                    ? strings.shortcuts.envSupported
                    : strings.shortcuts.envManualFallback}
                </span>
              </div>
              <div className="flex flex-col gap-0.5">
                <span className="text-fg-muted">
                  {strings.shortcuts.envGraphics}
                </span>
                <span dir="ltr" className="font-mono-tech text-fg-secondary">
                  {platformCaps
                    ? `${platformCaps.nvidiaDetected ? 'NVIDIA' : 'Mesa / Standard'} · ${
                        platformCaps.dmabufDisabled ? 'Compat' : 'Native'
                      }`
                    : '—'}
                </span>
              </div>
            </div>
          </SettingGroup>
        </div>
      </div>
    </div>
  );
}

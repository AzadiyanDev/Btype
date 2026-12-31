import {
  AlertTriangle,
  Check,
  CheckCircle2,
  Copy,
  Keyboard,
  RefreshCw,
  X,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '../components/ui/cn';
import {
  Button,
  Kbd,
  SegmentedControl,
} from '../components/ui/primitives';
import type { StudioStrings } from '../shared/i18n';
import {
  onShortcutTestEvent,
  retryShortcutRegistration,
  setShortcutCapturePaused,
  startShortcutTest,
  stopShortcutTest,
} from '../shared/ipc';
import {
  captureShortcutFromKeyEvent,
  formatShortcutLabel,
  getRecommendedPresets,
  isAsciiShortcutLabel,
  RESERVED_SHORTCUTS,
} from '../shared/shortcutKeys';
import type {
  AppConfig,
  AppConfigPatch,
  DictationMode,
  PlatformCapabilities,
  ShortcutStatus,
} from '../shared/types';
import type { StudioToast } from './StudioApp';

export interface ShortcutSetupModalProps {
  open: boolean;
  config: AppConfig;
  shortcutStatus: ShortcutStatus | null;
  platformCaps: PlatformCapabilities | null;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<boolean>;
  onStatusChange: (status: ShortcutStatus) => void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
  onClose: () => void;
}

type TestPhase = 'waiting' | 'holding' | 'verified';

export function ShortcutSetupModal({
  open,
  config,
  shortcutStatus,
  platformCaps,
  strings,
  onUpdateConfig,
  onStatusChange,
  onPushToast,
  onClose,
}: ShortcutSetupModalProps) {
  const [isRecording, setIsRecording] = useState(false);
  const [isUpdatingConfig, setIsUpdatingConfig] = useState(false);
  const [conflictMsg, setConflictMsg] = useState<string | null>(null);
  const [testPhase, setTestPhase] = useState<TestPhase>('waiting');
  const [verifiedHoldMs, setVerifiedHoldMs] = useState<number>(0);
  const [verifiedBackend, setVerifiedBackend] = useState<string | null>(null);
  const [retrying, setRetrying] = useState(false);
  const [copiedCmd, setCopiedCmd] = useState(false);
  const [saving, setSaving] = useState(false);
  const copiedTimerRef = useRef<number | null>(null);

  const mode = config.shortcuts.mode;
  const activeRawBinding =
    mode === 'push_to_talk'
      ? config.shortcuts.pushToTalk || config.shortcuts.toggleDictation
      : config.shortcuts.toggleDictation;
  const activeLabel = formatShortcutLabel(activeRawBinding, strings);

  const presets = useMemo(
    () => getRecommendedPresets(mode, platformCaps?.os),
    [mode, platformCaps?.os],
  );

  const modeOptions = useMemo(
    () => [
      {
        value: 'push_to_talk' as DictationMode,
        label: strings.shortcuts.modePushToTalk,
      },
      {
        value: 'toggle' as DictationMode,
        label: strings.shortcuts.modeToggle,
      },
    ],
    [strings.shortcuts],
  );

  // Reset local UI state whenever modal closes/opens or active binding/mode changes
  useEffect(() => {
    if (!open) {
      setIsRecording(false);
      setIsUpdatingConfig(false);
      setConflictMsg(null);
      return;
    }
    setTestPhase('waiting');
    setVerifiedHoldMs(0);
    setVerifiedBackend(null);
    setConflictMsg(null);
  }, [open, mode, activeRawBinding]);

  // Keep real backend test mode active while modal is open, not recording, and config update is settled
  useEffect(() => {
    if (!open) return;
    let cancelled = false;
    let unlisten: (() => void) | null = null;

    if (isRecording) {
      void stopShortcutTest().catch(() => {});
      void setShortcutCapturePaused(true).catch(() => {});
      return () => {
        void setShortcutCapturePaused(false).catch(() => {});
      };
    }

    if (isUpdatingConfig) {
      return;
    }

    void startShortcutTest()
      .then((status) => {
        if (!cancelled) onStatusChange(status);
      })
      .catch(() => {});

    void onShortcutTestEvent((evt) => {
      if (cancelled) return;
      if (evt.phase === 'pressed') {
        setTestPhase('holding');
        setVerifiedBackend(evt.backend);
      } else if (evt.phase === 'verified') {
        setTestPhase('verified');
        setVerifiedHoldMs(evt.holdMs);
        setVerifiedBackend(evt.backend);
      }
    }).then((fn) => {
      if (cancelled) {
        fn();
      } else {
        unlisten = fn;
      }
    });

    return () => {
      cancelled = true;
      if (unlisten) unlisten();
      void stopShortcutTest().catch(() => {});
      void setShortcutCapturePaused(false).catch(() => {});
    };
  }, [open, isRecording, isUpdatingConfig, mode, activeRawBinding, onStatusChange]);

  useEffect(() => {
    return () => {
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
    };
  }, []);

  const applyShortcut = useCallback(
    async (combo: string, targetMode: DictationMode) => {
      setConflictMsg(null);
      setIsRecording(false);
      setIsUpdatingConfig(true);
      setTestPhase('waiting');
      setVerifiedHoldMs(0);
      setVerifiedBackend(null);

      try {
        if (targetMode === 'push_to_talk') {
          await onUpdateConfig({
            shortcuts: {
              mode: 'push_to_talk',
              pushToTalk: combo,
            },
          });
        } else {
          await onUpdateConfig({
            shortcuts: {
              mode: 'toggle',
              toggleDictation: combo,
            },
          });
        }
      } finally {
        setIsUpdatingConfig(false);
      }
    },
    [onUpdateConfig],
  );

  // Key capture listener while recording
  useEffect(() => {
    if (!open || !isRecording) return;

    const handleKeyDown = (e: KeyboardEvent) => {
      e.preventDefault();
      e.stopPropagation();

      if (e.code === 'Escape' || e.key === 'Escape') {
        setIsRecording(false);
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

      void applyShortcut(combo, mode);
    };

    window.addEventListener('keydown', handleKeyDown, true);
    return () => window.removeEventListener('keydown', handleKeyDown, true);
  }, [open, isRecording, mode, applyShortcut, strings.shortcuts]);

  const handleModeChange = async (nextMode: DictationMode) => {
    setConflictMsg(null);
    setIsRecording(false);
    setIsUpdatingConfig(true);
    setTestPhase('waiting');
    try {
      const nextPatch: AppConfigPatch =
        nextMode === 'push_to_talk' && !config.shortcuts.pushToTalk
          ? {
              shortcuts: {
                mode: nextMode,
                pushToTalk:
                  platformCaps?.os === 'windows' ? 'ControlRight' : 'AltRight',
              },
            }
          : { shortcuts: { mode: nextMode } };
      await onUpdateConfig(nextPatch);
    } finally {
      setIsUpdatingConfig(false);
    }
  };

  const handleRetry = async () => {
    setRetrying(true);
    try {
      const status = await retryShortcutRegistration();
      onStatusChange(status);
      if (status.registered) {
        await startShortcutTest();
      }
    } finally {
      setRetrying(false);
    }
  };

  const handleCopyCommand = async (cmd: string) => {
    try {
      await navigator.clipboard.writeText(cmd);
      setCopiedCmd(true);
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      copiedTimerRef.current = window.setTimeout(() => {
        copiedTimerRef.current = null;
        setCopiedCmd(false);
      }, 1600);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const handleFinish = async (verified: boolean) => {
    setSaving(true);
    try {
      await stopShortcutTest().catch(() => {});
      await setShortcutCapturePaused(false).catch(() => {});
      await onUpdateConfig({
        shortcuts: {
          setupCompleted: true,
          verifiedAtMs: verified ? Date.now() : config.shortcuts.verifiedAtMs,
        },
      });
      if (verified) {
        onPushToast({
          tone: 'success',
          message: strings.shortcuts.setupModal.verifiedSavedToast,
        });
      }
      onClose();
    } finally {
      setSaving(false);
    }
  };

  if (!open) return null;

  const sm = strings.shortcuts.setupModal;
  const isRegistered = shortcutStatus?.registered ?? false;
  const isEvdevPermission =
    shortcutStatus?.backend === 'unavailable_evdev_permission';
  const remediationCmd =
    shortcutStatus?.remediation ?? 'sudo usermod -aG input $USER';
  const effectiveBackend = verifiedBackend ?? shortcutStatus?.backend ?? '';

  return (
    <div
      role="dialog"
      aria-modal="true"
      aria-labelledby="shortcut-setup-title"
      className="fixed inset-0 z-50 flex items-center justify-center bg-black/65 p-4 backdrop-blur-[2px]"
    >
      <div className="flex max-h-[90vh] w-full max-w-lg flex-col overflow-hidden rounded-2xl border border-strong bg-surface [box-shadow:var(--shadow-popover)]">
        {/* Header */}
        <div className="flex items-start justify-between gap-3 border-b border-hairline px-5 py-4">
          <div className="flex items-start gap-3">
            <div className="mt-0.5 flex size-9 shrink-0 items-center justify-center rounded-xl border border-hairline bg-raised text-fg">
              <Keyboard className="size-4" strokeWidth={1.7} />
            </div>
            <div className="flex flex-col gap-1">
              <h2
                id="shortcut-setup-title"
                className="text-[15.5px] font-semibold text-fg"
              >
                {sm.title}
              </h2>
              <p className="text-[12.5px] leading-relaxed text-fg-muted">
                {sm.subtitle}
              </p>
            </div>
          </div>
          <button
            type="button"
            onClick={onClose}
            aria-label={strings.common.dismiss}
            className="cursor-pointer rounded-lg p-1.5 text-fg-muted transition-colors hover:bg-raised hover:text-fg"
          >
            <X className="size-4" strokeWidth={1.7} />
          </button>
        </div>

        {/* Body */}
        <div className="flex flex-1 flex-col gap-4 overflow-y-auto px-5 py-4">
          {/* Step 1: Activation Mode */}
          <div className="flex items-center justify-between gap-4 rounded-xl border border-hairline bg-canvas px-4 py-3">
            <span className="text-[13px] font-medium text-fg">
              {sm.stepChooseMode}
            </span>
            <SegmentedControl
              value={mode}
              options={modeOptions}
              onChange={(next) => void handleModeChange(next)}
              aria-label={strings.shortcuts.triggerMode}
            />
          </div>

          {/* Step 2: Choose Shortcut + Presets */}
          <div className="flex flex-col gap-3 rounded-xl border border-hairline bg-canvas px-4 py-3.5">
            <div className="flex items-center justify-between gap-3">
              <span className="text-[13px] font-medium text-fg">
                {sm.stepChooseKey}
              </span>
              <Button
                variant={isRecording ? 'primary' : 'secondary'}
                size="sm"
                onClick={() => {
                  setConflictMsg(null);
                  setIsRecording((cur) => !cur);
                }}
              >
                {isRecording ? (
                  <span>{strings.shortcuts.pressKeys}</span>
                ) : (
                  <>
                    <span
                      dir={isAsciiShortcutLabel(activeLabel) ? 'ltr' : 'auto'}
                      className={
                        isAsciiShortcutLabel(activeLabel)
                          ? 'font-mono-tech'
                          : undefined
                      }
                    >
                      {activeLabel}
                    </span>
                    <span className="text-fg-muted">·</span>
                    <span>{sm.recordKeyBtn}</span>
                  </>
                )}
              </Button>
            </div>

            {isRecording ? (
              <p className="text-[12px] text-fg-secondary">
                {sm.recordingHint}
              </p>
            ) : null}

            {conflictMsg ? (
              <p className="text-[12px] text-danger">{conflictMsg}</p>
            ) : null}

            <div className="flex flex-wrap items-center gap-1.5 border-t border-hairline pt-2.5">
              <span className="me-1 text-[11.5px] text-fg-muted">
                {sm.presetsLabel}:
              </span>
              {presets.map((preset) => {
                const selected = activeRawBinding === preset.combo;
                const label = formatShortcutLabel(preset.combo, strings);
                const ascii = isAsciiShortcutLabel(label);
                return (
                  <button
                    key={preset.combo}
                    type="button"
                    onClick={() => void applyShortcut(preset.combo, mode)}
                    className={cn(
                      'cursor-pointer rounded-md border px-2 py-1 text-[11.5px] transition-colors',
                      ascii && 'font-mono-tech',
                      selected
                        ? 'border-strong bg-raised text-fg'
                        : 'border-hairline bg-surface text-fg-secondary hover:border-strong hover:text-fg',
                    )}
                    dir={ascii ? 'ltr' : 'auto'}
                  >
                    {label}
                  </button>
                );
              })}
            </div>
          </div>

          {/* Step 3: Live OS Backend Verification */}
          <div
            className={cn(
              'flex flex-col gap-3 rounded-xl border px-4 py-3.5 transition-colors duration-150',
              testPhase === 'verified'
                ? 'border-ok/40 bg-ok/5'
                : !isRegistered && !isRecording
                  ? 'border-danger/40 bg-danger/5'
                  : testPhase === 'holding'
                    ? 'border-accent/50 bg-accent/5'
                    : 'border-hairline bg-canvas',
            )}
          >
            <div className="flex items-center justify-between gap-2">
              <span className="text-[13px] font-medium text-fg">
                {sm.stepTestLive}
              </span>
              {effectiveBackend ? (
                <span className="rounded-md border border-hairline bg-surface px-2 py-0.5 text-[11px] text-fg-muted">
                  {strings.shortcuts.backendLabel(effectiveBackend)}
                </span>
              ) : null}
            </div>

            {testPhase === 'verified' ? (
              <div className="flex items-start justify-between gap-3">
                <div className="flex items-start gap-2.5">
                  <CheckCircle2
                    className="mt-0.5 size-4 shrink-0 text-ok"
                    strokeWidth={1.8}
                  />
                  <p className="text-[12.5px] leading-relaxed text-fg">
                    {mode === 'push_to_talk'
                      ? sm.testVerifiedPtt(activeLabel, verifiedHoldMs)
                      : sm.testVerifiedToggle(activeLabel)}
                  </p>
                </div>
                <Button
                  variant="ghost"
                  size="sm"
                  onClick={() => setTestPhase('waiting')}
                >
                  {sm.testAgain}
                </Button>
              </div>
            ) : !isRegistered && !isRecording ? (
              <div className="flex flex-col gap-2.5">
                <div className="flex items-start gap-2">
                  <AlertTriangle
                    className="mt-0.5 size-4 shrink-0 text-danger"
                    strokeWidth={1.8}
                  />
                  <div className="flex flex-col gap-1">
                    <span className="text-[12.5px] font-medium text-fg">
                      {sm.testBlockedTitle}
                    </span>
                    <p className="text-[12px] leading-relaxed text-fg-secondary">
                      {isEvdevPermission
                        ? sm.testWaylandPermissionHint
                        : shortcutStatus?.error || sm.testConflictHint}
                    </p>
                  </div>
                </div>

                {isEvdevPermission ? (
                  <div className="flex items-center justify-between gap-2 rounded-lg border border-hairline bg-surface px-3 py-2">
                    <code
                      dir="ltr"
                      className="truncate font-mono-tech text-[11.5px] text-fg-secondary"
                    >
                      {remediationCmd}
                    </code>
                    <div className="flex shrink-0 items-center gap-1.5">
                      <Button
                        variant="secondary"
                        size="sm"
                        onClick={() => void handleCopyCommand(remediationCmd)}
                      >
                        {copiedCmd ? (
                          <Check className="size-3.5 text-ok" strokeWidth={1.7} />
                        ) : (
                          <Copy className="size-3.5" strokeWidth={1.7} />
                        )}
                        <span>
                          {copiedCmd
                            ? strings.studio.copied
                            : strings.shortcuts.copyFixCommand}
                        </span>
                      </Button>
                      <Button
                        variant="ghost"
                        size="sm"
                        disabled={retrying}
                        onClick={() => void handleRetry()}
                      >
                        <RefreshCw
                          className={cn('size-3.5', retrying && 'animate-spin')}
                          strokeWidth={1.7}
                        />
                        <span>{strings.shortcuts.retryRegister}</span>
                      </Button>
                    </div>
                  </div>
                ) : (
                  <div className="flex justify-end">
                    <Button
                      variant="secondary"
                      size="sm"
                      disabled={retrying}
                      onClick={() => void handleRetry()}
                    >
                      <RefreshCw
                        className={cn('size-3.5', retrying && 'animate-spin')}
                        strokeWidth={1.7}
                      />
                      <span>{strings.shortcuts.retryRegister}</span>
                    </Button>
                  </div>
                )}
              </div>
            ) : (
              <div className="flex items-center gap-3 py-1">
                <span
                  className={cn(
                    'size-2.5 shrink-0 rounded-full',
                    testPhase === 'holding'
                      ? 'bg-accent'
                      : 'bg-fg-muted/70',
                  )}
                />
                <p className="flex-1 text-[12.5px] leading-relaxed text-fg-secondary">
                  {testPhase === 'holding'
                    ? sm.testHoldingPtt(activeLabel)
                    : mode === 'push_to_talk'
                      ? sm.testWaitingPtt(activeLabel)
                      : sm.testWaitingToggle(activeLabel)}
                </p>
                <Kbd>{activeLabel}</Kbd>
              </div>
            )}
          </div>
        </div>

        {/* Footer */}
        <div className="flex items-center justify-between gap-3 border-t border-hairline px-5 py-3.5">
          <Button variant="ghost" size="sm" onClick={onClose}>
            {sm.skipForNowBtn}
          </Button>
          <div className="flex items-center gap-2">
            {testPhase !== 'verified' ? (
              <Button
                variant="secondary"
                size="sm"
                disabled={saving}
                onClick={() => void handleFinish(false)}
              >
                {sm.saveWithoutTestBtn}
              </Button>
            ) : (
              <Button
                variant="primary"
                size="sm"
                disabled={saving}
                onClick={() => void handleFinish(true)}
              >
                <Check className="size-3.5" strokeWidth={1.8} />
                <span>{sm.finishBtn}</span>
              </Button>
            )}
          </div>
        </div>
      </div>
    </div>
  );
}

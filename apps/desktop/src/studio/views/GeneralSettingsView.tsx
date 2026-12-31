import {
  ArrowUpCircle,
  CheckCircle2,
  Download,
  RefreshCw,
  RotateCcw,
  Trash2,
  Upload,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type ChangeEvent } from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  PageHeader,
  SegmentedControl,
  Select,
  SettingGroup,
  SettingRow,
  Switch,
} from '../../components/ui/primitives';
import type { StudioStrings } from '../../shared/i18n';
import {
  clearHistory,
  getAutostartEnabled,
  resetConfig,
  setAutostartEnabled,
} from '../../shared/ipc';
import type {
  AppConfig,
  AppConfigPatch,
  AudioConfig,
  CommitGranularity,
  CustomReplacement,
  DecodeProfile,
  DictationMode,
  DigitPolicy,
  HistoryConfig,
  InjectionConfig,
  InjectionMode,
  LanguageMode,
  OverlayAnchor,
  OverlayConfig,
  OverlaySizePreset,
  OverlayThemeId,
  ShortcutsConfig,
  SttConfig,
  UiConfig,
  UiLanguage,
  UiTheme,
  UpdateInfo,
  UpdateProgress,
  UpdatesConfig,
  WritingStyle,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface GeneralSettingsViewProps {
  config: AppConfig;
  strings: StudioStrings;
  updateInfo: UpdateInfo | null;
  updateProgress: UpdateProgress | null;
  updateBusy: 'checking' | 'installing' | null;
  onCheckUpdates: () => void;
  onInstallUpdate: () => void;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<boolean | void> | void;
  onConfigReplaced: (next: AppConfig) => void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const MAX_IMPORT_JSON_BYTES = 2 * 1024 * 1024;

const isRecord = (v: unknown): v is Record<string, unknown> =>
  Boolean(v) && typeof v === 'object' && !Array.isArray(v);

const isBool = (v: unknown): v is boolean => typeof v === 'boolean';
const isFiniteNum = (v: unknown): v is number =>
  typeof v === 'number' && Number.isFinite(v);
const clampFloat = (v: number, min: number, max: number): number =>
  Math.min(max, Math.max(min, v));
const clampInt = (v: number, min: number, max: number): number =>
  Math.min(max, Math.max(min, Math.round(v)));

const isOneOf = <T extends string>(v: unknown, allowed: readonly T[]): v is T =>
  typeof v === 'string' && (allowed as readonly string[]).includes(v);

function sanitizeImportedConfigPatch(raw: unknown): AppConfigPatch | null {
  if (!isRecord(raw)) return null;
  const patch: AppConfigPatch = {};
  let sectionCount = 0;

  if (isRecord(raw.audio)) {
    const a: Partial<AudioConfig> = {};
    // Machine-specific `audio.deviceId` is intentionally omitted on import
    // (like `stt.activeModelId`) so cross-machine imports never break capture.
    if (isBool(raw.audio.rnnoiseEnabled)) a.rnnoiseEnabled = raw.audio.rnnoiseEnabled;
    if (isFiniteNum(raw.audio.vadSensitivity)) {
      a.vadSensitivity = clampFloat(raw.audio.vadSensitivity, 0.0, 1.0);
    }
    if (isFiniteNum(raw.audio.vadHangoverMs)) {
      a.vadHangoverMs = clampInt(raw.audio.vadHangoverMs, 50, 3000);
    }
    if (isFiniteNum(raw.audio.autoStopSilenceMs)) {
      const ms = Math.round(raw.audio.autoStopSilenceMs);
      a.autoStopSilenceMs = ms <= 0 ? 0 : clampInt(ms, 1000, 30000);
    }
    if (isBool(raw.audio.soundCuesEnabled)) a.soundCuesEnabled = raw.audio.soundCuesEnabled;
    if (Object.keys(a).length > 0) {
      patch.audio = a;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.stt)) {
    const s: Partial<SttConfig> = {};
    if (isOneOf<LanguageMode>(raw.stt.languageMode, ['fa', 'en', 'auto'])) {
      s.languageMode = raw.stt.languageMode;
    }
    if (isFiniteNum(raw.stt.threads)) s.threads = clampInt(raw.stt.threads, 0, 8);
    if (
      isOneOf<DecodeProfile>(raw.stt.decodeProfile, [
        'fastest',
        'balanced',
        'highest_accuracy',
      ])
    ) {
      s.decodeProfile = raw.stt.decodeProfile;
    }
    if (
      isOneOf<WritingStyle>(raw.stt.writingStyle, [
        'standard',
        'formal',
        'casual',
        'code',
      ])
    ) {
      s.writingStyle = raw.stt.writingStyle;
    }
    if (isBool(raw.stt.zwnjEnabled)) s.zwnjEnabled = raw.stt.zwnjEnabled;
    if (isBool(raw.stt.zwnjAstAfterHe)) s.zwnjAstAfterHe = raw.stt.zwnjAstAfterHe;
    if (isBool(raw.stt.persianCompoundsEnabled)) {
      s.persianCompoundsEnabled = raw.stt.persianCompoundsEnabled;
    }
    if (isBool(raw.stt.persianPunctuationEnabled)) {
      s.persianPunctuationEnabled = raw.stt.persianPunctuationEnabled;
    }
    if (
      isOneOf<DigitPolicy>(raw.stt.digitPolicy, [
        'preserve_model',
        'persian_digits',
        'ascii_digits',
      ])
    ) {
      s.digitPolicy = raw.stt.digitPolicy;
    }
    if (isBool(raw.stt.autoCapitalizeEnabled)) {
      s.autoCapitalizeEnabled = raw.stt.autoCapitalizeEnabled;
    }
    if (isBool(raw.stt.englishContractionsEnabled)) {
      s.englishContractionsEnabled = raw.stt.englishContractionsEnabled;
    }
    if (isBool(raw.stt.techVocabularyEnabled)) {
      s.techVocabularyEnabled = raw.stt.techVocabularyEnabled;
    }
    if (isBool(raw.stt.autoEndPunctuation)) {
      s.autoEndPunctuation = raw.stt.autoEndPunctuation;
    }
    if (isBool(raw.stt.removeFillerWords)) {
      s.removeFillerWords = raw.stt.removeFillerWords;
    }
    if (isBool(raw.stt.voiceCommandsEnabled)) {
      s.voiceCommandsEnabled = raw.stt.voiceCommandsEnabled;
    }
    if (Array.isArray(raw.stt.customReplacements)) {
      const validRules: CustomReplacement[] = [];
      for (const item of raw.stt.customReplacements) {
        if (
          isRecord(item) &&
          typeof item.from === 'string' &&
          typeof item.to === 'string' &&
          item.from.trim() &&
          item.to.trim()
        ) {
          validRules.push({ from: item.from.trim(), to: item.to.trim() });
        }
      }
      s.customReplacements = validRules.slice(0, 200);
    }
    if (Object.keys(s).length > 0) {
      patch.stt = s;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.overlay)) {
    const o: Partial<OverlayConfig> = {};
    if (
      isOneOf<OverlayThemeId>(raw.overlay.theme, [
        'crimson_liquid',
        'obsidian_mercury',
        'neon_cyan',
      ])
    ) {
      o.theme = raw.overlay.theme;
    }
    if (
      isOneOf<OverlaySizePreset>(raw.overlay.sizePreset, [
        'compact',
        'standard',
        'large',
      ])
    ) {
      o.sizePreset = raw.overlay.sizePreset;
    }
    if (
      isOneOf<OverlayAnchor>(raw.overlay.anchor, [
        'bottom_center',
        'top_center',
        'bottom_right',
        'bottom_left',
        'custom',
      ])
    ) {
      o.anchor = raw.overlay.anchor;
    }
    if (raw.overlay.customAnchor === null) {
      o.customAnchor = null;
    } else if (
      isRecord(raw.overlay.customAnchor) &&
      typeof raw.overlay.customAnchor.monitorId === 'string' &&
      isFiniteNum(raw.overlay.customAnchor.xPct) &&
      isFiniteNum(raw.overlay.customAnchor.yPct)
    ) {
      o.customAnchor = {
        monitorId: raw.overlay.customAnchor.monitorId,
        xPct: clampFloat(raw.overlay.customAnchor.xPct, 0.0, 1.0),
        yPct: clampFloat(raw.overlay.customAnchor.yPct, 0.0, 1.0),
      };
    }
    if (isFiniteNum(raw.overlay.opacity)) {
      o.opacity = clampFloat(raw.overlay.opacity, 0.35, 1.0);
    }
    if (isFiniteNum(raw.overlay.reactivity)) {
      o.reactivity = clampFloat(raw.overlay.reactivity, 0.25, 2.0);
    }
    if (isBool(raw.overlay.showCaption)) o.showCaption = raw.overlay.showCaption;
    if (isFiniteNum(raw.overlay.captionFadeDelayMs)) {
      o.captionFadeDelayMs = clampInt(raw.overlay.captionFadeDelayMs, 500, 30000);
    }
    if (isBool(raw.overlay.rendererCompatibilityMode)) {
      o.rendererCompatibilityMode = raw.overlay.rendererCompatibilityMode;
    }
    if (Object.keys(o).length > 0) {
      patch.overlay = o;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.shortcuts)) {
    const sc: Partial<ShortcutsConfig> = {};
    if (
      typeof raw.shortcuts.toggleDictation === 'string' &&
      raw.shortcuts.toggleDictation.trim()
    ) {
      sc.toggleDictation = raw.shortcuts.toggleDictation.trim();
    }
    if (
      raw.shortcuts.pushToTalk === null ||
      typeof raw.shortcuts.pushToTalk === 'string'
    ) {
      sc.pushToTalk = raw.shortcuts.pushToTalk;
    }
    if (isOneOf<DictationMode>(raw.shortcuts.mode, ['toggle', 'push_to_talk'])) {
      sc.mode = raw.shortcuts.mode;
    }
    if (Object.keys(sc).length > 0) {
      patch.shortcuts = sc;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.injection)) {
    const inj: Partial<InjectionConfig> = {};
    if (
      isOneOf<InjectionMode>(raw.injection.mode, [
        'auto_type',
        'clipboard_safe',
        'overlay_only',
      ])
    ) {
      inj.mode = raw.injection.mode;
    }
    if (
      isOneOf<CommitGranularity>(raw.injection.commitGranularity, [
        'auto',
        'live_prefix_lock',
        'utterance_commit',
      ])
    ) {
      inj.commitGranularity = raw.injection.commitGranularity;
    }
    if (isBool(raw.injection.forceTerminalPaste)) {
      inj.forceTerminalPaste = raw.injection.forceTerminalPaste;
    }
    if (
      raw.injection.clipboardRestoreDelayMs === null ||
      isFiniteNum(raw.injection.clipboardRestoreDelayMs)
    ) {
      inj.clipboardRestoreDelayMs =
        raw.injection.clipboardRestoreDelayMs === null
          ? null
          : clampInt(raw.injection.clipboardRestoreDelayMs, 60, 400);
    }
    if (isBool(raw.injection.appendTrailingSpace)) {
      inj.appendTrailingSpace = raw.injection.appendTrailingSpace;
    }
    if (isBool(raw.injection.autoCopyOnFinish)) {
      inj.autoCopyOnFinish = raw.injection.autoCopyOnFinish;
    }
    if (Object.keys(inj).length > 0) {
      patch.injection = inj;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.history)) {
    const h: Partial<HistoryConfig> = {};
    if (isBool(raw.history.saveHistory)) h.saveHistory = raw.history.saveHistory;
    if (isFiniteNum(raw.history.retentionDays)) {
      h.retentionDays = clampInt(raw.history.retentionDays, 0, 3650);
    }
    if (Object.keys(h).length > 0) {
      patch.history = h;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.ui)) {
    const u: Partial<UiConfig> = {};
    if (isOneOf<UiLanguage>(raw.ui.language, ['en', 'fa'])) {
      u.language = raw.ui.language;
    }
    if (isOneOf<UiTheme>(raw.ui.theme, ['dark', 'light', 'system'])) {
      u.theme = raw.ui.theme;
    }
    if (isBool(raw.ui.startMinimizedToTray)) {
      u.startMinimizedToTray = raw.ui.startMinimizedToTray;
    }
    if (Object.keys(u).length > 0) {
      patch.ui = u;
      sectionCount += 1;
    }
  }

  if (isRecord(raw.updates)) {
    const up: Partial<UpdatesConfig> = {};
    if (isBool(raw.updates.autoCheck)) {
      up.autoCheck = raw.updates.autoCheck;
    }
    if (Object.keys(up).length > 0) {
      patch.updates = up;
      sectionCount += 1;
    }
  }

  return sectionCount > 0 ? patch : null;
}

export function GeneralSettingsView({
  config,
  strings,
  updateInfo,
  updateProgress,
  updateBusy,
  onCheckUpdates,
  onInstallUpdate,
  onUpdateConfig,
  onConfigReplaced,
  onPushToast,
}: GeneralSettingsViewProps) {
  const [confirmClear, setConfirmClear] = useState(false);
  const [confirmReset, setConfirmReset] = useState(false);
  const [showReleaseNotes, setShowReleaseNotes] = useState(false);
  const [busyAction, setBusyAction] = useState<'clear' | 'reset' | null>(null);
  const [autostartEnabled, setAutostartState] = useState(false);
  const [autostartLoading, setAutostartLoading] = useState(true);
  const [autostartUpdating, setAutostartUpdating] = useState(false);

  const importConfigInputRef = useRef<HTMLInputElement | null>(null);

  useEffect(() => {
    let mounted = true;
    void getAutostartEnabled()
      .then((enabled) => {
        if (mounted) setAutostartState(enabled);
      })
      .catch(() => {})
      .finally(() => {
        if (mounted) setAutostartLoading(false);
      });
    return () => {
      mounted = false;
    };
  }, []);

  const themeOptions = useMemo(
    () => [
      { value: 'dark' as UiTheme, label: strings.general.themeDark },
      { value: 'light' as UiTheme, label: strings.general.themeLight },
      { value: 'system' as UiTheme, label: strings.general.themeSystem },
    ],
    [strings.general],
  );

  const languageOptions = useMemo(
    () => [
      { value: 'en' as UiLanguage, label: 'English' },
      { value: 'fa' as UiLanguage, label: 'فارسی' },
    ],
    [],
  );

  const decodeProfileOptions = useMemo(
    () => [
      {
        value: 'fastest' as DecodeProfile,
        label: strings.general.decodeFastest,
      },
      {
        value: 'balanced' as DecodeProfile,
        label: strings.general.decodeBalanced,
      },
      {
        value: 'highest_accuracy' as DecodeProfile,
        label: strings.general.decodeHighestAccuracy,
      },
    ],
    [strings.general],
  );

  const threadOptions = useMemo(
    () => [
      { value: 0, label: strings.general.cpuAuto },
      { value: 1, label: strings.general.cpuLow },
      { value: 2, label: strings.general.cpuBalanced },
      { value: 4, label: strings.general.cpuFast },
    ],
    [strings.general],
  );

  const normalizedThreads = [0, 1, 2, 4].includes(config.stt.threads)
    ? config.stt.threads
    : 0;

  const activeDecodeProfile: DecodeProfile =
    config.stt.decodeProfile === 'balanced' ||
    config.stt.decodeProfile === 'highest_accuracy'
      ? config.stt.decodeProfile
      : 'fastest';

  const handleToggleAutostart = async (next: boolean) => {
    if (autostartUpdating) return;
    const prev = autostartEnabled;
    setAutostartState(next);
    setAutostartUpdating(true);
    try {
      const applied = await setAutostartEnabled(next);
      setAutostartState(applied);
      onPushToast({
        tone: 'success',
        message: applied
          ? strings.general.autostartEnabledToast
          : strings.general.autostartDisabledToast,
      });
    } catch (err) {
      setAutostartState(prev);
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error
            ? err.message
            : strings.general.autostartFailedToast,
      });
    } finally {
      setAutostartUpdating(false);
    }
  };

  const handleExportSettings = () => {
    const blob = new Blob([JSON.stringify(config, null, 2)], {
      type: 'application/json;charset=utf-8',
    });
    const url = URL.createObjectURL(blob);
    const a = document.createElement('a');
    a.href = url;
    a.download = 'btype-settings.json';
    document.body.appendChild(a);
    a.click();
    document.body.removeChild(a);
    window.setTimeout(() => URL.revokeObjectURL(url), 1000);
    onPushToast({
      tone: 'success',
      message: strings.general.exportSettingsToast,
    });
  };

  const handleImportSettingsFile = async (e: ChangeEvent<HTMLInputElement>) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    if (file.size > MAX_IMPORT_JSON_BYTES) {
      onPushToast({
        tone: 'warning',
        message: strings.general.importSettingsInvalidToast,
      });
      return;
    }
    try {
      const text = await file.text();
      const parsed: unknown = JSON.parse(text);
      const patch = sanitizeImportedConfigPatch(parsed);
      if (!patch) {
        onPushToast({
          tone: 'warning',
          message: strings.general.importSettingsInvalidToast,
        });
        return;
      }
      const ok = await onUpdateConfig(patch);
      if (ok !== false) {
        onPushToast({
          tone: 'success',
          message: strings.general.importSettingsToast,
        });
      }
    } catch {
      onPushToast({
        tone: 'warning',
        message: strings.general.importSettingsInvalidToast,
      });
    }
  };

  const handleConfirmClearHistory = async () => {
    setBusyAction('clear');
    try {
      const count = await clearHistory();
      setConfirmClear(false);
      onPushToast({
        tone: 'info',
        message: strings.general.historyClearedToast(count),
      });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to clear history',
      });
    } finally {
      setBusyAction(null);
    }
  };

  const handleConfirmReset = async () => {
    setBusyAction('reset');
    try {
      const next = await resetConfig();
      onConfigReplaced(next);
      setConfirmReset(false);
      onPushToast({ tone: 'success', message: strings.general.resetToast });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to reset settings',
      });
    } finally {
      setBusyAction(null);
    }
  };

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader title={strings.general.title} />

      <div className="flex-1 overflow-y-auto px-6 py-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-6">
          {/* Section 1: Interface */}
          <SettingGroup title={strings.general.interfaceSection}>
            <SettingRow
              label={strings.general.appearanceTitle}
              description={strings.general.appearanceDesc}
              control={
                <SegmentedControl
                  value={config.ui.theme}
                  options={themeOptions}
                  onChange={(theme) => void onUpdateConfig({ ui: { theme } })}
                  aria-label={strings.general.appearanceTitle}
                />
              }
            />

            <SettingRow
              label={strings.general.languageTitle}
              description={strings.general.languageDesc}
              control={
                <SegmentedControl
                  value={config.ui.language}
                  options={languageOptions}
                  onChange={(language) =>
                    void onUpdateConfig({ ui: { language } })
                  }
                  aria-label={strings.general.languageTitle}
                />
              }
            />

            <SettingRow
              label={strings.general.autostartTitle}
              description={strings.general.autostartDesc}
              control={
                <Switch
                  checked={autostartEnabled}
                  disabled={autostartLoading || autostartUpdating}
                  aria-label={strings.general.autostartTitle}
                  onCheckedChange={(v) => void handleToggleAutostart(v)}
                />
              }
            />

            <SettingRow
              label={strings.general.startInTrayTitle}
              description={strings.general.startInTrayDesc}
              control={
                <Switch
                  checked={config.ui.startMinimizedToTray}
                  aria-label={strings.general.startInTrayTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ ui: { startMinimizedToTray: v } })
                  }
                />
              }
            />
          </SettingGroup>

          {/* Section 2: Software Updates */}
          <SettingGroup title={strings.general.updatesSection}>
            <SettingRow
              label={strings.general.autoUpdateCheckTitle}
              description={strings.general.autoUpdateCheckDesc}
              control={
                <Switch
                  checked={config.updates.autoCheck}
                  aria-label={strings.general.autoUpdateCheckTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ updates: { autoCheck: v } })
                  }
                />
              }
            />

            <SettingRow
              label={
                <div className="flex flex-wrap items-center gap-2">
                  <span>{strings.general.currentVersionLabel}</span>
                  <span
                    dir="ltr"
                    className="rounded-md border border-hairline bg-raised px-1.5 py-0.5 font-mono-tech text-[11.5px] text-fg-secondary"
                  >
                    v{updateInfo?.currentVersion ?? '1.2.0'}
                  </span>
                  {updateInfo ? (
                    <span className="rounded-md border border-hairline bg-canvas px-1.5 py-0.5 text-[11px] text-fg-muted">
                      {strings.general.installKindLabel(updateInfo.installKind)}
                    </span>
                  ) : null}
                </div>
              }
              description={
                updateInfo
                  ? updateInfo.updateAvailable
                    ? strings.general.updateAvailableTitle(
                        updateInfo.latestVersion,
                      )
                    : strings.general.upToDateLabel(updateInfo.currentVersion)
                  : undefined
              }
              control={
                <div className="flex items-center gap-2">
                  {updateInfo?.updateAvailable ? (
                    <Button
                      variant="primary"
                      size="sm"
                      disabled={updateBusy !== null}
                      onClick={onInstallUpdate}
                    >
                      <ArrowUpCircle className="size-3.5" strokeWidth={1.6} />
                      <span>
                        {updateBusy === 'installing'
                          ? strings.general.updatingBtn
                          : updateInfo.autoInstallSupported
                            ? strings.general.updateNowBtn
                            : strings.general.downloadInstallerBtn}
                      </span>
                    </Button>
                  ) : null}
                  <Button
                    variant="secondary"
                    size="sm"
                    disabled={updateBusy !== null}
                    onClick={onCheckUpdates}
                  >
                    <RefreshCw
                      className={cn(
                        'size-3.5',
                        updateBusy === 'checking' && 'animate-spin',
                      )}
                      strokeWidth={1.6}
                    />
                    <span>
                      {updateBusy === 'checking'
                        ? strings.general.checkingUpdates
                        : strings.general.checkUpdatesBtn}
                    </span>
                  </Button>
                </div>
              }
            >
              {updateBusy === 'installing' && updateProgress ? (
                <div className="flex flex-col gap-1.5">
                  <div className="flex items-center justify-between text-[12px] text-fg-secondary">
                    <span>
                      {updateProgress.stage === 'downloading'
                        ? strings.general.updateStageDownloading(
                            updateProgress.percent,
                          )
                        : updateProgress.stage === 'verifying'
                          ? strings.general.updateStageVerifying
                          : updateProgress.stage === 'installing'
                            ? strings.general.updateStageInstalling
                            : strings.general.updateStageRestarting}
                    </span>
                    <span dir="ltr" className="font-mono-tech">
                      {updateProgress.percent}%
                    </span>
                  </div>
                  <div className="h-1.5 w-full overflow-hidden rounded-full bg-raised">
                    <div
                      className="h-full bg-accent transition-[width] duration-150"
                      style={{ width: `${updateProgress.percent}%` }}
                    />
                  </div>
                </div>
              ) : updateInfo && !updateInfo.updateAvailable ? (
                <div className="flex items-center gap-1.5 text-[12px] text-ok">
                  <CheckCircle2 className="size-3.5" strokeWidth={1.7} />
                  <span>
                    {strings.general.upToDateLabel(updateInfo.currentVersion)}
                  </span>
                </div>
              ) : null}

              {updateInfo?.updateAvailable && updateInfo.releaseNotes ? (
                <div className="flex flex-col gap-2">
                  <button
                    type="button"
                    onClick={() => setShowReleaseNotes((s) => !s)}
                    className="w-fit cursor-pointer text-[12px] text-fg-secondary underline-offset-2 hover:text-fg hover:underline"
                  >
                    {showReleaseNotes
                      ? strings.general.hideReleaseNotes
                      : strings.general.releaseNotesToggle}
                  </button>
                  {showReleaseNotes ? (
                    <pre className="max-h-40 overflow-y-auto whitespace-pre-wrap rounded-lg border border-hairline bg-canvas p-3 text-[12px] leading-relaxed text-fg-secondary">
                      {updateInfo.releaseNotes}
                    </pre>
                  ) : null}
                </div>
              ) : null}
            </SettingRow>
          </SettingGroup>

          {/* Section 3: Performance */}
          <SettingGroup title={strings.general.performanceSection}>
            <SettingRow
              label={strings.general.decodeProfileTitle}
              description={strings.general.decodeProfileDesc}
              control={
                <SegmentedControl
                  value={activeDecodeProfile}
                  options={decodeProfileOptions}
                  onChange={(decodeProfile) =>
                    void onUpdateConfig({ stt: { decodeProfile } })
                  }
                  aria-label={strings.general.decodeProfileTitle}
                />
              }
            />

            <SettingRow
              label={strings.general.cpuProfileTitle}
              description={strings.general.cpuProfileDesc}
              control={
                <SegmentedControl
                  value={normalizedThreads}
                  options={threadOptions}
                  onChange={(threads) =>
                    void onUpdateConfig({ stt: { threads } })
                  }
                  aria-label={strings.general.cpuProfileTitle}
                />
              }
            />
          </SettingGroup>

          {/* Section 3: Privacy & History */}
          <SettingGroup title={strings.general.privacySection}>
            <SettingRow
              label={strings.general.saveHistoryTitle}
              description={strings.general.saveHistoryDesc}
              control={
                <Switch
                  checked={config.history.saveHistory}
                  aria-label={strings.general.saveHistoryTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ history: { saveHistory: v } })
                  }
                />
              }
            />

            <SettingRow
              label={strings.general.retentionTitle}
              description={strings.general.retentionDesc}
              control={
                <Select
                  value={String(config.history.retentionDays)}
                  disabled={!config.history.saveHistory}
                  aria-label={strings.general.retentionTitle}
                  containerClassName="w-44"
                  onChange={(e) =>
                    void onUpdateConfig({
                      history: {
                        retentionDays: Number.parseInt(e.target.value, 10),
                      },
                    })
                  }
                >
                  <option value="0">{strings.general.retentionForever}</option>
                  <option value="7">{strings.general.retentionDays(7)}</option>
                  <option value="30">
                    {strings.general.retentionDays(30)}
                  </option>
                  <option value="90">
                    {strings.general.retentionDays(90)}
                  </option>
                </Select>
              }
            />
          </SettingGroup>

          {/* Section 4: Backup & Portability */}
          <SettingGroup title={strings.general.backupSection}>
            <SettingRow
              label={strings.general.exportSettingsTitle}
              description={strings.general.exportSettingsDesc}
              control={
                <Button
                  variant="secondary"
                  size="sm"
                  onClick={handleExportSettings}
                >
                  <Download className="size-3.5" strokeWidth={1.6} />
                  <span>{strings.general.exportSettingsBtn}</span>
                </Button>
              }
            />

            <SettingRow
              label={strings.general.importSettingsTitle}
              description={strings.general.importSettingsDesc}
              control={
                <>
                  <input
                    ref={importConfigInputRef}
                    type="file"
                    accept=".json,application/json"
                    className="hidden"
                    onChange={(e) => void handleImportSettingsFile(e)}
                  />
                  <Button
                    variant="secondary"
                    size="sm"
                    onClick={() => importConfigInputRef.current?.click()}
                  >
                    <Upload className="size-3.5" strokeWidth={1.6} />
                    <span>{strings.general.importSettingsBtn}</span>
                  </Button>
                </>
              }
            />
          </SettingGroup>

          {/* Section 5: Isolated Destructive Actions */}
          <SettingGroup title={strings.general.dangerSection} className="mt-2">
            <SettingRow
              label={strings.general.clearHistoryTitle}
              description={strings.general.clearHistoryDesc}
              control={
                confirmClear ? (
                  <div className="flex items-center gap-2">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmClear(false)}
                    >
                      {strings.general.cancel}
                    </Button>
                    <Button
                      variant="destructive"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => void handleConfirmClearHistory()}
                    >
                      <Trash2 className="size-3.5" strokeWidth={1.6} />
                      <span>{strings.general.confirmClear}</span>
                    </Button>
                  </div>
                ) : (
                  <Button
                    variant="destructive"
                    size="sm"
                    onClick={() => {
                      setConfirmReset(false);
                      setConfirmClear(true);
                    }}
                  >
                    <Trash2 className="size-3.5" strokeWidth={1.6} />
                    <span>{strings.general.clearHistoryBtn}</span>
                  </Button>
                )
              }
            />

            <SettingRow
              label={strings.general.resetTitle}
              description={strings.general.resetDesc}
              control={
                confirmReset ? (
                  <div className="flex items-center gap-2">
                    <Button
                      variant="ghost"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => setConfirmReset(false)}
                    >
                      {strings.general.cancel}
                    </Button>
                    <Button
                      variant="destructive"
                      size="sm"
                      disabled={busyAction !== null}
                      onClick={() => void handleConfirmReset()}
                    >
                      <RotateCcw className="size-3.5" strokeWidth={1.6} />
                      <span>{strings.general.confirmReset}</span>
                    </Button>
                  </div>
                ) : (
                  <Button
                    variant="destructive"
                    size="sm"
                    onClick={() => {
                      setConfirmClear(false);
                      setConfirmReset(true);
                    }}
                  >
                    <RotateCcw className="size-3.5" strokeWidth={1.6} />
                    <span>{strings.general.resetBtn}</span>
                  </Button>
                )
              }
            />
          </SettingGroup>
        </div>
      </div>
    </div>
  );
}

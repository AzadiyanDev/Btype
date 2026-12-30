import {
  AlertTriangle,
  ArrowRight,
  Check,
  ChevronDown,
  Copy,
  Download,
  Plus,
  RefreshCw,
  Trash2,
  Upload,
} from 'lucide-react';
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ChangeEvent,
} from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  PageHeader,
  RangeSlider,
  SegmentedControl,
  Select,
  SettingGroup,
  SettingRow,
  Switch,
  TextInput,
} from '../../components/ui/primitives';
import { containsPersianOrArabic } from '../../shared/bidi';
import type { StudioStrings } from '../../shared/i18n';
import {
  listAudioDevices,
  previewPostproc,
  setAudioDevice,
  startMicTest,
  stopMicTest,
} from '../../shared/ipc';
import { telemetryStore } from '../../shared/telemetryStore';
import { useDebouncedSlider } from '../../shared/useDebouncedSlider';
import {
  vadSensitivityToDbfs,
  type AppConfig,
  type AppConfigPatch,
  type AudioDeviceInfo,
  type CustomReplacement,
  type DigitPolicy,
  type LanguageMode,
  type PipelineState,
  type PostProcPreviewResult,
  type WritingStyle,
} from '../../shared/types';
import {
  REPLACEMENT_STARTER_PACKS,
  WRITING_STYLE_PRESETS,
  type ReplacementStarterPackId,
} from '../presets';
import type { StudioToast } from '../StudioApp';

export interface AudioVoiceViewProps {
  config: AppConfig;
  pipelineState: PipelineState;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<boolean | void> | void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const MAX_IMPORT_JSON_BYTES = 2 * 1024 * 1024;

const WRITING_STYLES: readonly WritingStyle[] = [
  'standard',
  'formal',
  'casual',
  'code',
];

type VoiceCmdGroupKey = 'punct' | 'quotes' | 'structure';

const VOICE_COMMAND_GROUPS: ReadonlyArray<{
  key: VoiceCmdGroupKey;
  commands: ReadonlyArray<{ fa: string; en: string; out: string }>;
}> = [
  {
    key: 'punct',
    commands: [
      { fa: 'نقطه', en: 'period / full stop', out: '.' },
      { fa: 'ویرگول / کاما', en: 'comma', out: '، / ,' },
      { fa: 'نقطه ویرگول / سمیکالن', en: 'semicolon', out: '؛ / ;' },
      { fa: 'علامت سوال', en: 'question mark', out: '؟ / ?' },
      { fa: 'علامت تعجب', en: 'exclamation mark / point', out: '!' },
      { fa: 'دو نقطه', en: 'colon', out: ':' },
      { fa: 'سه نقطه', en: 'ellipsis', out: '…' },
      { fa: 'خط تیره', en: 'dash / em dash', out: '—' },
      { fa: 'اسلش', en: 'slash', out: '/' },
    ],
  },
  {
    key: 'quotes',
    commands: [
      { fa: 'پرانتز باز', en: 'open paren / parenthesis', out: '(' },
      { fa: 'پرانتز بسته', en: 'close paren / parenthesis', out: ')' },
      { fa: 'گیومه باز', en: 'open guillemet', out: '«' },
      { fa: 'گیومه بسته', en: 'close guillemet', out: '»' },
      { fa: 'نقل قول', en: 'open quote / close quote', out: '"' },
      { fa: 'براکت باز', en: 'open bracket', out: '[' },
      { fa: 'براکت بسته', en: 'close bracket', out: ']' },
      { fa: 'هشتگ', en: 'hashtag', out: '#' },
      { fa: 'ات ساین', en: 'at sign', out: '@' },
    ],
  },
  {
    key: 'structure',
    commands: [
      { fa: 'خط جدید / سر خط', en: 'new line', out: '↵' },
      { fa: 'پاراگراف جدید', en: 'new paragraph', out: '↵↵' },
      { fa: 'مورد جدید / آیتم جدید / بولت پوینت', en: 'bullet point / new bullet', out: '↵• ' },
      { fa: '—', en: 'tab key', out: '⇥' },
    ],
  },
];

const TOTAL_VOICE_COMMANDS = VOICE_COMMAND_GROUPS.reduce(
  (sum, g) => sum + g.commands.length,
  0,
);

type SandboxPresetKey = 'bilingual' | 'persian' | 'english' | 'commands';

const SANDBOX_SAMPLES: Record<SandboxPresetKey, string> = {
  bilingual:
    'به طور کلی من می خواهم روی github با typescript یک نرم افزار بی نظیر بنویسم , dont you think ?',
  persian:
    'اممم به صورت کلی این نرم افزار خیلی خوب کار می کند و خانه ها زیباتر شده است , آیا موافقید ?',
  english:
    'um i dont think we cant ship typescript and webgl2 on github today , what do you think',
  commands:
    'گیومه باز سلام گیومه بسته خط جدید مورد جدید تست اول نقطه خط جدید مورد جدید تست دوم علامت تعجب',
};

function triggerJsonDownload(filename: string, data: unknown): void {
  const blob = new Blob([JSON.stringify(data, null, 2)], {
    type: 'application/json;charset=utf-8',
  });
  const url = URL.createObjectURL(blob);
  const a = document.createElement('a');
  a.href = url;
  a.download = filename;
  document.body.appendChild(a);
  a.click();
  document.body.removeChild(a);
  window.setTimeout(() => URL.revokeObjectURL(url), 1000);
}

function parseImportedReplacements(raw: unknown): CustomReplacement[] | null {
  const list = Array.isArray(raw)
    ? raw
    : raw &&
        typeof raw === 'object' &&
        Array.isArray((raw as { replacements?: unknown }).replacements)
      ? (raw as { replacements: unknown[] }).replacements
      : null;
  if (!list) return null;

  const valid: CustomReplacement[] = [];
  for (const entry of list) {
    if (!entry || typeof entry !== 'object') return null;
    const rec = entry as Record<string, unknown>;
    if (typeof rec.from !== 'string' || typeof rec.to !== 'string') {
      return null;
    }
    const from = rec.from.trim();
    const to = rec.to.trim();
    if (from && to) {
      valid.push({ from, to });
    }
  }
  return valid;
}

export function AudioVoiceView({
  config,
  pipelineState,
  strings,
  onUpdateConfig,
  onPushToast,
}: AudioVoiceViewProps) {
  const [devices, setDevices] = useState<AudioDeviceInfo[]>([]);
  const [refreshingMics, setRefreshingMics] = useState(false);
  const [showCommandsRef, setShowCommandsRef] = useState(false);
  const [newFrom, setNewFrom] = useState('');
  const [newTo, setNewTo] = useState('');

  // Live Formatting Sandbox state
  const [sandboxText, setSandboxText] = useState(SANDBOX_SAMPLES.bilingual);
  const [sandboxResult, setSandboxResult] =
    useState<PostProcPreviewResult | null>(null);
  const [sandboxCopied, setSandboxCopied] = useState(false);

  const vuFillRef = useRef<HTMLDivElement | null>(null);
  const vadDotRef = useRef<HTMLSpanElement | null>(null);
  const vadLabelRef = useRef<HTMLSpanElement | null>(null);
  const previewSeqRef = useRef<number>(0);
  const sandboxCopiedTimerRef = useRef<number | null>(null);
  const importDictInputRef = useRef<HTMLInputElement | null>(null);

  const vadSensitivitySlider = useDebouncedSlider(
    config.audio.vadSensitivity,
    (vadSensitivity) => {
      void onUpdateConfig({ audio: { vadSensitivity } });
    },
  );

  const vadHangoverSlider = useDebouncedSlider(
    config.audio.vadHangoverMs,
    (vadHangoverMs) => {
      void onUpdateConfig({ audio: { vadHangoverMs } });
    },
  );

  const loadDeviceList = useCallback(async () => {
    setRefreshingMics(true);
    try {
      const list = await listAudioDevices();
      setDevices(list);
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to list microphones',
      });
    } finally {
      setRefreshingMics(false);
    }
  }, [onPushToast]);

  useEffect(() => {
    void loadDeviceList();
  }, [loadDeviceList]);

  // Run lightweight DSP mic test while Audio & Text is open (no STT wake)
  useEffect(() => {
    let startedMicTest = false;
    if (pipelineState === 'idle') {
      startedMicTest = true;
      void startMicTest().catch(() => {
        startedMicTest = false;
      });
    }
    return () => {
      if (startedMicTest) {
        void stopMicTest().catch(() => {});
      }
    };
  }, [pipelineState]);

  // Imperative 60 Hz VU meter & VAD status indicator (ZERO React re-renders)
  useEffect(() => {
    const speechText = strings.audio.speechDetected;
    const silenceText = strings.audio.silenceFloor;
    const unsub = telemetryStore.subscribe((store) => {
      const level = Math.max(0, Math.min(1, store.smoothed.rms));
      if (vuFillRef.current) {
        vuFillRef.current.style.transform = `scaleX(${level.toFixed(3)})`;
      }
      if (vadDotRef.current) {
        vadDotRef.current.style.backgroundColor = store.latest.vadActive
          ? 'var(--status-ok)'
          : 'var(--border-strong)';
      }
      if (vadLabelRef.current) {
        vadLabelRef.current.textContent = store.latest.vadActive
          ? speechText
          : silenceText;
      }
    });
    return unsub;
  }, [strings.audio.speechDetected, strings.audio.silenceFloor]);

  // Debounced live formatting sandbox evaluation via Rust PersianPostProcessor
  useEffect(() => {
    const trimmed = sandboxText.trim();
    if (!trimmed) {
      previewSeqRef.current += 1;
      setSandboxResult({ raw: '', formatted: '', appliedCommands: [] });
      return;
    }
    const seq = ++previewSeqRef.current;
    const timer = window.setTimeout(() => {
      void previewPostproc(sandboxText, config.stt)
        .then((res) => {
          if (seq === previewSeqRef.current) {
            setSandboxResult(res);
          }
        })
        .catch(() => {
          // Keep previous output visible on transient IPC interruption
        });
    }, 120);
    return () => {
      previewSeqRef.current += 1;
      window.clearTimeout(timer);
    };
  }, [sandboxText, config.stt]);

  useEffect(() => {
    return () => {
      if (sandboxCopiedTimerRef.current !== null) {
        window.clearTimeout(sandboxCopiedTimerRef.current);
      }
    };
  }, []);

  const selectedDevice = useMemo(() => {
    if (!config.audio.deviceId) {
      return devices.find((d) => d.isDefault) ?? devices[0] ?? null;
    }
    return (
      devices.find((d) => d.id === config.audio.deviceId) ??
      devices.find((d) => d.isDefault) ??
      null
    );
  }, [config.audio.deviceId, devices]);

  const rnnoiseAutoBypassed =
    Boolean(selectedDevice) &&
    (selectedDevice?.defaultSampleRateHz ?? 48000) < 24000;

  const handleSelectMic = async (deviceId: string) => {
    const normalized = deviceId === '__default__' ? null : deviceId;
    try {
      await setAudioDevice(normalized);
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Failed to select microphone',
      });
    }
  };

  const handleSelectWritingStyle = (style: WritingStyle) => {
    void onUpdateConfig({ stt: WRITING_STYLE_PRESETS[style] });
    onPushToast({
      tone: 'info',
      message: strings.audio.writingStyleAppliedToast(
        strings.writingStyles[style].label,
      ),
    });
  };

  const handleCopySandboxOutput = async () => {
    const out = sandboxResult?.formatted.trim();
    if (!out) return;
    try {
      await navigator.clipboard.writeText(out);
      setSandboxCopied(true);
      if (sandboxCopiedTimerRef.current !== null) {
        window.clearTimeout(sandboxCopiedTimerRef.current);
      }
      sandboxCopiedTimerRef.current = window.setTimeout(() => {
        sandboxCopiedTimerRef.current = null;
        setSandboxCopied(false);
      }, 1500);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const mergeReplacements = useCallback(
    (incoming: readonly CustomReplacement[]): { added: number; total: number } => {
      const existing = config.stt.customReplacements;
      const seen = new Set(existing.map((r) => r.from.trim().toLowerCase()));
      const merged = [...existing];
      let added = 0;

      for (const rule of incoming) {
        if (merged.length >= 200) break;
        const from = rule.from.trim();
        const to = rule.to.trim();
        const key = from.toLowerCase();
        if (!from || !to || seen.has(key)) continue;
        seen.add(key);
        merged.push({ from, to });
        added += 1;
      }

      if (added > 0) {
        void onUpdateConfig({ stt: { customReplacements: merged } });
      }
      return { added, total: merged.length };
    },
    [config.stt.customReplacements, onUpdateConfig],
  );

  const handleApplyStarterPack = (
    packId: ReplacementStarterPackId,
    packName: string,
  ) => {
    const { added } = mergeReplacements(REPLACEMENT_STARTER_PACKS[packId]);
    onPushToast({
      tone: added > 0 ? 'success' : 'info',
      message: strings.audio.packAddedToast(added, packName),
    });
  };

  const handleAddReplacement = () => {
    const from = newFrom.trim();
    const to = newTo.trim();
    if (!from || !to) return;
    const existing = config.stt.customReplacements.filter(
      (r) => r.from.trim().toLowerCase() !== from.toLowerCase(),
    );
    void onUpdateConfig({
      stt: { customReplacements: [...existing, { from, to }].slice(0, 200) },
    });
    setNewFrom('');
    setNewTo('');
  };

  const handleRemoveReplacement = (index: number) => {
    const next = config.stt.customReplacements.filter((_, i) => i !== index);
    void onUpdateConfig({ stt: { customReplacements: next } });
  };

  const handleExportDictionary = () => {
    const rules = config.stt.customReplacements;
    if (rules.length === 0) {
      onPushToast({
        tone: 'info',
        message: strings.audio.dictEmptyExportToast,
      });
      return;
    }
    triggerJsonDownload('btype-replacements.json', {
      version: 1,
      replacements: rules,
    });
    onPushToast({
      tone: 'success',
      message: strings.audio.dictExportedToast(rules.length),
    });
  };

  const handleImportDictionaryFile = async (
    e: ChangeEvent<HTMLInputElement>,
  ) => {
    const file = e.target.files?.[0];
    e.target.value = '';
    if (!file) return;
    if (file.size > MAX_IMPORT_JSON_BYTES) {
      onPushToast({
        tone: 'warning',
        message: strings.audio.dictImportInvalidToast,
      });
      return;
    }
    try {
      const text = await file.text();
      const parsed: unknown = JSON.parse(text);
      const valid = parseImportedReplacements(parsed);
      if (!valid || valid.length === 0) {
        onPushToast({
          tone: 'warning',
          message: strings.audio.dictImportInvalidToast,
        });
        return;
      }
      const { added, total } = mergeReplacements(valid);
      onPushToast({
        tone: added > 0 ? 'success' : 'info',
        message: strings.audio.dictImportedToast(added, total),
      });
    } catch {
      onPushToast({
        tone: 'warning',
        message: strings.audio.dictImportInvalidToast,
      });
    }
  };

  const vadDbfs = vadSensitivityToDbfs(vadSensitivitySlider.value);
  const vadMarkerPct = Math.max(
    4,
    Math.min(96, (1 - vadSensitivitySlider.value) * 78 + 8),
  );

  const autoStopOptions = useMemo(
    () => [
      { value: 0, label: strings.audio.autoStopOff },
      { value: 2000, label: strings.common.secondsShort(2) },
      { value: 3000, label: strings.common.secondsShort(3) },
      { value: 5000, label: strings.common.secondsShort(5) },
      { value: 8000, label: strings.common.secondsShort(8) },
    ],
    [strings.audio.autoStopOff, strings.common],
  );

  const langOptions = useMemo(
    () => [
      { value: 'fa' as LanguageMode, label: strings.audio.langFaFull },
      { value: 'en' as LanguageMode, label: strings.audio.langEnFull },
      { value: 'auto' as LanguageMode, label: strings.audio.langAutoFull },
    ],
    [strings.audio],
  );

  const digitOptions = useMemo(
    () => [
      {
        value: 'preserve_model' as DigitPolicy,
        label: strings.audio.numeralNative,
      },
      {
        value: 'persian_digits' as DigitPolicy,
        label: strings.audio.numeralPersian,
      },
      {
        value: 'ascii_digits' as DigitPolicy,
        label: strings.audio.numeralAscii,
      },
    ],
    [strings.audio],
  );

  const sandboxPresets: ReadonlyArray<{
    key: SandboxPresetKey;
    label: string;
  }> = useMemo(
    () => [
      { key: 'bilingual', label: strings.audio.sandboxPresetBilingual },
      { key: 'persian', label: strings.audio.sandboxPresetPersian },
      { key: 'english', label: strings.audio.sandboxPresetEnglish },
      { key: 'commands', label: strings.audio.sandboxPresetCommands },
    ],
    [strings.audio],
  );

  const starterPacks: ReadonlyArray<{
    id: ReplacementStarterPackId;
    label: string;
  }> = useMemo(
    () => [
      { id: 'persianTech', label: strings.audio.packPersianTech },
      { id: 'persianFormal', label: strings.audio.packPersianFormal },
      { id: 'englishDev', label: strings.audio.packEnglishDev },
    ],
    [strings.audio],
  );

  const voiceGroupLabel = (key: VoiceCmdGroupKey): string => {
    if (key === 'punct') return strings.audio.voiceCmdGroupPunct;
    if (key === 'quotes') return strings.audio.voiceCmdGroupQuotes;
    return strings.audio.voiceCmdGroupStructure;
  };

  const isCodeStyle = config.stt.writingStyle === 'code';
  const codeDisabledNote =
    config.ui.language === 'fa'
      ? `غیرفعال در سبک ${strings.writingStyles.code.label}`
      : `Off in ${strings.writingStyles.code.label} style`;
  const renderLabelWithCodeBadge = (
    title: string,
    note: string = codeDisabledNote,
  ) =>
    isCodeStyle ? (
      <div className="flex flex-wrap items-center gap-2">
        <span>{title}</span>
        <span className="rounded-md border border-hairline bg-raised px-2 py-0.5 text-[11px] font-medium text-fg-muted">
          {note}
        </span>
      </div>
    ) : (
      title
    );
  const sandboxFormatted = sandboxResult?.formatted ?? '';
  const sandboxAppliedCount = sandboxResult?.appliedCommands.length ?? 0;
  const sandboxHasPersian = containsPersianOrArabic(sandboxFormatted);

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader title={strings.audio.title} />

      <div className="flex-1 overflow-y-auto px-6 py-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-6">
          {/* Section 1: Microphone & Detection */}
          <SettingGroup
            title={strings.audio.micSection}
            action={
              <div className="flex items-center gap-2">
                <span
                  ref={vadDotRef}
                  className="size-2 rounded-full bg-strong transition-colors duration-150"
                />
                <span
                  ref={vadLabelRef}
                  className="text-[12px] text-fg-muted"
                >
                  {strings.audio.silenceFloor}
                </span>
              </div>
            }
          >
            {/* Input Device */}
            <SettingRow
              label={strings.audio.inputDevice}
              control={
                <div className="flex items-center gap-2">
                  <Select
                    value={config.audio.deviceId ?? '__default__'}
                    onChange={(e) => void handleSelectMic(e.target.value)}
                    aria-label={strings.audio.inputDevice}
                    containerClassName="w-64"
                  >
                    <option value="__default__">
                      {strings.audio.systemDefault}
                    </option>
                    {devices.map((dev) => (
                      <option key={dev.id} value={dev.id}>
                        {dev.name} ({(dev.defaultSampleRateHz / 1000).toFixed(0)}{' '}
                        kHz · {dev.channels}ch)
                      </option>
                    ))}
                  </Select>
                  <Button
                    variant="secondary"
                    size="icon"
                    className="size-9"
                    disabled={refreshingMics}
                    title={strings.audio.refresh}
                    aria-label={strings.audio.refresh}
                    onClick={() => void loadDeviceList()}
                  >
                    <RefreshCw
                      strokeWidth={1.6}
                      className={cn('size-4', refreshingMics && 'animate-spin')}
                    />
                  </Button>
                </div>
              }
            />

            {/* Live Input Meter & VAD Sensitivity */}
            <SettingRow
              label={strings.audio.inputLevel}
              control={
                <span
                  dir="ltr"
                  className="font-mono-tech text-[12.5px] text-fg-secondary"
                >
                  {vadDbfs.toFixed(1)} dBFS ·{' '}
                  {Math.round(vadSensitivitySlider.value * 100)}%
                </span>
              }
            >
              <div className="flex flex-col gap-2">
                <div className="relative h-2.5 w-full overflow-hidden rounded-full bg-raised">
                  <div
                    ref={vuFillRef}
                    className="h-full w-full origin-left bg-fg rtl:origin-right"
                    style={{ transform: 'scaleX(0)' }}
                  />
                  <div
                    className="pointer-events-none absolute inset-y-0 w-0.5 bg-fg-muted"
                    style={{ insetInlineStart: `${vadMarkerPct}%` }}
                  />
                </div>

                <RangeSlider
                  min={0}
                  max={1}
                  step={0.02}
                  value={vadSensitivitySlider.value}
                  onChange={(e) =>
                    vadSensitivitySlider.setValue(
                      Number.parseFloat(e.target.value),
                    )
                  }
                  onPointerUp={vadSensitivitySlider.flush}
                  onKeyUp={vadSensitivitySlider.flush}
                  onBlur={vadSensitivitySlider.flush}
                  aria-label={strings.audio.inputLevel}
                />

                <div className="flex items-center justify-between text-[11.5px] text-fg-muted">
                  <span>{strings.audio.vadStrict}</span>
                  <span>{strings.audio.vadBalanced}</span>
                  <span>{strings.audio.vadSensitive}</span>
                </div>
              </div>
            </SettingRow>

            {/* Speech Pause Tolerance (VAD Hangover) */}
            <SettingRow
              label={strings.audio.pauseTolerance}
              description={strings.audio.pauseToleranceDesc}
              control={
                <span
                  dir="ltr"
                  className="font-mono-tech text-[12.5px] text-fg-secondary"
                >
                  {vadHangoverSlider.value} ms
                </span>
              }
            >
              <RangeSlider
                min={150}
                max={1500}
                step={50}
                value={vadHangoverSlider.value}
                onChange={(e) =>
                  vadHangoverSlider.setValue(
                    Number.parseInt(e.target.value, 10),
                  )
                }
                onPointerUp={vadHangoverSlider.flush}
                onKeyUp={vadHangoverSlider.flush}
                onBlur={vadHangoverSlider.flush}
                aria-label={strings.audio.pauseTolerance}
              />
            </SettingRow>

            {/* Auto-Stop on Silence */}
            <SettingRow
              label={strings.audio.autoStop}
              description={strings.audio.autoStopDesc}
              control={
                <SegmentedControl
                  value={config.audio.autoStopSilenceMs}
                  options={autoStopOptions}
                  onChange={(ms) =>
                    void onUpdateConfig({ audio: { autoStopSilenceMs: ms } })
                  }
                  aria-label={strings.audio.autoStop}
                />
              }
            />

            {/* RNNoise Toggle */}
            <SettingRow
              label={
                <div className="flex flex-wrap items-center gap-2">
                  <span>{strings.audio.rnnoiseTitle}</span>
                  {rnnoiseAutoBypassed ? (
                    <span className="inline-flex items-center gap-1 rounded-md border border-warn/30 bg-warn/10 px-2 py-0.5 text-[11px] font-medium text-warn">
                      <AlertTriangle className="size-3" strokeWidth={1.6} />
                      {strings.audio.rnnoiseBypassed}
                    </span>
                  ) : null}
                </div>
              }
              description={strings.audio.rnnoiseDesc}
              control={
                <Switch
                  checked={config.audio.rnnoiseEnabled}
                  aria-label={strings.audio.rnnoiseTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ audio: { rnnoiseEnabled: v } })
                  }
                />
              }
            />

            {/* Sound Cues Toggle */}
            <SettingRow
              label={strings.audio.soundCuesTitle}
              description={strings.audio.soundCuesDesc}
              control={
                <Switch
                  checked={config.audio.soundCuesEnabled}
                  aria-label={strings.audio.soundCuesTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ audio: { soundCuesEnabled: v } })
                  }
                />
              }
            />
          </SettingGroup>

          {/* Section 2: Writing Profile & Language */}
          <SettingGroup title={strings.audio.writingProfileSection}>
            <SettingRow
              label={strings.audio.writingStyleTitle}
              description={strings.audio.writingStyleDesc}
            >
              <div
                role="radiogroup"
                aria-label={strings.audio.writingStyleTitle}
                className="grid grid-cols-2 gap-px overflow-hidden rounded-lg border border-hairline bg-hairline sm:grid-cols-4"
              >
                {WRITING_STYLES.map((style) => {
                  const active = config.stt.writingStyle === style;
                  const meta = strings.writingStyles[style];
                  return (
                    <button
                      key={style}
                      type="button"
                      role="radio"
                      aria-checked={active}
                      onClick={() => handleSelectWritingStyle(style)}
                      className={cn(
                        'relative flex cursor-pointer flex-col gap-1 px-3 py-2.5 text-start transition-colors duration-150',
                        active
                          ? 'bg-raised text-fg'
                          : 'bg-canvas text-fg-secondary hover:bg-raised/60 hover:text-fg',
                      )}
                    >
                      <span
                        aria-hidden="true"
                        className={cn(
                          'absolute inset-x-0 top-0 h-0.5 transition-colors duration-150',
                          active ? 'bg-accent' : 'bg-transparent',
                        )}
                      />
                      <span className="text-[13px] font-medium">
                        {meta.label}
                      </span>
                      <span className="text-[11.5px] leading-snug text-fg-muted">
                        {meta.desc}
                      </span>
                    </button>
                  );
                })}
              </div>
            </SettingRow>

            <SettingRow
              label={strings.audio.defaultLang}
              description={strings.audio.defaultLangDesc}
              control={
                <SegmentedControl
                  value={config.stt.languageMode}
                  options={langOptions}
                  onChange={(lang) =>
                    void onUpdateConfig({ stt: { languageMode: lang } })
                  }
                  aria-label={strings.audio.defaultLang}
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(
                strings.audio.numeralsTitle,
                strings.audio.codeOverrideNote,
              )}
              description={strings.audio.numeralsDesc}
              control={
                <SegmentedControl
                  value={config.stt.digitPolicy}
                  options={digitOptions}
                  onChange={(pol) =>
                    void onUpdateConfig({ stt: { digitPolicy: pol } })
                  }
                  aria-label={strings.audio.numeralsTitle}
                />
              }
            />
          </SettingGroup>

          {/* Section 3: Persian Typography Rules */}
          <SettingGroup title={strings.audio.persianTypographySection}>
            <SettingRow
              label={strings.audio.zwnjTitle}
              description={
                <span className="mt-1 inline-flex flex-wrap items-center gap-2 text-[12.5px]">
                  <span>{strings.audio.zwnjPreviewLabel}:</span>
                  <bdi
                    dir="rtl"
                    className="font-fa rounded-md bg-raised px-2 py-0.5 text-fg-secondary"
                  >
                    می شود، خانه ها
                  </bdi>
                  <ArrowRight
                    className="rtl-flip size-3.5 shrink-0 text-fg-muted"
                    strokeWidth={1.6}
                    aria-hidden="true"
                  />
                  <bdi
                    dir="rtl"
                    className={cn(
                      'font-fa rounded-md bg-raised px-2 py-0.5',
                      config.stt.zwnjEnabled ? 'text-fg' : 'text-fg-muted',
                    )}
                  >
                    {config.stt.zwnjEnabled
                      ? 'می‌شود، خانه‌ها'
                      : 'می شود، خانه ها'}
                  </bdi>
                </span>
              }
              control={
                <Switch
                  checked={config.stt.zwnjEnabled}
                  aria-label={strings.audio.zwnjTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ stt: { zwnjEnabled: v } })
                  }
                />
              }
            />

            <SettingRow
              label={strings.audio.zwnjAstTitle}
              description={strings.audio.zwnjAstDesc}
              control={
                <Switch
                  checked={config.stt.zwnjAstAfterHe}
                  disabled={!config.stt.zwnjEnabled}
                  aria-label={strings.audio.zwnjAstTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ stt: { zwnjAstAfterHe: v } })
                  }
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(
                strings.audio.persianCompoundsTitle,
              )}
              description={
                <span className="flex flex-col gap-1.5">
                  <span>{strings.audio.persianCompoundsDesc}</span>
                  <span className="inline-flex flex-wrap items-center gap-2 text-[12px]">
                    <bdi
                      dir="rtl"
                      className="font-fa rounded-md bg-raised px-2 py-0.5 text-fg-secondary"
                    >
                      به طور کلی، نرم افزار، بی نظیر
                    </bdi>
                    <ArrowRight
                      className="rtl-flip size-3.5 shrink-0 text-fg-muted"
                      strokeWidth={1.6}
                      aria-hidden="true"
                    />
                    <bdi
                      dir="rtl"
                      className={cn(
                        'font-fa rounded-md bg-raised px-2 py-0.5',
                        config.stt.persianCompoundsEnabled &&
                          config.stt.zwnjEnabled &&
                          !isCodeStyle
                          ? 'text-fg'
                          : 'text-fg-muted',
                      )}
                    >
                      {config.stt.persianCompoundsEnabled &&
                      config.stt.zwnjEnabled &&
                      !isCodeStyle
                        ? 'به‌طور کلی، نرم‌افزار، بی‌نظیر'
                        : 'به طور کلی، نرم افزار، بی نظیر'}
                    </bdi>
                  </span>
                </span>
              }
              control={
                <Switch
                  checked={config.stt.persianCompoundsEnabled}
                  disabled={!config.stt.zwnjEnabled}
                  aria-label={strings.audio.persianCompoundsTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { persianCompoundsEnabled: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(
                strings.audio.persianPunctTitle,
                strings.audio.codeOverrideNote,
              )}
              description={
                <span className="flex flex-col gap-1.5">
                  <span>{strings.audio.persianPunctDesc}</span>
                  <span className="inline-flex flex-wrap items-center gap-2 font-mono-tech text-[12px]">
                    <bdi
                      dir="ltr"
                      className="rounded-md bg-raised px-2 py-0.5 text-fg-secondary"
                    >
                      , ; ?
                    </bdi>
                    <ArrowRight
                      className="rtl-flip size-3.5 shrink-0 text-fg-muted"
                      strokeWidth={1.6}
                      aria-hidden="true"
                    />
                    <bdi
                      dir="rtl"
                      className={cn(
                        'font-fa rounded-md bg-raised px-2 py-0.5',
                        config.stt.persianPunctuationEnabled && !isCodeStyle
                          ? 'text-fg'
                          : 'text-fg-muted',
                      )}
                    >
                      {config.stt.persianPunctuationEnabled && !isCodeStyle
                        ? '، ؛ ؟'
                        : ', ; ?'}
                    </bdi>
                  </span>
                </span>
              }
              control={
                <Switch
                  checked={config.stt.persianPunctuationEnabled}
                  aria-label={strings.audio.persianPunctTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { persianPunctuationEnabled: v },
                    })
                  }
                />
              }
            />
          </SettingGroup>

          {/* Section 4: English & Editorial Polish */}
          <SettingGroup title={strings.audio.englishEditorialSection}>
            <SettingRow
              label={renderLabelWithCodeBadge(strings.audio.autoCapTitle)}
              description={strings.audio.autoCapDesc}
              control={
                <Switch
                  checked={config.stt.autoCapitalizeEnabled}
                  aria-label={strings.audio.autoCapTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { autoCapitalizeEnabled: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(strings.audio.contractionsTitle)}
              description={
                <span className="flex flex-col gap-1.5">
                  <span>{strings.audio.contractionsDesc}</span>
                  <span
                    dir="ltr"
                    className="inline-flex w-fit flex-wrap items-center gap-1.5 font-mono-tech text-[11.5px] text-fg-secondary"
                  >
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      dont → don&apos;t
                    </span>
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      cant → can&apos;t
                    </span>
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      im → I&apos;m
                    </span>
                  </span>
                </span>
              }
              control={
                <Switch
                  checked={config.stt.englishContractionsEnabled}
                  aria-label={strings.audio.contractionsTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { englishContractionsEnabled: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={strings.audio.techVocabTitle}
              description={
                <span className="flex flex-col gap-1.5">
                  <span>{strings.audio.techVocabDesc}</span>
                  <span
                    dir="ltr"
                    className="inline-flex w-fit flex-wrap items-center gap-1.5 font-mono-tech text-[11.5px] text-fg-secondary"
                  >
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      github → GitHub
                    </span>
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      typescript → TypeScript
                    </span>
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      webgl2 → WebGL2
                    </span>
                    <span className="rounded-md bg-raised px-2 py-0.5">
                      api → API
                    </span>
                  </span>
                </span>
              }
              control={
                <Switch
                  checked={config.stt.techVocabularyEnabled}
                  aria-label={strings.audio.techVocabTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { techVocabularyEnabled: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(strings.audio.autoEndPunctTitle)}
              description={strings.audio.autoEndPunctDesc}
              control={
                <Switch
                  checked={config.stt.autoEndPunctuation}
                  aria-label={strings.audio.autoEndPunctTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { autoEndPunctuation: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={renderLabelWithCodeBadge(strings.audio.fillerCleanupTitle)}
              description={strings.audio.fillerCleanupDesc}
              control={
                <Switch
                  checked={config.stt.removeFillerWords}
                  aria-label={strings.audio.fillerCleanupTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      stt: { removeFillerWords: v },
                    })
                  }
                />
              }
            />

            <SettingRow
              label={strings.audio.voiceCmdTitle}
              description={strings.audio.voiceCmdDesc}
              control={
                <Switch
                  checked={config.stt.voiceCommandsEnabled}
                  aria-label={strings.audio.voiceCmdTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ stt: { voiceCommandsEnabled: v } })
                  }
                />
              }
            >
              <div className="flex flex-col gap-2">
                <div className="flex items-center gap-2">
                  <button
                    type="button"
                    onClick={() => setShowCommandsRef((v) => !v)}
                    className="inline-flex cursor-pointer items-center gap-1.5 text-[12.5px] font-medium text-fg-secondary transition-colors hover:text-fg"
                  >
                    <span>
                      {showCommandsRef
                        ? strings.audio.voiceCmdHideRef
                        : strings.audio.voiceCmdShowRef}
                    </span>
                    <span className="rounded-md bg-raised px-1.5 py-0.5 font-mono-tech text-[11px] text-fg-muted">
                      {strings.audio.voiceCmdCountLabel(TOTAL_VOICE_COMMANDS)}
                    </span>
                    <ChevronDown
                      strokeWidth={1.6}
                      className={cn(
                        'size-3.5 transition-transform duration-150',
                        showCommandsRef && 'rotate-180',
                      )}
                    />
                  </button>
                </div>

                {showCommandsRef ? (
                  <div className="overflow-hidden rounded-lg border border-hairline bg-canvas">
                    <div className="divide-y divide-hairline">
                      {VOICE_COMMAND_GROUPS.map((group) => (
                        <div key={group.key}>
                          <div className="bg-raised/60 px-3 py-1.5 text-[11.5px] font-medium text-fg-muted">
                            {voiceGroupLabel(group.key)}
                          </div>
                          <table className="w-full text-[12.5px]">
                            <thead>
                              <tr className="border-b border-hairline text-fg-muted">
                                <th className="px-3 py-1.5 text-start font-medium">
                                  {strings.audio.voiceCmdSpokenCol}
                                </th>
                                <th className="px-3 py-1.5 text-end font-medium">
                                  {strings.audio.voiceCmdOutputCol}
                                </th>
                              </tr>
                            </thead>
                            <tbody className="divide-y divide-hairline">
                              {group.commands.map((cmd) => (
                                <tr key={`${group.key}-${cmd.en}`}>
                                  <td className="px-3 py-1.5 text-fg-secondary">
                                    {cmd.fa !== '—' ? (
                                      <bdi dir="rtl" className="font-fa text-fg">
                                        {cmd.fa}
                                      </bdi>
                                    ) : null}
                                    <span
                                      className={cn(
                                        cmd.fa !== '—' && 'ms-2 text-fg-muted',
                                        cmd.fa === '—' && 'text-fg',
                                      )}
                                    >
                                      {cmd.fa !== '—' ? '· ' : ''}
                                      <bdi dir="ltr">{cmd.en}</bdi>
                                    </span>
                                  </td>
                                  <td className="px-3 py-1.5 text-end font-mono-tech text-fg">
                                    {cmd.out}
                                  </td>
                                </tr>
                              ))}
                            </tbody>
                          </table>
                        </div>
                      ))}
                    </div>
                    <p className="border-t border-hairline px-3 py-2 text-[12px] text-fg-muted">
                      {strings.audio.voiceCmdEscapeNote}
                    </p>
                  </div>
                ) : null}
              </div>
            </SettingRow>
          </SettingGroup>

          {/* Section 5: Live Formatting Sandbox */}
          <SettingGroup
            title={strings.audio.sandboxSection}
            action={
              <div className="flex flex-wrap items-center gap-1">
                {sandboxPresets.map((preset) => {
                  const active = sandboxText === SANDBOX_SAMPLES[preset.key];
                  return (
                    <button
                      key={preset.key}
                      type="button"
                      onClick={() => setSandboxText(SANDBOX_SAMPLES[preset.key])}
                      className={cn(
                        'cursor-pointer rounded-md border px-2 py-0.5 text-[11.5px] font-medium transition-colors duration-150',
                        active
                          ? 'border-strong bg-raised text-fg'
                          : 'border-hairline bg-canvas text-fg-muted hover:border-strong hover:text-fg-secondary',
                      )}
                    >
                      {preset.label}
                    </button>
                  );
                })}
              </div>
            }
          >
            <div className="flex flex-col gap-3 px-4 py-3.5">
              <div className="flex flex-col gap-1.5">
                <label
                  htmlFor="btype-sandbox-input"
                  className="text-[12px] font-medium text-fg-muted"
                >
                  {strings.audio.sandboxInputLabel}
                </label>
                <textarea
                  id="btype-sandbox-input"
                  dir="auto"
                  rows={2}
                  value={sandboxText}
                  onChange={(e) => setSandboxText(e.target.value)}
                  placeholder={strings.audio.sandboxPlaceholder}
                  className="bidi-plaintext w-full resize-y rounded-lg border border-hairline bg-canvas px-3 py-2 text-[13.5px] leading-relaxed text-fg placeholder:text-fg-muted transition-[border-color] duration-150 hover:border-strong focus:border-accent-border focus:outline-none"
                />
              </div>

              <div className="flex flex-col gap-2 rounded-lg border border-hairline bg-canvas px-3.5 py-2.5">
                <div className="flex flex-wrap items-center justify-between gap-2">
                  <div className="flex items-center gap-2">
                    <span className="text-[12px] font-medium text-fg-muted">
                      {strings.audio.sandboxOutputLabel}
                    </span>
                    {sandboxAppliedCount > 0 ? (
                      <span className="rounded-md bg-raised px-2 py-0.5 font-mono-tech text-[11px] font-medium text-fg-secondary">
                        {strings.audio.sandboxCommandsApplied(
                          sandboxAppliedCount,
                        )}
                      </span>
                    ) : null}
                  </div>
                  <Button
                    variant="ghost"
                    size="sm"
                    className="h-7 px-2 text-[12px]"
                    disabled={!sandboxFormatted}
                    onClick={() => void handleCopySandboxOutput()}
                  >
                    {sandboxCopied ? (
                      <Check className="size-3.5 text-ok" strokeWidth={1.6} />
                    ) : (
                      <Copy className="size-3.5" strokeWidth={1.6} />
                    )}
                    <span>
                      {sandboxCopied
                        ? strings.audio.sandboxCopied
                        : strings.audio.sandboxCopyOutput}
                    </span>
                  </Button>
                </div>

                {sandboxFormatted ? (
                  <div
                    dir="auto"
                    className={cn(
                      'bidi-plaintext whitespace-pre-wrap text-[14px] leading-[1.8] text-fg',
                      sandboxHasPersian && 'font-fa',
                    )}
                  >
                    {sandboxFormatted}
                  </div>
                ) : (
                  <p className="text-[12.5px] text-fg-muted">
                    {strings.audio.sandboxEmptyOutput}
                  </p>
                )}
              </div>
            </div>
          </SettingGroup>

          {/* Section 6: Custom Replacements & Snippets Dictionary */}
          <SettingGroup
            title={strings.audio.replacementsSection}
            action={
              <div className="flex items-center gap-1.5">
                <input
                  ref={importDictInputRef}
                  type="file"
                  accept=".json,application/json"
                  className="hidden"
                  onChange={(e) => void handleImportDictionaryFile(e)}
                />
                <Button
                  variant="ghost"
                  size="sm"
                  className="h-7 px-2 text-[12px]"
                  onClick={() => importDictInputRef.current?.click()}
                >
                  <Upload className="size-3.5" strokeWidth={1.6} />
                  <span>{strings.audio.dictImport}</span>
                </Button>
                <Button
                  variant="ghost"
                  size="sm"
                  className="h-7 px-2 text-[12px]"
                  onClick={handleExportDictionary}
                >
                  <Download className="size-3.5" strokeWidth={1.6} />
                  <span>{strings.audio.dictExport}</span>
                </Button>
              </div>
            }
          >
            <SettingRow label={strings.audio.replacementsDesc}>
              <div className="flex flex-col gap-3">
                <div className="flex flex-wrap items-center gap-2">
                  <TextInput
                    dir={newFrom.trim() ? 'auto' : undefined}
                    value={newFrom}
                    onChange={(e) => setNewFrom(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') handleAddReplacement();
                    }}
                    placeholder={strings.audio.replacementFromPlaceholder}
                    className="min-w-44 flex-1"
                  />
                  <ArrowRight
                    className="rtl-flip size-3.5 shrink-0 text-fg-muted"
                    strokeWidth={1.6}
                    aria-hidden="true"
                  />
                  <TextInput
                    dir={newTo.trim() ? 'auto' : undefined}
                    value={newTo}
                    onChange={(e) => setNewTo(e.target.value)}
                    onKeyDown={(e) => {
                      if (e.key === 'Enter') handleAddReplacement();
                    }}
                    placeholder={strings.audio.replacementToPlaceholder}
                    className="min-w-44 flex-1"
                  />
                  <Button
                    variant="secondary"
                    size="md"
                    disabled={!newFrom.trim() || !newTo.trim()}
                    onClick={handleAddReplacement}
                  >
                    <Plus className="size-4" strokeWidth={1.6} />
                    <span>{strings.audio.replacementAdd}</span>
                  </Button>
                </div>

                {/* One-Click Starter Pack Chips */}
                <div className="flex flex-wrap items-center gap-1.5">
                  <span className="text-[12px] text-fg-muted">
                    {strings.audio.starterPacksLabel}:
                  </span>
                  {starterPacks.map((pack) => (
                    <button
                      key={pack.id}
                      type="button"
                      onClick={() =>
                        handleApplyStarterPack(pack.id, pack.label)
                      }
                      className="inline-flex cursor-pointer items-center gap-1 rounded-md border border-hairline bg-canvas px-2.5 py-1 text-[12px] font-medium text-fg-secondary transition-colors duration-150 hover:border-strong hover:bg-raised hover:text-fg"
                    >
                      <Plus className="size-3" strokeWidth={1.8} />
                      <span>{pack.label}</span>
                    </button>
                  ))}
                </div>
              </div>
            </SettingRow>

            {config.stt.customReplacements.length === 0 ? (
              <div className="px-4 py-3 text-[12.5px] text-fg-muted">
                {strings.audio.replacementEmpty}
              </div>
            ) : (
              config.stt.customReplacements.map((rule, idx) => (
                <div
                  key={`${rule.from}-${idx}`}
                  className="flex items-center justify-between gap-3 px-4 py-2.5 text-[13px]"
                >
                  <div className="flex min-w-0 flex-1 items-center gap-2.5">
                    <bdi className="truncate text-fg-secondary">{rule.from}</bdi>
                    <ArrowRight
                      className="rtl-flip size-3.5 shrink-0 text-fg-muted"
                      strokeWidth={1.6}
                      aria-hidden="true"
                    />
                    <bdi className="truncate font-medium text-fg">
                      {rule.to}
                    </bdi>
                  </div>
                  <Button
                    variant="ghost"
                    size="icon"
                    className="size-7 hover:text-danger"
                    aria-label={strings.audio.replacementRemove}
                    onClick={() => handleRemoveReplacement(idx)}
                  >
                    <Trash2 className="size-3.5" strokeWidth={1.6} />
                  </Button>
                </div>
              ))
            )}
          </SettingGroup>
        </div>
      </div>
    </div>
  );
}

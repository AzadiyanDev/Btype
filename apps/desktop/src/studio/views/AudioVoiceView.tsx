import {
  AlertTriangle,
  ArrowRight,
  ChevronDown,
  Plus,
  RefreshCw,
  Trash2,
} from 'lucide-react';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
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
import type { StudioStrings } from '../../shared/i18n';
import {
  listAudioDevices,
  setAudioDevice,
  startMicTest,
  stopMicTest,
} from '../../shared/ipc';
import { telemetryStore } from '../../shared/telemetryStore';
import {
  vadSensitivityToDbfs,
  type AppConfig,
  type AppConfigPatch,
  type AudioDeviceInfo,
  type DigitPolicy,
  type LanguageMode,
  type PipelineState,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface AudioVoiceViewProps {
  config: AppConfig;
  pipelineState: PipelineState;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<void>;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const VOICE_COMMAND_REF: ReadonlyArray<{
  fa: string;
  en: string;
  out: string;
}> = [
  { fa: 'نقطه', en: 'period / full stop', out: '.' },
  { fa: 'ویرگول', en: 'comma', out: '، / ,' },
  { fa: 'علامت سوال', en: 'question mark', out: '؟ / ?' },
  { fa: 'علامت تعجب', en: 'exclamation mark', out: '!' },
  { fa: 'دو نقطه', en: '—', out: ':' },
  { fa: 'خط جدید / سر خط', en: 'new line', out: '↵' },
  { fa: 'پاراگراف جدید', en: 'new paragraph', out: '↵↵' },
];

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

  const vuFillRef = useRef<HTMLDivElement | null>(null);
  const vadDotRef = useRef<HTMLSpanElement | null>(null);
  const vadLabelRef = useRef<HTMLSpanElement | null>(null);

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

  // Run lightweight DSP mic test while Audio & Voice is open (no STT wake)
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

  const handleAddReplacement = () => {
    const from = newFrom.trim();
    const to = newTo.trim();
    if (!from || !to) return;
    const existing = config.stt.customReplacements.filter(
      (r) => r.from.trim().toLowerCase() !== from.toLowerCase(),
    );
    void onUpdateConfig({
      stt: { customReplacements: [...existing, { from, to }] },
    });
    setNewFrom('');
    setNewTo('');
  };

  const handleRemoveReplacement = (index: number) => {
    const next = config.stt.customReplacements.filter((_, i) => i !== index);
    void onUpdateConfig({ stt: { customReplacements: next } });
  };

  const vadDbfs = vadSensitivityToDbfs(config.audio.vadSensitivity);
  const vadMarkerPct = Math.max(
    4,
    Math.min(96, (1 - config.audio.vadSensitivity) * 78 + 8),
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
                  {Math.round(config.audio.vadSensitivity * 100)}%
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
                  value={config.audio.vadSensitivity}
                  onChange={(e) =>
                    void onUpdateConfig({
                      audio: {
                        vadSensitivity: Number.parseFloat(e.target.value),
                      },
                    })
                  }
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
                  {config.audio.vadHangoverMs} ms
                </span>
              }
            >
              <RangeSlider
                min={150}
                max={1500}
                step={50}
                value={config.audio.vadHangoverMs}
                onChange={(e) =>
                  void onUpdateConfig({
                    audio: {
                      vadHangoverMs: Number.parseInt(e.target.value, 10),
                    },
                  })
                }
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

          {/* Section 2: Language & Persian Typography */}
          <SettingGroup title={strings.audio.languageSection}>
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
              label={strings.audio.numeralsTitle}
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
                      'font-fa rounded-md px-2 py-0.5',
                      config.stt.zwnjEnabled
                        ? 'bg-raised text-fg'
                        : 'bg-raised text-fg-muted',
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
                <div>
                  <button
                    type="button"
                    onClick={() => setShowCommandsRef((v) => !v)}
                    className="inline-flex cursor-pointer items-center gap-1 text-[12.5px] font-medium text-fg-secondary transition-colors hover:text-fg"
                  >
                    <span>
                      {showCommandsRef
                        ? strings.audio.voiceCmdHideRef
                        : strings.audio.voiceCmdShowRef}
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
                    <table className="w-full text-[12.5px]">
                      <thead>
                        <tr className="border-b border-hairline text-fg-muted">
                          <th className="px-3 py-2 text-start font-medium">
                            {strings.audio.voiceCmdSpokenCol}
                          </th>
                          <th className="px-3 py-2 text-end font-medium">
                            {strings.audio.voiceCmdOutputCol}
                          </th>
                        </tr>
                      </thead>
                      <tbody className="divide-y divide-hairline">
                        {VOICE_COMMAND_REF.map((cmd) => (
                          <tr key={cmd.fa}>
                            <td className="px-3 py-1.5 text-fg-secondary">
                              <bdi dir="rtl" className="font-fa text-fg">
                                {cmd.fa}
                              </bdi>
                              {cmd.en !== '—' ? (
                                <span className="ms-2 text-fg-muted">
                                  · <bdi dir="ltr">{cmd.en}</bdi>
                                </span>
                              ) : null}
                            </td>
                            <td className="px-3 py-1.5 text-end font-mono-tech text-fg">
                              {cmd.out}
                            </td>
                          </tr>
                        ))}
                      </tbody>
                    </table>
                    <p className="border-t border-hairline px-3 py-2 text-[12px] text-fg-muted">
                      {strings.audio.voiceCmdEscapeNote}
                    </p>
                  </div>
                ) : null}
              </div>
            </SettingRow>
          </SettingGroup>

          {/* Section 3: Custom Replacements Dictionary */}
          <SettingGroup title={strings.audio.replacementsSection}>
            <SettingRow
              label={strings.audio.replacementsDesc}
            >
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

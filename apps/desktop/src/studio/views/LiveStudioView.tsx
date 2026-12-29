import {
  BookmarkPlus,
  Check,
  Copy,
  Eraser,
  Mic,
  Pencil,
  Square,
  X,
} from 'lucide-react';
import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  Kbd,
  SegmentedControl,
  Separator,
} from '../../components/ui/primitives';
import { LiquidRingCanvas } from '../../liquid/LiquidRingCanvas';
import {
  containsPersianOrArabic,
  detectDirection,
  splitBidiRuns,
  type TextDirection,
} from '../../shared/bidi';
import type { StudioStrings } from '../../shared/i18n';
import {
  cancelDictation,
  saveHistoryItem,
  startDictation,
  stopDictation,
} from '../../shared/ipc';
import { telemetryStore } from '../../shared/telemetryStore';
import type {
  AppConfig,
  AppConfigPatch,
  EngineStatus,
  InjectionMode,
  LanguageMode,
  PipelineState,
  TranscriptDelta,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface LiveStudioViewProps {
  config: AppConfig;
  pipelineState: PipelineState;
  latestDelta: TranscriptDelta | null;
  engineStatus: EngineStatus | null;
  paused: boolean;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<void>;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const INJECTION_ORDER: readonly InjectionMode[] = [
  'auto_type',
  'clipboard_safe',
  'overlay_only',
];

function renderBidiInline(
  text: string,
  dir: TextDirection,
  prefix: string,
): ReactNode {
  const runs = splitBidiRuns(text, dir);
  return runs.map((run, idx) =>
    run.isolate ? (
      <bdi key={`${prefix}-${idx}`} dir={run.dir}>
        {run.text}
      </bdi>
    ) : (
      <span key={`${prefix}-${idx}`}>{run.text}</span>
    ),
  );
}

export function LiveStudioView({
  config,
  pipelineState,
  latestDelta,
  engineStatus,
  paused,
  strings,
  onUpdateConfig,
  onPushToast,
}: LiveStudioViewProps) {
  const hold = config.shortcuts.mode === 'push_to_talk';
  const binding =
    (hold && config.shortcuts.pushToTalk) || config.shortcuts.toggleDictation;
  const shortcutLabel =
    binding === 'AltRight' ? strings.shortcuts.rightAlt : binding;

  const [committedText, setCommittedText] = useState('');
  const [draftOpen, setDraftOpen] = useState('');
  const [draftTail, setDraftTail] = useState('');
  const [detectedLang, setDetectedLang] = useState<string | null>(null);
  const [isEditing, setIsEditing] = useState(false);
  const [copied, setCopied] = useState(false);
  const [hasInteractedWithRing, setHasInteractedWithRing] = useState(false);
  const [saving, setSaving] = useState(false);

  const sessionStartRef = useRef<number>(Date.now());
  const vuBarRef = useRef<HTMLDivElement | null>(null);
  const clipDotRef = useRef<HTMLSpanElement | null>(null);
  const latencyRef = useRef<HTMLSpanElement | null>(null);

  const isDictating =
    pipelineState === 'listening' ||
    pipelineState === 'speaking' ||
    pipelineState === 'processing';

  useEffect(() => {
    if (!latestDelta) return;
    setCommittedText(latestDelta.fullCommitted);
    setDraftOpen(latestDelta.draftOpen);
    setDraftTail(latestDelta.draftTail);
    if (latestDelta.detectedLanguage) {
      setDetectedLang(latestDelta.detectedLanguage);
    }
    if (latencyRef.current && latestDelta.latencyMs > 0) {
      latencyRef.current.textContent = `${latestDelta.latencyMs} ms`;
    }
    if (latestDelta.draftOpen || latestDelta.draftTail) {
      setIsEditing(false);
    }
  }, [latestDelta]);

  // Imperative 60 Hz DOM VU bar & latency updater — ZERO React re-renders
  useEffect(() => {
    const unsub = telemetryStore.subscribe((store) => {
      const level = Math.max(0, Math.min(1, store.smoothed.rms));
      if (vuBarRef.current) {
        vuBarRef.current.style.transform = `scaleX(${level.toFixed(3)})`;
      }
      if (clipDotRef.current) {
        clipDotRef.current.style.opacity = store.latest.clipped ? '1' : '0.2';
      }
      if (latencyRef.current && store.latest.latencyMs > 0) {
        latencyRef.current.textContent = `${store.latest.latencyMs} ms`;
      }
    });
    return unsub;
  }, []);

  const combinedText = useMemo(() => {
    const parts = [
      committedText.trim(),
      draftOpen.trim(),
      draftTail.trim(),
    ].filter(Boolean);
    return parts.join(' ');
  }, [committedText, draftOpen, draftTail]);

  const wordCount = useMemo(() => {
    const trimmed = combinedText.trim();
    return trimmed ? trimmed.split(/\s+/).length : 0;
  }, [combinedText]);

  const transcriptDir = useMemo(
    () => detectDirection(combinedText, detectedLang ?? config.stt.languageMode),
    [combinedText, detectedLang, config.stt.languageMode],
  );

  const draftIsPersian = useMemo(() => {
    const sample = `${draftOpen} ${draftTail}`;
    if (containsPersianOrArabic(sample)) return true;
    return transcriptDir === 'rtl' && !/[A-Za-z]/.test(sample);
  }, [draftOpen, draftTail, transcriptDir]);

  const handleToggleDictation = async () => {
    try {
      if (isDictating) {
        await stopDictation();
      } else {
        sessionStartRef.current = Date.now();
        setIsEditing(false);
        await startDictation('studio');
      }
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Unable to toggle dictation',
      });
    }
  };

  const handleCancelDictation = async () => {
    try {
      await cancelDictation();
      setDraftOpen('');
      setDraftTail('');
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Unable to cancel dictation',
      });
    }
  };

  const handleCopy = async () => {
    const text = combinedText.trim();
    if (!text) return;
    try {
      await navigator.clipboard.writeText(text);
      setCopied(true);
      window.setTimeout(() => setCopied(false), 1600);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const handleClear = () => {
    setCommittedText('');
    setDraftOpen('');
    setDraftTail('');
    setDetectedLang(null);
    setIsEditing(false);
  };

  const handleSaveToHistory = async () => {
    const text = combinedText.trim();
    if (!text || saving) return;
    setSaving(true);
    try {
      const hasFa = containsPersianOrArabic(text);
      const hasEn = /[A-Za-z]/.test(text);
      const language = hasFa && hasEn ? 'mixed' : hasFa ? 'fa' : 'en';
      await saveHistoryItem({
        durationMs: Math.max(1000, Date.now() - sessionStartRef.current),
        language,
        modelId: engineStatus?.activeModelId ?? config.stt.activeModelId,
        injectionMode: config.injection.mode,
        rawText: text,
        formattedText: text,
      });
      onPushToast({ tone: 'success', message: strings.studio.savedToast });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message: err instanceof Error ? err.message : 'Failed to save history item',
      });
    } finally {
      setSaving(false);
    }
  };

  const cycleInjectionMode = () => {
    const idx = INJECTION_ORDER.indexOf(config.injection.mode);
    const next =
      INJECTION_ORDER[(idx + 1) % INJECTION_ORDER.length] ?? 'clipboard_safe';
    void onUpdateConfig({ injection: { mode: next } });
  };

  const languageOptions = useMemo(
    () =>
      [
        { value: 'fa' as LanguageMode, label: strings.studio.langFa },
        { value: 'en' as LanguageMode, label: strings.studio.langEn },
        { value: 'auto' as LanguageMode, label: strings.studio.langAuto },
      ] as const,
    [strings.studio.langFa, strings.studio.langEn, strings.studio.langAuto],
  );

  const showWhisperHint = !isDictating && !hasInteractedWithRing && !paused;

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      {/* Calm Unprinted Stage — The Liquid Ring Is The Sole Luminous Centerpiece */}
      <section className="relative flex h-[248px] shrink-0 flex-col items-center justify-center border-b border-hairline px-6">
        <div className="relative flex size-[212px] items-center justify-center">
          <LiquidRingCanvas
            size={212}
            theme={config.overlay.theme}
            opacity={1}
            reactivity={config.overlay.reactivity}
            rendererCompatibilityMode={config.overlay.rendererCompatibilityMode}
            pipelineState={pipelineState}
            paused={paused}
            interactive={true}
            autoLifecycle={false}
            onInteractionStart={() => setHasInteractedWithRing(true)}
          />
        </div>

        <p
          className={cn(
            'mt-1 text-[12px] transition-opacity duration-300',
            paused
              ? 'font-medium text-fg-secondary opacity-100'
              : showWhisperHint
                ? 'text-fg-muted opacity-100'
                : 'text-fg-muted opacity-0',
          )}
        >
          {paused ? strings.studio.renderingInOverlay : strings.studio.ringHint}
        </p>
      </section>

      {/* Single-Row Collision-Free Control Strip (wraps gracefully below desktop min-width) */}
      <section className="flex min-h-14 shrink-0 flex-wrap items-center justify-between gap-x-2 gap-y-2 border-b border-hairline bg-surface px-4 py-2">
        {/* Primary Dictation Action */}
        <div className="flex shrink-0 items-center gap-2">
          <Button
            variant="primary"
            size="md"
            onClick={() => void handleToggleDictation()}
            className="gap-2"
          >
            {isDictating ? (
              <Square className="size-3.5 fill-current" strokeWidth={1.6} />
            ) : (
              <Mic className="size-4" strokeWidth={1.6} />
            )}
            <span>
              {isDictating
                ? strings.studio.stopDictation
                : strings.studio.startDictation}
            </span>
            {shortcutLabel ? (
              <Kbd variant="onAccent">{shortcutLabel}</Kbd>
            ) : null}
          </Button>

          {isDictating ? (
            <Button
              variant="ghost"
              size="sm"
              className="h-9 px-2.5"
              onClick={() => void handleCancelDictation()}
            >
              <X className="size-3.5" strokeWidth={1.6} />
              <span>{strings.studio.cancel}</span>
            </Button>
          ) : null}
        </div>

        {/* Live 60 Hz Imperative Input Meter & Latency */}
        <div className="flex shrink-0 items-center justify-center gap-2 px-1 max-[520px]:hidden">
          <div className="flex items-center gap-1.5">
            <div
              className="relative h-1.5 w-16 overflow-hidden rounded-full bg-raised max-[980px]:w-12"
              aria-hidden="true"
            >
              <div
                ref={vuBarRef}
                className="h-full w-full origin-left rounded-full bg-accent rtl:origin-right"
                style={{ transform: 'scaleX(0)' }}
              />
            </div>
            <span
              ref={clipDotRef}
              className="size-2 shrink-0 rounded-full bg-danger transition-opacity duration-150"
              style={{ opacity: 0.2 }}
              title={strings.studio.clipTitle}
            />
          </div>

          <span
            ref={latencyRef}
            dir="ltr"
            title={strings.studio.latencyTitle}
            className="shrink-0 whitespace-nowrap font-mono-tech text-[12px] text-fg-muted"
          >
            {latestDelta?.latencyMs ? `${latestDelta.latencyMs} ms` : '— ms'}
          </span>
        </div>

        {/* Quick Language & Output Mode */}
        <div className="flex shrink-0 items-center gap-2">
          <SegmentedControl
            value={config.stt.languageMode}
            options={languageOptions}
            onChange={(lang) =>
              void onUpdateConfig({ stt: { languageMode: lang } })
            }
            aria-label={strings.audio.defaultLang}
          />

          <Button
            variant="secondary"
            size="sm"
            onClick={cycleInjectionMode}
            title={strings.injectionModes[config.injection.mode].desc}
          >
            {strings.injectionModes[config.injection.mode].label}
          </Button>
        </div>
      </section>

      {/* Live Bilingual Transcript Workbench */}
      <section className="flex min-h-0 flex-1 flex-col bg-canvas">
        <div className="flex min-h-11 shrink-0 flex-wrap items-center justify-between gap-2 border-b border-hairline px-5 py-1.5">
          <div className="flex items-center gap-2.5">
            <h2 className="text-[13px] font-medium text-fg-secondary">
              {strings.studio.transcriptTitle}
            </h2>
            {wordCount > 0 ? (
              <span className="font-mono-tech text-[12px] text-fg-muted">
                {strings.studio.wordsCount(wordCount)}
              </span>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-1 max-[480px]:w-full max-[480px]:justify-between">
            <Button
              variant={isEditing ? 'secondary' : 'ghost'}
              size="sm"
              disabled={isDictating}
              onClick={() => setIsEditing((prev) => !prev)}
              className="max-[480px]:px-2 max-[480px]:text-[12px]"
            >
              <Pencil className="size-3.5" strokeWidth={1.6} />
              <span>{isEditing ? strings.studio.done : strings.studio.edit}</span>
            </Button>

            <Button
              variant="ghost"
              size="sm"
              disabled={!combinedText}
              onClick={() => void handleCopy()}
              className="max-[480px]:px-2 max-[480px]:text-[12px]"
            >
              {copied ? (
                <Check className="size-3.5 text-ok" strokeWidth={1.6} />
              ) : (
                <Copy className="size-3.5" strokeWidth={1.6} />
              )}
              <span>{copied ? strings.studio.copied : strings.studio.copy}</span>
            </Button>

            <Button
              variant="ghost"
              size="sm"
              disabled={!combinedText || saving}
              onClick={() => void handleSaveToHistory()}
              className="max-[480px]:px-2 max-[480px]:text-[12px]"
            >
              <BookmarkPlus className="size-3.5" strokeWidth={1.6} />
              <span>{strings.studio.save}</span>
            </Button>

            {/* Destructive Clear isolated by hairline seam */}
            <Separator
              orientation="vertical"
              className="mx-1 max-[480px]:hidden"
            />

            <Button
              variant="ghost"
              size="sm"
              disabled={!combinedText}
              onClick={handleClear}
              className="hover:text-danger max-[480px]:px-2 max-[480px]:text-[12px]"
            >
              <Eraser className="size-3.5" strokeWidth={1.6} />
              <span>{strings.studio.clear}</span>
            </Button>
          </div>
        </div>

        <div className="flex-1 overflow-y-auto px-6 py-4">
          {isEditing && !isDictating ? (
            <textarea
              dir={transcriptDir}
              value={committedText}
              onChange={(e) => setCommittedText(e.target.value)}
              placeholder={strings.studio.textareaPlaceholder}
              className={cn(
                'bidi-plaintext h-full min-h-36 w-full resize-none rounded-lg border border-hairline bg-surface p-3.5 text-[15px] leading-[1.75] text-fg placeholder:text-fg-muted focus:border-accent-border focus:outline-none',
                transcriptDir === 'rtl' ? 'font-fa text-right' : 'text-left',
              )}
            />
          ) : combinedText ? (
            <div
              dir={transcriptDir}
              onDoubleClick={() => {
                if (!isDictating) setIsEditing(true);
              }}
              className={cn(
                'bidi-plaintext mx-auto w-full max-w-3xl whitespace-pre-wrap text-[15px] leading-[1.8]',
                transcriptDir === 'rtl' ? 'font-fa text-right' : 'text-left',
              )}
            >
              {committedText ? (
                <span className="font-normal text-fg">
                  {renderBidiInline(committedText, transcriptDir, 'lc')}
                  {draftOpen || draftTail ? '\u0020' : ''}
                </span>
              ) : null}
              {draftOpen ? (
                <span className={draftIsPersian ? 'draft-fa' : 'draft-ltr'}>
                  {renderBidiInline(draftOpen, transcriptDir, 'ldo')}
                  {draftTail ? '\u0020' : ''}
                </span>
              ) : null}
              {draftTail ? (
                <span
                  className={cn(
                    draftIsPersian ? 'draft-fa' : 'draft-ltr',
                    'opacity-75',
                  )}
                >
                  {renderBidiInline(draftTail, transcriptDir, 'ldt')}
                </span>
              ) : null}
            </div>
          ) : (
            <div className="flex h-full min-h-32 items-center justify-center text-center">
              <p className="flex flex-wrap items-center justify-center gap-1.5 text-[13.5px] text-fg-muted">
                <span>
                  {hold
                    ? strings.studio.emptyHoldPrefix
                    : strings.studio.emptyPrefix}
                </span>
                <Kbd>{shortcutLabel}</Kbd>
                <span>{strings.studio.emptySuffix}</span>
              </p>
            </div>
          )}
        </div>
      </section>
    </div>
  );
}

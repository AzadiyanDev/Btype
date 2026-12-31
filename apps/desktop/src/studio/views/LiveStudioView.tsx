import {
  BookmarkPlus,
  Check,
  Copy,
  Eraser,
  Mic,
  Pencil,
  Square,
  Wand2,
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
  previewPostproc,
  saveHistoryItem,
  startDictation,
  stopDictation,
} from '../../shared/ipc';
import { formatShortcutLabel } from '../../shared/shortcutKeys';
import { telemetryStore } from '../../shared/telemetryStore';
import { transcriptStore } from '../../shared/transcriptStore';
import type {
  AppConfig,
  AppConfigPatch,
  EngineStatus,
  InjectionMode,
  LanguageMode,
  PipelineState,
  WritingStyle,
} from '../../shared/types';
import { WRITING_STYLE_PRESETS } from '../presets';
import type { StudioToast } from '../StudioApp';

export interface LiveStudioViewProps {
  config: AppConfig;
  pipelineState: PipelineState;
  engineStatus: EngineStatus | null;
  paused: boolean;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<boolean | void> | void;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const INJECTION_ORDER: readonly InjectionMode[] = [
  'auto_type',
  'clipboard_safe',
  'overlay_only',
];

const WRITING_STYLE_ORDER: readonly WritingStyle[] = [
  'standard',
  'formal',
  'casual',
  'code',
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
  engineStatus,
  paused,
  strings,
  onUpdateConfig,
  onPushToast,
}: LiveStudioViewProps) {
  const hold = config.shortcuts.mode === 'push_to_talk';
  const binding =
    (hold && config.shortcuts.pushToTalk) || config.shortcuts.toggleDictation;
  const shortcutLabel = formatShortcutLabel(binding, strings);

  // Hydrate from transcriptStore while respecting prior Edit/Clear across tab switches
  const [committedText, setCommittedText] = useState(() => {
    if (
      transcriptStore.seq > transcriptStore.workbenchAppliedSeq &&
      transcriptStore.latestDelta
    ) {
      return transcriptStore.latestDelta.fullCommitted;
    }
    return transcriptStore.workbenchCommitted;
  });
  const [draftOpen, setDraftOpen] = useState(() =>
    transcriptStore.seq > transcriptStore.workbenchAppliedSeq &&
    transcriptStore.latestDelta
      ? transcriptStore.latestDelta.draftOpen
      : '',
  );
  const [draftTail, setDraftTail] = useState(() =>
    transcriptStore.seq > transcriptStore.workbenchAppliedSeq &&
    transcriptStore.latestDelta
      ? transcriptStore.latestDelta.draftTail
      : '',
  );
  const [detectedLang, setDetectedLang] = useState<string | null>(() => {
    if (
      transcriptStore.seq > transcriptStore.workbenchAppliedSeq &&
      transcriptStore.latestDelta
    ) {
      return (
        transcriptStore.latestDelta.detectedLanguage ??
        transcriptStore.workbenchDetectedLang
      );
    }
    return transcriptStore.workbenchDetectedLang;
  });
  const [isEditing, setIsEditing] = useState(false);
  const [copied, setCopied] = useState(false);
  const [hasInteractedWithRing, setHasInteractedWithRing] = useState(false);
  const [saving, setSaving] = useState(false);
  const [formatting, setFormatting] = useState(false);
  const [sessionDurationMs, setSessionDurationMs] = useState<number>(0);

  const sessionStartRef = useRef<number | null>(null);
  const prevPipelineStateRef = useRef<PipelineState>(pipelineState);
  const committedTextRef = useRef<string>(committedText);
  committedTextRef.current = committedText;
  const mountedRef = useRef<boolean>(true);
  const copiedTimerRef = useRef<number | null>(null);
  const vuBarRef = useRef<HTMLDivElement | null>(null);
  const clipDotRef = useRef<HTMLSpanElement | null>(null);
  const latencyRef = useRef<HTMLSpanElement | null>(null);

  useEffect(() => {
    mountedRef.current = true;
    return () => {
      mountedRef.current = false;
    };
  }, []);

  const isDictating =
    pipelineState === 'listening' ||
    pipelineState === 'speaking' ||
    pipelineState === 'processing';

  // Single external pub/sub subscription for 15 Hz transcript deltas (zero root re-renders)
  useEffect(() => {
    const syncFromStore = (store: typeof transcriptStore) => {
      const delta = store.latestDelta;
      if (!delta || store.seq <= store.workbenchAppliedSeq) return;
      store.markApplied(store.seq, delta.fullCommitted, delta.detectedLanguage);
      setCommittedText(delta.fullCommitted);
      setDraftOpen(delta.draftOpen);
      setDraftTail(delta.draftTail);
      if (delta.detectedLanguage) {
        setDetectedLang(delta.detectedLanguage);
      }
      if (latencyRef.current && delta.latencyMs > 0) {
        latencyRef.current.textContent = `${delta.latencyMs} ms`;
      }
      if (delta.draftOpen || delta.draftTail) {
        setIsEditing(false);
      }
    };

    // Mark any background delta hydrated during mount as applied
    if (
      transcriptStore.seq > transcriptStore.workbenchAppliedSeq &&
      transcriptStore.latestDelta
    ) {
      const d = transcriptStore.latestDelta;
      transcriptStore.markApplied(
        transcriptStore.seq,
        d.fullCommitted,
        d.detectedLanguage,
      );
      if (latencyRef.current && d.latencyMs > 0) {
        latencyRef.current.textContent = `${d.latencyMs} ms`;
      }
    }

    const unsub = transcriptStore.subscribe(syncFromStore);
    return () => {
      unsub();
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
        copiedTimerRef.current = null;
      }
    };
  }, []);

  // Track session timing across both Studio and global-hotkey triggers + clear transient drafts on finish
  useEffect(() => {
    const prev = prevPipelineStateRef.current;
    prevPipelineStateRef.current = pipelineState;

    const wasActive =
      prev === 'listening' || prev === 'speaking' || prev === 'processing';
    const isNowActive =
      pipelineState === 'listening' ||
      pipelineState === 'speaking' ||
      pipelineState === 'processing';

    if (!wasActive && isNowActive) {
      sessionStartRef.current = Date.now();
      setSessionDurationMs(0);
    } else if (wasActive && !isNowActive) {
      if (sessionStartRef.current !== null) {
        setSessionDurationMs(Math.max(0, Date.now() - sessionStartRef.current));
      }
      setDraftOpen('');
      setDraftTail('');
    } else if (pipelineState === 'idle' || pipelineState === 'error') {
      setDraftOpen('');
      setDraftTail('');
    }
  }, [pipelineState]);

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

  const charCount = combinedText.length;

  const wpm = useMemo(() => {
    if (wordCount < 2) return null;
    const elapsedMs = isDictating
      ? sessionStartRef.current !== null
        ? Date.now() - sessionStartRef.current
        : 0
      : sessionDurationMs;
    if (elapsedMs < 1500) return null;
    const calculated = Math.round((wordCount / elapsedMs) * 60_000);
    return calculated > 0 && calculated < 600 ? calculated : null;
  }, [wordCount, isDictating, sessionDurationMs]);

  const transcriptDir = useMemo(
    () => detectDirection(combinedText, detectedLang ?? config.stt.languageMode),
    [combinedText, detectedLang, config.stt.languageMode],
  );

  const draftIsPersian = useMemo(() => {
    const sample = `${draftOpen} ${draftTail}`;
    if (containsPersianOrArabic(sample)) return true;
    return transcriptDir === 'rtl' && !/[A-Za-z]/.test(sample);
  }, [draftOpen, draftTail, transcriptDir]);

  const renderedCommitted = useMemo(
    () =>
      committedText
        ? renderBidiInline(committedText, transcriptDir, 'lc')
        : null,
    [committedText, transcriptDir],
  );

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
      if (copiedTimerRef.current !== null) {
        window.clearTimeout(copiedTimerRef.current);
      }
      copiedTimerRef.current = window.setTimeout(() => {
        copiedTimerRef.current = null;
        setCopied(false);
      }, 1600);
    } catch {
      onPushToast({ tone: 'warning', message: strings.studio.copyFailedToast });
    }
  };

  const handleClear = () => {
    transcriptStore.clearWorkbench();
    setCommittedText('');
    setDraftOpen('');
    setDraftTail('');
    setDetectedLang(null);
    setSessionDurationMs(0);
    sessionStartRef.current = null;
    setIsEditing(false);
  };

  const handleFormatTranscript = async () => {
    const text = combinedText.trim();
    if (!text || isDictating || formatting) return;
    const preSeq = transcriptStore.seq;
    const preClearedVersion = transcriptStore.sessionClearedVersion;
    const preCommittedText = committedTextRef.current;

    const isStale = () =>
      !mountedRef.current ||
      transcriptStore.seq !== preSeq ||
      transcriptStore.sessionClearedVersion !== preClearedVersion ||
      committedTextRef.current !== preCommittedText ||
      prevPipelineStateRef.current !== 'idle';

    setFormatting(true);
    try {
      const res = await previewPostproc(text, config.stt);
      if (isStale()) return;
      const formatted = res.formatted;
      if (formatted === preCommittedText && !draftOpen && !draftTail) {
        onPushToast({
          tone: 'info',
          message: strings.studio.formattedNoChangesToast,
        });
      } else {
        setCommittedText(formatted);
        setDraftOpen('');
        setDraftTail('');
        transcriptStore.setWorkbenchCommitted(formatted);
        onPushToast({
          tone: 'success',
          message: strings.studio.formattedToast,
        });
      }
    } catch (err) {
      if (isStale()) return;
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error
            ? err.message
            : strings.studio.formatFailedToast,
      });
    } finally {
      if (mountedRef.current) {
        setFormatting(false);
      }
    }
  };

  const handleSaveToHistory = async () => {
    const text = combinedText.trim();
    if (!text || saving) return;
    setSaving(true);
    try {
      const hasFa = containsPersianOrArabic(text);
      const hasEn = /[A-Za-z]/.test(text);
      const language = hasFa && hasEn ? 'mixed' : hasFa ? 'fa' : 'en';
      const durationMs =
        sessionDurationMs > 0
          ? sessionDurationMs
          : sessionStartRef.current !== null
            ? Math.max(1000, Date.now() - sessionStartRef.current)
            : 1000;
      await saveHistoryItem({
        durationMs,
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

  const activeWritingStyle: WritingStyle =
    config.stt.writingStyle in strings.writingStyles
      ? config.stt.writingStyle
      : 'standard';

  const cycleWritingStyle = () => {
    const idx = WRITING_STYLE_ORDER.indexOf(activeWritingStyle);
    const next =
      WRITING_STYLE_ORDER[(idx + 1) % WRITING_STYLE_ORDER.length] ?? 'standard';
    void onUpdateConfig({ stt: WRITING_STYLE_PRESETS[next] });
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
            — ms
          </span>
        </div>

        {/* Quick Language, Writing Style & Output Mode */}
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
            onClick={cycleWritingStyle}
            title={strings.studio.writingStyleCycleTitle(
              strings.writingStyles[activeWritingStyle].label,
            )}
          >
            {strings.writingStyles[activeWritingStyle].label}
          </Button>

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
                {strings.studio.wordsCount(wordCount)} ·{' '}
                {strings.studio.charsCount(charCount)}
                {wpm !== null ? ` · ${strings.studio.wpmBadge(wpm)}` : ''}
              </span>
            ) : null}
          </div>

          <div className="flex flex-wrap items-center gap-1 max-[480px]:w-full max-[480px]:justify-between">
            <Button
              variant="ghost"
              size="sm"
              disabled={!combinedText || isDictating || formatting}
              onClick={() => void handleFormatTranscript()}
              className="max-[480px]:px-2 max-[480px]:text-[12px]"
            >
              <Wand2 className="size-3.5" strokeWidth={1.6} />
              <span>
                {formatting ? strings.studio.formatting : strings.studio.format}
              </span>
            </Button>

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
              onChange={(e) => {
                const next = e.target.value;
                setCommittedText(next);
                transcriptStore.setWorkbenchCommitted(next);
              }}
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
                  {renderedCommitted}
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

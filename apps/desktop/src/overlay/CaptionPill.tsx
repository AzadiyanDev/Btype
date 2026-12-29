import { useEffect, useMemo, useRef, useState, type ReactNode } from 'react';
import {
  containsPersianOrArabic,
  detectDirection,
  splitBidiRuns,
  tokenizeWordsPreserveZwnj,
  type TextDirection,
} from '../shared/bidi';

export interface CaptionPillProps {
  committed: string;
  draftOpen: string;
  draftTail: string;
  detectedLanguage: string | null;
  fallbackLanguage: string;
  isSpeaking: boolean;
  enabled: boolean;
  fadeDelayMs: number;
}

function renderBidiText(text: string, baseDir: TextDirection, keyPrefix: string): ReactNode {
  const runs = splitBidiRuns(text, baseDir);
  return runs.map((run, idx) =>
    run.isolate ? (
      <bdi key={`${keyPrefix}-b-${idx}`} dir={run.dir}>
        {run.text}
      </bdi>
    ) : (
      <span key={`${keyPrefix}-s-${idx}`}>{run.text}</span>
    ),
  );
}

/**
 * Glassmorphic live floating caption pill directly beneath the WebGL2 liquid ring.
 * - `backdrop-filter` is scoped strictly to `.vtot-caption-pill`.
 * - UAX #9 first-strong RTL/LTR direction detection + `<bdi>` opposite-script isolation.
 * - ZWNJ (`\u200C`)-safe word tokenization (splits strictly on ASCII `\u0020`).
 * - Script-aware draft styling (NO CSS italic on Persian text).
 */
export function CaptionPill({
  committed,
  draftOpen,
  draftTail,
  detectedLanguage,
  fallbackLanguage,
  isSpeaking,
  enabled,
  fadeDelayMs,
}: CaptionPillProps) {
  const viewportRef = useRef<HTMLDivElement | null>(null);
  const [fadedOut, setFadedOut] = useState(false);

  const hasContent = Boolean(
    committed.trim() || draftOpen.trim() || draftTail.trim(),
  );

  // Silence auto-fade timer
  useEffect(() => {
    if (!hasContent) {
      setFadedOut(true);
      return;
    }
    setFadedOut(false);
    if (isSpeaking) return;

    const delay = Math.max(800, fadeDelayMs);
    const id = window.setTimeout(() => {
      setFadedOut(true);
    }, delay);
    return () => {
      window.clearTimeout(id);
    };
  }, [committed, draftOpen, draftTail, hasContent, isSpeaking, fadeDelayMs]);

  const combinedSample = committed || draftOpen || draftTail;
  const dir = useMemo(
    () => detectDirection(combinedSample, detectedLanguage ?? fallbackLanguage),
    [combinedSample, detectedLanguage, fallbackLanguage],
  );

  const committedWords = useMemo(
    () => tokenizeWordsPreserveZwnj(committed),
    [committed],
  );

  const draftCombined = useMemo(() => {
    const o = draftOpen.trim();
    const t = draftTail.trim();
    return { open: o, tail: t, hasDraft: Boolean(o || t) };
  }, [draftOpen, draftTail]);

  const draftIsPersian = useMemo(() => {
    const sample = `${draftCombined.open} ${draftCombined.tail}`;
    if (containsPersianOrArabic(sample)) return true;
    return dir === 'rtl' && !/[A-Za-z]/.test(sample);
  }, [draftCombined.open, draftCombined.tail, dir]);

  // Smooth scroll-up clipping to latest 3 lines
  useEffect(() => {
    const el = viewportRef.current;
    if (!el) return;
    el.scrollTop = el.scrollHeight;
  }, [committed, draftOpen, draftTail]);

  if (!enabled) return null;

  const isVisible = hasContent && !fadedOut;
  const draftClass = draftIsPersian ? 'vtot-draft-fa' : 'vtot-draft-ltr';

  return (
    <div
      className={`vtot-caption-pill${isVisible ? ' is-visible' : ''}${
        isSpeaking ? ' is-speaking' : ''
      }`}
      role="status"
      aria-live="polite"
      aria-atomic="false"
    >
      <div
        ref={viewportRef}
        dir={dir}
        className={`vtot-caption-viewport ${dir === 'rtl' ? 'dir-rtl' : 'dir-ltr'}`}
      >
        {committedWords.map((word, idx) => (
          <span key={`${idx}-${word}`} className="vtot-committed-word vtot-word-in">
            {renderBidiText(word, dir, `c-${idx}`)}
            {idx < committedWords.length - 1 || draftCombined.hasDraft ? '\u0020' : ''}
          </span>
        ))}
        {draftCombined.open ? (
          <span className={draftClass}>
            {renderBidiText(draftCombined.open, dir, 'do')}
            {draftCombined.tail ? '\u0020' : ''}
          </span>
        ) : null}
        {draftCombined.tail ? (
          <span className={`${draftClass} vtot-draft-tail`}>
            {renderBidiText(draftCombined.tail, dir, 'dt')}
          </span>
        ) : null}
      </div>
    </div>
  );
}

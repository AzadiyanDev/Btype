/**
 * Unicode UAX #9 BiDi direction detection, ZWNJ-preserving word tokenization,
 * mixed-script `<bdi>` run splitting, and Persian search folding.
 */

export type TextDirection = 'rtl' | 'ltr';

export interface BidiRun {
  text: string;
  dir: 'rtl' | 'ltr' | 'neutral';
  isolate: boolean;
}

function isStrongRtlCodePoint(cp: number): boolean {
  return (
    (cp >= 0x0590 && cp <= 0x05ff) || // Hebrew
    (cp >= 0x0600 && cp <= 0x06ff) || // Arabic / Persian
    (cp >= 0x0700 && cp <= 0x074f) || // Syriac
    (cp >= 0x0750 && cp <= 0x077f) || // Arabic Supplement
    (cp >= 0x0780 && cp <= 0x07bf) || // Thaana
    (cp >= 0x0870 && cp <= 0x08ff) || // Arabic Extended-A / B
    (cp >= 0xfb50 && cp <= 0xfdff) || // Arabic Presentation Forms-A
    (cp >= 0xfe70 && cp <= 0xfeff) // Arabic Presentation Forms-B
  );
}

function isStrongLtrCodePoint(cp: number): boolean {
  return (
    (cp >= 0x0041 && cp <= 0x005a) || // A-Z
    (cp >= 0x0061 && cp <= 0x007a) || // a-z
    (cp >= 0x00c0 && cp <= 0x00d6) ||
    (cp >= 0x00d8 && cp <= 0x00f6) ||
    (cp >= 0x00f8 && cp <= 0x024f) || // Extended Latin
    (cp >= 0x0370 && cp <= 0x03ff) || // Greek
    (cp >= 0x0400 && cp <= 0x04ff) // Cyrillic
  );
}

function isArabicOrPersianDigit(cp: number): boolean {
  return (
    (cp >= 0x0660 && cp <= 0x0669) || // Arabic-Indic
    (cp >= 0x06f0 && cp <= 0x06f9) // Extended Arabic-Indic (Persian)
  );
}

function isAsciiDigit(cp: number): boolean {
  return cp >= 0x0030 && cp <= 0x0039;
}

function isContinuationForLtr(cp: number): boolean {
  return (
    isStrongLtrCodePoint(cp) ||
    isAsciiDigit(cp) ||
    cp === 0x002d || // -
    cp === 0x005f || // _
    cp === 0x002e || // .
    cp === 0x002b || // +
    cp === 0x002f || // /
    cp === 0x003a // :
  );
}

/**
 * UAX #9 first-strong directional character detection.
 * Skips weak/neutral characters (spaces, digits, punctuation, ZWNJ `\u200C`, ZWJ `\u200D`).
 */
export function detectDirection(
  text: string,
  fallbackLang?: string | null,
): TextDirection {
  for (let i = 0; i < text.length; ) {
    const cp = text.codePointAt(i);
    if (cp === undefined) break;
    i += cp > 0xffff ? 2 : 1;

    if (cp === 0x200c || cp === 0x200d || isArabicOrPersianDigit(cp)) {
      continue;
    }
    if (isStrongRtlCodePoint(cp)) return 'rtl';
    if (isStrongLtrCodePoint(cp)) return 'ltr';
  }

  const normalized = fallbackLang?.toLowerCase() ?? '';
  if (
    normalized === 'fa' ||
    normalized === 'ar' ||
    normalized === 'he' ||
    normalized.startsWith('fa-') ||
    normalized.startsWith('ar-')
  ) {
    return 'rtl';
  }
  return 'ltr';
}

export function containsPersianOrArabic(text: string): boolean {
  for (let i = 0; i < text.length; ) {
    const cp = text.codePointAt(i);
    if (cp === undefined) break;
    i += cp > 0xffff ? 2 : 1;
    if (isStrongRtlCodePoint(cp)) return true;
  }
  return false;
}

/**
 * Tokenizes text into display words strictly on ASCII space `\u0020`.
 * Never splits on `\u200C` (ZWNJ) or `\u200D` (ZWJ) so Persian ligatures like
 * `می‌شود` and `خانه‌ها` remain intact inside single animated tokens.
 */
export function tokenizeWordsPreserveZwnj(text: string): string[] {
  if (!text) return [];
  const rawParts = text.split('\u0020');
  const tokens: string[] = [];
  for (let i = 0; i < rawParts.length; i++) {
    const part = rawParts[i];
    if (part !== undefined && part.length > 0) {
      tokens.push(part);
    }
  }
  return tokens;
}

/**
 * Splits a string into directional runs so embedded opposite-script spans
 * (such as `WebGL2`, `Alt+Space`, `Tauri v2` inside Persian RTL sentences)
 * can be wrapped in `<bdi dir="ltr">` without scrambling character/number order.
 */
export function splitBidiRuns(text: string, baseDir: TextDirection): BidiRun[] {
  if (!text) return [];

  const runs: BidiRun[] = [];
  let i = 0;
  const len = text.length;

  const pushRun = (chunk: string, dir: 'rtl' | 'ltr' | 'neutral'): void => {
    if (!chunk) return;
    const isolate = dir !== 'neutral' && dir !== baseDir;
    const last = runs[runs.length - 1];
    if (last && last.dir === dir && last.isolate === isolate) {
      last.text += chunk;
    } else {
      runs.push({ text: chunk, dir, isolate });
    }
  };

  while (i < len) {
    const cp = text.codePointAt(i);
    if (cp === undefined) break;

    if (isStrongLtrCodePoint(cp)) {
      const start = i;
      let end = i + (cp > 0xffff ? 2 : 1);
      let scan = end;

      while (scan < len) {
        const nextCp = text.codePointAt(scan);
        if (nextCp === undefined) break;
        const step = nextCp > 0xffff ? 2 : 1;

        if (isContinuationForLtr(nextCp)) {
          scan += step;
          // Trailing punctuation should only stay inside the LTR run if followed by more LTR/digit,
          // except `+` (like `C++`) or digits (like `WebGL2`, `v2.5`).
          if (isStrongLtrCodePoint(nextCp) || isAsciiDigit(nextCp) || nextCp === 0x002b) {
            end = scan;
          }
          continue;
        }

        // Allow single space joining two consecutive LTR tokens in an RTL sentence (e.g., `Tauri v2`)
        if (nextCp === 0x0020 && scan + 1 < len) {
          const afterSpace = text.codePointAt(scan + 1);
          if (
            afterSpace !== undefined &&
            (isStrongLtrCodePoint(afterSpace) || isAsciiDigit(afterSpace))
          ) {
            scan += 1;
            continue;
          }
        }
        break;
      }

      pushRun(text.slice(start, end), 'ltr');
      i = end;
      continue;
    }

    if (isStrongRtlCodePoint(cp)) {
      const start = i;
      let end = i + (cp > 0xffff ? 2 : 1);
      let scan = end;

      while (scan < len) {
        const nextCp = text.codePointAt(scan);
        if (nextCp === undefined) break;
        const step = nextCp > 0xffff ? 2 : 1;

        if (
          isStrongRtlCodePoint(nextCp) ||
          nextCp === 0x200c ||
          nextCp === 0x200d ||
          isArabicOrPersianDigit(nextCp)
        ) {
          scan += step;
          end = scan;
          continue;
        }
        break;
      }

      pushRun(text.slice(start, end), 'rtl');
      i = end;
      continue;
    }

    // Neutral span (spaces, punctuation, standalone digits, newlines)
    const start = i;
    i += cp > 0xffff ? 2 : 1;
    while (i < len) {
      const nextCp = text.codePointAt(i);
      if (nextCp === undefined) break;
      if (isStrongLtrCodePoint(nextCp) || isStrongRtlCodePoint(nextCp)) {
        break;
      }
      i += nextCp > 0xffff ? 2 : 1;
    }
    pushRun(text.slice(start, i), 'neutral');
  }

  return runs;
}

/**
 * Mirrors the backend SQLite FTS5 Persian character & digit folding
 * (`ي→ی`, `ك→ک`, `٠-٩ / ۰-۹ → 0-9`) for offline browser-preview parity.
 */
export function foldPersianSearch(input: string): string {
  let out = '';
  for (let i = 0; i < input.length; i++) {
    const ch = input[i];
    if (ch === undefined) continue;
    const code = ch.charCodeAt(0);
    if (code === 0x064a || code === 0x0649) {
      out += 'ی';
    } else if (code === 0x0643) {
      out += 'ک';
    } else if (code === 0x06c0) {
      out += 'ه';
    } else if (code >= 0x0660 && code <= 0x0669) {
      out += String.fromCharCode(0x0030 + (code - 0x0660));
    } else if (code >= 0x06f0 && code <= 0x06f9) {
      out += String.fromCharCode(0x0030 + (code - 0x06f0));
    } else if (code >= 0x064b && code <= 0x065f) {
      // Strip Arabic diacritics
    } else {
      out += ch.toLowerCase();
    }
  }
  return out;
}

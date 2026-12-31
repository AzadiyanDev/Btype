import type { UnlistenFn } from '@tauri-apps/api/event';
import { foldPersianSearch } from './bidi';
import {
  DEFAULT_APP_CONFIG,
  mergeAppConfig,
  type AppConfig,
  type AppConfigPatch,
  type AudioDeviceInfo,
  type AudioTelemetry,
  type DigitPolicy,
  type HistoryItem,
  type InjectionNotice,
  type ModelInfo,
  type OverlayLifecycleEvent,
  type PipelineState,
  type PostProcPreviewResult,
  type SaveHistoryInput,
  type ShortcutStatus,
  type ShortcutTestEvent,
  type SttConfig,
  type TranscriptDelta,
  type UpdateInfo,
  type UpdateProgress,
} from './types';

export const PREVIEW_EVENT_STATE_CHANGED = 'btype://state-changed';
export const PREVIEW_EVENT_TRANSCRIPT_UPDATE = 'btype://transcript-update';
export const PREVIEW_EVENT_INJECTION_NOTICE = 'btype://injection-notice';
export const PREVIEW_EVENT_CONFIG_UPDATED = 'btype://config-updated';
export const PREVIEW_EVENT_OVERLAY_LIFECYCLE = 'btype://overlay-lifecycle';
export const PREVIEW_EVENT_SHORTCUT_STATUS = 'btype://shortcut-status';
export const PREVIEW_EVENT_SHORTCUT_TEST_EVENT = 'btype://shortcut-test-event';
export const PREVIEW_EVENT_UPDATE_PROGRESS = 'btype://update-progress';

export type PreviewEventMap = {
  [PREVIEW_EVENT_STATE_CHANGED]: PipelineState;
  [PREVIEW_EVENT_TRANSCRIPT_UPDATE]: TranscriptDelta;
  [PREVIEW_EVENT_INJECTION_NOTICE]: InjectionNotice;
  [PREVIEW_EVENT_CONFIG_UPDATED]: AppConfig;
  [PREVIEW_EVENT_OVERLAY_LIFECYCLE]: OverlayLifecycleEvent;
  [PREVIEW_EVENT_SHORTCUT_STATUS]: ShortcutStatus;
  [PREVIEW_EVENT_SHORTCUT_TEST_EVENT]: ShortcutTestEvent;
  [PREVIEW_EVENT_UPDATE_PROGRESS]: UpdateProgress;
};

type PreviewListeners = {
  [K in keyof PreviewEventMap]: Set<(payload: PreviewEventMap[K]) => void>;
};

const PREVIEW_CONFIG_KEY = 'vtot.preview.config.v1';
const PREVIEW_AUTOSTART_KEY = 'vtot.preview.autostart.v1';

const ZWNJ = '\u200C';

const FA_PREFIX_STOPWORDS = new Set([
  'و',
  'یا',
  'که',
  'در',
  'به',
  'از',
  'با',
  'را',
  'تا',
  'هم',
]);

const FA_SUFFIXES = new Set([
  'ها',
  'های',
  'هایی',
  'هایم',
  'هایت',
  'هایش',
  'هایمان',
  'هایتان',
  'هایشان',
  'تر',
  'ترین',
]);

const FA_ENCLITICS = new Set([
  'ام',
  'ای',
  'ایم',
  'اید',
  'اند',
  'اش',
  'ات',
  'اشان',
]);

const NON_SILENT_HE = new Set([
  'ماه',
  'راه',
  'شاه',
  'کوه',
  'ده',
  'به',
  'نه',
  'چاه',
  'گاه',
  'آگاه',
  'گناه',
  'پناه',
  'سیاه',
  'کوتاه',
  'نگاه',
  'گروه',
  'همراه',
  'اشتباه',
]);

const FA_REDUPLICATIONS = new Set([
  'کم',
  'رفته',
  'تک',
  'آرام',
  'یواش',
  'دسته',
  'ذره',
  'دانه',
  'گام',
  'قدم',
  'روز',
  'شب',
]);

const FA_COMPOUND_PAIRS: ReadonlyArray<[string, string]> = [
  ['به', 'طور'],
  ['به', 'صورت'],
  ['به', 'ویژه'],
  ['به', 'خوبی'],
  ['به', 'سادگی'],
  ['به', 'راحتی'],
  ['به', 'سرعت'],
  ['به', 'شدت'],
  ['به', 'تازگی'],
  ['به', 'روزرسانی'],
  ['هیچ', 'کس'],
  ['هیچ', 'چیز'],
  ['هیچ', 'وقت'],
  ['هیچ', 'کدام'],
  ['نرم', 'افزار'],
  ['سخت', 'افزار'],
  ['برنامه', 'نویسی'],
  ['وب', 'سایت'],
  ['پیش', 'فرض'],
  ['هم', 'زمان'],
  ['درون', 'مرزی'],
  ['قفل', 'آزاد'],
  ['این', 'گونه'],
  ['همین', 'طور'],
];

const EN_CONTRACTIONS: Readonly<Record<string, string>> = {
  dont: "don't",
  cant: "can't",
  wont: "won't",
  didnt: "didn't",
  doesnt: "doesn't",
  isnt: "isn't",
  arent: "aren't",
  wasnt: "wasn't",
  werent: "weren't",
  hasnt: "hasn't",
  havent: "haven't",
  hadnt: "hadn't",
  wouldnt: "wouldn't",
  couldnt: "couldn't",
  shouldnt: "shouldn't",
  im: "I'm",
  ive: "I've",
  youre: "you're",
  youve: "you've",
  youll: "you'll",
  theyre: "they're",
  theyve: "they've",
  theyll: "they'll",
  thats: "that's",
  whats: "what's",
  whos: "who's",
  heres: "here's",
  theres: "there's",
  lets: "let's",
};

const TECH_VOCAB: Readonly<Record<string, string>> = {
  github: 'GitHub',
  gitlab: 'GitLab',
  typescript: 'TypeScript',
  javascript: 'JavaScript',
  webgl: 'WebGL',
  webgl2: 'WebGL2',
  sqlite: 'SQLite',
  postgresql: 'PostgreSQL',
  postgres: 'PostgreSQL',
  api: 'API',
  apis: 'APIs',
  json: 'JSON',
  yaml: 'YAML',
  toml: 'TOML',
  rust: 'Rust',
  linux: 'Linux',
  wayland: 'Wayland',
  tauri: 'Tauri',
  react: 'React',
  python: 'Python',
  docker: 'Docker',
  kubernetes: 'Kubernetes',
  vscode: 'VS Code',
  macos: 'macOS',
  iphone: 'iPhone',
  ipad: 'iPad',
  html: 'HTML',
  css: 'CSS',
  sql: 'SQL',
  cli: 'CLI',
  ui: 'UI',
  ux: 'UX',
  sdk: 'SDK',
  http: 'HTTP',
  https: 'HTTPS',
  url: 'URL',
  cpu: 'CPU',
  gpu: 'GPU',
  ram: 'RAM',
  chatgpt: 'ChatGPT',
  openai: 'OpenAI',
};

const FA_INTERROGATIVES = new Set([
  'آیا',
  'چرا',
  'چطور',
  'چگونه',
  'کجا',
  'کدام',
  'چند',
  'مگر',
  'مگه',
  'چیست',
  'کیست',
]);

const EN_INTERROGATIVES = new Set([
  'what',
  'why',
  'how',
  'when',
  'where',
  'who',
  'which',
  'do',
  'does',
  'did',
  'can',
  'could',
  'would',
  'should',
  'is',
  'are',
  'will',
  'dont',
  "don't",
  'cant',
  "can't",
]);

function isPersianChar(ch: string): boolean {
  const code = ch.charCodeAt(0);
  return (
    (code >= 0x0621 && code <= 0x063a) ||
    (code >= 0x0641 && code <= 0x064a) ||
    code === 0x067e ||
    code === 0x0686 ||
    code === 0x0698 ||
    code === 0x06a9 ||
    code === 0x06af ||
    code === 0x06c0 ||
    code === 0x06cc
  );
}

function hasPersianText(s: string): boolean {
  for (let i = 0; i < s.length; i++) {
    if (isPersianChar(s.charAt(i))) return true;
  }
  return false;
}

function canonicalizePreviewChars(input: string, policy: DigitPolicy): string {
  let out = input
    .replace(/[\u064A\u0649]/g, '\u06CC')
    .replace(/\u0643/g, '\u06A9')
    .replace(/[\u0640\u200B\uFEFF]/g, '')
    .replace(/\u00A0/g, ' ');
  if (policy === 'ascii_digits') {
    out = out
      .replace(/[\u06F0-\u06F9]/g, (c) => String(c.charCodeAt(0) - 0x06f0))
      .replace(/[\u0660-\u0669]/g, (c) => String(c.charCodeAt(0) - 0x0660));
  } else if (policy === 'persian_digits') {
    out = out
      .replace(/[0-9]/g, (c) =>
        String.fromCharCode(0x06f0 + Number.parseInt(c, 10)),
      )
      .replace(/[\u0660-\u0669]/g, (c) =>
        String.fromCharCode(0x06f0 + (c.charCodeAt(0) - 0x0660)),
      );
  } else {
    out = out.replace(/[\u0660-\u0669]/g, (c) =>
      String.fromCharCode(0x06f0 + (c.charCodeAt(0) - 0x0660)),
    );
  }
  return out.replace(/\u200C+/g, ZWNJ);
}

const PREVIEW_EN_FILLERS = new Set(['um', 'uh', 'umm', 'uhh', 'erm', 'hmm']);
// Explicitly excludes ambiguous Persian words like "هوم" and "اوم"
const PREVIEW_FA_FILLERS = new Set([
  'اممم',
  'امم',
  'آممم',
  'آمم',
  'اومم',
  'آآآ',
  'ااا',
]);

function isPreviewAlphabeticWord(tok: string): boolean {
  let hasLetter = false;
  for (let i = 0; i < tok.length; i++) {
    const ch = tok.charAt(i);
    const code = ch.charCodeAt(0);
    if (
      (code >= 0x30 && code <= 0x39) ||
      (code >= 0x06f0 && code <= 0x06f9) ||
      (code >= 0x0660 && code <= 0x0669)
    ) {
      return false;
    }
    if (
      isPersianChar(ch) ||
      (code >= 0x41 && code <= 0x5a) ||
      (code >= 0x61 && code <= 0x7a)
    ) {
      hasLetter = true;
    }
  }
  return hasLetter;
}

function isReplacementBoundaryChar(ch: string): boolean {
  return (
    /\s/.test(ch) ||
    '،؛؟.,;?!:…—)]}»([«"/•'.includes(ch)
  );
}

function applyPreviewCustomReplacements(
  text: string,
  rules: ReadonlyArray<{ from: string; to: string }>,
): string {
  let current = text;
  for (const rule of rules) {
    const needle = canonicalizePreviewChars(rule.from.trim(), 'preserve_model');
    const replacement = rule.to.trim();
    if (!needle || !replacement) continue;

    const needleLower = needle.toLowerCase();
    const replacementLower = replacement.toLowerCase();

    // Precompute all offsets where `needleLower` occurs inside a longer `replacementLower`
    // so rules like "با سلام" -> "با سلام و احترام" are strictly idempotent.
    const selfOffsets: number[] = [];
    if (replacementLower !== needleLower) {
      let searchFrom = 0;
      while (searchFrom <= replacementLower.length - needleLower.length) {
        const found = replacementLower.indexOf(needleLower, searchFrom);
        if (found === -1) break;
        selfOffsets.push(found);
        searchFrom = found + 1;
      }
    }

    let out = '';
    let i = 0;
    let changed = false;
    while (i < current.length) {
      const atStart = i === 0 || isReplacementBoundaryChar(current.charAt(i - 1));
      if (atStart && i + needle.length <= current.length) {
        const end = i + needle.length;
        const atEnd =
          end === current.length || isReplacementBoundaryChar(current.charAt(end));
        if (
          atEnd &&
          current.slice(i, end).toLowerCase() === needleLower
        ) {
          let alreadyExpanded = false;
          for (const offset of selfOffsets) {
            const repStart = i - offset;
            const repEnd = repStart + replacement.length;
            if (repStart < 0 || repEnd > current.length) continue;
            const repStartOk =
              repStart === 0 ||
              isReplacementBoundaryChar(current.charAt(repStart - 1));
            const repEndOk =
              repEnd === current.length ||
              isReplacementBoundaryChar(current.charAt(repEnd));
            if (
              repStartOk &&
              repEndOk &&
              current.slice(repStart, repEnd).toLowerCase() === replacementLower
            ) {
              alreadyExpanded = true;
              break;
            }
          }
          if (!alreadyExpanded) {
            out += replacement;
            i = end;
            changed = true;
            continue;
          }
        }
      }
      out += current.charAt(i);
      i += 1;
    }
    if (changed) {
      current = out;
    }
  }
  return current;
}

function simulatePostproc(raw: string, cfg: SttConfig): PostProcPreviewResult {
  const isCode = cfg.writingStyle === 'code';
  const effectiveDigits: DigitPolicy = isCode
    ? 'ascii_digits'
    : cfg.digitPolicy;
  const effectivePersianCompounds = cfg.persianCompoundsEnabled && !isCode;
  const effectivePersianPunct = cfg.persianPunctuationEnabled && !isCode;
  const effectiveAutoCapitalize = cfg.autoCapitalizeEnabled && !isCode;
  const effectiveEnglishContractions =
    cfg.englishContractionsEnabled && !isCode;
  // Honors explicit `autoEndPunctuation` in Casual (only Code mode forces it off)
  const effectiveAutoEndPunctuation = cfg.autoEndPunctuation && !isCode;
  const effectiveRemoveFillerWords = cfg.removeFillerWords && !isCode;

  const canonical = canonicalizePreviewChars(raw, effectiveDigits);
  let tokens = canonical.split(/[ \t]+/).filter(Boolean);
  const appliedCommands: string[] = [];

  if (effectiveRemoveFillerWords) {
    const cleaned: string[] = [];
    for (const tok of tokens) {
      const prev = cleaned[cleaned.length - 1];
      const prevIsEscape =
        prev === 'کلمه' || prev?.toLowerCase() === 'literal';
      const stem = tok.replace(/[,،]+$/, '');
      const stemLc = stem.toLowerCase();
      if (
        !prevIsEscape &&
        stem.length > 0 &&
        (PREVIEW_EN_FILLERS.has(stemLc) || PREVIEW_FA_FILLERS.has(stem))
      ) {
        continue;
      }
      const prevPrev = cleaned[cleaned.length - 2];
      const prevWasEscaped =
        prevPrev === 'کلمه' || prevPrev?.toLowerCase() === 'literal';
      if (
        !prevWasEscaped &&
        prev &&
        isPreviewAlphabeticWord(tok) &&
        prev.toLowerCase() === tok.toLowerCase() &&
        !FA_REDUPLICATIONS.has(tok)
      ) {
        continue;
      }
      cleaned.push(tok);
    }
    tokens = cleaned;
  }

  if (cfg.voiceCommandsEnabled) {
    const nextTokens: string[] = [];
    for (let i = 0; i < tokens.length; ) {
      const cur = tokens[i];
      if (!cur) break;
      const nxt = tokens[i + 1];
      const curLc = cur.toLowerCase();
      const nxtLc = nxt?.toLowerCase();

      if ((cur === 'کلمه' || curLc === 'literal') && nxt) {
        nextTokens.push(nxt);
        i += 2;
        continue;
      }

      let two: string | null = null;
      if (nxt) {
        if ((cur === 'علامت' && (nxt === 'سوال' || nxt === 'سؤال')) || (curLc === 'question' && nxtLc === 'mark')) {
          two = cur === 'علامت' ? '؟' : '?';
        } else if ((cur === 'علامت' && nxt === 'تعجب') || (curLc === 'exclamation' && (nxtLc === 'mark' || nxtLc === 'point'))) {
          two = '!';
        } else if (cur === 'دو' && nxt === 'نقطه') {
          two = ':';
        } else if (cur === 'نقطه' && nxt === 'ویرگول') {
          two = '؛';
        } else if (cur === 'سه' && nxt === 'نقطه') {
          two = '…';
        } else if ((cur === 'خط' && nxt === 'تیره') || (curLc === 'em' && nxtLc === 'dash')) {
          two = '—';
        } else if ((cur === 'خط' && nxt === 'جدید') || (cur === 'سر' && nxt === 'خط') || (curLc === 'new' && nxtLc === 'line')) {
          two = '\n';
        } else if ((cur === 'پاراگراف' && nxt === 'جدید') || (curLc === 'new' && nxtLc === 'paragraph')) {
          two = '\n\n';
        } else if (
          (cur === 'مورد' && nxt === 'جدید') ||
          (cur === 'آیتم' && nxt === 'جدید') ||
          (cur === 'بولت' && nxt === 'پوینت') ||
          (curLc === 'bullet' && nxtLc === 'point') ||
          (curLc === 'new' && nxtLc === 'bullet')
        ) {
          two = '\n• ';
        } else if (curLc === 'tab' && nxtLc === 'key') {
          two = '\t';
        } else if ((cur === 'پرانتز' && nxt === 'باز') || (curLc === 'open' && (nxtLc === 'paren' || nxtLc === 'parenthesis'))) {
          two = '(';
        } else if ((cur === 'پرانتز' && nxt === 'بسته') || (curLc === 'close' && (nxtLc === 'paren' || nxtLc === 'parenthesis'))) {
          two = ')';
        } else if ((cur === 'گیومه' && nxt === 'باز') || (cur === 'باز' && nxt === 'گیومه') || (curLc === 'open' && nxtLc === 'guillemet')) {
          two = '«';
        } else if ((cur === 'گیومه' && nxt === 'بسته') || (cur === 'بسته' && nxt === 'گیومه') || (curLc === 'close' && nxtLc === 'guillemet')) {
          two = '»';
        } else if ((cur === 'براکت' && nxt === 'باز') || (curLc === 'open' && nxtLc === 'bracket')) {
          two = '[';
        } else if ((cur === 'براکت' && nxt === 'بسته') || (curLc === 'close' && nxtLc === 'bracket')) {
          two = ']';
        } else if ((cur === 'نقل' && nxt === 'قول') || ((curLc === 'open' || curLc === 'close') && nxtLc === 'quote')) {
          two = '"';
        } else if (curLc === 'full' && nxtLc === 'stop') {
          two = '.';
        } else if ((cur === 'ات' && nxt === 'ساین') || (curLc === 'at' && nxtLc === 'sign')) {
          two = '@';
        }
      }
      if (two !== null) {
        appliedCommands.push(`${cur} ${nxt} -> ${two}`);
        nextTokens.push(two);
        i += 2;
        continue;
      }

      let one: string | null = null;
      if (cur === 'نقطه' || curLc === 'period') one = '.';
      else if (cur === 'ویرگول' || cur === 'کاما') one = '،';
      else if (cur === 'سمیکالن') one = '؛';
      else if (curLc === 'comma') one = ',';
      else if (curLc === 'colon') one = ':';
      else if (curLc === 'semicolon') one = ';';
      else if (curLc === 'ellipsis') one = '…';
      else if (curLc === 'dash') one = '—';
      else if (cur === 'اسلش' || curLc === 'slash') one = '/';
      else if (cur === 'هشتگ' || curLc === 'hashtag') one = '#';

      if (one !== null) {
        appliedCommands.push(`${cur} -> ${one}`);
        nextTokens.push(one);
        i += 1;
        continue;
      }

      nextTokens.push(cur);
      i += 1;
    }
    tokens = nextTokens;
  }

  if (cfg.zwnjEnabled) {
    const zTokens: string[] = [];
    for (let i = 0; i < tokens.length; ) {
      const cur = tokens[i];
      if (!cur) break;
      const nxt = tokens[i + 1];

      if (
        (cur === 'می' || cur === 'نمی') &&
        nxt &&
        isPersianChar(nxt.charAt(0)) &&
        !FA_PREFIX_STOPWORDS.has(nxt)
      ) {
        zTokens.push(`${cur}${ZWNJ}${nxt}`);
        i += 2;
        continue;
      }

      if (effectivePersianCompounds && nxt) {
        if (
          cur === 'بی' &&
          isPersianChar(nxt.charAt(0)) &&
          !FA_PREFIX_STOPWORDS.has(nxt)
        ) {
          zTokens.push(`${cur}${ZWNJ}${nxt}`);
          i += 2;
          continue;
        }
        const matchedCompound = FA_COMPOUND_PAIRS.some(
          ([a, b]) => a === cur && b === nxt,
        );
        if (matchedCompound) {
          zTokens.push(`${cur}${ZWNJ}${nxt}`);
          i += 2;
          continue;
        }
      }

      const prev = zTokens[zTokens.length - 1];
      if (prev && isPersianChar(prev.charAt(prev.length - 1))) {
        const attachSuffix =
          !FA_PREFIX_STOPWORDS.has(prev) && FA_SUFFIXES.has(cur);
        const endsSilentHe =
          prev.endsWith('ه') &&
          !NON_SILENT_HE.has(prev) &&
          !prev.endsWith('گاه') &&
          !prev.endsWith('شاه');
        const attachEnclitic = endsSilentHe && FA_ENCLITICS.has(cur);
        const attachAst =
          endsSilentHe && cfg.zwnjAstAfterHe && cur === 'است';
        if (attachSuffix || attachEnclitic || attachAst) {
          zTokens[zTokens.length - 1] = `${prev}${ZWNJ}${cur}`;
          i += 1;
          continue;
        }
      }

      zTokens.push(cur);
      i += 1;
    }
    tokens = zTokens;
  }

  tokens = tokens.map((tok) => {
    const lc = tok.toLowerCase();
    if (effectiveEnglishContractions && EN_CONTRACTIONS[lc]) {
      return EN_CONTRACTIONS[lc];
    }
    if (cfg.techVocabularyEnabled && TECH_VOCAB[lc]) {
      return TECH_VOCAB[lc];
    }
    return tok;
  });

  if (isCode) {
    tokens = tokens.map((tok) =>
      tok.replace(/،/g, ',').replace(/؛/g, ';').replace(/؟/g, '?'),
    );
  } else if (effectivePersianPunct) {
    tokens = tokens.map((tok, idx) => {
      const prev = tokens[idx - 1] ?? '';
      if (!hasPersianText(prev)) return tok;
      if (tok === ',') return '،';
      if (tok === ';') return '؛';
      if (tok === '?') return '؟';
      return tok;
    });
  }

  if (effectiveAutoCapitalize) {
    let sentenceStart = true;
    tokens = tokens.map((tok) => {
      if (tok === '\n' || tok === '\n\n' || tok === '\n• ') {
        sentenceStart = true;
        return tok;
      }
      if (tok === '.' || tok === '!' || tok === '?' || tok === '؟' || tok === '…') {
        sentenceStart = true;
        return tok;
      }
      let out = tok;
      if (out === 'i') {
        out = 'I';
      } else if (
        sentenceStart &&
        /^[a-z]/.test(out) &&
        !out.includes('://') &&
        !out.includes('@') &&
        !/[A-Z]/.test(out.slice(1))
      ) {
        out = out.charAt(0).toUpperCase() + out.slice(1);
      }
      if (/[A-Za-z\u0621-\u06CC0-9]/.test(out)) {
        sentenceStart = /[.!?؟…]$/.test(out);
      }
      return out;
    });
  }

  let formatted = '';
  let afterNewline = true;
  let afterOpen = false;
  for (const tok of tokens) {
    if (tok === '\n' || tok === '\n\n' || tok === '\n• ' || tok === '\t') {
      formatted += tok;
      afterNewline = true;
      afterOpen = false;
      continue;
    }
    if (/^[،؛؟.,;?!:)\]}»]$/.test(tok)) {
      formatted += tok;
      afterNewline = false;
      afterOpen = false;
      continue;
    }
    if (formatted.length > 0 && !afterNewline && !afterOpen) {
      formatted += ' ';
    }
    formatted += tok;
    afterNewline = false;
    afterOpen = tok === '(' || tok === '[' || tok === '«';
  }

  if (effectiveAutoEndPunctuation) {
    const trimmed = formatted.trimEnd();
    if (trimmed.length > 0 && !/[.!?؟…:;؛\n»)\]"—/•\t]$/.test(trimmed)) {
      const lastBreak = Math.max(
        trimmed.lastIndexOf('\n'),
        trimmed.lastIndexOf('.'),
        trimmed.lastIndexOf('!'),
        trimmed.lastIndexOf('?'),
        trimmed.lastIndexOf('؟'),
        trimmed.lastIndexOf('…'),
      );
      const sentence = trimmed
        .slice(lastBreak + 1)
        .trim()
        .replace(/^•\s*/, '');
      const words = sentence.split(/\s+/).filter(Boolean);
      if (words.length >= 2) {
        const isPersian = hasPersianText(sentence);
        const firstWord = words[0]?.toLowerCase() ?? '';
        const isQuestion = isPersian
          ? FA_INTERROGATIVES.has(words[0] ?? '')
          : EN_INTERROGATIVES.has(firstWord);
        formatted = `${trimmed}${isQuestion ? (isPersian ? '؟' : '?') : '.'}`;
      }
    }
  }

  formatted = applyPreviewCustomReplacements(formatted, cfg.customReplacements);

  return { raw, formatted, appliedCommands };
}

export class BrowserPreviewRuntime {
  public config: AppConfig;
  public state: PipelineState = 'idle';
  public micTestActive = false;
  public overlayDragUnlocked = false;
  public models: ModelInfo[] = [
    {
      id: 'tinyasr-fa-tzf7',
      name: 'Zapformer Persian (fa.tzf.gz)',
      backend: 'tinyasr',
      path: '~/.local/share/vtot/models/fa.tzf.gz',
      languages: ['fa'],
      diskSizeBytes: 36_840_000,
      estimatedRamMb: 46,
      loaded: true,
    },
    {
      id: 'tinyasr-en-tzf7',
      name: 'Zapformer English (en.tzf.gz)',
      backend: 'tinyasr',
      path: '~/.local/share/vtot/models/en.tzf.gz',
      languages: ['en'],
      diskSizeBytes: 34_120_000,
      estimatedRamMb: 42,
      loaded: false,
    },
    {
      id: 'mock-bilingual',
      name: 'Mock Streaming Engine (Dev)',
      backend: 'mock',
      path: null,
      languages: ['fa', 'en'],
      diskSizeBytes: 0,
      estimatedRamMb: 2,
      loaded: false,
    },
  ];

  public audioDevices: AudioDeviceInfo[] = [
    {
      id: 'default-usb-mic',
      name: 'Studio Condenser USB Microphone',
      isDefault: true,
      defaultSampleRateHz: 48000,
      channels: 1,
    },
    {
      id: 'builtin-array',
      name: 'Built-in Digital Mic Array',
      isDefault: false,
      defaultSampleRateHz: 48000,
      channels: 2,
    },
    {
      id: 'bt-hfp-headset',
      name: 'Bluetooth Hands-Free (HFP 16 kHz)',
      isDefault: false,
      defaultSampleRateHz: 16000,
      channels: 1,
    },
  ];

  public history: HistoryItem[] = [];
  private deletedHistory = new Map<string, HistoryItem>();

  private telemetryCallbacks = new Set<(frame: AudioTelemetry) => void>();
  private telemetryTimer: number | null = null;
  private transcriptTimer: number | null = null;
  private sessionCounter = 0;
  private sessionStartMs = 0;
  private activeSessionId = 'preview-0';
  private simPhase = 0;

  private readonly listeners: PreviewListeners = {
    [PREVIEW_EVENT_STATE_CHANGED]: new Set(),
    [PREVIEW_EVENT_TRANSCRIPT_UPDATE]: new Set(),
    [PREVIEW_EVENT_INJECTION_NOTICE]: new Set(),
    [PREVIEW_EVENT_CONFIG_UPDATED]: new Set(),
    [PREVIEW_EVENT_OVERLAY_LIFECYCLE]: new Set(),
    [PREVIEW_EVENT_SHORTCUT_STATUS]: new Set(),
    [PREVIEW_EVENT_SHORTCUT_TEST_EVENT]: new Set(),
    [PREVIEW_EVENT_UPDATE_PROGRESS]: new Set(),
  };
  private shortcutCapturePaused = false;
  private shortcutTestActive = false;
  private previewTestKeyDown: ((e: KeyboardEvent) => void) | null = null;
  private previewTestKeyUp: ((e: KeyboardEvent) => void) | null = null;
  private previewPttStartMs: number | null = null;

  constructor() {
    this.config = this.loadConfig();
    this.seedHistory();
  }

  private loadConfig(): AppConfig {
    try {
      const raw = window.localStorage.getItem(PREVIEW_CONFIG_KEY);
      if (raw) {
        const parsed = JSON.parse(raw) as AppConfigPatch;
        return mergeAppConfig(DEFAULT_APP_CONFIG, parsed);
      }
    } catch {
      // Ignore storage access errors in restricted previews
    }
    return mergeAppConfig(DEFAULT_APP_CONFIG, {});
  }

  private persistConfig(): void {
    try {
      window.localStorage.setItem(
        PREVIEW_CONFIG_KEY,
        JSON.stringify(this.config),
      );
    } catch {
      // Ignore storage access errors
    }
  }

  private seedHistory(): void {
    const now = Date.now();
    const hour = 3_600_000;
    const day = 86_400_000;
    const samples: Array<Omit<HistoryItem, 'searchFolded' | 'wordCount'>> = [
      {
        id: '0194f000-0001-7000-8000-000000000001',
        createdAtMs: now - 14 * 60_000,
        durationMs: 6400,
        language: 'mixed',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'clipboard_safe',
        rawText:
          'تست WebGL2 خیلی خوب کار می کند و متن فارسی بدون مشکل تایپ می شود.',
        formattedText:
          'تست WebGL2 خیلی خوب کار می‌کند و متن فارسی بدون مشکل تایپ می‌شود.',
      },
      {
        id: '0194f000-0002-7000-8000-000000000002',
        createdAtMs: now - 2 * hour,
        durationMs: 4200,
        language: 'en',
        modelId: 'tinyasr-en-tzf7',
        injectionMode: 'auto_type',
        rawText: 'Ship the two pass metaball shader with premultiplied alpha.',
        formattedText:
          'Ship the two-pass metaball shader with premultiplied alpha.',
      },
      {
        id: '0194f000-0003-7000-8000-000000000003',
        createdAtMs: now - day - 3 * hour,
        durationMs: 9100,
        language: 'fa',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'clipboard_safe',
        rawText:
          'سلام، یادداشت جلسه امروز درباره معماری صوتی آفلاین و کاهش مصرف حافظه است.',
        formattedText:
          'سلام، یادداشت جلسه امروز درباره معماری صوتی آفلاین و کاهش مصرف حافظه است.',
      },
      {
        id: '0194f000-0004-7000-8000-000000000004',
        createdAtMs: now - 4 * day,
        durationMs: 5300,
        language: 'mixed',
        modelId: 'tinyasr-fa-tzf7',
        injectionMode: 'overlay_only',
        rawText:
          'در Rust از ringbuf برای انتقال قفل آزاد صدا استفاده می کنیم.',
        formattedText:
          'در Rust از ringbuf برای انتقال قفل‌آزاد صدا استفاده می‌کنیم.',
      },
    ];

    this.history = samples.map((s) => ({
      ...s,
      searchFolded: foldPersianSearch(s.formattedText),
      wordCount: s.formattedText.trim().split(/\s+/).filter(Boolean).length,
    }));
  }

  public emit<K extends keyof PreviewEventMap>(
    event: K,
    payload: PreviewEventMap[K],
  ): void {
    this.listeners[event].forEach((cb) => cb(payload));
  }

  public on<K extends keyof PreviewEventMap>(
    event: K,
    cb: (payload: PreviewEventMap[K]) => void,
  ): UnlistenFn {
    this.listeners[event].add(cb);
    return () => {
      this.listeners[event].delete(cb);
    };
  }

  public subscribeTelemetry(cb: (frame: AudioTelemetry) => void): () => void {
    this.telemetryCallbacks.add(cb);
    this.ensureTelemetryLoop();
    return () => {
      this.telemetryCallbacks.delete(cb);
      if (this.telemetryCallbacks.size === 0 && this.telemetryTimer !== null) {
        window.clearInterval(this.telemetryTimer);
        this.telemetryTimer = null;
      }
    };
  }

  private ensureTelemetryLoop(): void {
    if (this.telemetryTimer !== null) return;
    this.telemetryTimer = window.setInterval(() => {
      if (this.telemetryCallbacks.size === 0) return;
      const active =
        this.micTestActive ||
        this.state === 'listening' ||
        this.state === 'speaking' ||
        this.state === 'processing';
      if (!active) return;

      this.simPhase += 0.01667;
      const t = this.simPhase;
      const isSpeaking = this.state === 'speaking' || this.micTestActive;
      const syllable = Math.max(0, Math.sin(t * 7.2) * Math.sin(t * 2.3 + 0.6));
      const transient = Math.pow(
        Math.max(0, Math.sin(t * 15.5) * Math.cos(t * 4.1)),
        6,
      );

      const rms = isSpeaking
        ? Math.min(0.95, 0.16 + 0.52 * syllable + 0.24 * transient)
        : this.state === 'processing'
          ? 0.06
          : 0.03 + 0.02 * Math.sin(t * 2.5);
      const low = isSpeaking ? Math.min(0.95, 0.18 + 0.58 * syllable) : 0.02;
      const mid = isSpeaking
        ? Math.min(
            0.95,
            0.14 + 0.62 * Math.abs(Math.sin(t * 5.8 + 1.0)) * syllable,
          )
        : 0.02;
      const high = isSpeaking
        ? Math.min(0.95, 0.08 + 0.45 * transient + 0.25 * syllable)
        : 0.01;

      const selectedDev =
        this.audioDevices.find((d) => d.id === this.config.audio.deviceId) ??
        this.audioDevices[0];
      const rnnoiseActive =
        this.config.audio.rnnoiseEnabled &&
        (selectedDev?.defaultSampleRateHz ?? 48000) >= 24000;

      const frame: AudioTelemetry = {
        timestampMs: Date.now(),
        rms,
        low,
        mid,
        high,
        vadActive: isSpeaking && rms > 0.14,
        clipped: rms > 0.92,
        rnnoiseActive,
        state: this.state,
        latencyMs: this.state === 'speaking' ? 148 : 0,
      };
      this.telemetryCallbacks.forEach((cb) => cb(frame));
    }, 16);
  }

  public startDictation(): void {
    if (this.state === 'listening' || this.state === 'speaking') return;
    this.sessionCounter += 1;
    this.activeSessionId = `preview-${this.sessionCounter}`;
    this.sessionStartMs = Date.now();
    this.setState('listening');
    this.emit(PREVIEW_EVENT_OVERLAY_LIFECYCLE, { action: 'appear' });

    const lang = this.config.stt.languageMode;
    const steps: Array<{
      committed: string;
      delta: string | null;
      open: string;
      tail: string;
      detected: string;
      latency: number;
    }> =
      lang === 'en'
        ? [
            {
              committed: '',
              delta: null,
              open: 'Streaming offline',
              tail: 'voice to text',
              detected: 'en',
              latency: 132,
            },
            {
              committed: 'Streaming offline',
              delta: 'Streaming offline',
              open: 'voice to text',
              tail: 'with liquid',
              detected: 'en',
              latency: 148,
            },
            {
              committed: 'Streaming offline voice to text',
              delta: ' voice to text',
              open: 'with liquid crimson',
              tail: 'precision.',
              detected: 'en',
              latency: 141,
            },
          ]
        : [
            {
              committed: '',
              delta: null,
              open: 'تست WebGL2',
              tail: 'خیلی خوب',
              detected: 'fa',
              latency: 138,
            },
            {
              committed: 'تست WebGL2',
              delta: 'تست WebGL2',
              open: 'خیلی خوب کار',
              tail: 'می‌کند',
              detected: 'fa',
              latency: 152,
            },
            {
              committed: 'تست WebGL2 خیلی خوب',
              delta: ' خیلی خوب',
              open: 'کار می‌کند و',
              tail: 'دقیق است.',
              detected: 'fa',
              latency: 144,
            },
          ];

    let stepIdx = 0;
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
    }
    this.transcriptTimer = window.setInterval(() => {
      if (this.state !== 'listening' && this.state !== 'speaking') {
        if (this.transcriptTimer !== null) {
          window.clearInterval(this.transcriptTimer);
          this.transcriptTimer = null;
        }
        return;
      }
      if (this.state === 'listening') {
        this.setState('speaking');
      }
      const step = steps[stepIdx];
      if (!step) return;
      this.emit(PREVIEW_EVENT_TRANSCRIPT_UPDATE, {
        sessionId: this.activeSessionId,
        utteranceId: 1,
        committedDelta: step.delta,
        fullCommitted: step.committed,
        draftOpen: step.open,
        draftTail: step.tail,
        detectedLanguage: step.detected,
        isReplace: false,
        latencyMs: step.latency,
      });
      stepIdx = (stepIdx + 1) % steps.length;
    }, 950);
  }

  public stopDictation(): void {
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
      this.transcriptTimer = null;
    }
    if (this.state === 'idle') return;
    this.setState('processing');
    const lang = this.config.stt.languageMode;
    const finalText =
      lang === 'en'
        ? 'Streaming offline voice to text with liquid crimson precision.'
        : 'تست WebGL2 خیلی خوب کار می‌کند و دقیق است.';

    window.setTimeout(() => {
      this.emit(PREVIEW_EVENT_TRANSCRIPT_UPDATE, {
        sessionId: this.activeSessionId,
        utteranceId: 1,
        committedDelta: null,
        fullCommitted: finalText,
        draftOpen: '',
        draftTail: '',
        detectedLanguage: lang === 'en' ? 'en' : 'fa',
        isReplace: true,
        latencyMs: 136,
      });
      if (this.config.history.saveHistory) {
        this.saveHistory({
          durationMs: Math.max(1200, Date.now() - this.sessionStartMs),
          language: lang === 'en' ? 'en' : 'mixed',
          modelId: this.config.stt.activeModelId,
          injectionMode: this.config.injection.mode,
          rawText: finalText,
          formattedText: finalText,
        });
      }
      this.setState('idle');
      this.emit(PREVIEW_EVENT_OVERLAY_LIFECYCLE, { action: 'dismiss' });
    }, 420);
  }

  public cancelDictation(): void {
    if (this.transcriptTimer !== null) {
      window.clearInterval(this.transcriptTimer);
      this.transcriptTimer = null;
    }
    this.setState('idle');
    this.emit(PREVIEW_EVENT_OVERLAY_LIFECYCLE, { action: 'dismiss' });
  }

  public setState(next: PipelineState): void {
    this.state = next;
    this.emit(PREVIEW_EVENT_STATE_CHANGED, next);
  }

  public updateConfig(patch: AppConfigPatch): AppConfig {
    this.config = mergeAppConfig(this.config, patch);
    this.persistConfig();
    this.emit(PREVIEW_EVENT_CONFIG_UPDATED, this.config);
    if (patch.shortcuts) {
      this.emit(PREVIEW_EVENT_SHORTCUT_STATUS, this.getShortcutStatus());
    }
    return this.config;
  }

  public saveHistory(input: SaveHistoryInput): HistoryItem {
    const item: HistoryItem = {
      id: `preview-${Date.now()}-${Math.random().toString(36).slice(2, 7)}`,
      createdAtMs: Date.now(),
      durationMs: input.durationMs,
      language: input.language,
      modelId: input.modelId,
      injectionMode: input.injectionMode,
      rawText: input.rawText,
      formattedText: input.formattedText,
      searchFolded: foldPersianSearch(input.formattedText),
      wordCount: input.formattedText.trim().split(/\s+/).filter(Boolean).length,
    };
    this.history = [item, ...this.history];
    return item;
  }

  public deleteHistory(id: string): void {
    const found = this.history.find((h) => h.id === id);
    if (found) {
      this.deletedHistory.set(id, found);
      this.history = this.history.filter((h) => h.id !== id);
    }
  }

  public restoreHistory(id: string): HistoryItem {
    const item = this.deletedHistory.get(id);
    if (!item) {
      throw new Error(`History item ${id} not found for restore`);
    }
    this.deletedHistory.delete(id);
    this.history = [item, ...this.history].sort(
      (a, b) => b.createdAtMs - a.createdAtMs,
    );
    return item;
  }

  public clearHistory(): number {
    const count = this.history.length;
    this.history = [];
    this.deletedHistory.clear();
    return count;
  }

  public resetConfig(): AppConfig {
    this.config = mergeAppConfig(DEFAULT_APP_CONFIG, {});
    this.persistConfig();
    this.emit(PREVIEW_EVENT_CONFIG_UPDATED, this.config);
    return this.config;
  }

  public previewPostproc(
    text: string,
    overrideConfig?: SttConfig,
  ): PostProcPreviewResult {
    return simulatePostproc(text, overrideConfig ?? this.config.stt);
  }

  public getAutostartEnabled(): boolean {
    try {
      return window.localStorage.getItem(PREVIEW_AUTOSTART_KEY) === 'true';
    } catch {
      return false;
    }
  }

  public setAutostartEnabled(enabled: boolean): boolean {
    try {
      window.localStorage.setItem(
        PREVIEW_AUTOSTART_KEY,
        enabled ? 'true' : 'false',
      );
    } catch {
      // Ignore storage access errors in restricted previews
    }
    return enabled;
  }

  public getShortcutStatus(): ShortcutStatus {
    const active =
      this.config.shortcuts.mode === 'push_to_talk'
        ? this.config.shortcuts.pushToTalk || this.config.shortcuts.toggleDictation
        : this.config.shortcuts.toggleDictation;
    return {
      registered: Boolean(active),
      backend: 'linux_evdev',
      activeShortcut: active,
      mode: this.config.shortcuts.mode,
      error: active ? null : 'No shortcut configured',
      remediation: null,
      evdevAccessible: true,
      waylandPortalStatus: 'available',
    };
  }

  public setShortcutCapturePaused(paused: boolean): void {
    this.shortcutCapturePaused = paused;
  }

  public startShortcutTest(): ShortcutStatus {
    this.stopShortcutTest();
    this.shortcutTestActive = true;
    const status = this.getShortcutStatus();

    const matches = (e: KeyboardEvent, target: string): boolean => {
      if (
        target === 'AltRight' ||
        target === 'ControlRight' ||
        target === 'ShiftRight'
      ) {
        return e.code === target;
      }
      const parts = target.split('+');
      const main = parts[parts.length - 1] ?? '';
      const needCtrl = parts.includes('Ctrl');
      const needAlt = parts.includes('Alt');
      const needShift = parts.includes('Shift');
      const needSuper = parts.includes('Super');
      const codeOk =
        e.code === main ||
        e.code === `Key${main}` ||
        e.code === `Digit${main}` ||
        (main === 'Space' && e.code === 'Space');
      return (
        codeOk &&
        e.ctrlKey === needCtrl &&
        e.altKey === needAlt &&
        e.shiftKey === needShift &&
        e.metaKey === needSuper
      );
    };

    this.previewTestKeyDown = (e: KeyboardEvent) => {
      if (!this.shortcutTestActive || this.shortcutCapturePaused) return;
      const cur = this.getShortcutStatus();
      if (!matches(e, cur.activeShortcut)) return;
      e.preventDefault();
      if (cur.mode === 'toggle') {
        this.emit(PREVIEW_EVENT_SHORTCUT_TEST_EVENT, {
          phase: 'verified',
          shortcut: cur.activeShortcut,
          mode: cur.mode,
          backend: cur.backend,
          holdMs: 0,
        });
      } else if (this.previewPttStartMs === null) {
        this.previewPttStartMs = Date.now();
        this.emit(PREVIEW_EVENT_SHORTCUT_TEST_EVENT, {
          phase: 'pressed',
          shortcut: cur.activeShortcut,
          mode: cur.mode,
          backend: cur.backend,
          holdMs: 0,
        });
      }
    };

    this.previewTestKeyUp = () => {
      if (!this.shortcutTestActive || this.previewPttStartMs === null) return;
      const cur = this.getShortcutStatus();
      const holdMs = Date.now() - this.previewPttStartMs;
      this.previewPttStartMs = null;
      this.emit(PREVIEW_EVENT_SHORTCUT_TEST_EVENT, {
        phase: 'verified',
        shortcut: cur.activeShortcut,
        mode: cur.mode,
        backend: cur.backend,
        holdMs,
      });
    };

    window.addEventListener('keydown', this.previewTestKeyDown, true);
    window.addEventListener('keyup', this.previewTestKeyUp, true);
    return status;
  }

  public stopShortcutTest(): void {
    this.shortcutTestActive = false;
    this.previewPttStartMs = null;
    if (this.previewTestKeyDown) {
      window.removeEventListener('keydown', this.previewTestKeyDown, true);
      this.previewTestKeyDown = null;
    }
    if (this.previewTestKeyUp) {
      window.removeEventListener('keyup', this.previewTestKeyUp, true);
      this.previewTestKeyUp = null;
    }
  }

  public getUpdateStatus(): UpdateInfo | null {
    return null;
  }

  public checkForUpdates(): UpdateInfo {
    return {
      currentVersion: '1.2.0',
      latestVersion: '1.2.0',
      updateAvailable: false,
      releaseName: 'Btype v1.2.0',
      releaseNotes: '',
      releaseUrl: 'https://github.com/AzadiyanDev/Btype/releases/latest',
      publishedAt: null,
      installKind: 'linux_rpm',
      autoInstallSupported: true,
      assetName: null,
      assetUrl: null,
      assetSizeBytes: 0,
      checksumUrl: null,
      checkedAtMs: Date.now(),
    };
  }

  public installUpdate(): string {
    return 'Preview mode — already up to date';
  }
}

let previewSingleton: BrowserPreviewRuntime | null = null;

export function getPreviewRuntime(): BrowserPreviewRuntime {
  if (!previewSingleton) {
    previewSingleton = new BrowserPreviewRuntime();
  }
  return previewSingleton;
}

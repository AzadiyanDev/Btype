import type { CustomReplacement, SttConfig, WritingStyle } from '../shared/types';

/**
 * Curated writing-style presets (Studio-only, kept out of `shared/types.ts` so
 * `overlay.html` never bundles Studio preset tables). Every style specifies all
 * curated fields explicitly for exact 1:1 parity with `src-tauri/src/tray.rs`.
 */
export const WRITING_STYLE_PRESETS: Record<WritingStyle, Partial<SttConfig>> = {
  standard: {
    writingStyle: 'standard',
    zwnjEnabled: true,
    zwnjAstAfterHe: true,
    persianCompoundsEnabled: true,
    persianPunctuationEnabled: true,
    digitPolicy: 'preserve_model',
    autoCapitalizeEnabled: true,
    englishContractionsEnabled: true,
    techVocabularyEnabled: true,
    autoEndPunctuation: false,
    removeFillerWords: false,
  },
  formal: {
    writingStyle: 'formal',
    zwnjEnabled: true,
    zwnjAstAfterHe: true,
    persianCompoundsEnabled: true,
    persianPunctuationEnabled: true,
    digitPolicy: 'preserve_model',
    autoCapitalizeEnabled: true,
    englishContractionsEnabled: true,
    techVocabularyEnabled: true,
    autoEndPunctuation: true,
    removeFillerWords: true,
  },
  casual: {
    writingStyle: 'casual',
    zwnjEnabled: true,
    zwnjAstAfterHe: true,
    persianCompoundsEnabled: true,
    persianPunctuationEnabled: true,
    digitPolicy: 'preserve_model',
    autoCapitalizeEnabled: false,
    englishContractionsEnabled: true,
    techVocabularyEnabled: true,
    autoEndPunctuation: false,
    removeFillerWords: false,
  },
  code: {
    writingStyle: 'code',
    zwnjEnabled: true,
    zwnjAstAfterHe: true,
    persianCompoundsEnabled: false,
    persianPunctuationEnabled: false,
    digitPolicy: 'ascii_digits',
    autoCapitalizeEnabled: false,
    englishContractionsEnabled: false,
    techVocabularyEnabled: true,
    autoEndPunctuation: false,
    removeFillerWords: false,
  },
};

export type ReplacementStarterPackId =
  | 'persianTech'
  | 'persianFormal'
  | 'englishDev';

export const REPLACEMENT_STARTER_PACKS: Record<
  ReplacementStarterPackId,
  readonly CustomReplacement[]
> = {
  persianTech: [
    { from: 'گیت هاب', to: 'GitHub' },
    { from: 'تایپ اسکریپت', to: 'TypeScript' },
    { from: 'جاوا اسکریپت', to: 'JavaScript' },
    { from: 'ری اکت', to: 'React' },
    { from: 'پایتون', to: 'Python' },
    { from: 'داکر', to: 'Docker' },
    { from: 'لینوکس', to: 'Linux' },
    { from: 'ای پی آی', to: 'API' },
    { from: 'وی اس کد', to: 'VS Code' },
    { from: 'چت جی پی تی', to: 'ChatGPT' },
  ],
  persianFormal: [
    { from: 'با سلام', to: 'با سلام و احترام' },
    { from: 'ممنون', to: 'سپاسگزارم' },
    { from: 'لطفا', to: 'لطفاً' },
    { from: 'حتما', to: 'حتماً' },
    { from: 'اصلا', to: 'اصلاً' },
    { from: 'فعلا', to: 'فعلاً' },
    { from: 'معمولا', to: 'معمولاً' },
    { from: 'دقیقا', to: 'دقیقاً' },
    { from: 'تقریبا', to: 'تقریباً' },
    { from: 'واقعا', to: 'واقعاً' },
    { from: 'نهایتا', to: 'نهایتاً' },
  ],
  englishDev: [
    { from: 'pr', to: 'PR' },
    { from: 'lgtm', to: 'LGTM' },
    { from: 'wip', to: 'WIP' },
    { from: 'todo', to: 'TODO' },
    { from: 'fixme', to: 'FIXME' },
    { from: 'k8s', to: 'Kubernetes' },
    { from: 'postgres', to: 'PostgreSQL' },
    { from: 'ts', to: 'TypeScript' },
  ],
};

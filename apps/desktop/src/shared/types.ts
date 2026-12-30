/**
 * Canonical TypeScript DTOs matching `crates/voice-core/src/types.rs`
 * and `apps/desktop/src-tauri/src/config.rs`.
 */

export type PipelineState =
  | 'idle'
  | 'listening'
  | 'speaking'
  | 'processing'
  | 'error';

export type DictationMode = 'toggle' | 'push_to_talk';

export type DictationSource = 'hotkey' | 'tray' | 'studio' | 'cli';

export type OverlayThemeId =
  | 'crimson_liquid'
  | 'obsidian_mercury'
  | 'neon_cyan';

export type OverlaySizePreset = 'compact' | 'standard' | 'large';

export type OverlayAnchor =
  | 'bottom_center'
  | 'top_center'
  | 'bottom_right'
  | 'bottom_left'
  | 'custom';

export type InjectionMode = 'auto_type' | 'clipboard_safe' | 'overlay_only';

export type CommitGranularity =
  | 'auto'
  | 'live_prefix_lock'
  | 'utterance_commit';

export type DigitPolicy =
  | 'preserve_model'
  | 'persian_digits'
  | 'ascii_digits';

export type WritingStyle = 'standard' | 'formal' | 'casual' | 'code';

export type DecodeProfile = 'fastest' | 'balanced' | 'highest_accuracy';

export type LanguageMode = 'fa' | 'en' | 'auto';

export type UiLanguage = 'en' | 'fa';

export type UiTheme = 'dark' | 'light' | 'system';

export type HistoryLanguage = 'fa' | 'en' | 'mixed';

export type HistoryExportFormat = 'txt' | 'md' | 'json';

export interface CustomReplacement {
  from: string;
  to: string;
}

export interface PostProcConfig {
  writingStyle: WritingStyle;
  zwnjEnabled: boolean;
  zwnjAstAfterHe: boolean;
  persianCompoundsEnabled: boolean;
  persianPunctuationEnabled: boolean;
  digitPolicy: DigitPolicy;
  autoCapitalizeEnabled: boolean;
  englishContractionsEnabled: boolean;
  techVocabularyEnabled: boolean;
  autoEndPunctuation: boolean;
  removeFillerWords: boolean;
  voiceCommandsEnabled: boolean;
  customReplacements: CustomReplacement[];
}

export interface PostProcPreviewResult {
  raw: string;
  formatted: string;
  appliedCommands: string[];
}

export interface AudioTelemetry {
  timestampMs: number;
  rms: number;
  low: number;
  mid: number;
  high: number;
  vadActive: boolean;
  clipped: boolean;
  rnnoiseActive: boolean;
  state: PipelineState;
  latencyMs: number;
}

export interface TranscriptDelta {
  sessionId: string;
  utteranceId: number;
  committedDelta: string | null;
  fullCommitted: string;
  draftOpen: string;
  draftTail: string;
  detectedLanguage: string | null;
  isReplace: boolean;
  divergenceDetected?: boolean;
  latencyMs: number;
}

export interface CustomOverlayAnchor {
  monitorId: string;
  xPct: number;
  yPct: number;
}

export interface AudioConfig {
  deviceId: string | null;
  rnnoiseEnabled: boolean;
  vadSensitivity: number;
  vadHangoverMs: number;
  autoStopSilenceMs: number;
  soundCuesEnabled: boolean;
}

export interface SttConfig {
  activeModelId: string;
  languageMode: LanguageMode;
  threads: number;
  decodeProfile: DecodeProfile;
  writingStyle: WritingStyle;
  zwnjEnabled: boolean;
  zwnjAstAfterHe: boolean;
  persianCompoundsEnabled: boolean;
  persianPunctuationEnabled: boolean;
  digitPolicy: DigitPolicy;
  autoCapitalizeEnabled: boolean;
  englishContractionsEnabled: boolean;
  techVocabularyEnabled: boolean;
  autoEndPunctuation: boolean;
  removeFillerWords: boolean;
  voiceCommandsEnabled: boolean;
  customReplacements: CustomReplacement[];
}

export interface OverlayConfig {
  theme: OverlayThemeId;
  sizePreset: OverlaySizePreset;
  anchor: OverlayAnchor;
  customAnchor: CustomOverlayAnchor | null;
  opacity: number;
  reactivity: number;
  showCaption: boolean;
  captionFadeDelayMs: number;
  rendererCompatibilityMode: boolean;
}

export interface ShortcutsConfig {
  toggleDictation: string;
  pushToTalk: string | null;
  mode: DictationMode;
}

export interface InjectionConfig {
  mode: InjectionMode;
  commitGranularity: CommitGranularity;
  forceTerminalPaste: boolean;
  clipboardRestoreDelayMs: number | null;
  appendTrailingSpace: boolean;
  autoCopyOnFinish: boolean;
}

export interface HistoryConfig {
  saveHistory: boolean;
  retentionDays: number;
}

export interface UiConfig {
  language: UiLanguage;
  theme: UiTheme;
  startMinimizedToTray: boolean;
}

export interface AppConfig {
  version: number;
  audio: AudioConfig;
  stt: SttConfig;
  overlay: OverlayConfig;
  shortcuts: ShortcutsConfig;
  injection: InjectionConfig;
  history: HistoryConfig;
  ui: UiConfig;
}

export interface AppConfigPatch {
  audio?: Partial<AudioConfig>;
  stt?: Partial<SttConfig>;
  overlay?: Partial<OverlayConfig>;
  shortcuts?: Partial<ShortcutsConfig>;
  injection?: Partial<InjectionConfig>;
  history?: Partial<HistoryConfig>;
  ui?: Partial<UiConfig>;
}

export interface EngineStatus {
  backend: string;
  activeModelId: string | null;
  activeModelName: string | null;
  loaded: boolean;
  estimatedRamMb: number;
  state: PipelineState;
  supportedLanguages: string[];
  rnnoiseActive?: boolean;
}

export interface ModelInfo {
  id: string;
  name: string;
  backend: string;
  path: string | null;
  languages: string[];
  diskSizeBytes: number;
  estimatedRamMb: number;
  loaded: boolean;
}

export interface AudioDeviceInfo {
  id: string;
  name: string;
  isDefault: boolean;
  defaultSampleRateHz: number;
  channels: number;
}

export interface PlatformCapabilities {
  os: string;
  displayServer: 'windows' | 'x11' | 'wayland' | string;
  activeInjectorTier: string;
  availableInjectorTiers: string[];
  supportsAutoType: boolean;
  supportsActiveWindowQuery: boolean;
  waylandPortalStatus: 'active' | 'available' | 'unavailable' | 'not_applicable' | string;
  cliTriggerCommand: string;
  nvidiaDetected: boolean;
  dmabufDisabled: boolean;
  defaultClipboardRestoreDelayMs: number;
}

export interface HistoryItem {
  id: string;
  createdAtMs: number;
  durationMs: number;
  language: HistoryLanguage | string;
  modelId: string;
  injectionMode: InjectionMode | string;
  rawText: string;
  formattedText: string;
  searchFolded?: string;
  wordCount: number;
}

export interface HistoryQuery {
  query?: string;
  language?: 'all' | HistoryLanguage;
  limit?: number;
  offset?: number;
}

export interface SaveHistoryInput {
  durationMs: number;
  language: HistoryLanguage | string;
  modelId: string;
  injectionMode: InjectionMode | string;
  rawText: string;
  formattedText: string;
}

export type InjectionNoticeKind =
  | 'uipi_blocked'
  | 'wayland_clipboard_only'
  | 'wayland_clipboard_blocked'
  | 'clipboard_preserved_binary'
  | 'divergence_info';

export interface InjectionNotice {
  kind: InjectionNoticeKind;
  message: string;
}

export interface OverlayLifecycleEvent {
  action: 'appear' | 'dismiss';
}

export const OVERLAY_RING_PX: Record<OverlaySizePreset, number> = {
  compact: 102,
  standard: 220,
  large: 280,
};

export const DEFAULT_APP_CONFIG: AppConfig = {
  version: 2,
  audio: {
    deviceId: null,
    rnnoiseEnabled: true,
    vadSensitivity: 0.5,
    vadHangoverMs: 400,
    autoStopSilenceMs: 0,
    soundCuesEnabled: true,
  },
  stt: {
    activeModelId: 'tinyasr-fa-tzf7',
    languageMode: 'fa',
    threads: 0,
    decodeProfile: 'fastest',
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
    voiceCommandsEnabled: true,
    customReplacements: [],
  },
  overlay: {
    theme: 'crimson_liquid',
    sizePreset: 'compact',
    anchor: 'bottom_center',
    customAnchor: null,
    opacity: 0.96,
    reactivity: 1.0,
    showCaption: false,
    captionFadeDelayMs: 3500,
    rendererCompatibilityMode: false,
  },
  shortcuts: {
    toggleDictation: 'Alt+Space',
    pushToTalk: null,
    mode: 'toggle',
  },
  injection: {
    mode: 'auto_type',
    commitGranularity: 'auto',
    forceTerminalPaste: false,
    clipboardRestoreDelayMs: null,
    appendTrailingSpace: false,
    autoCopyOnFinish: false,
  },
  history: {
    saveHistory: true,
    retentionDays: 0,
  },
  ui: {
    language: 'en',
    theme: 'dark',
    startMinimizedToTray: false,
  },
};

export function vadSensitivityToDbfs(sensitivity: number): number {
  const clamped = Math.max(0, Math.min(1, sensitivity));
  return -58.0 + (1.0 - clamped) * 26.0;
}

export function mergeAppConfig(base: AppConfig, patch: AppConfigPatch): AppConfig {
  return {
    ...base,
    audio: patch.audio ? { ...base.audio, ...patch.audio } : base.audio,
    stt: patch.stt ? { ...base.stt, ...patch.stt } : base.stt,
    overlay: patch.overlay ? { ...base.overlay, ...patch.overlay } : base.overlay,
    shortcuts: patch.shortcuts
      ? { ...base.shortcuts, ...patch.shortcuts }
      : base.shortcuts,
    injection: patch.injection
      ? { ...base.injection, ...patch.injection }
      : base.injection,
    history: patch.history
      ? { ...base.history, ...patch.history }
      : base.history,
    ui: patch.ui ? { ...base.ui, ...patch.ui } : base.ui,
  };
}

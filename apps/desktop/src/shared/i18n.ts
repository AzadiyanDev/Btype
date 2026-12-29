import type { UiLanguage } from './types';

export interface StudioStrings {
  nav: {
    studio: string;
    history: string;
    audioVoice: string;
    overlay: string;
    shortcutsTyping: string;
    general: string;
    offline: string;
    previewBadge: string;
  };
  state: {
    idle: string;
    listening: string;
    speaking: string;
    processing: string;
    error: string;
  };
  studio: {
    ringHint: string;
    renderingInOverlay: string;
    startDictation: string;
    stopDictation: string;
    cancel: string;
    inputLabel: string;
    clipTitle: string;
    latencyTitle: string;
    transcriptTitle: string;
    wordsCount: (n: number) => string;
    edit: string;
    done: string;
    copy: string;
    copied: string;
    clear: string;
    save: string;
    emptyPrefix: string;
    emptyHoldPrefix: string;
    emptySuffix: string;
    textareaPlaceholder: string;
    savedToast: string;
    copyFailedToast: string;
    langFa: string;
    langEn: string;
    langAuto: string;
  };
  injectionModes: {
    auto_type: { label: string; desc: string };
    clipboard_safe: { label: string; desc: string };
    overlay_only: { label: string; desc: string };
  };
  history: {
    title: string;
    countLabel: (n: number) => string;
    exportBtn: string;
    exportTxt: string;
    exportMd: string;
    exportJson: string;
    searchPlaceholder: string;
    clearSearch: string;
    filterAll: string;
    filterFa: string;
    filterEn: string;
    filterMixed: string;
    today: string;
    yesterday: string;
    earlier: string;
    loading: string;
    emptyTitle: string;
    emptyDesc: string;
    detailsTitle: string;
    formattedLabel: string;
    rawLabel: string;
    dateLabel: string;
    durationLabel: string;
    outputLabel: string;
    wordsLabel: string;
    copyText: string;
    deleteItem: string;
    deletedToast: string;
    undo: string;
    exportedToast: (count: number, fmt: string) => string;
    closeDetails: string;
  };
  audio: {
    title: string;
    micSection: string;
    inputDevice: string;
    systemDefault: string;
    refresh: string;
    inputLevel: string;
    speechDetected: string;
    silenceFloor: string;
    vadStrict: string;
    vadBalanced: string;
    vadSensitive: string;
    pauseTolerance: string;
    pauseToleranceDesc: string;
    autoStop: string;
    autoStopDesc: string;
    autoStopOff: string;
    rnnoiseTitle: string;
    rnnoiseDesc: string;
    rnnoiseBypassed: string;
    soundCuesTitle: string;
    soundCuesDesc: string;
    languageSection: string;
    defaultLang: string;
    defaultLangDesc: string;
    langFaFull: string;
    langEnFull: string;
    langAutoFull: string;
    numeralsTitle: string;
    numeralsDesc: string;
    numeralNative: string;
    numeralPersian: string;
    numeralAscii: string;
    zwnjTitle: string;
    zwnjPreviewLabel: string;
    zwnjAstTitle: string;
    zwnjAstDesc: string;
    voiceCmdTitle: string;
    voiceCmdDesc: string;
    voiceCmdShowRef: string;
    voiceCmdHideRef: string;
    voiceCmdSpokenCol: string;
    voiceCmdOutputCol: string;
    voiceCmdEscapeNote: string;
    replacementsSection: string;
    replacementsDesc: string;
    replacementFromPlaceholder: string;
    replacementToPlaceholder: string;
    replacementAdd: string;
    replacementEmpty: string;
    replacementRemove: string;
  };
  overlay: {
    title: string;
    previewLabel: string;
    previewCaptionSample: string;
    appearanceSection: string;
    themeTitle: string;
    themes: {
      crimson_liquid: { name: string; desc: string };
      obsidian_mercury: { name: string; desc: string };
      neon_cyan: { name: string; desc: string };
    };
    ringSize: string;
    sizeCompact: string;
    sizeStandard: string;
    sizeLarge: string;
    opacity: string;
    reactivity: string;
    positionSection: string;
    anchorTitle: string;
    anchors: {
      top_center: string;
      bottom_left: string;
      bottom_center: string;
      bottom_right: string;
      custom: string;
    };
    unlockDrag: string;
    lockDrag: string;
    dragUnlockedToast: string;
    dragLockedToast: string;
    captionTitle: string;
    captionDesc: string;
    captionFade: string;
    compatSection: string;
    compatTitle: string;
    compatDesc: string;
  };
  shortcuts: {
    title: string;
    hotkeysSection: string;
    triggerMode: string;
    modeToggle: string;
    modePushToTalk: string;
    toggleKeyTitle: string;
    toggleKeyDesc: string;
    pttKeyTitle: string;
    pttKeyDesc: string;
    pressKeys: string;
    unbound: string;
    clearBinding: string;
    rightAlt: string;
    reservedConflict: (combo: string) => string;
    alreadyBoundPtt: (combo: string) => string;
    alreadyBoundToggle: (combo: string) => string;
    waylandPortal: string;
    portalStatus: (raw: string) => string;
    cliTrigger: string;
    copyCli: string;
    typingSection: string;
    outputMethod: string;
    cadenceTitle: string;
    cadenceDesc: string;
    cadenceAuto: string;
    cadenceLive: string;
    cadenceUtterance: string;
    trailingSpaceTitle: string;
    trailingSpaceDesc: string;
    autoCopyTitle: string;
    autoCopyDesc: string;
    terminalPasteTitle: string;
    terminalPasteDesc: string;
    restoreDelayTitle: string;
    restoreDelayDesc: string;
    resetDelay: (ms: number) => string;
    defaultTag: string;
    envSection: string;
    envOsDisplay: string;
    envInjector: string;
    envWindowQuery: string;
    envSupported: string;
    envManualFallback: string;
    envGraphics: string;
  };
  general: {
    title: string;
    interfaceSection: string;
    appearanceTitle: string;
    appearanceDesc: string;
    themeDark: string;
    themeLight: string;
    themeSystem: string;
    languageTitle: string;
    languageDesc: string;
    startInTrayTitle: string;
    startInTrayDesc: string;
    performanceSection: string;
    cpuProfileTitle: string;
    cpuProfileDesc: string;
    cpuAuto: string;
    cpuLow: string;
    cpuBalanced: string;
    cpuFast: string;
    privacySection: string;
    saveHistoryTitle: string;
    saveHistoryDesc: string;
    retentionTitle: string;
    retentionDesc: string;
    retentionForever: string;
    retentionDays: (d: number) => string;
    dangerSection: string;
    clearHistoryTitle: string;
    clearHistoryDesc: string;
    clearHistoryBtn: string;
    confirmClear: string;
    cancel: string;
    historyClearedToast: (n: number) => string;
    resetTitle: string;
    resetDesc: string;
    resetBtn: string;
    confirmReset: string;
    resetToast: string;
  };
  common: {
    dismiss: string;
    secondsShort: (s: number) => string;
    formatNumber: (n: number | string) => string;
    formatDuration: (ms: number) => string;
    formatTimeShort: (ms: number) => string;
    formatDateShort: (ms: number) => string;
  };
}

const EN: StudioStrings = {
  nav: {
    studio: 'Studio',
    history: 'History',
    audioVoice: 'Audio & Text',
    overlay: 'Overlay',
    shortcutsTyping: 'Shortcuts & Typing',
    general: 'General',
    offline: 'On-device',
    previewBadge: 'Preview · Synthetic data',
  },
  state: {
    idle: 'Ready',
    listening: 'Listening',
    speaking: 'Speaking',
    processing: 'Finalizing',
    error: 'Error',
  },
  studio: {
    ringHint: 'Click to splash · Hold to pull',
    renderingInOverlay: 'Active in floating overlay',
    startDictation: 'Start Dictation',
    stopDictation: 'Stop',
    cancel: 'Cancel',
    inputLabel: 'Level',
    clipTitle: 'Input peak clipping',
    latencyTitle: 'Audio-to-draft latency',
    transcriptTitle: 'Transcript',
    wordsCount: (n) => `${n} ${n === 1 ? 'word' : 'words'}`,
    edit: 'Edit',
    done: 'Done',
    copy: 'Copy',
    copied: 'Copied',
    clear: 'Clear',
    save: 'Save',
    emptyPrefix: 'Press',
    emptyHoldPrefix: 'Hold',
    emptySuffix: 'or click Start Dictation to stream live speech',
    textareaPlaceholder: 'Dictated text appears here',
    savedToast: 'Saved to History',
    copyFailedToast: 'Clipboard copy failed',
    langFa: 'FA',
    langEn: 'EN',
    langAuto: 'Auto',
  },
  injectionModes: {
    auto_type: {
      label: 'Auto-Type',
      desc: 'Types finalized words directly at the active cursor',
    },
    clipboard_safe: {
      label: 'Clipboard-Safe',
      desc: 'Atomic paste with clipboard history exclusion and restore',
    },
    overlay_only: {
      label: 'Overlay-Only',
      desc: 'Streams into the overlay and Studio without typing externally',
    },
  },
  history: {
    title: 'History',
    countLabel: (n) => `${n} ${n === 1 ? 'entry' : 'entries'}`,
    exportBtn: 'Export',
    exportTxt: 'Plain text (.txt)',
    exportMd: 'Markdown (.md)',
    exportJson: 'JSON (.json)',
    searchPlaceholder: 'Search',
    clearSearch: 'Clear search',
    filterAll: 'All',
    filterFa: 'FA',
    filterEn: 'EN',
    filterMixed: 'Mixed',
    today: 'Today',
    yesterday: 'Yesterday',
    earlier: 'Earlier',
    loading: 'Loading history',
    emptyTitle: 'No transcripts found',
    emptyDesc: 'Dictated sessions and saved notes appear here automatically',
    detailsTitle: 'Details',
    formattedLabel: 'Formatted text',
    rawLabel: 'Before normalization',
    dateLabel: 'Date',
    durationLabel: 'Duration',
    outputLabel: 'Output',
    wordsLabel: 'Words',
    copyText: 'Copy',
    deleteItem: 'Delete',
    deletedToast: 'Transcript deleted',
    undo: 'Undo',
    exportedToast: (count, fmt) => `Exported ${count} ${count === 1 ? 'entry' : 'entries'} as .${fmt}`,
    closeDetails: 'Close details',
  },
  audio: {
    title: 'Audio & Text',
    micSection: 'Microphone & detection',
    inputDevice: 'Input device',
    systemDefault: 'System default microphone',
    refresh: 'Refresh',
    inputLevel: 'Input level & trigger threshold',
    speechDetected: 'Speech detected',
    silenceFloor: 'Silence floor',
    vadStrict: 'Strict (-32 dBFS)',
    vadBalanced: 'Balanced (-45 dBFS)',
    vadSensitive: 'Sensitive (-58 dBFS)',
    pauseTolerance: 'Pause tolerance',
    pauseToleranceDesc: 'Keeps listening across natural pauses between words',
    autoStop: 'Auto-stop on silence',
    autoStopDesc: 'Finishes toggle dictation automatically after silence',
    autoStopOff: 'Off',
    rnnoiseTitle: 'Neural noise suppression',
    rnnoiseDesc: 'Filters background noise at 48 kHz while preserving consonant clarity',
    rnnoiseBypassed: 'Auto-bypassed (< 24 kHz mic)',
    soundCuesTitle: 'Start & stop sound cues',
    soundCuesDesc: 'Subtle acoustic tap when dictation begins or finishes',
    languageSection: 'Language & Persian typography',
    defaultLang: 'Dictation language',
    defaultLangDesc: 'Default script priority for live recognition',
    langFaFull: 'Persian',
    langEnFull: 'English',
    langAutoFull: 'Auto',
    numeralsTitle: 'Numeral style',
    numeralsDesc: 'Choose how spoken digits appear in output text',
    numeralNative: 'Native',
    numeralPersian: 'Persian (۰–۹)',
    numeralAscii: 'Latin (0–9)',
    zwnjTitle: 'Persian half-space (ZWNJ)',
    zwnjPreviewLabel: 'Preview',
    zwnjAstTitle: 'Half-space before «است» after silent ه',
    zwnjAstDesc: 'Applies to silent-ه endings while preserving words like ماه است',
    voiceCmdTitle: 'Voice punctuation & commands',
    voiceCmdDesc: 'Converts spoken punctuation and line breaks automatically',
    voiceCmdShowRef: 'View commands',
    voiceCmdHideRef: 'Hide commands',
    voiceCmdSpokenCol: 'Spoken phrase',
    voiceCmdOutputCol: 'Result',
    voiceCmdEscapeNote: 'Say «کلمه …» or “literal …” before any command word to type it literally',
    replacementsSection: 'Custom replacements',
    replacementsDesc: 'Automatically replace frequently misheard names or technical terms',
    replacementFromPlaceholder: 'Spoken phrase (e.g. گیت هاب)',
    replacementToPlaceholder: 'Replace with (e.g. GitHub)',
    replacementAdd: 'Add',
    replacementEmpty: 'No custom replacements configured yet',
    replacementRemove: 'Remove rule',
  },
  overlay: {
    title: 'Overlay',
    previewLabel: 'Live preview',
    previewCaptionSample: 'تست WebGL2 خیلی خوب کار می‌کند',
    appearanceSection: 'Liquid style',
    themeTitle: 'Ring finish',
    themes: {
      crimson_liquid: { name: 'Crimson Liquid', desc: 'Deep ruby meniscus' },
      obsidian_mercury: { name: 'Obsidian Mercury', desc: 'Dark graphite silver' },
      neon_cyan: { name: 'Cyan Pulse', desc: 'Luminous azure fluid' },
    },
    ringSize: 'Ring size',
    sizeCompact: 'Compact',
    sizeStandard: 'Standard',
    sizeLarge: 'Large',
    opacity: 'Opacity',
    reactivity: 'Audio reactivity',
    positionSection: 'Position & captions',
    anchorTitle: 'Screen anchor',
    anchors: {
      top_center: 'Top center',
      bottom_left: 'Bottom left',
      bottom_center: 'Bottom center',
      bottom_right: 'Bottom right',
      custom: 'Custom position',
    },
    unlockDrag: 'Unlock & drag on screen',
    lockDrag: 'Lock position',
    dragUnlockedToast: 'Overlay unlocked — drag the ring, then lock position',
    dragLockedToast: 'Overlay locked to click-through mode',
    captionTitle: 'Floating live caption',
    captionDesc: 'Shows streaming text directly above the floating ring',
    captionFade: 'Auto-fade after silence',
    compatSection: 'Graphics',
    compatTitle: 'Linux renderer compatibility mode',
    compatDesc: 'Uses safe RGBA8 buffers and disables WebKitGTK DMABuf for NVIDIA drivers',
  },
  shortcuts: {
    title: 'Shortcuts & Typing',
    hotkeysSection: 'Global shortcuts',
    triggerMode: 'Activation mode',
    modeToggle: 'Toggle',
    modePushToTalk: 'Push-to-Talk',
    toggleKeyTitle: 'Toggle dictation',
    toggleKeyDesc: 'Press once to start, press again to finish',
    pttKeyTitle: 'Push-to-Talk key',
    pttKeyDesc: 'Hold while speaking, release to commit',
    pressKeys: 'Press keys (Esc)',
    unbound: 'Not set',
    clearBinding: 'Clear',
    rightAlt: 'Right Alt',
    reservedConflict: (c) => `${c} is reserved by the system`,
    alreadyBoundPtt: (c) => `${c} is already used for Push-to-Talk`,
    alreadyBoundToggle: (c) => `${c} is already used for Toggle`,
    waylandPortal: 'Wayland portal',
    portalStatus: (raw) =>
      raw === 'active'
        ? 'Active'
        : raw === 'available'
          ? 'Available'
          : raw === 'unavailable'
            ? 'Unavailable'
            : 'Not applicable',
    cliTrigger: 'CLI trigger',
    copyCli: 'Copy',
    typingSection: 'Text output',
    outputMethod: 'Injection method',
    cadenceTitle: 'Streaming cadence',
    cadenceDesc: 'Choose live word-by-word locking or full-sentence commit',
    cadenceAuto: 'Auto (recommended)',
    cadenceLive: 'Live prefix lock',
    cadenceUtterance: 'Utterance commit',
    trailingSpaceTitle: 'Append trailing space',
    trailingSpaceDesc: 'Adds a space after each injected phrase so consecutive sentences stay separated',
    autoCopyTitle: 'Auto-copy finished transcript',
    autoCopyDesc: 'Keeps the completed utterance on the clipboard after stopping',
    terminalPasteTitle: 'Force terminal paste (Ctrl+Shift+V)',
    terminalPasteDesc: 'Use on GNOME Wayland when active window detection is restricted',
    restoreDelayTitle: 'Clipboard restore delay',
    restoreDelayDesc: 'Wait time for browsers and editors before restoring previous clipboard content',
    resetDelay: (ms) => `Use default (${ms} ms)`,
    defaultTag: 'Default',
    envSection: 'System environment',
    envOsDisplay: 'Platform',
    envInjector: 'Active injector',
    envWindowQuery: 'Window query',
    envSupported: 'Supported',
    envManualFallback: 'Manual fallback',
    envGraphics: 'Graphics path',
  },
  general: {
    title: 'General',
    interfaceSection: 'Interface',
    appearanceTitle: 'Appearance',
    appearanceDesc: 'Choose Studio surface theme',
    themeDark: 'Dark',
    themeLight: 'Light',
    themeSystem: 'System',
    languageTitle: 'Interface language',
    languageDesc: 'Switch Studio chrome between English and Persian (RTL)',
    startInTrayTitle: 'Start minimized to tray',
    startInTrayDesc: 'Launch silently in the system tray without opening the Studio window',
    performanceSection: 'Performance',
    cpuProfileTitle: 'Processing threads',
    cpuProfileDesc: 'Balance recognition speed against background CPU usage',
    cpuAuto: 'Auto',
    cpuLow: 'Low (1)',
    cpuBalanced: 'Balanced (2)',
    cpuFast: 'Fast (4)',
    privacySection: 'Privacy & history',
    saveHistoryTitle: 'Save transcript history',
    saveHistoryDesc: 'Store completed dictations locally on this device',
    retentionTitle: 'Auto-delete history',
    retentionDesc: 'Remove transcripts older than the selected period',
    retentionForever: 'Keep forever',
    retentionDays: (d) => `After ${d} days`,
    dangerSection: 'Data & reset',
    clearHistoryTitle: 'Clear all history',
    clearHistoryDesc: 'Permanently delete every saved transcript on this device',
    clearHistoryBtn: 'Clear history',
    confirmClear: 'Confirm clear',
    cancel: 'Cancel',
    historyClearedToast: (n) =>
      n > 0 ? `Cleared ${n} history ${n === 1 ? 'entry' : 'entries'}` : 'History is already empty',
    resetTitle: 'Reset settings',
    resetDesc: 'Restore all audio, overlay, shortcut, and interface preferences to defaults',
    resetBtn: 'Reset defaults',
    confirmReset: 'Confirm reset',
    resetToast: 'Settings restored to defaults',
  },
  common: {
    dismiss: 'Dismiss',
    secondsShort: (s) => `${s}s`,
    formatNumber: (n) => String(n),
    formatDuration: (ms) => {
      const sec = Math.max(1, Math.round(ms / 1000));
      if (sec < 60) return `${sec}s`;
      const m = Math.floor(sec / 60);
      const rem = sec % 60;
      return `${m}m ${rem}s`;
    },
    formatTimeShort: (ms) =>
      new Date(ms).toLocaleTimeString([], {
        hour: '2-digit',
        minute: '2-digit',
        hour12: false,
      }),
    formatDateShort: (ms) => new Date(ms).toLocaleDateString(),
  },
};

function toFaDigits(value: number | string): string {
  return String(value).replace(/[0-9]/g, (d) =>
    String.fromCharCode(0x06f0 + Number.parseInt(d, 10)),
  );
}

const FA: StudioStrings = {
  nav: {
    studio: 'استودیو',
    history: 'تاریخچه',
    audioVoice: 'صدا و نگارش',
    overlay: 'حلقه شناور',
    shortcutsTyping: 'میانبر و تایپ',
    general: 'عمومی',
    offline: 'محلی',
    previewBadge: 'پیش‌نمایش · داده نمونه',
  },
  state: {
    idle: 'آماده',
    listening: 'در حال گوش دادن',
    speaking: 'در حال گفتار',
    processing: 'نهایی‌سازی',
    error: 'خطا',
  },
  studio: {
    ringHint: 'کلیک برای موج · نگه داشتن برای کشش',
    renderingInOverlay: 'فعال روی حلقه شناور',
    startDictation: 'شروع دیکته',
    stopDictation: 'توقف',
    cancel: 'لغو',
    inputLabel: 'ورودی',
    clipTitle: 'هشدار اشباع صدا',
    latencyTitle: 'تاخیر تبدیل گفتار',
    transcriptTitle: 'متن زنده',
    wordsCount: (n) => `${toFaDigits(n)} واژه`,
    edit: 'ویرایش',
    done: 'تایید',
    copy: 'کپی',
    copied: 'کپی شد',
    clear: 'پاک کردن',
    save: 'ذخیره',
    emptyPrefix: 'کلید',
    emptyHoldPrefix: 'نگه داشتن',
    emptySuffix: 'یا شروع دیکته را بزنید تا گفتار زنده تبدیل شود',
    textareaPlaceholder: 'متن دیکته‌شده اینجا نمایش داده می‌شود',
    savedToast: 'در تاریخچه ذخیره شد',
    copyFailedToast: 'کپی در کلیپ‌بورد ناموفق بود',
    langFa: 'فارسی',
    langEn: 'انگلیسی',
    langAuto: 'خودکار',
  },
  injectionModes: {
    auto_type: {
      label: 'تایپ مستقیم',
      desc: 'واژه‌های نهایی‌شده را مستقیم در محل نشانگر تایپ می‌کند',
    },
    clipboard_safe: {
      label: 'کلیپ‌بورد امن',
      desc: 'جای‌گذاری ایمن با بازگردانی محتوای قبلی کلیپ‌بورد',
    },
    overlay_only: {
      label: 'فقط نمایش',
      desc: 'متن را فقط در حلقه شناور و استودیو نمایش می‌دهد',
    },
  },
  history: {
    title: 'تاریخچه',
    countLabel: (n) => `${toFaDigits(n)} مورد`,
    exportBtn: 'خروجی',
    exportTxt: 'متن ساده (.txt)',
    exportMd: 'مارک‌داون (.md)',
    exportJson: 'قالب JSON (.json)',
    searchPlaceholder: 'جستجو',
    clearSearch: 'پاک کردن جستجو',
    filterAll: 'همه',
    filterFa: 'فارسی',
    filterEn: 'انگلیسی',
    filterMixed: 'ترکیبی',
    today: 'امروز',
    yesterday: 'دیروز',
    earlier: 'قدیمی‌تر',
    loading: 'در حال بارگذاری',
    emptyTitle: 'متنی پیدا نشد',
    emptyDesc: 'دیکته‌های انجام‌شده و متن‌های ذخیره‌شده اینجا نمایش داده می‌شوند',
    detailsTitle: 'جزئیات',
    formattedLabel: 'متن نهایی',
    rawLabel: 'پیش از یکسان‌سازی',
    dateLabel: 'تاریخ',
    durationLabel: 'مدت',
    outputLabel: 'روش خروجی',
    wordsLabel: 'واژه‌ها',
    copyText: 'کپی متن',
    deleteItem: 'حذف',
    deletedToast: 'متن از تاریخچه حذف شد',
    undo: 'بازگردانی',
    exportedToast: (count, fmt) => `${toFaDigits(count)} مورد با قالب .${fmt} ذخیره شد`,
    closeDetails: 'بستن جزئیات',
  },
  audio: {
    title: 'صدا و نگارش',
    micSection: 'میکروفون و تشخیص گفتار',
    inputDevice: 'دستگاه ورودی',
    systemDefault: 'میکروفون پیش‌فرض سیستم',
    refresh: 'بروزرسانی',
    inputLevel: 'سطح ورودی و آستانه تشخیص صدا',
    speechDetected: 'گفتار تشخیص داده شد',
    silenceFloor: 'سکوت محیط',
    vadStrict: 'سخت‌گیرانه (-32 dBFS)',
    vadBalanced: 'متعادل (-45 dBFS)',
    vadSensitive: 'حساس (-58 dBFS)',
    pauseTolerance: 'تحمل مکث میان گفتار',
    pauseToleranceDesc: 'در مکث‌های طبیعی بین واژه‌ها ضبط را قطع نمی‌کند',
    autoStop: 'توقف خودکار در سکوت',
    autoStopDesc: 'پس از سکوت ممتد، دیکته دوحالته را خودکار می‌بندد',
    autoStopOff: 'خاموش',
    rnnoiseTitle: 'حذف نویز عصبی',
    rnnoiseDesc: 'نویز محیط را در ۴۸ کیلوهرتز بدون افت وضوح حروف صامت حذف می‌کند',
    rnnoiseBypassed: 'غیرفعال خودکار (میکروفون زیر ۲۴ کیلوهرتز)',
    soundCuesTitle: 'صدای شروع و پایان',
    soundCuesDesc: 'پخش صدای ملایم هنگام آغاز یا پایان دیکته',
    languageSection: 'زبان و نگارش فارسی',
    defaultLang: 'زبان دیکته',
    defaultLangDesc: 'اولویت خط و زبان هنگام تشخیص گفتار',
    langFaFull: 'فارسی',
    langEnFull: 'انگلیسی',
    langAutoFull: 'خودکار',
    numeralsTitle: 'قالب اعداد',
    numeralsDesc: 'نحوه نگارش ارقام در متن خروجی',
    numeralNative: 'پیش‌فرض',
    numeralPersian: 'فارسی (۰–۹)',
    numeralAscii: 'لاتین (0–9)',
    zwnjTitle: 'اصلاح نیم‌فاصله فارسی',
    zwnjPreviewLabel: 'پیش‌نمایش',
    zwnjAstTitle: 'نیم‌فاصله پیش از «است» پس از ه غیرملفوظ',
    zwnjAstDesc: 'واژه‌هایی مانند «ماه است» و «راه است» بدون تغییر می‌مانند',
    voiceCmdTitle: 'علائم نگارشی و دستورهای صوتی',
    voiceCmdDesc: 'تبدیل خودکار «نقطه»، «ویرگول» و «خط جدید» هنگام گفتار',
    voiceCmdShowRef: 'مشاهده دستورها',
    voiceCmdHideRef: 'بستن فهرست',
    voiceCmdSpokenCol: 'عبارت گفتاری',
    voiceCmdOutputCol: 'خروجی',
    voiceCmdEscapeNote: 'برای نوشتن خود واژه، پیش از آن «کلمه …» یا “literal …” بگویید',
    replacementsSection: 'جایگزینی واژه‌های سفارشی',
    replacementsDesc: 'اصلاح خودکار نام‌های خاص یا اصطلاحات فنی پس از تشخیص گفتار',
    replacementFromPlaceholder: 'عبارت گفته‌شده (مثلاً گیت هاب)',
    replacementToPlaceholder: 'جایگزین (مثلاً GitHub)',
    replacementAdd: 'افزودن',
    replacementEmpty: 'هنوز قانون جایگزینی ثبت نشده است',
    replacementRemove: 'حذف قانون',
  },
  overlay: {
    title: 'حلقه شناور',
    previewLabel: 'پیش‌نمایش زنده',
    previewCaptionSample: 'تست WebGL2 خیلی خوب کار می‌کند',
    appearanceSection: 'ظاهر حلقه',
    themeTitle: 'جنس و رنگ حلقه',
    themes: {
      crimson_liquid: { name: 'یاقوتی سیال', desc: 'مایع زرشکی عمیق' },
      obsidian_mercury: { name: 'جیوه گرافیتی', desc: 'گرافیت تیره و نقره‌ای' },
      neon_cyan: { name: 'فیروزه‌ای زنده', desc: 'سیال آبی روشن' },
    },
    ringSize: 'اندازه حلقه',
    sizeCompact: 'کوچک',
    sizeStandard: 'متوسط',
    sizeLarge: 'بزرگ',
    opacity: 'شفافیت',
    reactivity: 'واکنش به صدا',
    positionSection: 'جایگاه و زیرنویس',
    anchorTitle: 'موقعیت روی نمایشگر',
    anchors: {
      top_center: 'بالا وسط',
      bottom_left: 'پایین چپ',
      bottom_center: 'پایین وسط',
      bottom_right: 'پایین راست',
      custom: 'موقعیت دلخواه',
    },
    unlockDrag: 'آزادسازی و جابه‌جایی روی صفحه',
    lockDrag: 'قفل کردن موقعیت',
    dragUnlockedToast: 'حلقه آزاد شد، آن را جابه‌جا کنید و دوباره قفل بزنید',
    dragLockedToast: 'موقعیت حلقه قفل شد',
    captionTitle: 'زیرنویس زنده شناور',
    captionDesc: 'نمایش متن هم‌زمان بالای حلقه شناور',
    captionFade: 'محو شدن پس از سکوت',
    compatSection: 'گرافیک',
    compatTitle: 'حالت سازگاری گرافیک لینوکس',
    compatDesc: 'استفاده از بافر ایمن RGBA8 و غیرفعال کردن DMABuf برای درایورهای NVIDIA',
  },
  shortcuts: {
    title: 'میانبر و تایپ',
    hotkeysSection: 'میانبرهای سراسری',
    triggerMode: 'شیوه فعال‌سازی',
    modeToggle: 'دوحالته',
    modePushToTalk: 'فشار برای گفتار',
    toggleKeyTitle: 'میانبر دوحالته',
    toggleKeyDesc: 'یک بار فشار برای شروع، بار دوم برای پایان',
    pttKeyTitle: 'کلید فشار برای گفتار',
    pttKeyDesc: 'هنگام صحبت نگه دارید و برای ثبت رها کنید',
    pressKeys: 'کلید را بزنید (Esc)',
    unbound: 'تنظیم نشده',
    clearBinding: 'پاک کردن',
    rightAlt: 'Alt راست',
    reservedConflict: (c) => `میانبر ${c} رزرو سیستم‌عامل است`,
    alreadyBoundPtt: (c) => `میانبر ${c} برای فشار برای گفتار تنظیم شده است`,
    alreadyBoundToggle: (c) => `میانبر ${c} برای حالت دوحالته تنظیم شده است`,
    waylandPortal: 'پورتال Wayland',
    portalStatus: (raw) =>
      raw === 'active'
        ? 'فعال'
        : raw === 'available'
          ? 'در دسترس'
          : raw === 'unavailable'
            ? 'غیرفعال'
            : 'غیرمرتبط',
    cliTrigger: 'فرمان خط فرمان',
    copyCli: 'کپی',
    typingSection: 'خروجی متن',
    outputMethod: 'روش درج متن',
    cadenceTitle: 'ریتم ثبت متن',
    cadenceDesc: 'تایپ تدریجی واژه‌ها یا ثبت یکجای هر جمله',
    cadenceAuto: 'خودکار (پیشنهادی)',
    cadenceLive: 'قفل تدریجی زنده',
    cadenceUtterance: 'ثبت پایان جمله',
    trailingSpaceTitle: 'افزودن فاصله انتهایی',
    trailingSpaceDesc: 'در پایان هر عبارت یک فاصله می‌گذارد تا جملات پشت‌سرهم نچسبند',
    autoCopyTitle: 'کپی خودکار متن نهایی',
    autoCopyDesc: 'پس از پایان دیکته، متن نهایی را در کلیپ‌بورد نگه می‌دارد',
    terminalPasteTitle: 'اجبار پیست ترمینال (Ctrl+Shift+V)',
    terminalPasteDesc: 'مناسب محیط GNOME Wayland هنگام محدودیت تشخیص پنجره فعال',
    restoreDelayTitle: 'تاخیر بازگردانی کلیپ‌بورد',
    restoreDelayDesc: 'زمان انتظار برای مرورگرها و ویرایشگرها پیش از بازگردانی کلیپ‌بورد قبلی',
    resetDelay: (ms) => `پیش‌فرض سیستم (${ms} ms)`,
    defaultTag: 'پیش‌فرض',
    envSection: 'محیط سیستم',
    envOsDisplay: 'سیستم‌عامل',
    envInjector: 'روش درج فعال',
    envWindowQuery: 'تشخیص پنجره',
    envSupported: 'پشتیبانی‌شده',
    envManualFallback: 'حالت دستی',
    envGraphics: 'مسیر گرافیکی',
  },
  general: {
    title: 'عمومی',
    interfaceSection: 'رابط کاربری',
    appearanceTitle: 'پوسته ظاهری',
    appearanceDesc: 'انتخاب رنگ‌بندی روشن یا تیره استودیو',
    themeDark: 'تیره',
    themeLight: 'روشن',
    themeSystem: 'سیستم',
    languageTitle: 'زبان رابط کاربری',
    languageDesc: 'تغییر زبان منوها و راست‌به‌چپ کامل محیط استودیو',
    startInTrayTitle: 'اجرای بی‌صدا در سینی سیستم',
    startInTrayDesc: 'هنگام اجرا فقط در سینی سیستم فعال شود و پنجره استودیو باز نشود',
    performanceSection: 'کارایی',
    cpuProfileTitle: 'رشته‌های پردازش',
    cpuProfileDesc: 'توازن میان سرعت تشخیص گفتار و مصرف پردازنده',
    cpuAuto: 'خودکار',
    cpuLow: 'کم‌مصرف (۱)',
    cpuBalanced: 'متعادل (۲)',
    cpuFast: 'سریع (۴)',
    privacySection: 'حریم خصوصی و تاریخچه',
    saveHistoryTitle: 'ذخیره تاریخچه دیکته‌ها',
    saveHistoryDesc: 'متن‌های نهایی‌شده را به صورت محلی در دستگاه نگه می‌دارد',
    retentionTitle: 'پاک‌سازی خودکار تاریخچه',
    retentionDesc: 'حذف خودکار متن‌های قدیمی‌تر از بازه انتخابی',
    retentionForever: 'نگهداری همیشگی',
    retentionDays: (d) => `پس از ${toFaDigits(d)} روز`,
    dangerSection: 'داده‌ها و بازنشانی',
    clearHistoryTitle: 'پاک کردن کل تاریخچه',
    clearHistoryDesc: 'تمامی متن‌های ذخیره‌شده روی این دستگاه برای همیشه حذف می‌شوند',
    clearHistoryBtn: 'پاک کردن تاریخچه',
    confirmClear: 'تایید حذف کامل',
    cancel: 'انصراف',
    historyClearedToast: (n) =>
      n > 0 ? `${toFaDigits(n)} مورد از تاریخچه پاک شد` : 'تاریخچه از قبل خالی است',
    resetTitle: 'بازنشانی تنظیمات',
    resetDesc: 'بازگرداندن تمامی تنظیمات صدا، حلقه، میانبرها و ظاهر به حالت پیش‌فرض',
    resetBtn: 'بازنشانی پیش‌فرض',
    confirmReset: 'تایید بازنشانی',
    resetToast: 'تنظیمات به حالت پیش‌فرض بازگشت',
  },
  common: {
    dismiss: 'بستن',
    secondsShort: (s) => `${toFaDigits(s)} ثانیه`,
    formatNumber: (n) => toFaDigits(n),
    formatDuration: (ms) => {
      const sec = Math.max(1, Math.round(ms / 1000));
      if (sec < 60) return `${toFaDigits(sec)} ثانیه`;
      const m = Math.floor(sec / 60);
      const rem = sec % 60;
      return `${toFaDigits(m)} دقیقه و ${toFaDigits(rem)} ثانیه`;
    },
    formatTimeShort: (ms) =>
      toFaDigits(
        new Date(ms).toLocaleTimeString([], {
          hour: '2-digit',
          minute: '2-digit',
          hour12: false,
        }),
      ),
    formatDateShort: (ms) =>
      new Intl.DateTimeFormat('fa-IR', {
        year: 'numeric',
        month: '2-digit',
        day: '2-digit',
      }).format(new Date(ms)),
  },
};

export function getStrings(lang: UiLanguage): StudioStrings {
  return lang === 'fa' ? FA : EN;
}

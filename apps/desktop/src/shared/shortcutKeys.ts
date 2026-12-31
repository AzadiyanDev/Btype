import type { StudioStrings } from './i18n';
import type { DictationMode } from './types';

export const RESERVED_SHORTCUTS = new Set([
  'Alt+Tab',
  'Alt+F4',
  'Ctrl+Alt+Delete',
  'Super+L',
  'Ctrl+C',
  'Ctrl+V',
  'Ctrl+X',
  'Ctrl+Q',
]);

export const STANDALONE_MODIFIER_CODES = new Set([
  'AltRight',
  'ControlRight',
  'ShiftRight',
  'AltLeft',
  'ControlLeft',
  'ShiftLeft',
]);

export const STANDALONE_NON_MODIFIER_CODES = new Set([
  'CapsLock',
  'ScrollLock',
  'Pause',
  'Insert',
]);

const ALL_MODIFIER_CODES = new Set([
  'ControlLeft',
  'ControlRight',
  'AltLeft',
  'AltRight',
  'ShiftLeft',
  'ShiftRight',
  'MetaLeft',
  'MetaRight',
]);

const CODE_SYMBOL_MAP: Record<string, string> = {
  Space: 'Space',
  Enter: 'Enter',
  Tab: 'Tab',
  Backspace: 'Backspace',
  Delete: 'Delete',
  Insert: 'Insert',
  Home: 'Home',
  End: 'End',
  PageUp: 'PageUp',
  PageDown: 'PageDown',
  CapsLock: 'CapsLock',
  ScrollLock: 'ScrollLock',
  Pause: 'Pause',
  ArrowUp: 'Up',
  ArrowDown: 'Down',
  ArrowLeft: 'Left',
  ArrowRight: 'Right',
  Minus: 'Minus',
  Equal: 'Equal',
  BracketLeft: 'BracketLeft',
  BracketRight: 'BracketRight',
  Backslash: 'Backslash',
  Semicolon: 'Semicolon',
  Quote: 'Quote',
  Backquote: 'Backquote',
  Comma: 'Comma',
  Period: 'Period',
  Slash: 'Slash',
};

function mapPhysicalKeyCode(e: KeyboardEvent): string | null {
  const code = e.code;
  if (ALL_MODIFIER_CODES.has(code)) return null;
  if (/^Key([A-Z])$/.test(code)) return code.slice(3);
  if (/^Digit([0-9])$/.test(code)) return code.slice(5);
  if (/^F([1-9]|1[0-2])$/.test(code)) return code;
  if (code in CODE_SYMBOL_MAP) return CODE_SYMBOL_MAP[code] ?? null;
  return null;
}

/**
 * Returns `true` when the formatted shortcut label consists purely of printable ASCII
 * (e.g. `Ctrl+Shift+Space`, `F8`), so LTR + monospace styling is never forced onto
 * localized Persian labels like `Alt راست`.
 */
export function isAsciiShortcutLabel(label: string): boolean {
  return /^[\x20-\x7E]+$/.test(label);
}

/**
 * Formats a `KeyboardEvent` into a canonical Btype shortcut string.
 * Supports both modifier+key combos (`Ctrl+Shift+Space`, `Alt+Space`, `F8`)
 * and standalone side-specific modifier triggers (`AltRight`, `ControlRight`, `ShiftRight`).
 */
export function captureShortcutFromKeyEvent(
  e: KeyboardEvent,
  options: { allowStandaloneModifier?: boolean } = {},
): string | null {
  const allowStandalone = options.allowStandaloneModifier ?? true;

  if (allowStandalone && STANDALONE_MODIFIER_CODES.has(e.code)) {
    // Only accept right-hand modifiers as standalone triggers when no OTHER modifier is held
    // (AltGr on international layouts may report ctrlKey alongside AltRight).
    const isRightSide =
      e.code === 'AltRight' ||
      e.code === 'ControlRight' ||
      e.code === 'ShiftRight';
    if (isRightSide) {
      const hasOtherMod =
        (e.code !== 'AltRight' && e.altKey) ||
        (e.code !== 'ControlRight' && e.code !== 'AltRight' && e.ctrlKey) ||
        (e.code !== 'ShiftRight' && e.shiftKey) ||
        e.metaKey;
      if (!hasOtherMod) {
        return e.code;
      }
    }
  }

  const keyName = mapPhysicalKeyCode(e);
  if (!keyName) return null;

  const mods: string[] = [];
  if (e.ctrlKey) mods.push('Ctrl');
  if (e.altKey) mods.push('Alt');
  if (e.shiftKey) mods.push('Shift');
  if (e.metaKey) mods.push('Super');

  if (
    mods.length === 0 &&
    !/^F([1-9]|1[0-2])$/.test(keyName) &&
    !STANDALONE_NON_MODIFIER_CODES.has(keyName)
  ) {
    return null;
  }

  return [...mods, keyName].join('+');
}

export function formatShortcutLabel(
  shortcut: string | null | undefined,
  strings: StudioStrings,
): string {
  if (!shortcut) return strings.shortcuts.unbound;
  switch (shortcut) {
    case 'AltRight':
      return strings.shortcuts.rightAlt;
    case 'ControlRight':
      return strings.shortcuts.rightCtrl;
    case 'ShiftRight':
      return strings.shortcuts.rightShift;
    default:
      return shortcut;
  }
}

export interface ShortcutPreset {
  combo: string;
  mode: DictationMode;
}

export function getRecommendedPresets(
  mode: DictationMode,
  os?: string,
): ShortcutPreset[] {
  if (mode === 'push_to_talk') {
    return os === 'windows'
      ? [
          { combo: 'ControlRight', mode: 'push_to_talk' },
          { combo: 'AltRight', mode: 'push_to_talk' },
          { combo: 'F8', mode: 'push_to_talk' },
          { combo: 'Ctrl+Shift+Space', mode: 'push_to_talk' },
        ]
      : [
          { combo: 'AltRight', mode: 'push_to_talk' },
          { combo: 'ControlRight', mode: 'push_to_talk' },
          { combo: 'F8', mode: 'push_to_talk' },
          { combo: 'Ctrl+Shift+Space', mode: 'push_to_talk' },
        ];
  }
  return os === 'windows'
    ? [
        { combo: 'Ctrl+Shift+Space', mode: 'toggle' },
        { combo: 'Alt+Space', mode: 'toggle' },
        { combo: 'ControlRight', mode: 'toggle' },
        { combo: 'F8', mode: 'toggle' },
      ]
    : [
        { combo: 'Alt+Space', mode: 'toggle' },
        { combo: 'Ctrl+Shift+Space', mode: 'toggle' },
        { combo: 'AltRight', mode: 'toggle' },
        { combo: 'F8', mode: 'toggle' },
      ];
}

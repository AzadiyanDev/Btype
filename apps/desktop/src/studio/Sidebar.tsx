import {
  AudioWaveform,
  CircleDot,
  History,
  Keyboard,
  Mic,
  SlidersHorizontal,
} from 'lucide-react';
import type { ComponentType } from 'react';
import { cn } from '../components/ui/cn';
import { Kbd, Separator } from '../components/ui/primitives';
import type { StudioStrings } from '../shared/i18n';
import { isTauri } from '../shared/ipc';
import { formatShortcutLabel } from '../shared/shortcutKeys';
import type { AppConfig, PipelineState } from '../shared/types';

export type StudioTabId =
  | 'live'
  | 'history'
  | 'audio_voice'
  | 'overlay'
  | 'shortcuts_typing'
  | 'general';

interface NavEntry {
  id: StudioTabId;
  labelKey: keyof StudioStrings['nav'];
  icon: ComponentType<{ className?: string; strokeWidth?: number }>;
}

const PRIMARY_NAV: readonly NavEntry[] = [
  { id: 'live', labelKey: 'studio', icon: AudioWaveform },
  { id: 'history', labelKey: 'history', icon: History },
];

const SETTINGS_NAV: readonly NavEntry[] = [
  { id: 'audio_voice', labelKey: 'audioVoice', icon: Mic },
  { id: 'overlay', labelKey: 'overlay', icon: CircleDot },
  { id: 'shortcuts_typing', labelKey: 'shortcutsTyping', icon: Keyboard },
  { id: 'general', labelKey: 'general', icon: SlidersHorizontal },
];

export interface SidebarProps {
  activeTab: StudioTabId;
  onSelectTab: (tab: StudioTabId) => void;
  pipelineState: PipelineState;
  config: AppConfig;
  strings: StudioStrings;
}

export function Sidebar({
  activeTab,
  onSelectTab,
  pipelineState,
  config,
  strings,
}: SidebarProps) {
  const isHoldMode = config.shortcuts.mode === 'push_to_talk';
  const rawBinding =
    (isHoldMode && config.shortcuts.pushToTalk) ||
    config.shortcuts.toggleDictation;
  const shortcutLabel = formatShortcutLabel(rawBinding, strings);

  const statusDotClass =
    pipelineState === 'error'
      ? 'bg-danger'
      : pipelineState === 'listening' || pipelineState === 'speaking'
        ? 'bg-accent'
        : pipelineState === 'processing'
          ? 'bg-warn'
          : 'bg-ok';

  const statusLabel = strings.state[pipelineState];

  const renderNavItem = (item: NavEntry) => {
    const Icon = item.icon;
    const isActive = activeTab === item.id;
    const label = strings.nav[item.labelKey];
    return (
      <button
        key={item.id}
        type="button"
        onClick={() => onSelectTab(item.id)}
        title={label}
        aria-current={isActive ? 'page' : undefined}
        className={cn(
          'group relative flex h-9 w-full cursor-pointer items-center gap-2.5 rounded-lg border px-2.5 text-start text-[13.5px] font-medium transition-[background-color,border-color,color] duration-150 ease-[cubic-bezier(0.22,1,0.36,1)] max-[840px]:justify-center max-[840px]:px-0',
          isActive
            ? 'border-hairline bg-nav-active text-fg [box-shadow:var(--highlight-inset)]'
            : 'border-transparent text-fg-secondary hover:bg-nav-active/55 hover:text-fg',
        )}
      >
        <Icon
          strokeWidth={1.6}
          className={cn(
            'size-4 shrink-0 transition-colors duration-150',
            isActive ? 'text-fg' : 'text-fg-muted group-hover:text-fg-secondary',
          )}
        />
        <span className="truncate max-[840px]:hidden">{label}</span>
      </button>
    );
  };

  return (
    <aside className="flex h-full w-52 shrink-0 flex-col justify-between border-e border-hairline bg-rail px-3 py-4 transition-[width] duration-200 ease-[cubic-bezier(0.22,1,0.36,1)] max-[840px]:w-16 max-[840px]:items-center max-[840px]:px-2">
      <div className="flex w-full flex-col">
        {/* Flat Geometric Wordmark — Zero Glows, Zero Prototype Badges */}
        <div className="mb-5 flex h-8 items-center gap-2.5 px-2 max-[840px]:justify-center max-[840px]:px-0">
          <svg
            viewBox="0 0 20 20"
            className="size-5 shrink-0"
            aria-hidden="true"
          >
            <circle
              cx="10"
              cy="10"
              r="7.25"
              fill="none"
              stroke="var(--accent)"
              strokeWidth="2.5"
            />
          </svg>
          <span className="text-[16px] font-semibold text-fg max-[840px]:hidden">
            Btype
          </span>
        </div>

        {/* Navigation Rail */}
        <nav
          className="flex flex-col gap-0.5"
          aria-label="Studio Navigation"
        >
          {PRIMARY_NAV.map(renderNavItem)}
          <div className="my-3 px-1 max-[840px]:mx-auto max-[840px]:w-7 max-[840px]:px-0">
            <Separator />
          </div>
          {SETTINGS_NAV.map(renderNavItem)}
        </nav>
      </div>

      {/* Calm Readiness Footer (Zero Model Picker / RAM Clutter) */}
      <div className="flex w-full flex-col gap-2 border-t border-hairline pt-3 max-[840px]:items-center">
        <div className="flex items-center justify-between gap-2 px-1.5 max-[840px]:px-0">
          <div className="flex min-w-0 items-center gap-2">
            <span
              className={cn('size-2 shrink-0 rounded-full', statusDotClass)}
              title={statusLabel}
            />
            <span className="truncate text-[12.5px] font-medium text-fg-secondary max-[840px]:hidden">
              {statusLabel}
            </span>
          </div>
          <span className="shrink-0 font-mono-tech text-[11px] text-fg-muted max-[840px]:hidden">
            {strings.nav.offline}
          </span>
        </div>

        {shortcutLabel ? (
          <div className="flex items-center justify-between px-1.5 max-[840px]:hidden">
            <span className="text-[11.5px] text-fg-muted">
              {isHoldMode
                ? strings.shortcuts.modePushToTalk
                : strings.shortcuts.modeToggle}
            </span>
            <Kbd>{shortcutLabel}</Kbd>
          </div>
        ) : null}

        {!isTauri() ? (
          <div className="px-1.5 pt-0.5 text-[11px] text-fg-muted max-[840px]:hidden">
            {strings.nav.previewBadge}
          </div>
        ) : null}
      </div>
    </aside>
  );
}

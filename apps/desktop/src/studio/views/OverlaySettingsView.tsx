import { Lock, Move } from 'lucide-react';
import { useEffect, useMemo, useRef, useState } from 'react';
import { cn } from '../../components/ui/cn';
import {
  Button,
  PageHeader,
  RangeSlider,
  SegmentedControl,
  SettingGroup,
  SettingRow,
  Switch,
} from '../../components/ui/primitives';
import { LiquidRingCanvas } from '../../liquid/LiquidRingCanvas';
import { LIQUID_THEME_META } from '../../liquid/themes';
import type { StudioStrings } from '../../shared/i18n';
import { setOverlayDragMode } from '../../shared/ipc';
import { useDebouncedSlider } from '../../shared/useDebouncedSlider';
import type {
  AppConfig,
  AppConfigPatch,
  OverlayAnchor,
  OverlaySizePreset,
} from '../../shared/types';
import type { StudioToast } from '../StudioApp';

export interface OverlaySettingsViewProps {
  config: AppConfig;
  paused: boolean;
  strings: StudioStrings;
  onUpdateConfig: (patch: AppConfigPatch) => Promise<void>;
  onPushToast: (toast: Omit<StudioToast, 'id'>, durationMs?: number) => string;
}

const PREVIEW_RING_PX: Record<OverlaySizePreset, number> = {
  compact: 88,
  standard: 112,
  large: 132,
};

export function OverlaySettingsView({
  config,
  paused,
  strings,
  onUpdateConfig,
  onPushToast,
}: OverlaySettingsViewProps) {
  const [dragUnlocked, setDragUnlocked] = useState(false);
  const dragUnlockedRef = useRef(false);
  dragUnlockedRef.current = dragUnlocked;

  const opacitySlider = useDebouncedSlider(config.overlay.opacity, (opacity) => {
    void onUpdateConfig({ overlay: { opacity } });
  });

  const reactivitySlider = useDebouncedSlider(
    config.overlay.reactivity,
    (reactivity) => {
      void onUpdateConfig({ overlay: { reactivity } });
    },
  );

  const captionFadeSlider = useDebouncedSlider(
    config.overlay.captionFadeDelayMs,
    (captionFadeDelayMs) => {
      void onUpdateConfig({ overlay: { captionFadeDelayMs } });
    },
  );

  // Lock overlay drag mode strictly on unmount so toggling lock never double-fires IPC
  useEffect(() => {
    return () => {
      if (dragUnlockedRef.current) {
        void setOverlayDragMode(false).catch(() => {});
      }
    };
  }, []);

  const handleToggleDragUnlock = async () => {
    const next = !dragUnlocked;
    try {
      await setOverlayDragMode(next);
      setDragUnlocked(next);
      onPushToast({
        tone: 'info',
        message: next
          ? strings.overlay.dragUnlockedToast
          : strings.overlay.dragLockedToast,
      });
    } catch (err) {
      onPushToast({
        tone: 'warning',
        message:
          err instanceof Error ? err.message : 'Unable to toggle drag mode',
      });
    }
  };

  const sizeOptions = useMemo(
    () => [
      {
        value: 'compact' as OverlaySizePreset,
        label: `${strings.overlay.sizeCompact} · 102px`,
      },
      {
        value: 'standard' as OverlaySizePreset,
        label: `${strings.overlay.sizeStandard} · 220px`,
      },
      {
        value: 'large' as OverlaySizePreset,
        label: `${strings.overlay.sizeLarge} · 280px`,
      },
    ],
    [strings.overlay],
  );

  const previewRingSize =
    PREVIEW_RING_PX[config.overlay.sizePreset] ?? PREVIEW_RING_PX.compact;

  const anchorPins: ReadonlyArray<{ id: OverlayAnchor; pos: string }> = [
    { id: 'top_center', pos: 'top-2.5 left-1/2 -translate-x-1/2' },
    { id: 'bottom_left', pos: 'bottom-2.5 left-2.5' },
    { id: 'bottom_center', pos: 'bottom-2.5 left-1/2 -translate-x-1/2' },
    { id: 'bottom_right', pos: 'bottom-2.5 right-2.5' },
  ];

  return (
    <div className="flex h-full min-h-0 flex-col overflow-hidden bg-canvas">
      <PageHeader title={strings.overlay.title} />

      <div className="flex-1 overflow-y-auto px-6 py-6">
        <div className="mx-auto flex max-w-3xl flex-col gap-6">
          {/* Live Interactive Overlay Preview Strip */}
          <section className="flex flex-col items-center justify-center gap-2 rounded-xl border border-hairline bg-surface px-4 py-4">
            {config.overlay.showCaption ? (
              <div
                dir="rtl"
                className="font-fa rounded-xl border border-hairline bg-rail px-3.5 py-1.5 text-[13px] text-fg"
              >
                {strings.overlay.previewCaptionSample}
              </div>
            ) : null}

            <div className="flex h-36 items-center justify-center">
              <LiquidRingCanvas
                size={previewRingSize}
                theme={config.overlay.theme}
                opacity={opacitySlider.value}
                reactivity={reactivitySlider.value}
                rendererCompatibilityMode={
                  config.overlay.rendererCompatibilityMode
                }
                pipelineState="listening"
                paused={paused}
                interactive={true}
                autoLifecycle={false}
              />
            </div>

            <span className="text-[12px] text-fg-muted">
              {strings.overlay.previewLabel} ·{' '}
              {strings.overlay.themes[config.overlay.theme].name}
            </span>
          </section>

          {/* Section 1: Liquid Style */}
          <SettingGroup title={strings.overlay.appearanceSection}>
            <SettingRow label={strings.overlay.themeTitle} className="pb-0">
              <div className="-mx-4 grid grid-cols-3 divide-x divide-hairline border-t border-hairline rtl:divide-x-reverse">
                {LIQUID_THEME_META.map((theme) => {
                  const active = config.overlay.theme === theme.id;
                  const meta = strings.overlay.themes[theme.id];
                  return (
                    <button
                      key={theme.id}
                      type="button"
                      aria-pressed={active}
                      onClick={() =>
                        void onUpdateConfig({ overlay: { theme: theme.id } })
                      }
                      className={cn(
                        'flex cursor-pointer items-center gap-3 px-4 py-3 text-start transition-colors duration-150',
                        active
                          ? 'bg-raised'
                          : 'bg-transparent hover:bg-raised/50',
                      )}
                    >
                      {/* Flat geometric ring swatch — zero glossy orb slop */}
                      <svg
                        viewBox="0 0 28 28"
                        className="size-7 shrink-0"
                        aria-hidden="true"
                      >
                        <circle
                          cx="14"
                          cy="14"
                          r="10"
                          fill="none"
                          stroke={theme.swatches[1]}
                          strokeWidth="4.5"
                        />
                        <circle
                          cx="14"
                          cy="14"
                          r="10"
                          fill="none"
                          stroke={theme.swatches[3]}
                          strokeWidth="2"
                          strokeDasharray="24 40"
                          strokeLinecap="round"
                        />
                      </svg>
                      <div className="min-w-0 flex-1">
                        <div className="flex items-center justify-between gap-1.5">
                          <span className="truncate text-[13px] font-medium text-fg">
                            {meta.name}
                          </span>
                          {active ? (
                            <span
                              className="size-1.5 shrink-0 rounded-full bg-fg"
                              aria-hidden="true"
                            />
                          ) : null}
                        </div>
                        <div className="truncate text-[12px] text-fg-muted">
                          {meta.desc}
                        </div>
                      </div>
                    </button>
                  );
                })}
              </div>
            </SettingRow>

            <SettingRow
              label={strings.overlay.ringSize}
              control={
                <SegmentedControl
                  value={config.overlay.sizePreset}
                  options={sizeOptions}
                  onChange={(preset) =>
                    void onUpdateConfig({ overlay: { sizePreset: preset } })
                  }
                  aria-label={strings.overlay.ringSize}
                />
              }
            />

            <SettingRow
              label={strings.overlay.opacity}
              control={
                <span
                  dir="ltr"
                  className="font-mono-tech text-[12.5px] text-fg-secondary"
                >
                  {Math.round(opacitySlider.value * 100)}%
                </span>
              }
            >
              <RangeSlider
                min={0.35}
                max={1.0}
                step={0.01}
                value={opacitySlider.value}
                onChange={(e) =>
                  opacitySlider.setValue(Number.parseFloat(e.target.value))
                }
                onPointerUp={opacitySlider.flush}
                onKeyUp={opacitySlider.flush}
                onBlur={opacitySlider.flush}
                aria-label={strings.overlay.opacity}
              />
            </SettingRow>

            <SettingRow
              label={strings.overlay.reactivity}
              control={
                <span
                  dir="ltr"
                  className="font-mono-tech text-[12.5px] text-fg-secondary"
                >
                  {reactivitySlider.value.toFixed(2)}×
                </span>
              }
            >
              <RangeSlider
                min={0.25}
                max={2.0}
                step={0.05}
                value={reactivitySlider.value}
                onChange={(e) =>
                  reactivitySlider.setValue(Number.parseFloat(e.target.value))
                }
                onPointerUp={reactivitySlider.flush}
                onKeyUp={reactivitySlider.flush}
                onBlur={reactivitySlider.flush}
                aria-label={strings.overlay.reactivity}
              />
            </SettingRow>
          </SettingGroup>

          {/* Section 2: Position & Captions */}
          <SettingGroup title={strings.overlay.positionSection}>
            <SettingRow
              label={strings.overlay.anchorTitle}
              description={strings.overlay.anchors[config.overlay.anchor]}
              control={
                <Button
                  variant={dragUnlocked ? 'primary' : 'secondary'}
                  size="sm"
                  onClick={() => void handleToggleDragUnlock()}
                >
                  {dragUnlocked ? (
                    <Lock className="size-3.5" strokeWidth={1.6} />
                  ) : (
                    <Move className="size-3.5" strokeWidth={1.6} />
                  )}
                  <span>
                    {dragUnlocked
                      ? strings.overlay.lockDrag
                      : strings.overlay.unlockDrag}
                  </span>
                </Button>
              }
            >
              {/* Screen anchor visual map (always physical screen coordinates, dir="ltr") */}
              <div
                dir="ltr"
                className="relative h-28 w-full rounded-lg border border-hairline bg-canvas"
              >
                {anchorPins.map((pin) => {
                  const active = config.overlay.anchor === pin.id;
                  const label = strings.overlay.anchors[pin.id];
                  return (
                    <button
                      key={pin.id}
                      type="button"
                      title={label}
                      aria-label={label}
                      onClick={() =>
                        void onUpdateConfig({ overlay: { anchor: pin.id } })
                      }
                      className={cn(
                        'absolute flex size-6 cursor-pointer items-center justify-center rounded-full border transition-[border-color,background-color] duration-150',
                        pin.pos,
                        active
                          ? 'border-fg bg-raised'
                          : 'border-strong bg-surface hover:border-fg-muted',
                      )}
                    >
                      <span
                        className={cn(
                          'size-2 rounded-full',
                          active ? 'bg-fg' : 'bg-fg-muted',
                        )}
                      />
                    </button>
                  );
                })}
                {config.overlay.anchor === 'custom' ? (
                  <span className="absolute left-1/2 top-1/2 -translate-x-1/2 -translate-y-1/2 rounded-md border border-hairline bg-raised px-2 py-0.5 text-[11.5px] text-fg-secondary">
                    {strings.overlay.anchors.custom}
                  </span>
                ) : null}
              </div>
            </SettingRow>

            <SettingRow
              label={strings.overlay.captionTitle}
              description={strings.overlay.captionDesc}
              control={
                <Switch
                  checked={config.overlay.showCaption}
                  aria-label={strings.overlay.captionTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({ overlay: { showCaption: v } })
                  }
                />
              }
            />

            {config.overlay.showCaption ? (
              <SettingRow
                label={strings.overlay.captionFade}
                control={
                  <span
                    dir="ltr"
                    className="font-mono-tech text-[12.5px] text-fg-secondary"
                  >
                    {(captionFadeSlider.value / 1000).toFixed(1)} s
                  </span>
                }
              >
                <RangeSlider
                  min={1000}
                  max={10000}
                  step={250}
                  value={captionFadeSlider.value}
                  onChange={(e) =>
                    captionFadeSlider.setValue(
                      Number.parseInt(e.target.value, 10),
                    )
                  }
                  onPointerUp={captionFadeSlider.flush}
                  onKeyUp={captionFadeSlider.flush}
                  onBlur={captionFadeSlider.flush}
                  aria-label={strings.overlay.captionFade}
                />
              </SettingRow>
            ) : null}
          </SettingGroup>

          {/* Section 3: Graphics Compatibility */}
          <SettingGroup title={strings.overlay.compatSection}>
            <SettingRow
              label={strings.overlay.compatTitle}
              description={strings.overlay.compatDesc}
              control={
                <Switch
                  checked={config.overlay.rendererCompatibilityMode}
                  aria-label={strings.overlay.compatTitle}
                  onCheckedChange={(v) =>
                    void onUpdateConfig({
                      overlay: { rendererCompatibilityMode: v },
                    })
                  }
                />
              }
            />
          </SettingGroup>
        </div>
      </div>
    </div>
  );
}

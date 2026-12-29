import { useEffect, useRef, type PointerEvent as ReactPointerEvent } from 'react';
import type { OverlayThemeId, PipelineState } from '../shared/types';
import { LiquidRingEngine } from './LiquidRingEngine';

export interface LiquidRingCanvasProps {
  size: number;
  theme: OverlayThemeId;
  opacity: number;
  reactivity: number;
  pipelineState?: PipelineState;
  paused?: boolean;
  /** Enables interactive click-to-splash & hold-to-pull pointer physics (Live Studio). */
  interactive?: boolean;
  /** True for frameless Overlay window (starts hidden, auto-dismisses to 0% CPU). */
  autoLifecycle?: boolean;
  rendererCompatibilityMode?: boolean;
  className?: string;
  onDismissComplete?: () => void;
  onEngineReady?: (engine: LiquidRingEngine | null) => void;
  onInteractionStart?: () => void;
}

/**
 * Reusable React wrapper mounting `LiquidRingEngine` onto a transparent WebGL2 canvas.
 * Shared identically between `OverlayApp` and `LiveStudioView`.
 * Never applies CSS `backdrop-filter` on the canvas or its container.
 */
export function LiquidRingCanvas({
  size,
  theme,
  opacity,
  reactivity,
  pipelineState,
  paused = false,
  interactive = false,
  autoLifecycle = false,
  rendererCompatibilityMode = false,
  className,
  onDismissComplete,
  onEngineReady,
  onInteractionStart,
}: LiquidRingCanvasProps) {
  const canvasRef = useRef<HTMLCanvasElement | null>(null);
  const engineRef = useRef<LiquidRingEngine | null>(null);
  const dismissCbRef = useRef(onDismissComplete);
  const pointerDownPosRef = useRef<{ x: number; y: number; downMs: number } | null>(null);

  dismissCbRef.current = onDismissComplete;

  useEffect(() => {
    const canvas = canvasRef.current;
    if (!canvas) return;

    const engine = new LiquidRingEngine(canvas, {
      theme,
      opacity,
      reactivity,
      rendererCompatibilityMode,
      autoLifecycle,
      onDismissComplete: () => {
        dismissCbRef.current?.();
      },
    });
    engine.setPaused(paused);
    if (pipelineState) {
      engine.setPipelineState(pipelineState);
    }

    engineRef.current = engine;
    onEngineReady?.(engine);

    return () => {
      onEngineReady?.(null);
      engine.dispose();
      engineRef.current = null;
    };
    // Mount engine once per canvas lifecycle; config updates flow imperatively below.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [autoLifecycle]);

  useEffect(() => {
    engineRef.current?.setConfig({
      theme,
      opacity,
      reactivity,
      rendererCompatibilityMode,
    });
  }, [theme, opacity, reactivity, rendererCompatibilityMode]);

  useEffect(() => {
    engineRef.current?.setPaused(paused);
  }, [paused]);

  useEffect(() => {
    if (pipelineState) {
      engineRef.current?.setPipelineState(pipelineState);
    }
  }, [pipelineState]);

  useEffect(() => {
    engineRef.current?.resize();
  }, [size]);

  const toSimCoords = (
    e: ReactPointerEvent<HTMLCanvasElement>,
  ): { nx: number; ny: number } => {
    const rect = e.currentTarget.getBoundingClientRect();
    const nx = ((e.clientX - rect.left) / Math.max(1, rect.width)) * 2 - 1;
    const ny = -(((e.clientY - rect.top) / Math.max(1, rect.height)) * 2 - 1);
    return { nx, ny };
  };

  const handlePointerDown = (e: ReactPointerEvent<HTMLCanvasElement>): void => {
    if (!interactive || !engineRef.current) return;
    e.currentTarget.setPointerCapture(e.pointerId);
    const { nx, ny } = toSimCoords(e);
    pointerDownPosRef.current = { x: nx, y: ny, downMs: performance.now() };
    engineRef.current.setPointerPull(true, nx, ny);
    onInteractionStart?.();
  };

  const handlePointerMove = (e: ReactPointerEvent<HTMLCanvasElement>): void => {
    if (!interactive || !pointerDownPosRef.current || !engineRef.current) return;
    const { nx, ny } = toSimCoords(e);
    engineRef.current.setPointerPull(true, nx, ny);
  };

  const handlePointerEnd = (e: ReactPointerEvent<HTMLCanvasElement>): void => {
    if (!interactive || !pointerDownPosRef.current || !engineRef.current) return;
    const down = pointerDownPosRef.current;
    pointerDownPosRef.current = null;
    const { nx, ny } = toSimCoords(e);
    engineRef.current.setPointerPull(false, nx, ny);

    const moved = Math.hypot(nx - down.x, ny - down.y);
    const heldMs = performance.now() - down.downMs;
    if (moved < 0.14 && heldMs < 240) {
      engineRef.current.triggerSplash(nx, ny);
    }
  };

  return (
    <canvas
      ref={canvasRef}
      style={{
        width: `${size}px`,
        height: `${size}px`,
        display: 'block',
        background: 'transparent',
        touchAction: interactive ? 'none' : 'auto',
        cursor: interactive ? 'grab' : 'default',
      }}
      className={className}
      onPointerDown={interactive ? handlePointerDown : undefined}
      onPointerMove={interactive ? handlePointerMove : undefined}
      onPointerUp={interactive ? handlePointerEnd : undefined}
      onPointerCancel={interactive ? handlePointerEnd : undefined}
      aria-label="Btype Audio-Reactive Liquid Ring"
    />
  );
}

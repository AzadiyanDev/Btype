import { useCallback, useEffect, useRef, useState } from 'react';
import { LiquidRingCanvas } from '../liquid/LiquidRingCanvas';
import type { LiquidRingEngine } from '../liquid/LiquidRingEngine';
import {
  getConfig,
  hideOverlayWindow,
  isTauri,
  onConfigUpdated,
  onInjectionNotice,
  onOverlayLifecycle,
  onStateChanged,
  onTranscriptUpdate,
  startDictation,
  stopDictation,
  subscribeTelemetry,
} from '../shared/ipc';
import { telemetryStore } from '../shared/telemetryStore';
import {
  DEFAULT_APP_CONFIG,
  OVERLAY_RING_PX,
  type AppConfig,
  type InjectionNotice,
  type PipelineState,
} from '../shared/types';
import { CaptionPill } from './CaptionPill';

interface CaptionState {
  committed: string;
  draftOpen: string;
  draftTail: string;
  detectedLanguage: string | null;
}

const EMPTY_CAPTION: CaptionState = {
  committed: '',
  draftOpen: '',
  draftTail: '',
  detectedLanguage: null,
};

/**
 * Ultra-slim transparent frameless overlay entrypoint (`overlay.html`).
 * Zero `motion/react`, zero `lucide-react`, zero Studio imports.
 * Audio telemetry streams at 60 Hz strictly into mutable `telemetryStore` (0 React re-renders).
 */
export function OverlayApp() {
  const [config, setConfig] = useState<AppConfig>(DEFAULT_APP_CONFIG);
  const [pipelineState, setPipelineState] = useState<PipelineState>('idle');
  const [caption, setCaption] = useState<CaptionState>(EMPTY_CAPTION);
  const [visible, setVisible] = useState(() => !isTauri());
  const [notice, setNotice] = useState<InjectionNotice | null>(null);

  const engineRef = useRef<LiquidRingEngine | null>(null);
  const noticeTimerRef = useRef<number | null>(null);
  const inTauri = isTauri();

  useEffect(() => {
    let active = true;
    const unlisteners: Array<() => void> = [];

    void getConfig()
      .then((cfg) => {
        if (active) setConfig(cfg);
      })
      .catch(() => {
        // Fallback to defaults if config fetch fails during early boot
      });

    void subscribeTelemetry((frame) => {
      // Zero-GC imperative write — never calls setState at 60 Hz
      telemetryStore.ingest(frame);
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    void onOverlayLifecycle((evt) => {
      if (!active) return;
      setVisible(evt.action === 'appear');
      if (evt.action === 'appear') {
        setCaption(EMPTY_CAPTION);
        setNotice(null);
        engineRef.current?.triggerAppear();
      } else if (evt.action === 'dismiss') {
        engineRef.current?.triggerDismiss(false);
      }
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    void onStateChanged((nextState) => {
      if (!active) return;
      telemetryStore.setState(nextState);
      setPipelineState(nextState);
      if (nextState === 'error') {
        engineRef.current?.triggerDismiss(true);
      } else {
        engineRef.current?.setPipelineState(nextState);
      }
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    void onTranscriptUpdate((delta) => {
      if (!active) return;
      setCaption({
        committed: delta.fullCommitted,
        draftOpen: delta.draftOpen,
        draftTail: delta.draftTail,
        detectedLanguage: delta.detectedLanguage,
      });
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    void onConfigUpdated((nextCfg) => {
      if (active) setConfig(nextCfg);
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    void onInjectionNotice((nextNotice) => {
      if (!active) return;
      setNotice(nextNotice);
      if (noticeTimerRef.current !== null) {
        window.clearTimeout(noticeTimerRef.current);
      }
      noticeTimerRef.current = window.setTimeout(() => {
        setNotice(null);
      }, 4500);
    }).then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    });

    return () => {
      active = false;
      if (noticeTimerRef.current !== null) {
        window.clearTimeout(noticeTimerRef.current);
      }
      for (const unsub of unlisteners) {
        unsub();
      }
    };
  }, []);

  const handleEngineReady = useCallback(
    (engine: LiquidRingEngine | null) => {
      engineRef.current = engine;
      // In standalone browser preview (`vite dev` opening overlay.html), appear immediately
      if (engine && !inTauri) {
        engine.triggerAppear();
      }
    },
    [inTauri],
  );

  const handleDismissComplete = useCallback(() => {
    setCaption(EMPTY_CAPTION);
    void hideOverlayWindow();
  }, []);

  const ringPx = OVERLAY_RING_PX[config.overlay.sizePreset] ?? OVERLAY_RING_PX.compact;

  return (
    <div
      className="vtot-overlay-stage"
      data-visible={visible}
      data-preview={!inTauri}
    >
      <div className="vtot-ring-shell" data-tauri-drag-region>
        <LiquidRingCanvas
          size={ringPx}
          theme={config.overlay.theme}
          opacity={config.overlay.opacity}
          reactivity={config.overlay.reactivity}
          rendererCompatibilityMode={config.overlay.rendererCompatibilityMode}
          pipelineState={pipelineState}
          autoLifecycle={true}
          interactive={!inTauri}
          onDismissComplete={handleDismissComplete}
          onEngineReady={handleEngineReady}
        />
      </div>

      <div className="vtot-caption-slot">
        <CaptionPill
          committed={caption.committed}
          draftOpen={caption.draftOpen}
          draftTail={caption.draftTail}
          detectedLanguage={caption.detectedLanguage}
          fallbackLanguage={config.stt.languageMode}
          isSpeaking={pipelineState === 'speaking'}
          enabled={config.overlay.showCaption}
          fadeDelayMs={config.overlay.captionFadeDelayMs}
        />

        {notice ? (
          <div className="vtot-notice-chip" role="alert">
            {notice.message}
          </div>
        ) : null}
      </div>

      {!inTauri ? (
        <div className="vtot-preview-bar">
          <button
            type="button"
            className="vtot-preview-btn"
            onClick={() => {
              engineRef.current?.triggerAppear();
              void startDictation('studio');
            }}
          >
            Speak
          </button>
          <button
            type="button"
            className="vtot-preview-btn"
            onClick={() => void stopDictation()}
          >
            Stop
          </button>
          <button
            type="button"
            className="vtot-preview-btn"
            onClick={() => engineRef.current?.triggerAppear()}
          >
            Appear
          </button>
          <button
            type="button"
            className="vtot-preview-btn"
            onClick={() => engineRef.current?.triggerDismiss(true)}
          >
            Error
          </button>
        </div>
      ) : null}
    </div>
  );
}

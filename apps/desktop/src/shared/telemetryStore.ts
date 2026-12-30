import type { AudioTelemetry, PipelineState } from './types';

export interface SmoothedTelemetry {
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

export type TelemetrySubscriber = (store: TelemetryStore) => void;

const RMS_ATTACK_MS = 25;
const RMS_RELEASE_MS = 160;
const LOW_ATTACK_MS = 35;
const LOW_RELEASE_MS = 210;
const MID_ATTACK_MS = 20;
const MID_RELEASE_MS = 140;
const HIGH_ATTACK_MS = 12;
const HIGH_RELEASE_MS = 110;

const STALE_TIMEOUT_MS = 220;

function smoothAsymmetric(
  current: number,
  target: number,
  dtMs: number,
  attackMs: number,
  releaseMs: number,
): number {
  const tau = target > current ? attackMs : releaseMs;
  const alpha = 1 - Math.exp(-dtMs / tau);
  return current + (target - current) * alpha;
}

function clamp01(v: number): number {
  return v <= 0 ? 0 : v >= 1 ? 1 : v;
}

/**
 * Mutable zero-GC singleton storing 60 Hz audio telemetry + asymmetric envelope smoothers.
 * Consumers (WebGL2 engine & imperative DOM VU meters) read directly or subscribe via
 * callbacks without triggering React `useState` re-renders at 60 Hz.
 */
export class TelemetryStore {
  public readonly latest: AudioTelemetry = {
    timestampMs: 0,
    rms: 0,
    low: 0,
    mid: 0,
    high: 0,
    vadActive: false,
    clipped: false,
    rnnoiseActive: true,
    state: 'idle',
    latencyMs: 0,
  };

  public readonly smoothed: SmoothedTelemetry = {
    rms: 0,
    low: 0,
    mid: 0,
    high: 0,
    vadActive: false,
    clipped: false,
    rnnoiseActive: true,
    state: 'idle',
    latencyMs: 0,
  };

  private lastIngestPerfMs = 0;
  private lastSmoothPerfMs = 0;
  private readonly subscribers = new Set<TelemetrySubscriber>();

  public ingest(frame: AudioTelemetry): void {
    const now = performance.now();
    const dtMs =
      this.lastSmoothPerfMs > 0
        ? Math.min(100, Math.max(1, now - this.lastSmoothPerfMs))
        : 16.667;
    this.lastIngestPerfMs = now;
    this.lastSmoothPerfMs = now;

    this.latest.timestampMs = frame.timestampMs;
    this.latest.rms = clamp01(frame.rms);
    this.latest.low = clamp01(frame.low);
    this.latest.mid = clamp01(frame.mid);
    this.latest.high = clamp01(frame.high);
    this.latest.vadActive = frame.vadActive;
    this.latest.clipped = frame.clipped;
    this.latest.rnnoiseActive = frame.rnnoiseActive;
    this.latest.state = frame.state;
    this.latest.latencyMs = frame.latencyMs;

    // Single-pass asymmetric smoothing on ingest (shared by imperative VU bars & WebGL)
    this.applySmoothingStep(
      dtMs,
      this.latest.rms,
      this.latest.low,
      this.latest.mid,
      this.latest.high,
    );

    this.smoothed.vadActive = this.latest.vadActive;
    this.smoothed.clipped = this.latest.clipped;
    this.smoothed.rnnoiseActive = this.latest.rnnoiseActive;
    this.smoothed.state = this.latest.state;
    this.smoothed.latencyMs = this.latest.latencyMs;

    this.notify();
  }

  /**
   * Returns single-pass smoothed audio envelope for WebGL rendering.
   * Skips redundant smoothing during steady 60 Hz ingestion (`<= 20 ms`), and
   * decays smoothly to zero when the telemetry stream pauses or goes stale.
   */
  public sample(dtSeconds: number): SmoothedTelemetry {
    const now = performance.now();
    const elapsedSinceIngest =
      this.lastIngestPerfMs > 0 ? now - this.lastIngestPerfMs : Infinity;
    const isStale =
      this.lastIngestPerfMs === 0 || elapsedSinceIngest > STALE_TIMEOUT_MS;

    if (isStale || elapsedSinceIngest > 20) {
      const dtMs =
        this.lastSmoothPerfMs > 0
          ? Math.min(100, Math.max(1, now - this.lastSmoothPerfMs))
          : Math.min(100, Math.max(1, dtSeconds * 1000));
      this.lastSmoothPerfMs = now;
      const targetRms = isStale ? 0 : this.latest.rms;
      const targetLow = isStale ? 0 : this.latest.low;
      const targetMid = isStale ? 0 : this.latest.mid;
      const targetHigh = isStale ? 0 : this.latest.high;

      this.applySmoothingStep(dtMs, targetRms, targetLow, targetMid, targetHigh);
      if (isStale) {
        this.smoothed.vadActive = false;
        this.smoothed.clipped = false;
      }
    }

    return this.smoothed;
  }

  public setState(state: PipelineState): void {
    this.latest.state = state;
    this.smoothed.state = state;
    if (state === 'idle') {
      this.latest.rms = 0;
      this.latest.low = 0;
      this.latest.mid = 0;
      this.latest.high = 0;
      this.latest.vadActive = false;
      this.latest.clipped = false;
      this.smoothed.rms = 0;
      this.smoothed.low = 0;
      this.smoothed.mid = 0;
      this.smoothed.high = 0;
      this.smoothed.vadActive = false;
      this.smoothed.clipped = false;
    }
    this.notify();
  }

  public reset(): void {
    this.latest.rms = 0;
    this.latest.low = 0;
    this.latest.mid = 0;
    this.latest.high = 0;
    this.latest.vadActive = false;
    this.latest.clipped = false;
    this.latest.state = 'idle';
    this.latest.latencyMs = 0;

    this.smoothed.rms = 0;
    this.smoothed.low = 0;
    this.smoothed.mid = 0;
    this.smoothed.high = 0;
    this.smoothed.vadActive = false;
    this.smoothed.clipped = false;
    this.smoothed.state = 'idle';
    this.smoothed.latencyMs = 0;

    this.lastIngestPerfMs = 0;
    this.lastSmoothPerfMs = 0;
    this.notify();
  }

  public subscribe(listener: TelemetrySubscriber): () => void {
    this.subscribers.add(listener);
    return () => {
      this.subscribers.delete(listener);
    };
  }

  private applySmoothingStep(
    dtMs: number,
    targetRms: number,
    targetLow: number,
    targetMid: number,
    targetHigh: number,
  ): void {
    this.smoothed.rms = smoothAsymmetric(
      this.smoothed.rms,
      targetRms,
      dtMs,
      RMS_ATTACK_MS,
      RMS_RELEASE_MS,
    );
    this.smoothed.low = smoothAsymmetric(
      this.smoothed.low,
      targetLow,
      dtMs,
      LOW_ATTACK_MS,
      LOW_RELEASE_MS,
    );
    this.smoothed.mid = smoothAsymmetric(
      this.smoothed.mid,
      targetMid,
      dtMs,
      MID_ATTACK_MS,
      MID_RELEASE_MS,
    );
    this.smoothed.high = smoothAsymmetric(
      this.smoothed.high,
      targetHigh,
      dtMs,
      HIGH_ATTACK_MS,
      HIGH_RELEASE_MS,
    );
  }

  private notify(): void {
    this.subscribers.forEach((cb) => {
      cb(this);
    });
  }
}

export const telemetryStore = new TelemetryStore();

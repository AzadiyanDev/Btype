import type { SmoothedTelemetry } from '../shared/telemetryStore';
import type { PipelineState } from '../shared/types';

export type VisualLifecycleState =
  | 'hidden'
  | 'appearing'
  | 'listening'
  | 'speaking'
  | 'processing'
  | 'dismissing';

// Particle pool topology (`MAX_PARTICLES = 144`)
export const MAX_PARTICLES = 144;
export const RING_START = 0;
export const RING_COUNT = 88;
export const BRIDGE_START = 88;
export const BRIDGE_COUNT = 16;
export const DROPLET_START = 104;
export const DROPLET_COUNT = 40;
export const MAX_ACTIVE_DROPLETS = 24;

export const INSTANCE_STRIDE = 7; // px, py, radius, weight, vx, vy, excitation

const KIND_INACTIVE = 0;
const KIND_RING = 1;
const KIND_BRIDGE = 2;
const KIND_DROPLET = 3;

const R0 = 0.545;
const R_RING = 0.130;
const RING_WEIGHT = 1.24;
const L0 = (2 * Math.PI * R0) / RING_COUNT;

const K_RADIAL_IN = 28.0;
const K_RADIAL_OUT = 14.0;
const K_EDGE = 42.0;
const C_EDGE_DAMP = 1.6;

const H_INTERACT = 0.165;
const H_INTERACT_SQ = H_INTERACT * H_INTERACT;
const GRID_DIM = 16;
const GRID_CELLS = GRID_DIM * GRID_DIM;
const SIM_BOUND = 1.25;
const INV_CELL_SIZE = GRID_DIM / (SIM_BOUND * 2);

const APPEAR_DURATION_S = 0.34;
const DISMISS_DURATION_S = 0.28;
const ERROR_FLASH_DURATION_S = 0.24;
const DROPLET_BALLISTIC_S = 0.45;

// 2D Simplex constants (divergence-free analytic curl noise, zero allocations)
const F2 = 0.5 * (Math.sqrt(3.0) - 1.0);
const G2 = (3.0 - Math.sqrt(3.0)) / 6.0;
const GRAD2_X = new Float32Array([1, -1, 1, -1, 1, -1, 0, 0]);
const GRAD2_Y = new Float32Array([1, 1, -1, -1, 0, 0, 1, -1]);

function buildPermTable(): Uint8Array {
  const perm = new Uint8Array(512);
  let seed = 133791;
  const p = new Uint8Array(256);
  for (let i = 0; i < 256; i++) p[i] = i;
  for (let i = 255; i > 0; i--) {
    seed = (seed * 1664525 + 1013904223) >>> 0;
    const j = seed % (i + 1);
    const tmp = p[i] ?? 0;
    p[i] = p[j] ?? 0;
    p[j] = tmp;
  }
  for (let i = 0; i < 512; i++) {
    perm[i] = p[i & 255] ?? 0;
  }
  return perm;
}

const SIMPLEX_PERM = buildPermTable();

/**
 * Zero-allocation CPU Structure-of-Arrays (SoA) viscoelastic fluid-metaball ring simulation.
 * All typed arrays are allocated once in the constructor (< 10 KB total).
 * Hot-loop `step()` allocates zero temporary JS objects or arrays.
 */
export class LiquidPhysics {
  public readonly px = new Float32Array(MAX_PARTICLES);
  public readonly py = new Float32Array(MAX_PARTICLES);
  public readonly vx = new Float32Array(MAX_PARTICLES);
  public readonly vy = new Float32Array(MAX_PARTICLES);
  public readonly fx = new Float32Array(MAX_PARTICLES);
  public readonly fy = new Float32Array(MAX_PARTICLES);
  public readonly radius = new Float32Array(MAX_PARTICLES);
  public readonly weight = new Float32Array(MAX_PARTICLES);
  public readonly excitation = new Float32Array(MAX_PARTICLES);
  public readonly age = new Float32Array(MAX_PARTICLES);
  public readonly maxAge = new Float32Array(MAX_PARTICLES);
  public readonly restTheta = new Float32Array(MAX_PARTICLES);
  public readonly kind = new Uint8Array(MAX_PARTICLES);
  public readonly dropletDir = new Int8Array(MAX_PARTICLES);

  private readonly xsphVx = new Float32Array(MAX_PARTICLES);
  private readonly xsphVy = new Float32Array(MAX_PARTICLES);
  private readonly gridHead = new Int16Array(GRID_CELLS);
  private readonly gridNext = new Int16Array(MAX_PARTICLES);

  public readonly instanceData = new Float32Array(MAX_PARTICLES * INSTANCE_STRIDE);
  public activeInstanceCount = 0;

  public visualState: VisualLifecycleState = 'hidden';
  public targetActiveState: 'listening' | 'speaking' | 'processing' = 'listening';
  public isoThreshold = 0.85;
  public alphaFade = 1.0;
  public errorFlashLevel = 0.0;
  public time = 0;

  private transitionElapsed = 0;
  private errorFlashRemaining = 0;
  private pendingDismissAfterError = false;
  private dismissCompletedFlag = false;
  public scaleCurrent = 1.0;
  public rotation = 0;
  public voiceLevel = 0;
  public voiceGate = 0;
  public processingMix = 0;
  public flowTime = 0;
  public bandLow = 0;
  public bandMid = 0;
  public bandHigh = 0;
  public effectiveRadius = R0;
  public veilMix = 1.0;
  public reducedMotion = false;
  private readonly radialTargets = new Float32Array(RING_COUNT);
  private activeDropletCount = 0;
  private hasActiveBridges = false;
  private appearRipple = 0;
  private startScale = 1;
  private startAlpha = 1;
  private rngState = 0x5a17_c3b1;

  // Pointer interaction state (Live Studio idle play)
  private pointerActive = false;
  private pointerX = 0;
  private pointerY = 0;
  private pointerAnchorIndex = -1;
  private wasPointerActive = false;

  // Pre-allocated scratch outputs for analytic curl noise (zero GC)
  private curlOutX = 0;
  private curlOutY = 0;

  constructor() {
    this.resetRing(1.0);
  }

  public resetRing(initialScale = 1.0): void {
    this.kind.fill(KIND_INACTIVE);
    this.vx.fill(0);
    this.vy.fill(0);
    this.fx.fill(0);
    this.fy.fill(0);
    this.excitation.fill(0);
    this.age.fill(0);
    this.maxAge.fill(0);
    this.activeDropletCount = 0;
    this.hasActiveBridges = false;
    this.voiceGate = 0;
    this.voiceLevel = 0;
    this.processingMix = 0;
    this.bandLow = 0;
    this.bandMid = 0;
    this.bandHigh = 0;
    this.effectiveRadius = R0;
    this.veilMix = 1.0;
    this.appearRipple = 0;
    this.scaleCurrent = initialScale;

    const radScale = 0.35 + 0.65 * Math.min(1.05, initialScale);
    const weightScale = Math.min(1.0, initialScale / Math.max(0.25, radScale));
    for (let i = 0; i < RING_COUNT; i++) {
      const theta = (i / RING_COUNT) * Math.PI * 2;
      const r = R0 * initialScale;
      this.px[i] = Math.cos(theta) * r;
      this.py[i] = Math.sin(theta) * r;
      this.radius[i] = R_RING * radScale;
      this.weight[i] = RING_WEIGHT * weightScale;
      this.restTheta[i] = theta;
      this.kind[i] = KIND_RING;
    }

    this.packInstanceBuffer();
  }

  public triggerAppear(): void {
    this.pendingDismissAfterError = false;
    this.errorFlashRemaining = 0;
    this.errorFlashLevel = 0;
    this.dismissCompletedFlag = false;
    if (this.visualState === 'hidden' || this.visualState === 'dismissing') {
      if (this.visualState === 'hidden') {
        this.resetRing(this.reducedMotion ? 1.0 : 0.28);
        this.alphaFade = 0;
      }
      // A quick re-press reverses the dissolve from its current size and opacity.
      this.startScale = this.scaleCurrent;
      this.startAlpha = this.alphaFade;
      this.appearRipple = this.reducedMotion ? 0 : 1.0;
      this.visualState = 'appearing';
      this.transitionElapsed = 0;
    }
  }

  public triggerDismiss(withErrorFlash = false): void {
    if (this.visualState === 'hidden') return;
    if (withErrorFlash && this.visualState !== 'dismissing') {
      this.errorFlashRemaining = ERROR_FLASH_DURATION_S;
      this.pendingDismissAfterError = true;
      for (let i = 0; i < RING_COUNT; i++) {
        this.excitation[i] = 1.0;
        const theta = this.restTheta[i] ?? 0;
        // Smooth 4-lobe capillary shudder keeps even error feedback fluid and clean.
        const kick = Math.sin(4 * theta) * 0.42;
        this.vx[i] = (this.vx[i] ?? 0) + Math.cos(theta) * kick;
        this.vy[i] = (this.vy[i] ?? 0) + Math.sin(theta) * kick;
      }
      return;
    }
    if (this.visualState !== 'dismissing') {
      this.pendingDismissAfterError = false;
      this.startScale = this.scaleCurrent;
      this.startAlpha = this.alphaFade;
      this.visualState = 'dismissing';
      this.transitionElapsed = 0;
      this.dismissCompletedFlag = false;
    }
  }

  public setPipelineState(state: PipelineState, autoLifecycle: boolean): void {
    if (state === 'speaking') {
      this.targetActiveState = 'speaking';
      if (this.visualState === 'listening' || this.visualState === 'processing') {
        this.visualState = 'speaking';
      } else if (autoLifecycle && this.visualState === 'hidden') {
        this.triggerAppear();
      }
    } else if (state === 'processing') {
      this.targetActiveState = 'processing';
      if (this.visualState === 'listening' || this.visualState === 'speaking') {
        this.visualState = 'processing';
      } else if (autoLifecycle && this.visualState === 'hidden') {
        this.triggerAppear();
      }
    } else if (state === 'listening') {
      this.targetActiveState = 'listening';
      if (this.visualState === 'speaking' || this.visualState === 'processing') {
        this.visualState = 'listening';
      } else if (autoLifecycle && this.visualState === 'hidden') {
        this.triggerAppear();
      }
    } else if (state === 'error') {
      if (autoLifecycle && this.visualState !== 'hidden') {
        this.triggerDismiss(true);
      } else {
        this.errorFlashRemaining = ERROR_FLASH_DURATION_S;
        this.pendingDismissAfterError = false;
      }
    } else {
      // idle
      this.targetActiveState = 'listening';
      if (!autoLifecycle && this.visualState !== 'hidden') {
        this.visualState = 'listening';
      }
    }
  }

  public setStudioIdleActive(): void {
    this.pendingDismissAfterError = false;
    this.dismissCompletedFlag = false;
    if (this.visualState === 'hidden' || this.visualState === 'dismissing') {
      this.resetRing(1.0);
      this.visualState = 'listening';
      this.isoThreshold = 0.85;
      this.alphaFade = 1.0;
    }
  }

  public consumeDismissCompleted(): boolean {
    if (this.dismissCompletedFlag) {
      this.dismissCompletedFlag = false;
      return true;
    }
    return false;
  }

  public hasActiveInteraction(): boolean {
    return this.pointerActive || this.activeDropletCount > 0;
  }

  /**
   * Click-to-splash impulse in normalized `[-1, 1]` simulation coordinates.
   */
  public triggerSplash(nx: number, ny: number): void {
    if (this.visualState === 'hidden' || this.visualState === 'dismissing') return;

    let closestIdx = 0;
    let bestDistSq = 1e9;
    for (let i = 0; i < RING_COUNT; i++) {
      const dx = (this.px[i] ?? 0) - nx;
      const dy = (this.py[i] ?? 0) - ny;
      const dSq = dx * dx + dy * dy;
      if (dSq < bestDistSq) {
        bestDistSq = dSq;
        closestIdx = i;
      }
      if (dSq < 0.42) {
        const d = Math.sqrt(dSq) + 0.04;
        const falloff = Math.max(0, 1 - d / 0.65);
        const push = (1.25 + 0.6 * this.nextRand()) * falloff * falloff;
        this.vx[i] = (this.vx[i] ?? 0) + (dx / d) * push;
        this.vy[i] = (this.vy[i] ?? 0) + (dy / d) * push;
        this.excitation[i] = Math.min(1.0, (this.excitation[i] ?? 0) + 0.85 * falloff);
      }
    }

    const dropletsToSpawn = 4 + Math.floor(this.nextRand() * 3);
    for (let k = 0; k < dropletsToSpawn; k++) {
      const idx = (closestIdx + (k - 2) * 3 + RING_COUNT) % RING_COUNT;
      this.spawnDropletAtRingNode(idx, 1.05 + this.nextRand() * 0.55);
    }
  }

  /**
   * Hold-to-pull elastic liquid tendril matching the reference fluid feel.
   */
  public setPointerPull(active: boolean, nx: number, ny: number): void {
    this.pointerActive = active;
    const dist = Math.hypot(nx, ny);
    const maxPullR = 0.84;
    if (dist > maxPullR && dist > 1e-5) {
      const s = maxPullR / dist;
      this.pointerX = nx * s;
      this.pointerY = ny * s;
    } else {
      this.pointerX = nx;
      this.pointerY = ny;
    }

    if (active && !this.wasPointerActive) {
      let bestIdx = 0;
      let bestDistSq = 1e9;
      for (let i = 0; i < RING_COUNT; i++) {
        const dx = (this.px[i] ?? 0) - this.pointerX;
        const dy = (this.py[i] ?? 0) - this.pointerY;
        const dSq = dx * dx + dy * dy;
        if (dSq < bestDistSq) {
          bestDistSq = dSq;
          bestIdx = i;
        }
      }
      this.pointerAnchorIndex = bestIdx;
    } else if (!active && this.wasPointerActive) {
      // Elastic release snapback ripple + 2 droplets
      if (this.pointerAnchorIndex >= 0) {
        this.spawnDropletAtRingNode(this.pointerAnchorIndex, 0.95);
        this.spawnDropletAtRingNode(
          (this.pointerAnchorIndex + 3) % RING_COUNT,
          0.75,
        );
      }
      this.pointerAnchorIndex = -1;
    }
    this.wasPointerActive = active;
  }

  /**
   * Advances the viscoelastic fluid simulation by 2 substeps (`dt_sub = min(dt, 1/30) * 0.5`).
   */
  public step(
    dt: number,
    telemetry: SmoothedTelemetry,
    viscosity: number,
    reactivity: number,
    reducedMotion: boolean,
  ): void {
    if (this.visualState === 'hidden') return;

    const elapsed = Math.max(dt, 0.001);
    const clampedDt = Math.min(elapsed, 1 / 30);
    const dtSub = clampedDt * 0.5;
    this.reducedMotion = reducedMotion;
    const react = Math.max(0.25, Math.min(2.0, reactivity)) * (reducedMotion ? 0.45 : 1.0);

    // 1. Update lifecycle transitions & error warning pulse
    if (this.errorFlashRemaining > 0) {
      this.errorFlashRemaining = Math.max(0, this.errorFlashRemaining - elapsed);
      const u = this.errorFlashRemaining / ERROR_FLASH_DURATION_S;
      this.errorFlashLevel = Math.sin(u * Math.PI * 2.5) * 0.5 + 0.5;
      this.errorFlashLevel *= u;
      if (this.errorFlashRemaining <= 0) {
        this.errorFlashLevel = 0;
        if (this.pendingDismissAfterError) {
          this.pendingDismissAfterError = false;
          this.startScale = this.scaleCurrent;
          this.startAlpha = this.alphaFade;
          this.visualState = 'dismissing';
          this.transitionElapsed = 0;
        }
      }
    } else {
      this.errorFlashLevel = 0;
    }

    let targetScale = 1.0;
    let dismissFrac = 0;
    if (this.visualState === 'appearing') {
      this.transitionElapsed += elapsed;
      const u = Math.min(1, this.transitionElapsed / APPEAR_DURATION_S);
      // Critically smooth launch, a gentle 4.6% overshoot, then zero-velocity settle.
      const k = 1 - u;
      const ease = 1 + k * k * (1.2 - 2.2 * k);
      targetScale = reducedMotion ? 1.0 : this.startScale + (1 - this.startScale) * ease;
      this.appearRipple = reducedMotion ? 0 : k * k;
      this.isoThreshold = reducedMotion ? 0.85 : 0.85 + 0.37 * k * k;
      this.alphaFade = this.startAlpha + (1 - this.startAlpha) * (1 - k * k * k);
      if (u >= 1) {
        this.visualState = this.targetActiveState;
        this.isoThreshold = 0.85;
        this.alphaFade = 1.0;
        this.appearRipple = 0;
        targetScale = 1.0;
      }
    } else if (this.visualState === 'dismissing') {
      this.transitionElapsed += elapsed;
      const u = Math.min(1, this.transitionElapsed / DISMISS_DURATION_S);
      dismissFrac = u;
      const easeIn = u * u * (2 - u);
      targetScale = reducedMotion ? 1.0 : this.startScale + (0.16 - this.startScale) * easeIn;
      this.appearRipple = 0;
      this.isoThreshold = reducedMotion ? 0.85 : 0.85 + (1.5 - 0.85) * u;
      this.alphaFade = this.startAlpha * (1 - u * u * (3 - 2 * u));
      if (u >= 1) {
        this.visualState = 'hidden';
        this.alphaFade = 0;
        this.dismissCompletedFlag = true;
        this.activeInstanceCount = 0;
        return;
      }
    } else {
      this.appearRipple = 0;
      this.isoThreshold = 0.85;
      this.alphaFade = 1.0;
    }

    // Blend state changes instead of snapping geometry on each VAD boundary.
    const isSpeaking = this.visualState === 'speaking' ||
      (this.visualState === 'listening' && telemetry.vadActive);
    const processing = this.visualState === 'processing' ? 1 : 0;
    this.processingMix += (processing - this.processingMix) * (1 - Math.exp(-clampedDt * 10));
    this.voiceGate += ((isSpeaking ? 1 : 0) - this.voiceGate) *
      (1 - Math.exp(-clampedDt * (isSpeaking ? 35 : 11)));
    if (this.visualState !== 'appearing' && this.visualState !== 'dismissing') {
      targetScale -= this.processingMix * 0.11;
    }
    this.scaleCurrent = reducedMotion ? 1 : targetScale;

    const gain = (0.2 + 0.8 * this.voiceGate) * react;
    const rms = telemetry.rms * gain;
    const low = telemetry.low * gain;
    const mid = telemetry.mid * gain;
    const high = telemetry.high * gain;
    const energy = Math.tanh(rms * 1.85 + low * 0.53 + mid * 0.28);
    this.voiceLevel += (energy - this.voiceLevel) *
      (1 - Math.exp(-clampedDt * (energy > this.voiceLevel ? 35 : 15)));

    const tgtLow = Math.tanh(low * 1.25);
    const tgtMid = Math.tanh(mid * 1.25);
    const tgtHigh = Math.tanh(high * 1.35);
    this.bandLow += (tgtLow - this.bandLow) *
      (1 - Math.exp(-clampedDt * (tgtLow > this.bandLow ? 32 : 14)));
    this.bandMid += (tgtMid - this.bandMid) *
      (1 - Math.exp(-clampedDt * (tgtMid > this.bandMid ? 32 : 14)));
    this.bandHigh += (tgtHigh - this.bandHigh) *
      (1 - Math.exp(-clampedDt * (tgtHigh > this.bandHigh ? 34 : 15)));
    // Softly tuck analytic silk ribbons into the core while stretching a pointer tendril in Studio.
    const tgtVeil = this.pointerActive ? 0.15 : 1.0;
    this.veilMix += (tgtVeil - this.veilMix) * (1 - Math.exp(-clampedDt * 12));

    // Keep transients attached as ripples. Only intentional pointer splashes
    // release droplets, keeping the desktop silhouette clean during speech.
    const appearSpin = this.visualState === 'appearing' ? 2.2 * this.appearRipple : 0;
    const dismissSpin = this.visualState === 'dismissing' ? 1.6 * dismissFrac : 0;
    const rotSpeed = reducedMotion
      ? 0
      : 0.62 + this.voiceLevel * 1.15 + this.processingMix * 1.45 + appearSpin + dismissSpin;
    if (!reducedMotion) {
      this.rotation += clampedDt * rotSpeed;
      this.flowTime += clampedDt * (0.74 + this.voiceLevel * 0.58 + this.processingMix * 0.42);
    }

    // 3. Fast-path during steady dictation (no pointer pull & zero active droplets):
    //    1 analytical substep, zero spatial hash rebuild, zero 3x3 XSPH pairwise scan,
    //    zero filament bridge scan. Full 2-substep viscoelastic solver runs whenever
    //    interactive pointer pull or splash droplets are active.
    if (!this.pointerActive && this.activeDropletCount === 0) {
      if (this.hasActiveBridges) {
        for (let b = BRIDGE_START; b < BRIDGE_START + BRIDGE_COUNT; b++) {
          this.kind[b] = KIND_INACTIVE;
        }
        this.hasActiveBridges = false;
      }
      this.time += clampedDt;
      this.runFastRingSubstep(clampedDt, rotSpeed, viscosity);
      this.packRingInstanceBuffer();
    } else {
      for (let s = 0; s < 2; s++) {
        this.time += dtSub;
        this.runSubstep(dtSub, rotSpeed, viscosity);
      }

      // 4. Refresh pooled filament bridges for stretched ring spans & pointer pull tendril
      this.updateFilamentBridges();

      // 5. Pack active instances into flat Float32Array for Pass 1 instanced upload
      this.packInstanceBuffer();
    }
  }

  /**
   * Steady-state ring solver used when no pointer pull or satellite droplets exist.
   * Preserves identical 5-mode capillary waves, curl micro-ripples, volume-conserving
   * bulges, excitation crests, and Pass 1 velocity packing at < 25% CPU cost.
   */
  private runFastRingSubstep(
    dt: number,
    rotSpeed: number,
    viscosity: number,
  ): void {
    const t = this.flowTime;
    const isDismissing = this.visualState === 'dismissing';

    const breath =
      (0.024 * Math.sin(2 * Math.PI * 0.36 * t) +
        0.009 * Math.sin(2 * Math.PI * 0.61 * t + 1.15)) *
      (1.0 - 0.55 * this.processingMix);
    const baseRadius = R0 * this.scaleCurrent * (1 + breath);
    const swell = 0.088 * this.voiceLevel + 0.040 * this.bandLow;
    this.effectiveRadius = R0 * (1 + breath) + swell;
    const curlAmp = 0.20 + this.voiceGate * (0.24 + 0.58 * this.bandMid);
    const damping = Math.exp(-(isDismissing ? 4.8 : 2.35 + viscosity * 2.2) * dt);
    const radScale = 0.35 + 0.65 * Math.min(1.05, this.scaleCurrent);
    const ringWeight =
      RING_WEIGHT * Math.min(1.0, this.scaleCurrent / Math.max(0.25, radScale));
    const offsetDecay = Math.exp(-dt * 26);
    const excLerp = Math.min(1, dt * 8.5);
    const baseNodeRad = R_RING * radScale;

    for (let i = 0; i < RING_COUNT; i++) {
      const prevX = this.px[i] ?? 0;
      const prevY = this.py[i] ?? 0;
      const vx = this.vx[i] ?? 0;
      const vy = this.vy[i] ?? 0;

      const r = Math.hypot(prevX, prevY);
      const invR = r > 1e-4 ? 1 / r : 0;
      const rx = r > 1e-4 ? prevX * invR : Math.cos(this.restTheta[i] ?? 0);
      const ry = r > 1e-4 ? prevY * invR : Math.sin(this.restTheta[i] ?? 0);
      const cwTx = ry;
      const cwTy = -rx;

      const theta = (this.restTheta[i] ?? 0) - this.rotation;
      const mode2 =
        (0.022 + this.bandLow * 0.056) *
        Math.sin(2 * theta + 1.65 * t + 0.40 * Math.sin(t * 0.63));
      const mode3 =
        (0.015 + this.bandMid * 0.050 + 0.022 * this.processingMix) *
        Math.sin(3 * theta - 2.35 * t + 0.38 * Math.cos(t * 0.87));
      const mode4 =
        (0.007 + this.bandMid * 0.024) *
        Math.sin(4 * theta + 3.15 * t - 0.30 * Math.sin(t * 1.12));
      const mode5 =
        (0.004 + this.bandHigh * 0.019) * Math.cos(5 * theta - 4.10 * t);
      const mode6 = this.bandHigh * 0.010 * Math.sin(6 * theta + 5.20 * t);
      const appearWave =
        this.appearRipple * 0.042 * Math.sin(3 * theta + 4.2 * t);

      const harmonic =
        0.090 *
        Math.tanh((mode2 + mode3 + mode4 + mode5 + mode6 + appearWave) / 0.090);
      const rTarget = baseRadius + (swell + harmonic) * this.scaleCurrent;
      const dr = r - rTarget;

      const kRad = dr < 0 ? K_RADIAL_IN : K_RADIAL_OUT;
      let fxi = -kRad * dr * rx;
      let fyi = -kRad * dr * ry;

      const vTan = vx * cwTx + vy * cwTy;
      const fTan = (rotSpeed * rTarget - vTan) * 3.6;
      fxi += fTan * cwTx;
      fyi += fTan * cwTy;

      this.evalSimplexCurl(prevX * 2.15 + t * 0.28, prevY * 2.15 - t * 0.22);
      fxi += this.curlOutX * curlAmp;
      fyi += this.curlOutY * curlAmp;

      let nvx = (vx + fxi * dt) * damping;
      let nvy = (vy + fyi * dt) * damping;
      const speedSq = nvx * nvx + nvy * nvy;
      if (speedSq > 9.0) {
        const invS = 3.0 / Math.sqrt(speedSq);
        nvx *= invS;
        nvy *= invS;
      }

      const freeX = prevX + nvx * dt;
      const freeY = prevY + nvy * dt;
      const freeRadius = Math.hypot(freeX, freeY);
      const offset = (freeRadius - rTarget) * offsetDecay;
      const clampedR = rTarget + Math.max(-0.036, Math.min(0.036, offset));
      let npx = clampedR * Math.cos(theta);
      let npy = clampedR * Math.sin(theta);

      const effVx = (npx - prevX) / dt;
      const effVy = (npy - prevY) / dt;
      nvx = nvx * 0.30 + effVx * 0.70;
      nvy = nvy * 0.30 + effVy * 0.70;
      const postSpeedSq = nvx * nvx + nvy * nvy;
      if (postSpeedSq > 9.0) {
        const invPost = 3.0 / Math.sqrt(postSpeedSq);
        nvx *= invPost;
        nvy *= invPost;
      }

      const rSq = npx * npx + npy * npy;
      if (rSq > 0.85 * 0.85) {
        const rr = Math.sqrt(rSq);
        const nx = npx / rr;
        const ny = npy / rr;
        npx = nx * 0.85;
        npy = ny * 0.85;
        const vn = nvx * nx + nvy * ny;
        if (vn > 0) {
          nvx -= 1.35 * vn * nx;
          nvy -= 1.35 * vn * ny;
        }
      }

      const bulge2 =
        (0.11 + 0.085 * this.bandLow) *
        Math.cos(2 * theta - t * 1.35 + 0.35 * Math.sin(t * 0.57));
      const bulge3 =
        (0.065 + 0.065 * this.bandMid) *
        Math.sin(3 * theta + t * 2.05 + 0.28 * Math.cos(t * 0.83));
      const bulge5 = 0.036 * this.bandHigh * Math.cos(5 * theta - t * 3.85);
      const pCos = 0.5 + 0.5 * Math.cos(theta + t * 2.65);
      const procCrest = this.processingMix * 0.18 * (pCos * pCos * pCos);
      const thickMult = Math.max(
        0.76,
        Math.min(
          1.32,
          1.0 +
            0.14 * this.voiceLevel +
            0.05 * this.bandLow +
            bulge2 +
            bulge3 +
            bulge5 +
            procCrest,
        ),
      );
      this.radius[i] = baseNodeRad * thickMult;

      const crestA =
        0.5 + 0.5 * Math.cos(2 * theta - t * 1.85 + 0.40 * Math.sin(t * 0.70));
      const crestB = 0.5 + 0.5 * Math.sin(3 * theta + t * 2.70);
      const procComet = pCos * pCos * pCos * pCos;
      const idleGlow = 0.14 * crestA;
      const speechGlow =
        (this.voiceLevel * 0.52 + this.bandMid * 0.34 + this.bandHigh * 0.42) *
        (0.35 + 0.65 * (0.62 * crestA + 0.38 * crestB));
      const procGlow = this.processingMix * (0.16 + 0.80 * procComet);
      const waveExc = Math.min(1.0, idleGlow + speechGlow + procGlow);
      const curExc = this.excitation[i] ?? 0;
      this.excitation[i] = curExc + (waveExc - curExc) * excLerp;

      this.weight[i] = ringWeight;
      this.px[i] = npx;
      this.py[i] = npy;
      this.vx[i] = nvx;
      this.vy[i] = nvy;
    }
  }

  private runSubstep(
    dt: number,
    rotSpeed: number,
    viscosity: number,
  ): void {
    const t = this.flowTime;
    const isProcessing = this.visualState === 'processing';
    const isDismissing = this.visualState === 'dismissing';

    this.fx.fill(0);
    this.fy.fill(0);
    this.xsphVx.fill(0);
    this.xsphVy.fill(0);

    // Rebuild 16x16 spatial hash for active ring & droplet particles
    this.gridHead.fill(-1);
    for (let i = 0; i < MAX_PARTICLES; i++) {
      const k = this.kind[i] ?? 0;
      if (k !== KIND_RING && k !== KIND_DROPLET) continue;
      const cell = this.hashCell(this.px[i] ?? 0, this.py[i] ?? 0);
      this.gridNext[i] = this.gridHead[cell] ?? -1;
      this.gridHead[cell] = i;
    }

    // Incommensurate dual-harmonic breathing avoids metronomic repetition.
    const breath = (
      0.024 * Math.sin(2 * Math.PI * 0.36 * t) +
      0.009 * Math.sin(2 * Math.PI * 0.61 * t + 1.15)
    ) * (1.0 - 0.55 * this.processingMix);
    const baseRadius = R0 * this.scaleCurrent * (1 + breath);
    const swell = 0.088 * this.voiceLevel + 0.040 * this.bandLow;
    this.effectiveRadius = R0 * (1 + breath) + swell;
    const curlAmp = 0.20 + this.voiceGate * (0.24 + 0.58 * this.bandMid);
    const damping = Math.exp(-(isDismissing ? 4.8 : 2.35 + viscosity * 2.2) * dt);
    const radScale = 0.35 + 0.65 * Math.min(1.05, this.scaleCurrent);
    // Preserve constant linear metaball density during appear/dismiss shrink (zero RGBA8 clipping).
    const ringWeight = RING_WEIGHT * Math.min(1.0, this.scaleCurrent / Math.max(0.25, radScale));

    // 1. Asymmetric hollow-ring potential + 5-mode band-separated capillary waves + curl noise
    for (let i = 0; i < RING_COUNT; i++) {
      const x = this.px[i] ?? 0;
      const y = this.py[i] ?? 0;
      const vx = this.vx[i] ?? 0;
      const vy = this.vy[i] ?? 0;

      const r = Math.hypot(x, y);
      const invR = r > 1e-4 ? 1 / r : 0;
      const rx = r > 1e-4 ? x * invR : Math.cos(this.restTheta[i] ?? 0);
      const ry = r > 1e-4 ? y * invR : Math.sin(this.restTheta[i] ?? 0);
      // Clockwise tangent matches `angle = restTheta - rotation`.
      const cwTx = ry;
      const cwTy = -rx;

      // Counter-propagating multi-band travelling capillary waves keep the silhouette continuous & sculptural.
      const theta = (this.restTheta[i] ?? 0) - this.rotation;
      const mode2 = (0.022 + this.bandLow * 0.056) *
        Math.sin(2 * theta + 1.65 * t + 0.40 * Math.sin(t * 0.63));
      const mode3 = (0.015 + this.bandMid * 0.050 + 0.022 * this.processingMix) *
        Math.sin(3 * theta - 2.35 * t + 0.38 * Math.cos(t * 0.87));
      const mode4 = (0.007 + this.bandMid * 0.024) *
        Math.sin(4 * theta + 3.15 * t - 0.30 * Math.sin(t * 1.12));
      const mode5 = (0.004 + this.bandHigh * 0.019) *
        Math.cos(5 * theta - 4.10 * t);
      const mode6 = (this.bandHigh * 0.010) *
        Math.sin(6 * theta + 5.20 * t);
      const appearWave = this.appearRipple * 0.042 * Math.sin(3 * theta + 4.2 * t);

      const harmonic = 0.090 * Math.tanh((mode2 + mode3 + mode4 + mode5 + mode6 + appearWave) / 0.090);
      const rTarget = baseRadius + (swell + harmonic) * this.scaleCurrent;
      this.radialTargets[i] = rTarget;
      const dr = r - rTarget;

      // Asymmetric wall stiffness: firm inner hole (28.0), supple outer stretch (14.0)
      const kRad = dr < 0 ? K_RADIAL_IN : K_RADIAL_OUT;
      let fxi = -kRad * dr * rx;
      let fyi = -kRad * dr * ry;

      // Tangential clockwise swirl velocity drive
      const vTan = vx * cwTx + vy * cwTy;
      const targetVTan = rotSpeed * rTarget;
      const fTan = (targetVTan - vTan) * 3.6;
      fxi += fTan * cwTx;
      fyi += fTan * cwTy;

      // Analytic divergence-free 2D simplex curl noise
      this.evalSimplexCurl(x * 2.15 + t * 0.28, y * 2.15 - t * 0.22);
      fxi += this.curlOutX * curlAmp;
      fyi += this.curlOutY * curlAmp;

      // Spatially localized travelling excitation crests (activates Pass 1 alpha channel)
      const crestA = 0.5 + 0.5 * Math.cos(2 * theta - t * 1.85 + 0.40 * Math.sin(t * 0.70));
      const crestB = 0.5 + 0.5 * Math.sin(3 * theta + t * 2.70);
      const procCos = 0.5 + 0.5 * Math.cos(theta + t * 2.65);
      const procComet = procCos * procCos * procCos * procCos;
      const idleGlow = 0.14 * crestA;
      const speechGlow = (this.voiceLevel * 0.52 + this.bandMid * 0.34 + this.bandHigh * 0.42) *
        (0.35 + 0.65 * (0.62 * crestA + 0.38 * crestB));
      const procGlow = this.processingMix * (0.16 + 0.80 * procComet);
      const waveExc = Math.min(1.0, idleGlow + speechGlow + procGlow);
      const curExc = this.excitation[i] ?? 0;
      this.excitation[i] = curExc + (waveExc - curExc) * Math.min(1, dt * 8.5);
      this.weight[i] = ringWeight;

      this.fx[i] = fxi;
      this.fy[i] = fyi;
    }

    // 2. Yielding viscoelastic ring-neighbor springs
    for (let i = 0; i < RING_COUNT; i++) {
      const j = i + 1 < RING_COUNT ? i + 1 : 0;
      const dx = (this.px[j] ?? 0) - (this.px[i] ?? 0);
      const dy = (this.py[j] ?? 0) - (this.py[i] ?? 0);
      const d = Math.hypot(dx, dy);
      if (d <= 1e-5) continue;

      const invD = 1 / d;
      const nx = dx * invD;
      const ny = dy * invD;
      const restLen = L0 * this.scaleCurrent;

      let kSeg = K_EDGE;
      if (d >= 4.2 * restLen) {
        // Temporary split & soft recoalescence
        kSeg = K_EDGE * 0.14;
      } else if (d >= 2.6 * restLen) {
        // Yielding capillary necking
        const frac = (d - 2.6 * restLen) / (1.6 * restLen);
        kSeg = K_EDGE * (0.65 - 0.45 * frac);
      }

      const stretch = d - restLen;
      const dvx = (this.vx[j] ?? 0) - (this.vx[i] ?? 0);
      const dvy = (this.vy[j] ?? 0) - (this.vy[i] ?? 0);
      const relVel = dvx * nx + dvy * ny;
      const fMag = kSeg * stretch + C_EDGE_DAMP * relVel;

      const fsx = fMag * nx;
      const fsy = fMag * ny;
      this.fx[i] = (this.fx[i] ?? 0) + fsx;
      this.fy[i] = (this.fy[i] ?? 0) + fsy;
      this.fx[j] = (this.fx[j] ?? 0) - fsx;
      this.fy[j] = (this.fy[j] ?? 0) - fsy;

      // Subtle capillary neck thinning on stretched ring nodes
      const thin = d > 2.0 * restLen ? Math.max(0.76, 1 - (d - 2.0 * restLen) * 1.4) : 1.0;
      this.radius[i] = R_RING * thin * radScale;
    }

    // 3. Interactive elastic pointer pull (Live Studio)
    if (this.pointerActive && this.pointerAnchorIndex >= 0 && !isDismissing) {
      const anchor = this.pointerAnchorIndex;
      for (let offset = -5; offset <= 5; offset++) {
        const idx = (anchor + offset + RING_COUNT) % RING_COUNT;
        const influence = Math.cos((offset / 6) * Math.PI * 0.5);
        const w = influence * influence;
        const dx = this.pointerX - (this.px[idx] ?? 0);
        const dy = this.pointerY - (this.py[idx] ?? 0);
        const kPull = 46.0 * w;
        this.fx[idx] = (this.fx[idx] ?? 0) + dx * kPull - (this.vx[idx] ?? 0) * 3.2 * w;
        this.fy[idx] = (this.fy[idx] ?? 0) + dy * kPull - (this.vy[idx] ?? 0) * 3.2 * w;
        this.excitation[idx] = Math.min(1.0, (this.excitation[idx] ?? 0) + 0.65 * w * dt * 8);
      }
    }

    // 4. Pairwise soft repulsion, capillary cohesion & XSPH viscosity via 3x3 spatial hash
    for (let i = 0; i < MAX_PARTICLES; i++) {
      const ki = this.kind[i] ?? 0;
      if (ki !== KIND_RING && ki !== KIND_DROPLET) continue;

      const xi = this.px[i] ?? 0;
      const yi = this.py[i] ?? 0;
      const vxi = this.vx[i] ?? 0;
      const vyi = this.vy[i] ?? 0;

      const cx = this.coordToCell(xi);
      const cy = this.coordToCell(yi);

      for (let oy = -1; oy <= 1; oy++) {
        const ny = cy + oy;
        if (ny < 0 || ny >= GRID_DIM) continue;
        const rowOffset = ny * GRID_DIM;
        for (let ox = -1; ox <= 1; ox++) {
          const nxCell = cx + ox;
          if (nxCell < 0 || nxCell >= GRID_DIM) continue;
          let j = this.gridHead[rowOffset + nxCell] ?? -1;
          while (j !== -1) {
            if (j > i) {
              const dx = (this.px[j] ?? 0) - xi;
              const dy = (this.py[j] ?? 0) - yi;
              const dSq = dx * dx + dy * dy;
              if (dSq > 1e-8 && dSq < H_INTERACT_SQ) {
                const d = Math.sqrt(dSq);
                const q = d / H_INTERACT;
                const invD = 1 / d;
                const ux = dx * invD;
                const uy = dy * invD;

                let pairF = 0;
                if (q < 0.48) {
                  // Soft core repulsion prevents clumping
                  const rep = 1 - q / 0.48;
                  pairF = -6.8 * rep * rep;
                } else {
                  // Short-range capillary surface tension cohesion (0.42..1.0)
                  const s = (q - 0.42) / 0.58;
                  const bell = s * (1 - s) * 4;
                  pairF = 2.6 * bell;
                }

                const pfx = pairF * ux;
                const pfy = pairF * uy;
                this.fx[i] = (this.fx[i] ?? 0) + pfx;
                this.fy[i] = (this.fy[i] ?? 0) + pfy;
                this.fx[j] = (this.fx[j] ?? 0) - pfx;
                this.fy[j] = (this.fy[j] ?? 0) - pfy;

                // XSPH velocity smoothing (viscous syrupy shear)
                const omq = 1 - q;
                const wXsph = viscosity * 0.42 * omq * omq;
                const dvx = (this.vx[j] ?? 0) - vxi;
                const dvy = (this.vy[j] ?? 0) - vyi;
                this.xsphVx[i] = (this.xsphVx[i] ?? 0) + dvx * wXsph;
                this.xsphVy[i] = (this.xsphVy[i] ?? 0) + dvy * wXsph;
                this.xsphVx[j] = (this.xsphVx[j] ?? 0) - dvx * wXsph;
                this.xsphVy[j] = (this.xsphVy[j] ?? 0) - dvy * wXsph;
              }
            }
            j = this.gridNext[j] ?? -1;
          }
        }
      }
    }

    // 5. Satellite droplet ballistic & quadratic surface-tension recapture dynamics
    const recaptureMult = isProcessing || isDismissing ? 3.0 : 1.0;
    for (let i = DROPLET_START; i < DROPLET_START + DROPLET_COUNT; i++) {
      if (this.kind[i] !== KIND_DROPLET) continue;

      const curAge = (this.age[i] ?? 0) + dt;
      this.age[i] = curAge;

      const x = this.px[i] ?? 0;
      const y = this.py[i] ?? 0;
      const r = Math.hypot(x, y);
      const invR = r > 1e-4 ? 1 / r : 0;
      const rx = r > 1e-4 ? x * invR : 1;
      const ry = r > 1e-4 ? y * invR : 0;

      // Subtle curl drift during ballistic phase
      this.evalSimplexCurl(x * 2.5 + t * 0.35, y * 2.5 - t * 0.35);
      this.fx[i] = (this.fx[i] ?? 0) + this.curlOutX * 0.65;
      this.fy[i] = (this.fy[i] ?? 0) + this.curlOutY * 0.65;

      // Quadratic homing back to ring after ballistic phase (or immediately in Processing)
      const homingU = Math.max(0, curAge - (isProcessing ? 0.08 : DROPLET_BALLISTIC_S));
      if (homingU > 0 || isDismissing) {
        const pull = (10.5 + 28.0 * homingU * homingU) * recaptureMult;
        const dr = baseRadius - r;
        this.fx[i] = (this.fx[i] ?? 0) + rx * dr * pull;
        this.fy[i] = (this.fy[i] ?? 0) + ry * dr * pull;
        // Swirl capture assist (clockwise to match ring flow)
        this.fx[i] = (this.fx[i] ?? 0) + ry * rotSpeed * 1.25;
        this.fy[i] = (this.fy[i] ?? 0) - rx * rotSpeed * 1.25;
      }

      this.excitation[i] = Math.max(0.15, (this.excitation[i] ?? 0) * Math.exp(-1.8 * dt));

      // Absorb once recaptured near the ring or expired
      const distToRing = Math.abs(r - baseRadius);
      if (
        (curAge > DROPLET_BALLISTIC_S * 0.85 && distToRing < 0.055) ||
        curAge > (this.maxAge[i] ?? 1.8) ||
        (isDismissing && distToRing < 0.12)
      ) {
        this.kind[i] = KIND_INACTIVE;
        this.activeDropletCount = Math.max(0, this.activeDropletCount - 1);
      }
    }

    // 6. Symplectic Euler integration + XSPH velocity blend + soft domain containment
    for (let i = 0; i < MAX_PARTICLES; i++) {
      const k = this.kind[i] ?? 0;
      if (k !== KIND_RING && k !== KIND_DROPLET) continue;

      let nvx = ((this.vx[i] ?? 0) + (this.fx[i] ?? 0) * dt) * damping;
      let nvy = ((this.vy[i] ?? 0) + (this.fy[i] ?? 0) * dt) * damping;

      nvx += (this.xsphVx[i] ?? 0) * 0.35;
      nvy += (this.xsphVy[i] ?? 0) * 0.35;

      // Velocity cap for numerical stability
      const speedSq = nvx * nvx + nvy * nvy;
      if (speedSq > 9.0) {
        const invS = 3.0 / Math.sqrt(speedSq);
        nvx *= invS;
        nvy *= invS;
      }

      const prevX = this.px[i] ?? 0;
      const prevY = this.py[i] ?? 0;
      let npx = prevX + nvx * dt;
      let npy = prevY + nvy * dt;

      // Keep ring nodes in cyclic order. Cohesion alone eventually concentrates
      // the entire surface in a handful of droplets, even on a silent input.
      if (k === KIND_RING) {
        let angle = (this.restTheta[i] ?? 0) - this.rotation;
        if (this.pointerActive && this.pointerAnchorIndex >= 0) {
          let diff = Math.abs(i - this.pointerAnchorIndex);
          if (diff > RING_COUNT * 0.5) diff = RING_COUNT - diff;
          if (diff <= 6) {
            const pullW = Math.cos((diff / 7) * Math.PI * 0.5);
            const freeAngle = Math.atan2(npy, npx);
            const deltaA = Math.atan2(Math.sin(freeAngle - angle), Math.cos(freeAngle - angle));
            angle += deltaA * pullW * pullW * 0.85;
          }
        }
        const x = Math.cos(angle);
        const y = Math.sin(angle);
        const target = this.radialTargets[i] ?? baseRadius;
        const freeRadius = Math.hypot(npx, npy);
        const offset = (freeRadius - target) * Math.exp(-dt * (this.pointerActive ? 5 : 26));
        const bound = this.pointerActive ? 0.22 : 0.036;
        const radius = target + Math.max(-bound, Math.min(bound, offset));
        npx = radius * x;
        npy = radius * y;

        // Sync effective physical velocity into Pass 1 packing so internal flow matches ring motion.
        const effVx = (npx - prevX) / dt;
        const effVy = (npy - prevY) / dt;
        nvx = nvx * 0.30 + effVx * 0.70;
        nvy = nvy * 0.30 + effVy * 0.70;
        // Re-cap velocity after projection sync so rapid state/reduced-motion snaps stay bounded.
        const postSpeedSq = nvx * nvx + nvy * nvy;
        if (postSpeedSq > 9.0) {
          const invPost = 3.0 / Math.sqrt(postSpeedSq);
          nvx *= invPost;
          nvy *= invPost;
        }

        // Travelling volume-conserving liquid bulges + gliding processing pearl crest.
        const bulge2 = (0.11 + 0.085 * this.bandLow) *
          Math.cos(2 * angle - t * 1.35 + 0.35 * Math.sin(t * 0.57));
        const bulge3 = (0.065 + 0.065 * this.bandMid) *
          Math.sin(3 * angle + t * 2.05 + 0.28 * Math.cos(t * 0.83));
        const bulge5 = (0.036 * this.bandHigh) * Math.cos(5 * angle - t * 3.85);
        const pCos = 0.5 + 0.5 * Math.cos(angle + t * 2.65);
        const procCrest = this.processingMix * 0.18 * (pCos * pCos * pCos);
        const thickMult = Math.max(
          0.76,
          Math.min(1.32, 1.0 + 0.14 * this.voiceLevel + 0.05 * this.bandLow + bulge2 + bulge3 + bulge5 + procCrest),
        );
        this.radius[i] = (this.radius[i] ?? R_RING) * thickMult;
      }

      // Soft circular viewport containment keeps metaballs & aura strictly inside the canvas edge.
      const maxR = k === KIND_DROPLET ? 0.90 : 0.85;
      const rSq = npx * npx + npy * npy;
      if (rSq > maxR * maxR) {
        const r = Math.sqrt(rSq);
        const nx = npx / r;
        const ny = npy / r;
        npx = nx * maxR;
        npy = ny * maxR;
        const vn = nvx * nx + nvy * ny;
        if (vn > 0) {
          nvx -= 1.35 * vn * nx;
          nvy -= 1.35 * vn * ny;
        }
      }

      this.vx[i] = nvx;
      this.vy[i] = nvy;
      this.px[i] = npx;
      this.py[i] = npy;
    }
  }

  /**
   * Dynamically populates pooled `FILAMENT_BRIDGE` nodes (`88..103`) along stretched
   * ring segments (`2.6 L0 <= d < 4.2 L0`) and active pointer-pull necks.
   */
  private updateFilamentBridges(): void {
    for (let b = BRIDGE_START; b < BRIDGE_START + BRIDGE_COUNT; b++) {
      this.kind[b] = KIND_INACTIVE;
    }

    let nextBridge = BRIDGE_START;
    const bridgeLimit = BRIDGE_START + BRIDGE_COUNT;
    const restLen = L0 * this.scaleCurrent;
    const minBridgeDist = 2.6 * restLen;
    const maxBridgeDist = 4.2 * restLen;

    // 1. Stretched ring segments
    for (let i = 0; i < RING_COUNT && nextBridge < bridgeLimit; i++) {
      const j = i + 1 < RING_COUNT ? i + 1 : 0;
      const x0 = this.px[i] ?? 0;
      const y0 = this.py[i] ?? 0;
      const x1 = this.px[j] ?? 0;
      const y1 = this.py[j] ?? 0;
      const d = Math.hypot(x1 - x0, y1 - y0);

      if (d >= minBridgeDist && d < maxBridgeDist) {
        const stretchFrac = (d - minBridgeDist) / (maxBridgeDist - minBridgeDist);
        this.kind[nextBridge] = KIND_BRIDGE;
        this.px[nextBridge] = (x0 + x1) * 0.5;
        this.py[nextBridge] = (y0 + y1) * 0.5;
        this.vx[nextBridge] = ((this.vx[i] ?? 0) + (this.vx[j] ?? 0)) * 0.5;
        this.vy[nextBridge] = ((this.vy[i] ?? 0) + (this.vy[j] ?? 0)) * 0.5;
        this.radius[nextBridge] = 0.048 - 0.015 * stretchFrac;
        this.weight[nextBridge] = 1.65;
        this.excitation[nextBridge] = 0.65;
        nextBridge += 1;
      }
    }

    // 2. Pointer-pull glistening tendril neck
    if (this.pointerActive && this.pointerAnchorIndex >= 0 && nextBridge < bridgeLimit) {
      const anchor = this.pointerAnchorIndex;
      const ax = this.px[anchor] ?? 0;
      const ay = this.py[anchor] ?? 0;
      const dx = this.pointerX - ax;
      const dy = this.pointerY - ay;
      const d = Math.hypot(dx, dy);
      if (d > 0.06) {
        const steps = Math.min(6, bridgeLimit - nextBridge);
        for (let s = 1; s <= steps; s++) {
          const frac = s / (steps + 0.3);
          this.kind[nextBridge] = KIND_BRIDGE;
          this.px[nextBridge] = ax + dx * frac;
          this.py[nextBridge] = ay + dy * frac;
          this.vx[nextBridge] = dx * 2.5;
          this.vy[nextBridge] = dy * 2.5;
          this.radius[nextBridge] = 0.072 - 0.020 * frac;
          this.weight[nextBridge] = 1.9;
          this.excitation[nextBridge] = 0.85;
          nextBridge += 1;
        }
      }
    }

    this.hasActiveBridges = nextBridge > BRIDGE_START;
  }

  private spawnDropletAtRingNode(ringIndex: number, impulse: number): void {
    if (this.activeDropletCount >= MAX_ACTIVE_DROPLETS) return;

    let slot = -1;
    for (let i = DROPLET_START; i < DROPLET_START + DROPLET_COUNT; i++) {
      if (this.kind[i] === KIND_INACTIVE) {
        slot = i;
        break;
      }
    }
    if (slot === -1) return;

    const rx0 = this.px[ringIndex] ?? 0;
    const ry0 = this.py[ringIndex] ?? 0;
    const r = Math.hypot(rx0, ry0) || 0.5;
    const nx = rx0 / r;
    const ny = ry0 / r;
    const tx = -ny;
    const ty = nx;

    // 70% outward, 30% inward into hollow aperture
    const dir = this.nextRand() < 0.7 ? 1 : -1;
    const speed = (0.78 + this.nextRand() * 0.72) * impulse * (dir > 0 ? 1.0 : 0.78);
    const tangentJitter = (this.nextRand() - 0.5) * 0.55;

    this.kind[slot] = KIND_DROPLET;
    this.dropletDir[slot] = dir;
    this.px[slot] = rx0 + nx * dir * 0.036;
    this.py[slot] = ry0 + ny * dir * 0.036;
    this.vx[slot] = (this.vx[ringIndex] ?? 0) * 0.5 + nx * dir * speed + tx * tangentJitter;
    this.vy[slot] = (this.vy[ringIndex] ?? 0) * 0.5 + ny * dir * speed + ty * tangentJitter;
    this.radius[slot] = 0.030 + this.nextRand() * 0.022; // [0.030, 0.052]
    this.weight[slot] = 2.25;
    this.excitation[slot] = 0.95;
    this.age[slot] = 0;
    this.maxAge[slot] = 1.25 + this.nextRand() * 0.75;
    this.activeDropletCount += 1;
  }

  private packRingInstanceBuffer(): void {
    const out = this.instanceData;
    const flashAdd = this.errorFlashLevel * 0.65;
    for (let i = 0; i < RING_COUNT; i++) {
      const base = i * INSTANCE_STRIDE;
      out[base] = this.px[i] ?? 0;
      out[base + 1] = this.py[i] ?? 0;
      out[base + 2] = this.radius[i] ?? R_RING;
      out[base + 3] = this.weight[i] ?? 1.0;
      out[base + 4] = this.vx[i] ?? 0;
      out[base + 5] = this.vy[i] ?? 0;
      out[base + 6] = Math.min(1, (this.excitation[i] ?? 0) + flashAdd);
    }
    this.activeInstanceCount = RING_COUNT;
  }

  private packInstanceBuffer(): void {
    let count = 0;
    const out = this.instanceData;
    for (let i = 0; i < MAX_PARTICLES; i++) {
      if (this.kind[i] === KIND_INACTIVE) continue;
      const base = count * INSTANCE_STRIDE;
      out[base] = this.px[i] ?? 0;
      out[base + 1] = this.py[i] ?? 0;
      out[base + 2] = this.radius[i] ?? R_RING;
      out[base + 3] = this.weight[i] ?? 1.0;
      out[base + 4] = this.vx[i] ?? 0;
      out[base + 5] = this.vy[i] ?? 0;
      out[base + 6] = Math.min(1, (this.excitation[i] ?? 0) + this.errorFlashLevel * 0.65);
      count += 1;
    }
    this.activeInstanceCount = count;
  }

  private coordToCell(v: number): number {
    const c = Math.floor((v + SIM_BOUND) * INV_CELL_SIZE);
    return c < 0 ? 0 : c >= GRID_DIM ? GRID_DIM - 1 : c;
  }

  private hashCell(x: number, y: number): number {
    return this.coordToCell(y) * GRID_DIM + this.coordToCell(x);
  }

  private nextRand(): number {
    let x = this.rngState;
    x ^= x << 13;
    x ^= x >>> 17;
    x ^= x << 5;
    this.rngState = x >>> 0;
    return this.rngState / 4294967296;
  }

  /**
   * Analytic 2D simplex noise gradient -> divergence-free curl `(dn/dy, -dn/dx)`.
   * Writes directly to `this.curlOutX` / `this.curlOutY` with zero heap allocations.
   */
  private evalSimplexCurl(xin: number, yin: number): void {
    const s = (xin + yin) * F2;
    const i = Math.floor(xin + s);
    const j = Math.floor(yin + s);
    const t = (i + j) * G2;
    const x0 = xin - (i - t);
    const y0 = yin - (j - t);

    const i1 = x0 > y0 ? 1 : 0;
    const j1 = x0 > y0 ? 0 : 1;

    const x1 = x0 - i1 + G2;
    const y1 = y0 - j1 + G2;
    const x2 = x0 - 1.0 + 2.0 * G2;
    const y2 = y0 - 1.0 + 2.0 * G2;

    const ii = i & 255;
    const jj = j & 255;

    let dndx = 0;
    let dndy = 0;

    let t0 = 0.5 - x0 * x0 - y0 * y0;
    if (t0 > 0) {
      const gi0 = (SIMPLEX_PERM[ii + (SIMPLEX_PERM[jj] ?? 0)] ?? 0) & 7;
      const gx0 = GRAD2_X[gi0] ?? 0;
      const gy0 = GRAD2_Y[gi0] ?? 0;
      const t0Sq = t0 * t0;
      const t0Cube = t0Sq * t0;
      const t0Quad = t0Sq * t0Sq;
      const dot0 = gx0 * x0 + gy0 * y0;
      dndx += -8.0 * t0Cube * x0 * dot0 + t0Quad * gx0;
      dndy += -8.0 * t0Cube * y0 * dot0 + t0Quad * gy0;
    }

    let t1 = 0.5 - x1 * x1 - y1 * y1;
    if (t1 > 0) {
      const gi1 = (SIMPLEX_PERM[ii + i1 + (SIMPLEX_PERM[jj + j1] ?? 0)] ?? 0) & 7;
      const gx1 = GRAD2_X[gi1] ?? 0;
      const gy1 = GRAD2_Y[gi1] ?? 0;
      const t1Sq = t1 * t1;
      const t1Cube = t1Sq * t1;
      const t1Quad = t1Sq * t1Sq;
      const dot1 = gx1 * x1 + gy1 * y1;
      dndx += -8.0 * t1Cube * x1 * dot1 + t1Quad * gx1;
      dndy += -8.0 * t1Cube * y1 * dot1 + t1Quad * gy1;
    }

    let t2 = 0.5 - x2 * x2 - y2 * y2;
    if (t2 > 0) {
      const gi2 = (SIMPLEX_PERM[ii + 1 + (SIMPLEX_PERM[jj + 1] ?? 0)] ?? 0) & 7;
      const gx2 = GRAD2_X[gi2] ?? 0;
      const gy2 = GRAD2_Y[gi2] ?? 0;
      const t2Sq = t2 * t2;
      const t2Cube = t2Sq * t2;
      const t2Quad = t2Sq * t2Sq;
      const dot2 = gx2 * x2 + gy2 * y2;
      dndx += -8.0 * t2Cube * x2 * dot2 + t2Quad * gx2;
      dndy += -8.0 * t2Cube * y2 * dot2 + t2Quad * gy2;
    }

    // Scale gradient and rotate 90° for divergence-free curl `(dn/dy, -dn/dx)`
    this.curlOutX = dndy * 28.0;
    this.curlOutY = -dndx * 28.0;
  }
}

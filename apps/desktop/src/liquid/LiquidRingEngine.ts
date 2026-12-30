import { telemetryStore, type TelemetryStore } from '../shared/telemetryStore';
import type { OverlayThemeId, PipelineState } from '../shared/types';
import {
  DROPLET_START,
  INSTANCE_STRIDE,
  LiquidPhysics,
  MAX_PARTICLES,
  RING_COUNT,
  type VisualLifecycleState,
} from './physics';
import {
  PASS1_FRAGMENT_SHADER,
  PASS1_VERTEX_SHADER,
  PASS2_FRAGMENT_SHADER,
  PASS2_VERTEX_SHADER,
} from './shaders';
import {
  cloneThemeUniforms,
  lerpThemeInto,
  LIQUID_THEMES,
  type LiquidThemeUniforms,
} from './themes';

export interface LiquidEngineConfig {
  theme: OverlayThemeId;
  opacity: number;
  reactivity: number;
  rendererCompatibilityMode?: boolean;
  /** True for overlay window (auto-hides after dismiss), false for Live Studio stage. */
  autoLifecycle?: boolean;
  onDismissComplete?: () => void;
}

interface Pass1Locations {
  uAspectScale: WebGLUniformLocation | null;
  uFieldScale: WebGLUniformLocation | null;
}

interface Pass2Locations {
  uFieldTex: WebGLUniformLocation | null;
  uTexelSize: WebGLUniformLocation | null;
  uFieldScale: WebGLUniformLocation | null;
  uUseSobel: WebGLUniformLocation | null;
  uIsoThreshold: WebGLUniformLocation | null;
  uOpacity: WebGLUniformLocation | null;
  uAudioBands: WebGLUniformLocation | null;
  uOrbit: WebGLUniformLocation | null;
  uVeilMix: WebGLUniformLocation | null;
  uAudioEnergy: WebGLUniformLocation | null;
  uErrorFlash: WebGLUniformLocation | null;
  uColorDeep: WebGLUniformLocation | null;
  uColorMid: WebGLUniformLocation | null;
  uColorBright: WebGLUniformLocation | null;
  uColorCore: WebGLUniformLocation | null;
  uColorSpec: WebGLUniformLocation | null;
  uColorGrain: WebGLUniformLocation | null;
  uColorFresnel: WebGLUniformLocation | null;
  uSpecPower: WebGLUniformLocation | null;
  uGrainBase: WebGLUniformLocation | null;
}

const THEME_CROSSFADE_S = 0.3;
const MIN_FRAME_INTERVAL_MS = 15.2;
const REDUCED_MOTION_SETTLE_S = 0.5;

function compileShader(
  gl: WebGL2RenderingContext,
  type: number,
  source: string,
): WebGLShader | null {
  const shader = gl.createShader(type);
  if (!shader) return null;
  gl.shaderSource(shader, source);
  gl.compileShader(shader);
  if (!gl.getShaderParameter(shader, gl.COMPILE_STATUS)) {
    console.warn('[LiquidRingEngine] Shader compile error:', gl.getShaderInfoLog(shader));
    gl.deleteShader(shader);
    return null;
  }
  return shader;
}

function linkProgram(
  gl: WebGL2RenderingContext,
  vsSource: string,
  fsSource: string,
): WebGLProgram | null {
  const vs = compileShader(gl, gl.VERTEX_SHADER, vsSource);
  const fs = compileShader(gl, gl.FRAGMENT_SHADER, fsSource);
  if (!vs || !fs) {
    if (vs) gl.deleteShader(vs);
    if (fs) gl.deleteShader(fs);
    return null;
  }
  const prog = gl.createProgram();
  if (!prog) {
    gl.deleteShader(vs);
    gl.deleteShader(fs);
    return null;
  }
  gl.attachShader(prog, vs);
  gl.attachShader(prog, fs);
  gl.linkProgram(prog);
  gl.deleteShader(vs);
  gl.deleteShader(fs);
  if (!gl.getProgramParameter(prog, gl.LINK_STATUS)) {
    console.warn('[LiquidRingEngine] Program link error:', gl.getProgramInfoLog(prog));
    gl.deleteProgram(prog);
    return null;
  }
  return prog;
}

/**
 * Shared 2-pass WebGL2 Fluid-Metaball Liquid Ring Engine with RGBA16F -> RGBA8
 * format cascade, WebGL context-loss recovery, Canvas2D fallback, 300ms uniform
 * theme crossfading, and strict `0.0%` CPU/GPU idle suspension.
 */
export class LiquidRingEngine {
  public readonly physics = new LiquidPhysics();

  private readonly canvas: HTMLCanvasElement;
  private readonly store: TelemetryStore;
  private autoLifecycle: boolean;
  private onDismissComplete?: () => void;

  private gl: WebGL2RenderingContext | null = null;
  private ctx2d: CanvasRenderingContext2D | null = null;
  private usingCanvas2dFallback = false;
  private contextLost = false;

  // WebGL2 GPU resources
  private pass1Program: WebGLProgram | null = null;
  private pass2Program: WebGLProgram | null = null;
  private pass1Loc: Pass1Locations | null = null;
  private pass2Loc: Pass2Locations | null = null;
  private pass1Vao: WebGLVertexArrayObject | null = null;
  private pass2Vao: WebGLVertexArrayObject | null = null;
  private quadVbo: WebGLBuffer | null = null;
  private instanceVbo: WebGLBuffer | null = null;
  private fieldFbo: WebGLFramebuffer | null = null;
  private fieldTex: WebGLTexture | null = null;

  private backingW = 0;
  private backingH = 0;
  private fboW = 160;
  private fboH = 160;
  private fieldScale = 1.0;
  private useSobel = false;

  // Config & theme crossfade (pre-allocated, zero GC)
  private currentThemeId: OverlayThemeId;
  private themeFrom: LiquidThemeUniforms;
  private themeTo: LiquidThemeUniforms;
  private themeActive: LiquidThemeUniforms;
  private themeFadeElapsed = THEME_CROSSFADE_S;
  private opacity: number;
  private reactivity: number;
  private rendererCompatibilityMode: boolean;
  private reducedMotion = false;

  // Loop & lifecycle
  private paused = false;
  private documentHidden = typeof document !== 'undefined' ? document.hidden : false;
  private disposed = false;
  private rafId: number | null = null;
  private lastFrameMs = 0;
  private reducedMotionSettled = false;
  private reducedMotionIdleSeconds = 0;

  private resizeObserver: ResizeObserver | null = null;
  private motionMediaQuery: MediaQueryList | null = null;
  private dprMediaQuery: MediaQueryList | null = null;
  private telemetryUnsub: (() => void) | null = null;

  private readonly handleContextLost = (e: Event): void => {
    e.preventDefault();
    this.contextLost = true;
    this.stopLoop();
  };

  private readonly handleContextRestored = (): void => {
    this.contextLost = false;
    this.updateCanvasBackingSize();
    if (this.initWebGLResources()) {
      this.usingCanvas2dFallback = false;
      this.wakeFromReducedMotion();
    } else {
      if (this.gl) {
        this.deleteWebGLResources(this.gl);
      }
      this.stopLoop();
    }
  };

  private readonly handleMotionChange = (e: MediaQueryListEvent): void => {
    this.reducedMotion = e.matches;
    this.physics.reducedMotion = e.matches;
    this.wakeFromReducedMotion();
  };

  private readonly handleVisibilityChange = (): void => {
    this.documentHidden = document.hidden;
    if (this.documentHidden) {
      this.stopLoop();
    } else {
      this.wakeFromReducedMotion();
    }
  };

  private readonly handleDprChange = (): void => {
    this.watchDprMediaQuery();
    this.resize();
  };

  private readonly tick = (nowMs: number): void => {
    this.rafId = null;
    if (
      this.disposed ||
      this.paused ||
      this.documentHidden ||
      this.contextLost
    ) {
      return;
    }
    if (this.physics.visualState === 'hidden') return;

    // 60 fps frame pacing cap (saves 2x-2.75x GPU/CPU on 120/144/165 Hz displays)
    if (this.lastFrameMs > 0 && nowMs - this.lastFrameMs < MIN_FRAME_INTERVAL_MS) {
      this.rafId = window.requestAnimationFrame(this.tick);
      return;
    }

    const dt =
      this.lastFrameMs > 0
        ? Math.min(0.05, Math.max(0.001, (nowMs - this.lastFrameMs) / 1000))
        : 1 / 60;
    this.lastFrameMs = nowMs;

    // 1. Advance 300ms theme uniform crossfade
    if (this.themeFadeElapsed < THEME_CROSSFADE_S) {
      this.themeFadeElapsed = Math.min(THEME_CROSSFADE_S, this.themeFadeElapsed + dt);
      lerpThemeInto(
        this.themeActive,
        this.themeFrom,
        this.themeTo,
        this.themeFadeElapsed / THEME_CROSSFADE_S,
      );
    }

    // 2. Sample zero-GC asymmetric audio envelope
    const smoothed = this.store.sample(dt);

    // 3. Step viscoelastic fluid physics (1 fast substep during dictation, 2 with droplets/pull)
    this.physics.step(
      dt,
      smoothed,
      this.themeActive.viscosity,
      this.reactivity,
      this.reducedMotion,
    );

    if (this.physics.consumeDismissCompleted()) {
      this.clearFrame();
      this.onDismissComplete?.();
      // Strictly halt rAF when hidden (0.0% idle CPU/GPU)
      return;
    }

    // 4. Render 2-pass WebGL2 metaballs (or Canvas2D fallback)
    if (this.usingCanvas2dFallback) {
      this.renderCanvas2dFallback(this.physics.voiceLevel);
    } else {
      this.renderWebGL2();
    }

    // In reduced-motion mode, pause rAF once settled in quiet listening state
    if (
      this.reducedMotion &&
      this.physics.visualState === 'listening' &&
      this.physics.voiceLevel < 0.01 &&
      this.physics.errorFlashLevel < 0.001 &&
      this.themeFadeElapsed >= THEME_CROSSFADE_S &&
      !this.physics.hasActiveInteraction()
    ) {
      this.reducedMotionIdleSeconds += dt;
      if (this.reducedMotionIdleSeconds >= REDUCED_MOTION_SETTLE_S) {
        this.reducedMotionSettled = true;
        return;
      }
    } else {
      this.reducedMotionIdleSeconds = 0;
    }

    if (
      !this.disposed &&
      !this.paused &&
      !this.documentHidden &&
      this.getVisualState() !== 'hidden'
    ) {
      this.rafId = window.requestAnimationFrame(this.tick);
    }
  };

  constructor(
    canvas: HTMLCanvasElement,
    config: LiquidEngineConfig,
    store: TelemetryStore = telemetryStore,
  ) {
    this.canvas = canvas;
    this.store = store;
    this.autoLifecycle = config.autoLifecycle ?? false;
    this.onDismissComplete = config.onDismissComplete;
    this.currentThemeId = config.theme;
    const initialTheme = LIQUID_THEMES[config.theme] ?? LIQUID_THEMES.crimson_liquid;
    this.themeFrom = cloneThemeUniforms(initialTheme);
    this.themeTo = cloneThemeUniforms(initialTheme);
    this.themeActive = cloneThemeUniforms(initialTheme);
    this.opacity = Math.max(0.2, Math.min(1.0, config.opacity));
    this.reactivity = Math.max(0.25, Math.min(2.0, config.reactivity));
    this.rendererCompatibilityMode = config.rendererCompatibilityMode ?? false;

    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      this.motionMediaQuery = window.matchMedia('(prefers-reduced-motion: reduce)');
      this.reducedMotion = this.motionMediaQuery.matches;
      this.physics.reducedMotion = this.reducedMotion;
      this.motionMediaQuery.addEventListener('change', this.handleMotionChange);
      this.watchDprMediaQuery();
    }

    if (typeof document !== 'undefined') {
      document.addEventListener('visibilitychange', this.handleVisibilityChange);
    }

    this.telemetryUnsub = this.store.subscribe((store) => {
      if (
        this.reducedMotionSettled &&
        (store.latest.rms > 0.015 ||
          store.latest.vadActive ||
          store.latest.state === 'speaking' ||
          store.latest.state === 'processing')
      ) {
        this.wakeFromReducedMotion();
      }
    });

    this.canvas.addEventListener('webglcontextlost', this.handleContextLost, false);
    this.canvas.addEventListener('webglcontextrestored', this.handleContextRestored, false);

    this.updateCanvasBackingSize();
    this.initRenderer();

    if (typeof ResizeObserver !== 'undefined') {
      this.resizeObserver = new ResizeObserver(() => {
        this.resize();
      });
      this.resizeObserver.observe(this.canvas);
    }

    if (!this.autoLifecycle) {
      this.physics.setStudioIdleActive();
      this.syncLoop();
    }
  }

  public setConfig(patch: Partial<LiquidEngineConfig>): void {
    let needsWake = false;
    if (patch.theme && patch.theme !== this.currentThemeId) {
      this.setTheme(patch.theme);
      needsWake = true;
    }
    if (patch.opacity !== undefined) {
      this.opacity = Math.max(0.2, Math.min(1.0, patch.opacity));
      needsWake = true;
    }
    if (patch.reactivity !== undefined) {
      this.reactivity = Math.max(0.25, Math.min(2.0, patch.reactivity));
      needsWake = true;
    }
    if (
      patch.rendererCompatibilityMode !== undefined &&
      patch.rendererCompatibilityMode !== this.rendererCompatibilityMode
    ) {
      this.rendererCompatibilityMode = patch.rendererCompatibilityMode;
      if (this.gl && !this.contextLost) {
        this.allocateFieldFbo(this.gl);
      }
      needsWake = true;
    }
    if (patch.onDismissComplete !== undefined) {
      this.onDismissComplete = patch.onDismissComplete;
    }
    if (needsWake && this.reducedMotionSettled) {
      this.wakeFromReducedMotion();
    }
  }

  public setTheme(themeId: OverlayThemeId): void {
    const next = LIQUID_THEMES[themeId];
    if (!next) return;
    this.currentThemeId = themeId;
    this.themeFrom = cloneThemeUniforms(this.themeActive);
    this.themeTo = cloneThemeUniforms(next);
    this.themeFadeElapsed = 0;
    if (this.reducedMotionSettled) {
      this.wakeFromReducedMotion();
    }
  }

  public setPaused(paused: boolean): void {
    if (this.paused === paused) return;
    this.paused = paused;
    if (paused) {
      this.stopLoop();
    } else {
      this.wakeFromReducedMotion();
    }
  }

  public triggerAppear(): void {
    this.physics.triggerAppear();
    this.wakeFromReducedMotion();
  }

  public triggerDismiss(withErrorFlash = false): void {
    this.physics.triggerDismiss(withErrorFlash);
    this.wakeFromReducedMotion();
  }

  public setPipelineState(state: PipelineState): void {
    this.physics.setPipelineState(state, this.autoLifecycle);
    this.wakeFromReducedMotion();
  }

  public getVisualState(): VisualLifecycleState {
    return this.physics.visualState;
  }

  public triggerSplash(nx: number, ny: number): void {
    this.physics.triggerSplash(nx, ny);
    this.wakeFromReducedMotion();
  }

  public setPointerPull(active: boolean, nx: number, ny: number): void {
    this.physics.setPointerPull(active, nx, ny);
    this.wakeFromReducedMotion();
  }

  public resize(): void {
    const changed = this.updateCanvasBackingSize();
    if (!changed) return;
    if (this.gl && !this.contextLost) {
      this.allocateFieldFbo(this.gl);
    }
    if (this.reducedMotionSettled) {
      this.wakeFromReducedMotion();
    }
  }

  public dispose(): void {
    if (this.disposed) return;
    this.disposed = true;
    this.stopLoop();

    if (this.resizeObserver) {
      this.resizeObserver.disconnect();
      this.resizeObserver = null;
    }
    if (this.motionMediaQuery) {
      this.motionMediaQuery.removeEventListener('change', this.handleMotionChange);
      this.motionMediaQuery = null;
    }
    if (this.dprMediaQuery) {
      this.dprMediaQuery.removeEventListener('change', this.handleDprChange);
      this.dprMediaQuery = null;
    }
    if (typeof document !== 'undefined') {
      document.removeEventListener('visibilitychange', this.handleVisibilityChange);
    }
    if (this.telemetryUnsub) {
      this.telemetryUnsub();
      this.telemetryUnsub = null;
    }

    this.canvas.removeEventListener('webglcontextlost', this.handleContextLost);
    this.canvas.removeEventListener('webglcontextrestored', this.handleContextRestored);

    if (this.gl) {
      this.deleteWebGLResources(this.gl);
      this.gl = null;
    }
    this.ctx2d = null;
  }

  private watchDprMediaQuery(): void {
    if (this.dprMediaQuery) {
      this.dprMediaQuery.removeEventListener('change', this.handleDprChange);
      this.dprMediaQuery = null;
    }
    if (typeof window !== 'undefined' && typeof window.matchMedia === 'function') {
      const dpr = window.devicePixelRatio || 1;
      this.dprMediaQuery = window.matchMedia(`(resolution: ${dpr}dppx)`);
      this.dprMediaQuery.addEventListener('change', this.handleDprChange, {
        once: true,
      });
    }
  }

  private wakeFromReducedMotion(): void {
    this.reducedMotionSettled = false;
    this.reducedMotionIdleSeconds = 0;
    this.syncLoop();
  }

  private syncLoop(): void {
    if (
      this.disposed ||
      this.paused ||
      this.documentHidden ||
      this.contextLost ||
      this.reducedMotionSettled ||
      this.physics.visualState === 'hidden'
    ) {
      this.stopLoop();
      return;
    }
    if (this.rafId === null) {
      this.lastFrameMs = 0;
      this.rafId = window.requestAnimationFrame(this.tick);
    }
  }

  private stopLoop(): void {
    if (this.rafId !== null) {
      window.cancelAnimationFrame(this.rafId);
      this.rafId = null;
    }
    this.lastFrameMs = 0;
  }

  private updateCanvasBackingSize(): boolean {
    const cssW =
      this.canvas.clientWidth || Number.parseFloat(this.canvas.style.width) || 102;
    const cssH =
      this.canvas.clientHeight || Number.parseFloat(this.canvas.style.height) || 102;
    // Cap DPR at <= 2.0 (with 1.5x crispness floor only for compact <= 140px on 1x displays)
    const deviceDpr = window.devicePixelRatio || 1;
    const clampedDpr = Math.min(deviceDpr, 2);
    const dpr = cssW <= 140 ? Math.max(1.5, clampedDpr) : clampedDpr;
    const nextW = Math.max(64, Math.round(cssW * dpr));
    const nextH = Math.max(64, Math.round(cssH * dpr));

    if (nextW === this.backingW && nextH === this.backingH && this.canvas.width === nextW) {
      return false;
    }

    this.backingW = nextW;
    this.backingH = nextH;
    this.canvas.width = nextW;
    this.canvas.height = nextH;
    return true;
  }

  private initRenderer(): void {
    const gl = this.canvas.getContext('webgl2', {
      alpha: true,
      premultipliedAlpha: true,
      antialias: false,
      depth: false,
      stencil: false,
      preserveDrawingBuffer: false,
      powerPreference: 'low-power',
    });

    if (gl) {
      this.gl = gl;
      if (this.initWebGLResources()) {
        this.usingCanvas2dFallback = false;
        return;
      }
      this.deleteWebGLResources(gl);
      this.gl = null;
    }

    // Graceful fallback to lightweight Canvas2D crimson pulse ring
    this.usingCanvas2dFallback = true;
    this.ctx2d = this.canvas.getContext('2d');
  }

  private initWebGLResources(): boolean {
    const gl = this.gl;
    if (!gl) return false;

    this.deleteWebGLResources(gl);

    const p1 = linkProgram(gl, PASS1_VERTEX_SHADER, PASS1_FRAGMENT_SHADER);
    const p2 = linkProgram(gl, PASS2_VERTEX_SHADER, PASS2_FRAGMENT_SHADER);
    if (!p1 || !p2) return false;

    this.pass1Program = p1;
    this.pass2Program = p2;

    this.pass1Loc = {
      uAspectScale: gl.getUniformLocation(p1, 'uAspectScale'),
      uFieldScale: gl.getUniformLocation(p1, 'uFieldScale'),
    };

    this.pass2Loc = {
      uFieldTex: gl.getUniformLocation(p2, 'uFieldTex'),
      uTexelSize: gl.getUniformLocation(p2, 'uTexelSize'),
      uFieldScale: gl.getUniformLocation(p2, 'uFieldScale'),
      uUseSobel: gl.getUniformLocation(p2, 'uUseSobel'),
      uIsoThreshold: gl.getUniformLocation(p2, 'uIsoThreshold'),
      uOpacity: gl.getUniformLocation(p2, 'uOpacity'),
      uAudioBands: gl.getUniformLocation(p2, 'uAudioBands'),
      uOrbit: gl.getUniformLocation(p2, 'uOrbit'),
      uVeilMix: gl.getUniformLocation(p2, 'uVeilMix'),
      uAudioEnergy: gl.getUniformLocation(p2, 'uAudioEnergy'),
      uErrorFlash: gl.getUniformLocation(p2, 'uErrorFlash'),
      uColorDeep: gl.getUniformLocation(p2, 'uColorDeep'),
      uColorMid: gl.getUniformLocation(p2, 'uColorMid'),
      uColorBright: gl.getUniformLocation(p2, 'uColorBright'),
      uColorCore: gl.getUniformLocation(p2, 'uColorCore'),
      uColorSpec: gl.getUniformLocation(p2, 'uColorSpec'),
      uColorGrain: gl.getUniformLocation(p2, 'uColorGrain'),
      uColorFresnel: gl.getUniformLocation(p2, 'uColorFresnel'),
      uSpecPower: gl.getUniformLocation(p2, 'uSpecPower'),
      uGrainBase: gl.getUniformLocation(p2, 'uGrainBase'),
    };

    // Pass 1 VAO (instanced quad)
    const vao1 = gl.createVertexArray();
    const quadVbo = gl.createBuffer();
    const instVbo = gl.createBuffer();
    const vao2 = gl.createVertexArray();
    if (!vao1 || !quadVbo || !instVbo || !vao2) return false;

    this.pass1Vao = vao1;
    this.quadVbo = quadVbo;
    this.instanceVbo = instVbo;
    this.pass2Vao = vao2;

    gl.bindVertexArray(vao1);

    // Quad vertices (TRIANGLE_STRIP): [-1,-1], [1,-1], [-1,1], [1,1]
    gl.bindBuffer(gl.ARRAY_BUFFER, quadVbo);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      new Float32Array([-1, -1, 1, -1, -1, 1, 1, 1]),
      gl.STATIC_DRAW,
    );
    gl.enableVertexAttribArray(0);
    gl.vertexAttribPointer(0, 2, gl.FLOAT, false, 0, 0);
    gl.vertexAttribDivisor(0, 0);

    // Per-instance particle attributes (7 floats: px, py, radius, weight, vx, vy, exc)
    gl.bindBuffer(gl.ARRAY_BUFFER, instVbo);
    gl.bufferData(
      gl.ARRAY_BUFFER,
      MAX_PARTICLES * INSTANCE_STRIDE * 4,
      gl.DYNAMIC_DRAW,
    );
    const strideBytes = INSTANCE_STRIDE * 4;
    gl.enableVertexAttribArray(1);
    gl.vertexAttribPointer(1, 4, gl.FLOAT, false, strideBytes, 0);
    gl.vertexAttribDivisor(1, 1);

    gl.enableVertexAttribArray(2);
    gl.vertexAttribPointer(2, 3, gl.FLOAT, false, strideBytes, 16);
    gl.vertexAttribDivisor(2, 1);

    gl.bindVertexArray(null);
    gl.bindBuffer(gl.ARRAY_BUFFER, null);

    return this.allocateFieldFbo(gl);
  }

  /**
   * Format probe cascade:
   * 1. Prefer `RGBA16F` (`HALF_FLOAT` via `EXT_color_buffer_float` / `EXT_color_buffer_half_float`)
   * 2. Verified via `checkFramebufferStatus === FRAMEBUFFER_COMPLETE`
   * 3. Fall back seamlessly to `RGBA8` (`uFieldScale = 0.12`, 8-tap Sobel normals)
   */
  private allocateFieldFbo(gl: WebGL2RenderingContext): boolean {
    if (this.fieldTex) {
      gl.deleteTexture(this.fieldTex);
      this.fieldTex = null;
    }
    if (this.fieldFbo) {
      gl.deleteFramebuffer(this.fieldFbo);
      this.fieldFbo = null;
    }

    const w = Math.max(160, Math.round(this.backingW * 0.5));
    const h = Math.max(160, Math.round(this.backingH * 0.5));
    this.fboW = w;
    this.fboH = h;

    const tex = gl.createTexture();
    const fbo = gl.createFramebuffer();
    if (!tex || !fbo) return false;

    gl.bindTexture(gl.TEXTURE_2D, tex);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MIN_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_MAG_FILTER, gl.LINEAR);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_S, gl.CLAMP_TO_EDGE);
    gl.texParameteri(gl.TEXTURE_2D, gl.TEXTURE_WRAP_T, gl.CLAMP_TO_EDGE);

    const hasHalfFloatRender =
      !this.rendererCompatibilityMode &&
      Boolean(
        gl.getExtension('EXT_color_buffer_float') ||
          gl.getExtension('EXT_color_buffer_half_float'),
      );

    let fboReady = false;

    if (hasHalfFloatRender) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA16F, w, h, 0, gl.RGBA, gl.HALF_FLOAT, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
      if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE) {
        this.fieldScale = 1.0;
        this.useSobel = false;
        fboReady = true;
      }
    }

    if (!fboReady) {
      gl.texImage2D(gl.TEXTURE_2D, 0, gl.RGBA8, w, h, 0, gl.RGBA, gl.UNSIGNED_BYTE, null);
      gl.bindFramebuffer(gl.FRAMEBUFFER, fbo);
      gl.framebufferTexture2D(gl.FRAMEBUFFER, gl.COLOR_ATTACHMENT0, gl.TEXTURE_2D, tex, 0);
      if (gl.checkFramebufferStatus(gl.FRAMEBUFFER) === gl.FRAMEBUFFER_COMPLETE) {
        this.fieldScale = 0.12;
        this.useSobel = true;
        fboReady = true;
      }
    }

    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.bindTexture(gl.TEXTURE_2D, null);

    if (!fboReady) {
      gl.deleteTexture(tex);
      gl.deleteFramebuffer(fbo);
      return false;
    }

    this.fieldTex = tex;
    this.fieldFbo = fbo;
    return true;
  }

  private renderWebGL2(): void {
    const gl = this.gl;
    if (
      !gl ||
      !this.pass1Program ||
      !this.pass2Program ||
      !this.pass1Loc ||
      !this.pass2Loc ||
      !this.fieldFbo ||
      !this.fieldTex ||
      !this.pass1Vao ||
      !this.pass2Vao ||
      !this.instanceVbo
    ) {
      return;
    }

    const count = this.physics.activeInstanceCount;
    const aspectX = Math.min(1.0, this.backingH / Math.max(1, this.backingW));
    const aspectY = Math.min(1.0, this.backingW / Math.max(1, this.backingH));

    // =========================================================================
    // PASS 1: Half-Res Density & Flow Field FBO (1 Instanced Draw Call)
    // =========================================================================
    gl.bindFramebuffer(gl.FRAMEBUFFER, this.fieldFbo);
    gl.viewport(0, 0, this.fboW, this.fboH);
    gl.disable(gl.DEPTH_TEST);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);

    if (count > 0) {
      gl.enable(gl.BLEND);
      gl.blendEquation(gl.FUNC_ADD);
      gl.blendFunc(gl.ONE, gl.ONE);

      gl.useProgram(this.pass1Program);
      gl.uniform2f(this.pass1Loc.uAspectScale, aspectX, aspectY);
      gl.uniform1f(this.pass1Loc.uFieldScale, this.fieldScale);

      gl.bindBuffer(gl.ARRAY_BUFFER, this.instanceVbo);
      gl.bufferSubData(
        gl.ARRAY_BUFFER,
        0,
        this.physics.instanceData,
        0,
        count * INSTANCE_STRIDE,
      );

      gl.bindVertexArray(this.pass1Vao);
      gl.drawArraysInstanced(gl.TRIANGLE_STRIP, 0, 4, count);
    }

    // =========================================================================
    // PASS 2: Full-Res Meniscus Shading & Premultiplied Alpha (1 Draw Call)
    // =========================================================================
    gl.bindFramebuffer(gl.FRAMEBUFFER, null);
    gl.viewport(0, 0, this.backingW, this.backingH);
    gl.disable(gl.BLEND);
    gl.clearColor(0, 0, 0, 0);
    gl.clear(gl.COLOR_BUFFER_BIT);

    gl.useProgram(this.pass2Program);
    gl.activeTexture(gl.TEXTURE0);
    gl.bindTexture(gl.TEXTURE_2D, this.fieldTex);

    const loc = this.pass2Loc;
    const th = this.themeActive;
    const ph = this.physics;
    gl.uniform1i(loc.uFieldTex, 0);
    gl.uniform2f(loc.uTexelSize, 1 / this.fboW, 1 / this.fboH);
    gl.uniform1f(loc.uFieldScale, this.fieldScale);
    gl.uniform1f(loc.uUseSobel, this.useSobel ? 1.0 : 0.0);
    gl.uniform1f(loc.uIsoThreshold, ph.isoThreshold);
    gl.uniform1f(loc.uOpacity, this.opacity * ph.alphaFade);
    gl.uniform4f(loc.uAudioBands, ph.bandLow, ph.bandMid, ph.bandHigh, ph.processingMix);
    gl.uniform1f(loc.uAudioEnergy, ph.voiceLevel);
    gl.uniform4f(loc.uOrbit, ph.scaleCurrent, ph.rotation, ph.flowTime, ph.effectiveRadius);
    gl.uniform1f(loc.uVeilMix, ph.veilMix);
    gl.uniform1f(loc.uErrorFlash, ph.errorFlashLevel);

    gl.uniform3f(loc.uColorDeep, th.colorDeep[0], th.colorDeep[1], th.colorDeep[2]);
    gl.uniform3f(loc.uColorMid, th.colorMid[0], th.colorMid[1], th.colorMid[2]);
    gl.uniform3f(loc.uColorBright, th.colorBright[0], th.colorBright[1], th.colorBright[2]);
    gl.uniform3f(loc.uColorCore, th.colorCore[0], th.colorCore[1], th.colorCore[2]);
    gl.uniform3f(loc.uColorSpec, th.colorSpec[0], th.colorSpec[1], th.colorSpec[2]);
    gl.uniform3f(loc.uColorGrain, th.colorGrain[0], th.colorGrain[1], th.colorGrain[2]);
    gl.uniform3f(loc.uColorFresnel, th.colorFresnel[0], th.colorFresnel[1], th.colorFresnel[2]);
    gl.uniform1f(loc.uSpecPower, th.specPower);
    gl.uniform1f(loc.uGrainBase, th.grainBase);

    gl.bindVertexArray(this.pass2Vao);
    gl.drawArrays(gl.TRIANGLES, 0, 3);
    gl.bindVertexArray(null);
  }

  private renderCanvas2dFallback(audioEnergy: number): void {
    const ctx = this.ctx2d;
    if (!ctx) return;

    const w = this.backingW;
    const h = this.backingH;
    const cx = w * 0.5;
    const cy = h * 0.5;
    const scale = Math.min(w, h) * 0.5;

    ctx.clearRect(0, 0, w, h);
    const alpha = this.opacity * this.physics.alphaFade;
    if (alpha <= 0.01) return;

    const th = this.themeActive;
    const toCss = (c: [number, number, number], a = 1): string =>
      `rgba(${Math.round(c[0] * 255)}, ${Math.round(c[1] * 255)}, ${Math.round(c[2] * 255)}, ${a})`;

    ctx.save();
    ctx.globalAlpha = alpha;

    // Trace smooth closed quadratic midpoint curve from SoA physics nodes
    ctx.beginPath();
    const firstX = cx + (this.physics.px[0] ?? 0) * scale;
    const firstY = cy - (this.physics.py[0] ?? 0) * scale;
    const lastX = cx + (this.physics.px[RING_COUNT - 1] ?? 0) * scale;
    const lastY = cy - (this.physics.py[RING_COUNT - 1] ?? 0) * scale;
    ctx.moveTo((lastX + firstX) * 0.5, (lastY + firstY) * 0.5);
    for (let i = 0; i < RING_COUNT; i++) {
      const next = i + 1 < RING_COUNT ? i + 1 : 0;
      const x0 = cx + (this.physics.px[i] ?? 0) * scale;
      const y0 = cy - (this.physics.py[i] ?? 0) * scale;
      const x1 = cx + (this.physics.px[next] ?? 0) * scale;
      const y1 = cy - (this.physics.py[next] ?? 0) * scale;
      ctx.quadraticCurveTo(x0, y0, (x0 + x1) * 0.5, (y0 + y1) * 0.5);
    }
    ctx.closePath();

    const orbit = scale * this.physics.scaleCurrent;
    const baseWidth = orbit * (0.15 + audioEnergy * 0.036);
    const axisX = Math.cos(this.physics.rotation) * orbit * 0.72;
    const axisY = Math.sin(this.physics.rotation) * orbit * 0.72;
    const glaze = ctx.createLinearGradient(cx - axisX, cy - axisY, cx + axisX, cy + axisY);
    glaze.addColorStop(0, toCss(th.colorMid));
    glaze.addColorStop(0.24, toCss(th.colorBright));
    glaze.addColorStop(0.5, toCss(th.colorCore));
    glaze.addColorStop(0.76, toCss(th.colorBright));
    glaze.addColorStop(1, toCss(th.colorMid));

    ctx.lineJoin = 'round';
    ctx.lineCap = 'round';
    // 1. Crisp sculpted outer meniscus (no neon glow halo)
    ctx.strokeStyle = toCss(th.colorDeep);
    ctx.shadowBlur = 0;
    ctx.lineWidth = baseWidth;
    ctx.stroke();

    // 2. Volumetric rotating ruby glaze
    ctx.strokeStyle = glaze;
    ctx.lineWidth = baseWidth * 0.82;
    ctx.stroke();

    // 3. Dark inner core trough for dimensional liquid volume
    ctx.strokeStyle = toCss(th.colorDeep, 0.42);
    ctx.lineWidth = baseWidth * 0.48;
    ctx.stroke();

    // 4. Internal luminous silk current
    ctx.strokeStyle = toCss(th.colorGrain, 0.36 + audioEnergy * 0.3);
    ctx.lineWidth = baseWidth * 0.24;
    ctx.stroke();

    // 5. Crisp specular meniscus highlights (upper-left key + lower-right rim)
    ctx.save();
    ctx.translate(-orbit * 0.018, -orbit * 0.02);
    ctx.lineWidth = Math.max(1.5, orbit * 0.024);
    ctx.strokeStyle = toCss(th.colorSpec, 0.72);
    ctx.stroke();
    ctx.restore();

    ctx.save();
    ctx.translate(orbit * 0.014, orbit * 0.016);
    ctx.lineWidth = Math.max(1.2, orbit * 0.016);
    ctx.strokeStyle = toCss(th.colorFresnel, 0.4);
    ctx.stroke();
    ctx.restore();

    // 5. Error crimson pulse tint
    if (this.physics.errorFlashLevel > 0.01) {
      ctx.strokeStyle = `rgba(255, 30, 62, ${(0.55 * this.physics.errorFlashLevel).toFixed(3)})`;
      ctx.lineWidth = baseWidth * 0.9;
      ctx.stroke();
    }

    // 6. Processing gliding pearl arc (clockwise in Y-down Canvas2D coordinates)
    if (this.physics.processingMix > 0.02) {
      const cometAngle = this.physics.flowTime * 2.65;
      ctx.beginPath();
      ctx.arc(cx, cy, orbit * 0.545, cometAngle - 0.55, cometAngle + 0.55);
      ctx.lineWidth = baseWidth * 0.44;
      ctx.strokeStyle = toCss(th.colorSpec, 0.58 * this.physics.processingMix);
      ctx.stroke();
    }

    // Draw active droplets (Live Studio pointer splashes only)
    for (let i = DROPLET_START; i < MAX_PARTICLES; i++) {
      if (this.physics.kind[i] !== 3) continue;
      const dx = cx + (this.physics.px[i] ?? 0) * scale;
      const dy = cy - (this.physics.py[i] ?? 0) * scale;
      const r = (this.physics.radius[i] ?? 0.035) * scale * 0.55;
      ctx.beginPath();
      ctx.arc(dx, dy, Math.max(2, r), 0, Math.PI * 2);
      ctx.fillStyle = toCss(th.colorBright, 0.95);
      ctx.fill();
    }

    ctx.restore();
  }

  private clearFrame(): void {
    if (this.gl && !this.contextLost) {
      this.gl.bindFramebuffer(this.gl.FRAMEBUFFER, null);
      this.gl.viewport(0, 0, this.backingW, this.backingH);
      this.gl.clearColor(0, 0, 0, 0);
      this.gl.clear(this.gl.COLOR_BUFFER_BIT);
    } else if (this.ctx2d) {
      this.ctx2d.clearRect(0, 0, this.backingW, this.backingH);
    }
  }

  private deleteWebGLResources(gl: WebGL2RenderingContext): void {
    if (this.fieldTex) gl.deleteTexture(this.fieldTex);
    if (this.fieldFbo) gl.deleteFramebuffer(this.fieldFbo);
    if (this.quadVbo) gl.deleteBuffer(this.quadVbo);
    if (this.instanceVbo) gl.deleteBuffer(this.instanceVbo);
    if (this.pass1Vao) gl.deleteVertexArray(this.pass1Vao);
    if (this.pass2Vao) gl.deleteVertexArray(this.pass2Vao);
    if (this.pass1Program) gl.deleteProgram(this.pass1Program);
    if (this.pass2Program) gl.deleteProgram(this.pass2Program);
    this.fieldTex = null;
    this.fieldFbo = null;
    this.quadVbo = null;
    this.instanceVbo = null;
    this.pass1Vao = null;
    this.pass2Vao = null;
    this.pass1Program = null;
    this.pass2Program = null;
    this.pass1Loc = null;
    this.pass2Loc = null;
  }
}

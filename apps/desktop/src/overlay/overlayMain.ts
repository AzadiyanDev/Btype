import './overlay.css';
import { LiquidRingEngine } from '../liquid/LiquidRingEngine';
import {
  containsPersianOrArabic,
  detectDirection,
  splitBidiRuns,
  tokenizeWordsPreserveZwnj,
  type TextDirection,
} from '../shared/bidi';
import {
  getOverlayConfig,
  getOverlayEngineStatus,
  hideOverlayWindow,
  isTauri,
  onConfigUpdated,
  onInjectionNotice,
  onOverlayLifecycle,
  onStateChanged,
  onTranscriptUpdate,
  subscribeOverlayTelemetry,
} from '../shared/overlayIpc';
import { telemetryStore } from '../shared/telemetryStore';
import {
  DEFAULT_APP_CONFIG,
  OVERLAY_RING_PX,
  type AppConfig,
  type InjectionNotice,
  type PipelineState,
} from '../shared/types';

const MAX_COMMITTED_WORDS = 48;

interface WordNode {
  word: string;
  el: HTMLSpanElement;
  space: Text;
}

function appendBidiContent(
  parent: HTMLElement,
  text: string,
  baseDir: TextDirection,
): void {
  const runs = splitBidiRuns(text, baseDir);
  for (let i = 0; i < runs.length; i++) {
    const run = runs[i];
    if (!run) continue;
    if (run.isolate) {
      const bdi = document.createElement('bdi');
      bdi.dir = run.dir;
      bdi.textContent = run.text;
      parent.appendChild(bdi);
    } else {
      parent.appendChild(document.createTextNode(run.text));
    }
  }
}

/**
 * Zero-React, zero-reflow bounded live caption controller.
 * Keeps at most 48 committed word spans in the DOM, diffs/appends incrementally
 * so existing words never re-mount or re-animate, and pins bottom lines via CSS
 * `flex-direction: column-reverse` with zero forced layout reflows.
 */
class CaptionPillController {
  public readonly pillEl: HTMLDivElement;
  private readonly viewportEl: HTMLDivElement;
  private readonly flowEl: HTMLDivElement;
  private readonly committedGroupEl: HTMLSpanElement;
  private readonly draftOpenEl: HTMLSpanElement;
  private readonly draftTailEl: HTMLSpanElement;

  private committed = '';
  private draftOpen = '';
  private draftTail = '';
  private detectedLanguage: string | null = null;
  private fallbackLanguage = DEFAULT_APP_CONFIG.stt.languageMode;
  private isSpeaking = false;
  private enabled = DEFAULT_APP_CONFIG.overlay.showCaption;
  private fadeDelayMs = DEFAULT_APP_CONFIG.overlay.captionFadeDelayMs;
  private fadeTimer: number | null = null;

  private renderedDir: TextDirection = 'rtl';
  private renderedWords: WordNode[] = [];
  private lastCommittedKey = '';
  private lastDraftOpen = '';
  private lastDraftTail = '';
  private lastDraftClass = '';

  constructor() {
    this.pillEl = document.createElement('div');
    this.pillEl.className = 'vtot-caption-pill';
    this.pillEl.setAttribute('role', 'status');
    this.pillEl.setAttribute('aria-live', 'polite');
    this.pillEl.setAttribute('aria-atomic', 'false');
    this.pillEl.hidden = !this.enabled;

    this.viewportEl = document.createElement('div');
    this.viewportEl.className = 'vtot-caption-viewport dir-rtl';
    this.viewportEl.dir = 'rtl';

    this.flowEl = document.createElement('div');
    this.flowEl.className = 'vtot-caption-flow';

    this.committedGroupEl = document.createElement('span');
    this.draftOpenEl = document.createElement('span');
    this.draftOpenEl.hidden = true;
    this.draftTailEl = document.createElement('span');
    this.draftTailEl.hidden = true;

    this.flowEl.append(
      this.committedGroupEl,
      this.draftOpenEl,
      this.draftTailEl,
    );
    this.viewportEl.appendChild(this.flowEl);
    this.pillEl.appendChild(this.viewportEl);
  }

  public updateConfig(cfg: AppConfig): void {
    const wasEnabled = this.enabled;
    const prevFallback = this.fallbackLanguage;
    this.enabled = cfg.overlay.showCaption;
    this.fadeDelayMs = cfg.overlay.captionFadeDelayMs;
    this.fallbackLanguage = cfg.stt.languageMode;
    this.pillEl.hidden = !this.enabled;
    if (!this.enabled) {
      this.clearFadeTimer();
      this.pillEl.classList.remove('is-visible', 'is-speaking');
      return;
    }
    if (
      (!wasEnabled || prevFallback !== this.fallbackLanguage) &&
      (this.committed || this.draftOpen || this.draftTail)
    ) {
      this.renderCurrent();
    }
    this.syncVisibility();
  }

  public setSpeaking(speaking: boolean): void {
    if (this.isSpeaking === speaking) return;
    this.isSpeaking = speaking;
    this.syncVisibility();
  }

  public updateTranscript(
    committed: string,
    draftOpen: string,
    draftTail: string,
    detectedLanguage: string | null,
  ): void {
    const contentChanged =
      committed !== this.committed ||
      draftOpen !== this.draftOpen ||
      draftTail !== this.draftTail;

    this.committed = committed;
    this.draftOpen = draftOpen;
    this.draftTail = draftTail;
    this.detectedLanguage = detectedLanguage;

    if (!this.enabled) return;

    this.renderCurrent();

    if (contentChanged) {
      this.syncVisibility();
    }
  }

  private renderCurrent(): void {
    const combinedSample = this.committed || this.draftOpen || this.draftTail;
    const nextDir = detectDirection(
      combinedSample,
      this.detectedLanguage ?? this.fallbackLanguage,
    );
    const dirChanged = nextDir !== this.renderedDir;
    if (dirChanged) {
      this.renderedDir = nextDir;
      this.viewportEl.dir = nextDir;
      this.viewportEl.classList.toggle('dir-rtl', nextDir === 'rtl');
      this.viewportEl.classList.toggle('dir-ltr', nextDir === 'ltr');
    }

    const trimmedOpen = this.draftOpen.trim();
    const trimmedTail = this.draftTail.trim();
    const hasDraft = Boolean(trimmedOpen || trimmedTail);

    if (this.committed !== this.lastCommittedKey || dirChanged) {
      this.syncCommittedWords(this.committed, nextDir, hasDraft, dirChanged);
      this.lastCommittedKey = this.committed;
    } else {
      this.syncLastWordTrailingSpace(hasDraft);
    }

    if (
      trimmedOpen !== this.lastDraftOpen ||
      trimmedTail !== this.lastDraftTail ||
      dirChanged
    ) {
      this.syncDraft(trimmedOpen, trimmedTail, nextDir);
      this.lastDraftOpen = trimmedOpen;
      this.lastDraftTail = trimmedTail;
    }
  }

  public clear(): void {
    this.committed = '';
    this.draftOpen = '';
    this.draftTail = '';
    this.detectedLanguage = null;
    this.lastCommittedKey = '';
    this.lastDraftOpen = '';
    this.lastDraftTail = '';
    this.lastDraftClass = '';
    this.renderedWords = [];
    this.committedGroupEl.textContent = '';
    this.draftOpenEl.textContent = '';
    this.draftOpenEl.hidden = true;
    this.draftTailEl.textContent = '';
    this.draftTailEl.hidden = true;
    this.clearFadeTimer();
    this.pillEl.classList.remove('is-visible', 'is-speaking');
  }

  public dispose(): void {
    this.clearFadeTimer();
  }

  private syncCommittedWords(
    committed: string,
    dir: TextDirection,
    hasDraft: boolean,
    forceRebuild: boolean,
  ): void {
    const allTokens = tokenizeWordsPreserveZwnj(committed);
    const nextTokens =
      allTokens.length > MAX_COMMITTED_WORDS
        ? allTokens.slice(allTokens.length - MAX_COMMITTED_WORDS)
        : allTokens;

    if (forceRebuild || nextTokens.length === 0) {
      this.committedGroupEl.textContent = '';
      this.renderedWords = [];
    } else if (this.renderedWords.length > 0) {
      // Detect sliding-window left shift when committed count exceeds 48 words
      let prefixLen = 0;
      const minLen = Math.min(this.renderedWords.length, nextTokens.length);
      while (
        prefixLen < minLen &&
        this.renderedWords[prefixLen]?.word === nextTokens[prefixLen]
      ) {
        prefixLen += 1;
      }

      if (prefixLen === 0 && nextTokens.length > 0) {
        const maxShift = Math.min(12, this.renderedWords.length - 1);
        for (let shift = 1; shift <= maxShift; shift++) {
          const overlap = this.renderedWords.length - shift;
          if (overlap <= 0 || overlap > nextTokens.length) continue;
          let matches = true;
          for (let k = 0; k < overlap; k++) {
            if (this.renderedWords[shift + k]?.word !== nextTokens[k]) {
              matches = false;
              break;
            }
          }
          if (matches) {
            for (let r = 0; r < shift; r++) {
              const removed = this.renderedWords[r];
              if (removed) {
                removed.el.remove();
                removed.space.remove();
              }
            }
            this.renderedWords.splice(0, shift);
            prefixLen = overlap;
            break;
          }
        }
      }

      // Remove diverging tail nodes if text was replaced/shortened
      while (this.renderedWords.length > prefixLen) {
        const popped = this.renderedWords.pop();
        if (popped) {
          popped.el.remove();
          popped.space.remove();
        }
      }
    }

    // Append only newly added committed words
    const startIdx = this.renderedWords.length;
    if (startIdx < nextTokens.length) {
      const frag = document.createDocumentFragment();
      for (let i = startIdx; i < nextTokens.length; i++) {
        const word = nextTokens[i];
        if (word === undefined) continue;
        const span = document.createElement('span');
        span.className = 'vtot-committed-word vtot-word-in';
        appendBidiContent(span, word, dir);
        const space = document.createTextNode('\u0020');
        frag.append(span, space);
        this.renderedWords.push({ word, el: span, space });
      }
      this.committedGroupEl.appendChild(frag);
    }

    // Ensure every non-last word has a space, and last word has space iff draft follows
    for (let i = Math.max(0, startIdx - 1); i < this.renderedWords.length; i++) {
      const node = this.renderedWords[i];
      if (!node) continue;
      const needSpace = i < this.renderedWords.length - 1 || hasDraft;
      const desired = needSpace ? '\u0020' : '';
      if (node.space.data !== desired) {
        node.space.data = desired;
      }
    }
  }

  private syncLastWordTrailingSpace(hasDraft: boolean): void {
    const last = this.renderedWords[this.renderedWords.length - 1];
    if (!last) return;
    const desired = hasDraft ? '\u0020' : '';
    if (last.space.data !== desired) {
      last.space.data = desired;
    }
  }

  private syncDraft(
    trimmedOpen: string,
    trimmedTail: string,
    dir: TextDirection,
  ): void {
    const sample = `${trimmedOpen} ${trimmedTail}`;
    const draftIsPersian =
      containsPersianOrArabic(sample) ||
      (dir === 'rtl' && !/[A-Za-z]/.test(sample));
    const draftClass = draftIsPersian ? 'vtot-draft-fa' : 'vtot-draft-ltr';

    if (draftClass !== this.lastDraftClass) {
      this.draftOpenEl.className = draftClass;
      this.draftTailEl.className = `${draftClass} vtot-draft-tail`;
      this.lastDraftClass = draftClass;
    }

    if (trimmedOpen) {
      this.draftOpenEl.hidden = false;
      this.draftOpenEl.textContent = '';
      appendBidiContent(this.draftOpenEl, trimmedOpen, dir);
      if (trimmedTail) {
        this.draftOpenEl.appendChild(document.createTextNode('\u0020'));
      }
    } else {
      this.draftOpenEl.textContent = '';
      this.draftOpenEl.hidden = true;
    }

    if (trimmedTail) {
      this.draftTailEl.hidden = false;
      this.draftTailEl.textContent = '';
      appendBidiContent(this.draftTailEl, trimmedTail, dir);
    } else {
      this.draftTailEl.textContent = '';
      this.draftTailEl.hidden = true;
    }
  }

  private syncVisibility(): void {
    this.clearFadeTimer();
    const hasContent = Boolean(
      this.committed.trim() || this.draftOpen.trim() || this.draftTail.trim(),
    );

    if (!this.enabled || !hasContent) {
      this.pillEl.classList.remove('is-visible');
      this.pillEl.classList.toggle('is-speaking', this.isSpeaking);
      return;
    }

    this.pillEl.classList.add('is-visible');
    this.pillEl.classList.toggle('is-speaking', this.isSpeaking);

    if (!this.isSpeaking) {
      const delay = Math.max(800, this.fadeDelayMs);
      this.fadeTimer = window.setTimeout(() => {
        this.fadeTimer = null;
        this.pillEl.classList.remove('is-visible');
      }, delay);
    }
  }

  private clearFadeTimer(): void {
    if (this.fadeTimer !== null) {
      window.clearTimeout(this.fadeTimer);
      this.fadeTimer = null;
    }
  }
}

function mountOverlay(rootEl: HTMLElement): () => void {
  const inTauri = isTauri();
  let active = true;
  let config: AppConfig = DEFAULT_APP_CONFIG;
  let noticeTimer: number | null = null;
  const unlisteners: Array<() => void> = [];

  const stage = document.createElement('div');
  stage.className = 'vtot-overlay-stage';
  stage.dataset.visible = inTauri ? 'false' : 'true';
  stage.dataset.preview = inTauri ? 'false' : 'true';

  const ringShell = document.createElement('div');
  ringShell.className = 'vtot-ring-shell';
  ringShell.setAttribute('data-tauri-drag-region', '');

  const canvas = document.createElement('canvas');
  const initialRingPx =
    OVERLAY_RING_PX[config.overlay.sizePreset] ?? OVERLAY_RING_PX.compact;
  canvas.style.width = `${initialRingPx}px`;
  canvas.style.height = `${initialRingPx}px`;
  canvas.style.display = 'block';
  canvas.style.background = 'transparent';
  canvas.setAttribute('aria-label', 'Btype Audio-Reactive Liquid Ring');
  ringShell.appendChild(canvas);

  const captionSlot = document.createElement('div');
  captionSlot.className = 'vtot-caption-slot';

  const captionCtrl = new CaptionPillController();
  captionSlot.appendChild(captionCtrl.pillEl);

  const noticeEl = document.createElement('div');
  noticeEl.className = 'vtot-notice-chip';
  noticeEl.setAttribute('role', 'alert');
  noticeEl.hidden = true;
  captionSlot.appendChild(noticeEl);

  stage.append(ringShell, captionSlot);
  rootEl.replaceChildren(stage);

  const hideNotice = () => {
    if (noticeTimer !== null) {
      window.clearTimeout(noticeTimer);
      noticeTimer = null;
    }
    noticeEl.hidden = true;
    noticeEl.textContent = '';
  };

  const showNotice = (nextNotice: InjectionNotice) => {
    noticeEl.textContent = nextNotice.message;
    noticeEl.hidden = false;
    if (noticeTimer !== null) {
      window.clearTimeout(noticeTimer);
    }
    noticeTimer = window.setTimeout(() => {
      noticeTimer = null;
      noticeEl.hidden = true;
      noticeEl.textContent = '';
    }, 4500);
  };

  const engine = new LiquidRingEngine(canvas, {
    theme: config.overlay.theme,
    opacity: config.overlay.opacity,
    reactivity: config.overlay.reactivity,
    rendererCompatibilityMode: config.overlay.rendererCompatibilityMode,
    autoLifecycle: true,
    onDismissComplete: () => {
      captionCtrl.clear();
      stage.dataset.visible = 'false';
      void hideOverlayWindow();
    },
  });

  const applyConfig = (nextCfg: AppConfig) => {
    config = nextCfg;
    const ringPx =
      OVERLAY_RING_PX[nextCfg.overlay.sizePreset] ?? OVERLAY_RING_PX.compact;
    const pxStr = `${ringPx}px`;
    if (canvas.style.width !== pxStr) {
      canvas.style.width = pxStr;
      canvas.style.height = pxStr;
      engine.resize();
    }
    engine.setConfig({
      theme: nextCfg.overlay.theme,
      opacity: nextCfg.overlay.opacity,
      reactivity: nextCfg.overlay.reactivity,
      rendererCompatibilityMode: nextCfg.overlay.rendererCompatibilityMode,
    });
    captionCtrl.updateConfig(nextCfg);
  };

  const applyPipelineState = (nextState: PipelineState) => {
    telemetryStore.setState(nextState);
    captionCtrl.setSpeaking(nextState === 'speaking');

    if (
      nextState === 'listening' ||
      nextState === 'speaking' ||
      nextState === 'processing'
    ) {
      stage.dataset.visible = 'true';
      if (
        engine.getVisualState() === 'hidden' ||
        engine.getVisualState() === 'dismissing'
      ) {
        engine.triggerAppear();
      }
      engine.setPipelineState(nextState);
    } else if (nextState === 'error') {
      if (engine.getVisualState() === 'hidden') {
        stage.dataset.visible = 'false';
        void hideOverlayWindow();
      } else {
        engine.triggerDismiss(true);
      }
    } else {
      engine.setPipelineState(nextState);
    }
  };

  // Fetch initial config & engine state (recovers if dictation began before webview booted)
  void getOverlayConfig()
    .then((cfg) => {
      if (active) applyConfig(cfg);
    })
    .catch(() => {});

  void getOverlayEngineStatus()
    .then((status) => {
      if (!active) return;
      if (
        status.state === 'listening' ||
        status.state === 'speaking' ||
        status.state === 'processing'
      ) {
        stage.dataset.visible = 'true';
        engine.triggerAppear();
        engine.setPipelineState(status.state);
        telemetryStore.setState(status.state);
        captionCtrl.setSpeaking(status.state === 'speaking');
      }
    })
    .catch(() => {});

  void subscribeOverlayTelemetry((frame) => {
    telemetryStore.ingest(frame);
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  void onOverlayLifecycle((evt) => {
    if (!active) return;
    if (evt.action === 'appear') {
      stage.dataset.visible = 'true';
      captionCtrl.clear();
      hideNotice();
      engine.triggerAppear();
    } else if (evt.action === 'dismiss') {
      stage.dataset.visible = 'false';
      engine.triggerDismiss(false);
    }
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  void onStateChanged((nextState) => {
    if (!active) return;
    applyPipelineState(nextState);
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  void onTranscriptUpdate((delta) => {
    if (!active) return;
    captionCtrl.updateTranscript(
      delta.fullCommitted,
      delta.draftOpen,
      delta.draftTail,
      delta.detectedLanguage,
    );
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  void onConfigUpdated((nextCfg) => {
    if (active) applyConfig(nextCfg);
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  void onInjectionNotice((nextNotice) => {
    if (!active) return;
    showNotice(nextNotice);
  })
    .then((unsub) => {
      if (active) unlisteners.push(unsub);
      else unsub();
    })
    .catch(() => {});

  // Dev-only standalone browser preview controls (dead-code eliminated in production builds)
  if (import.meta.env.DEV && !inTauri) {
    engine.triggerAppear();
    canvas.style.touchAction = 'none';
    canvas.style.cursor = 'grab';

    let pointerDown: { x: number; y: number; downMs: number } | null = null;
    const toSim = (e: PointerEvent) => {
      const rect = canvas.getBoundingClientRect();
      return {
        nx: ((e.clientX - rect.left) / Math.max(1, rect.width)) * 2 - 1,
        ny: -(((e.clientY - rect.top) / Math.max(1, rect.height)) * 2 - 1),
      };
    };

    canvas.addEventListener('pointerdown', (e) => {
      canvas.setPointerCapture(e.pointerId);
      const { nx, ny } = toSim(e);
      pointerDown = { x: nx, y: ny, downMs: performance.now() };
      engine.setPointerPull(true, nx, ny);
    });
    canvas.addEventListener('pointermove', (e) => {
      if (!pointerDown) return;
      const { nx, ny } = toSim(e);
      engine.setPointerPull(true, nx, ny);
    });
    const endPointer = (e: PointerEvent) => {
      if (!pointerDown) return;
      const down = pointerDown;
      pointerDown = null;
      const { nx, ny } = toSim(e);
      engine.setPointerPull(false, nx, ny);
      if (
        Math.hypot(nx - down.x, ny - down.y) < 0.14 &&
        performance.now() - down.downMs < 240
      ) {
        engine.triggerSplash(nx, ny);
      }
    };
    canvas.addEventListener('pointerup', endPointer);
    canvas.addEventListener('pointercancel', endPointer);

    const previewBar = document.createElement('div');
    previewBar.className = 'vtot-preview-bar';
    const addBtn = (label: string, onClick: () => void) => {
      const btn = document.createElement('button');
      btn.type = 'button';
      btn.className = 'vtot-preview-btn';
      btn.textContent = label;
      btn.addEventListener('click', onClick);
      previewBar.appendChild(btn);
    };
    addBtn('Speak', () => {
      stage.dataset.visible = 'true';
      engine.triggerAppear();
      void import('../shared/ipc').then((m) => m.startDictation('studio'));
    });
    addBtn('Stop', () => {
      void import('../shared/ipc').then((m) => m.stopDictation());
    });
    addBtn('Appear', () => {
      stage.dataset.visible = 'true';
      engine.triggerAppear();
    });
    addBtn('Error', () => {
      engine.triggerDismiss(true);
    });
    stage.appendChild(previewBar);
  }

  return () => {
    active = false;
    hideNotice();
    captionCtrl.dispose();
    for (const unsub of unlisteners) unsub();
    engine.dispose();
  };
}

const rootEl = document.getElementById('root');
if (rootEl) {
  const disposeOverlay = mountOverlay(rootEl);
  window.addEventListener('pagehide', disposeOverlay, { once: true });
}

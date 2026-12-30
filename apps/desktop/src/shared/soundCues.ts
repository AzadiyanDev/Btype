/**
 * Offline synthesized acoustic cues for dictation start, stop, and error states.
 * Zero network fetches, zero audio assets, gated cleanly by `audio.soundCuesEnabled`.
 */

let sharedCtx: AudioContext | null = null;
let suspendTimer: number | null = null;

function clearSuspendTimer(): void {
  if (suspendTimer !== null) {
    window.clearTimeout(suspendTimer);
    suspendTimer = null;
  }
}

function scheduleSuspend(afterMs: number): void {
  clearSuspendTimer();
  suspendTimer = window.setTimeout(() => {
    suspendTimer = null;
    if (sharedCtx && sharedCtx.state === 'running') {
      void sharedCtx.suspend().catch(() => {});
    }
  }, afterMs);
}

function getAudioContext(): AudioContext | null {
  if (typeof window === 'undefined') return null;
  const Ctor =
    window.AudioContext ||
    (window as unknown as { webkitAudioContext?: typeof AudioContext })
      .webkitAudioContext;
  if (!Ctor) return null;
  clearSuspendTimer();
  if (!sharedCtx) {
    sharedCtx = new Ctor();
  }
  if (sharedCtx.state === 'suspended') {
    void sharedCtx.resume().catch(() => {});
  }
  return sharedCtx;
}

function playTone(
  freqStart: number,
  freqEnd: number,
  durationSec: number,
  gainPeak: number,
): void {
  try {
    const ctx = getAudioContext();
    if (!ctx) return;
    const now = ctx.currentTime;
    const osc = ctx.createOscillator();
    const gain = ctx.createGain();
    osc.type = 'sine';
    osc.frequency.setValueAtTime(freqStart, now);
    osc.frequency.exponentialRampToValueAtTime(freqEnd, now + durationSec);

    gain.gain.setValueAtTime(0.0001, now);
    gain.gain.linearRampToValueAtTime(gainPeak, now + 0.012);
    gain.gain.exponentialRampToValueAtTime(0.0001, now + durationSec);

    osc.connect(gain);
    gain.connect(ctx.destination);
    osc.onended = () => {
      osc.disconnect();
      gain.disconnect();
    };
    osc.start(now);
    osc.stop(now + durationSec + 0.01);

    // Auto-suspend AudioContext 300 ms after cue finishes so OS audio daemon stays idle
    scheduleSuspend(Math.ceil(durationSec * 1000) + 300);
  } catch {
    // Ignore audio context errors in headless/restricted environments
  }
}

export function playStartCue(enabled: boolean): void {
  if (!enabled) return;
  playTone(520, 680, 0.075, 0.06);
}

export function playStopCue(enabled: boolean): void {
  if (!enabled) return;
  playTone(620, 440, 0.085, 0.055);
}

export function playErrorCue(enabled: boolean): void {
  if (!enabled) return;
  playTone(320, 220, 0.12, 0.06);
}

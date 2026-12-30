import type { TranscriptDelta } from './types';

export type TranscriptListener = (store: TranscriptStore) => void;

/**
 * Lightweight external pub/sub store isolating 15–30 Hz `btype://transcript-update`
 * events from root `StudioApp` state so Sidebar and inactive tabs never re-render.
 * Also preserves manual Edit/Clear workbench state cleanly across Studio tab switches.
 */
export class TranscriptStore {
  public latestDelta: TranscriptDelta | null = null;
  public seq = 0;
  public sessionClearedVersion = 0;

  // Preserved Studio workbench state across tab switches
  public workbenchCommitted = '';
  public workbenchDetectedLang: string | null = null;
  public workbenchAppliedSeq = 0;

  private readonly listeners = new Set<TranscriptListener>();

  public push(delta: TranscriptDelta): void {
    this.latestDelta = delta;
    this.seq += 1;
    this.notify();
  }

  public markApplied(
    seq: number,
    committed: string,
    detectedLang: string | null,
  ): void {
    this.workbenchAppliedSeq = seq;
    this.workbenchCommitted = committed;
    if (detectedLang) {
      this.workbenchDetectedLang = detectedLang;
    }
  }

  public setWorkbenchCommitted(text: string): void {
    this.workbenchCommitted = text;
    this.workbenchAppliedSeq = this.seq;
  }

  public clearWorkbench(): void {
    this.workbenchCommitted = '';
    this.workbenchDetectedLang = null;
    this.workbenchAppliedSeq = this.seq;
    this.sessionClearedVersion += 1;
  }

  public subscribe(listener: TranscriptListener): () => void {
    this.listeners.add(listener);
    return () => {
      this.listeners.delete(listener);
    };
  }

  private notify(): void {
    this.listeners.forEach((cb) => {
      cb(this);
    });
  }
}

export const transcriptStore = new TranscriptStore();

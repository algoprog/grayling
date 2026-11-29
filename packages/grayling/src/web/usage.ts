// What word suggestions did, as counts only: every text box's suggester reports into one batch (one per page), sent in
// pieces every 15 seconds while there is something to send, and when the page is hidden, so that closing the tab loses
// nothing. The rules that make the counts are in logic.ts. The guesses judged (right or not, by how sure they were:
// never any word) go in the same batch.
import type { SuggestCounts, SuggestJudged, SuggestPlan } from '../index.js';
import { addCounts, addVerdict, hasCounts, hasJudged, mergeJudged, noCounts, splitCounts } from './logic.js';

/** How long counts wait before they are sent (ms). */
export const FLUSH_MS = 15_000;

/** One report: counts no bigger than SUGGEST_USAGE_CAP each, and the guesses judged (they go with the first piece). */
export type UsagePiece = Partial<SuggestCounts> & { judged?: SuggestJudged };

export interface UsageBatchOptions {
  /**
   * Send one piece (a POST to your server, a message to the engine…); `leaving` is true when the page is being hidden (use a
   * request that outlives the page then, such as fetch with keepalive). Say whether to try again: true when it did not get
   * there (the network lost it, the server could not answer), false when it was delivered or refused for good. A throw or a
   * rejection counts as true. The piece goes back in the batch for the next time.
   */
  send: (piece: UsagePiece, leaving: boolean) => boolean | Promise<boolean>;
  /** How long counts wait (ms; FLUSH_MS). */
  flushMs?: number;
  /** Send at once when the page is hidden or left (default true). */
  flushOnHide?: boolean;
}

export class UsageBatch {
  private pending: SuggestCounts = noCounts();
  private judged: SuggestJudged = {};
  private timer: ReturnType<typeof setTimeout> | undefined;
  private off: (() => void) | undefined;

  constructor(private o: UsageBatchOptions) {
    if (o.flushOnHide !== false && typeof document !== 'undefined' && typeof window !== 'undefined') {
      const hidden = () => {
        if (document.visibilityState === 'hidden') void this.flush(true);
      };
      const left = () => void this.flush(true);
      document.addEventListener('visibilitychange', hidden);
      window.addEventListener('pagehide', left);
      this.off = () => {
        document.removeEventListener('visibilitychange', hidden);
        window.removeEventListener('pagehide', left);
      };
    }
  }

  private later() {
    if (this.timer !== undefined) return;
    this.timer = setTimeout(() => void this.flush(), this.o.flushMs ?? FLUSH_MS);
    // A batch must never keep a Node process alive.
    (this.timer as { unref?: () => void }).unref?.();
  }

  /** A suggester's counts join the batch (give this as the `count` of `Suggester`). */
  record = (c: Partial<SuggestCounts>): void => {
    this.pending = addCounts(this.pending, c);
    if (hasCounts(this.pending)) this.later();
  };

  /** A guess judged against what was then typed joins the batch (give this as the `judge` of `Suggester`). */
  recordJudged = (plan: SuggestPlan, conf: number, right: boolean): void => {
    addVerdict(this.judged, plan, conf, right);
    this.later();
  };

  /** Forget what has not been sent yet (the numbers were reset, so it would count from before). */
  discard(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.pending = noCounts();
    this.judged = {};
  }

  /** Send what is in the batch. `leaving`: the page is being hidden (told to `send`). */
  async flush(leaving = false): Promise<void> {
    clearTimeout(this.timer);
    this.timer = undefined;
    if (!hasCounts(this.pending) && !hasJudged(this.judged)) return;
    // The judged guesses go with the first piece (with no counts at all, in a piece of their own).
    const pieces: UsagePiece[] = splitCounts(this.pending);
    if (hasJudged(this.judged)) pieces[0] = { ...pieces[0], judged: this.judged };
    this.pending = noCounts();
    this.judged = {};
    const sent = await Promise.allSettled(pieces.map(async (p) => this.o.send(p, leaving)));
    let again = false;
    sent.forEach((r, i) => {
      if (r.status === 'fulfilled' && !r.value) return;
      const { judged: j, ...counts } = pieces[i];
      this.pending = addCounts(this.pending, counts);
      if (j) mergeJudged(this.judged, j);
      again = true;
    });
    if (again) this.later();
  }

  /** Stop listening to the page; what is not sent yet stays in the batch (flush it first to send it). */
  dispose(): void {
    clearTimeout(this.timer);
    this.timer = undefined;
    this.off?.();
    this.off = undefined;
  }
}

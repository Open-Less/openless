// Platform-independent UI policy. No editor effects are coalesced here.
export interface CandidateHandle {
  session: string;
  generation: number;
  lease: number;
  revision: number;
  token: string;
  text: string;
  external: boolean;
}

/** Preserve exposed slots; late providers may only append. */
export function appendExposed(previous: string[], incoming: string[]): string[] {
  const next = previous.slice();
  for (let index = 0; index < incoming.length; index++) {
    const text = incoming[index];
    let occurrence = 0;
    for (let before = 0; before <= index; before++) if (incoming[before] === text) occurrence++;
    let exposed = 0;
    for (const value of next) if (value === text) exposed++;
    if (occurrence > exposed) next.push(text);
  }
  return next;
}

export function sameStrings(left: string[], right: string[]): boolean {
  return left.length === right.length && left.every((value: string, index: number) => value === right[index]);
}

/** One pending presentation per microtask batch, never input/editor commands. */
export class PresentationBatch {
  private pending?: () => void;
  private scheduled: boolean = false;
  offer(apply: () => void): void {
    this.pending = apply;
    if (this.scheduled) return;
    this.scheduled = true;
    Promise.resolve().then(() => {
      this.scheduled = false;
      const next = this.pending;
      this.pending = undefined;
      if (next) next();
    });
  }
  cancel(): void { this.pending = undefined; }
}

/** Preserve sub-step movement, including reversals. Reset at every ownership boundary. */
export class FractionalDrag {
  private remainder: number = 0;
  consume(delta: number, unit: number): number {
    if (!Number.isFinite(delta) || !Number.isFinite(unit) || unit <= 0) return 0;
    // Accumulate in vp before division: 28 * (0.5 / 14) can round below
    // one, whereas summing the physical deltas preserves that exact step.
    this.remainder += delta;
    const steps = Math.trunc(this.remainder / unit);
    this.remainder -= steps * unit;
    return steps || 0;
  }
  reset(): void { this.remainder = 0; }
}

export class GestureFeedback {
  private events: string[] = [];
  once(event: string): boolean {
    if (this.events.includes(event)) return false;
    this.events.push(event);
    return true;
  }
  reset(): void { this.events = []; }
}

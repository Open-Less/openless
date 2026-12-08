/** Shared hover-intent timings and pointer velocity coordination. */

export const HOVER_TIMING = {
  label: {
    openMs: 500,
    closeMs: 0,
    cooldownMs: 400,
    enterMs: 140,
    exitMs: 60,
  },
  card: {
    openMs: 700,
    closeMs: 300,
    swapSlowMs: 60,
    enterMs: 200,
    exitMs: 120,
  },
  preview: {
    openMs: 900,
    closeMs: 400,
    swapSlowMs: 60,
    enterMs: 250,
    exitMs: 140,
  },
  velocityWindowMs: 90,
  fastSpeedPxPerMs: 0.1,
} as const;

interface PointerSample {
  x: number;
  y: number;
  t: number;
}

/** Tracks pointer speed over a rolling 90ms window (~0.1px/ms = 10px in 100ms). */
export class PointerSpeedTracker {
  private samples: PointerSample[] = [];

  record(x: number, y: number, now = performance.now()): void {
    this.samples.push({ x, y, t: now });
    this.prune(now);
  }

  speed(now = performance.now()): number {
    this.prune(now);
    if (this.samples.length < 2) return 0;
    const oldest = this.samples[0];
    const newest = this.samples[this.samples.length - 1];
    const dt = newest.t - oldest.t;
    if (dt <= 0) return 0;
    let dist = 0;
    for (let i = 1; i < this.samples.length; i++) {
      const dx = this.samples[i].x - this.samples[i - 1].x;
      const dy = this.samples[i].y - this.samples[i - 1].y;
      dist += Math.hypot(dx, dy);
    }
    return dist / dt;
  }

  isFast(now = performance.now()): boolean {
    return this.speed(now) > HOVER_TIMING.fastSpeedPxPerMs;
  }

  reset(): void {
    this.samples.length = 0;
  }

  private prune(now: number): void {
    const cutoff = now - HOVER_TIMING.velocityWindowMs;
    while (this.samples.length > 2 && this.samples[0].t < cutoff) {
      this.samples.shift();
    }
  }
}

export interface Point2D {
  x: number;
  y: number;
}

/** Safe-triangle check for angled pointer travel from a trigger to a side panel. */
export function isPointInTriangle(p: Point2D, a: Point2D, b: Point2D, c: Point2D): boolean {
  const sign = (p1: Point2D, p2: Point2D, p3: Point2D) =>
    (p1.x - p3.x) * (p2.y - p3.y) - (p2.x - p3.x) * (p1.y - p3.y);
  const d1 = sign(p, a, b);
  const d2 = sign(p, b, c);
  const d3 = sign(p, c, a);
  const hasNeg = d1 < 0 || d2 < 0 || d3 < 0;
  const hasPos = d1 > 0 || d2 > 0 || d3 > 0;
  return !(hasNeg && hasPos);
}

export interface HoverLabelItem<T = unknown> {
  id: string;
  anchor: HTMLElement;
  data: T;
  instant?: boolean;
}

/** Single-clock hover-label controller with delay, velocity gate, and warm cooldown. */
export class HoverLabelController<T = unknown> {
  private active: HoverLabelItem<T> | null = null;
  private pending: HoverLabelItem<T> | null = null;
  private timer: ReturnType<typeof setTimeout> | null = null;
  private closedAt = -Infinity;
  private suppressedId: string | null = null;
  private readonly speed = new PointerSpeedTracker();

  constructor(
    private readonly onChange: (item: HoverLabelItem<T> | null) => void,
    private readonly options: {
      openDelayMs?: number;
      cooldownMs?: number;
      checkVelocity?: boolean;
    } = {},
  ) {}

  private get openDelayMs(): number {
    return this.options.openDelayMs ?? HOVER_TIMING.label.openMs;
  }

  private get cooldownMs(): number {
    return this.options.cooldownMs ?? HOVER_TIMING.label.cooldownMs;
  }

  getActive(): HoverLabelItem<T> | null {
    return this.active;
  }

  recordPointerMove(x: number, y: number): void {
    this.speed.record(x, y);
  }

  enterTrigger(item: HoverLabelItem<T>, pointer?: Point2D): void {
    if (pointer) this.speed.record(pointer.x, pointer.y);
    if (this.suppressedId === item.id) return;

    const now = performance.now();
    if (this.active !== null || now - this.closedAt <= this.cooldownMs) {
      this.clearTimer();
      this.pending = null;
      const instant = this.active !== null;
      this.setActive({ ...item, instant });
      return;
    }

    this.pending = item;
    this.scheduleOpen(this.openDelayMs);
  }

  leaveTrigger(id: string): void {
    if (this.suppressedId === id) this.suppressedId = null;
    if (this.pending?.id === id) {
      this.pending = null;
      this.clearTimer();
    }
  }

  leaveGroup(): void {
    this.clearTimer();
    this.pending = null;
    this.suppressedId = null;
    this.speed.reset();
    if (this.active !== null) {
      this.closedAt = performance.now();
      this.setActive(null);
    }
  }

  pressTrigger(id: string): void {
    this.suppressedId = id;
    this.clearTimer();
    this.pending = null;
    if (this.active?.id === id) {
      this.setActive(null);
    }
  }

  focusTrigger(item: HoverLabelItem<T>): void {
    this.clearTimer();
    this.pending = null;
    this.setActive({ ...item, instant: true });
  }

  blurTrigger(id: string): void {
    if (this.active?.id === id) {
      this.setActive(null);
    }
  }

  dismiss(): void {
    this.clearTimer();
    this.pending = null;
    if (this.active !== null) {
      this.setActive(null);
    }
  }

  dispose(): void {
    this.clearTimer();
    this.pending = null;
    this.active = null;
    this.suppressedId = null;
    this.speed.reset();
  }

  private scheduleOpen(delayMs: number): void {
    this.clearTimer();
    this.timer = setTimeout(() => {
      this.timer = null;
      const next = this.pending;
      if (!next) return;
      if (this.options.checkVelocity !== false && this.speed.isFast()) {
        this.scheduleOpen(60);
        return;
      }
      this.pending = null;
      this.setActive({ ...next, instant: false });
    }, delayMs);
  }

  private clearTimer(): void {
    if (this.timer !== null) {
      clearTimeout(this.timer);
      this.timer = null;
    }
  }

  private setActive(next: HoverLabelItem<T> | null): void {
    this.active = next;
    this.onChange(next);
  }
}

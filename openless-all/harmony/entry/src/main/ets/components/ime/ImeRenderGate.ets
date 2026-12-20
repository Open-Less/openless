/**
 * ImeRenderGate — pure render gate models for the HarmonyOS IME.
 *
 * Alignment:
 * - Android ImeRenderState.kt: GeometryStamp / StyleStamp / Transient,
 *   ImeNaturalWidthCache, ImeDisplayLease, ImeUiTrace.
 * - Android ImePresentationContracts.kt: ImeFrameMailbox,
 *   ImeCandidateIdentity, ImeExposureLease.
 *
 * Pure data and pure logic only: no UI imports, no timers, no editor writes.
 * Geometry/style generations never include pointer, scroll or popup state.
 * Trace values and samples are numeric-only; never store text, editor data or
 * coordinates.
 */

/** Static geometry generation. Caller supplies the canonical layout key. */
export class ImeGeometryStamp {
  readonly widthVp: number;
  readonly heightVp: number;
  readonly density: number;
  readonly layoutKey: string;
  readonly inset: boolean;

  constructor(widthVp: number, heightVp: number, density: number, layoutKey: string, inset: boolean) {
    this.widthVp = widthVp;
    this.heightVp = heightVp;
    this.density = density;
    this.layoutKey = layoutKey;
    this.inset = inset;
  }

  equals(other: ImeGeometryStamp): boolean {
    return this.widthVp === other.widthVp &&
      this.heightVp === other.heightVp &&
      this.density === other.density &&
      this.layoutKey === other.layoutKey &&
      this.inset === other.inset;
  }
}

/** Static style generation. Palette identity is a canonical token key. */
export class ImeStyleStamp {
  readonly paletteKey: string;
  readonly fontFamily: string | null;
  readonly fontScale: number;
  readonly language: string;
  readonly letterCase: string;
  readonly enterLabel: string;
  readonly english: boolean;

  constructor(paletteKey: string, fontFamily: string | null, fontScale: number, language: string,
    letterCase: string, enterLabel: string, english: boolean) {
    this.paletteKey = paletteKey;
    this.fontFamily = fontFamily;
    this.fontScale = fontScale;
    this.language = language;
    this.letterCase = letterCase;
    this.enterLabel = enterLabel;
    this.english = english;
  }

  equals(other: ImeStyleStamp): boolean {
    return this.paletteKey === other.paletteKey &&
      this.fontFamily === other.fontFamily &&
      this.fontScale === other.fontScale &&
      this.language === other.language &&
      this.letterCase === other.letterCase &&
      this.enterLabel === other.enterLabel &&
      this.english === other.english;
  }
}

/**
 * C1 static render stamp: structured comparison lets the candidate strip skip
 * rebuilding when geometry and style are unchanged. Transient interaction state
 * deliberately stays outside the stamp.
 */
export class RenderStamp {
  readonly geometry: ImeGeometryStamp;
  readonly style: ImeStyleStamp;

  constructor(geometry: ImeGeometryStamp, style: ImeStyleStamp) {
    this.geometry = geometry;
    this.style = style;
  }

  equals(other: RenderStamp): boolean {
    return this.geometry.equals(other.geometry) && this.style.equals(other.style);
  }
}

/** Interactive state excluded from static render generations. */
export class ImeTransient {
  pressedKey: string | null = null;
  candidateOffset: number = 0;
  popupVisible: boolean = false;

  reset(): void {
    this.pressedKey = null;
    this.candidateOffset = 0;
    this.popupVisible = false;
  }
}

/** Numeric-only trace events (aligned with Android ImeUiTrace.Event). */
export enum ImeUiTraceEvent {
  PRIOR_OFFER = 0,
  PRIOR_STALE,
  PRIOR_COVERED,
  SHADOW_TAP,
  SHADOW_DISAGREE,
  FRAME_TOTAL,
  FRAME_DROPPED,
  FRAME_WORK,
  TOUCH_DOWN,
  TOUCH_UP,
  TOUCH_CANCEL,
  LEASE_DEFER,
  LEASE_APPLY,
  CACHE_CLEAR,
  PANEL_READY,
  PRESSED,
  SNAPSHOT_OFFER,
  SNAPSHOT_APPLY,
  SNAPSHOT_REPLACED,
  VIEW_CREATE,
  VIEW_REMOVE,
  SET_TEXT,
  REQUEST_LAYOUT,
  MEASURE_HIT,
  MEASURE_MISS,
  MEASURE_INVALIDATE,
  REPEAT_PENDING,
  CANCEL_REASON,
  COUNT
}

export enum ImeUiCancelReason {
  EXPLICIT = 0,
  HIDDEN,
  DETACHED,
  GEOMETRY,
  TRIM,
  MOTION,
  REPLACED,
  COUNT
}

export class ImeUiTraceSample {
  readonly event: ImeUiTraceEvent;
  readonly timeNs: number;
  readonly value: number;

  constructor(event: ImeUiTraceEvent, timeNs: number, value: number) {
    this.event = event;
    this.timeNs = timeNs;
    this.value = value;
  }
}

/** Bounded replay/diagnostic ring; numeric-only, default capacity 128. */
export class ImeUiTrace {
  private readonly capacity: number;
  private readonly totals: number[];
  private readonly cancellations: number[];
  private readonly eventSlots: ImeUiTraceEvent[];
  private readonly times: number[];
  private readonly values: number[];
  private next: number = 0;
  private count: number = 0;

  constructor(capacity: number = 128) {
    if (capacity <= 0) {
      throw new Error('ImeUiTrace capacity must be positive');
    }
    this.capacity = capacity;
    this.totals = new Array<number>(ImeUiTraceEvent.COUNT);
    this.cancellations = new Array<number>(ImeUiCancelReason.COUNT);
    this.eventSlots = new Array<ImeUiTraceEvent>(capacity);
    this.times = new Array<number>(capacity);
    this.values = new Array<number>(capacity);
    for (let i = 0; i < ImeUiTraceEvent.COUNT; i++) {
      this.totals[i] = 0;
    }
    for (let i = 0; i < ImeUiCancelReason.COUNT; i++) {
      this.cancellations[i] = 0;
    }
    for (let i = 0; i < capacity; i++) {
      this.eventSlots[i] = ImeUiTraceEvent.PRIOR_OFFER;
      this.times[i] = 0;
      this.values[i] = 0;
    }
  }

  total(event: ImeUiTraceEvent): number {
    if (event < 0 || event >= ImeUiTraceEvent.COUNT) {
      return 0;
    }
    return this.totals[event];
  }

  cancellationCount(reason: ImeUiCancelReason): number {
    if (reason < 0 || reason >= ImeUiCancelReason.COUNT) {
      return 0;
    }
    return this.cancellations[reason];
  }

  cancel(reason: ImeUiCancelReason): void {
    if (reason < 0 || reason >= ImeUiCancelReason.COUNT) {
      return;
    }
    this.cancellations[reason] = this.cancellations[reason] + 1;
    this.record(ImeUiTraceEvent.CANCEL_REASON, reason);
  }

  record(event: ImeUiTraceEvent, value: number = 0, timeNs: number = Date.now() * 1000000): void {
    if (event < 0 || event >= ImeUiTraceEvent.COUNT) {
      return;
    }
    const weight = (event === ImeUiTraceEvent.VIEW_CREATE || event === ImeUiTraceEvent.VIEW_REMOVE)
      ? Math.max(value, 1) : 1;
    this.totals[event] = this.totals[event] + weight;
    this.eventSlots[this.next] = event;
    this.times[this.next] = timeNs;
    this.values[this.next] = value;
    this.next = (this.next + 1) % this.capacity;
    this.count = Math.min(this.count + 1, this.capacity);
  }

  snapshot(): ImeUiTraceSample[] {
    const result: ImeUiTraceSample[] = [];
    for (let offset = 0; offset < this.count; offset++) {
      const index = (this.next - this.count + offset + this.capacity) % this.capacity;
      result.push(new ImeUiTraceSample(this.eventSlots[index], this.times[index], this.values[index]));
    }
    return result;
  }

  clear(): void {
    this.next = 0;
    this.count = 0;
    for (let i = 0; i < this.capacity; i++) {
      this.eventSlots[i] = ImeUiTraceEvent.PRIOR_OFFER;
      this.times[i] = 0;
      this.values[i] = 0;
    }
    for (let i = 0; i < ImeUiTraceEvent.COUNT; i++) {
      this.totals[i] = 0;
    }
    for (let i = 0; i < ImeUiCancelReason.COUNT; i++) {
      this.cancellations[i] = 0;
    }
  }
}

/** Natural-width cache key (mirrors Android ImeNaturalWidthCache.Key with typed typeface). */
export class ImeNaturalWidthKey {
  readonly text: string;
  readonly typeface: string;
  readonly sizePx: number;
  readonly scaleX: number;
  readonly skewX: number;
  readonly letterSpacing: number;
  readonly locales: string;
  readonly features: string | null;
  readonly flags: number;
  readonly direction: number;

  constructor(text: string, typeface: string = '', sizePx: number = 0, scaleX: number = 1, skewX: number = 0,
    letterSpacing: number = 0, locales: string = '', features: string | null = null, flags: number = 0,
    direction: number = 0) {
    this.text = text;
    this.typeface = typeface;
    this.sizePx = sizePx;
    this.scaleX = scaleX;
    this.skewX = skewX;
    this.letterSpacing = letterSpacing;
    this.locales = locales;
    this.features = features;
    this.flags = flags;
    this.direction = direction;
  }

  signature(): string {
    const featurePart = this.features === null ? '-1:' : `${this.features.length}:${this.features}`;
    const parts: string[] = [
      `${this.text.length}:${this.text}`,
      `${this.typeface.length}:${this.typeface}`,
      String(this.sizePx),
      String(this.scaleX),
      String(this.skewX),
      String(this.letterSpacing),
      `${this.locales.length}:${this.locales}`,
      featurePart,
      String(this.flags),
      String(this.direction)
    ];
    return parts.join('|');
  }

  byteCost(): number {
    const featureLength = this.features === null ? 0 : this.features.length;
    return 192 + 2 * (this.text.length + this.locales.length + featureLength);
  }

  equals(other: ImeNaturalWidthKey): boolean {
    return this.signature() === other.signature();
  }
}

class ImeWidthCacheEntry {
  readonly key: ImeNaturalWidthKey;
  readonly value: number;
  readonly cost: number;

  constructor(key: ImeNaturalWidthKey, value: number, cost: number) {
    this.key = key;
    this.value = value;
    this.cost = cost;
  }
}

/** Session-owned LRU width cache: default 512 entries / 256 KB, UTF-16 cost. */
export class ImeNaturalWidthCache {
  private readonly maxEntries: number;
  private readonly maxBytes: number;
  private readonly trace: ImeUiTrace | null;
  private readonly entries: Map<string, ImeWidthCacheEntry>;
  private usedBytes: number = 0;
  private hitCount: number = 0;
  private missCount: number = 0;

  constructor(maxEntries: number = 512, maxBytes: number = 256 * 1024, trace: ImeUiTrace | null = null) {
    this.maxEntries = maxEntries;
    this.maxBytes = maxBytes;
    this.trace = trace;
    this.entries = new Map<string, ImeWidthCacheEntry>();
  }

  get size(): number {
    return this.entries.size;
  }

  get bytes(): number {
    return this.usedBytes;
  }

  get hits(): number {
    return this.hitCount;
  }

  get misses(): number {
    return this.missCount;
  }

  width(key: ImeNaturalWidthKey, measure: () => number): number {
    const signature = key.signature();
    const cached = this.entries.get(signature);
    if (cached !== undefined) {
      this.hitCount++;
      this.record(ImeUiTraceEvent.MEASURE_HIT);
      // Refresh LRU recency: reinsert at the newest end of the Map order.
      this.entries.delete(signature);
      this.entries.set(signature, cached);
      return cached.value;
    }
    this.missCount++;
    this.record(ImeUiTraceEvent.MEASURE_MISS);
    const value = measure();
    const cost = key.byteCost();
    if (!Number.isFinite(value) || cost > this.maxBytes || this.maxEntries <= 0 || this.maxBytes <= 0) {
      return value;
    }
    while (this.entries.size > 0 &&
      (this.entries.size >= this.maxEntries || this.usedBytes + cost > this.maxBytes)) {
      if (!this.evictOldest()) {
        break;
      }
    }
    this.entries.set(signature, new ImeWidthCacheEntry(key, value, cost));
    this.usedBytes += cost;
    return value;
  }

  clear(): void {
    this.entries.clear();
    this.usedBytes = 0;
    this.record(ImeUiTraceEvent.MEASURE_INVALIDATE);
  }

  private evictOldest(): boolean {
    const signatures: string[] = [];
    this.entries.forEach((_entry: ImeWidthCacheEntry, signature: string) => {
      signatures.push(signature);
    });
    if (signatures.length === 0) {
      return false;
    }
    const oldest = signatures[0];
    const removed = this.entries.get(oldest);
    this.entries.delete(oldest);
    if (removed !== undefined) {
      this.usedBytes -= removed.cost;
      if (this.usedBytes < 0) {
        this.usedBytes = 0;
      }
    }
    return true;
  }

  private record(event: ImeUiTraceEvent): void {
    if (this.trace !== null) {
      this.trace.record(event);
    }
  }
}

/**
 * One displayed + one latest deferred snapshot. No timer is granted commit
 * authority: the caller decides when to release the deferred snapshot.
 */
export class ImeDisplayLease<T> {
  private readonly trace: ImeUiTrace | null;
  private activeValue: boolean = false;
  private pendingSnapshot: T | null = null;

  constructor(trace: ImeUiTrace | null = null) {
    this.trace = trace;
  }

  get active(): boolean {
    return this.activeValue;
  }

  get pending(): T | null {
    return this.pendingSnapshot;
  }

  begin(): void {
    this.activeValue = true;
  }

  offer(value: T): T | null {
    if (this.activeValue) {
      if (this.pendingSnapshot !== null) {
        this.record(ImeUiTraceEvent.SNAPSHOT_REPLACED);
      }
      this.pendingSnapshot = value;
      return null;
    }
    return value;
  }

  release(): T | null {
    this.activeValue = false;
    const next = this.pendingSnapshot;
    this.pendingSnapshot = null;
    return next;
  }

  cancel(): void {
    this.activeValue = false;
    this.pendingSnapshot = null;
  }

  private record(event: ImeUiTraceEvent): void {
    if (this.trace !== null) {
      this.trace.record(event);
    }
  }
}

/**
 * Capacity-one, display-only frame mailbox. Commands and editor writes must
 * never enter it. Scheduling may originate on a worker; apply always runs on
 * the scheduler's frame thread (ArkUI main thread).
 */
export class ImeFrameMailbox<T> {
  private readonly schedule: (task: () => void) => void;
  private readonly apply: (value: T) => void;
  private readonly trace: ImeUiTrace | null;
  private pendingValue: T | null = null;
  private scheduled: boolean = false;
  private generationValue: number = 0;
  private offerCount: number = 0;
  private applyCount: number = 0;
  private replaceCount: number = 0;

  constructor(schedule: (task: () => void) => void, apply: (value: T) => void,
    trace: ImeUiTrace | null = null) {
    this.schedule = schedule;
    this.apply = apply;
    this.trace = trace;
  }

  get offers(): number {
    return this.offerCount;
  }

  get applies(): number {
    return this.applyCount;
  }

  get replaced(): number {
    return this.replaceCount;
  }

  get pendingCount(): number {
    return this.pendingValue === null ? 0 : 1;
  }

  offer(value: T): void {
    this.offerCount++;
    this.record(ImeUiTraceEvent.SNAPSHOT_OFFER);
    if (this.pendingValue !== null) {
      this.replaceCount++;
      this.record(ImeUiTraceEvent.SNAPSHOT_REPLACED);
    }
    this.pendingValue = value;
    if (this.scheduled) {
      return;
    }
    this.scheduled = true;
    const ticket = this.generationValue;
    this.schedule(() => {
      this.drain(ticket);
    });
  }

  cancel(): void {
    this.generationValue++;
    this.pendingValue = null;
    this.scheduled = false;
  }

  private drain(ticket: number): void {
    if (ticket !== this.generationValue) {
      return;
    }
    const next = this.pendingValue;
    this.pendingValue = null;
    this.scheduled = false;
    if (next === null) {
      return;
    }
    this.applyCount++;
    this.record(ImeUiTraceEvent.SNAPSHOT_APPLY);
    this.apply(next);
  }

  private record(event: ImeUiTraceEvent): void {
    if (this.trace !== null) {
      this.trace.record(event);
    }
  }
}

/** Content, physical presentation and backend commit authority stay distinct. */
export class ImeCandidateIdentity {
  readonly contentKey: string;
  readonly source: string;
  readonly presentationId: string;
  readonly commitHandle: string;

  constructor(contentKey: string, source: string, presentationId: string, commitHandle: string) {
    this.contentKey = contentKey;
    this.source = source;
    this.presentationId = presentationId;
    this.commitHandle = commitHandle;
  }

  /** Exposure slot key: provider source + presentation id. */
  slotKey(): string {
    return `${this.source.length}:${this.source}|${this.presentationId.length}:${this.presentationId}`;
  }

  equals(other: ImeCandidateIdentity): boolean {
    return this.contentKey === other.contentKey &&
      this.source === other.source &&
      this.presentationId === other.presentationId &&
      this.commitHandle === other.commitHandle;
  }
}

/**
 * Freeze exposed candidate slots for a real composition:
 * - late sources append, never insert;
 * - a pure re-order of the same exposed set follows the provider order;
 * - revoke returns a replacement or null to remove a withdrawn slot immediately;
 * - a new composition key resets the exposed set.
 */
export class ImeExposureLease<T> {
  private readonly identityOf: (value: T) => ImeCandidateIdentity;
  private composition: string | null = null;
  private exposed: T[] = [];

  constructor(identityOf: (value: T) => ImeCandidateIdentity) {
    this.identityOf = identityOf;
  }

  get exposedValues(): T[] {
    return this.exposed.slice();
  }

  offer(compositionKey: string | null, values: T[], revoke: (value: T) => T | null): T[] {
    if (compositionKey === null || compositionKey !== this.composition) {
      this.composition = compositionKey;
      this.exposed = values.slice();
      return this.exposed.slice();
    }
    const incoming: Map<string, T> = new Map<string, T>();
    for (let i = 0; i < values.length; i++) {
      const value = values[i];
      incoming.set(this.identityOf(value).slotKey(), value);
    }
    const retained: T[] = [];
    for (let i = 0; i < this.exposed.length; i++) {
      const old = this.exposed[i];
      const slot = this.identityOf(old).slotKey();
      const found = incoming.get(slot);
      if (found !== undefined) {
        retained.push(found);
        continue;
      }
      const replacement = revoke(old);
      if (replacement !== null) {
        retained.push(replacement);
      }
    }
    const known: Set<string> = new Set<string>();
    for (let i = 0; i < retained.length; i++) {
      known.add(this.identityOf(retained[i]).slotKey());
    }
    const fresh: T[] = [];
    const incomingSlots: Set<string> = new Set<string>();
    for (let i = 0; i < values.length; i++) {
      const slot = this.identityOf(values[i]).slotKey();
      incomingSlots.add(slot);
      if (!known.has(slot)) {
        fresh.push(values[i]);
      }
    }
    const sameSet = fresh.length === 0 && values.length === retained.length &&
      incomingSlots.size === known.size;
    if (sameSet) {
      this.exposed = values.slice();
    } else {
      const next: T[] = retained.slice();
      for (let i = 0; i < fresh.length; i++) {
        next.push(fresh[i]);
      }
      this.exposed = next;
    }
    return this.exposed.slice();
  }

  clear(): void {
    this.composition = null;
    this.exposed = [];
  }
}

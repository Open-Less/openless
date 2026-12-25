// Platform-independent UI policy. No editor effects are coalesced here.
export interface CandidateHandle {
  session: string;
  generation: number;
  lease: number;
  revision: number;
  token: string;
  text: string;
  external: boolean;
  source: string;
  contentKey: string;
  presentationId: string;
  // Native C API does not expose a trustworthy consumption span. Unknown
  // remains -1/-1; never infer it from the length of the displayed Hanzi.
  consumeStart: number;
  consumeEnd: number;
}

// Glide/prediction rows are literal-adoption intents, not native candidate IDs.
// Their text is part of the intent; other duplicate actor IDs fail closed.
export function actorSlotKey(id: string, text: string): string {
  return JSON.stringify(id === 'glide' || id === 'prediction' ? [id, text] : [id]);
}

export function candidateContentKey(source: string, token: string, text: string, start: number, end: number): string {
  return JSON.stringify([source, token, text, start, end]);
}

export function candidateAuthorized(handle: CandidateHandle, current: CandidateHandle[]): boolean {
  if (handle.consumeStart !== -1 || handle.consumeEnd !== -1) return false;
  return current.some((row: CandidateHandle) => row.session === handle.session &&
    row.generation === handle.generation && row.lease === handle.lease && row.revision === handle.revision &&
    row.token === handle.token && row.text === handle.text && row.external === handle.external &&
    row.source === handle.source && row.contentKey === handle.contentKey && row.presentationId === handle.presentationId &&
    row.consumeStart === handle.consumeStart && row.consumeEnd === handle.consumeEnd);
}

/** Explicit bounded pages: no total-count-dependent ArkUI subtree construction. */
export function viewportPage(page: number, count: number, size: number = 24): number {
  const limit = Math.max(1, Math.trunc(size));
  return Math.max(0, Math.min(Number.isFinite(page) ? Math.trunc(page) : 0, Math.ceil(count / limit) - 1));
}

export interface ClipboardSuggestion {
  id: string;
  kind: string;
  label: string;
  value: string;
  expiresAt: number;
}

const OTP_KEYWORD: string = '(?:验证码|校验码|动态码|短信码|确认码|verification\\s*code|one[-\\s]*time\\s*(?:code|password)|\\bOTP\\b|\\bcode\\b)';

/**
 * Extract a one-time code (4-8 digits, or 4-8 alphanumerics containing a
 * digit) near a keyword such as 验证码/动态码/校验码/code/OTP, in either
 * order ("123456是您的验证码"). Returns '' when nothing reliable matches:
 * a bare keyword without a nearby code, or a lone number inside a longer
 * text, must never be guessed. Callers keep such texts out of history but
 * show no chip.
 */
export function extractOtpCode(text: string): string {
  if (!text || text.length > 16384) return '';
  // A bare URL / parcel string must never yield a "code": its digit runs
  // (ports, paths) sit next to no keyword, but a URL containing e.g.
  // "?code=123456" would otherwise match the keyword path below and turn a
  // link into an OTP chip. OTPs come from SMS-style prose, not literals.
  if (/^https?:\/\//i.test(text.trim())) return '';
  const trimmed = text.trim();
  const bare = trimmed.match(/^([0-9]{4,8})$/);
  if (bare) return bare[1];
  const near = new RegExp(OTP_KEYWORD + '[\\s\\S]{0,24}?\\b([0-9]{4,8}|(?=[A-Za-z0-9]*[0-9])[A-Za-z0-9]{4,8})\\b', 'i').exec(text);
  if (near) return near[1];
  const reversed = new RegExp('\\b([0-9]{4,8}|(?=[A-Za-z0-9]*[0-9])[A-Za-z0-9]{4,8})\\b[\\s\\S]{0,24}?' + OTP_KEYWORD, 'i').exec(text);
  if (reversed) return reversed[1];
  return '';
}

export function containsOtp(text: string): boolean {
  if (text.length > 16384) return false;
  if (/^[0-9]{4,8}$/.test(text.trim())) return true;
  return new RegExp(OTP_KEYWORD, 'i').test(text) && extractOtpCode(text).length > 0;
}

export function redactClipboard(text: string): string {
  return text.slice(0, 16384)
    .replace(/\b[0-9]{4,18}\b/g, '••••')
    .replace(/[A-Z0-9._%+-]+@[A-Z0-9.-]+\.[A-Z]{2,}/gi, '•••@•••')
    .replace(/([?&#][^=\s]+)=([^&#\s]*)/g, '$1=•••');
}

/** Only called after an explicit native PasteButton grant. No network or history. */
export function structuredClipboard(text: string, now: number): ClipboardSuggestion[] {
  if (!text || text.length > 16384 || !Number.isFinite(now)) return [];
  const rows: ClipboardSuggestion[] = [];
  const otpCode = extractOtpCode(text);
  // Letter-containing codes get no generic preview row (incl. redacted).
  if (otpCode && /[A-Za-z]/.test(otpCode)) return [];
  if (otpCode) {
    rows.push({ id: 'otp', kind: 'otp', label: '验证码（请核对）', value: otpCode, expiresAt: now + 120000 });
  } else if (new RegExp(OTP_KEYWORD, 'i').test(text) && !/^https?:\/\//i.test(text.trim())) {
    return []; // Keyword present but no reliable code: stay out of history and previews.
  } else {
    // Exact HTTP(S) literal only: do not strip query, decode escapes, open links
    // or accept credentials/control characters/ambiguous trailing punctuation.
    const literal = text.trim();
    if (/^https?:\/\/[^\s/@:]+(?::[0-9]{1,5})?(?:[/?#][^\s]*)?$/i.test(literal) && !/[\u0000-\u0020\u007f]/.test(literal)) {
      rows.push({ id: 'url', kind: 'url', label: '完整链接（保留参数，不联网）', value: literal, expiresAt: now + 120000 });
    }
    const parcel = text.match(/(?:快递单号|运单号|物流单号)\s*[:：]?\s*([A-Z0-9]{10,22})(?![A-Z0-9])/i);
    if (parcel && /[0-9]/.test(parcel[1])) rows.push({ id: 'parcel', kind: 'parcel', label: '快递单号（未联网核验）', value: parcel[1], expiresAt: now + 120000 });
  }
  const redacted = redactClipboard(text);
  if (redacted !== text) rows.push({ id: 'redacted', kind: 'redacted', label: '脱敏后粘贴（请先预览）', value: redacted, expiresAt: now + 120000 });
  return rows.slice(0, 3);
}

export function feedbackDuration(intent: string, reduced: boolean): number {
  if (reduced) return 0;
  if (intent === 'selection') return 18;
  if (intent === 'lock') return 24;
  if (intent === 'error') return 28;
  if (intent === 'function') return 12;
  return 7;
}

/** User comfort recipes, not a claim of actuator-specific calibration. */
export function feedbackGain(intent: string, profile: number): number {
  const base = intent === 'selection' ? 0.22 : intent === 'function' ? 0.14 : 0.18;
  return base * (profile === 0 ? 0.6 : profile === 2 ? 1.2 : 1);
}

export function tunedFeedbackDuration(intent: string, reduced: boolean, profile: number): number {
  return Math.round(feedbackDuration(intent, reduced) * (profile === 0 ? 0.65 : profile === 2 ? 1.15 : 1));
}

export interface DraftRun { text: string; start: number; end: number; }

/** Display-only whitespace hints: never feed these glyphs into the writer. */
export function draftDisplayLabel(text: string): string {
  if (text === ' ') return '␠';
  if (text === '\t') return '⇥';
  if (text === '\r\n' || text === '\n' || text === '\r') return '↵';
  return text;
}

/** Code-point offsets match actor protocol; common composed emoji/marks stay together. */
export function draftRuns(text: string): DraftRun[] {
  const points = Array.from(text);
  const rows: DraftRun[] = [];
  let regional = 0;
  for (let index = 0; index < points.length; index++) {
    const cp = points[index].codePointAt(0) || 0;
    const previous = index > 0 ? points[index - 1].codePointAt(0) : 0;
    const mark = (cp >= 0x300 && cp <= 0x36f) || (cp >= 0x1ab0 && cp <= 0x1aff) ||
      (cp >= 0x1dc0 && cp <= 0x1dff) || (cp >= 0x20d0 && cp <= 0x20ff) ||
      (cp >= 0xfe20 && cp <= 0xfe2f) || (cp >= 0xfe00 && cp <= 0xfe0f) ||
      (cp >= 0x1f3fb && cp <= 0x1f3ff) || (cp >= 0xe0100 && cp <= 0xe01ef) ||
      // Emoji subdivision flags use tag letters plus CANCEL TAG. Keep their
      // invisible suffix with the visible flag during positioning/backspace.
      (cp >= 0xe0020 && cp <= 0xe007f) || cp === 0x200c || cp === 0x20e3;
    const flag = cp >= 0x1f1e6 && cp <= 0x1f1ff;
    const left = hangulClass(previous || 0); const right = hangulClass(cp);
    const hangul = (left === 1 && [1, 2, 4, 5].includes(right)) ||
      ([2, 4].includes(left) && [2, 3].includes(right)) || ([3, 5].includes(left) && right === 3);
    const control = cp === 13 || cp === 10 || previous === 13 || previous === 10;
    const join = rows.length > 0 && ((previous === 13 && cp === 10) || (!control &&
      (hangul || mark || cp === 0x200d || previous === 0x200d || (flag && regional % 2 === 1))));
    if (join) { rows[rows.length - 1].text += points[index]; rows[rows.length - 1].end = index + 1; }
    else rows.push({ text: points[index], start: index, end: index + 1 });
    regional = flag ? regional + 1 : 0;
  }
  return rows;
}

function hangulClass(cp: number): number {
  if ((cp >= 0x1100 && cp <= 0x115f) || (cp >= 0xa960 && cp <= 0xa97c)) return 1;
  if ((cp >= 0x1160 && cp <= 0x11a7) || (cp >= 0xd7b0 && cp <= 0xd7c6)) return 2;
  if ((cp >= 0x11a8 && cp <= 0x11ff) || (cp >= 0xd7cb && cp <= 0xd7fb)) return 3;
  if (cp >= 0xac00 && cp <= 0xd7a3) return (cp - 0xac00) % 28 === 0 ? 4 : 5;
  return 0;
}

export function clipboardNeedsPreview(text: string): boolean { return text.length > 120 || /[\r\n]/.test(text); }

/** Snap explicit cursor requests to a cluster end (protocol code-point offsets). */
export function draftBoundary(text: string, cursor: number): number {
  const count = Array.from(text).length;
  const position = cursor < 0 ? count : Math.max(0, Math.min(count, cursor));
  return draftRuns(text).find((row: DraftRun) => row.end >= position && position > row.start)?.end || position;
}

export function draftStep(text: string, cursor: number, delta: number): number {
  const bounds = [0].concat(draftRuns(text).map((row: DraftRun) => row.end));
  const position = cursor < 0 ? Array.from(text).length : cursor;
  let index = bounds.findIndex((bound: number) => bound >= position);
  if (index < 0) index = bounds.length - 1;
  return bounds[Math.max(0, Math.min(bounds.length - 1, index + Math.trunc(Number.isFinite(delta) ? delta : 0)))];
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

/** Fixed-size anonymous timing ledger; no event IDs, timestamps or text retained.
 * Bucket counts describe CPU callback wait, never actual display presentation. */
export class FrontendTimingLedger {
  private buckets: number[] = [0, 0, 0, 0, 0, 0];
  record(milliseconds: number): void {
    if (!Number.isFinite(milliseconds) || milliseconds < 0) return;
    const limits = [4, 8, 16, 32, 100];
    let index = limits.findIndex((limit: number) => milliseconds <= limit);
    if (index < 0) index = 5;
    this.buckets[index] = Math.min(2147483647, this.buckets[index] + 1);
  }
  snapshot(): number[] { return this.buckets.slice(); }
}

/** Capacity-one presentation mailbox. The attached native panel supplies the frame scheduler. */
export class PresentationBatch {
  private pending?: () => void;
  private scheduled: boolean = false;
  private epoch: number = 0;
  private waitLedger: FrontendTimingLedger = new FrontendTimingLedger();
  timingDiagnostics(): number[] { return this.waitLedger.snapshot(); }
  // Anonymous local counters. Callback completion is NOT proof of pixels
  // presented; no raw/preedit/candidate/clipboard payload enters diagnostics.
  private offered: number = 0;
  private applied: number = 0;
  private coalesced: number = 0;
  private cancelled: number = 0;
  diagnostics(): number[] { return [this.offered, this.applied, this.coalesced, this.cancelled]; }
  private schedule: (apply: () => void) => void = (apply: () => void): void => { Promise.resolve().then(apply); };
  setScheduler(schedule: (apply: () => void) => void): void {
    this.cancel();
    this.schedule = schedule;
  }
  offer(apply: () => void): void {
    this.offered = Math.min(2147483647, this.offered + 1);
    if (this.pending) this.coalesced = Math.min(2147483647, this.coalesced + 1);
    this.pending = apply;
    if (this.scheduled) return;
    this.scheduled = true;
    const epoch = this.epoch;
    const queuedAt = Date.now();
    this.schedule(() => {
      if (epoch !== this.epoch) return;
      this.scheduled = false;
      const next = this.pending;
      this.pending = undefined;
      if (next) {
        this.waitLedger.record(Date.now() - queuedAt);
        this.applied = Math.min(2147483647, this.applied + 1); next();
      }
    });
  }
  cancel(): void {
    if (this.pending) this.cancelled = Math.min(2147483647, this.cancelled + 1);
    this.epoch++; this.pending = undefined; this.scheduled = false;
  }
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

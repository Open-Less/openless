// Trusted backend-only inputSession contract. Not registered as a N-API/JS/UI entry point.
export interface BackendScope { session: string; generation: string; revision: string; }
export interface BackendToken { session: string; transaction: string; attempt: string; }
export interface BackendState { editor: string; documentRevision: string; start: number;
  end: number; field: string; composing: boolean; verified: boolean; }
export interface BackendWrite { scope: BackendScope; token: BackendToken; expected: BackendState;
  text: string; consumeEnd: number; kind?: string; replaceStart?: number; replaceEnd?: number; expectedInserted?: string; selectionAfter?: number; selectionEndAfter?: number; }
export type BackendResult = 'applied' | 'not_applied' | 'outcome_unknown' | 'busy' | 'duplicate' | 'disabled' | 'limit' | 'invalid_grant';

// Native editor domain MUST recompare expected AND call stillAuthorized immediately before
// mutation. Promise resolution alone is NOT proof of Applied. No rollback via reverse writes.
export interface InputSessionPort {
  onEditorThread(): boolean;
  inspect(): Promise<BackendState>;
  beginBatchEdit(): Promise<boolean>;
  commitText(expected: BackendState, text: string, stillAuthorized: () => boolean): Promise<BackendResult>;
  endBatchEdit(): Promise<boolean>;
  undoCommit?(expected: BackendState, start: number, end: number, text: string, expectedInserted: string, stillAuthorized: () => boolean): Promise<BackendResult>;
  dailyEdit?(write: BackendWrite, stillAuthorized: () => boolean): Promise<BackendResult>;
  // Capability parity only: local-composition grants NEVER authorize these operations.
  setComposingText(text: string): Promise<boolean>;
  deleteSurroundingText(beforeUtf16: number, afterUtf16: number): Promise<boolean>;
  recoveryReady(token: BackendToken): Promise<boolean>;
}
function scopeEqual(a: BackendScope | undefined, b: BackendScope): boolean {
  return a !== undefined && a.session === b.session && a.generation === b.generation && a.revision === b.revision;
}
function tokenKey(t: BackendToken): string { return `${t.session}/${t.transaction}/${t.attempt}`; }
function id(s: string): boolean {
  return /^(0|[1-9][0-9]{0,19})$/.test(s) && (s.length < 20 || s <= '18446744073709551615');
}
function stateEqual(a: BackendState, b: BackendState): boolean {
  return a.editor === b.editor && a.documentRevision === b.documentRevision && a.start === b.start &&
    a.end === b.end && a.field === b.field && a.composing === b.composing && a.verified === b.verified;
}
function scalars(text: string): number { return Array.from(text).length; }
// English double-space (daily.rs daily_double_space, English branch): caret is a collapsed
// selection, the single ASCII space before it is replaced by ". ", caret lands at caret+1.
// All offsets are Unicode scalar (code point) counts; Array.from iterates code points.
export function englishDoubleSpaceContextOk(document: string, caret: number): boolean {
  const chars = Array.from(document);
  if (!Number.isInteger(caret) || caret < 1 || caret > chars.length) return false;
  if (chars[caret - 1] !== ' ') return false;
  const stem = chars.slice(0, caret - 1);
  const last = stem[stem.length - 1];
  if (last === undefined || !/^\p{Alphabetic}$/u.test(last)) return false;
  const tokens = stem.join('').split(/\s+/u).filter((t) => t.length > 0);
  const token = tokens[tokens.length - 1];
  return token !== undefined && !/[.:\/@\\]/.test(token);
}
export function isEnglishDoubleSpaceShape(w: BackendWrite): boolean {
  return w.kind === 'punctuation' && w.consumeEnd === 0 && w.text === '. ' &&
    w.expected !== undefined && w.expected.start === w.expected.end && Number.isInteger(w.expected.start) &&
    w.expected.start >= 1 && w.expected.start <= 4096 &&
    w.replaceStart === w.expected.start - 1 && w.replaceEnd === w.expected.end &&
    w.expectedInserted === ' ' &&
    w.selectionAfter === w.expected.start + 1 && w.selectionAfter <= 4096 &&
    (w.selectionEndAfter === undefined || w.selectionEndAfter === w.selectionAfter);
}

export class ImeBackendExecutor {
  private running: boolean = false;
  private bound: BackendScope | undefined = undefined;
  private seen: Set<string> = new Set<string>();
  private unknown: string = '';
  constructor(private port: InputSessionPort, private enabled: boolean = false) {}
  bindScope(scope: BackendScope | undefined): void {
    // copy values: caller mutation must not rewrite the current authorization
    this.bound = scope ? { session: scope.session, generation: scope.generation, revision: scope.revision } : undefined;
  }
  async execute(grant: BackendWrite, expired: () => boolean = () => false): Promise<BackendResult> {
    if (!this.enabled) return 'disabled';
    if (this.running) return 'busy';
    this.running = true;
    // Snapshot trusted grant before any await; no caller can mutate its token/anchor afterward.
    const w: BackendWrite = { scope: { ...grant.scope }, token: { ...grant.token }, expected: { ...grant.expected }, text: grant.text, consumeEnd: grant.consumeEnd, kind: grant.kind, replaceStart: grant.replaceStart, replaceEnd: grant.replaceEnd, expectedInserted: grant.expectedInserted, selectionAfter: grant.selectionAfter, selectionEndAfter: grant.selectionEndAfter };
    try {
      if (this.unknown) return 'busy';
      if (!this.valid(w)) return 'invalid_grant';
      const key = tokenKey(w.token);
      if (this.seen.has(key)) return 'duplicate';
      if (this.seen.size >= 4096) return 'limit';
      this.seen.add(key);
      let batch = false; let mutationIssued = false;
      let outcome: BackendResult = 'not_applied';
      try {
        if (!this.port.onEditorThread() || expired() || !await this.current(w)) return outcome;
        batch = true;
        if (!await this.port.beginBatchEdit()) return outcome;
        if (expired() || !await this.current(w)) return outcome;
        mutationIssued = true;
        const guard = () => scopeEqual(this.bound, w.scope) && !expired();
        const receipt = (w.kind === 'cursor' || w.kind === 'punctuation' || w.kind === 'suggestion') ? (this.port.dailyEdit ? await this.port.dailyEdit(w,guard) : 'not_applied') : (w.kind === 'undo' || w.kind === 'delete') ? (this.port.undoCommit ? await this.port.undoCommit(w.expected, w.replaceStart as number, w.replaceEnd as number, w.text, w.expectedInserted as string, guard) : 'not_applied') : await this.port.commitText(w.expected, w.text, guard);
        outcome = (receipt === 'applied' || receipt === 'not_applied' || receipt === 'outcome_unknown') ? receipt : 'outcome_unknown';
        if (expired()) outcome = 'outcome_unknown';
      } catch (_) { outcome = mutationIssued ? 'outcome_unknown' : 'not_applied'; }
      finally {
        if (batch) {
          try { if (!await this.port.endBatchEdit() && mutationIssued) outcome = 'outcome_unknown'; }
          catch (_) { if (mutationIssued) outcome = 'outcome_unknown'; }
        }
      }
      try { if (mutationIssued && expired()) outcome = 'outcome_unknown'; }
      catch (_) { if (mutationIssued) outcome = 'outcome_unknown'; }
      if (outcome === 'outcome_unknown') this.unknown = key;
      return outcome;
    } finally { this.running = false; }
  }
  async reconcile(token: BackendToken): Promise<boolean> {
    if (!this.enabled || this.running) return false;
    this.running = true;
    try {
      const captured: BackendToken = { ...token };
      if (this.unknown !== tokenKey(captured) || !await this.port.recoveryReady(captured)) return false;
      this.unknown = ''; this.bound = undefined;
      return true;
    } catch (_) { return false; }
    finally { this.running = false; }
  }
  private async current(w: BackendWrite): Promise<boolean> {
    if (!scopeEqual(this.bound, w.scope) || !w.expected.verified || w.expected.composing) return false;
    const actual = await this.port.inspect();
    return scopeEqual(this.bound, w.scope) && stateEqual(actual, w.expected);
  }
  private valid(w: BackendWrite): boolean {
    return [w.scope.session, w.scope.generation, w.scope.revision, w.token.session, w.token.transaction,
      w.token.attempt, w.expected.editor, w.expected.documentRevision].every(id) &&
      w.scope.session === w.token.session && Number.isInteger(w.expected.start) && Number.isInteger(w.expected.end) &&
      w.expected.start >= 0 && w.expected.end >= w.expected.start && w.expected.end <= 0xffffffff &&
      Number.isInteger(w.consumeEnd) && w.text.length <= 8192 && scalars(w.text) <= 4096 &&
      ((w.kind === 'cursor' || w.kind === 'punctuation' || w.kind === 'suggestion') ?
      (isEnglishDoubleSpaceShape(w) || (w.consumeEnd === 0 && Number.isInteger(w.selectionAfter) && w.selectionAfter !== undefined && w.selectionAfter >= 0 && w.selectionAfter <= 4096 && (w.selectionEndAfter === undefined || (Number.isInteger(w.selectionEndAfter) && w.selectionEndAfter >= w.selectionAfter && w.selectionEndAfter <= 4096)) && w.replaceStart === w.expected.start && w.replaceEnd === w.expected.end && w.expectedInserted !== undefined && Array.from(w.expectedInserted).length === w.expected.end-w.expected.start && (w.kind === 'cursor' ? w.text.length === 0 && (w.selectionEndAfter === undefined || w.selectionEndAfter === w.selectionAfter) : w.text.length > 0))) : (w.kind === undefined || w.kind === 'commit') ? (w.consumeEnd >= 1 && w.consumeEnd <= 4096 && w.text.length > 0 && w.selectionAfter === undefined && w.selectionEndAfter === undefined && w.replaceStart === undefined && w.replaceEnd === undefined && w.expectedInserted === undefined) :
      ((w.kind === 'undo' || (w.kind === 'delete' && w.text.length === 0)) && w.consumeEnd === 0 && Number.isInteger(w.replaceStart) && Number.isInteger(w.replaceEnd) && w.replaceStart !== undefined && w.replaceEnd !== undefined && w.expectedInserted !== undefined &&
        w.replaceStart >= 0 && w.replaceEnd > w.replaceStart && w.replaceEnd <= 0xffffffff && ((w.kind === 'undo' && w.expected.start === w.expected.end && w.expected.end === w.replaceEnd) || (w.kind === 'delete' && w.expected.start >= w.replaceStart && w.expected.end <= w.replaceEnd && (w.replaceStart === 0 || w.expected.end === w.replaceEnd))) &&
        w.expectedInserted.length <= 8192 && scalars(w.expectedInserted) === w.replaceEnd - w.replaceStart));
  }
}

export interface BackendOptions { learning: boolean; rerank: boolean; rejection: boolean;
  cloudConsent: boolean; localSpeech: boolean; sensitiveLocal: boolean; advanced?: boolean; }
export class ImeBackendSignals {
  private scope: BackendScope | undefined = undefined;
  private field: string = 'unknown';
  private options: BackendOptions = { learning: false, rerank: false, rejection: false, cloudConsent: false, localSpeech: false, sensitiveLocal: false };
  private hostBusy: boolean = false;
  constructor(private enabled: boolean = false) {}
  bind(scope: BackendScope | undefined, field: string, options: BackendOptions, hostBusy: boolean = false): void {
    this.scope = scope ? { ...scope } : undefined; this.field = field; this.options = { ...options }; this.hostBusy = hostBusy;
  }
  authorize(captured: BackendScope, operation: string): boolean {
    if (!this.enabled || !scopeEqual(this.scope, captured) || this.hostBusy) return false;
    switch (operation) {
      case 'learning': case 'stats': return this.field === 'normal' && this.options.learning;
      case 'rejection': return this.field === 'normal' && this.options.learning && this.options.rejection;
      case 'rerank': return this.field === 'normal' && this.options.rerank;
      case 'spatial': case 'glide': case 'prediction': case 'undo_commit': return this.field === 'normal' && this.options.advanced === true;
      case 'calibration': case 'calibration_stats': return this.field === 'normal' && this.options.learning && this.options.advanced === true;
      case 'cloud_asr': return this.field === 'normal' && this.options.cloudConsent;
      case 'local_asr': return this.options.localSpeech && (this.field === 'normal' || this.options.sensitiveLocal);
      default: return false;
    }
  }
}

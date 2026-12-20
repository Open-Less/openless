// Pure voice UI model for the HarmonyOS IME.
// Parity source: android/kotlin/ImeVoiceUiState.kt, ImeVoiceFramePolicy.kt,
// ImeScopedFrameGate.kt and OpenLessImeService.kt (silence watch, 0.02 threshold).
// No UI/framework imports: the projection is unidirectional and unit-testable.

/** Audio level below this value is treated as silence (no waveform sample). */
export const IME_VOICE_SILENCE_THRESHOLD: number = 0.02;

/** Delay before a recording session without any audible sample shows a warning. */
export const IME_VOICE_SILENCE_CHECK_DELAY_MS: number = 3000;

/** Clamp a raw audio level to the UI range [0, 1]; non-finite values become 0. */
export function normalizeVoiceLevel(level: number): number {
  if (!Number.isFinite(level)) return 0;
  if (level < 0) return 0;
  if (level > 1) return 1;
  return level;
}

/** True when a frame level is below the 0.02 silence threshold. */
export function isVoiceLevelSilent(level: number): boolean {
  return normalizeVoiceLevel(level) < IME_VOICE_SILENCE_THRESHOLD;
}

export enum ImeVoicePhase {
  IDLE,
  STARTING,
  RECORDING,
  PROCESSING,
  SUBMITTING,
  DONE,
  CANCELLED,
  ERROR,
}

export enum ImeVoiceMode {
  DICTATION,
  RAW,
  QUICK_NOTE,
  CLOUD_NOTE,
}

/** Pure UI snapshot; business flags are never written back from UI state. */
export interface ImeVoiceUiSnapshot {
  phase: ImeVoicePhase;
  mode: ImeVoiceMode;
  message: string;
  audioLevel: number;
  recording: boolean;
  processing: boolean;
  editorLocked: boolean;
  canCancel: boolean;
  canStart: boolean;
}

/**
 * Ownership token `(epoch, requestId)` for a single voice request.
 * Equality is exact value equality; zero and negative values are valid.
 */
export class ImeRequestOwner {
  readonly epoch: number;
  readonly requestId: number;

  constructor(epoch: number, requestId: number) {
    this.epoch = epoch;
    this.requestId = requestId;
  }

  matches(epoch: number, requestId: number): boolean {
    return this.epoch === epoch && this.requestId === requestId;
  }
}

/** Tighten capabilities by ownership/permission/field state without reopening busy work. */
export function withEligibility(
  snapshot: ImeVoiceUiSnapshot,
  ownsRequest: boolean,
  microphoneGranted: boolean,
  sensitiveField: boolean,
  foreignBusy: boolean,
): ImeVoiceUiSnapshot {
  return {
    phase: snapshot.phase,
    mode: snapshot.mode,
    message: snapshot.message,
    audioLevel: snapshot.audioLevel,
    recording: snapshot.recording,
    processing: snapshot.processing,
    editorLocked: snapshot.editorLocked,
    canCancel: snapshot.canCancel && ownsRequest,
    canStart: snapshot.canStart && microphoneGranted && !sensitiveField && !foreignBusy,
  };
}

/** Waveform level for rendering: exactly 0 when idle, silent, or below threshold. */
export function voiceWaveformLevel(snapshot: ImeVoiceUiSnapshot): number {
  if (!snapshot.recording) return 0;
  const level: number = normalizeVoiceLevel(snapshot.audioLevel);
  return level < IME_VOICE_SILENCE_THRESHOLD ? 0 : level;
}

/** Maps legacy voice state flags to a UI snapshot with state/mode priority. */
export class ImeVoiceUiProjection {
  static fromLegacy(
    state: string,
    recording: boolean,
    processing: boolean,
    cloudSubmitting: boolean,
    raw: boolean,
    quickNote: boolean,
    cloud: boolean,
    message: string,
    level: number = 0,
    awaitingStart: boolean = false,
  ): ImeVoiceUiSnapshot {
    let phase: ImeVoicePhase;
    if (recording) {
      phase = awaitingStart ? ImeVoicePhase.STARTING : ImeVoicePhase.RECORDING;
    } else if (processing) {
      phase = ImeVoicePhase.PROCESSING;
    } else if (cloudSubmitting) {
      phase = ImeVoicePhase.SUBMITTING;
    } else {
      phase = ImeVoiceUiProjection.terminalPhase(state);
    }

    let mode: ImeVoiceMode;
    if (raw) {
      mode = ImeVoiceMode.RAW;
    } else if (quickNote) {
      mode = ImeVoiceMode.QUICK_NOTE;
    } else if (cloud || cloudSubmitting) {
      mode = ImeVoiceMode.CLOUD_NOTE;
    } else {
      mode = ImeVoiceMode.DICTATION;
    }

    const audioLevel: number = recording ? normalizeVoiceLevel(level) : 0;
    return {
      phase: phase,
      mode: mode,
      message: message,
      audioLevel: audioLevel,
      recording: recording,
      processing: processing,
      editorLocked: recording || processing || cloudSubmitting,
      canCancel: recording || processing,
      canStart: !recording && !processing,
    };
  }

  static withEligibility(
    snapshot: ImeVoiceUiSnapshot,
    ownsRequest: boolean,
    microphoneGranted: boolean,
    sensitiveField: boolean,
    foreignBusy: boolean,
  ): ImeVoiceUiSnapshot {
    return withEligibility(snapshot, ownsRequest, microphoneGranted, sensitiveField, foreignBusy);
  }

  private static terminalPhase(state: string): ImeVoicePhase {
    const normalized: string = state.trim().toLowerCase();
    if (normalized === 'done') return ImeVoicePhase.DONE;
    if (normalized === 'cancelled' || normalized === 'canceled') return ImeVoicePhase.CANCELLED;
    if (normalized === 'error') return ImeVoicePhase.ERROR;
    return ImeVoicePhase.IDLE;
  }
}

/** Action selected for an owned capsule frame. */
export enum ImeVoiceFrameAction {
  EXTERNAL,
  IGNORE,
  RECORDING,
  PROCESSING,
  WAIT_RESULT,
  EXTERNALLY_COMPLETED,
  CANCELLED,
  ERROR,
}

export class ImeVoiceFramePolicy {
  static canApplyQueuedStartActions(bufferedState: string | null): boolean {
    if (bufferedState === null) return true;
    return bufferedState !== 'transcribing' && bufferedState !== 'polishing' &&
      bufferedState !== 'done' && bufferedState !== 'cancelled' && bufferedState !== 'error';
  }

  static resolve(
    ownsRequest: boolean,
    captureEnded: boolean,
    state: string,
    stopSubmitted: boolean = captureEnded,
  ): ImeVoiceFrameAction {
    if (!ownsRequest) return ImeVoiceFrameAction.EXTERNAL;
    if (state === 'recording') {
      return captureEnded ? ImeVoiceFrameAction.IGNORE : ImeVoiceFrameAction.RECORDING;
    }
    if (state === 'transcribing' || state === 'polishing') {
      return ImeVoiceFrameAction.PROCESSING;
    }
    if (state === 'done') {
      return stopSubmitted ? ImeVoiceFrameAction.WAIT_RESULT : ImeVoiceFrameAction.EXTERNALLY_COMPLETED;
    }
    if (state === 'cancelled') return ImeVoiceFrameAction.CANCELLED;
    if (state === 'error') return ImeVoiceFrameAction.ERROR;
    return ImeVoiceFrameAction.IGNORE;
  }
}

/** Capsule status frame; non-blank sessionId is treated as an opaque identifier. */
export interface ImeCapsuleFrame {
  sessionId: string | null;
  state: string;
  message: string | null;
  level: number;
}

export enum ImeFrameDisposition {
  /** Exact match with the bound owner id: only this frame may change own flags/RMS. */
  OWNED,
  /** No owner: frame belongs to another entry point and grants no action. */
  EXTERNAL,
  /** Owner exists but is unbound: retain latest frame per id until bind flush. */
  BUFFERED,
  /** Owner bound to another id: frame of a different session must not affect us. */
  FOREIGN,
  /** Owner exists but frame carries no usable id: cannot be attributed. */
  UNIDENTIFIED,
  /** Id already retired (ended/cancelled): late frame, drop it. */
  STALE,
}

/**
 * Session-scoped frame gate filtering broadcast capsule frames to the active
 * IME request. Buffered and retired ids are bounded and ordered oldest-first.
 */
export class ImeScopedFrameGate {
  private readonly bufferLimit: number;
  private readonly retiredLimit: number;
  private readonly bufferIds: string[] = [];
  private readonly bufferFrames: ImeCapsuleFrame[] = [];
  private readonly retiredIds: string[] = [];
  private owner: ImeRequestOwner | null = null;
  private boundSessionId: string | null = null;
  bufferedCount: number = 0;
  retiredCount: number = 0;

  constructor(bufferLimit: number = 4, retiredLimit: number = 8) {
    const normalizedBuffer: number = Number.isFinite(bufferLimit) ? Math.floor(bufferLimit) : 1;
    const normalizedRetired: number = Number.isFinite(retiredLimit) ? Math.floor(retiredLimit) : 1;
    this.bufferLimit = Math.max(1, normalizedBuffer);
    this.retiredLimit = Math.max(1, normalizedRetired);
  }

  begin(owner: ImeRequestOwner): void {
    this.retireInternal(this.boundSessionId);
    this.boundSessionId = null;
    this.clearBuffer();
    this.owner = owner;
  }

  /** Binds `owner` to `sessionId` and returns its latest buffered frame, if any. */
  bind(owner: ImeRequestOwner, sessionId: string): ImeCapsuleFrame | null {
    const current: ImeRequestOwner | null = this.owner;
    if (current === null) return null;
    if (!current.matches(owner.epoch, owner.requestId)) return null;
    if (!this.isKnownId(sessionId)) return null;
    if (this.isRetired(sessionId)) return null;
    const existing: string | null = this.boundSessionId;
    if (existing !== null && existing !== sessionId) return null;
    this.boundSessionId = sessionId;
    let frame: ImeCapsuleFrame | null = null;
    const index: number = this.bufferIds.indexOf(sessionId);
    if (index >= 0 && index < this.bufferFrames.length) {
      frame = this.bufferFrames[index];
    }
    this.clearBuffer();
    return frame;
  }

  /** True if `owner` is bound to the active non-retired `sessionId`. */
  isBound(owner: ImeRequestOwner, sessionId: string): boolean {
    const current: ImeRequestOwner | null = this.owner;
    if (current === null) return false;
    if (!current.matches(owner.epoch, owner.requestId)) return false;
    if (!this.isKnownId(sessionId)) return false;
    if (this.isRetired(sessionId)) return false;
    return this.boundSessionId === sessionId;
  }

  accept(frame: ImeCapsuleFrame): ImeFrameDisposition {
    const sessionId: string | null = frame.sessionId;
    if (sessionId !== null && this.isKnownId(sessionId) && this.isRetired(sessionId)) {
      return ImeFrameDisposition.STALE;
    }
    const current: ImeRequestOwner | null = this.owner;
    if (current === null) return ImeFrameDisposition.EXTERNAL;
    if (sessionId === null || !this.isKnownId(sessionId)) {
      return ImeFrameDisposition.UNIDENTIFIED;
    }
    const id: string = sessionId;
    const bound: string | null = this.boundSessionId;
    if (bound === null) {
      this.bufferFrame(id, frame);
      return ImeFrameDisposition.BUFFERED;
    }
    if (bound === id) return ImeFrameDisposition.OWNED;
    return ImeFrameDisposition.FOREIGN;
  }

  finish(owner: ImeRequestOwner | null): void {
    if (owner === null) return;
    const current: ImeRequestOwner | null = this.owner;
    if (current === null) return;
    if (!current.matches(owner.epoch, owner.requestId)) return;
    this.retireInternal(this.boundSessionId);
    this.boundSessionId = null;
    this.clearBuffer();
    this.owner = null;
  }

  /** Retires an externally ended `sessionId` unless it is currently active. */
  retire(sessionId: string): void {
    if (!this.isKnownId(sessionId)) return;
    if (sessionId === this.boundSessionId) return;
    this.retireInternal(sessionId);
    const index: number = this.bufferIds.indexOf(sessionId);
    if (index >= 0) {
      this.bufferIds.splice(index, 1);
      if (index < this.bufferFrames.length) this.bufferFrames.splice(index, 1);
    }
    this.syncCounts();
  }

  private bufferFrame(id: string, frame: ImeCapsuleFrame): void {
    const existing: number = this.bufferIds.indexOf(id);
    if (existing >= 0) {
      this.bufferIds.splice(existing, 1);
      if (existing < this.bufferFrames.length) this.bufferFrames.splice(existing, 1);
    }
    this.bufferIds.push(id);
    this.bufferFrames.push(frame);
    while (this.bufferIds.length > this.bufferLimit) {
      this.bufferIds.shift();
      this.bufferFrames.shift();
    }
    this.syncCounts();
  }

  private retireInternal(sessionId: string | null): void {
    if (sessionId === null || !this.isKnownId(sessionId)) return;
    const existing: number = this.retiredIds.indexOf(sessionId);
    if (existing >= 0) this.retiredIds.splice(existing, 1);
    this.retiredIds.push(sessionId);
    while (this.retiredIds.length > this.retiredLimit) {
      this.retiredIds.shift();
    }
    this.syncCounts();
  }

  private clearBuffer(): void {
    this.bufferIds.splice(0, this.bufferIds.length);
    this.bufferFrames.splice(0, this.bufferFrames.length);
    this.syncCounts();
  }

  private syncCounts(): void {
    this.bufferedCount = this.bufferIds.length;
    this.retiredCount = this.retiredIds.length;
  }

  private isRetired(sessionId: string): boolean {
    return this.retiredIds.indexOf(sessionId) >= 0;
  }

  private isKnownId(sessionId: string): boolean {
    return sessionId.trim().length > 0;
  }
}

/** Lifecycle state of the 0.02 silence watch. */
export enum ImeVoiceSilenceState {
  IDLE,
  WATCHING,
  HEARD,
  SILENT,
}

export interface ImeVoiceSilenceSnapshot {
  state: ImeVoiceSilenceState;
  maxObservedLevel: number;
  elapsedMs: number;
  currentLevel: number;
  currentSilent: boolean;
  heardSound: boolean;
  warningVisible: boolean;
}

/**
 * Pure silence watch matching OpenLessImeService: a new recording resets the
 * watch; any finite level >= 0.02 marks the session as heard and hides the
 * warning; otherwise after 3000 ms without sound the warning is shown.
 */
export class ImeVoiceSilenceMonitor {
  private monitoring: boolean = false;
  private maxObservedLevel: number = 0;
  private elapsedMs: number = 0;
  private currentLevel: number = 0;

  begin(): void {
    this.monitoring = true;
    this.maxObservedLevel = 0;
    this.elapsedMs = 0;
    this.currentLevel = 0;
  }

  observe(level: number, elapsedMs: number): ImeVoiceSilenceSnapshot {
    const current: number = normalizeVoiceLevel(level);
    this.currentLevel = current;
    this.elapsedMs = Number.isFinite(elapsedMs) && elapsedMs > 0 ? elapsedMs : 0;
    const observed: number = Number.isFinite(level) ? level : 0;
    if (observed > this.maxObservedLevel) this.maxObservedLevel = observed;
    return this.snapshot();
  }

  end(): void {
    this.monitoring = false;
    this.currentLevel = 0;
  }

  snapshot(): ImeVoiceSilenceSnapshot {
    const state: ImeVoiceSilenceState = this.resolveState();
    return {
      state: state,
      maxObservedLevel: this.maxObservedLevel,
      elapsedMs: this.elapsedMs,
      currentLevel: this.currentLevel,
      currentSilent: this.currentLevel < IME_VOICE_SILENCE_THRESHOLD,
      heardSound: this.maxObservedLevel >= IME_VOICE_SILENCE_THRESHOLD,
      warningVisible: state === ImeVoiceSilenceState.SILENT,
    };
  }

  private resolveState(): ImeVoiceSilenceState {
    if (!this.monitoring) return ImeVoiceSilenceState.IDLE;
    if (this.maxObservedLevel >= IME_VOICE_SILENCE_THRESHOLD) return ImeVoiceSilenceState.HEARD;
    if (this.elapsedMs > IME_VOICE_SILENCE_CHECK_DELAY_MS) return ImeVoiceSilenceState.SILENT;
    return ImeVoiceSilenceState.WATCHING;
  }
}

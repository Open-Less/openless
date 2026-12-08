// Synthesizes the Web Audio two-tone recording start cue.

export interface CueTone {
  freq: number;
  startMs: number;
  durationMs: number;
  peakGain: number;
}

export function recordStartCueTones(): CueTone[] {
  return [
    { freq: 880, startMs: 0, durationMs: 130, peakGain: 0.16 },
    { freq: 1108.73, startMs: 95, durationMs: 170, peakGain: 0.18 },
  ];
}

export function cueTotalDurationMs(tones: CueTone[]): number {
  return tones.reduce((max, t) => Math.max(max, t.startMs + t.durationMs), 0);
}

type AudioContextCtor = typeof AudioContext;
interface WebkitWindow {
  webkitAudioContext?: AudioContextCtor;
}

let sharedCtx: AudioContext | null = null;
interface ActiveVoice {
  osc: OscillatorNode;
  gain: GainNode;
}
let activeVoices: ActiveVoice[] = [];
// playSeq supersedes prior play requests; stopSeq tracks stops during async resume.
let playSeq = 0;
let stopSeq = 0;

const DEFERRED_CUE_LATE_THRESHOLD_MS = 400;
const RESUME_TIMEOUT_MS = 250;
let recoveryTimer: ReturnType<typeof setTimeout> | undefined;
let stopTimer: ReturnType<typeof setTimeout> | undefined;

function clearStopTimer(): void {
  clearTimeout(stopTimer);
  stopTimer = undefined;
}

function clearRecoveryTimer(): void {
  clearTimeout(recoveryTimer);
  recoveryTimer = undefined;
}

function nowMs(): number {
  return typeof performance !== 'undefined' ? performance.now() : 0;
}

/** Returns whether a deferred cue should still play after async AudioContext resume. */
export function shouldPlayDeferredCue(params: {
  superseded: boolean;
  stoppedWhileWaiting: boolean;
  elapsedMs: number;
  lateThresholdMs: number;
}): boolean {
  if (params.superseded) return false;
  if (params.stoppedWhileWaiting && params.elapsedMs > params.lateThresholdMs) return false;
  return true;
}

export type AudioContextAction = 'ready' | 'resume' | 'recreate';

/** Maps AudioContext.state to 'ready', 'resume', or 'recreate'. */
export function audioContextActionForState(state: string): AudioContextAction {
  if (state === 'closed') return 'recreate';
  if (state === 'running') return 'ready';
  return 'resume';
}

export type CueAction = 'schedule' | 'recreate-retry' | 'drop';

/** Decides whether to schedule, recreate-and-retry once, or drop a cue after resume(). */
export function cueActionAfterResume(params: {
  runningAfterResume: boolean;
  shouldPlay: boolean;
  allowRecreate: boolean;
}): CueAction {
  if (!params.shouldPlay) return 'drop';
  if (params.runningAfterResume) return 'schedule';
  return params.allowRecreate ? 'recreate-retry' : 'drop';
}

function resolveAudioContextCtor(): AudioContextCtor | null {
  if (typeof window === 'undefined') return null;
  const webkit = window as WebkitWindow;
  return window.AudioContext ?? webkit.webkitAudioContext ?? null;
}

function getContext(): AudioContext | null {
  const Ctor = resolveAudioContextCtor();
  if (!Ctor) return null;
  if (sharedCtx && audioContextActionForState(sharedCtx.state) === 'recreate') {
    sharedCtx = null;
    activeVoices = [];
  }
  if (!sharedCtx) {
    try {
      sharedCtx = new Ctor();
    } catch {
      sharedCtx = null;
      return null;
    }
  }
  return sharedCtx;
}

function discardContext(ctx: AudioContext): void {
  if (sharedCtx === ctx) {
    stopVoices();
    sharedCtx = null;
  }
  try {
    void ctx.close().catch(() => undefined);
  } catch {
    // Already closed, or the implementation returned no Promise; ignore.
  }
}

function stopVoices(): void {
  const ctx = sharedCtx;
  const now = ctx?.currentTime ?? 0;
  for (const { osc, gain } of activeVoices) {
    try {
      gain.gain.cancelScheduledValues(now);
      gain.gain.setValueAtTime(0.0001, now);
      osc.stop(now + 0.02);
    } catch {
      // Already stopped / disconnected; ignore.
    }
  }
  activeVoices = [];
}

export function stopAudioCue(): void {
  stopSeq++;
  const ctx = sharedCtx;
  const wasPlaying = activeVoices.length > 0;
  stopVoices();
  if (ctx && wasPlaying) {
    clearRecoveryTimer();
    clearStopTimer();
    const myPlay = playSeq;
    stopTimer = setTimeout(() => {
      if (myPlay === playSeq && sharedCtx === ctx) discardContext(ctx);
    }, 30);
  }
}

export function disposeAudioCue(): void {
  playSeq++;
  stopSeq++;
  clearRecoveryTimer();
  clearStopTimer();
  if (sharedCtx) discardContext(sharedCtx);
}

function scheduleCueVoices(ctx: AudioContext, onComplete: () => void): void {
  stopVoices();

  const base = ctx.currentTime + 0.01;
  for (const tone of recordStartCueTones()) {
    try {
      const osc = ctx.createOscillator();
      const gain = ctx.createGain();
      osc.type = 'sine';
      const t0 = base + tone.startMs / 1000;
      const tEnd = t0 + tone.durationMs / 1000;
      osc.frequency.setValueAtTime(tone.freq, t0);
      gain.gain.setValueAtTime(0.0001, t0);
      gain.gain.exponentialRampToValueAtTime(tone.peakGain, t0 + 0.005);
      gain.gain.exponentialRampToValueAtTime(0.0001, tEnd);
      osc.connect(gain).connect(ctx.destination);
      osc.start(t0);
      osc.stop(tEnd + 0.02);

      const voice: ActiveVoice = { osc, gain };
      activeVoices.push(voice);
      osc.onended = () => {
        activeVoices = activeVoices.filter((v) => v !== voice);
        try {
          osc.disconnect();
          gain.disconnect();
        } catch {
          // noop
        }
        if (activeVoices.length === 0) onComplete();
      };
    } catch {
      // One tone failing to create/schedule must not affect the rest.
    }
  }
}

export function playRecordStartCue(): void {
  clearRecoveryTimer();
  clearStopTimer();
  const myPlay = ++playSeq;
  const stopAtRequest = stopSeq;
  const requestedAt = nowMs();
  const shouldPlay = () =>
    shouldPlayDeferredCue({
      superseded: myPlay !== playSeq,
      stoppedWhileWaiting: stopSeq !== stopAtRequest,
      elapsedMs: nowMs() - requestedAt,
      lateThresholdMs: DEFERRED_CUE_LATE_THRESHOLD_MS,
    });
  playRecordStartCueOnce(true, myPlay, shouldPlay);
}

function playRecordStartCueOnce(
  allowRecreate: boolean,
  myPlay: number,
  shouldPlay: () => boolean,
): void {
  const ctx = getContext();
  if (!ctx) return;

  const recover = () => {
    if (myPlay !== playSeq || sharedCtx !== ctx) return;
    discardContext(ctx);
    if (allowRecreate && shouldPlay()) playRecordStartCueOnce(false, myPlay, shouldPlay);
  };
  const schedule = () => {
    const startedAt = ctx.currentTime;
    scheduleCueVoices(ctx, () => {
      if (myPlay !== playSeq || sharedCtx !== ctx) return;
      clearRecoveryTimer();
      discardContext(ctx);
    });
    recoveryTimer = setTimeout(
      () => {
        if (myPlay !== playSeq || sharedCtx !== ctx) return;
        if (ctx.currentTime <= startedAt) recover();
        // A connected, silent AudioContext still holds the system output device (and on
        // macOS prevents idle sleep). Close after the cue tail and clock-health check,
        // including when onended is delayed or synthesis failed. Next play is lazy.
        else discardContext(ctx);
      },
      cueTotalDurationMs(recordStartCueTones()) + 50,
    );
  };

  if (audioContextActionForState(ctx.state) !== 'resume') {
    schedule();
    return;
  }

  let settled = false;
  const settle = (runningAfterResume: boolean): void => {
    if (settled || myPlay !== playSeq || sharedCtx !== ctx) return;
    settled = true;
    clearRecoveryTimer();
    const action = cueActionAfterResume({
      runningAfterResume,
      shouldPlay: shouldPlay(),
      allowRecreate,
    });
    if (action === 'schedule') {
      schedule();
    } else if (!runningAfterResume) {
      recover();
    } else {
      discardContext(ctx);
    }
  };

  recoveryTimer = setTimeout(() => settle(false), RESUME_TIMEOUT_MS);
  try {
    void ctx.resume().then(
      () => settle(ctx.state === 'running'),
      () => settle(false),
    );
  } catch {
    settle(false);
  }
}

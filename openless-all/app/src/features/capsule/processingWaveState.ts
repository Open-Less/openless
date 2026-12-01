import type { CapsuleState } from '../../lib/types';

/** Duration of the decelerating water-wave advance before revealing the slow-connection marquee. */
export const PROCESSING_WAVE_DURATION_MS = 4200;
/** Snappy ease-out surge from the wave's live position to 100% when processing completes. */
export const WAVE_COMPLETE_SURGE_MS = 220;
/** Brief fullness beat before the completed wave layer dissolves out. */
export const WAVE_COMPLETE_FADE_DELAY_MS = 180;
export const WAVE_COMPLETE_FADE_MS = 220;
/**
 * Slight overshoot past 0% clears the sinusoidal wave trough (-3.5px inside the 116px pill)
 * so the capsule reads as genuinely 100% filled at completion.
 */
export const WAVE_COMPLETE_TARGET_TRANSFORM = 'translate3d(4%, 0, 0)';

export interface ProcessingWaveState {
  prevProcessing: boolean;
  prevSessionId: string;
  completingSessionId: string | null;
}

export const INITIAL_PROCESSING_WAVE_STATE: ProcessingWaveState = {
  prevProcessing: false,
  prevSessionId: '',
  completingSessionId: null,
};

export interface ProcessingWaveInput {
  state: CapsuleState;
  sessionId: string;
  leaving: boolean;
  preview: boolean;
  reduced: boolean;
}

/**
 * Tracks whether the processing water wave should remain mounted for a completion
 * surge (`current% -> 100%`) instead of vanishing abruptly on `processing -> done`.
 */
export function nextProcessingWaveState(
  current: ProcessingWaveState,
  { state, sessionId, leaving, preview, reduced }: ProcessingWaveInput,
): ProcessingWaveState {
  const processing = state === 'transcribing' || state === 'polishing';
  const isProcessingActive = processing && !leaving && !preview;

  if (current.prevProcessing === isProcessingActive && current.prevSessionId === sessionId) {
    if (
      current.completingSessionId !== null &&
      (preview || reduced || (state !== 'done' && !(processing && leaving)))
    ) {
      return { ...current, completingSessionId: null };
    }
    return current;
  }

  const finishedNormally =
    current.prevProcessing &&
    !isProcessingActive &&
    !preview &&
    !reduced &&
    (state === 'done' || (processing && leaving)) &&
    current.prevSessionId === sessionId;

  return {
    prevProcessing: isProcessingActive,
    prevSessionId: sessionId,
    completingSessionId: finishedNormally ? sessionId : null,
  };
}

/**
 * Per-character lens stagger synchronized with the fast-launch, decelerating water wave:
 * early characters peak rapidly (~250ms) and later characters decelerate smoothly (~1.2s).
 */
export function lensCharDelayMs(index: number, total: number): number {
  const lastIndex = Math.max(1, total - 1);
  const progress = Math.min(1, Math.max(0, index / lastIndex));
  return Math.round(40 + Math.pow(progress, 1.55) * 960);
}

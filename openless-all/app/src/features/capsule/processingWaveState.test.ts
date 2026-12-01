import {
  INITIAL_PROCESSING_WAVE_STATE,
  lensCharDelayMs,
  nextProcessingWaveState,
} from './processingWaveState';

function expect(actual: unknown, expected: unknown, label: string) {
  if (JSON.stringify(actual) !== JSON.stringify(expected)) {
    throw new Error(
      `${label}: expected ${JSON.stringify(expected)}, received ${JSON.stringify(actual)}`,
    );
  }
}

// Normal dictation flow: recording -> polishing -> done triggers a completion surge on the same session.
let wave = INITIAL_PROCESSING_WAVE_STATE;
wave = nextProcessingWaveState(wave, {
  state: 'recording',
  sessionId: 's1',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(wave.completingSessionId, null, 'recording has no completing wave');

wave = nextProcessingWaveState(wave, {
  state: 'polishing',
  sessionId: 's1',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(wave.prevProcessing, true, 'polishing activates wave');
expect(wave.completingSessionId, null, 'polishing is not completing yet');

wave = nextProcessingWaveState(wave, {
  state: 'done',
  sessionId: 's1',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(wave.completingSessionId, 's1', 'polishing -> done latches completion surge');

// Staying on done preserves referential identity until animation finishes.
const stable = nextProcessingWaveState(wave, {
  state: 'done',
  sessionId: 's1',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(stable === wave, true, 'repeated done frame does not churn state');

// A new recording (even with empty sessionId in fixtures) clears any active completion surge immediately.
wave = nextProcessingWaveState(wave, {
  state: 'recording',
  sessionId: 's2',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(wave.completingSessionId, null, 'new recording clears completion surge');

// Same empty sessionId transitioning done -> recording also clears completion surge.
let emptyWave = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
  state: 'polishing',
  sessionId: '',
  leaving: false,
  preview: false,
  reduced: false,
});
emptyWave = nextProcessingWaveState(emptyWave, {
  state: 'done',
  sessionId: '',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(emptyWave.completingSessionId, '', 'empty sessionId polishing -> done surges');
emptyWave = nextProcessingWaveState(emptyWave, {
  state: 'recording',
  sessionId: '',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(emptyWave.completingSessionId, null, 'empty sessionId done -> recording clears surge');

// Cancellation and errors must NOT surge to 100%.
for (const terminal of ['cancelled', 'error'] as const) {
  let failed = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
    state: 'polishing',
    sessionId: 's-fail',
    leaving: false,
    preview: false,
    reduced: false,
  });
  failed = nextProcessingWaveState(failed, {
    state: terminal,
    sessionId: 's-fail',
    leaving: false,
    preview: false,
    reduced: false,
  });
  expect(failed.completingSessionId, null, `${terminal} must not surge`);
}

// Standalone done toast (e.g. voice activation toggle) without prior processing must NOT surge.
const standaloneDone = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
  state: 'done',
  sessionId: 'toast',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(standaloneDone.completingSessionId, null, 'standalone done must not surge');

// Queued handoff (polishing queued-a -> polishing queued-b) starts fresh without completing surge.
let queued = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
  state: 'polishing',
  sessionId: 'queued-a',
  leaving: false,
  preview: false,
  reduced: false,
});
queued = nextProcessingWaveState(queued, {
  state: 'polishing',
  sessionId: 'queued-b',
  leaving: false,
  preview: false,
  reduced: false,
});
expect(queued.completingSessionId, null, 'queued handoff does not surge');
expect(queued.prevSessionId, 'queued-b', 'queued handoff updates owner');

// Direct polishing -> leaving (idle exit) also surges to 100%.
let directExit = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
  state: 'polishing',
  sessionId: 's-leave',
  leaving: false,
  preview: false,
  reduced: false,
});
directExit = nextProcessingWaveState(directExit, {
  state: 'polishing',
  sessionId: 's-leave',
  leaving: true,
  preview: false,
  reduced: false,
});
expect(directExit.completingSessionId, 's-leave', 'polishing -> leaving surges');

// Reduced motion suppresses completion surge.
let reducedWave = nextProcessingWaveState(INITIAL_PROCESSING_WAVE_STATE, {
  state: 'polishing',
  sessionId: 's-red',
  leaving: false,
  preview: false,
  reduced: true,
});
reducedWave = nextProcessingWaveState(reducedWave, {
  state: 'done',
  sessionId: 's-red',
  leaving: false,
  preview: false,
  reduced: true,
});
expect(reducedWave.completingSessionId, null, 'reduced motion disables surge');

// Lens character stagger starts early and decelerates (later inter-char gaps > early gaps).
const delays = Array.from({ length: 8 }, (_, index) => lensCharDelayMs(index, 8));
expect(delays[0] <= 50, true, 'first lens char starts immediately');
expect(delays[7] <= 1050, true, 'last lens char completes swiftly');
expect(delays[7] - delays[6] > delays[1] - delays[0], true, 'lens stagger decelerates');

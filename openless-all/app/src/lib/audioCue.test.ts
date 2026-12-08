import {
  audioContextActionForState,
  cueActionAfterResume,
  cueTotalDurationMs,
  recordStartCueTones,
  shouldPlayDeferredCue,
  type CueTone,
} from './audioCue';

function assert(cond: boolean, name: string) {
  if (!cond) throw new Error(`assertion failed: ${name}`);
}

function assertEqual<T>(actual: T, expected: T, name: string) {
  if (actual !== expected) {
    throw new Error(`${name}: expected ${String(expected)}, got ${String(actual)}`);
  }
}

{
  const tones = recordStartCueTones();
  assertEqual(tones.length, 2, 'start cue is a two-tone chime');
  assert(
    tones.every((t) => t.freq > 0 && t.durationMs > 0),
    'every tone has positive frequency and duration',
  );
  assert(
    tones.every((t) => t.peakGain > 0 && t.peakGain <= 1),
    'every tone peak gain is within (0, 1]',
  );
  assert(tones[1].freq > tones[0].freq, 'second tone rises in pitch');
  assert(
    tones[1].startMs < tones[0].startMs + tones[0].durationMs,
    'tones overlap into a single chime',
  );
}

{
  const flat: CueTone[] = [
    { freq: 440, startMs: 0, durationMs: 100, peakGain: 0.2 },
    { freq: 880, startMs: 90, durationMs: 170, peakGain: 0.2 },
  ];
  assertEqual(cueTotalDurationMs(flat), 260, 'total duration is last tone end (90 + 170)');
  assertEqual(cueTotalDurationMs([]), 0, 'empty cue has zero duration');
  assert(cueTotalDurationMs(recordStartCueTones()) > 0, 'start cue has positive total duration');
}

{
  assertEqual(
    shouldPlayDeferredCue({
      superseded: true,
      stoppedWhileWaiting: false,
      elapsedMs: 10,
      lateThresholdMs: 400,
    }),
    false,
    'superseded cue does not play',
  );
  assertEqual(
    shouldPlayDeferredCue({
      superseded: false,
      stoppedWhileWaiting: false,
      elapsedMs: 5000,
      lateThresholdMs: 400,
    }),
    true,
    'cue plays when nothing interrupted it',
  );
  assertEqual(
    shouldPlayDeferredCue({
      superseded: false,
      stoppedWhileWaiting: true,
      elapsedMs: 120,
      lateThresholdMs: 400,
    }),
    true,
    'quick recording still gets a slightly-late cue',
  );
  assertEqual(
    shouldPlayDeferredCue({
      superseded: false,
      stoppedWhileWaiting: true,
      elapsedMs: 800,
      lateThresholdMs: 400,
    }),
    false,
    'genuinely late cue is dropped',
  );
  assertEqual(
    shouldPlayDeferredCue({
      superseded: false,
      stoppedWhileWaiting: true,
      elapsedMs: 400,
      lateThresholdMs: 400,
    }),
    true,
    'cue at exactly the threshold still plays',
  );
}

{
  assertEqual(audioContextActionForState('closed'), 'recreate', 'closed context must be recreated');
  assertEqual(
    audioContextActionForState('running'),
    'ready',
    'running context is ready to schedule',
  );
  assertEqual(audioContextActionForState('suspended'), 'resume', 'suspended context needs resume');
  assertEqual(
    audioContextActionForState('interrupted'),
    'resume',
    'interrupted context needs resume',
  );
  assertEqual(
    audioContextActionForState('some-future-state'),
    'resume',
    'unknown non-running state falls back to resume',
  );
}

{
  assertEqual(
    cueActionAfterResume({ runningAfterResume: true, shouldPlay: true, allowRecreate: true }),
    'schedule',
    'running-after-resume and should-play schedules the cue',
  );
  assertEqual(
    cueActionAfterResume({ runningAfterResume: true, shouldPlay: false, allowRecreate: true }),
    'drop',
    'superseded or late cue is dropped even when the context is running',
  );
  assertEqual(
    cueActionAfterResume({ runningAfterResume: false, shouldPlay: true, allowRecreate: true }),
    'recreate-retry',
    'a context that will not wake recreates instead of going permanently silent',
  );
  assertEqual(
    cueActionAfterResume({ runningAfterResume: false, shouldPlay: true, allowRecreate: false }),
    'drop',
    'second attempt gives up to avoid an infinite recreate loop',
  );
  assertEqual(
    cueActionAfterResume({ runningAfterResume: false, shouldPlay: false, allowRecreate: true }),
    'drop',
    'no recreate is spent when the cue should not play anyway',
  );
}

console.log('[audioCue.test] all assertions passed');

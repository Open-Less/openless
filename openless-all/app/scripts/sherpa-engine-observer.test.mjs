import assert from 'node:assert/strict';
import { setImmediate } from 'node:timers/promises';
import { tsImport } from 'tsx/esm/api';
const { observeSherpaEngine, SHERPA_REPOSITORY } = await tsImport(
  '../src/lib/sherpaEngine.ts',
  import.meta.url,
);

const snapshot = (phase, revision = 0) => ({
  phase,
  revision,
  repositoryUrl: SHERPA_REPOSITORY,
  percent: 0,
  downloadedBytes: 0,
  totalBytes: 100,
  error: null,
});

async function scenario(initial, retry, expectedStarts) {
  let starts = 0;
  let unsubscribed = false;
  const phases = [];
  let emit;
  const close = observeSherpaEngine(
    {
      listen: async (cb) => {
        emit = cb;
        return () => {
          unsubscribed = true;
        };
      },
      status: async () => snapshot(initial),
      prepare: async () => {
        starts++;
        emit(snapshot('downloading', 1));
        emit(snapshot('verifying', 2));
        emit(snapshot('extracting', 3));
        emit(snapshot('loading', 4));
        return snapshot('ready', 5);
      },
    },
    retry,
    (s) => phases.push(s.phase),
    assert.fail,
  );
  await setImmediate();
  assert.equal(starts, expectedStarts);
  assert.deepEqual(
    phases,
    expectedStarts
      ? [initial, 'downloading', 'verifying', 'extracting', 'loading', 'ready']
      : [initial],
  );
  close();
  emit(snapshot('error', 9));
  assert.ok(unsubscribed);
  assert.equal(phases.length, expectedStarts ? 6 : 1);
}

async function run() {
  await scenario('idle', false, 1);
  for (const phase of ['ready', 'cancelled', 'error', 'downloading'])
    await scenario(phase, false, 0);
  for (const phase of ['cancelled', 'error']) await scenario(phase, true, 1);

  const phases = [];
  const off = observeSherpaEngine(
    {
      listen: async (cb) => {
        cb(snapshot('cancelled', 3));
        return () => {};
      },
      status: async () => snapshot('idle', 0),
      prepare: () => {
        throw Error('stale snapshot restarted a cancelled job');
      },
    },
    false,
    (s) => phases.push(s.phase),
    assert.fail,
  );
  await setImmediate();
  assert.deepEqual(phases, ['cancelled']);
  off();

  let reads = 0;
  const cancel = observeSherpaEngine(
    {
      listen: async () => () => {},
      status: async () => (++reads === 1 ? snapshot('idle') : snapshot('cancelled', 3)),
      prepare: async () => {
        throw Error('cancelled');
      },
    },
    false,
    (s) => phases.push(s.phase),
    assert.fail,
  );
  await setImmediate();
  assert.equal(phases.at(-1), 'cancelled');
  cancel();
}
await run();

import { downloadWithGithubFallback } from './updateDownload.ts';

function assertEqual<T>(actual: T, expected: T, message = 'Expected values to be equal') {
  if (actual !== expected) {
    throw new Error(`${message}: expected ${String(expected)}, got ${String(actual)}`);
  }
}

function assertDeepEqual<T>(actual: T, expected: T, message = 'Expected deep equality') {
  const a = JSON.stringify(actual);
  const b = JSON.stringify(expected);
  if (a !== b) {
    throw new Error(`${message}: expected ${b}, got ${a}`);
  }
}

async function assertRejects(fn: () => Promise<unknown>, pattern: RegExp) {
  let caught: unknown;
  try {
    await fn();
  } catch (error) {
    caught = error;
  }
  if (caught === undefined) {
    throw new Error(`Expected promise to reject matching ${pattern}, but it resolved`);
  }
  const text = caught instanceof Error ? caught.message : String(caught);
  if (!pattern.test(text)) {
    throw new Error(`Expected rejection "${text}" to match ${pattern}`);
  }
}

const cdn = { source: 'cdn', version: '2.0.2-Beta.7', signature: 'same-signature' };
const github = { ...cdn, source: 'github' };
const calls: Array<typeof cdn> = [];

const fallback = async (original: typeof cdn) => {
  assertEqual(original, cdn);
  return github;
};

const failedCdn = async (candidate: typeof cdn) => {
  calls.push(candidate);
  if (candidate.source === 'cdn') throw new Error('connection reset halfway');
};

assertEqual(await downloadWithGithubFallback(cdn, failedCdn, () => true, fallback), github);
assertDeepEqual(calls, [cdn, github]);

let retries = 0;
assertEqual(
  await downloadWithGithubFallback(
    cdn,
    async () => {},
    () => true,
    async () => {
      retries++;
      return github;
    },
  ),
  cdn,
);
assertEqual(retries, 0);

await assertRejects(
  () =>
    downloadWithGithubFallback(
      github,
      async () => {
        throw new Error('github down');
      },
      () => false,
      fallback,
    ),
  /github down/,
);

await assertRejects(
  () =>
    downloadWithGithubFallback(
      cdn,
      async () => {
        throw new Error('both down');
      },
      () => true,
      fallback,
    ),
  /both down/,
);

console.log('updateDownload fallback unit tests passed');

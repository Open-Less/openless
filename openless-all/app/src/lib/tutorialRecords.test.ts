import {
  compareVersions,
  parseTutorialRecords,
  shouldPlayTutorial,
  type TutorialRecords,
} from './tutorialRecords';

const assert = {
  equal(actual: unknown, expected: unknown, message = 'Unexpected value') {
    if (actual !== expected) throw new Error(`${message}: ${actual} !== ${expected}`);
  },
};

const gate = { id: 'desktop-guide', revision: 1, maxAppVersion: '2.0.3-Beta.4' };
const seen: TutorialRecords = {
  'desktop-guide': { revision: 1, completedAt: '2026-11-30T12:00:00.000Z', appVersion: '2.0.3-Beta.4' },
};

assert.equal(compareVersions('2.0.3-Beta.4', '2.0.3-Beta.4'), 0);
assert.equal(compareVersions('2.0.3-Beta.5', '2.0.3-Beta.4'), 1);
assert.equal(compareVersions('2.0.3-Beta.3', '2.0.3-Beta.4'), -1);
assert.equal(compareVersions('2.0.3', '2.0.3-Beta.4'), 1, 'release sorts above its beta');
assert.equal(compareVersions('2.0.2', '2.0.3-Beta.4'), -1);
assert.equal(compareVersions('v2.1.0', '2.0.10'), 1);
assert.equal(compareVersions('2.0.3-Beta.10', '2.0.3-Beta.9'), 1, 'numeric pre-release parts');

assert.equal(shouldPlayTutorial(gate, '2.0.3-Beta.4', {}), true, 'no record plays once');
assert.equal(shouldPlayTutorial(gate, '2.0.3-Beta.3', {}), true, 'older builds play');
assert.equal(shouldPlayTutorial(gate, '2.0.3-Beta.5', {}), false, 'newer builds skip');
assert.equal(shouldPlayTutorial(gate, '2.0.3-Beta.4', seen), false, 'record ends playback');
assert.equal(
  shouldPlayTutorial({ ...gate, revision: 2 }, '2.0.3-Beta.4', seen),
  true,
  'a newer revision replays',
);
assert.equal(
  shouldPlayTutorial({ id: 'desktop-guide', revision: 1 }, '9.0.0', {}),
  true,
  'no maxAppVersion means no version limit',
);

const parsed = parseTutorialRecords({
  'desktop-guide': { revision: 1, completedAt: 'x', appVersion: 'v', skipped: true },
  broken: { revision: 'one' },
  alsoBroken: null,
});
assert.equal(Object.keys(parsed).join(','), 'desktop-guide');
assert.equal(parsed['desktop-guide'].skipped, true);
assert.equal(Object.keys(parseTutorialRecords('nope')).length, 0);
assert.equal(Object.keys(parseTutorialRecords(null)).length, 0);

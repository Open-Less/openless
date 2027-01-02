import assert from 'node:assert/strict';
import test from 'node:test';
import { frontendPolicy as p } from './harmony-frontend-fixture.mjs';
const plain = value => JSON.parse(JSON.stringify(value));

test('comfort recipes preserve intent ordering, bound gain and obey reduced-motion veto', () => {
  for (const profile of [0,1,2,NaN,999]) {
    const durations = ['tap','function','selection','lock','error'].map(intent => p.tunedFeedbackDuration(intent,false,profile));
    assert.deepEqual(durations, [...durations].sort((a,b) => a-b));
    for (const intent of ['tap','function','selection','lock','error']) {
      assert.equal(p.tunedFeedbackDuration(intent,true,profile), 0);
      assert.ok(p.feedbackGain(intent,profile) > 0 && p.feedbackGain(intent,profile) <= 0.3);
    }
  }
  assert.ok(p.feedbackGain('tap',0) < p.feedbackGain('tap',1));
  assert.ok(p.tunedFeedbackDuration('tap',false,2) > p.tunedFeedbackDuration('tap',false,0));
});

test('anonymous timing ledger uses six bounded numeric buckets and returns defensive snapshots', () => {
  const ledger = new p.FrontendTimingLedger();
  for (const ms of [0,4,5,8,9,16,17,32,33,100,101,10000,-1,NaN,Infinity]) ledger.record(ms);
  assert.deepEqual(plain(ledger.snapshot()), [2,2,2,2,2,2]);
  ledger.snapshot()[0] = 999;
  assert.equal(ledger.snapshot()[0], 2);
});

test('cancelled presentation callbacks do not enter latency ledger; coalescing has one sample', () => {
  const batch = new p.PresentationBatch(); const frames = []; const applied = [];
  batch.setScheduler(callback => frames.push(callback));
  batch.offer(() => applied.push('old')); batch.cancel(); frames.shift()();
  assert.deepEqual(plain(batch.timingDiagnostics()), [0,0,0,0,0,0]);
  batch.offer(() => applied.push('first')); batch.offer(() => applied.push('latest'));
  frames.shift()();
  assert.deepEqual(applied, ['latest']);
  assert.equal(batch.timingDiagnostics().reduce((a,b) => a+b,0), 1);
});

test('mixed English, CJK, Emoji tags and whitespace keep original code-point offsets', () => {
  const flag = '\u{1f3f4}\u{e0067}\u{e0062}\u{e0065}\u{e006e}\u{e0067}\u{e007f}';
  const family = '👨‍👩‍👧‍👦';
  const text = `明天 review PR\t${flag} ${family}\r\n用Kotlin写UI`;
  const runs = p.draftRuns(text);
  assert.equal(runs.map(row => row.text).join(''), text);
  for (const token of [flag, family, '\r\n']) {
    const run = runs.find(row => row.text === token);
    assert.ok(run, token);
    assert.equal(p.draftStep(text, run.end, -1), run.start);
    assert.equal(p.draftStep(text, run.start, 1), run.end);
    for (let i = run.start + 1; i < run.end; i++) assert.equal(p.draftBoundary(text, i), run.end);
  }
  for (const row of runs) assert.equal(Array.from(text).slice(row.start,row.end).join(''), row.text);
});

test('whitespace hints are display-only and do not alter English case, literal symbols or Emoji', () => {
  assert.equal(p.draftDisplayLabel(' '), '␠');
  assert.equal(p.draftDisplayLabel('\t'), '⇥');
  assert.equal(p.draftDisplayLabel('\r\n'), '↵');
  for (const text of ['PR', 'iPhone 16 Pro', '👩🏽‍💻', 'https://a.test/A?x=1', '␠']) assert.equal(p.draftDisplayLabel(text), text);
});

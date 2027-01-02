import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { createRequire } from 'node:module';
import { test } from 'node:test';
import vm from 'node:vm';
const ts = createRequire(import.meta.url)('typescript');
const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/HistoryPage.ets', import.meta.url), 'utf8');
const section = (from, to) => source.slice(source.indexOf('  private ' + from), source.indexOf(to, source.indexOf('  private ' + from)));
const methods = [section('presentSnapshot(', '  private cardExit('), section('historyRows(', '  @Builder'),
  section('async confirmDelete(', '  private async togglePlayback(')].join('\n');
function harness(Api = {}) {
  const js = ts.transpileModule('class Page { ' + methods + ' } new Page()', { compilerOptions: { target: ts.ScriptTarget.ES2022 } }).outputText;
  const page = vm.runInNewContext(js, { Api, Motion: { base: 320 }, Curve: { Friction: 1 }, notify() {} });
  return Object.assign(page, { entries: [{ id: 'A' }, { id: 'B' }], pageActive: true, pageGeneration: 1,
    deleteOpen: true, deleteIds: [], clearTarget: true, selectedIds: [], detailId: '', audio: { stop() {} },
    dismissConfirm() { this.deleteOpen = false; }, entryTime: e => e.time, dateGroup: () => 'today' });
}
test('count and first row change without replacing the surviving card', () => {
  const page = harness();
  const before = page.historyRows(page.entries), after = page.historyRows(page.entries.slice(1));
  assert.equal(before[0].count, 2); assert.equal(after[0].count, 1);
  assert.equal(before[2].key, after[1].key);
  page.selecting = true; assert.equal(page.historyRows(page.entries)[1].key, after[1].key);
  assert.match(source, /ListItem\(\) \{ this.recordCard\(row.entry\) \}\s*\.renderGroup\(true\)\s*\.transition\(this.cardExit\(\)\)/);
});
test('clear publishes new and changed rows without mutating the Core array', async () => {
  const remaining = Object.freeze([{ id: 'B', time: 1, finalText: 'changed' }, { id: 'C', time: 2 }]);
  const page = harness({ clearHistory: () => ({ remaining }) });
  await page.confirmDelete();
  assert.deepEqual(page.entries, [remaining[1], remaining[0]]);
});
test('stale completion reloads the new page rather than overwriting it', async () => {
  let reloads = 0;
  const page = harness({ clearHistory: () => { page.pageGeneration++; return { remaining: [] }; } });
  page.reload = () => reloads++;
  await page.confirmDelete();
  assert.equal(reloads, 1); assert.equal(page.entries.length, 2); assert.equal(page.busy, false);
});
test('only confirmed presentation animates; reduced motion commits synchronously', () => {
  let frames = 0; const page = harness();
  page.getUIContext = () => ({ animateTo(_, change) { frames++; change(); } });
  page.presentSnapshot(); assert.equal(frames, 0);
  page.mutationBusy = true; page.entries = page.entries.slice(1); page.presentSnapshot();
  assert.equal(frames, 1); assert.notEqual(page.listSnapshot, page.entries);
  page.reduceMotion = true; page.entries = []; page.presentSnapshot();
  assert.equal(frames, 1); assert.equal(page.listSnapshot.length, 0);
});

test('cancel and partial failure cannot hide unconfirmed rows', async () => {
  const calls = [];
  const page = harness({ deleteHistoryEntry(id) {
    calls.push(id); if (id === 'B') throw Error('denied'); return { cleanupFailed: false };
  } });
  Object.assign(page, { deleteOpen: false, clearTarget: false, deleteIds: ['A', 'B'], selectedIds: ['A', 'B'] });
  await page.confirmDelete(); assert.deepEqual(calls, []);
  page.deleteOpen = true; await page.confirmDelete();
  assert.deepEqual(calls, ['A', 'B']); assert.deepEqual(page.selectedIds, ['B']);
  assert.deepEqual(page.entries, [{ id: 'B' }]); assert.equal(page.error, 'denied');
  assert.equal(page.mutationBusy, false);
});

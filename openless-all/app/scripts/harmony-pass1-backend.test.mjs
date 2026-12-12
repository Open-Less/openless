import assert from 'node:assert/strict';
import { test } from 'node:test';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
const read = file => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText, { exports, ...globals });
  return exports;
}
const deferred = () => { let resolve, reject; const promise = new Promise((yes, no) => { resolve = yes; reject = no; }); return { promise, resolve, reject }; };
const tick = () => new Promise(resolve => setImmediate(resolve));

test('effective route defaults to system only in the traditional pipeline, never in Omni or unknown modes', () => {
  const { usesSystemDictation } = compile(read('common/DictationRoute.ts'));
  for (const enabled of [undefined, true, false]) {
    for (const mode of ['traditional', 'multimodal', 'deepseek', '']) {
      assert.equal(usesSystemDictation(enabled, mode), enabled !== false && mode === 'traditional');
    }
  }
});

for (const page of ['HistoryPage', 'QaPage']) {
  test(`${page} receives natural completion without a second tap and appends manual completion only once`, async () => {
    const history = page === 'HistoryPage';
    const source = read(history ? 'pages/HistoryPage.ets' : 'pages/ToolPages.ets');
    const owner = history ? source : source.slice(source.indexOf('export struct QaPage'));
    const methods = owner.slice(owner.indexOf('  private async dictate()'), owner.indexOf(history ? '  private onNoteInput' : '  private copyQuestion'));
    let completion, finishes = 0, saves = 0;
    const api = {
      startDictation: async () => { completion = deferred(); instance.phase = 'recording'; },
      takeDictationCompletion: () => completion.promise,
      stopDictation: async () => { finishes++; completion.resolve({ rawText: 'raw', polishedText: 'manual' }); instance.phase = 'idle'; return { rawText: 'raw', polishedText: 'manual' }; },
    };
    const mail = new Map();
    let sequence = 0;
    const DictationInbox = {
      session: owner => `${owner}-${++sequence}`,
      append: async (_context, owner, text) => { mail.set(owner, (mail.has(owner) ? mail.get(owner) + '\n' : '') + text); },
      accept: async (_context, owner, accept) => { if (mail.has(owner) && accept(mail.get(owner))) mail.delete(owner); },
    };
    const { Page } = compile(`export class Page { ${methods} }`, { Api: api, DictationInbox, notify: () => {} });
    const instance = new Page();
    Object.assign(instance, { pageActive: true, pageGeneration: 1, dictationSession: '', draftContext: () => ({}), getUIContext: () => ({ getHostContext: () => ({}) }), phase: 'idle', dictError: '', note: 'draft', question: 'draft', noteBusy: false, busy: false, turns: [], scheduleDraftSave: () => { saves++; } });
    await instance.dictate();
    completion.resolve({ rawText: 'natural', polishedText: '' }); instance.phase = 'idle';
    await tick();
    assert.equal(instance[history ? 'note' : 'question'], 'draft\nnatural');
    assert.equal(finishes, 0, 'automatic completion requires no manual stop');
    await instance.dictate();
    await instance.dictate();
    await tick();
    assert.equal(instance[history ? 'note' : 'question'], 'draft\nnatural\nmanual');
    assert.equal(finishes, 1);
    assert.equal(history ? saves : instance.turns.length, 2);
    await instance.dictate();
    completion.reject(new Error('cancelled')); instance.phase = 'idle';
    await tick();
    assert.equal(instance[history ? 'note' : 'question'], 'draft\nnatural\nmanual');
    assert.match(instance[history ? 'noteError' : 'error'], /cancelled/);
  });
}

test('learning suggestions use the live Core command and propagate read failure instead of reporting an empty queue', async () => {
  let wire = { ok: true, value: [{ id: 'suggestion', pattern: 'old', replacement: 'new' }] };
  class HarmonyApi {
    async invokeAsync(command) { assert.equal(command, 'pending_corrections'); return JSON.stringify(wire); }
  }
  const { Api } = compile(read('data/Api.ets').replace(/^import[\s\S]*?from '[^']+';\n/gm, ''), { HarmonyApi });
  assert.equal((await Api.pendingCorrections())[0].replacement, 'new');
  wire = { ok: true, value: [] };
  assert.equal((await Api.pendingCorrections()).length, 0);
  wire = { ok: false, error: 'backend unavailable' };
  await assert.rejects(Api.pendingCorrections(), /backend unavailable/);
  const source = read('pages/LibraryPages.ets').split('export struct CorrectionsPage')[1];
  const methods = source.slice(source.indexOf('  private async reload()'), source.indexOf('  private filtered()'));
  const { Page } = compile(`export class Page { ${methods} }`, { Api: { correctionRules: async () => [], pendingCorrections: () => Api.pendingCorrections() } });
  const page = new Page(); page.pending = [{ id: 'previous' }];
  await page.reload();
  assert.match(page.error, /backend unavailable/);
  assert.equal(page.pending[0].id, 'previous', 'a failed read does not masquerade as an empty queue');
});

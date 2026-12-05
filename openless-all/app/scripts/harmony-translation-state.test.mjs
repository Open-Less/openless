import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/ToolPages.ets', import.meta.url), 'utf8');
const start = source.indexOf('@Component\nexport struct TranslationPage');
const controller = (source.slice(start, source.indexOf('  build()', start)) + '\n}')
  .replace('@Component\n', '').replace('export struct TranslationPage', 'export class TranslationPage')
  .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
const compiled = ts.transpileModule(controller, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
const catalog = JSON.parse(readFileSync(new URL('../contract/language-catalog.json', import.meta.url), 'utf8'));
const tick = () => new Promise((resolve) => setImmediate(resolve));
function harness() {
  const state = { target: 'English', revision: 7, fail: false, pending: null, writes: [] };
  const Api = {
    translationConfig: async () => ({ targetLanguage: state.target, revision: state.revision, catalog, writable: true, effective: true }),
    settings: async () => ({ preferences: { translationTargetLanguage: state.target, defaultMode: 'light' }, revision: state.revision }),
    saveTranslationTarget: async (target, revision) => {
      state.writes.push([target, revision]);
      if (state.pending) await state.pending;
      if (state.fail) throw new Error('storage failure');
      if (revision !== state.revision) throw new Error('stale revision');
      state.target = target; state.revision++;
      return Api.settings();
    },
  };
  const exports = {};
  vm.runInNewContext(compiled, { exports, Api });
  const page = new exports.TranslationPage(); page.viewActive = true;
  return { page, state, Api };
}

test('edit immediately enters editing without opening any menu or changing persisted target', async () => {
  const { page, state } = harness(); await page.reload();
  page.toggleEditing(); assert.equal(page.editing, true); assert.equal(page.pickerOpen, false);
  page.toggleEditing(); assert.equal(page.editing, false); assert.equal(state.writes.length, 0);
});

test('default/add target picker stages selection, cancel and same-value save never mutate', async () => {
  const { page, state } = harness(); await page.reload();
  page.openPicker(); page.draftTarget = '日本語'; page.cancelPicker();
  assert.equal(page.targetName(), 'English'); assert.equal(state.writes.length, 0);
  page.openPicker(); await page.saveTarget(); assert.equal(state.writes.length, 0);
  assert.equal(page.pickerOpen, false);
});

test('one canonical target, extended catalog, explicit save, revision advance and reload persistence', async () => {
  const { page, state } = harness(); await page.reload();
  assert.ok(page.config.catalog.length > 4);
  page.openPicker(); page.pickerQuery = 'nl';
  assert.ok(page.pickerLanguages().some((language) => language.nativeName === 'Nederlands'));
  page.draftTarget = 'Nederlands'; await page.saveTarget();
  assert.deepEqual(state.writes, [['Nederlands', 7]]);
  assert.equal(page.config.revision, 8); assert.equal(page.pickerOpen, false);
  assert.deepEqual(Array.from(page.visibleLanguages()), ['Nederlands']);
  await page.reload(); assert.equal(page.targetName(), 'Nederlands');
  page.openPicker(true); assert.equal(state.target, 'Nederlands'); await page.saveTarget();
  assert.equal(state.target, ''); assert.equal(page.visibleLanguages().length, 0);
});

test('unsupported draft and read-only config cannot write; failed save keeps sheet and actual state', async () => {
  const { page, state } = harness(); await page.reload();
  page.openPicker(); page.draftTarget = 'made-up-language'; await page.saveTarget();
  assert.equal(state.writes.length, 0);
  page.draftTarget = '日本語'; state.fail = true; await page.saveTarget();
  assert.equal(page.pickerOpen, true); assert.match(page.pickerError, /storage failure/);
  assert.equal(page.targetName(), 'English');
  page.cancelPicker(); page.config.writable = false; page.openPicker(); page.toggleEditing();
  assert.equal(page.pickerOpen, false); assert.equal(page.editing, false);
});

test('stale revision reloads actual target and never silently retries/overwrites another page', async () => {
  const { page, state } = harness(); await page.reload(); page.openPicker(); page.draftTarget = '日本語';
  state.target = '한국어'; state.revision++;
  await page.saveTarget(); assert.match(page.pickerError, /stale revision/);
  assert.equal(state.writes.length, 1); assert.equal(page.config.targetLanguage, '한국어');
  assert.equal(page.draftTarget, '한국어');
});

test('duplicate submission and dismissal during save are blocked; abandoned page ignores completion', async () => {
  const { page, state } = harness(); await page.reload(); page.openPicker(); page.draftTarget = '日本語';
  let release; state.pending = new Promise((resolve) => { release = resolve; });
  const save = page.saveTarget(); await tick();
  await page.saveTarget(); page.cancelPicker();
  assert.equal(page.pickerOpen, true); assert.equal(state.writes.length, 1);
  page.aboutToDisappear(); release(); await save;
  assert.equal(page.config.targetLanguage, 'English'); assert.equal(page.busy, false);
});

import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { test } from 'node:test';
const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/ToolPages.ets', import.meta.url), 'utf8');
const start = source.indexOf('@Component\nexport struct TranslationPage');
// Real-source slice: languageMatches() references LANGUAGE_ALIASES, defined
// outside TranslationPage (with its LanguageAliasEntry interface) in ToolPages.ets.
const aliasStart = source.indexOf('interface LanguageAliasEntry');
const aliasEnd = source.indexOf('/** One dictation result', aliasStart);
assert.ok(aliasStart >= 0 && aliasEnd > aliasStart, 'LANGUAGE_ALIASES slice must exist in ToolPages.ets');
const controller = (source.slice(aliasStart, aliasEnd) + '\n' + source.slice(start, source.indexOf('  build()', start)) + '\n}')
  .replace('@Component\n', '').replace('export struct TranslationPage', 'export class TranslationPage')
  .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '');
const compiled = ts.transpileModule(controller, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
// Faithful environment globals loaded from real production (not invented logic):
// Layout from Theme.ets (widePicker uses Layout.LG/XL), PressFeedback from Kit.ets
// (field initializer `new PressFeedback()`), and Scroller (ArkUI built-in with
// currentOffset() used in onDidScroll; state tests never scroll, so offset stays 0).
function loadProductionGlobals() {
  const themeText = readFileSync(new URL('../../harmony/entry/src/main/ets/common/Theme.ets', import.meta.url), 'utf8');
  const themeExports = {};
  vm.runInNewContext(ts.transpileModule(themeText, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports: themeExports, console, $r: (...args) => ({ id: args[0] }) });
  const kitText = readFileSync(new URL('../../harmony/entry/src/main/ets/components/Kit.ets', import.meta.url), 'utf8');
  const pressText = kitText.slice(kitText.indexOf('export class PressFeedback'), kitText.indexOf('/** Section heading inside a card. */'));
  const kitExports = {};
  vm.runInNewContext(ts.transpileModule(pressText, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports: kitExports, console, Palette: themeExports.Palette, AppStorage: { get: () => false }, $r: (...args) => ({ id: args[0] }), Color: { Transparent: 'transparent' }, curves: { springMotion: () => ({}) }, Curve: { EaseOut: 'easeOut' } });
  class Scroller { currentOffset() { return { xOffset: 0, yOffset: 0 }; } }
  return { Layout: themeExports.Layout, PressFeedback: kitExports.PressFeedback, Scroller };
}
const productionGlobals = loadProductionGlobals();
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
  let targets = ['English', '日本語', '한국어', 'Français'];
  const TranslationTargets = {
    load: async () => targets.slice(),
    save: async (_, next) => { targets = Array.from(next); },
  };
  const owners = new Set();
  const Nav = { acquireOverlay: id => owners.add(id), ownsOverlay: id => owners.has(id), releaseOverlay: id => owners.delete(id) };
  vm.runInNewContext(compiled, { exports, Api, TranslationTargets, Nav, ...productionGlobals });
  const page = new exports.TranslationPage(); page.viewActive = true;
  page.getUIContext = () => ({ getHostContext: () => ({}), getFocusController: () => ({ clearFocus() {} }) });
  return { page, state, Api, owners };
}

test('local shortlist persists, intersects the real catalog and always includes the Core default', async () => {
  const text = readFileSync(new URL('../../harmony/entry/src/main/ets/common/TranslationTargets.ets', import.meta.url), 'utf8')
    .replace(/^import[^\n]*\n/gm, '');
  const code = ts.transpileModule(text, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText;
  const stored = new Map(); let flushes = 0;
  const store = { get: async (key, fallback) => stored.get(key) ?? fallback,
    put: async (key, value) => stored.set(key, value), flush: async () => { flushes++; } };
  const exports = {};
  vm.runInNewContext(code, { exports, preferences: { getPreferences: async () => store } });
  const targets = exports.TranslationTargets;
  const config = { catalog, targetLanguage: 'Nederlands' };
  const first = await targets.load({}, config);
  assert.equal(first[0], 'Nederlands'); assert.ok(first.includes('English'));
  await targets.save({}, ['日本語', '日本語', 'made-up']);
  assert.equal(flushes, 1);
  const restored = await targets.load({}, config);
  assert.deepEqual(Array.from(restored), ['Nederlands', '日本語']);
  await targets.save({}, []);
  assert.deepEqual(Array.from(await targets.load({}, { catalog, targetLanguage: '' })), [], 'empty is not first use');
});

test('translation shows the active provider, not an earlier enabled channel', async () => {
  const { page, Api } = harness();
  Api.credentialStatus = async () => ({ activeLlmProvider: 'active' });
  Api.channels = async () => [{ id: 'earlier', enabled: true }, { id: 'active', enabled: true }];
  Api.readCredential = async (key, id) => { assert.equal(id, 'active'); return 'selected model'; };
  await page.reload();
  assert.equal(page.modelStatus, 'selected model');
  Api.credentialStatus = async () => ({ activeLlmProvider: 'missing' });
  await page.reload();
  assert.equal(page.modelStatus, '激活渠道不可用');
});

test('edit immediately enters editing without opening any menu or changing persisted target', async () => {
  const { page, state } = harness(); await page.reload();
  page.toggleEditing(); assert.equal(page.editing, true); assert.equal(page.pickerOpen, false);
  page.toggleEditing(); assert.equal(page.editing, false); assert.equal(state.writes.length, 0);
});

test('dismissing the add sheet and selecting the current default never write Core', async () => {
  const { page, state } = harness(); await page.reload();
  page.openPicker(); page.draftTarget = '日本語'; page.cancelPicker();
  assert.equal(page.targetName(), 'English'); assert.equal(state.writes.length, 0);
  page.openPicker(); assert.equal(page.pickerOpen, false, 'native exit still owns the sheet');
  page.onPickerDisappear();
  page.openPicker(); await page.saveTarget(); assert.equal(state.writes.length, 0);
  assert.equal(page.pickerOpen, true, 'multi-select sheet stays mounted');
});

test('shortlist toggles persist immediately; only default changes use Core CAS', async () => {
  const { page, state } = harness(); await page.reload();
  assert.ok(page.config.catalog.length > 4);
  page.openPicker(); await page.toggleLanguage('Nederlands');
  assert.equal(state.writes.length, 0, 'adding a non-default is only a local shortlist write');
  assert.equal(page.pickerOpen, true);
  assert.ok(page.targets.includes('Nederlands'));
  page.draftTarget = 'Nederlands'; await page.saveTarget();
  assert.deepEqual(state.writes, [['Nederlands', 7]]);
  assert.equal(page.config.revision, 8);
  page.query = 'nl'; assert.deepEqual(Array.from(page.visibleLanguages()), ['Nederlands']);
  // Chinese/English aliases from the real LANGUAGE_ALIASES slice (primary subtag lookup):
  page.pickerQuery = '中文'; assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['zh-Hans', 'zh-Hant']);
  page.pickerQuery = 'chinese'; assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['zh-Hans', 'zh-Hant']);
  page.pickerQuery = '英语'; assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['en']);
  page.pickerQuery = 'german'; assert.deepEqual(Array.from(page.visibleCatalog(), x => x.code), ['de']);
  page.pickerQuery = '';
  page.query = '中文'; page.targets = ['简体中文', 'English'];
  assert.deepEqual(Array.from(page.visibleLanguages()), ['简体中文'], 'Chinese alias matches shortlist via visibleLanguages');
  page.query = 'english'; assert.deepEqual(Array.from(page.visibleLanguages()), ['English'], 'English alias matches shortlist via visibleLanguages');
  page.query = ''; await page.reload(); assert.equal(page.targetName(), 'Nederlands');
  await page.toggleLanguage('Nederlands');
  assert.equal(state.target, 'English', 'removing the default selects the first retained target');
  assert.ok(!page.targets.includes('Nederlands'));
  page.targets = ['English']; await page.toggleLanguage('English');
  assert.match(page.pickerError, /至少保留/); assert.equal(state.target, 'English');
  await page.toggleLanguage('English', true);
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

test('failed default removal never publishes the local shortlist', async () => {
  const { page, state } = harness(); await page.reload(); page.openPicker(); state.fail = true;
  const before = Array.from(page.targets);
  await page.toggleLanguage('English');
  assert.deepEqual(Array.from(page.targets), before); assert.equal(page.targetName(), 'English');
  assert.match(page.pickerError, /storage failure/); assert.equal(page.pickerOpen, true);
  const writes = state.writes.length;
  await page.toggleLanguage('unsupported'); assert.equal(state.writes.length, writes);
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

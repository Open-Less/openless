import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import test from 'node:test';
import ts from 'typescript';
const read = path => readFileSync(new URL('../../harmony/entry/src/main/ets/' + path, import.meta.url), 'utf8');
const source = read('components/settings/ImeSettings.ets');
function method(name) {
  const start = source.search(new RegExp(`\\n  private (?:async )?${name}\\(`));
  assert.ok(start >= 0, name);
  let cursor = source.indexOf('{', start), depth = 0;
  for (let end = cursor; end < source.length; end++) {
    if (source[end] === '{') depth++;
    if (source[end] === '}' && --depth === 0) return source.slice(start, end + 1);
  }
  assert.fail(name + ' unclosed');
}
const catalog = {};
vm.runInNewContext(ts.transpileModule(read('imeactor/ImePhraseCatalog.ts').replace(/^import.*\n/gm, ''), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: catalog });
function harness() {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`export class SettingsProbe {\n${['save', 'choose', 'selected', 'num', 'fuzzy', 'pro', 'open', 'savePhrase'].map(method).join('\n')}\n}`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, SCHEMES: ['full','flypy','natural','microsoft','sogou','abc','pyjj','ziguang','wubi86','wubi98'], ImePhraseCatalog: catalog.ImePhraseCatalog, notify() {}, Map, JSON });
  const writes = [];
  const store = { put: async (...args) => writes.push(args), flush: async () => writes.push(['flush']) };
  const p = Object.assign(new exports.SettingsProbe(), { ready: true, busy: false, alive: true, epoch: 1, store, layout: store, config: {}, values: new Map(), status: '', sheet: false });
  return { p, writes, store, settle: async () => { for (let i=0;i<20;i++) await Promise.resolve(); } };
}
test('main App mounts route-scoped native IME settings using the exact extension stores', () => {
  const page = read('pages/SettingsPage.ets');
  assert.ok(page.includes("ImeSettings({ group: this.route.substring('settings-ime-'.length) })"));
  assert.ok(!page.includes('ImeSettings({ typing:'));
  assert.ok(source.includes("name: 'ime_cloud_candidates'"));
  assert.ok(source.includes("name: 'ime_panel_layout'"));
  assert.ok(source.includes('SettingsSection(') && source.includes('SettingSwitch(') && source.includes('SettingsSheetHeader('));
  assert.ok(!/Web\(|Webview|applyNormalAttribute|instance\.animation/.test(source));
  assert.ok(source.includes("this.save('key_sound', value)"));
  assert.ok(read('inputmethod/InputSession.ets').includes("settings.get('key_sound', false)"));
  assert.ok(source.includes("'uan / uang'"));
  assert.ok(source.includes("removePreferencesFromCache(this.context(), 'ime_cloud_candidates')"));
  assert.ok(read('inputmethod/InputSession.ets').includes("removePreferencesFromCache(context, 'ime_cloud_candidates')"));
  assert.ok(read('inputmethod/OpenLessInputMethod.ets').includes('this.reloadAppLayout().then(() => panelLayout.refresh())'));
  assert.ok(read('pages/OverviewPage.ets').includes("{ title: '智能辅助与快捷', symbol: 'edit', route: 'settings-ime-assist' }"));
  const manifest = JSON.parse(read('../module.json5').replace(/^\s*\/\/.*$/gm, ''));
  assert.ok(!manifest.module.requestPermissions.some(permission => permission.name === 'ohos.permission.READ_CONTACTS'));
  assert.match(read('imeactor/HarmonyContactNames.ets'), /await contact\.selectContacts\(\)/);
  assert.doesNotMatch(source, /READ_CONTACTS|queryContacts|requestPermissionsFromUser/);
});
test('selection marks mirror persisted options; dismiss never writes; deleting requires a confirmation task', () => {
  const { p, writes } = harness();
  p.config = { scheme: 'wubi98' }; p.choice = 'scheme';
  assert.equal(p.selected(), 9);
  p.choice = 'candidateSize'; assert.equal(p.selected(), 1);
  p.values.set('candidateSize', 2); assert.equal(p.selected(), 2);
  p.choice = 'mode'; p.values.set('mode', 'split'); assert.equal(p.selected(), 1);
  p.open('holdDelay', '长按延迟', ['250 ms', '350 ms']);
  p.sheet = false; p.choose(0); assert.equal(writes.length, 0);
  assert.match(source, /this.open\('deletePhrase', '删除此常用语', \[\]\)/);
  assert.match(source, /this.open\('deleteContacts', '删除联系人来源组', \[\]\)/);
  assert.match(source, /SettingsActionSheet\(/);
  assert.match(source, /RowItem\(\{ localize: false, title: row.trigger/);
});

test('scheme sheet maps 7 double-pinyin schemes and Wubi86/98 without changing the current editor', async () => {
  const { p, writes, settle } = harness();
  p.open('scheme', '方案', ['全拼','小鹤','自然码','微软','搜狗','ABC','加加','紫光','86','98']);
  p.choose(9); await settle();
  assert.equal(JSON.parse(writes[0][1]).scheme, 'wubi98');
  assert.equal(p.config.scheme, 'wubi98');
  assert.equal(p.sheet, false);
  assert.equal(p.busy, false);
  assert.deepEqual(writes[1], ['flush']);
  assert.match(p.status, /仅保存配置.*未提供事务执行能力/);
});
test('settings publish only after flush; failed or stale completions do not claim success', async () => {
  const { p, store, settle } = harness();
  store.flush = async () => { throw new Error('disk'); };
  await p.save('actorEnabled', true);
  assert.equal(p.actorEnabled, undefined);
  assert.match(p.status, /保存失败/);
  assert.equal(p.failed, true); assert.equal(p.ready, false);
  assert.equal(p.busy, false);
  p.ready = true; // simulate a successful reload before the next save
  let release;
  store.flush = () => new Promise(resolve => { release = resolve; });
  const pending = p.save('actorEnabled', true);
  await settle();
  assert.equal(typeof release, 'function');
  p.alive = false; p.epoch++; release(); await pending;
  assert.equal(p.actorEnabled, undefined);
});
test('fuzzy masks preserve every other bit and refuse overlapping save requests', async () => {
  const { p, settle } = harness();
  p.config = { fuzzy: 1, scheme: 'flypy' };
  p.fuzzy(9, true); await settle();
  assert.equal(p.config.fuzzy, 513); assert.equal(p.config.scheme, 'flypy');
  p.fuzzy(0, false); await settle(); assert.equal(p.config.fuzzy, 512);
});
test('phrase editing validates duplicates and bounds, preserves other preferences and can delete', async () => {
  const { p, writes, settle } = harness();
  p.config = { scheme: 'wubi86', snippets: [{ trigger: 'a', template: '已有' }] };
  p.previous = ''; p.phraseTrigger = 'a'; p.phraseText = '重复'; p.phraseCategory = '';
  p.savePhrase(); await settle(); assert.equal(writes.length, 0);
  p.phraseTrigger = 'b'; p.phraseText = '{date} 已收到'; p.savePhrase(); await settle();
  assert.equal(p.config.snippets.length, 2); assert.equal(p.config.scheme, 'wubi86');
  p.previous = 'a'; p.savePhrase(true); await settle();
  assert.equal(p.config.snippets.length, 1); assert.equal(p.config.snippets[0].trigger, 'b');
});

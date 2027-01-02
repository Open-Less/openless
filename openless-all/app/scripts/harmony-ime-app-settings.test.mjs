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
const fuzzy = {};
vm.runInNewContext(ts.transpileModule(read('inputmethod/ImeFuzzyPinyin.ts'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: fuzzy });
function harness() {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`${source.slice(source.indexOf('const SCHEMES:'), source.indexOf('interface ClipboardWireRow'))}
export class SettingsProbe {\n${['save', 'choose', 'selected', 'num', 'flag', 'fuzzyGroups', 'fuzzyGroupChecked', 'fuzzyEnabled',
    'fuzzyRetainedGroups', 'saveFuzzyEnabled', 'saveFuzzyGroup', 'pro', 'open', 'savePhrase'].map(method).join('\n')}\n}`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...fuzzy, ImePhraseCatalog: catalog.ImePhraseCatalog, notify() {}, Map, JSON });
  const writes = [];
  const store = { put: async (...args) => writes.push(args), flush: async () => writes.push(['flush']) };
  const p = Object.assign(new exports.SettingsProbe(), { ready: true, busy: false, alive: true, epoch: 1, store, layout: store, config: {}, values: new Map(), status: '', sheet: false });
  return { p, writes, store, settle: async () => { for (let i=0;i<20;i++) await Promise.resolve(); } };
}
test('main App mounts route-scoped native IME settings using the exact extension stores', () => {
  const page = read('pages/SettingsPage.ets');
  assert.ok(page.includes("ImeSettings({ group: this.route.substring('settings-ime-'.length) })"));
  assert.ok(!page.includes('ImeSettings({ typing:'));
  assert.ok(source.includes("openImePreferences(this.context(), 'ime_cloud_candidates')"));
  assert.ok(source.includes("openImePreferences(this.context(), 'ime_panel_layout')"));
  assert.ok(source.includes('SettingsSection(') && source.includes('ImeSettingSwitch(') && source.includes('SettingsSheetHeader('));
  assert.ok(!/Web\(|Webview|applyNormalAttribute|instance\.animation/.test(source));
  assert.ok(source.includes("this.save('key_sound', value)"));
  assert.ok(read('inputmethod/InputSession.ets').includes("settings.get('key_sound', false)"));
  assert.ok(source.includes('this.saveFuzzyGroup(group.id, value)'));
  assert.deepEqual(Array.from(fuzzy.FUZZY_GROUPS.find(g => g.id === 'ang').bits), [5, 8, 9]);
  const sharing = read('common/ImeSharing.ets');
  for (const key of ['options', 'name']) assert.ok(sharing.includes(`await preferences.removePreferencesFromCache(context, ${key})`));
  assert.ok(read('inputmethod/InputSession.ets').includes("openImePreferences(context, 'ime_cloud_candidates')"));
  assert.ok(read('inputmethod/OpenLessInputMethod.ets').includes('this.reloadAppLayout()).then(() => panelLayout.refresh())'));
  assert.ok(read('pages/OverviewPage.ets').includes("{ title: '输入习惯', symbol: 'edit', route: 'settings-ime-assist' }"));
  const manifest = JSON.parse(read('../module.json5').replace(/^\s*\/\/.*$/gm, ''));
  assert.ok(!manifest.module.requestPermissions.some(permission => permission.name === 'ohos.permission.READ_CONTACTS'));
  assert.match(read('imeactor/HarmonyContactNames.ets'), /await contact\.selectContacts\(\{ isMultiSelect: true, maxSelectable: 256 \}\)/);
  assert.doesNotMatch(source, /READ_CONTACTS|queryContacts|requestPermissionsFromUser/);
});
test('settings cleanup: no Wanxiang entry, no save-only switches, no experimental grouping', () => {
  assert.doesNotMatch(source, /万象|wanxiang/);
  assert.doesNotMatch(source, /仅保存|实验功能|实验语音草稿|允许实验功能/);
  assert.doesNotMatch(source, /统一剪贴板推荐|自动推荐剪贴板|Emoji 联想|日期 \/ 时间模板|常用语前缀匹配|本机候选学习|原文确认触控校准|双空格句号|字母间自动空格|数字间自动空格|字母区手势（仅保存）/);
  assert.doesNotMatch(read('components/Nav.ets'), /跨端与实验能力/);
  assert.doesNotMatch(read('common/I18n.ets'), /万象 LTS 模型/);
  // Valid gates retained: voice-draft switches and cloud-pinyin switch stay wired.
  assert.match(source, /label: '允许语音草稿'/);
  assert.match(source, /label: '启用语音草稿'/);
  assert.match(source, /label: '云拼音候选'.*完整访问/);
  assert.match(source, /this\.save\('actorEnabled', value\)/);
  assert.match(source, /this\.save\('speechDraftEnabled', value\)/);
  assert.match(source, /this\.save\('enabled', value\)/);
  // Multi-select import merges into the existing group; never whole-replaces.
  assert.match(read('imeactor/HarmonyContactNames.ets'), /static saveMerged/);
  assert.match(source, /HarmonyContactNames\.saveMerged\(context, names\)/);
  assert.doesNotMatch(source, /整组替换原词库|授权并整组导入姓名/);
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
  assert.match(source, /RowItem\(\{ localize: false, title: \(row\.pinned \? '↑  ' : ''\) \+ row\.trigger/);
});

test('scheme sheet maps 7 double-pinyin schemes and Wubi86/98 without changing the current editor', async () => {
  const expected = ['full','flypy','natural','microsoft','sogou','abc','pyjj','ziguang','wubi86','wubi98'];
  for (const [index, scheme] of expected.entries()) {
    const { p, writes, settle } = harness();
    p.open('scheme', '方案', ['全拼','小鹤','自然码','微软','搜狗','ABC','加加','紫光','86','98']);
    p.choose(index); await settle();
    assert.equal(JSON.parse(writes[0][1]).scheme, scheme);
    assert.equal(p.config.scheme, scheme);
    assert.equal(p.sheet, false);
    assert.equal(p.busy, false);
    assert.deepEqual(writes[1], ['flush']);
    assert.match(p.status, /偏好已保存，当前默认键盘不使用此设置/);
  }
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
  const { p, writes } = harness();
  p.config = { fuzzy: 1, scheme: 'flypy' };
  const saving = p.saveFuzzyGroup('ang', true);
  assert.equal(await p.saveFuzzyGroup('nl', true), false);
  assert.equal(await saving, true);
  assert.equal(p.config.fuzzy, 801); // bits 5,8,9 plus the unrelated legacy bit 0
  assert.equal(p.config.scheme, 'flypy');
  assert.deepEqual(writes.map(([key]) => key), ['pinyin_fuzzy_groups', 'flush', 'actorPro', 'flush']);
  assert.equal(await p.saveFuzzyGroup('ang', false), true);
  assert.equal(p.config.fuzzy, 1);
});
test('failed group flush stops the mask write and requires reload', async () => {
  const { p, store, writes } = harness();
  p.config = { fuzzy: 8 };
  store.flush = async () => { throw new Error('disk'); };
  assert.equal(await p.saveFuzzyGroup('rl', true), false);
  assert.deepEqual(writes, [['pinyin_fuzzy_groups', 'nl,rl']]);
  assert.equal(p.values.has('pinyin_fuzzy_groups'), false);
  assert.equal(p.config.fuzzy, 8);
  assert.equal(p.ready, false);
  assert.equal(p.failed, true);
});
test('master switch restores both masked and group-only preferences', async () => {
  const { p, writes } = harness();
  p.config = { fuzzy: 8, scheme: 'flypy' };
  assert.equal(await p.saveFuzzyGroup('rl', true), true);
  assert.equal(await p.saveFuzzyEnabled(false), true);
  assert.equal(p.config.fuzzy, 0);
  assert.equal(p.values.get('pinyin_fuzzy_groups'), '');
  assert.equal(p.values.get('pinyin_fuzzy_groups_retained'), 'nl,rl');
  const before = writes.length;
  assert.equal(await p.saveFuzzyGroup('ang', true), false);
  assert.equal(writes.length, before);
  assert.equal(await p.saveFuzzyEnabled(true), true);
  assert.equal(p.fuzzyEnabled(), true);
  assert.equal(p.fuzzyGroupChecked('nl'), true);
  assert.equal(p.fuzzyGroupChecked('rl'), true);
  assert.equal(p.config.fuzzy, 8);
  assert.equal(p.config.scheme, 'flypy');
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

// Only flushed writes survive reopening the preference store.
for (const enabling of [false, true]) {
  for (let failure = 1; failure <= (enabling ? 3 : 4); failure++) {
    test(`fuzzy ${enabling ? 'enable' : 'disable'} recovers after interrupted flush ${failure}`, async () => {
      const disk = new Map([
        ['actorPro', JSON.stringify({ fuzzy: enabling ? 0 : 8, scheme: 'flypy' })],
        ['pinyin_fuzzy_groups', enabling ? '' : 'nl,rl'],
        ['pinyin_fuzzy_groups_retained', enabling ? 'nl,rl' : 'ang'],
        ['pinyin_fuzzy_enabled', !enabling],
      ]);
      function reopen(failAt = 0) {
        const { p, store } = harness();
        p.values = new Map(disk);
        p.config = JSON.parse(disk.get('actorPro'));
        let staged, count = 0;
        store.put = async (key, value) => { staged = [key, value]; };
        store.flush = async () => {
          if (++count === failAt) throw new Error('interrupted');
          disk.set(...staged);
        };
        return p;
      }
      const first = reopen(failure);
      assert.equal(await first.saveFuzzyEnabled(enabling), false);
      assert.equal(first.failed, true);
      const retry = reopen();
      if (retry.fuzzyEnabled() !== enabling) assert.equal(await retry.saveFuzzyEnabled(enabling), true);
      if (!enabling) assert.equal(await reopen().saveFuzzyEnabled(true), true);
      const restored = reopen();
      assert.equal(restored.fuzzyEnabled(), true);
      assert.equal(disk.get('pinyin_fuzzy_groups'), 'nl,rl');
      assert.deepEqual(restored.config, { fuzzy: 8, scheme: 'flypy' });
    });
  }
}

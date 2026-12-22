import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const root = new URL('../', import.meta.url);
const inputSession = readFileSync(new URL('entry/src/main/ets/inputmethod/InputSession.ets', root), 'utf8');
const settingsPage = readFileSync(new URL('entry/src/main/ets/pages/SettingsPage.ets', root), 'utf8');
const entryAbility = readFileSync(new URL('entry/src/main/ets/entryability/EntryAbility.ets', root), 'utf8');
const nav = readFileSync(new URL('entry/src/main/ets/components/Nav.ets', root), 'utf8');

const settingsMethod = inputSession.match(/settings\(\): void \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(settingsMethod, 'InputSession.settings() exists');
assert.match(settingsMethod, /this\.cancelVoice\(\)/);
assert.match(settingsMethod, /this\.requireFullAccess\('应用设置'\)/);
assert.match(settingsMethod, /startAbility\(\{ bundleName: 'openless\.hm\.com', abilityName: 'EntryAbility',\s*parameters: \{ route: 'settings-keyboard' \} \}\)/);
assert.match(entryAbility, /want\?\.parameters\?\.route/);

const navEntries = settingsPage.match(/private navEntries\(\): SettingsDestination\[\] \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(navEntries, 'SettingsPage.navEntries() exists');
const available = nav.match(/static available\(id: string, wide: boolean\): boolean \{([\s\S]*?)\n  \}/)?.[1];
assert.ok(available, 'Nav.available() exists');
assert.doesNotMatch(available, /id !== 'settings-keyboard'/, 'tablet windows must keep the keyboard settings entry reachable');
assert.match(available, /id !== 'settings-installation'/, 'only setup stays out of the wide index');
assert.doesNotMatch(available, /settings-ime-/);
assert.match(navEntries, /Nav\.available\(entry\.id, this\.isWide\(\)\)/);

const imeSettings = readFileSync(new URL('entry/src/main/ets/components/settings/ImeSettings.ets', root), 'utf8');
const key = readFileSync(new URL('entry/src/main/ets/components/ime/ImeKey.ets', root), 'utf8');
const header = readFileSync(new URL('entry/src/main/ets/components/ime/ImeHeaderBar.ets', root), 'utf8');
assert.doesNotMatch(imeSettings, /keyboardPreview|键盘预览|QWERTYUIOP/);
assert.match(imeSettings, /if \(this.group === 'layout'\) \{\s*this.keyboardSize\(\)/);
assert.match(imeSettings, /private keyboardSize\(\)[\s\S]*this\.setHeight\(300\)[\s\S]*this\.open\('key_font_size'/);
assert.equal(imeSettings.match(/label: '按键气泡'/g).length, 1);
assert.doesNotMatch(settingsPage, /ImeSettings\(\{ group: 'keyboard'/);
assert.match(imeSettings, /this\.save\(this\.choice, KEYBOARD_SURFACE_IDS\[index\]\)/);
assert.doesNotMatch(imeSettings, /this\.pro\('t9'|this\.open\('mainInputMode'/);
for (const pref of ['doubleSpace', 'autoSpaceLetters', 'autoSpaceDigits', 'preeditCandidates']) {
  assert.ok(imeSettings.includes(`this.flag('${pref}')`), `${pref} defaults off`);
  assert.ok(imeSettings.includes(`this.save('${pref}', value)`));
}
assert.match(key, /@LocalStorageProp\('keyFontSize'\) preferredFont[\s\S]*this\.preferredFont \/ 22/);
assert.match(header, /@LocalStorageProp\('preeditCandidates'\) inlinePreedit: boolean = false/);
assert.match(header, /if \(!this\.inlinePill\(\)\) \{ Row\(\)\.width\('100%'\)\.height\(PREEDIT_HEIGHT\)/);
assert.match(header, /left: this\.inlinePill\(\) \? this\.pillWidth\(\) \+ 42 : 0/);
assert.match(header, /y: this\.inlinePill\(\) \? \(HEADER_HEIGHT - CANDIDATE_HEIGHT\) \/ 2 : 0/);
assert.match(header, /this\.inlinePill\(\) \? HitTestMode\.None : HitTestMode\.Transparent/);
assert.match(header, /const x = p\.x \+ this\.pillScroll/);
assert.equal(header.match(/this\.pinyinBar\(\)/g).length, 1);
const inlinePill = Function(header.match(/private inlinePill\(\): boolean \{([\s\S]*?)\n  \}/)[1]);
const composing = { inlinePreedit: true, draft: 'ni hao', panel: '', otp: '', headerWidth: 320, hasCandidates: () => true };
assert.equal(inlinePill.call(composing), true);
for (const override of [{ panel: '候选' }, { panel: '工具' }, { otp: '123' }, { headerWidth: 319 },
  { draft: '' }, { inlinePreedit: false }, { hasCandidates: () => false }]) {
  assert.equal(inlinePill.call({ ...composing, ...override }), false);
}
assert.match(imeSettings, /默认全拼不生效/);
assert.match(imeSettings, /自动排版（仅保存）/);

// On Node versions that support TS stripping, execute the actual navigation guards
// with only the ArkUI storage and breakpoint adapters replaced.
const { stripTypeScriptTypes } = await import('node:module');
if (stripTypeScriptTypes) {
  const source = stripTypeScriptTypes(nav.replace(/^import .*;$/gm, '').replace(/^export /gm, ''));
  // Exercise the real save/flush and nested actorPro update methods without ArkUI.
  const methods = imeSettings.slice(imeSettings.indexOf('  private async save(key:'), imeSettings.indexOf('  private open(key:'));
  const Settings = Function(`return ${stripTypeScriptTypes(`class Settings {\n${methods}\n}`)}`)();
  const disk = new Map();
  const store = { put: (k, v) => disk.set(k, v), flush: async () => {} };
  const prefs = Object.assign(new Settings(), { ready: true, alive: true, epoch: 1, store, layout: store,
    values: new Map(), config: { scheme: 'wubi86', unknown: 'keep' } });
  for (const k of ['actorLearning', 'actorCalibration', 'doubleSpace', 'autoSpaceDigits', 'autoSpaceLetters', 'letterGestureMode', 'pinyin_fuzzy_groups']) {
    assert.ok(await prefs.save(k, k === 'letterGestureMode' ? 'Glide' : k === 'pinyin_fuzzy_groups' ? '[]' : true));
    assert.match(prefs.status, /不使用此设置/, k);
  }
  for (const k of ['keyPopup', 'key_sound', 'swipe_symbols', 'key_haptic_enabled', 'preeditCandidates', 'numberRowEnabled']) {
    assert.ok(await prefs.save(k, false));
    assert.equal(disk.get(k), false);
    assert.match(prefs.status, /重新加载/, k);
  }
  for (const k of ['traditional', 'clipboard_auto', 'handwriting', 'emoji']) {
    assert.ok(await prefs.pro(k, true));
    assert.match(prefs.status, /不使用此设置/, k);
  }
  for (const k of ['ai_panel', 'translation', 'translation_cloud']) {
    assert.ok(await prefs.pro(k, false));
    assert.match(prefs.status, /重新加载/, k);
    assert.equal(JSON.parse(disk.get('actorPro'))[k], false);
    assert.equal(prefs.config.unknown, 'keep');
    assert.equal(prefs.config.scheme, 'wubi86');
  }
  store.flush = async () => { throw Error('flush'); };
  assert.equal(await prefs.save('keyPopup', true), false);
  assert.equal(prefs.values.get('keyPopup'), false);
  assert.match(prefs.status, /保存失败/);
  for (const bp of ['sm', 'lg']) {
    const storage = new Map([['bp', bp], ['route', 'settings']]);
    const Nav = Function('Store', 'Layout', 'AppStorage', `${source}\nreturn Nav;`)(
      { put: (k, v) => storage.set(k, v) }, { isWide: value => value === 'lg' }, storage);
    const entries = Function('Nav', `return ${stripTypeScriptTypes(`function entries() {${navEntries}}`)}`)(Nav).call({
      query: '', isWide: () => bp === 'lg', matchesDestination: () => true
    }, Nav);
    assert.ok(!entries.some(entry => entry.id === 'settings-keyboard'));
    const groups = entries.filter(entry => entry.section === '输入与语音' && entry.id.startsWith('settings-ime-'));
    assert.deepEqual(groups.map(entry => entry.id), ['schemes', 'layout', 'feedback', 'assist', 'experimental'].map(group => `settings-ime-${group}`));
    for (const { id } of groups) {
      Nav.go(id);
      Nav.reconcileLayout();
      assert.equal(storage.get('route'), id);
      Nav.back();
      assert.equal(storage.get('route'), 'settings', `${bp}: ${id} must return directly to L1`);
    }
    assert.ok(Nav.openDeepLink('settings-keyboard'));
    Nav.go('settings-ime-feedback');
    assert.equal(storage.get('route'), 'settings-ime-feedback');
    Nav.back();
    Nav.go('settings');
    Nav.go('settings-keyboard');
    for (const group of ['schemes', 'layout', 'feedback', 'assist', 'experimental']) {
      const id = `settings-ime-${group}`;
      Nav.go(id);
      Nav.reconcileLayout();
      assert.equal(storage.get('route'), id, `${bp}: ${id} must open and stay open`);
      Nav.back();
      assert.equal(storage.get('route'), 'settings-keyboard');
    }
  }
}
console.log('Harmony keyboard settings navigation contract PASS');

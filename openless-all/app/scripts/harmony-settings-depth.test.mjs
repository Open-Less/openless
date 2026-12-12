import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import { execFileSync } from 'node:child_process';
import ts from 'typescript';
const read = (p) => readFileSync(new URL(`../../harmony/entry/src/main/ets/${p}`, import.meta.url), 'utf8');
function navigation() {
  const state = new Map([['route', 'settings'], ['detailId', '']]);
  const source = read('components/Nav.ets').replace(/^import.*\n/gm, '');
  const { outputText } = ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } });
  const exports = {};
  vm.runInNewContext(outputText, { exports,
    AppStorage: { get: (k) => state.get(k) }, Store: { put: (k, v) => state.set(k, v) } });
  return { Nav: exports.Nav, state };
}
test('settings inventory stays pinned to the actual HTML and all enumerated page/sheet bodies', () => {
  const script = new URL('../../harmony/scripts/audit-settings-prototype.mjs', import.meta.url);
  assert.match(execFileSync(process.execPath, [script.pathname, '--check'], { encoding: 'utf8' }), /13 page bodies, 6 settings sheet types, 2 anchored menus/);
});

test('settings task pops actual L2/L3 callers rather than guessed route owners', () => {
  for (const chain of [
    ['settings', 'settings-about', 'settings-diagnostics', 'settings-account'],
    ['settings', 'settings-diagnostics', 'credentials'],
    ['settings', 'settings-models', 'settings-audio'],
    ['settings', 'settings-keyboard', 'settings-ime-assist', 'corrections'],
    ['settings', 'settings-keyboard', 'settings-ime-assist', 'vocab'],
    ['settings', 'settings-privacy', 'history'],
    ['settings', 'settings-keyboard', 'settings-ime-assist', 'translation'],
  ]) {
    const { Nav, state } = navigation();
    for (const route of chain.slice(1)) Nav.go(route);
    for (const caller of chain.slice(0, -1).reverse()) {
      assert.equal(Nav.backTarget(state.get('route')), caller);
      assert.equal(Nav.back(), true);
      assert.equal(state.get('route'), caller);
    }
  }
});
test('overlay Back is consumed before a deep navigation pop; primary tabs discard the task', () => {
  const { Nav, state } = navigation();
  Nav.go('settings-diagnostics'); Nav.go('settings-account');
  state.set('overlayOpen', true); Nav.back();
  assert.equal(state.get('route'), 'settings-account');
  assert.equal(state.get('overlayBackRequest'), 1);
  state.set('overlayOpen', false); Nav.back();
  assert.equal(state.get('route'), 'settings-diagnostics');
  Nav.openPrimary('vocab'); Nav.back();
  assert.equal(state.get('route'), 'overview');
});
test('official confirmation content replaces hand-painted actions while native form sheets retain save boundaries', () => {
  const html = readFileSync(new URL('../../../docs/design/mobile-ui-wireframe.html', import.meta.url), 'utf8');
  assert.match(html, /nav2-ios-action-sheet/);
  assert.match(html, /left: 10px; right: 10px; bottom: 20px/);
  const overlays = read('components/settings/SettingsOverlays.ets');
  assert.match(overlays, /SystemAlertDialog\(/);
  assert.match(overlays, /defaultFocus: true/);
  assert.match(overlays, /role: ButtonRole\.ERROR/);
  assert.doesNotMatch(overlays, /PressFeedback|borderRadius\(14\)|\.onTouch\(/);
  assert.match(overlays, /symbol: 'close'/);
  assert.match(overlays, /symbol: 'check'/);
  const credentials = read('pages/CredentialsPage.ets');
  assert.match(credentials, /\.bindSheet\(\$\$this\.providerPickerOpen, this\.providerPicker/);
  assert.match(credentials, /height: '50%'/, 'prototype provider selection is a half sheet');
  assert.match(credentials, /SettingsSheetHeader\([\s\S]*onConfirm: \(\) => this\.saveEditor\(\)/);
  assert.match(credentials, /\.bindSheet\(\$\$this\.editorConfirmDelete, this\.deleteSheet/);
  const settings = read('pages/SettingsPage.ets');
  assert.match(settings, /\.bindSheet\(\$\$this\.logoutOpen/);
  assert.match(settings, /\.bindSheet\(\$\$this\.restoreOpen/);
  assert.match(settings, /AppearanceSegment\(\{ items: THEME_LABELS/);
  assert.match(read('components/settings/AppearanceSegment.ets'), /Segmented\(\{/);
  assert.doesNotMatch(read('components/settings/AppearanceSegment.ets'), /thumbIndex|trackWidth|animateTo/);
});

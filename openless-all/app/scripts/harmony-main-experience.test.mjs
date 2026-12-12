import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const read = (file) => readFileSync(new URL(`../../harmony/entry/src/main/ets/${file}`, import.meta.url), 'utf8');

test('dock + stays open across primary tab replacement, and only explicit actions dismiss it', () => {
  const shell = read('components/AppShell.ets');
  const dock = read('components/ProductNavigation.ets');
  assert.doesNotMatch(shell, /Tabs\(|TabContent\(|\.tabBar\(/);
  assert.match(shell, /Stack\(\{ alignContent: Alignment\.BottomEnd \}\)/);
  assert.equal((shell.match(/ProductDock\(/g) ?? []).length, 1);
  const builder = shell.slice(shell.indexOf('  floatingDock()'), shell.indexOf('  private handleKey('));
  assert.doesNotMatch(builder, /ForEach|\bif\s*\(|key\(/, 'route changes must not destroy/re-key the dock');
  assert.match(shell, /this\.floatingDock\(\)\s+if \(this\.dockMoreOpen && !this\.dockHidden\(\)\) \{\s+DockMoreMenu\(\{ moreOpen: \$dockMoreOpen \}\)/);
  assert.match(builder, /ProductDock\(\{[^\n]*moreOpen: \$dockMoreOpen/);
  assert.doesNotMatch(dock, /bindMenu|bindPopup|setTimeout|@Watch|aboutToAppear|aboutToDisappear/, 'no window-level outside-tap dismissal or route reset');
  const routeChanges = [];
  const Nav = { openPrimary: (id) => routeChanges.push(id), go: (id) => routeChanges.push(id) };
  const state = { moreOpen: false };
  const runClick = (body, args = {}) => vm.runInNewContext(`(function () { ${body} })`, { Nav, ...args }).call(state);
  const toggle = dock.match(/\.id\('dock-more'\)[\s\S]*?\.onClick\(\(\) => \{([^}]+)\}/)[1];
  const selectTab = dock.match(/\.onClick\(\(\) => \{([^}]*Nav\.openPrimary\(id\);)\s*\}/)[1];
  const selectAction = dock.match(/\.onClick\(\(\) => \{([^}]*Nav\.go\(route\);)\s*\}/)[1];
  runClick(toggle);
  runClick(selectTab, { id: 'settings' });
  assert.equal(state.moreOpen, true);
  runClick(selectAction, { route: 'translation' });
  assert.equal(state.moreOpen, false);
  assert.deepEqual(routeChanges, ['settings', 'translation']);
  runClick(toggle);
  runClick(toggle);
  assert.equal(state.moreOpen, false);
});

test('both settings account surfaces use one bundled mark without a remote image or load callback', () => {
  const account = read('components/settings/AccountPresentation.ets');
  assert.match(account, /struct AccountMark[\s\S]*?if \(this\.loggedIn\) \{\s*Image\(\$r\('app\.media\.account_github'\)\)/);
  assert.match(account, /struct SettingsAccountEntry[\s\S]*?AccountMark\(\{ markSize: 58, loggedIn: true \}\)/);
  assert.match(account, /struct AccountHero[\s\S]*?AccountMark\(\{ markSize: 84, loggedIn: this\.loggedIn \}\)/);
  assert.doesNotMatch(account, /https?:\/\/|\.onComplete\(|\.onError\(/);
  const asset = readFileSync(new URL('../../harmony/entry/src/main/resources/base/media/account_github.svg', import.meta.url), 'utf8');
  assert.match(asset, /<path\b/);
  assert.doesNotMatch(asset, /\bhref=|<image\b/);
});

test('official ChipGroup filters reject invalid callbacks and wait for owner-confirmed selection', () => {
  const kit = read('components/Kit.ets');
  const start = kit.indexOf('export struct CapsuleTrack');
  const source = kit.slice(start, kit.indexOf('  build()', start))
    .replace('export struct', 'export class').replace(/@Prop\s+/g, '') + '\n}';
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports });
  const track = new exports.CapsuleTrack();
  track.chips = [{ label: '全部' }, { label: '手动添加' }, { label: '自动学习' }];
  const requests = [];
  track.onSelect = (index) => requests.push(index);
  for (const indexes of [[], [0], [-1], [3], [1, 2], [NaN], [1.5]]) track.choose(indexes);
  assert.deepEqual(requests, []);
  track.choose([2]);
  assert.deepEqual(requests, [2]);
  assert.equal(track.selected, 0);
  track.selected = 2;
  track.choose([2]);
  assert.deepEqual(requests, [2]);
  assert.deepEqual(Array.from(track.chipItems(), (item) => item.label.text), ['全部', '手动添加', '自动学习']);
  assert.ok(track.chipItems().every((item) => item.allowClose === false));
});

test('official settings confirmation never confirms or cancels while its owner is busy', () => {
  const source = read('components/settings/SettingsOverlays.ets');
  const start = source.indexOf('export struct SettingsActionSheet');
  const head = source.slice(start, source.indexOf('  build()', start))
    .replace('export struct', 'export class').replace(/@StorageLink\('[^']*'\)\s*|@Prop\s+/g, '') + '\n}';
  const exports = {};
  vm.runInNewContext(ts.transpileModule(head, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports });
  const sheet = new exports.SettingsActionSheet();
  const actions = [];
  sheet.onConfirm = () => actions.push('confirm');
  sheet.onCancel = () => actions.push('cancel');
  sheet.busy = true;
  sheet.confirmAction(); sheet.cancelAction();
  assert.deepEqual(actions, []);
  sheet.busy = false;
  sheet.cancelAction();
  assert.deepEqual(actions, ['cancel'], 'cancellation never implicitly confirms');
  sheet.confirmAction();
  assert.deepEqual(actions, ['cancel', 'confirm']);
});

test('legal text is readable without list truncation and destructive system dialog defaults to Cancel', () => {
  const page = read('pages/SettingsPage.ets');
  const note = page.slice(page.indexOf('  privacyNotice('), page.indexOf('  privacyGroup()'));
  assert.match(note, /Text\(body\)/);
  assert.doesNotMatch(note, /maxLines|Ellipsis/);
  const confirm = read('components/ConfirmDialog.ets');
  assert.match(confirm, /primaryButton:.*'取消'.*defaultFocus: true/);
  assert.match(confirm, /secondaryButton:.*role: ButtonRole\.ERROR/);
});

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const panel = fs.readFileSync(new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url), 'utf8');
const session = fs.readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/InputSession.ets', import.meta.url), 'utf8');
const between = (start, end) => panel.slice(panel.indexOf(start), panel.indexOf(end, panel.indexOf(start)));

test('opening tools resets the exposed page and replaces phrase tile with input-method selection', () => {
  const open = between('private openTools(', '@Builder');
  assert.match(open, /this\.toolTab = 0; this\.toolPosition = 0/);
  assert.match(panel, /ime_switch'\), '切换输入法', \(\) => \{ this\.inputMethods\(\);/);
  assert.doesNotMatch(panel, /this\.menuTile\([^\n]+, '(常用语|常用符号|手写找字)'/);
  const shortcuts = between('toolbarShortcuts() {', 'private shortcutIcon(');
  assert.match(shortcuts, /ForEach\(\[0, 1, 2, 3\]/);
  assert.match(between('private shortcutIcon(', 'private shortcutLabel('), /case 'inputMethods': return \$r\('app.media.ime_switch'\)/);
});

test('translation controls expose only target language and explicit send', () => {
  const source = fs.readFileSync(new URL('../../harmony/entry/src/main/ets/components/ime/panels/AssistantPanel.ets', import.meta.url), 'utf8');
  const section = (from, to) => {
    const start = source.indexOf(from), end = source.indexOf(to, start);
    assert.ok(start >= 0 && end > start, from);
    return source.slice(start, end);
  };
  const menu = section('@Builder selectorMenu()', '@Builder sendArrowButton()');
  assert.match(menu, /selected\(code === this\.studio\.target\)/);
  assert.match(menu, /onChange\(\(\) => this\.selectLanguage\(code\)\)/);
  assert.doesNotMatch(menu, /studio\.source|actorTranslationLanguage\(true\)/);
  const arrow = section('@Builder sendArrowButton()', 'private sendEnabled()');
  assert.match(arrow, /enabled\(this\.sendEnabled\(\)\)/);
  assert.match(arrow, /onClick\(\(\) => this\.sendAction\(\)\)/);
  const methods = section('private selectLanguage(', '@Builder closeButton()') + section('private sendEnabled()', '@Builder private draftEditor()');
  const calls = [], exports = {};
  vm.runInNewContext(ts.transpileModule(`export class Card { ${methods} }`, {
    compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2022 },
  }).outputText, { exports, session: {
    setTranslationLanguage: code => calls.push(code), actorTranslationCommit: () => calls.push('send'),
  } });
  const card = Object.assign(new exports.Card(), { polish: false, studio: { raw: '原文', preview: '' } });
  card.selectLanguage('en');
  assert.equal(card.sendEnabled(), false);
  card.sendAction();
  card.studio.preview = 'Translation';
  assert.equal(card.sendEnabled(), true);
  assert.deepEqual(calls, ['en']);
  card.sendAction();
  assert.deepEqual(calls, ['en', 'send']);
});

test('content capsule is in native row flow and uses the existing leased clipboard writer', () => {
  const toolbar = between('keyboardToolbar() {', 'toolbarShortcuts() {');
  assert.match(toolbar, /clipboardSuggestions.length > 0 && this.fullAccess && this.editorVerified/);
  assert.match(toolbar, /!this.password && !this.privacyRestricted/);
  assert.match(toolbar, /kind === 'otp' \? this.clipboardSuggestions\[0\].label/);
  assert.match(toolbar, /textOverflow\(\{ overflow: TextOverflow.Ellipsis \}\)/);
  assert.match(toolbar, /inputSession.useClipboardSuggestion\(this.clipboardSuggestions\[0\].id\)/);
  assert.doesNotMatch(toolbar, /\.position\(/);
  const writer = session.slice(session.indexOf('useClipboardSuggestion(id: string)'), session.indexOf('toggleAccessibility(option: string)'));
  assert.match(writer, /grantValid\(grant\)/);
  assert.match(writer, /row.expiresAt <= Date.now\(\)/);
  assert.match(writer, /this.clearClipboardSuggestions\(\);\s*this.insertRestrictedClipboard\(text, grant\)/);
});

import test from 'node:test';
import assert from 'node:assert/strict';
import fs from 'node:fs';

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
  const translation = between('translationInput(){', 'handwritingInput(){');
  assert.match(translation, /actorTranslationLanguage\(false\)/);
  assert.doesNotMatch(translation, /actorTranslationLanguage\(true\)/);
  assert.match(translation, /Button\('发送'\).*enabled\(this.actorStudio.preview.length>0\)/);
  assert.match(translation, /actorTranslationCommit\(\)/);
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

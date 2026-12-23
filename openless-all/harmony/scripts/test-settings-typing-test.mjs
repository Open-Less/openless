import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { stripTypeScriptTypes } from 'node:module';

const root = new URL('../', import.meta.url);
const settingsPage = readFileSync(new URL('entry/src/main/ets/pages/SettingsPage.ets', root), 'utf8');
const component = readFileSync(
  new URL('entry/src/main/ets/components/settings/SettingsTypingTest.ets', root), 'utf8');

// --- 1. The entry exists and is independently reachable (keyboard settings
//        hub, not gated on the root settings search). -----------------------
assert.match(settingsPage, /import \{ SettingsTypingTest \} from '\.\.\/components\/settings\/SettingsTypingTest';/);
assert.match(settingsPage,
  /SettingsSection\(\{ title: '空白试打'[\s\S]*SettingsTypingTest\(\)\s*\}/,
  'blank typing test is mounted on the keyboard settings hub');
assert.match(settingsPage, /退出清空、不保存、不发送、不联网/,
  'limitations are stated next to the entry so it is easy to find and understand');

// Existing root search is untouched, so this remains an independent fallback.
assert.match(settingsPage, /\.id\('settings-search-input'\)/);
assert.match(settingsPage, /requestFocus\('settings-search-input'\)/);

// --- 2. Focus contract (actual focus target id). -----------------------------
for (const id of ['settings-typing-test-input', 'settings-typing-test-focus', 'settings-typing-test-clear']) {
  assert.ok(component.includes(`.id('${id}')`), `component declares id ${id}`);
}
assert.match(component, /\.focusable\(true\)/,
  'input is unconditionally focusable (not gated on search-open state)');
assert.match(component, /\.onFocus\(\(\) => \{ this\.focused = true; \}\)/,
  'focus state is tracked so the box visibly engages');
assert.match(component, /private requestKeyboardFocus\(\): void \{[\s\S]*?requestFocus\('settings-typing-test-input'\)/,
  'focus path requests the typing-test input id via the focus controller');
assert.match(component, /'聚焦试打'[\s\S]*?\.onClick\(\(\) => this\.requestKeyboardFocus\(\)\)/,
  'the labelled focus button drives the input to focus');
assert.match(component, /\.onClick\(\(\) => \{[\s\S]*?this\.requestKeyboardFocus\(\);[\s\S]*?\}\)/,
  'clearing refocuses the (now empty) box so the keyboard stays up');

// --- 3. Ephemeral / no-send contract, by source inspection. ------------------
assert.doesNotMatch(component, /import .*(Store|Api|preferences|pasteboard|Clipboard|http|fetch|XMLHttpRequest)/,
  'no persistence, network or clipboard imports');
const codeOnly = component.replace(/\/\*[\s\S]*?\*\//g, '').replace(/\/\/.*$/gm, '');
assert.doesNotMatch(codeOnly, /\b(Store\.|Api\.|\.put\(|\.flush\(|save\w*\(|send\w*\(|upload|pasteboard|getData|setData)\b/,
  'no save/send/upload/clipboard calls in code (doc comment excluded)');
assert.match(component, /@State private draft: string = '';/, 'draft is a single local state string');
assert.match(component, /aboutToDisappear\(\): void \{\s*this\.clearDraft\(\);\s*\}/,
  'leaving the page clears the draft');
assert.match(component, /private clearDraft\(\): void \{\s*this\.draft = '';/);
assert.match(component, /\.onSubmit\(\(\) => \{ this\.getUIContext\(\)\.getFocusController\(\)\.clearFocus\(\); \}\)/,
  'submit only dismisses focus, it never sends');
assert.match(component, /退出清空 · 不保存 · 不发送 · 不联网/,
  'the no-network ephemerality is labelled in the UI itself');

// --- 4. Actual behaviour: run the component's own lifecycle methods offline.
//        Strip decorators/types and stub only the UI context (focus
//        controller), exactly like the sibling settings contract tests do.
const { stripTypeScriptTypes: strip } = await import('node:module');
assert.ok(strip, 'node with TS stripping required');
// ArkTS `struct` is not erasable TS, so (like the sibling navigation
// contract) lift only the component's own lifecycle method bodies and run
// them verbatim against a stubbed UI context.
const methodRe = name => new RegExp(`  (?:private )?${name}\\(\\)(?:: void)? \\{[\\s\\S]*?\\n  \\}`);
const methods = ['aboutToDisappear', 'requestKeyboardFocus', 'clearDraft']
  .map(name => { const m = component.match(methodRe(name))?.[0]; assert.ok(m, `${name}() exists`); return m; })
  .join('\n');
const source = strip(`class SettingsTypingTest {
  draft = '';
  focused = false;
${methods}\n}`);
const focused = [];
const cleared = [];
const UIContext = {
  getFocusController: () => ({
    requestFocus: (id) => focused.push(id),
    clearFocus: () => cleared.push('clear'),
  }),
};
const Klass = Function('return ' + source)();
const view = new Klass();
const instance = Object.assign(view, { getUIContext: () => UIContext });

// Typing: draft holds local text and clearing (explicit button path) empties it.
instance.draft = '你好 keyboard';
assert.equal(instance.draft, '你好 keyboard');
instance.clearDraft();
assert.equal(instance.draft, '', 'clearDraft empties the draft');
assert.equal(instance.focused, false, 'clearDraft also drops focus state');

// Focus path: requestKeyboardFocus targets exactly the input id.
focused.length = 0;
instance.requestKeyboardFocus();
assert.deepEqual(focused, ['settings-typing-test-input'],
  'requestKeyboardFocus focuses the typing-test input id');
// Repeatable: focusing again after clearing keeps targeting the same id.
instance.clearDraft();
instance.requestKeyboardFocus();
assert.deepEqual(focused, ['settings-typing-test-input', 'settings-typing-test-input']);

// Exit contract: aboutToDisappear clears a non-empty draft.
instance.draft = 'ephemeral text';
instance.focused = true;
instance.aboutToDisappear();
assert.equal(instance.draft, '', 'exit (aboutToDisappear) clears the draft');
assert.equal(instance.focused, false, 'exit drops focus state');

console.log('Harmony settings blank typing test contract PASS');

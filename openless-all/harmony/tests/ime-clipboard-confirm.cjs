// Regression: clipboard single-delete and clear must confirm first, show no
// clipboard content, delete only the ask-time snapshot, and reject stale
// callbacks (cancel/dismiss, superseded request, editor switch, leaving the
// page, history change). Extracts the real removal methods from
// ImeClipboard.ets and runs them against synthetic state.
// Run: node tests/ime-clipboard-confirm.cjs
'use strict';
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const { stripTypeScriptTypes } = require('node:module');

const root = path.resolve(__dirname, '..');
const srcPath = path.join(root, 'entry/src/main/ets/components/ime/ImeClipboard.ets');
const src = fs.readFileSync(srcPath, 'utf8');

function between(text, start, end) {
  const from = text.indexOf(start);
  assert.ok(from >= 0, `marker not found: ${start}`);
  const to = text.indexOf(end, from + start.length);
  assert.ok(to > from, `end marker not found after: ${start}`);
  return text.slice(from, to);
}

// Static guards: entry points must route through the confirmation, and paste /
// permission code must stay untouched by deletion paths.
const methods = between(src, '  private confirmClipboardRemoval', '  private snippets()');
assert.ok(methods.includes('deleteClipboardItem'), 'confirm method must call delete');
assert.ok(methods.includes('clearClipboardHistory'), 'confirm method must call clear with snapshot');
assert.ok(methods.includes('pendingRemovalSeq'), 'confirm method must pin a pending token');
assert.ok(methods.includes('consumePendingRemoval'), 'confirm callback must consume/validate the token');
assert.ok(methods.includes('bindingVersion'), 'confirm method must pin editor/session binding');
assert.ok(methods.includes('clipboardHistoryEpoch'), 'confirm method must pin history epoch');
// Strict panel binding only: unbound (undefined) must never be let through
// to make a probe pass, at either the entry gate (this.panel !== '剪贴板')
// or the callback gate in consumePendingRemoval (this.panel === '剪贴板').
assert.ok(src.includes("this.panel === '剪贴板'"), 'confirm callback must require exactly the clipboard panel');
assert.ok(methods.includes("this.panel !== '剪贴板'"), 'entry gate must require exactly the clipboard panel');
assert.ok(!src.includes('panel === undefined'), 'undefined panel must not be allowed through');
assert.ok(!src.includes('panel !== undefined'), 'undefined panel must not be allowed through');
assert.ok(src.includes('!this.phrases'), 'phrases sub-tab must reject confirmation');
// Removed unused field must stay gone (name split so this file stays grep-clean).
const removedField = 'pendingRemoval' + 'Ids';
assert.ok(!src.includes(removedField), 'unused removal-ids field must be removed');
// Save-once: this component must issue exactly one delete-or-clear call per
// confirmed action and never save itself; InputSession performs the single
// saveClipboard() for that one call.
assert.equal((methods.match(/deleteClipboardItem/g) || []).length, 1, 'exactly one delete call site');
assert.equal((methods.match(/clearClipboardHistory/g) || []).length, 1, 'exactly one clear call site');
assert.ok(!src.includes('saveClipboard'), 'component must not save on top of session save');
assert.ok(src.includes('confirmClipboardRemoval(item.id)'), 'swipe delete must ask first');
assert.ok(!src.includes('session.deleteClipboardItem(item.id)'), 'direct delete must be gone');
assert.ok(src.includes('confirmClipboardRemoval()'), 'clear entry must ask first');
assert.ok(!src.includes('session.clearClipboardHistory()'), 'bare clear must not be called without snapshot');
assert.ok(src.includes('session.pasteClipboardItem(item.id)'), 'paste path must be preserved');
assert.ok(src.includes('authorizeClipboard'), 'permission request path must be preserved');

function createHarness(opts = {}) {
  const dialogs = [];
  const calls = [];
  let historyEpoch = 1;
  let editorEpoch = 7;
  const session = {
    clipboardHistoryEpoch: () => historyEpoch,
    bindingVersion: () => editorEpoch,
    deleteClipboardItem: (id) => calls.push(['delete', id]),
    clearClipboardHistory: (ids) => calls.push(['clear', Array.from(ids)]),
    setClipboardPanelVisible: () => {},
    cancelClipboardPreview: () => {},
  };
  const lifecycle = between(src, '  aboutToDisappear()', '  private snippets()');
  const probeCode = stripTypeScriptTypes(`
class Probe {
  panel: string = '剪贴板';
  phrases: boolean = false;
  granted: boolean = true;
  autoRead: boolean = true;
  entries: any[] = [];
  clipboardHistoryReady: boolean = true;
  frontendEpoch: number = 0;
  removalSeq: number = 0;
  pendingRemovalSeq: number = 0;
  _prompt: any = undefined;
  // The confirm UI is the component's own overlay, not a system dialog:
  // record every prompt it publishes so callbacks stay addressable after
  // the component settles and clears the visible prompt.
  get removalPrompt(): any { return this._prompt; }
  set removalPrompt(value: any) { this._prompt = value; if (value) dialogs.push(value); }
  status: string = '';
  preview: string = '';
  lease: number = 0;
  ${lifecycle}
  getUIContext(): any { return { showAlertDialog: (o: any) => dialogs.push(o) }; }
}
`);
  const probe = Function('session', 'dialogs', `${probeCode}; return new Probe();`)(session, dialogs);
  probe.entries = opts.entries || [{ id: 'a', text: '甲 secret' }, { id: 'b', text: '乙' }];
  // Fixture binds the real clipboard panel by default (Probe.panel above);
  // only an explicit opts.panel (incl. undefined) overrides it, for the
  // rejection cases that must prove an unbound/other panel never confirms.
  if ('panel' in opts) probe.panel = opts.panel;
  if ('phrases' in opts) probe.phrases = opts.phrases;
  if (opts.ready !== undefined) probe.clipboardHistoryReady = opts.ready;
  return { probe, dialogs, calls,
    bumpHistory: () => { historyEpoch++; },
    bumpEditor: () => { editorEpoch++; },
    confirm: () => dialogs.at(-1).secondaryButton.action(),
    cancel: () => dialogs.at(-1).primaryButton.action(),
    dismiss: () => dialogs.at(-1).cancel && dialogs.at(-1).cancel(),
  };
}

let passed = 0, failed = 0;
function check(name, fn) {
  try { fn(); passed++; console.log(`PASS ${name}`); }
  catch (e) { failed++; console.log(`FAIL ${name}: ${e.message}`); }
}

// 1. Single delete: asking deletes nothing; confirm deletes the pinned id only.
check('single-delete-confirm-only-pinned', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  assert.deepEqual(h.calls, []);
  h.confirm();
  assert.deepEqual(h.calls, [['delete', 'a']]);
});

// 2. Single delete cancel: deletes nothing, and a later confirm callback on
// the same (now-settled) dialog is rejected as expired.
check('single-delete-cancel-then-confirm-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.cancel();
  assert.deepEqual(h.calls, []);
  h.confirm();
  assert.deepEqual(h.calls, [], 'confirm after cancel must be rejected');
  assert.equal(h.probe.pendingRemovalSeq, 0);
});

// 3. Dismiss (autoCancel) likewise settles the token.
check('single-delete-dismiss-then-confirm-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.dismiss();
  assert.deepEqual(h.calls, []);
  h.confirm();
  assert.deepEqual(h.calls, [], 'confirm after dismiss must be rejected');
});

// 4. Clear: asking deletes nothing; cancel deletes nothing.
check('clear-asks-first-cancel-deletes-nothing', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval();
  assert.equal(h.dialogs.length, 1);
  assert.deepEqual(h.calls, []);
  h.cancel();
  assert.deepEqual(h.calls, []);
  h.confirm();
  assert.deepEqual(h.calls, [], 'confirm after cancel must be rejected');
});

// 5. Clear confirm deletes only the ask-time snapshot; rows added while the
// dialog shows are never cleared by this request.
check('clear-snapshot-excludes-new-rows', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval();
  h.probe.entries.push({ id: 'new', text: '新' });
  h.confirm();
  assert.deepEqual(h.calls, [['clear', ['a', 'b']]]);
});

// 6. Replacing the whole entries array after ask time must not leak into the
// pinned snapshot.
check('clear-snapshot-survives-entries-replacement', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval();
  h.probe.entries = [{ id: 'new', text: '新' }];
  h.confirm();
  assert.deepEqual(h.calls, [['clear', ['a', 'b']]]);
});

// 7. A superseded dialog's callback is rejected; the current one still works.
check('superseded-dialog-callback-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  const first = h.dialogs.at(-1);
  h.probe.confirmClipboardRemoval('b');
  first.secondaryButton.action();
  assert.deepEqual(h.calls, [], 'superseded dialog must not delete');
  h.dialogs.at(-1).secondaryButton.action();
  assert.deepEqual(h.calls, [['delete', 'b']]);
});

// 8. Expired token: clipboard-history generation change before the callback.
check('history-epoch-change-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.bumpHistory();
  h.confirm();
  assert.deepEqual(h.calls, []);
});

// 9. Editor/session switch before the callback (bindingVersion bump by
// attach/detach) rejects both single and clear confirmations.
check('editor-switch-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.bumpEditor();
  h.confirm();
  assert.deepEqual(h.calls, [], 'single delete after editor switch');
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval();
  h2.bumpEditor();
  h2.confirm();
  assert.deepEqual(h2.calls, [], 'clear after editor switch');
});

// 10. Leaving the page via the real aboutToDisappear invalidates pending.
check('leave-page-invalidates-pending', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.probe.aboutToDisappear();
  assert.equal(h.probe.pendingRemovalSeq, 0);
  h.confirm();
  assert.deepEqual(h.calls, []);
});

// 11. History becoming not-ready before the callback rejects the write.
check('history-not-ready-at-callback-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval();
  h.probe.clipboardHistoryReady = false;
  h.confirm();
  assert.deepEqual(h.calls, []);
});

// 12. Panel left (back '' or another panel) before the callback rejects;
// an unbound (undefined) panel also rejects — at ask time (in createHarness
// fixture opts) and if it becomes unbound before the callback.
check('panel-left-rejected', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.probe.panel = '';
  h.confirm();
  assert.deepEqual(h.calls, []);
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval('a');
  h2.probe.panel = '语音';
  h2.confirm();
  assert.deepEqual(h2.calls, []);
});

// 16. Undefined (unbound) panel: no dialog at ask time, and rejecting even
// if the panel becomes undefined before the callback fires.
check('undefined-panel-rejected', () => {
  const h = createHarness({ panel: undefined });
  h.probe.confirmClipboardRemoval('a');
  h.probe.confirmClipboardRemoval();
  assert.equal(h.dialogs.length, 0, 'unbound panel must not open the confirm dialog');
  assert.deepEqual(h.calls, []);
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval('a');
  h2.probe.panel = undefined;
  h2.confirm();
  assert.deepEqual(h2.calls, [], 'unbinding before callback must reject');
});

// 17. Switch to the phrases (常用语) sub-tab: rejected both at ask time
// (panel unchanged, phrases=true) and if switched to while dialog shows.
check('phrases-subtab-rejected', () => {
  const h = createHarness({ phrases: true });
  h.probe.confirmClipboardRemoval('a');
  h.probe.confirmClipboardRemoval();
  assert.equal(h.dialogs.length, 0, 'phrases sub-tab must not open the confirm dialog');
  assert.deepEqual(h.calls, []);
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval('a');
  h2.probe.phrases = true;
  h2.confirm();
  assert.deepEqual(h2.calls, [], 'switching to phrases before callback must reject');
});

// 18. Leaving the current page (panel back to '') before the callback:
// binding is invalidated — also the aboutToDisappear path (case 10) — so a
// user who left the clipboard page cannot delete via the stale dialog.
check('leave-current-page-invalidates-binding', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  h.probe.panel = '';
  h.confirm();
  assert.deepEqual(h.calls, [], 'confirm after leaving page must reject');
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval();
  h2.probe.aboutToDisappear();
  h2.confirm();
  assert.deepEqual(h2.calls, [], 'confirm after disappear must reject');
});

// 13. Double confirm executes once; a second callback is dead.
check('double-confirm-executes-once', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  const o = h.dialogs.at(-1);
  o.secondaryButton.action();
  o.secondaryButton.action();
  assert.deepEqual(h.calls, [['delete', 'a']]);
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval();
  h2.confirm();
  h2.confirm();
  assert.deepEqual(h2.calls, [['clear', ['a', 'b']]]);
});

// 14. Dialog shows no clipboard content and distinguishes single vs clear.
check('dialog-shows-no-clipboard-content', () => {
  const h = createHarness();
  h.probe.confirmClipboardRemoval('a');
  const o = h.dialogs.at(-1);
  assert.equal(o.title, '删除这条记录？');
  const text = JSON.stringify([o.title, o.message, o.primaryButton.value, o.secondaryButton.value]);
  assert.ok(!text.includes('secret'), 'dialog must not show item text');
  assert.ok(!text.includes('甲'), 'dialog must not show item text');
  const h2 = createHarness();
  h2.probe.confirmClipboardRemoval();
  assert.equal(h2.dialogs.at(-1).title, '清空全部记录？');
});

// 15. No dialog: not-ready history, wrong panel, empty targets.
check('no-dialog-when-gated-or-empty', () => {
  const h = createHarness({ ready: false });
  h.probe.confirmClipboardRemoval();
  h.probe.confirmClipboardRemoval('a');
  assert.equal(h.dialogs.length, 0);
  const h2 = createHarness({ panel: '常用语' });
  h2.probe.confirmClipboardRemoval('a');
  assert.equal(h2.dialogs.length, 0);
  const h3 = createHarness({ entries: [] });
  h3.probe.confirmClipboardRemoval();
  h3.probe.confirmClipboardRemoval('');
  assert.equal(h3.dialogs.length, 0);
  assert.deepEqual(h3.calls, []);
});

console.log(`\nIME clipboard confirm: ${passed} passed, ${failed} failed`);
process.exit(failed === 0 ? 0 : 1);

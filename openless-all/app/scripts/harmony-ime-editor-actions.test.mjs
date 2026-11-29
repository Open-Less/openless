#!/usr/bin/env node
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';

const session = readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/InputSession.ets', import.meta.url), 'utf8');
const panel = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url), 'utf8');

for (const method of ['moveCursor', 'selectByMovement', 'selectAll', 'copySelection', 'cutSelection', 'pasteSelection']) {
  assert.ok(session.includes(`  ${method}(`), `${method} is exposed by InputSession`);
}
assert.ok(session.includes('client.moveCursor(direction)'), 'cursor movement uses IMEKit client API');
assert.ok(session.includes('client.selectByMovement({ direction: direction })'), 'selection expansion uses IMEKit client API');
for (const action of ['0 as inputMethodEngine.ExtendAction', '4 as inputMethodEngine.ExtendAction', '3 as inputMethodEngine.ExtendAction', '5 as inputMethodEngine.ExtendAction']) {
  assert.ok(session.includes(`client.sendExtendAction(${action})`), `extend action ${action} is wired`);
}
assert.ok(session.includes('private editorCommand('), 'editor actions share the serialized owner queue');
assert.ok(session.includes('imeStorage.get<boolean>(\'editorVerified\')'), 'editor actions require verified owner');
assert.ok(session.includes("imeStorage.get<boolean>('pendingCommit')"), 'editor actions wait for pending commit recovery');
assert.ok(panel.includes("this.utility = 10"), 'edit panel has a real navigation entry');
assert.ok(panel.includes('editorPanel()'), 'edit panel is rendered');
for (const label of ['全选', '复制', '剪切', '粘贴']) {
  assert.ok(panel.includes(`Button('${label}')`), `${label} edit action is visible`);
}
assert.ok(panel.includes("['扩展←', 3], ['扩展→', 4]"), 'directional selection actions are visible');
assert.ok(panel.includes("this.fullAccess && this.connected && this.editorVerified"), 'clipboard editor actions remain FULL-gated');
assert.ok(session.includes("请先确认当前拼音编码，再开始语音"), 'voice refuses to erase uncommitted pinyin');
console.log('harmony-ime-editor-actions: OK');

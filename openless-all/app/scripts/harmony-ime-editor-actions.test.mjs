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
const tools = readFileSync(new URL('../../harmony/entry/src/main/ets/components/ime/ImeFunctionPanels.ets', import.meta.url), 'utf8');
assert.match(panel, /this.panel === '工具'\) \{\s*ImeFunctionPanels\(/);
assert.match(tools, /Text\('文本编辑'\)[\s\S]*?onClick\(\(\) => \{ this.panel = '文本编辑' \}\)/);
assert.match(tools, /this.panel === '文本编辑'\) \{\s*this.editorPanel\(\)/);
const editor = tools.slice(tools.indexOf('@Builder editorPanel()'), tools.indexOf('@Builder toolPage('));
for (const [label, full, command] of [['全选',false,'selectAll()'],['复制',true,'copySelection()'],
  ['剪切',true,'cutSelection()'],['粘贴',true,'pasteSelection()'],['左移',false,'moveCursor(3)'],
  ['右移',false,'moveCursor(4)'],['扩展←',false,'selectByMovement(3)'],['扩展→',false,'selectByMovement(4)']]) {
  assert.ok(editor.includes(`this.editKey('${label}', ${full}, () => session.${command})`), label);
}
assert.ok(tools.includes('.enabled(this.editAllowed(clipboard))'));
assert.ok(tools.includes('if (this.editAllowed(clipboard)) action()'));
assert.ok(tools.includes('(!clipboard || this.fullAccess)'));
assert.ok(editor.includes("this.panel = '工具'"));
assert.ok(session.includes("请先确认当前拼音编码，再开始语音"), 'voice refuses to erase uncommitted pinyin');
console.log('harmony-ime-editor-actions: OK');

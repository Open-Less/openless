import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { frontendPolicy } from './harmony-frontend-fixture.mjs';

const source = readFileSync(
  new URL('../../harmony/entry/src/main/ets/inputmethod/ClipboardHistory.ets', import.meta.url),
  'utf8',
);
const exports = {};
vm.runInNewContext(
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText,
  { exports, require: name => { assert.equal(name, './FrontendPolicy'); return frontendPolicy; } },
);
const history = new exports.ClipboardHistory();
history.add('第一条');
history.add('第一条');
assert.equal(history.list().length, 1, 'repeated paste must not duplicate a record');
const pinned = history.list()[0].id;
history.pin(pinned);
for (let i = 0; i < 40; i++) history.add('记录 ' + i);
assert.equal(history.list().length, 30);
assert.equal(history.list()[0].id, pinned, 'pinned entries survive recent-history eviction');
assert.equal(history.list()[0].pinned, true);
assert(history.list().some((row) => row.text === '记录 39'));
const copy = history.list();
copy[0].text = '外部修改';
assert.equal(history.get(pinned), '第一条', 'UI snapshots must not mutate persisted records');
const restored = new exports.ClipboardHistory();
restored.load(history.serialize());
assert.equal(restored.list().length, 30);
assert.equal(restored.get(pinned), '第一条');
assert.equal(restored.list()[0].pinned, true);
restored.remove(pinned);
assert.equal(restored.get(pinned), '');
restored.add('x'.repeat(16385));
assert.equal(restored.list().length, 29, 'oversized text is not silently truncated into history');
restored.load(
  '[null, {"id":"ok","text":"合法记录","pinned":true,"usedAt":1}, {"id":"ok","text":"重复标识","usedAt":2}]',
);
assert.equal(restored.list().length, 1);
assert.equal(restored.get('ok'), '合法记录');
restored.load('invalid');
assert.equal(restored.list().length, 0);
history.clear();
assert.equal(history.serialize(), '[]');
console.log(
  'Harmony clipboard history: deduplication, pinning, bounds, persistence, deletion and corrupt data passed',
);

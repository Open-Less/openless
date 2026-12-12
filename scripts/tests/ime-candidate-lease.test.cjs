const { test } = require('node:test');
const assert = require('node:assert/strict');
const { readFileSync } = require('node:fs');
const { runInNewContext } = require('node:vm');
const path = require('node:path');
const ts = require('../../openless-all/app/node_modules/typescript');
const source = readFileSync(path.resolve(__dirname,
  '../../openless-all/harmony/entry/src/main/ets/inputmethod/CandidateLease.ts'), 'utf8');
const exportsObj = {};
runInNewContext(ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS } }).outputText,
  { exports: exportsObj });
const { leaseRows, appendCloud } = exportsObj;

test('same label keeps separate native index and span tokens', () => {
  const a = { index: 0, text: '中', source: 'phrase', consumeStart: 0, consumeEnd: 4 };
  const native = leaseRows([a, { ...a, index: 1, consumeEnd: 2 }], '17', 3, 2);
  assert.equal(native.length, 2);
  assert.notEqual(native[0].index, native[1].index);
  assert.notEqual(native[0].consumeEnd, native[1].consumeEnd);
  a.consumeEnd = 1;
  assert.equal(native[0].consumeEnd, 4);
});

test('late duplicate cloud rows do not move or replace exposed tokens', () => {
  const native = leaseRows([{ index: 6, text: '中', source: 'phrase', consumeStart: 0, consumeEnd: 4 }], '17', 3, 2);
  const merged = appendCloud(native, ['中', '中国', '中国'], '17', 3, 2);
  assert.equal(merged[0], native[0]);
  assert.equal(native.length, 1);
  assert.equal(merged.length, 2);
  assert.equal(merged[1].index, -1);
  assert.equal(merged[1].revision, 3);
});

// Run production summary methods against the shipping catalog, without user data.
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const ts = require('typescript');
const read = name => fs.readFileSync(path.join(__dirname, '../entry/src/main/ets', name), 'utf8');
const data = read('data/ImeOptionalPacks.ets');
const view = read('components/library/MemorySections.ets');
function part(source, from, to) {
  const start = source.indexOf(from), end = source.indexOf(to, start);
  assert.ok(start >= 0 && end > start);
  return source.slice(start, end);
}
const source = part(data, 'export const OPTIONAL_PACK_GROUPS:', '/** Built-in available') +
  part(data, 'export function optionalPackCatalogTotal()', '\n}') + '\n}\n' +
  part(view, 'const OPT_META:', 'const OPT_MAX_BYTES:') +
  'export class Summary { ' + part(view, '  private optGroupMeta(', '  private optPackHint(') + '}';
const api = {};
new Function('exports', ts.transpileModule(source, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText)(api);
const page = new api.Summary();
assert.match(page.optLevel1Hint(), /3 个分类 · 16 个词包 · 可导入 1417 词/);
assert.match(page.optLevel1Hint(), /同步中/);
page.optLoaded = true;
page.optList = [{ id: 'medical', count: 11, enabled: true }, { id: 'law', count: 7, enabled: false }, { id: 'office', count: 0, enabled: true }];
assert.match(page.optLevel1Hint(), /3 个分类 · 16 个词包 · 可导入 1417 词 · 已装 2\/16 · 18 词 · 启用 11 词/);
assert.match(page.optGroupHint('行业专业'), /9 个词包 · 可导入 779 词 · 已装 2\/9（18 词） · 启用 11 词/);
assert.match(page.optGroupHint('文化兴趣'), /3 个词包 · 可导入 318 词 · 已装 0\/3（0 词） · 启用 0 词/);
assert.match(page.optGroupHint('生活出行'), /4 个词包 · 可导入 320 词/);
console.log('Catalog, installed and enabled counts verified');

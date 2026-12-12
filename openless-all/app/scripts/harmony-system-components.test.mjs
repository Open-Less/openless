import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const read = path => readFileSync(new URL(`../../harmony/entry/src/main/ets/${path}`, import.meta.url), 'utf8');
const kit = read('components/Kit.ets');
function component(name) {
  const start = kit.indexOf('export struct ' + name);
  const end = kit.indexOf('\n@Component', start);
  return kit.slice(start, end < 0 ? undefined : end);
}
function segment() {
  const text = component('Segmented');
  const controller = text.slice(0, text.indexOf('  build() {'))
    .replace('export struct', 'export class')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*|@(State|Prop)\s*/g, '') + '\n}';
  const exports = {};
  vm.runInNewContext(ts.transpileModule(controller, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports,
    SegmentButtonOptions: { tab: options => options },
    Palette: { text1: () => 'primary', text2: () => 'secondary', control: () => 'track', controlSelected: () => 'selected' },
    Type: { caption: 13 },
  });
  return new exports.Segmented();
}

test('native segmentation synchronizes initial/external state without writes and forwards click, keyboard or swipe selection', () => {
  const row = segment();
  const writes = [];
  row.items = ['全部', '有录音', '待处理']; row.selected = 2;
  row.onSelect = index => writes.push(index);
  row.aboutToAppear(); row.selectionChanged();
  assert.equal(JSON.stringify(row.indexes), '[2]');
  assert.equal(row.options.buttons.length, 3);
  assert.deepEqual(writes, []);
  row.indexes = [1]; row.selectionChanged();
  assert.deepEqual(writes, [1]);
  row.selected = 1; row.syncSelection(); row.selectionChanged();
  assert.deepEqual(writes, [1], 'parent acknowledgement must not echo a write');
  row.selected = 0; row.syncSelection(); row.selectionChanged();
  assert.deepEqual(writes, [1], 'restored routes/preferences are not user actions');
  for (const indexes of [[], [-1], [3], [0, 1]]) {
    row.indexes = indexes; row.selectionChanged();
  }
  assert.deepEqual(writes, [1], 'invalid and multi-select values cannot reach a single-choice owner');
  row.items = ['All', 'Recorded']; row.selected = 1; row.updateOptions(); row.selectionChanged();
  assert.equal(row.options.buttons[0].text, 'All');
  assert.equal(JSON.stringify(row.indexes), '[1]');
  assert.deepEqual(writes, [1], 'language/option refresh retains owner state without callbacks');
});

test('segmentation respects the SDK 2–5 item limit and retains all larger dynamic choices', () => {
  const source = component('Segmented');
  assert.match(source, /this\.items\.length >= 2 && this\.items\.length <= 5/);
  assert.match(source, /SegmentButton\(\{ options: this\.options, selectedIndexes: \$indexes \}\)/);
  assert.match(source, /Flex\(\{ wrap: FlexWrap\.Wrap/);
  assert.match(source, /ForEach\(this\.items/);
  assert.doesNotMatch(source, /enableStateAnimation|onItemClicked|trackWidth|thumbX|PanGesture/);
  for (const count of [2, 3, 4, 5]) {
    const row = segment();
    row.items = Array.from({ length: count }, (_, index) => `choice-${index}`);
    row.selected = count - 1; row.aboutToAppear();
    assert.equal(row.options.buttons.length, count);
    assert.equal(row.options.buttons.at(-1).text, `choice-${count - 1}`);
  }
  const row = segment(); row.items = ['one', 'two']; row.selected = 9; row.aboutToAppear();
  assert.equal(JSON.stringify(row.indexes), '[]');
});

test('shared and market searches delegate input, search glyph and clear handling to native Search', () => {
  const search = component('SearchField');
  const market = read('components/library/MarketSearchBar.ets');
  for (const source of [search, market]) {
    assert.match(source, /Search\(\{/);
    assert.match(source, /cancelButton\(\{ style: CancelButtonStyle\.INPUT \}\)/);
    assert.match(source, /onChange\(\(text: string\) => this\.onInput\(text\)\)/);
    assert.doesNotMatch(source, /TextInput\(|market_search|onInput\(''\)/);
  }
  assert.match(component('PinnedSearchBar'), /SearchField\(\{/);
  assert.match(market, /onFocus\(\(\) => this\.onExpand\(\)\)/);
  assert.match(market, /if \(this\.expanded\)/, 'closing the search remains independent of native clear');
});

test('shared settings rows delegate activation and disabled state to native Buttons', () => {
  const rows = read('components/settings/SettingsRows.ets');
  const nav = read('components/settings/SettingsControls.ets');
  assert.equal((rows.match(/Button\(\{ type: ButtonType\.Normal \}\)/g) || []).length, 4);
  assert.equal((rows.match(/\.enabled\(this\.usable\)/g) || []).length, 2);
  assert.doesNotMatch(rows, /activateOnKey|\.focusable\(true\)|barWidth|Stack\(\{ alignContent: Alignment\.Start/);
  assert.match(rows, /Progress\(\{ value: Math\.min\(1, Math\.max\(0, this\.level\)\), total: 1, type: ProgressType\.Linear \}\)/);
  assert.match(nav, /List\(\)[\s\S]*ListItem\(\)/);
  const row = component('RowItem');
  assert.match(row, /Button\(\{ type: ButtonType\.Normal \}\)/);
  assert.match(row, /stopButtonKeyBubbling\(event\)/);
  assert.doesNotMatch(row, /PressFeedback|activateOnKey|onTouch/);
});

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
  assert.match(source, /SegmentButton\(\{ options: this\.options, selectedIndexes: \$indexes, maxFontScale: 2 \}\)/);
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

test('bottom searches use a linked native editor and one independent clear target', () => {
  const search = component('SearchField');
  const market = read('components/library/MarketSearchBar.ets');
  assert.match(search, /cancelButton\(\{ style: CancelButtonStyle\.INPUT/);
  assert.match(component('PinnedSearchBar'), /SearchField\(\{/);
  assert.match(market, /@Link value: string/);
  assert.match(market, /Search\(\{ value: \$\$this\.value, placeholder: this\.placeholder, controller: this\.controller \}\)/);
  assert.match(market, /CancelButtonStyle\.INVISIBLE/);
  assert.match(market, /enableKeyboardOnFocus\(true\)/);
  assert.match(market, /onFocus\(\(\) => \{\s*this\.getUIContext\(\)\.animateTo\([\s\S]*?duration: this\.reduceMotion \? 0 : 180[\s\S]*?this\.onExpand\(\)/);
  assert.match(market, /this\.controller\.stopEditing\(\);\s*this\.getUIContext\(\)\.animateTo\([\s\S]*?this\.onClose\(\)/);
  assert.match(market, /onChange\(\(text: string\) => this\.onInput\(text\)\)/);
  assert.match(market, /onSubmit\(\(\) => this\.controller\.stopEditing\(\)\)/);
  assert.match(market, /if \(this\.expanded \|\| this\.value\.length > 0\) \{\s*Button\(/);
  assert.match(market, /onClick\(\(\) => \{\s*this\.controller\.stopEditing\(\);\s*this\.getUIContext\(\)\.animateTo\([\s\S]*?this\.onClose\(\)/);
});

test('native searches preserve aligned text and a full-size sibling clear button', () => {
  for (const source of [component('SearchField'), read('components/library/MarketSearchBar.ets')]) {
    assert.match(source, /\.height\(48\)/);
    assert.match(source, /\.borderRadius\(24\)/);
    assert.match(source, /\.textFont\(\{ size: Type\.body \}\)\.placeholderFont\(\{ size: Type\.body \}\)/);
    assert.match(source, /placeholderColor\(Palette\.text2\(\)\)/);
    assert.match(source, /searchIcon\(\{ (?:color: Palette\.text2\(\), size: 20|size: 20, color: Palette\.text2\(\)) \}\)/);
  }
  const market = read('components/library/MarketSearchBar.ets');
  assert.match(market, /id\(this\.inputId\)\.layoutWeight\(1\)/);
  assert.match(market, /width\(48\)\.height\(48\)\.flexShrink\(0\)/);
});

test('all keyboard settings switches let native Toggle dispatch once and roll back a failed save', async () => {
  const settings = read('components/settings/ImeSettings.ets');
  const source = read('components/settings/ImeSettingSwitch.ets');
  assert.doesNotMatch(settings, /\bSettingSwitch\(|Toggle\(/);
  assert.equal([...settings.matchAll(/\bonToggle:/g)].length, [...settings.matchAll(/\bImeSettingSwitch\(/g)].length);
  assert.match(source, /Toggle\(\{ type: ToggleType\.Switch, isOn: \$\$this\.displayed \}\)/);
  assert.match(source, /\.onChange\(\(value: boolean\) => \{ this\.change\(value\); \}\)/);
  assert.doesNotMatch(source, /Button\(|hitTestBehavior|focusable\(false\)/);
  const exports = {};
  const controller = source.slice(source.indexOf('export struct'), source.indexOf('  build()'))
    .replace('export struct', 'export class').replace(/@Watch\('[^']*'\)\s*|@(State|Prop)\s*/g, '') + '\n}';
  vm.runInNewContext(ts.transpileModule(controller, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports });
  const row = new exports.ImeSettingSwitch();
  row.aboutToAppear();
  assert.equal(row.displayed, false);
  let writes = 0;
  let acknowledge;
  row.onToggle = () => { writes++; return new Promise(resolve => { acknowledge = resolve; }); };
  row.displayed = true; // Simulate the native two-way binding before onChange.
  const request = row.change(true);
  await row.change(true);
  assert.equal(writes, 1);
  assert.equal(row.pending, true);
  acknowledge(false);
  await request;
  assert.equal(row.displayed, false);
  assert.equal(row.pending, false);
  row.onToggle = async () => { row.checked = true; row.syncChecked(); return true; };
  await row.change(true);
  assert.equal(row.displayed, true);
});

test('history selection uses native Checkbox without bubbling or duplicate owner writes', () => {
  const source = read('components/history/HistoryPreviewCard.ets');
  assert.match(source, /if \(this\.selecting\) \{\s*Checkbox\(\)/);
  assert.match(source, /\.select\(this\.selected\)/);
  assert.match(source, /\.enabled\(this\.usable\)/);
  assert.match(source, /\.onClick\(\(\) => \{\}\)/, 'the child consumes clicks without a second selection write');
  assert.match(source, /\.onKeyEvent\(stopButtonKeyBubbling\)/);
  const body = source.match(/\.onChange\(\(checked: boolean\) => \{([\s\S]*?)\}\)/)[1];
  const handler = new Function('checked', body);
  for (const selected of [false, true]) {
    for (const usable of [false, true]) {
      let calls = 0;
      const owner = { selected, usable, onSelect: () => calls++ };
      handler.call(owner, selected);
      assert.equal(calls, 0, 'synchronizing the native value must not write');
      handler.call(owner, !selected);
      assert.equal(calls, usable ? 1 : 0);
      assert.equal(owner.selected, selected, 'only the page owner changes selection');
    }
  }
});

test('dictionary native checkbox keeps the whole-row Button as the sole selection owner', () => {
  const page = read('pages/LibraryPages.ets');
  const row = page.slice(page.indexOf('  wordRow(entry:'), page.indexOf('  wideBody()', page.indexOf('  wordRow(entry:')));
  assert.match(row, /Checkbox\(\)\.select\(this\.selectedIds\.indexOf\(entry\.id\) >= 0\)/);
  assert.match(row, /shape\(CheckBoxShape\.CIRCLE\)/);
  assert.match(row, /hitTestBehavior\(HitTestMode\.None\)\.focusable\(false\)\.accessibilityLevel\('no'\)/);
  assert.match(row, /accessibilitySelected\(this\.selecting && this\.selectedIds\.indexOf\(entry\.id\) >= 0\)/);
  assert.equal((row.match(/this\.selectEntry\(entry\.id\)/g) || []).length, 1);
});

test('shared settings rows delegate activation and disabled state to native Buttons', () => {
  const rows = read('components/settings/SettingsRows.ets');
  const nav = read('components/settings/SettingsControls.ets');
  assert.equal((rows.match(/Button\(\{ type: ButtonType\.Normal \}\)/g) || []).length, 4);
  assert.equal((rows.match(/\.enabled\(this\.usable\)/g) || []).length, 2);
  assert.doesNotMatch(rows, /activateOnKey|\.focusable\(true\)|barWidth|Stack\(\{ alignContent: Alignment\.Start/);
  assert.match(rows, /Progress\(\{ value: Math\.min\(1, Math\.max\(0, this\.level\)\), total: 1, type: ProgressType\.Linear \}\)/);
  assert.match(nav, /ComposeListItem\(/);
  assert.match(nav, /Select\(this\.options\(\)\)/);
  const row = component('RowItem');
  assert.match(row, /Button\(\{ type: ButtonType\.Normal \}\)/);
  assert.match(row, /stopButtonKeyBubbling\(event\)/);
  assert.doesNotMatch(row, /PressFeedback|activateOnKey|onTouch/);
});

// ArkUI @Watch callbacks are synchronous. Exercise re-entrant @Link writes,
// rather than only calling the controller methods after a plain assignment.
function watchSelection(row) {
  let indexes = row.indexes;
  let depth = 0;
  Object.defineProperty(row, 'indexes', {
    get: () => indexes,
    set: value => {
      indexes = value;
      assert.ok(++depth < 8, 'restoring owner state must not loop');
      try { row.selectionChanged(); } finally { depth--; }
    },
  });
}

test('native @Link requests roll back on busy/rejection, await async ACK and never echo external state', async () => {
  const row = segment();
  row.items = ['Traditional', 'Multimodal']; row.selected = 0; row.aboutToAppear();
  watchSelection(row);
  const requests = [];
  row.onSelect = index => requests.push(index); // busy/failed owner does not commit
  row.indexes = [1];
  assert.deepEqual(requests, [1]);
  assert.equal(JSON.stringify(row.indexes), '[0]');
  row.indexes = [1];
  assert.deepEqual(requests, [1, 1], 'the same choice is retryable after a failure');
  assert.equal(JSON.stringify(row.indexes), '[0]');
  let acknowledge;
  const pending = new Promise(resolve => { acknowledge = resolve; });
  row.onSelect = index => {
    requests.push(index);
    void pending.then(() => { row.selected = index; row.syncSelection(); });
  };
  row.indexes = [1];
  assert.equal(JSON.stringify(row.indexes), '[0]', 'pending is not saved');
  acknowledge(); await pending; await Promise.resolve();
  assert.equal(JSON.stringify(row.indexes), '[1]');
  assert.deepEqual(requests, [1, 1, 1], 'ACK and its watcher must not emit another request');
  row.selected = 0; row.syncSelection();
  assert.deepEqual(requests, [1, 1, 1]);
  for (const invalid of [[], [-1], [2], [0, 1], [0.5], [NaN]]) {
    row.indexes = invalid;
    assert.equal(JSON.stringify(row.indexes), '[0]');
  }
  assert.deepEqual(requests, [1, 1, 1]);
  row.onSelect = () => { throw new Error('request failed'); };
  assert.throws(() => { row.indexes = [1]; }, /request failed/);
  assert.equal(JSON.stringify(row.indexes), '[0]', 'even a throwing request cannot stick the native selection');
});

test('native selection accepts synchronous owner updates once and preserves localized/large choices', () => {
  const row = segment(); row.items = ['A', 'B']; row.aboutToAppear(); watchSelection(row);
  const requests = [];
  row.onSelect = index => { requests.push(index); row.selected = index; row.syncSelection(); };
  row.indexes = [1];
  assert.deepEqual(requests, [1]);
  assert.equal(JSON.stringify(row.indexes), '[1]');
  row.items = ['甲', '乙']; row.updateOptions();
  assert.deepEqual(requests, [1]);
  assert.equal(row.options.buttons[1].text, '乙');
  row.items = Array.from({ length: 6 }, (_, i) => `a long wrapped choice ${i}`); row.updateOptions();
  row.selected = 5; row.syncSelection();
  assert.equal(JSON.stringify(row.indexes), '[5]');
  row.items = ['A', 'B']; row.selected = 0; row.updateOptions();
  assert.equal(JSON.stringify(row.indexes), '[0]');
  assert.deepEqual(requests, [1], '2–5/fallback transitions are external synchronization');
  assert.match(component('Segmented'), /Button\(\{ type: ButtonType\.Normal \}\)\s*\{\s*Text\(item\)/,
    'fallback must wrap Text, not truncate Button(label) to one line');
});

test('all switch input paths share one native Button, retain hints and cannot commit ahead of the owner', async () => {
  const source = component('SettingSwitch');
  const controller = source.slice(0, source.indexOf('  build() {'))
    .replace('export struct', 'export class')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*|@(State|Prop)\s*/g, '') + '\n}';
  const exports = {};
  vm.runInNewContext(ts.transpileModule(controller, { compilerOptions: {
    target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS,
  } }).outputText, { exports, I18n: { t: text => text } });
  const row = new exports.SettingSwitch();
  row.label = 'Voice'; row.hint = 'Local only';
  assert.equal(row.accessibilityLabel(), 'Voice，Local only');
  for (const consent of [false, true]) {
    row.requestOnly = consent; row.checked = false;
    const requests = [];
    row.onToggle = value => requests.push(value);
    row.requestChange(); row.requestChange();
    assert.deepEqual(requests, [true, true], 'a rejected/busy action remains retryable');
    assert.equal(row.checked, false, 'failure and consent cancellation cannot fake success');
    let acknowledge;
    const pending = new Promise(resolve => { acknowledge = resolve; });
    row.onToggle = value => { void pending.then(() => { row.checked = value; }); };
    row.requestChange();
    assert.equal(row.checked, false);
    acknowledge(); await pending; await Promise.resolve();
    assert.equal(row.checked, true);
    row.onToggle = value => requests.push(value);
    row.requestChange();
    assert.equal(row.checked, true, 'turning off also waits for the owner');
    assert.equal(requests.at(-1), false);
  }
  assert.equal((source.match(/\.onClick\(/g) || []).length, 1);
  assert.doesNotMatch(source, /\.onChange\(|activateOnKey|\.enabled\(false\)/);
  assert.match(source, /hitTestBehavior\(HitTestMode\.None\)/);
  assert.match(source, /focusable\(false\)/);
  assert.match(source, /accessibilityChecked\(this\.checked\)/);
  assert.match(source, /constraintSize\(\{ minHeight: Size\.touch \}\)/);
});

test('remaining L1 setting entries use native Button and grouped rows announce live values', () => {
  const entry = read('components/settings/SettingsEntryRow.ets');
  assert.match(entry, /Button\(\{ type: ButtonType\.Normal \}\)/);
  assert.match(entry, /stopButtonKeyBubbling\(event\)/);
  assert.doesNotMatch(entry, /PressFeedback|activateOnKey|onTouch|stateStyles/);
  const rows = read('components/settings/SettingsRows.ets');
  assert.match(rows, /accessibilityText\(this\.label \+ \(this\.value\.length/);
  assert.match(rows, /accessibilityText\(\[this\.title, this\.hint, this\.label\]/);
});

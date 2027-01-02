import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import { uiTestGlobals } from './harmony-ui-test-globals.mjs';
import ts from 'typescript';
const read = (file) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + file, import.meta.url), 'utf8');
const source = read('pages/LibraryPages.ets');
function harness(overrides = {}) {
  const start = source.indexOf('@Component\nexport struct StylePage');
  const head = source.slice(start, source.indexOf('  build()', start)).replace('export struct StylePage', 'export class StylePage');
  const clean = head.replace(/^@Component\n/gm, '').replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '').replace(/@State\s+/g, '') + '\n}';
  const calls = [];
  const backend = { packs: [
    { id: 'builtin.raw', name: '原文', kind: 'builtin', description: '保留原话', enabled: true, prompt: 'Real prompt', examples: [] },
    { id: 'custom', name: '商务', kind: 'custom', description: '工作表达', enabled: true, prompt: 'Business prompt',
      examples: [{ title: '问候', input: '你好呀', output: '您好' }] },
  ], active: 'builtin.raw' };
  const api = {
    stylePacks: async () => structuredClone(backend.packs),
    settings: async () => ({ preferences: { activeStylePackId: backend.active } }),
    activateStylePack: async (id) => { calls.push(['activate', id]); backend.active = id; },
    setStylePackEnabled: async (id, enabled) => { calls.push(['enabled', id, enabled]); backend.packs.find((p) => p.id === id).enabled = enabled; },
    resetBuiltinStylePack: async (id) => { calls.push(['reset', id]); backend.packs.find((p) => p.id === id).prompt = 'Restored'; },
    deleteStylePack: async (id) => { calls.push(['delete', id]); backend.packs = backend.packs.filter((p) => p.id !== id); },
    copyText: async (text) => calls.push(['copy', text]), ...overrides,
  };
  const exports = {};
  vm.runInNewContext(ts.transpileModule(clean, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports, ...uiTestGlobals, Api: api, Scroller: class {}, notify() {}, SHEET_CREATE: 'create', SHEET_DETAIL: 'detail', SHEET_EDIT: 'edit',
      SHEET_STYLE_CONTENT: 'style-content', Layout: { LG: 'lg', XL: 'xl' } });
  const page = new exports.StylePage(); page.viewActive = true;
  return { page, calls, backend };
}

test('Dock uses neutral HTML indicator with no thumb shadow, native pressed tint or opacity dimming', () => {
  const dock = read('components/ProductNavigation.ets');
  const item = dock.slice(dock.indexOf('  item('), dock.indexOf('export struct DockMoreMenu'));
  assert.match(item, /stateEffect\(false\)/);
  assert.match(item, /HoverEffect\.None/);
  assert.match(item, /\.onTouch\(\(event: TouchEvent\) => this\.press\.touch\(this\.getUIContext\(\), event, id, 0\.93\)\)/);
  assert.match(dock, /\.shadow\(dockShadow\(\)\)/);
  assert.doesNotMatch(item, /\.shadow\(|backgroundColor\(this\.primaryActive/);
  const kit = read('components/Kit.ets');
  const thumb = kit.slice(kit.indexOf('export struct SlidingSelection'), kit.indexOf('export struct CapsuleTrack'));
  assert.match(thumb, /c_dock_selection/);
  assert.match(thumb, /this\.accent \? \{ radius: 0, color: Color\.Transparent/);
  const readColors = (mode) => Object.fromEntries(JSON.parse(readFileSync(new URL('../../harmony/entry/src/main/resources/' + mode + '/element/color.json', import.meta.url), 'utf8')).color.map(({ name, value }) => [name, value]));
  assert.equal(readColors('base').c_dock_selection, '#24787880');
  assert.equal(readColors('dark').c_dock_selection, '#24FFFFFF');
});

test('installed style root follows final mobile row structure, toolbar and contextual edit controls', () => {
  const root = source.slice(source.indexOf('  stylesRoot()'), source.indexOf('  marketRoot()'));
  assert.match(root, /Text\('风格'\)\.fontSize\(Type\.pageTitle\)/);
  assert.match(root, /style-edit-mode/);
  assert.match(root, /style-import-open/);
  assert.doesNotMatch(root, /style-create-open|style-market-open|新建风格包|设置文字模型/, 'remove redundant footer options');
  assert.doesNotMatch(root, /this\.filterRow\(\)|this\.wideBody\(\)/, 'root is not the archived searchable two-pane list');
  const list = source.slice(source.indexOf('  localListBody()'), source.indexOf('  marketListBody()'));
  assert.match(list, /InstalledStyleCard\(/);
  assert.match(list, /editing: this\.stylesEditing, removable: pack\.kind !== 'builtin'/);
  assert.match(list, /\(pack: StylePack\) => pack\.id/);
  const card = read('components/library/InstalledStyleCard.ets');
  assert.match(card, /minHeight: 74/);
  assert.match(card, /width\(36\)\.height\(36\)/);
  assert.match(card, /\.width\(74\)\.height\(44\)/);
  assert.match(card, /this\.active \? '使用中' : '使用'/);
  assert.match(card, /maxLines\(1\)/);
  assert.match(card, /Text\('内置'\)/);
  assert.match(card, /onKeyEvent.*stopButtonKeyBubbling/);
  assert.doesNotMatch(card, /event\.stopPropagation/, 'ClickEvent has no stopPropagation on API 23');
});

test('style switching updates only from confirmed Core snapshots; failure never fakes selection', async () => {
  let finish;
  const h = harness({ activateStylePack: (id) => new Promise((resolve) => { finish = () => { h.backend.active = id; resolve(); }; }) });
  await h.page.reload();
  const switching = h.page.activate('custom');
  assert.equal(h.page.active, 'builtin.raw');
  assert.equal(h.page.busy, true);
  finish(); await switching;
  assert.equal(h.page.active, 'custom');
  assert.equal(h.page.packs.length, 2);
  const failed = harness({ activateStylePack: async () => { throw new Error('service refused'); } });
  await failed.page.reload(); await failed.page.activate('custom');
  assert.equal(failed.page.active, 'builtin.raw'); assert.equal(failed.page.busy, false);
  assert.match(failed.page.error, /service refused/);
});

test('disable, re-enable and builtin restore remain real backend actions; builtins cannot be removed', async () => {
  const h = harness(); await h.page.reload();
  h.page.selectedId = 'custom'; await h.page.setEnabled(false);
  assert.equal(h.page.detailEnabled(), false);
  await h.page.setEnabled(true); assert.equal(h.page.detailEnabled(), true);
  h.page.selectedId = 'builtin.raw'; await h.page.resetBuiltinSelected();
  assert.equal(h.page.detailPrompt(), 'Restored');
  await h.page.removeSelected(); assert.equal(h.calls.some(([action]) => action === 'delete'), false);
  assert.deepEqual(h.calls.slice(0, 3), [['enabled', 'custom', false], ['enabled', 'custom', true], ['reset', 'builtin.raw']]);
});

test('prompt/examples open the correct section, copy displayed real content and return to detail', async () => {
  const h = harness(); await h.page.reload(); h.page.selectedId = 'custom';
  h.page.openContent(1);
  assert.equal(h.page.sheetMode, 'style-content'); assert.equal(h.page.contentTab, 1);
  assert.match(h.page.examplesText(), /你好呀[\s\S]*您好/);
  await h.page.copyStyleContent(); assert.equal(h.calls.at(-1)[1], h.page.examplesText());
  h.page.contentTab = 0; await h.page.copyStyleContent(); assert.deepEqual(h.calls.at(-1), ['copy', 'Business prompt']);
  h.page.openSheet('detail'); assert.equal(h.page.selectedId, 'custom');
  const content = source.slice(source.indexOf('  styleContentBody()'), source.lastIndexOf('  sheetBody()'));
  assert.match(content, /返回详情/); assert.match(content, /\['语音提示词', '使用示例'\]/);
});

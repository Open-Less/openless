import assert from 'node:assert/strict';
import { readFileSync, readdirSync } from 'node:fs';
import { execFileSync } from 'node:child_process';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
const root = new URL('../../harmony/entry/src/main/ets/', import.meta.url);
const read = name => readFileSync(new URL(name, root), 'utf8');
function compile(source, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(source.replace(/^import.*\n/gm, ''), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return exports;
}
function method(source, name) {
  const match = new RegExp('(?:private )?(?:async )?' + name + '\\([^)]*\\)(?::[^\\{]+)?\\{').exec(source);
  assert.ok(match, name);
  let end = match.index + match[0].length, depth = 1;
  for (; depth; end++) { if (source[end] === '{') depth++; if (source[end] === '}') depth--; }
  return source.slice(match.index, end).replace(/^private /, '');
}

test('all literal icon IDs in production ETS resolve to real symbols, never fallback circles', () => {
  const { symbolOf } = compile(read('components/Icons.ets'), { $r: id => id });
  const ids = new Set(['chevron_right', 'edit', 'more']);
  function visit(dir) {
    for (const entry of readdirSync(dir, { withFileTypes: true })) {
      const url = new URL(entry.name + (entry.isDirectory() ? '/' : ''), dir);
      if (entry.isDirectory()) visit(url);
      else if (entry.name.endsWith('.ets') && entry.name !== 'Icons.ets') {
        const source = readFileSync(url, 'utf8');
        for (const match of source.matchAll(/(?:symbolOf\(|symbol:\s*)'([^']+)'/g)) ids.add(match[1]);
      }
    }
  }
  visit(root);
  for (const id of ids) assert.notEqual(symbolOf(id), 'sys.symbol.circle', id);
  assert.equal(symbolOf('chevron_right'), 'sys.symbol.chevron_right');
  assert.equal(symbolOf('edit'), 'sys.symbol.square_and_pencil');
  assert.equal(symbolOf('more'), 'sys.symbol.more_fill');
});

test('full-window canvas is outside inset foreground and survives secondary routes and returns', () => {
  const index = read('pages/Index.ets');
  const build = index.slice(index.indexOf('  build()'), index.indexOf('  @Builder\n  loading()'));
  assert.match(build, /Stack\(\)/);
  const gradient = build.indexOf('.linearGradient(');
  const foreground = build.indexOf('AppShell(');
  const insets = build.indexOf('.padding({ top:');
  assert.ok(gradient > 0 && gradient < foreground && foreground < insets, 'canvas is a separate, uninset layer behind all foreground states');
  assert.match(build.slice(0, gradient), /\.height\(LayoutPolicy\.matchParent\)\s*\.ignoreLayoutSafeArea\(\[LayoutSafeAreaType\.SYSTEM\], \[LayoutSafeAreaEdge\.TOP, LayoutSafeAreaEdge\.BOTTOM\]\)/);
  assert.match(build.slice(gradient, foreground), /\.hitTestBehavior\(HitTestMode\.None\)/);
  assert.doesNotMatch(index.slice(index.indexOf('  loading()')), /\.justifyContent\(FlexAlign\.Center\)[\s\S]*?\.backgroundColor\(Palette\.bg\(\)\)/);
  assert.ok(build.indexOf('.expandSafeArea(') > gradient);
  assert.match(build, /\.backgroundColor\(Palette\.bg\(\)\)/);
  assert.equal((build.match(/\.padding\(\{ top:/g) ?? []).length, 1);
  assert.doesNotMatch(build.slice(0, foreground), /this\.route|Nav\.isSecondary/);
  assert.doesNotMatch(read('components/AppShell.ets'), /\.linearGradient\(|\.backgroundColor\(Palette.bg\(\)\)/);
});

test('three light/dark SVG hero resources are reproducible vector-only art with complete keyboard', () => {
  execFileSync(process.execPath, [new URL('../../harmony/scripts/generate-home-illustrations.mjs', import.meta.url).pathname, '--check']);
  for (const mode of ['base', 'dark']) for (let i = 0; i < 3; i++) {
    const svg = readFileSync(new URL(`../../harmony/entry/src/main/resources/${mode}/media/home_hero_${i}.svg`, import.meta.url), 'utf8');
    assert.match(svg, /viewBox="0 0 320 210"/);
    assert.doesNotMatch(svg, /<image|<text|<foreignObject|href=|filter=/);
    if (i === 0) {
      assert.equal((svg.match(/data-key=/g) ?? []).length, 26);
      for (const letter of 'ABCDEFGHIJKLMNOPQRSTUVWXYZ') assert.ok(svg.includes(`data-key="${letter}"`));
    }
  }
  const home = read('pages/OverviewPage.ets');
  for (let i = 0; i < 3; i++) assert.ok(home.includes(`$r('app.media.home_hero_${i}')`));
  assert.doesNotMatch(home, /Q W E R T Y/);
});

test('audio discrete choices commit explicit selections and Core-confirmed state, including failures and busy guard', async () => {
  const source = read('pages/SettingsPage.ets');
  let calls = [], fail = false;
  const snapshot = { preferences: { confirmed: true }, revision: 12 };
  const original = {};
  const methods = ['selectAudioLeveler', 'writeAudioNumber', 'acceptSnapshot', 'reconcileFailure', 'refreshPreferences', 'refreshRouting', 'readThemeMode'];
  const { Page } = compile('export class Page { settingsGeneration=0; ' + methods.map(name => method(source, name)).join('\n') + '}', {
    THEME_IDS: ['system'], Api: {
      settings: async () => ({preferences:original,revision:7}), activeDictation: async () => ({}),
      saveAudioLeveler: async (...args) => { calls.push(args); if (fail) throw Error('denied'); return snapshot; },
      writeNumber: async (...args) => { calls.push(args); if (fail) throw Error('denied'); return snapshot; },
    }, notify() {},
  });
  for (const index of [0, 1, 2, 3]) {
    const page = new Page(); Object.assign(page, { busy: false, prefs: {}, settingsRevision: 7 });
    await page.selectAudioLeveler(index);
    assert.deepEqual(calls.at(-1), [index > 0, index === 1 ? 20 : index === 2 ? 35 : 50, 7]);
    assert.equal(page.prefs, snapshot.preferences); assert.equal(page.settingsRevision, 12); assert.equal(page.busy, false);
  }
  const page = new Page();
  Object.assign(page, { busy: false, prefs: original, settingsRevision: 7 }); fail = true;
  await page.writeAudioNumber('/audioDsp/gainDb', 8);
  assert.equal(page.prefs, original); assert.equal(page.settingsRevision, 7); assert.equal(page.busy, false);
  page.busy = true; const count = calls.length;
  await page.selectAudioLeveler(1); await page.writeAudioNumber('/audioDsp/gainDb', 8);
  assert.equal(calls.length, count);
  assert.match(source, /SettingsChoiceRow\(\{ title: '音量均衡', items: \['关闭', '轻度', '中等', '强'\]/);
  assert.match(source, /SettingsChoiceRow\(\{ title: '去混响'/);
  assert.match(source, /audioSlider\('增益', '\/audioDsp\/gainDb', this.prefs.audioDsp\?\.gainDb \?\? 0, -50, 50\)/);
  assert.match(source, /audioSlider\('VAD 阈值', '\/audioDsp\/vadThresholdDb', this.prefs.audioDsp\?\.vadThresholdDb \?\? -50, -100, 0\)/);
  assert.match(source, /mode === SliderChangeMode.End \|\| mode === SliderChangeMode.Click/);
  assert.doesNotMatch(source, /cycleAudioLeveler|点按切换：关闭/);
});

test('history, help and privacy consistently localize scoped E2EE text sync versus device-only audio', () => {
  const { I18n } = compile(read('common/I18n.ets'), { MODEL_COPY: [], AppStorage: { get: () => 'zh-CN' } });
  const keys = [...read('common/I18n.ets').matchAll(/zh: '([^']*历史文本[^']*)'/g)].map(match => match[1]);
  assert.equal(keys.length, 3);
  for (const key of keys) {
    assert.equal(I18n.t(key, 'zh-CN'), key);
    assert.match(I18n.t(key, 'en'), /end-to-end encrypted/);
    assert.match(I18n.t(key, 'en'), /(?:Audio recordings|Recordings) stay on this device/);
    assert.match(I18n.t(key, 'ja'), /エンドツーエンド暗号化/);
    assert.match(I18n.t(key, 'ja'), /この端末にのみ保存/);
  }
  const detail = read('components/history/HistoryDetail.ets');
  const settings = read('pages/SettingsPage.ets');
  assert.match(detail, /Text\(I18n.t\('历史文本/);
  assert.match(settings, /I18n.t\('历史文本/);
  assert.doesNotMatch(detail + settings, /记录与录音仅保存在本机|历史与录音只留在本机|登录后可手动上传和恢复云端快照/);
});

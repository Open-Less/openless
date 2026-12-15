// Run with node scripts/test-insight-intents.cjs [path to SDK typescript].
const assert = require('node:assert/strict');
const fs = require('node:fs');
const path = require('node:path');
const vm = require('node:vm');
const ts = require(process.argv[2] || 'typescript');
const main = path.resolve(__dirname, '../entry/src/main');
const intents = require(`${main}/resources/base/profile/insight_intent.json`).insightIntents;
const calls = [];
const modules = {
  '@kit.AbilityKit': { InsightIntentExecutor: class {} },
  '../common/Theme': {},
  '../common/Store': { Store: { put: (...args) => calls.push(args) } },
  '../data/Api': {
    Runtime: { ensureBackend() {} },
    Api: {
      settings: () => ({ revision: 8 }),
      stylePacks: () => [{ id: 'formal' }],
      translationConfig: () => ({ writable: true, revision: 9, catalog: [{ nativeName: 'English' }] }),
      ...Object.fromEntries(['writeBool', 'writePipelineMode', 'activateStylePack', 'setStylePackEnabled',
        'saveTranslationTarget'].map(name => [name, (...args) => calls.push([name, ...args])]))
    }
  }
};
function load(file) {
  const source = fs.readFileSync(path.join(main, file), 'utf8');
  const exports = {};
  const compilerOptions = { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 };
  vm.runInNewContext(ts.transpileModule(source, { compilerOptions }).outputText,
    { exports, require: id => modules[id] });
  return exports;
}
modules['../components/Nav'] = load('ets/components/Nav.ets');
const executor = new (load(intents[0].srcEntry).default)();
async function test() {
  const [open, update] = intents;
  assert.equal(update.srcEntry, open.srcEntry);
  assert.deepEqual(open.uiAbility.executeMode, ['foreground']);
  assert.deepEqual(update.uiAbility.executeMode, ['background', 'foreground']);
  const fg = executor.onExecuteInUIAbilityForegroundMode.bind(executor);
  const bg = executor.onExecuteInUIAbilityBackgroundMode.bind(executor);
  for (const route of ['settings', 'settings-keyboard', 'settings-ime-assist', 'settings-audio', 'style', 'credentials', 'history', undefined]) {
    assert.equal((await fg(open.intentName, { route })).code, 0);
    assert.deepEqual(calls.pop(), ['deepLinkRoute', !route || route === 'history' ? 'settings' : route]);
  }
  assert.notEqual((await bg(open.intentName, {})).code, 0);
  for (const run of [fg, bg]) {
    for (const [params, expected] of [
      [{ action: 'activate_style', id: 'formal' }, ['activateStylePack', 'formal']],
      [{ action: 'set_style_enabled', id: 'formal', enabled: false }, ['setStylePackEnabled', 'formal', false]],
      [{ action: 'set_pipeline', mode: 'traditional' }, ['writePipelineMode', 'traditional']],
      [{ action: 'set_bool', pointer: '/audioDsp/vadEnabled', value: true }, ['writeBool', '/audioDsp/vadEnabled', true, 8]],
      [{ action: 'set_translation_target', target: 'English' }, ['saveTranslationTarget', 'English', 9]]
    ]) {
      assert.equal((await run(update.intentName, params)).code, 0);
      assert.deepEqual(calls.pop(), expected);
    }
    for (const params of [{ action: 'delete' }, { action: 'activate_style', id: 'missing' },
      { action: 'set_style_enabled', id: 'formal', enabled: 'false' }, { action: 'set_pipeline', mode: 'unknown' },
      { action: 'set_bool', pointer: '/recordAudioForDebug', value: true },
      { action: 'set_bool', pointer: '/audioEnhancementEnabled', value: 1 },
      { action: 'set_translation_target', target: 'invalid' }]) {
      assert.notEqual((await run(update.intentName, params)).code, 0);
    }
    assert.deepEqual(calls, []);
  }
  console.log('Insight intent routing and configuration checks passed');
}
test().catch(error => { console.error(error); process.exitCode = 1; });

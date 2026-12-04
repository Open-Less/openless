import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import { test } from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';

const read = (name) => readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
const kit = read('components/Kit.ets');
const start = kit.indexOf('export class CardPressModifier');
const end = kit.indexOf('/** Section heading inside a card. */', start);
const exports = {};
vm.runInNewContext(ts.transpileModule(kit.slice(start, end), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports });

test('P0 MatePad runtime bridge: normal/pressed modifier must never call unimplemented animation()', () => {
  // Real failure: jscrash-openless.hm.com-20020429-20261204090312
  // arkComponent.js:4913 animation -> Kit.ets:44 applyNormalAttribute
  // -> ProductNavigation.ets:159 item -> first render -> process exit.
  const state = {};
  const calls = [];
  const native = {
    scale(value) { calls.push('scale'); state.scale = value; return this; },
    opacity(value) { calls.push('opacity'); state.opacity = value; return this; },
    animation() { assert.fail('Method not implemented. (real ArkComponent runtime stub)'); },
  };
  const modifier = new exports.CardPressModifier();
  assert.doesNotThrow(() => modifier.applyNormalAttribute(native));
  assert.equal(state.scale.x, 1); assert.equal(state.opacity, 1);
  assert.doesNotThrow(() => modifier.applyPressedAttribute(native));
  assert.equal(state.scale.x, 0.975); assert.equal(state.opacity, 0.92);
  modifier.applyNormalAttribute(native); // touch cancel / release restores appearance
  assert.equal(state.scale.x, 1); assert.equal(state.opacity, 1);
  assert.deepEqual(calls, ['scale', 'opacity', 'scale', 'opacity', 'scale', 'opacity']);
  assert.doesNotMatch(kit.slice(start, end), /\.animation\(|try\s*\{|catch\s*\(/,
    'remove the unsupported operation, do not catch/silence its runtime exception');
});

test('Dock HTML scale feedback never dims opacity or calls runtime animation', () => {
  const state = {};
  const native = { scale: (value) => { state.scale = value; }, opacity: (value) => { state.opacity = value; },
    animation() { throw new Error('Method not implemented.'); } };
  const modifier = new exports.CardPressModifier(1, false, 0.93, 0.90);
  modifier.applyPressedAttribute(native);
  assert.equal(state.scale.x, 0.93); assert.equal(state.scale.y, 0.90);
  assert.equal(state.opacity, 1, 'no pressed dark overlay from dimming');
  modifier.applyNormalAttribute(native);
  assert.equal(state.scale.x, 1); assert.equal(state.opacity, 1);
});

test('all card consumers share the corrected modifier; muted-card opacity survives press/cancel', () => {
  const state = {};
  // Individual attributes also work if the bridge does not return a chain object.
  const native = { scale: (value) => { state.scale = value; }, opacity: (value) => { state.opacity = value; },
    animation() { throw new Error('Method not implemented.'); } };
  const modifier = new exports.CardPressModifier(0.55);
  modifier.applyNormalAttribute(native); assert.equal(state.opacity, 0.55);
  modifier.applyPressedAttribute(native); assert.equal(state.opacity, 0.55 * 0.92);
  modifier.applyNormalAttribute(native); assert.equal(state.opacity, 0.55);
  for (const file of ['components/ProductNavigation.ets', 'pages/OverviewPage.ets',
    'pages/LibraryPages.ets', 'components/ConfirmDialog.ets', 'components/library/LibraryPresentation.ets']) {
    assert.match(read(file), /attributeModifier\(new CardPressModifier\(/, file);
  }
});

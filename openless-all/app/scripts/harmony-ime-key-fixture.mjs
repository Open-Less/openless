import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import { createRequire } from 'node:module';
const ts = createRequire(import.meta.url)('typescript');

const read = (relative) => readFileSync(new URL(relative, import.meta.url), 'utf8');
const transpile = (source) =>
  ts.transpileModule(source, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;

const key = read('../../harmony/entry/src/main/ets/components/ime/ImeKey.ets');
const security = {};
vm.runInNewContext(transpile(read('../../harmony/entry/src/main/ets/inputmethod/ImeSecurityPolicy.ets')), { exports: security });
const TouchType = { Down: 0, Up: 1, Move: 2, Cancel: 3 };
function event(type, id = 1, x = 20, y = 20, multi = false) {
  const point = { id, windowX: x, windowY: y };
  return { type, changedTouches: [point], stopPropagation() {},
    touches: multi ? [point, { ...point, id: 2 }] : type === TouchType.Up ? [] : [point] };
}

// Use the actual timer callbacks. No policy mock decides whether a touch commits.
function fixture(label = '空格', measured = true) {
  const effects = [];
  const timers = new Map();
  let sequence = 0;
  const session = { version: 1, bindingVersion: () => session.version };
  for (const method of ['startVoice', 'releaseVoiceHold', 'cancelVoiceHold', 'moveVoiceHold',
    'beginDeletePress', 'endDeletePress', 'backspace', 'actorMoveCursor', 'actorDeleteGesture']) {
    session[method] = (...args) => effects.push([method, ...args]);
  }
  const stateFlags = new Map([['connected', true], ['voicePhase', 'idle']]);
  const sandbox = { exports: {}, TouchType, session, stateFlags,
    imeStorage: { get: name => stateFlags.get(name), setOrCreate: (k, v) => stateFlags.set(k, v) },
    AccessibilityAction: { ACCESSIBILITY_CLICK: 1 },
    AccessibilityActionInterceptResult: { ACTION_INTERCEPT: 0, ACTION_CONTINUE: 1 },
    setTimeout(fn, delay) { timers.set(++sequence, { fn, delay }); return sequence; },
    clearTimeout(id) { timers.delete(id); } };
  const start = key.indexOf('private repeatDelete(');
  const end = key.indexOf('@Builder face()', start);
  assert.ok(start > 0 && end > start);
  const measure = key.slice(key.indexOf('private measure(area:'), key.indexOf('private regId('));
  const registry = key.match(/^const activeHoldCancels = .*$/m)[0];
  vm.runInNewContext(transpile(`${registry}\nexport class Key { ${measure} ${key.slice(start, end)} }`), sandbox);
  const makeCap = () => Object.assign(new sandbox.exports.Key(), {
    label, hold: label === '空格' ? 'voice' : '', delay: 350, deleteSteps: -1, pointer: -1,
    live: true, tapKey: () => effects.push(['tap']), cancelChoice() {}, hideModeOverlay() {},
  });
  const cap = makeCap();
  if (measured) cap.measure({ width: 80, height: 44, globalPosition: { x: 0, y: 0 } });
  const source = read('../../harmony/entry/src/main/ets/inputmethod/InputSession.ets');
  // Exercise the real synchronous admission path, stopping before microphone work.
  const voice = source.slice(source.indexOf('  beginVoiceHold('), source.indexOf('      await this.queue;', source.indexOf('  async startVoice(')));
  const gates = ['privacyRestricted', 'voiceAllowed', 'fullAccess', 'requireFullAccess'].map(name => {
    const method = source.match(new RegExp(`^  (?:private )?${name}\\([^\\n]+?(?:\\}$|\\n[\\s\\S]*?^  \\}$)`, 'm'));
    assert.ok(method, name);
    return method[0];
  }).join('\n');
  stateFlags.set('editorVerified', true);
  sandbox.ImeSecurityPolicy = security.ImeSecurityPolicy;
  sandbox.inputMethodEngine = { SecurityMode: { FULL: security.IME_SECURITY_FULL },
    getInputMethodAbility: () => ({ getSecurityMode: () => session.systemMode }) };
  vm.runInNewContext(transpile(`export class Voice { ${gates}\n${voice} } finally {} } }`), sandbox);
  Object.setPrototypeOf(session, sandbox.exports.Voice.prototype);
  Object.assign(session, { context: {}, client: {}, voiceGeneration: 0,
    systemMode: security.IME_SECURITY_FULL, securityMode: security.IME_SECURITY_FULL,
    voiceError: () => {}, startVoice(hold) {
      effects.push(['startVoice', hold]);
      return sandbox.exports.Voice.prototype.startVoice.call(this, hold);
    } });
  const state = source.slice(source.indexOf('  private deletePress:'), source.indexOf('  private reserveEdit('));
  vm.runInNewContext(transpile(`export class Press { ${state} }`), sandbox);
  const press = new sandbox.exports.Press();
  for (const method of ['beginDeletePress', 'endDeletePress', 'ownsDeletePress']) {
    session[method] = (...args) => {
      if (method !== 'ownsDeletePress') effects.push([method]);
      return press[method](...args);
    };
  }
  return { cap, makeCap, session, effects, timers, sandbox, press,
    fire() {
      assert.equal(timers.size, 1);
      const [[id, timer]] = timers;
      timers.delete(id);
      timer.fn();
      return timer.delay;
    } };
}

export { key, security, TouchType, event, fixture };

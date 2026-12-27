import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const source = readFileSync(
  new URL('../../harmony/entry/src/main/ets/inputmethod/OpenLessInputMethod.ets', import.meta.url),
  'utf8',
);
const compiled = ts.transpileModule(source.replace(/^import .*;\r?\n/gm, ''), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;
const deferred = () => {
  let resolve, reject;
  const promise = new Promise((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
};
const settle = async (predicate, message) => {
  for (let i = 0; i < 100; i++) {
    if (predicate()) return;
    await Promise.resolve();
  }
  assert.fail(message);
};
const pump = async () => {
  for (let i = 0; i < 40; i++) await Promise.resolve();
};
function host(failOff = []) {
  const unregister = [];
  const off = (type) => {
    unregister.push(type);
    if (failOff.includes(type)) throw new Error(`off failed: ${type}`);
  };
  const sessionState = { client: undefined, detaches: 0, voiceCancels: 0 };
  const values = new Map(),
    displays = new Set(),
    panels = [],
    requests = [];
  const layout = {
    owner: undefined,
    attaches: [],
    detaches: [],
    refreshes: [],
    attachWait: undefined,
    refreshWait: undefined,
    async attach(panel) {
      this.owner = panel;
      this.attaches.push(panel);
      await this.attachWait?.promise;
    },
    detach() {
      this.detaches.push(this.owner);
      this.owner = undefined;
    },
    async refresh() {
      this.refreshes.push(this.owner);
      await this.refreshWait?.promise;
    },
  };
  const panel = (name) => {
    const p = {
      name,
      shows: 0,
      hides: 0,
      uiCalls: 0,
      destroys: 0,
      uiWait: undefined,
      destroyWait: undefined,
      async show() {
        this.shows++;
      },
      async hide() {
        this.hides++;
      },
      async setUiContent() {
        this.uiCalls++;
        await this.uiWait?.promise;
      },
    };
    panels.push(p);
    return p;
  };
  const engine = {
    on() {},
    off,
    getSecurityMode() {
      return 0;
    },
    async createPanel() {
      const next = requests.shift();
      assert.ok(next, 'unexpected createPanel');
      return next;
    },
    async destroyPanel(p) {
      p.destroys++;
      await p.destroyWait?.promise;
    }
  };
  const exports = {};
  vm.runInNewContext(compiled, {
    exports,
    console,
    InputMethodExtensionAbility: class {
      context = { filesDir: '/test', cacheDir: '/cache', resourceManager: {} };
    },
    inputMethodEngine: {
      getInputMethodAbility: () => engine,
      getKeyboardDelegate: () => ({ on() {}, off }),
      PanelType: { SOFT_KEYBOARD: 0 },
      PanelFlag: { FLG_FIXED: 0 },
    },
    display: {
      on: (_type, callback) => displays.add(callback),
      off: (type, callback) => { off(type); displays.delete(callback); },
    },
    panelLayout: layout,
    imeStorage: { setOrCreate: (key, value) => values.set(key, value) },
    inputSession: {
      async refreshVisibleUxSettings() {
        sessionState.refreshStarted = true;
        await sessionState.settingsWait?.promise;
      },
      resumeActor() {},
      suspendActor() {},
      privacyChanged() {},
      setSecurityMode() {},
      detach() { sessionState.client = undefined; sessionState.detaches++; },
      cancelVoice() { sessionState.voiceCancels++; },
      attach(_context, _keyboard, client) { sessionState.client = client; },
    },
    prepareSharedOfflineModel: async () => {},
    initializeRime: async () => {},
    IME_SECURITY_UNKNOWN: -1,
  });
  const ability = () => {
    const a = new exports.default();
    a.onCreate();
    return a;
  };
  return { values, displays, panels, requests, layout, panel, ability, sessionState, unregister };
}

{
  const h = host();
  const a = h.ability();
  const p = h.panel('hidden during settings refresh');
  h.sessionState.settingsWait = deferred();
  h.requests.push(p);
  a.onShow();
  await settle(() => h.sessionState.refreshStarted, 'show must refresh visible settings');
  assert.equal(p.shows, 0);
  a.onHide();
  h.sessionState.settingsWait.resolve();
  await pump();
  assert.equal(p.shows, 0, 'late settings cannot reopen a hidden keyboard');
  a.onShow();
  await settle(() => p.shows === 1, 'a new show request still works');
  a.onDestroy();
}

{
  const h = host(['securityModeChange', 'textChange', 'inputStart', 'keyboardShow']);
  const a = h.ability();
  const p = h.panel('off errors');
  h.requests.push(p);
  a.onShow();
  await settle(() => p.shows === 1, 'panel must be active before testing destroy');
  a.onDestroy();
  await settle(() => p.destroys === 1, 'off errors must not prevent panel destruction');
  assert.deepEqual(h.unregister, ['securityModeChange', 'textChange', 'selectionChange',
    'inputStart', 'inputStop', 'keyboardShow', 'keyboardHide', 'change']);
  assert.equal(h.displays.size, 0);
}

{
  const h = host(),
    a = h.ability(),
    p = h.panel('normal');
  h.requests.push(p);
  a.onShow();
  await settle(() => p.shows === 1, 'normal keyboardShow must show once');
  a.onDisplayChange();
  await pump();
  assert.equal(p.shows, 1, 'rotation refresh must not force-show the keyboard');
  a.onHide();
  a.onDisplayChange();
  await pump();
  assert.equal(p.shows, 1, 'display changes while hidden cannot steal focus');
  assert.equal(a.visible, false);
  a.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    p = h.panel('late-create'),
    create = deferred();
  h.requests.push(create.promise);
  a.onShow();
  a.onDestroy();
  create.resolve(p);
  await pump();
  assert.equal(p.destroys, 1);
  assert.equal(p.uiCalls, 0);
  assert.equal(p.shows, 0);
  assert.equal(h.layout.attaches.length, 0, 'destroyed creation cannot attach');
}
{
  const h = host(),
    a = h.ability(),
    old = h.panel('old-attach'),
    gate = deferred();
  h.layout.attachWait = gate;
  h.requests.push(old);
  a.onShow();
  await settle(() => h.layout.attaches.length === 1, 'old attach must start');
  a.onDestroy();
  h.layout.attachWait = undefined;
  const b = h.ability(),
    current = h.panel('replacement');
  h.requests.push(current);
  b.onShow();
  await settle(() => current.shows === 1, 'replacement must be visible');
  const detachCount = h.layout.detaches.length;
  gate.resolve();
  await pump();
  assert.equal(old.uiCalls, 0, 'late attach cannot set UI on destroyed panel');
  assert.equal(old.destroys, 1, 'retiring a pending creation destroys its panel once');
  assert.equal(h.layout.owner, current);
  assert.equal(h.layout.detaches.length, detachCount);
  assert.equal(current.destroys, 0);
  b.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    old = h.panel('old-ui'),
    gate = deferred();
  old.uiWait = gate;
  h.requests.push(old);
  a.onShow();
  await settle(() => old.uiCalls === 1, 'old UI must be pending');
  a.onDestroy();
  const b = h.ability(),
    current = h.panel('new-ui');
  h.requests.push(current);
  b.onShow();
  await settle(() => current.shows === 1, 'replacement after UI wait must show');
  h.values.set('status', 'replacement status');
  const detaches = h.layout.detaches.length;
  gate.reject(Error('old UI rejected'));
  await pump();
  assert.equal(h.layout.owner, current, 'old failure cannot detach the replacement singleton');
  assert.equal(h.layout.detaches.length, detaches);
  assert.equal(old.destroys, 1);
  assert.equal(
    h.values.get('status'),
    'replacement status',
    'old rejection cannot publish a new failure',
  );
  assert.equal(current.shows, 1);
  b.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    old = h.panel('same-instance-old'),
    gate = deferred();
  h.requests.push(gate.promise);
  a.onShow();
  a.onDestroy();
  a.onCreate();
  const current = h.panel('same-instance-new');
  h.requests.push(current);
  a.onShow();
  await settle(() => current.shows === 1, 'same ability object must create a new generation');
  const ready = a.ready;
  gate.resolve(old);
  await pump();
  assert.equal(a.panel, current);
  assert.equal(a.ready, ready);
  assert.equal(old.uiCalls, 0);
  assert.equal(old.destroys, 1);
  assert.equal(old.shows, 0);
  assert.equal(current.shows, 1);
  a.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    gate = deferred();
  h.requests.push(gate.promise);
  a.onShow();
  a.onDestroy();
  a.onCreate();
  const current = h.panel('new-after-old-failure');
  h.requests.push(current);
  a.onShow();
  await settle(() => current.shows === 1, 'current generation must show before old create rejects');
  h.values.set('status', 'current status');
  const ready = a.ready;
  gate.reject(Error('old create failed'));
  await pump();
  assert.equal(a.ready, ready, 'old rejected ready cannot clear newer generation');
  assert.equal(h.values.get('status'), 'current status');
  a.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    p = h.panel('hide-during-refresh'),
    gate = deferred();
  h.layout.refreshWait = gate;
  h.requests.push(p);
  a.onShow();
  await settle(() => h.layout.refreshes.length === 1, 'show refresh must be pending');
  a.onHide();
  gate.resolve();
  await pump();
  assert.equal(p.shows, 0, 'hide revokes pending show');
  a.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    p = h.panel('show-hide-show'),
    gate = deferred();
  h.layout.refreshWait = gate;
  h.requests.push(p);
  a.onShow();
  await settle(() => h.layout.refreshes.length === 1, 'first show refresh must start');
  a.onHide();
  h.layout.refreshWait = undefined;
  a.onShow();
  await settle(() => p.shows === 1, 'new explicit show remains allowed');
  gate.resolve();
  await pump();
  assert.equal(p.shows, 1, 'old show cannot revive across hide/show epoch');
  a.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    old = h.panel('overlapped-old'),
    gate = deferred();
  old.uiWait = gate;
  h.requests.push(old);
  a.onShow();
  await settle(() => old.uiCalls === 1, 'old UI pending before replacement owner');
  const b = h.ability(),
    current = h.panel('overlapped-new');
  h.requests.push(current);
  b.onShow();
  await settle(() => current.shows === 1, 'new owner becomes current before old destroy callback');
  h.values.set('status', 'new owner status');
  const detachCount = h.layout.detaches.length;
  gate.reject(Error('old failure after new owner attached'));
  await pump();
  assert.equal(h.layout.owner, current);
  assert.equal(h.layout.detaches.length, detachCount);
  assert.equal(h.values.get('status'), 'new owner status');
  a.onDestroy();
  assert.equal(h.layout.owner, current, 'late old destroy cannot detach new singleton owner');
  b.onDestroy();
}
{
  // An old ability may still be active when the next one's native panel is
  // ready. Completion order must not make the older request the shared owner.
  const h = host(),
    a = h.ability(),
    old = h.panel('late-native-owner'),
    create = deferred();
  h.requests.push(create.promise);
  a.onShow();
  const b = h.ability(), current = h.panel('newer-native-owner');
  h.requests.push(current);
  b.onShow();
  await settle(() => current.shows === 1, 'newer native request must show first');
  create.resolve(old);
  await pump();
  assert.equal(h.layout.owner, current, 'late older native completion cannot reclaim layout');
  assert.equal(old.uiCalls, 0, 'superseded native creation cannot set UI');
  assert.equal(old.shows, 0);
  assert.equal(old.destroys, 1);
  a.onDestroy();
  assert.equal(h.layout.owner, current);
  b.onDestroy();
}
{
  const h = host(),
    a = h.ability(),
    create = deferred();
  h.requests.push(create.promise);
  a.onShow();
  create.reject(Error('current create failed'));
  await pump();
  assert.equal(h.values.get('status'), '键盘加载失败', 'genuine current failure remains visible');
  const p = h.panel('retry');
  h.requests.push(p);
  a.onShow();
  await settle(() => p.shows === 1, 'current creation failure can retry');
  a.onDestroy();
}
{
  // Retry within the same ability generation while native destruction of the
  // failed panel is still pending. Its rejection must not clear the new ready.
  const h = host(), a = h.ability(), old = h.panel('failed-ui'),
    ui = deferred(), destroyed = deferred();
  old.uiWait = ui;
  old.destroyWait = destroyed;
  h.requests.push(old);
  a.onShow();
  await settle(() => old.uiCalls === 1, 'old UI must start');
  ui.reject(Error('current UI failed'));
  await settle(() => old.destroys === 1, 'old native destruction must start');
  const current = h.panel('same-generation-retry');
  h.requests.push(current);
  a.onShow();
  await settle(() => current.shows === 1, 'retry can finish while destruction waits');
  const ready = a.ready;
  destroyed.resolve();
  await pump();
  assert.equal(a.ready, ready, 'late same-generation rejection cannot clear retry ready');
  assert.equal(a.panel, current);
  a.onDestroy();
}
{
  const h = host(), a = h.ability(), b = h.ability();
  const oldClient = { name: 'old-editor' }, currentClient = { name: 'new-editor' };
  a.onStart({}, oldClient);
  b.onStart({}, currentClient);
  a.onStop();
  a.onHide();
  a.onDestroy();
  assert.equal(h.sessionState.client, currentClient, 'old stop/destroy cannot detach the new editor');
  assert.equal(h.sessionState.detaches, 0);
  assert.equal(h.sessionState.voiceCancels, 0, 'old hide cannot cancel the new editor voice');
  b.onHide();
  assert.equal(h.sessionState.voiceCancels, 1, 'current hide still cancels voice');
  b.onStop();
  assert.equal(h.sessionState.client, undefined);
  assert.equal(h.sessionState.detaches, 1, 'current stop detaches its own editor');
  b.onDestroy();
  assert.equal(h.sessionState.detaches, 1, 'destroy after stop is idempotent');
  a.onStart({}, oldClient);
  assert.equal(h.sessionState.client, undefined, 'destroyed ability cannot reattach');
}
console.log(
  'Harmony IME panel lifecycle: creation order, input ownership, deferred UI, generation reuse, retry identity, show revocation and no rotation force-show passed',
);

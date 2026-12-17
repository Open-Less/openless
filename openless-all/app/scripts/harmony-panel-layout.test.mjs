import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';

const source = readFileSync(
  new URL('../../harmony/entry/src/main/ets/inputmethod/PanelLayout.ets', import.meta.url),
  'utf8',
);
const stripImports = (text) => text.replace(/\r\n/g, '\n').replace(/^import .*;\n/gm, '');
assert.equal(stripImports(source), stripImports(source.replace(/\r?\n/g, '\r\n')));
const metrics = readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/KeyboardMetrics.ts', import.meta.url), 'utf8');
const compiled = ts.transpileModule(metrics.replaceAll('export ', '') + '\n' + stripImports(source), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText;

const deferred = () => {
  let resolve;
  let reject;
  const promise = new Promise((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
};

const settlePending = async (predicate, message) => {
  for (let i = 0; i < 100; i++) {
    if (predicate()) return;
    await Promise.resolve();
  }
  assert.fail(message);
};

function makePanel(screen) {
  return {
    flag: 0,
    width: 0,
    height: 0,
    x: 0,
    y: 0,
    failFloating: false,
    resizes: 0,
    moves: 0,
    resizePending: false,
    movePending: false,
    deferredResize: null,
    deferredMove: null,
    deferNextResize() {
      const d = deferred();
      this.deferredResize = d;
      return d;
    },
    deferNextMove() {
      const d = deferred();
      this.deferredMove = d;
      return d;
    },
    changeFlag(flag) {
      if (flag === 1 && this.failFloating) throw Error('unsupported');
      this.flag = flag;
    },
    async resize(width, height) {
      this.resizes++;
      if (this.deferredResize) {
        const current = this.deferredResize;
        this.deferredResize = null;
        this.resizePending = true;
        try {
          await current.promise;
        } finally {
          this.resizePending = false;
        }
      }
      assert.ok(width > 0 && width <= screen.width);
      assert.ok(height > 0 && height <= screen.height);
      const minimumFourRowVp = this.flag === 1 ? 171 : 165;
      assert.ok(
        height <= Math.max(screen.height * 0.7, minimumFourRowVp * screen.densityPixels) + 0.5,
        'preferred cap may only be exceeded to preserve the declared minimum four-row UI',
      );
      this.width = width;
      this.height = height;
    },
    async moveTo(x, y) {
      this.moves++;
      if (this.deferredMove) {
        const current = this.deferredMove;
        this.deferredMove = null;
        this.movePending = true;
        try {
          await current.promise;
        } finally {
          this.movePending = false;
        }
      }
      assert.equal(this.flag, 1);
      assert.ok(x >= 0 && x + this.width <= screen.width);
      assert.ok(y >= 0 && y + this.height <= screen.height);
      this.x = x;
      this.y = y;
    },
  };
}

async function host(saved = {}, deviceType = 'tablet', viewport = {}, initialContext = {}) {
  const state = new Map();
  const values = new Map(Object.entries(saved));
  const screen = { width: 1600, height: 2560, densityPixels: 2.25, ...viewport };
  const panel = makePanel(screen);
  const exports = {};
  vm.runInNewContext(compiled, {
    exports,
    console,
    inputMethodEngine: { PanelFlag: { FLG_FIXED: 0, FLG_FLOATING: 1 } },
    display: { getDefaultDisplaySync: () => screen },
    deviceInfo: { deviceType },
    imeStorage: { get: (key) => state.get(key), setOrCreate: (key, value) => state.set(key, value) },
    openImePreferences: async (context) => context.settings ?? ({
      get: async (key, fallback) => (values.has(key) ? values.get(key) : fallback),
      put: async (key, value) => values.set(key, value),
      flush: async () => {},
    }),
  });
  const layout = exports.panelLayout;
  await layout.attach(panel, {});
  return {
    layout,
    panel,
    screen,
    state,
    values,
    makePanel,
    resolveTypingLayout: exports.resolveTypingLayout,
    defaultPanelHeight: exports.defaultPanelHeight,
  };
}

const h = await host();
function adaptiveGeometry(h) {
  const size = h.state.get('keyHeight');
  const keyWidth = h.state.get('keyWidth');
  const split = h.state.get('keyboardLayout') === 'split';
  const gap = 5; // Match the shared Android keycap gutter, including standard.
  const width = h.state.get('keyboardWidth');
  assert.equal(width, (split ? 12 : 10) * keyWidth + (split ? 10 : 9) * gap);
  const expectedWidth =
    h.state.get('keyboardLayout') === 'onehand'
      ? Math.min(420, (h.panel.width / h.screen.densityPixels) * 0.72)
      : h.panel.width / h.screen.densityPixels;
  assert.ok(
    Math.abs(width + 12 - expectedWidth) < 0.01,
    'keys must fill the selected layout width',
  );
  if (h.state.get('keyboardLayout') === 'floating') assert.ok(size <= keyWidth + 0.01);
  assert.ok(size >= 12);
  const digits = h.state.get('showNumberRow') ? 28 + 7 - 6 : 0;
  const fitted = 4 * (size - digits / 4) + digits + 21 + 72 +
    (h.state.get('keyboardLayout') === 'floating' ? 30 : 24);
  assert.ok(
    Math.abs(h.panel.height / h.screen.densityPixels - fitted) < 0.5,
    'panel height must follow the fitted rows rather than leaving an empty band',
  );
}
adaptiveGeometry(h);
assert.equal(h.defaultPanelHeight('tablet', 711, 1137), 269);
assert.equal(h.defaultPanelHeight('phone', 1600, 2560), 269);
assert.equal(h.defaultPanelHeight('unknown', 1600, 2560), 269);
assert.equal(h.defaultPanelHeight('unknown', 500, 900), 269);
const phone = await host({}, 'phone');
assert.equal(phone.state.get('keyboardPanelHeight'), 269);
phone.state.set('numberRowEnabled', false);
await phone.layout.refresh();
assert.equal(phone.state.get('keyHeight'), 44);
assert.equal(phone.state.get('showNumberRow'), false);
assert.ok(Math.abs(phone.panel.height / phone.screen.densityPixels - 293) < 0.5);
adaptiveGeometry(phone);
assert.equal(h.state.get('keyboardLayout'), 'standard');
assert.equal(
  h.state.get('showNumberRow'),
  true,
  'portrait honors the enabled number row',
);
assert.equal(
  h.state.get('keyHeight') - 29 / 4,
  42,
  'digit row and safe inset are reserved exactly once',
);
const standardHeight = h.panel.height;
const initialResizes = h.panel.resizes;
await Promise.all([h.layout.refresh(), h.layout.refresh(), h.layout.refresh()]);
assert.equal(
  h.panel.resizes,
  initialResizes,
  'native resize notifications must not cause another resize',
);
h.layout.select('split');
await h.layout.queue;
assert.equal(h.state.get('keyboardLayout'), 'split');
assert.equal(h.values.get('mode'), 'split');
assert.equal(h.panel.height, standardHeight);
adaptiveGeometry(h);
h.layout.select('onehand');
await h.layout.queue;
assert.equal(h.state.get('keyboardLayout'), 'onehand');
assert.equal(h.panel.height, standardHeight);
assert.equal(h.panel.flag, 0);
assert.ok(h.state.get('keyboardWidth') < h.panel.width / h.screen.densityPixels - 12);
adaptiveGeometry(h);
const restoredOnehand = await host(Object.fromEntries(h.values));
assert.equal(restoredOnehand.state.get('keyboardLayout'), 'onehand');
adaptiveGeometry(restoredOnehand);
h.layout.select('floating');
await h.layout.queue;
assert.equal(h.panel.flag, 1);
assert.ok(h.panel.width < h.screen.width);
assert.equal(h.state.get('showNumberRow'), true);
adaptiveGeometry(h);
const originalWidth = h.panel.width;
h.layout.resize(0.1);
await h.layout.queue;
assert.ok(h.panel.width > originalWidth);
h.layout.beginMove();
h.layout.drag(-10000, 10000);
h.layout.endMove();
await h.layout.queue;
assert.equal(h.panel.x, 0);
assert.equal(h.panel.y + h.panel.height, h.screen.height);

const restored = await host(Object.fromEntries(h.values));
assert.equal(restored.panel.flag, 1);
assert.equal(restored.panel.width, h.panel.width);
assert.equal(restored.panel.x, h.panel.x);
assert.equal(restored.panel.y, h.panel.y);
adaptiveGeometry(restored);

Object.assign(h.screen, { width: 2560, height: 720 });
h.layout.select('standard');
await h.layout.queue;
adaptiveGeometry(h);
assert.equal(h.panel.flag, 0);
assert.equal(h.state.get('showNumberRow'), false);
assert.ok(h.state.get('keyHeight') * 4 + 21 + 72 <= h.panel.height / h.screen.densityPixels + 0.5);

const landscapeHeight = h.panel.height;
h.layout.select('split');
await h.layout.queue;
adaptiveGeometry(h);
assert.equal(h.panel.height, landscapeHeight);
h.layout.select('standard');
await h.layout.queue;

h.panel.failFloating = true;
h.layout.select('floating');
await h.layout.queue;
assert.equal(h.state.get('keyboardLayout'), 'standard');
assert.equal(h.values.get('mode'), 'standard');
assert.match(h.state.get('status'), /切换失败/);

const narrow = await host();
Object.assign(narrow.screen, { width: 720, height: 1600 });
await narrow.layout.refresh();
const narrowHeight = narrow.panel.height;
narrow.layout.select('split');
await narrow.layout.queue;
adaptiveGeometry(narrow);
assert.equal(narrow.panel.height, narrowHeight);

const invalid = await host({ mode: 'unknown', scale: Infinity, x: -20, y: 99 });
assert.equal(invalid.state.get('keyboardLayout'), 'standard');

// Existing mode/size/persistence behaviour is unchanged; the new cases below
// pin the task-36 lifecycle owners (voice geometry cache + stale panel writes).
{
  const voice = await host();
  const standardWidth = voice.panel.width;
  voice.layout.select('voice');
  await voice.layout.queue;
  assert.equal(voice.state.get('keyboardLayout'), 'voice');
  assert.equal(voice.panel.flag, 1);
  assert.ok(voice.panel.width < standardWidth);

  voice.layout.select('standard');
  await voice.layout.queue;
  assert.equal(voice.panel.flag, 0, 'voice -> standard returns to the fixed panel');
  assert.equal(voice.panel.width, standardWidth, 'voice -> standard restores the standard width');
  assert.equal(voice.state.get('keyboardLayout'), 'standard');
  adaptiveGeometry(voice);
}

{
  // A voice resize deferred across detach/attach must not move the old panel or
  // write keyboardLayout back over the freshly attached target.
  const h = await host({ mode: 'voice' });
  const oldPanel = h.panel;
  const finishResize = oldPanel.deferNextResize();
  h.layout.refresh();
  await settlePending(() => oldPanel.resizePending, 'deferred resize must be pending');
  const oldMoves = oldPanel.moves;

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  const attachedStatus = h.state.get('status');
  finishResize.resolve();
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(oldPanel.moves, oldMoves, 'a stale voice resize cannot move the detached panel');
  assert.equal(
    h.state.get('keyboardLayout'),
    attachedLayout,
    'a stale voice completion cannot overwrite the new layout',
  );
  assert.equal(h.state.get('status'), attachedStatus);
  assert.equal(newPanel.flag, 0);
  assert.equal(newPanel.width, h.screen.width);
}

{
  // A voice move deferred across detach/attach is the same stale owner: it may
  // finish its own call, but must not write keyboardLayout afterwards.
  const h = await host({ mode: 'voice' });
  const oldPanel = h.panel;
  const finishMove = oldPanel.deferNextMove();
  h.layout.refresh();
  await settlePending(() => oldPanel.movePending, 'deferred move must be pending');

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  finishMove.resolve();
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(
    h.state.get('keyboardLayout'),
    attachedLayout,
    'a stale voice move cannot overwrite the new layout',
  );
  assert.equal(newPanel.flag, 0);
}

{
  // Standard floating branch: the owner guard now sits before moveTo, so a
  // resize deferred across detach/attach cannot move the old panel.
  const h = await host();
  h.layout.select('floating');
  await h.layout.queue;
  h.screen.width += 1; // force a geometry change so the cached check does not skip
  const oldPanel = h.panel;
  const finishResize = oldPanel.deferNextResize();
  h.layout.refresh();
  await settlePending(() => oldPanel.resizePending, 'deferred resize must be pending');
  const oldMoves = oldPanel.moves;

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  finishResize.resolve();
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(
    oldPanel.moves,
    oldMoves,
    'stale standard resize cannot move the detached floating panel',
  );
  assert.equal(h.state.get('keyboardLayout'), attachedLayout);
}

{
  // A select() failure raised by the old panel after a new attach must not roll
  // the new panel back or overwrite its status.
  const h = await host();
  const oldPanel = h.panel;
  const finishResize = oldPanel.deferNextResize();
  h.layout.select('split');
  await settlePending(() => oldPanel.resizePending, 'deferred resize must be pending');

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  const attachedStatus = h.state.get('status');
  const attachedMode = h.values.get('mode');
  const newWidth = newPanel.width;
  finishResize.reject(new Error('old panel gone'));
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(
    h.state.get('keyboardLayout'),
    attachedLayout,
    'stale select failure cannot change the new layout',
  );
  assert.equal(
    h.state.get('status'),
    attachedStatus,
    'stale select failure cannot overwrite the new status',
  );
  assert.equal(h.values.get('mode'), attachedMode);
  assert.equal(newPanel.flag, 0);
  assert.equal(newPanel.width, newWidth);
}

{
  // A select queued behind an old resize, then detach/attach: the late select
  // captured the OLD panel at key time and must not be applied/saved onto the
  // replacement panel.
  const h = await host();
  h.screen.width += 1; // invalidate the cached standard geometry so refresh really resizes
  const oldPanel = h.panel;
  const finishResize = oldPanel.deferNextResize();
  h.layout.refresh();
  await settlePending(() => oldPanel.resizePending, 'deferred resize must be pending');
  h.layout.select('split'); // queued while the old panel is still the owner

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  const attachedStatus = h.state.get('status');
  const attachedWidth = newPanel.width;
  const attachedMode = h.values.get('mode');

  finishResize.resolve();
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(
    h.values.get('mode'),
    attachedMode,
    'a late select must not save split into the new extension',
  );
  assert.equal(
    h.state.get('keyboardLayout'),
    attachedLayout,
    'a late select must not apply to the new panel',
  );
  assert.equal(newPanel.flag, 0);
  assert.equal(newPanel.width, attachedWidth);
  assert.equal(h.state.get('status'), attachedStatus);
}

{
  // A refresh request whose old resize rejects after detach/attach must not
  // overwrite the new panel's status or geometry.
  const h = await host();
  h.screen.width += 1; // invalidate the cached standard geometry so refresh really resizes
  const oldPanel = h.panel;
  const finishResize = oldPanel.deferNextResize();
  h.layout.refresh();
  await settlePending(() => oldPanel.resizePending, 'deferred resize must be pending');

  h.layout.detach();
  h.values.set('mode', 'standard');
  const newPanel = h.makePanel(h.screen);
  await h.layout.attach(newPanel, {});
  const attachedLayout = h.state.get('keyboardLayout');
  const attachedStatus = h.state.get('status');
  const attachedWidth = newPanel.width;
  finishResize.reject(new Error('old panel gone'));
  await h.layout.queue.catch(() => {});
  for (let i = 0; i < 20; i++) await Promise.resolve();

  assert.equal(
    h.state.get('status'),
    attachedStatus,
    'a stale refresh rejection cannot overwrite the new status',
  );
  assert.equal(h.state.get('keyboardLayout'), attachedLayout);
  assert.equal(newPanel.width, attachedWidth);
}

{
  // Preference loading from an obsolete attach may not publish settings or
  // reapply its mode after another panel has already attached successfully.
  const h = await host();
  const mode = deferred();
  let reading = false;
  const staleSettings = {
    get: async (key, fallback) => {
      if (key === 'mode') { reading = true; return mode.promise; }
      return fallback;
    },
    put: async () => assert.fail('stale settings must not be saved'),
    flush: async () => {},
  };
  const stale = h.layout.attach(h.makePanel(h.screen), { settings: staleSettings });
  await settlePending(() => reading, 'old preferences must be pending');
  h.layout.detach();
  h.values.set('mode', 'onehand');
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const resizes = replacement.resizes;
  mode.resolve('floating');
  await stale;
  assert.equal(h.state.get('keyboardLayout'), 'onehand');
  assert.equal(replacement.resizes, resizes, 'stale preferences cannot reapply onto replacement');
  h.layout.select('standard');
  await h.layout.queue;
  assert.equal(h.values.get('mode'), 'standard', 'current preferences retain ownership');
}

{
  // The fallback from an old attach failure must not reset a replacement's
  // selected floating mode or call apply against that replacement.
  const h = await host();
  const old = h.makePanel(h.screen);
  const finish = old.deferNextResize();
  const attaching = h.layout.attach(old, {});
  await settlePending(() => old.resizePending, 'old attach resize must be pending');
  h.layout.detach();
  h.values.set('mode', 'floating');
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const resizes = replacement.resizes;
  finish.reject(new Error('old attach target destroyed'));
  await attaching;
  assert.equal(h.state.get('keyboardLayout'), 'floating');
  assert.equal(replacement.resizes, resizes, 'stale attach failure cannot reset replacement');
}

{
  // A save already writing its original preferences cannot pick up a new
  // settings object between awaits and finish the old write on the new owner.
  const h = await host();
  const write = deferred();
  const puts = [];
  const settings = {
    get: async (key, fallback) => fallback,
    put: async (key, value) => { puts.push([key, value]); await write.promise; },
    flush: async () => assert.fail('obsolete save cannot flush'),
  };
  await h.layout.attach(h.makePanel(h.screen), { settings });
  h.layout.select('split');
  await settlePending(() => puts.length === 1, 'old save must be pending');
  h.layout.detach();
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const saved = Object.fromEntries(h.values);
  write.resolve();
  await h.layout.queue;
  assert.equal(puts.length, 1, 'obsolete save stops after the already dispatched put');
  assert.deepEqual(Object.fromEntries(h.values), saved, 'old save cannot continue on new preferences');
}

{
  // A size control queued on a detached floating panel cannot resize/save the
  // replacement panel, even when the replacement also happens to be floating.
  const h = await host({ mode: 'floating' });
  h.screen.width += 1;
  const finish = h.panel.deferNextResize();
  h.layout.refresh();
  await settlePending(() => h.panel.resizePending, 'old refresh must be pending');
  h.layout.resize(0.1);
  h.layout.detach();
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const resizes = replacement.resizes;
  const savedScale = h.values.get('scale');
  finish.resolve();
  await h.layout.queue;
  assert.equal(replacement.resizes, resizes, 'stale size request cannot resize replacement');
  assert.equal(h.values.get('scale'), savedScale, 'stale size request cannot persist scale');
}

{
  // A size change already dispatched before detach may reject later; neither
  // that error nor its save continuation belongs to the replacement panel.
  const h = await host({ mode: 'floating' });
  const finish = h.panel.deferNextResize();
  h.layout.resize(0.1);
  await settlePending(() => h.panel.resizePending, 'old size change must be pending');
  h.layout.detach();
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const status = h.state.get('status');
  const saved = Object.fromEntries(h.values);
  finish.reject(new Error('old size target destroyed'));
  await h.layout.queue;
  assert.equal(h.state.get('status'), status, 'stale size error cannot overwrite current status');
  assert.deepEqual(Object.fromEntries(h.values), saved);
}

{
  // An in-flight drag can finish its original move, but cannot continue its
  // loop on a replacement panel or persist the old gesture's final position.
  const h = await host({ mode: 'floating' });
  const finish = h.panel.deferNextMove();
  h.layout.beginMove();
  h.layout.drag(-20, -20);
  await settlePending(() => h.panel.movePending, 'old drag must be pending');
  h.layout.drag(-100, -100);
  h.layout.endMove();
  h.layout.detach();
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const moves = replacement.moves;
  const saved = Object.fromEntries(h.values);
  finish.resolve();
  await h.layout.queue;
  assert.equal(replacement.moves, moves, 'stale drag cannot move replacement');
  assert.deepEqual(Object.fromEntries(h.values), saved, 'stale drag cannot save onto replacement');
}

{
  const compact = await host();
  compact.screen.height = 200 * compact.screen.densityPixels;
  await compact.layout.refresh();
  adaptiveGeometry(compact);
  assert.equal(compact.state.get('keyHeight'), 12);
  assert.ok(
    compact.panel.height <= compact.screen.height,
    'minimum four-row panel fits short display',
  );
  compact.layout.select('floating');
  await compact.layout.queue;
  adaptiveGeometry(compact);
  assert.equal(compact.state.get('keyHeight'), 12);
  assert.ok(Math.abs(compact.panel.height / compact.screen.densityPixels - 171) < 0.5);
  assert.ok(compact.panel.height <= compact.screen.height);
}

{
  const tablet = await host();
  const resolve = tablet.resolveTypingLayout;
  for (const [width, height, expected] of [
    [711, 1137, 'standard'],
    [1137, 711, 'split'],
    [900, 600, 'split'],
    [899, 600, 'standard'],
    [1000, 599, 'standard'],
    [800, 360, 'standard'],
    [1024, 1024, 'standard'],
    [0, 0, 'standard'],
    [Infinity, 700, 'standard'],
    [1000, NaN, 'standard'],
  ])
    assert.equal(resolve('standard', width, height), expected, `${width}x${height}`);
  for (const mode of ['split', 'floating', 'onehand', 'voice']) {
    assert.equal(resolve(mode, 1137, 711), mode, 'explicit modes are not overridden');
    assert.equal(resolve(mode, 711, 1137), mode);
  }
  const portraitHeight = tablet.panel.height;
  const savedMode = tablet.values.get('mode');
  tablet.screen.width = 2560;
  tablet.screen.height = 1600;
  await tablet.layout.refresh();
  assert.equal(
    tablet.state.get('keyboardLayout'),
    'split',
    'wide landscape tablet uses separated halves',
  );
  adaptiveGeometry(tablet);
  assert.equal(
    tablet.panel.height,
    portraitHeight,
    'automatic split does not alter typing row height',
  );
  assert.equal(
    tablet.values.get('mode'),
    savedMode,
    'automatic split is not persisted as a manual choice',
  );
  const resized = tablet.panel.resizes;
  await Promise.all([tablet.layout.refresh(), tablet.layout.refresh()]);
  assert.equal(tablet.panel.resizes, resized, 'automatic split geometry is cached');
  tablet.screen.width = 1600;
  tablet.screen.height = 2560;
  await tablet.layout.refresh();
  assert.equal(tablet.state.get('keyboardLayout'), 'standard', 'portrait returns to full keyboard');
  adaptiveGeometry(tablet);
  tablet.layout.select('split');
  await tablet.layout.queue;
  assert.equal(
    tablet.state.get('keyboardLayout'),
    'split',
    'explicit split preference remains supported',
  );
  assert.equal(tablet.values.get('mode'), 'split');
  tablet.layout.select('standard');
  await tablet.layout.queue;
  assert.equal(tablet.state.get('keyboardLayout'), 'standard');
  assert.equal(tablet.values.get('mode'), 'standard');
  tablet.screen.width = 2560;
  tablet.screen.height = 1600;
  await tablet.layout.refresh();
  assert.equal(tablet.state.get('keyboardLayout'), 'split');
  assert.equal(tablet.values.get('mode'), 'standard');
  tablet.layout.select('voice');
  await tablet.layout.queue;
  tablet.layout.select('standard');
  await tablet.layout.queue;
  assert.equal(
    tablet.state.get('keyboardLayout'),
    'split',
    'floating voice returns to adaptive landscape keyboard',
  );
  assert.equal(tablet.panel.flag, 0);
  adaptiveGeometry(tablet);
  tablet.layout.select('onehand');
  await tablet.layout.queue;
  assert.equal(
    tablet.state.get('keyboardLayout'),
    'onehand',
    'manual one-hand overrides automatic split',
  );
  adaptiveGeometry(tablet);
  tablet.layout.select('floating');
  await tablet.layout.queue;
  assert.equal(tablet.state.get('keyboardLayout'), 'floating');
  adaptiveGeometry(tablet);
}

// Android full-height contract: 54vp header + 18vp outer chrome + 21vp
// inter-row gaps, with all remaining height allocated to exactly four rows.
{
  const h = await host({ height: 300, height_customized: true }, 'phone');
  assert.equal(h.state.get('keyboardPanelHeight'), 300);
  assert.equal(h.state.get('keyboardPanelActualHeight'), 324);
  assert.equal(h.panel.height / h.screen.densityPixels, 324);
  h.layout.resizePanel(40);
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelHeight'), 340);
  assert.equal(h.state.get('keyboardPanelActualHeight'), 364);
  assert.equal(h.values.get('height'), 340);
  assert.equal(h.state.get('keyHeight'), (364 - 24 - 93) / 4);
  assert.ok(h.state.get('keyHeight') > 52, 'large height uses the full body instead of the old 52vp cap');
  adaptiveGeometry(h);
  const restored = await host(Object.fromEntries(h.values));
  assert.equal(restored.state.get('keyboardPanelHeight'), 340);
  assert.equal(restored.panel.height / restored.screen.densityPixels, 364);
  adaptiveGeometry(restored);
  h.layout.resizePanel(10000);
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelHeight'), 420);
  assert.equal(h.state.get('keyboardPanelActualHeight'), 444);
  assert.equal(h.values.get('height'), 420);
  adaptiveGeometry(h);
  h.layout.resizePanel(-10000);
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelHeight'), 220);
  assert.equal(h.state.get('keyboardPanelActualHeight'), 244);
  assert.equal(h.values.get('height'), 220);
  adaptiveGeometry(h);
  const snapshot = Object.fromEntries(h.values);
  const resizes = h.panel.resizes;
  h.layout.resizePanel(NaN);
  h.layout.resizePanel(Infinity);
  await h.layout.queue;
  assert.deepEqual(Object.fromEntries(h.values), snapshot);
  assert.equal(h.panel.resizes, resizes, 'non-finite deltas do not mutate height');
}
{
  for (const [saved, expected] of [[1, 220], [999, 420], [300, 300], [Infinity, 220], [NaN, 220]]) {
    const h = await host({ height: saved, height_customized: true });
    assert.equal(h.state.get('keyboardPanelHeight'), expected, `saved height ${saved}`);
    assert.equal(h.state.get('keyboardPanelActualHeight'), expected + 24);
    adaptiveGeometry(h);
  }
  const migrated = await host({ height: 300 });
  assert.equal(migrated.state.get('keyboardPanelHeight'), 269, 'legacy tablet default becomes compact');
  const explicit = await host({ height: 300, height_customized: true });
  assert.equal(explicit.state.get('keyboardPanelHeight'), 300, 'explicit tablet height remains 300');
}
{
  const h = await host({ height: 420 });
  h.screen.height = 320 * h.screen.densityPixels;
  await h.layout.refresh();
  assert.equal(h.state.get('keyboardPanelHeight'), 420, 'screen cap never rewrites requested height');
  assert.equal(h.state.get('keyboardPanelActualHeight'), 208, '65 percent safety cap remains effective');
  assert.equal(h.state.get('keyHeight'), (208 - 24 - 93) / 4);
  adaptiveGeometry(h);
  h.screen.height = 2560;
  await h.layout.refresh();
  assert.equal(h.state.get('keyboardPanelActualHeight'), 444, 'returning to a tall screen restores desired height');
  h.layout.select('split');
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelActualHeight'), 444);
  h.layout.select('onehand');
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelActualHeight'), 444);
  adaptiveGeometry(h);
}
{
  const h = await host({ height: 380 });
  h.layout.select('floating');
  await h.layout.queue;
  const before = h.panel.height;
  h.layout.resizePanel(20);
  await h.layout.queue;
  assert.equal(h.panel.height, before, 'fixed height control does not change floating scale');
  assert.equal(h.state.get('keyboardPanelHeight'), 380);
  h.layout.resize(0.1);
  await h.layout.queue;
  assert.ok(h.panel.height > before, 'existing floating scale control remains separate');
  adaptiveGeometry(h);
  h.layout.select('voice');
  await h.layout.queue;
  assert.ok(Math.abs(h.state.get('keyboardPanelActualHeight') - 148) < 0.5);
  h.layout.resizePanel(20);
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelHeight'), 380);
  h.layout.select('standard');
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelActualHeight'), 404, 'voice returns to the selected full keyboard height');
}
{
  // A queued height change retains the panel owner from key time.
  const h = await host();
  h.screen.width += 1;
  const old = h.panel;
  const finish = old.deferNextResize();
  h.layout.refresh();
  await settlePending(() => old.resizePending, 'old refresh must wait');
  h.layout.resizePanel(40);
  h.layout.detach();
  h.values.set('height', 360);
  h.values.set('height_customized', true);
  const replacement = h.makePanel(h.screen);
  await h.layout.attach(replacement, {});
  const resizes = replacement.resizes;
  const saved = Object.fromEntries(h.values);
  finish.resolve();
  await h.layout.queue;
  assert.equal(replacement.resizes, resizes, 'old queued height cannot resize replacement');
  assert.equal(h.state.get('keyboardPanelHeight'), 360);
  assert.deepEqual(Object.fromEntries(h.values), saved, 'old queued height cannot persist');
}
{
  // An already dispatched old height update may resolve/reject, but cannot
  // publish, save or report failure through the replacement owner's UI.
  for (const rejects of [false, true]) {
    const h = await host();
    const finish = h.panel.deferNextResize();
    h.layout.resizePanel(40);
    await settlePending(() => h.panel.resizePending, 'old height update must wait');
    h.layout.detach();
    h.values.set('height', 380);
    const replacement = h.makePanel(h.screen);
    await h.layout.attach(replacement, {});
    const state = Object.fromEntries(h.state);
    const saved = Object.fromEntries(h.values);
    const resizes = replacement.resizes;
    if (rejects) finish.reject(new Error('old height target destroyed')); else finish.resolve();
    await h.layout.queue;
    assert.deepEqual(Object.fromEntries(h.state), state);
    assert.deepEqual(Object.fromEntries(h.values), saved);
    assert.equal(replacement.resizes, resizes);
  }
}
{
  const h = await host();
  const finish = h.panel.deferNextResize();
  h.layout.resizePanel(40);
  await settlePending(() => h.panel.resizePending, 'current failing height update must wait');
  finish.reject(new Error('unsupported height'));
  await h.layout.queue;
  assert.equal(h.state.get('keyboardPanelHeight'), 269, 'current failure restores the working height');
  assert.ok(Math.abs(h.state.get('keyboardPanelActualHeight') - 314) < 0.5);
  assert.equal(h.values.get('height'), undefined, 'failed height is not persisted');
  assert.match(h.state.get('status'), /高度调整失败/);
  adaptiveGeometry(h);
}
{
  const h = await host({ height: 420 });
  h.screen.height = 132 * h.screen.densityPixels;
  await h.layout.refresh();
  assert.ok(h.panel.height <= h.screen.height, 'even sub-minimum displays cannot overflow the native screen');
  assert.equal(h.state.get('keyboardPanelHeight'), 420);
  assert.equal(h.state.get('keyboardPanelActualHeight'), 132);
  assert.equal(h.state.get('keyHeight'), 12, 'emergency minimum row fallback remains unchanged');
}

console.log(
  'Harmony panel layout: Android full header/height range, persistence, geometry, phone/tablet orientation, automatic split, voice roundtrip and owner guards passed',
);

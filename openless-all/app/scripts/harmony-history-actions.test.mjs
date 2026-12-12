// Execute actual history action methods and player lifecycle with delayed ports.
import assert from 'node:assert/strict';
import { readFileSync } from 'node:fs';
import vm from 'node:vm';
import ts from 'typescript';
import { navigationGlobals, uiTestGlobals } from './harmony-ui-test-globals.mjs';
const ets = (name) =>
  readFileSync(new URL('../../harmony/entry/src/main/ets/' + name, import.meta.url), 'utf8');
function load(source, globals) {
  const exports = {};
  const clean = source
    .replace(/^import[\s\S]*?from '[^']+';\n/gm, '')
    .replace(/^@Component\n/gm, '')
    .replace(/@(StorageLink|Watch)\('[^']*'\)\s*/g, '')
    .replace(/@(State|Prop)\s+/g, '')
    .replace('export struct HistoryPage', 'export class HistoryPage')
    .replace('export struct HistoryDetail', 'export class HistoryDetail');
  const result = ts.transpileModule(clean, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  });
  vm.runInNewContext(result.outputText, { exports, console, ...uiTestGlobals, ...globals });
  return exports;
}
const deferred = () => {
  let resolve, reject;
  const promise = new Promise((yes, no) => {
    resolve = yes;
    reject = no;
  });
  return { promise, resolve, reject };
};
const source = ets('pages/HistoryPage.ets');
const methods = source.slice(0, source.indexOf('  // ── Build')) + '\n}\n';
const A = { id: 'A', finalText: 'A final', rawTranscript: 'A raw' };
const B = { id: 'B', finalText: 'B final', rawTranscript: 'B raw' };
function history() {
  const deleted = [], clears = [], stored = new Map();
  const polish = [],
    reads = [],
    played = [],
    notices = [];
  const audio = {
    stops: 0,
    stop: async () => {
      audio.stops++;
    },
    play: async (...args) => {
      played.push(args);
      args.at(-1)(true);
    },
  };
  const Api = {
    deleteHistoryEntry: (id) => {
      const d = deferred();
      deleted.push({ ...d, id });
      return d.promise.then(result => result ?? { cleanupFailed: false });
    },
    clearHistory: () => {
      const d = deferred();
      clears.push(d);
      return d.promise;
    },
    repolish: (text, style) => {
      const d = deferred();
      polish.push({ ...d, text, style });
      return d.promise;
    },
    readRecording: (id) => {
      const d = deferred();
      reads.push({ ...d, id });
      return d.promise;
    },
  };
  const Store = { put: (key, value) => stored.set(key, value) };
  const { HistoryPage } = load(methods, {
    ...navigationGlobals(Store),
    AudioPlayback: class {
      constructor() {
        return audio;
      }
    },
    Api,
    ConfirmDialog: (props) => props,
    CustomDialogController: class {
      constructor(options) { this.props = options.builder; }
      open() { this.opened = true; }
      close() { this.opened = false; this.props.onGone(); }
    },
    DialogAlignment: { Center: 0 },
    AppStorage: { get: () => false },
    Store,
    Motion: { base: 340, quick: 160 },
    Curve: { Friction: 0, EaseIn: 0, EaseOut: 0, EaseInOut: 0 },
    notify: (text) => notices.push(text),
    clearTimeout,
    setTimeout,
  });
  const page = new HistoryPage();
  page.pageActive = true;
  page.entries = [A, B];
  Object.defineProperty(page, 'detailId', {
    get() { return this.presentedDetailId; },
    set(value) { this.presentedDetailId = value; },
  });
  page.detailId = 'A';
  const animations = [];
  page.getUIContext = () => ({
    getHostContext: () => ({ cacheDir: '/cache' }),
    animateTo: (options, change) => {
      animations.push({ options, change });
      change();
    },
  });
  page.flushDraft = () => {};
  page.cancelSearch = () => {};
  return {
    page,
    Api, deleted, clears, stored, animations,
    polish,
    reads,
    played,
    notices,
    audio,
    select: (id) => {
      page.detailId = id;
      page.onDetailChange();
    },
  };
}
{
  const h = history();
  const pending = h.page.repolish(A, { id: 'style-a', name: 'Style A' });
  h.select('B');
  const next = h.page.repolish(B, { id: 'style-b', name: 'Style B' });
  h.polish[0].resolve('late A output');
  await pending;
  assert.equal(h.page.repolished, '');
  assert.equal(h.page.repolishedStyle, 'Style B');
  assert.equal(h.page.busy, true, 'old finally must not enable a newer action');
  h.polish[1].resolve('B output');
  await next;
  assert.equal(h.page.repolished, 'B output');
  assert.equal(h.page.busy, false);
}
{
  const h = history();
  const pending = h.page.repolish(A, { id: 'style', name: 'Style' });
  h.select('B');
  h.polish[0].reject(new Error('late A failure'));
  await pending;
  assert.equal(h.page.detailError, '');
}
for (const action of ['select', 'leave']) {
  const h = history();
  const pending = h.page.togglePlayback(A);
  if (action === 'select') h.select('B');
  else h.page.aboutToDisappear();
  h.reads[0].resolve({ path: '/archive/old.wav', size: 46 });
  await pending;
  assert.equal(h.played.length, 0, action + ' must prevent delayed playback');
  assert.equal(h.page.playing, false);
}
{
  const h = history();
  const first = h.page.togglePlayback(A),
    second = h.page.togglePlayback(A);
  h.reads[0].resolve({ path: '/archive/first.wav', size: 46 });
  await first;
  assert.equal(h.played.length, 0, 'only the latest pending playback owns audio');
  h.reads[1].resolve({ path: '/archive/second.wav', size: 46 });
  await second;
  assert.equal(h.played.length, 1);
  assert.equal(h.page.playing, true);
  h.select('B');
  h.played[0].at(-1)(true);
  assert.equal(h.page.playing, false, 'old player callback cannot follow the selection');
}

// Destructive operations execute the actual page methods, not a parallel model.
{
  const h = history();
  h.page.requestDelete('A');
  h.page.dismissConfirm();
  await h.page.confirmDelete();
  assert.equal(h.deleted.length, 0, 'cancel must never reach Core');
  assert.equal(h.stored.get('overlayOpen'), false);
  h.page.requestDelete('A');
  h.page.onOverlayBack();
  await h.page.confirmDelete();
  assert.equal(h.deleted.length, 0, 'system back is cancellation too');
}
{
  const h = history();
  h.page.requestDelete('A');
  h.page.entries = [B];
  await h.page.confirmDelete();
  assert.equal(h.deleted.length, 0, 'stale confirmed target is rejected');
}
{
  const h = history();
  h.page.requestDelete('A');
  const pending = h.page.confirmDelete();
  await tick();
  await h.page.confirmDelete();
  assert.equal(h.deleted.length, 1, 'double confirmation cannot submit twice');
  assert.equal(h.deleted[0].id, 'A');
  assert.equal(h.page.entries.length, 2, 'no optimistic deletion');
  assert.equal(h.animations.length, 0, 'no animation before Core success');
  h.deleted[0].resolve();
  await pending; // Native row exit has no effect on business completion.
  assert.equal(h.animations.length, 0);
  assert.deepEqual(Array.from(h.page.entries, (e) => e.id), ['B']);
  assert.equal(h.page.mutationBusy, false);
}
{
  const h = history();
  h.page.requestDelete('A');
  const pending = h.page.confirmDelete();
  await tick();
  h.select('B');
  h.deleted[0].reject(new Error('Core unavailable'));
  await pending;
  assert.deepEqual(Array.from(h.page.entries, (e) => e.id), ['A', 'B']);
  assert.equal(h.animations.length, 0, 'failed deletion keeps the record visible');
  assert.equal(h.page.error, 'Core unavailable');
}
{
  const h = history();
  h.page.reduceMotion = true;
  h.page.requestDelete('A');
  const pending = h.page.confirmDelete();
  await tick();
  h.select('B');
  // A route/selection change must not retarget the already confirmed Core call.
  h.deleted[0].resolve();
  await pending;
  assert.deepEqual(Array.from(h.page.entries, (e) => e.id), ['B']);
  assert.equal(h.stored.get('detailId'), undefined, 'B remains selected');
  assert.equal(h.animations.length, 0, 'reduced motion removes immediately after success');
}
{
  const h = history();
  h.page.reduceMotion = true;
  h.page.requestDelete('', true);
  const pending = h.page.confirmDelete();
  await tick();
  assert.equal(h.clears.length, 1);
  assert.equal(h.page.entries.length, 2);
  h.clears[0].resolve({ cleanupFailed: true, remaining: [{ ...B, source: 'quick_note' }] });
  await pending;
  assert.deepEqual(Array.from(h.page.entries, e => e.id), ['B'], 'confirmed retained Quick Note stays visible');
  assert.match(h.notices.at(-1), /已删除.*未能清理/);
}
{
  const h = history();
  h.page.entries = [
    { ...A, createdAt: '2026-06-01T08:30:00', appName: 'Mail', hasAudioRecording: true },
    { ...B, createdAt: 'invalid', errorCode: 'transcribeFailed' },
  ];
  h.page.appliedQuery = 'mail';
  assert.deepEqual(Array.from(h.page.filteredEntries(), (e) => e.id), ['A']);
  h.page.appliedQuery = '';
  h.page.statusFilter = 1;
  assert.deepEqual(Array.from(h.page.filteredEntries(), (e) => e.id), ['A']);
  h.page.statusFilter = 2;
  assert.deepEqual(Array.from(h.page.filteredEntries(), (e) => e.id), ['B']);
  assert.equal(h.page.hasError({ errorCode: '' }), false);
  assert.equal(h.page.dateGroup(h.page.entries[1]), '时间未知');
  assert.equal(h.page.entryClock(h.page.entries[0]), '08:30');
  h.page.dateFilter = true;
  h.page.startDate = new Date(2026, 5, 1);
  h.page.endDate = new Date(2026, 5, 1);
  assert.equal(h.page.filteredEntries().length, 0, 'invalid date cannot enter a date window');
}

{
  const h = history(), reads = [];
  h.Api.history = () => {
    const d = deferred();
    reads.push(d);
    return d.promise;
  };
  h.Api.settings = async () => ({ preferences: {} });
  h.Api.stylePacks = async () => [];
  const first = h.page.reload(), second = h.page.reload();
  reads[1].resolve([{ ...B, createdAt: '2026-06-03' }, { ...A, createdAt: '2026-06-04' }]);
  await second;
  reads[0].resolve([]);
  await first;
  assert.deepEqual(Array.from(h.page.entries, (e) => e.id), ['A', 'B'], 'late reads cannot replace newer history');
  const old = h.page.reload();
  h.page.reduceMotion = true;
  h.page.requestDelete('A');
  const deletion = h.page.confirmDelete();
  await tick();
  h.deleted[0].resolve();
  await deletion;
  reads[2].resolve([{ ...A, createdAt: '2026-06-04' }]);
  await old;
  assert.deepEqual(Array.from(h.page.entries, (e) => e.id), ['B'], 'pre-delete read cannot resurrect a removed row');
}
{
  const detail = ets('components/history/HistoryDetail.ets');
  const { HistoryDetail } = load(detail.slice(0, detail.indexOf('  build()')) + '\n}\n', { Layout: { MD: 'md' } });
  const view = new HistoryDetail();
  view.originalText = 'original';
  assert.equal(view.resultText(), 'original', 'failed processing still exposes retained text');
  assert.equal(view.hasComparison(), false);
  view.finalText = 'final';
  assert.equal(view.hasComparison(), false, 'raw transcription has its own always-visible card');
  view.originalText = 'final';
  view.correctedText = 'corrected';
  assert.equal(view.hasComparison(), true, 'intermediate correction remains accessible');
  assert.doesNotMatch(detail, /PageBackBar\(/, 'AppShell owns the only secondary back bar');
  assert.ok(detail.indexOf("title: '处理结果'") < detail.indexOf("title: '识别原文'"));
  assert.ok(detail.indexOf("title: '识别原文'") < detail.indexOf('this.audioCard()'));
  assert.ok(detail.indexOf('this.audioCard()') < detail.indexOf("label: '删除记录', symbol: 'trash'"));
  assert.match(source, /onDelete: \(\) => \{\s*const entry = this\.activeEntry\(\);\s*if \(entry !== undefined\) this\.requestDelete\(entry\.id\);/);
  assert.match(detail, /Text\('记录详情'\)\.fontSize\(Type\.pageTitle\)/);
  assert.match(detail, /this\.expandedId === this\.recordId/, 'expanded comparison is scoped to the selected ID');
  assert.match(detail, /onCopyCorrected/);
  assert.doesNotMatch(source, /bindSheet\(\$\$this\.deleteOpen/, 'deletion uses native custom confirmation, not a second sheet');
}

// Acceptance regressions: exact metadata, immediate search, copy and fixed-ID selection.
{
  const { formatDuration } = load(methods + '\nexport const formatDuration = durationText;', {});
  assert.equal(formatDuration(18000), '18秒');
  assert.equal(formatDuration(65000), '1分5秒');
  assert.equal(formatDuration(0), '0秒');
  assert.equal(formatDuration(null), '', 'missing duration must never invent a recording length');
  assert.equal(formatDuration(NaN), '');
}
{
  const h = history();
  h.page.styles = [{ id: 'polish', name: '口语精简' }];
  h.page.entries = [{ ...A, createdAt: '2026-06-04T10:15:00Z', stylePackId: 'polish', durationMs: 18000 },
    { ...B, createdAt: '2026-06-03T09:00:00Z' }];
  assert.equal(h.page.styleName(h.page.entries[0]), '口语精简');
  h.page.onQuery('口语精简');
  assert.deepEqual(Array.from(h.page.filteredEntries(), e => e.id), ['A'], 'style names filter synchronously');
  h.page.onQuery('b raw');
  assert.deepEqual(Array.from(h.page.filteredEntries(), e => e.id), ['B'], 'retained original text is searchable');
  let focusCleared = false;
  h.page.getUIContext = () => ({ getFocusController: () => ({ clearFocus: () => { focusCleared = true; } }) });
  h.page.searchExpanded = true; h.page.closeSearch();
  assert.equal(h.page.query, ''); assert.equal(h.page.appliedQuery, '');
  assert.deepEqual(Array.from(h.page.filteredEntries(), e => e.id), ['A', 'B'], 'clear restores all search results');
  assert.equal(h.page.searchExpanded, false); assert.equal(focusCleared, true);
  const copied = [];
  h.Api.copyText = async text => copied.push(text);
  await h.page.copy(h.page.displayText(A), '已复制文本');
  assert.deepEqual(copied, ['A final']);
  assert.ok(h.notices.includes('已复制文本'));
  h.Api.copyText = async () => { throw new Error('clipboard denied'); };
  await h.page.copy('B final', '已复制文本');
  assert.match(h.notices.at(-1), /复制失败.*clipboard denied/);
}
{
  const h = history(); h.page.reduceMotion = true;
  h.page.selecting = true; h.page.selectedIds = ['A', 'B'];
  h.page.requestSelectedDelete(); h.page.dismissConfirm(); await h.page.confirmDelete();
  assert.equal(h.deleted.length, 0, 'batch cancellation is not destructive');
  h.page.requestSelectedDelete();
  assert.match(h.page.confirmTitle, /所选 2 条/);
  assert.match(h.page.confirmMessage, /所选记录及其录音/);
  h.page.selectedIds = ['B'];
  const pending = h.page.confirmDelete(); await tick();
  assert.equal(h.deleted[0].id, 'A', 'confirmation snapshots the IDs, not the live selection');
  h.deleted[0].resolve(); await tick();
  assert.equal(h.deleted[1].id, 'B');
  h.deleted[1].reject(new Error('B failed')); await pending;
  assert.deepEqual(Array.from(h.page.entries, e => e.id), ['B'], 'only Core-confirmed successes disappear');
  assert.match(h.page.error, /B failed/);
}
{
  const card = ets('components/history/HistoryPreviewCard.ets');
  assert.ok(card.indexOf('Text(this.timestamp)') < card.indexOf('Text(this.duration)'));
  assert.ok(card.indexOf('Text(this.duration)') < card.indexOf("symbolOf('copy')"));
  assert.ok(card.indexOf("symbolOf('trash')") < card.indexOf('Text(this.text'));
  assert.match(card, /onKeyEvent\(stopButtonKeyBubbling\)/);
  assert.match(card, /bindContextMenu\(this.contextMenu, ResponseType.LongPress\)/);
  assert.doesNotMatch(card, /symbolOf\('chevron'\)/);
}

const playback = ets('common/AudioPlayback.ets');
function playerHarness() {
  const create = [],
    closed = [],
    events = [];
  let fd = 0;
  const fs = {
    OpenMode: { READ_ONLY: 8 },
    open: async (path) => ({ fd: ++fd, path }),
    close: async (file) => closed.push(file.fd),
  };
  const { AudioPlayback } = load(playback, {
    fs,
    media: {
      createAVPlayer: () => {
        const d = deferred();
        create.push(d);
        return d.promise;
      },
    },
  });
  return { controller: new AudioPlayback(), create, closed, events };
}
async function tick() {
  for (let i = 0; i < 8; i++) await Promise.resolve();
}
function player({ prepare, initialState = 'initialized' } = {}) {
  return {
    state: initialState,
    releases: 0,
    starts: 0,
    listeners: {},
    on(name, fn) {
      this.listeners[name] = fn;
    },
    prepare: () => (prepare ? prepare.promise : Promise.resolve()),
    async play() {
      this.starts++;
    },
    async release() {
      this.releases++;
    },
  };
}
{
  const h = playerHarness();
  const pending = h.controller.play('/archive/A.wav', 46, (value) => h.events.push(value));
  await tick();
  const stopped = h.controller.stop();
  const late = player();
  h.create[0].resolve(late);
  await Promise.all([pending, stopped]);
  assert.equal(late.starts, 0);
  assert.equal(late.releases, 1);
  assert.deepEqual(h.events, []);
  assert.deepEqual(h.closed, [1]);
}
{
  const h = playerHarness(),
    preparation = deferred();
  const pending = h.controller.play('/archive/A.wav', 46, (value) => h.events.push(value));
  await tick();
  const p = player({ prepare: preparation });
  h.create[0].resolve(p);
  await tick();
  await h.controller.stop();
  preparation.resolve();
  await pending;
  assert.equal(p.starts, 0);
  assert.equal(p.releases, 1, 'cancel may release while prepare is still pending');
  assert.deepEqual(h.closed, [1], 'only the archive read descriptor was opened');
}
{
  const h = playerHarness();
  const pending = h.controller.play('/archive/A.wav', 46, (value) => h.events.push(value));
  await tick();
  h.create[0].reject(new Error('AVPlayer creation failed'));
  await assert.rejects(pending, /creation failed/);
  assert.deepEqual(h.closed, [1], 'failed native creation still closes the archive descriptor');
  assert.deepEqual(h.events, []);
}
{
  const h = playerHarness();
  const pending = h.controller.play('/archive/A.wav', 46, (value) => h.events.push(value));
  await tick();
  const native = player({ initialState: 'idle' }); h.create[0].resolve(native);
  await tick(); assert.equal(native.starts, 0, 'fd source must initialize before prepare/play');
  native.listeners.stateChange('initialized');
  await pending;
  native.listeners.stateChange('completed');
  await h.controller.stop();
  assert.deepEqual(h.events, [true, false]);
  assert.deepEqual(h.closed, [1]);
  assert.equal(native.releases, 1);
}
console.log(
  'Harmony history: confirmation/cancellation, fixed-target deletion, Core-first commit, partial cleanup, read races, filters, detail comparison and playback lifecycle passed',
);

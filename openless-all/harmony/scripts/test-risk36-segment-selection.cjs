// Risk36: local segment selection equivalent to Android ImeLiveSession.adoptSegment.
// No device, network, native actor or real user data. Only the OS/native
// boundaries are simulated; assertions check behavior, not reproduced failures.
const assert = require('node:assert/strict');
const path = require('node:path');
const fs = require('node:fs');
const ts = require(process.argv[2] || 'typescript');
const root = path.resolve(__dirname, '../entry/src/main/ets');
function load(file, deps = {}) {
  const src = fs.readFileSync(path.join(root, file), 'utf8');
  const code = ts.transpileModule(src, { compilerOptions: { module: ts.ModuleKind.CommonJS, target: ts.ScriptTarget.ES2020 } }).outputText;
  const exports = {};
  new Function('exports', 'require', 'module', code)(exports, name => {
    assert.ok(name in deps, `unexpected require ${name} from ${file}`);
    return deps[name];
  }, { exports });
  return exports;
}
const syllables = load('inputmethod/PinyinSyllables.ets');
const nativePinyin = load('inputmethod/NativePinyin.ts');
const frontendPolicy = load('inputmethod/FrontendPolicy.ts');
const { ImeLiveController } = load('imeactor/ImeLiveController.ts', {
  '../inputmethod/FrontendPolicy': frontendPolicy, '../inputmethod/NativePinyin': nativePinyin
});

let nativeRows = [];
function nativeReply(request) {
  const reply = { status: null, generation: '1', revision: '7', candidates: nativeRows };
  return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) });
}
const { HarmonyImeLiveDecoder } = load('imeactor/HarmonyImeLiveDecoder.ets', {
  '../inputmethod/NativePinyin': nativePinyin, '../inputmethod/PinyinSyllables': syllables,
  '../inputmethod/RimeClient': {}, './ImeLocalContacts': load('imeactor/ImeLocalContacts.ts'),
  './HarmonyContactNames': { HarmonyContactNames: { names: () => [] } },
  'libopenless_harmony.so': { default: { imeCandidateDispatchJson: async (_, frame) => nativeReply(JSON.parse(frame).request) } }
});

async function decoderTest() {
  const decoder = new HarmonyImeLiveDecoder({}, true, 'full', 'assets');
  decoder.candidateHandle = 'test';
  nativeRows = [
    { id: '7', text: '你好', consume_end: 5 },
    { id: '8', text: '你', consume_end: 2 },
    { id: '9', text: '你好啊', consume_end: 6 }
  ];
  // Full rows still feed publish_pro strings; partial rows never masquerade as whole.
  assert.deepEqual(await decoder.decode('nihaon'), ['你好啊']);
  const choices = await decoder.decodeSegmentRows('nihaon');
  assert.deepEqual([...choices.entries()], [['你好', 'n'], ['你', 'haon'], ['你好啊', '']]);
  nativeRows = [{ id: '11', text: '𰻝', consume_end: 5 }, { id: '12', text: '🙂', consume_end: 5 }];
  assert.deepEqual([...await decoder.decodeSegmentRows('bianghao')], [['𰻝', 'hao']]);
  // Invalid native rows fail closed: none exposed, none published.
  nativeRows = [{ id: 'x!', text: '你', consume_end: 2 }];
  assert.deepEqual(await decoder.decode('nihaon'), []);
  assert.deepEqual([...(await decoder.decodeSegmentRows('nihaon')).entries()], []);
  nativeRows = [{ id: '8', text: '你', consume_end: 99 }];
  assert.deepEqual([...(await decoder.decodeSegmentRows('nihaon')).entries()], []);
  console.log('decoder: partial rows exposed with consume_end tails; full rows unchanged; invalid rows fail closed');
}

function makeController(pack = false) {
  const calls = [];
  let writes = 0;
  let revision = '42';
  let raw = 'nihaon';
  const host = async (op, handle, payload) => {
    calls.push([op, handle, payload]);
    if (op === 'dispatch') {
      const body = JSON.parse(payload).command;
      const events = [];
      if (body.command === 'plan_pro') {
        raw = body.input;
        events.push({ event: 'pro_planned', ticket: 'plan-1', queries: pack ? [raw] : [], syllables: [] });
      }
      if (body.command === 'publish_pro') {
        if (pack) assert.deepEqual(body.results, [['你好啊']]);
        events.push({ event: 'state', snapshot: { revision, raw: { id: '0', text: raw }, preferred: '1', candidates: [{ id: '70', text: '你好啊' }] } });
      }
      if (body.command === 'take') return JSON.stringify({ ok: true, response: JSON.stringify({ events: [] }), write: { token: { session: 's', transaction: 't', attempt: '1' }, scope: { session: 's', generation: '1', revision }, kind: 'commit', expected: {}, replace: { start: 0, end: 0 }, text: 'x', consume_end: 0 } });
      return JSON.stringify({ ok: true, response: JSON.stringify({ events }) });
    }
    if (op === 'create') return JSON.stringify({ ok: true, handle: 'h1' });
    if (op === 'take') return JSON.stringify({ ok: true, write: { token: { session: 's', transaction: 't', attempt: '1' }, scope: { session: 's', generation: '1', revision }, kind: 'commit', expected: {}, replace: { start: 0, end: 0 }, text: '你好', consume_end: 0 } });
    if (op === 'claim') return JSON.stringify({ ok: true });
    return JSON.stringify({ ok: true });
  };
  const port = {
    capture: async () => ({ state: { editor: 'e', document_revision: 'd1', selection: { start: 0, end: 0 }, field: 'normal', verified: true, composing_region: false, document: '' }, before: '', after: '' }),
    execute: async (grant, claim) => { writes++; const accepted = await claim({ state: { editor: 'e', document_revision: 'd1', selection: { start: 0, end: 0 }, field: 'normal', verified: true, composing_region: false, document: '' }, before: '', after: '' }); assert.equal(accepted, true); return { outcome: 'applied', snapshot: { state: { editor: 'e', document_revision: 'd2', selection: { start: 0, end: 0 }, field: 'normal', verified: true, composing_region: false, document: '' }, before: '', after: '' }, replaced: '' }; },
    backspace: async () => {}
  };
  const renders = [];
  const controller = new ImeLiveController(host, port, async () => [], (r, rows, hint) => renders.push({ r, rows, hint }), () => {});
  controller.pinyinComplete = syllables.pinyinComplete;
  controller.segmentDecoder = async () => new Map([['你好', 'n'], ['你', 'haon']]);
  return { controller, calls, renders, get writes() { return writes; } };
}

async function controllerTest() {
  const h = makeController();
  const c = h.controller;
  // Seed actor state through the same publish path query() uses.
  c['raw'] = 'nihaon'; c['revision'] = '42'; c['knownDocumentRevision'] = 'd1';
  let snapshot = { revision: '42', raw: { id: '0', text: 'nihaon' }, preferred: '1', candidates: [{ id: '70', text: '你好啊' }] };
  await c.command({ command: 'publish_pro' });
  // Inject segment rows exactly as query()'s append step does.
  const segRow = { id: 'segment:0', text: '你好', revision: '42' };
  c['segments'].set(segRow, { source: 'nihaon', tail: 'n' });
  c['segmentSource'] = 'nihaon'; c['segmentRevision'] = '42';
  c['rows'] = c['rows'].concat(segRow);
  const before = h.writes;
  c.choose(segRow);
  await c['tail'];
  // Prefix selection: local draft edit only, zero external writes, tail preserved.
  assert.equal(h.writes, before, 'prefix selection must not write the host editor');
  assert.equal(c['raw'], '你好n');
  // Stale segment row (old revision) fails closed with no write.
  const stale = { id: 'segment:9', text: '你', revision: '1' };
  c['segments'].set(stale, { source: '你好n', tail: '' });
  c['segmentSource'] = '你好n'; c['segmentRevision'] = '42';
  c.choose(stale);
  await c['tail'];
  assert.equal(h.writes, before, 'stale segment must not write');
  console.log('controller: prefix adoption preserves tail with zero external writes; stale rows fail closed');
}

// Exercise the production presentation copy, identity lease and tap dispatch,
// not just controller.choose(original), which bypasses the keyboard boundary.
function presentation(controller) {
  const src = fs.readFileSync(path.join(root, 'inputmethod/InputSession.ets'), 'utf8');
  const publish = src.slice(src.indexOf('const stable = this.liveRaw === raw'), src.indexOf("imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);", src.indexOf('const stable = this.liveRaw === raw')));
  const tap = src.slice(src.indexOf('  selectActorCandidate(row:LiveRow)'), src.indexOf('  // ---- Assistant (polish'));
  const code = ts.transpileModule(`class Keyboard { publish(raw, rows, generation) { ${publish} } ${tap} }`,
    { compilerOptions: { target: ts.ScriptTarget.ES2020 } }).outputText;
  const key = (...parts) => JSON.stringify(parts);
  const keyboard = new Function('actorSlotKey', 'candidateContentKey', code + ';return new Keyboard()')(key, key);
  return Object.assign(keyboard, { live: controller, segmentHandles: new Map(), exposedLiveRows: [], playKeySound() {} });
}

async function productionPathTest(useSpace = false) {
  for (const action of ['choose', 'space']) {
    const fixture = makeController(true);
    const live = fixture.controller;
    live.setExternalPackTerm(() => '你好啊');
    live.raw = 'nihaon'; live.revision = '42'; live.knownDocumentRevision = 'd1'; live.sequence = 0;
    await live.query(0, false);
    await new Promise(resolve => setImmediate(resolve));
    await live.tail;
    const pack = live.rows.find(row => row.id === '70');
    assert.ok(pack && live.rows.some(row => row.id.startsWith('segment:')));
    live.setExternalPackTerm(() => '');
    if (action === 'space') assert.equal(live.rows[0], pack);
    live[action](pack);
    await live.tail;
    assert.equal(fixture.writes, 0, 'disabled pack must not commit alongside partial rows');
    assert.ok(!live.rows.includes(pack));
    live.choose(pack);
    await live.tail;
    assert.equal(fixture.writes, 0, 'stale second tap cannot bypass withdrawal');
  }
  const h = makeController();
  const c = h.controller;
  const requested = [];
  c.segmentDecoder = async raw => {
    requested.push(raw);
    if (raw === 'nihao') return new Map([['你', 'hao']]);
    if (raw === 'hao') return new Map([['好', '']]);
    return new Map();
  };
  c['raw'] = 'nihao'; c['revision'] = '42'; c['knownDocumentRevision'] = 'd1';
  c['sequence'] = 0;
  await c['query'](0, false);
  await c['tail'];
  const first = h.renders.at(-1).rows.find(row => row.id.startsWith('segment:'));
  assert.ok(first, 'normal plan/publish query must expose partial rows');
  assert.equal(first.text, '你');
  const keyboard = presentation(c);
  keyboard.publish('nihao', h.renders.at(-1).rows, 1);
  const displayed = keyboard.liveRows.find(r => r.id === first.id);
  assert.notEqual(displayed, first);
  keyboard.selectActorCandidate({ ...displayed });
  await c.tail;
  assert.equal(c.raw, 'nihao', 'copied presentation cannot impersonate a live row');
  keyboard.selectActorCandidate(displayed);
  await c['tail'];
  assert.equal(c['raw'], '你hao');
  const final = h.renders.at(-1).rows.find(row => row.id.startsWith('segment:'));
  assert.ok(final, 'full-consumption 好 suffix candidate must remain selectable');
  assert.equal(final.text, '好');
  keyboard.publish('你hao', h.renders.at(-1).rows, 1);
  keyboard.selectActorCandidate(displayed);
  await c.tail;
  assert.equal(c.raw, '你hao');
  assert.equal(h.writes, 0);
  if (useSpace) c.space(); else keyboard.selectActorCandidate(keyboard.liveRows.find(r => r.id === final.id));
  await c['tail'];
  const beforeLock = h.calls.filter(([op]) => op === 'dispatch').map(([, , payload]) => JSON.parse(payload).command);
  const lock = beforeLock.findIndex(cmd => cmd.command === 'lock_and_commit');
  assert.ok(lock > 0);
  assert.equal(beforeLock.slice(0, lock).filter(cmd => cmd.command === 'refresh_context').at(-1)?.composition,
    '你好', 'actor draft must contain 你好 before lock, not 你hao');
  assert.equal(h.writes, 1, 'completed nihao must use exactly one authorized host write');
  assert.equal(h.calls.filter(([op]) => op === 'claim').length, 1, 'completion must pass actor claim authorization');
  assert.ok(h.calls.some(([, , payload]) => typeof payload === 'string' && payload.includes('lock_and_commit') && payload.includes('"candidate":"0"')),
    'completion must request the ordinary actor grant for the converted draft');
  assert.equal(h.calls.filter(([, , payload]) => typeof payload === 'string' && payload.includes('calibrate_touch')).length, 0,
    'segment selection cannot submit touch calibration without ordinary candidate validation');
  assert.deepEqual(requested, ['nihao', 'hao']);
  c.choose(final);
  await c['tail'];
  assert.equal(h.writes, 1, 'retired old segment row must not write again');
  console.log('production path: nihao -> 你 + hao -> 好; one actor-authorized write of 你好');
}

async function lockedRailTest() {
  const h = makeController();
  const c = h.controller;
  c.raw = 'dehao'; c.revision = '42'; c.knownDocumentRevision = 'd1'; c.sequence = 0;
  let resolve;
  c.segmentDecoder = async raw => {
    if (raw === 'd') return new Promise(done => { resolve = done; });
    if (raw === "d'e") return new Map([['的', ''], ['大额', ''], ['大鹅', 'e'], ['大额卡', '']]);
    if (raw === 'hao') return new Map([['好', '']]);
    return new Map();
  };
  assert.equal(c.filterSpelling('dehao', 'hao', syllables.pinyinRemainder), false);
  assert.ok(c.filterSpelling('dehao', 'd', syllables.pinyinRemainder));
  await c.tail;
  c.space(); await c.tail;
  assert.equal(h.writes, 0);
  assert.ok(c.filterSpelling('dehao', "d'e", syllables.pinyinRemainder));
  await new Promise(done => setImmediate(done)); await c.tail;
  resolve(new Map([['大', '']]));
  await new Promise(done => setImmediate(done)); await c.tail;
  assert.deepEqual(c.rows.map(r => r.text), ['大额']);
  const keyboard = presentation(c);
  keyboard.publish(c.raw, c.rows, 1);
  keyboard.selectActorCandidate(keyboard.liveRows[0]); await c.tail;
  assert.equal(c.raw, '大额hao');
  assert.equal(h.writes, 0);
  assert.ok(c.rows.some(r => r.text === '好'));
}

async function missingRailPhraseTest() {
  const rare = makeController();
  const live = rare.controller;
  live.raw = 'dehao'; live.revision = '42'; live.knownDocumentRevision = 'd1'; live.sequence = 0;
  live.segmentDecoder = async raw => raw === "d'e" ? new Map([['𠮷𰻝', ''], ['𠮷', '']]) : new Map([['𰻝', 'o']]);
  assert.ok(live.filterSpelling('dehao', "d'e", syllables.pinyinRemainder));
  await new Promise(done => setImmediate(done)); await live.tail;
  assert.deepEqual(live.rows.map(r => r.text), ['𠮷𰻝']);
  live.space(); await live.tail;
  assert.equal(live.raw, '𠮷𰻝hao');
  live.space(); await live.tail;
  assert.equal(live.raw, '𠮷𰻝𰻝o');
  assert.equal(rare.writes, 0);
  const h = makeController();
  const c = h.controller;
  c.raw = 'dehao'; c.revision = '42'; c.knownDocumentRevision = 'd1'; c.sequence = 0;
  const queries = [];
  c.segmentDecoder = async raw => {
    queries.push(raw);
    if (raw === "d'e") return new Map([['的', '']]);
    if (raw === 'd') return new Map([['大', ''], ['大家', '']]);
    if (raw === "e'hao") return new Map([['额', 'hao']]);
    if (raw === 'hao') return new Map([['好', '']]);
    return new Map();
  };
  assert.ok(c.filterSpelling('dehao', "d'e", syllables.pinyinRemainder));
  await new Promise(done => setImmediate(done)); await c.tail;
  assert.deepEqual(c.rows.map(r => r.text), ['大']);
  assert.ok(c.rows[0].id.startsWith('segment:rail:first:'));
  c.space(); await c.tail;
  assert.equal(c.raw, "大e'hao");
  c.space(); await c.tail;
  assert.equal(c.raw, '大额hao');
  assert.equal(h.writes, 0);
  assert.deepEqual(queries, ["d'e", 'd', "e'hao", 'hao']);
}

async function backspaceInvalidationTest() {
  const h = makeController();
  const c = h.controller;
  c.segmentDecoder = async () => new Map([['好', 'n']]);
  c['raw'] = '你好haon'; c['revision'] = '42'; c['knownDocumentRevision'] = 'd1';
  c['sequence'] = 0;
  await c['query'](0, false);
  const old = h.renders.at(-1).rows.find(row => row.id.startsWith('segment:'));
  assert.ok(old);
  c.backspace();
  await c['tail'];
  c.choose(old);
  await c['tail'];
  assert.equal(h.writes, 0, 'backspace must retire segment authority before an old row can be chosen');
  assert.equal(h.calls.filter(([op]) => op === 'claim').length, 0);
  console.log('backspace: prior segment row retired before any host write');
}

(async () => {
  await decoderTest();
  await controllerTest();
  await productionPathTest();
  await productionPathTest(true);
  await lockedRailTest();
  await missingRailPhraseTest();
  await backspaceInvalidationTest();
  console.log('risk36 segment selection: PASS');
})().catch(error => { console.error(error); process.exitCode = 1; });

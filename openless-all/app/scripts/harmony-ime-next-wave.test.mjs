import assert from 'node:assert/strict';
import test from 'node:test';
import vm from 'node:vm';
import ts from 'typescript';
import { readFileSync } from 'node:fs';
import { frontendPolicy as p } from './harmony-frontend-fixture.mjs';
const root = new URL('../../harmony/entry/src/main/', import.meta.url);
const panel = readFileSync(new URL('ets/pages/InputMethodPanel.ets', root), 'utf8');
const session = readFileSync(new URL('ets/inputmethod/InputSession.ets', root), 'utf8');
const plain = value => JSON.parse(JSON.stringify(value));
const fuzzyPinyin = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/inputmethod/ImeFuzzyPinyin.ts', root), 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: fuzzyPinyin });
const imeTools = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/inputmethod/ImeTools.ets', root), 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: imeTools });
const nativePinyin = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/inputmethod/NativePinyin.ts', root), 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: nativePinyin });

const display = {};
vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/inputmethod/PanelPresentation.ts', root), 'utf8'), {
  compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
}).outputText, { exports: display });

test('pinyin label follows decoder boundaries, incomplete input and ambiguous syllables without mutating raw commits', async () => {
  for (const [raw, expected] of [['nihao', "ni'hao"], ['nihaom', "ni'hao'm"], ['zhongguo', "zhong'guo"],
    ["nihao'zhongguo", "ni'hao'zhong'guo"], ['nihao’  xi an', "ni'hao'xi'an"], ['xian', 'xian'], ['xi an', "xi'an"], ["xi'an", "xi'an"], ['ni3', 'ni3'], ['你好', '你好']]) {
    assert.equal(display.displayPinyin(raw), expected);
  }
  // Real production entry: InputSession.enter() (Return key) commits the raw
  // encoding, never the display label. Extract enter, preeditActionRevision,
  // perform, reserveEdit and writeText verbatim; only the OS/native boundaries
  // (InputClient.insertText, rimeRequest) are faked, so the committed string is
  // whatever production actually writes.
  const raw = 'nihao';
  const store = new Map(Object.entries({preedit: raw, chinese: true, rimeReady: true, voicePhase: 'idle'}));
  const imeStorage = {get: k => store.get(k), setOrCreate: (k, v) => store.set(k, v)};
  const committed = [];
  const client = {insertText: async text => { committed.push(text); return true; }};
  const rimeCalls = [];
  const rimeRequest = async (op, sessionId, arg) => {
    rimeCalls.push([op, sessionId, arg]);
    assert.equal(sessionId, 'rime-session-1');
    if (op === 'external') { assert.equal(arg, '7@' + raw); return {commit: raw}; }
    assert.equal(op, 'ack'); return {};
  };
  const inputMethodEngine = {ENTER_KEY_TYPE_UNSPECIFIED: 0, ENTER_KEY_TYPE_NEWLINE: 1};
  const code = ['enter', 'preeditActionRevision', 'perform', 'reserveEdit', 'writeText']
    .map((n, i) => member(session, n, ['', 'private ', 'private ', 'private ', 'private async '][i])).join('');
  const probe = regressionProbe(code, {imeStorage, inputMethodEngine, rimeRequest, console, setTimeout, clearTimeout});
  Object.assign(probe, {
    live: undefined, liveQuarantined: false, client, generation: 0, queueEpoch: 0,
    queue: Promise.resolve(), pendingEdits: 0, encoding: raw, compositionDigits: '',
    rimeSession: 'rime-session-1', candidateRevision: 7, action: 0,
    compatibilityEditor: false, observedText: undefined, selectionBegin: -1, selectionEnd: -1,
    writeId: 0, playKeySound() {}, published: [],
    publish(state) { this.published.push(state); },
  });
  probe.enter();
  await probe.queue;
  assert.deepEqual(committed, [raw], 'Return commits the raw encoding, not the display label');
  assert.notEqual(committed[0], display.displayPinyin(raw));
  assert.deepEqual(rimeCalls.map(c => c[0]), ['external', 'ack']);
  assert.equal(probe.compositionDigits, '');
});

test('gesture activation and thirds match the overlay at compact, standard and wide sizes', () => {
  for (const width of [210, 360, 720]) {
    assert.equal(display.slideIntent(width / 2, 31, width), '');
    assert.deepEqual([-1, 0, width / 3, 2 * width / 3, width, width + 1].map(x => display.slideIntent(x, 32, width)),
      ['cancel', 'polish', 'cancel', 'translate', 'translate', 'cancel']);
  }
});

function loadHistory() {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/inputmethod/ClipboardHistory.ets', root), 'utf8'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, require: name => { assert.equal(name, './FrontendPolicy'); return p; } });
  return new exports.ClipboardHistory();
}
function member(source, name, prefix = 'private ') {
  const start = source.indexOf(`  ${prefix}${name}(`); assert.ok(start >= 0, name);
  const brace = source.indexOf('{', start); let end = brace + 1, depth = 1;
  for (; depth; end++) { if (source[end] === '{') depth++; if (source[end] === '}') depth--; }
  return source.slice(start, end);
}
function regressionProbe(code, globals = {}) {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`export class Probe { ${code} }`, {
    compilerOptions: {target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS}
  }).outputText, {exports, ...globals});
  return new exports.Probe();
}

// Relocated to the real components (ets/components/ime/ImeHeaderBar.ets,
// see harmony/tests/ime-candidate-collapse.cjs), not InputMethodPanel.ets:
// Candidates.candidateSourceChanged collapses panel '候选'->'' on an empty
// active source; that unmounts ImeExpandedCandidates (InputMethodPanel
// mounts it only under panel==='候选'), whose real aboutToDisappear resets
// the singles filter through session.expandedFilter(draft, null). A cleared
// preedit instead fires ImeExpandedCandidates' @Watch('compositionChanged')
// on 'preedit' while still mounted, which resets via filter(null) ->
// session.expandedFilter(draft, null) clearing expandedSingleOnly. The test
// never calls expandedFilter itself; only the extracted real
// compositionChanged/aboutToDisappear hooks drive the reset, so removing
// either production reset makes the corresponding assertion fail.
test('empty active candidate source or cleared preedit resets expansion before retyping', () => {
  const headerBar = readFileSync(new URL('ets/components/ime/ImeHeaderBar.ets', root), 'utf8');
  const candidatesRegion = headerBar.slice(headerBar.indexOf('struct Candidates {'), headerBar.indexOf('export struct ImeExpandedCandidates'));
  const headerRegion = headerBar.slice(headerBar.indexOf('export struct ImeHeaderBar'));
  const candidateCode = ['baseLabels','clearPressIdentity','isHanText','isSingleHanCandidate','visibleLabels','resetStrip',
    'snapshotLabels','loadingChanged','candidateSourceChanged','compositionChanged']
    .map(name => member(candidatesRegion, name)).join('');
  const sessionStub = {actorCandidateLabel: row => row.text, nativeRail: () => false};
  const fakeScroller = () => ({xOffset: 0, yOffset: 0,
    scrollTo(offset) { this.xOffset = offset.xOffset; this.yOffset = offset.yOffset; }});
  for (const actorActive of [false, true]) {
    const view = regressionProbe(candidateCode, {session: sessionStub});
    Object.assign(view, {live: actorActive, panel: '候选', expanded: true, chinese: true, loading: false,
      words: ['你'], rows: [{id: '1', text: '你'}], english: [], lockedPrefix: '', lockedRows: [],
      singleOnly: true, composition: 'ni', lastComposition: 'ni',
      previousStripLabels: [], previousBaseCount: 0,
      stripScroller: fakeScroller(), scroller: fakeScroller()});
    // Real expanded component harness: extract ImeExpandedCandidates'
    // aboutToDisappear/filter/compositionChanged verbatim. The session stub
    // is only the production import alias (inputSession as session) wired to
    // the real InputSession.expandedFilter; the test never invokes it.
    const expandedRegion = headerBar.slice(headerBar.indexOf('export struct ImeExpandedCandidates'), headerBar.indexOf('export struct ImeHeaderBar'));
    const expandedStore = new Map([['expandedFilterPrefix', 'ni'], ['expandedSingleOnly', true], ['expandedFilterCandidates', ['你']]]);
    const expandedStorage = {get: key => expandedStore.get(key), setOrCreate: (key, value) => expandedStore.set(key, value)};
    const sessionProbe = regressionProbe(member(session, 'expandedFilter', ''), {imeStorage: expandedStorage});
    Object.assign(sessionProbe, {live: false, nativeRail: () => false});
    const sessionAlias = {expandedFilter: (...args) => sessionProbe.expandedFilter(...args), nativeRail: () => false};
    const expandedCode = ['aboutToDisappear', 'filter', 'compositionChanged']
      .map(name => member(expandedRegion, name, name === 'aboutToDisappear' ? '' : 'private ')).join('');
    const expandedView = regressionProbe(expandedCode, {session: sessionAlias, imeStorage: expandedStorage});
    Object.assign(expandedView, {draft: 'ni', locked: 'ni', singleOnly: true, live: false,
      t9Lock: '', filterRevision: 0, probe: undefined, scroller: fakeScroller()});
    // Seed the settled snapshot from the present active source, leave scroll residue.
    view.candidateSourceChanged();
    assert.equal(view.panel, '候选');
    view.stripScroller.scrollTo({xOffset: 50, yOffset: 0});
    view.scroller.scrollTo({xOffset: 0, yOffset: 120});
    if (actorActive) view.rows = []; else view.words = [];
    view.candidateSourceChanged();
    assert.deepEqual([view.panel, view.stripScroller.xOffset, view.scroller.yOffset], ['', 0, 0]);
    // panel==='' unmounts ImeExpandedCandidates (mounted only under
    // panel==='候选'); its real aboutToDisappear must reset the singles
    // filter. No compositionChanged/selection call is made in this subcase,
    // so a missing aboutToDisappear reset leaves singleOnly set and fails.
    expandedView.aboutToDisappear();
    assert.deepEqual(plain([expandedStore.get('expandedSingleOnly'), expandedStore.get('expandedFilterPrefix'), expandedStore.get('expandedFilterCandidates')]), [false, '', []]);
    // Re-seed the singles filter for the cleared-preedit watch subcase.
    expandedStore.set('expandedFilterPrefix', 'ni');
    expandedStore.set('expandedSingleOnly', true);
    expandedStore.set('expandedFilterCandidates', ['你']);
    Object.assign(expandedView, {draft: '', locked: 'ni', singleOnly: true});
    // Cleared preedit collapses the header candidate panel; retyping must not resurrect it.
    Object.assign(view, {panel: '候选', words: ['你'], rows: [{id: '1', text: '你'}], composition: '', lastComposition: 'ni'});
    view.stripScroller.scrollTo({xOffset: 40, yOffset: 0});
    view.scroller.scrollTo({xOffset: 0, yOffset: 90});
    view.compositionChanged();
    assert.deepEqual([view.stripScroller.xOffset, view.scroller.yOffset], [0, 0]);
    // Cleared preedit fires the mounted expanded component's real
    // @Watch('compositionChanged'); aboutToDisappear is NOT called here, so
    // a missing watch-path reset (filter(null) -> expandedFilter) leaves
    // singleOnly set and fails.
    expandedView.compositionChanged();
    assert.deepEqual(plain([expandedStore.get('expandedSingleOnly'), expandedStore.get('expandedFilterPrefix'), expandedStore.get('expandedFilterCandidates')]), [false, '', []]);
    const headerView = regressionProbe(member(headerRegion, 'compositionChanged'));
    Object.assign(headerView, {draft: '', panel: '候选', editing: true, tappedBoundary: 1, followCaret() {},
      charWidthRevision: 0, charWidths: [12, 7], mapCache: {display: 'ni'},
      displayMap() { this.mapCache = {display: this.draft}; return this.mapCache; }});
    headerView.compositionChanged();
    assert.equal(headerView.charWidths.length, 0);
    headerView.draft = 'hao';
    headerView.compositionChanged();
    assert.deepEqual(plain(headerView.charWidths), [0, 0, 0]);
    assert.equal(headerView.panel, '');
  }
  assert.ok(headerBar.includes("@LocalStorageLink('actorRows') @Watch('candidateSourceChanged')"));
  assert.ok(headerBar.includes("@LocalStorageProp('candidates') @Watch('candidateSourceChanged')"));
  assert.ok(headerBar.includes("@LocalStorageProp('actorActive') @Watch('candidateSourceChanged')"));
  // Wiring guards: expanded component is conditionally mounted on
  // panel==='候选' and watches preedit, so collapse unmounts it and a
  // cleared preedit reaches its compositionChanged.
  assert.ok(panel.includes("if (this.panel === '候选')"));
  assert.ok(panel.includes('ImeExpandedCandidates({ panel: $panel })'));
  assert.ok(headerBar.slice(headerBar.indexOf('export struct ImeExpandedCandidates'), headerBar.indexOf('export struct ImeHeaderBar'))
    .includes("@LocalStorageProp('preedit') @Watch('compositionChanged') draft"));
});

test('transformed voice reviews drop word offsets and revision, ordinary review retains them', async () => {
  for (const voiceIntent of ['polish','translate','']) {
    const state = {voicePhase:'recording',speechWords:['旧'],speechWordRevision:'old'};
    const view = regressionProbe(member(session,'stopVoice','async '), {imeStorage:{get:k=>state[k],setOrCreate:(k,v)=>state[k]=v}});
    Object.assign(view,{voiceIntent, voiceStreaming:true, voiceAllowed:()=>true, requireFullAccess:()=>true,
      canInsertVoice:()=>true, confirmVoice(){}, previewVoice(){}, cancelVoice(){},
      voiceError(message){state.voicePhase='error';state.status=message;},
      voice:{stop:async()=>({polishedText:'新'}), revokeDraft(){}}});
    await view.stopVoice();
    assert.equal(state.voicePhase,'review');
    assert.equal(state.speechWords.length,voiceIntent ? 0 : 1);
    assert.equal(state.speechWordRevision,voiceIntent ? '' : 'old');
  }
});

test('detached toast context leaves the voice failure visible in the panel', () => {
  const voice = readFileSync(new URL('ets/components/ime/ImeVoicePanel.ets', root), 'utf8');
  const view = regressionProbe(member(voice, 'hint'));
  view.phase = 'error'; view.status = '语音提示：失败';
  view.getUIContext = () => { throw Error('detached'); };
  assert.equal(view.hint(), view.status);
  assert.ok(voice.includes("Text(this.phase === 'error' ? this.status : this.transcript)"));
  assert.doesNotMatch(voice, /\.showToast\(/);
});

function suggestionProbe() {
  const exports = {}; const state = new Map([['editorVerified',true],['password',false]]); const timers = []; const writes = [];
  const code = `export class Probe {
    clipboardSuggestions=[]; suggestionSequence=0; suggestionTimer=-1; allowed=true; lease=1;
    requireFullAccess(){return this.allowed;} restrictedGrant(){return this.allowed?{lease:this.lease}:undefined;}
    grantValid(grant){return this.allowed&&grant.lease===this.lease;}
    insertRestrictedClipboard(text,grant){writes.push(text);}
    ${member(session, 'clearClipboardSuggestions')}
    ${member(session, 'offerClipboardSuggestions')}
    ${member(session, 'useClipboardSuggestion', '')}
  }`;
  let clock = 1000;
  vm.runInNewContext(ts.transpileModule(code, { compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS } }).outputText,
    { exports, ...p, writes, Date: { now: () => clock }, setTimeout: fn => { timers.push(fn); return timers.length; }, clearTimeout: () => {}, imeStorage: { get: key => state.get(key), setOrCreate: (key,value) => state.set(key,value) } });
  return { probe: new exports.Probe(), timers, writes, state, tick: value => {clock=value;} };
}

test('semantic candidate keys distinguish source, duplicate native index and consumption evidence', () => {
  const key = p.candidateContentKey;
  assert.notEqual(key('rime','0','同文',-1,-1), key('cloud','0','同文',-1,-1));
  assert.notEqual(key('rime','0','同文',-1,-1), key('rime','1','同文',-1,-1));
  assert.notEqual(key('rime','0','同文',0,2), key('rime','0','同文',0,4));
  assert.notEqual(key('a:b','c','d',-1,-1), key('a','b:c','d',-1,-1));
  assert.notEqual(p.actorSlotKey('prediction','A'),p.actorSlotKey('prediction','B'),'literal predictions must not collapse');
  assert.notEqual(p.actorSlotKey('glide','A'),p.actorSlotKey('glide','B'),'literal glide suggestions must not collapse');
  assert.equal(p.actorSlotKey('1','A'),p.actorSlotKey('1','B'),'conflicting native IDs must be detected and revoked');
});
test('candidate authority rejects forged source, span, presentation and every stale credential', () => {
  const handle = { session:'s', generation:1, lease:2, revision:3, token:'0', text:'同文', external:false,
    source:'rime', contentKey:'key', presentationId:'slot', consumeStart:-1, consumeEnd:-1 };
  assert.equal(p.candidateAuthorized({...handle},[handle]),true);
  for (const [field,value] of Object.entries({session:'other',generation:2,lease:3,revision:4,token:'1',text:'异文',external:true,source:'cloud',contentKey:'other',presentationId:'other',consumeStart:0,consumeEnd:4})) {
    assert.equal(p.candidateAuthorized({...handle,[field]:value},[handle]),false,field);
  }
  assert.equal(p.candidateAuthorized(handle,[]),false);
});
test('1/20/500/5000 candidates create bounded pages and all remain reachable', () => {
  for(const count of [1,20,500,5000]) {
    const rows = Array.from({length:count},(_,i)=>i); const seen=[];
    for(let page=0;page<Math.ceil(count/24);page++) {
      const actual=p.viewportPage(page,count); const visible=rows.slice(actual*24,actual*24+24);
      assert.ok(visible.length<=24); seen.push(...visible);
    }
    assert.deepEqual(seen,rows);
    assert.equal(p.viewportPage(-100,count),0);
    assert.equal(p.viewportPage(Infinity,count),0);
    assert.equal(p.viewportPage(99999,count),Math.ceil(count/24)-1);
  }
});
const candidateHeader = readFileSync(new URL('ets/components/ime/ImeHeaderBar.ets', root), 'utf8');
test('expanded single-Han and locked rails retain source indices across both candidate paths', () => {
  const methods = ['baseLabels', 'isHanText', 'isSingleHanCandidate', 'visibleLabels'];
  const view = regressionProbe(methods.map(n => member(candidateHeader, n)).join('\n'), {
    session: { actorCandidateLabel: row => row.text, nativeRail: () => false }
  });
  const rows = Array.from({ length: 5000 }, (_, i) => ({ text: i % 2 ? '𠀀' : '词组', id: String(i + 1) }));
  Object.assign(view, { rows, words: rows.map(row => row.text), chinese: true, singleOnly: true, lockedRows: [] });
  for (const live of [false, true]) {
    Object.assign(view, { live, expanded: true, lockedPrefix: '' });
    const singles = view.visibleLabels();
    assert.equal(singles.length, 2500);
    assert.ok(singles.every((item, i) => item.index === 2 * i + 1 && item.text === rows[item.index].text));
    view.expanded = false;
    assert.equal(view.visibleLabels().length, 5000);
    assert.equal(view.visibleLabels()[0].text, '词组');
  }
  Object.assign(view, { expanded: true, lockedPrefix: 'he', rows: [
    { id: 't9:1', text: '何' }, { id: 'segment:rail:first:1', text: '𠀀' },
    { id: 'segment:rail:first:2', text: '何时' }, { id: 'segment:rail:first:3', text: '🙂' }
  ] });
  assert.deepEqual(Array.from(view.visibleLabels(), item => item.index), [1]);
  view.lockedPrefix = "he'shi"; view.singleOnly = false;
  view.rows = [{ id: 'segment:rail:2', text: '𠀀时' }, { id: 'segment:rail:3', text: '𠀀' }];
  assert.deepEqual(Array.from(view.visibleLabels(), item => item.index), [0]);
});

test('wide candidates wrap without clipping and the long draft caret stays in the viewport', () => {
  const wide = candidateHeader.slice(candidateHeader.indexOf('if (this.wide(item.text))'), candidateHeader.indexOf('} else {', candidateHeader.indexOf('if (this.wide(item.text))')));
  assert.ok(wide.includes('minHeight: 46'));
  assert.doesNotMatch(wide, /\.maxLines\(|\.textOverflow\(/);
  const methods = ['followCaret', 'boundaries', 'caretX', 'charAdvance', 'contentWidth'];
  const view = regressionProbe(methods.map(n => member(candidateHeader, n)).join('\n'));
  const draft = '字𠀀'.repeat(500);
  Object.assign(view, { draft, displayMap: () => ({ display: draft }), charWidths: [19, 15], pillScroll: 0,
    pinyinScroller: { scrollTo: ({ xOffset }) => { view.pillScroll = xOffset; } } });
  assert.equal(view.boundaries().length, 1001);
  for (const width of [64, 160, 320]) {
    view.pillViewport = width;
    for (const position of [500, 1000, 999, 1, 0]) {
      view.caretAt = () => position;
      view.followCaret();
      const x = view.caretX() - view.pillScroll;
      assert.ok(x >= 1 && x <= width - 1, `caret ${position} at ${width}vp`);
      assert.ok(view.pillScroll >= 0 && view.pillScroll <= view.contentWidth() - width);
    }
  }
});
test('number pad sends an ASCII decimal through both writers, never the localized punctuation key', () => {
  const calls = [];
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`export class Probe { ${member(session, 'insertDecimal', '')} }`,
    {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText, {exports});
  const probe = Object.assign(new exports.Probe(), { playKeySound() {}, insert: text => calls.push([text]) });
  probe.insertDecimal();
  probe.live = { input: (...args) => calls.push(args) };
  probe.insertDecimal();
  probe.liveQuarantined = true;
  probe.insertDecimal();
  assert.deepEqual(calls, [['.'], ['.', true]]);
  const symbolKeyboard = readFileSync(new URL('ets/components/ime/ImeSymbolKeyboard.ets', root), 'utf8');
  assert.ok(symbolKeyboard.includes("this.numericKey('.', ImeMetrics.DIGIT, true, () => session.insertDecimal())"));
  assert.ok(panel.includes("import { ImeSymbolKeyboard, ImeSymbolBar } from '../components/ime/ImeSymbolKeyboard'"));
  assert.ok(panel.includes("ImeSymbolKeyboard({ panel: $panel, h: this.keyHeight() })"));
  assert.ok(session.includes("insertDecimal(): void {\n    if (this.liveQuarantined) return;\n    if (!this.live) { this.insert('.'); return; }"));
  assert.ok(session.includes("this.live.input('.', true);"));
});
test('decimal goes through actor claim and host write, not just a draft edit', async () => {
  const exports = {};
  vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/imeactor/ImeLiveController.ts',root),'utf8'), {
    compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}
  }).outputText, {exports,require:()=>p,clearTimeout,setTimeout});
  for (const digits of ['', '12']) {
    let pending, composition, host = '';
    const snapshot = {state:{document_revision:'1',selection:{start:0,end:0}},before:'',after:''};
    const native = async (op,handle,payload) => {
      if (op==='dispatch') {
        const cmd=JSON.parse(payload).command;
        if (cmd.command==='refresh_context') composition=cmd.composition;
        if (cmd.command==='lock_and_commit' && cmd.candidate==='0') pending={kind:'commit',token:'1',text:composition,consume_end:composition.length};
      }
      return JSON.stringify({ok:true,write:op==='take'?pending:undefined,response:'{"events":[]}'});
    };
    const port = {capture:async()=>snapshot,execute:async(grant,claim)=>{
      if (await claim(snapshot)) host+=grant.text;
      return {outcome:'applied',snapshot,replaced:''};
    }};
    const live=new exports.ImeLiveController(native,port,async()=>[],()=>{},()=>{});
    live.raw=digits;
    const probe=regressionProbe(member(session,'insertDecimal',''));
    Object.assign(probe,{live,playKeySound(){}}); probe.insertDecimal(); await live.tail;
    assert.equal(host,digits+'.'); assert.equal(live.raw,'');
  }
});

test('OTP is contextual, bounded, ephemeral and never saved even from legacy history', () => {
  assert.equal(p.containsOtp('订单 123456'),false);
  assert.equal(p.containsOtp('验证码：001234，勿泄露'),true);
  const rows=p.structuredClipboard('验证码：001234，勿泄露',100);
  assert.equal(rows[0].value,'001234'); assert.equal(rows[0].expiresAt,120100);
  assert.ok(!rows[0].label.includes('001234'));
  const history=loadHistory(); history.add('验证码：001234，勿泄露');
  assert.equal(history.serialize(),'[]');
  history.add('验证码 A9B2C3');assert.equal(history.serialize(),'[]','unsupported OTP formats are still sensitive');
  assert.deepEqual(plain(p.structuredClipboard('验证码 A9B2C3',100)),[],'unsupported codes do not leak through a misleading redacted preview');
  history.load(JSON.stringify([{id:'legacy',text:'OTP 001234',usedAt:1,pinned:true}]));
  assert.equal(history.serialize(),'[]');
});
test('bare numeric short codes use conservative ephemeral treatment, never permanent history', () => {
  const history=loadHistory();history.add('001234');assert.equal(history.serialize(),'[]');
  const rows=p.structuredClipboard('001234',100);
  assert.equal(rows[0].value,'001234');assert.ok(rows[0].label.includes('请核对'));
  assert.equal(rows[0].expiresAt,120100);
  assert.equal(p.containsOtp('订单 123456'),false,'unrelated prose is not confidently labeled OTP');
});
test('URL is an opaque literal: preserve query, escapes and zeros; reject credentials and unsafe schemes', () => {
  const url='https://example.com/a%2Fb?q=00123&x=%26#part';
  assert.equal(p.structuredClipboard(url,0)[0].value,url);
  for(const text of ['javascript:alert(1)','file:///private','https://user:secret@example.com/','https://example.com/\nsecret']) {
    assert.ok(!p.structuredClipboard(text,0).some(row=>row.kind==='url'),text);
  }
});
test('parcel suggestions require explicit context, preserve leading zeros, never request network', () => {
  assert.equal(p.structuredClipboard('运单号：001234567890',10)[0].value,'001234567890');
  assert.ok(!p.structuredClipboard('001234567890',10).some(row=>row.kind==='parcel'));
  assert.ok(!p.structuredClipboard('快递单号：123',10).some(row=>row.kind==='parcel'));
  assert.ok(!p.structuredClipboard('快递单号：'+ '1'.repeat(23),10).some(row=>row.kind==='parcel'));
  assert.ok(!/fetch\(|http\.createHttp|nativeHost/.test(member(session,'offerClipboardSuggestions')));
});
test('redaction removes code, phone, email and URL parameter values but never mutates original', () => {
  const original='验证码 001234 联系 13812345678 mail@example.com https://example.com/?token=secret&code=987654';
  const redacted=p.redactClipboard(original);
  for(const secret of ['001234','13812345678','mail@example.com','secret','987654']) assert.ok(!redacted.includes(secret));
  assert.ok(original.includes('001234'));
  assert.ok(p.structuredClipboard(original,0).length<=3);
  assert.deepEqual(plain(p.structuredClipboard('x'.repeat(16385),0)),[]);
});
test('production suggestion consumption is one-shot and rejects expiry, revocation and old-dialog ABA', () => {
  const {probe,timers,writes,tick}=suggestionProbe();
  probe.offerClipboardSuggestions('验证码：001234'); const first=probe.clipboardSuggestions[0].id;
  probe.offerClipboardSuggestions('验证码：005678'); const second=probe.clipboardSuggestions[0].id;
  assert.notEqual(first,second); probe.useClipboardSuggestion(first); assert.deepEqual(writes,[]);
  probe.useClipboardSuggestion(second); probe.useClipboardSuggestion(second); assert.deepEqual(writes,['005678']);
  probe.offerClipboardSuggestions('验证码：001234'); const expired=probe.clipboardSuggestions[0].id;
  tick(121000); probe.useClipboardSuggestion(expired); assert.deepEqual(writes,['005678']);
  probe.offerClipboardSuggestions('验证码：001234'); probe.allowed=false;
  probe.useClipboardSuggestion(probe.clipboardSuggestions[0].id); assert.deepEqual(writes,['005678']);
  timers.at(-1)(); assert.equal(probe.clipboardSuggestions.length,0);
});
test('suggestions cannot cross a queue/editor lease change even while FULL stays enabled', () => {
  const {probe,writes}=suggestionProbe();
  probe.offerClipboardSuggestions('验证码 001234'); const id=probe.clipboardSuggestions[0].id;
  probe.lease++; probe.useClipboardSuggestion(id); assert.deepEqual(writes,[]);
  assert.equal(probe.clipboardSuggestions.length,0);
});
test('anonymous presentation counters measure callback application, never claim actual display', () => {
  const batch=new p.PresentationBatch(); const frames=[];
  batch.setScheduler(fn=>frames.push(fn));
  batch.offer(()=>{});batch.offer(()=>{});frames.shift()();
  batch.offer(()=>{});batch.cancel();frames.shift()();
  assert.deepEqual(Array.from(batch.diagnostics()),[3,1,1,1]);
  const copy=batch.diagnostics();copy[0]=99;assert.equal(batch.diagnostics()[0],3);
  assert.ok(session.includes('回调应用不代表实际像素呈现'));
});
test('actor candidates require explicit unknown span and intact semantic identity before dispatch', () => {
  const exports={}; const writes=[];
  const code=`export class Probe {
    liveQuarantined=false;liveRows=[];live={choose:row=>writes.push(row.text)};playKeySound(){}
    ${member(session,'selectActorCandidate','')}
  }`;
  vm.runInNewContext(ts.transpileModule(code,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,{exports,...p,writes});
  const probe=new exports.Probe();
  const row={id:'1',text:'候选',revision:'2',source:'actor:candidate',consumeStart:-1,consumeEnd:-1};
  row.contentKey=p.candidateContentKey(row.source,row.id,row.text,-1,-1);
  probe.liveRows=[row];probe.selectActorCandidate({...row});assert.deepEqual(writes,[],'foreign object is not authority');
  row.consumeEnd=2;probe.selectActorCandidate(row);assert.deepEqual(writes,[],'cannot invent native span');
  row.consumeEnd=-1;row.contentKey='forged';probe.selectActorCandidate(row);assert.deepEqual(writes,[]);
  row.contentKey=p.candidateContentKey(row.source,row.id,row.text,-1,-1);
  probe.selectActorCandidate(row);assert.deepEqual(writes,['候选']);
});
test('common emoji, supplementary Hanzi and combining marks retain actor code-point boundaries', () => {
  const text='a\u0301👩🏽‍💻🇨🇳𠀀';
  assert.deepEqual(plain(p.draftRuns(text)).map(row=>row.text),['a\u0301','👩🏽‍💻','🇨🇳','𠀀']);
  const bounds=[0,...p.draftRuns(text).map(row=>row.end)]; let cursor=0;
  for(const expected of bounds.slice(1)){cursor=p.draftStep(text,cursor,1);assert.equal(cursor,expected);}
  assert.equal(p.draftStep(text,-1,-1),bounds.at(-2));
  assert.equal(p.draftStep(text,0,-1),0);
});
test('queued draft cursor stepping uses latest actor cursor rather than a stale UI snapshot', async () => {
  const exports={};
  vm.runInNewContext(ts.transpileModule(readFileSync(new URL('ets/imeactor/ImeLiveController.ts',root),'utf8'),
    {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,{exports,console,Promise,Date,Array,JSON,Math,require: id => { if (id === '../inputmethod/FrontendPolicy') return p; assert.equal(id,'../inputmethod/NativePinyin'); return nativePinyin; }});
  const controller=new exports.ImeLiveController(async()=>{throw Error('no native needed');},{},async()=>[],()=>{},()=>{});
  controller.raw='a\u0301👩🏽‍💻b';controller.draftCursor=0;controller.knownDocumentRevision='doc';
  controller.capture=async()=>({state:{document_revision:'doc'}});controller.query=async()=>{};
  controller.moveCursor(1);controller.moveCursor(1);await controller.tail;
  assert.equal(controller.draftCursor,6,'both serialized operations advance, without splitting either cluster');
});
test('feedback recipes differentiate tap/function/selection/lock and reduced motion disables vibration', () => {
  assert.deepEqual(['tap','function','selection','lock','error'].map(intent=>p.feedbackDuration(intent,false)),[7,12,18,24,28]);
  for(const intent of ['tap','function','selection','lock','error'])assert.equal(p.feedbackDuration(intent,true),0);
});
test('clipboard delete confirmation pins IDs, rejects stale owners and never deletes on cancel', () => {
  // Real component moved from InputMethodPanel to ImeClipboard (see
  // harmony/entry/src/main/ets/components/ime/ImeClipboard.ets): extract its
  // real confirm/settle/consume methods and real onClick wiring, driven via
  // the inline removal prompt options (primaryButton=取消,
  // secondaryButton=删除/清空). Fake session below is test-only surface.
  const clipboard = readFileSync(new URL('ets/components/ime/ImeClipboard.ets', root), 'utf8');
  assert.ok(clipboard.includes('.onClick(() => this.confirmClipboardRemoval(item.id))'), 'single-delete onClick in ImeClipboard actions');
  assert.ok(clipboard.includes('.onClick(() => this.confirmClipboardRemoval())'), 'clear-all onClick in ImeClipboard header');
  const exports={};const dialogs=[];const calls=[];let historyEpoch = 1;let editorEpoch = 7;
  vm.runInNewContext(ts.transpileModule(`export class Probe {
    frontendEpoch=1;clipboardHistoryReady=true;entries=[{id:'a'},{id:'b'}];
    panel='剪贴板';phrases=false;removalSeq=0;pendingRemovalSeq=0;lease=0;
    ${member(clipboard,'settlePendingRemoval')}
    ${member(clipboard,'consumePendingRemoval')}
    ${member(clipboard,'confirmClipboardRemoval')}
    ${member(clipboard,'aboutToDisappear','')}
  }`,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,session:{clipboardHistoryEpoch:()=>historyEpoch,bindingVersion:()=>editorEpoch,deleteClipboardItem:id=>calls.push(['delete',id]),clearClipboardHistory:ids=>calls.push(['clear',Array.from(ids)]),setClipboardPanelVisible:()=>{},cancelClipboardPreview:()=>{}}});
  const probe=new exports.Probe();
  Object.defineProperty(probe,'removalPrompt',{set(value){if(value) dialogs.push(value)}});
  // Page guard at ask time: wrong panel never opens a dialog.
  probe.panel='';probe.confirmClipboardRemoval('a');assert.equal(dialogs.length,0);probe.panel='剪贴板';
  probe.confirmClipboardRemoval();assert.deepEqual(calls,[]);
  dialogs.at(-1).primaryButton.action();assert.deepEqual(calls,[]); /* cancel settles pending token */
  /* Snapshot: fresh clear request pins ids present now; row added while dialog shows is excluded. */
  probe.confirmClipboardRemoval();probe.entries.push({id:'new'});dialogs.at(-1).secondaryButton.action();assert.deepEqual(calls,[['clear',['a','b']]]);
  probe.confirmClipboardRemoval('a');probe.frontendEpoch++;dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);
  probe.confirmClipboardRemoval('a');historyEpoch++;dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);
  /* Page switch while dialog shows rejects. */
  probe.confirmClipboardRemoval('a');probe.panel='';dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);probe.panel='剪贴板';
  /* Phrases sub-tab switch while dialog shows rejects. */
  probe.confirmClipboardRemoval('a');probe.phrases=true;dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);probe.phrases=false;
  /* Editor/session binding invalidation rejects. */
  probe.confirmClipboardRemoval('a');editorEpoch++;dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);
  /* Leaving the page (real aboutToDisappear) rejects. */
  probe.confirmClipboardRemoval('a');probe.aboutToDisappear();dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);
  /* Cancel then late confirm on same dialog is dead. */
  probe.confirmClipboardRemoval('a');dialogs.at(-1).primaryButton.action();dialogs.at(-1).secondaryButton.action();assert.equal(calls.length,1);
  probe.confirmClipboardRemoval('a');dialogs.at(-1).secondaryButton.action();assert.deepEqual(calls.at(-1),['delete','a']);
});
test('personal history read is gated again after queued persistence; revoke never starts the read', async () => {
  const exports={};const state=new Map([['editorVerified',true],['password',false]]);let reads=0;let release;
  const pending=new Promise(resolve=>{release=resolve;});
  const code=`export class Probe {
    clipboardLoaded=false;client={};allowed=true;clipboardRead=0;settingsWrites=pending;
    cloudSettings={get:async()=>{read();return '[]';}};
    fullAccess(){return this.allowed;}restrictedGrant(){return {}; }grantValid(){return this.allowed;}
    ${member(session,'loadClipboardHistory')}
  }`;
  vm.runInNewContext(ts.transpileModule(code,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,pending,read:()=>reads++,ClipboardHistory:class{},imeStorage:{get:key=>state.get(key),setOrCreate:(key,value)=>state.set(key,value)}});
  const probe=new exports.Probe();const done=probe.loadClipboardHistory();probe.allowed=false;release();await done;
  assert.equal(reads,0);assert.equal(probe.clipboardLoaded,false);
});
function settingsProbe() {
  const exports = {}; const state = new Map();
  const ast = ts.createSourceFile('session.ts', session, ts.ScriptTarget.Latest, true);
  const input = ast.statements.find(n => ts.isClassDeclaration(n) && n.name?.text === 'InputSession');
  const names = ['attach', 'loadClipboardHistory', 'prepareClipboardHistory', 'saveClipboard', 'resetClipboardHistory',
    'deleteClipboardItem', 'pinClipboardItem', 'clearClipboardHistory', 'clearClipboardSuggestions', 'canMutateClipboard', 'writeSetting'];
  const code = `export class Probe {
    generation=0; settingsWrites=Promise.resolve(); settingKeysInFlight=new Set(); clipboardRead=0; clipboardHistoryRevision=0; clipboardHistoryLoadEpoch=0; clipboardHistoryRetry=0; clipboardEpoch=-1; clipboardLoaded=false; clipboardLoading=undefined; clipboardPanelVisible=false; modeEpoch=0; queueEpoch=0; focusId=0; idiomRefreshSeq=0; medicalRefreshSeq=0; fuzzyLegacyMask=undefined; activeFuzzyGroups=[]; fuzzyGroupsLoaded=false; clipboardPendingText=''; sound=undefined; rimeSession='';
    fullAccess(){return true;} restrictedGrant(){return {generation:this.generation};}
    grantValid(grant){return grant.generation===this.generation;}
    detach(){this.generation++;this.client=undefined;this.cloudSettings=undefined;this.settingKeysInFlight.clear();this.resetClipboardHistory();}
    resetObservation(){} resetCandidates(){} refreshClipboard(){} maybeStartLive(){} cancelClipboardPreview(){} resetKeyboardUi(){} cancelVoice(){} cancelFrontend(){} stopClipboardPoll(){} prewarmKeySound(){} toolbarSlots(slots){const r=[];for(let i=0;i<4;i++){const id=slots[i]||'';r.push(this.toolbarActionAllowed(id)&&!r.includes(id)?id:'');}return r;}
    toolbarActionAllowed(){return true;} readAttributes(){return new Promise(()=>{});} mayManageLocalClipboard(){return this.fullAccess() && this.client !== undefined && this.clipboardLoaded;} clipboardAutoReadEnabled(){return true;} clipboardLongTermGranted(){return false;}
    ${input.members.filter(n => names.includes(n.name?.getText(ast))).map(n => n.getText(ast)).join('\n')}
  }`;
  vm.runInNewContext(ts.transpileModule(code, {compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports, console, clearTimeout, ClipboardHistory:loadHistory().constructor, idiomFocusChanged(){}, medicalFocusChanged(){}, openImePreferences:async (context, name) => context.store, IME_CLIPBOARD_EPOCH_KEY:'clipboard_history_epoch', IME_CLIPBOARD_HISTORY_KEY:'clipboard_history', ...fuzzyPinyin, ...imeTools, JSON, Math, Set, Promise,
      preferences:{removePreferencesFromCache:async()=>{}, getPreferences:async context=>context.store},
      ImeSecurityPolicy:{normalize:value=>value,status:()=>''}, IME_SECURITY_UNKNOWN:0,
      inputMethodEngine:{ENTER_KEY_TYPE_UNSPECIFIED:0},
      imeStorage:{get:key=>state.get(key),setOrCreate:(key,value)=>state.set(key,value)}});
  const probe = new exports.Probe();
  return { probe, state, attach: store => probe.attach({store, resourceManager:{getBooleanByName:()=>false}}, {}, {}) };
}
const tick = () => new Promise(resolve => setImmediate(resolve));
test('settings snapshot from a previous editor cannot publish after a newer attach', async () => {
  const { probe, state, attach } = settingsProbe();
  let release;
  const paused = new Promise(resolve => { release = resolve; });
  let waiting = false;
  attach({ has: async () => false, get: async (key, fallback) => {
    if (key === 'inkWidth') { waiting = true; return paused; }
    return key === 'mainInputMode' ? 'voice' : fallback;
  } });
  await tick();
  assert.equal(waiting, true, 'the first editor reached the suspended read');
  assert.equal(state.get('mainInputMode'), undefined, 'do not partially publish before snapshot completion');
  const fresh = { has: async () => false, get:async (key, fallback) => key === 'inkWidth' ? 5 : fallback };
  attach(fresh); await tick();
  assert.equal(state.get('inkWidth'), 5);
  release(8); await tick();
  assert.equal(state.get('inkWidth'), 5);
  assert.equal(state.get('mainInputMode'), 'text');
  assert.equal(probe.cloudSettings, fresh);
});

test('previous clipboard projection clears immediately; delete/pin/clear during delayed load cannot erase disk', async () => {
  const { probe, state, attach } = settingsProbe();
  const disk = JSON.stringify([{id:'old',text:'retained prose',usedAt:1,pinned:false}]);
  let release;
  const paused = new Promise(resolve => { release = resolve; });
  const writes = [];
  const store = { get: async (key, fallback) => key === 'clipboard_history' ? disk : fallback,
    has: async () => true, put: async (...args) => writes.push(args), flush: async () => {} };
  const verify = () => { state.set('editorVerified', true); state.set('password', false); };
  attach(store); await tick(); verify(); await probe.loadClipboardHistory();
  assert.equal(state.get('clipboardItems')[0].text,'retained prose');
  const next = { ...store, get: async (key, fallback) => key === 'clipboard_history' ? await paused : fallback };
  attach(next);
  assert.deepEqual(plain(state.get('clipboardItems')), []);
  assert.equal(state.get('clipboardHistoryReady'), false);
  await tick(); verify();
  const loading = probe.loadClipboardHistory(); await tick();
  const before = probe.clipboardRead;
  probe.deleteClipboardItem('old'); probe.pinClipboardItem('old'); probe.clearClipboardHistory();
  assert.equal(probe.clipboardRead, before);
  assert.deepEqual(writes, []);
  release(disk); await loading;
  assert.equal(state.get('clipboardHistoryReady'), true);
  assert.equal(state.get('clipboardItems')[0].text,'retained prose');
  probe.deleteClipboardItem('old'); await probe.settingsWrites;
  assert.deepEqual(writes.at(-1), ['clipboard_history', '[]']);
});

test('panel settings queue restores dirty failed writes before flushing the next key', async () => {
  const { probe, state, attach } = settingsProbe();
  const disk = new Map([['key_sound', false], ['key_font_size', 22]]);
  const cached = new Map(disk);
  let fail = true;
  const store = { has: async key => cached.has(key), get: async (key, fallback) => cached.get(key) ?? fallback,
    put: async (key, value) => cached.set(key, value), delete: async key => cached.delete(key),
    flush: async () => {
      if (fail) { fail = false; throw Error('write error'); }
      for (const [key, value] of cached) disk.set(key, value);
    } };
  attach(store); await tick();
  const publish = [];
  probe.writeSetting('key_sound', true, () => publish.push('sound'));
  probe.writeSetting('key_font_size', 26, () => publish.push('font'));
  assert.deepEqual(publish, []);
  await probe.settingsWrites;
  assert.deepEqual(publish, ['font']);
  assert.equal(disk.get('key_sound'), false);
  assert.equal(disk.get('key_font_size'), 26);
  assert.equal(state.get('keySound'), false);
});
test('pending clipboard read and rejection cannot recreate suggestions or status after frontend hide', async () => {
  for (const rejected of [false,true]) {
    const exports={}; const state=new Map([['editorVerified',true],['password',false]]);
    const timers=[]; const writes=[]; let resolveRead; let rejectRead; let extracted=0;
    const pending=new Promise((resolve,reject)=>{resolveRead=resolve;rejectRead=reject;});
    const code=`export class Probe {
      client={};candidateLease=0;clipboardSuggestions=[];suggestionSequence=0;suggestionTimer=-1;
      cloudEpoch=0;presentation={cancel(){}};actorPresentation={cancel(){}};segmentHandles=new Set();candidateTimer=-1;cloudTimer=-1;
      ${member(session,'endDeletePress','')}
      ${member(session,'cancelClipboardPreview','')}
      requireFullAccess(){return true;}restrictedGrant(){return {};}grantValid(){return true;}
      insertRestrictedClipboard(text){writes.push(text);}
      ${member(session,'pasteClipboard','')}
      ${member(session,'cancelFrontend','')}
      ${member(session,'clearClipboardSuggestions')}
      ${member(session,'offerClipboardSuggestions')}
    }`;
    vm.runInNewContext(ts.transpileModule(code,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
      {exports,...p,writes,pasteboard:{getSystemPasteboard:()=>({getData:()=>pending})},
        setTimeout:fn=>{timers.push(fn);return timers.length;},clearTimeout:()=>{},
        imeStorage:{get:key=>state.get(key),setOrCreate:(key,value)=>state.set(key,value)}});
    const probe=new exports.Probe(); probe.pasteClipboard(true); probe.cancelFrontend();
    state.set('clipboardStatus','hidden');
    if(rejected) rejectRead(Error('late rejection'));
    else resolveRead({getPrimaryText:()=>{extracted++;return '验证码 001234';}});
    for(let i=0;i<8;i++) await Promise.resolve();
    assert.equal(extracted,0,'revoked read must not even extract private text');
    assert.equal(probe.clipboardSuggestions.length,0);assert.equal(probe.suggestionGrant,undefined);
    assert.equal(timers.length,0);assert.deepEqual(writes,[]);assert.equal(state.get('clipboardStatus'),'hidden');
  }
});
test('structured actor paste stays with the sole actor writer and never enters the decoder', () => {
  const exports={};const writes=[];const state=new Map([['chinese',true]]);
  vm.runInNewContext(ts.transpileModule(`export class Probe {
    liveQuarantined=false;live={hasDraft:()=>false,insertLiteral:text=>writes.push(text)};
    grantValid(){return true;}playKeySound(){}rimeOperation(){throw Error('must not call Rime');}
    perform(){throw Error('must not use legacy host writer');}
    ${member(session,'insertRestrictedClipboard')}
  }`,{compilerOptions:{target:ts.ScriptTarget.ES2022,module:ts.ModuleKind.CommonJS}}).outputText,
    {exports,writes,imeStorage:{get:key=>state.get(key),setOrCreate:(key,value)=>state.set(key,value)}});
  const probe=new exports.Probe();probe.insertRestrictedClipboard('001234',{});assert.deepEqual(writes,['001234']);
  probe.live.hasDraft=()=>true;probe.insertRestrictedClipboard('blocked',{});assert.deepEqual(writes,['001234']);
});
test('native permission, reduced motion, privacy UI and explicit import guards remain in production', () => {
  assert.ok(readFileSync(new URL('module.json5',root),'utf8').includes('ohos.permission.VIBRATE'));
  const clipboard = readFileSync(new URL('ets/components/ime/ImeClipboard.ets', root), 'utf8');
  const functionPanels = readFileSync(new URL('ets/components/ime/ImeFunctionPanels.ets', root), 'utf8');
  assert.ok(clipboard.includes('PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE, buttonType: ButtonType.Capsule })'));
  assert.ok(clipboard.includes('session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)'));
  assert.ok(functionPanels.includes("import { ImeClipboard } from './ImeClipboard'"));
  assert.ok(functionPanels.includes("else if (this.panel === '剪贴板') { ImeClipboard({ panel: $panel }) }"));
  assert.ok(panel.includes("import { ImeFunctionPanels, ImeKeyboardResizeOverlay, ImeVoice, AssistantPanel, RemoteComputerPanel } from '../components/ime/ImeFunctionPanels'"));
  assert.ok(panel.includes('ImeFunctionPanels({ panel: $panel, raisedPanel: $raisedPanel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })'));
  // Permission denial preserved in production session, not in split UI: failure does not grant/read.
  const grant = member(session,'grantClipboardFromPasteButton','');
  assert.ok(grant.includes('if (!success) {'));
  assert.ok(grant.includes("imeStorage.setOrCreate('clipboardStatus', errorMessage ? '剪贴板授权失败：' + errorMessage : '未读取系统剪贴板，可继续使用本地记录');"));
  assert.ok(grant.includes("if (!this.fullAccess()) { imeStorage.setOrCreate('clipboardStatus', '基础模式：系统剪贴板不可用'); return; }"));
  assert.ok(grant.includes("if (!this.client || imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) {"));
  assert.ok(grant.includes('this.clipboardSessionGranted = true;'));
  assert.ok(grant.includes('this.readClipboard(true);'));
  const paste = member(session,'pasteClipboard','');
  assert.ok(paste.includes("if (!this.requireFullAccess('剪贴板') || imeStorage.get<boolean>('password') ||"));
  assert.ok(paste.includes("(previewOnly && !imeStorage.get<boolean>('editorVerified'))) return;"));
  assert.ok(session.includes("privacyRestricted():boolean{try{return inputMethodEngine.getInputMethodAbility().getSecurityMode()!==inputMethodEngine.SecurityMode.FULL;}catch(_){return true;}}"));
  assert.ok(member(session,'cancelFrontend','').includes('clearClipboardSuggestions()'));
  assert.ok(member(session,'stopClipboardWatch').includes('clearClipboardSuggestions()'));
  for(const match of panel.matchAll(/\.animation\(\{ duration: ([^,]+)/g)) assert.ok(match[1].includes('reducedMotion'));
  const headerBar = readFileSync(new URL('ets/components/ime/ImeHeaderBar.ets', root), 'utf8');
  assert.ok(headerBar.includes(".animation({ duration: this.reducedMotion ? 0 : 180,"));
  assert.ok(panel.includes("import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'"));
});

// --- Qwerty enter-key tap wiring, commitRawPreedit, preedit-display tap ---
// Source facts verified against the linked harmony tree (2026 re-check):
//  * ImeQwertyKeyboard.ets splitBottomRight(): the enter cap is
//    `tap: () => session.enter()` (split path); the non-split path delegates
//    to ImeBottomRow in ImeKey.ets, also `tap: () => session.enter()`.
//  * ImeKey (ImeKey.ets) real tap path (no arbiter): touch(Up) ->
//    finish(false) -> tapKey() -> this.tap(). Down alone never fires tap.
//  * InputSession.commitRawPreedit(expectedPreedit) still exists: it gates on
//    preeditActionRevision (exact match with stored 'preedit' plus chinese/
//    rimeReady/idle/...), then rimeOperation('external', revision+'@'+raw).
//  * The preedit display (ImeHeaderBar.pinyinBar) has NO commit semantics:
//    its .onTouch -> pillTouch() only repositions the caret via
//    session.movePreeditCursor(raw); a drag >10vp or Cancel aborts.
const TouchTypeMock = { Down: 0, Move: 1, Up: 2, Cancel: 3 };

test('Qwerty enter cap real tap handling (ImeKey touch->finish->tapKey->tap) calls session.enter', () => {
  const qwerty = readFileSync(new URL('ets/components/ime/ImeQwertyKeyboard.ets', root), 'utf8');
  const imeKey = readFileSync(new URL('ets/components/ime/ImeKey.ets', root), 'utf8');
  // Wiring in the real Qwerty split layout: extract the exact arrow literal
  // from splitBottomRight and evaluate it against a spy session, so the
  // tap callback under test is the production source text, not a retype.
  const splitRegion = qwerty.slice(qwerty.indexOf('@Builder splitBottomRight()'), qwerty.indexOf('@Builder splitHalf'));
  const arrowMatch = splitRegion.match(/tap: (\(\) => session\.enter\(\))/);
  assert.ok(arrowMatch, 'split enter cap wires tap to session.enter in ImeQwertyKeyboard.ets');
  const enterCalls = [];
  const spySession = { enter: (...args) => enterCalls.push(args), bindingVersion: () => 7 };
  const tapFromSource = new Function('session', `return (${arrowMatch[1]})`)(spySession);
  // Real ImeKey tap machinery extracted verbatim: touch/finish/tapKey/disarmHold.
  const code = ['touch', 'finish', 'tapKey', 'disarmHold'].map(n => member(imeKey, n)).join('');
  assert.ok(code.includes('this.tapKey()') && code.includes('this.tap()'), 'ImeKey finish->tapKey->tap chain');
  const makeProbe = () => {
    const probe = regressionProbe(code, { session: spySession, TouchType: TouchTypeMock, activeHoldCancels: new Set(), console, setTimeout, clearTimeout });
    Object.assign(probe, {
      arbiter: undefined, modeTap: false, modeOpen: false, modeGuardUntil: 0, capPressed: false,
      pressed: false, pointer: -1, timer: -1, consumed: false, dragging: false, sliding: false,
      deleteSteps: -1, deleteToken: -1, owner: -1, ignoreGesture: false, label: '↵', hold: '',
      live: false, startX: 0, start: 0, alternate: '', tap: tapFromSource,
    });
    return probe;
  };
  const touchEvent = (type, x = 10, y = 10) => ({
    type, changedTouches: [{ id: 1, x, y, windowX: x, windowY: y }], touches: [{ id: 1 }], stopPropagation() {},
  });
  // Down alone must not fire; the subsequent Up (real tap completion) must
  // route exactly once through finish(false)->tapKey()->tap()->session.enter().
  const probe = makeProbe();
  probe.touch(touchEvent(TouchTypeMock.Down));
  assert.deepEqual(enterCalls, [], 'Down alone does not call session.enter');
  probe.touch(touchEvent(TouchTypeMock.Up));
  assert.deepEqual(enterCalls, [[]], 'real tap path calls spy session.enter exactly once, no args');
  // Cancelled gesture never reaches tapKey.
  const cancelled = makeProbe();
  cancelled.touch(touchEvent(TouchTypeMock.Down));
  cancelled.touch(touchEvent(TouchTypeMock.Cancel));
  assert.deepEqual(enterCalls, [[]], 'Cancel does not call session.enter');
});

test('commitRawPreedit passes external revision@raw for a valid preedit and zero-calls for a stale preedit', async () => {
  const raw = 'nihao';
  const makeSessionProbe = (store) => {
    const committed = [];
    const rimeCalls = [];
    const rimeRequest = async (op, sessionId, arg) => {
      rimeCalls.push([op, sessionId, arg]);
      assert.equal(sessionId, 'rime-session-1');
      if (op === 'external') return { commit: String(arg).split('@')[1] };
      return {}; // ack state: no commit, no input
    };
    const imeStorage = { get: k => store.get(k), setOrCreate: (k, v) => store.set(k, v) };
    // member() alone cannot extract rimeOperation: its signature contains a
    // default-parameter `{}` before the body, so locate `): void {` instead.
    const voidMember = name => {
      const start = session.indexOf(`  private ${name}(`); assert.ok(start >= 0, name);
      const brace = session.indexOf('): void {', start); assert.ok(brace >= 0, name);
      let end = brace + 9, depth = 1;
      for (; depth; end++) { if (session[end] === '{') depth++; if (session[end] === '}') depth--; }
      return session.slice(start, end);
    };
    const code = [member(session, 'commitRawPreedit', ''), member(session, 'preeditActionRevision'),
      voidMember('rimeOperation'), member(session, 'reserveEdit')].join('');
    assert.ok(code.includes("this.rimeOperation('external', revision.toString() + '@' + raw"), 'commitRawPreedit external payload in source');
    const probe = regressionProbe(code, { imeStorage, rimeRequest, console, setTimeout, clearTimeout });
    Object.assign(probe, {
      live: undefined, liveQuarantined: false, client: {}, generation: 0, queueEpoch: 0,
      queue: Promise.resolve(), pendingEdits: 0, encoding: raw, compositionDigits: '',
      rimeSession: 'rime-session-1', candidateRevision: 7, t9Digits: '', published: [],
      publish(state) { this.published.push(state); },
      privacyRestricted: () => true,
      writeText: async (_client, text) => { committed.push(text); return true; },
    });
    return { probe, committed, rimeCalls };
  };
  const validStore = new Map(Object.entries({ preedit: raw, chinese: true, rimeReady: true, voicePhase: 'idle' }));
  const valid = makeSessionProbe(validStore);
  valid.probe.commitRawPreedit(raw);
  await valid.probe.queue;
  assert.deepEqual(valid.rimeCalls, [
    ['external', 'rime-session-1', '7@' + raw],
    ['ack', 'rime-session-1', undefined],
  ], 'external receives revision@raw verbatim, then ack');
  assert.deepEqual(valid.committed, [raw], 'host write receives the raw encoding from rime commit');
  // Stale/expired preedit: preeditActionRevision returns -1 on mismatch, so
  // commitRawPreedit returns before any rimeOperation/external call.
  const staleStore = new Map(Object.entries({ preedit: raw, chinese: true, rimeReady: true, voicePhase: 'idle' }));
  const stale = makeSessionProbe(staleStore);
  stale.probe.compositionDigits = '3';
  stale.probe.commitRawPreedit('henhao'); // old preedit user saw earlier
  await stale.probe.queue;
  assert.deepEqual(stale.rimeCalls, [], 'stale preedit: external receiver zero calls');
  assert.deepEqual(stale.committed, [], 'stale preedit: no host commit');
  assert.equal(stale.probe.compositionDigits, '3', 'stale preedit leaves composition untouched');
});

test('preedit display tap (pinyinBar pillTouch) only moves the caret, never commits or enters', () => {
  const headerBar = readFileSync(new URL('ets/components/ime/ImeHeaderBar.ets', root), 'utf8');
  const headerRegion = headerBar.slice(headerBar.indexOf('export struct ImeHeaderBar'));
  assert.ok(headerRegion.includes('.onTouch((e: TouchEvent) => this.pillTouch(e))'), 'pinyinBar display area wires onTouch to pillTouch');
  const pillCode = member(headerRegion, 'pillTouch');
  assert.ok(pillCode.includes('session.movePreeditCursor(raw)'), 'pillTouch moves caret via session.movePreeditCursor');
  assert.ok(!pillCode.includes('session.enter') && !pillCode.includes('commitRawPreedit'), 'pillTouch has no commit/enter semantics in source');
  const moved = [];
  const spied = { movePreeditCursor: raw => moved.push(raw), enter: () => { throw Error('display tap must not enter'); } };
  const code = ['pillTouch', 'boundaries', 'charAdvance', 'displayMap'].map(n => member(headerRegion, n)).join('');
  const probe = regressionProbe(code, { session: spied, TouchType: TouchTypeMock, pinyinDisplayMap: display.pinyinDisplayMap, console });
  Object.assign(probe, {
    draft: 'nihao', charWidths: [], mapCache: null, mapFor: '', pillDownX: -1, pillDownY: -1,
    tappedBoundary: -1, editing: false,
    pinyinScroller: { currentOffset: () => ({ xOffset: 0, yOffset: 0 }) },
  });
  const tapAt = (downX, upX, upType = TouchTypeMock.Up) => {
    probe.pillTouch({ type: TouchTypeMock.Down, changedTouches: [{ x: downX, y: 5 }] });
    probe.pillTouch({ type: upType, changedTouches: [{ x: upX, y: 6 }] });
  };
  // Display is "ni'hao"; boundaries are [2,13,24,31.5,...] (11vp/char, 7.5 for ').
  // Tap at x=25 (within 10vp of Down) snaps to boundary 2 -> displayToRaw[2]=2.
  probe.pillTouch({ type: TouchTypeMock.Down, changedTouches: [{ x: 24, y: 5 }] });
  probe.pillTouch({ type: TouchTypeMock.Up, changedTouches: [{ x: 25, y: 6 }] });
  assert.deepEqual(moved, [2], 'tap on preedit display moves caret to raw position 2');
  assert.equal(probe.tappedBoundary, 2);
  assert.equal(probe.editing, true);
  // A drag beyond 10vp is a scroll, not a tap: no caret move.
  tapAt(10, 40);
  assert.deepEqual(moved, [2], 'drag >10vp does not move the caret');
  // Cancel aborts the pending tap.
  probe.pillTouch({ type: TouchTypeMock.Down, changedTouches: [{ x: 24, y: 5 }] });
  probe.pillTouch({ type: TouchTypeMock.Cancel, changedTouches: [{ x: 24, y: 5 }] });
  assert.deepEqual(moved, [2], 'Cancel does not move the caret');
  const finger = (type, id, count = 1) => probe.pillTouch({ type,
    touches: Array.from({ length: count }, (_, i) => ({ id: i })), changedTouches: [{ id, x: 2, y: 5 }] });
  finger(TouchTypeMock.Down, 0);
  probe.pillTouch({ type: TouchTypeMock.Cancel, changedTouches: [] });
  finger(TouchTypeMock.Up, 0, 0);
  assert.deepEqual(moved, [2], 'empty cancel invalidates a delayed up');
  finger(TouchTypeMock.Down, 0); finger(TouchTypeMock.Up, 1, 0);
  assert.deepEqual(moved, [2], 'a different finger cannot finish the tap');
  finger(TouchTypeMock.Down, 0); finger(TouchTypeMock.Down, 1, 2);
  finger(TouchTypeMock.Up, 1); finger(TouchTypeMock.Up, 0, 0);
  assert.deepEqual(moved, [2], 'two-finger contact cancels the tap');
  finger(TouchTypeMock.Down, 0); finger(TouchTypeMock.Up, 0, 0);
  assert.deepEqual(moved, [2, 0], 'fresh tap works after cancellation');
});

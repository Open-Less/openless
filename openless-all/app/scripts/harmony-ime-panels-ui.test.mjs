#!/usr/bin/env node
/** All utility panels: source-derived policy and safety/structure contracts.
 * These tests do not render ArkUI pixels or replace eventual device validation.
 */
import assert from 'node:assert/strict';
import { readdirSync, readFileSync } from 'node:fs';
import test from 'node:test';
import vm from 'node:vm';
import { deflateSync, inflateSync } from 'node:zlib';
import { createRequire } from 'node:module';
const ts = createRequire(import.meta.url)('typescript');

const source = readFileSync(new URL('../../harmony/entry/src/main/ets/pages/InputMethodPanel.ets', import.meta.url), 'utf8');
function member(name, text = source) {
  const start = text.search(new RegExp(`\\n  (?:private )?(?:async )?${name}\\(`));
  assert.ok(start >= 0, `${name} exists`);
  let index = text.indexOf('{', start);
  let depth = 0;
  for (; index < text.length; index++) {
    if (text[index] === '{') depth++;
    if (text[index] === '}' && --depth === 0) return text.slice(start, index + 1);
  }
  assert.fail(`unclosed member ${name}`);
}
const read = name => readFileSync(new URL(`../../harmony/entry/src/main/ets/${name}.ets`, import.meta.url), 'utf8');
function componentProbe(text, names, globals = {}) {
  const methods = names.map(name => member(name, text)).join('\n');
  const exports = {};
  vm.runInNewContext(ts.transpileModule(`export class Probe { ${methods} }`, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports, ...globals });
  return new exports.Probe();
}

test('local assistant waits for editor acknowledgement and never pre-deletes a draft', async () => {
  for (const polish of [true, false]) for (const mode of ['ok','false','reject','timeout','blur','changed','selection','different']) {
    const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
    const gate = Promise.withResolvers(); let writes = 0, deletes = 0, closed = 0, timer;
    const p = componentProbe(read('inputmethod/InputSession'), ['applyAssistantText','actorTranslationCommit','actorAiApply',
      'reserveEdit','publishStudio','restrictedGrant','grantValid'], { imeStorage,
      setTimeout: cb => { timer = cb; return 1; }, clearTimeout() {} });
    const selected = ['selection','different'].includes(mode);
    Object.assign(p, { generation: 1, translationRevision: 0, pendingEdits: 0, queue: Promise.resolve(),
      assistantDraft: '原文', assistantSelection: selected, assistantSource: '原文', selectionBegin: 0,
      selectionEnd: selected ? 2 : 0, observedText: mode === 'different' ? '别处' : '原文',
      privacyRestricted: () => false, fullAccess: () => true, canWriteInk: () => true,
      client: { getTextIndexAtCursorSync: () => 2, getForwardSync: () => '原文', deleteForwardSync: () => deletes++,
        insertTextSync() { throw Error('failed'); }, insertText() { writes++; return gate.promise; } } });
    const key = polish ? 'aiPreview' : 'preview'; imeStorage.set('actorStudio', { [key]: '结果' });
    const send = () => polish ? p.actorAiApply(selected, () => closed++) : p.actorTranslationCommit();
    send(); send(); await new Promise(setImmediate);
    assert.equal(deletes, 0); assert.equal(writes, mode === 'different' ? 0 : 1);
    assert.equal(imeStorage.get('actorStudio')[key], '结果'); assert.equal(closed, 0);
    if (mode === 'blur') p.generation++;
    if (mode === 'changed') imeStorage.set('actorStudio', { [key]: '新结果' });
    if (mode === 'timeout') timer();
    else if (mode === 'reject') gate.reject(Error('failed')); else gate.resolve(mode !== 'false');
    await p.queue; gate.resolve(true); await new Promise(setImmediate);
    const ok = ['ok','selection'].includes(mode);
    assert.equal(imeStorage.get('actorStudio')[key], ok ? '' : mode === 'changed' ? '新结果' : '结果');
    assert.equal(closed, Number(ok && polish)); assert.equal(p.pendingEdits, 0);
    const panel = componentProbe(read('components/ime/panels/AssistantPanel'), ['writeNotice', 'displayText'], {});
    Object.assign(panel, { studio: imeStorage.get('actorStudio'), polish, cardEditing: true, cardText: '草稿' });
    const feedback = { false: '未写入，输入框拒绝', reject: '未确认，请核对输入框',
      timeout: '未确认，请核对输入框', different: '未写入，请检查选区' };
    assert.equal(panel.writeNotice(), ok ? '已上屏' : feedback[mode] || '', mode);
    if (feedback[mode]) assert.equal(panel.displayText(), '结果');
    panel.live = true; assert.equal(panel.writeNotice(), '');
  }
});

test('late polish success and failure cannot overwrite a new draft or release another request', async () => {
  for (const action of ['edit', 'cancel', 'focus', 'private', 'translation']) for (const reject of [false, true]) {
    const requests = [], imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
    const p = componentProbe(read('inputmethod/InputSession'), ['actorAiGenerate', 'actorAiCancel', 'publishStudio',
      'setCardText', 'actorTranslationSource'], { imeStorage, AssistantFrame: class {}, AssistantFrameCommand: class {},
      InputSession: { ASSISTANT_LANGS: ['zh','en'] }, nativeHost: { invokeAsync() {
        const gate = Promise.withResolvers(); requests.push(gate); return gate.promise;
      } } });
    Object.assign(p, { generation: 1, polishRevision: 0, translationRevision: 0, context: {},
      privacyRestricted: () => !!p.private, assistantSourceText: () => p.cardText, localPolishText: () => '',
      localTranslateText: () => '译文' });
    imeStorage.set('actorStudio', { source: 'zh', target: 'en' });
    p.setCardText('旧'); p.actorAiGenerate('polish');
    if (action === 'edit') p.setCardText('新');
    if (action === 'cancel') p.actorAiCancel();
    if (action === 'focus') p.generation++;
    if (action === 'private') p.private = true;
    if (action === 'translation') p.actorTranslationSource();
    if (action === 'edit' || action === 'cancel') { p.actorAiGenerate('polish'); assert.equal(requests.length, 2); }
    if (action === 'cancel') { requests[1].resolve('{"ok":true,"value":"新结果"}'); await new Promise(setImmediate); }
    const before = imeStorage.get('actorStudio');
    if (reject) requests[0].reject(Error('failed')); else requests[0].resolve('{"ok":true,"value":"旧结果"}');
    await new Promise(setImmediate); assert.equal(imeStorage.get('actorStudio'), before, action);
    if (action === 'edit') {
      assert.equal(p.assistantBusy, true); requests[1].resolve('{"ok":true,"value":"新结果"}'); await new Promise(setImmediate);
    }
    if (requests.length === 2) assert.equal(imeStorage.get('actorStudio').aiPreview, '新结果');
    if (action === 'translation') assert.equal(before.preview, '译文');
  }
});

test('native scrolling appends stable selectable handles once and drops superseded pages', async () => {
  const imeStorage = new Map([['hasNext',true], ['voicePhase','idle'], ['expandedFilterPrefix','yi']]);
  imeStorage.setOrCreate = imeStorage.set;
  const rows = Array.from({length:135}, (_,i) => String.fromCodePoint(0x4e00+i));
  const offsets = [], picks = [];
  let gate;
  const p = componentProbe(read('inputmethod/InputSession'), ['loadMoreCandidates','reserveEdit','presentCandidates','selectCandidateHandle'], {
    imeStorage, candidateContentKey: JSON.stringify.bind(JSON), medicalFirstWordSync: () => '', sameStrings: () => false,
    candidateAuthorized: (handle, handles) => handles.includes(handle),
    async rimeRequest(op, session, arg) {
      assert.equal(op, 'candidates'); const offset = Number(arg.split('@')[0]); offsets.push(offset);
      if (gate) await gate.promise;
      return { session, revision:7, input:'yihao', candidateOffset:offset, candidates:rows.slice(offset,offset+32), candidateHasNext:offset+32<rows.length };
    }
  });
  Object.assign(p, {client:{}, generation:1, queueEpoch:1, queue:Promise.resolve(), pendingEdits:0, encoding:'yihao',
    rimeSession:'native:test', candidateRevision:7, nativeRailRevision:7, candidateBase:0, candidateLease:1,
    localCandidates:rows.slice(0,32), exposedCandidates:[], cloudChoices:[], nativeRail:()=>true,
    presentation:{offer: fn=>fn()}, playKeySound(){}, rimeOperation:(op,arg)=>picks.push([op,arg])});
  p.presentCandidates(p.localCandidates);
  const first = imeStorage.get('candidateHandles')[0];
  gate = Promise.withResolvers(); p.loadMoreCandidates(); await new Promise(setImmediate);
  p.candidateLease++; gate.resolve(); await p.queue; gate = undefined;
  assert.equal(p.localCandidates.length,32);
  p.exposedCandidates=[]; p.presentCandidates(p.localCandidates);
  const current = imeStorage.get('candidateHandles')[0];
  for (let i=0;i<5;i++) { p.loadMoreCandidates(); p.loadMoreCandidates(); await p.queue; }
  assert.deepEqual(offsets,[32,32,64,96,128]); assert.equal(imeStorage.get('hasNext'),false);
  assert.deepEqual(Array.from(imeStorage.get('expandedFilterCandidates')),rows);
  const handles=imeStorage.get('candidateHandles'); assert.equal(handles[0],current);
  assert.deepEqual(Array.from(handles,h=>h.text),rows);
  p.selectCandidateHandle(first); p.selectCandidateHandle(handles.at(-1));
  assert.deepEqual(picks,[['select_absolute','134@7']]);
});

test('native middle edit queries only the final spelling and preserves the prior draft on failure', async () => {
  const { NativePinyin } = await import('../../harmony/entry/src/main/ets/inputmethod/NativePinyin.ts');
  const calls = []; let fail = false;
  const decoder = new NativePinyin('native:test', async frame => {
    const { request, command } = JSON.parse(frame); calls.push(command.request.raw);
    if (fail) throw new Error('offline');
    return JSON.stringify({ok:true,response:JSON.stringify({request,events:[{event:'text_candidates',
      reply:{status:null,generation:'1',revision:'1',candidates:[]}}]})});
  },false,()=>false);
  const raw = 'womenzaibeijing'; let state;
  for (const ch of raw) state = await decoder.request('key',String(ch.charCodeAt(0)));
  calls.length=0;
  const imeStorage = new Map([['preedit',raw]]); imeStorage.setOrCreate=imeStorage.set;
  const p = componentProbe(read('inputmethod/InputSession'), ['rebuildEncoding','reserveEdit','finishPublish','rawFromEncodingCursor',
    'movePreeditCursor','preeditCursor','insertAtPreeditCursor'],
    {imeStorage, clearTimeout(){}, rimeRequest:(op,session,arg)=>decoder.request(op,arg)});
  Object.assign(p,{client:{},rimeSession:state.session,queue:Promise.resolve(),pendingEdits:0,encoding:raw,
    candidateRevision:state.revision,compositionDigits:'',prefetchCandidates:async s=>s.candidates,
    presentCandidates(){},nativeRail:()=>false,scheduleCloud(){}});
  const next = "women'zaibeijing";
  p.rebuildEncoding(next,6); await p.queue;
  assert.deepEqual(calls,[next]); assert.equal(p.encoding,next);
  await assert.rejects(decoder.request('replace_encoding',`${state.revision}@${raw}`));
  const before = await decoder.request('state'); fail=true;
  p.rebuildEncoding(raw,5); await p.queue;
  assert.equal(p.encoding,next); assert.deepEqual(await decoder.request('state'),before);
  assert.deepEqual(calls,[next,raw]);
  fail = false;
  for (const at of [5,6]) {
    p.movePreeditCursor(at);
    p.insertAtPreeditCursor('X');
    p.insertAtPreeditCursor('y');
    await p.queue;
    const expected = next.slice(0,at) + 'xy' + next.slice(at);
    assert.equal(p.encoding, expected);
    assert.equal(p.preeditCursor(), at + 2);
    assert.equal((await decoder.request('state')).input, expected);
    p.rebuildEncoding(next,at);
    await p.queue;
    assert.equal(p.encoding, next);
  }
  p.movePreeditCursor(6);
  p.rebuildEncoding(raw,5,'');
  await p.queue;
  assert.equal(p.encoding, raw);
  assert.equal(p.preeditCursor(),5);
  assert.equal(p.pendingEdits,0);
});

test('every displayed pinyin boundary round-trips through spaces and literal apostrophes', () => {
  const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
  const p = componentProbe(read('inputmethod/InputSession'),
    ['movePreeditCursor','preeditCursor','rawFromEncodingCursor'], { imeStorage });
  for (const display of ["xi'an", "wo men'zai bei jing", 'ni hao', "chang'an da jie", '']) {
    p.encoding = display.replaceAll(' ', '');
    imeStorage.set('preedit', display);
    for (let i = 0; i <= display.length; i++) {
      p.movePreeditCursor(i);
      const prefix = display.slice(0,i).replaceAll(' ', '');
      const at = p.preeditCursor();
      assert.equal(at, i === display.length ? -1 : prefix.length);
      assert.equal(imeStorage.get('draftCursor'), i === display.length ? -1 : i);
      const back = p.rawFromEncodingCursor(at);
      assert.equal(display.slice(0, back < 0 ? display.length : back).replaceAll(' ', ''), prefix);
    }
  }
});

test('rapid middle edits follow the previous successful edit, not the last painted draft', async () => {
  const imeStorage = new Map([['preedit','ni hao']]); imeStorage.setOrCreate = imeStorage.set;
  const gate = Promise.withResolvers(); let input = '', revision = 0;
  const p = componentProbe(read('inputmethod/InputSession'), ['insertAtPreeditCursor','preeditCursor','rebuildEncoding',
    'finishPublish','rawFromEncodingCursor','reserveEdit'], { imeStorage, clearTimeout() {},
    async rimeRequest(op, session, code) {
      input = op === 'clear' ? '' : input + String.fromCharCode(Number(code));
      return { input, preedit:input, revision:++revision, candidates:[] };
    } });
  Object.assign(p,{client:{}, rimeSession:'fixture', queue:Promise.resolve(), pendingEdits:0, encoding:'nihao',
    rimeCursorFor:2, compositionDigits:'', prefetchCandidates:()=>gate.promise, presentCandidates(){},
    nativeRail:()=>false, scheduleCloud(){} });
  p.insertAtPreeditCursor('m'); await new Promise(setImmediate);
  for (const ch of 'en') p.insertAtPreeditCursor(ch);
  gate.resolve([]); await p.queue;
  assert.equal(p.encoding,'nimenhao'); assert.equal(p.rimeCursorFor,5);
  p.rebuildEncoding('nimehao',4,''); p.rebuildEncoding('nimehao',4,''); p.insertAtPreeditCursor('a');
  await p.queue; assert.equal(p.encoding,'nimahao'); assert.equal(p.rimeCursorFor,4); assert.equal(p.pendingEdits,0);
  const previous = revision;
  p.insertAtPreeditCursor('x'); p.insertAtPreeditCursor('y'); p.queueEpoch = 1;
  await p.queue; assert.equal(revision,previous); assert.equal(p.encoding,'nimahao');
  assert.equal(p.middleTail,undefined); assert.equal(p.middleTarget,''); assert.equal(p.pendingEdits,0);
});

test('pinyin edits publish encoding and cursor together; partial picks discard old offsets', async () => {
  const imeStorage = new Map([['preedit','ni hao'], ['draftCursor', 3]]); imeStorage.setOrCreate = imeStorage.set;
  const gate = Promise.withResolvers();
  const edited = { input: 'niehao', preedit: 'nie hao', revision: 2 };
  const p = componentProbe(read('inputmethod/InputSession'), ['rebuildEncoding','finishPublish','rawFromEncodingCursor',
    'movePreeditCursor','reserveEdit'], { imeStorage, clearTimeout() {}, rimeRequest: async () => edited });
  Object.assign(p, { client: {}, rimeSession: 'fixture', pendingEdits: 0, queue: Promise.resolve(),
    encoding: 'nihao', rimeCursorFor: 2, compositionDigits: '', prefetchCandidates: () => gate.promise,
    presentCandidates() {}, nativeRail: () => false, scheduleCloud() {} });
  p.rebuildEncoding('niehao', 3); await new Promise(setImmediate);
  assert.equal(imeStorage.get('preedit'), 'ni hao'); assert.equal(p.encoding, 'nihao');
  gate.resolve([]); await p.queue;
  assert.equal(p.encoding, 'niehao'); assert.equal(imeStorage.get('preedit'), 'nie hao');
  assert.equal(imeStorage.get('draftCursor'), 3);
  p.movePreeditCursor(4); p.finishPublish(edited, [], 1, false);
  assert.equal(imeStorage.get('draftCursor'), 4); assert.equal(p.rimeCursorFor, 3);
  p.finishPublish({ ...edited, preedit: 'ni e hao' }, [], 0, false);
  assert.equal(imeStorage.get('draftCursor'), 4);
  p.finishPublish({ input: 'hao', preedit: 'hao', revision: 3 }, [], 0, false);
  assert.equal(p.rimeCursorFor, -1); assert.equal(imeStorage.get('draftCursor'), -1);
});

test('pinyin width cache rejects stale layout callbacks after draft and font-mode changes', () => {
  const source = read('components/ime/ImeHeaderBar');
  const presentation = readFileSync(new URL('../../harmony/entry/src/main/ets/inputmethod/PanelPresentation.ts', import.meta.url), 'utf8');
  const exports = {};
  vm.runInNewContext(ts.transpileModule(presentation, {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText, { exports });
  const probe = componentProbe(source.slice(source.indexOf('export struct ImeHeaderBar')), ['compositionChanged', 'measureChar', 'boundaries', 'charAdvance'], { areaWidthVp: exports.areaWidthVp });
  Object.assign(probe, { draft: 'nihao', panel: '', editing: false, cursor: 5, tappedBoundary: -1,
    charWidths: [20,20,20,20,20], pillViewport: 40, pillScroll: 0, charWidthRevision: 4,
    displayMap: () => ({ display: 'ni\'hao', displayToRaw: [0,1,2,3,3,4,5], rawToDisplay: [0,1,2,3,5,6] }),
    followCaret() {} });
  probe.compositionChanged();
  assert.equal(probe.charWidthRevision, 5); assert.equal(probe.charWidths[0], 0);
  probe.measureChar(4, 'n', 0, { width: 28 }); assert.equal(probe.charWidths[0], 0);
  probe.measureChar(5, 'n', 0, { width: 28 }); assert.equal(probe.charWidths[0], 28);
});

test('dictionary search finds primary and learned spellings without hiding disabled words', () => {
  const p = componentProbe(read('components/library/MemorySections'), ['filtered', 'spellingHint'], {});
  const words = [{ text: '吴老师', code: 'wulaoshi', alternateCodes: ['wlsh'], enabled: false },
    { text: '林老师', code: 'llsh', enabled: true }, { text: 'OpenLess', code: 'openless', enabled: true }];
  assert.equal(p.spellingHint(words[0]), '已记录拼音：wulaoshi、wlsh');
  assert.equal(p.spellingHint(words[1]), '已记录拼音：llsh');
  assert.equal(p.spellingHint({ code: '' }), '');
  for (const [query, expected] of [[' WLSh ', [0]], ["wu'lao shi", [0]], ['w’lsh', [0]], ['吴', [0]],
    ['老师', [0,1]], ['OPEN', [2]], ['llsh', [1]], ['  ', [0,1,2]], ["'", []], ['wxsh', []]]) {
    p.query = query;
    assert.deepEqual(p.filtered(words), expected.map(i => words[i]), query);
  }
});

test('local translation respects all twelve directed language pairs', () => {
  const langs = ['zh', 'en', 'ja', 'ko'], row = ['你好', 'hello', 'こんにちは', '안녕하세요'];
  const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
  const p = componentProbe(read('inputmethod/InputSession'), ['actorTranslationSource', 'localTranslateText', 'publishStudio'],
    { imeStorage, InputSession: { ASSISTANT_LANGS: langs, ASSISTANT_LOCAL: [row] } });
  p.translationRevision = 0;
  for (const [i, source] of langs.entries()) for (const [j, target] of langs.entries()) {
    if (i === j) continue;
    imeStorage.set('actorStudio', { source, target }); p.assistantSourceText = () => row[i];
    p.actorTranslationSource();
    assert.equal(imeStorage.get('actorStudio').preview, row[j], `${source} to ${target}`);
  }
});

test('changing translation language clears stale preview and ignores superseded replies', async () => {
  const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
  const gate = Promise.withResolvers();
  const p = componentProbe(read('inputmethod/InputSession'), ['actorTranslationSource', 'setTranslationLanguage',
    'resetTranslationPair', 'publishStudio', 'setCardText', 'actorTranslationCancel'], { imeStorage,
    InputSession: { ASSISTANT_LANGS: ['zh', 'en', 'ja', 'ko'] }, AssistantFrame: class {}, AssistantFrameCommand: class {},
    nativeHost: { invokeAsync: () => gate.promise } });
  Object.assign(p, { generation: 1, translationRevision: 0, assistantBusy: false, context: {}, privacyRestricted: () => false,
    actorProConfig: () => ({ translation_cloud: true }), assistantSourceText: () => 'fixture', localTranslateText: () => '' });
  p.translateViaTicket = () => gate.promise.then(raw => JSON.parse(raw).value);
  imeStorage.set('actorStudio', { source: 'zh', target: 'en', preview: 'old' });
  p.setTranslationLanguage('en'); assert.equal(imeStorage.get('actorStudio').preview, 'old');
  p.setTranslationLanguage('ja'); assert.equal(imeStorage.get('actorStudio').preview, '');
  p.actorTranslationSource(); p.setTranslationLanguage('ko'); p.setTranslationLanguage('ja');
  gate.resolve(JSON.stringify({ ok: true, value: 'late' })); await new Promise(setImmediate);
  assert.equal(imeStorage.get('actorStudio').preview, ''); assert.equal(imeStorage.get('actorStudio').aiBusy, false);
});

test('direct assistant switches retire the previous panel and reject its delayed close', () => {
  const page = read('pages/InputMethodPanel');
  assert.match(page, /else if \(this\.raisedPanel === '润色'\) \{[^{}]*AssistantPanel\(\{ panel: \$raisedPanel, polish: true \}\)\s*\} else \{\s*AssistantPanel\(\{ panel: \$raisedPanel, polish: false \}\)/);
  let close;
  const session = { actorAiApply: (_, callback) => { close = callback; }, endCardInput() {}, actorAiCancel() {} };
  const source = read('components/ime/panels/AssistantPanel').split('export struct AssistantPanel')[1];
  const panel = componentProbe(source, ['sendAction','aboutToDisappear'], { session });
  Object.assign(panel, { polish:true, panel:'润色', assistantInstance:0, studio:{aiPreview:'fixture'} });
  panel.sendAction();
  panel.panel = '翻译'; panel.aboutToDisappear();
  panel.panel = '润色'; close();
  assert.equal(panel.panel, '润色');
  panel.sendAction(); close(); assert.equal(panel.panel, '');
});

test('assistant dismissal clears completed previews silently and leaves idle panels alone', () => {
  for (const polish of [true,false]) for (const phase of ['idle','busy','preview']) {
    const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
    const session = componentProbe(read('inputmethod/InputSession'), ['actorAiCancel','actorTranslationCancel','publishStudio'], { imeStorage });
    Object.assign(session, { endCardInput() {}, polishRevision:0, translationRevision:0, assistantBusy:polish && phase === 'busy' });
    const studio = { aiBusy:phase === 'busy', aiPreview:polish && phase === 'preview' ? 'old' : '',
      preview:!polish && phase === 'preview' ? 'old' : '', source:'zh', target:'ja' };
    imeStorage.set('actorStudio', studio);
    const panel = componentProbe(read('components/ime/panels/AssistantPanel').split('export struct AssistantPanel')[1], ['aboutToDisappear'], { session });
    Object.assign(panel, { polish, studio, assistantInstance:0 });
    panel.aboutToDisappear();
    const next = imeStorage.get('actorStudio');
    if (phase === 'idle') { assert.equal(next, studio); continue; }
    assert.equal(next.aiBusy,false); assert.equal(next.preview,''); assert.equal(next.aiPreview,'');
    assert.equal(next.target,'ja'); assert.equal(imeStorage.get('status'),'');
    assert.equal(polish ? session.polishRevision : session.translationRevision,1);
    if (!polish && phase === 'preview') {
      imeStorage.set('actorStudio', studio); session.actorTranslationCancel();
      assert.equal(imeStorage.get('status'),'已取消，原文保留');
    }
  }
});

test('security refresh releases pending studio work and stale completion cannot stop retry', async () => {
  for (const polish of [false,true]) {
    const imeStorage = new Map(); imeStorage.setOrCreate = imeStorage.set;
    const requests = [];
    const p = componentProbe(read('inputmethod/InputSession'), ['actorTranslationSource','actorAiGenerate','setSecurityMode','publishStudio'], {
      imeStorage, InputSession: { ASSISTANT_LANGS: ['zh','en'] }, AssistantFrame: class {}, AssistantFrameCommand: class {},
      ImeSecurityPolicy: { normalize:v=>v, isFullAccess:()=>true, status:()=>'' },
      nativeHost: { invokeAsync() { const gate = Promise.withResolvers(); requests.push(gate); return gate.promise; } } });
    Object.assign(p, { context:{}, client:{}, modeEpoch:1, generation:1, translationRevision:0, polishRevision:0,
      fullAccess:()=>true, privacyRestricted:()=>false, assistantSourceText:()=> 'fixture', actorProConfig:()=>({ translation_cloud:true }),
      localTranslateText:()=>'', localPolishText:()=>'' });
    p.translateViaTicket = () => {
      const gate = Promise.withResolvers(); requests.push(gate);
      return gate.promise.then(raw => JSON.parse(raw).value);
    };
    const start = () => polish ? p.actorAiGenerate('polish') : p.actorTranslationSource();
    start(); assert.equal(imeStorage.get('actorStudio').aiBusy, true);
    p.setSecurityMode(1);
    assert.equal(imeStorage.get('actorStudio').aiBusy, false);
    assert.equal(p.assistantBusy, false);
    start(); assert.equal(requests.length, 2);
    requests[0].resolve(JSON.stringify({ok:true,value:'old'})); await new Promise(setImmediate);
    assert.equal(imeStorage.get('actorStudio').aiBusy, true);
    requests[1].resolve(JSON.stringify({ok:true,value:'new'})); await new Promise(setImmediate);
    assert.equal(imeStorage.get('actorStudio')[polish ? 'aiPreview' : 'preview'], 'new');
    assert.equal(imeStorage.get('actorStudio').aiBusy, false);
  }
});

test('translation and polish replies stay with their original editor and mode', async () => {
  for (const polish of [false,true]) for (const failure of [false,true]) for (const change of ['client','context','modeEpoch','liveQuarantined','none']) {
    const imeStorage = new Map(), gate = Promise.withResolvers();
    const results = [];
    const p = componentProbe(read('inputmethod/InputSession'), ['actorTranslationSource','actorAiGenerate'], {
      imeStorage, InputSession: { ASSISTANT_LANGS: ['zh','en'] }, AssistantFrame: class {}, AssistantFrameCommand: class {},
      nativeHost: { invokeAsync: () => gate.promise } });
    Object.assign(p, { context:{}, client:{}, modeEpoch:1, generation:1, translationRevision:0, polishRevision:0,
      privacyRestricted:()=>false, assistantSourceText:()=> 'fixture', actorProConfig:()=>({ translation_cloud:true }),
      localTranslateText:()=>'', localPolishText:()=>'', publishStudio:(...args)=>results.push(args) });
    p.translateViaTicket = () => gate.promise.then(raw => JSON.parse(raw).value);
    if (polish) p.actorAiGenerate('polish'); else p.actorTranslationSource();
    assert.equal(results.at(-1)[2], true);
    results.length = 0;
    if (change !== 'none') p[change] = change === 'modeEpoch' ? 2 : change === 'liveQuarantined' ? true : {};
    if (failure) gate.reject(Error('offline')); else gate.resolve(JSON.stringify({ok:true,value:'result'}));
    await new Promise(setImmediate);
    assert.equal(results.length, change === 'none' ? 1 : 0, change);
    if (change === 'none') assert.equal(results[0][polish ? 0 : 3], failure ? '' : 'result');
  }
});

test('computer history refresh clears stale rows without rewriting scans, microphone or send status', async () => {
  const pending = [];
  const p = componentProbe(read('pages/RemoteMicrophonePage'), ['loadDevices'], {
    remoteComputers() { const gate = Promise.withResolvers(); pending.push(gate); return gate.promise; },
  });
  Object.assign(p, { alive: true, listRevision: 0, state: 'delivery status', endpoint: '',
    getUIContext: () => ({ getRouter: () => ({ getParams: () => ({ endpoint: 'B' }) }) }) });
  const first = p.loadDevices(), latest = p.loadDevices();
  pending[1].resolve(['B']); assert.equal(await latest, true);
  pending[0].reject(Error('old')); assert.equal(await first, false);
  assert.equal(p.endpoint, 'B'); assert.deepEqual(p.devices, ['B']);
  const failed = p.loadDevices(); pending[2].reject(Error('locked')); await failed;
  assert.equal(p.devices.length, 0); assert.equal(p.endpoint, ''); assert.match(p.historyNotice, /刷新/);
  const retry = p.loadDevices(); pending[3].resolve([]); await retry;
  assert.equal(p.historyNotice, ''); assert.equal(p.state, 'delivery status');
  for (const flag of ['scanned', 'scanning', 'microphone', 'busy', 'target']) {
    const read = p.loadDevices(); p[flag] = true; p.endpoint = '';
    pending.at(-1).resolve(['B']); await read;
    assert.equal(p.endpoint, '', flag); p[flag] = false;
  }
  const stale = p.loadDevices(), fresh = p.loadDevices();
  pending.at(-1).resolve(['C']); await fresh;
  pending.at(-2).resolve(['B']); await stale;
  assert.deepEqual(p.devices, ['C']); assert.equal(p.state, 'delivery status');
});

test('unacknowledged computer draft stays page-local and never resends on reconnect', async () => {
  for (const mode of ['same', 'offline', 'locked', 'other', 'changed', 'leave', 'forget', 'unsaved', 'ack', 'preflight']) {
    let sends = 0, fingerprint = mode === 'preflight' ? 'new' : 'old', blocked = false;
    const page = componentProbe(read('pages/RemoteMicrophonePage'), ['sendDraft', 'disconnectText', 'reconnect',
      'clearRetry', 'resetForm', 'close', 'forget'], {
      validComputerText: Boolean, disconnectComputer: async () => {}, forgetComputer: async () => {},
      savedPairing: async () => { if (blocked && mode === 'locked') throw Error(); return { cert_sha256: fingerprint }; },
      connectComputer: async () => { if (blocked && mode === 'offline') throw Error(); },
      sendComputerText: async () => { sends++; if (mode !== 'ack') throw Error(); },
    });
    Object.assign(page, { alive: true, lifecycle: 1, listRevision: 0, target: 'A', devices: ['A'],
      draft: 'fixture', fingerprint: 'old', savedTarget: mode !== 'unsaved', canPair: () => true });
    page.clearRetry();
    await page.sendDraft();
    assert.equal(page.draft, '', mode);
    if (mode === 'ack') await page.disconnectText();
    if (mode === 'leave') { page.close(); page.alive = true; }
    if (mode === 'forget') await page.forget('A');
    if (mode === 'changed') fingerprint = 'new';
    if (mode === 'offline' || mode === 'locked') {
      blocked = true; await page.reconnect('A'); blocked = false;
      assert.match(page.state, mode === 'locked' ? /解锁/ : /局域网/);
    }
    await page.reconnect(mode === 'other' ? 'B' : 'A');
    assert.equal(page.draft, ['same', 'offline', 'locked'].includes(mode) ? 'fixture' : '', mode);
    assert.equal(page.retryDraft, '', mode);
    assert.equal(sends, mode === 'preflight' ? 0 : 1, mode);
  }
});

test('computer status refreshes empty history and retries an offline target without pairing or sending', async () => {
  const panelSource = read('components/ime/ImeFunctionPanels').split('struct RemoteComputerPanel')[1];
  const events = [];
  let devices = [], offline = true, locked = false;
  const globals = { session: { privacyRestricted: () => false, openComputerPairing: () => events.push('pair') },
    remoteComputers: async () => { if (locked) throw Error('locked'); return devices; },
    savedPairing: async endpoint => ({ endpoint, cert_sha256: 'fixture' }),
    connectComputer: async p => { events.push(p.endpoint); if (offline) throw Error('offline'); },
    sendComputerText: () => events.push('send'), disconnectComputer: async () => {} };
  const p = componentProbe(panelSource, ['hideRestrictedDevices', 'refreshDevices', 'pickDevice', 'closeConnection', 'tapConnection'], globals);
  Object.assign(p, { revision: 0, devices: [], device: '' });
  await p.refreshDevices();
  devices = ['demo.local:8080'];
  const tap = async () => { p.tapConnection(); await new Promise(setImmediate); };
  await tap();
  assert.equal(p.device, devices[0]);
  assert.deepEqual(events, []);
  await tap();
  assert.match(p.notice, /重连/);
  offline = false;
  await tap();
  assert.equal(p.connected, true);
  await tap(); await p.refreshDevices();
  assert.deepEqual(events, [devices[0], devices[0]]);
  p.closeConnection(); locked = true; await p.refreshDevices();
  assert.equal(p.devices.length, 0);
  assert.match(p.notice, /读取失败/);
  locked = false; await tap();
  assert.equal(p.device, devices[0]);
  assert.equal(events.length, 2);
});

test('photo recognition drops late results and errors after editor or permission changes', async () => {
  for (const mode of ['before', 'switch', 'password', 'revoked', 'restore', 'error']) {
    const store = new Map([['editorVerified', true]]);
    store.setOrCreate = store.set;
    let access = true, calls = 0;
    const p = componentProbe(read('inputmethod/InputSession'), ['refreshPhotoResult', 'recognizeCapture'], {
      imeStorage: store, imeGroupDir: async () => '/fixture', photoMarkerPath: () => 'pending',
      photoStatusPath: () => 'status', fileIo: { statSync(path) {
        if (path === 'pending') throw Error(); return { size: 32 };
      }, readTextSync: () => '' },
      imeOcrReadiness: async () => { if (mode === 'before') p.generation++; return { ready: true }; },
      recognizePhotoFile: async () => {
        calls++;
        if (mode === 'switch') p.client = {};
        if (mode === 'password') store.set('password', true);
        if (mode === 'revoked') access = false;
        if (mode === 'restore') p.modeEpoch += 2;
        if (mode === 'error') { p.generation++; throw Error('obsolete'); }
        return [{ text: 'obsolete' }];
      }
    });
    Object.assign(p, { context: {}, client: {}, generation: 1, modeEpoch: 1, photoSequence: 1, fullAccess: () => access });
    await p.refreshPhotoResult();
    assert.equal(calls, mode === 'before' ? 0 : 1, mode);
    assert.equal(store.get('photoBusy'), false, mode);
    assert.equal(store.get('photoPhase'), 'idle', mode);
    assert.equal(store.has('photoBlocks'), false, mode);
    assert.doesNotMatch(store.get('photoStatus'), /obsolete/);
  }
});

test('finished camera waits for a usable editor and recognizes once without panel remount', async () => {
  const store = new Map([['photoPhase', 'capturing']]);
  store.setOrCreate = store.set;
  const timers = [];
  let reads = 0, access = false;
  const p = componentProbe(read('inputmethod/InputSession'), ['watchPhotoCapture', 'refreshPhotoResult', 'recognizeCapture'], {
    imeStorage: store, setTimeout: fn => timers.push(fn), imeGroupDir: async () => '/fixture',
    photoMarkerPath: () => 'pending', photoStatusPath: () => 'status',
    fileIo: { statSync(path) { if (path === 'pending') throw Error(); return { size: 32 }; }, readTextSync: () => '' },
    imeOcrReadiness: async () => ({ ready: true }), recognizePhotoFile: async () => { reads++; return [{ text: '测试' }]; }
  });
  Object.assign(p, { photoSequence: 1, fullAccess: () => access });
  p.watchPhotoCapture('/fixture');
  const tick = async () => { assert.equal(timers.length, 1); timers.shift()(); await new Promise(setImmediate); };
  await tick();
  p.context = {}; p.client = {};
  await tick(); access = true;
  await tick(); store.set('editorVerified', true); store.set('password', true);
  await tick(); store.set('password', false);
  assert.equal(reads, 0);
  await tick();
  assert.equal(reads, 1);
  assert.equal(store.get('photoPhase'), 'result');
  assert.equal(store.get('photoBlocks')[0], '测试');
  assert.equal(timers.length, 0);
  await p.refreshPhotoResult();
  assert.equal(reads, 1);
});

test('photo select-all invalidates partial polish and deselect-all cannot commit stale text', () => {
  const store = new Map([['photoSelected', [0]], ['photoBlocks', ['甲', '乙']]]);
  store.setOrCreate = store.set;
  const p = componentProbe(read('inputmethod/InputSession'), ['photoBlockTexts', 'photoSelectedText',
    'photoSelectAll', 'photoPolish', 'photoPolishCommit', 'photoCommit'], { imeStorage: store });
  Object.assign(p, { photoBlocksData: [], localPolishText: text => text + '。',
    restrictedGrant: () => assert.fail('empty selection must stop before requesting a write') });
  p.photoPolish();
  assert.equal(store.get('photoPolished'), '甲。');
  p.photoSelectAll();
  assert.equal(store.get('photoPolished'), '');
  p.photoPolish();
  assert.equal(store.get('photoPolished'), '甲\n乙。');
  p.photoSelectAll();
  p.photoPolishCommit(() => true, () => assert.fail('empty selection closed panel'));
  assert.equal(store.get('photoPolished'), '');
  assert.match(store.get('photoStatus'), /没有可上屏/);
});

test('computer history is not read or exposed after access is revoked', async () => {
  const source = read('components/ime/ImeFunctionPanels').split('struct RemoteComputerPanel')[1];
  for (const mode of ['before', 'success', 'failure']) {
    let restricted = mode === 'before', calls = 0;
    const p = componentProbe(source, ['hideRestrictedDevices', 'refreshDevices'], {
      session: { privacyRestricted: () => restricted },
      remoteComputers: async () => { calls++; if (mode === 'failure') throw Error(); return ['new']; }
    });
    Object.assign(p, { revision: 0, devices: ['old'], device: 'old' });
    const refresh = p.refreshDevices();
    restricted = true;
    await refresh;
    assert.equal(calls, mode === 'before' ? 0 : 1);
    assert.equal(p.devices.length, 0);
    assert.equal(p.device, '选择目标电脑');
    assert.match(p.notice, /完全访问/);
  }
});

test('late computer connection respects revoked access without closing a replacement', async () => {
  const source = read('components/ime/ImeFunctionPanels').split('struct RemoteComputerPanel')[1];
  for (const replace of [false, true]) {
    let restricted = false, finish, closes = 0;
    const pending = new Promise(resolve => { finish = resolve; });
    const p = componentProbe(source, ['hideRestrictedDevices', 'pickDevice', 'closeConnection'], {
      session: { privacyRestricted: () => restricted },
      savedPairing: async endpoint => ({ endpoint, cert_sha256: endpoint }),
      connectComputer: async pair => { if (pair.endpoint === 'A') await pending; },
      disconnectComputer: async () => { closes++; }
    });
    Object.assign(p, { revision: 0, busy: false, connected: false });
    const first = p.pickDevice('A');
    await new Promise(setImmediate);
    assert.equal(p.busy, true);
    if (replace) { p.closeConnection(); await p.pickDevice('B'); }
    restricted = true;
    finish();
    await first;
    assert.equal(closes, 1);
    assert.equal(p.busy, false);
    assert.equal(p.connected, replace);
    assert.equal(p.fingerprint, replace ? 'B' : '');
    if (!replace) assert.match(p.notice, /完全访问/);
  }
});

test('computer aliases fit 256 bytes and preserve distinct maximum-length hosts on cold read', async () => {
  const code = ts.transpileModule(read('imeactor/RemoteComputerStore'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const db = new Map(), key = m => Buffer.from(m.get('ALIAS')).toString('hex');
  const asset = { Tag: new Proxy({}, { get: (_, k) => k }), Accessibility: { DEVICE_UNLOCKED: 1 },
    ConflictResolution: { OVERWRITE: 1 }, ReturnType: { ALL: 1, ATTRIBUTES: 2 },
    async add(m) { assert.ok(m.get('ALIAS').length <= 256); db.set(key(m), structuredClone(m)); },
    async remove(m) { assert.ok(db.delete(key(m))); },
    async query(m) { return m.has('ALIAS') ? [db.get(key(m))] :
      [...db.values()].map(r => new Map([['ALIAS', r.get('ALIAS')]])); } };
  const util = { TextEncoder: class { encodeInto(s) { return new TextEncoder().encode(s); } },
    TextDecoder: { create: () => ({ decodeWithStream: b => Buffer.from(b).toString() }) } };
  const boot = () => {
    const store = {}; vm.runInNewContext(code, { exports: store, require: () => ({ asset, util }) });
    return store;
  };
  const prefix = ('Ab-123'.repeat(10) + 'XYZ.').repeat(3);
  const hosts = Array.from({ length: 35 }, (_, i) => prefix + 'q'.repeat(26 + i) + 'A:00080');
  hosts.push(prefix + 'q'.repeat(60) + 'B:00080', prefix + 'q'.repeat(60) + 'A:80');
  for (const endpoint of hosts) {
    await boot().saveComputer({ endpoint, pair_code: '123456', cert_sha256: 'a'.repeat(64) });
    const old = Buffer.from('openless.remote.computer.v1/' + endpoint);
    if (old.length <= 256) assert.ok(db.has(old.toString('hex')));
  }
  assert.deepEqual(await boot().remoteComputers(), [...hosts].sort());
  for (const endpoint of hosts) assert.equal((await boot().savedPairing(endpoint)).endpoint, endpoint);
  await boot().forgetComputer(hosts.splice(34, 1)[0]);
  assert.deepEqual(await boot().remoteComputers(), hosts.sort());
});

test('computer vault fits 1024-byte secrets without losing fallback addresses on cold read', async () => {
  const code = ts.transpileModule(read('imeactor/RemoteComputerStore'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  let row;
  const asset = { Tag: new Proxy({}, { get: (_, k) => k }), Accessibility: { DEVICE_UNLOCKED: 1 },
    ConflictResolution: { OVERWRITE: 1 }, ReturnType: { ALL: 1 },
    async add(m) { assert.ok(m.get('SECRET').length <= 1024); row = structuredClone(m); },
    async query() { return [structuredClone(row)]; } };
  const util = { TextEncoder: class { encodeInto(s) { return new TextEncoder().encode(s); } },
    TextDecoder: { create: () => ({ decodeWithStream: b => Buffer.from(b).toString() }) } };
  const run = fn => async (dest, src, len) => {
    const data = fn(Buffer.from(src, 0, len)); new Uint8Array(dest).set(data);
    return { status: 0, destLen: data.length };
  };
  const zlib = { createZip: async () => ({ compressBound: n => n + 64,
    compress: run(deflateSync), uncompress: run(inflateSync) }) };
  const boot = () => {
    const store = {}; vm.runInNewContext(code, { exports: store, require: () => ({ asset, util, zlib }) });
    return store;
  };
  const p = { endpoint: 'demo.local:8080', pair_code: '123456', cert_sha256: 'a'.repeat(64) };
  await boot().saveComputer(p); assert.equal(row.get('SECRET')[0], 123);
  assert.equal(JSON.stringify(await boot().savedPairing(p.endpoint)), JSON.stringify(p));
  p.endpoints = Array.from({ length: 53 }, (_, i) => `${i}${'x'.repeat(58)}.local:8080`);
  await boot().saveComputer(p); assert.equal(row.get('SECRET')[0], 0);
  assert.equal(JSON.stringify(await boot().savedPairing(p.endpoint)), JSON.stringify(p));
  const before = row;
  zlib.createZip = async () => ({ compressBound: n => n + 64, compress: async () => ({ status: 0, destLen: 1024 }) });
  await assert.rejects(boot().saveComputer(p), /record_too_large/); assert.equal(row, before);
});

test('reopened computer history waits for pending saves and removals, including after a failed write', async () => {
  const code = ts.transpileModule(read('imeactor/RemoteComputerStore'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  const store = {}, events = [];
  let row, gate = Promise.withResolvers();
  const asset = {
    Tag: new Proxy({}, { get: (_, k) => k }), Accessibility: { DEVICE_UNLOCKED: 1 },
    ConflictResolution: { OVERWRITE: 1 }, ReturnType: { ALL: 1, ATTRIBUTES: 2 },
    async add(value) { events.push('add'); await gate.promise; row = value; },
    async remove() { events.push('remove'); await gate.promise; row = undefined; },
    async query(q) {
      events.push('query');
      if (!row) throw { code: 24000002 };
      return q.has('ALIAS') ? [row] : [new Map([['ALIAS', row.get('ALIAS')]])];
    },
  };
  const util = { TextEncoder: class { encodeInto(s) { return Buffer.from(s); } },
    TextDecoder: { create: () => ({ decodeWithStream: b => b.toString() }) } };
  vm.runInNewContext(code, { exports: store, require: () => ({ asset, util }) });
  const endpoint = 'demo.local:8080';
  const pairing = { endpoint, pair_code: '123456', cert_sha256: 'a'.repeat(64) };
  const saving = store.saveComputer(pairing);
  const listing = store.remoteComputers();
  await new Promise(setImmediate);
  assert.deepEqual(events, ['add']);
  gate.resolve(); await saving;
  assert.deepEqual(Array.from(await listing), [endpoint]);
  gate = Promise.withResolvers();
  const failed = assert.rejects(store.saveComputer({ ...pairing, pair_code: '654321' }), /locked/);
  const restored = store.savedPairing(endpoint);
  await new Promise(setImmediate);
  assert.equal(events.at(-1), 'add');
  gate.reject(Error('locked')); await failed;
  assert.equal((await restored).pair_code, pairing.pair_code);
  gate = Promise.withResolvers();
  const removing = store.forgetComputer(endpoint);
  const reopened = store.remoteComputers();
  await new Promise(setImmediate);
  assert.equal(events.at(-1), 'remove');
  gate.resolve(); await removing;
  assert.equal((await reopened).length, 0);
});

test('offline history survives a cold reopen and a tap reconnects via the recovered backup', async () => {
  const code = ts.transpileModule(read('imeactor/RemoteComputerStore'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS }
  }).outputText;
  const endpoint = 'desktop.local:8080', backup = 'backup.local:8080', calls = [];
  let row, online = false, writes = 0;
  const asset = { Tag: new Proxy({}, { get: (_, k) => k }), Accessibility: { DEVICE_UNLOCKED: 1 },
    ConflictResolution: { OVERWRITE: 1 }, ReturnType: { ALL: 1, ATTRIBUTES: 2 },
    async add(value) { writes++; row = value; },
    async query(q) { return q.has('ALIAS') ? [row] : [new Map([['ALIAS', row.get('ALIAS')]])]; } };
  const util = { TextEncoder: class { encodeInto(s) { return Buffer.from(s); } },
    TextDecoder: { create: () => ({ decodeWithStream: b => b.toString() }) } };
  const native = { async invokeAsync(_, raw) {
    const req = JSON.parse(raw);
    calls.push(req.action === 'connect' ? req.endpoint : req.action);
    return JSON.stringify({ ok: true, value: { connected: online && req.endpoint === backup } });
  } };
  const boot = () => {
    const store = {};
    vm.runInNewContext(code, { exports: store, require: () => ({ asset, util, default: native }) });
    return store;
  };
  await boot().saveComputer({ endpoint, endpoints: [endpoint, backup], pair_code: '123456', cert_sha256: 'a'.repeat(64) });
  const source = read('components/ime/ImeFunctionPanels').split('export struct RemoteComputerPanel')[1];
  const open = async () => {
    const p = componentProbe(source, ['refreshDevices', 'hideRestrictedDevices', 'pickDevice', 'closeConnection', 'tapConnection'],
      { ...boot(), session: { privacyRestricted: () => false } });
    Object.assign(p, { revision: 0, busy: false, connected: false, device: '' });
    await p.refreshDevices();
    assert.deepEqual(Array.from(p.devices), [endpoint]);
    p.tapConnection(); p.tapConnection();
    await new Promise(setImmediate);
    assert.equal(p.busy, false);
    return p;
  };
  const failed = await open();
  assert.equal(failed.connected, false);
  assert.match(failed.notice, /重连/);
  assert.deepEqual(calls, [endpoint, 'disconnect', backup, 'disconnect']);
  calls.length = 0; online = true;
  const recovered = await open();
  assert.equal(recovered.connected, true);
  assert.equal(recovered.device, endpoint);
  assert.deepEqual(calls, [endpoint, 'disconnect', backup]);
  assert.equal(writes, 1);
  assert.deepEqual(Array.from(await boot().remoteComputers()), [endpoint]);
});

test('late computer connection cannot revive a closed panel or displace its replacement', async () => {
  const code = ts.transpileModule(read('imeactor/RemoteComputerStore'), {
    compilerOptions: { target: ts.ScriptTarget.ES2022, module: ts.ModuleKind.CommonJS },
  }).outputText;
  for (const replace of [true, false, 'reopen']) for (const success of [true, false]) {
    const calls = [], store = {};
    const started = Promise.withResolvers(), delayed = Promise.withResolvers();
    const first = 'first.local:8080', second = 'second.local:8080';
    const pair = endpoint => ({ endpoint, endpoints: [endpoint, 'backup.local:8080'],
      cert_sha256: 'a'.repeat(64), pair_code: '123456' });
    const native = { async invokeAsync(_, raw) {
      const { action, endpoint } = JSON.parse(raw);
      calls.push(action === 'connect' ? endpoint : action);
      if (endpoint === first) { started.resolve(); await delayed.promise; }
      return JSON.stringify({ ok: true, value: { connected: endpoint !== first || success } });
    } };
    const util = { TextEncoder: class { encodeInto(s) { return Buffer.from(s); } } };
    vm.runInNewContext(code, { exports: store, require: () => ({ default: native, util }) });
    if (replace === 'reopen') {
      const source = read('components/ime/ImeFunctionPanels').split('export struct RemoteComputerPanel')[1];
      const panel = componentProbe(source, ['pickDevice', 'closeConnection', 'hideRestrictedDevices', 'aboutToDisappear'], {
        session: { privacyRestricted: () => false }, savedPairing: async name => pair(name),
        connectComputer: store.connectComputer, disconnectComputer: store.disconnectComputer
      });
      Object.assign(panel, { revision: 0, busy: false, connected: false });
      const oldPick = panel.pickDevice(first);
      await started.promise;
      panel.aboutToDisappear();
      const newPick = panel.pickDevice(second);
      await Promise.resolve();
      assert.equal(panel.busy, true);
      delayed.resolve();
      await Promise.all([oldPick, newPick]);
      assert.deepEqual(calls, [first, 'disconnect', second]);
      assert.equal(panel.device, second);
      assert.equal(panel.connected, true);
      assert.equal(panel.busy, false);
      assert.match(panel.notice, /^已连接/);
      continue;
    }
    const old = store.connectComputer(pair(first));
    await started.promise;
    const next = replace ? store.connectComputer(pair(second)) : store.disconnectComputer();
    delayed.resolve();
    const [a, b] = await Promise.allSettled([old, next]);
    assert.equal(a.status, 'rejected');
    assert.equal(b.status, 'fulfilled');
    await assert.rejects(store.sendComputerText('fixture', first, 'a'.repeat(64)), /changed_device/);
    assert.deepEqual(calls, replace ? [first, 'disconnect', second] : [first, 'disconnect']);
  }
});

test('photo insert waits for acknowledgement and closes only its original panel', async () => {
  for (const mode of ['ok', 'polish', 'reject', 'false', 'timeout', 'detach', 'leave', 'late', 'rebind', 'pending']) {
    const store = new Map([['photoPhase', 'result'], ['editorVerified', true], ['pendingCommit', mode === 'pending']]);
    store.setOrCreate = store.set;
    const writes = [];
    let expire, resolve;
    const session = componentProbe(read('inputmethod/InputSession'), ['photoWritable', 'canWriteInk', 'photoCommit',
      'photoPolishCommit', 'restrictedGrant', 'grantValid', 'reserveEdit'], { imeStorage: store,
      setTimeout: fn => { expire = fn; return 1; }, clearTimeout() {} });
    Object.assign(session, { queue: Promise.resolve(), pendingEdits: 0, generation: 1, photoSequence: 1,
      fullAccess: () => true, voiceAllowed: () => true, photoSelectedText: () => 'original',
      photoPolish: () => store.set('photoPolished', 'polished'), client: { insertText(text) {
        writes.push(text);
        if (mode === 'reject') throw Error('write');
        return new Promise(r => { resolve = r; });
      } } });
    const panel = componentProbe(read('components/ime/panels/PhotoInputPanel'), ['commitPhoto'], { session });
    Object.assign(panel, { appearance: 1, panel: '拍照输入' });
    panel.commitPhoto(mode === 'polish'); panel.commitPhoto(false);
    if (mode === 'detach') session.generation++;
    if (mode === 'leave') panel.appearance++;
    await Promise.resolve();
    assert.equal(panel.panel, '拍照输入');
    if (mode === 'late') panel.appearance++;
    if (mode === 'rebind') session.generation++;
    if (mode === 'timeout') expire();
    resolve?.(mode !== 'false');
    await session.queue;
    assert.deepEqual(writes, ['detach', 'leave', 'pending'].includes(mode) ? [] : [mode === 'polish' ? 'polished' : 'original'], mode);
    assert.equal(panel.panel === '', ['ok', 'polish'].includes(mode), mode);
    assert.equal(store.get('photoStatus') === '已上屏', ['ok', 'polish', 'late'].includes(mode), mode);
    assert.equal(session.pendingEdits, 0);
    assert.ok(!store.get('photoBusy'));
  }
});

test('current: emoji has a single vertical grid, category-specific columns and fixed footer', () => {
  const text = read('components/ime/ImeEmojiPanel');
  const p = componentProbe(text, ['isKaomojiCategory', 'isWechatCategory', 'columns', 'glyphSizeFor', 'show']);
  const positions = [];
  p.scroller = { scrollTo: ({ xOffset, yOffset }) => positions.push([xOffset, yOffset]) };
  p.show('颜文字');
  assert.equal(p.columns(), 3);
  assert.equal(p.glyphSizeFor('(＾▽＾)'), 14);
  p.show('最近');
  assert.equal(p.columns(), 8);
  assert.equal(p.glyphSizeFor('😀'), 25);
  assert.equal(p.glyphSizeFor('(＾▽＾)'), 13);
  assert.deepEqual(positions, [[0, 0], [0, 0]]);
  const body = text.slice(text.lastIndexOf('  build()')).replace(/\/\/.*$/gm, '');
  assert.match(body, /Text\(this.heading\(\)\).*?Grid\(this.scroller\).*?layoutWeight\(1\)/s);
  assert.equal(body.match(/Scroll\(/g)?.length, 1);
  assert.ok(body.includes('.scrollable(ScrollDirection.Horizontal)'));
  assert.ok(body.includes("back: true, onTap: () => { this.panel = '' }"));
  assert.ok(body.includes('.onClick(() => this.editEmoji(value))'));
  assert.ok(body.includes('.onClick(() => this.editEmoji())'));
  assert.ok(body.includes(".width('100%').height(46)"));
});

test('current: numeric delete rechecks press, editor binding and token at every timer tick', () => {
  const keyboard = read('components/ime/ImeSymbolKeyboard');
  const numbers = keyboard.slice(keyboard.indexOf('@Builder numbers()'), keyboard.lastIndexOf('  build()'));
  assert.match(numbers, /ImeKey\(\{ label: '⌫', numeric: true,[^}]*tap: \(\) => session\.backspace\(\)/);
  assert.match(numbers, /enterGlyph: true,[^}]*tap: \(\) => session\.enter\(\)/);
  const key = read('components/ime/ImeKey');
  assert.match(key, /if \(this\.label === '⌫'\) \{\s*this\.deleteToken = session\.beginDeletePress\(\)\s*this\.armHold\(this\.delay, \(\) => this\.repeatDelete\(\)\)/);
  for (const change of [{ pressed: false }, { owner: 8 }, { deleteToken: 4 }]) {
    const calls = [];
    const session = { bindingVersion: () => 7, ownsDeletePress: token => token === 3,
      backspace: repeat => calls.push(repeat) };
    const p = componentProbe(key, ['repeatDelete'], { session });
    const timers = [];
    Object.assign(p, { pressed: true, owner: 7, deleteToken: 3,
      armHold(ms, tick) { assert.equal(ms, 75); timers.push(tick); },
      finish(cancel) { assert.equal(cancel, true); calls.push('cancel'); } });
    p.repeatDelete();
    assert.equal(p.consumed, true);
    assert.deepEqual(calls, [true]);
    Object.assign(p, change);
    timers.shift()();
    assert.deepEqual(calls, [true, 'cancel']);
    assert.equal(timers.length, 0);
  }
});

test('current: live repeat authority expires on release and cannot revive on a new press', () => {
  const text = read('inputmethod/InputSession');
  const p = componentProbe(text, ['beginDeletePress', 'endDeletePress', 'ownsDeletePress', 'backspace'], { imeStorage: { get: () => true } });
  const calls = [];
  Object.assign(p, { deletePress: 0, playKeySound() {}, live: { backspace: valid => calls.push(valid) } });
  p.backspace(true);
  assert.equal(calls.length, 0);
  p.beginDeletePress();
  p.backspace(true);
  assert.equal(calls[0](), true);
  p.endDeletePress();
  assert.equal(calls[0](), false);
  p.beginDeletePress();
  assert.equal(calls[0](), false);
  p.backspace(true);
  assert.equal(calls[1](), true);
  p.liveQuarantined = true;
  p.backspace();
  p.backspace(true);
  assert.equal(calls.length, 2);
});

test('current: pending Rime repeat cannot duplicate or inherit the next press', () => {
  const p = componentProbe(read('inputmethod/InputSession'),
    ['beginDeletePress', 'endDeletePress', 'ownsDeletePress', 'backspace'], { imeStorage: { get: () => true } });
  const queued = [];
  Object.assign(p, { deletePress: 0, encoding: '', preeditCursor: () => 0, playKeySound() {},
    rimeOperation(op, text, commit, a, b, c, valid, finish) {
      assert.equal(op, 'backspace');
      queued.push({ valid, finish });
    } });
  p.beginDeletePress();
  p.backspace(true);
  p.backspace(true);
  assert.equal(queued.length, 1);
  assert.equal(queued[0].valid(), true);
  p.endDeletePress();
  p.beginDeletePress();
  assert.equal(queued[0].valid(), false);
  p.backspace(true);
  assert.equal(queued.length, 1);
  queued[0].finish();
  p.backspace(true);
  assert.equal(queued.length, 2);
  assert.equal(queued[1].valid(), true);
  p.endDeletePress();
  assert.equal(queued[1].valid(), false);
});

test('current: compact voice routes review, copy-only, recording and busy phases separately', () => {
  const effects = [];
  const session = {};
  for (const name of ['startVoice', 'cancelVoice', 'stopVoice', 'confirmVoice', 'copyVoice']) {
    session[name] = () => effects.push(name);
  }
  const p = componentProbe(read('components/ime/ImeVoicePanel'), ['copyOnly', 'tap', 'micDiameter'], { session });
  p.compact = true;
  for (const height of [100, 148, 200, 244, 324, 384, 444]) {
    p.windowHeight = height;
    assert.ok(p.micDiameter() >= 44 && p.micDiameter() <= 60 && p.micDiameter() + 48 <= height);
  }
  for (const phase of ['starting', 'processing', 'inserting', 'recording', 'review', 'preview_only', 'outcome_unknown', 'idle']) {
    p.phase = phase;
    p.tap();
  }
  assert.deepEqual(effects, ['stopVoice', 'confirmVoice', 'copyVoice', 'copyVoice', 'startVoice']);
});

// Keep the unresolved monolithic contracts visible in unfiltered runs.
function keyboardComponents() {
  const dir = new URL('../../harmony/entry/src/main/ets/components/ime/', import.meta.url);
  return [['InputMethodPanel.ets', source], ...readdirSync(dir, { recursive: true }).filter(name => name.endsWith('.ets'))
    .map(name => [name, readFileSync(new URL(name, dir), 'utf8')])];
}

test('current: cards use ordinary ArkUI surfaces and expanded rows stay flat', () => {
  for (const [name, text] of keyboardComponents()) {
    assert.doesNotMatch(text, /backgroundBlurStyle|backgroundEffect|visualEffect|LiquidGlass|materialEffect/, name);
  }
  const panels = read('components/ime/ImeFunctionPanels');
  assert.match(panels, /\.backgroundColor\(ImeTheme\.panel\)\.borderRadius\(16\)\s*[^;]{0,160}\.shadow\(\{ radius: 8, color: ImeTheme\.shadow, offsetY: 2 \}\)/);
  assert.match(read('components/ime/panels/AssistantPanel'), /\.width\(44\)\.height\(40\)\.borderRadius\(12\)\.backgroundColor\(ImeTheme\.accent\)/);
  assert.match(panels, /\.padding\(10\)\.backgroundColor\(ImeTheme\.panel\)\.borderRadius\(14\)/);
  const header = read('components/ime/ImeHeaderBar');
  const items = header.slice(header.indexOf('@Builder items()'), header.indexOf('Scroll(this.expanded ?'));
  assert.equal(items.match(/ImeTheme\.elevated : Color.Transparent/g)?.length, 2);
  assert.doesNotMatch(items, /\.shadow\(|\.keySurface\(/);
});

test('current: Blank is only a linear spacer, never a Stack decoration or thumb', () => {
  const counts = {};
  for (const [name, text] of keyboardComponents()) {
    const stack = [];
    for (const line of text.split('\n')) {
      const code = line.replace(/\/\/.*$/, '').replace(/(['"`]).*?\1/g, '');
      for (const match of code.matchAll(/\bBlank\(\)|[{}]/g)) {
        if (match[0] === '{') stack.push(code.slice(0, match.index).match(/\b(Row|Column|Stack|Flex|Scroll|Grid)\(.*\)\s*$/)?.[1]);
        else if (match[0] === '}') stack.pop();
        else {
          assert.equal(stack.filter(Boolean).at(-1), 'Row', `${name}: ${line}`);
          assert.match(code.slice(match.index).trim(), /^Blank\(\)(?:\.layoutWeight\((?:1|IME_TOOLBAR_SLOTS \+ 1)\)|\.width\(64\)\s*\}|\.width\(Math\.max\(0, this\.trackWidth \/ 2 - 4\)\)\.height\(1\))?$/);
          counts[name] = (counts[name] || 0) + 1;
        }
      }
    }
  }
  assert.match(read('components/ime/ImeFunctionPanels'), /Row\(\) \{ this\.topSelector\(\) \}\.layoutWeight\(1\)/);
  assert.deepEqual(counts, { 'ImeFunctionPanels.ets': 3, 'ImeHeaderBar.ets': 2 });
});

test('current: toolbar brand, pinned actions and hide control fit every supported width', () => {
  const header = read('components/ime/ImeHeaderBar');
  const slots = Number(read('inputmethod/ImeTools').match(/IME_TOOLBAR_SLOTS: number = ([0-9]+)/)[1]);
  assert.equal(slots, 4);
  const bar = componentProbe(header, ['toolbarSize', 'visibleSlots'], { IME_TOOLBAR_SLOTS: slots });
  for (const width of [0, NaN, Infinity]) {
    bar.headerWidth = width;
    assert.equal(bar.toolbarSize(), 38);
  }
  for (let width = 160; width <= 1200; width++) {
    bar.headerWidth = width;
    const size = bar.toolbarSize();
    assert.ok(size >= 26 && size * (slots + 2) + 2 <= width, `toolbar at ${width}vp`);
    if (width >= 230) assert.equal(size, 38);
  }
  for (const ids of [[], ['photo'], ['a', 'b', 'c', 'd', 'e']]) {
    bar.slots = [...ids];
    assert.deepEqual([...bar.visibleSlots()], ids.concat(['', '', '', '']).slice(0, slots));
    assert.deepEqual(bar.slots, ids);
  }
  for (const token of ["Image($r('app.media.openless_icon'))", 'this.brandSlot(this.toolbarSize())',
    'Math.min(this.toolbarSize(), ImeMetrics.TOOLBAR_ICON)', '.width(this.toolbarSize()).height(38)',
    'this.toolbarSize() / 38', 'OpenLess 工具', "this.panel = this.panel === '工具' ? '' : '工具'",
    "if (this.panel === '剪贴板') { this.panel = ''; return }", "accessibilityText('收起键盘').onClick(() => session.hide())"])
    assert.ok(header.includes(token), token);
});

test('current: soft keycaps retain neutral functions, action enter and centered letter hints', () => {
  const key = read('components/ime/ImeKey');
  const ImeTheme = { key: 'key', action: 'down', functionKey: 'fn', accent: 'enter', shadow: 'shadow', stroke: 'stroke' };
  const cap = componentProbe(key, ['function', 'cap', 'capShadowOptions', 'capStroke', 'compactHint', 'centeredHint'],
    { ImeTheme, Color: { Transparent: 'clear' }, ShadowType: { COLOR: 1 }, $r: name => name });
  for (const [color, normal, down, shadow] of [['#FCFDFD', 'key', 'down', 'shadow'],
    ['#BEC1C6', 'fn', 'key', 'app.color.ime_function_shadow'], ['#1CC58E', 'enter', 'key', 'app.color.ime_enter_shadow']]) {
    Object.assign(cap, { color, pressed: false, flat: false, numeric: false });
    assert.equal(cap.cap(), normal);
    assert.equal(cap.capShadowOptions().color, shadow);
    // task-18：对照小艺全键图，阴影改为极淡投影（offsetY 0.4、radius 0.6）。
    assert.equal(cap.capShadowOptions().offsetY, 0.4);
    assert.equal(cap.capShadowOptions().radius, 0.6);
    assert.equal(cap.capStroke(), normal === 'fn' ? 'app.color.ime_function_stroke' : 'stroke');
    cap.pressed = true;
    assert.equal(cap.cap(), down);
    assert.equal(cap.capShadowOptions().radius, 0);
    cap.flat = true;
    assert.equal(cap.capStroke(), 'clear');
  }
  for (const glyphScale of [0.6, 0.85, 1.2]) {
    Object.assign(cap, { glyphScale, code: 'a', legend: '', keyWidth: 38 });
    assert.equal(cap.centeredHint(), true);
    cap.legend = 'ABC';
    assert.equal(cap.centeredHint(), false);
  }
  for (const token of ['.shadow(this.capShadowOptions())', '.translate({ y: this.pressed && !this.flat ? 1 : 0 })',
    '.textAlign(this.centeredHint() ? TextAlign.Center : TextAlign.End)', "this.centeredHint() ? '-50%' : '-100%'"])
    assert.ok(key.includes(token), token);
});

test('current: toolbar catalogue, editing, previews and clipboard each own one bounded scroll region', () => {
  const panels = read('components/ime/ImeFunctionPanels');
  const assistant = read('components/ime/panels/AssistantPanel');
  for (const [start, body] of [['struct AssistantPanel', assistant],
    ['struct ImeToolbarEditor', panels.slice(panels.indexOf('struct ImeToolbarEditor'), panels.indexOf('struct ImeFunctionPanels'))],
    ['@Builder editorPanel()', panels.slice(panels.indexOf('@Builder editorPanel()'), panels.indexOf('@Builder toolPage('))]]) {
    assert.equal(body.match(/\bScroll\(/g)?.length, 1, start);
    assert.match(body, /Scroll\(\)[\s\S]*?\.layoutWeight\(1\)/);
    assert.doesNotMatch(body, /\.height\((220|300|360|420)\)/);
  }
  const clip = read('components/ime/ImeClipboard');
  assert.equal(clip.match(/\b(?:List|Scroll)\(/g)?.length, 1);
  assert.match(clip, /List\([\s\S]*?\.scrollBar\(BarState.Off\)\.layoutWeight\(1\)/);
  assert.match(panels, /\.rowsTemplate\('1fr 1fr'\)[\s\S]*?\.layoutWeight\(1\)/);
  assert.match(assistant, /Text\(this.displayText\(\)\)\.fontSize\('13vp'\)\.width\('100%'\)\s*\}\.layoutWeight\(1\)\.height\(44\)/);
});

test('current: font persistence, phrase insertion, assistant review and toolbar confirmation use real actions', async () => {
  const settings = read('components/settings/ImeSettings');
  const font = componentProbe(settings, ['async setKeyFontSize']);
  const calls = [];
  font.num = () => 22;
  font.save = async (key, value) => { calls.push([key, value]); return value === 24; };
  await font.setKeyFontSize(24); assert.equal(font.keyFontPreview, 24);
  await font.setKeyFontSize(26); assert.equal(font.keyFontPreview, 22);
  assert.deepEqual(calls, [['key_font_size', 24], ['key_font_size', 26]]);
  assert.match(member('keyboardSize', settings), /min: 20, max: 26, step: 2[\s\S]*SliderChangeMode.End[\s\S]*SliderChangeMode.Click[\s\S]*this.setKeyFontSize\(size\)/);
  const clipboard = read('components/ime/ImeClipboard');
  assert.match(clipboard, /ImePhraseCatalog.filter\(session.actorProConfig\(\).snippets/);
  assert.ok(clipboard.includes('session.actorLiteral(ImePhraseCatalog.expand(s.template))'));
  const panels = read('components/ime/ImeFunctionPanels');
  assert.ok(panels.includes('session.confirmToolbarEditor(this.draftSlots.slice(), this.draftTools.slice())'));
  const effects = [];
  const p = componentProbe(read('components/ime/panels/AssistantPanel'), ['sendAction', 'sendEnabled'], { session: {
    actorAiGenerate: mode => effects.push(mode), actorAiApply: (replace, close) => { effects.push(replace); if (replace) close(); },
    actorTranslationCommit: () => effects.push('translation') } });
  Object.assign(p, { polish: true, studio: { aiBusy: true }, panel: '润色' });
  assert.equal(p.sendEnabled(), false); p.sendAction(); assert.deepEqual(effects, []);
  p.studio = {}; p.sendAction(); assert.equal(p.panel, '润色');
  p.studio.aiPreview = '预览'; p.sendAction(); assert.equal(p.panel, '润色');
  p.studio.aiSelection = true; p.sendAction(); assert.equal(p.panel, '');
  p.polish = false; p.sendAction(); p.studio.preview = '译文'; p.sendAction();
  assert.deepEqual(effects, ['polish', false, true, 'translation']);
});

test('current: cloud and dictionary controls enforce FULL and revalidate delayed requests and replies', async () => {
  const session = read('inputmethod/InputSession');
  const settings = read('components/settings/ImeSettings');
  assert.ok(settings.includes("checked: this.flag('enabled'), onToggle: (value: boolean) => this.save('enabled', value)"));
  const state = { chinese: true, editorVerified: true, cloudEnabled: true, dictionaryAuto: true };
  let full = false, timer, finish, queries = 0, checks = 0, paints = 0;
  const p = componentProbe(session, ['scheduleCloud', 'checkPublicDictionary', 'toggleCloudCandidates', 'togglePublicDictionaryUpdates'], {
    imeStorage: { get: k => state[k], setOrCreate: (k,v) => { state[k] = v; } },
    clearTimeout: () => {}, setTimeout: fn => { timer = fn; return 1; }, console: { info() {} },
    cloudCandidates: () => { queries++; return new Promise(resolve => { finish = resolve; }); },
    refreshPublicDictionary: async () => { checks++; return {}; }
  });
  Object.assign(p, { context: {}, encoding: 'shi', candidateBase: 0, cloudEpoch: 1, generation: 1, cloudSettings: {},
    fullAccess: () => full, requireFullAccess: () => full, localCandidates: [], presentCandidates: () => paints++,
    writeSetting: (k,v,done) => done() });
  p.toggleCloudCandidates(); p.togglePublicDictionaryUpdates(); p.checkPublicDictionary(); p.scheduleCloud();
  assert.equal(timer, undefined); assert.equal(checks, 0); assert.ok(state.cloudEnabled && state.dictionaryAuto);
  full = true; p.togglePublicDictionaryUpdates(); p.checkPublicDictionary(false); assert.equal(checks, 0);
  p.togglePublicDictionaryUpdates(); assert.equal(checks, 1);
  for (const patch of [{ password: true }, { editorVerified: false }, { pendingCommit: true }, { chinese: false }, { cloudEnabled: false }]) {
    const prev = { ...state }; p.scheduleCloud(); Object.assign(state, patch); timer();
    assert.equal(queries, 0, JSON.stringify(patch)); Object.assign(state, prev, { password: false, pendingCommit: false });
  }
  p.scheduleCloud(); timer(); assert.equal(queries, 1); state.password = true; finish(['过期']);
  await new Promise(resolve => setImmediate(resolve)); assert.equal(paints, 0);
  state.password = false; p.scheduleCloud(); timer(); assert.equal(queries, 2); finish(['是']);
  await new Promise(resolve => setImmediate(resolve)); assert.equal(paints, 1);
  p.toggleCloudCandidates(); assert.equal(state.cloudEnabled, false);
});

test('current: keyboard palette resolves semantic theme tokens in both appearances', () => {
  const expected = {
    base: ['#CFD2D6', '#FCFDFD', '#B4B9C0', '#E6000000', '#80000000', '#1CC58E', '#D7D7DA', '#1F000000', '#A8AEB8'],
    dark: ['#171717', '#5F5F5F', '#4D4D4D', '#E6FFFFFF', '#99FFFFFF', '#23C891', '#555555', '#59000000', '#4D4D4D'],
  };
  const keys = ['ime_panel_background', 'ime_key_background', 'ime_function_background', 'ime_foreground',
    'ime_secondary', 'ime_accent', 'ime_separator', 'ime_key_shadow', 'ime_key_action'];
  const theme = read('inputmethod/ImeTheme');
  const tokens = ['keyboard', 'key', 'functionKey', 'label', 'secondary', 'accent', 'separator', 'shadow', 'action'];
  keys.forEach((key, i) => assert.ok(theme.includes(`static readonly ${tokens[i]}: Resource = $r('app.color.${key}')`), key));
  for (const appearance of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${appearance}/element/color.json`, import.meta.url), 'utf8')).color;
    const palette = new Map(colors.map(color => [color.name, color.value]));
    assert.equal(palette.size, colors.length);
    keys.forEach((key, index) => assert.equal(palette.get(key), expected[appearance][index]));
    assert.match(palette.get('ime_key_stroke'), /^#[\da-f]{8}$/i);
    for (const key of ['ime_status_ready', 'ime_status_local']) assert.match(palette.get(key), /^#[\da-f]{6}$/i);
    assert.notEqual(palette.get('ime_status_ready'), palette.get('ime_status_local'));
    for (const key of ['ime_panel_surface', 'ime_panel_elevated', 'ime_panel_selected']) assert.match(palette.get(key), /^#[\da-f]{6}$/i);
    assert.notEqual(palette.get('ime_panel_surface'), palette.get('ime_panel_elevated'));
    assert.notEqual(palette.get('ime_panel_elevated'), palette.get('ime_panel_selected'));
  }
});

test('current: expanded first candidate meets AA on both narrow and wide cards', t => {
  const header = read('components/ime/ImeHeaderBar');
  const cards = header.slice(header.indexOf('@Builder items()'), header.indexOf('export struct ImeExpandedCandidates'));
  assert.equal(cards.split('.fontColor(item.index === 0 ? ImeTheme.candidatePrimary : ImeTheme.label)').length - 1, 2);
  assert.equal(cards.split('.backgroundColor(item.index === 0 ? ImeTheme.elevated : Color.Transparent)').length - 1, 2);
  assert.equal(cards.split('.accessibilityText(item.text)').length - 1, 2);
  const wide = cards.slice(0, cards.indexOf('} else {'));
  assert.ok(wide.includes(".width('100%').constraintSize({ minHeight: 46 })"));
  assert.doesNotMatch(wide, /\.maxLines\(|\.textOverflow\(/);
  assert.ok(cards.includes('.maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })'));
  const resourceName = symbol => {
    const declaration = read('inputmethod/ImeTheme').split('static readonly ' + symbol + ': Resource = ')[1];
    assert.ok(declaration, symbol);
    return declaration.match(/^\$r\('app\.color\.([^']+)'\)/)[1];
  };
  const luminance = hex => {
    assert.match(hex, /^#[\da-f]{6}$/i);
    const linear = hex.slice(1).match(/../g).map(channel => {
      const srgb = Number.parseInt(channel, 16) / 255;
      return srgb <= 0.04045 ? srgb / 12.92 : ((srgb + 0.055) / 1.055) ** 2.4;
    });
    return 0.2126 * linear[0] + 0.7152 * linear[1] + 0.0722 * linear[2];
  };
  for (const theme of ['base', 'dark']) {
    const colors = JSON.parse(readFileSync(new URL(`../../harmony/entry/src/main/resources/${theme}/element/color.json`, import.meta.url), 'utf8')).color;
    const palette = new Map(colors.map(color => [color.name, color.value]));
    const foreground = palette.get(resourceName('candidatePrimary'));
    const background = palette.get(resourceName('elevated'));
    const a = luminance(foreground);
    const b = luminance(background);
    const contrast = (Math.max(a, b) + 0.05) / (Math.min(a, b) + 0.05);
    assert.ok(contrast >= 4.5, `${theme}: ${foreground} on ${background} is ${contrast.toFixed(2)}:1, requires 4.5:1`);
    t.diagnostic(`${theme}: first candidate contrast ${contrast.toFixed(2)}:1`);
  }
});

const candidateReady = { connected: true, voicePhase: 'idle', fullAccess: false, rimeReady: true };

test('current: busy candidate taps do not dismiss or debounce; background paging keeps visible picks', () => {
  const header = read('components/ime/ImeHeaderBar');
  assert.ok(header.includes('.onReachEnd(() => { if (!this.live) session.loadMoreCandidates() })'));
  const row = { id: '1', text: '你' };
  for (const live of [false, true]) {
    const calls = [];
    const session = { actorCandidateLabel: r => r.text, selectActorCandidate: r => calls.push(r),
      selectCandidate: (index, text) => calls.push([index, text]) };
    let state;
    const p = componentProbe(header, ['choose'], { session, imeStorage: { get: k => state[k] }, Date: { now: () => 1000 } });
    Object.assign(p, { live, chinese: true, chosenAt: 0, panel: '候选' });
    for (const patch of [{ connected: false }, { actorBlocked: true }, { pendingCommit: true },
      { commitNeedsConfirmation: true }, { writeInFlight: true }, { voiceHolding: true },
      { voicePhase: 'starting' }, { voicePhase: 'recording' }, { voicePhase: 'processing' }, { voicePhase: 'review' }]) {
      state = { ...candidateReady, actorRows: [row], ...patch };
      p.choose(0, '你');
      assert.equal(calls.length, 0, JSON.stringify(patch));
      assert.equal(p.panel, '候选');
      assert.equal(p.chosenAt, 0);
    }
    state = { ...candidateReady, actorRows: [row], candidatesLoading: true };
    p.choose(0, '你');
    assert.deepEqual(calls, live ? [row] : [[0, '你']]);
  }
});

test('current: stale live labels leave the expanded panel and next tap intact', () => {
  const row = { text: '你好', id: '2', revision: '7' };
  const selected = [];
  const session = { actorCandidateLabel: r => r.text, selectActorCandidate: r => selected.push(r) };
  const p = componentProbe(read('components/ime/ImeHeaderBar'), ['choose'], {
    session, imeStorage: { get: key => key === 'actorRows' ? [row] : candidateReady[key] }, Date: { now: () => 1000 },
  });
  Object.assign(p, { live: true, chosenAt: 0, panel: '候选' });
  p.choose(1, '你好');
  p.choose(0, '旧词');
  assert.equal(p.panel, '候选');
  assert.equal(p.chosenAt, 0);
  assert.equal(selected.length, 0);
  p.choose(0, '你好');
  p.choose(0, '你好');
  assert.equal(selected.length, 1);
  assert.equal(selected[0], row);
  assert.equal(p.panel, '');
});

test('current: four-column expanded paging follows clamped scroll offsets and viewport changes', () => {
  const header = read('components/ime/ImeHeaderBar');
  const rail = header.slice(header.indexOf('export struct ImeExpandedCandidates'));
  let loads = 0;
  const p = componentProbe(rail, ['page'], { session: { loadMoreCandidates: () => loads++ } });
  const strip = componentProbe(header, ['cell']);
  for (const width of [192, 320, 430, 768]) {
    strip.trackWidth = width;
    assert.equal(strip.cell() * 4, width);
  }
  assert.ok(rail.includes('() => this.page(-1)') && rail.includes('() => this.page(1)'));
  for (const [viewportHeight, yOffset, direction, target] of [[184, 55, 1, 239], [184, 79, -1, 0],
    [144, 221, -1, 83], [40, 1, 1, 47]]) {
    const requests = [];
    p.viewportHeight = viewportHeight;
    p.scroller = { isAtEnd: () => false, currentOffset: () => ({ yOffset }), scrollTo: r => requests.push([r.xOffset, r.yOffset]) };
    p.page(direction);
    assert.deepEqual(requests, [[0, target]]);
  }
  assert.equal(loads, 0);
  p.scroller = { isAtEnd: () => true, scrollTo: () => assert.fail('must not scroll past the end') };
  p.page(1);
  assert.equal(loads, 1);
});

test('manual paste works without an automatic clipboard subscription or poll', () => {
  const state = { editorVerified: true, clipboardAutoRead: false };
  const effects = [];
  const p = componentProbe(read('inputmethod/InputSession'), ['grantClipboardFromPasteButton',
    'ensureClipboardListener', 'clipboardAutoReadEnabled', 'startClipboardPoll'], {
    imeStorage: { get: k => state[k], setOrCreate: (k,v) => { state[k] = v; } },
    pasteboard: { getSystemPasteboard: () => ({ on: name => effects.push(name) }) },
    setInterval: () => { effects.push('poll'); return 1; }
  });
  Object.assign(p, { client: {}, fullAccess: () => true, clipboardLongTermGranted: () => false,
    clipboardPollTimer: -1, readClipboard: manual => effects.push(manual) });
  p.startClipboardPoll();
  p.grantClipboardFromPasteButton(true);
  assert.deepEqual(effects, [true]);
  state.clipboardAutoRead = true;
  for (let i = 0; i < 2; i++) { p.ensureClipboardListener(); p.startClipboardPoll(); }
  assert.deepEqual(effects, [true, 'update', 'poll']);
});

test('ungranted clipboard open and polling never request permission or start a read', () => {
  const state = { editorVerified: true, clipboardAutoRead: true };
  const timers = new Map(); let seq = 0, listeners = 0, checks = 0;
  const p = componentProbe(read('inputmethod/InputSession'), ['setClipboardPanelVisible', 'watchClipboard',
    'ensureClipboardListener', 'clipboardAutoReadEnabled', 'startClipboardPoll', 'stopClipboardPoll',
    'refreshClipboard', 'readClipboard'], {
    imeStorage: { get: k => state[k], setOrCreate: (k,v) => { state[k] = v; } },
    pasteboard: { getSystemPasteboard: () => ({ on: () => listeners++ }) },
    setInterval(fn) { timers.set(++seq, fn); return seq; }, clearInterval: id => timers.delete(id)
  });
  Object.assign(p, { client: {}, context: {}, clipboardLoaded: true, clipboardPollTimer: -1,
    fullAccess: () => true, clipboardLongTermGranted() { checks++; return false; },
    prepareClipboardHistory() {}, clearClipboardSuggestions() {},
    authorizeClipboard: () => assert.fail('permission UI'), refreshClipboardTask: () => assert.fail('system read') });
  for (let i = 0; i < 10; i++) {
    p.setClipboardPanelVisible(true);
    assert.equal(state.clipboardGranted, false);
    assert.equal(timers.size, 1);
    const tick = timers.get(seq), before = checks;
    tick(); assert.ok(checks > before);
    p.setClipboardPanelVisible(false);
    assert.equal(timers.size, 0);
    const closed = checks; tick(); assert.equal(checks, closed);
  }
  assert.equal(listeners, 1);
});

test('opening the clipboard never starts the permission ability or steals editor focus', () => {
  const panel = read('components/ime/ImeClipboard');
  const events = [];
  const session = { setClipboardPanelVisible: v => events.push(v), authorizeClipboard: () => events.push('launch') };
  const p = componentProbe(panel, ['aboutToAppear'], { session, clipboardPermissionRequested: false,
    imeStorage: { get: key => key === 'fullAccess' } });
  p.autoRead = true;
  p.aboutToAppear(); p.aboutToAppear();
  assert.deepEqual(events, [true, true]);
  assert.equal(panel.match(/session\.authorizeClipboard\(/g)?.length, 1);
  assert.ok(panel.includes('.onClick(() => session.authorizeClipboard())'));
});

test('current: native clipboard grant checks editor privacy and pending writes at callback time', () => {
  const panel = read('components/ime/ImeClipboard');
  const secure = panel.slice(panel.indexOf('PasteButton('), panel.indexOf('if (this.preview)'));
  assert.ok(secure.includes('session.grantClipboardFromPasteButton(result === PasteButtonOnClickResult.SUCCESS, detail)'));
  assert.doesNotMatch(secure, /\.opacity\(|\.backgroundColor\(|\.borderRadius\(|\.shadow\(|\.gesture\(/);
  assert.ok(panel.includes('暂无剪贴板记录'));
  assert.match(panel, /item\.text\)\.maxLines\(2\)[\s\S]*\.swipeAction\(\{ end: this.actions/);
  for (const action of ['authorizeClipboard()', 'pinClipboardItem(item.id)', 'copyClipboardItem(item.id)',
    'pasteClipboardItem(item.id)', 'confirmClipboardPreview(this.lease)', 'cancelClipboardPreview(this.lease)']) {
    assert.ok(panel.includes(`session.${action}`), action);
  }
  const effects = [];
  let state;
  const imeStorage = { get: key => state[key], setOrCreate: (key, value) => { state[key] = value; } };
  const p = componentProbe(read('inputmethod/InputSession'), ['grantClipboardFromPasteButton'], { imeStorage, console: {warn() {}} });
  Object.assign(p, { fullAccess: () => state.fullAccess, clipboardLongTermGranted: () => false,
    ensureClipboardListener: () => effects.push('watch'), readClipboard: manual => effects.push(manual) });
  for (const patch of [{ success: false }, { fullAccess: false }, { connected: false }, { password: true },
    { editorVerified: false }, { pendingCommit: true }, { commitNeedsConfirmation: true }, { writeInFlight: true }, {}]) {
    state = { success: true, fullAccess: true, connected: true, editorVerified: true, ...patch };
    p.client = state.connected ? {} : undefined;
    p.grantClipboardFromPasteButton(state.success);
    if (Object.keys(patch).length) {
      assert.deepEqual(effects, [], JSON.stringify(patch));
      assert.ok(!p.clipboardSessionGranted);
    }
  }
  assert.deepEqual(effects, ['watch', true]);
  assert.equal(state.clipboardGranted, false);
});

test('current: clipboard deletion is single-use and scoped to the original editor and history', () => {
  let editor = 1, history = 1, dialog;
  const removed = [];
  const session = { bindingVersion: () => editor, clipboardHistoryEpoch: () => history,
    deleteClipboardItem: id => removed.push(id), clearClipboardHistory: ids => removed.push(...ids) };
  const p = componentProbe(read('components/ime/ImeClipboard'),
    ['confirmClipboardRemoval', 'consumePendingRemoval', 'settlePendingRemoval'], { session });
  Object.assign(p, { frontendEpoch: 1, panel: '剪贴板', clipboardHistoryReady: true,
    entries: [{ id: 'a', text: 'private text' }] });
  let visible;
  Object.defineProperty(p, 'removalPrompt', { set(value) { visible = value; if (value) dialog = value; } });
  p.confirmClipboardRemoval();
  const stale = visible;
  p.confirmClipboardRemoval('a');
  stale.cancel(); stale.secondaryButton.action();
  assert.equal(visible, dialog);
  visible.cancel();
  assert.equal(visible, undefined);
  for (const invalidate of [() => editor++, () => history++, () => p.frontendEpoch++, () => dialog.cancel(),
    () => { p.phrases = true; }, () => p.confirmClipboardRemoval('a')]) {
    p.confirmClipboardRemoval('a');
    assert.ok(!JSON.stringify(dialog).includes('private text'));
    const confirm = dialog.secondaryButton.action;
    invalidate(); confirm(); p.phrases = false; confirm();
    assert.deepEqual(removed, []);
  }
  p.confirmClipboardRemoval();
  p.entries.push({ id: 'b' });
  dialog.secondaryButton.action(); dialog.secondaryButton.action();
  assert.deepEqual(removed, ['a']);
  p.confirmClipboardRemoval('b');
  dialog.secondaryButton.action(); dialog.secondaryButton.action();
  assert.deepEqual(removed, ['a', 'b']);
});

test('current: editor commands recheck privacy and busy state after queueing', async () => {
  const state = {};
  const calls = [];
  const client = { sendExtendAction: async n => calls.push(n), moveCursor: async n => calls.push(`move${n}`),
    selectByMovement: async ({direction}) => calls.push(`extend${direction}`) };
  const imeStorage = { get: k => state[k], setOrCreate: (k, v) => { state[k] = v; } };
  const session = componentProbe(read('inputmethod/InputSession'), ['editorCommand', 'perform', 'restrictedGrant',
    'grantValid', 'moveCursor', 'selectByMovement', 'selectAll', 'copySelection', 'cutSelection', 'pasteSelection'],
    { imeStorage, console: { info() {}, error(e) { throw Error(e); } } });
  Object.assign(session, { queue: Promise.resolve(), modeEpoch: 1, generation: 1, queueEpoch: 1, pendingEdits: 0,
    reserveEdit() { this.pendingEdits++; return true; }, fullAccess: () => state.fullAccess, requireFullAccess: () => state.fullAccess });
  const panel = componentProbe(read('components/ime/ImeFunctionPanels'), ['runAction'], { session });
  for (const [action, expected, restricted] of [['copy', 4, true], ['cut', 3, true], ['paste', 5, true],
    ['selectall', 0, false], ['moveCursor', 'move2', false], ['selectByMovement', 'extend2', false]]) {
    const run = () => action.startsWith('move') || action.startsWith('selectBy') ? session[action](2) : panel.runAction(action);
    for (const patch of [{ fullAccess: false }, { editorVerified: false }, { password: true }, { pendingCommit: true },
      { commitNeedsConfirmation: true }, { writeInFlight: true }, { voicePhase: 'recording' }, { voiceHolding: true },
      { disconnected: true }, { modeChanged: true }, {}]) {
      for (const late of [true, false]) {
        Object.assign(state, { fullAccess: true, editorVerified: true, password: false, pendingCommit: false,
          commitNeedsConfirmation: false, writeInFlight: false, voicePhase: 'idle', voiceHolding: false });
        session.client = client;
        calls.length = 0;
        if (late) run();
        Object.assign(state, patch);
        if (patch.disconnected) session.client = undefined;
        if (patch.modeChanged) session.modeEpoch++;
        if (!late) run();
        await session.queue;
        const allowed = !Object.keys(patch).length || (patch.fullAccess === false && !restricted) ||
          (patch.modeChanged && (!restricted || !late));
        assert.deepEqual(calls, allowed ? [expected] : [], `${action} late=${late} ${JSON.stringify(patch)}`);
        assert.equal(session.pendingEdits, 0);
      }
    }
  }
});

test('current: emoji input and delete recheck local editing permission without requiring FULL', () => {
  let state;
  const calls = [];
  const p = componentProbe(read('components/ime/ImeEmojiPanel'), ['canEditNow', 'editEmoji'], {
    imeStorage: { get: key => state[key] }, session: { insertKaomoji: text => calls.push(text), backspace: () => calls.push('delete') },
  });
  const base = { connected: true, chinese: true, rimeReady: true, fullAccess: false, editorVerified: false, voicePhase: 'idle' };
  for (const patch of [{ connected: false }, { actorBlocked: true }, { pendingCommit: true }, { rimeReady: false },
    { voicePhase: 'recording' }, { voicePhase: 'processing' }, { voiceHolding: true }, { writeInFlight: true },
    { commitNeedsConfirmation: true }]) {
    state = { ...base, ...patch };
    p.editEmoji('😀'); p.editEmoji();
    assert.deepEqual(calls, [], JSON.stringify(patch));
  }
  for (const patch of [{}, { chinese: false, rimeReady: false }, { actorActive: true, rimeReady: false }]) {
    state = { ...base, ...patch };
    p.editEmoji(''); p.editEmoji('😀'); p.editEmoji();
    assert.deepEqual(calls.splice(0), ['😀', 'delete']);
  }
});

test('current: editor button permissions cover all flag combinations in four voice phases', () => {
  const p = componentProbe(read('components/ime/ImeFunctionPanels'), ['editAllowed']);
  const fields = ['connected', 'editorVerified', 'password', 'live', 'actorBlocked', 'pendingCommit',
    'confirmPending', 'writing', 'voiceHolding', 'fullAccess'];
  for (let mask = 0; mask < 1024; mask++) {
    fields.forEach((field, i) => { p[field] = Boolean(mask & (1 << i)); });
    for (const phase of ['idle', 'recording', 'processing', 'review']) {
      p.voicePhase = phase;
      const ready = phase === 'idle' && (mask === 3 || mask === 515);
      assert.equal(p.editAllowed(false), ready);
      assert.equal(p.editAllowed(true), ready && p.fullAccess);
    }
  }
});

test('current: tool grid preserves order and usable widths through resize and paging', () => {
  const text = read('components/ime/ImeFunctionPanels').split('export struct ImeFunctionPanels')[1];
  const ids = Array.from({ length: 10 }, (_, i) => `item${i}`);
  const stored = ['modes', ...ids, 'system'];
  const p = componentProbe(text, ['tools', 'pages', 'sizeTools'], { session: { imeToolOrder: () => stored } });
  Object.assign(p, { toolColumns: 4, toolPageIndex: 1 });
  for (let width = 160; width <= 1200; width++) {
    const first = p.pages()[p.toolPageIndex][0];
    p.sizeTools(width);
    const pages = p.pages();
    assert.ok(pages[p.toolPageIndex].includes(first));
    assert.deepEqual(Array.from(pages.flat()), ids);
    assert.ok(pages.every(page => page.length <= 2 * p.toolColumns));
    assert.ok((width - 8 - 8 * (p.toolColumns - 1)) / p.toolColumns >= 44);
    assert.equal(p.toolColumns, width < 208 ? 3 : 4);
  }
  for (const width of [0, -1, NaN, Infinity]) { p.sizeTools(width); assert.equal(p.toolColumns, 4); }
  assert.ok(text.includes('this.sizeTools(Number(area.width))'));
  assert.ok(text.includes(".columnsTemplate(this.toolColumns === 3 ? '1fr 1fr 1fr' : '1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')"));
  assert.ok(text.includes('.index(this.toolPageIndex)') && text.includes('this.toolSwiper.changeIndex(index)'));
});

test('current: photo starts directly, toolbar cancel rolls back and confirm saves a snapshot', () => {
  const text = read('components/ime/ImeFunctionPanels').split('export struct ImeFunctionPanels')[1];
  const calls = [];
  const session = { imeToolOrder: () => ['photo', 'customize'], openPhotoCapture: () => calls.push('photo'),
    confirmToolbarEditor: (slots, tools) => calls.push([slots, tools]) };
  const p = componentProbe(text, ['selectTool', 'initToolbarDraft', 'removeDraftSlot', 'cancelToolbarEdit', 'confirmToolbarEdit'], { session });
  p.selectTool('photo');
  assert.equal(p.panel, '拍照输入');
  assert.deepEqual(calls.splice(0), ['photo']);
  p.storedSlots = ['photo', 'polish', '', ''];
  p.initToolbarDraft(); p.removeDraftSlot('photo'); p.cancelToolbarEdit();
  assert.deepEqual(p.draftSlots, p.storedSlots);
  assert.notEqual(p.draftSlots, p.storedSlots);
  assert.equal(calls.length, 0);
  p.removeDraftSlot('photo'); p.confirmToolbarEdit();
  p.draftSlots[1] = ''; p.draftTools.length = 0;
  assert.deepEqual(calls, [[['', 'polish', '', ''], ['photo', 'customize']]]);
  assert.equal(p.panel, '工具');
});

test('current: floating voice preserves navigation on rejection and requires a separate mic tap', async () => {
  let state;
  const effects = [];
  const imeStorage = { get: k => state[k], setOrCreate: k => effects.push(k) };
  const session = componentProbe(read('inputmethod/InputSession'),
    ['voiceEntryBlocked', 'voiceAllowed', 'canOpenFloatingVoice', 'async startVoice'], { imeStorage });
  Object.assign(session, { context: {}, client: {}, privacyRestricted: () => false,
    fullAccess: () => state.fullAccess, requireFullAccess: () => state.fullAccess, voiceError() {} });
  const panel = componentProbe(source, ['openFloatingVoice'], { session, panelLayout: { select: x => effects.push(x) } });
  assert.ok(source.includes('.onClick(() => this.openFloatingVoice())'));
  const ready = { connected: true, editorVerified: true, fullAccess: true, voicePhase: 'idle' };
  panel.panel = '工具';
  for (const patch of [{ fullAccess: false }, { connected: false }, { editorVerified: false }, { password: true },
    { pendingCommit: true }, { commitNeedsConfirmation: true }, { writeInFlight: true }, { preedit: 'ni hao' },
    { voiceHolding: true }, ...['starting','recording','processing','review','inserting'].map(voicePhase => ({ voicePhase }))]) {
    state = { ...ready, ...patch };
    panel.openFloatingVoice();
    await session.startVoice();
    assert.equal(panel.panel, '工具');
    assert.deepEqual(effects, [], JSON.stringify(patch));
  }
  state = ready;
  session.live = { canHandoff: () => false };
  panel.openFloatingVoice();
  assert.equal(panel.panel, '工具');
  session.live = null;
  panel.openFloatingVoice();
  assert.equal(panel.panel, '');
  assert.deepEqual(effects, ['voice']);
});

test('current: stale or denied voice holds cannot move, release or cancel a later recording', () => {
  for (const end of ['Up', 'Cancel', 'multi', 'unmount']) for (const mode of ['owned', 'denied', 'replaced']) {
    const effects = [], timers = [];
    let active = 1;
    const session = { beginVoiceHold: () => mode === 'denied' ? -1 : active,
      ownsVoiceHold: token => token === active, moveVoiceHold: dy => effects.push(dy),
      releaseVoiceHold: () => effects.push('release'), cancelVoiceHold: () => effects.push('cancel'),
      startVoice: () => effects.push('unexpected tap') };
    const p = componentProbe(read('components/ime/ImeVoicePanel'), ['touch','cancelPress','aboutToDisappear','tap','copyOnly'], {
      session, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 }, clearTimeout() {},
      setTimeout(fn, delay) { assert.equal(delay, 320); return timers.push(fn); } });
    Object.assign(p, { phase: 'idle', pointer: -1, voiceToken: -1, pressEpoch: 0 });
    const touch = (type, windowY, touches = []) => p.touch({ type, touches, changedTouches: [{ id: 7, windowY }] });
    touch(0, 90);
    touch(3, 90);
    touch(0, 90);
    timers[0]();
    assert.equal(p.consumed, false, 'cancelled timer cannot claim a reused pointer');
    timers[1]();
    if (mode !== 'owned') active++;
    touch(1, 50);
    if (end === 'unmount') p.aboutToDisappear();
    else if (end === 'multi') touch(1, 50, [{}, {}]);
    else touch(end === 'Up' ? 2 : 3, 45);
    p.tap();
    p.aboutToDisappear();
    assert.deepEqual(effects, mode !== 'owned' ? [] : end === 'Up' ? [-40, -45, 'release'] : [-40, 'cancel'], `${mode}/${end}`);
  }
});

test('current: floating handle shares the layout budget and ends each drag exactly once', () => {
  const layout = read('inputmethod/PanelLayout');
  assert.match(layout, /FLOAT_HANDLE_VP: number = 32;/);
  assert.match(layout, /fittedHeight = .*FLOAT_HANDLE_VP/);
  assert.ok(source.includes(".height(FLOAT_HANDLE_VP).width('100%')"));
  assert.ok(source.includes('this.floatMoveTouch(e)') && source.includes("panelLayout.select('standard')"));
  for (const end of ['up', 'empty', 'cancel', 'multi', 'resize', 'mode', 'unmount']) {
    const effects = [];
    const panelLayout = { beginMove: () => effects.push('begin'), drag: (x,y) => effects.push([x,y]), endMove: () => effects.push('end') };
    const p = componentProbe(source, ['finishFloatMove', 'floatMoveTouch', 'aboutToDisappear'], {
      panelLayout, inputSession: { unbindPresentationFrame() {} }, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 } });
    Object.assign(p, { mode: 'floating', movePointer: -1, cornerId: -1, panel: '', unbindHostKeyboard() {} });
    const touch = (type, x, count = 1) => p.floatMoveTouch({ type, touches: Array(count).fill({}),
      changedTouches: x === undefined ? [] : [{ id: 2, displayX: x, displayY: 100 - x }] });
    touch(0, NaN); touch(0, 20); touch(1, Infinity); touch(1, 50);
    if (end === 'unmount') p.aboutToDisappear();
    else if (end === 'up') touch(2, 50);
    else if (end === 'empty') touch(2, undefined, 0);
    else if (end === 'cancel') touch(3);
    else {
      if (end === 'mode') p.mode = 'standard';
      if (end === 'resize') p.panel = '键盘大小';
      touch(1, 60, end === 'multi' ? 2 : 1);
    }
    assert.equal(p.movePointer, -1, end);
    touch(1, 70); touch(3); p.aboutToDisappear();
    assert.deepEqual(effects, ['begin', [30, -30], 'end'], end);
  }
});

test('floating release uses the final valid screen point or retains the last valid bounds', () => {
  const TouchType = { Down: 0, Move: 1, Up: 2, Cancel: 3 };
  const event = (type, x) => ({ type, touches: type === 2 ? [] : [{}], stopPropagation() {},
    changedTouches: [{ id: 7, displayX: x, displayY: 200 - x }] });
  const moves = [];
  const drag = componentProbe(source, ['floatMoveTouch', 'finishFloatMove'], { TouchType,
    panelLayout: { beginMove() {}, drag: (x, y) => moves.push([x, y]), endMove: () => moves.push('end') } });
  Object.assign(drag, { mode: 'floating', cornerId: -1, movePointer: -1 });
  for (const e of [event(0, 10), event(1, 25), event(2, 33)]) drag.floatMoveTouch(e);
  assert.deepEqual(moves, [[15, -15], [23, -23], 'end']);
  for (const edge of ['top-left', 'top-right', 'bottom-left', 'bottom-right']) {
    const bounds = [];
    const p = componentProbe(source, ['cornerTouch'], { TouchType, panelLayout: {
      floatingOffset: () => [0.5, 20], floatingResize: (_, w, h, x, y, dx, dy) => [w+dx, h+dy, x, y],
      setFloatingBounds: (w, h, x, y, commit = true) => bounds.push([w, h, x, y, commit]) } });
    Object.assign(p, { cornerId: -1, movePointer: -1, keyboardWidth: 388, heightVp: 320, extensionVp: 0, lastCorner: [] });
    for (const e of [event(0, NaN), event(0, 10), event(1, 25), event(2, Infinity)]) p.cornerTouch(edge, e);
    assert.deepEqual(bounds, [[415, 305, 0.5, 20, false], [415, 305, 0.5, 20, true]], edge);
    assert.equal(p.cornerId, -1);
    bounds.length = 0;
    p.cornerTouch(edge, event(0, 10));
    p.cornerTouch(edge, event(1, 25));
    const other = event(2, 900);
    other.changedTouches[0].id = 8;
    p.cornerTouch(edge, { ...other, touches: [{ id: 7 }] });
    p.cornerTouch(edge, { ...other, touches: [{ id: 7 }], changedTouches: [] });
    assert.equal(p.cornerId, 7, edge);
    assert.equal(bounds.length, 1);
    p.cornerTouch(edge, other);
    assert.equal(p.cornerId, -1, edge);
    assert.deepEqual(bounds, [[415, 305, 0.5, 20, false], [415, 305, 0.5, 20, true]], edge);
    p.cornerTouch(edge, event(0, 10));
    p.cornerTouch(edge, { ...event(3, 10), changedTouches: [] });
    assert.equal(p.cornerId, -1);
    assert.deepEqual(bounds.at(-1), [400, 320, 0.5, 20, true]);
  }
});

test('current: microphone ring shows only finite recording levels and never intercepts touches', () => {
  const text = read('components/ime/ImeVoicePanel');
  const p = componentProbe(text, ['levelPercent']);
  for (const phase of ['starting', 'recording', 'idle']) {
    p.phase = phase;
    for (const [level, percent] of [[NaN,0], [Infinity,0], [-Infinity,0], [-1,0], [0,0], [0.37,37], [1,100], [2,100]]) {
      p.level = level;
      assert.equal(p.levelPercent(), phase === 'recording' ? percent : 0);
    }
  }
  assert.match(text, /Progress\(\{ value: this.levelPercent\(\)[^\n]*\n\s*\.width.*'recording' \? ImeTheme.error : ImeTheme.accent\)\s*\.hitTestBehavior\(HitTestMode.None\)/);
});

test('current: compact result reserves a scrollable preview and checks voice authority before dispatch', () => {
  const text = read('components/ime/ImeVoicePanel');
  const p = componentProbe(text, ['micDiameter','close'], { panelLayout: { select: mode => assert.equal(mode,'standard') } });
  const layout = componentProbe(read('inputmethod/PanelLayout'), ['voiceWindowHeight']);
  p.compact = true;
  p.phase = 'idle';
  p.close();
  for (const density of [1,1.5,2,2.625,3,4]) for (let vp = 160; vp <= 1200; vp++) {
    const px = Math.round(vp * density);
    const height = layout.voiceWindowHeight(px, density);
    assert.ok(height <= px && height <= 148 * density + 0.5);
    p.windowHeight = height / density;
    assert.ok(p.micDiameter() >= 44 && p.windowHeight - p.micDiameter() - 6 - 12 >= 30);
  }
  assert.ok(text.includes("this.phase !== 'error' && !(this.compact && this.result())"));
  assert.match(text, /Scroll\(\) \{\s*Text\(this.phase[\s\S]*?\.layoutWeight\(1\).*\.padding\(6\)/);
  const session = read('inputmethod/InputSession');
  const confirm = member('confirmVoice', session);
  assert.ok(confirm.includes('!this.voiceAllowed() || !this.fullAccess()'));
  assert.equal(confirm.split('!this.canInsertVoice(text)').length, 3);
  assert.ok(confirm.indexOf('this.voiceWriteConsumed = true') < confirm.indexOf('grant.client.insertText(text)'));
  assert.ok(member('async startVoice', session).includes('this.voiceEntryBlocked()'));
});

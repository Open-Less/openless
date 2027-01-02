// Run the production ArkTS methods without a device. Only the UI nodes,
// LocalStorage and decoder replay are replaced at the platform boundary.
const assert = require('node:assert/strict')
const fs = require('node:fs')
const path = require('node:path')
const ts = require('typescript')
const read = name => fs.readFileSync(path.join(__dirname, '../entry/src/main/ets', name), 'utf8')
const header = read('components/ime/ImeHeaderBar.ets')
const page = read('pages/InputMethodPanel.ets')
const input = read('inputmethod/InputSession.ets')
function between(source, start, stop) {
  const a = source.indexOf(start), b = source.indexOf(stop, a + start.length)
  assert.ok(a >= 0 && b > a, `${start} ... ${stop}`)
  return source.slice(a, b)
}
function compile(source, globals = {}) {
  const js = ts.transpileModule(source, { compilerOptions: { target: ts.ScriptTarget.ES2020, module: ts.ModuleKind.CommonJS } }).outputText
  const exports = {}
  Function('exports', ...Object.keys(globals), js)(exports, ...Object.values(globals))
  return exports
}
const metrics = compile(read('inputmethod/KeyboardMetrics.ts'))
const presentation = compile(read('inputmethod/PanelPresentation.ts'))
const storage = new Map([['chinese', true]])
const { Legacy } = compile(`export class Legacy {
  ${between(input, '  movePreeditCursor(position:', '  private rebuildEncoding(')}
  ${between(input, '  backspace(repeat:', '    if (!repeat && !imeStorage')}
    throw Error('Unexpected tail delete')
  }
  playKeySound() {}
  rebuildEncoding(text, pos) { this.encoding = text; this.rimeCursorFor = pos }
}`, { imeStorage: { get: k => storage.get(k), setOrCreate: (k,v) => storage.set(k,v) } })
const session = new Legacy()
const { Header, Page } = compile(`export class Header {
  ${between(header, '  private compositionChanged(): void {\n    if (!this.draft', '  @Builder pinyinBar(').replaceAll('@State ', '')}
  ${between(header, '  @State private headerWidth', '  @Builder otpChip').replaceAll('@State ', '')}
}
export class Page {
  ${between(page, '  private fixed()', '  private clearPreview()')}
}`, { ...metrics, ...presentation, panelLayout: { setPillArea() {} }, raisedExtensionHeight: () => 0, session, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 }, Scroller: class {
  x = 0
  currentOffset() { return { xOffset: this.x } }
  scrollTo({xOffset}) { this.x = xOffset }
} })
const pageModel = Object.assign(new Page(), { heightVp: 330, extensionVp: 0, inset: 12, bottomOff: 8, previewBody: -1, previewBottom: -1, raisedPanel: '', panel: '' })
const h = Object.assign(new Header(), { raiseHeight: pageModel.raiseHeight(), panel: '', cursor: -1, headerWidth: 800 })
assert.equal(pageModel.surfaceHeight() + h.raiseHeight, pageModel.heightVp)
assert.equal(h.editHeight(), 18)
function draft(raw) {
  storage.set('preedit', raw)
  session.encoding = raw.replace(/ /g, '')
  h.draft = raw
  h.cursor = -1
  h.compositionChanged()
  measure()
}
function measure() {
  Array.from(h.displayMap().display).forEach((ch, i) => h.measureChar(h.charWidthRevision, ch, i, { width: ch === 'i' ? 6 : ch === "'" ? 5 : 12 }))
}
function touch(type, x) { h.pillTouch({ type, changedTouches: [{ x, y: 8 }] }) }
function tap(x) {
  const revision = h.charWidthRevision
  touch(0,x); touch(2,x)
  if (revision !== h.charWidthRevision) measure()
  h.cursor = storage.get('draftCursor')
  h.cursorChanged()
}
draft('ni hao')
assert.equal(h.displayMap().display, "ni'hao")
tap(0); assert.equal(h.caretX(), 2)
session.backspace(); assert.equal(session.encoding, 'nihao')
assert.equal(h.editHeight(), 26)
assert.equal(h.editFontSize(), '17vp')
// Keep the editing hit area above the entire candidate header.
const keyboardTop = h.raiseHeight + metrics.HEADER_HEIGHT
assert.equal(keyboardTop + pageModel.body() + pageModel.bottomBand(), pageModel.heightVp)
assert.ok(h.editHeight() + metrics.CANDIDATE_HEIGHT <= keyboardTop)
assert.equal(h.contentWidth(), 64)
assert.match(header, /this\.editing \? 0 : Math\.max\(0, this\.raiseHeight - PREEDIT_HEIGHT\)/)
assert.equal(h.editHeight(), h.raiseHeight)
tap(20); assert.equal(h.cursor, 2)
tap(25); assert.equal(h.cursor, 3); assert.equal(session.preeditCursor(), 2)
tap(37); assert.equal(h.cursor, 4); assert.equal(h.caretX(), 37)
session.insertAtPreeditCursor('x'); assert.equal(session.encoding, 'nihxao')
session.backspace(); assert.equal(session.encoding, 'nihao')
session.backspace(); assert.equal(session.encoding, 'niao')
draft('nihao'); tap(20); assert.equal(h.caretX(), 20); assert.equal(h.cursor, 2)
tap(25); assert.equal(h.caretX(), 25); assert.equal(h.cursor, 2)
tap(500); assert.equal(h.cursor, -1); assert.equal(h.caretX(), 61)
draft("ni'hao"); tap(25); assert.equal(session.preeditCursor(), 3)
draft('ni hao ni hao ni hao'); h.pillViewport = 60; h.cursorChanged()
assert.ok(h.pinyinScroller.x > 0)
h.pinyinScroller.x = 24; h.pillScroll = 0 // scroll callback still pending
tap(13); assert.equal(h.cursor, 4); assert.equal(h.caretX(), 37)
touch(0, 10); touch(1, 50); touch(2, 10); assert.equal(storage.get('draftCursor'), 4)
for (const replacement of ['bei jing', '', 'ni hao']) {
  touch(0, 2)
  draft(replacement)
  storage.set('draftCursor', -1)
  session.rimeCursorFor = -1
  touch(2, 2)
  assert.equal(storage.get('draftCursor'), -1, 'old touch must not reposition the replacement spelling')
  assert.equal(session.preeditCursor(), -1)
  assert.equal(h.tappedBoundary, -1)
}
h.pinyinScroller.x = 0
tap(2); assert.equal(session.preeditCursor(), 0)
h.draft = ''; h.compositionChanged(); assert.equal(h.editHeight(), 18)
const bar = between(header, '  @Builder pinyinBar(', '  @State private headerWidth')
assert.equal(bar.match(/Rect\(\)/g).length, 1)
assert.match(bar, /\.onTouch\(.*pillTouch/)
assert.match(bar, /\.width\(this\.pillWidth\(\)\)\.height\(this\.editHeight\(\)\)\s*\.onDidScroll/)
assert.match(bar, /\.align\(Alignment.Start\)/)
assert.match(bar, /\.padding\(\{ left: 2, right: 3 \}\)\.height\(this.editHeight\(\)\)\s*\.backgroundColor\(\$r\('app\.color\.ime_preedit_surface'\)\)/)
assert.match(bar, /\.stroke\(Color.Transparent\)\.strokeWidth\(0\)/)
assert.equal(h.editFontSize(), '13vp')
// Re-measure the same letters after the 13 -> 17vp font switch.
h.pinyinScroller.x = 0 // new Scroll node, short content has no scroll range
draft('ling'); tap(14); assert.equal(h.cursor, 1)
h.measureChar(h.charWidthRevision, 'l', 0, { width: 14.25 }); assert.equal(h.caretX(), 16.25)
tap(16.25); assert.equal(h.cursor, 1)
h.raiseHeight = 0; assert.equal(h.editHeight(), 18); assert.equal(h.editFontSize(), '13vp')
assert.doesNotMatch(bar, /✕|clearPreedit|fontColor\(Color\.Black\)/)
assert.ok(bar.includes('.fontColor(ImeTheme.label)') && bar.includes('.fill(Color.Black)'))
assert.equal(bar.match(/backgroundColor/g).length, 1)
const ink = between(bar, 'Row() {', '// Keep the only caret')
assert.doesNotMatch(ink, /\.(?:width|layoutWeight|flexGrow)\(/, 'white backing must wrap glyphs')
const host = between(header, 'this.pinyinBar(this.charWidthRevision)', '.hitTestBehavior(HitTestMode.Default)')
assert.match(host, /\.backgroundColor\(Color.Transparent\)/)
assert.equal(host.match(/backgroundColor/g).length, 1)
for (const width of [320, 600, 1024]) {
  h.headerWidth = width
  draft('ni')
  assert.equal(h.contentWidth(), 23)
  assert.ok(h.pillWidth() > h.contentWidth())
  draft('ni'.repeat(64))
  assert.ok(h.contentWidth() > h.pillWidth())
}
console.log('IME preedit PASS: native reserve, hit geometry, separators, caret, scroll, insert and backspace')

// Exercise the real queued editor and native adapter, not the synchronous header stub.
async function backfill() {
  const { NativePinyin } = compile(read('inputmethod/NativePinyin.ts'))
  const { pinyinComplete } = compile(read('inputmethod/PinyinSyllables.ets'))
  const calls = []
  const menus = new Map()
  const dispatch = async frame => {
    const { request, command } = JSON.parse(frame)
    const raw = command.request.raw
    calls.push(raw)
    const fixture = process.env.IME_BACKFILL_ROWS
    const candidates = fixture ? JSON.parse(fixture)[raw] : [
      { id: '1', text: raw === 'qsdengyxia' ? '请稍等一下' : '轻松地游戏啊', consume_end: raw.length }
    ]
    if (!fixture && raw === 'qsdyxia') candidates.push({ id: '2', text: '请稍等一下', consume_end: raw.length })
    const reply = { status: null, generation: '1', revision: '1', candidates }
    return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) })
  }
  const ime = new NativePinyin('native:1', dispatch, true, pinyinComplete, () => [])
  const { Editor } = compile(`export class Editor {
    ${between(input, '  movePreeditCursor(position:', '  /**\n   * Expanded-candidate left rail')}
    ${between(input, '  private finishPublish(state:', '  // Fetch the NEXT candidate batch')}
    reserveEdit() { this.pendingEdits++; return true }
    prefetchCandidates(state) { menus.set(state.input, state.candidates); return state.candidates }
    presentCandidates() {} nativeRail() { return false } scheduleCloud() {}
  }`, { imeStorage: { get: k => storage.get(k), setOrCreate: (k,v) => storage.set(k,v) },
    menus, rimeRequest: (op, id, arg) => ime.request(op, arg) })
  const editor = Object.assign(new Editor(), { client: {}, rimeSession: 'native:1', queue: Promise.resolve(), pendingEdits: 0, compositionDigits: '' })
  for (const key of 'qsdyxia') {
    const state = await ime.request('key', String(key.charCodeAt(0)))
    editor.finishPublish(state, state.candidates, 0, false)
  }
  editor.movePreeditCursor(storage.get('preedit').indexOf('d') + 1)
  for (const key of 'eng') editor.insertAtPreeditCursor(key)
  await editor.queue
  for (const draft of ['qsdeyxia', 'qsdenyxia']) {
    assert.ok(menus.get(draft).slice(1, 5).includes('请稍等一下'), draft)
    assert.equal(menus.get(draft).filter(s => s === '请稍等一下').length, 1)
  }
  assert.equal(calls.at(-1), 'qsdengyxia')
  assert.equal(editor.encoding, 'qsdengyxia')
  assert.equal(editor.preeditCursor(), 6)
  assert.equal(editor.localCandidates[0], '请稍等一下')
  assert.equal(editor.pendingEdits, 0)
  const fixtures = process.env.IME_BACKFILL_EXTRA
  if (fixtures) {
    const { rows, sequences } = JSON.parse(fixtures)
    for (const [word, sequence] of sequences) {
      const input = new NativePinyin('native:2', async frame => {
        const { request, command } = JSON.parse(frame)
        const reply = { status: null, generation: '1', revision: '1', candidates: rows[command.request.raw] || [] }
        return JSON.stringify({ ok: true, response: JSON.stringify({ request, events: [{ event: 'text_candidates', reply }] }) })
      }, true, pinyinComplete, () => [])
      let state = await input.request('t9_encoding', sequence[0])
      for (const raw of sequence.slice(1)) {
        state = await input.request('replace_encoding', state.revision + '@' + raw)
        assert.equal(state.candidates[0], rows[raw][0].text)
        assert.ok(state.candidates.slice(0, 5).includes(word), raw)
      }
    }
  }
  console.log('PASS queued mixed-initial backfill')
}
backfill().catch(error => { console.error(error); process.exitCode = 1 })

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
  ${between(header, '  private compositionChanged(): void {\n    if (!this.draft', '  @Builder pinyinBar()').replaceAll('@State ', '')}
  ${between(header, '  private inlinePill()', '  @Builder otpChip')}
}
export class Page {
  ${between(page, '  private fixed()', '  private clearPreview()')}
}`, { ...metrics, ...presentation, raisedExtensionHeight: () => 0, session, TouchType: { Down: 0, Move: 1, Up: 2, Cancel: 3 }, Scroller: class {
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
  Array.from(h.displayMap().display).forEach((ch, i) => h.measureChar(ch, i, { width: ch === 'i' ? 6 : ch === "'" ? 5 : 12 }))
}
function touch(type, x) { h.pillTouch({ type, changedTouches: [{ x, y: 8 }] }) }
function tap(x) {
  touch(0,x); touch(2,x)
  h.cursor = storage.get('draftCursor')
  h.cursorChanged()
}
draft('ni hao')
assert.equal(h.displayMap().display, "ni'hao")
tap(0); assert.equal(h.caretX(), 2)
session.backspace(); assert.equal(session.encoding, 'nihao')
assert.equal(h.editHeight(), 35)
assert.equal(h.editFontSize(), '17vp')
// Same 35vp for painting and hit testing, ending exactly at the first candidate.
const keyboardTop = h.raiseHeight + metrics.HEADER_HEIGHT
assert.equal(keyboardTop + pageModel.body() + pageModel.bottomBand(), pageModel.heightVp)
assert.ok(h.editHeight() + metrics.CANDIDATE_HEIGHT <= keyboardTop)
assert.match(header, /\.width\(this\.pillWidth\(\)\)\.height\(this\.editHeight\(\)\)\s*\.backgroundColor\(Color.Transparent\)/)
assert.match(header, /this\.editing \? 0 : Math\.max\(0, this\.raiseHeight - PREEDIT_HEIGHT\)/)
assert.equal(h.editHeight(), h.raiseHeight + (metrics.HEADER_HEIGHT - metrics.CANDIDATE_HEIGHT) / 2)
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
h.draft = ''; h.compositionChanged(); assert.equal(h.editHeight(), 18)
const bar = between(header, '  @Builder pinyinBar()', '  @State private headerWidth')
assert.equal(bar.match(/Rect\(\)/g).length, 1)
assert.match(bar, /\.onTouch\(.*pillTouch/)
assert.match(bar, /\.width\(this\.pillWidth\(\)\)\.height\(this\.editHeight\(\)\)\s*\.onDidScroll/)
assert.match(bar, /\.textShadow\(\[/)
assert.equal(bar.match(/color: ImeTheme\.panel/g).length, 4)
assert.match(bar, /\.stroke\(ImeTheme\.label\)\.strokeWidth/)
assert.equal(h.editFontSize(), '13vp')
// Re-measure the same letters after the 13 -> 17vp font switch.
h.pinyinScroller.x = 0 // new Scroll node, short content has no scroll range
draft('ling'); tap(14); assert.equal(h.cursor, 1)
h.measureChar('l', 0, { width: 14.25 }); assert.equal(h.caretX(), 16.25)
tap(16.25); assert.equal(h.cursor, 1)
h.raiseHeight = 0; assert.equal(h.editHeight(), 18); assert.equal(h.editFontSize(), '13vp')
assert.doesNotMatch(bar, /✕|clearPreedit|backgroundColor/)
assert.match(header, /this\.pinyinBar\(\)[^]*?\.backgroundColor\(Color.Transparent\)/)
console.log('IME preedit PASS: native reserve, hit geometry, separators, caret, scroll, insert and backspace')

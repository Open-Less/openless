import { util } from '@kit.ArkTS'
import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

const MARKS = '一丨丿丶乛＊'
const CODES = 'hspnz*'
const PUNCTUATION: string[] = ['，', '。', '？', '！']
// Android ImeStrokePanel.buildStrokeBody five-column board (ImeFiveColumnBoard:
// five equal columns by four equal rows, merged Enter via rowSpan):
//   row 1: 一丨丿丶乛 (1-5 corner hints)  row 2: 通配/分词/：/清空/⌫
//   row 3: ，。？！ + merged green Enter (rows 3-4)  row 4: 符号/中英/空格/123
// The turning stroke reads 乛 like Android's glyph; code stays 'z' (MARKS[4]).

@Component
export struct ImeStrokeKeyboard {
  @Link panel: string
  @Link keyboard: string
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @Prop h: number = 44
  @State code: string = ''
  @State words: string[] = []
  @State status: string = '正在加载笔画…'
  private table: string[] = []

  aboutToAppear(): void { this.load() }
  private async load(): Promise<void> {
    const context = this.getUIContext().getHostContext()
    if (!context) { this.status = '笔画码表不可用'; return }
    try {
      const bytes = await context.resourceManager.getRawFileContent('stroke/han.tsv')
      this.table = util.TextDecoder.create('utf-8').decodeToString(bytes).split('\n')
      this.lookup(this.code)
    } catch (_) { this.status = '笔画码表不可用' }
  }

  private lookup(code: string): void {
    this.code = code.slice(0, 48)
    this.words = []
    if (!this.table.length) return
    this.status = this.code ? '无匹配字' : '依次输入笔画，＊代替任意一笔'
    if (!this.code) return
    const pattern = new RegExp('^' + this.code.replace(/\*/g, '[hspnz]'))
    const exact: string[] = []
    const prefix: string[] = []
    for (const row of this.table) {
      if (!pattern.test(row)) continue
      const tab = row.indexOf('\t')
      if (tab < 0) continue
      const list = tab === this.code.length ? exact : prefix
      if (list.length >= 48) continue
      const word = row.slice(tab + 1).trim()
      if (word && !list.includes(word)) list.push(word)
    }
    this.words = exact.concat(prefix.filter((word: string) => !exact.includes(word))).slice(0, 48)
  }

  private applyMode(id: string): void {
    const outcome = switchKeyboardMode(id, this.live, this.actorEnabled, this.zh)
    if (outcome.notice) {
      reportModeNotice(outcome.notice)
      this.panel = '键盘'
      return
    }
    this.keyboard = outcome.keyboard
    this.panel = ''
  }
  private choose(word: string): void {
    if (!word) return
    session.actorLiteral(word)
    this.lookup('')
  }
  private press(key: string): void {
    const index = MARKS.indexOf(key)
    if (index >= 0) this.lookup(this.code + CODES.charAt(index))
    else if (key === '通配') this.lookup(this.code + '*')
    else if (key === '分词') session.insert("'")
    else if (key === '：') session.insertSymbol('：')
    else if (key === '清空') this.lookup('')
    else if (key === '重输') this.lookup('')
    else if (key === '删除') {
      if (this.code) this.lookup(this.code.slice(0, -1))
      else session.backspace()
    } else if (key === '123') this.panel = '数字'
    else if (key === '语音') this.panel = key
    else this.choose(key)
  }
  private strike(label: string): string {
    // Android keyButton isWhite: strokes, 通配, fixed punctuation and space
    // take the key colour; every other cell takes the auxiliary colour.
    return MARKS.includes(label) || label === '通配' || PUNCTUATION.includes(label) ? '#FCFDFD' : '#BEC1C6'
  }
  // Merged Enter is GridItem index 14 (after ！ at 13): [rowStart,columnStart,
  // rowSpan,columnSpan] per SDK grid.d.ts onGetIrregularSizeByIndex. Items
  // 15-18 then flow to row 4 cols 1-4 under the regular formula.
  private irregularSize(index: number): [number, number, number, number] {
    return index === 14 ? [2, 4, 2, 1] : [Math.floor(index / 5), index % 5, 1, 1]
  }
  // HM-P1-E: glyphs track the keyboard/key height like every other layer:
  // call sites pass the raw design size plus glyphScale (never a pre-scaled
  // size, which would scale twice). The drawn delete/enter glyphs floor at
  // 0.85x inside ImeKey's own glyph scaling.
  private keyScale(): number { return ImeMetrics.scaleFor(this.h) }
  build() {
    Column({ space: 6 }) {
      Row() {
        if (this.code) {
          Text(this.code.split('').map((c: string) => MARKS.charAt(CODES.indexOf(c))).join(''))
            .fontSize('14vp').maxLines(1).constraintSize({ maxWidth: '30%' })
        }
        Scroll() {
          Row() {
            if (!this.words.length) { Text(this.status).fontSize('13vp') }
            ForEach(this.words, (word: string) => {
              Text(word).fontSize('20vp').padding({ left: 10, right: 10 }).height(30).onClick(() => this.choose(word))
            })
          }
        }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1).align(Alignment.Start)
      }.height(30).width('100%')
      // Android ImeFiveColumnBoard parity: 5 equal columns x 4 equal rows in
      // one Grid (SDK grid.d.ts GridLayoutOptions: regularSize/irregularIndexes/
      // onGetRectByIndex [rowStart,columnStart,rowSpan,columnSpan]); merged Enter
      // = item 14 (rows 3-4, col 5). Corner hints stay the existing ImeKey hint fields.
      Grid(undefined, {
        regularSize: [1, 1],
        irregularIndexes: [14],
        onGetRectByIndex: (index: number): [number, number, number, number] => this.irregularSize(index)
      }) {
        GridItem() { ImeKey({ label: '一', labelSize: ImeMetrics.STROKE_GLYPH, hint: '1', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('一'), tap: () => this.press('一') }) }
        GridItem() { ImeKey({ label: '丨', labelSize: ImeMetrics.STROKE_GLYPH, hint: '2', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('丨'), tap: () => this.press('丨') }) }
        GridItem() { ImeKey({ label: '丿', labelSize: ImeMetrics.STROKE_GLYPH, hint: '3', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('丿'), tap: () => this.press('丿') }) }
        GridItem() { ImeKey({ label: '丶', labelSize: ImeMetrics.STROKE_GLYPH, hint: '4', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('丶'), tap: () => this.press('丶') }) }
        GridItem() { ImeKey({ label: '乛', labelSize: ImeMetrics.STROKE_GLYPH, hint: '5', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('乛'), tap: () => this.press('乛') }) }
        GridItem() { ImeKey({ label: '通配', labelSize: ImeMetrics.FUNCTION, hint: '*', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('通配'), tap: () => this.press('通配') }) }
        GridItem() { ImeKey({ label: '分词', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('分词') }) }
        GridItem() { ImeKey({ label: '：', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', punctuation: true, tap: () => this.press('：') }) }
        GridItem() { ImeKey({ label: '清空', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('清空') }) }
        GridItem() { ImeKey({ label: '⌫', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('删除') }) }
        GridItem() { ImeKey({ label: '，', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('，'), punctuation: true, tap: () => session.insertSymbol('，') }) }
        GridItem() { ImeKey({ label: '。', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('。'), punctuation: true, tap: () => session.insertSymbol('。') }) }
        GridItem() { ImeKey({ label: '？', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('？'), punctuation: true, tap: () => session.insertSymbol('？') }) }
        GridItem() { ImeKey({ label: '！', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: this.strike('！'), punctuation: true, tap: () => session.insertSymbol('！') }) }
        GridItem() { ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, enterGlyph: true, color: '#1CC58E', tap: () => session.enter() }) }
        GridItem() { ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => { this.panel = '符号' } }) }
        GridItem() { ImeKey({ label: this.zh ? '中' : 'EN', labelSize: ImeMetrics.FUNCTION, language: true, color: '#BEC1C6', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, modeChoice: true, currentKeyboard: this.keyboard, chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() }) }
        GridItem() { ImeKey({ label: '空格', labelSize: ImeMetrics.SPACE, glyphScale: this.keyScale(), micSpace: true, flat: true, radius: ImeMetrics.FLAT_RADIUS, hold: 'voice', tap: () => { if (this.code) this.choose(this.words[0]); else session.space() } }) }
        GridItem() { ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => { this.panel = '数字' } }) }
      }.columnsTemplate('1fr 1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr 1fr 1fr')
        .columnsGap(ImeMetrics.GAP).rowsGap(ImeMetrics.ROW_GAP)
        .width('100%').layoutWeight(1)
    }.width('100%').height('100%')
  }
}

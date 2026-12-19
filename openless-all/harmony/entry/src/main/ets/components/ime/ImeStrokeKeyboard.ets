import { util } from '@kit.ArkTS'
import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

const MARKS = '一丨丿丶乙＊'
const CODES = 'hspnz*'
const PUNCTUATION: string[] = ['，', '。', '？', '！']
// HM-P1-E stroke layout, in standard stroke order (横/竖/撇/捺/折):
// codes h s p n z, each with its 1-5 numeral hint in the cap corner.
// The five strokes sit as two large rows (3 + 2) in the centre column;
// 通配/分词 move to the right-hand utility rail, and 123/语音 leave the
// grid entirely (already on the bottom row / long-press space).
const STROKE_KEYS: string[] = ['一', '丨', '丿', '丶', '乙']
const STROKE_HINTS: string[] = ['1', '2', '3', '4', '5']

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
    else if (key === '重输') this.lookup('')
    else if (key === '删除') {
      if (this.code) this.lookup(this.code.slice(0, -1))
      else session.backspace()
    } else if (key === '123') this.panel = '数字'
    else if (key === '语音') this.panel = key
    else this.choose(key)
  }
  private strike(label: string): string {
    // ImeStrokePanel: stroke glyphs and the space bar use the key colour; every
    // command and punctuation cell uses the auxiliary colour.
    return MARKS.includes(label) || label === '通配' ? '#FCFDFD' : '#BEC1C6'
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
      // HM-P1-E body: punctuation rail 12%, stroke grid 68%, utility rail
      // 20% — a three-column body, never a flat 4x3 grid. The five large
      // stroke caps (standard order 横竖撇 / 捺折, 1-5 corner hints) are the
      // only keys in the centre column; 通配/分词/⌫/重输/↵ share the right
      // rail, and every cell keeps a visible gutter (GAP/ROW_GAP).
      Row({ space: ImeMetrics.GAP }) {
        Column({ space: ImeMetrics.ROW_GAP }) {
          ForEach(PUNCTUATION, (mark: string) => {
            ImeKey({ label: mark, labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, color: '#BEC1C6',
              punctuation: true, tap: () => session.insertSymbol(mark) })
          })
        }.width('12%').height('100%')
        Column({ space: ImeMetrics.ROW_GAP }) {
          Row({ space: ImeMetrics.GAP }) {
            ForEach([0, 1, 2], (i: number) => {
              ImeKey({ label: STROKE_KEYS[i], labelSize: ImeMetrics.STROKE_GLYPH, hint: STROKE_HINTS[i],
                glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS,
                color: this.strike(STROKE_KEYS[i]),
                tap: () => this.press(STROKE_KEYS[i]) })
            })
          }.width('100%').layoutWeight(1)
          Row({ space: ImeMetrics.GAP }) {
            ForEach([3, 4], (i: number) => {
              ImeKey({ label: STROKE_KEYS[i], labelSize: ImeMetrics.STROKE_GLYPH, hint: STROKE_HINTS[i],
                glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS,
                color: this.strike(STROKE_KEYS[i]),
                tap: () => this.press(STROKE_KEYS[i]) })
            })
            ImeKey({ label: '通配', labelSize: ImeMetrics.FUNCTION, hint: '*', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS,
              color: this.strike('通配'),
              tap: () => this.press('通配') })
          }.width('100%').layoutWeight(1)
        }.layoutWeight(1).height('100%')
        Column({ space: ImeMetrics.ROW_GAP }) {
          ImeKey({ label: '分词', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('分词') })
          ImeKey({ label: '⌫', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('删除') })
          ImeKey({ label: '重输', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', tap: () => this.press('重输') })
          ImeKey({ label: '↵', glyphScale: this.keyScale(), flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', enterGlyph: true, tap: () => session.enter() })
        }.width('20%').height('100%')
      }.width('100%').layoutWeight(3)
      // The stroke layer keeps its flat ImeActionButton caps but reads the shared
      // function/space/enter sizes so the bottom line matches the other layers.
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), weight: 1.25, flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6',
          tap: () => { this.panel = '符号' } })
        ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', glyphScale: this.keyScale(), weight: 1.1, flat: true, radius: ImeMetrics.FLAT_RADIUS, modeChoice: true, currentKeyboard: this.keyboard,
          chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
        ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), weight: 1.1, flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6', modeTap: true, currentKeyboard: this.keyboard,
          onResizeKeyboard: () => { this.panel = '键盘大小' },
          chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
        ImeKey({ label: '空格', labelSize: ImeMetrics.SPACE, glyphScale: this.keyScale(), weight: 2.8, micSpace: false, flat: true, radius: ImeMetrics.FLAT_RADIUS,
          hold: 'voice', tap: () => { if (this.code) this.choose(this.words[0]); else session.space() } })
        ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, glyphScale: this.keyScale(), weight: 1.25, flat: true, radius: ImeMetrics.FLAT_RADIUS, color: '#BEC1C6',
          tap: () => { this.panel = '数字' } })
        ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, glyphScale: this.keyScale(), weight: 1.6, flat: true, radius: ImeMetrics.FLAT_RADIUS, enterGlyph: true,
          tap: () => session.enter() })
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%')
  }
}

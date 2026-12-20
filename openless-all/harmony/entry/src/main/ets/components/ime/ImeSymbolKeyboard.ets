import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeHeaderBar } from './ImeHeaderBar'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'

const IME_FONT: string = 'HarmonyOS Sans'

// photo_1 数字键盘顶部常用符号快捷行（20 个），末尾 ✕ 仅清空候选栏。
const QUICK: string[] = [',', '。', '.', '°', '”', '“', '+', '\\', '!', '*', '×', '÷', '@', '...', 'π', '[', ']', ',', '/', '《']

// Order and code points follow Android ImeKeyboardLayouts.symbolPage / photo_6.
const TITLES: string[] = ['历史', '中', '英', '括号', '货币', '数学', '拼音', '日文']
const ICONS: string[] = ['◷', '中', '英', '{}', '$¥', '+−', 'ǎ', 'い']
// Index 0 (历史/常用) uses SYMBOL_ROWS below; the rest keep the Android page data.
const PAGES: string[] = [
  '',
  '， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～ ﹗ ﹖',
  ", . / ; : ? ! ' \" ` ~ @ # $ % & * _ - \\ | ( ) [ ] { } >",
  '（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < > « »',
  '¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿ ﷼ ₨',
  '+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ % ∠ ∟',
  'ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê â ǹ',
  'あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の ん は ひ'
]
// photo_6 符号全屏页默认（历史/常用）8 列 × 4 行白底符号格；第 2 行的 @ 占两列。
const SYMBOL_ROWS: string[][] = [
  [',', '。', '.', '°', '”', '“', '+', '\\'],
  ['!', '*', '×', '÷', '@', '...', 'π'],
  [']', '[', ',', '/', '《', '%', '"', ';'],
  ["'", '=', '.', ')', '`', '#', '!', '}']
]
const SYMBOL_COLS: number = 8
// photo_6: 底部分类栏高度与右侧竖轨宽度（网格与右侧 rail 的比例 85:15）。
const SYMBOL_BAR_HEIGHT: number = 48
const SYMBOL_BAR_ICON: number = 21
const SYMBOL_BAR_DISC: number = 42
const SYMBOL_RAIL_WIDTH: string = '15%'

/** Path.commands 用 px，而这里按 24 网格 vp 书写的图标需乘 density。 */
function scaleSymbolCommands(commands: string, scale: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  for (const token of tokens) {
    if (/^[A-Za-z]$/.test(token)) {
      out.push(token)
    } else {
      const value: number = Math.round(Number(token) * scale * 100) / 100
      out.push(String(value === 0 ? 0 : value))
    }
  }
  return out.join(' ')
}

@Component
export struct ImeSymbolBar {
  @Link panel: string
  // Inline quick row for the numeric page; when the host puts this component
  // in the header slot it only reserves the toolbar height (photo_6 symbol
  // page has no quick strip).
  @Prop inline: boolean = false
  @Link raisedPanel: string
  onStep: (direction: number) => void = (direction: number) => {}
  @LocalStorageProp('actorActive') @Watch('refresh') active: boolean = false
  @LocalStorageProp('symbolResetRevision') @Watch('refresh') revision: number = 0
  @State quick: string[] = QUICK

  aboutToAppear(): void { this.refresh() }
  private update(values: string[]): void { this.quick = values.length ? values.slice(0, QUICK.length) : QUICK }
  private refresh(): void {
    this.quick = QUICK
    if (this.active) session.actorSymbolLayout('page', (values: string[]) => this.update(values))
  }
  private send(value: string): void {
    if (this.active) session.actorSymbolInput('page', value, (values: string[]) => this.update(values))
    else session.insertSymbol(value)
    // Android's symbol quick row never collapses the page it sits above.
  }
  @LocalStorageProp('preedit') draft: string = ''
  /**
   * The top-right ✕ only clears the candidate/composition bar back to the
   * empty (未输入) state; the symbol page itself stays open. The legacy
   * path gates clearPreedit on the exact current draft, and the live path
   * clears the field unconditionally.
   */
  private clearCandidates(): void {
    if (this.active) session.actorClearField()
    else if (this.draft) session.clearPreedit(this.draft)
    this.refresh()
  }
  private quickSize(): number { return ImeMetrics.CATEGORY }
  build() {
    Row() {
      if (this.inline) {
        ForEach(this.quick, (value: string) => {
          Text(value).fontSize(`${this.quickSize()}vp`).fontColor(ImeTheme.label)
            .minFontSize('8vp').maxFontSize(`${this.quickSize()}vp`)
            .maxLines(1).textAlign(TextAlign.Center).layoutWeight(1).height(34).lineHeight(34)
            .onClick(() => this.send(value))
        }, (value: string, i: number) => `quick:${i}:${value}`)
        Stack({ alignContent: Alignment.Center }) {
          Text('✕').fontSize('14vp').fontColor(ImeTheme.secondary).maxLines(1).textAlign(TextAlign.Center)
        }.width(26).height(26).borderRadius(13).border({ width: 1.5, color: ImeTheme.secondary })
          .margin({ left: 4 })
          .accessibilityText('清空候选').onClick(() => this.clearCandidates())
      } else {
        // photo_6: the symbol page keeps the toolbar above the grid instead
        // of the old quick strip; the host still slots this component into
        // the header row for panel === '符号'.
        ImeHeaderBar({ panel: $panel, raisedPanel: $raisedPanel,
          onStep: (direction: number) => this.onStep(direction) })
      }
    }.width('100%').height(this.inline ? '100%' : '50vp').alignItems(VerticalAlign.Center)
      .padding({ left: this.inline ? 4 : 0, right: this.inline ? 4 : 0 })
  }
}

@Component
export struct ImeSymbolKeyboard {
  @Link @Watch('onPanelChanged') panel: string
  @Link raisedPanel: string
  onStep: (direction: number) => void = (direction: number) => {}
  @Prop h: number = 44
  @State category: number = 0
  @State locked: boolean = false
  // 符号键展开先落在带「更多」的数字/符号页（photo_1），点「更多」才进入
  // 全屏符号页（photo_6）；离开符号面板时复位，下次仍从 photo_1 开始。
  @State fullSymbols: boolean = false

  private onPanelChanged(): void {
    if (this.panel !== '符号') this.fullSymbols = false
  }

  // HM-Fix-4: glyph scale follows the keyboard height, exactly like the
  // 26-key layers (ImeMetrics.scaleFor).
  private keyScale(): number { return ImeMetrics.scaleFor(this.h) }
  private symbolSize(): number {
    return Math.max(14, ImeMetrics.scaled(ImeMetrics.SYMBOL, this.h))
  }

  private pageRowValues(row: number): string[] {
    if (this.category === 0) return SYMBOL_ROWS[row]
    const values: string[] = PAGES[this.category].split(' ')
    const out: string[] = values.slice(row * SYMBOL_COLS, row * SYMBOL_COLS + SYMBOL_COLS)
    while (out.length < SYMBOL_COLS) out.push('')
    return out
  }
  private cellWeight(row: number, column: number): number {
    // photo_6 row 2: @ occupies two columns (total weight still 8).
    return this.category === 0 && row === 1 && column === 4 ? 2 : 1
  }

  // photo_6 左侧：8 列 × 4 行白底符号格，细分割线，符号水平垂直居中。
  @Builder pageCell(value: string, weight: number) {
    Stack({ alignContent: Alignment.Center }) {
      if (value.length > 0) {
        Text(value).fontSize(`${this.symbolSize()}vp`).fontFamily(IME_FONT)
          .fontColor(ImeTheme.label).maxLines(1).textAlign(TextAlign.Center)
          .lineHeight(this.symbolSize() * 1.2)
      }
    }.layoutWeight(weight).height('100%').backgroundColor(ImeTheme.key)
      .border({ width: { right: 0.5, bottom: 0.5 }, color: ImeTheme.separator })
      .accessibilityText(value)
      .onClick(() => { if (value.length > 0) session.insertSymbol(value) })
  }
  @Builder pageRow(row: number) {
    Row() {
      ForEach(this.pageRowValues(row), (value: string, i: number) => {
        this.pageCell(value, this.cellWeight(row, i))
      }, (value: string, i: number) => `sym:${row}:${i}:${value}`)
    }.width('100%').layoutWeight(1).height(0)
  }

  private arrowPath(up: boolean): string {
    return up ? 'M12 20 V4 M5 11 L12 4 L19 11' : 'M12 4 V20 M5 13 L12 20 L19 13'
  }
  private lockCommands(): string {
    const body: string = 'M7 11 H17 Q19 11 19 13 V19 Q19 21 17 21 H7 Q5 21 5 19 V13 Q5 11 7 11 Z'
    const shackle: string = this.locked
      ? 'M8 11 V7 Q8 3 12 3 Q16 3 16 7 V11'
      : 'M8 11 V7 Q8 3 12 3 Q16 3 16 7 V8'
    return body + ' ' + shackle
  }
  // ↑ / ↓ 翻页：每个分类一屏，上下切到相邻分类页；锁定后禁止翻页。
  private flipPage(direction: number): void {
    if (this.locked) return
    const count: number = TITLES.length
    this.category = (this.category + direction + count) % count
  }

  // photo_6 右侧竖轨：返回 / ↑↓ 翻页（占两行高）/ 锁定。
  @Builder symbolRail() {
    Column({ space: ImeMetrics.GAP }) {
      Stack({ alignContent: Alignment.Center }) {
        Text('返回').fontSize(`${ImeMetrics.scaled(ImeMetrics.FUNCTION, this.h)}vp`)
          .fontFamily(IME_FONT).fontColor(ImeTheme.label).maxLines(1).textAlign(TextAlign.Center)
      }.width('100%').layoutWeight(1).borderRadius(8).backgroundColor(ImeTheme.functionKey)
        .accessibilityText('返回').onClick(() => { this.panel = '' })

      Column() {
        Stack({ alignContent: Alignment.Center }) {
          Path().width(24).height(24)
            .commands(scaleSymbolCommands(this.arrowPath(true), this.getUIContext().vp2px(1)))
            .stroke(ImeTheme.label).strokeWidth(1.8).strokeLineCap(LineCapStyle.Round)
            .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
        }.width('100%').layoutWeight(1).accessibilityText(this.locked ? '上一页（已锁定）' : '上一页')
          .onClick(() => { this.flipPage(-1) })
        Stack({ alignContent: Alignment.Center }) {
          Path().width(24).height(24)
            .commands(scaleSymbolCommands(this.arrowPath(false), this.getUIContext().vp2px(1)))
            .stroke(ImeTheme.label).strokeWidth(1.8).strokeLineCap(LineCapStyle.Round)
            .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
        }.width('100%').layoutWeight(1).accessibilityText(this.locked ? '下一页（已锁定）' : '下一页')
          .onClick(() => { this.flipPage(1) })
      }.width('100%').layoutWeight(2).borderRadius(8).backgroundColor(ImeTheme.functionKey)

      Stack({ alignContent: Alignment.Center }) {
        Path().width(24).height(24)
          .commands(scaleSymbolCommands(this.lockCommands(), this.getUIContext().vp2px(1)))
          .stroke(this.locked ? ImeTheme.accent : ImeTheme.label).strokeWidth(1.8)
          .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').layoutWeight(1).borderRadius(8).backgroundColor(ImeTheme.functionKey)
        .accessibilityText(this.locked ? '解锁' : '锁定')
        .onClick(() => { this.locked = !this.locked })
    }.width(SYMBOL_RAIL_WIDTH).height('100%')
  }

  // photo_6 底部分类栏：不再带返回键（返回已移到右侧竖轨顶部）。
  @Builder categories() {
    Row() {
      ForEach(ICONS, (icon: string, i: number) => {
        Stack({ alignContent: Alignment.Center }) {
          if (this.category === i) {
            Row() {}.width(SYMBOL_BAR_DISC).height(SYMBOL_BAR_DISC)
              .borderRadius(10).backgroundColor(ImeTheme.functionKey)
          }
          if (i === 0) {
            SymbolGlyph($r('sys.symbol.clock')).fontSize(`${SYMBOL_BAR_ICON}vp`)
              .fontColor([this.category === i ? ImeTheme.label : ImeTheme.secondary])
          } else {
            Text(icon).fontSize(`${SYMBOL_BAR_ICON}vp`).fontFamily(IME_FONT).maxLines(1)
              .lineHeight(26).textAlign(TextAlign.Center)
              .fontColor(this.category === i ? ImeTheme.label : ImeTheme.secondary)
          }
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i] + (this.locked ? '（已锁定）' : ''))
          .onClick(() => { if (!this.locked) this.category = i })
      }, (icon: string, i: number) => `cat:${i}:${icon}`)
    }.width('100%').height(SYMBOL_BAR_HEIGHT).alignItems(VerticalAlign.Center)
  }

  @Builder symbolPage() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) {
        Column() {
          this.pageRow(0)
          this.pageRow(1)
          this.pageRow(2)
          this.pageRow(3)
        }.layoutWeight(1).height('100%').backgroundColor(ImeTheme.key)
          .borderRadius(8).clip(true)
          .border({ width: 0.5, color: ImeTheme.separator })
        this.symbolRail()
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)
      this.categories()
    }.width('100%').height('100%').clip(true)
  }

  // photo_1 数字键盘：白底圆角键，灰色功能/退格键；统一键宽网格。
  @Builder numericCap(label: string, size: number, gray: boolean, weight: number, action: () => void) {
    ImeKey({ label: label, labelSize: size, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
      color: gray ? '#BEC1C6' : '#FCFDFD', weight: weight, preview: true,
      glyphScale: this.keyScale(), tap: action })
  }
  private tapPunctuation(value: string): void {
    if (value === '.') session.insertDecimal()
    else session.actorLiteral(value)
  }
  // photo_1 数字页：顶部快捷行 + 1-0 + 两行标点 + 底行（返回 / , / 空格 / 。 / 换行）。
  @Builder numbers() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row() {
        ImeSymbolBar({ panel: $panel, raisedPanel: $raisedPanel,
          onStep: (direction: number) => this.onStep(direction), inline: true })
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)

      Row({ space: ImeMetrics.GAP }) {
        ForEach(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'], (d: string) => {
          this.numericCap(d, ImeMetrics.DIGIT, false, 1, () => session.actorLiteral(d))
        }, (d: string) => `digit:${d}`)
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)

      // 第二行 9 键居中：两端占位 0.45 键宽，使键宽与上方 10 列数字行一致。
      Row({ space: ImeMetrics.GAP }) {
        Row().layoutWeight(0.45).height(0)
        ForEach(['-', '/', ':', ';', '(', ')', '—', '“', '”'], (v: string) => {
          this.numericCap(v, ImeMetrics.RAIL, false, 1, () => this.tapPunctuation(v))
        }, (v: string, i: number) => `punctA:${i}:${v}`)
        Row().layoutWeight(0.45).height(0)
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)

      Row({ space: ImeMetrics.GAP }) {
        this.numericCap('更多', ImeMetrics.RAIL, true, 1.35, () => {
          this.fullSymbols = true
          if (this.panel !== '符号') this.panel = '符号'
        })
        ForEach(['@', '...', '~', '、', '?', '!', '.'], (v: string) => {
          this.numericCap(v, ImeMetrics.RAIL, false, 1, () => this.tapPunctuation(v))
        }, (v: string, i: number) => `punctB:${i}:${v}`)
        ImeKey({ label: '⌫', numeric: true, depth: ImeMetrics.NUMERIC_DEPTH, color: '#BEC1C6',
          weight: 1.35, glyphScale: this.keyScale(), tap: () => session.backspace() })
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)

      Row({ space: ImeMetrics.GAP }) {
        this.numericCap('返回', ImeMetrics.RAIL, true, 1.65, () => { this.panel = '' })
        this.numericCap(',', ImeMetrics.RAIL, false, 0.95, () => this.tapPunctuation(','))
        ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          color: '#FCFDFD', weight: 5.7, glyphScale: this.keyScale(), hold: 'voice',
          tap: () => session.space() })
        this.numericCap('。', ImeMetrics.RAIL, false, 0.95, () => this.tapPunctuation('。'))
        this.numericCap('换行', ImeMetrics.RAIL, true, 1.65, () => session.enter())
      }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)
    }.width('100%').height('100%').padding({ left: 2, right: 2 })
  }

  build() {
    Column() {
      if (this.panel === '符号' && this.fullSymbols) {
        this.symbolPage()
      } else {
        this.numbers()
      }
    }.width('100%').height('100%').backgroundColor(ImeTheme.keyboard).clip(true)
  }
}

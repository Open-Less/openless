import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'

// Order and code points follow ImeKeyboardLayouts.symbolPage (including U+2212).
const TITLES: string[] = ['常用', '中', '英', '括号', '货币', '数学', '拼音', '日文']
const ICONS: string[] = ['◷', '中', '英', '{}', '$¥', '+−', 'ǎ', 'あ']
const PAGES: string[] = [
  '_ — ; | % + - × ÷ = 【 】 { } 《 》 # $ & · 「 」 < > ^ *',
  '， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～',
  ", . / ; : ? ! ' \" ` ~ @ # $ % & * _ - \\ | ( ) [ ] {",
  '（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < >',
  '¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿',
  '+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ %',
  'ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê',
  'あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の ん'
]
const QUICK: string[] = ['?', "'", '×', ':', '.', '-', '/']

@Component
export struct ImeSymbolBar {
  @Link panel: string
  @LocalStorageProp('actorActive') @Watch('refresh') active: boolean = false
  @LocalStorageProp('symbolResetRevision') @Watch('refresh') revision: number = 0
  @State quick: string[] = QUICK

  aboutToAppear(): void { this.refresh() }
  private update(values: string[]): void { this.quick = values.length ? values.slice(0, 8) : QUICK }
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
   * The top-right × only clears the candidate/composition bar back to the
   * empty (未输入) state; the symbol page itself stays open. The legacy
   * path gates clearPreedit on the exact current draft, and the live path
   * clears the field unconditionally.
   */
  private clearCandidates(): void {
    if (this.active) session.actorClearField()
    else if (this.draft) session.clearPreedit(this.draft)
    this.refresh()
  }
  build() {
    Row() {
      ForEach(this.quick, (value: string) => {
        // Fixed line height inside a fixed-height cell: switching 中/英
        // changes the glyph but never the cell's metrics, so ; : ? cannot
        // jitter up or down when the language flips.
        Text(value).fontSize(`${ImeMetrics.CATEGORY}vp`).fontColor(ImeTheme.label).height(38).layoutWeight(1)
          .lineHeight(38).textAlign(TextAlign.Center).onClick(() => this.send(value))
      })
      Text('×').fontSize('28vp').fontColor(ImeTheme.secondary).width(38).height(38).textAlign(TextAlign.Center)
        .lineHeight(38)
        .accessibilityText('清空候选').onClick(() => this.clearCandidates())
    }.width('100%').height(54).alignItems(VerticalAlign.Center).padding({ left: 12, right: 12, top: 16 })
  }
}

@Component
export struct ImeSymbolKeyboard {
  @Link panel: string
  @Prop h: number = 44
  @State category: number = 0

  // HM-Fix-4: glyph scale follows the keyboard height, exactly like the
  // 26-key layers (ImeMetrics.scaleFor).
  private keyScale(): number { return ImeMetrics.scaleFor(this.h) }
  // HM-Q2: the symbol page is a compact 8-column x 4-row grid — vertically
  // compressed so more common symbols fit per screen (not a stretched-out
  // few-column row, and never the old 6x5 tall-cap layout). Row height
  // tracks the keyboard height at 0.64x, clamped 28..36vp; the glyph
  // stays proportional to the row with a 13vp floor.
  // HM-R2: the four grid rows SHARE the container height equally
  // (layoutWeight(1) in the page Column below), so the symbol page total
  // is exactly the host height -- identical to the main keyboard --
  // instead of a fixed 28..36vp row stacking taller than it. This helper
  // now only sizes the glyphs: proportional to the nominal row height
  // with the 13vp floor.
  private symbolRowH(): number {
    return Math.max(28, Math.min(36, Math.round(this.h * 0.64 * 10) / 10))
  }
  private symbolSize(): number {
    return Math.max(13, Math.round(ImeMetrics.SYMBOL * (this.symbolRowH() / ImeMetrics.DESIGN_KEY_HEIGHT) * 10) / 10)
  }

  private rowValues(row: number): string[] {
    const cols: number = ImeMetrics.SYMBOL_COLS
    return PAGES[this.category].split(' ').slice(row * cols, row * cols + cols)
  }
  private tailValues(): string[] {
    return PAGES[this.category].split(' ').slice(3 * ImeMetrics.SYMBOL_COLS)
  }
  private rowEdge(row: number, i: number): number {
    const values: string[] = this.rowValues(row)
    return i === 0 ? 1 : i === values.length - 1 ? -1 : 0
  }
  @Builder symbolRow(row: number) {
    Row({ space: ImeMetrics.GAP }) {
      ForEach(this.rowValues(row), (value: string, i: number) => {
        ImeKey({ label: value, labelSize: this.symbolSize(), glyphScale: this.keyScale(), preview: true,
          edge: this.rowEdge(row, i),
          // Sticky page like Android: picking a symbol keeps the page open; only × clears candidates.
          tap: () => session.insertSymbol(value) })
      }, (value: string, i: number) => `${row}:${i}:${value}`)
    }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)
  }

  // HM-Q2 command row: the 2-symbol tail of the 26-symbol page (row 3 of
  // the 8x4 grid) beside 123 / ⌫ caps, weights 1.5/1/1/1.5 so nothing is
  // dropped and the tail caps stay compact instead of stretching wide.
  @Builder symbolCommandRow() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '123', labelSize: ImeMetrics.scaled(ImeMetrics.FUNCTION, this.h), color: '#BEC1C6', weight: 1.5, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      ForEach(this.tailValues(), (value: string, i: number) => {
        ImeKey({ label: value, labelSize: this.symbolSize(), glyphScale: this.keyScale(), preview: true,
          edge: i === 0 ? 1 : i === this.tailValues().length - 1 ? -1 : 0,
          tap: () => session.insertSymbol(value) })
      }, (value: string, i: number) => `tail:${i}:${value}`)
      ImeKey({ label: '⌫', color: '#BEC1C6', weight: 1.5, glyphScale: this.keyScale(), tap: () => session.backspace() })
    }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)
  }

  @Builder categories() {
    // HM-Q2: compact bottom bar — fixed 36vp height (was layoutWeight(1),
    // i.e. all the panel height the rows left over, with 19vp glyphs),
    // smaller glyphs and selection disc, and no leading ImeKey cap: the
    // ← back glyph and the category glyphs are plain centred Text cells
    // in one row, so the bar reads as a slim navigation strip.
    Row({ space: ImeMetrics.GAP }) {
      // HM-R2: green rounded return button -- a left-fixed accent-filled
      // round-cornered cap (weight 1.35 like the old plain cell) with a
      // white centred arrow, instead of the bare green glyph.
      Stack({ alignContent: Alignment.Center }) {
        Text('←').fontSize('18vp').fontColor('#FFFFFF').fontWeight(FontWeight.Medium).maxLines(1)
          .lineHeight(22).textAlign(TextAlign.Center)
      }.layoutWeight(1.35).height('78%').borderRadius(8).backgroundColor(ImeTheme.accent)
        .accessibilityText('返回键盘').onClick(() => { this.panel = '' })
      ForEach(ICONS, (icon: string, i: number) => {
        Stack({ alignContent: Alignment.Center }) {
          if (this.category === i) {
            Row() {}.width(26).height(26)
              .borderRadius(13).backgroundColor(ImeTheme.separator)
          }
          // Android keeps every category glyph in the secondary ink colour; the
          // separator disc alone marks the selection. The disc and the glyph
          // share one centred line box, so nothing drifts with the language.
          Text(icon).fontSize(`${ImeMetrics.SYMBOL_BAR_ICON}vp`).maxLines(1).lineHeight(20).textAlign(TextAlign.Center).fontColor(ImeTheme.secondary)
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i])
          .onClick(() => { this.category = i })
      })
    }.width('100%').height(ImeMetrics.SYMBOL_BAR_HEIGHT).alignItems(VerticalAlign.Center)
  }

  // ImeKeyboardLayouts.numbersRows + ImeNumericGeometry: five fixed columns on a
  // normalised grid, not three even rows sharing weighted children. The left rail
  // `+ - * /` divides the upper three quarters into four cells, so the last
  // operator ends exactly on the digit grid's baseline; the bottom command row is
  // its own unbroken quarter and starts at column 0, which puts 符号 flush left
  // and aligns every bottom cap with the rails above.
  @Builder numericKey(label: string, size: number, gray: boolean, action: () => void) {
    ImeKey({ label: label, labelSize: size, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
      color: gray ? '#BEC1C6' : '#FCFDFD', preview: true, glyphScale: this.keyScale(), tap: action })
  }
  // HM-Fix-4 (Huawei-style numeric page): the four operators beside the
  // digit 9 column ('+ - * /') sit in ONE rounded container — a single
  // grey surface with no divider lines between cells — and their glyphs
  // share the digit size so the rail reads as one block beside 7/8/9.
  // The cells stay individually tappable; each press flashes its own cell.
  @Builder railCell(label: string, first: boolean, last: boolean, action: () => void) {
    Stack({ alignContent: Alignment.Center }) {
      Text(label).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT, this.h)}vp`).maxLines(1)
        .fontColor(ImeTheme.label).textAlign(TextAlign.Center).lineHeight(24)
    }.width('100%').layoutWeight(1)
      .borderRadius({ topLeft: first ? ImeMetrics.RADIUS : 0, topRight: first ? ImeMetrics.RADIUS : 0,
        bottomLeft: last ? ImeMetrics.RADIUS : 0, bottomRight: last ? ImeMetrics.RADIUS : 0 })
      .backgroundColor(ImeTheme.functionKey)
      .border({ width: 0.5, color: ImeTheme.stroke })
      .onClick(() => action())
  }
  @Builder operatorRail() {
    Column() {
      this.railCell('+', true, false, () => session.actorLiteral('+'))
      this.railCell('-', false, false, () => session.actorLiteral('-'))
      this.railCell('*', false, false, () => session.actorLiteral('*'))
      this.railCell('/', false, true, () => session.actorLiteral('/'))
    }.width('100%').height('100%')
      .borderRadius(ImeMetrics.RADIUS).backgroundColor(ImeTheme.functionKey)
      .border({ width: 0.5, color: ImeTheme.stroke })
      .shadow({ radius: 3, type: ShadowType.COLOR, color: ImeTheme.shadow, offsetX: 0, offsetY: 1 })
      .clip(true)
  }
  @Builder numbers() {
    // Numeric pad gaps: every cell is separated by a visible gutter
    // (ImeMetrics.GAP horizontally, ROW_GAP vertically) instead of caps
    // touching edge to edge. Rows/columns keep their fixed proportions;
    // only spacing is added inside the same 100% x 100% box.
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) {
        Column() {
          this.operatorRail()
        }.width('20%').height('100%')
        Column({ space: ImeMetrics.ROW_GAP }) {
          ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[]) => {
            Row({ space: ImeMetrics.GAP }) {
              ForEach(row, (d: string) => {
                this.numericKey(d, ImeMetrics.DIGIT, false, () => session.actorLiteral(d))
              })
            }.width('100%').layoutWeight(1)
          })
        }.layoutWeight(1).height('100%')
        Column({ space: ImeMetrics.ROW_GAP }) {
          ImeKey({ label: '⌫', numeric: true, depth: ImeMetrics.NUMERIC_DEPTH, color: '#BEC1C6',
            tap: () => session.backspace() })
          this.numericKey('@', ImeMetrics.RAIL, true, () => session.actorLiteral('@'))
          // HM-Fix-4: '.' takes the same grey function surface as the rail
          // above it (was the white digit cap).
          this.numericKey('.', ImeMetrics.DIGIT, true, () => session.insertDecimal())
        }.width('20%').height('100%')
      }.width('100%').height('75%')
      Row({ space: ImeMetrics.GAP }) {
        // HM-Fix-4: no leading spacer. The top row is 20% rail + layoutWeight
        // digits + 20% right column (= 20/60/20), and the bottom row is five
        // equal layoutWeight caps, so 符号/空格/0/返回/↵ already sit 1:1 under
        // rail / digit columns / right column. A spacer (GAP or 20%) would
        // push every cap right and break that alignment.
        this.numericKey('符号', ImeMetrics.RAIL, true, () => { this.panel = '符号' })
        // Numeric-page space: white/main digit surface like the digit caps
        // (was grey), U-trough glyph, long-press for voice; a tap is a space.
        ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          micSpace: false, color: '#FCFDFD', glyphScale: this.keyScale(), hold: 'voice', tap: () => session.space() })
        this.numericKey('0', ImeMetrics.DIGIT, false, () => session.actorLiteral('0'))
        ImeKey({ label: '返回', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          numericEnter: true, glyphScale: this.keyScale(), tap: () => { this.panel = '' } })
        ImeKey({ label: '↵', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          enterGlyph: true, glyphScale: this.keyScale(), tap: () => session.enter() })
      }.width('100%').height('25%')
    }.width('100%').height('100%').padding({ left: 2, right: 2 })
  }

  // The emoji surface lives in ImeEmojiPanel (Android ImeKaomojiPanel
  // parity: category tabs, 8/3-column density, bounded 最近). This symbol
  // keyboard only serves 符号 / 数字 now; the fallback below is kept
  // unreachable-but-safe for any legacy panel value.
  // Legacy fallback surface: first three HM-Q2 rows + slim category bar.
  @Builder emoji() {
    // Legacy fallback surface: first three of the four HM-Q2 rows.
    this.symbolRow(0)
    this.symbolRow(1)
    this.symbolRow(2)
    this.categories()
  }
  build() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.panel === '符号') {
        // HM-Q2: four compact rows of 8 (8x4 grid). Each page holds 26
        // symbols: rows 0-2 are full (24), row 3 carries the 2-symbol tail
        // beside a 123 cap and a ⌫ cap, so the command row stays tappable
        // without stretching the tail caps. See symbolCommandRow().
        this.symbolRow(0)
        this.symbolRow(1)
        this.symbolRow(2)
        this.symbolCommandRow()
        this.categories()
      } else if (this.panel === '数字') {
        this.numbers()
      } else {
        this.emoji()
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Start)
  }
}

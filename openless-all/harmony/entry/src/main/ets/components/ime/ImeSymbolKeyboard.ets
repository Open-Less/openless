import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'

// Order and code points follow ImeKeyboardLayouts.symbolPage (including U+2212).
const TITLES: string[] = ['常用', '中', '英', '括号', '货币', '数学', '拼音', '日文']
const ICONS: string[] = ['◷', '中', '英', '{}', '$¥', '+−', 'ǎ', 'あ']
const PAGES: string[] = [
  '_ — ; | % + - × ÷ = 【 】 { } 《 》 # $ & · 「 」 < > ^ * @ ~',
  '， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～ ﹗ ﹖',
  ", . / ; : ? ! ' \" ` ~ @ # $ % & * _ - \\ | ( ) [ ] { } >",
  '（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < > « »',
  '¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿ ﷼ ₨',
  '+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ % ∠ ∟',
  'ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê â ǹ',
  'あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の ん は ひ'
]
const QUICK: string[] = ['?', "'", '×', ':', '.', '-', '/']
// HM-P1-E: symbol grid geometry, local to this page (ImeMetrics.SYMBOL_COLS
// is shared state and stays 8 for the other layout readers). 10 columns:
// 2 full rows (20 glyphs) + the command/tail row (8 glyphs beside 123/⌫).
// Every page above now holds 28 glyphs, so each cap stays a full tap target
// and one tap row shows 10 symbols instead of 8.
const SYMBOL_COLS: number = 10
const SYMBOL_FULL_ROWS: number = 2
// HM-P1-E: bottom category/exit bar restored to a normal tappable height
// and glyph size (was the HM-Q2 slim strip: 36vp bar, 15vp icons, 26vp disc
// and a 78%-height exit cap -- too small to read or hit).
const SYMBOL_BAR_HEIGHT: number = 48
// HM-X2: category glyphs and selection disc enlarged (19/34 -> 21/36) so
// the bottom bar reads clearly on device.
const SYMBOL_BAR_ICON: number = 21
const SYMBOL_BAR_DISC: number = 36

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
  // HM-P1-E: 10 columns x 3 rows (2 full + command/tail row) — more
  // symbols per screen at the same total height, rows still sharing the
  // container height equally (layoutWeight(1) below), so the page total
  // tracks the host exactly like the main keyboard. Narrower caps carry
  // a slightly smaller glyph than the old 8-column page, height-scaled
  // with a 14vp floor so wide CJK glyphs never clip.
  private symbolRowH(): number {
    return Math.max(28, Math.min(36, Math.round(this.h * 0.64 * 10) / 10))
  }
  private symbolSize(): number {
    return Math.max(14, Math.round(ImeMetrics.SYMBOL * 0.8 * (this.symbolRowH() / ImeMetrics.DESIGN_KEY_HEIGHT) * 10) / 10)
  }

  private rowValues(row: number): string[] {
    const cols: number = SYMBOL_COLS
    return PAGES[this.category].split(' ').slice(row * cols, row * cols + cols)
  }
  private tailValues(): string[] {
    return PAGES[this.category].split(' ').slice(SYMBOL_FULL_ROWS * SYMBOL_COLS)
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

  // HM-P1-E command row: the 8-symbol tail of the 28-symbol page (row 3
  // of the 10-column grid) beside 123 / ⌫ caps, each tail cap at the same
  // weight as a grid cap so nothing is dropped, shrunk or stretched.
  @Builder symbolCommandRow() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '123', labelSize: ImeMetrics.scaled(ImeMetrics.FUNCTION, this.h), color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      ForEach(this.tailValues(), (value: string, i: number) => {
        ImeKey({ label: value, labelSize: this.symbolSize(), glyphScale: this.keyScale(), preview: true,
          edge: i === 0 ? 1 : i === this.tailValues().length - 1 ? -1 : 0,
          tap: () => session.insertSymbol(value) })
      }, (value: string, i: number) => `tail:${i}:${value}`)
      ImeKey({ label: '⌫', color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(), tap: () => session.backspace() })
    }.width('100%').layoutWeight(1).height(0).alignItems(VerticalAlign.Center)
  }

  @Builder categories() {
    // HM-P1-E: bottom exit/category bar restored to a normal height
    // (48vp, was the HM-Q2 36vp slim strip) with full-size glyphs: the
    // green return cap is now full-height with a 22vp arrow, and the
    // category icons render at 19vp over a 34vp selection disc, so the
    // whole strip reads and taps like the rest of the keyboard.
    Row({ space: ImeMetrics.GAP }) {
      // Green rounded return button -- a left-fixed accent-filled
      // round-cornered cap (weight 1.35 like the old plain cell) with a
      // white centred arrow, instead of the bare green glyph.
      Stack({ alignContent: Alignment.Center }) {
        Text('←').fontSize('24vp').fontColor('#FFFFFF').fontWeight(FontWeight.Medium).maxLines(1)
          .lineHeight(28).textAlign(TextAlign.Center)
      }.layoutWeight(1.35).height('100%').borderRadius(8).backgroundColor(ImeTheme.accent)
        .accessibilityText('返回键盘').onClick(() => { this.panel = '' })
      ForEach(ICONS, (icon: string, i: number) => {
        Stack({ alignContent: Alignment.Center }) {
          if (this.category === i) {
            Row() {}.width(SYMBOL_BAR_DISC).height(SYMBOL_BAR_DISC)
              .borderRadius(SYMBOL_BAR_DISC / 2).backgroundColor(ImeTheme.separator)
          }
          // Android keeps every category glyph in the secondary ink colour; the
          // separator disc alone marks the selection. The disc and the glyph
          // share one centred line box, so nothing drifts with the language.
          Text(icon).fontSize(`${SYMBOL_BAR_ICON}vp`).maxLines(1).lineHeight(26).textAlign(TextAlign.Center).fontColor(ImeTheme.secondary)
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i])
          .onClick(() => { this.category = i })
      })
    }.width('100%').height(SYMBOL_BAR_HEIGHT).alignItems(VerticalAlign.Center)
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
            glyphScale: this.keyScale(), tap: () => session.backspace() })
          this.numericKey('@', ImeMetrics.RAIL, true, () => session.actorLiteral('@'))
          // HM-Fix-4: '.' takes the same grey function surface as the rail
          // above it (was the white digit cap).
          this.numericKey('.', ImeMetrics.DIGIT, true, () => session.insertDecimal())
        }.width('20%').height('100%')
      // r8-numeric: row-height align. Outer gap (8) + the digit column's
      // two inner gaps (16) = 24vp of vertical gutter, but the old 3:1
      // weights split only (H-8), leaving the bottom caps 5.33vp taller
      // than a digit row at every height. With h = keyHeight() =
      // (H-24)/5 (InputMethodPanel, unclamped), weights (15h+64):(5h)
      // give digit row == bottom row == (H-24)/4 exactly (SDK
      // common.d.ts:18862 layoutWeight = proportional share of the
      // remaining main-axis space); clamped heights keep the residual
      // under ~2.5vp. Columns are untouched: 20/60/20 over five equal
      // bottom caps still sit 1:1 under rail/digits/right rail.
      }.width('100%').layoutWeight(15 * this.h + 64)
      Row({ space: ImeMetrics.GAP }) {
        // HM-Fix-4: no leading spacer. The top row is 20% rail + layoutWeight
        // digits + 20% right column (= 20/60/20), and the bottom row is five
        // equal layoutWeight caps, so 符号/空格/0/返回/↵ already sit 1:1 under
        // rail / digit columns / right column. A spacer (GAP or 20%) would
        // push every cap right and break that alignment. (Bottom-right
        // cap: r8-numeric changed ↵ -> '.' below; it now reads as a
        // second decimal point under the right rail, still 1:1.)
        this.numericKey('符号', ImeMetrics.RAIL, true, () => { this.panel = '符号' })
        // Numeric-page space: white/main digit surface like the digit caps
        // (was grey), U-trough glyph, long-press for voice; a tap is a space.
        ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          micSpace: false, color: '#FCFDFD', glyphScale: this.keyScale(), hold: 'voice', tap: () => session.space() })
        this.numericKey('0', ImeMetrics.DIGIT, false, () => session.actorLiteral('0'))
        ImeKey({ label: '返回', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          numericEnter: true, glyphScale: this.keyScale(), tap: () => { this.panel = '' } })
        // r8-numeric: the numeric page's bottom-right cap was the ↵
        // enter key (white digit surface, session.enter()). It is now
        // the decimal point: same grey function surface as the right-
        // rail '.' above it (numericKey gray=true -> color #BEC1C6 ->
        // ImeKey.function() -> ImeTheme.functionKey, base #B4B9C0 /
        // dark #4D4D4D in color.json), DIGIT glyph size, and the same
        // insertDecimal() path (InputSession: non-live insert('.'),
        // live input('.', true)). The right-rail '.' in row 3 stays;
        // this bottom-right point mirrors Huawei-style numeric pads
        // and Android's bottom-right dot. Voice untouched: 空格
        // micSpace:false + hold:'voice' unchanged.
        this.numericKey('.', ImeMetrics.DIGIT, true, () => session.insertDecimal())
      }.width('100%').layoutWeight(5 * this.h)
    }.width('100%').height('100%').padding({ left: 2, right: 2 })
  }

  // The emoji surface lives in ImeEmojiPanel (Android ImeKaomojiPanel
  // parity: category tabs, 8/3-column density, bounded 最近). This symbol
  // keyboard only serves 符号 / 数字 now; the fallback below is kept
  // unreachable-but-safe for any legacy panel value.
  // Legacy fallback surface: first two grid rows + category bar.
  @Builder emoji() {
    // Legacy fallback surface: first two of the grid rows.
    this.symbolRow(0)
    this.symbolRow(1)
    this.symbolRow(2)
    this.categories()
  }
  build() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.panel === '符号') {
        // HM-P1-E: three rows of 10 (2 full + command/tail row). Each page
        // holds 28 symbols: rows 0-1 are full (20), the command row carries
        // the 8-symbol tail beside 123 / ⌫ caps at near-grid weight, so
        // every row shows 10 slots. See symbolCommandRow().
        this.symbolRow(0)
        this.symbolRow(1)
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

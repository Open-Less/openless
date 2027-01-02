import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'

// Order and code points follow ImeKeyboardLayouts.symbolPage (including U+2212).
// 小艺符号页类目：常用/中/英/@/形状/括号/货币/数学/序号/拼音/假名/希腊。
const TITLES: string[] = ['常用', '中', '英', '@', '形状', '括号', '货币', '数学', '序号', '拼音', '假名', '希腊']
const ICONS: string[] = ['◷', '中', '英', '@', '□○\n◇△', '{}', '$¥', '+−\n×÷', '①②\n③④', 'ǎ', 'い', 'Φ']
const PAGES: string[] = [
"_ — ; | % + - × ÷ = 【 】 { } 《 》 # $ & · 「 」 < > ^ * @ ~ € £ ¥ © ® ™ ° ‰ • § ¶ √ ∞ ≈ ≠ ± → ← ↑ ↓ ★ ☆ ✓ ♥ ♡",
"， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～ ﹗ ﹖ 〔 〕 〈 〉 ｛ ｝ ［ ］ ﹙ ﹚ ﹛ ﹜ ＠ ＃ ＆ ＊ ％ ＋ － ＝ ＿ ￥",
", . / ; : ? ! ' \" ` ~ @ # $ % & * _ - \\ | ( ) [ ] { } > < = + ^ € £ ¥ © ® ™ • … – — ±",
"@ # $ % & * + - = _ / \\ | ~ < > ( ) [ ] { } ; : ' \" ? ! € ¢ £ ¥ § ® © ™ ° • …",
"◇ ◆ □ ■ ○ ● △ ▲ ▽ ▼ ☆ ★ ♡ ♥ ♤ ♠ ♧ ♣ √ × ÷ ± § ¶ ※ ° ′ ″ ◉ ◐ ◑ ▣ ▪ ▫ ◀ ▶ ◁ ▷ ◈ ♢ ♦ ♨ ♫ ♬ ☀ ☁ ☂ ☃ ✦ ✧ ✩ ✪ ✫ ✬",
"（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < > « » ｛ ｝ ［ ］ 〘 〙 〚 〛 ﴾ ﴿ ︵ ︶ ︷ ︸ ︹ ︺ ︻ ︼ ︽ ︾ ﹃ ﹄",
"¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿ ﷼ ₨ ₣ ₤ ₥ ₧ ₪ ₯ ₰ ₳ ₼ ₾ ৳ ៛",
"+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ % ∠ ∟ ≒ ≡ ≪ ≫ ⊕ ⊗ ⊙ ∙ ∴ ∵ ∷ ⊥ ∥ ∩ ∪ ⊂ ⊃ ⊆ ⊇ ∈ ∉ ∧ ∨ ¬ ∀ ∃ ∇ ∮",
"① ② ③ ④ ⑤ ⑥ ⑦ ⑧ ⑨ ⑩ ⑪ ⑫ ⑬ ⑭ ⑮ ⑯ ⑰ ⑱ ⑲ ⑳ ⑴ ⑵ ⑶ ⑷ ⑸ ⑹ ⑺ ⑻ ⑼ ⑽ ⑾ ⑿ ⒀ ⒁ ⒂ ⒃ ⒄ ⒅ ⒆ ⒇ ⒈ ⒉ ⒊ ⒋ ⒌ ⒍ ⒎ ⒏ ⒐ ⒑ Ⅰ Ⅱ Ⅲ Ⅳ Ⅴ Ⅵ Ⅶ Ⅷ Ⅸ Ⅹ Ⅺ Ⅻ ⅰ ⅱ ⅲ ⅳ ⅴ ⅵ ⅶ ⅷ ⅸ ⅹ ⅺ ⅻ 一 二 三 四 五 六 七 八 九 十",
"ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê â ǹ ń ň Ā Á Ǎ À Ē É Ě È Ī Í Ǐ Ì Ō Ó Ǒ Ò Ū Ú Ǔ Ù Ǖ Ǘ Ǚ Ǜ Ü",
"あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の は ひ ふ へ ほ ま み む め も や ゆ よ ら り る れ ろ わ を ん ア イ ウ エ オ カ キ ク ケ コ サ シ ス セ ソ タ チ ツ テ ト ナ ニ ヌ ネ ノ ハ ヒ フ ヘ ホ マ ミ ム メ モ ヤ ユ ヨ ラ リ ル レ ロ ワ ヲ ン ぁ ぃ ぅ ぇ ぉ っ ゃ ゅ ょ ゎ ァ ィ ゥ ェ ォ ッ ャ ュ ョ",
"α β γ δ ε ζ η θ ι κ λ μ ν ξ ο π ρ σ τ υ φ χ ψ ω Α Β Γ Δ Ε Ζ Η Θ Ι Κ Λ Μ Ν Ξ Ο Π Ρ Σ Τ Υ Φ Χ Ψ Ω ς",
]
// 顶栏只提供快捷符号；原第四项是误录的拉丁字母 o。
const QUICK: string[] = ['，', '。', '.', '？', '”', '“', '+', '\\', '!', '*', '×']
// 跨组件共享态：symbolMore=更多页（页面据此不渲染顶栏）；
// symbolStripHidden=× 已把快捷条换回正常工具栏（首屏主体保留）。
// 小艺符号页（平板截图）：单一白色大面板内 6 列网格，格间只有发丝线，
// 没有逐键卡片/间隙/阴影；面板可纵向滚动（各类按真实语义收录完整符号集、不凑数，多行可整行翻页），右侧竖轨为 返回 / ↑↓ / 锁。局部几何只在本文件生效，
// ImeMetrics.SYMBOL_COLS 是共享态、其他布局仍读 8，不在此改动。
const SYMBOL_COLS: number = 6
const SYMBOL_LINE: number = 0.5
// HM-P1-E: bottom category/exit bar restored to a normal tappable height
// and glyph size (was the HM-Q2 slim strip: 36vp bar, 15vp icons, 26vp disc
// and a 78%-height exit cap -- too small to read or hit).
const SYMBOL_BAR_HEIGHT: number = 48
const SYMBOL_BAR_ICON: number = 21
// 中文符号页参考：右栏约占内容宽度的 233 / 1492。
const SYMBOL_RAIL_WIDTH: string = '15.6%'

@Component
export struct ImeSymbolBar {
  @Link panel: string
  @LocalStorageProp('actorActive') @Watch('refresh') active: boolean = false
  @LocalStorageProp('symbolResetRevision') @Watch('refresh') revision: number = 0
  @State quick: string[] = QUICK

  aboutToAppear(): void { this.refresh() }
  private update(values: string[]): void {
    const symbols = values.filter((value: string) => value !== 'o')
    this.quick = symbols.length ? symbols.slice(0, 8) : QUICK
  }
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
  build() {
    Row() {
      // 更多页顶行：快捷符号等分铺满（glyph 各自居中），× 固定右缘；
      // 单元格弹性等宽，11 项在窄屏也不溢出。
      Row({ space: 4 }) {
        ForEach(this.quick, (value: string) => {
          // Fixed line height inside a fixed-height cell: switching 中/英
          // changes the glyph but never the cell's metrics, so ; : ? cannot
          // jitter up or down when the language flips.
      Text(value).fontSize(`${ImeMetrics.CATEGORY}vp`).fontColor(ImeTheme.label).height(38).layoutWeight(1)
            .lineHeight(38).textAlign(TextAlign.Center).onClick(() => this.send(value))
        })
      }.layoutWeight(1)  // 等分铺满＝快捷条整行铺开（实机 xysym543 顶行 glyphs 满宽分布）
      // Close only the shortcut strip, keeping the first symbol page open.
      Column().width(1).height(26).backgroundColor(ImeTheme.separator).margin({ left: 4 })
      Stack({ alignContent: Alignment.Center }) {
        Text('×').fontSize('20vp').fontColor(ImeTheme.secondary).width(28).height(28).textAlign(TextAlign.Center)
          .lineHeight(26).borderRadius(14).border({ width: 1.5, color: ImeTheme.secondary })
      }.width(44).height(44).accessibilityGroup(true)
        .accessibilityText('收起符号快捷条，恢复工具栏')
        .onClick(() => { imeStorage.setOrCreate('symbolStripHidden', true) })
    }.width('100%').height(54).alignItems(VerticalAlign.Center).padding({ left: 12, right: 12 })
  }
}

@Component
export struct ImeSymbolKeyboard {
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false
  @Link @Watch('panelChanged') panel: string
  onMailHint: (visible: boolean) => void = (_visible: boolean) => {}
  @Prop h: number = 44
  @State category: number = 0
  @State private categoryWidth: number = 0
  // 小艺符号页锁：锁定（默认）时点符号停留在符号页；解锁时点后返回
  // 键盘。与旧「sticky page」默认行为一致，仅多一个可关闭的出口。
  @State symbolLocked: boolean = true
  // 顶栏和正文共用同一状态；撤掉顶栏引发重建时不能复位正文。
  @LocalStorageLink('symbolMore') more: boolean = false
  @State symbolScrollY: number = 0
  @State symbolBoardH: number = 0
  private symbolScroller: Scroller = new Scroller()

  private panelChanged(): void {
    if (this.panel === '符号') return
    this.more = false
    imeStorage.setOrCreate('symbolStripHidden', false)
  }

  // HM-Fix-4: glyph scale follows the keyboard height, exactly like the
  // 26-key layers (ImeMetrics.scaleFor).
  private keyScale(): number { return ImeMetrics.scaleFor(this.h) }
  private openMore(): void {
    // Scroll 随更多页首次挂载，挂载前不能对 Scroller 调用 scrollTo。
    if (this.panel !== '符号' || this.more) return
    if (this.reducedMotion) {
      this.more = true
    } else {
      this.getUIContext().animateTo({ duration: 160, curve: Curve.EaseOut }, () => { this.more = true })
    }
  }
  // Five rows share four separators; compact windows keep a usable touch target.
  private symbolRowH(): number {
    if (this.more && this.symbolBoardH > 0) return Math.max(38, (this.symbolBoardH - 4 * SYMBOL_LINE) / 5)
    const hh: number = this.h > 0 ? this.h : ImeMetrics.DESIGN_KEY_HEIGHT
    return Math.max(38, Math.min(52, Math.round(hh * 10) / 10))
  }
  private symbolSize(): number {
    return Math.round(ImeMetrics.SYMBOL * this.keyScale() * 10) / 10
  }
  private pageValues(): string[] {
    return PAGES[this.category].split(' ')
  }
  private rowCount(): number {
    return Math.ceil(this.pageValues().length / SYMBOL_COLS)
  }
  private rowValues(row: number): string[] {
    return this.pageValues().slice(row * SYMBOL_COLS, row * SYMBOL_COLS + SYMBOL_COLS)
  }
  private pickSymbol(value: string): void {
    session.insertSymbol(value)
    if (value === '@' && this.symbolLocked && !this.more) this.onMailHint(true)
    // 默认锁定＝停留符号页（旧 sticky 语义）；解锁点后返回键盘。
    if (!this.symbolLocked) this.panel = ''
  }
  private visibleRowCount(): number {
    const rowPitch: number = this.symbolRowH() + SYMBOL_LINE
    return this.symbolBoardH > 0 ? Math.max(1, Math.floor((this.symbolBoardH + SYMBOL_LINE + 0.000001) / rowPitch)) : 5
  }
  private maxSymbolOffset(): number {
    return Math.max(0, this.rowCount() * (this.symbolRowH() + SYMBOL_LINE) - SYMBOL_LINE - this.symbolBoardH)
  }
  private canPage(direction: number): boolean {
    if (this.symbolBoardH <= 0 || this.maxSymbolOffset() <= 0.5) return false
    return direction < 0 ? this.symbolScrollY > 0.5 : this.symbolScrollY < this.maxSymbolOffset() - 0.5
  }
  private scrollSymbols(direction: number): void {
    const rowPitch: number = this.symbolRowH() + SYMBOL_LINE
    // 每次整行翻动（一屏减去一行上下文重叠），再钳在最大可滚偏移；
    // 最后一页不足整屏时 maxOffset 对齐内容末尾，也能从上一屏明显翻动过去。
    const step: number = rowPitch * Math.max(1, this.visibleRowCount() - 1)
    const current: number = this.symbolScroller.currentOffset()?.yOffset ?? this.symbolScrollY
    const maxOffset: number = this.maxSymbolOffset()
    this.symbolScrollY = Math.max(0, Math.min(maxOffset, current + direction * step))
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: this.symbolScrollY })
  }
  private syncSymbolOffset(): void {
    // 滚动回调给的是本次增量，翻页按钮需要绝对位置。
    this.symbolScrollY = this.symbolScroller.currentOffset()?.yOffset ?? this.symbolScrollY
  }
  private resetSymbolScroll(): void {
    this.symbolScrollY = 0
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }

  // 小艺符号白板：整页一个白面，内部 Scroll 纵向滚动；格间发丝线。
  @Builder symbolBoard() {
    Scroll(this.symbolScroller) {
      Column() {
        ForEach(this.rowIndices(), (row: number) => {
          Row() {
            ForEach(this.rowValues(row), (value: string, i: number) => {
              Stack({ alignContent: Alignment.Center }) {
                Text(value).fontSize(`${this.symbolSize()}vp`).fontColor(ImeTheme.label)
                  .fontFamily('HarmonyOS Sans').maxLines(1).textAlign(TextAlign.Center)
              }.layoutWeight(1).height('100%')
                .onClick(() => this.pickSymbol(value))
              // 末行不足 6 个时保持 1/6 列宽并补齐余下列位，不拉伸成 1/4 宽。
              if (i < SYMBOL_COLS - 1) {
                Column().width(SYMBOL_LINE).height('100%').backgroundColor(ImeTheme.separator)
              }
            }, (value: string, i: number) => `${this.category}:${row}:${i}:${value}`)
            if (this.rowValues(row).length < SYMBOL_COLS) {
              Row() {}
                .layoutWeight(SYMBOL_COLS - this.rowValues(row).length)
                .height('100%')
            }
          }.width('100%').height(this.symbolRowH())
          if (row < this.rowCount() - 1) {
            Row().width('100%').height(SYMBOL_LINE).backgroundColor(ImeTheme.separator)
          }
        }, (row: number) => `${this.category}-row-${row}`)
      }.width('100%')
    }.width('100%').height('100%').scrollBar(BarState.Off)
      .onDidScroll(() => this.syncSymbolOffset())
      .onAreaChange((_old: Area, area: Area) => { this.symbolBoardH = Number(area.height) })
  }
  private rowIndices(): number[] {
    const out: number[] = []
    for (let i = 0; i < this.rowCount(); i++) out.push(i)
    return out
  }

  @Builder pageArrow(direction: number) {
    Button({ type: ButtonType.Normal }) {
      Stack() {
        Polyline().width(24).height(26).points([[2, 12], [12, 2], [22, 12]])
          .stroke(ImeTheme.label).strokeWidth(1.7).strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
        Rect().width(1.7).height(22).fill(ImeTheme.label).translate({ y: 1 })
      }.rotate({ angle: direction < 0 ? 0 : 180 }).opacity(this.canPage(direction) ? 1 : 0.48)
    }.width('100%').layoutWeight(1).padding(0).backgroundColor(Color.Transparent)
      .accessibilityText(direction < 0 ? '上一页' : '下一页').enabled(this.canPage(direction))
      .onClick(() => this.scrollSymbols(direction))
  }

  // 小艺符号页右侧竖轨：返回（回键盘）/ ↑↓（面板内滚动）/ 锁（sticky 开关）。
  @Builder symbolRail() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ImeKey({ label: '返回', labelSize: ImeMetrics.scaled(ImeMetrics.FUNCTION, this.h), color: '#BEC1C6',
        glyphScale: this.keyScale(), tap: () => { this.panel = '' } })
        .layoutWeight(1)
      Column() {
        this.pageArrow(-1)
        this.pageArrow(1)
      }.width('100%').layoutWeight(2).borderRadius(ImeMetrics.RADIUS).clip(true).backgroundColor(ImeTheme.functionKey)
      ImeKey({ label: this.symbolLocked ? '锁定' : '解锁',
        labelSize: ImeMetrics.scaled(ImeMetrics.FUNCTION, this.h), color: '#BEC1C6', enterGlyph: false,
        glyphScale: this.keyScale(), tap: () => { this.symbolLocked = !this.symbolLocked } })
        .layoutWeight(1)
    }.width(SYMBOL_RAIL_WIDTH).constraintSize({ minWidth: 48, maxWidth: 112 }).height('100%')
  }

  @Builder categories() {
    // 小艺式底部分类栏：只有类目，没有返回键——「返回键盘」只保留在右侧
    // 竖轨顶部（实机截图里底部绿← 与右栏「返回」重复，已按反馈删除）。
    // 窄屏保留每个分类的点击宽度，超出一屏时横向滑动。
    Scroll() {
      Row() {
        ForEach(ICONS, (icon: string, i: number) => {
          Stack({ alignContent: Alignment.Center }) {
            if (this.category === i) {
              Row() {}.width(44).height(44).borderRadius(ImeMetrics.RADIUS).backgroundColor(ImeTheme.separator)
            }
            if (i === 0) {
              Stack() {
                Circle().width(20).height(20).stroke(ImeTheme.label).strokeWidth(1.35).fill(Color.Transparent)
                Polyline().width(20).height(20).points([[10, 4], [10, 10], [15, 15]])
                  .stroke(ImeTheme.label).strokeWidth(1.35).strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.opacity(this.category === i ? 1 : 0.38)
            } else if (icon.includes('\n')) {
              Text(icon).fontSize('11vp').lineHeight(11).maxLines(2).textAlign(TextAlign.Center)
                .fontColor(ImeTheme.label).opacity(this.category === i ? 1 : 0.38)
            } else {
              Text(icon).fontSize(`${SYMBOL_BAR_ICON}vp`).minFontSize('12vp').maxFontSize(`${SYMBOL_BAR_ICON}vp`)
                .maxLines(1).lineHeight(26).textAlign(TextAlign.Center)
                .fontColor(ImeTheme.label).opacity(this.category === i ? 1 : 0.38)
            }
          }.width(Math.max(44, this.categoryWidth / ICONS.length)).height('100%').accessibilityText('符号分类：' + TITLES[i])
            .onClick(() => { this.category = i; this.resetSymbolScroll() })
        })
      }.height(SYMBOL_BAR_HEIGHT).alignItems(VerticalAlign.Center)
    }.width('100%').height(SYMBOL_BAR_HEIGHT).scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.None)
      .onAreaChange((_old: Area, area: Area) => { this.categoryWidth = Number(area.width) })
  }

  // The numeric page and quick symbols share cap rendering.
  @Builder numericKey(label: string, size: number, gray: boolean, action: () => void) {
    ImeKey({ label: label, labelSize: size, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
      color: gray ? '#BEC1C6' : '#FCFDFD', preview: true, glyphScale: this.keyScale(), tap: action })
  }
  @Builder operatorRail() {
    Column() {
      ForEach(['+', '-', '=', '/'], (op: string) => {
        Button({ type: ButtonType.Normal }) {
          Text(op).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT, this.h)}vp`).fontColor(ImeTheme.label)
        }.width('100%').layoutWeight(1).padding(0).backgroundColor(Color.Transparent)
          .accessibilityText(op).onClick(() => session.actorLiteral(op))
      })
    }.width('100%').height('100%').borderRadius(ImeMetrics.RADIUS).backgroundColor(ImeTheme.key)
      .border({ width: 0.5, color: ImeTheme.stroke })
      .shadow({ radius: 0.8, type: ShadowType.COLOR, color: ImeTheme.shadow, offsetX: 0, offsetY: 1 })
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
        }.width('16.5%').height('100%')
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
          this.numericKey('@', ImeMetrics.RAIL, true, () => {
            session.actorLiteral('@')
            this.onMailHint(true)
          })
          // HM-Fix-4: '.' takes the same grey function surface as the rail
          // above it (was the white digit cap).
          this.numericKey('.', ImeMetrics.DIGIT, true, () => session.insertDecimal())
        }.width('16.5%').height('100%')
      }.width('100%').layoutWeight(3)
      Row({ space: ImeMetrics.GAP }) {
        // Match both rails above; the three centre caps divide the remaining width.
        Row() {
          ImeKey({ label: '符号', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
            color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => { this.panel = '符号' } })
        }.width('16.5%').height('100%')
        Row({ space: ImeMetrics.GAP }) {
          ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
            micSpace: true, color: '#FCFDFD', glyphScale: this.keyScale(), hold: 'voice', tap: () => session.space() })
          this.numericKey('0', ImeMetrics.DIGIT, false, () => session.actorLiteral('0'))
          ImeKey({ label: '返回', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
            color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => { this.panel = '' } })
        }.layoutWeight(1).height('100%')
        Row() {
          ImeKey({ label: '↵', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
            color: '#BEC1C6', enterGlyph: true, glyphScale: this.keyScale(), tap: () => session.enter() })
        }.width('16.5%').height('100%')
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%').padding({ left: 2, right: 2 })
  }

  // The emoji surface lives in ImeEmojiPanel (Android ImeKaomojiPanel
  // parity: category tabs, 8/3-column density, bounded 最近). This symbol
  // keyboard only serves 符号 / 数字 now; the fallback below is kept
  // unreachable-but-safe for any legacy panel value.
  // Legacy fallback surface: first two grid rows + category bar.
  @Builder quickFirst() {
    // 快捷符号首屏（实机 xysym543）：顶部快捷条由 ImeSymbolBar 承担；主体
    // 四行 = 数字行 / 缩进标点行 / 更多+符号+⌫ / 返回+逗号+空格+句号+回车。
    // 「更多」在第三行左侧进完整符号页；左下「返回」退出符号面板。
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) {
        ForEach(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'], (d: string) => {
          this.numericKey(d, ImeMetrics.DIGIT, false, () => session.actorLiteral(d))
        })
      }.width('100%').layoutWeight(1)
      Row({ space: ImeMetrics.GAP }) {
        ForEach(['-', '/', ':', ';', '(', ')', '—', '“', '”'], (v: string) => {
          this.numericKey(v, ImeMetrics.DIGIT, false, () => this.pickSymbol(v))
        }, (v: string) => `p2-${v}`)
      }.width('100%').layoutWeight(1).padding({ left: '5.05%', right: '5.05%' })
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: '更多', weight: 1.37, labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => this.openMore() })
        Row() {}.width('0.6%')
        ForEach(['@', '…', '~', '`', '?', '!', '.'], (v: string) => {
          this.numericKey(v, ImeMetrics.DIGIT, false, () => this.pickSymbol(v))
        }, (v: string) => `p3-${v}`)
        Row() {}.width('0.6%')
        ImeKey({ weight: 1.37, label: '⌫', numeric: true, depth: ImeMetrics.NUMERIC_DEPTH, color: '#BEC1C6',
          glyphScale: this.keyScale(), tap: () => session.backspace() })
      }.width('100%').layoutWeight(1)
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: '返回', weight: 1.72, labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => { this.panel = '' } })
        this.numericKey(',', ImeMetrics.DIGIT, false, () => this.pickSymbol(','))
        ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          weight: 6.25, micSpace: true, color: '#FCFDFD', glyphScale: this.keyScale(), hold: 'voice', tap: () => session.space() })
        this.numericKey('。', ImeMetrics.DIGIT, false, () => this.pickSymbol('。'))
        ImeKey({ label: '↵', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          weight: 1.72, color: '#BEC1C6', enterGlyph: true, glyphScale: this.keyScale(), tap: () => session.enter() })
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%').padding({ left: 2, right: 2 })
      .transition(this.reducedMotion ? TransitionEffect.IDENTITY : TransitionEffect.OPACITY.animation({ duration: 160 }))
  }
  // 「更多」完整符号页：白板 + 右轨（返回/↑↓/锁）+ 底部分类栏。
  @Builder morePage() {
    Row({ space: ImeMetrics.GAP }) {
      Stack({ alignContent: Alignment.Center }) {
        this.symbolBoard()
      }.layoutWeight(1).height('100%').borderRadius(ImeMetrics.RADIUS)
        .backgroundColor(ImeTheme.key).border({ width: 0.5, color: ImeTheme.stroke }).clip(true)
      this.symbolRail()
    }.width('100%').layoutWeight(1).height(0)
    this.categories()
  }
  @Builder emoji() {
    // Legacy fallback surface: first two of the grid rows.
    this.symbolBoard()
    this.categories()
  }
  build() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.panel === '符号') {
        // 两级入口：快捷符号首屏 ↔ 「更多」完整符号页（短淡入过渡，无横移）。
        // 首屏顶栏由页面渲染（快捷条或 × 后的正常工具栏）；更多页无顶栏。
        if (this.more) {
          Column({ space: ImeMetrics.ROW_GAP }) {
            this.morePage()
          }.width('100%').height('100%')
            .transition(this.reducedMotion ? TransitionEffect.IDENTITY : TransitionEffect.OPACITY.animation({ duration: 160 }))
        } else {
          this.quickFirst()
        }
      } else if (this.panel === '数字') {
        this.numbers()
      } else {
        this.emoji()
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Start)
    .onTouch((e: TouchEvent) => { if (e.type === TouchType.Down) this.onMailHint(false) })
  }
}

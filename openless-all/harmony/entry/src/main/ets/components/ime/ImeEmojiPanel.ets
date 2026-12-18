import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import { BOTTOM_SAFE_INSET_VP } from '../../inputmethod/PanelLayout'

/**
 * Emoji / kaomoji panel (HM-Fix-7): full-bleed to the screen edges and the
 * very bottom of the IME window.
 *
 * Layout contract with InputMethodPanel: the outer root Column pads its
 * content by 5vp + one-hand insets on both sides and reserves
 * BOTTOM_SAFE_INSET_VP below the keyboard body. For this panel the host
 *   1. grows the hosting Column by that reserved band (emojiExtend) with
 *      clip off and Start alignment, so the surface paints through the
 *      band to the window's bottom edge, and
 *   2. hands the applied outer insets down (`outerLeft`/`outerRight`) so
 *      the bottom category strip below can cancel them (negative left
 *      margin + calc width) and touch both screen edges. The grid keeps
 *      its own 16vp reading padding.
 *
 * Categories mirror the big-vendor IMEs: 常用 / 笑脸 / 人物手势 /
 * 动物自然 / 美食饮品 / 活动旅行 / 物品符号 (200+ common emoji, 8-column
 * grid) plus 颜文字 (3-column kaomoji list) and 最近 (session recents,
 * bounded to 24 by InputSession.insertKaomoji).
 */
const GROUPS: [string, string[]][] = [
  ['常用', ["😀", "😊", "😂", "🤣", "😍", "🥰", "😘", "😉", "😎", "🤓", "🥹", "😭", "😅", "🙏", "👍", "❤️", "🔥", "🎉", "🌹", "☀️", "🌙", "⭐", "🍰", "☕", "🍺", "⚽", "🚗", "✈️", "🎁", "💯", "✅", "❌", "💡", "👀", "👏", "🙌"]],
  ['笑脸', ["😀", "😃", "😄", "😁", "😆", "😅", "🤣", "😂", "🙂", "🙃", "😉", "😊", "😇", "🥰", "😍", "🤩", "😘", "😗", "😋", "😛", "😜", "🤪", "😝", "🤑", "🤗", "🤭", "🤔", "🤨", "😐", "😑", "😶", "😏", "😒", "🙄", "😬", "😌", "😔", "😪", "😴", "😷"]],
  ['人物手势', ["👋", "🤚", "✋", "🖖", "👌", "🤌", "🤏", "✌️", "🤞", "🫰", "🤟", "🤘", "🤙", "👈", "👉", "👆", "👇", "☝️", "👍", "👎", "✊", "👊", "👏", "🙌", "🫶", "👐", "🤲", "🤝", "🙏", "💪", "🤳", "💅", "👀", "👂", "👃", "👄", "👅"]],
  ['动物自然', ["🐶", "🐱", "🐭", "🐹", "🐰", "🦊", "🐻", "🐼", "🐨", "🐯", "🦁", "🐮", "🐷", "🐸", "🐵", "🐔", "🐧", "🐦", "🦆", "🦉", "🦄", "🐝", "🦋", "🐢", "🐙", "🦀", "🐠", "🐬", "🐳", "🦈", "🌸", "🌻", "🌹", "🌍", "🔥", "💧", "⭐", "🌈", "☀️", "❄️"]],
  ['美食饮品', ["🍎", "🍐", "🍊", "🍋", "🍌", "🍉", "🍇", "🍓", "🍒", "🍑", "🥭", "🍍", "🥥", "🍅", "🍆", "🥑", "🌽", "🥕", "🍞", "🧀", "🍳", "🥓", "🍔", "🍟", "🍕", "🌭", "🍰", "🎂", "🍩", "🍪", "☕", "🍵", "🧋", "🍺", "🍷", "🥂", "🍾"]],
  ['活动旅行', ["⚽", "🏀", "🎾", "🏓", "⛳", "🎣", "🚗", "🚕", "🚌", "🚆", "🚇", "✈️", "🚁", "⛵", "🏍️", "🚲", "🚀", "🛸", "🎡", "🎢", "🎠", "🏖️", "🏔️", "🏊", "🚴", "🏃", "🎸", "🎺", "🥁", "🎨", "🎭", "🎬", "🎤", "🎧", "🎮", "🎲", "🏆", "🥇"]],
  ['物品符号', ["⌚", "📱", "💻", "⌨️", "🖨️", "📷", "🎥", "📺", "⏰", "🔋", "💡", "🔦", "💰", "💳", "💎", "🔧", "🔨", "⚙️", "✂️", "📌", "📎", "📏", "🖊️", "✏️", "📝", "📚", "🔍", "🔒", "🔑", "🔔", "💬", "❤️", "💔", "💯", "✅", "❌", "♻️", "🎁", "🎈", "🎉", "⚡", "☁️"]],
  ['颜文字', ["(＾▽＾)", "(*^▽^*)", "(≧▽≦)", "ヽ(・∀・)ﾉ", "(⌒‿⌒)", "(✧∀✧)", "(*≧ω≦*)", "(o´▽`o)", "(｡･ω･｡)", "(=^･ω･^=)", "(๑•̀ㅂ•́)و✧", "(づ｡◕‿‿◕｡)づ", "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(・ω<)", "(◕‿◕)", "ʕ•ᴥ•ʔ", "╮(￣▽￣)╭", "(￣ω￣;)", "(¬_¬)", "Σ(°ロ°)", "(⊙_⊙)", "(O_O;)", "ヽ(*・ω・)ﾉ", "＼(＾▽＾)／"]],
]

const KNOWN: Set<string> = new Set<string>(GROUPS.flatMap((entry: [string, string[]]) => entry[1]))

@Component
export struct ImeEmojiPanel {
  @Link panel: string
  // Outer root insets handed down by InputMethodPanel (base 5vp plus the
  // one-hand pad actually applied on that side this frame).
  @Prop outerLeft: number = 5
  @Prop outerRight: number = 5
  @LocalStorageProp('kaomojiRecent') recent: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('keyboardBottomSafeInset') safeInset: number = BOTTOM_SAFE_INSET_VP
  @State category: string = '常用'
  private scroller: Scroller = new Scroller()

  private heading(): string {
    if (this.category === '常用' || this.category === '最近') return this.category
    return this.chinese ? ((this.category === '颜文字') ? '颜文字' : `表情 · ${this.category}`) : `Emoji · ${this.category}`
  }
  private items(): string[] {
    if (this.category === '最近') {
      return this.recent.filter((value: string) => KNOWN.has(value)).slice(0, 24)
    }
    for (const entry of GROUPS) {
      if (entry[0] === this.category) return entry[1]
    }
    return GROUPS[0][1]
  }
  private isKaomoji(): boolean { return this.category === '颜文字' }
  private columns(): number {
    return this.isKaomoji() ? 3 : 8
  }
  private glyphSizeFor(value: string): number {
    if (this.isKaomoji()) return 14
    // Recent mixes single emoji with long kaomoji strings: shrink long
    // picks so a whole kaomoji stays readable in an 8-column cell.
    if (this.category === '最近' && value.length > 4) return 13
    return 25
  }
  private show(category: string): void {
    this.category = category
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }
  @Builder tab(label: string, glyph: string, selected: boolean, action: () => void) {
    // Category labels up to 4 chars (人物手势 / 动物自然 …) need a wider
    // cap than the 2-char ones; the strip scrolls horizontally either way.
    Text(glyph).fontSize(label === '返回' ? '20vp' : '13vp')
      .fontColor(label === '返回' ? ImeTheme.panel : (selected ? ImeTheme.accent : ImeTheme.secondary))
      .textAlign(TextAlign.Center).width(glyph === label && label.length > 2 ? 76 : 44).height(32)
      .backgroundColor(label === '返回' ? ImeTheme.accent : Color.Transparent).borderRadius(7)
      .accessibilityText(label).onClick(() => action())
  }
  build() {
    Column() {
      Text(this.heading()).fontSize('13vp').fontColor(ImeTheme.secondary)
        .width('100%').height(30).textAlign(TextAlign.Start).padding({ left: 16, right: 16 })
      Scroll(this.scroller) {
        if (this.items().length === 0) {
          Text(this.chinese ? '暂无最近使用' : 'No recent items').fontSize('14vp')
            .fontColor(ImeTheme.secondary).width('100%').height(120).textAlign(TextAlign.Center)
        } else {
          Grid() {
            ForEach(this.items(), (value: string) => {
              GridItem() {
                Text(value).fontSize(`${this.glyphSizeFor(value)}vp`).fontColor(ImeTheme.label)
                  .textAlign(TextAlign.Center).width('100%').height(38).maxLines(2)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
                  .accessibilityText(`输入 ${value}`)
                  .onClick(() => session.insertKaomoji(value))
              }
            }, (value: string) => value)
          }.columnsTemplate(this.columns() === 8 ? '1fr 1fr 1fr 1fr 1fr 1fr 1fr 1fr' : '1fr 1fr 1fr')
          .rowsGap(2).columnsGap(2).width('100%')
        }
      }.layoutWeight(1).width('100%').padding({ left: 16, right: 16 }).scrollable(ScrollDirection.Vertical).scrollBar(BarState.Off)
      // Bottom category strip, full-bleed: the negative left margin cancels
      // the outer root's left inset and the calc width adds both insets
      // back, so the strip spans edge to edge (one-hand included) while
      // the grid above keeps its 16vp reading padding.
      Scroll() {
        Row({ space: 4 }) {
          this.tab('返回', '←', false, () => { this.panel = '' })
          this.tab('最近', '◷', this.category === '最近', () => this.show('最近'))
          ForEach(GROUPS, (entry: [string, string[]]) => {
            this.tab(entry[0], entry[0], this.category === entry[0], () => this.show(entry[0]))
          }, (entry: [string, string[]]) => entry[0])
          Text('⌫').fontSize(`${ImeMetrics.FUNCTION}vp`).fontColor(ImeTheme.secondary)
            .textAlign(TextAlign.Center).width(44).height(32).borderRadius(7)
            .backgroundColor(ImeTheme.key).accessibilityText('退格')
            .onClick(() => session.backspace())
        }.height(32)
      }.width(`calc(100% + ${this.outerLeft + this.outerRight}vp)`)
        .margin({ left: -this.outerLeft }).alignSelf(ItemAlign.Start).height(46).padding({ top: 7, bottom: 7 })
        .backgroundColor(ImeTheme.panel)
        .scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
    }.width('100%')
    // The host Column is already grown by the reserved bottom band (see
    // InputMethodPanel.emojiExtend), so '100%' here reaches the window's
    // bottom edge; small bottom padding keeps the strip tappable above
    // the gesture bar. Same keyboard colour as the keys beside it.
    .height('100%')
    .padding({ bottom: 6 })
    .backgroundColor(ImeTheme.keyboard)
  }
}

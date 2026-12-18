import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import { BOTTOM_SAFE_INSET_VP } from '../../inputmethod/PanelLayout'

/**
 * Emoji / kaomoji panel, aligned with Android `ImeKaomojiPanel`:
 * heading + scrollable grid + bottom tab strip (← 返回, ◷ 最近, then the
 * category names). 常用 is an 8-column emoji grid at 25vp; every other
 * category (and 最近) is a 3-column kaomoji list at 14vp. Picks go through
 * session.insertKaomoji, which keeps the bounded recent list (24 entries,
 * current first) already persisted in `kaomojiRecent`.
 */
const GROUPS: [string, string[]][] = [
  ['常用', ['😀', '🥹', '😊', '😉', '😘', '😝', '🤓', '😎', '😅', '😌', '🥰', '😂', '😇', '😍', '🤪', '🥸', '🤣', '🙂', '😋', '🤩', '😭', '😳', '🥳', '❤️', '👍', '🙏', '🎉', '🌹', '☀️', '🍰', '⚽', '🚩', '🤗', '😚', '😜', '🤔', '😢', '😮', '😛', '🥲']],
  ['开心', ['(＾▽＾)', '(*^▽^*)', '(≧▽≦)', 'ヽ(・∀・)ﾉ', '(⌒‿⌒)', '(✧∀✧)', '(*≧ω≦*)', '(o´▽`o)']],
  ['卖萌', ['(｡･ω･｡)', '(=^･ω･^=)', '(๑•̀ㅂ•́)و✧', '(づ｡◕‿‿◕｡)づ', '(⁄ ⁄•⁄ω⁄•⁄ ⁄)', '(・ω<)', '(◕‿◕)', 'ʕ•ᴥ•ʔ']],
  ['无奈', ['╮(￣▽￣)╭', '┐(￣ヘ￣)┌', '(；一_一)', '(￣ω￣;)', '(눈_눈)', '(¬_¬)', '(；￣Д￣)', '(ー_ー)']],
  ['惊讶', ['Σ(°ロ°)', '(⊙_⊙)', 'Σ(ﾟДﾟ)', '(°ロ°) !', '(O_O;)', '(・_・ヾ', '(ﾟοﾟ人))', '(⊙ω⊙)']],
  ['庆祝', ['ヽ(*・ω・)ﾉ', '٩(◕‿◕｡)۶', '(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧', '☆*:.｡.o(≧▽≦)o.｡.:*☆', '＼(＾▽＾)／', '(ﾉ´ヮ`)ﾉ*: ･ﾟ', '(*・ω・)ﾉ', '(＾▽＾)っ♪']]
]

const KNOWN: Set<string> = new Set<string>(GROUPS.flatMap((entry: [string, string[]]) => entry[1]))

@Component
export struct ImeEmojiPanel {
  @Link panel: string
  @LocalStorageProp('kaomojiRecent') recent: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  // The outer panel reserves this band below the keyboard body (PanelLayout
  // sizes the native window for it). The emoji surface extends into it so
  // no unpainted gap remains at the bottom; 0 for the floating window.
  @LocalStorageProp('keyboardBottomSafeInset') safeInset: number = BOTTOM_SAFE_INSET_VP
  @State category: string = '常用'
  private scroller: Scroller = new Scroller()

  private heading(): string {
    if (this.category === '常用' || this.category === '最近') return this.category
    return this.chinese ? `颜文字 · ${this.category}` : `Kaomoji · ${this.category}`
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
  private columns(): number {
    return this.category === '常用' ? 8 : 3
  }
  private glyphSize(): number {
    return this.columns() === 8 ? 25 : 14
  }
  private show(category: string): void {
    this.category = category
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }
  @Builder tab(label: string, glyph: string, selected: boolean, action: () => void) {
    Text(glyph).fontSize(label === '返回' ? '20vp' : '13vp')
      .fontColor(label === '返回' ? ImeTheme.panel : (selected ? ImeTheme.accent : ImeTheme.secondary))
      .textAlign(TextAlign.Center).width(44).height(32)
      .backgroundColor(label === '返回' ? ImeTheme.accent : Color.Transparent).borderRadius(7)
      .accessibilityText(label).onClick(() => action())
  }
  build() {
    Column() {
      Text(this.heading()).fontSize('13vp').fontColor(ImeTheme.secondary)
        .width('100%').height(30).textAlign(TextAlign.Start)
      Scroll(this.scroller) {
        if (this.items().length === 0) {
          Text(this.chinese ? '暂无最近使用' : 'No recent items').fontSize('14vp')
            .fontColor(ImeTheme.secondary).width('100%').height(120).textAlign(TextAlign.Center)
        } else {
          Grid() {
            ForEach(this.items(), (value: string) => {
              GridItem() {
                Text(value).fontSize(`${this.glyphSize()}vp`).fontColor(ImeTheme.label)
                  .textAlign(TextAlign.Center).width('100%').height(38).maxLines(2)
                  .textOverflow({ overflow: TextOverflow.Ellipsis })
                  .accessibilityText(`输入 ${value}`)
                  .onClick(() => session.insertKaomoji(value))
              }
            }, (value: string) => value)
          }.columnsTemplate(this.columns() === 8 ? '1fr 1fr 1fr 1fr 1fr 1fr 1fr 1fr' : '1fr 1fr 1fr')
          .rowsGap(2).columnsGap(2).width('100%')
        }
      }.layoutWeight(1).width('100%').scrollable(ScrollDirection.Vertical).scrollBar(BarState.Off)
      // Android puts the tab strip in a HorizontalScrollView; keep the same
      // so wide category sets never squeeze the 返回 / 退格 caps on narrow phones.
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
      }.width('100%').height(38).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
    }.width('100%').height('100%')
    // Fill the reserved safe-inset band (bottom padding) and use the exact
    // keyboard background (ImeTheme.keyboard, the outer panel gradient) so
    // the emoji page has no colour seam against the keys beside it.
    .padding({ left: 16, right: 16, bottom: Math.max(4, this.safeInset) })
    .backgroundColor(ImeTheme.keyboard)
  }
}

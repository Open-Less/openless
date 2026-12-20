import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { BOTTOM_SAFE_INSET_VP } from '../../inputmethod/PanelLayout'

/**
 * Emoji / kaomoji panel.
 *
 * Layout contract with InputMethodPanel: this panel paints full-bleed to
 * the window bottom edge (the host grows by the reserved band), so its
 * root only needs the base 5vp + one-hand side insets (outerLeft /
 * outerRight) which the grid section reapplies as reading padding.
 *
 * Bottom bar (HM-Q7 redo): a fixed left "return" cell, a horizontally
 * scrolling category strip in the middle (layoutWeight 1), and a fixed
 * right backspace key that never scrolls away. The whole bar uses the
 * keyboard background colour, so there is no contrasting strip.
 *
 * Selected-state fix (HM-Q7): the previous version passed `selected`
 * into a @Builder. @Builder parameters are captured once and do not
 * re-evaluate when the surrounding @State changes, so the accent never
 * moved off the first tab. Each tab is now a real component
 * (EmojiTab) taking `selected` as @Prop, and its ForEach key includes
 * the selection flag so ArkUI replaces the node the moment it flips.
 *
 * Recents (HM-Q7): `recentItems()` = stored recents (newest first,
 * deduped by InputSession.insertKaomoji) topped up with
 * RECENT_DEFAULT, so the screen is always full. The stored cap is 48.
 */

const RECENT_DEFAULT: string[] = [
    "😀", "😂", "🤣", "😍", "🥰", "😊",
    "😘", "😉", "😎", "🙏", "👍", "❤️",
    "🔥", "🎉", "👏", "🙌", "🌹", "☀️",
    "⭐", "🍰", "☕", "💯", "✅", "💡",
    "👀", "😭", "😅", "🥹", "🤓", "🫶",
    "🐶", "🐱", "[微笑]", "[捂脸]", "[破涕为笑]", "[旺柴]",
    "[666]", "(≧▽≦)", "(＾▽＾)", "(*^▽^*)",
]

const GROUPS: [string, string[]][] = [
  ['常用', [
    "😀", "😊", "😂", "🤣", "😍", "🥰",
    "😘", "😉", "😎", "🤓", "🥹", "😭",
    "😅", "🙏", "👍", "❤️", "🔥", "🎉",
    "🌹", "☀️", "🌙", "⭐", "🍰", "☕",
    "🍺", "⚽", "🚗", "✈️", "🎁", "💯",
    "✅", "❌", "💡", "👀", "👏", "🙌",
    "🫶", "❤️‍🔥", "😴", "🤍", "🐶", "🐱",
    "🌸", "🎈", "🧧", "💖",
  ]],
  ['笑脸', [
    "😀", "😃", "😄", "😁", "😆", "😅",
    "🤣", "😂", "🙂", "🙃", "😉", "😊",
    "😇", "🥰", "😍", "🤩", "😘", "😗",
    "😋", "😛", "😜", "🤪", "😝", "🤑",
    "🤗", "🤭", "🤔", "🤨", "😐", "😑",
    "😶", "😏", "😒", "🙄", "😬", "😌",
    "😔", "😪", "😴", "😷",
  ]],
  ['人物手势', [
    "👋", "🤚", "✋", "🖖", "👌", "🤌",
    "🤏", "✌️", "🤞", "🫰", "🤟", "🤘",
    "🤙", "👈", "👉", "👆", "👇", "☝️",
    "👍", "👎", "✊", "👊", "👏", "🙌",
    "🫶", "👐", "🤲", "🤝", "🙏", "💪",
    "🤳", "💅", "👀", "👂", "👃", "👄",
    "👅",
  ]],
  ['动物自然', [
    "🐶", "🐱", "🐭", "🐹", "🐰", "🦊",
    "🐻", "🐼", "🐨", "🐯", "🦁", "🐮",
    "🐷", "🐸", "🐵", "🐔", "🐧", "🐦",
    "🦆", "🦉", "🦄", "🐝", "🦋", "🐢",
    "🐙", "🦀", "🐠", "🐬", "🐳", "🦈",
    "🌸", "🌻", "🌹", "🌍", "🔥", "💧",
    "⭐", "🌈", "☀️", "❄️",
  ]],
  ['美食饮品', [
    "🍎", "🍐", "🍊", "🍋", "🍌", "🍉",
    "🍇", "🍓", "🍒", "🍑", "🥭", "🍍",
    "🥥", "🍅", "🍆", "🥑", "🌽", "🥕",
    "🍞", "🧀", "🍳", "🥓", "🍔", "🍟",
    "🍕", "🌭", "🍰", "🎂", "🍩", "🍪",
    "☕", "🍵", "🧋", "🍺", "🍷", "🥂",
    "🍾",
  ]],
  ['活动旅行', [
    "⚽", "🏀", "🎾", "🏓", "⛳", "🎣",
    "🚗", "🚕", "🚌", "🚆", "🚇", "✈️",
    "🚁", "⛵", "🏍️", "🚲", "🚀", "🛸",
    "🎡", "🎢", "🎠", "🏖️", "🏔️", "🏊",
    "🚴", "🏃", "🎸", "🎺", "🥁", "🎨",
    "🎭", "🎬", "🎤", "🎧", "🎮", "🎲",
    "🏆", "🥇",
  ]],
  ['物品符号', [
    "⌚", "📱", "💻", "⌨️", "🖨️", "📷",
    "🎥", "📺", "⏰", "🔋", "💡", "🔦",
    "💰", "💳", "💎", "🔧", "🔨", "⚙️",
    "✂️", "📌", "📎", "📏", "🖊️", "✏️",
    "📝", "📚", "🔍", "🔒", "🔑", "🔔",
    "💬", "❤️", "💔", "💯", "✅", "❌",
    "♻️", "🎁", "🎈", "🎉", "⚡", "☁️",
  ]],
  ['颜文字', [
    "(＾▽＾)", "(*^▽^*)", "(≧▽≦)", "ヽ(・∀・)ﾉ", "(⌒‿⌒)", "(✧∀✧)",
    "(*≧ω≦*)", "(o´▽`o)", "(｡･ω･｡)", "(=^･ω･^=)", "(๑•̀ㅂ•́)و✧", "(づ｡◕‿‿◕｡)づ",
    "(⁄ ⁄•⁄ω⁄•⁄ ⁄)", "(・ω<)", "(◕‿◕)", "ʕ•ᴥ•ʔ", "╮(￣▽￣)╭", "(￣ω￣;)",
    "(¬_¬)", "Σ(°ロ°)", "(⊙_⊙)", "(O_O;)", "ヽ(*・ω・)ﾉ", "＼(＾▽＾)／",
    "(≧∇≦)", "(¬‿¬)", "(●_●)", "(☆ω☆)", "(★ω★)", "(ﾉ≧∇≦)ﾉ",
    "ヽ(´▽`)/", "ヽ(*´∀`)ﾉ", "(´∀｀)σ", "(づ￣▽￣)づ", "(つ･ω･)つ", "(つ≧▽≦)つ",
    "(♡ω♡)", "(♥‿♥)", "(´꒳`)♡", "(*´ω｀*)", "(o´∀`o)", "(o^▽^o)",
    "(o˘▽˘o)", "(｡♥‿♥｡)", "(´｡• ω •｡`)", "(•̀ᴗ•́)و", "(ง •̀_•́)ง", "(ง'̀-'́)ง",
    "(￣へ￣)", "(￣^￣)", "(￣ε￣)", "(╯‵□′)╯︵┻━┻", "┻━┻＝(￣_￣)ノ", "(╯°□°）╯",
    "(*ﾟ▽ﾟ*)", "(•ω•)", "(•ㅅ•)", "(・∀・)", "(ω)", "qwq",
    "QwQ", "T_T", "_(:з」∠)_", "(´Д`)", "(´・ω・`)", "(；一_一)",
    "(◔_◔)", "(◕_◕)", "(O_O)", "(⊙﹏⊙)", "Σ(ﾟдﾟ;)", "(ﾟДﾟ)",
    "(ΦωΦ)", "(☆▽☆)", "(๑˃ᴗ˂)ﻭ", "(๑¯∀¯๑)", "(•̀∀•́)", "(▰˘◡˘▰)",
    "(ᵔᵕᵔ)", "(¬▽¬)", "(¬ω¬)", "(ﾉω<)", "(oωo)", "(´･ω･`)",
    "(；´∀｀)", "ヽ(●´∀`)ﾉ♪", "(つ´ω`)つ", "(╯╰╯)", "(๑•̀ㅁ•́๑)", "(๑•̀૩•́๑)",
    "٩(๑•̀ω•́๑)۶", "(๑˃̶͈̀◡˂̶͈́๑)", "(˃̵ᴗ˂̵)", "(ง°̀_°́)ง", "(ノ｀Д´)ノ", "(ﾉಥωಥ)ﾉ",
    "(ಥ﹏ಥ)", "(╥﹏╥)", "(╯﹏╰||)", "(╮(╯▽╰)╭)", "(´･ᴗ･`)", "(´｡• ᵕ •｡`)",
    "♪(•ω•)∫", "(っ•̀ᴗ•́)っ", "(⌒▽⌒)", "(⌒ω⌒)", "(✿◠‿◠)", "(✿◕‿◕)",
    "(●´ω｀●)", "(●´▽｀●)", "(´ω`)", "(´∇`)", "(´-ω-`)", "(*˘︶˘*)",
    "(*˘▽˘*)", "(◕ω◕)", "(◕ᴥ◕)", "(•ᴥ•)", "(´▽‘)", "(⁄ ⁄ ω ⁄ ⁄)",
    "(⁄ ⁄>ω<⁄ ⁄)", "(//ω//)", "(///▽///)", "(；^^)＼", "(((((；ﾟДﾟ))))", "(´；ω；`)",
    "(´；д；`)", "(；ω；)", "(T⌓T)", "(╯﹏╰)", "(；◇；)", "(°◇° )",
    "(⊙_⊙ )", "(๑ō౪ō๑)", "(๑˃̵ᴗ˂̵)و", "(๑'ω')ﾉﾞ", "(๑•̀ω•́๑)", "(๑•̀ㅁ•́๑)و✧",
    "(๑•̀⌄•́๑)۶", "(๑•̀ㅂ•́)ﻭ✧", "(ᵕ≔ᵕ)و", "(ᵕ≔ᵕ)", "(ᵒ̤̑◡ᵒ̤̑)", "(ᵔᵕᵔ)♡",
    "(ू•ᴗ•ू)ω", "(ू•ω•ू)ω", "(ू•.•ू)ω", "ʕ•̫͡•ʕ", "(•̫͡•ʕ)♡", "(ृ०˳०)ृ",
    "Σ(°ロ°)！", "(；ﾟДﾟ)", "(°Д° )", "(ﾟﾛﾟ)", "(ﾟωﾟ)！", "(ΦωΦ)フフ",
    "(ΦεΦ)", "(´ε`)", "(´〜`)", "(´ー`)", "(´＿`)", "(´A`)",
    "(´з`)", "(´▽`ʃ)", "(・ε・)", "(・ω・)ノ", "(๑•̀ω•́ฅ)", "(=^･ω･^=)ฅ",
    "(ฅ•ω•ฅ)", "(ฅ^•ﻌ•^ฅ)", "(ฅ՞•ﻌ•՞ฅ)", "(๑˃̶͈◡˂̶͈๑)",
  ]],
  ['微信表情', [
    "[微笑]", "[撇嘴]", "[色]", "[发呆]", "[得意]", "[流泪]",
    "[害羞]", "[闭嘴]", "[睡]", "[大哭]", "[尴尬]", "[发怒]",
    "[调皮]", "[呲牙]", "[惊讶]", "[难过]", "[酷]", "[冷汗]",
    "[抓狂]", "[吐]", "[偷笑]", "[愉快]", "[白眼]", "[傲慢]",
    "[饥饿]", "[困]", "[惊恐]", "[流汗]", "[憨笑]", "[悠闲]",
    "[奋斗]", "[咒骂]", "[疑问]", "[嘘]", "[晕]", "[折磨]",
    "[衰]", "[骷髅]", "[敲打]", "[再见]", "[擦汗]", "[抠鼻]",
    "[鼓掌]", "[糗大了]", "[坏笑]", "[左哼哼]", "[右哼哼]", "[哈欠]",
    "[鄙视]", "[委屈]", "[快哭了]", "[阴险]", "[亲亲]", "[吓]",
    "[可怜]", "[菜刀]", "[西瓜]", "[啤酒]", "[篮球]", "[乒乓]",
    "[咖啡]", "[饭]", "[猪头]", "[玫瑰]", "[凋谢]", "[爱心]",
    "[心碎]", "[蛋糕]", "[闪电]", "[炸弹]", "[刀]", "[足球]",
    "[瓢虫]", "[便便]", "[月亮]", "[太阳]", "[礼物]", "[拥抱]",
    "[强]", "[弱]", "[握手]", "[胜利]", "[抱拳]", "[勾引]",
    "[拳头]", "[差劲]", "[爱你]", "[OK]", "[耶]", "[Good]",
    "[赞]", "[666]", "[好的]", "[加油]", "[裂开]", "[苦涩]",
    "[叹气]", "[让我看看]", "[吃瓜]", "[奸笑]", "[机智]", "[旺柴]",
    "[破涕为笑]", "[捂脸]",
  ]],
]

const KNOWN: Set<string> = new Set<string>(GROUPS.flatMap((entry: [string, string[]]) => entry[1]))
const RECENT_MAX: number = 48

@Component
export struct EmojiTab {
  @Prop label: string = ''
  @Prop glyph: string = ''
  @Prop selected: boolean = false
  @Prop back: boolean = false
  @Prop tabScale: number = 1
  onTap: () => void = () => {
  }

  build() {
    Text(this.glyph)
      .fontSize(`${(this.back ? 20 : 13) * this.tabScale}vp`)
      .fontColor(this.back ? $r('app.color.ime_accent_foreground') :
        (this.selected ? $r('app.color.ime_accent_foreground') : ImeTheme.secondary))
      .textAlign(TextAlign.Center)
      .width(this.back ? 44 : (this.label.length > 2 ? 76 : 44))
      .height(32 * this.tabScale)
      .backgroundColor(this.back ? ImeTheme.accent :
        (this.selected ? ImeTheme.accent : Color.Transparent))
      .borderRadius(7)
      .accessibilityText(this.label)
      .onClick(() => this.onTap())
  }
}

@Component
export struct ImeEmojiPanel {
  @Link panel: string
  @Prop bodyHeight: number = 176
  @Prop keyHeight: number = 44
  @Prop outerLeft: number = 5
  @Prop outerRight: number = 5
  @LocalStorageProp('kaomojiRecent') recent: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('keyboardBottomSafeInset') safeInset: number = BOTTOM_SAFE_INSET_VP
  @State category: string = '常用'
  private scroller: Scroller = new Scroller()

  private isKaomojiCategory(): boolean {
    return this.category === '颜文字'
  }

  private isWechatCategory(): boolean {
    return this.category === '微信表情'
  }

  private heading(): string {
    if (this.category === '常用' || this.category === '最近') return this.category
    return this.chinese ? `表情 · ${this.category}` : `Emoji · ${this.category}`
  }

  private recentItems(): string[] {
    const out: string[] = []
    const seen: Set<string> = new Set<string>()
    for (const value of this.recent) {
      if (!seen.has(value) && KNOWN.has(value)) {
        seen.add(value)
        out.push(value)
      }
    }
    for (const value of RECENT_DEFAULT) {
      if (!seen.has(value)) {
        seen.add(value)
        out.push(value)
      }
    }
    return out.slice(0, RECENT_MAX)
  }

  private items(): string[] {
    if (this.category === '最近') return this.recentItems()
    for (const entry of GROUPS) {
      if (entry[0] === this.category) return entry[1]
    }
    return GROUPS[0][1]
  }

  private columns(): number {
    if (this.isKaomojiCategory()) return 3
    if (this.isWechatCategory()) return 4
    return 8
  }

  private emojiScale(): number {
    return Math.max(0.7, Math.min(1.25, this.bodyHeight / 176, ImeMetrics.scaleFor(this.keyHeight)))
  }

  private cellHeight(): number { return Math.max(22, Math.round(38 * this.emojiScale())) }

  private glyphSizeFor(value: string): number {
    if (this.isKaomojiCategory()) return 14 * this.emojiScale()
    if (this.isWechatCategory()) return 13 * this.emojiScale()
    // Recent mixes single emoji with long kaomoji / wechat codes: shrink
    // long picks so a whole string stays readable in an 8-column cell.
    if (this.category === '最近' && value.length > 4) return 13 * this.emojiScale()
    return 25 * this.emojiScale()
  }

  private gridKey(): string {
    // Includes the category so ArkUI rebuilds the ForEach children when
    // switching tabs even where two groups share a glyph at index 0.
    return `${this.category}|${this.items().length}`
  }

  private show(category: string): void {
    this.category = category
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }

  build() {
    // 弹性高度外壳：严格跟随外层键盘高度缩放，裁掉溢出并以键盘底色铺满。
    Column() {
      Column() {
        Text(this.heading()).fontSize(`${13 * this.emojiScale()}vp`).fontColor(ImeTheme.secondary)
        .width('100%').height(Math.max(20, 30 * this.emojiScale())).textAlign(TextAlign.Start).padding({ left: 16 * this.emojiScale(), right: 16 * this.emojiScale() })
      // HM-X2: ONE scroll container. The old Scroll { Grid() } nested a
      // vertically scrollable Grid inside a vertical Scroll, so every drag had
      // two competing scrollables and the surface shook while moving. Grid
      // itself scrolls vertically; EdgeEffect.None drops the rubber bounce.
      Grid(this.scroller) {
        ForEach(this.items(), (value: string) => {
          GridItem() {
            Text(value).fontSize(`${this.glyphSizeFor(value)}vp`).fontColor(ImeTheme.label)
              .textAlign(TextAlign.Center).width('100%').height(this.cellHeight()).maxLines(2)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .accessibilityText(`输入 ${value}`)
              .onClick(() => session.insertKaomoji(value))
          }
        }, (value: string) => `${this.gridKey()}:${value}`)
      }
      .columnsTemplate(this.columns() === 8 ?
        '1fr 1fr 1fr 1fr 1fr 1fr 1fr 1fr' : (this.columns() === 4 ? '1fr 1fr 1fr 1fr' : '1fr 1fr 1fr'))
      .rowsGap(2).columnsGap(2).width('100%').layoutWeight(1)
      .padding({ left: 16, right: 16 })
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.None)
      // Bottom bar: fixed return cell | scrolling categories | fixed ⌫.
      // Same colour as the keyboard surface (ImeTheme.keyboard) above it.
      Row({ space: 4 }) {
        EmojiTab({ tabScale: this.emojiScale(), label: '返回', glyph: '←', back: true, onTap: () => { this.panel = '' } })
        Scroll() {
          Row({ space: 4 }) {
            EmojiTab({ tabScale: this.emojiScale(), label: '最近', glyph: '◷', selected: this.category === '最近',
              onTap: () => this.show('最近') })
            ForEach(GROUPS, (entry: [string, string[]]) => {
              EmojiTab({ tabScale: this.emojiScale(), label: entry[0], glyph: entry[0], selected: this.category === entry[0],
                onTap: () => this.show(entry[0]) })
            }, (entry: [string, string[]]) => `${entry[0]}:${this.category === entry[0] ? '1' : '0'}`)
          }.height(32 * this.emojiScale())
        }.layoutWeight(1).height(32 * this.emojiScale())
        .scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        Text('⌫').fontSize(`${20 * this.emojiScale()}vp`).fontColor(ImeTheme.label)
          .textAlign(TextAlign.Center).width(44).height(32 * this.emojiScale()).borderRadius(7)
          .backgroundColor(ImeTheme.key).accessibilityText('退格')
          .onClick(() => session.backspace())
      }.width('100%').height(Math.max(32, 46 * this.emojiScale())).padding({ top: 7 * this.emojiScale(), bottom: 7 * this.emojiScale(), left: 4, right: 4 })
      .backgroundColor(ImeTheme.keyboard)
      }.width('100%').height('100%').padding({ bottom: 6 })
      .backgroundColor(ImeTheme.keyboard)
    }.width('100%').height('100%').clip(true).backgroundColor(ImeTheme.keyboard)
  }
}

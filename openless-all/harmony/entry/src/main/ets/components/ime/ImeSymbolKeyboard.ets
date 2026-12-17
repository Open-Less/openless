import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'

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
  @Link locked: boolean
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
    if (!this.locked) this.panel = ''
  }
  build() {
    Row() {
      ForEach(this.quick, (value: string) => {
        Text(value).fontSize('19vp').fontColor(ImeTheme.label).height(38).layoutWeight(1)
          .textAlign(TextAlign.Center).onClick(() => this.send(value))
      })
      Text(this.locked ? '已锁' : '单次').fontSize('13vp').width(38).height(38).textAlign(TextAlign.Center)
        .fontColor(ImeTheme.label).accessibilityText(this.locked ? '取消符号锁定' : '锁定符号键盘')
        .onClick(() => { this.locked = !this.locked })
      Text('×').fontSize('25vp').fontColor(ImeTheme.secondary).width(38).height(38).textAlign(TextAlign.Center)
        .accessibilityText('返回字母键盘').onClick(() => { this.panel = '' })
    }.width('100%').height(54).padding({ left: 12, right: 12, top: 16 })
  }
}

@Component
export struct ImeSymbolKeyboard {
  @Link panel: string
  @Prop locked: boolean = true
  @Prop h: number = 44
  @State category: number = 0

  @Builder symbolRow(row: number) {
    Row({ space: 4 }) {
      if (row === 2) {
        ImeKey({ label: '123', labelSize: 15, color: '#BEC1C6', weight: 1.5, tap: () => { this.panel = '数字' } })
      }
      ForEach(PAGES[this.category].split(' ').slice(row * 10, row * 10 + 10), (value: string, i: number) => {
        ImeKey({ label: value, labelSize: 20, preview: true, edge: row === 2 ? 0 : i === 0 ? 1 : i === 9 ? -1 : 0,
          tap: () => {
            session.insertSymbol(value)
            if (!this.locked) this.panel = ''
          } })
      }, (value: string, i: number) => `${i}:${value}`)
      if (row === 2) {
        ImeKey({ label: '⌫', color: '#BEC1C6', weight: 1.5, tap: () => session.backspace() })
      }
    }.width('100%').height(this.h)
  }

  @Builder categories() {
    Row({ space: 4 }) {
      ImeKey({ label: '←', color: '#1CC58E', weight: 1.35, tap: () => { this.panel = '' } })
      ForEach(ICONS, (icon: string, i: number) => {
        Stack() {
          if (this.category === i) {
            Row() {}.width('92%').constraintSize({ maxWidth: this.h * 0.92 }).aspectRatio(1)
              .borderRadius(this.h).backgroundColor(ImeTheme.separator)
          }
          Text(icon).fontSize('17vp').maxLines(1).fontColor(i === this.category ? ImeTheme.label : ImeTheme.secondary)
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i])
          .onClick(() => { this.category = i })
      })
    }.width('100%').height(this.h)
  }

  private otherRows(): string[] {
    return this.panel === '数字' ? ['+ 1 2 3 ⌫', '- 4 5 6 @', '* 7 8 9 .'] :
      ['😀 😄 😂 😊 😍 😘 😎 😭', '👍 👏 🤝 🙏 💪 🎉 ✨ 🔥', '❤️ 💚 🌹 ☀️ ☕ 🎂 🥳 ⌫']
  }
  @Builder otherPages() {
    ForEach(this.otherRows(), (row: string) => {
      Row({ space: 4 }) {
        ForEach(row.split(' '), (key: string, i: number) => {
          ImeKey({ label: key, preview: key !== '⌫', depth: this.panel === '数字' ? 1 : 3,
            labelSize: this.panel === '数字' ? 18 : 20,
            edge: i === 0 ? 1 : i === row.split(' ').length - 1 ? -1 : 0,
            color: key === '⌫' || (this.panel === '数字' && (i === 0 || i === 4)) ? '#BEC1C6' : '#FCFDFD',
            tap: () => {
              if (key === '⌫') session.backspace()
              else if (key === '.') session.insertDecimal()
              else session.actorLiteral(key)
            } })
        })
      }.width('100%').height(this.h)
    })
    Row({ space: 4 }) {
      if (this.panel === '数字') {
        ImeKey({ label: '/', color: '#BEC1C6', tap: () => session.actorLiteral('/') })
        ImeKey({ label: '符号', labelSize: 15, color: '#BEC1C6', tap: () => { this.panel = '符号' } })
        ImeKey({ label: '空格', tap: () => session.space() })
        ImeKey({ label: '0', preview: true, tap: () => session.actorLiteral('0') })
      } else {
        ImeKey({ label: '123', tap: () => { this.panel = '数字' } })
        ImeKey({ label: '空格', weight: 2, tap: () => session.space() })
      }
      ImeKey({ label: '返回', labelSize: 15, color: '#1CC58E', tap: () => { this.panel = '' } })
      ImeKey({ label: '回车', labelSize: 15, color: '#BEC1C6', tap: () => session.enter() })
    }.height(this.h).width('100%')
  }
  build() {
    Column({ space: 6 }) {
      if (this.panel === '符号') {
        this.symbolRow(0)
        this.symbolRow(1)
        this.symbolRow(2)
        this.categories()
      } else {
        this.otherPages()
      }
    }.width('100%')
  }
}

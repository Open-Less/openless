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
    }.width('100%').layoutWeight(1)
  }

  @Builder categories() {
    Row({ space: 4 }) {
      ImeKey({ label: '←', color: '#1CC58E', weight: 1.35, tap: () => { this.panel = '' } })
      ForEach(ICONS, (icon: string, i: number) => {
        Stack() {
          if (this.category === i) {
            Row() {}.width('92%').aspectRatio(1).constraintSize({ maxWidth: this.h * 0.92 })
              .borderRadius(this.h).backgroundColor(ImeTheme.separator)
          }
          // Android keeps every category glyph in the secondary ink colour; the
          // separator disc alone marks the selection.
          Text(icon).fontSize('19vp').maxLines(1).fontColor(ImeTheme.secondary)
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i])
          .onClick(() => { this.category = i })
      })
    }.width('100%').layoutWeight(1)
  }

  // ImeKeyboardLayouts.numbersRows + ImeNumericGeometry: a 5-column keypad, not
  // three even rows. Left rail + - * /, 3x3 digits, right rail ⌫ @ ., then the
  // bottom command row.
  @Builder numericKey(label: string, size: number, gray: boolean, action: () => void) {
    ImeKey({ label: label, labelSize: size, numeric: true, depth: 1,
      color: gray ? '#BEC1C6' : '#FCFDFD', preview: true, tap: action })
  }
  @Builder numbers() {
    Column({ space: 4 }) {
      Row({ space: 4 }) {
        Column({ space: 4 }) {
          this.numericKey('+', 13, true, () => session.actorLiteral('+'))
          this.numericKey('-', 13, true, () => session.actorLiteral('-'))
          this.numericKey('*', 13, true, () => session.actorLiteral('*'))
          this.numericKey('/', 13, true, () => session.actorLiteral('/'))
        }.width('20%').height('100%')
        Column({ space: 4 }) {
          ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[]) => {
            Row({ space: 4 }) {
              ForEach(row, (d: string) => {
                this.numericKey(d, 17, false, () => session.actorLiteral(d))
              })
            }.width('100%').layoutWeight(1)
          })
        }.layoutWeight(1).height('100%')
        Column({ space: 4 }) {
          ImeKey({ label: '⌫', numeric: true, depth: 1, color: '#BEC1C6', tap: () => session.backspace() })
          this.numericKey('@', 13, true, () => session.actorLiteral('@'))
          this.numericKey('.', 17, false, () => session.insertDecimal())
        }.width('20%').height('100%')
      }.width('100%').layoutWeight(3)
      Row({ space: 4 }) {
        this.numericKey('符号', 13, true, () => { this.panel = '符号' })
        ImeKey({ label: '空格', labelSize: 13, numeric: true, depth: 1, micSpace: false, color: '#BEC1C6', tap: () => session.space() })
        this.numericKey('0', 17, false, () => session.actorLiteral('0'))
        ImeKey({ label: '返回', labelSize: 13, numeric: true, depth: 1, numericEnter: true, tap: () => { this.panel = '' } })
        this.numericKey('回车', 13, true, () => session.enter())
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%')
  }

  private otherRows(): string[] {
    return ['😀 😄 😂 😊 😍 😘 😎 😭', '👍 👏 🤝 🙏 💪 🎉 ✨ 🔥', '❤️ 💚 🌹 ☀️ ☕ 🎂 🥳 ⌫']
  }
  @Builder emoji() {
    ForEach(this.otherRows(), (row: string) => {
      Row({ space: 4 }) {
        ForEach(row.split(' '), (key: string, i: number) => {
          ImeKey({ label: key, preview: key !== '⌫', labelSize: 20,
            edge: i === 0 ? 1 : i === row.split(' ').length - 1 ? -1 : 0,
            color: key === '⌫' ? '#BEC1C6' : '#FCFDFD',
            tap: () => {
              if (key === '⌫') session.backspace()
              else session.actorLiteral(key)
            } })
        })
      }.width('100%').layoutWeight(1)
    })
    Row({ space: 4 }) {
      ImeKey({ label: '123', color: '#BEC1C6', tap: () => { this.panel = '数字' } })
      ImeKey({ label: '空格', weight: 2, micSpace: false, tap: () => session.space() })
      ImeKey({ label: '返回', labelSize: 15, color: '#1CC58E', tap: () => { this.panel = '' } })
      ImeKey({ label: '回车', labelSize: 15, color: '#BEC1C6', tap: () => session.enter() })
    }.width('100%').layoutWeight(1)
  }
  build() {
    Column({ space: 6 }) {
      if (this.panel === '符号') {
        this.symbolRow(0)
        this.symbolRow(1)
        this.symbolRow(2)
        this.categories()
      } else if (this.panel === '数字') {
        this.numbers()
      } else {
        this.emoji()
      }
    }.width('100%').height('100%')
  }
}

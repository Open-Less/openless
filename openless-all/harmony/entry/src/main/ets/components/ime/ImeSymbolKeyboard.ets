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
  build() {
    Row() {
      ForEach(this.quick, (value: string) => {
        Text(value).fontSize(`${ImeMetrics.CATEGORY}vp`).fontColor(ImeTheme.label).height(38).layoutWeight(1)
          .textAlign(TextAlign.Center).onClick(() => this.send(value))
      })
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
    Row({ space: ImeMetrics.GAP }) {
      if (row === 2) {
        ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.5,
          tap: () => { this.panel = '数字' } })
      }
      ForEach(PAGES[this.category].split(' ').slice(row * 10, row * 10 + 10), (value: string, i: number) => {
        ImeKey({ label: value, labelSize: ImeMetrics.SYMBOL, preview: true,
          edge: row === 2 ? 0 : i === 0 ? 1 : i === 9 ? -1 : 0,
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
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '←', color: '#1CC58E', weight: 1.35, tap: () => { this.panel = '' } })
      ForEach(ICONS, (icon: string, i: number) => {
        Stack() {
          if (this.category === i) {
            Row() {}.width('92%').aspectRatio(1).constraintSize({ maxWidth: this.h * 0.92 })
              .borderRadius(this.h).backgroundColor(ImeTheme.separator)
          }
          // Android keeps every category glyph in the secondary ink colour; the
          // separator disc alone marks the selection.
          Text(icon).fontSize(`${ImeMetrics.CATEGORY}vp`).maxLines(1).fontColor(ImeTheme.secondary)
        }.layoutWeight(1).height('100%').accessibilityText('符号分类：' + TITLES[i])
          .onClick(() => { this.category = i })
      })
    }.width('100%').layoutWeight(1)
  }

  // ImeKeyboardLayouts.numbersRows + ImeNumericGeometry: five fixed columns on a
  // normalised grid, not three even rows sharing weighted children. The left rail
  // `+ - * /` divides the upper three quarters into four cells, so the last
  // operator ends exactly on the digit grid's baseline; the bottom command row is
  // its own unbroken quarter and starts at column 0, which puts 符号 flush left
  // and aligns every bottom cap with the rails above.
  @Builder numericKey(label: string, size: number, gray: boolean, action: () => void) {
    ImeKey({ label: label, labelSize: size, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
      color: gray ? '#BEC1C6' : '#FCFDFD', preview: true, tap: action })
  }
  @Builder numbers() {
    Column() {
      Row() {
        Column() {
          this.numericKey('+', ImeMetrics.RAIL, true, () => session.actorLiteral('+'))
          this.numericKey('-', ImeMetrics.RAIL, true, () => session.actorLiteral('-'))
          this.numericKey('*', ImeMetrics.RAIL, true, () => session.actorLiteral('*'))
          this.numericKey('/', ImeMetrics.RAIL, true, () => session.actorLiteral('/'))
        }.width('20%').height('100%')
        Column() {
          ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[]) => {
            Row() {
              ForEach(row, (d: string) => {
                this.numericKey(d, ImeMetrics.DIGIT, false, () => session.actorLiteral(d))
              })
            }.width('100%').layoutWeight(1)
          })
        }.layoutWeight(1).height('100%')
        Column() {
          ImeKey({ label: '⌫', numeric: true, depth: ImeMetrics.NUMERIC_DEPTH, color: '#BEC1C6',
            tap: () => session.backspace() })
          this.numericKey('@', ImeMetrics.RAIL, true, () => session.actorLiteral('@'))
          this.numericKey('.', ImeMetrics.DIGIT, false, () => session.insertDecimal())
        }.width('20%').height('100%')
      }.width('100%').height('75%')
      Row() {
        this.numericKey('符号', ImeMetrics.RAIL, true, () => { this.panel = '符号' })
        ImeKey({ label: '空格', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          micSpace: false, color: '#BEC1C6', tap: () => session.space() })
        this.numericKey('0', ImeMetrics.DIGIT, false, () => session.actorLiteral('0'))
        ImeKey({ label: '返回', labelSize: ImeMetrics.RAIL, numeric: true, depth: ImeMetrics.NUMERIC_DEPTH,
          numericEnter: true, tap: () => { this.panel = '' } })
        this.numericKey('回车', ImeMetrics.RAIL, true, () => session.enter())
      }.width('100%').height('25%')
    }.width('100%').height('100%')
  }

  private otherRows(): string[] {
    return ['😀 😄 😂 😊 😍 😘 😎 😭', '👍 👏 🤝 🙏 💪 🎉 ✨ 🔥', '❤️ 💚 🌹 ☀️ ☕ 🎂 🥳 ⌫']
  }
  @Builder emoji() {
    ForEach(this.otherRows(), (row: string) => {
      Row({ space: ImeMetrics.GAP }) {
        ForEach(row.split(' '), (key: string, i: number) => {
          ImeKey({ label: key, preview: key !== '⌫', labelSize: ImeMetrics.SYMBOL,
            edge: i === 0 ? 1 : i === row.split(' ').length - 1 ? -1 : 0,
            color: key === '⌫' ? '#BEC1C6' : '#FCFDFD',
            tap: () => {
              if (key === '⌫') session.backspace()
              else session.actorLiteral(key)
            } })
        })
      }.width('100%').layoutWeight(1)
    })
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', tap: () => { this.panel = '数字' } })
      ImeKey({ label: '空格', labelSize: ImeMetrics.SPACE, weight: 2, micSpace: false, tap: () => session.space() })
      ImeKey({ label: '返回', labelSize: ImeMetrics.FUNCTION, color: '#1CC58E', tap: () => { this.panel = '' } })
      ImeKey({ label: '回车', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', tap: () => session.enter() })
    }.width('100%').layoutWeight(1)
  }
  build() {
    Column({ space: ImeMetrics.ROW_GAP }) {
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

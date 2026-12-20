import { ImeThemeV2 } from './ImeThemeV2'

const COMMON_SYMBOLS: string = '，。？！、：；“”‘’（）【】《》…—～,.?!@#%&*'
const CATEGORIES: string[] = ['常用', '中', '英', '括号', '货币', '数学', '拼音', '日文']
const PAGES: string[] = [
  COMMON_SYMBOLS,
  '，。、；：？！…—·“”‘’（）【】《》「」『』﹏～',
  ",./;:?!'\"`~@#$%&*_-\\|()[]{}",
  '（）【】《》「」『』﹙﹚﹛﹜〔〕〈〉〖〗[]{}<>',
  '¥$€£¢₩₽₹₫฿₱₺₴₦₲₡₵₭₮₸¤￥＄￡￠₿',
  '+−×÷=≠≈≤≥±∞√∑∏∫∂∆π°‰½¼¾²³%',
  'āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜüê',
  'あいうえおかきくけこさしすせそたちつてとなにぬねのん'
]

@Component
export struct ImeNumSymV2 {
  @Prop symbols: boolean = false
  @Prop enterLabel: string = '回车'
  @State private categoryIndex: number = 0
  @State private fullSymbols: boolean = false
  @State private uiScale: number = 1
  @LocalStorageProp('keyFontSize') keyFont: number = 22
  @LocalStorageProp('holdDelay') hold: number = 350

  onKey: (value: string, literal: boolean) => void = () => {}
  onBackspace: () => void = () => {}
  onEnter: () => void = () => {}
  onSpace: () => void = () => {}
  onOpenPanel: (panel: string) => void = () => {}
  onVoice: (phase: string) => void = () => {}

  private speaking: boolean = false

  private voicePhase(phase: string): void {
    if (this.speaking === (phase === 'start')) return
    this.speaking = phase === 'start'
    this.onVoice(phase)
  }

  private activate(code: string): void {
    switch (code) {
      case '更多': this.categoryIndex = 0; this.fullSymbols = true; break
      case '返回一级': this.fullSymbols = false; this.categoryIndex = 0; break
      case '符号': this.fullSymbols = false; this.categoryIndex = 0; this.onOpenPanel('symbols'); break
      case '123': this.onOpenPanel('numbers'); break
      case '返回':
      case '返回键盘':
      case '←': this.fullSymbols = false; this.categoryIndex = 0; this.onOpenPanel('back'); break
      case 'enter': this.onEnter(); break
      case '⌫': this.onBackspace(); break
      default: this.onKey(code, true)
    }
  }

  private fillFor(code: string): Resource {
    if (code === '返回' || code === '返回键盘' || code === '←') return ImeThemeV2.accent
    if (code === '⌫' || code === '123' || code === '符号' || code === 'enter' ||
      code === '更多' || code === '返回一级') return ImeThemeV2.functionKey
    if (!this.symbols && '+-*/@.'.includes(code)) return ImeThemeV2.functionKey
    return ImeThemeV2.key
  }

  private tileSize(code: string): string {
    return ImeThemeV2.font(code === '123' ? 13 : code.length > 1 ? 15 : this.keyFont * 0.86, this.uiScale)
  }

  @Builder
  private tile(code: string, units: number = 1) {
    Stack() {
      Text(code === 'enter' ? this.enterLabel : code)
        .fontSize(this.tileSize(code)).minFontSize('8vp').maxFontSize(this.tileSize(code))
        .fontColor(code === '返回' || code === '返回键盘' || code === '←' ? ImeThemeV2.onAccent : ImeThemeV2.label)
        .textAlign(TextAlign.Center).maxLines(1)
        .width('100%').height('100%')
        .borderRadius(ImeThemeV2.keyRadius).backgroundColor(this.fillFor(code))
        .hitTestBehavior(HitTestMode.None)
    }
    .width('100%').height('100%').layoutWeight(units).padding(this.symbols ? 0 : 3)
    .hitTestBehavior(HitTestMode.Block)
    .onClick(() => this.activate(code))
  }

  @Builder
  private voiceSpace() {
    Stack() {
      Text('空格').fontSize(ImeThemeV2.font(15, this.uiScale)).fontColor(ImeThemeV2.label)
        .accessibilityText('空格，按住说话')
        .width('100%').height('100%').textAlign(TextAlign.Center)
        .borderRadius(6).backgroundColor(ImeThemeV2.functionKey)
    }
    .layoutWeight(1).height('100%').padding(3)
    .gesture(GestureGroup(GestureMode.Exclusive,
      LongPressGesture({ duration: this.hold, repeat: false })
        .onAction(() => this.voicePhase('start'))
        .onActionEnd(() => {
          if (this.speaking) this.voicePhase('end')
        })
        .onActionCancel(() => {
          if (this.speaking) this.voicePhase('cancel')
        }),
      TapGesture().onAction(() => this.onSpace())
    ))
  }

  @Builder
  private tiles(chars: string) {
    ForEach(chars.split(''), (value: string) => {
      this.tile(value)
    }, (value: string) => value)
  }

  @Builder
  private numberPad() {
    Row() {
      Stack() {
        Column() {
          ForEach(['+', '-', '*', '/'], (op: string) => {
            this.tile(op)
          }, (op: string) => op)
        }.width('100%').height('100%')
      }.height('100%').layoutWeight(1)
      Column() {
        ForEach(['123', '456', '789'], (digits: string) => {
          Row() {
            this.tiles(digits)
          }.width('100%').layoutWeight(1)
        }, (digits: string) => digits)
      }.height('100%').layoutWeight(3)
      Column() {
        this.tiles('⌫@.')
      }.height('100%').layoutWeight(1)
    }.width('100%').layoutWeight(3)
    Row() {
      this.tile('符号')
      this.voiceSpace()
      this.tile('0')
      this.tile('返回')
      this.tile('enter')
    }.width('100%').layoutWeight(1)
  }

  @Builder
  private categoryTab(label: string, slot: number) {
    Stack() {
      Text(label).fontSize(ImeThemeV2.font(15, this.uiScale))
        .minFontSize('8vp').maxFontSize(ImeThemeV2.font(15, this.uiScale)).maxLines(1)
        .accessibilityText('符号分类：' + CATEGORIES[slot]).fontColor(ImeThemeV2.label)
        .textAlign(TextAlign.Center).width('100%').height('100%')
        .backgroundColor(this.categoryIndex === slot ? ImeThemeV2.selected : ImeThemeV2.functionKey)
        .borderRadius(6)
    }
    .height('100%').width(48)
    .onClick(() => {
      this.categoryIndex = slot
    })
  }

  @Builder
  private symbolRow(chars: string, startAt: number) {
    Row({ space: 3 }) {
      ForEach([0, 1, 2, 3, 4, 5, 6, 7, 8, 9], (slot: number) => {
        if (startAt + slot < chars.length) {
          this.tile(chars.charAt(startAt + slot))
        } else {
          Blank().height('100%').layoutWeight(1)
        }
      }, (slot: number) => slot.toString())
    }.width('100%').layoutWeight(1)
  }

  @Builder
  private symbolPad() {
    Column({ space: 3 }) {
      if (this.fullSymbols) {
        Scroll() {
          Row({ space: 3 }) {
            ForEach(CATEGORIES, (label: string, slot: number) => {
              this.categoryTab(label, slot)
            }, (label: string) => label)
          }.height('100%')
        }
        .scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        .width('100%').layoutWeight(0.7).clip(true)
        this.symbolRow(PAGES[this.categoryIndex], 0)
        this.symbolRow(PAGES[this.categoryIndex], 10)
        this.symbolRow(PAGES[this.categoryIndex], 20)
        Row({ space: 3 }) {
          this.tile('返回一级')
          this.tile('返回键盘')
          this.tile('⌫')
        }.width('100%').layoutWeight(1)
      } else {
        this.symbolRow(COMMON_SYMBOLS, 0)
        this.symbolRow(COMMON_SYMBOLS, 10)
        this.symbolRow(COMMON_SYMBOLS, 20)
        Row({ space: 3 }) {
          this.tile('返回')
          this.tile('更多')
          this.tile('⌫')
        }.width('100%').layoutWeight(1)
      }
    }.width('100%').height('100%').padding(3)
  }

  build() {
    Column() {
      if (this.symbols) {
        this.symbolPad()
      } else {
        this.numberPad()
      }
    }.width('100%').height('100%').backgroundColor(ImeThemeV2.surface).clip(true)
    .onAreaChange((_old: Area, area: Area) => {
      this.uiScale = ImeThemeV2.bodyScale(Number(area.width), Number(area.height))
    })
  }
}

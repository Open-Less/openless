const TABS: string[] = ['◷', '中', '英', '{}', '$¥', '+−', 'ǎ', 'あ']
const PAGES: string[] = [
  '_—;|%+-×÷=【】{}《》#$&·「」<>^*',
  '，。、；：？！…—·“”‘’（）【】《》「」『』﹏～﹗﹖',
  ",./;:?!'\"`~@#$%&*_-\\|()[]{}>",
  '（）【】《》「」『』﹙﹚﹛﹜〔〕〈〉〖〗[]{}<>«»',
  '¥$€£¢₩₽₹₫฿₱₺₴₦₲₡₵₭₮₸¤￥＄￡￠₿﷼₨',
  '+−×÷=≠≈≤≥±∞√∑∏∫∂∆π°‰½¼¾²³%∠∟',
  'āáǎàēéěèīíǐìōóǒòūúǔùǖǘǚǜüêâǹ',
  'あいうえおかきくけこさしすせそたちつてとなにぬねのんはひ'
]

@Component
export struct ImeNumSymV2 {
  @Prop symbols: boolean = false
  @Prop enterLabel: string = '回车'
  @State private categoryIndex: number = 0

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
      case '符号': this.onOpenPanel('symbols'); break
      case '123': this.onOpenPanel('numbers'); break
      case '返回':
      case '←': this.onOpenPanel('back'); break
      case 'enter': this.onEnter(); break
      case '⌫': this.onBackspace(); break
      default: this.onKey(code, true)
    }
  }

  private fillFor(code: string): string {
    if (code === '返回' || code === '←') return '#16865F'
    if (code === '⌫' || code === '123' || code === '符号' || code === 'enter') return '#D1D7DF'
    if (!this.symbols && '+-*/@.'.includes(code)) return '#D1D7DF'
    return '#FFFFFF'
  }

  @Builder
  private tile(code: string, units: number = 1) {
    Stack() {
      Text(code === 'enter' ? this.enterLabel : code)
        .fontSize(code.length > 1 ? 16 : 21)
        .fontColor(code === '返回' || code === '←' ? '#FFFFFF' : '#202631')
        .textAlign(TextAlign.Center).maxLines(1)
        .width('100%').height('100%')
        .borderRadius(6).backgroundColor(this.fillFor(code))
    }
    .width('100%').height('100%').layoutWeight(units).padding(2)
    .onClick(() => this.activate(code))
  }

  @Builder
  private voiceSpace() {
    Stack() {
      Text('空格').fontSize(16).fontColor('#202631')
        .width('100%').height('100%').textAlign(TextAlign.Center)
        .borderRadius(6).backgroundColor('#FFFFFF')
    }
    .layoutWeight(1).height('100%').padding(2)
    .gesture(GestureGroup(GestureMode.Exclusive,
      LongPressGesture({ duration: 350, repeat: false })
        .onAction(() => this.voicePhase('start'))
        .onActionEnd(() => this.voicePhase('end'))
        .onActionCancel(() => this.voicePhase('cancel')),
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
      Column() {
        this.tiles('+-*/')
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
  private categoryTab(icon: string, slot: number) {
    Stack() {
      Text(icon).fontSize(16).fontColor('#202631')
        .textAlign(TextAlign.Center).width('100%').height('100%')
        .backgroundColor(this.categoryIndex === slot ? '#A4E6C9' : '#D1D7DF')
        .borderRadius(6)
    }
    .height('100%').layoutWeight(1).padding(2)
    .onClick(() => {
      this.categoryIndex = slot
    })
  }

  @Builder
  private symbolRow(startAt: number) {
    Row() {
      if (startAt === 20) {
        this.tile('123', 1.5)
      }
      ForEach(PAGES[this.categoryIndex].slice(startAt, startAt + 10).split(''), (value: string) => {
        this.tile(value)
      }, (value: string) => value)
      if (startAt === 20) {
        this.tile('⌫', 1.5)
      }
    }.width('100%').layoutWeight(1)
  }

  @Builder
  private symbolPad() {
    this.symbolRow(0)
    this.symbolRow(10)
    this.symbolRow(20)
    Row() {
      this.tile('←', 1.35)
      ForEach(TABS, (icon: string, slot: number) => {
        this.categoryTab(icon, slot)
      }, (icon: string) => icon)
    }.width('100%').layoutWeight(1)
  }

  build() {
    Column() {
      if (this.symbols) {
        this.symbolPad()
      } else {
        this.numberPad()
      }
    }.width('100%').height('100%')
  }
}

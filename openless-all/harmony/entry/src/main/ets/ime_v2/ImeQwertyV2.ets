import { ImeThemeV2 } from './ImeThemeV2'

const ALPHA = 'QWERTYUIOPASDFGHJKLZXCVBNM'
const ALT = "1234567890~@#!%&*()'/-_:;?"

@Component
export struct ImeQwertyV2 {
  @Prop @Watch('resetShift') english: boolean = false
  @LocalStorageProp('secondaryPreview') preview: boolean = true
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('keyFontSize') keyFont: number = 22
  @LocalStorageProp('holdDelay') hold: number = 350
  @LocalStorageProp('swipeDistance') distance: number = 26
  @State private uiScale: number = 1
  @Prop composing: boolean = false
  @Prop numberRow: boolean = false
  @Prop split: boolean = false
  @Prop enterLabel: string = '回车'
  @State private shiftLevel: number = 0

  onKey: (value: string, literal: boolean) => void = () => {}
  onBackspace: () => void = () => {}
  onEnter: () => void = () => {}
  onSpace: () => void = () => {}
  onSwitchMode: () => void = () => {}
  onOpenPanel: (panel: string) => void = () => {}
  onVoice: (phase: string) => void = () => {}
  onModeAnchor: (x: number, w: number) => void = () => {}

  private speaking: boolean = false

  private voicePhase(phase: string): void {
    if (this.speaking === (phase === 'start')) return
    this.speaking = phase === 'start'
    this.onVoice(phase)
  }

  private resetShift(): void {
    this.shiftLevel = 0
  }

  private secondary(code: string): string {
    const index = ALPHA.indexOf(code)
    return index < 0 ? '' : ALT.charAt(index)
  }

  private showHint(code: string): boolean {
    return this.preview && !!this.secondary(code) && (!this.numberRow || ALPHA.indexOf(code) >= 10)
  }

  private fontSizeFor(code: string): string {
    if (code === 'shift' && !this.english && this.composing) return ImeThemeV2.font(14, this.uiScale)
    if (code === '⌫' || code === 'shift') return ImeThemeV2.font(20, this.uiScale)
    if (code === '123') return ImeThemeV2.font(13, this.uiScale)
    return ImeThemeV2.font(code.length === 1 ? this.keyFont * 0.86 : 15, this.uiScale)
  }

  private caption(code: string): string {
    if (code === 'shift') {
      if (!this.english && this.composing) return '分词'
      return this.shiftLevel === 2 ? '⇪' : '⇧'
    }
    if (code === 'enter') return this.enterLabel
    if (code === ',') return this.english ? ',' : '，'
    if (code === '.') return this.english ? '.' : '。'
    return this.english && !this.shiftLevel ? code.toLowerCase() : code
  }

  private tapCode(code: string): void {
    switch (code) {
      case 'shift':
        if (this.english) this.shiftLevel = (this.shiftLevel + 1) % 3
        else if (this.composing) this.onKey("'", false)
        else this.shiftLevel = this.shiftLevel === 2 ? 0 : 2
        return
      case 'lang':
        this.shiftLevel = 0
        this.onSwitchMode()
        return
      case '⌫': this.onBackspace(); return
      case 'enter': this.onEnter(); return
      case '空格': this.onSpace(); return
      case '符': this.onOpenPanel('symbols'); return
      case '模式': this.onOpenPanel('modes'); return
      case '123': this.onOpenPanel('numbers'); return
    }
    if (ALPHA.includes(code)) {
      const direct = this.english || this.shiftLevel === 2
      this.onKey(direct ? this.caption(code) : code.toLowerCase(), direct)
      if (this.shiftLevel === 1) this.shiftLevel = 0
    } else {
      this.onKey(this.caption(code), true)
    }
  }

  private alternate(code: string): void {
    if (code === 'lang') this.onOpenPanel('modes')
    else if (this.secondary(code)) this.onKey(this.secondary(code), true)
  }

  @Builder
  private cap(code: string, units: number = 1) {
    Stack() {
      Stack() {
        if (code === '空格') {
          Image($r('app.media.ime_microphone')).width(18 * this.uiScale).height(18 * this.uiScale)
            .fillColor(ImeThemeV2.secondary).accessibilityText('空格，按住说话')
        } else if (code === 'lang') {
          Row() {
            Text(this.english ? '英' : '中').fontSize(ImeThemeV2.font(13, this.uiScale))
              .fontColor(ImeThemeV2.label).fontWeight(FontWeight.Bold)
            Text(this.english ? '/中' : '/英').fontSize(ImeThemeV2.font(10, this.uiScale))
              .fontColor(ImeThemeV2.secondary)
          }
        } else if (code === 'shift') {
          Text(this.shiftLevel === 2 ? '⇪' : '⇧')
            .fontSize(ImeThemeV2.font(20, this.uiScale))
            .fontWeight(FontWeight.Medium)
            .fontColor(this.shiftLevel > 0 ? ImeThemeV2.accent : ImeThemeV2.label)
        } else {
          Text(this.caption(code))
            .fontSize(this.fontSizeFor(code)).minFontSize('8vp').maxFontSize(this.fontSizeFor(code))
            .fontColor(code === 'enter' ? ImeThemeV2.onAccent :
              (code === '⌫' || code === '123' ? ImeThemeV2.secondary : ImeThemeV2.label))
            .maxLines(1).offset({ y: this.showHint(code) ? 2 * this.uiScale : 0 })
        }
        if (this.showHint(code)) {
          Text(this.secondary(code))
            .fontSize(ImeThemeV2.font(9.3, this.uiScale)).fontColor(ImeThemeV2.hintSecondary)
            .width('100%').textAlign(TextAlign.End).padding({ right: 3 })
            .position({ x: 0, y: 1 })
        }
      }
      .width('100%').height('100%').borderRadius(ImeThemeV2.keyRadius)
      .backgroundColor(code === 'enter' ? ImeThemeV2.accent :
        (code === 'shift' && this.shiftLevel ? ImeThemeV2.selected :
          (code.length === 1 && code !== '⌫' && code !== '符') || code === '空格' ? ImeThemeV2.key : ImeThemeV2.functionKey))
    }
    .layoutWeight((code === 'shift' || code === '⌫') && !this.split ? 1.5 : units).height('100%').padding(3)
    .onAreaChange((_old: Area, area: Area) => {
      if (code === '模式' || code === 'lang') {
        this.onModeAnchor(Number(area.globalPosition.x), Number(area.width))
      }
    })
    .gesture(GestureGroup(GestureMode.Exclusive,
      PanGesture({ direction: PanDirection.Up, distance: this.distance })
        .onActionStart(() => {
          if (this.swipe || code === 'lang') this.alternate(code)
        }),
      LongPressGesture({ repeat: false, duration: this.hold })
        .onAction(() => {
          if (code === '空格') this.voicePhase('start')
          else this.alternate(code)
        })
        .onActionEnd(() => {
          if (code === '空格' && this.speaking) this.voicePhase('end')
        })
        .onActionCancel(() => {
          if (code === '空格' && this.speaking) this.voicePhase('cancel')
        }),
      TapGesture().onAction(() => this.tapCode(code))
    ))
  }

  @Builder
  private sequence(chars: string, keyPrefix: string = '') {
    ForEach(chars.split(''), (code: string) => {
      this.cap(code)
    }, (code: string) => `${keyPrefix}${code}`)
  }

  @Builder
  private pairRow(leftKeys: string, rightKeys: string) {
    Row() {
      this.sequence(leftKeys, 'left-')
      if (this.split) {
        Blank().width('14.2857%')
      }
      this.sequence(rightKeys, 'right-')
    }.width('100%').layoutWeight(1)
  }

  build() {
    Column() {
      if (this.numberRow) {
        this.pairRow('12345', '67890')
      }
      this.pairRow('QWERT', 'YUIOP')
      if (this.split) {
        this.pairRow('ASDFG', 'GHJKL')
      } else {
        Row() {
          this.sequence('ASDFGHJKL')
        }.width('90%').layoutWeight(1)
      }
      Row() {
        this.cap('shift')
        this.sequence('ZXCV')
        if (this.split) {
          Blank().width('14.2857%')
        }
        this.sequence('BNM')
        this.cap('⌫')
      }.width('100%').layoutWeight(1)
      Row() {
        if (this.split) {
          Row() {
            this.cap('符', 1.3)
            this.cap('lang', 1.1)
            this.cap('模式', 1.1)
            this.cap(',', 0.9)
            this.cap('空格', 3.5)
          }.layoutWeight(1).height('100%')
          Blank().width('14.2857%')
          Row() {
            this.cap('空格', 3.5)
            this.cap('.', 0.9)
            this.cap('123', 1.3)
            this.cap('enter', 1.8)
          }.layoutWeight(1).height('100%')
        } else {
          this.cap('符', 1.3)
          this.cap('lang', 1.1)
          this.cap('模式', 1.1)
          this.cap(',', 0.9)
          this.cap('空格', 3.5)
          this.cap('.', 0.9)
          this.cap('123', 1.3)
          this.cap('enter', 1.8)
        }
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%').backgroundColor(ImeThemeV2.surface)
    .onAreaChange((_old: Area, area: Area) => {
      this.uiScale = ImeThemeV2.bodyScale(Number(area.width), Number(area.height))
    })
  }
}

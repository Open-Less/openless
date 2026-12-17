import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session } from '../../inputmethod/InputSession'

@Component
export struct ImeKey {
  @Prop label: string = ''
  @Prop hint: string = ''
  @Prop preview: boolean = false
  @Prop edge: number = 0
  @Prop shiftState: number = -1
  @Prop language: boolean = false
  @Prop punctuation: boolean = false
  @State alternate: string = ''
  @Prop labelSize: number = 18
  @Prop weight: number = 1
  @Prop color: string = '#FCFDFD'
  @Prop hold: string = ''
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @State pressed: boolean = false
  tap: () => void = () => {}
  arbiter?: ImeTouchArbiter
  code: string = ''
  private pointer: number = -1
  private timer: number = -1

  private measure(area: Area): void {
    this.arbiter?.register(this.code, area, (active: boolean, secondary: boolean) => {
      this.pressed = active
      this.alternate = secondary ? this.hint : ''
    }, () => this.tap(), () => {
      if (this.hint && this.swipe) session.insertSymbol(this.hint)
      else this.tap()
    }, this.hold ? () => session.actorLiteral(this.hold) : undefined)
  }

  private cap(): ResourceColor {
    if (this.pressed) return this.color === '#1CC58E' ? '#149D72' : ImeTheme.action
    if (this.color === '#BEC1C6') return ImeTheme.functionKey
    return this.color === '#FCFDFD' ? ImeTheme.key : this.color
  }

  private ink(): ResourceColor {
    return this.pressed || this.color === '#1CC58E' ? '#FFFFFF' : ImeTheme.label
  }

  private secondaryInk(): ResourceColor {
    return this.pressed ? '#E4ECF7' : ImeTheme.secondary
  }
  private consumed: boolean = false
  private start: number = 0

  private finish(cancel: boolean): void {
    clearTimeout(this.timer)
    if (!this.pressed) return
    this.pointer = -1
    this.pressed = false
    if (this.consumed && this.hold === 'voice') {
      if (cancel) session.cancelVoiceHold()
      else session.releaseVoiceHold()
    } else if (!cancel && !this.consumed) this.tap()
  }

  aboutToDisappear(): void {
    if (this.arbiter) this.arbiter.unregister(this.code)
    else this.finish(true)
  }

  private touch(e: TouchEvent): void {
    if (this.arbiter) return
    e.stopPropagation()
    if (e.type === TouchType.Cancel) { this.finish(true); return }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.pointer)
    if (!point) return
    if (e.type === TouchType.Down) {
      if (this.pressed) return
      this.pointer = point.id
      this.start = point.windowY
      this.alternate = ''
      this.pressed = true
      this.consumed = false
      if (this.hold) {
        this.timer = setTimeout(() => {
          this.consumed = true
          if (this.hold === 'voice') session.startVoice(true)
          else session.actorLiteral(this.hold)
        }, this.hold === 'voice' ? 250 : 400)
      }
    } else if (e.type === TouchType.Move && this.pressed && this.hint && this.swipe && !this.consumed &&
      this.start - point.windowY > 16) {
      this.consumed = true
      clearTimeout(this.timer)
      this.alternate = this.hint
      session.insertSymbol(this.hint)
    } else if (e.type === TouchType.Up) this.finish(false)
  }

  @Builder face() {
    if (this.shiftState >= 0) {
      Column({ space: 2 }) {
        Polygon().width(22).height(20).points([[11, 1], [21, 11], [16, 11], [16, 19], [6, 19], [6, 11], [1, 11]])
          .stroke(this.shiftState ? '#1CC58E' : this.ink()).strokeWidth(1.7)
          .fill(this.shiftState ? '#1CC58E' : Color.Transparent)
        if (this.shiftState === 2) { Rect().width(13).height(2).fill('#1CC58E') }
      }
    } else if (this.language) {
      Text() {
        Span(this.label).fontWeight(FontWeight.Bold).fontColor(this.ink()).fontSize('15vp')
        Span(this.label === '中' ? '/英' : '/中').fontColor(this.secondaryInk()).fontSize('11vp')
      }.maxLines(1)
    } else if (this.label === '空格') {
      Polyline().width(30).height(10).points([[1, 2], [1, 8], [29, 8], [29, 2]]).stroke(this.secondaryInk()).strokeWidth(2).fill(Color.Transparent)
    } else if (this.punctuation) {
      // Center the ink rather than the font's full-width punctuation advance.
      Stack() {
        if (this.label === '。') {
          Row() {}.width(6).height(6).border({ color: this.ink(), width: 1.5, radius: 3 })
        } else if (this.label === '.') {
          Row() {}.width(4).height(4).borderRadius(2).backgroundColor(this.ink())
        } else {
          Polygon().width(6).height(8).points([[2, 1], [5, 1], [5, 4], [4, 6], [1, 8], [0, 7], [2, 4]]).fill(this.ink())
        }
      }.width(12).height(12).translate({ y: 1 })
    } else {
      Column() {
        if (this.hint && this.swipe) {
          Text(this.hint).fontSize('11vp').maxLines(1).minFontSize('8vp').maxFontSize('11vp').fontColor(this.secondaryInk()).height('35%')
        }
        Text(this.label).fontSize(`${this.labelSize}vp`).fontColor(this.ink()).maxLines(1)
          .minFontSize('10vp').maxFontSize(`${this.labelSize}vp`).layoutWeight(1)
      }.width('100%').height('100%')
    }
  }

  build() {
    Stack() {
      Stack() {
        this.face()
      }.width('100%').height('100%').borderRadius(5.5).backgroundColor(this.cap())
      .border({ width: 0.5, color: this.pressed ? '#55FFFFFF' : ImeTheme.stroke })
      .shadow({ radius: 1, color: this.pressed ? Color.Transparent : ImeTheme.shadow, offsetY: 1 })
      .translate({ y: this.pressed ? 1 : 0 })
      if (this.preview && this.pressed) {
        Text(this.alternate || this.label).fontSize('30vp').fontColor(ImeTheme.label).textAlign(TextAlign.Center)
          .maxLines(1).minFontSize('14vp').maxFontSize('30vp').width(54).height(50)
          .backgroundColor(ImeTheme.key).borderRadius(10).shadow({ radius: 7, color: '#45000000', offsetY: 2 })
          .position({ x: '50%', y: 0 }).translate({ x: -27 + this.edge * 13, y: -53 })
          .hitTestBehavior(HitTestMode.None)
      }
    }.height('100%').layoutWeight(this.weight).borderRadius(5.5).clip(false)
    .accessibilityText(this.language ? `${this.label}，切换语言` : this.label)
    .onAreaChange((previous: Area, current: Area) => this.measure(current))
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

@Component
export struct ImeBottomRow {
  @Link panel: string
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @Prop h: number = 44
  build() {
    Row({ space: 4 }) {
      ImeKey({ label: '符', color: '#BEC1C6', tap: () => { this.panel = '符号' } })
      ImeKey({ label: '123', labelSize: 15, color: '#BEC1C6', tap: () => { this.panel = '数字' } })
      ImeKey({ label: this.zh ? '，' : ',', punctuation: true, preview: true, tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: 14, weight: 2.8, hold: 'voice', tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', punctuation: true, preview: true, tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      ImeKey({ label: this.zh ? '中' : '英', language: true, weight: 1.1, color: '#BEC1C6', tap: () => session.toggleLanguage() })
      ImeKey({ label: this.enter, labelSize: 16, weight: 1.6, color: ['换行', '回车', 'return', 'enter', '↵'].includes(this.enter.toLowerCase()) ? '#BEC1C6' : '#1CC58E', tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

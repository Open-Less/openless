import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session } from '../../inputmethod/InputSession'

@Component
export struct ImeKey {
  @Prop label: string = ''
  @Prop legend: string = ''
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
  // Android numeric layers use a 1 dp shadow strip and a flatter cap; letters use 3 dp.
  @Prop depth: number = 3
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('keyPopup') popup: boolean = true
  @LocalStorageProp('secondaryPreview') showHint: boolean = true
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('inkActive') inkStroke: boolean = false
  @State pressed: boolean = false
  @State sliding: boolean = false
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
      if (this.hold && this.swipe) session.actorLiteral(this.hold)
      else if (this.hint && this.swipe) session.insertSymbol(this.hint)
      else this.tap()
    }, this.hold ? () => session.actorLiteral(this.hold) : undefined, this.preview && !!this.hint)
  }

  private function(): boolean {
    return this.color === '#BEC1C6'
  }

  // Mirror ImePalette: pressed function/enter caps flatten to the key colour,
  // every other cap sinks to the pressed colour.
  private cap(): ResourceColor {
    if (this.pressed) return this.function() || this.color === '#1CC58E' ? ImeTheme.key : ImeTheme.action
    if (this.function()) return ImeTheme.functionKey
    return this.color === '#FCFDFD' ? ImeTheme.key : this.color === '#1CC58E' ? ImeTheme.accent : this.color
  }

  private capShadow(): ResourceColor {
    if (this.pressed) return Color.Transparent
    return this.color === '#FCFDFD' ? ImeTheme.shadow : $r('app.color.ime_function_shadow')
  }

  /** Android paints the secondary glyph in the top-right corner, not above the letter. */
  private showSecondary(): boolean {
    if (!this.hint || !this.showHint) return false
    return this.swipe || !!this.hold
  }

  private hintText(): string {
    return this.hold || this.legend || this.hint
  }

  /** Android key popup: one large glyph, smaller for digits, smallest for words. */
  private popupSize(): string {
    const text = this.alternate || this.label
    if (text.length > 1) return '16vp'
    const code = text.charCodeAt(0)
    return code >= 48 && code <= 57 ? '24vp' : '27vp'
  }

  private ink(): ResourceColor {
    return this.color === '#1CC58E' ? '#FFFFFF' : ImeTheme.label
  }

  private secondaryInk(): ResourceColor {
    return ImeTheme.secondary
  }
  @State deleteSteps: number = -1
  private dragging: boolean = false
  private startX: number = 0
  private owner: number = -1
  private repeatDelete(): void {
    if (!this.pressed || this.owner !== session.bindingVersion()) { this.finish(true); return }
    this.consumed = true
    session.backspace(true)
    this.timer = setTimeout(() => this.repeatDelete(), 75)
  }
  private consumed: boolean = false
  private start: number = 0

  private finish(cancel: boolean): void {
    clearTimeout(this.timer)
    if (!this.pressed) return
    this.pointer = -1
    this.pressed = false
    if (this.label === '⌫') session.endDeletePress()
    if (this.deleteSteps >= 0) {
      if (!cancel && this.deleteSteps > 0 && this.live && this.owner === session.bindingVersion()) {
        session.actorDeleteGesture(this.deleteSteps, true, false)
      }
      this.deleteSteps = -1
      return
    }
    this.sliding = false
    if (this.dragging || this.owner !== session.bindingVersion()) return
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
      this.owner = session.bindingVersion()
      this.dragging = false
      this.startX = point.windowX
      this.start = point.windowY
      this.alternate = ''
      this.pressed = true
      this.consumed = false
      if (this.label === '⌫') {
        session.beginDeletePress()
        this.timer = setTimeout(() => this.repeatDelete(), this.delay)
      } else if (this.hold === 'voice') {
        this.timer = setTimeout(() => {
          if (this.owner !== session.bindingVersion()) { this.finish(true); return }
          this.consumed = true
          session.startVoice(true)
        }, this.delay)
      }
    } else if (e.type === TouchType.Move && this.pressed) {
      if (this.owner !== session.bindingVersion()) { this.finish(true); return }
      const dx = point.windowX - this.startX
      const dy = point.windowY - this.start
      if (this.label === '⌫' && !this.consumed && this.live &&
        (this.deleteSteps >= 0 || (dx <= -20 && -dx > Math.abs(dy) * 1.3))) {
        clearTimeout(this.timer)
        this.deleteSteps = dy > 48 || dx > -20 ? 0 : Math.min(128, Math.floor(-dx / 20))
        return
      }
      // A live overlay stroke owns the surface: the space row keeps its drag disabled.
      if (this.hold === 'voice' && !this.consumed && !this.inkStroke && Math.abs(dx) > 18 &&
        Math.abs(dx) > Math.abs(dy) * 1.2) {
        this.dragging = true
        this.consumed = true
        this.sliding = true
      }
      if (this.dragging) {
        const steps = Math.trunc(dx / 14)
        this.startX += steps * 14
        if (this.live) session.actorMoveCursor(steps)
        else for (let i = 0; i < Math.min(16, Math.abs(steps)); i++) session.moveCursor(steps < 0 ? 3 : 4)
      }
      if (Math.abs(dx) > 8 || Math.abs(dy) > 8) clearTimeout(this.timer)
    } else if (e.type === TouchType.Up) this.finish(false)
  }

  @Builder face() {
    if (this.deleteSteps >= 0) {
      Text(this.deleteSteps ? `删${this.deleteSteps}词` : '取消').fontColor(this.ink()).maxLines(1)
        .minFontSize('9vp').maxFontSize('14vp')
    } else if (this.shiftState >= 0) {
      Column({ space: 2 }) {
        Polygon().width(22).height(20).points([[11, 1], [21, 11], [16, 11], [16, 19], [6, 19], [6, 11], [1, 11]])
          .stroke(this.shiftState ? '#1CC58E' : this.ink()).strokeWidth(1.7)
          .fill(this.shiftState ? '#1CC58E' : Color.Transparent)
        if (this.shiftState === 2) { Rect().width(13).height(2).fill('#1CC58E') }
      }
    } else if (this.language) {
      Text() {
        Span(this.label).fontWeight(FontWeight.Bold).fontColor(this.ink()).fontSize('15vp')
        Span(this.label === '中' ? '/EN' : '/中').fontColor(this.secondaryInk()).fontSize('11vp')
      }.maxLines(1)
    } else if (this.label === '空格') {
      if (this.sliding) {
        Text('◀ 移动光标 ▶').fontSize('10vp').maxLines(1).fontColor(ImeTheme.accent)
      } else {
        SymbolGlyph($r('sys.symbol.mic')).fontSize('17vp').fontColor([this.secondaryInk()])
      }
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
      Stack({ alignContent: Alignment.TopEnd }) {
        Row() {
          Text(this.label).fontSize(`${this.labelSize}vp`).fontColor(this.ink()).maxLines(1).textAlign(TextAlign.Center)
            .minFontSize('9vp').maxFontSize(`${this.labelSize}vp`).width('100%')
            .translate({ y: this.showSecondary() ? 2.2 : 0 })
        }.width('100%').height('100%')
        if (this.showSecondary()) {
          Text(this.hintText()).fontSize('10vp').maxLines(1).minFontSize('8vp').maxFontSize('10vp')
            .fontColor(this.secondaryInk()).margin({ top: 2.5, right: 4.5 })
            .constraintSize({ maxWidth: '62%' })
        }
      }.width('100%').height('100%')
    }
  }

  build() {
    Stack() {
      // Cap plus a hard bottom strip (Android shadowHeight): the key reads as a
      // physical cap instead of a flat rectangle with a blurred drop shadow.
      Column() {
        Stack() {
          this.face()
        }.width('100%').layoutWeight(1).borderRadius(5.5).backgroundColor(this.cap())
        .border({ width: 0.5, color: this.pressed ? '#55FFFFFF' : ImeTheme.stroke })
        .translate({ y: this.pressed ? 1 : 0 })
        Row().width('100%').height(this.depth).borderRadius(5.5).backgroundColor(this.capShadow())
      }.width('100%').height('100%')
      if (this.preview && this.popup && this.pressed) {
        Text(this.alternate || this.label).fontSize(this.popupSize()).fontColor(this.alternate ? '#FFFFFF' : this.ink())
          .fontWeight(this.alternate ? FontWeight.Medium : FontWeight.Normal)
          .textAlign(TextAlign.Center).maxLines(1).minFontSize('12vp').maxFontSize(this.popupSize())
          .width(52).height(34)
          .backgroundColor(this.alternate ? ImeTheme.accent : ImeTheme.key)
          .borderRadius(this.alternate ? 11 : 12)
          .border({ width: 0.5, color: ImeTheme.separator })
          .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
          .position({ x: '50%', y: 0 }).translate({ x: -26 + this.edge * 14, y: -26 })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .height('100%').layoutWeight(this.weight).borderRadius(5.5).clip(false)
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
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, weight: 1.1, tap: () => session.toggleLanguage() })
      ImeKey({ label: this.enter, labelSize: 16, weight: 1.6, color: ['换行', '回车', 'return', 'enter', '↵'].includes(this.enter.toLowerCase()) ? '#BEC1C6' : '#1CC58E', tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

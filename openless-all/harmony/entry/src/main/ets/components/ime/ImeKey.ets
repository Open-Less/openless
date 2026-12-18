import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'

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
  @Prop labelSize: number = ImeMetrics.LETTER
  // HM-Fix-4: keyboard-height-driven glyph scale. 0 = legacy static sizes,
  // so T9/stroke call sites that pass no height are unchanged.
  @Prop glyphScale: number = 0
  @Prop weight: number = 1
  @Prop color: string = '#FCFDFD'
  @Prop hold: string = ''
  // The 中 / 英 cap opens the self-drawn mode float on a long press, and the
  // dedicated 键盘MODE cap opens it on a tap; both reuse ImeModeSwitcher.
  @Prop modeChoice: boolean = false
  @Prop modeTap: boolean = false
  @Prop currentKeyboard: string = '全键'
  chooseMode: (id: string) => void = () => {}
  onResizeKeyboard: () => void = () => {}
  @State modeOpen: boolean = false
  private openMode(): void {
    this.consumed = true
    this.modeOpen = true
  }
  private tapKey(): void {
    if (this.modeTap) { this.openMode(); return }
    this.tap()
  }
  // Kept for source compatibility with the numeric/stroke call sites; the cap
  // itself no longer paints this as a hard strip (see capShadowOptions).
  @Prop depth: number = ImeMetrics.DEPTH
  // Android insets numeric caps by 2 x 1.5 dp inside the untouched hit box.
  @Prop numeric: boolean = false
  // Only the letter layers paint a microphone on the space bar; T9, numeric and
  // stroke layers paint a plain space glyph (flat-bottomed shallow U trough)
  // instead of the "空格" word, so every layer shows an icon, never the word.
  // Every space cap, numeric page included, still long-presses for voice.
  @Prop micSpace: boolean = true
  // 回车/确认键: plain (non-green) cap with the enter arrow glyph, never the
  // word "返回". The green cap belongs to the return-to-main-keyboard key.
  @Prop enterGlyph: boolean = false
  // Stroke panel keys are flat, wider-radius caps (ImeActionButton), not keycaps.
  @Prop flat: boolean = false
  @Prop radius: number = ImeMetrics.RADIUS
  // The numeric layer's return-to-main-keyboard key carries the green accent
  // cap (HM-Fix-3); the enter key beside it stays a plain cap.
  @Prop numericEnter: boolean = false
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('keyPopup') popup: boolean = true
  @LocalStorageProp('secondaryPreview') showHint: boolean = true
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('inkActive') inkStroke: boolean = false
  @State pressed: boolean = false
  @State sliding: boolean = false
  @State keyWidth: number = 0
  tap: () => void = () => {}
  arbiter?: ImeTouchArbiter
  code: string = ''
  private pointer: number = -1
  private timer: number = -1

  private measure(area: Area): void {
    this.keyWidth = Number(area.width)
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
    if (this.pressed) return this.function() || this.color === '#1CC58E' || this.numericEnter ? ImeTheme.key : ImeTheme.action
    // An armed shift key reads as a normal key cap, not as a function key.
    if (this.shiftState > 0) return ImeTheme.key
    if (this.numericEnter) return ImeTheme.accent
    if (this.function()) return ImeTheme.functionKey
    return this.color === '#FCFDFD' ? ImeTheme.key : this.color === '#1CC58E' ? ImeTheme.accent : this.color
  }

  // Soft bottom elevation instead of a painted strip: a blurred shadow that
  // falls only below the cap. ArkUI has no shadow-colour-by-theme hook beyond
  // the colour resource itself, so the same $r resolves per base/dark.
  private capShadowOptions(): ShadowOptions {
    if (this.pressed || this.flat) return { radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 }
    const tint: ResourceColor = this.color === '#1CC58E' || this.numericEnter ? $r('app.color.ime_enter_shadow') :
      this.color === '#FCFDFD' ? ImeTheme.shadow : $r('app.color.ime_function_shadow')
    return { radius: this.numeric ? 1.5 : 3, type: ShadowType.COLOR, color: tint, offsetX: 0, offsetY: this.numeric ? 0.5 : 1 }
  }

  private capStroke(): ResourceColor {
    if (this.flat) return Color.Transparent
    if (this.pressed) return '#55FFFFFF'
    return this.function() ? $r('app.color.ime_function_stroke') : ImeTheme.stroke
  }

  private capRadius(): number { return this.radius }

  // Effective primary-glyph size: the call site's labelSize scaled by the
  // keyboard height. minFontSize in the faces below stays a hard floor.
  private glyphSize(): number {
    return this.glyphScale > 0 ? ImeMetrics.scaled(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : this.labelSize
  }
  private hintSize(): number {
    return this.glyphScale > 0 ? ImeMetrics.hintFor(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.HINT
  }
  private hintInset(): number {
    return this.glyphScale > 0 ? ImeMetrics.hintInset(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 4.5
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

  /** Android sizes the popup as keyWidth + 72 design units and leaves a gap above the cap. */
  private popupWidth(): number {
    return this.keyWidth > 0 ? Math.max(48, this.keyWidth + 24) : 52
  }

  /** Android inkOrigin: a CJK mark's ink sits left of its advance centre. */
  private punctuationInkX(): number {
    return this.label === '，' || this.label === '。' || this.label === '、' ? this.glyphSize() * 0.3 : 0
  }

  /** Android punctuationBaseline: the ink centre sits a touch below the cap centre. */
  private punctuationInkY(): number {
    return this.label === '，' || this.label === '。' || this.label === '、' ? this.glyphSize() * 0.14 : 0
  }

  @Builder modeFloat() {
    // The float pops upward from the bottom-row key it was invoked on and
    // scrolls vertically, so the lower sections (panel forms, resize row)
    // stay reachable instead of being clipped by the panel top.
    Scroll() {
      ImeModeSwitcher({
        currentKeyboard: this.currentKeyboard,
        onChooseMode: (id: string) => { this.modeOpen = false; this.chooseMode(id) },
        onClose: () => { this.modeOpen = false },
        onResize: () => { this.modeOpen = false; this.onResizeKeyboard() }
      })
    }.scrollable(ScrollDirection.Vertical).scrollBar(BarState.Off)
      .width('100%').constraintSize({ maxHeight: 320 })
  }

  private ink(): ResourceColor {
    return this.color === '#1CC58E' || this.numericEnter ? $r('app.color.ime_accent_foreground') : ImeTheme.label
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
    } else if (!cancel && !this.consumed) this.tapKey()
  }

  aboutToDisappear(): void {
    // A hold-to-talk space bar unmounts when the panel swaps to the voice page
    // and the finger is still down: detach the hold and stop only the local
    // timers. releaseVoiceHold() from the panel root touch finishes it; never
    // cancelVoiceHold() from here, or recording dies the moment it starts.
    if (this.hold === 'voice' && this.consumed) {
      session.detachVoiceHold()
      clearTimeout(this.timer)
      this.timer = -1
      this.pressed = false
      this.pointer = -1
      if (this.arbiter) this.arbiter.unregister(this.code)
      return
    }
    if (this.hold === 'voice') session.detachVoiceHold()
    if (this.arbiter) this.arbiter.unregister(this.code)
    else if (!this.pressed) { clearTimeout(this.timer); this.timer = -1 }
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
      } else if (this.modeChoice && this.language) {
        this.timer = setTimeout(() => {
          if (!this.pressed || this.owner !== session.bindingVersion()) return
          this.openMode()
        }, this.delay)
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
      // Sub-pixel jitter on a held space must not cancel the long-press.
      if (this.hold === 'voice' && !this.consumed) {
        if (Math.abs(dx) > 18 || Math.abs(dy) > 18) clearTimeout(this.timer)
      } else if (Math.abs(dx) > 8 || Math.abs(dy) > 8) clearTimeout(this.timer)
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
      // Android renders 中/英 (never "EN"): the target language is named in Chinese.
      Text() {
        Span(this.label === '中' ? '中' : '英').fontWeight(FontWeight.Medium).fontColor(this.ink()).fontSize(`${this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE}vp`)
        Span(this.label === '中' ? '/英' : '/中').fontColor(this.secondaryInk()).fontSize(`${this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE_SMALL, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE_SMALL}vp`)
      }.maxLines(1)
    } else if (this.label === '空格' && this.micSpace) {
      if (this.sliding) {
        Text('◀ 移动光标 ▶').fontSize('10vp').maxLines(1).fontColor(ImeTheme.accent)
      } else {
        SymbolGlyph($r('sys.symbol.mic')).fontSize(`${this.glyphScale > 0 ? ImeMetrics.scaled(20, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 20}vp`).fontColor([this.secondaryInk()])
      }
    } else if (this.label === '空格') {
      // Icon-drawn space bar: a long horizontal trough with a flat bottom and
      // short vertical ends (shallow U), centred in the cap. Never the word
      // "空格". The flat bottom is the bar's resting line (y=10 of 12).
      Path().width(64).height(12)
        .commands('M4 2 V7 A3 3 0 0 0 7 10 H57 A3 3 0 0 0 60 7 V2')
        .stroke(this.ink()).strokeWidth(1.8).strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
    } else if (this.enterGlyph) {
      // Standard enter arrow (↵), drawn, not text: down the right side, then
      // a leftward turn with an arrowhead pointing left at the foot.
      Path().width(26).height(20)
        .commands('M23 1 V10.5 A4.5 4.5 0 0 1 18.5 15 H3 M8.5 9.5 L3 15 L8.5 20.5')
        .stroke(this.ink()).strokeWidth(2).strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
    } else if (this.label === '⌫') {
      // ImeTypingPanel.drawBackspaceIcon: outline arrow with an X, never a font glyph.
      Path().width(26).height(18)
        .commands('M7.5 0 L26 0 L26 18 L7.5 18 L0 9 Z M13.5 6 L19.5 12 M19.5 6 L13.5 12')
        .stroke(this.ink()).strokeWidth(1.8).fill(Color.Transparent)
    } else if (this.punctuation) {
      // Real font ink, never a drawn glyph: the English cap shows the font's own
      // ',' and '.' (ImeKeyGeometry.drawPunctuation only special-cases ，and 。).
      // CJK marks keep their ink centred inside a full-width advance, which the
      // font paints in the lower-left corner, so they alone get an optical nudge.
      Row() {
        Text(this.label).fontSize(`${this.glyphSize()}vp`).fontColor(this.ink()).maxLines(1)
          .textAlign(TextAlign.Center)
          .translate({ x: this.punctuationInkX(), y: this.punctuationInkY() })
      }.width('100%').height('100%').justifyContent(FlexAlign.Center)
    } else {
      Stack({ alignContent: Alignment.Center }) {
        Row() {
          // Fixed line box (labelSize * 1.2) centred in the cap: narrow
          // ASCII marks (;, :, ?, *, ...) and full-width CJK share one
          // baseline rule, so the top-row ×/÷ and the ; : ? row sit on
          // the cap centre instead of floating by font metrics, and a
          // 中/英 flip cannot shift them.
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontColor(this.ink()).maxLines(1).textAlign(TextAlign.Center)
            .lineHeight(this.glyphSize() * 1.2)
            .minFontSize(this.glyphScale > 0 ? `${Math.max(9, this.glyphSize() * 0.55)}vp` : '9vp').maxFontSize(`${this.glyphSize()}vp`).width('100%')
            .translate({ y: this.showSecondary() ? 2.2 : 0 })
        }.width('100%').height('100%')
        if (this.showSecondary()) {
          // HM-Fix-4: the swipe-up hint sits visibly inside the corner
          // (inset scaled with the keyboard, well clear of the radius)
          // and is sized off the primary glyph, not a fixed 10 vp that
          // vanished at small keyboard heights.
          Text(this.hintText()).fontSize(`${this.hintSize()}vp`).maxLines(1)
            .minFontSize(`${Math.max(8, this.hintSize() * 0.8)}vp`).maxFontSize(`${this.hintSize()}vp`)
            .fontColor(this.secondaryInk())
            .position({ x: '100%', y: 0 })
            .translate({ x: '-100%', y: this.hintInset() })
            .margin({ right: this.hintInset() })
            .constraintSize({ maxWidth: '62%' })
        }
      }.width('100%').height('100%')
    }
  }

  build() {
    Stack() {
      // Soft micro-3D cap: one rounded cap with a blurred bottom shadow only.
      // Pressing sinks the cap 1vp and drops the shadow, so it reads as travel
      // rather than as a separate bar glued under the glyph.
      Stack() {
        this.face()
      }.width('100%').height('100%').borderRadius(this.capRadius()).backgroundColor(this.cap())
      .border({ width: this.flat ? 0 : 0.5, color: this.capStroke() })
      .shadow(this.capShadowOptions())
      .translate({ y: this.pressed && !this.flat ? 1 : 0 })
      .padding(this.numeric ? { left: 2, right: 2, top: 1.5, bottom: 1.5 } : { left: 0, right: 0, top: 0, bottom: 0 })
      if (this.preview && this.popup && this.pressed) {
        Text(this.alternate || this.label).fontSize(this.popupSize())
          .fontColor(this.alternate ? $r('app.color.ime_popup_accent_foreground') : this.ink())
          .fontWeight(this.alternate ? FontWeight.Medium : FontWeight.Normal)
          .textAlign(TextAlign.Center).maxLines(1).minFontSize('12vp').maxFontSize(this.popupSize())
          .width(this.popupWidth()).height(32)
          .backgroundColor(this.alternate ? ImeTheme.accent : $r('app.color.ime_key_popup_background'))
          .borderRadius(this.alternate ? 11 : 5)
          .border({ width: 0.5, color: ImeTheme.separator })
          .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
          .position({ x: '50%', y: 0 })
          .translate({ x: -this.popupWidth() / 2 + this.edge * 14, y: -45 })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .height('100%').layoutWeight(this.weight).borderRadius(this.radius).clip(false)
    .bindPopup(this.modeOpen, {
      builder: this.modeFloat(),
      // Upward pop only: the float always opens above its bottom-row anchor
      // (Placement.Top), never sideways off the key.
      placement: Placement.Top,
      enableArrow: false,
      autoCancel: true,
      width: 212,
      radius: 14,
      popupColor: ImeTheme.elevated,
      shadow: { radius: 14, offsetY: 4, color: '#33000000' },
      onStateChange: (event: PopupStateChangeParam) => { this.modeOpen = event.isVisible }
    })
    .accessibilityText(this.enterGlyph ? '回车' : this.modeTap ? '键盘模式，长按或点击切换键盘模式' : this.language ?
      (this.modeChoice ? `${this.label}，切换语言，长按切换键盘` : `${this.label}，切换语言`) : this.label)
    .onAreaChange((previous: Area, current: Area) => this.measure(current))
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

@Component
export struct ImeBottomRow {
  @Link panel: string
  @Link keyboard: string
  onResizeKeyboard: () => void = () => {}
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @Prop h: number = 44
  // HM-Fix-4: bottom-row glyphs scale with the keyboard height too.
  private keyScale(): number { return ImeMetrics.scaleFor(this.h) }

  private applyMode(id: string): void {
    const outcome = switchKeyboardMode(id, this.live, this.actorEnabled, this.zh)
    if (outcome.notice) {
      reportModeNotice(outcome.notice)
      this.panel = '键盘'
      return
    }
    this.keyboard = outcome.keyboard
    this.panel = ''
  }

  build() {
    // 小艺 bottom line: 符号 → 中/英 → 键盘MODE on the left of the space bar,
    // then 123 sits immediately left of 回车 on the right. Symbols stay full
    // words (never abbreviated 符) so left and right keep the same cap scale.
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      // The target language is named in Chinese (Android ImeKeyLabels): 中/英,
      // on the same grey function cap as 符号/键盘/123 (never the white letter cap).
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1.1, glyphScale: this.keyScale(), modeChoice: true,
        currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), onResizeKeyboard: () => this.onResizeKeyboard(),
        tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, glyphScale: this.keyScale(), modeTap: true,
        currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), onResizeKeyboard: () => this.onResizeKeyboard(),
        tap: () => { this.panel = '' } })
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, glyphScale: this.keyScale(),
        tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8, glyphScale: this.keyScale(), hold: 'voice',
        tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, glyphScale: this.keyScale(),
        tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      // Plain (non-green) enter cap carrying the drawn arrow glyph, never a
      // word — in particular never "返回"; green belongs to return keys
      // (HM-Fix-3). The host enterLabel only drives accessibility text now.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.6, glyphScale: this.keyScale(), enterGlyph: true,
        tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

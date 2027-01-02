import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'
import { ImeToolIcon } from './ImeToolIcon'
import { display, ComponentContent } from '@kit.ArkUI'

// HM-W2: one explicit family for every key glyph so the whole keyboard renders
// in HarmonyOS Sans regardless of the system default or a sheet's inherited font.
const IME_FONT: string = 'HarmonyOS Sans'

// HM-X2: drawn glyph bases. Commands are authored in a fixed vp grid and
// scaled into the requested render box, so the icon really grows/shrinks
// with the keyboard height (setting only Path width/height never scales
// the command coordinates).
const SPACE_PATH_BOX_W: number = 82
const SPACE_PATH_BOX_H: number = 26
const SPACE_PATH_COMMANDS: string = 'M6 6 V14 A6 6 0 0 0 12 20 H70 A6 6 0 0 0 76 14 V6'

function punctuationSwipe(dx: number, up: number, distance: number): boolean {
  return distance > 0 && up >= distance && up > Math.abs(dx) * 1.4
}

function pathNumber(value: number): string {
  const rounded: number = Math.round(value * 100) / 100
  return String(rounded === 0 ? 0 : rounded)
}

/** Uniformly scale an absolute M/L/H/V/A/Z path (the only commands used by the drawn IME glyphs). */
function scalePathCommands(commands: string, scale: number): string {
  if (!(scale > 0) || Math.abs(scale - 1) < 0.001) return commands
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  let index: number = 0
  while (index < tokens.length) {
    const cmd: string = tokens[index]
    index++
    out.push(cmd)
    const upper: string = cmd.toUpperCase()
    if (upper === 'Z') continue
    if (upper === 'A') {
      while (index + 6 < tokens.length && !/^[A-Za-z]$/.test(tokens[index])) {
        const rx: number = Number(tokens[index]) * scale
        const ry: number = Number(tokens[index + 1]) * scale
        const x: number = Number(tokens[index + 5]) * scale
        const y: number = Number(tokens[index + 6]) * scale
        out.push(`${pathNumber(rx)} ${pathNumber(ry)} ${tokens[index + 2]} ${tokens[index + 3]} ${tokens[index + 4]} ${pathNumber(x)} ${pathNumber(y)}`)
        index += 7
      }
    } else if (upper === 'H' || upper === 'V') {
      while (index < tokens.length && !/^[A-Za-z]$/.test(tokens[index])) {
        out.push(pathNumber(Number(tokens[index]) * scale))
        index++
      }
    } else {
      while (index + 1 < tokens.length && !/^[A-Za-z]$/.test(tokens[index])) {
        out.push(`${pathNumber(Number(tokens[index]) * scale)} ${pathNumber(Number(tokens[index + 1]) * scale)}`)
        index += 2
      }
    }
  }
  return out.join(' ')
}

/**
 * HM-V3: params for the mode float rendered on the window-level overlay
 * (UIContext.getOverlayManager). Hosting the float inside the bottom-row key
 * put it below the row/column ancestors' hit boxes, so taps anywhere else on
 * the keyboard never reached the full-window backdrop. An overlay node sits
 * above the whole page, is sized 100%x100% of the IME window and catches
 * every outside tap.
 */
class ModeFloatOverlayArgs {
  currentKeyboard: string = '全键'
  cardWidth: number = 244
  cardHeight: number = 240
  cardX: number = 8
  cardY: number = 8
  onChoose: (id: string) => void = (id: string) => {}
  onClose: () => void = () => {}
  onResize: () => void = () => {}
}

@Builder
function modeFloatOverlay(args: ModeFloatOverlayArgs) {
  Stack({ alignContent: Alignment.TopStart }) {
    // Transparent full-window scrim: hides the float on the Down of any tap
    // outside the card (before any key behind can react).
    Column()
      .width('100%').height('100%')
      .backgroundColor(Color.Transparent)
      .shadow({ radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((e: TouchEvent) => {
        e.stopPropagation()
        if (e.type === TouchType.Down) args.onClose()
        else if (e.type === TouchType.Up || e.type === TouchType.Cancel) { e.stopPropagation(); args.onClose() }
      })
    ImeModeSwitcher({
      currentKeyboard: args.currentKeyboard,
      onChooseMode: (id: string) => args.onChoose(id),
      onClose: () => args.onClose(),
      onResize: () => args.onResize()
    })
      .width(args.cardWidth).height(args.cardHeight)
      .backgroundColor(ImeTheme.elevated)
      .borderRadius(10)
      .border({ width: 0.5, color: ImeTheme.separator })
      // 小艺模式浮层阴影极淡：只有一层很轻的投影，避免厚重黑边。
      .shadow({ radius: 6, color: '#14000000', offsetX: 0, offsetY: 1 })
      .hitTestBehavior(HitTestMode.Default)
      .position({ x: args.cardX, y: args.cardY })
  }
  .width('100%').height('100%')
  .hitTestBehavior(HitTestMode.Default)
}

// Split caps receive separate Down events even though the touch list is shared.
const activeHoldCancels = new Set<() => void>()

@Component
export struct ImeKey {
  @Prop label: string = ''
  @Prop legend: string = ''
  @Prop hint: string = ''
  // An independent number row hides duplicate digits in both the legend and
  // the hold menu. Swipe-up still uses the original hint.
  @Prop hideHint: boolean = false
  // HM-V3: enable Android-style long-press choice strip ([UPPER, secondary, lower]).
  @Prop slideChoices: boolean = false
  @Prop preview: boolean = false
  @Prop suppressTapPreview: boolean = false
  @Prop previewLetter: string = ''
  @Prop edge: number = 0
  @Prop shiftState: number = -1
  @Prop language: boolean = false
  @Prop punctuation: boolean = false
  onAlternateMark?: (mark: string) => void
  @State alternate: string = ''
  @State choiceOpen: boolean = false
  @State choiceItems: string[] = []
  @State choiceSelect: number = -1
  @Prop labelSize: number = ImeMetrics.LETTER
  // HM-Fix-4: keyboard-height-driven glyph scale. 0 = legacy static sizes,
  // so T9/stroke call sites that pass no height are unchanged.
  @Prop glyphScale: number = 0
  @Prop weight: number = 1
  @Prop color: string = '#FCFDFD'
  @Prop hold: string = ''
  // HM-R5: the 中 / 英 cap is tap-only (short press toggles language); the
  // long-press mode float on the language cap is gone — the dedicated
  // 键盘MODE cap (modeTap) is the sole opener of ImeModeSwitcher. The
  // modeChoice prop is kept for source compatibility but no longer arms
  // any long-press timer.
  @Prop modeChoice: boolean = false
  @Prop modeTap: boolean = false
  // Tablet full-width bottom row only: reuse the toolbar kaomoji glyph
  // (ImeToolIcon -> imeToolGlyph('kaomoji')) instead of painted text.
  @Prop emojiGlyph: boolean = false
  @Prop currentKeyboard: string = '全键'
  chooseMode: (id: string) => void = () => {}
  onChoice: (value: string) => void = (value: string) => {}
  onResizeKeyboard: () => void = () => {}
  @State modeOpen: boolean = false
  @LocalStorageProp('keyboardResetRevision') @Watch('resetModeFloat') keyboardResetRevision: number = 0
  private resetModeFloat(): void {
    // Hiding a retained window does not run aboutToDisappear. Retire both
    // the window overlay and the inline fallback, without guarding a new tap.
    if (!this.modeTap) return
    this.modeOpen = false
    imeStorage.setOrCreate('modeFloatOpen', false)
    this.modeGuardUntil = 0
    this.hideModeOverlay()
  }
  // HM-V3: window-level mode float (OverlayManager). overlayFailed falls back
  // to the in-key layer only if the overlay manager is unavailable.
  @State overlayFailed: boolean = false
  private overlayContent: ComponentContent<ModeFloatOverlayArgs> | undefined = undefined
  // Outside-tap close guard: the backdrop closes the float on Down, but the
  // same gesture still bubbles to this key's root onTouch and its Up would
  // reopen it via tapKey(). While Date.now() < modeGuardUntil, tapKey()
  // ignores the mode tap. capPressed marks presses that started on the cap
  // face itself (vs. bubbling up from inside the float card).
  private modeGuardUntil: number = 0
  private capPressed: boolean = false
  // HM-S1: a gesture that started while the mode float was open belongs to
  // the float (card row or outside-tap backdrop). The root cap onTouch is
  // bubbled the same Down/Up; mark the whole gesture ignored so it can never
  // press the cap behind the float, re-open it, or toggle it shut.
  private ignoreGesture: boolean = false
  // HM-Q1 self-drawn mode float: window Y of this cap's top edge and its
  // centre X, captured on layout. The float is positioned absolutely from
  // them, so it always opens upward and never relies on bindPopup
  // placement (which the system flips to Right when the space above the
  // bottom-row anchor is too small -- exactly why it used to bulge right).
  @State anchorTop: number = 0
  @State anchorLeft: number = 0
  @State anchorWidth: number = 0
  private anchorHeight: number = 44
  private openMode(): void {
    this.consumed = true
    this.modeOpen = true
    imeStorage.setOrCreate('modeFloatOpen', true)
    this.showModeOverlay()
  }
  private closeFloat(): void {
    this.modeOpen = false
    imeStorage.setOrCreate('modeFloatOpen', false)
    this.hideModeOverlay()
    // Swallow the remainder of the dismissing gesture if its Down/Up still
    // bubbles to this key's root onTouch.
    this.modeGuardUntil = Date.now() + 400
  }
  private modeOverlayArgs(): ModeFloatOverlayArgs {
    const args = new ModeFloatOverlayArgs()
    args.currentKeyboard = this.currentKeyboard
    args.cardWidth = this.modeFloatWidth()
    args.cardHeight = this.modeCardHeight()
    args.cardX = this.modeFloatX()
    args.cardY = this.modeCardY(args.cardHeight)
    args.onChoose = (id: string) => { this.closeFloat(); this.chooseMode(id) }
    args.onClose = () => { this.closeFloat() }
    args.onResize = () => { this.closeFloat(); this.onResizeKeyboard() }
    return args
  }
  // HM-V3: attach the float to the window overlay root, above the whole page
  // (including the toolbar/header), so the transparent scrim really receives
  // every outside tap and dismisses immediately.
  private showModeOverlay(): void {
    try {
      if (!this.overlayContent) {
        const content = new ComponentContent<ModeFloatOverlayArgs>(this.getUIContext(),
          wrapBuilder(modeFloatOverlay), this.modeOverlayArgs())
        this.overlayContent = content
        this.getUIContext().getOverlayManager().addComponentContent(content)
      } else {
        const content = this.overlayContent
        content.update(this.modeOverlayArgs())
      }
      this.overlayFailed = false
    } catch (_) {
      this.hideModeOverlay()
      this.overlayFailed = true
    }
  }
  private hideModeOverlay(): void {
    const content = this.overlayContent
    this.overlayContent = undefined
    if (!content) return
    try { this.getUIContext().getOverlayManager().removeComponentContent(content) } catch (_) {}
  }
  private tapKey(): void {
    if (this.modeTap) {
      // Just closed by an outside tap on the backdrop (its Down already
      // fired): swallow this bubbled Up instead of reopening the float.
      if (Date.now() < this.modeGuardUntil) return
      if (this.modeOpen) {
        // A press that started on the cap face toggles the float shut;
        // a press bubbling up from inside the card is the card's own
        // click (choose/close) and must not toggle anything here.
        if (this.capPressed) this.closeFloat()
        return
      }
      this.openMode(); return
    }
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
  @Prop symbolSpace: boolean = false
  @Prop splitSpace: boolean = false
  @Prop spaceLayout: string = 'standard'

  private micSlotWidth(): number {
    if (this.symbolSpace && this.keyWidth > 0) return this.keyWidth * 0.143
    if (this.spaceLayout === 't9' && this.keyWidth > 0) return this.keyWidth * 0.27
    if (this.numeric && this.keyWidth > 0) return this.keyWidth * 0.35
    if (this.keyWidth <= 0) return 28
    if (this.splitSpace) return this.keyWidth * 0.85
    if (this.spaceLayout === 'floating') return this.keyWidth * 0.45
    if (this.spaceLayout === 'onehand') return this.keyWidth * 0.74
    return Math.min(42, this.keyWidth * 0.55)
  }
  // 回车/确认键: plain (non-green) cap with the enter arrow glyph, never the
  // word "返回". The green cap belongs to the return-to-main-keyboard key.
  @Prop enterGlyph: boolean = false
  @LocalStorageProp('enterLabel') actionLabel: string = '换行'
  // Stroke panel keys are flat, wider-radius caps (ImeActionButton), not keycaps.
  @Prop flat: boolean = false
  @Prop radius: number = ImeMetrics.RADIUS
  // The numeric layer's return-to-main-keyboard key carries the green accent
  // cap (HM-Fix-3); the enter key beside it stays a plain cap.
  @Prop numericEnter: boolean = false
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') swipeDistance: number = 26
  @LocalStorageProp('keyFontSize') preferredFont: number = 22
  @LocalStorageProp('keyPopup') popup: boolean = true
  @LocalStorageProp('secondaryPreview') showHint: boolean = true
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('voiceHoldDelay') voiceDelay: number = 250
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('inkActive') inkStroke: boolean = false
  @State pressed: boolean = false
  @State sliding: boolean = false
  @State keyWidth: number = 0
  tap: () => void = () => {}
  arbiter?: ImeTouchArbiter
  code: string = ''
  // HM-X2: unique arbiter registration id. Split thumb layouts duplicate G
  // and V on both halves; both keep semantic code 'g' / 'v' while their
  // registration ids stay distinct so neither overwrites the other.
  @Prop keyId: string = ''
  private pointer: number = -1
  private timer: number = -1
  private choiceStartX: number = 0
  private choiceStartY: number = 0

  private measure(area: Area): void {
    const h: number = Number(area.height)
    const width: number = Number(area.width)
    if (!this.arbiter && this.pressed && (this.hold === 'voice' || this.label === '⌫') &&
      (this.keyWidth !== width || this.holdHeight !== h)) {
      this.finish(true)
    }
    // The overlay's fallback height is not a measured touch target.
    this.holdHeight = Number.isFinite(h) && h > 0 ? h : 0
    this.keyWidth = width
    // HM-V3: Area widths and globalPosition are already vp (same coordinate
    // system ImeTouchArbiter uses for hit testing). Dividing by density made
    // the anchor 3x too small on real devices, shifting the float/backdrop
    // off the window and breaking its hit region.
    const top: number = Number(area.globalPosition.y)
    const left: number = Number(area.globalPosition.x)
    const reposition = this.modeOpen && !!this.overlayContent && Number.isFinite(top) && Number.isFinite(left) &&
      Number.isFinite(width) && width > 0 && (top !== this.anchorTop || left !== this.anchorLeft || width !== this.anchorWidth)
    if (Number.isFinite(top)) this.anchorTop = top
    if (Number.isFinite(left)) this.anchorLeft = left
    if (Number.isFinite(width)) this.anchorWidth = width
    if (Number.isFinite(h) && h > 0) this.anchorHeight = h
    if (reposition) this.showModeOverlay()
    this.arbiter?.register(this.code, area, (active: boolean, secondary: boolean) => {
      this.pressed = active
      this.alternate = secondary ? this.hint : ''
    }, () => {
      if (!this.consumeChoice()) this.tap()
    }, () => {
      if (this.consumeChoice()) return
      if (this.hold && this.swipe) session.actorLiteral(this.hold)
      else if (this.slideChoices && this.swipe && this.hint === '@') this.onChoice(this.hint)
      else if (this.hint && this.swipe) session.insertSymbol(this.hint)
      else this.tap()
    }, this.hold ? () => session.actorLiteral(this.hold) : undefined, this.preview && !!this.hint,
      this.slideChoices ? (phase: string, x: number, y: number) => this.trackChoice(phase, x, y) : undefined,
      this.keyId)
  }

  /** Registration id used for arbiter unregister. */
  private regId(): string { return this.keyId ? this.keyId : this.code }

  private function(): boolean {
    return this.color === '#BEC1C6'
  }

  private cap(): ResourceColor {
    if (this.pressed) {
      if (this.color === '#1CC58E' || this.numericEnter) return ImeTheme.enterPressed
      return this.function() && this.shiftState <= 0 ? ImeTheme.key : ImeTheme.action
    }
    // An armed shift key reads as a normal key cap, not as a function key.
    if (this.shiftState > 0) return ImeTheme.key
    if (this.numericEnter) return ImeTheme.accent
    if (this.function()) return ImeTheme.functionKey
    return this.color === '#FCFDFD' ? ImeTheme.key : this.color === '#1CC58E' ? ImeTheme.accent : this.color
  }

  // A narrow lower edge, not an all-around glow. Pressed and flat keys
  // stay shadowless; only the painted cap moves, never its hit target.
  private capShadowOptions(): ShadowOptions {
    if (this.pressed || this.flat) return { radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 }
    const tint: ResourceColor = this.color === '#1CC58E' || this.numericEnter ? $r('app.color.ime_enter_shadow') :
      this.color === '#FCFDFD' ? ImeTheme.shadow : $r('app.color.ime_function_shadow')
    return { radius: this.numeric ? 0.8 : 0.35, type: ShadowType.COLOR, color: tint, offsetX: 0, offsetY: this.numeric ? 0.3 : 0.9 }
  }

  private capStroke(): ResourceColor {
    if (this.flat) return Color.Transparent
    if (this.pressed) return ImeTheme.stroke
    return this.function() ? $r('app.color.ime_function_stroke') : ImeTheme.stroke
  }

  private capRadius(): number {
    return this.radius === ImeMetrics.RADIUS && this.glyphScale >= 1.2 ? 8 : Math.max(4, this.radius)
  }

  // Effective primary-glyph size: the call site's labelSize scaled by the
  // keyboard height. minFontSize in the faces below stays a hard floor.
  // Limit the ink, not the touch area, on tall tablet keyboards.
  private commandSize(): number {
    const scale: number = this.glyphScale > 0 ? this.glyphScale : 1
    // 小艺手写/上滑图里命令图标（回车/删除/麦克风）明显比字形大一圈，
    // 而模式浮层里的键盘图标又偏大；这里命令字形统一到 21 外框，
    // 避免删除键图标喧宾夺主。
    return Math.max(18, Math.min(24, Math.round(21 * scale)))
  }
  private glyphSize(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.scaled(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : this.labelSize
    // Roomy tablet caps can carry larger primary ink without scaling secondary hints.
    const ratio = this.code ? this.preferredFont / 22 : 1
    const factor = this.compactHint() && this.showSecondary() ? Math.min(1.05, ratio) : ratio
    let primary: number = 0.9
    if (this.keyWidth >= 56 && this.glyphScale >= 0.85 && !this.numeric) {
      if (this.punctuation || this.label === '符号' || this.label === '123' || this.enterGlyph) primary = 1.08
      else if (/^[a-z]$/.test(this.code) && !this.legend) primary = 1.02
      else if (/^[0-9]$/.test(this.code)) primary = 0.9
      else if ((this.code.length === 1 && !this.legend) || this.labelSize === ImeMetrics.DIGIT_ROW) primary = 1.18
    }
    return Math.round(base * primary * factor * 10) / 10
  }
  private compactHint(): boolean {
    return !!this.code && !this.legend && ((this.glyphScale > 0 && this.glyphScale < 0.85) ||
      (this.keyWidth > 0 && this.keyWidth < 34))
  }
  private hintSize(): number {
    if (this.compactHint()) return 10
    if (this.code.startsWith('t9-')) return 10.5
    return this.glyphScale > 0 ? ImeMetrics.hintFor(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.HINT
  }
  private hintInset(): number {
    return this.glyphScale > 0 ? ImeMetrics.hintInset(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 4.5
  }
  // HM-X2: space trough width follows the measured cap so a narrow split
  // space key never clips while a full-width key shows a substantial trough.
  private spaceTroughWidth(): number {
    if (!(this.keyWidth > 0)) return SPACE_PATH_BOX_W
    return Math.max(42, Math.min(88, this.keyWidth * 0.84))
  }
  private spaceTroughScale(): number {
    return this.spaceTroughWidth() / SPACE_PATH_BOX_W
  }
  private spaceTroughHeight(): number {
    return SPACE_PATH_BOX_H * this.spaceTroughScale()
  }

  /** Android paints the secondary glyph in the top-right corner, not above the letter. */
  private secondaryText(): string {
    return this.hold || this.legend || (this.hideHint ? '' : this.hint)
  }

  private showSecondary(): boolean {
    if (!this.secondaryText() || !this.showHint) return false
    return this.swipe || !!this.hold
  }

  private hintText(): string {
    return this.secondaryText()
  }

  /** Android key popup: one large glyph, smaller for digits, smallest for words. */
  private popupSize(): string {
    if (this.alternate && this.alternate.length === 1) return '30vp'
    if (!this.alternate && this.previewLetter) return '34vp'
    const text = this.alternate || this.label
    if (text.length > 1) return '15vp'
    const code = text.charCodeAt(0)
    return code >= 48 && code <= 57 ? '22vp' : '25vp'
  }

  /** Android sizes the popup as keyWidth + 72 design units and leaves a gap above the cap. */
  private popupWidth(): number {
    if (this.alternate) return Math.min(60, Math.max(46, this.keyWidth * 1.5), Math.max(0, this.windowSize()[0] - 8))
    if (this.previewLetter) return Math.min(62, Math.max(0, this.windowSize()[0] - 8))
    return this.keyWidth > 0 ? Math.max(48, this.keyWidth + 24) : 52
  }

  private popupShiftX(): number {
    const half = this.popupWidth() / 2
    if (this.anchorWidth <= 0) return -half + this.edge * 14
    const centre = this.anchorLeft + this.anchorWidth / 2
    return Math.max(4, Math.min(centre - half, this.windowSize()[0] - 4 - 2 * half)) - centre
  }

  private popupRise(): number {
    return Math.min(this.alternate ? 62 : (this.previewLetter ? 57 : 45), Math.max(0, this.anchorTop - 4))
  }

  private isCjkPunctuation(): boolean {
    return this.label === '，' || this.label === '。' || this.label === '、'
  }

  /**
   * HM-Q1: one fixed advance box for ，/, and 。/. so a 中/英 flip can never
   * shift the mark. The box is a cap-invariant fraction of the primary
   * glyph (never derived from the label text), the font size is pinned
   * (no min/maxfontSize auto-shrink), the line box is fixed at 1.2x and
   * centred in the cap, so the baseline is identical in both languages.
   * Only the ink-centring nudge differs: CJK marks paint their ink in the
   * lower-left of a full-width advance, ASCII marks paint near the
   * advance centre, so each gets its own small optical offset -- but both
   * sit on the SAME baseline and in the SAME box, so nothing jumps.
   */
  private punctuationBox(): number {
    return this.glyphSize() * 1.2
  }

  private punctuationInkX(): number {
    // CJK ink sits left of its advance centre; ASCII ,/. sits ~(near) centre.
    return this.isCjkPunctuation() ? this.glyphSize() * 0.20 : 0
  }

  private punctuationInkY(): number {
    // One rule for both languages: ink centre a touch below cap centre.
    return this.glyphSize() * 0.08
  }

  /** Width of the self-drawn mode float (kept from the old bindPopup width). */
  private modeFloatWidth(): number {
    const avail: number = this.windowSize()[0] - 16
    // 浮层负尺寸防御：窗口宽度异常（0/NaN/极窄）时不能给负宽，
    // 否则 ArkUI 布局会把浮层和底纹一起压扁，甚至触发窗口重排。
    if (!Number.isFinite(avail) || avail <= 0) return 244
    return Math.max(120, Math.min(244, avail))
  }

  // Five layout rows, one external IME, section heading and fixed form strip.
  // Extra IMEs scroll rather than stretching the card into the raised window.
  private modeFloatHeight(): number {
    const room = this.anchorTop > 12 ? Math.floor(this.anchorTop - 16) : 380
    return Math.max(180, Math.min(380, room))
  }

  // The transparent fixed-panel reserve is visible but does not receive taps.
  // Keep one full 44vp row, its padding and the fixed form strip even when
  // that means overlapping the anchor. The remaining options scroll.
  private modeCardHeight(): number {
    const room = Math.floor(this.anchorTop - panelLayout.inputTopVp() - 8)
    return Math.min(this.modeFloatHeight(), Math.max(128, room))
  }

  private modeCardY(height: number): number {
    return Math.max(panelLayout.inputTopVp(), this.anchorTop - height - 8)
  }

  // HM-V3: Android long-press choices for a letter key:
  // [UPPERCASE, secondary symbol/digit, lowercase] (duplicates removed).
  private choiceAlternatives(): string[] {
    const base: string = this.code.length === 1 ? this.code : this.label
    const items: string[] = []
    const upper: string = base.toUpperCase()
    const lower: string = base.toLowerCase()
    if (upper) items.push(upper)
    if (!this.hideHint && this.hint && !items.includes(this.hint)) items.push(this.hint)
    if (lower && !items.includes(lower)) items.push(lower)
    return items
  }

  private choiceCellWidth(): number {
    const available = Math.max(0, this.windowSize()[0] - 16)
    // One cell includes the gutters around its key-sized highlight.
    const pitch = this.anchorWidth > 0 ? Math.max(38, Math.min(54, this.anchorWidth * 1.28)) : 48
    return Math.min(pitch, available / Math.max(1, this.choiceItems.length))
  }

  private choiceRise(): number {
    return Math.min(56, Math.max(0, this.anchorTop - 4))
  }

  private choiceLeftWindow(): number {
    const total: number = Math.max(1, this.choiceItems.length) * this.choiceCellWidth()
    const screenW: number = this.windowSize()[0]
    // Align the default cell with the press, not the divider of a two-item menu.
    const centre: number = this.anchorWidth > 0 ? this.anchorLeft + this.anchorWidth / 2 : this.choiceStartX
    const maxLeft: number = Math.max(8, screenW - total - 8)
    const offset: number = this.choiceItems.length === 2 ? this.choiceCellWidth() / 2 : total / 2
    return Math.max(8, Math.min(centre - offset, maxLeft))
  }

  private choiceShiftX(): number {
    // Convert the clamped window position to an offset from the key centre.
    const keyCentre: number = this.anchorLeft + this.anchorWidth / 2
    return this.choiceLeftWindow() - keyCentre
  }

  // Mirrors Android movePointer's choice selection: spring back to the middle
  // item near the original key, otherwise pick the cell under the finger;
  // leaving the bubble/corridor cancels the commit (-1).
  private choiceSelection(x: number, y: number): number {
    const count: number = this.choiceItems.length
    if (count <= 0 || !Number.isFinite(x) || !Number.isFinite(y)) return -1
    if (Math.abs(x - this.choiceStartX) <= 8 && Math.abs(y - this.choiceStartY) <= 8) {
      return Math.floor((count - 1) / 2)
    }
    const cell: number = this.choiceCellWidth()
    const left: number = this.choiceLeftWindow()
    const top: number = this.anchorTop - this.choiceRise()
    const keyBottom: number = this.anchorTop + (this.anchorHeight > 0 ? this.anchorHeight : 44)
    const bottom: number = Math.max(keyBottom + 24, top + this.choiceRise() + 60)
    if (x < left || x >= left + count * cell || y < top - 32 || y > bottom) return -1
    return Math.max(0, Math.min(count - 1, Math.floor((x - left) / cell)))
  }

  private openChoice(): void {
    const items: string[] = this.choiceAlternatives()
    if (items.length <= 1) return
    this.choiceItems = items
    this.choiceSelect = Math.floor((items.length - 1) / 2)
    this.choiceOpen = true
  }

  private cancelChoice(): void {
    this.choiceOpen = false
    this.choiceItems = []
    this.choiceSelect = -1
  }

  private consumeChoice(): boolean {
    if (!this.choiceOpen) return false
    const items: string[] = this.choiceItems
    const pick: number = this.choiceSelect
    this.choiceOpen = false
    this.choiceItems = []
    this.choiceSelect = -1
    if (pick >= 0 && pick < items.length) this.onChoice(items[pick])
    return true
  }

  // The grid resolves the actual down target (including gutters). Use that
  // same contact and timer for the bubble, movement and release selection.
  private trackChoice(phase: string, x: number, y: number): void {
    if (phase === 'open') {
      this.choiceStartX = x
      this.choiceStartY = y
      this.openChoice()
    } else if (phase === 'cancel') {
      this.cancelChoice()
    } else if (this.choiceOpen) {
      this.choiceSelect = this.choiceSelection(x, y)
    }
  }

  // HM-R2: roomier float, wider and taller than the old 212x320 card so
  // every row is an easy tap target.
  /** Window size in vp (for the float backdrop, which spans the window). */
  private windowSize(): number[] {
    try {
      const s = display.getDefaultDisplaySync()
      const floating = imeStorage.get<string>('keyboardLayout') === 'floating'
      const width = Number(imeStorage.get<number>('keyboardWidth') || 0)
      return [floating && width > 0 ? width + 12 : s.width / s.densityPixels, s.height / s.densityPixels]
    } catch (_) { return [360, 800] }
  }

  /**
   * HM-Q1: X of the float's left edge: centred on the anchor cap, then
   * clamped inside the window with an 8vp margin. Without a measured
   * anchor (first frame) fall back to the left-aligned position.
   */
  private modeFloatX(): number {
    // HM-S1: absolute window X (vp) of the float card's left edge: centred
    // on the cap, clamped so it stays inside the window. The float layer is
    // a full-window Stack translated to the window origin, so this value is
    // directly its local X.
    const screenW: number = this.windowSize()[0]
    const centre: number = this.anchorLeft + this.anchorWidth / 2
    const desiredWinX: number = this.anchorWidth > 0 ? centre - this.modeFloatWidth() / 2 : 8
    const maxWinX: number = Math.max(8, screenW - this.modeFloatWidth() - 8)
    return Math.max(8, Math.min(desiredWinX, maxWinX))
  }

  @Builder modeFloat() {
    // HM-Q1 self-drawn upward float (replaces bindPopup): an absolutely
    // positioned panel anchored to the TOP edge of this bottom-row cap,
    // opening straight up. bindPopup with Placement.Top was still flipped
    // to the right by the system on device because the IME window leaves
    // too little room above a bottom-row anchor for the system's popup
    // placement algorithm -- so the float is now a plain in-panel layer
    // that can only ever go up. The dim backdrop closes it on an outside
    // tap; the panel itself scrolls vertically.
    Stack() {
      // HM-S1: full-window transparent backdrop: outside taps dismiss the
      // float on Down (before any key behind reacts). Block is correct here
      // (no children; it must stop siblings behind it from being hit).
    Column()
        .width('100%').height('100%')
        .backgroundColor(Color.Transparent)
        .shadow({ radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
        .hitTestBehavior(HitTestMode.Block)
        .onTouch((e: TouchEvent) => {
          e.stopPropagation()
          if (e.type === TouchType.Down) { this.closeFloat() }
        })
        .onClick(() => { this.closeFloat() })
      // The float card: bottom edge pinned 8vp above the anchor cap.
      // HM-S1: NO HitTestMode.Block on the card -- Block blocks the card's
      // own children (mode rows / form cells) from the touch test, so every
      // tap landed on the card shell and no onClick ever fired. Default lets
      // the rows receive the tap while still keeping it away from the keys
      // behind the card.
      ImeModeSwitcher({
        currentKeyboard: this.currentKeyboard,
        onChooseMode: (id: string) => { this.closeFloat(); this.chooseMode(id) },
        onClose: () => { this.closeFloat() },
        onResize: () => { this.closeFloat(); this.onResizeKeyboard() }
      })
      .width(this.modeFloatWidth()).height(this.modeCardHeight())
      .backgroundColor(ImeTheme.elevated)
      .borderRadius(10)
      .border({ width: 0.5, color: ImeTheme.separator })
      // 小艺模式浮层阴影极淡：只有一层很轻的投影，避免厚重黑边。
      .shadow({ radius: 6, color: '#14000000', offsetX: 0, offsetY: 1 })
      .hitTestBehavior(HitTestMode.Default)
      .position({ x: this.modeFloatX(), y: this.modeCardY(this.modeCardHeight()) })
    }
    // HM-S1: the layer itself spans the whole IME window (translated to the
    // window origin) so both the card and the backdrop sit inside their
    // parent's bounds instead of overflowing the key's own hit box.
    .width(this.windowSize()[0]).height(this.windowSize()[1])
    .position({ x: -this.anchorLeft, y: -this.anchorTop })
    .clip(false)
  }

  private ink(): ResourceColor {
    return this.color === '#1CC58E' || this.numericEnter ? $r('app.color.ime_accent_foreground') : $r('app.color.ime_key_foreground')
  }

  private secondaryInk(): ResourceColor {
    return ImeTheme.secondary
  }

  private centeredHint(): boolean {
    return !!this.code && !this.legend && (this.compactHint() || this.glyphScale >= 0.85)
  }
  @State clearHint: boolean = false
  @State clearArmed: boolean = false
  private clearScope: number = 0
  @State deleteSteps: number = -1
  private deleteUp: boolean = false
  private deleteRecall: boolean = false
  private draftRevision: number = -1
  private liveDelete: boolean = false
  private dragging: boolean = false
  private startX: number = 0
  private owner: number = -1
  private repeatDelete(): void {
    if (!this.pressed || this.owner !== session.bindingVersion() || !session.ownsDeletePress(this.deleteToken) ||
      (this.deleteStillCurrent && !this.deleteStillCurrent())) {
      this.finish(true)
      return
    }
    this.consumed = true
    this.clearHint = this.clearScope > 0
    session.backspace(true)
    this.armHold(50, () => this.repeatDelete())
  }
  private holdEpoch: number = 0
  private deleteToken: number = -1
  private deleteStillCurrent?: () => boolean
  private voiceToken: number = -1
  private voiceTarget: string = ''
  private voiceEpoch: number = -1
  private computerHold: boolean = false
  private voiceRouteCurrent(): boolean {
    return (imeStorage.get<string>('computerTarget') || '') === this.voiceTarget &&
      (!this.voiceTarget || (imeStorage.get<number>('computerChoiceEpoch') === this.voiceEpoch &&
        !imeStorage.get<boolean>('computerPaused')))
  }
  private cancelPeerHold: () => void = () => { this.finish(true) }
  private holdHeight: number = 0
  private disarmHold(): void {
    this.holdEpoch++
    clearTimeout(this.timer)
    this.timer = -1
  }
  private armHold(delay: number, action: () => void): void {
    this.disarmHold()
    const epoch = this.holdEpoch
    this.timer = setTimeout(() => {
      if (epoch !== this.holdEpoch || !this.pressed) return
      this.timer = -1
      if (!Number.isFinite(this.keyWidth) || this.keyWidth <= 0 || this.holdHeight <= 0) {
        this.finish(true)
        return
      }
      action()
    }, delay)
  }
  private consumed: boolean = false
  private start: number = 0

  private finish(cancel: boolean): void {
    activeHoldCancels.delete(this.cancelPeerHold)
    this.disarmHold()
    if (!this.pressed) return
    this.pointer = -1
    this.pressed = false
    this.capPressed = false
    this.sliding = false
    if (this.deleteToken >= 0) {
      const scope = this.clearArmed ? this.clearScope : 0
      this.clearHint = false
      this.clearArmed = false
      const owned = session.ownsDeletePress(this.deleteToken)
      this.deleteToken = -1
      if (this.deleteStillCurrent && !this.deleteStillCurrent()) cancel = true
      this.clearScope = 0
      this.deleteStillCurrent = undefined
      if (!owned) { this.deleteSteps = -1; return }
      session.endDeletePress(!scope && !cancel && !this.live && !this.deleteUp && this.deleteSteps > 0 &&
        this.live === this.liveDelete && this.owner === session.bindingVersion() && imeStorage.get<boolean>('editorVerified') === true)
      if (scope > 0) {
        if (!cancel && this.owner === session.bindingVersion() && !imeStorage.get<string>('computerTarget') &&
          imeStorage.get<boolean>('editorVerified') === true) session.releaseClearScope(scope, this.owner)
        return
      }
    }
    if (this.deleteSteps >= 0) {
      if (!cancel && this.deleteSteps > 0 && this.live === this.liveDelete && imeStorage.get<boolean>('editorVerified') === true &&
        this.owner === session.bindingVersion()) {
        if (this.live) session.actorDeleteGesture(this.deleteRecall ? 0 : this.deleteSteps, true, this.deleteRecall)
        else if (this.deleteUp) session.swipeDraft(this.draftRevision, this.deleteSteps, true)
        else session.releaseSwipeDelete(this.deleteSteps, this.deleteRecall, this.owner)
      }
      this.deleteSteps = -1
      return
    }
    if (this.hold === 'voice') {
      const current = this.voiceRouteCurrent() && this.owner === session.bindingVersion()
      if (this.computerHold) {
        this.computerHold = false
        const phase = imeStorage.get<string>('computerVoicePhase')
        if (cancel || !current) session.cancelComputerVoice(this.voiceEpoch)
        else if (phase === 'starting' || phase === 'recording') session.releaseComputerHold(this.voiceEpoch)
        return
      }
      if (!current && !this.consumed) return
      if (!current) cancel = true
      if (this.voiceTarget && this.consumed) return
    }
    if (this.dragging || this.owner !== session.bindingVersion()) return
    if (this.consumed && this.hold === 'voice') {
      if (!session.ownsVoiceHold(this.voiceToken)) return
      if (cancel) session.cancelVoiceHold()
      else session.releaseVoiceHold()
    } else if (!cancel && !this.consumed) {
      // 浮层打开期间的 Raised/底行手势一律不 dispatch（258: 翻译预览点键盘键
      // 后窗口隐藏，正是同手势 Up 落到下方键的 tap）。
      if (this.modeTap && (this.modeOpen || imeStorage.get<boolean>('modeFloatOpen') === true ||
        Date.now() < this.modeGuardUntil)) return
      if (this.punctuation && this.swipe && this.alternate && this.alternate === this.hint) {
        if (this.onAlternateMark) this.onAlternateMark(this.alternate)
        else session.insertSymbol(this.alternate)
      } else { this.tapKey() }
    }
  }

  aboutToDisappear(): void {
    this.cancelChoice()
    if (this.modeOpen) this.closeFloat()
    else this.hideModeOverlay()
    // The voice overlay preserves the original space key. A real unmount
    // invalidates its pointer; never treat that as consent to insert.
    if (this.arbiter) this.arbiter.unregister(this.regId())
    else if (!this.pressed) this.disarmHold()
    else this.finish(true)
  }

  private accessibleTap(action: AccessibilityAction): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK || (this.hold !== 'voice' && this.label !== '⌫')) {
      return AccessibilityActionInterceptResult.ACTION_CONTINUE
    }
    if (!this.pressed && imeStorage.get<boolean>('connected') === true &&
      imeStorage.get<string>('voicePhase') === 'idle' && !imeStorage.get<boolean>('pendingCommit') &&
      !imeStorage.get<boolean>('writeInFlight') && !imeStorage.get<boolean>('commitNeedsConfirmation')) {
      this.tapKey()
    }
    return AccessibilityActionInterceptResult.ACTION_INTERCEPT
  }

  private touch(e: TouchEvent): void {
    if (this.arbiter) return
    // HM-S1: when this gesture belongs to the open mode float (card row or
    // outside-tap backdrop), swallow it completely instead of running the
    // cap press/tap state machine. Without this the bubbled Down/Up could
    // re-open or toggle the float and light the cap behind the card.
    if (e.type === TouchType.Down) {
      this.ignoreGesture = this.modeOpen || Date.now() < this.modeGuardUntil || imeStorage.get<boolean>('modeFloatOpen') === true
      if (this.ignoreGesture) return
      // Key touches stop propagation before the panel can dismiss stale suffixes.
      if (imeStorage.get<boolean>('imeMailHint') === true) imeStorage.setOrCreate('imeMailHint', false)
    } else if (this.ignoreGesture) {
      if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
        // 258 真因之一：浮层关闭时 closeFloat() 已设 modeGuardUntil，
        // 但这里把 guard 清零会放行同手势剩余 Up 到 tapKey()，
        // 下方键盘键于是执行 tap: panel='' -> 一路收起整窗。
        // 改为只清 ignoreGesture 本身，guard 留给时间窗自然过期。
        this.ignoreGesture = false
      }
      return
    }
    e.stopPropagation()
    if (e.type === TouchType.Cancel) { this.finish(true); return }
    if (this.punctuation && e.touches.length > 1) { this.finish(true); return }
    if ((e.touches.length > 1 || e.changedTouches.length > 1) && (this.hold === 'voice' || this.label === '⌫')) {
      activeHoldCancels.forEach((cancel: () => void) => cancel())
      return
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.pointer)
    if (!point) {
      if (this.pressed && (this.label === '⌫' || (e.type === TouchType.Up && !e.touches.length))) this.finish(true)
      return
    }
    if (!Number.isFinite(point.windowX) || !Number.isFinite(point.windowY)) {
      if (this.pressed && point.id === this.pointer) this.finish(true)
      return
    }
    if (this.pressed && this.punctuation && (e.type === TouchType.Move || e.type === TouchType.Up)) {
      this.alternate = this.swipe && punctuationSwipe(point.windowX - this.startX,
        this.start - point.windowY, this.swipeDistance) ? this.hint : ''
    }
    if (this.pressed && this.label === '⌫' && (e.type === TouchType.Move || e.type === TouchType.Up)) {
      const x = point.windowX - this.startX
      const y = point.windowY - this.start
      // Long-press owns this stream before the short syllable-swipe path.
      // Only a Move may arm clear; an Up by itself can only disarm it.
      if (this.consumed && this.clearHint) {
        if (imeStorage.get<string>('computerTarget') || imeStorage.get<boolean>('editorVerified') !== true ||
          this.owner !== session.bindingVersion() || !session.ownsDeletePress(this.deleteToken) ||
          (Math.abs(x) >= 20 && Math.abs(x) > -y) || y > 18) {
          this.finish(true)
          return
        }
        if (y < -18) this.disarmHold()
        const above = y <= -32 && -y >= Math.abs(x)
        if (e.type === TouchType.Move) this.clearArmed = above
        else this.finish(!this.clearArmed || !above)
        return
      }
      // Lock the direction on Move. A displaced Up alone must never delete.
      if (!imeStorage.get<string>('computerTarget') && (this.deleteUp || (this.deleteSteps < 0 && y < -18 && -y >= Math.abs(x)))) {
        if (this.live !== this.liveDelete || (!this.live && this.draftRevision < 0) || this.consumed || imeStorage.get<boolean>('editorVerified') !== true ||
          this.owner !== session.bindingVersion() || (e.type === TouchType.Up && !this.deleteUp)) {
          this.finish(true)
          return
        }
        this.disarmHold()
        this.deleteUp = true
        this.deleteSteps = y <= -20 && -y >= Math.abs(x) ? Math.min(128, Math.floor(-y / 20)) : 0
        if (!this.live && !session.swipeDraft(this.draftRevision, this.deleteSteps, false)) this.deleteSteps = 0
        if (e.type === TouchType.Up) this.finish(false)
        return
      }
      // The backspace key touches the right screen edge. Only shorten rightward
      // travel for an actual local receipt, never the destructive threshold.
      const recallDistance = !this.live && x > 0 && session.hasSwipeUndo?.() ? 12 : 20
      if (this.deleteSteps >= 0 || x <= -20 || x >= recallDistance) {
        if (this.consumed || this.live !== this.liveDelete || this.owner !== session.bindingVersion() ||
          imeStorage.get<string>('computerTarget') || imeStorage.get<boolean>('editorVerified') !== true ||
          !session.ownsDeletePress(this.deleteToken) || Math.abs(y) > 48 ||
          (this.deleteSteps < 0 && (e.type !== TouchType.Move || Math.abs(x) <= Math.abs(y) * 1.3))) {
          this.finish(true)
          return
        }
        this.disarmHold()
        // Lock direction until release. Returning to the origin cancels, never reverses the edit.
        if (this.deleteSteps < 0) this.deleteRecall = x > 0
        const distance = this.deleteRecall ? x : -x
        this.deleteSteps = distance < (this.deleteRecall ? recallDistance : 20) ? 0 :
          this.deleteRecall ? 1 : Math.min(128, Math.floor(distance / 20))
        if (e.type === TouchType.Up) this.finish(false)
        return
      }
    }
    // A vertical escape before hold recognition cancels the tap as well as
    // the timer. Up may be the first event carrying the final displacement.
    if ((e.type === TouchType.Move || e.type === TouchType.Up) && this.pressed &&
      !this.consumed && this.deleteSteps < 0 && (this.hold === 'voice' || this.label === '⌫')) {
      const vertical = Math.abs(point.windowY - this.start)
      if (vertical > 18 && vertical >= Math.abs(point.windowX - this.startX)) {
        this.finish(true)
        return
      }
    }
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
      if (this.label === '⌫' || this.hold === 'voice') activeHoldCancels.add(this.cancelPeerHold)
      if (this.label === '⌫') {
        this.deleteUp = false
        this.deleteRecall = false
        this.liveDelete = this.live
        this.draftRevision = this.live ? -1 : session.draftSwipeRevision()
        this.deleteToken = session.beginDeletePress()
        // Pin one press to the same editor and deletion layer. A drained
        // composition must never turn a held key into a remote backspace.
        const target = imeStorage.get<string>('computerTarget') || ''
        this.clearScope = !target && imeStorage.get<boolean>('editorVerified') === true ? (session.beginClearScope?.() ?? 0) : 0
        const epoch = imeStorage.get<number>('computerChoiceEpoch')
        const realtime = imeStorage.get<boolean>('computerRealtime') !== false
        const composing = imeStorage.get<boolean>('computerComposing') === true
        this.deleteStillCurrent = (): boolean => {
          if ((imeStorage.get<string>('computerTarget') || '') !== target) return false
          // A repeat may drain the preedit before the next timer or Up.
          if (!target) return !this.clearScope || session.beginClearScope() === this.clearScope
          return !imeStorage.get<boolean>('computerPaused') && imeStorage.get<number>('computerChoiceEpoch') === epoch &&
            (imeStorage.get<boolean>('computerRealtime') !== false) === realtime &&
            (imeStorage.get<boolean>('computerComposing') === true) === composing
        }
        this.armHold(this.delay, () => this.repeatDelete())
      } else if (this.hold === 'voice') {
        this.voiceTarget = imeStorage.get<string>('computerTarget') || ''
        this.voiceEpoch = imeStorage.get<number>('computerChoiceEpoch') ?? -1
        this.voiceToken = -1
        this.armHold(this.voiceDelay, () => {
          if (this.owner !== session.bindingVersion() || !this.voiceRouteCurrent()) { this.finish(true); return }
          this.consumed = true
          if (this.voiceTarget) {
            if (imeStorage.get<string>('computerVoicePhase')) return
            session.computerVoice(this.voiceEpoch)
            this.computerHold = !!imeStorage.get<string>('computerVoicePhase')
            return
          }
          this.voiceToken = session.beginVoiceHold()
        })
      }
    } else if (e.type === TouchType.Move && this.pressed) {
      if (this.owner !== session.bindingVersion()) { this.finish(true); return }
      const dx = point.windowX - this.startX
      const dy = point.windowY - this.start
      if (this.hold === 'voice' && !this.voiceRouteCurrent()) { this.finish(true); return }
      if (this.computerHold) session.moveComputerHold(this.voiceEpoch, dy, point.windowX, point.windowY)
      if (this.hold === 'voice' && this.consumed && !this.dragging && !this.voiceTarget && session.ownsVoiceHold(this.voiceToken)) session.moveVoiceHold(dy, point.windowX, point.windowY)
      // A live overlay stroke owns the surface: the space row keeps its drag disabled.
      if (!imeStorage.get<string>('computerTarget') && this.hold === 'voice' && !this.consumed && !this.inkStroke && Math.abs(dx) > 18 &&
        Math.abs(dx) > Math.abs(dy) * 1.2) {
        this.dragging = true
        this.consumed = true
        this.sliding = true
        this.disarmHold()
        // A single step at recognition is just the drag threshold. Preserve
        // multi-step motion when the system coalesces a fast swipe.
        if (Math.abs(dx) < 2 * 14) {
          this.startX = point.windowX
          return
        }
      }
      if (this.dragging) {
        const steps = Math.trunc(dx / 14)
        if (steps === 0) return
        this.startX += steps * 14
        if (this.live) session.actorMoveCursor(steps)
        else for (let i = 0; i < Math.min(16, Math.abs(steps)); i++) session.moveCursor(steps < 0 ? 3 : 4)
      }
      // Sub-pixel jitter on a held space must not cancel the long-press.
      if (this.hold === 'voice' && !this.consumed) {
        if (Math.abs(dx) > 18 || Math.abs(dy) > 18) this.disarmHold()
      } else if (this.label === '⌫') {
        // Delete has its own swipe thresholds above. Do not drop repeats on finger jitter.
        if (Math.abs(dx) >= 20 || Math.abs(dy) > 18) this.disarmHold()
      } else if (Math.abs(dx) > 8 || Math.abs(dy) > 8) this.disarmHold()
    } else if (e.type === TouchType.Up) {
      if (this.owner !== session.bindingVersion()) { this.finish(true); return }
      if (this.computerHold) session.moveComputerHold(this.voiceEpoch, point.windowY - this.start, point.windowX, point.windowY)
      if (this.hold === 'voice' && this.consumed && !this.dragging && !this.voiceTarget && session.ownsVoiceHold(this.voiceToken)) session.moveVoiceHold(point.windowY - this.start, point.windowX, point.windowY)
      this.finish(false)
    }
  }

  @Builder face() {
    if (this.deleteSteps >= 0) {
      // HM-R5: explicit centre alignment so the delete-count label sits
      // strictly mid-cap both axes (not dependent on the outer Stack default).
      Stack({ alignContent: Alignment.Center }) {
        Text(!this.deleteSteps ? '取消' : this.deleteRecall ? '恢复' : `删${this.deleteSteps}${this.live ? '词' : this.deleteUp ? '音节' : '字'}`).fontColor(this.ink()).maxLines(1)
          .fontFamily(IME_FONT)
          .minFontSize('9vp').maxFontSize('14vp').textAlign(TextAlign.Center)
      }.width('100%').height('100%')
    } else if (this.shiftState >= 0) {
      Stack({ alignContent: Alignment.Center }) {
        Column({ space: 2 }) {
          Polygon().width(23).height(23).points([[11.5, 1], [21.5, 11], [16.5, 11], [16.5, 22], [6.5, 22], [6.5, 11], [1.5, 11]])
            .stroke(this.shiftState ? $r('app.color.c_accent_sky') : this.ink()).strokeWidth(1.55).strokeLineJoin(LineJoinStyle.Round)
            .fill(this.shiftState ? $r('app.color.c_accent_sky') : Color.Transparent)
          if (this.shiftState === 2) { Rect().width(15).height(2.2).fill($r('app.color.c_accent_sky')) }
        }.alignItems(HorizontalAlign.Center).justifyContent(FlexAlign.Center)
      }.width('100%').height('100%')
    } else if (this.emojiGlyph) {
      Stack({ alignContent: Alignment.Center }) {
        ImeToolIcon({ glyph: 'kaomoji', iconSize: this.commandSize(), accent: true })
      }.width('100%').height('100%').accessibilityLevel('no')
    } else if (this.modeTap) {
      Path().width(22).height(22)
        .commands(scalePathCommands('M13 2 A11 11 0 1 1 13 24 A11 11 0 1 1 13 2 Z ' +
          'M13 2 A5 11 0 1 1 13 24 A5 11 0 1 1 13 2 Z M2 13 H24 M4 7.5 H22 M4 18.5 H22',
          this.getUIContext().vp2px(22 / 26)))
        .stroke(this.ink()).strokeWidth(1.45).fill(Color.Transparent).hitTestBehavior(HitTestMode.None)
    } else if (this.language) {
      // Android renders 中/英 (never "EN"): the target language is named in Chinese.
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        Text() {
          Span(this.label === '中' ? '中' : '英').fontFamily(IME_FONT).fontWeight(FontWeight.Normal).fontColor(this.ink()).fontSize(`${ImeMetrics.languageSize(ImeMetrics.LANGUAGE, this.glyphScale, this.keyWidth)}vp`)
          Span(this.label === '中' ? '/英' : '/中').fontFamily(IME_FONT).fontColor(this.secondaryInk()).fontSize(`${ImeMetrics.languageSize(ImeMetrics.LANGUAGE_SMALL, this.glyphScale, this.keyWidth)}vp`)
        }.maxLines(1)
      }.width('100%').height('100%')
    } else if (this.label === '工具') {
      ImeToolIcon({ glyph: 'quickTools', iconSize: this.commandSize(), foreground: this.ink() })
    } else if (this.label === '空格' && this.micSpace) {
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        if (this.sliding) {
          Text('◀ 移动光标 ▶').fontSize('12vp').fontFamily(IME_FONT).maxLines(1).fontColor(ImeTheme.accent)
        } else {
          Column({ space: this.spaceLayout === 't9' ? 0 : 2 }) {
            if (this.spaceLayout === 't9' && this.swipe && this.showHint) {
              Text('0').fontSize('10vp').lineHeight(11).fontColor(this.secondaryInk())
            }
            if (this.spaceLayout === 'standard' || this.spaceLayout === 'split') {
              Stack({ alignContent: Alignment.Center }) {
                Path().width(16).height(16)
                  .commands(scalePathCommands('M5.5 3 Q5.5 0.5 8 0.5 Q10.5 0.5 10.5 3 V7 Q10.5 9.5 8 9.5 Q5.5 9.5 5.5 7 Z', this.getUIContext().vp2px(1)))
                  .fill(this.secondaryInk())
                Path().width(16).height(16)
                  .commands(scalePathCommands('M3 7 Q3 12 8 12 Q13 12 13 7 M8 12 V15', this.getUIContext().vp2px(1)))
                  .fill(Color.Transparent).stroke(this.secondaryInk()).strokeWidth(1.2).strokeLineCap(LineCapStyle.Round)
              }.width(16).height(this.commandSize() - 2)
            } else {
              SymbolGlyph($r('sys.symbol.mic')).fontSize(`${this.spaceLayout === 't9' ? 15 : this.commandSize() - 2}vp`).fontColor([this.secondaryInk()])
            }
            Path().width(this.micSlotWidth()).height(8)
              .commands(scalePathCommands('M1 1 V6 H' + Math.max(2, this.micSlotWidth() - 1) + ' V1',
                this.getUIContext().vp2px(1)))
              .stroke(this.ink()).strokeWidth(1.9).strokeLineCap(LineCapStyle.Round)
              .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
          }.alignItems(HorizontalAlign.Center).hitTestBehavior(HitTestMode.None)
        }
      }.width('100%').height('100%')
    } else if (this.label === '空格') {
      // Icon-drawn space bar: a long horizontal trough with a flat bottom and
      // short vertical ends (shallow U), centred in the cap. Never the word
      // "空格". The flat bottom is the bar's resting line (y=10 of 12).
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        // HM-X2: scaled trough commands at an enlarged base (76x26 viewBox,
        // 2.4vp stroke) so the icons really render at the demanded size.
        Path().width(this.spaceTroughWidth()).height(this.spaceTroughHeight())
          .commands(scalePathCommands(SPACE_PATH_COMMANDS, this.getUIContext().vp2px(this.spaceTroughScale())))
          .stroke(this.ink()).strokeWidth(1.9 * this.spaceTroughScale()).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.label === '锁定' || this.label === '解锁') {
      Stack({ alignContent: Alignment.Center }) {
        Path().width(26).height(26)
          .commands(scalePathCommands((this.label === '锁定' ? 'M8 11 V8 A5 5 0 0 1 18 8 V11 ' : 'M4 8 A5 5 0 0 1 14 8 V11 ') +
            'M7 11 H19 A2 2 0 0 1 21 13 V21 A2 2 0 0 1 19 23 H7 A2 2 0 0 1 5 21 V13 A2 2 0 0 1 7 11 Z M13 16 V18',
            this.getUIContext().vp2px(1)))
          .stroke(this.ink()).strokeWidth(1.7).strokeLineCap(LineCapStyle.Round).fill(Color.Transparent)
      }.width('100%').height('100%').accessibilityLevel('no')
    } else if (this.enterGlyph || this.label === '⌫') {
      Stack({ alignContent: Alignment.Center }) {
        if (!this.enterGlyph) {
          SymbolGlyph($r('sys.symbol.delete_left')).fontSize(`${Math.min(28, this.commandSize() * 1.5)}vp`).fontColor([this.ink()])
        } else if (this.actionLabel === '搜索') {
          Text(this.actionLabel).fontFamily(IME_FONT).fontSize(`${this.glyphSize()}vp`).fontColor(this.ink())
            .maxLines(1).minFontSize('10vp').maxFontSize(`${this.glyphSize()}vp`).textAlign(TextAlign.Center).width('96%')
        } else {
          SymbolGlyph($r('sys.symbol.return_down_left')).fontSize(`${this.commandSize()}vp`).fontColor([this.ink()])
        }
      }.width('100%').height('100%').accessibilityLevel('no')
    } else if (this.punctuation) {
      // HM-Q1: real font ink, never a drawn glyph. Both ，/, and 。/. share
      // ONE fixed-width box (punctuationBox), ONE pinned font size (no
      // min/maxFontSize auto-shrink that could differ per script), ONE
      // fixed 1.2x line box and ONE baseline rule, centred in the cap --
      // so flipping 中/英 cannot move the mark a single pixel. Only the
      // optical ink nudge differs (CJK ink sits lower-left of its advance).
      Stack({ alignContent: Alignment.Center }) {
        Row() {
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontFamily(IME_FONT).fontColor(this.ink()).maxLines(1)
            .textAlign(TextAlign.Center)
            .lineHeight(this.glyphSize() * 1.2)
            .width(this.punctuationBox())
            .translate({ x: this.punctuationInkX(), y: this.punctuationInkY() })
        }.width('100%').height('100%').justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
        if (this.showSecondary()) {
          Text(this.hint).fontFamily(IME_FONT).fontSize(`${this.isCjkPunctuation() ? 9 : this.hintSize()}vp`).fontColor(ImeTheme.secondary)
            .position({ x: '50%', y: '15%' }).translate({ x: '-50%' })
            .offset({ x: this.isCjkPunctuation() ? 1.5 : 0 }).hitTestBehavior(HitTestMode.None)
        }
      }.width('100%').height('100%')
    } else {
      Stack({ alignContent: Alignment.Center }) {
        Row() {
          // Fixed line box (labelSize * 1.2) centred in the cap: narrow
          // ASCII marks (;, :, ?, *, ...) and full-width CJK share one
          // baseline rule, so the top-row ×/÷ and the ; : ? row sit on
          // the cap centre instead of floating by font metrics, and a
          // 中/英 flip cannot shift them.
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontFamily(IME_FONT).fontWeight(FontWeight.Normal).fontColor(this.ink()).maxLines(1).textAlign(TextAlign.Center)
            .lineHeight(this.glyphSize() * 1.2)
            .minFontSize(this.glyphScale > 0 ? `${Math.max(9, this.glyphSize() * 0.55)}vp` : '9vp').maxFontSize(`${this.glyphSize()}vp`).width('100%')
            // A separate digit row hides the Q–P hints, not their shared alphabet baseline.
            .translate({ y: (this.showSecondary() || (this.hideHint && this.showHint && this.swipe)) ?
              (this.compactHint() ? 5 : this.centeredHint() ? 4 * this.glyphScale : 2.2) : 0 })
        }.width('100%').height('100%')
        if (this.showSecondary()) {
          Text(this.hintText()).fontSize(`${this.hintSize()}vp`).fontFamily(IME_FONT).maxLines(1)
            .minFontSize(`${this.compactHint() ? 9 : Math.max(10.5, this.hintSize() * 0.8)}vp`).maxFontSize(`${this.hintSize()}vp`)
            .fontColor(this.centeredHint() ? ImeTheme.secondary : ImeTheme.hintSecondary)
            .textAlign(this.centeredHint() ? TextAlign.Center : TextAlign.End)
            .position({ x: this.centeredHint() ? '50%' : '100%', y: 0 })
            .translate({ x: this.centeredHint() ? '-50%' : '-100%', y: this.compactHint() ? 0 : this.centeredHint() ? 2 : this.hintInset() })
            .padding({ right: this.centeredHint() ? 0 : this.hintInset() })
            .constraintSize({ maxWidth: '62%' })
        }
      }.width('100%').height('100%')
    }
  }

  @Builder choiceBubble() {
    // HM-V3: Android long-press choice strip: [UPPERCASE, secondary, lowercase]
    // centred above the key, with the active cell on the accent pill.
    Row() {
      ForEach(this.choiceItems, (item: string, i: number) => {
        Text(item).fontSize('25vp')
          .fontFamily(IME_FONT)
          .fontWeight(i === this.choiceSelect ? FontWeight.Medium : FontWeight.Normal)
          .fontColor(i === this.choiceSelect ? $r('app.color.ime_popup_accent_foreground') : this.ink())
          .textAlign(TextAlign.Center).maxLines(1)
          .minFontSize('12vp').maxFontSize('25vp')
          .width(this.choiceCellWidth() * 0.92).height(43)
          .backgroundColor(i === this.choiceSelect ? $r('app.color.ime_choice_highlight') : Color.Transparent)
          .borderRadius(4).margin({ left: this.choiceCellWidth() * 0.04, right: this.choiceCellWidth() * 0.04 })
      }, (item: string, i: number) => `${i}-${item}`)
    }
    .width(this.choiceItems.length * this.choiceCellWidth()).height(50)
    .backgroundColor($r('app.color.ime_key_popup_background'))
    .borderRadius(4)
    .shadow({ radius: 10, color: '#33000000', offsetY: 3 })
    .position({ x: '50%', y: 0 })
    .translate({ x: this.choiceShiftX(), y: -this.choiceRise() })
    .hitTestBehavior(HitTestMode.None)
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
      .translate({ y: this.pressed && !this.flat && !imeStorage.get<boolean>('imeReducedMotion') ? 1 : 0 })
      .onTouch((e: TouchEvent) => { if (e.type === TouchType.Down) this.capPressed = true })
      // HM-W2: tighter numeric cap inset (was 2 x 1.5vp), keeping the same
      // untouched hit box.
      .padding(this.numeric ? { left: 1, right: 1, top: 1, bottom: 1 } : { left: 0, right: 0, top: 0, bottom: 0 })
      if (this.label === '⌫' && this.pressed && this.clearHint) {
        Stack() {
          Row({ space: 6 }) {
            SymbolGlyph($r('sys.symbol.trash')).fontSize('22vp')
              .fontColor([this.clearArmed ? Color.White : '#242424'])
            Text('上滑清空').fontSize('19vp').maxLines(1)
              .fontColor(this.clearArmed ? Color.White : '#242424')
          }.width(186).height(40).justifyContent(FlexAlign.Center)
            .backgroundColor(this.clearArmed ? '#DB503B' : Color.White).borderRadius(8)
        }.width(194).height(48)
          .backgroundColor(Color.White).borderRadius(12).shadow({ radius: 8, color: '#33000000', offsetY: 3 })
          .position({ x: 0, y: 0 })
          .translate({ x: Math.max(4 - this.anchorLeft, Math.min((this.anchorWidth - 194) / 2,
            this.windowSize()[0] - this.anchorLeft - 218)), y: -53 })
          .hitTestBehavior(HitTestMode.None)
      }
      if (this.preview && this.popup && this.pressed && !this.choiceOpen && !this.inkStroke && (!this.suppressTapPreview || !!this.alternate)) {
        Text(this.alternate || this.previewLetter || this.label).fontSize(this.popupSize())
          .fontFamily(IME_FONT)
          .fontColor(this.alternate || this.previewLetter ? $r('app.color.ime_choice_highlight') : this.ink())
          .fontWeight(this.alternate ? FontWeight.Medium : FontWeight.Normal)
          .textAlign(TextAlign.Center).maxLines(1).minFontSize('12vp').maxFontSize(this.popupSize())
          .width(this.popupWidth()).height(this.alternate ? 60 : (this.previewLetter ? 53 : 32))
          .backgroundColor($r('app.color.ime_key_popup_background'))
          .borderRadius(this.previewLetter && !this.alternate ? 10 : 5)
          .border({ width: 0.5, color: ImeTheme.separator })
          .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
          .position({ x: '50%', y: 0 })
          .translate({ x: this.popupShiftX(), y: -this.popupRise() })
          .hitTestBehavior(HitTestMode.None)
      }
      if (this.choiceOpen && this.choiceItems.length > 1) {
        this.choiceBubble()
      }
      // HM-Q1: self-drawn upward mode float (replaces bindPopup, which the
      // system flipped Right on device). Absolutely positioned above this
      // bottom-row cap, scrollable, always upward. HM-V3: only the fallback
      // path renders it inside the key; the normal path is the window-level
      // OverlayManager node (see showModeOverlay/modeFloatOverlay).
      if (this.modeOpen && this.overlayFailed) {
        this.modeFloat()
      }
    }
    .height('100%').layoutWeight(this.weight).borderRadius(this.radius).clip(false)
    // HM-S1: while the fallback float is open, this key's own touch region is widened
    // to the whole IME window so the absolutely-positioned float layer
    // (card + backdrop, which sit above/around this cap) is reliably inside
    // the hit-tested region even if a parent clips overflow hit tests.
    .responseRegion(this.modeOpen && this.overlayFailed
      ? [{ x: -this.anchorLeft, y: -this.anchorTop, width: this.windowSize()[0], height: this.windowSize()[1] }]
      : [{ x: 0, y: 0, width: '100%', height: '100%' }])
    // HM-Q1: NO bindPopup any more. The system popup flipped a
    // Placement.Top float to the right on device (too little room above
    // the bottom-row anchor), so the mode float is now a self-drawn
    // layer inside the panel: absolutely anchored above this cap,
    // always upward, scrollable, dim backdrop to dismiss. zIndex lifts
    // it (and its backdrop) above the letter rows painted earlier; our
    // ancestors do not clip (see InputMethodPanel: the keyboard Column
    // is clip(false) whenever the panel is '') so it paints over the
    // rows above instead of being cut by the bottom row.
    .zIndex(this.modeOpen && this.overlayFailed ? 100 : 0)
    .accessibilityText(this.enterGlyph ? this.actionLabel : this.label === '⌫' ? '退格' : this.modeTap ? '键盘模式，点击切换键盘模式' : this.language ?
      `${this.label}，切换语言` : this.label)
    .onAreaChange((previous: Area, current: Area) => this.measure(current))
    // ArkUI only intercepts accessible clicks on clickable components. Touch
    // already dispatches on Up, so the generic click must never dispatch again.
    .onClick(this.hold === 'voice' || this.label === '⌫' ? () => {} : undefined)
    .onAccessibilityActionIntercept((action: AccessibilityAction) => this.accessibleTap(action))
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

@Component
export struct ImeQuickToolKey {
  @LocalStorageProp('computerTarget') computerTarget: string = ''
  @Link panel: string
  @Prop iconScale: number = 1
  onAssistant: (name: string) => void = (_name: string) => {}

  @Builder quickLabel(icon: string, title: string) {
    Row({ space: 8 }) {
      ImeToolIcon({ glyph: icon, iconSize: 21, foreground: ImeTheme.label })
      Text(title).fontSize('15vp').fontColor(ImeTheme.label).maxLines(1)
        .minFontSize('12vp').maxFontSize('15vp').layoutWeight(1)
    }.width('100%').height(44).padding({ left: 8, right: 8 }).accessibilityText(title)
  }

  @Builder quickMenu() {
    Menu() {
      MenuItem() { this.quickLabel('translation', '快捷翻译') }.onChange(() => this.onAssistant('翻译'))
      MenuItem() { this.quickLabel('polish', '文字润色') }.onChange(() => this.onAssistant('润色'))
      MenuItem() { this.quickLabel('photo', '拍照输入') }.onChange(() => {
        session.openPhotoCapture(false, true)
        this.panel = '拍照输入'
      })
      MenuItem() { this.quickLabel('voice', '语音键盘') }.onChange(() => { this.panel = '语音' })
    }.width(200)
  }

  build() {
    Stack() {
      ImeToolIcon({ glyph: 'quickTools', iconSize: 24 * this.iconScale, foreground: ImeTheme.label })
    }.width('100%').height('100%').borderRadius(ImeMetrics.RADIUS)
      .backgroundColor(ImeTheme.functionKey).accessibilityText('快捷工具').enabled(!this.computerTarget)
      .bindMenu(this.quickMenu())
  }
}

@Component
export struct ImeBottomRow {
  onMark: (mark: string) => void = (mark: string) => session.insertSymbol(mark)
  onAssistant: (name: string) => void = (_name: string) => {}
  @Link panel: string
  @Link keyboard: string
  onResizeKeyboard: () => void = () => {}
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @Prop h: number = 44
  @Prop wide: boolean = false
  @Prop compactTools: boolean = false
  @LocalStorageProp('keyboardLayout') bottomLayout: string = 'standard'
  // Kept for source compatibility with callers (ImeInk passes it): the
  // bottom-row enter cap is green on every surface now (HM-S1), so this prop
  // no longer changes the paint.
  @Prop enterAccent: boolean = false
  // HM-Fix-4: bottom-row glyphs scale with the keyboard height too.
  private keyScale(): number {
    const scale = ImeMetrics.scaleFor(this.h)
    return this.compactTools ? Math.min(scale, 0.9) : scale
  }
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
    Row({ space: this.bottomLayout === 'floating' ? 5 : (this.wide && !this.compactTools ? 8 : ImeMetrics.GAP) }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: this.wide ? 1.9 : 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      // The target language is named in Chinese (Android ImeKeyLabels): 中/英,
      // on the same grey function cap as 符号/键盘/123 (never the white letter cap).
      // HM-R5: tap-only language toggle — no long-press mode float here;
      // the adjacent 键盘 cap (modeTap) owns the mode switcher.
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: this.wide ? 1 : 1.1, glyphScale: this.keyScale(),
        tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: this.wide ? 1 : 1.1, glyphScale: this.keyScale(), modeTap: true,
        currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), onResizeKeyboard: () => this.onResizeKeyboard(),
        // modeTap 的真实点击走 tapKey()->openMode()，这里的 tap 不应再触发：
        // 此前 tap: panel='' 会在 float 打开/关闭时误清 panel，而 panelChanged
        // 又会连带 syncRaisedCard()->endCardInput()，配合 Raised 卡打开时
        // 的浮层就变成「点键盘键直接收起整窗」。改为 no-op。
        tap: () => { this.panel = this.panel } })
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, weight: this.wide ? 1.1 : 1, hint: this.zh ? '！' : '!', preview: true, glyphScale: this.keyScale(),
        onAlternateMark: (mark: string) => this.onMark(mark), tap: () => this.onMark(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: this.wide ? 1.82 : 2.8, glyphScale: this.keyScale(), hold: 'voice',
        spaceLayout: this.bottomLayout, tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, weight: this.wide ? 1.1 : 1, hint: this.zh ? '？' : '?', preview: true, glyphScale: this.keyScale(),
        onAlternateMark: (mark: string) => this.onMark(mark), tap: () => this.onMark(this.zh ? '。' : '.') })
      // Balance the left-hand caps without moving the centred space bar.
      if (this.wide) {
        ImeQuickToolKey({ panel: $panel, iconScale: this.keyScale(), onAssistant: (name: string) => this.onAssistant(name) })
          .layoutWeight(1)
      }
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: this.wide ? 1 : 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      // Same neutral command cap as the split keyboard.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.9, glyphScale: this.keyScale(), enterGlyph: true,
        color: '#BEC1C6',
        tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

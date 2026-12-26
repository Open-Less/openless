import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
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
const SPACE_PATH_BOX_W: number = 76
const SPACE_PATH_BOX_H: number = 26
const SPACE_PATH_COMMANDS: string = 'M6 6 V14 A6 6 0 0 0 12 20 H64 A6 6 0 0 0 70 14 V6'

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
      })
    ImeModeSwitcher({
      currentKeyboard: args.currentKeyboard,
      onChooseMode: (id: string) => args.onChoose(id),
      onClose: () => args.onClose(),
      onResize: () => args.onResize()
    })
      .width(args.cardWidth).height(args.cardHeight)
      .backgroundColor(ImeTheme.elevated)
      .borderRadius(14)
      .border({ width: 0.5, color: ImeTheme.separator })
      .shadow({ radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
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
  // HM-V3: hide only the painted hint (e.g. top-row digits duplicated by the
  // independent number row, Android ImeKeyLabels.secondary) while keeping the
  // hint string as the live swipe-up/long-press gesture target.
  @Prop hideHint: boolean = false
  // HM-V3: enable Android-style long-press choice strip ([UPPER, secondary, lower]).
  @Prop slideChoices: boolean = false
  @Prop preview: boolean = false
  @Prop edge: number = 0
  @Prop shiftState: number = -1
  @Prop language: boolean = false
  @Prop punctuation: boolean = false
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
    this.showModeOverlay()
  }
  private closeFloat(): void {
    this.modeOpen = false
    this.hideModeOverlay()
    // Swallow the remainder of the dismissing gesture if its Down/Up still
    // bubbles to this key's root onTouch.
    this.modeGuardUntil = Date.now() + 400
  }
  private modeOverlayArgs(): ModeFloatOverlayArgs {
    const args = new ModeFloatOverlayArgs()
    args.currentKeyboard = this.currentKeyboard
    args.cardWidth = this.modeFloatWidth()
    args.cardHeight = this.modeFloatHeight()
    args.cardX = this.modeFloatX()
    args.cardY = Math.max(0, this.anchorTop - args.cardHeight - 8)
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
      this.overlayContent = undefined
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
        if (this.capPressed) { this.modeOpen = false; this.hideModeOverlay() }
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
  @LocalStorageProp('keyFontSize') preferredFont: number = 22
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
    if (Number.isFinite(top)) this.anchorTop = top
    if (Number.isFinite(left)) this.anchorLeft = left
    this.anchorWidth = Number(area.width)
    if (Number.isFinite(h) && h > 0) this.anchorHeight = h
    this.arbiter?.register(this.code, area, (active: boolean, secondary: boolean) => {
      this.pressed = active
      this.alternate = secondary ? this.hint : ''
    }, () => {
      if (!this.consumeChoice()) this.tap()
    }, () => {
      if (this.consumeChoice()) return
      if (this.hold && this.swipe) session.actorLiteral(this.hold)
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
    return { radius: this.numeric ? 1.5 : 1, type: ShadowType.COLOR, color: tint, offsetX: 0, offsetY: this.numeric ? 0.5 : 1 }
  }

  private capStroke(): ResourceColor {
    if (this.flat) return Color.Transparent
    if (this.pressed) return '#55FFFFFF'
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
    return Math.max(18, Math.min(26, Math.round(23 * scale)))
  }
  private glyphSize(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.scaled(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : this.labelSize
    // HM-W2: tighten the primary glyph on every cap (letters, digits, words,
    // punctuation) so the keys read refined instead of oversized.
    // HM-X3: Xiaoyi-style slightly smaller glyphs — 10% down from the design
    // size (was 6%).
    // Keep the default tablet metrics and command icons intact. Compact
    // floating caps reserve room for their secondary symbol above the letter.
    const ratio = this.code ? this.preferredFont / 22 : 1
    const factor = this.compactHint() && this.showSecondary() ? Math.min(1.05, ratio) : ratio
    return Math.round(base * 0.9 * factor * 10) / 10
  }
  private compactHint(): boolean {
    return !!this.code && !this.legend && ((this.glyphScale > 0 && this.glyphScale < 0.85) ||
      (this.keyWidth > 0 && this.keyWidth < 34))
  }
  private hintSize(): number {
    if (this.compactHint()) return 10
    return this.glyphScale > 0 ? ImeMetrics.hintFor(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.HINT
  }
  private hintInset(): number {
    return this.glyphScale > 0 ? ImeMetrics.hintInset(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 4.5
  }
  // HM-X2: space trough width follows the measured cap so a narrow split
  // space key never clips while a full-width key shows a substantial trough.
  private spaceTroughWidth(): number {
    if (!(this.keyWidth > 0)) return SPACE_PATH_BOX_W
    return Math.max(42, Math.min(96, this.keyWidth * 0.86))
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
    const text = this.alternate || this.label
    if (text.length > 1) return '15vp'
    const code = text.charCodeAt(0)
    return code >= 48 && code <= 57 ? '22vp' : '25vp'
  }

  /** Android sizes the popup as keyWidth + 72 design units and leaves a gap above the cap. */
  private popupWidth(): number {
    return this.keyWidth > 0 ? Math.max(48, this.keyWidth + 24) : 52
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
    return this.isCjkPunctuation() ? this.glyphSize() * 0.3 : 0
  }

  private punctuationInkY(): number {
    // One rule for both languages: ink centre a touch below cap centre.
    return this.glyphSize() * 0.14
  }

  /** Width of the self-drawn mode float (kept from the old bindPopup width). */
  private modeFloatWidth(): number { return Math.min(244, this.windowSize()[0] - 16) }

  /**
   * HM-Q1: float height that fits above this bottom-row cap. The IME window
   * top is near y=0, so the room above the anchor is anchorTop minus the
   * 8vp top margin and the 8vp gap above the cap. Raised from the old
   * 380vp cap / 160vp floor (user test: the float was too short and the
   * input-method list at the top was unreadable): now up to 560vp, and
   * the floor only binds on genuinely short panels where the window
   * itself leaves less room.
   */
  private modeFloatHeight(): number {
    const room: number = this.anchorTop > 12 ? Math.floor(this.anchorTop - 16) : 480
    return Math.max(180, Math.min(560, room))
  }

  // HM-V3: Android long-press choices for a letter key:
  // [UPPERCASE, secondary symbol/digit, lowercase] (duplicates removed).
  private choiceAlternatives(): string[] {
    const base: string = this.code.length === 1 ? this.code : this.label
    const items: string[] = []
    const upper: string = base.toUpperCase()
    const lower: string = base.toLowerCase()
    if (upper) items.push(upper)
    if (this.hint && !items.includes(this.hint)) items.push(this.hint)
    if (lower && !items.includes(lower)) items.push(lower)
    return items
  }

  private choiceCellWidth(): number { return 48 }

  private choiceLeftWindow(): number {
    const total: number = Math.max(1, this.choiceItems.length) * this.choiceCellWidth()
    const screenW: number = this.windowSize()[0]
    // HM-V3: Android anchors the choice bubble on the finger's DOWN x
    // (capture.x), so sliding left/right is symmetric from where the user
    // pressed instead of drifting from the key's geometric centre.
    const centre: number = this.choiceStartX > 0 ? this.choiceStartX : this.anchorLeft + this.anchorWidth / 2
    const maxLeft: number = Math.max(8, screenW - total - 8)
    return Math.max(8, Math.min(centre - total / 2, maxLeft))
  }

  private choiceShiftX(): number {
    // Positioned relative to the key's centre (position x:'50%'), but the
    // card itself is centred on the down point.
    const keyCentre: number = this.anchorLeft + this.anchorWidth / 2
    return this.choiceLeftWindow() - keyCentre
  }

  // Mirrors Android movePointer's choice selection: spring back to the middle
  // item near the original key, otherwise pick the cell under the finger;
  // leaving the bubble/corridor cancels the commit (-1).
  private choiceSelection(x: number, y: number): number {
    const count: number = this.choiceItems.length
    if (count <= 0) return -1
    if (Math.abs(x - this.choiceStartX) <= 8 && Math.abs(y - this.choiceStartY) <= 8) {
      return Math.floor(count / 2)
    }
    const cell: number = this.choiceCellWidth()
    const left: number = this.choiceLeftWindow()
    const top: number = this.anchorTop - 52
    const keyBottom: number = this.anchorTop + (this.anchorHeight > 0 ? this.anchorHeight : 44)
    const bottom: number = Math.max(keyBottom + 24, top + cell + 64)
    if (x < left || x >= left + count * cell || y < top - 32 || y > bottom) return -1
    return Math.max(0, Math.min(count - 1, Math.floor((x - left) / cell)))
  }

  private openChoice(): void {
    const items: string[] = this.choiceAlternatives()
    if (items.length <= 1) return
    this.choiceItems = items
    this.choiceSelect = Math.floor(items.length / 2)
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
          if (e.type === TouchType.Down || e.type === TouchType.Up) { this.closeFloat() }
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
      .width(this.modeFloatWidth()).height(this.modeFloatHeight())
      .backgroundColor(ImeTheme.elevated)
      .borderRadius(14)
      .border({ width: 0.5, color: ImeTheme.separator })
      // Flat card: explicitly no shadow anywhere on the float.
      .shadow({ radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
      .hitTestBehavior(HitTestMode.Default)
      .position({ x: this.modeFloatX(), y: this.anchorTop - this.modeFloatHeight() - 8 })
    }
    // HM-S1: the layer itself spans the whole IME window (translated to the
    // window origin) so both the card and the backdrop sit inside their
    // parent's bounds instead of overflowing the key's own hit box.
    .width(this.windowSize()[0]).height(this.windowSize()[1])
    .position({ x: -this.anchorLeft, y: -this.anchorTop })
    .clip(false)
  }

  private ink(): ResourceColor {
    return this.color === '#1CC58E' || this.numericEnter ? $r('app.color.ime_accent_foreground') : ImeTheme.label
  }

  private secondaryInk(): ResourceColor {
    return ImeTheme.secondary
  }

  private centeredHint(): boolean {
    return !!this.code && !this.legend && (this.compactHint() || this.glyphScale >= 0.85)
  }
  @State deleteSteps: number = -1
  private dragging: boolean = false
  private startX: number = 0
  private owner: number = -1
  private repeatDelete(): void {
    if (!this.pressed || this.owner !== session.bindingVersion() || !session.ownsDeletePress(this.deleteToken)) {
      this.finish(true)
      return
    }
    this.consumed = true
    session.backspace(true)
    this.armHold(75, () => this.repeatDelete())
  }
  private holdEpoch: number = 0
  private deleteToken: number = -1
  private voiceToken: number = -1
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
      const owned = session.ownsDeletePress(this.deleteToken)
      this.deleteToken = -1
      if (!owned) { this.deleteSteps = -1; return }
      session.endDeletePress()
    }
    if (this.deleteSteps >= 0) {
      if (!cancel && this.deleteSteps > 0 && this.live && imeStorage.get<boolean>('editorVerified') === true &&
        this.owner === session.bindingVersion()) {
        session.actorDeleteGesture(this.deleteSteps, true, false)
      }
      this.deleteSteps = -1
      return
    }
    if (this.dragging || this.owner !== session.bindingVersion()) return
    if (this.consumed && this.hold === 'voice') {
      if (!session.ownsVoiceHold(this.voiceToken)) return
      if (cancel) session.cancelVoiceHold()
      else session.releaseVoiceHold()
    } else if (!cancel && !this.consumed) { this.tapKey() }
  }

  aboutToDisappear(): void {
    this.cancelChoice()
    this.hideModeOverlay()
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
      this.ignoreGesture = this.modeOpen || Date.now() < this.modeGuardUntil
      if (this.ignoreGesture) return
    } else if (this.ignoreGesture) {
      if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
        this.ignoreGesture = false
        this.modeGuardUntil = 0
      }
      return
    }
    e.stopPropagation()
    if (e.type === TouchType.Cancel) { this.finish(true); return }
    if (e.touches.length > 1 && (this.hold === 'voice' || this.label === '⌫')) {
      activeHoldCancels.forEach((cancel: () => void) => cancel())
      return
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.pointer)
    if (!point) {
      if (this.pressed && this.label === '⌫') this.finish(true)
      return
    }
    if (this.pressed && this.label === '⌫' && (e.type === TouchType.Move || e.type === TouchType.Up)) {
      const x = point.windowX - this.startX
      const y = point.windowY - this.start
      // A swipe can only finish a recognized, verified left drag. In
      // particular, a displaced Up alone must never become a backspace.
      if ((this.deleteSteps >= 0 && (x > -20 || y > 48)) ||
        (Math.abs(x) >= 20 && (x > 0 || !this.live || this.consumed ||
          imeStorage.get<boolean>('editorVerified') !== true ||
          (e.type === TouchType.Up && this.deleteSteps < 0)))) {
        this.finish(true)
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
        this.deleteToken = session.beginDeletePress()
        this.armHold(this.delay, () => this.repeatDelete())
      } else if (this.hold === 'voice') {
        this.voiceToken = -1
        this.armHold(this.delay, () => {
          if (this.owner !== session.bindingVersion()) { this.finish(true); return }
          this.consumed = true
          this.voiceToken = session.beginVoiceHold()
        })
      }
    } else if (e.type === TouchType.Move && this.pressed) {
      if (this.owner !== session.bindingVersion()) { this.finish(true); return }
      const dx = point.windowX - this.startX
      const dy = point.windowY - this.start
      if (this.label === '⌫' && !this.consumed && this.live &&
        (this.deleteSteps >= 0 || (dx <= -20 && -dx > Math.abs(dy) * 1.3))) {
        this.disarmHold()
        this.deleteSteps = dy > 48 || dx > -20 ? 0 : Math.min(128, Math.floor(-dx / 20))
        return
      }
      if (this.hold === 'voice' && this.consumed && !this.dragging && session.ownsVoiceHold(this.voiceToken)) session.moveVoiceHold(dy)
      // A live overlay stroke owns the surface: the space row keeps its drag disabled.
      if (this.hold === 'voice' && !this.consumed && !this.inkStroke && Math.abs(dx) > 18 &&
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
      } else if (Math.abs(dx) > 8 || Math.abs(dy) > 8) this.disarmHold()
    } else if (e.type === TouchType.Up) {
      if (this.owner !== session.bindingVersion()) { this.finish(true); return }
      if (this.hold === 'voice' && this.consumed && !this.dragging && session.ownsVoiceHold(this.voiceToken)) session.moveVoiceHold(point.windowY - this.start)
      this.finish(false)
    }
  }

  @Builder face() {
    if (this.deleteSteps >= 0) {
      // HM-R5: explicit centre alignment so the delete-count label sits
      // strictly mid-cap both axes (not dependent on the outer Stack default).
      Stack({ alignContent: Alignment.Center }) {
        Text(this.deleteSteps ? `删${this.deleteSteps}词` : '取消').fontColor(this.ink()).maxLines(1)
          .fontFamily(IME_FONT)
          .minFontSize('9vp').maxFontSize('14vp').textAlign(TextAlign.Center)
      }.width('100%').height('100%')
    } else if (this.shiftState >= 0) {
      Stack({ alignContent: Alignment.Center }) {
        Column({ space: 2 }) {
          // HM-X2: 26x24 shift arrow (was 22x20) so the modifier reads at
          // the same weight as the enlarged arrow keys.
          Polygon().width(26).height(24).points([[13, 1], [25, 13], [19, 13], [19, 23], [7, 23], [7, 13], [1, 13]])
            .stroke(this.shiftState ? '#1CC58E' : this.ink()).strokeWidth(1.9)
            .fill(this.shiftState ? '#1CC58E' : Color.Transparent)
          if (this.shiftState === 2) { Rect().width(15).height(2.2).fill('#1CC58E') }
        }.alignItems(HorizontalAlign.Center).justifyContent(FlexAlign.Center)
      }.width('100%').height('100%')
    } else if (this.emojiGlyph) {
      Stack({ alignContent: Alignment.Center }) {
        ImeToolIcon({ glyph: 'kaomoji', iconSize: this.commandSize(), accent: true })
      }.width('100%').height('100%').accessibilityLevel('no')
    } else if (this.modeTap) {
      Image($r('app.media.ime_keyboard')).width(23).height(23).objectFit(ImageFit.Contain)
        .fillColor(this.ink()).hitTestBehavior(HitTestMode.None)
    } else if (this.language) {
      // Android renders 中/英 (never "EN"): the target language is named in Chinese.
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        Text() {
          Span(this.label === '中' ? '中' : '英').fontFamily(IME_FONT).fontWeight(FontWeight.Medium).fontColor(this.ink()).fontSize(`${this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE}vp`)
          Span(this.label === '中' ? '/英' : '/中').fontFamily(IME_FONT).fontColor(this.secondaryInk()).fontSize(`${this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE_SMALL, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE_SMALL}vp`)
        }.maxLines(1)
      }.width('100%').height('100%')
    } else if (this.label === '空格' && this.micSpace) {
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        if (this.sliding) {
          Text('◀ 移动光标 ▶').fontSize('12vp').fontFamily(IME_FONT).maxLines(1).fontColor(ImeTheme.accent)
        } else {
          Column({ space: 2 }) {
            SymbolGlyph($r('sys.symbol.mic')).fontSize(`${this.commandSize() - 2}vp`).fontColor([this.secondaryInk()])
            Row().width(28).height(2).borderRadius(1).backgroundColor(this.secondaryInk())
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
          .stroke(this.ink()).strokeWidth(2.4 * this.spaceTroughScale()).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.enterGlyph || this.label === '⌫') {
      Stack({ alignContent: Alignment.Center }) {
        if (!this.enterGlyph) {
          SymbolGlyph($r('sys.symbol.delete_left')).fontSize(`${this.commandSize()}vp`).fontColor([this.ink()])
        } else if (this.actionLabel === '搜索') {
          SymbolGlyph($r('sys.symbol.magnifyingglass')).fontSize(`${this.commandSize()}vp`).fontColor([this.ink()])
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
      }.width('100%').height('100%')
    } else {
      Stack({ alignContent: Alignment.Center }) {
        Row() {
          // Fixed line box (labelSize * 1.2) centred in the cap: narrow
          // ASCII marks (;, :, ?, *, ...) and full-width CJK share one
          // baseline rule, so the top-row ×/÷ and the ; : ? row sit on
          // the cap centre instead of floating by font metrics, and a
          // 中/英 flip cannot shift them.
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontFamily(IME_FONT).fontColor(this.ink()).maxLines(1).textAlign(TextAlign.Center)
            .lineHeight(this.glyphSize() * 1.2)
            .minFontSize(this.glyphScale > 0 ? `${Math.max(9, this.glyphSize() * 0.55)}vp` : '9vp').maxFontSize(`${this.glyphSize()}vp`).width('100%')
            .translate({ y: this.showSecondary() ? (this.compactHint() ? 5 : this.centeredHint() ? 4 * this.glyphScale : 2.2) : 0 })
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
        Text(item).fontSize('18vp')
          .fontFamily(IME_FONT)
          .fontWeight(i === this.choiceSelect ? FontWeight.Medium : FontWeight.Normal)
          .fontColor(i === this.choiceSelect ? $r('app.color.ime_popup_accent_foreground') : this.ink())
          .textAlign(TextAlign.Center).maxLines(1)
          .minFontSize('12vp').maxFontSize('18vp')
          .width(this.choiceCellWidth()).height(44)
          .backgroundColor(i === this.choiceSelect ? ImeTheme.accent : Color.Transparent)
          .borderRadius(10)
      }, (item: string, i: number) => `${i}-${item}`)
    }
    .width(this.choiceItems.length * this.choiceCellWidth()).height(44)
    .backgroundColor($r('app.color.ime_key_popup_background'))
    .borderRadius(14)
    .border({ width: 0.5, color: ImeTheme.separator })
    .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
    .position({ x: '50%', y: 0 })
    .translate({ x: this.choiceShiftX(), y: -52 })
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
      .translate({ y: this.pressed && !this.flat ? 1 : 0 })
      .onTouch((e: TouchEvent) => { if (e.type === TouchType.Down) this.capPressed = true })
      // HM-W2: tighter numeric cap inset (was 2 x 1.5vp), keeping the same
      // untouched hit box.
      .padding(this.numeric ? { left: 1, right: 1, top: 1, bottom: 1 } : { left: 0, right: 0, top: 0, bottom: 0 })
      if (this.preview && this.popup && this.pressed && !this.choiceOpen) {
        Text(this.alternate || this.label).fontSize(this.popupSize())
          .fontFamily(IME_FONT)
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
  @Prop wide: boolean = false
  // Kept for source compatibility with callers (ImeInk passes it): the
  // bottom-row enter cap is green on every surface now (HM-S1), so this prop
  // no longer changes the paint.
  @Prop enterAccent: boolean = false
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
    Row({ space: this.wide ? 8 : ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: this.wide ? 1.75 : 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      // The target language is named in Chinese (Android ImeKeyLabels): 中/英,
      // on the same grey function cap as 符号/键盘/123 (never the white letter cap).
      // HM-R5: tap-only language toggle — no long-press mode float here;
      // the adjacent 键盘 cap (modeTap) owns the mode switcher.
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1.1, glyphScale: this.keyScale(),
        tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, glyphScale: this.keyScale(), modeTap: true,
        currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), onResizeKeyboard: () => this.onResizeKeyboard(),
        tap: () => { this.panel = '' } })
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, glyphScale: this.keyScale(),
        tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: this.wide ? 2.65 : 2.8, glyphScale: this.keyScale(), hold: 'voice',
        tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, glyphScale: this.keyScale(),
        tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      // Tablet (wide) non-split full keyboard only: this row has 4 keys left
      // of the space bar but only 3 on the right, so the bar sat right of
      // centre. Insert the existing emoji entry (same kaomoji glyph and
      // '表情' panel route as the toolbar) between 。 and 123. Its weight
      // is exactly left-minus-right (4.95 - 4.0 = 0.95) at wide weights, so
      // the space bar recentres. Phone / split / T9 rows never pass wide
      // here, so they are unchanged.
      if (this.wide) {
        ImeKey({ label: '表情', emojiGlyph: true, color: '#BEC1C6', weight: 0.95, glyphScale: this.keyScale(),
          tap: () => { this.panel = '表情' } })
      }
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      // Same neutral command cap as the split keyboard.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: this.wide ? 1.75 : 1.9, glyphScale: this.keyScale(), enterGlyph: true,
        color: '#BEC1C6',
        tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

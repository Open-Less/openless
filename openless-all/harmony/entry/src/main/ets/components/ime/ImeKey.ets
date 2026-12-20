import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice, IME_MODES, IME_FORM_IDS } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'
import { panelLayout } from '../../inputmethod/PanelLayout'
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
const SPACE_PATH_COMMANDS: string = 'M6 10 V14 A5 5 0 0 0 11 19 H65 A5 5 0 0 0 70 14 V10'
// hm-icons: 键盘切换(modeTap)键面经纬网地球,24 网格与工具 system/modes 同坐标
// (安卓 ImeIcons.kt:69)。键面小盒内用 scalePathCommands 等比缩放(px 坐标)。
const MODE_GLOBE_COMMANDS: string = 'M3 12 A9 9 0 1 0 21 12 A9 9 0 1 0 3 12 Z M8 12 A4 9 0 1 0 16 12 A4 9 0 1 0 8 12 Z M3 12 H21 M5 7 H19 M5 17 H19'
const ENTER_PATH_COMMANDS: string = 'M36 3.5 V16.5 A6.5 6.5 0 0 1 29.5 23 H4 M11.5 15.5 L4 23 L11.5 30.5'
const DELETE_PATH_COMMANDS: string = 'M12.5 2 H37.5 V28 H12.5 L2.5 15 Z M21 9.5 L30 20.5 M30 9.5 L21 20.5'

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
  slideMode: string = ''
  slideForm: string = ''
  onChoose: (id: string) => void = (id: string) => {}
  onClose: () => void = () => {}
  onResize: () => void = () => {}
  onSlide: (mode: string, form: string) => void = (_m: string, _f: string) => {}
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
      slideMode: args.slideMode,
      slideForm: args.slideForm,
      onChooseMode: (id: string) => args.onChoose(id),
      onClose: () => args.onClose(),
      onResize: () => args.onResize(),
      onSlide: (mode: string, form: string) => args.onSlide(mode, form)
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
  // slide: short tap toggles the language; hold or swipe up opens the mode
  // float (ImeModeSwitcher) and the same finger keeps sliding over it to
  // move the highlight — release commits, no movement stays open for a tap.
  // The dedicated 键盘MODE cap (modeTap) remains a plain tap opener.
  @Prop modeChoice: boolean = false
  @Prop modeTap: boolean = false
  @Prop currentKeyboard: string = '全键'
  chooseMode: (id: string) => void = () => {}
  onChoice: (value: string) => void = (value: string) => {}
  onResizeKeyboard: () => void = () => {}
  @State modeOpen: boolean = false
  // Slide-to-select highlight driven by the finger that opened the float.
  @State slideModeSel: string = ''
  @State slideFormSel: string = ''
  private slidePointer: number = -1
  private slideDownX: number = 0
  private slideDownY: number = 0
  private slideMoved: boolean = false
  private slideLong: boolean = false
  private slideTimer: number = -1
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
    if (!this.modeOpen) { this.slideModeSel = ''; this.slideFormSel = '' }
    this.modeOpen = true
    this.showModeOverlay()
  }

  private modeSlideHit(x: number, y: number): boolean {
    const cardX: number = this.modeFloatX()
    const cardY: number = Math.max(0, this.anchorTop - this.modeFloatHeight() - 8)
    const w: number = this.modeFloatWidth()
    const relY: number = y - cardY
    const relX: number = x - cardX
    let mode: string = ''
    let form: string = ''
    const modeH: number = IME_MODES.length * 30
    if (relX >= 8 && relX < w - 8 && relY >= 8 && relY < 8 + modeH) {
      const idx: number = Math.floor((relY - 8) / 30)
      if (idx >= 0 && idx < IME_MODES.length) mode = IME_MODES[idx]
    }
    if (!mode) {
      const formTop: number = this.modeFloatHeight() - 64
      if (relX >= 8 && relX < w - 8 && relY >= formTop && relY < formTop + 56) {
        const idx: number = Math.floor((relX - 8) / ((w - 16) / IME_FORM_IDS.length))
        if (idx >= 0 && idx < IME_FORM_IDS.length) form = IME_FORM_IDS[idx]
      }
    }
    if (mode !== this.slideModeSel || form !== this.slideFormSel) {
      this.slideModeSel = mode
      this.slideFormSel = form
      if (this.modeOpen) this.showModeOverlay()
    }
    return mode.length > 0 || form.length > 0
  }

  private commitSlide(): boolean {
    if (this.slideModeSel) { const id: string = this.slideModeSel; this.closeFloat(); this.chooseMode(id); return true }
    if (this.slideFormSel) { this.closeFloat(); this.chooseForm(this.slideFormSel); return true }
    return false
  }

  private chooseForm(id: string): void { panelLayout.select(id) }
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
    args.slideMode = this.slideModeSel
    args.slideForm = this.slideFormSel
    args.onSlide = (_m: string, _f: string) => {}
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
  // Stroke panel keys are flat, wider-radius caps (ImeActionButton), not keycaps.
  @Prop flat: boolean = false
  @Prop radius: number = ImeMetrics.RADIUS
  // HM-X3: Xiaoyi-style letter caps — painted slightly shorter vertically
  // (92% of the row, centred by the untouched full-height hit box), so the
  // letter rows need not align strictly with the bigger command keys.
  @Prop compactCap: boolean = false
  // The numeric layer's return-to-main-keyboard key carries the green accent
  // cap (HM-Fix-3); the enter key beside it stays a plain cap.
  @Prop numericEnter: boolean = false
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('keyPopup') popup: boolean = true
  @LocalStorageProp('secondaryPreview') showHint: boolean = true
  // HM-FONT: user's key font size (20/22/24/26). @LocalStorageProp gives
  // the one-way LocalStorage -> component sync (SDK common.d.ts), so a
  // settings change re-renders every cap live; default 22 = scale 1.0.
  @LocalStorageProp('keyFontSize') keyFontSize: number = 22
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
    // [hfix] onAreaChange 量化守卫：浮点 sub-vp 抖动下无条件写多个
    // @State（keyWidth/anchorTop/Left/Width/Height）并每次向 arbiter
    // 重新 register，会触发重排→新 area→再写的自反馈抖动。几何变化
    // <0.5vp 且已注册过则直接跳过（真实尺寸/位置变化必 >=0.5vp）。
    // 首次注册（anchorWidth==0）不受影响。
    const nw: number = Number(area.width)
    const nh: number = Number(area.height)
    const nx: number = Number(area.globalPosition.x)
    const ny: number = Number(area.globalPosition.y)
    if (this.anchorWidth > 0 && Number.isFinite(nw) && Number.isFinite(nh) &&
      Number.isFinite(nx) && Number.isFinite(ny) &&
      Math.abs(nw - this.keyWidth) < 0.5 && Math.abs(nh - this.anchorHeight) < 0.5 &&
      Math.abs(nx - this.anchorLeft) < 0.5 && Math.abs(ny - this.anchorTop) < 0.5) return
    this.keyWidth = nw
    // HM-V3: Area widths and globalPosition are already vp (same coordinate
    // system ImeTouchArbiter uses for hit testing). Dividing by density made
    // the anchor 3x too small on real devices, shifting the float/backdrop
    // off the window and breaking its hit region.
    const top: number = Number(area.globalPosition.y)
    const left: number = Number(area.globalPosition.x)
    if (Number.isFinite(top)) this.anchorTop = top
    if (Number.isFinite(left)) this.anchorLeft = left
    this.anchorWidth = Number(area.width)
    const h: number = Number(area.height)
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
    return { radius: this.numeric ? 1.5 : 3, type: ShadowType.COLOR, color: tint, offsetX: 0, offsetY: this.numeric ? 0.5 : 1 }
  }

  private capStroke(): ResourceColor {
    if (this.flat) return Color.Transparent
    if (this.pressed) return '#55FFFFFF'
    return this.function() ? $r('app.color.ime_function_stroke') : ImeTheme.stroke
  }

  // HM-W2: shave half a vp off the corner radius so the caps feel tighter.
  private capRadius(): number { return Math.max(4, this.radius - 0.5) }

  // Effective primary-glyph size: the call site's labelSize scaled by the
  // keyboard height. minFontSize in the faces below stays a hard floor.
  // HM-Q2: drawn enter/delete glyph scale — the keyboard-height scale with
  // a floor, so the enlarged glyphs never shrink away on a short keyboard.
  // glyphScale 0 (legacy call sites with no height) keeps the design size.
  private glyphScaleOf(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.glyphScaleFor(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 1
    // HM-X3 (revised): the +18% boost made the drawn delete/enter icons
    // dominate every cap; back to the plain height-scaled base so the two
    // command keys sit at a calm size next to the letter caps.
    return base
  }
  // User key-font-size multiplier (key_font_size 20/22/24/26 -> 0.82/1/1.09/1.18)
  // from the @LocalStorageProp above, so a settings change re-renders every
  // cap on the next frame without rebuilding the keyboard tree; the corner
  // hint (hintSize/hintInset) intentionally does NOT take this multiplier.
  private fontScale(): number {
    return ImeMetrics.keyFontScale(this.keyFontSize)
  }
  private glyphSize(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.scaled(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : this.labelSize
    // HM-W2: tighten the primary glyph on every cap (letters, digits, words,
    // punctuation) so the keys read refined instead of oversized.
    // HM-X3: Xiaoyi-style slightly smaller glyphs — 10% down from the design
    // size (was 6%).
    // HM-FONT: user's key-font-size setting scales the primary glyph only;
    // 22 (standard) is exactly 1.0 so the default rendering is unchanged.
    // Font task: clamp against the measured cap so 特大 never clips a
    // narrow/small cap (split thumb halves, short rows); wide caps and
    // unmeasured legacy calls are unchanged. Hint badge untouched.
    const want: number = Math.round(base * 0.9 * this.fontScale() * 10) / 10;
    return ImeMetrics.clampGlyphForCap(want, this.keyWidth, this.anchorHeight, this.label.length);
  }
  // Font task: attribute-animation duration for font-size transitions on
  // the primary glyph (SDK CommonMethod.animation, common.d.ts). Honours
  // the global reduceMotion switch the settings preview already uses.
  private fontAnim(): AnimateParam {
    return { duration: AppStorage.get<boolean>('reduceMotion') ? 0 : 120, curve: Curve.EaseOut };
  }
  private hintSize(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.hintFor(this.labelSize, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.HINT
    // jlayh: real-cap fit — the badge tracks the MEASURED cap (onAreaChange,
    // SDK common.d.ts:21756-21772), not height alone. A narrow thumb-half
    // cap (45% half ÷ 3 cols ≈ 15% of screen) must shrink its badge so it
    // never rivals the primary glyph; a wide cap keeps the height scale.
    if (!(this.keyWidth > 0)) return base
    const fitW: number = this.keyWidth * 0.38
    const fitH: number = this.anchorHeight > 0 ? this.anchorHeight * 0.34 : base
    return Math.max(5.5, Math.min(base, Math.round(Math.min(fitW, fitH) * 10) / 10))
  }
  private hintInset(): number {
    const base: number = this.glyphScale > 0 ? ImeMetrics.hintInset(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 4.5
    // Keys-1 anti-overlap: the right/top inset is relative to the *cap*
    // (Android draws the badge at w-4.5dp, top 2.8dp inside THIS key's
    // paint rect). On a narrow measured cap (split thumb halves) the
    // scaled 9vp inset alone would push a long badge (wubi legend) over
    // the primary glyph, so clamp the inset to the measured cap box:
    // never inset more than 35% of the cap width.
    if (!(this.keyWidth > 0)) return base
    return Math.min(base, Math.round(this.keyWidth * 0.35 * 10) / 10)
  }
  /** Keys-1: height scale of this cap (1 = legacy static calls). */
  private badgeScale(): number {
    return this.glyphScale > 0 ? ImeMetrics.scaleFor(this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 1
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
  // hm-icons: modeTap 地球键面尺寸——随键盘高缩放(glyphScaleOf 0.85 地板与回车/删除同源),钳在键高约 62% 内不溢出窄键。
  private modeGlobeSize(): number {
    const base: number = 24 * this.glyphScaleOf()
    const capped: number = this.anchorHeight > 0 ? this.anchorHeight * 0.62 : base
    return Math.min(base, Math.max(15, capped))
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

  /** Android key popup: one large glyph, smaller for digits, smallest for words.
   *  Keys-1: sizes scale with the keyboard height (Android: glyph 70/82/78*f
   *  scale vs 44*scale for words in PreviewBubble.onDraw) instead of three
   *  fixed vp constants that stayed put while the caps grew/shrank. */
  private popupSize(): string {
    const text = this.alternate || this.label
    const s: number = this.badgeScale()
    if (text.length > 1) return `${Math.round(15 * s * 10) / 10}vp`
    const code = text.charCodeAt(0)
    const base: number = code >= 48 && code <= 57 ? 22 : 25
    // jlayh: cap the popup glyph by the measured cap box so a narrow
    // thumb cap cannot paint a full-width bubble glyph (Android scales
    // its preview by keyWidth). Unmeasured caps keep the height scale.
    const scaled: number = base * s
    if (!(this.keyWidth > 0)) return `${Math.round(scaled * 10) / 10}vp`
    const fit: number = Math.min(scaled, this.keyWidth * 0.72, this.anchorHeight > 0 ? this.anchorHeight * 0.62 : scaled)
    return `${Math.max(9, Math.round(fit * 10) / 10)}vp`
  }

  /** Android sizes the popup as keyWidth + 72 design units and leaves a gap above the cap. */
  private popupWidth(): number {
    if (!(this.keyWidth > 0)) return 52 * this.badgeScale()
    // jlayh: box tracks the measured cap; the +24vp grows with the cap so
    // a narrow thumb cap gets a proportionally smaller bubble (was a
    // fixed 48vp floor that overflowed a ~55vp thumb cap's neighbours).
    return Math.max(36 * this.badgeScale(), this.keyWidth + 24 * this.badgeScale())
  }
  /** Keys-1: preview box height follows the same height scale: 32vp design,
   *  and the -45 translate becomes -(height+13) so the box bottom stays a
   *  fixed 13vp gap above the cap top at every keyboard height. */
  private popupHeight(): number { return Math.round(32 * this.badgeScale() * 10) / 10 }
  private popupGap(): number { return Math.round(13 * this.badgeScale() * 10) / 10 }
  /** Keys-1 anti-clip: translate X (relative to this cap) that keeps the
   *  preview box inside the window. Android clamps preview.x to
   *  [0, width-popupWidth]; here the box is anchored inside the cap, so
   *  the unclamped offset is shifted by the measured cap window X.
   *  `edge` (+1 left column / -1 right column) is honoured first, then the
   *  window clamp (8vp margins, same as modeFloatX) wins so the box can
   *  never spill off-screen or over the neighbour on either side. */
  private popupShiftX(): number {
    const w: number = this.popupWidth()
    const aligned: number = this.alternate ? -w : -w / 2
    const desired: number = aligned + this.edge * 14
    if (!(this.anchorWidth > 0) || !(this.anchorLeft >= 0)) return desired
    const screenW: number = this.windowSize()[0]
    const winLeft: number = this.anchorLeft + desired
    const maxLeft: number = Math.max(8, screenW - w - 8)
    if (winLeft >= 8 && winLeft <= maxLeft) return desired
    return Math.max(8, Math.min(winLeft, maxLeft)) - this.anchorLeft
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

  private choiceCellWidth(): number {
    // jlayh: hold-choice cells track the measured cap width (narrow thumb
    // caps get narrower cells) instead of a fixed 48vp that could spill.
    const base: number = 48 * this.badgeScale()
    if (!(this.keyWidth > 0)) return base
    return Math.max(30, Math.min(base, this.keyWidth * 0.95))
  }
  /** jlayh: choice bubble height/gap follow the measured cap height. */
  private choiceHeight(): number { return Math.round(44 * this.badgeScale() * 10) / 10 }
  private choiceLift(): number { return Math.round(-52 * this.badgeScale() * 10) / 10 }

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
    const top: number = this.anchorTop + this.choiceLift()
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

  // HM-Q1: the top-right swipe hint uses its own paler ink (ime_hint_secondary)
  // instead of the shared secondary, so it reads softer/smaller without
  // lightening every other secondary label (中/英 counterpart, mic, ...).
  private hintInk(): ResourceColor {
    return ImeTheme.hintSecondary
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
    } else if (!cancel && !this.consumed) { this.tapKey() }
    this.capPressed = false
  }

  aboutToDisappear(): void {
    this.cancelChoice()
    this.hideModeOverlay()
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
      if (this.arbiter) this.arbiter.unregister(this.regId())
      return
    }
    if (this.hold === 'voice') session.detachVoiceHold()
    if (this.arbiter) this.arbiter.unregister(this.regId())
    else if (!this.pressed) { clearTimeout(this.timer); this.timer = -1 }
    else this.finish(true)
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
    if (e.type === TouchType.Cancel) {
      clearTimeout(this.slideTimer)
      this.slidePointer = -1
      this.finish(true)
      return
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.pointer || p.id === this.slidePointer) // slidePointer: the finger that opened the float keeps tracking after pressed/pointer reset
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
      if (this.modeChoice) {
        this.slidePointer = point.id
        this.slideDownX = point.windowX
        this.slideDownY = point.windowY
        this.slideMoved = false
        this.slideLong = false
        this.slideModeSel = ''
        this.slideFormSel = ''
        clearTimeout(this.slideTimer)
        this.slideTimer = setTimeout(() => {
          if (this.slidePointer !== point.id || this.owner !== session.bindingVersion()) return
          this.slideLong = true
          this.consumed = true
          this.pressed = false
          this.pointer = -1
          this.openMode()
        }, Math.max(200, Math.min(1000, this.delay)))
      }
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
      if (this.modeChoice && this.slidePointer === point.id) {
        const sdx = point.windowX - this.slideDownX
        const sdy = point.windowY - this.slideDownY
        if (Math.abs(sdx) > 8 || Math.abs(sdy) > 8) this.slideMoved = true
        if (!this.modeOpen && sdy < -10 && -sdy >= Math.abs(sdx) * 0.45) {
          clearTimeout(this.slideTimer)
          this.slideLong = true
          this.consumed = true
          this.pressed = false
          this.pointer = -1
          this.openMode()
        }
        if (this.modeOpen) this.modeSlideHit(point.windowX, point.windowY)
        return
      }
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
    } else if (e.type === TouchType.Move && this.modeOpen && this.slidePointer === point.id) {
      // Float already open (long-press fired): keep tracking the same finger.
      if (Math.abs(point.windowX - this.slideDownX) > 8 || Math.abs(point.windowY - this.slideDownY) > 8) {
        this.slideMoved = true
      }
      this.modeSlideHit(point.windowX, point.windowY)
    } else if (e.type === TouchType.Up) {
      if (this.modeChoice && this.slidePointer === point.id) {
        const wasLong: boolean = this.slideLong
        const wasMoved: boolean = this.slideMoved ||
          Math.abs(point.windowX - this.slideDownX) > 8 || Math.abs(point.windowY - this.slideDownY) > 8
        const upSwipe: boolean = point.windowY - this.slideDownY < -10 &&
          -(point.windowY - this.slideDownY) >= Math.abs(point.windowX - this.slideDownX) * 0.45
        clearTimeout(this.slideTimer)
        this.slidePointer = -1
        if (wasLong || upSwipe) {
          if (this.modeOpen) this.modeSlideHit(point.windowX, point.windowY)
          const committed: boolean = this.modeOpen && this.commitSlide()
          if (!committed) {
            // No movement / no hit cell: keep the float open for a tap.
            if (!this.modeOpen) this.openMode()
            else if (wasMoved) { this.slideModeSel = ''; this.slideFormSel = ''; if (this.modeOpen) this.showModeOverlay() }
          }
          this.pressed = false
          this.pointer = -1
          return
        }
        if (wasMoved) { this.pressed = false; this.pointer = -1; return }
      }
      this.finish(false)
    }
  }

  @Builder face() {
    if (this.modeTap) {
      // hm-icons: 键盘切换键面改经纬网地球(仅绘制,滑选/模式浮层/无障碍文案不变)。此前底行键一直显示文字「键盘」,与本轮“地球”要求不符。路径坐标 px(SDK path.d.ts:172 commands,SVG px),24 网格等比缩放进键面盒;线宽 1.35vp 与工具图标减细后同族(1.25vp 基准,键面略放大保证可读)。
      Stack({ alignContent: Alignment.Center }) {
        Path().width(this.modeGlobeSize()).height(this.modeGlobeSize())
          .commands(scalePathCommands(MODE_GLOBE_COMMANDS, this.getUIContext().vp2px(this.modeGlobeSize() / 24)))
          .stroke(this.ink()).strokeWidth(1.35 * this.glyphScaleOf()).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.deleteSteps >= 0) {
      // HM-R5: explicit centre alignment so the delete-count label sits
      // strictly mid-cap both axes (not dependent on the outer Stack default).
      Stack({ alignContent: Alignment.Center }) {
        Text(this.deleteSteps ? `删${this.deleteSteps}词` : '取消').fontColor(this.ink()).maxLines(1)
          .fontFamily(IME_FONT)
          .minFontSize('9vp').maxFontSize(`${Math.round(14 * this.fontScale() * 10) / 10}vp`).textAlign(TextAlign.Center).animation(this.fontAnim())
      }.width('100%').height('100%')
    } else if (this.shiftState >= 0) {
      Stack({ alignContent: Alignment.Center }) {
        Column({ space: 2 }) {
          // HM-X2: 26x24 shift arrow (was 22x20) so the modifier reads at
          // the same weight as the enlarged arrow keys.
          Polygon().width(26).height(24).points([[13, 1], [25, 13], [19, 13], [19, 23], [7, 23], [7, 13], [1, 13]])
            .stroke(this.shiftState ? '#1CC58E' : this.ink()).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE)
            .fill(this.shiftState ? '#1CC58E' : Color.Transparent)
          if (this.shiftState === 2) { Rect().width(15).height(2.2).fill('#1CC58E') }
        }.alignItems(HorizontalAlign.Center).justifyContent(FlexAlign.Center)
      }.width('100%').height('100%')
    } else if (this.language) {
      // Android renders 中/英 (never "EN"): the target language is named in Chinese.
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        Text() {
          Span(this.label === '中' ? '中' : '英').fontFamily(IME_FONT).fontWeight(FontWeight.Medium).fontColor(this.ink()).fontSize(`${Math.round((this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE) * this.fontScale() * 10) / 10}vp`)
          Span(this.label === '中' ? '/英' : '/中').fontFamily(IME_FONT).fontColor(this.secondaryInk()).fontSize(`${Math.round((this.glyphScale > 0 ? ImeMetrics.scaled(ImeMetrics.LANGUAGE_SMALL, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : ImeMetrics.LANGUAGE_SMALL) * this.fontScale() * 10) / 10}vp`)
        }.maxLines(1)
      }.width('100%').height('100%')
    } else if (this.label === '空格' && this.micSpace) {
      // HM-R5: explicit centre alignment (see deleteSteps branch above).
      Stack({ alignContent: Alignment.Center }) {
        if (this.sliding) {
          Text('◀ 移动光标 ▶').fontSize('12vp').fontFamily(IME_FONT).maxLines(1).fontColor(ImeTheme.accent)
        } else {
          // HM-X2: mic glyph enlarged from 20vp to 24vp (scaled) so the
          // space bar's primary symbol stays clear on device.
          SymbolGlyph($r('sys.symbol.mic')).fontSize(`${Math.round((this.glyphScale > 0 ? ImeMetrics.scaled(24, this.glyphScale * ImeMetrics.DESIGN_KEY_HEIGHT) : 24) * this.fontScale() * 10) / 10}vp`).fontColor([this.secondaryInk()])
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
          .stroke(this.ink()).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE * this.spaceTroughScale()).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.enterGlyph) {
      // Standard enter arrow (↵), drawn, not text: down the right side, then
      // a leftward turn with an arrowhead pointing left at the foot.
      // HM-Q2: really enlarged and height-scaled. The Path viewBox is
      // ENTER_GLYPH_W x ENTER_GLYPH_H (31x24vp at scale 1, scaled by the
      // keyboard height with a 0.85 floor) and the old 26x20 box / 26x18
      // delete box are gone — labelSize never sized these drawn glyphs.
      // HM-R5: explicit centre alignment so the glyph is strictly centred
      // in the cap both axes (not dependent on the outer Stack default).
      Stack({ alignContent: Alignment.Center }) {
        // jicons: 40x34/2.8vp 巨框缩小——命令坐标域不变(36x..),仅渲染框
        // 30x25(ImeMetrics)与描边统一1.6*scale,scalePathCommands按新框
        // 等比缩放故路径不裁切;回退即改回Metrics两常数,逻辑不变。无已核实
        // 系统回车名(sys.symbol无keyboard-return已验证条目),保留自绘回退。
        Path().width(ImeMetrics.ENTER_GLYPH_W * this.glyphScaleOf()).height(ImeMetrics.ENTER_GLYPH_H * this.glyphScaleOf())
          .commands(scalePathCommands(ENTER_PATH_COMMANDS, this.getUIContext().vp2px(this.glyphScaleOf() * (ImeMetrics.ENTER_GLYPH_W / 40))))
          .stroke(this.ink()).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE * this.glyphScaleOf()).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round)
          .fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.label === '⌫') {
      // ImeTypingPanel.drawBackspaceIcon: outline arrow with an X, never a font glyph.
      // HM-Q2: viewBox DELETE_GLYPH_W x DELETE_GLYPH_H (31x22vp at scale 1),
      // height-scaled with the same 0.85 floor as the enter glyph.
      // HM-R5: explicit centre alignment so the delete icon is strictly
      // centred in the cap both axes (the bare Path previously relied on
      // the host Stack's default alignment).
      Stack({ alignContent: Alignment.Center }) {
        // jicons: 同回车——40x30/2.6vp 收至30x22/统一1.6*scale,命令域
        // 40x30不变按新框缩放,无裁切。系统trash是删文件语义非退格,不冒用。
        Path().width(ImeMetrics.DELETE_GLYPH_W * this.glyphScaleOf()).height(ImeMetrics.DELETE_GLYPH_H * this.glyphScaleOf())
          .commands(scalePathCommands(DELETE_PATH_COMMANDS, this.getUIContext().vp2px(this.glyphScaleOf() * (ImeMetrics.DELETE_GLYPH_W / 40))))
          .stroke(this.ink()).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE * this.glyphScaleOf()).fill(Color.Transparent)
      }.width('100%').height('100%')
    } else if (this.punctuation) {
      // HM-Q1: real font ink, never a drawn glyph. Both ，/, and 。/. share
      // ONE fixed-width box (punctuationBox), ONE pinned font size (no
      // min/maxFontSize auto-shrink that could differ per script), ONE
      // fixed 1.2x line box and ONE baseline rule, centred in the cap --
      // so flipping 中/英 cannot move the mark a single pixel. Only the
      // optical ink nudge differs (CJK ink sits lower-left of its advance).
      Stack({ alignContent: Alignment.Center }) {
        Row() {
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontFamily(IME_FONT).fontColor(this.ink()).maxLines(1).animation(this.fontAnim())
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
          Text(this.label).fontSize(`${this.glyphSize()}vp`).fontFamily(IME_FONT).fontColor(this.ink()).maxLines(1).animation(this.fontAnim()).textAlign(TextAlign.Center)
            .lineHeight(this.glyphSize() * 1.2)
            .minFontSize(this.glyphScale > 0 ? `${Math.max(9, this.glyphSize() * 0.55)}vp` : '9vp').maxFontSize(`${this.glyphSize()}vp`).width('100%')
            .translate({ y: this.showSecondary() ? 2.2 : 0 })
        }.width('100%').height('100%')
        if (this.showSecondary()) {
          // HM-Q1: swipe-up hint pulled in from the right edge (inset now
          // 9vp scaled, clear of the corner radius), sized at ~0.46x the
          // primary glyph (~9.2vp on a 20vp letter), and painted in the
          // paler hint ink. The min font floor matches hintSize()'s own
          // 8.5vp floor so the auto-shrink can never kick in differently.
          Text(this.hintText()).fontSize(`${this.hintSize()}vp`).fontFamily(IME_FONT).maxLines(1)
            .minFontSize(`${Math.max(6, this.hintSize() * 0.8)}vp`).maxFontSize(`${this.hintSize()}vp`)
            .fontColor(this.hintInk())
            .textAlign(TextAlign.End)
            .position({ x: '100%', y: 0 })
            .translate({ x: '-100%', y: this.hintInset() })
            .padding({ right: this.hintInset() })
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
        Text(item).fontSize(`${Math.round(18 * this.badgeScale() * 10) / 10}vp`)
          .fontFamily(IME_FONT)
          .fontWeight(i === this.choiceSelect ? FontWeight.Medium : FontWeight.Normal)
          .fontColor(i === this.choiceSelect ? $r('app.color.ime_popup_accent_foreground') : this.ink())
          .textAlign(TextAlign.Center).maxLines(1)
          .minFontSize(`${Math.max(8, Math.round(12 * this.badgeScale() * 10) / 10)}vp`).maxFontSize(`${Math.round(18 * this.badgeScale() * 10) / 10}vp`)
          .width(this.choiceCellWidth()).height(this.choiceHeight())
          .backgroundColor(i === this.choiceSelect ? ImeTheme.accent : Color.Transparent)
          .borderRadius(10)
      }, (item: string, i: number) => `${i}-${item}`)
    }
    .width(this.choiceItems.length * this.choiceCellWidth()).height(this.choiceHeight())
    .backgroundColor($r('app.color.ime_key_popup_background'))
    .borderRadius(14)
    .border({ width: 0.5, color: ImeTheme.separator })
    .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
    .position({ x: '50%', y: 0 })
    .translate({ x: this.choiceShiftX(), y: this.choiceLift() })
    .hitTestBehavior(HitTestMode.None)
  }

  build() {
    Stack() {
      // Soft micro-3D cap: one rounded cap with a blurred bottom shadow only.
      // Pressing sinks the cap 1vp and drops the shadow, so it reads as travel
      // rather than as a separate bar glued under the glyph.
      Stack() {
        this.face()
      }.width('100%').height(this.compactCap ? '92%' : '100%').borderRadius(this.capRadius()).backgroundColor(this.cap())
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
          .width(this.popupWidth()).height(this.popupHeight())
          .backgroundColor(this.alternate ? ImeTheme.accent : $r('app.color.ime_key_popup_background'))
          .borderRadius(this.alternate ? 11 : 5)
          .border({ width: 0.5, color: ImeTheme.separator })
          .shadow({ radius: 8, color: '#33000000', offsetY: 3 })
          // HM-Fix 上滑符号随键帽右上角定位：alternate 非空（上滑/长按符号
          // 预览）时预览框右缘对齐键帽右缘、悬于键帽上缘之上（右上角）；
          // 普通按压预览（label）保持原居中。
          .position({ x: this.alternate ? '100%' : '50%', y: 0 })
          .translate({ x: this.popupShiftX(), y: -(this.popupHeight() + this.popupGap()) })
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
    .accessibilityText(this.enterGlyph ? '回车' : this.modeTap ? '键盘模式，点击切换键盘模式' : this.language ?
      `${this.label}，切换语言` : this.label)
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
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      // The target language is named in Chinese (Android ImeKeyLabels): 中/英,
      // on the same grey function cap as 符号/键盘/123 (never the white letter cap).
      // slide: tap toggles language; hold/swipe-up opens the mode float and
      // the same finger slides over it (release commits, still opens for tap).
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1.1, glyphScale: this.keyScale(), modeChoice: true, currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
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
      // HM-S1: the 26-key main keyboard's enter cap is green again
      // (ImeTheme.accent via '#1CC58E'), carrying the drawn arrow glyph,
      // never a word (never "返回"). The host enterLabel only drives
      // accessibility text.
      // HM-X3: Xiaoyi-style bigger enter cap (weight 1.6 -> 1.9).
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.9, glyphScale: this.keyScale(), enterGlyph: true,
        color: '#1CC58E',
        tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
}

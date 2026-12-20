import { display, ComponentContent } from '@kit.ArkUI'
import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeInk } from './ImeInk'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeKey, ImeBottomRow } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

const ROOTS = '工戈 子耳 又巴 大石 月用 土寸 王五 目止 水小 日虫 口川 田车 山贝 已心 火米 之宀 金儿 白手 木丁 禾竹 立辛 女刀 人八 纟弓 言文 万能'.split(' ')
const FLYPY = 'a in ao ai e en eng ang ch·i an ing·uai iang·uang ian iao o·uo ie iu uan ong·iong ue·ve sh·u zh·ui ei ua·ia un ou'.split(' ')

/** photo_7 单手留白带的操作按钮参数（窗口级浮层，盖住宿主的旧留白带）。 */
class OneHandRailOverlayArgs {
  x: number = 0
  w: number = 0
  // 另一侧外缘留白带（键盘贴边侧 5+sidePad 的外边距），同样铺键盘底色。
  edgeX: number = 0
  edgeW: number = 0
  onEdit: () => void = () => {}
  onFlip: () => void = () => {}
  onFull: () => void = () => {}
}

@Builder
function oneHandOverlayButton(icon: ResourceStr, label: string, action: () => void) {
  Column({ space: 3 }) {
    Image(icon).width(22).height(22).objectFit(ImageFit.Contain)
    Text(label).fontSize(11).fontColor(ImeTheme.label).textAlign(TextAlign.Center).maxLines(1)
  }.width(46).constraintSize({ minHeight: 58 }).padding({ top: 9, bottom: 9 })
    .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .backgroundColor(Color.Transparent).borderRadius(23)
    .accessibilityText(label)
    .onClick(() => action())
}

@Builder
function oneHandRailOverlay(args: OneHandRailOverlayArgs) {
  Stack({ alignContent: Alignment.TopStart }) {
    // 单手模式左右外侧留白统一铺主题键盘底色，不再透出宿主背景。
    Column().width(args.edgeW).height('100%').backgroundColor(ImeTheme.keyboard)
      .position({ x: args.edgeX, y: 0 })
    Column({ space: 12 }) {
      oneHandOverlayButton($r('app.media.ime_keyboard'), '编辑键盘', () => args.onEdit())
      oneHandOverlayButton($r('app.media.ime_switch'), '切换方向', () => args.onFlip())
      oneHandOverlayButton($r('app.media.ime_standard'), '全键盘', () => args.onFull())
    }.width(args.w).height('100%')
      .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
      .backgroundColor(ImeTheme.keyboard).position({ x: args.x, y: 0 })
  }.width('100%').height('100%').hitTestBehavior(HitTestMode.None)
}

@Component
export struct ImeQwertyKeyboard {
  @Link panel: string
  @Link keyboard: string
  @Prop h: number = 44
  @Prop digits: boolean = true
  @LocalStorageProp('keyboardLayout') @Watch('refreshOverlay') layout: string = 'standard'
  // photo_7 单手：留白侧由 Insets/键盘宽度决定；auto 判定宿主是否已收窄：
  // 宿主已收窄时用窗口浮层接管留白带三键（盖住宿主旧的两键），未收窄时自行贴边
  // 收窄并在组件内画留白带。
  @LocalStorageProp('actorLeftHand') @Watch('refreshOverlay') leftHand: boolean = false
  @LocalStorageProp('onehandLeftInset') @Watch('refreshOverlay') leftInset: number = 0
  @LocalStorageProp('onehandRightInset') @Watch('refreshOverlay') rightInset: number = 0
  @LocalStorageProp('keyboardSideInset') @Watch('refreshOverlay') sideInset: number = 0
  @LocalStorageProp('keyboardWidth') @Watch('refreshOverlay') keyboardWidth: number = 0
  @State private compW: number = 0
  private railOverlay: ComponentContent<OneHandRailOverlayArgs> | undefined = undefined
  private overlayReady: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @LocalStorageProp('chinese') @Watch('resetCase') zh: boolean = true
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('preedit') draft: string = ''
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') distance: number = 26
  @LocalStorageProp('letterGestureMode') @Watch('cancelGesture') mode: string = 'NormalTap'
  private gridWidth: number = 0
  private pointer: number = -1
  private originX: number = 0
  private originY: number = 0
  private consumed: boolean = false
  private path: LivePoint[] = []
  private cancelGesture(): void {
    this.pointer = -1
    this.path = []
    this.consumed = false
    this.arbiter.cancel()
  }
  aboutToAppear(): void {
    this.overlayReady = true
    this.refreshOverlay()
  }
  aboutToDisappear(): void {
    this.cancelGesture()
    this.overlayReady = false
    this.removeRailOverlay()
  }
  private touch(e: TouchEvent): void {
    if (e.type === TouchType.Cancel) {
      if (this.pointer >= 0 || this.consumed) this.cancelGesture()
      else this.arbiter.touch(e, '', 0)
      return
    }
    const glide = this.live && this.mode === 'Glide'
    const cursor = this.live && this.mode === 'SwipeCursor'
    if ((glide || cursor) && this.gridWidth > 0) {
      if (e.touches.length > 1) {
        this.pointer = -1
        this.path = []
        if (this.consumed) { this.cancelGesture(); return }
      } else {
        const p = e.changedTouches[0]
        if (!p) return
        if (e.type === TouchType.Down) {
          this.pointer = p.id
          this.originX = p.x
          this.originY = p.y
          this.path = []
          this.consumed = false
        }
        if (p.id === this.pointer) {
          const dx = p.x - this.originX
          const dy = p.y - this.originY
          if (glide && this.path.length <= 256) {
            this.path.push({ x: Math.max(0, Math.min(1, p.x / this.gridWidth)),
              y: Math.max(0, Math.min(1, p.y / (this.h * 3 + 12))) })
          }
          if (!this.consumed && !this.arbiter.choosing(p.id) && (glide ? Math.abs(dx) + Math.abs(dy) > 24 :
            Math.abs(dx) > 18 && Math.abs(dx) > Math.abs(dy) * 1.3)) {
            this.arbiter.cancel()
            this.consumed = true
          }
          if (this.consumed && cursor) {
            const steps = Math.trunc(dx / 14)
            if (steps) { session.actorMoveCursor(steps); this.originX += steps * 14 }
          }
          const handled = this.consumed
          if (e.type === TouchType.Up) {
            if (handled && glide && this.path.length <= 256) session.submitActorGlide(this.path)
            this.path = []
            this.pointer = -1
            this.consumed = false
          }
          if (handled) return
        }
      }
    }
    // HM-V3: swipe-up must work on every 26-key letter, with or without the
    // independent number row. Android parity (ImeKeyLabels.secondary): the
    // number row hides only the duplicate painted digit legend; the gesture
    // still types its secondary digit/symbol. Passing 0 here disabled the
    // arbiter's entire secondary gesture whenever the digit row was visible.
    const swipeDistance = this.swipe && !glide ? this.distance : 0
    this.arbiter.touch(e, this.zh && !this.shift ? this.draft : '', swipeDistance, this.delay)
  }
  @State shift: number = 0
  // G2 #2.6 `shiftLock`: when on, shift never auto-releases to lower after
  // one key — a single tap toggles lower<->locked (caps), a second tap
  // releases. When off, the legacy cycle lower -> once -> locked holds.
  @LocalStorageProp('shiftLock') shiftLockOn: boolean = false
  @LocalStorageProp('connected') @Watch('resetCase') connected: boolean = false

  @LocalStorageProp('actorActive') @Watch('cancelGesture') live: boolean = false
  @LocalStorageProp('actorPro') pro: string = '{}'
  private legend(key: string): string {
    // Android ImeKeyLabels: code hints (wubi/flypy) take precedence; the
    // plain digit/symbol tip is rendered via `hint` and hidden with `hideHint`.
    const scheme = this.zh && this.live && this.pro ? session.actorProConfig().scheme : ''
    const index = key.charCodeAt(0) - 97
    if (scheme === 'wubi86') return ROOTS[index]
    if (scheme === 'flypy') return FLYPY[index]
    return ''
  }
  // HM-X2: the host passes h from its old-RowGap formula; compensate the
  // row height for the taller gutter so rows never overflow the body box.
  private keyRows(): number { return this.digits ? 5 : 4 }
  private rowHeight(): number {
    const rows = this.keyRows()
    const delta = (ImeMetrics.ROW_GAP - ImeMetrics.LEGACY_ROW_GAP) * (rows - 1) / rows
    return this.h - delta
  }
  private keyScale(): number { return ImeMetrics.scaleFor(this.rowHeight()) }
  private resetCase(): void {
    this.cancelGesture()
    // A locked caps (shift === 2) survives reconnect / language flips
    // only when the `shiftLock` setting allows it; one-shot (1) always
    // resets. Without the setting, behavior is exactly as before.
    if (!(this.shiftLockOn && this.shift === 2)) this.shift = 0
  }
  private changeCase(): void {
    if (this.zh && this.draft) { session.insert("'"); return }
    if (this.zh) {
      // Chinese path is a literal-capital toggle; `shiftLock` adds only
      // the English one-shot protection below (pinyin already latches).
      this.shift = this.shift === 2 ? 0 : 2
      return
    }
    if (this.shiftLockOn) {
      // Setting on: single tap goes straight to caps lock and the next
      // tap releases — no intermediate one-shot state to fall through.
      this.shift = this.shift === 2 ? 0 : 2
      return
    }
    // Setting off (legacy): English cycles lower → once → locked.
    this.shift = (this.shift + 1) % 3
  }
  private typeLetter(key: string): void {
    if (this.shift) session.actorLiteral(key.toUpperCase())
    else session.insert(key)
    // One-shot (1) always releases after a letter. With `shiftLock` on,
    // state 2 is caps lock and holds across letters; with it off, the
    // legacy path still releases a locked 2 after a letter only via the
    // shift key — unchanged from before (2 never auto-released here).
    if (this.shift === 1) this.shift = 0
  }
  // HM-V3: long-press choice commit (Android ImeLetterTouchPolicy
  // alternatives): uppercase letters go the literal-capital path, lowercase
  // letters type normally, and digits/symbols take the symbol path.
  private inputChoice(value: string): void {
    if (value.length === 1 && /^[A-Z]$/.test(value)) session.actorLiteral(value)
    else if (value.length === 1 && /^[a-z]$/.test(value)) session.insert(value)
    else session.insertSymbol(value)
    if (this.shift === 1) this.shift = 0
  }
  @Builder letters(keys: string, tips: string, slot: string) {
    ForEach(keys.split(''), (key: string, i: number) => {
      // HM-V3: `hint` is ALWAYS the live gesture target (swipe-up digit/symbol
      // and long-press choice). Keeping it empty for the top row when the
      // digit row was shown also killed the hold-secondary path (ImeKey's
      // holdSecondary is derived from hint). `hideHint` only hides the
      // duplicate painted legend, exactly like Android ImeKeyLabels.secondary.
      ImeKey({ label: this.zh || this.shift ? key.toUpperCase() : key,
        hint: tips[i],
        hideHint: this.digits && '1234567890'.includes(tips[i]),
        legend: this.legend(key), preview: true, slideChoices: true,
        onChoice: (value: string) => this.inputChoice(value),
        edge: keys === 'qwertyuiop' ? (i === 0 ? 1 : i === 9 ? -1 : 0) : 0, labelSize: ImeMetrics.LETTER,
        // r8-thumbH: in split/thumb the letter caps must match the digit,
        // bottom and Shift/Delete caps of the same half (all rowHeight()
        // tall); the 92% compact cap is the full-width letter treatment
        // only, otherwise Q-P/A-L/Z-M rows sit 8% shorter than 12345/67890
        // and the bottom row in the same half keyboard. photo_7 单手同样
        // 贴边收窄，字母键帽与数字行/底行等高（不压缩）。
        glyphScale: this.keyScale(), compactCap: !this.isSplit() && !this.isOneHand(),
        arbiter: this.arbiter, code: key, keyId: slot ? `${slot}:${key}` : key,
        tap: () => this.typeLetter(key) })
    })
  }
  // HM-W2: true thumb split — two independent half keyboards with a wide
  // centre gap (45% | 10% gap | 45%) for wide screens. The layout follows the
  // left/right hand split: qwert/asdfg/zxcv (+shift) vs yuiop/hjkl/bnm (+⌫).
  private isSplit(): boolean { return this.layout === 'split' }
  private isOneHand(): boolean { return this.layout === 'onehand' }
  private oneHandSelf(): boolean {
    if (!this.isOneHand()) return false
    const kw: number = Number(this.keyboardWidth || 0)
    return kw > 0 && this.compW > kw + 36
  }
  private oneHandColumnWidth(): number {
    const kw: number = Number(this.keyboardWidth || 0)
    return kw > 0 ? kw + 2 : Math.max(240, Math.min(420, this.compW * 0.68))
  }
  private measureArea(area: Area): void {
    const w: number = Number(area.width)
    if (w > 0 && Math.abs(w - this.compW) > 0.5) { this.compW = w; this.refreshOverlay() }
  }
  private removeRailOverlay(): void {
    const content = this.railOverlay
    this.railOverlay = undefined
    if (!content) return
    try { this.getUIContext().getOverlayManager().removeComponentContent(content) } catch (_) {}
  }
  private refreshOverlay(): void {
    const hostNarrowed: boolean = this.layout === 'onehand' && !this.oneHandSelf() && this.compW > 0
      && (this.leftInset > 0 || this.rightInset > 0)
    if (!this.overlayReady || !hostNarrowed) { this.removeRailOverlay(); return }
    let screenW: number = 0
    try { const s = display.getDefaultDisplaySync(); screenW = s.width / s.densityPixels } catch (_) {}
    const kw: number = Number(this.keyboardWidth || 0)
    const side: number = Math.max(0, Number(this.sideInset || 0))
    const left: number = 5 + side + Number(this.leftInset || 0)
    const right: number = 5 + side + Number(this.rightInset || 0)
    const pad: number = Math.max(left, right)
    // 面板窗口宽：固定态铺满屏宽；取不到时按 PanelLayout 的键盘宽反推。
    const windowW: number = screenW > 0 ? screenW
      : (kw > 0 ? kw + 12 + Number(this.leftInset || 0) + Number(this.rightInset || 0) : 360)
    const args = new OneHandRailOverlayArgs()
    args.w = Math.min(pad, windowW)
    args.x = this.leftHand ? Math.max(0, windowW - pad) : 0
    // 对侧外缘留白带：键盘贴边侧的 5+side(+0) 外边距。
    args.edgeW = Math.min(this.leftHand ? left : right, windowW)
    args.edgeX = this.leftHand ? 0 : Math.max(0, windowW - args.edgeW)
    args.onEdit = () => { this.panel = '定制工具栏' }
    args.onFlip = () => { session.setActorLeftHand(!this.leftHand) }
    args.onFull = () => { session.exitOneHand() }
    try {
      if (!this.railOverlay) {
        const content = new ComponentContent<OneHandRailOverlayArgs>(
          this.getUIContext(), wrapBuilder(oneHandRailOverlay), args)
        this.getUIContext().getOverlayManager().addComponentContent(content)
        this.railOverlay = content
      } else {
        this.railOverlay.update(args)
      }
    } catch (_) { this.railOverlay = undefined }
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
  private splitRows(): number { return this.digits ? 5 : 4 }
  private splitHeight(): number {
    const rows: number = this.splitRows()
    return rows * this.rowHeight() + (rows - 1) * ImeMetrics.ROW_GAP
  }

  @Builder splitDigits(digits: string) {
    Row({ space: ImeMetrics.GAP }) {
      ForEach(digits.split(''), (d: string) => {
        ImeKey({ label: d, preview: true, edge: d === '1' ? 1 : d === '0' ? -1 : 0,
          labelSize: ImeMetrics.DIGIT_ROW, glyphScale: this.keyScale(), tap: () => session.actorLiteral(d) })
      })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitBottomLeft() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(), modeChoice: true, currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(), modeTap: true,
        currentKeyboard: this.keyboard, chooseMode: (id: string) => this.applyMode(id),
        onResizeKeyboard: () => { this.panel = '键盘大小' }, tap: () => {} })
      // Thumb bottom row mirrors the full-width order: comma left of the
      // left Space, period right of the right Space. Comma weight comes
      // out of the left Space (2 -> 1.2) and into the right Space
      // (1.5 -> 2.3) so every other cap keeps its previous width.
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true,
        weight: 0.8, glyphScale: this.keyScale(), tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 1.2, glyphScale: this.keyScale(), hold: 'voice',
        tap: () => session.space() })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitBottomRight() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.3, glyphScale: this.keyScale(), hold: 'voice',
        tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true,
        weight: 0.8, glyphScale: this.keyScale(), tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      // HM-X3: split-mode enter cap enlarged like the full-width one.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.55, enterGlyph: true, color: '#1CC58E',
        glyphScale: this.keyScale(), tap: () => session.enter() })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitHalf(left: boolean) {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (left) {
        Row({ space: ImeMetrics.GAP }) { this.letters('qwert', '12345', 'L') }.width('100%').layoutWeight(1)
        // Second row outer half-key inset (5 keys: 5/5.5 = 91%), aligned
        // to the centre seam like the full-width staggered row; the outer
        // edge leaves the half-key margin the normal layout leaves.
        Row() {
          // NOTE: no layoutWeight here — SDK common.d.ts layoutWeight
          // allocation ignores width, which would stretch the row full.
          Row({ space: ImeMetrics.GAP }) { this.letters('asdfg', '~@#!%', 'L') }.width('91%').height('100%')
        }.width('100%').layoutWeight(1).justifyContent(FlexAlign.End)
        Row({ space: ImeMetrics.GAP }) {
          ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.2,
            shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => this.changeCase() })
          this.letters('zxcv', "'/-_", 'L')
        }.width('100%').layoutWeight(1)
      } else {
        // HM-X2: both thumb halves carry G (home row) and V (bottom row).
        // They duplicate the left half's G/V like XiaoYi's split 26-key so
        // either thumb reaches them comfortably; the right-half hints match
        // SymbolGesture.letterSymbol's duplicated-index mapping.
        Row({ space: ImeMetrics.GAP }) { this.letters('yuiop', '67890', 'R') }.width('100%').layoutWeight(1)
        // Second row outer half-key inset, aligned to the centre seam
        // (see the left half above); G stays duplicated at the seam.
        Row() {
          Row({ space: ImeMetrics.GAP }) {
            this.letters('ghjkl', '%&*()', 'R')
          }.width('91%').height('100%')
        }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Start)
        Row({ space: ImeMetrics.GAP }) {
          this.letters('vbnm', '_:;?', 'R')
          // HM-X3: bigger split-mode delete cap (weight 1 -> 1.35).
          ImeKey({ label: '⌫', weight: 1.35, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => session.backspace() })
        }.width('100%').layoutWeight(1)
      }
    }.width('45%').height('100%')
  }

  // photo_7 单手参考：留白带内垂直居中的三键（编辑键盘 / 切换方向 / 全键盘）。
  @Builder oneHandRailButton(icon: ResourceStr, label: string, action: () => void) {
    Column({ space: 3 }) {
      Image(icon).width(22).height(22).objectFit(ImageFit.Contain)
      Text(label).fontSize(11).fontColor(ImeTheme.label).textAlign(TextAlign.Center).maxLines(1)
    }.width(46).constraintSize({ minHeight: 58 }).padding({ top: 9, bottom: 9 })
      .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
      .backgroundColor(Color.Transparent).borderRadius(23)
      .accessibilityText(label)
      .onClick(() => action())
  }
  @Builder oneHandRail() {
    Column({ space: 12 }) {
      this.oneHandRailButton($r('app.media.ime_keyboard'), '编辑键盘', () => { this.panel = '定制工具栏' })
      this.oneHandRailButton($r('app.media.ime_switch'), '切换方向', () => session.setActorLeftHand(!this.leftHand))
      this.oneHandRailButton($r('app.media.ime_standard'), '全键盘', () => session.exitOneHand())
    }.layoutWeight(1).height('100%').justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
      .backgroundColor(ImeTheme.keyboard)
  }
  @Builder oneHandColumn() {
    Column() { this.qwertyBody() }
      .width(this.oneHandColumnWidth()).height('100%').justifyContent(FlexAlign.Center)
  }
  @Builder qwertyBody() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.digits) {
        Row({ space: ImeMetrics.GAP }) {
          ForEach('1234567890'.split(''), (d: string) => {
            ImeKey({ label: d, preview: true, edge: d === '1' ? 1 : d === '0' ? -1 : 0,
              labelSize: ImeMetrics.DIGIT_ROW, glyphScale: this.keyScale(), tap: () => session.actorLiteral(d) })
          })
        }.height(this.rowHeight()).width('100%')
      }
      Stack() {
        this.letterGrid()
        if (this.live && this.mode === 'OverlayHandwriting' && this.pro && session.actorProConfig().handwriting) {
          ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h, overLetters: true, arbiter: this.arbiter,
            draft: this.zh ? (imeStorage.get<string>('preedit') || '') : '',
            distance: imeStorage.get<boolean>('swipeSymbols') !== false ? (imeStorage.get<number>('swipeDistance') || 26) : 0,
            delay: imeStorage.get<number>('holdDelay') || 350 })
        }
      }.width('100%').height(this.rowHeight() * 3 + 2 * ImeMetrics.ROW_GAP)
      ImeBottomRow({ panel: $panel, keyboard: $keyboard, h: this.rowHeight(),
        onResizeKeyboard: () => { this.panel = '键盘大小' } })
    }.width('100%')
  }
  build() {
    if (this.isSplit()) {
      Column({ space: ImeMetrics.ROW_GAP }) {
        if (this.digits) {
          Row() {
            Column() { this.splitDigits('12345') }.width('45%').height('100%')
            Column() { this.splitDigits('67890') }.width('45%').height('100%')
          }.width('100%').height(this.rowHeight()).justifyContent(FlexAlign.SpaceBetween)
        }
        // Only the three letter rows participate in glide and ink gestures.
        Stack() {
        Row() {
          this.splitHalf(true)
          this.splitHalf(false)
        }.width('100%').height('100%').justifyContent(FlexAlign.SpaceBetween)
          .onAreaChange((_old: Area, area: Area) => { this.gridWidth = Number(area.width) })
          .onTouch((e: TouchEvent) => this.touch(e))
        if (this.live && this.mode === 'OverlayHandwriting' && this.pro && session.actorProConfig().handwriting) {
          ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h, overLetters: true, arbiter: this.arbiter,
            draft: this.zh ? (imeStorage.get<string>('preedit') || '') : '',
            distance: imeStorage.get<boolean>('swipeSymbols') !== false ? (imeStorage.get<number>('swipeDistance') || 26) : 0,
            delay: imeStorage.get<number>('holdDelay') || 350 })
        }
        }.width('100%').height(this.rowHeight() * 3 + 2 * ImeMetrics.ROW_GAP)
        Row() {
          Column() { this.splitBottomLeft() }.width('45%').height('100%')
          Column() { this.splitBottomRight() }.width('45%').height('100%')
        }.width('100%').height(this.rowHeight()).justifyContent(FlexAlign.SpaceBetween)
      }.width('100%').height(this.splitHeight())
    } else if (this.isOneHand() && this.oneHandSelf()) {
      // 宿主未收窄时自行贴边收窄：键盘列占 keyboardWidth+2，留白侧 rail
      // 垂直居中三键；外侧 5vp 与宿主的常规内边距一致。
      Row() {
        if (this.leftHand) {
          this.oneHandColumn()
          this.oneHandRail()
        } else {
          this.oneHandRail()
          this.oneHandColumn()
        }
      }.width('100%').height('100%').padding({ left: 5, right: 5 })
        .backgroundColor(ImeTheme.keyboard)
        .onAreaChange((_old: Area, area: Area) => this.measureArea(area))
    } else {
      Column() { this.qwertyBody() }.width('100%')
        .onAreaChange((_old: Area, area: Area) => this.measureArea(area))
    }
  }
  @Builder letterGrid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) { this.letters('qwertyuiop', '1234567890', '') }.width('100%').height(this.rowHeight())
      Row({ space: ImeMetrics.GAP }) { this.letters('asdfghjkl', '~@#!%&*()', '') }.width('90%').height(this.rowHeight())
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.5,
          shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => this.changeCase() })
        this.letters('zxcvbnm', "'/-_:;?", '')
        // HM-X3: bigger delete cap (weight 1.5 -> 1.85); rows need not align strictly.
        ImeKey({ label: '⌫', weight: 1.85, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => session.backspace() })
      }.height(this.rowHeight()).width('100%')
    }.width('100%')
    .onAreaChange((_old: Area, area: Area) => { this.gridWidth = Number(area.width) })
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

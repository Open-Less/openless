import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeInk } from './ImeInk'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeKey, ImeBottomRow, ImeQuickToolKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

const ROOTS = '工戈 子耳 又巴 大石 月用 土寸 王五 目止 水小 日虫 口川 田车 山贝 已心 火米 之宀 金儿 白手 木丁 禾竹 立辛 女刀 人八 纟弓 言文 万能'.split(' ')
const FLYPY = 'a in ao ai e en eng ang ch·i an ing·uai iang·uang ian iao o·uo ie iu uan ong·iong ue·ve sh·u zh·ui ei ua·ia un ou'.split(' ')

@Component
export struct ImeQwertyKeyboard {
  @Link panel: string
  @Link keyboard: string
  onAssistant: (name: string) => void = (_name: string) => {}
  onMailAt: () => void = () => {}
  @Prop h: number = 44
  @Prop digits: boolean = true
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @LocalStorageProp('keyboardWidth') keyboardWidth: number = 0
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @LocalStorageProp('chinese') @Watch('resetCase') zh: boolean = true
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('computerTarget') computerTarget: string = ''
  @LocalStorageProp('preedit') localDraft: string = ''
  @LocalStorageProp('computerRaw') computerRaw: string = ''
  private get draft(): string { return this.computerTarget ? this.computerRaw : this.localDraft }
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @State private overlapping: boolean = false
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
  aboutToDisappear(): void { this.cancelGesture() }
  private touch(e: TouchEvent): void {
    if (e.type === TouchType.Cancel) {
      if (this.pointer >= 0 || this.consumed) this.cancelGesture()
      else this.arbiter.touch(e, '', 0)
      return
    }
    const glide = !this.computerTarget && this.live && this.mode === 'Glide'
    const cursor = !this.computerTarget && this.live && this.mode === 'SwipeCursor'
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
              y: Math.max(0, Math.min(1, p.y / (this.rowHeight() * 3 + 2 * ImeMetrics.ROW_GAP))) })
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
  // Reserve a little space between the toolbar and the first tablet row
  // inside the existing body, not outside the native panel.
  private topGap(): number { return this.wide() && this.keyboardWidth < 900 && !this.isSplit() && this.h >= 44 ? 6 : 0 }
  private rowHeight(): number {
    const rows = this.keyRows()
    const delta = (ImeMetrics.ROW_GAP - ImeMetrics.LEGACY_ROW_GAP) * (rows - 1) / rows
    return this.h - delta - this.topGap() / rows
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
    if (value === '@' && !this.draft) this.onMailAt()
    if (this.shift === 1) this.shift = 0
  }
  @Builder letters(keys: string, tips: string, slot: string) {
    ForEach(keys.split(''), (key: string, i: number) => {
      // Keep swipe-up available even when the number row removes the
      // duplicated digit from the legend and long-press menu.
      ImeKey({ label: this.zh || this.shift ? key.toUpperCase() : key,
        hint: tips[i],
        hideHint: this.digits && '1234567890'.includes(tips[i]),
        legend: this.legend(key), preview: true, slideChoices: true, suppressTapPreview: this.overlayEnabled(),
        previewLetter: !this.zh && this.shift ? key.toUpperCase() : key,
        onChoice: (value: string) => this.inputChoice(value),
        edge: keys === 'qwertyuiop' ? (i === 0 ? 1 : i === 9 ? -1 : 0) : 0, labelSize: ImeMetrics.LETTER,
        glyphScale: this.keyScale(),
        arbiter: this.arbiter, code: key, keyId: slot ? `${slot}:${key}` : key,
        tap: () => this.typeLetter(key) })
    })
  }
  // Only size the thumb halves after PanelLayout selects split. Narrow
  // manually split keyboards keep the extra key width for touch targets.
  private isSplit(): boolean { return this.layout === 'split' }
  private wide(): boolean { return this.keyboardWidth >= 588 }
  private compactTools(): boolean { return this.layout === 'onehand' && this.keyboardWidth >= 360 }
  private halfWidth(): string { return this.wide() ? '40.5%' : '45%' }
  private lowerHalfWidth(): string { return this.wide() ? '43%' : '45%' }
  private gap(): number { return this.layout === 'floating' ? 5 : (this.wide() ? 8 : ImeMetrics.GAP) }
  private spacedCommands(): boolean {
    return (this.layout === 'standard' && this.wide()) || this.compactTools() || (this.layout === 'floating' && this.keyboardWidth >= 320)
  }
  private commandWeight(backspace: boolean): number {
    if (this.spacedCommands()) return 1.36
    if (this.wide() || this.layout === 'onehand' || this.layout === 'floating') return 1.5
    return backspace ? 1.85 : 1.5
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
    Row({ space: this.gap() }) {
      ForEach(digits.split(''), (d: string) => {
        ImeKey({ label: d, preview: !this.overlayEnabled(), arbiter: this.arbiter, code: d, edge: d === '1' ? 1 : d === '0' ? -1 : 0,
          labelSize: ImeMetrics.DIGIT_ROW, glyphScale: this.keyScale(), tap: () => session.actorLiteral(d) })
      })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitBottomLeft() {
    Row({ space: this.gap() }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: this.wide() ? 1.45 : 1, glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(),
        tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(), modeTap: true,
        currentKeyboard: this.keyboard, chooseMode: (id: string) => this.applyMode(id),
        onResizeKeyboard: () => { this.panel = '键盘大小' }, tap: () => {} })
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, hint: this.zh ? '！' : '!', preview: true,
        weight: 0.8, glyphScale: this.keyScale(), tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 1.2, glyphScale: this.keyScale(), splitSpace: true, hold: 'voice',
        tap: () => session.space() })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitBottomRight() {
    Row({ space: this.gap() }) {
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: this.wide() ? 1.2 : 1.5, glyphScale: this.keyScale(), splitSpace: true, hold: 'voice',
        tap: () => session.space() })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, hint: this.zh ? '？' : '?', preview: true,
        weight: 0.8, glyphScale: this.keyScale(), tap: () => session.insertSymbol(this.zh ? '。' : '.') })
      if (this.wide()) {
        ImeQuickToolKey({ panel: $panel, iconScale: this.keyScale(), onAssistant: (name: string) => this.onAssistant(name) })
          .layoutWeight(0.9)
      }
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, glyphScale: this.keyScale(),
        tap: () => { this.panel = '数字' } })
      // HM-X3: split-mode enter cap enlarged like the full-width one.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.55, enterGlyph: true, color: '#BEC1C6',
        glyphScale: this.keyScale(), tap: () => session.enter() })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitHalf(left: boolean) {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (left) {
        Row({ space: this.gap() }) { this.letters('qwert', '12345', 'L') }.width(this.wide() ? '94.2%' : '100%').layoutWeight(1).alignSelf(ItemAlign.Start)
        Row({ space: this.gap() }) { this.letters('asdfg', '~@#$%', 'L') }.width(this.wide() ? '94.2%' : '100%').layoutWeight(1).alignSelf(ItemAlign.End)
        Row({ space: this.gap() }) {
          ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.35,
            shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => this.changeCase() })
          this.letters('zxcv', "'/-_", 'L')
        }.width('100%').layoutWeight(1)
      } else {
        // HM-X2: both thumb halves carry G (home row) and V (bottom row).
        // They duplicate the left half's G/V like XiaoYi's split 26-key so
        // either thumb reaches them comfortably; the right-half hints match
        // SymbolGesture.letterSymbol's duplicated-index mapping.
        Row({ space: this.gap() }) { this.letters('yuiop', '67890', 'R') }.width(this.wide() ? '94.2%' : '100%').layoutWeight(1).alignSelf(ItemAlign.End)
        Row({ space: this.gap() }) {
          this.letters('ghjkl', '%&*()', 'R')
        }.width(this.wide() ? '94.2%' : '100%').layoutWeight(1).alignSelf(ItemAlign.Start)
        Row({ space: this.gap() }) {
          this.letters('vbnm', '_:;?', 'R')
          // HM-X3: bigger split-mode delete cap (weight 1 -> 1.35).
          ImeKey({ label: '⌫', weight: 1.35, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => session.backspace() })
        }.width('100%').layoutWeight(1)
      }
    }.width(this.lowerHalfWidth()).height('100%')
  }

  private overlayEnabled(): boolean {
    return !!(!this.computerTarget && this.zh && (!this.draft || this.overlapping) && !this.panel && this.mode === 'OverlayHandwriting' && this.pro && session.actorProConfig().handwriting)
  }

  @Builder writingGrid() {
    Stack() {
      Column({ space: ImeMetrics.ROW_GAP }) {
        if (this.digits) {
          if (this.isSplit()) {
            Row() {
              Column() { this.splitDigits('12345') }.width(this.halfWidth()).height('100%')
              Column() { this.splitDigits('67890') }.width(this.halfWidth()).height('100%')
            }.width('100%').height(this.rowHeight()).justifyContent(FlexAlign.SpaceBetween)
              .onTouch((e: TouchEvent) => this.arbiter.touch(e, '', 0))
          } else {
            Row({ space: this.gap() }) {
              ForEach('1234567890'.split(''), (d: string) => {
                ImeKey({ label: d, preview: !this.overlayEnabled(), arbiter: this.arbiter, code: d, edge: d === '1' ? 1 : d === '0' ? -1 : 0,
                  labelSize: this.keyboardWidth >= 900 ? 24 : this.wide() ? 21 : ImeMetrics.DIGIT_ROW, glyphScale: this.keyScale(), tap: () => session.actorLiteral(d) })
              })
            }.height(this.rowHeight()).width('100%')
              .onTouch((e: TouchEvent) => this.arbiter.touch(e, '', 0))
          }
        }
        if (this.isSplit()) {
          Row() {
            this.splitHalf(true)
            this.splitHalf(false)
          }.width('100%').height(this.rowHeight() * 3 + 2 * ImeMetrics.ROW_GAP).justifyContent(FlexAlign.SpaceBetween)
            .onAreaChange((_old: Area, area: Area) => { this.gridWidth = Number(area.width) })
            .onTouch((e: TouchEvent) => this.touch(e))
        } else {
          this.letterGrid()
        }
      }.width('100%')
      if (this.overlayEnabled()) {
        ImeInk({ panel: $panel, keyboard: $keyboard, h: this.rowHeight(), overLetters: true, arbiter: this.arbiter,
          digitRow: this.digits, splitGrid: this.isSplit(),
          onOverlap: (active: boolean) => { this.overlapping = active },
          draft: this.zh ? (imeStorage.get<string>('preedit') || '') : '',
          distance: imeStorage.get<boolean>('swipeSymbols') !== false ? (imeStorage.get<number>('swipeDistance') || 26) : 0,
          delay: imeStorage.get<number>('holdDelay') || 350 })
      }
    }.width('100%').height(this.splitHeight() - this.rowHeight() - ImeMetrics.ROW_GAP)
  }

  build() {
    if (this.isSplit()) {
      Column({ space: ImeMetrics.ROW_GAP }) {
        this.writingGrid()
        Row() {
          Column() { this.splitBottomLeft() }.width(this.lowerHalfWidth()).height('100%')
          Column() { this.splitBottomRight() }.width(this.lowerHalfWidth()).height('100%')
        }.width('100%').height(this.rowHeight()).justifyContent(FlexAlign.SpaceBetween)
      }.width('100%').height(this.splitHeight())
    } else {
      Column({ space: ImeMetrics.ROW_GAP }) {
        this.writingGrid()
        ImeBottomRow({ panel: $panel, keyboard: $keyboard, h: this.rowHeight(),
          wide: this.wide() || this.compactTools(), compactTools: this.compactTools(),
          onAssistant: (name: string) => this.onAssistant(name),
          onResizeKeyboard: () => { this.panel = '键盘大小' } })
      }.width(this.keyboardWidth >= 900 ? '96.6%' : this.wide() ? '94.7%' : '100%').margin({ top: this.topGap() })
    }
  }
  @Builder letterGrid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: this.gap() }) { this.letters('qwertyuiop', '1234567890', '') }.width('100%').height(this.rowHeight())
      Row({ space: this.gap() }) { this.letters('asdfghjkl', '~@#$%&*()', '') }.width('90%').height(this.rowHeight())
      Row({ space: this.gap() }) {
        ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: this.commandWeight(false),
          shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => this.changeCase() })
        if (this.spacedCommands()) { Row() {}.width(this.wide() ? '1.1%' : 1) }
        this.letters('zxcvbnm', "'/-_:;?", '')
        if (this.spacedCommands()) { Row() {}.width(this.wide() ? '1.1%' : 1) }
        // Keep Z–M centred between equal command keys in tablet, floating and one-hand layouts.
        ImeKey({ label: '⌫', weight: this.commandWeight(true), color: '#BEC1C6', glyphScale: this.keyScale(), tap: () => session.backspace() })
      }.height(this.rowHeight()).width('100%')
    }.width('100%')
    .onAreaChange((_old: Area, area: Area) => { this.gridWidth = Number(area.width) })
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

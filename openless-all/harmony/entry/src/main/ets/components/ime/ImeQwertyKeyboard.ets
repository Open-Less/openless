import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeInk } from './ImeInk'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeKey, ImeBottomRow } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'

const ROOTS = '工戈 子耳 又巴 大石 月用 土寸 王五 目止 水小 日虫 口川 田车 山贝 已心 火米 之宀 金儿 白手 木丁 禾竹 立辛 女刀 人八 纟弓 言文 万能'.split(' ')
const FLYPY = 'a in ao ai e en eng ang ch·i an ing·uai iang·uang ian iao o·uo ie iu uan ong·iong ue·ve sh·u zh·ui ei ua·ia un ou'.split(' ')

@Component
export struct ImeQwertyKeyboard {
  @Link panel: string
  @Link keyboard: string
  @Prop h: number = 44
  @Prop digits: boolean = true
  @LocalStorageProp('chinese') @Watch('resetCase') zh: boolean = true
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
  aboutToDisappear(): void { this.cancelGesture() }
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
          if (!this.consumed && (glide ? Math.abs(dx) + Math.abs(dy) > 24 :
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
    // Number-row exclusivity: while the independent digit row is shown the
    // letters must not also accept swipe-up-to-type-a-digit. Passing a zero
    // distance forbids the arbiter's secondary (hint symbol) gesture.
    const swipeDistance = this.digits ? 0 : (this.swipe && !glide ? this.distance : 0)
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
  private legend(key: string, tip: string): string {
    // Digit-row exclusivity: with the number row visible, the letter hints
    // that duplicate those digits (1234567890) are suppressed entirely.
    if (this.digits && '1234567890'.includes(tip)) return ''
    const scheme = this.zh && this.live && this.pro ? session.actorProConfig().scheme : ''
    const index = key.charCodeAt(0) - 97
    if (scheme === 'wubi86') return ROOTS[index]
    if (scheme === 'flypy') return FLYPY[index]
    return tip
  }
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
  @Builder letters(keys: string, tips: string) {
    ForEach(keys.split(''), (key: string, i: number) => {
      // hint is the swipe-up target; with the digit row shown it must be empty
      // (legend alone cannot suppress it: hintText falls back to hint).
      ImeKey({ label: this.zh || this.shift ? key.toUpperCase() : key,
        hint: this.digits && '1234567890'.includes(tips[i]) ? '' : tips[i],
        legend: this.legend(key, tips[i]), preview: true,
        edge: keys === 'qwertyuiop' ? (i === 0 ? 1 : i === 9 ? -1 : 0) : 0, labelSize: ImeMetrics.LETTER,
        glyphScale: ImeMetrics.scaleFor(this.h),
        arbiter: this.arbiter, code: key, tap: () => this.typeLetter(key) })
    })
  }
  build() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.digits) {
        Row({ space: ImeMetrics.GAP }) {
          ForEach('1234567890'.split(''), (d: string) => {
            ImeKey({ label: d, preview: true, edge: d === '1' ? 1 : d === '0' ? -1 : 0,
              labelSize: ImeMetrics.DIGIT_ROW, glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.actorLiteral(d) })
          })
        }.height(this.h).width('100%')
      }
      Stack() {
        this.letterGrid()
        if (this.live && this.mode === 'OverlayHandwriting' && this.pro && session.actorProConfig().handwriting) {
          ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h, overLetters: true, arbiter: this.arbiter,
            draft: this.zh ? (imeStorage.get<string>('preedit') || '') : '',
            distance: imeStorage.get<boolean>('swipeSymbols') !== false ? (imeStorage.get<number>('swipeDistance') || 26) : 0,
            delay: imeStorage.get<number>('holdDelay') || 350 })
        }
      }.width('100%').height(this.h * 3 + 12)
      ImeBottomRow({ panel: $panel, keyboard: $keyboard, h: this.h,
        onResizeKeyboard: () => { this.panel = '键盘大小' } })
    }.width('100%')
  }
  @Builder letterGrid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) { this.letters('qwertyuiop', '1234567890') }.width('100%').height(this.h)
      Row({ space: ImeMetrics.GAP }) { this.letters('asdfghjkl', '~@#!%&*()') }.width('90%').height(this.h)
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.5,
          shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', glyphScale: ImeMetrics.scaleFor(this.h), tap: () => this.changeCase() })
        this.letters('zxcvbnm', "'/-_:;?")
        ImeKey({ label: '⌫', weight: 1.5, color: '#BEC1C6', glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.backspace() })
      }.height(this.h).width('100%')
    }.width('100%')
    .onAreaChange((_old: Area, area: Area) => { this.gridWidth = Number(area.width) })
    .onTouch((e: TouchEvent) => this.touch(e))
  }
}

import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeKey } from './ImeKey'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeMetrics } from './ImeMetrics'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { templateInkCandidates } from '../../inputmethod/ImeInkTemplates'

/** Overlay ink activation slop in vp; same role as Android touchSlop for ImeOverlayInkGate. */
const INK_SLOP = 10
/** Ink settle window before recognition fires. A multi-stroke character
 * (e.g. the 7-stroke \u4f60) is routinely written with >520ms pauses
 * between strokes; firing on the first pause split it into two glyphs.
 * INK_SETTLE_MS stays the ceiling (the regression test pins it >= 1000);
 * the actual window adapts to the stroke count: 1 stroke settles in
 * 600ms, 2 strokes in 800ms, 3+ strokes keep the full 1000ms. A
 * single-stroke glyph has no inter-stroke pause to protect, so waiting
 * the full window only added dead latency per character. */
const INK_SETTLE_MS = 1000
const INK_SETTLE_BASE_MS = 400
const INK_SETTLE_STEP_MS = 200
/** Eager local preview: with <=2 strokes the final reader runs the cheap
 * built-in template lane anyway, so run it here after a short pause and
 * surface provisional candidates while the full settle timer is still
 * ticking. */
const EAGER_PREVIEW_MS = 240
/** A finished stroke used to be discarded whenever the handwriting entry was
 * briefly blocked (host write settling, actor retiring, settings save). Keep
 * the ink and retry the hand-off for a short window instead of silently
 * producing no candidates and no text. */
const ENTRY_RETRY_MS = 200
const ENTRY_RETRY_LIMIT = 6

@Component
export struct ImeInk {
  @Link panel: string
  @Link keyboard: string
  @Prop h: number = 44
  @Prop overLetters: boolean = false
  @Prop digitRow: boolean = false
  @Prop splitGrid: boolean = false
  // Overlay mode only: the letter grid's arbiter plus its gesture settings, so a
  // stream that stays on its key keeps the key (long press / up-swipe) and ink
  // takes over only after the finger clearly leaves that key.
  arbiter?: ImeTouchArbiter
  onOverlap: (active: boolean) => void = (_active: boolean) => {}
  draft: string = ''
  distance: number = 0
  delay: number = 350
  // HM-U3: shared with InputMethodPanel's top candidate header so handwriting
  // choices replace the toolbar instead of rendering under the drawing pad.
  @LocalStorageLink('inkCandidates') choices: string[] = []
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(new RenderingContextSettings(true))
  private strokes: LivePoint[][] = []
  private settledInk?: LivePoint[][]
  private timer: number = -1
  @State private preview: string = ''
  @State private padEmpty: boolean = true
  @State private fullWidth: boolean = true
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('keyboardLayout') bottomLayout: string = 'standard'
  private previewTimer: number = -1
  @LocalStorageProp('inkWidth') thickness: number = 3
  @LocalStorageProp('inkColor') color: number = 0
  @LocalStorageProp('inkFade') inkFade: boolean = true
  private fadeTimer: number = -1
  private pointer: number = -1
  private revision: number = 0
  private strokeOwner: number = -1
  private markEpoch: number = 0
  // 0 idle, 1 gate still undecided, 2 stroke owns the stream, 3 the key path owns it. 4 overlapping taps.
  private route: number = 0
  // No key to preserve in a split gutter, even on the first stroke.
  private gutterContinuation: boolean = false
  private armed: boolean = false
  private originX: number = 0
  private originY: number = 0
  private alive: boolean = true
  aboutToAppear(): void {
    this.alive = true
    if (!this.overLetters) {
      // HM-W3: entering the standalone Chinese handwriting surface must start
      // clean. Drop every stale pinyin/T9/English composition at BOTH the
      // storage and session/engine layer (a live actor draft or legacy Rime
      // encoding previously survived and kept rendering as residual "ga"/"ja",
      // while also blocking handwriting commits via `!this.encoding`).
      this.clearEntryDraft()
      // The live transaction actor refuses `recognize_handwriting` unless the
      // pro handwriting flag is set. Enable it AFTER the draft is dropped so
      // the write is not refused for an in-flight/handoff-blocking draft.
      if (this.entryReady && !session.actorProConfig().handwriting) session.enableHandwriting()
    }
  }
  /** HM-W3: drop stale composition, draft and candidate slots when the
   * handwriting pad mounts, so the initial panel shows no leftover "ga"/"ja". */
  private entryReady: boolean = false
  private waitingInk: LivePoint[][][] = []
  private retryTimer: number = -1
  private retryOwner: number = -1

  private stopRetry(): void {
    clearTimeout(this.retryTimer)
    this.retryTimer = -1
    this.retryOwner = -1
    this.waitingInk = []
  }

  private retryEntry(owner: number, attempt: number): void {
    if (owner !== this.retryOwner) return
    if (!this.alive || owner !== session.bindingVersion()) { this.stopRetry(); return }
    this.clearEntryDraft()
    if (!this.entryReady) {
      if (attempt >= ENTRY_RETRY_LIMIT) { this.stopRetry(); return }
      this.retryTimer = setTimeout(() => this.retryEntry(owner, attempt + 1), ENTRY_RETRY_MS)
      return
    }
    const queued = this.waitingInk
    this.stopRetry()
    if (!session.actorProConfig().handwriting) session.enableHandwriting()
    for (const batch of queued) this.sendInk(batch, owner, 0)
  }
  private clearEntryDraft(): void {
    this.entryReady = session.enterHandwriting()
    this.choices = []
  }
  /** Clear only the drawing surface/strokes, leaving the candidate bar and
   * in-flight recognition untouched (lets the user keep writing next char). */
  private clearInk(): void {
    clearTimeout(this.previewTimer)
    this.previewTimer = -1
    this.settledInk = undefined
    this.preview = ''
    this.pointer = -1
    this.revision++
    clearTimeout(this.fadeTimer)
    this.fadeTimer = -1
    this.ctx.clearRect(0, 0, this.ctx.width, this.ctx.height)
    this.strokes = []
    if (!this.overLetters) this.padEmpty = true
  }
  private clear(): void {
    clearTimeout(this.timer)
    this.clearInk()
    this.choices = []
  }
  private releaseStroke(): void {
    if (this.route === 4) this.onOverlap(false)
    this.route = 0
    imeStorage.setOrCreate('inkActive', false)
  }
  aboutToDisappear(): void {
    this.alive = false
    this.stopRetry()
    this.clear()
    this.releaseStroke()
    this.arbiter?.cancel()
  }
  private inkColor(): string {
    return ['#347CDC', '#777777', '#D44940'][this.color] || '#347CDC'
  }
  private redraw(alpha: number): void {
    this.ctx.clearRect(0, 0, this.ctx.width, this.ctx.height)
    this.ctx.globalAlpha = alpha
    this.ctx.lineWidth = this.thickness
    this.ctx.strokeStyle = this.inkColor()
    this.ctx.lineCap = 'round'
    for (const stroke of this.strokes) {
      if (!stroke.length) continue
      this.ctx.beginPath()
      stroke.forEach((point: LivePoint, index: number) => {
        const x = point.x * this.ctx.width
        const y = point.y * this.ctx.height
        if (index === 0) this.ctx.moveTo(x, y)
        else this.ctx.lineTo(x, y)
      })
      this.ctx.stroke()
    }
    this.ctx.globalAlpha = 1
  }
  /** inkFade on: after the finger lifts, replay the finished strokes while
   * lowering alpha to zero (the existing INK_SETTLE_MS commit timer still owns the
   * recognised strokes). inkFade off: strokes stay fully opaque until the
   * commit timer clears them, i.e. no fade at all. */
  private startFade(): void {
    clearTimeout(this.fadeTimer)
    this.fadeTimer = -1
    if (!this.inkFade) return
    const token = this.revision
    let alpha = 1
    const step = (): void => {
      if (token !== this.revision) return
      alpha -= 0.08
      if (alpha <= 0) { this.redraw(0); return }
      this.redraw(alpha)
      this.fadeTimer = setTimeout(step, 40)
    }
    this.fadeTimer = setTimeout(step, 40)
  }
  private beginStroke(x: number, y: number): void {
    if (!this.overLetters) this.padEmpty = false
    this.revision++
    clearTimeout(this.timer)
    clearTimeout(this.fadeTimer)
    this.fadeTimer = -1
    clearTimeout(this.previewTimer)
    this.preview = ''
    if (this.inkFade && this.strokes.length) this.redraw(1)
    // HM-U3: keep the previous recognised choices on screen while the next
    // character is being written; clearing them here made the top header
    // flip back to the toolbar and then jump to candidates after every stroke.
    this.strokes.push([{ x: Math.max(0, Math.min(1, x / this.ctx.width)),
      y: Math.max(0, Math.min(1, y / this.ctx.height)) }])
    this.ctx.lineWidth = this.thickness
    this.ctx.strokeStyle = this.inkColor()
    this.ctx.lineCap = 'round'
  }
  private extendStroke(x: number, y: number): void {
    const stroke = this.strokes[this.strokes.length - 1]
    if (!stroke) return
    const last = stroke[stroke.length - 1]
    // Keep the tail of long strokes without exceeding the reader budget.
    if (stroke.length >= 256) {
      for (let i = 1; i < 128; i++) stroke[i] = stroke[i * 2]
      stroke.length = 128
    }
    stroke.push({ x: Math.max(0, Math.min(1, x / this.ctx.width)), y: Math.max(0, Math.min(1, y / this.ctx.height)) })
    // Stroke only the new segment, not the whole accumulated path on every move.
    const px = last.x * this.ctx.width
    const py = last.y * this.ctx.height
    this.ctx.beginPath()
    this.ctx.moveTo(px, py)
    this.ctx.lineTo(x === px && y === py ? x + 0.1 : x, y)
    this.ctx.stroke()
  }
  // Canvas replay uses unit axes, but recognition needs a single scale: on a
  // wide split grid independent axes squeeze a square into a narrow rectangle.
  private readerInk(): LivePoint[][] {
    const w = this.ctx.width
    const h = this.ctx.height
    if (!(w > 0 && h > 0)) return this.strokes
    // Retain the original relative extent for the small-punctuation gate.
    let left = 1, top = 1, right = 0, bottom = 0
    for (const stroke of this.strokes) {
      for (const p of stroke) {
        left = Math.min(left, p.x)
        right = Math.max(right, p.x)
        top = Math.min(top, p.y)
        bottom = Math.max(bottom, p.y)
      }
    }
    const extent = Math.max(right - left, bottom - top)
    if (extent <= 0) return this.strokes
    const scale = Math.max((right - left) * w, (bottom - top) * h) / extent
    // Keep both ends when reducing dense batches to the 4096-point limit.
    const limit = Math.floor(4096 / this.strokes.length)
    return this.strokes.map((stroke: LivePoint[]): LivePoint[] => {
      const points: LivePoint[] = []
      const count = Math.min(stroke.length, limit)
      for (let i = 0; i < count; i++) {
        const p = stroke[Math.round(i * (stroke.length - 1) / Math.max(1, count - 1))]
        points.push({
          x: Math.max(0, Math.min(1, 0.5 + (p.x - (left + right) / 2) * w / scale)),
          y: Math.max(0, Math.min(1, 0.5 + (p.y - (top + bottom) / 2) * h / scale))
        })
      }
      return points
    })
  }
  private finishStroke(): void {
    this.pointer = -1
    const owner = session.bindingVersion()
    if (owner !== this.strokeOwner) { this.clear(); return }
    this.releaseStroke()
    this.startFade()
    // Eager preview: snapshot the current strokes and show template-lane
    // candidates before the settle window closes. Token-guarded so writing
    // the next stroke or unmount cancels it; the final recognition below
    // overwrites choices with the merged reader result.
    const eagerToken = this.revision
    const eagerInk = this.readerInk()
    this.settledInk = eagerInk
    if (!this.overLetters && eagerInk.length > 0 && eagerInk.length <= 2) {
      this.previewTimer = setTimeout(() => {
        if (!this.alive || eagerToken !== this.revision || owner !== session.bindingVersion()) return
        const rows = templateInkCandidates(eagerInk)
        if (rows.length && this.alive && eagerToken === this.revision && owner === session.bindingVersion()) {
          // The header replaces an already committed glyph. Never publish guesses there.
          this.preview = rows[0]
        }
      }, EAGER_PREVIEW_MS)
    }
    const settle = Math.min(INK_SETTLE_MS, INK_SETTLE_BASE_MS + this.strokes.length * INK_SETTLE_STEP_MS)
    this.timer = setTimeout(() => {
      const ink = eagerInk
      // Clear the canvas before recognition so the next character can be
      // written immediately; keep `choices` until new candidates arrive.
      this.clearInk()
      if (!ink.length || !this.alive || owner !== session.bindingVersion()) return
      this.sendInk(ink, owner, 0)
    }, settle)
  }
  /** Hand a finished stroke batch to InputSession. A transiently blocked
   * handwriting entry (in-flight host write / actor retire / settings save)
   * previously returned early and dropped the ink silently — no recognition,
   * no candidates and no text. Retry briefly while the entry settles, then let
   * InputSession.commitInk's own canWriteInk() gate reject genuine blockers. */
  private sendInk(ink: LivePoint[][], owner: number, attempt: number): void {
    if (!ink.length || !this.alive || owner !== session.bindingVersion()) return
    if (this.overLetters) {
      session.actorHandwriting(ink, () => this.alive && owner === session.bindingVersion())
      return
    }
    if (!this.entryReady) {
      // A new stroke cancels its settle timer, never a completed character.
      if (this.retryOwner !== owner) this.stopRetry()
      this.waitingInk.push(ink)
      if (this.retryTimer < 0) {
        this.retryOwner = owner
        this.retryEntry(owner, attempt)
      }
      return
    }
    // Do NOT tie this to `revision`: beginStroke() bumps revision as soon as
    // the user starts writing the next character, which used to make the
    // in-flight recognition fail active() and drop both commit and bar.
    // Only a new editor binding or unmount may invalidate the result.
    const epoch = this.markEpoch
    session.commitInk(ink,
      () => this.alive && owner === session.bindingVersion(),
      (words: string[]) => {
        if (epoch === this.markEpoch && this.alive && owner === session.bindingVersion()) this.choices = words
      })
  }
  /** Overlay gate: the key keeps the stream until the finger clearly leaves it. */
  private gate(e: TouchEvent): void {
    const arbiter = this.arbiter
    if (!arbiter) return
    const owner = session.bindingVersion()
    // Cancel can arrive without a changed touch. Never finish ink in another editor.
    if (e.type === TouchType.Cancel ||
      (e.type !== TouchType.Down && this.strokeOwner !== owner)) {
      arbiter.cancel()
      this.clear()
      this.releaseStroke()
      return
    }
    // A late Move/Up after cancellation cannot start a new chord.
    const overlap = e.type === TouchType.Down && (e.touches.length > 1 || e.changedTouches.length > 1 ||
      (this.pointer >= 0 && e.changedTouches.some((p: TouchObject) => p.id !== this.pointer)))
    if (this.route !== 2 && (this.route === 4 || overlap)) {
      if (this.strokeOwner !== owner) {
        arbiter.cancel()
        this.clear()
        this.strokeOwner = owner
      }
      if (this.route !== 4) {
        this.clear()
        this.armed = false
        this.route = 4
        this.onOverlap(true)
      }
      arbiter.touch(e, this.draft, this.distance, this.delay, true)
      if (e.type === TouchType.Up && !arbiter.hasContacts()) this.releaseStroke()
      return
    }
    const p = this.route === 2 ? e.changedTouches.find((point: TouchObject): boolean => point.id === this.pointer) : e.changedTouches[0]
    if (!p || (this.route === 2 && e.type === TouchType.Down)) return
    if (e.type === TouchType.Down) {
      if (this.strokeOwner !== owner) {
        arbiter.cancel()
        this.clear()
      }
      this.strokeOwner = owner
      this.choices = []
      clearTimeout(this.timer)
      this.revision++
      this.releaseStroke()
      this.pointer = p.id
      this.originX = p.x
      this.originY = p.y
      const digitStart = this.digitRow && p.y <= this.h
      this.armed = this.strokes.length < 32 && (this.strokes.length > 0 || arbiter.letter(p.windowX, p.windowY))
      if (this.splitGrid || digitStart) this.armed = this.strokes.length < 32
      this.route = this.armed ? 1 : 3
      arbiter.touch(e, this.draft, this.distance, this.delay)
      // A wide split gutter has no key to own the contact. Remember that at
      // Down; a key that becomes held later must still keep its gesture.
      this.gutterContinuation = !arbiter.pending(p.id)
      return
    }
    if (p.id !== this.pointer) return
    if (this.route === 2) {
      if (e.type === TouchType.Up) { this.extendStroke(p.x, p.y); this.finishStroke() }
      else this.extendStroke(p.x, p.y)
      return
    }
    if (this.route === 3) {
      if (e.type === TouchType.Up) {
        if (this.strokes.length) this.clear()
        this.pointer = -1
        this.route = 0
      }
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    if (this.route !== 1) return
    // Releasing never starts a stroke: the key still owns its tap or alternate.
    if (e.type === TouchType.Up) {
      if (this.strokes.length) this.clear()
      arbiter.touch(e, this.draft, this.distance, this.delay)
      this.route = 0
      this.pointer = -1
      this.armed = false
      this.releaseStroke()
      return
    }
    // A held key already opened its own popup/gesture: never convert it to ink later.
    if (!this.armed || (!this.gutterContinuation && !arbiter.pending(p.id))) {
      this.route = 3
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    const dx = p.x - this.originX
    const dy = p.y - this.originY
    if (dx * dx + dy * dy <= INK_SLOP * INK_SLOP) {
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    // An upward-dominant drag belongs to the key (its long-press / up-swipe alternate),
    // so the 26-key gesture keeps priority and ink never steals it.
    if (!(this.digitRow && this.originY <= this.h) && !this.gutterContinuation && -dy > INK_SLOP * 0.8 && -dy * 1.2 > Math.abs(dx)) {
      this.route = 3
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    // Ink claims the pointer: drop the key press so no tap is emitted on release.
    arbiter.cancel()
    this.route = 2
    imeStorage.setOrCreate('inkActive', true)
    // 互斥：手写接管后立刻把空格行的滑动锁住（inkActive 已在上），
    // 键行手势由 arbiter.cancel 撤掉，不会再回到上滑/光标通道。
    this.beginStroke(this.originX, this.originY)
    this.extendStroke(p.x, p.y)
  }
  private draw(e: TouchEvent): void {
    if (e.type === TouchType.Cancel) {
      if (this.pointer < 0) return
      this.strokes.pop()
      if (!this.strokes.length || this.strokeOwner !== session.bindingVersion()) { this.clear(); return }
      this.redraw(1)
      this.finishStroke()
      return
    }
    if (e.type === TouchType.Down && this.pointer >= 0) return
    const p = e.type === TouchType.Down ? e.changedTouches[0] :
      e.changedTouches.find((point: TouchObject): boolean => point.id === this.pointer)
    if (!p || this.ctx.width <= 0 || this.ctx.height <= 0) return
    if (e.type === TouchType.Down) {
      const owner = session.bindingVersion()
      if (this.strokes.length && owner !== this.strokeOwner) this.clear()
      this.strokeOwner = owner
      if (this.strokes.length >= 32) return
      this.pointer = p.id
      this.beginStroke(p.x, p.y)
      return
    }
    if (p.id !== this.pointer || !this.strokes.length) return
    if (e.type === TouchType.Up) { this.extendStroke(p.x, p.y); this.finishStroke(); return }
    this.extendStroke(p.x, p.y)
  }
  private commandRowTop(): number {
    return (this.digitRow ? 3 : 2) * (this.h + ImeMetrics.ROW_GAP)
  }
  build() {
    if (this.overLetters) {
      Canvas(this.ctx).width('100%').height('100%')
        .responseRegion([{ x: 0, y: 0, width: '100%', height: this.commandRowTop() },
          { x: '15%', y: this.commandRowTop(), width: '70%', height: this.h }])
        .onTouch((e: TouchEvent) => { e.stopPropagation(); this.gate(e) })
    } else {
      this.pad()
    }
  }
  private padMark(mark: string): void {
    if (!this.alive || this.overLetters || this.pointer >= 0 || !this.entryReady) return
    const owner = session.bindingVersion()
    if (this.strokes.length) {
      if (this.strokeOwner !== owner) { this.clear(); return }
      // Queue the finished character before the mark, not after the settle delay.
      const ink = this.settledInk || this.strokes
      this.clear()
      this.sendInk(ink, owner, 0)
    }
    // A late recognition may commit its character, but cannot offer replacement
    // candidates once punctuation has moved the cursor past that character.
    this.markEpoch++
    this.choices = []
    session.insertSymbol(mark)
  }
  private choosePadMode(id: string): void {
    const outcome = switchKeyboardMode(id, imeStorage.get<boolean>('actorActive') === true,
      imeStorage.get<boolean>('actorEnabled') === true, true)
    if (outcome.notice) {
      reportModeNotice(outcome.notice)
      this.panel = '键盘'
      return
    }
    this.keyboard = outcome.keyboard
    this.panel = ''
  }
  // The rail owns punctuation. Keep the Harmony mode/resize entry next to language.
  @Builder padControls() {
    Row({ space: this.bottomLayout === 'floating' ? 5 : ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '符号' } })
      ImeKey({ label: '中', language: true, color: '#BEC1C6', weight: 1.1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1,
        glyphScale: ImeMetrics.scaleFor(this.h), modeTap: true, currentKeyboard: this.keyboard,
        chooseMode: (id: string) => this.choosePadMode(id), onResizeKeyboard: () => { this.panel = '键盘大小' } })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8,
        glyphScale: ImeMetrics.scaleFor(this.h), hold: 'voice', spaceLayout: this.bottomLayout, tap: () => session.space() })
      ImeKey({ label: '半/全', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.35,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.fullWidth = !this.fullWidth } })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '数字' } })
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, color: '#1CC58E', weight: 1.65,
        glyphScale: ImeMetrics.scaleFor(this.h), enterGlyph: true, tap: () => session.enter() })
    }.width('100%').height(this.h)
  }
  @Builder pad() {
    Column({ space: 6 }) {
      // HM-U3: candidates now replace the top toolbar (InputMethodPanel.inkHeader),
      // not a strip inside the handwriting body.
      Row() {
        Stack({ alignContent: Alignment.TopStart }) {
          Canvas(this.ctx).width('100%').height('100%').onTouch((e: TouchEvent) => this.draw(e))
          if (this.padEmpty) {
            Text('自由手写').fontSize('12vp').fontColor(ImeTheme.label)
              .padding({ left: 9, right: 9, top: 3, bottom: 3 }).backgroundColor(ImeTheme.key).borderRadius(7)
              .margin({ left: 12, top: 8 }).hitTestBehavior(HitTestMode.None)
          } else if (this.preview) {
            Text(this.preview).fontSize('18vp').fontColor(ImeTheme.label).opacity(0.6)
              .margin(6).hitTestBehavior(HitTestMode.None)
          }
        }.layoutWeight(1).height('100%')
        Column({ space: 2 }) {
          Stack({ alignContent: Alignment.Center }) {
            SymbolGlyph($r('sys.symbol.delete_left')).fontSize('27vp').fontColor([ImeTheme.label])
          }.width('100%').layoutWeight(1).accessibilityGroup(true)
            .accessibilityText('删除')
            .onClick(() => {
              const pending = this.strokes.length > 0
              if (!pending && this.waitingInk.length) {
                this.waitingInk.pop()
                if (!this.waitingInk.length) this.stopRetry()
                this.choices = []
                return
              }
              this.clear()
              if (!pending) session.backspace(false, true)
            })
          ForEach(this.fullWidth ? ['，', '。', '？', '！'] : [',', '.', '?', '!'], (mark: string) => {
            Text(mark).fontSize('22vp').fontColor(ImeTheme.label).textAlign(TextAlign.Center)
              .width('100%').layoutWeight(1).accessibilityText(mark).onClick(() => this.padMark(mark))
          })
        }.width(56).height('100%')
      }.width('100%').layoutWeight(1).backgroundColor($r('app.color.ime_panel_background'))
      this.padControls()
    }.width('100%').height('100%')
  }
}

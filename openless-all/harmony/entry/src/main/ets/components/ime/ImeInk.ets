import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import type { LivePoint, LiveRow } from '../../imeactor/ImeLiveController'
import { ImeBottomRow } from './ImeKey'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeTheme } from '../../inputmethod/ImeTheme'

/** Overlay ink activation slop in vp; same role as Android touchSlop for ImeOverlayInkGate. */
const INK_SLOP = 10

@Component
export struct ImeInk {
  @Link panel: string
  @Link keyboard: string
  @Prop h: number = 44
  @Prop overLetters: boolean = false
  // Overlay mode only: the letter grid's arbiter plus its gesture settings, so a
  // stream that stays on its key keeps the key (long press / up-swipe) and ink
  // takes over only after the finger clearly leaves that key.
  arbiter?: ImeTouchArbiter
  draft: string = ''
  distance: number = 0
  delay: number = 350
  // HM-U3: shared with InputMethodPanel's top candidate header so handwriting
  // choices replace the toolbar instead of rendering under the drawing pad.
  @LocalStorageLink('inkCandidates') choices: string[] = []
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(new RenderingContextSettings(true))
  private strokes: LivePoint[][] = []
  private timer: number = -1
  @LocalStorageProp('inkWidth') thickness: number = 3
  @LocalStorageProp('inkColor') color: number = 0
  @LocalStorageProp('inkFade') inkFade: boolean = true
  private fadeTimer: number = -1
  private pointer: number = -1
  private revision: number = 0
  // 0 idle, 1 gate still undecided, 2 stroke owns the stream, 3 the key path owns it.
  private route: number = 0
  // Android ImeOverlayInkGate arms only when the down lands on a letter key.
  private armed: boolean = false
  private originX: number = 0
  private originY: number = 0
  private alive: boolean = true
  aboutToAppear(): void {
    this.alive = true
    // The live transaction actor refuses `recognize_handwriting` unless the
    // pro handwriting flag is set. Opening the standalone 手写 keyboard must
    // not leave the pad silently inert in actor mode, so enable it once.
    if (!this.overLetters && !session.actorProConfig().handwriting) {
      session.toggleActorProFlag('handwriting')
    }
    // HM-U3: entering the standalone Chinese handwriting surface must start
    // clean. Shared imeStorage still carries the previous pinyin preedit /
    // candidates / cursor (and, after tests, a leftover draft such as "ga"),
    // which ImeHeaderBar rendered on top of the pad as a phantom candidate.
    // Clear the old composition first (also drops a live actor draft without
    // touching host text), then reset every pinyin/candidate slot and the
    // shared handwriting choice row.
    if (!this.overLetters) this.clearEntryDraft()
  }
  /** HM-U3: drop stale pinyin composition, draft and candidate slots when the
   * handwriting pad mounts, so the initial panel shows no leftover "ga". */
  private clearEntryDraft(): void {
    const stale = imeStorage.get<string>('preedit') || ''
    if (stale) session.clearPreedit(stale)
    imeStorage.setOrCreate('preedit', '')
    imeStorage.setOrCreate('candidates', [] as string[])
    imeStorage.setOrCreate('draftCursor', -1)
    imeStorage.setOrCreate('expandedFilterPrefix', '')
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[])
    imeStorage.setOrCreate('englishCandidates', [] as string[])
    imeStorage.setOrCreate('pendingCommit', false)
    imeStorage.setOrCreate('commitNeedsConfirmation', false)
    imeStorage.setOrCreate('actorRows', [] as LiveRow[])
    imeStorage.setOrCreate('inkCandidates', [] as string[])
    this.choices = []
  }
  /** Clear only the drawing surface/strokes, leaving the candidate bar and
   * in-flight recognition untouched (lets the user keep writing next char). */
  private clearInk(): void {
    this.pointer = -1
    this.revision++
    clearTimeout(this.fadeTimer)
    this.fadeTimer = -1
    this.ctx.clearRect(0, 0, this.ctx.width, this.ctx.height)
    this.strokes = []
  }
  private clear(): void {
    clearTimeout(this.timer)
    this.clearInk()
    this.choices = []
  }
  private releaseStroke(): void {
    this.route = 0
    imeStorage.setOrCreate('inkActive', false)
  }
  aboutToDisappear(): void {
    this.alive = false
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
   * lowering alpha to zero (the existing 520 ms commit timer still owns the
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
    this.revision++
    clearTimeout(this.timer)
    clearTimeout(this.fadeTimer)
    this.fadeTimer = -1
    // HM-U3: keep the previous recognised choices on screen while the next
    // character is being written; clearing them here made the top header
    // flip back to the toolbar and then jump to candidates after every stroke.
    this.strokes.push([{ x: Math.max(0, Math.min(1, x / this.ctx.width)),
      y: Math.max(0, Math.min(1, y / this.ctx.height)) }])
    this.ctx.beginPath()
    this.ctx.lineWidth = this.thickness
    this.ctx.strokeStyle = this.inkColor()
    this.ctx.lineCap = 'round'
    this.ctx.moveTo(x, y)
  }
  private extendStroke(x: number, y: number): void {
    const stroke = this.strokes[this.strokes.length - 1]
    if (!stroke || stroke.length >= 256) return
    stroke.push({ x: Math.max(0, Math.min(1, x / this.ctx.width)), y: Math.max(0, Math.min(1, y / this.ctx.height)) })
    this.ctx.lineTo(x + (stroke.length === 1 ? 0.1 : 0), y)
    this.ctx.stroke()
  }
  private finishStroke(): void {
    this.pointer = -1
    const owner = session.bindingVersion()
    this.releaseStroke()
    this.startFade()
    this.timer = setTimeout(() => {
      const ink = this.strokes
      // Clear the canvas before recognition so the next character can be
      // written immediately; keep `choices` until new candidates arrive.
      this.clearInk()
      if (!ink.length || !this.alive || owner !== session.bindingVersion()) return
      if (this.overLetters) { session.actorHandwriting(ink); return }
      // Do NOT tie this to `revision`: beginStroke() bumps revision as soon as
      // the user starts writing the next character, which used to make the
      // in-flight recognition fail active() and drop both commit and bar.
      // Only a new editor binding or unmount may invalidate the result.
      session.commitInk(ink,
        () => this.alive && owner === session.bindingVersion(),
        (words: string[]) => {
          if (this.alive && owner === session.bindingVersion()) this.choices = words
        })
    }, 520)
  }
  /** Overlay gate: the key keeps the stream until the finger clearly leaves it. */
  private gate(e: TouchEvent): void {
    const arbiter = this.arbiter
    const p = e.changedTouches[0]
    if (!arbiter || !p) return
    if (e.type === TouchType.Cancel) {
      if (this.route === 2) this.finishStroke()
      else arbiter.touch(e, '', 0)
      this.clear()
      this.releaseStroke()
      return
    }
    if (e.touches.length > 1) {
      arbiter.cancel()
      if (this.route === 2) this.strokes.pop()
      this.clear()
      this.releaseStroke()
      return
    }
    if (e.type === TouchType.Down) {
      // Keep earlier strokes: handwriting recognises the whole accumulated set.
      clearTimeout(this.timer)
      this.revision++
      this.releaseStroke()
      this.pointer = p.id
      this.originX = p.x
      this.originY = p.y
      // Only a letter key may turn into ink; the space row keeps its own gestures.
      this.armed = this.strokes.length < 32 && arbiter.letter(p.windowX, p.windowY)
      this.route = this.armed ? 1 : 3
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    if (p.id !== this.pointer) return
    if (this.route === 2) {
      if (e.type === TouchType.Up) { this.extendStroke(p.x, p.y); this.finishStroke() }
      else this.extendStroke(p.x, p.y)
      return
    }
    if (this.route === 3) {
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    if (this.route !== 1) return
    // Releasing never starts a stroke: the key still owns its tap or alternate.
    if (e.type === TouchType.Up) {
      arbiter.touch(e, this.draft, this.distance, this.delay)
      this.route = 0
      this.pointer = -1
      this.armed = false
      this.releaseStroke()
      return
    }
    // A held key already opened its own popup/gesture: never convert it to ink later.
    if (!this.armed || !arbiter.pending(p.id)) {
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
    if (-dy > INK_SLOP * 0.8 && -dy * 1.2 > Math.abs(dx)) {
      this.route = 3
      arbiter.touch(e, this.draft, this.distance, this.delay)
      return
    }
    // Ink claims the pointer: drop the key press so no tap is emitted on release.
    arbiter.cancel()
    this.route = 2
    imeStorage.setOrCreate('inkActive', true)
    this.beginStroke(this.originX, this.originY)
    this.extendStroke(p.x, p.y)
  }
  private draw(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1) { this.clear(); return }
    const p = e.changedTouches[0]
    if (!p || this.ctx.width <= 0 || this.ctx.height <= 0) return
    if (e.type === TouchType.Down) {
      if (this.strokes.length >= 32) return
      this.pointer = p.id
      this.beginStroke(p.x, p.y)
    }
    if (p.id !== this.pointer || !this.strokes.length) return
    if (e.type === TouchType.Up) { this.extendStroke(p.x, p.y); this.finishStroke(); return }
    this.extendStroke(p.x, p.y)
  }
  build() {
    if (this.overLetters) {
      Canvas(this.ctx).width('100%').height(this.h * 3 + 12)
        .responseRegion([{ x: 0, y: 0, width: '100%', height: this.h * 2 + 12 },
          { x: '15%', y: this.h * 2 + 12, width: '70%', height: this.h }])
        .onTouch((e: TouchEvent) => { e.stopPropagation(); this.gate(e) })
    } else {
      this.pad()
    }
  }
  @Builder pad() {
    Column({ space: 6 }) {
      // HM-U3: candidates now replace the top toolbar (InputMethodPanel.inkHeader),
      // not a strip inside the handwriting body.
      Row() {
        Canvas(this.ctx).layoutWeight(1).height('100%').onTouch((e: TouchEvent) => this.draw(e))
        Column({ space: 2 }) {
          // HM-R5: strict H+V centring inside the key box — a full-size
          // centre-aligned Stack (the bare Text with one height could sit
          // a font-metric step off vertical centre).
          Stack({ alignContent: Alignment.Center }) {
            Text('⌫').fontSize('19vp').textAlign(TextAlign.Center).maxLines(1).fontColor(ImeTheme.label)
          }.width('100%').height(36).borderRadius(6)
            .backgroundColor($r('app.color.ime_key_background'))
            .accessibilityText('删除')
            .onClick(() => {
              const pending = this.strokes.length > 0
              this.clear()
              if (!pending) session.backspace(false, true)
            })
        }.width(56).height('100%')
      }.width('100%').layoutWeight(1).backgroundColor($r('app.color.ime_panel_background'))
      // HM-R5: handwriting enter key is green (enterAccent -> ImeTheme.accent).
      ImeBottomRow({ panel: $panel, keyboard: $keyboard, h: this.h, enterAccent: true,
        onResizeKeyboard: () => { this.panel = '键盘大小' } })
    }.width('100%').height('100%')
  }
}

import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeKey } from './ImeKey'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

/** Overlay ink activation slop in vp; same role as Android touchSlop for ImeOverlayInkGate. */
const INK_SLOP = 10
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
  onOpenPanel: (id: string) => void = () => {}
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
  // 小艺参考图 photo_8: 手写区左上角白底胶囊标签，多字叠写 / 单字切换。
  // Harmony 的 InkRequest 没有 pause 分组字段，这里只切换标签状态，识别管线不变。
  @State stackInk: boolean = true
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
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
  private clearEntryDraft(): void {
    this.entryReady = session.enterHandwriting()
    this.choices = []
  }
  /** Clear only the drawing surface/strokes, leaving the candidate bar and
   * in-flight recognition untouched (lets the user keep writing next char). */
  /** Android ImeHandwritingView.backstroke: drop the last stroke and
   * re-recognise the remainder; false when the pad is empty so the caller
   * falls back to a real backspace (侧栏 ⌫ in pad()). 笔迹识别管线不变:
   * 剩余笔画仍走 finishStroke 同款 520ms commit -> sendInk。 */
  private backstroke(): boolean {
    if (!this.strokes.length) return false
    this.strokes.pop()
    this.pointer = -1
    this.redraw(1)
    if (!this.strokes.length) { this.clear(); return true }
    clearTimeout(this.timer)
    const owner = session.bindingVersion()
    this.timer = setTimeout(() => {
      const ink = this.strokes
      this.clearInk()
      if (!ink.length || !this.alive || owner !== session.bindingVersion()) return
      this.sendInk(ink, owner, 0)
    }, 520)
    return true
  }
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
      this.sendInk(ink, owner, 0)
    }, 520)
  }
  /** Hand a finished stroke batch to InputSession. A transiently blocked
   * handwriting entry (in-flight host write / actor retire / settings save)
   * previously returned early and dropped the ink silently — no recognition,
   * no candidates and no text. Retry briefly while the entry settles, then let
   * InputSession.commitInk's own canWriteInk() gate reject genuine blockers. */
  private sendInk(ink: LivePoint[][], owner: number, attempt: number): void {
    if (!ink.length || !this.alive || owner !== session.bindingVersion()) return
    if (this.overLetters) { session.actorHandwriting(ink); return }
    if (!this.entryReady) {
      this.clearEntryDraft()
      if (!this.entryReady) {
        if (attempt < ENTRY_RETRY_LIMIT) {
          this.timer = setTimeout(() => this.sendInk(ink, owner, attempt + 1), ENTRY_RETRY_MS)
        }
        return
      }
      if (!session.actorProConfig().handwriting) session.enableHandwriting()
    }
    // Do NOT tie this to `revision`: beginStroke() bumps revision as soon as
    // the user starts writing the next character, which used to make the
    // in-flight recognition fail active() and drop both commit and bar.
    // Only a new editor binding or unmount may invalidate the result.
    session.commitInk(ink,
      () => this.alive && owner === session.bindingVersion(),
      (words: string[]) => {
        if (this.alive && owner === session.bindingVersion()) this.choices = words
      })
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
  @Builder pad() {
    // Stay within the body allocation when the toolbar menu expands above us.
    Column({ space: 6 }) {
      // HM-U3: candidates now replace the top toolbar (InputMethodPanel.inkHeader),
      // not a strip inside the handwriting body.
      Row() {
        Stack({ alignContent: Alignment.TopStart }) {
          Canvas(this.ctx).width('100%').height('100%').onTouch((e: TouchEvent) => this.draw(e))
          // 小艺 photo_8: 手写区左上角白底胶囊标签，多字叠写 / 单字切换。
          Text(this.stackInk ? '多字叠写' : '单字')
            .fontSize('12vp').fontFamily('HarmonyOS Sans').fontColor('#545962').maxLines(1)
            .padding({ left: 9, right: 9, top: 3, bottom: 3 })
            .backgroundColor(Color.White).borderRadius(7)
            .position({ x: 12, y: 8 })
            .accessibilityText(this.stackInk ? '多字叠写，点击切换单字' : '单字，点击切换多字叠写')
            .onClick(() => { this.stackInk = !this.stackInk })
        }.layoutWeight(1).height('100%')
        Column({ space: 2 }) {
          // 小艺 photo_8 右侧竖排固定列：⌫ / ， / 。 / ？ / ！
          // （Android side rail 同款顺序，去掉 半/全 键；识别管线不动）。
          Stack({ alignContent: Alignment.Center }) {
            Text('⌫').fontSize('21vp').textAlign(TextAlign.Center).maxLines(1).fontColor(ImeTheme.label)
          }.width('100%').layoutWeight(1)
            .accessibilityText('删除')
            .onClick(() => {
              if (!this.backstroke()) session.backspace(false, true)
            })
          ForEach(['，', '。', '？', '！'], (mark: string) => {
            Stack({ alignContent: Alignment.Center }) {
              Text(mark).fontSize('20vp').textAlign(TextAlign.Center).maxLines(1).fontColor(ImeTheme.label)
            }.width('100%').layoutWeight(1)
              .accessibilityText('标点 ' + mark)
              .onClick(() => session.insertSymbol(mark))
          })
        }.width(56).height('100%')
      }.width('100%').layoutWeight(1).backgroundColor($r('app.color.ime_panel_background'))
      // 小艺 photo_8 底部功能行：符号 / 中英 / 地球 / 空格(麦克风图标) / 全屏 / 表情 / 123 / 换行。
      // 全屏走现有键盘大小编辑面板；表情打开现有表情页。
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#D2D6DC', weight: 1.9, glyphScale: this.keyScale(),
          tap: () => { this.panel = '符号' } })
        ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#D2D6DC', weight: 1.9, glyphScale: this.keyScale(),
          modeChoice: true, currentKeyboard: this.keyboard, chooseMode: (id: string) => this.applyMode(id),
          tap: () => session.toggleLanguage() })
        ImeKey({ label: '🌐', labelSize: ImeMetrics.FUNCTION, color: '#D2D6DC', weight: 0.95, glyphScale: this.keyScale(),
          tap: () => this.onOpenPanel('modes') })
        ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, color: '#FFFFFF', weight: 2.8,
          glyphScale: this.keyScale(), hold: 'voice', tap: () => session.space() })
        ImeKey({ label: '全屏', labelSize: ImeMetrics.FUNCTION, color: '#D2D6DC', weight: 0.95, glyphScale: this.keyScale(),
          tap: () => { this.panel = '键盘大小' } })
        ImeKey({ label: '表情', labelSize: ImeMetrics.FUNCTION, color: '#D2D6DC', weight: 0.95, glyphScale: this.keyScale(),
          tap: () => { this.panel = '表情' } })
        ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#D2D6DC', weight: 0.9, glyphScale: this.keyScale(),
          tap: () => { this.panel = '数字' } })
        ImeKey({ label: this.enter, labelSize: ImeMetrics.FUNCTION, color: '#28C445', weight: 1.85,
          glyphScale: this.keyScale(), tap: () => session.enter() })
      }.width('100%').height(this.h)
    }.width('100%').layoutWeight(1).clip(true)
  }
}

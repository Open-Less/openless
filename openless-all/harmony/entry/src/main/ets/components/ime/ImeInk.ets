import { inputSession as session } from '../../inputmethod/InputSession'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeBottomRow } from './ImeKey'

@Component
export struct ImeInk {
  @Link panel: string
  @Prop h: number = 44
  @Prop overLetters: boolean = false
  @State choices: string[] = []
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(new RenderingContextSettings(true))
  private strokes: LivePoint[][] = []
  private timer: number = -1
  @LocalStorageProp('inkWidth') thickness: number = 3
  @LocalStorageProp('inkColor') color: number = 0
  private pointer: number = -1
  private revision: number = 0
  private clear(): void {
    this.pointer = -1
    this.revision++
    clearTimeout(this.timer)
    this.ctx.clearRect(0, 0, this.ctx.width, this.ctx.height)
    this.strokes = []
    this.choices = []
  }
  aboutToDisappear(): void { this.clear() }
  private draw(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1) { this.clear(); return }
    const p = e.changedTouches[0]
    if (!p || this.ctx.width <= 0 || this.ctx.height <= 0) return
    if (e.type === TouchType.Down) {
      if (this.strokes.length >= 32) return
      this.pointer = p.id
      this.revision++
      clearTimeout(this.timer)
      this.choices = []
      this.strokes.push([])
      this.ctx.beginPath()
      this.ctx.lineWidth = this.thickness
      this.ctx.strokeStyle = ['#347CDC', '#777777', '#D44940'][this.color] || '#347CDC'
      this.ctx.lineCap = 'round'
      this.ctx.moveTo(p.x, p.y)
    }
    if (p.id !== this.pointer || !this.strokes.length) return
    const stroke = this.strokes[this.strokes.length - 1]
    if (stroke.length < 256) {
      stroke.push({ x: Math.max(0, Math.min(1, p.x / this.ctx.width)),
        y: Math.max(0, Math.min(1, p.y / this.ctx.height)) })
      this.ctx.lineTo(p.x + (stroke.length === 1 ? 0.1 : 0), p.y)
      this.ctx.stroke()
    }
    if (e.type === TouchType.Up) {
      this.pointer = -1
      const token = this.revision
      const owner = session.bindingVersion()
      this.timer = setTimeout(() => {
        const ink = this.strokes
        this.clear()
        if (owner !== session.bindingVersion() || !ink.length) return
        if (this.overLetters) { session.actorHandwriting(ink); return }
        session.commitInk(ink, () => this.revision === token + 1 && owner === session.bindingVersion(),
          (words: string[]) => { this.choices = words })
      }, 520)
    }
  }
  build() {
    if (this.overLetters) {
      Canvas(this.ctx).width('100%').height(this.h * 3 + 12)
        .responseRegion([{ x: 0, y: 0, width: '100%', height: this.h * 2 + 12 },
          { x: '15%', y: this.h * 2 + 12, width: '70%', height: this.h }])
        .onTouch((e: TouchEvent) => { e.stopPropagation(); this.draw(e) })
    } else {
      this.pad()
    }
  }
  @Builder pad() {
    Column({ space: 6 }) {
      Row() {
        Canvas(this.ctx).layoutWeight(1).height('100%').onTouch((e: TouchEvent) => this.draw(e))
        Column() {
          Text('⌫').height(36).onClick(() => {
            const pending = this.strokes.length > 0
            this.clear()
            if (!pending) session.backspace(false, true)
          })
          ForEach(this.choices.slice(1, 5), (word: string) => {
            Text(word).layoutWeight(1).onClick(() => session.replaceInk(word))
          })
        }.width(48).height('100%')
      }.width('100%').layoutWeight(1).backgroundColor($r('app.color.ime_panel_background'))
      ImeBottomRow({ panel: $panel, h: this.h })
    }.width('100%').height('100%')
  }
}

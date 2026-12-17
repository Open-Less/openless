import { inputSession as session } from '../../inputmethod/InputSession'
import type { LivePoint } from '../../imeactor/ImeLiveController'
import { ImeBottomRow } from './ImeKey'

@Component
export struct ImeInk {
  @Link panel: string
  @Prop h: number = 44
  @State choices: string[] = []
  private ctx: CanvasRenderingContext2D = new CanvasRenderingContext2D(new RenderingContextSettings(true))
  private strokes: LivePoint[][] = []
  private timer: number = -1
  private revision: number = 0
  private clear(): void {
    this.revision++
    clearTimeout(this.timer)
    this.ctx.clearRect(0, 0, this.ctx.width, this.ctx.height)
    this.strokes = []
    this.choices = []
  }
  aboutToDisappear(): void { this.clear() }
  private draw(e: TouchEvent): void {
    if (e.type === TouchType.Cancel) { this.clear(); return }
    if (e.type === TouchType.Up) {
      const token = this.revision
      const owner = session.bindingVersion()
      this.timer = setTimeout(() => {
        const ink = this.strokes
        this.clear()
        if (owner !== session.bindingVersion() || !ink.length) return
        session.commitInk(ink, () => this.revision === token + 1 && owner === session.bindingVersion(),
          (words: string[]) => { this.choices = words })
      }, 520)
      return
    }
    const p = e.touches[0]
    if (!p) return
    if (e.type === TouchType.Down) {
      this.revision++
      clearTimeout(this.timer)
      this.choices = []
      this.strokes.push([])
      this.ctx.beginPath()
      this.ctx.lineWidth = 3
      this.ctx.lineCap = 'round'
      this.ctx.moveTo(p.x, p.y)
    }
    if (!this.strokes.length) return
    this.strokes[this.strokes.length-1].push({ x: p.x, y: p.y })
    this.ctx.lineTo(p.x, p.y)
    this.ctx.stroke()
  }
  build() {
    Column({ space: 6 }) {
      Row() {
        Canvas(this.ctx).layoutWeight(1).height('100%').onTouch((e: TouchEvent) => this.draw(e))
        Column() {
          Text('⌫').height(36).onClick(() => { this.clear(); session.backspace(false, true) })
          ForEach(this.choices.slice(1, 5), (word: string) => {
            Text(word).layoutWeight(1).onClick(() => session.replaceInk(word))
          })
        }.width(48).height('100%')
      }.width('100%').layoutWeight(1).backgroundColor('#DADDE1')
      ImeBottomRow({ panel: $panel, h: this.h })
    }.width('100%').height('100%')
  }
}

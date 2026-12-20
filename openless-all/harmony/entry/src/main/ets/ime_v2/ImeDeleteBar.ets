import { ImeThemeV2 as T } from './ImeThemeV2'

export enum DeletePhase {
  Idle, Pressed, ClearArmed, Suppressed, Preview, Repeat
}

/** Preview never mutates the editor. Only release commits a grapheme count. */
export class DeleteGesture {
  phase: DeletePhase = DeletePhase.Idle
  steps: number = 0

  move(dx: number, dy: number): void {
    if (this.phase === DeletePhase.Idle) return
    const clear = -dy > 30 && -dy > 1.3 * Math.abs(dx)
    const left = -dx >= 20 && -dx > 1.3 * Math.abs(dy)
    if (this.phase === DeletePhase.Repeat) {
      if (Math.abs(dx) >= 20 || Math.abs(dy) > 30) this.phase = DeletePhase.Idle
      return
    }
    if (dy > 30) {
      this.phase = DeletePhase.Idle
      this.steps = 0
    } else if (left || this.phase === DeletePhase.Preview) {
      this.phase = DeletePhase.Preview
      this.steps = left ? Math.min(128, Math.floor(-dx / 20)) : 0
    } else if (clear && this.phase === DeletePhase.Pressed) {
      this.phase = DeletePhase.ClearArmed
    } else if (!clear && this.phase === DeletePhase.ClearArmed) {
      this.phase = DeletePhase.Suppressed
    } else if (dx >= 20 && this.phase === DeletePhase.Pressed) {
      this.phase = DeletePhase.Suppressed
    }
  }
}

@Component
export struct ImeDeleteBar {
  // Coordinates relative to the keyboard body. Mount outside clipping grids.
  @Prop keyLeft: number = 0
  @Prop keyTop: number = 0
  @Prop panelWidth: number = T.referenceWidth
  @Prop bodyHeight: number = T.referenceHeight
  @Prop bodyTop: number = T.headerHeight
  @Prop composing: boolean = false
  @Prop @Watch('abortPress') sessionEpoch: number = 0
  @Prop holdDelay: number = T.holdDelay
  @Prop repeatMs: number = 80
  onDelete: (count: number) => Promise<boolean> = async (_count: number) => false
  onClear: (codes: boolean) => void = (_codes: boolean) => {}
  onArm?: () => void

  @State private phase: DeletePhase = DeletePhase.Idle
  @State private count: number = 0
  @State private capWidth: number = 0
  private gestureState: DeleteGesture = new DeleteGesture()
  private pointerId: number = -1
  private originX: number = 0
  private originY: number = 0
  private generation: number = 0
  private timerId: number = -1
  private clearCodes: boolean = false
  private readonly stripWidth: number = 96
  private readonly stripHeight: number = 26

  aboutToDisappear(): void {
    this.abortPress()
  }

  private abortPress(): void {
    this.generation++
    if (this.timerId >= 0) clearTimeout(this.timerId)
    this.timerId = -1
    this.pointerId = -1
    this.gestureState = new DeleteGesture()
    this.phase = DeletePhase.Idle
    this.count = 0
  }

  private async repeatDelete(token: number): Promise<void> {
    if (token !== this.generation || (this.phase !== DeletePhase.Pressed &&
      this.phase !== DeletePhase.Repeat)) return
    this.gestureState.phase = DeletePhase.Repeat
    this.phase = DeletePhase.Repeat
    try {
      const accepted = await this.onDelete(1)
      if (token !== this.generation) return
      if (!accepted) {
        this.abortPress()
        return
      }
      this.timerId = setTimeout(() => { this.repeatDelete(token) }, this.repeatMs)
    } catch {
      if (token === this.generation) this.abortPress()
    }
  }

  private beginPress(point: TouchObject): void {
    this.abortPress()
    this.pointerId = point.id
    this.originX = point.windowX
    this.originY = point.windowY
    this.clearCodes = this.composing
    this.gestureState.phase = DeletePhase.Pressed
    this.phase = DeletePhase.Pressed
    const token = this.generation
    this.timerId = setTimeout(() => { this.repeatDelete(token) }, T.holdMs(this.holdDelay))
  }

  private release(): void {
    const ending = this.phase
    const steps = ending === DeletePhase.Pressed ? 1 : this.count
    const codes = this.clearCodes
    this.abortPress()
    if (ending === DeletePhase.ClearArmed && codes === this.composing) {
      this.onClear(codes)
    } else if (steps > 0) {
      this.onDelete(steps).catch(() => false)
    }
  }

  private track(event: TouchEvent): void {
    if (event.type === TouchType.Cancel || event.touches.length > 1 || !event.changedTouches.length) {
      this.abortPress()
      return
    }
    const point = event.changedTouches[0]
    if (event.type === TouchType.Down) {
      this.beginPress(point)
      return
    }
    if (point.id !== this.pointerId) return
    this.gestureState.move(point.windowX - this.originX, point.windowY - this.originY)
    const previous = this.phase
    this.phase = this.gestureState.phase
    this.count = this.gestureState.steps
    if (this.phase === DeletePhase.Idle) {
      this.abortPress()
      return
    }
    if (previous !== this.phase && this.phase === DeletePhase.ClearArmed) this.onArm?.()
    if (event.type === TouchType.Up) this.release()
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      Text('⌫')
        .width('100%').height('100%').textAlign(TextAlign.Center)
        .fontSize(T.font(T.keyFont)).fontColor(T.label)
        .borderRadius(T.keyRadius).backgroundColor(T.functionKey)
        .accessibilityText('删除')
        .onTouch((event: TouchEvent) => this.track(event))
      if (this.phase === DeletePhase.Pressed || this.phase === DeletePhase.ClearArmed ||
        this.phase === DeletePhase.Preview) {
        Text(this.phase === DeletePhase.Preview ? `删除 ${this.count}` :
          (this.clearCodes ? '清除编码' : '清空全部文字'))
          .fontSize(T.font(T.hintFont)).fontColor(T.onAccent)
          .width(this.stripWidth).height(this.stripHeight).textAlign(TextAlign.Center)
          .borderRadius(4).backgroundColor(this.phase === DeletePhase.ClearArmed ? T.error : T.accent)
          .position({ x: T.hintOffset(this.keyLeft, this.capWidth, this.panelWidth, this.stripWidth),
            y: T.hintTop(this.keyTop, this.bodyTop, this.bodyHeight, this.stripHeight) })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%').height('100%').clip(false)
    .zIndex(this.phase === DeletePhase.Idle ? 0 : 1)
    .onAreaChange((_old: Area, area: Area) => { this.capWidth = Number(area.width) })
  }
}

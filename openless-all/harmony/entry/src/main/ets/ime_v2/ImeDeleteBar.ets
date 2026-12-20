import { ImeThemeV2 as T } from './ImeThemeV2'
import { inputSession as session } from '../inputmethod/InputSession'

export enum DeletePhase {
  Idle, Pressed, ClearArmed, Suppressed, Preview, Repeat
}

/** Preview never mutates the editor. Only release commits a grapheme count. */
export class DeleteGesture {
  phase: DeletePhase = DeletePhase.Idle
  steps: number = 0

  move(dx: number, dy: number): void {
    if (this.phase === DeletePhase.Idle || this.phase === DeletePhase.Suppressed) return
    const clear = -dy > 30 && -dy > 1.3 * Math.abs(dx)
    const left = -dx >= 20 && -dx > 1.3 * Math.abs(dy)
    if (this.phase === DeletePhase.Repeat) {
      if (-dx > 20 || -dy > 30) this.phase = DeletePhase.Suppressed
      this.steps = 0
      return
    }
    if (this.phase === DeletePhase.ClearArmed) {
      if (!clear) this.phase = DeletePhase.Suppressed
      return
    }
    if (this.phase === DeletePhase.Preview) {
      this.steps = dy > 30 || dx > -20 ? 0 : Math.min(128, 1 + Math.floor((-dx - 20) / 20))
    } else if (clear && this.phase === DeletePhase.Pressed) {
      this.phase = DeletePhase.ClearArmed
    } else if (left) {
      this.phase = DeletePhase.Preview
      this.steps = Math.min(128, 1 + Math.floor((-dx - 20) / 20))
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
  @Prop preedit: string = ''
  @Prop wordMode: boolean = false
  @Prop overlayKey: boolean = false
  private owner: number = -1
  @Prop @Watch('abortPress') sessionEpoch: number = 0
  @Prop holdDelay: number = T.holdDelay
  @Prop repeatMs: number = 80
  onDelete: (count: number, swipe: boolean, repeat: boolean) => boolean = () => false
  onClear: (codes: boolean, expectedPreedit: string) => void = (_codes: boolean, _expectedPreedit: string) => {}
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
  private clearReleaseAllowed: boolean = false
  private pressedPreedit: string = ''
  private readonly stripWidth: number = 96
  private readonly stripHeight: number = 26

  aboutToDisappear(): void {
    this.abortPress()
  }

  private abortPress(): void {
    this.generation++
    if (this.timerId >= 0) clearTimeout(this.timerId)
    this.timerId = -1
    if (this.pointerId >= 0 && this.owner === session.bindingVersion()) session.endDeletePress()
    this.pointerId = -1
    this.clearReleaseAllowed = false
    this.gestureState = new DeleteGesture()
    this.phase = DeletePhase.Idle
    this.count = 0
  }

  private repeatDelete(token: number): void {
    if (token !== this.generation || (this.phase !== DeletePhase.Pressed &&
      this.phase !== DeletePhase.Repeat)) return
    this.gestureState.phase = DeletePhase.Repeat
    this.phase = DeletePhase.Repeat
    try {
      const accepted = this.owner === session.bindingVersion() && this.onDelete(1, false, true)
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
    this.owner = session.bindingVersion()
    session.beginDeletePress()
    this.pointerId = point.id
    this.originX = point.windowX
    this.originY = point.windowY
    this.clearCodes = this.composing
    this.clearReleaseAllowed = false
    this.pressedPreedit = this.preedit
    this.gestureState.phase = DeletePhase.Pressed
    this.phase = DeletePhase.Pressed
    const token = this.generation
    this.timerId = setTimeout(() => { this.repeatDelete(token) }, T.holdMs(this.holdDelay))
  }

  private release(): void {
    const ending = this.phase
    const steps = ending === DeletePhase.Preview ? this.count : 0
    const codes = this.clearCodes
    const clearReleaseAllowed = this.clearReleaseAllowed
    const shortPress = ending === DeletePhase.Pressed
    this.abortPress()
    if (this.owner !== session.bindingVersion()) return
    if (ending === DeletePhase.ClearArmed && clearReleaseAllowed && codes === this.composing) {
      this.onClear(codes, this.pressedPreedit)
    } else if (steps > 0) {
      this.onDelete(steps, true, false)
    } else if (shortPress) {
      this.onDelete(1, false, false)
    }
  }

  private track(event: TouchEvent): void {
    if (event.type === TouchType.Cancel || event.touches.length > 1) {
      this.abortPress()
      return
    }
    const points = event.changedTouches.length ? event.changedTouches : event.touches
    if (event.type === TouchType.Down) {
      if (!points.length) return
      if (this.pointerId >= 0) this.abortPress()
      else this.beginPress(points[0])
      return
    }
    if (this.owner !== session.bindingVersion()) {
      this.abortPress()
      return
    }
    const point = points.find((touch: TouchObject) => touch.id === this.pointerId)
    if (!point) {
      if (event.type === TouchType.Up) this.release()
      return
    }
    const dx = point.windowX - this.originX
    const dy = point.windowY - this.originY
    this.clearReleaseAllowed = -dy > 30 && -dy > 1.3 * Math.abs(dx)
    if (this.phase === DeletePhase.Pressed && (Math.abs(dx) > 8 || Math.abs(dy) > 8)) {
      clearTimeout(this.timerId)
      this.timerId = -1
    }
    this.gestureState.move(dx, dy)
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
      Text(this.overlayKey ? '' : '⌫')
        .width('100%').height('100%').textAlign(TextAlign.Center)
        .fontSize(T.font(T.keyFont)).fontColor(T.label)
        .borderRadius(T.keyRadius).backgroundColor(this.overlayKey ? Color.Transparent : T.functionKey)
        .hitTestBehavior(HitTestMode.None)
      if (this.phase === DeletePhase.Pressed || this.phase === DeletePhase.ClearArmed ||
        this.phase === DeletePhase.Preview) {
        Text(this.phase === DeletePhase.Preview ? (this.count ? `删${this.count}${this.wordMode && !this.clearCodes ? '词' : '字'}` : '取消') :
          (this.clearCodes ? '清除编码' : this.wordMode ? '清空全部文字' : '全选文字'))
          .fontSize(T.font(T.hintFont)).fontColor(T.onAccent)
          .width(this.stripWidth).height(this.stripHeight).textAlign(TextAlign.Center)
          .borderRadius(4).backgroundColor(this.phase === DeletePhase.ClearArmed ? T.error : T.accent)
          .position({ x: T.hintOffset(this.keyLeft, this.capWidth, this.panelWidth, this.stripWidth),
            y: T.hintTop(this.keyTop, this.bodyTop, this.bodyHeight, this.stripHeight) })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%').height('100%').clip(false)
    .hitTestBehavior(HitTestMode.Block)
    .accessibilityText('删除')
    .onTouch((event: TouchEvent) => {
      event.stopPropagation()
      this.track(event)
    })
    .zIndex(this.phase === DeletePhase.Idle ? 0 : 1)
    .onAreaChange((_old: Area, area: Area) => { this.capWidth = Number(area.width) })
  }
}

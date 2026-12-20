import { ImeKeyTone, ImeThemeV2 as T } from './ImeThemeV2'

@Component
export struct ImeKeyCap {
  @Prop label: string = ''
  @Prop secondary: string = ''
  @Prop tone: ImeKeyTone = ImeKeyTone.Primary
  @Prop fontFactor: number = 1
  @Prop keySize: number = T.keyFont
  @Prop holdDelay: number = T.holdDelay
  @Prop swipeDistance: number = T.swipeDistance
  @Prop @Watch('cancelPress') keyIdentity: string = ''
  @State private pressed: boolean = false
  onTap: () => void = () => {}
  onSwipeUp?: () => void
  onLongPress?: () => void

  private pointerId: number = -1
  private startX: number = 0
  private startY: number = 0
  private timerId: number = -1

  aboutToDisappear(): void {
    this.cancelPress()
  }

  private cancelPress(): void {
    if (this.timerId >= 0) clearTimeout(this.timerId)
    this.timerId = -1
    this.pointerId = -1
    this.pressed = false
  }

  private beginPress(point: TouchObject): void {
    this.pointerId = point.id
    this.startX = point.windowX
    this.startY = point.windowY
    this.pressed = true
    if (this.onLongPress !== undefined) {
      this.timerId = setTimeout(() => {
        if (!this.pressed) return
        this.cancelPress()
        this.onLongPress?.()
      }, T.holdMs(this.holdDelay))
    }
  }

  private track(event: TouchEvent): void {
    if (event.type === TouchType.Cancel || event.touches.length > 1 || !event.changedTouches.length) {
      this.cancelPress()
      return
    }
    const point = event.changedTouches[0]
    if (event.type === TouchType.Down) {
      this.beginPress(point)
      return
    }
    if (point.id !== this.pointerId) return
    const dx = point.windowX - this.startX
    const dy = point.windowY - this.startY
    if (this.onSwipeUp !== undefined && T.upward(dx, dy, this.swipeDistance)) {
      this.cancelPress()
      this.onSwipeUp?.()
      return
    }
    if (Math.max(Math.abs(dx), Math.abs(dy)) > this.swipeDistance) {
      this.cancelPress()
      return
    }
    if (event.type === TouchType.Up) {
      this.cancelPress()
      this.onTap()
    }
  }

  build() {
    Stack({ alignContent: Alignment.TopEnd }) {
      Row() {
        Text(this.label)
          .fontSize(T.keySize(this.keySize, this.fontFactor))
          .fontColor(T.ink(this.tone))
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
      .justifyContent(FlexAlign.Center)
      .width('100%').height('100%')
      if (this.secondary.length > 0) {
        Text(this.secondary)
          .fontSize(T.font(T.hintFont, this.fontFactor))
          .fontColor(T.hintSecondary)
          .maxLines(1)
          .margin({ top: 2, right: 4 })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width('100%').height('100%')
    .borderRadius(T.keyRadius * this.fontFactor)
    .backgroundColor(this.pressed ? T.selected : T.fill(this.tone))
    .accessibilityText(this.label)
    .onTouch((event: TouchEvent) => this.track(event))
  }
}

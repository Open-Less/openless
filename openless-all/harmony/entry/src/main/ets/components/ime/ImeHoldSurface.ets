import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'

// Presentation only. Each recording route owns its session and supplies its actions.
@Component
export struct ImeHoldSurface {
  @Prop phase: string = 'idle'
  @Prop holding: boolean = false
  @Prop audioReady: boolean = false
  @Prop armed: boolean = false
  @Prop slide: string = ''
  @Prop captureEnded: boolean = false
  @Prop picker: string = ''
  @Prop styleName: string = ''
  @Prop langName: string = ''
  @Prop transcript: string = ''
  @Prop holdHeight: number = 0
  @Prop shortSurface: boolean = false
  @Prop samples: number[] = new Array<number>(11).fill(0)
  @Prop reducedMotion: boolean = false
  onTileArea: (index: number, area: Area) => void = () => {}
  onTile: (index: number, action: string) => void = () => {}
  onFinish: () => void = () => {}
  onCancel: () => void = () => {}
  @BuilderParam options: () => void = this.noOptions
  @Builder noOptions() {}
  private holdScroll: Scroller = new Scroller()
  private active(): boolean { return this.phase === 'starting' || this.phase === 'recording' }
  private busy(): boolean { return this.phase === 'processing' || this.phase === 'inserting' }
  private cancellingHold(): boolean { return this.holding && this.armed }
  private reservePreview(): boolean {
    return !this.shortSurface && !this.holding && this.active()
  }
  private holdSize(): number {
    return this.shortSurface ? 24 : Math.max(36, Math.min(84, this.holdHeight - 300))
  }
  private holdCore(): number { return Math.max(this.shortSurface ? 24 : 36, this.holdSize() * 0.74) }
  private holdTitle(): string {
    if (this.busy()) return this.phase === 'inserting' ? '正在上屏…' : '正在识别…'
    if (this.armed && this.holding) return '松手取消输入'
    if (this.holding && this.slide === 'hold') return this.captureEnded ? '松手保留本次结果' : '松手保持录音'
    if (this.holding && this.slide === 'polish') return '松手选择资源包'
    if (this.holding && this.slide === 'translate') return '松手选择翻译语言'

    if (this.captureEnded) return '收音已结束'
    return !this.audioReady ? '正在准备麦克风…' : '正在聆听…'
  }
  private holdHint(): string {
    if (this.armed) return this.captureEnded ? '滑离取消键保留本次结果' : '滑离取消键继续录音'
    if (this.captureEnded) return this.holding && this.slide === 'hold' ? '收音已结束' : this.holding ? '松手处理 · 滑到上方选择操作' : ' '
    if (!this.audioReady && this.holding) return '请继续按住'
    return this.holding ? '松手结束 · 滑到上方选择操作' : ' '
  }
  private holdAction(): string {
    if (this.armed) return '松手取消'
    return this.captureEnded ? '收音已结束 · 继续处理' : '结束录音'
  }
  @Builder private latestLine() {
    Text(this.transcript).fontSize('14vp').fontColor(ImeTheme.label).width('90%').textAlign(TextAlign.Center)
      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis }).ellipsisMode(EllipsisMode.START)
  }
  @Builder slideTile(label: string, action: string, index: number) {
    Text(index === 1 ? (this.styleName || label) : index === 2 ? (this.langName || label) : label).fontSize(16).fontWeight(FontWeight.Medium).maxLines(1).minFontSize(11).maxFontSize(16)
      .textAlign(TextAlign.Center).height(this.shortSurface ? 34 : 54).layoutWeight(1).borderRadius(16)
      .fontColor(this.slide === action ? Color.White : ImeTheme.label)
      .backgroundColor(this.slide === action ? (index === 0 ? ImeTheme.error : ImeTheme.candidatePrimary) : ImeTheme.key)
      .onAreaChange((old: Area, area: Area) => this.onTileArea(index, area))
      .onClick(() => {
        if (!this.holding) this.onTile(index, action)
      })
  }
  build() {
    Column() {
      if (this.active()) {
        Row({ space: 10 }) {
          this.slideTile('取消', 'cancel', 0)
          this.slideTile('资源包', 'polish', 1)
          this.slideTile('翻译', 'translate', 2)
          if (this.holding) { this.slideTile('保持', 'hold', 3) }
        }.width('94%').constraintSize({ maxWidth: 600 }).hitTestBehavior(this.holding ? HitTestMode.None : HitTestMode.Default)
      }
      if (this.picker && this.phase === 'recording') {
        this.options()
      } else {
      if (!this.shortSurface) {
        Blank().layoutWeight(0.55)
      }
      Text(this.holdTitle()).fontSize(this.shortSurface ? 16 : 19).fontWeight(FontWeight.Medium).maxLines(1)
        .fontColor(this.armed ? ImeTheme.error : ImeTheme.label)
      Text(this.holdHint()).fontSize(14)
        .fontColor(ImeTheme.secondary).margin({ top: this.shortSurface ? 0 : 6 })
      if (!this.shortSurface) {
        Blank().layoutWeight(0.36)
      }
      Row({ space: 3 }) {
        if (this.cancellingHold() || this.captureEnded) {
          Stack() {
            if (this.holdSize() > 36) {
              Circle().width(this.holdSize()).height(this.holdSize())
                .fill(this.armed ? ImeTheme.error : ImeTheme.candidatePrimary).opacity(0.055)
            }
            Circle().width(this.holdCore()).height(this.holdCore())
              .fill(this.armed ? ImeTheme.error : ImeTheme.candidatePrimary).opacity(0.12)
            ImeToolIcon({ glyph: this.armed ? 'hide' : this.captureEnded ? 'square' : 'voice', iconSize: this.shortSurface ? 15 : Math.min(34, this.holdCore() * 0.61), foreground: this.armed ? ImeTheme.error : ImeTheme.candidatePrimary })
          }
        } else if (this.busy() || !this.audioReady) {
          LoadingProgress().width(24).height(24).color(ImeTheme.candidatePrimary)
        } else {
          ForEach([0,1,2,3,4,5,6,7,8,9,10,11,12,13,14,15,16,17,18,19,20], (i: number) => {
            Row().width(3).height((this.shortSurface ? 5 : 12) + (this.shortSurface ? 17 : 22) * this.samples[Math.abs(i - 10)]).borderRadius(2)
              .backgroundColor(this.armed ? ImeTheme.error : ImeTheme.secondary)
              .animation({ duration: this.reducedMotion ? 0 : 75, curve: Curve.EaseOut })
          }, (i: number) => String(i))
        }
      }.height(this.holdSize()).accessibilityText(this.cancellingHold() || this.busy() || this.captureEnded || !this.audioReady ? this.holdTitle() : '麦克风音量')
      if (this.reservePreview()) {
        Scroll(this.holdScroll) {
          Text(this.transcript).fontSize('16vp').fontColor(ImeTheme.label).width('100%')
            .onAreaChange(() => { if (this.reservePreview()) this.holdScroll.scrollEdge(Edge.Bottom) })
        }.layoutWeight(1).width('94%').padding(12).borderRadius(12)
          .backgroundColor(this.transcript ? ImeTheme.key : Color.Transparent)
      } else {
        Column() { this.latestLine() }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center).clip(true)
      }
      }
      if (this.active()) {
        Button(this.holdAction()).height(this.shortSurface ? 34 : 46)
          .backgroundColor(this.armed ? ImeTheme.error : ImeTheme.candidatePrimary)
          .enabled(!this.holding && this.phase === 'recording').onClick(() => this.onFinish())
      } else if (this.phase !== 'inserting') {
        Button('取消').height(42).backgroundColor(ImeTheme.separator).fontColor(ImeTheme.label).onClick(() => this.onCancel())
      }
    }.width('100%').height('100%').padding({ top: this.shortSurface ? 5 : 12, bottom: this.shortSurface ? 5 : 12 })
      .backgroundColor(ImeTheme.keyboard)
  }
}

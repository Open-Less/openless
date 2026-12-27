import { inputSession as session } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'

@Component
export struct ImeVoice {
  @Link panel: string
  @Prop compact: boolean = false
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('voiceCancelArmed') armed: boolean = false
  @LocalStorageProp('voiceLevel') level: number = 0
  @LocalStorageProp('status') status: string = ''
  @LocalStorageProp('keyboardPanelActualHeight') windowHeight: number = 148
  private timer: number = -1
  private pointer: number = -1
  private origin: number = 0
  private consumed: boolean = false
  private voiceToken: number = -1
  private pressEpoch: number = 0

  private active(): boolean { return this.phase === 'starting' || this.phase === 'recording' }
  private levelPercent(): number {
    return this.phase === 'recording' && Number.isFinite(this.level) ? Math.min(100, Math.max(0, this.level * 100)) : 0
  }
  private busy(): boolean { return this.phase === 'processing' || this.phase === 'inserting' }
  private copyOnly(): boolean { return this.phase === 'preview_only' || this.phase === 'outcome_unknown' }
  private result(): boolean { return this.copyOnly() || this.phase === 'review' }
  private micDiameter(): number { return this.compact ? Math.max(44, Math.min(60, this.windowHeight - 48)) : 68 }
  private hint(): string {
    if (this.armed && this.holding) return '松手取消 · 滑回继续'
    if (this.phase === 'starting') return '正在准备麦克风…'
    if (this.phase === 'recording') return this.holding ? '松手润色上屏 · 上滑取消' : '正在聆听 · 点结束润色上屏'
    if (this.phase === 'processing') return '正在识别并处理…'
    if (this.phase === 'inserting') return '正在上屏…'
    if (this.phase === 'review') return '确认后上屏'
    if (this.phase === 'idle') return '点按或按住说话'
    return this.status
  }
  private action(): string {
    if (this.copyOnly()) return '复制全文'
    if (this.phase === 'review') return '上屏'
    if (this.phase === 'error') return '重试'
    return this.active() ? '结束听写' : '开始听写'
  }
  private close(): void {
    if (this.phase === 'inserting') return
    if (this.phase !== 'idle') session.cancelVoice()
    else if (this.compact) panelLayout.select('standard')
    else this.panel = ''
  }
  private tap(): void {
    if (this.consumed) { this.consumed = false; return }
    if (this.copyOnly()) session.copyVoice()
    else if (this.phase === 'review') session.confirmVoice()
    else if (this.phase === 'recording' && !this.holding) session.stopVoice('default')
    else if (this.phase === 'idle' || this.phase === 'error') {
      if (this.phase === 'error') session.cancelVoice()
      session.startVoice()
    }
  }
  private touch(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1 || (e.type === TouchType.Down && this.pointer >= 0)) {
      this.cancelPress()
      return
    }
    const p = e.changedTouches.find((t: TouchObject) => e.type === TouchType.Down || t.id === this.pointer)
    if (!p) return
    if (e.type === TouchType.Down) {
      this.consumed = false
      if (this.phase !== 'idle') return
      this.pointer = p.id
      this.origin = p.windowY
      const epoch = ++this.pressEpoch
      this.timer = setTimeout(() => {
        if (epoch !== this.pressEpoch || this.phase !== 'idle' || this.pointer < 0) return
        this.consumed = true
        this.voiceToken = session.beginVoiceHold()
      }, 320)
    } else if (e.type === TouchType.Up || e.type === TouchType.Move) {
      if (session.ownsVoiceHold(this.voiceToken)) session.moveVoiceHold(p.windowY - this.origin)
      if (e.type === TouchType.Up) {
        clearTimeout(this.timer)
        this.pointer = -1
        this.pressEpoch++
        const token = this.voiceToken
        this.voiceToken = -1
        if (session.ownsVoiceHold(token)) session.releaseVoiceHold()
      }
    }
  }
  private cancelPress(): void {
    clearTimeout(this.timer)
    this.pressEpoch++
    this.pointer = -1
    this.consumed = true
    const token = this.voiceToken
    this.voiceToken = -1
    if (session.ownsVoiceHold(token)) session.cancelVoiceHold()
  }
  aboutToDisappear(): void {
    this.cancelPress()
  }
  build() {
    Column({ space: 6 }) {
      if (this.result() || this.phase === 'error' || (!this.compact && this.transcript)) {
        Scroll() {
          Text(this.phase === 'error' ? this.status : this.transcript).fontSize('15vp')
            .fontColor(this.phase === 'error' ? ImeTheme.error : ImeTheme.label).width('100%')
        }.layoutWeight(1).width('94%').padding(6).borderRadius(12).backgroundColor(ImeTheme.key)
      }
      if (this.phase !== 'error' && !(this.compact && this.result())) {
        Text(this.hint()).fontSize('13vp').fontWeight(FontWeight.Medium).maxLines(this.compact ? 1 : 2)
          .fontColor(this.armed && this.holding ? Color.White : ImeTheme.label)
          .backgroundColor(this.armed && this.holding ? ImeTheme.error : ImeTheme.key)
          .padding({ left: 12, right: 12, top: 4, bottom: 4 }).borderRadius(14)
      }
      Row({ space: 16 }) {
        Stack() {
          if (this.busy()) {
            LoadingProgress().width(28).height(28).color(ImeTheme.accent)
          } else if (this.active()) {
            Progress({ value: this.levelPercent(), total: 100, type: ProgressType.Ring })
              .width(32).height(32).color(this.phase === 'recording' ? ImeTheme.error : ImeTheme.accent)
              .hitTestBehavior(HitTestMode.None).accessibilityText('麦克风音量')
          }
        }.width(44).height(44)
        Button({ type: ButtonType.Circle }) {
          if (this.result() || this.phase === 'error') {
            Text(this.action()).fontSize('12vp').fontColor(Color.White).maxLines(2)
          } else {
            ImeToolIcon({ glyph: this.active() ? 'square' : 'voice', iconSize: this.micDiameter() * 0.42, foreground: '#FFFFFF' })
          }
        }.width(this.micDiameter()).height(this.micDiameter()).backgroundColor(this.holding && this.armed ? ImeTheme.error : ImeTheme.accent)
          .enabled(!this.busy()).accessibilityText(this.action())
          .onTouch((e: TouchEvent) => this.touch(e)).onClick(() => this.tap())
        Button({ type: ButtonType.Circle }) {
          ImeToolIcon({ glyph: 'close', iconSize: 18, foreground: '#FFFFFF' })
        }.width(44).height(44).backgroundColor(ImeTheme.secondary).enabled(this.phase !== 'inserting')
          .accessibilityText(this.active() ? '取消录音' : '关闭').onClick(() => this.close())
      }.justifyContent(FlexAlign.Center)
      if (!this.compact && this.phase === 'recording' && !this.holding) {
        Row({ space: 12 }) {
          Button('润色预览').onClick(() => session.stopVoice('polish'))
          Button('翻译预览').onClick(() => session.stopVoice('translate'))
        }
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(this.compact ? Color.Transparent : ImeTheme.keyboard)
  }
}

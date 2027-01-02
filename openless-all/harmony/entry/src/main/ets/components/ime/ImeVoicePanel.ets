import { inputSession as session } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
import { areaWidthVp } from '../../inputmethod/PanelPresentation'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeHoldSurface } from './ImeHoldSurface'
import { Api } from '../../data/Api'
import { RecordingStyle } from '../../inputmethod/VoiceClient'

@Component
struct FloatingChoice {
  @Prop label: string = ''
  @Prop selected: boolean = false
  @Prop choiceHeight: number = 40
  run: () => void = () => {}
  build() {
    Button() {
      Text(this.label).fontSize('14vp').fontColor(this.selected ? '#0958BA' : '#172338')
        .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
    }.width('100%').height(this.choiceHeight).padding({ left: 10, right: 10 }).borderRadius(this.choiceHeight / 2)
      .backgroundColor(Color.Transparent).backdropBlur(20)
      .linearGradient({ angle: 140, colors: [['#F0FFFFFF', 0], [this.selected ? '#C6A3D0FF' : '#B1F4FAFF', 0.6], ['#D6E4EEFA', 1]] })
      .border({ width: 1, color: this.selected ? '#659DF7' : '#C5FFFFFF' })
      .accessibilityText(this.label).onClick(() => this.run())
  }
}

@Component
export struct HoldOptions {
  @Prop computer: boolean = false
  @LocalStorageProp('computerVoiceHolding') computerHolding: boolean = false
  @LocalStorageProp('computerVoiceStyleId') computerStyleId: string = ''
  @LocalStorageProp('computerVoiceLangId') computerLangId: string = ''
  private selectedStyle(): string { return this.computer ? this.computerStyleId : this.styleId }
  private selectedLang(): string { return this.computer ? this.computerLangId : this.langId }
  @Prop floatingSize: number = 0
  @State private firstVisible: number = 0
  @Prop intent: string = ''
  @Prop system: boolean = false


  @State options: RecordingStyle[] = []
  @State message: string = '正在加载…'
  private active: boolean = false
  aboutToAppear(): void { this.active = true; this.load() }
  aboutToDisappear(): void { this.active = false }
  private async load(): Promise<void> {
    try {
      const list: RecordingStyle[] = []
      const translating = this.intent === 'translate'
      const ticket = translating && (this.system || !!this.selectedStyle())
      const issue = translating ? session.voiceTranslationIssue('') : this.selectedLang() ? session.voiceTranslationIssue(this.selectedLang()) : ''
      if (issue) {
        this.message = issue
        this.options = []
        return
      }
      if (this.system && translating) {
        list.push({ id: 'en', name: '英语' }, { id: 'ja', name: '日语' }, { id: 'ko', name: '韩语' })

      } else if (this.intent === 'translate') {
        const config = await Api.translationConfig()
        for (const lang of config.catalog) {
          if (!ticket || !session.voiceTranslationIssue(lang.code)) list.push({ id: lang.code, name: lang.nativeName })
        }
      } else {
        const styles = this.computer ? await session.computerRecordingStyles() : await session.recordingStyles()
        for (const style of styles) if (style.id !== 'builtin.raw') list.push(style)
      }
      if (!this.active) return
      this.options = list
      this.message = '没有可用选项，请检查设置'
    } catch (_) { if (this.active) this.message = '加载失败，请检查设置' }
  }
  private selectedId(): string { return this.intent === 'translate' ? this.selectedLang() : this.selectedStyle() }

  @Prop lift: number = 0
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('voiceStyleId') styleId: string = ''
  @LocalStorageProp('voiceLangId') langId: string = ''
  build() {
    if (this.floatingSize > 0) {
      List({ space: this.floatingSize / 12 }) {
        if (!this.options.length) {
          ListItem() {
            Text(this.message).fontSize('13vp').fontColor('#172338').padding(6).backgroundColor('#DAF1F7FF').borderRadius(14)
          }
          if (this.selectedId()) {
            ListItem() {
              FloatingChoice({ label: '清除选择', choiceHeight: this.floatingSize,
                run: () => { if (this.active) session.clearTakeOption(this.intent, this.selectedId()) } })
            }
          }
        }
        ForEach(this.options, (opt: RecordingStyle, index: number) => {
          ListItem() {
            FloatingChoice({ label: opt.name, selected: this.selectedId() === opt.id, choiceHeight: this.floatingSize,
              run: () => { if (this.active) session.chooseTakeOption(this.intent, opt) } })
          }.width(this.floatingSize * 176 / 108)
            .translate({ x: index === this.firstVisible ? 0 : this.floatingSize * 61 / 108 })
            .animation({ duration: 155, curve: Curve.EaseOut })
        }, (opt: RecordingStyle) => opt.id)
      }.width('100%').layoutWeight(1).clip(true).scrollBar(BarState.Off)
        .onScrollIndex((first: number) => { this.firstVisible = first })
        .scrollSnapAlign(ScrollSnapAlign.START).edgeEffect(EdgeEffect.Spring)
    } else {
      Scroll() {
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          if (!this.options.length) {
            Text(this.message).width('100%').textAlign(TextAlign.Center).fontSize(14).fontColor(ImeTheme.secondary).backgroundColor(Color.Transparent).borderRadius(12)
            if (this.selectedId() && !(this.computer ? this.computerHolding : this.holding)) {
              Button(this.intent === 'translate' ? '清除已选语言' : '清除已选资源包').height(40).margin(6)
                .fontSize(14).fontColor(ImeTheme.label).backgroundColor(ImeTheme.key)
                .onClick(() => {
                  if (!this.active) return
                  if (this.computer) session.chooseComputerOption(this.intent, { id: this.selectedId(), name: '' })
                  else session.clearTakeOption(this.intent, this.selectedId())
                })
            }
          }
          ForEach(this.options, (opt: RecordingStyle, i: number) => {
            Button(opt.name).width('30%').height(40).margin(3).fontSize(14).fontColor(ImeTheme.label)
              .backgroundColor(this.selectedId() === opt.id ? ImeTheme.separator : ImeTheme.key)
              .onAreaChange((old: Area, area: Area) => {
                const x = Number(area.globalPosition.x)
                const y = Number(area.globalPosition.y) - this.lift
                if (this.computer) session.setComputerOptionRect(this.intent, i, opt, x, y, Number(area.width), Number(area.height))
                else session.setOptionRect(this.intent, i, opt, x, y, Number(area.width), Number(area.height))
              })
              .onClick(() => {
                if (!this.active) return
                if (this.computer) session.chooseComputerOption(this.intent, opt)
                else session.chooseTakeOption(this.intent, opt)
              })
          }, (opt: RecordingStyle) => opt.id)
        }.width('100%')
      }.width('95%').layoutWeight(1).clip(true).align(Alignment.Top)
        .onAreaChange((old: Area, area: Area) => {
          const x = Number(area.globalPosition.x)
          const y = Number(area.globalPosition.y) - this.lift
          if (this.computer) session.setComputerOptionViewport(this.intent, x, y, Number(area.width), Number(area.height))
          else session.setOptionViewport(this.intent, x, y, Number(area.width), Number(area.height))
        })
    }
  }
}

@Component
export struct ImeVoice {
  @Link panel: string
  @Prop compact: boolean = false
  @Prop shortSurface: boolean = false
  @Prop holdHeight: number = 0
  @Prop holdLift: number = 0
  @LocalStorageProp('voicePhase') @Watch('syncCapture') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('voicePartial') partial: string = ''
  @LocalStorageProp('voiceHolding') holding: boolean = false

  @LocalStorageProp('voiceSystemListening') systemListening: boolean = false
  @LocalStorageProp('voiceCaptureEnded') captureEnded: boolean = false
  @LocalStorageProp('voiceCancelArmed') armed: boolean = false
  @LocalStorageProp('voiceSlide') slide: string = ''
  @LocalStorageProp('voicePicker') picker: string = ''
  @LocalStorageProp('voiceStyleName') @Watch('syncBadge') styleName: string = ''
  @LocalStorageProp('voiceLangName') @Watch('syncBadge') langName: string = ''
  @LocalStorageProp('voiceAudioReady') audioReady: boolean = false
  @LocalStorageProp('voiceLevel') level: number = 0
  @LocalStorageProp('status') status: string = ''
  @LocalStorageProp('keyboardPanelActualHeight') windowHeight: number = 148
  private timer: number = -1
  private pointer: number = -1
  private origin: number = 0
  private originX: number = 0
  private consumed: boolean = false
  private voiceToken: number = -1
  private pressEpoch: number = 0

  private active(): boolean { return this.phase === 'starting' || this.phase === 'recording' }
  private compactLastLine(): string {
    const text = (this.transcript || this.partial || '').trim()
    return text.slice(text.lastIndexOf('\n') + 1)
  }
  private showHoldSurface(): boolean {
    // The panel mic (unlike space) owns its touch inside this view. Keep it mounted until Up.
    return !this.compact && !(this.panel === '语音' && this.holding) && (this.active() || this.busy())
  }
  private levelPercent(): number {
    return this.phase === 'recording' && Number.isFinite(this.level) ? Math.min(100, Math.max(0, this.level * 100)) : 0
  }
  private busy(): boolean { return this.phase === 'processing' || this.phase === 'inserting' }
  private copyOnly(): boolean { return this.phase === 'preview_only' || this.phase === 'outcome_unknown' }
  private result(): boolean { return this.copyOnly() || this.phase === 'review' }
  private micDiameter(): number { return this.compact ? Math.max(44, Math.min(60, this.windowHeight - 48)) : this.shortSurface ? 44 : 68 }
  private hint(): string {
    if (this.armed && this.holding) return this.captureEnded ? '松手取消 · 滑回保留' : '松手取消 · 滑回继续'
    if (this.captureEnded && this.active()) return this.holding ? '收音已结束 · 松手识别' : '收音已结束 · 点结束识别'
    if (this.active() && !this.audioReady) return '正在准备麦克风…'
    if (this.active()) return this.holding ? '松手结束收音 · 上滑取消' : '正在聆听 · 点结束听写'
    if (this.phase === 'processing') return '正在识别并处理…'
    if (this.phase === 'inserting') return '正在上屏…'
    if (this.phase === 'review') return this.status.endsWith('请确认原文') ? this.status : ''
    if (this.phase === 'idle') return '点按或按住说话'
    return this.status
  }
  private cancellingHold(): boolean { return this.holding && this.armed }
  private showCaptureIndicator(): boolean {
    return (this.phase === 'recording' || (this.phase === 'starting' && this.audioReady)) && !this.captureEnded && !this.cancellingHold()
  }
  private action(): string {
    if (this.cancellingHold()) return '松手取消输入'
    if (this.phase === 'recording' && this.captureEnded) return this.holding ? '松手识别' : this.compact ? '正在处理' : '结束听写'
    if (this.copyOnly()) return '复制全文'
    if (this.phase === 'review') return this.status.endsWith('请确认原文') ? '原文上屏' : '上屏'
    if (this.phase === 'error') return '重试'
    return this.active() ? '结束听写' : '开始听写'
  }
  private close(): void {
    if (this.phase === 'inserting') return
    clearTimeout(this.gatherTimer)
    this.motionEpoch++
    this.gathering = false
    this.toolsOpen = false
    if (this.phase !== 'idle') session.cancelVoice()
    else if (this.compact) panelLayout.select('standard')
    else this.panel = ''
  }
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false
  @LocalStorageProp('voiceWave') samples: number[] = new Array<number>(11).fill(0)
  @Builder holdView() {
    ImeHoldSurface({
      phase: this.phase, holding: this.holding, audioReady: this.audioReady, armed: this.armed,
      slide: this.slide, captureEnded: this.captureEnded, picker: this.picker,
      styleName: this.styleName, langName: this.langName, transcript: this.transcript,
      holdHeight: this.holdHeight, shortSurface: this.shortSurface, samples: this.samples, reducedMotion: this.reducedMotion,
      onTileArea: (index: number, area: Area) => session.setHoldRect(index, Number(area.globalPosition.x),
        Number(area.globalPosition.y) - this.holdLift, Number(area.width), Number(area.height)),
      onTile: (index: number, action: string) => {
        if (index === 0) session.cancelVoice()
        else session.changeVoicePicker(index === 3 || this.picker === action ? '' : action)
      },
      onFinish: () => session.stopVoice('default'), onCancel: () => this.close()
    }) {
      this.inlineOptions(false, this.holdLift)
    }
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
    if (!p) {
      if (this.pointer >= 0 && e.type === TouchType.Up && !e.touches.length) this.cancelPress()
      return
    }
    if (!Number.isFinite(p.windowY) || !Number.isFinite(p.windowX)) {
      this.cancelPress()
      return
    }
    if (e.type === TouchType.Down) {
      this.consumed = false
      if (this.phase !== 'idle') return
      this.pointer = p.id
      this.origin = p.windowY
      this.originX = p.windowX
      const epoch = ++this.pressEpoch
      this.timer = setTimeout(() => {
        if (epoch !== this.pressEpoch || this.phase !== 'idle' || this.pointer < 0) return
        this.consumed = true
        this.voiceToken = session.beginVoiceHold()
      }, 320)
    } else if (e.type === TouchType.Up || e.type === TouchType.Move) {
      if (!this.consumed && (Math.abs(p.windowY - this.origin) > 18 || Math.abs(p.windowX - this.originX) > 18)) {
        this.cancelPress()
        return
      }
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
    if (this.compact && this.phase === 'idle' && (this.picker || this.styleName || this.langName)) session.cancelVoice()
    clearTimeout(this.gatherTimer)
    this.motionEpoch++
    this.gathering = false
    clearTimeout(this.badgeTimer)
    this.badgeEpoch++
    this.badgeOpening = false
    this.finishMove()
    this.cancelPress()
  }
  private moveId: number = -1
  private moveX: number = 0
  private moveY: number = 0
  private finishMove(): void {
    if (this.moveId < 0) return
    this.moveId = -1
    panelLayout.endMove()
  }
  private moveWindow(event: TouchEvent): void {
    if (!this.compact || this.holding || this.pointer >= 0 || event.type === TouchType.Cancel || event.touches.length > 1) {
      this.finishMove()
      return
    }
    const down = event.type === TouchType.Down
    const point = event.changedTouches.find((p: TouchObject) => down || p.id === this.moveId)
    if (!point || !Number.isFinite(point.displayX) || !Number.isFinite(point.displayY)) {
      if (point || !event.touches.length) this.finishMove()
      return
    }
    if (down && event.touches.length === 1 && this.moveId < 0) {
      this.moveId = point.id
      this.moveX = point.displayX
      this.moveY = point.displayY
      panelLayout.beginMove()
    } else if (this.moveId >= 0 && (event.type === TouchType.Move || event.type === TouchType.Up)) {
      // Display coordinates stay stable as the native window moves; drag takes cumulative vp.
      panelLayout.drag(point.displayX - this.moveX, point.displayY - this.moveY)
      if (event.type === TouchType.Up) this.finishMove()
    }
  }
  @Builder private micKey() {
    Button({ type: this.result() || this.phase === 'error' ? ButtonType.Capsule : ButtonType.Circle }) {
      if (this.result() || this.phase === 'error') {
        Text(this.action()).fontSize('14vp').fontColor($r('app.color.ime_popup_accent_foreground')).maxLines(1)
      } else {
        ImeToolIcon({ glyph: this.cancellingHold() ? 'close' : this.active() ? 'square' : 'voice', iconSize: this.micDiameter() * 0.42, foreground: this.holding && this.armed ? Color.White : $r('app.color.ime_popup_accent_foreground') })
      }
    }.width(this.result() || this.phase === 'error' ? 88 : this.micDiameter()).padding(0)
      .height(this.result() || this.phase === 'error' ? 44 : this.micDiameter())
      .backgroundColor(this.holding && this.armed ? ImeTheme.error : $r('app.color.ime_choice_highlight'))
      .enabled(!this.busy()).accessibilityText(this.action())
      .onTouch((e: TouchEvent) => this.touch(e)).onClick(() => this.tap())
  }
  @State private orbScale: number = 152 / 340
  @State private toolsOpen: boolean = false
  @State private badgeOpening: boolean = false
  private badgeTimer: number = -1
  private badgeEpoch: number = 0
  private syncBadge(): void {
    if (!this.compact) return
    clearTimeout(this.badgeTimer)
    const epoch = ++this.badgeEpoch
    this.badgeOpening = !this.reducedMotion && !!this.captureLabel()
    if (!this.badgeOpening) return
    this.badgeTimer = setTimeout(() => {
      if (epoch === this.badgeEpoch) this.badgeOpening = false
    }, 175)
  }
  @State private gathering: boolean = false
  private gatherTimer: number = -1
  private motionEpoch: number = 0
  private syncCapture(): void {
    if (!this.compact) return
    if (this.phase !== 'recording') {
      this.toolsOpen = false
    }
    clearTimeout(this.gatherTimer)
    const epoch = ++this.motionEpoch
    this.gathering = !this.reducedMotion && this.phase === 'starting'
    if (!this.gathering) return
    this.gatherTimer = setTimeout(() => {
      if (epoch === this.motionEpoch) this.gathering = false
    }, 570)
  }
  private orbDragged: boolean = false
  private fitOrbs(width: number, height: number): void {
    // 340 × 342 is the measured envelope, not the native window size in vp.
    const scale = Math.min(width / 384, height / 386)
    if (Number.isFinite(scale) && scale > 0) this.orbScale = scale
  }
  private orbTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) this.pressedPhase = this.phase
    if (e.type === TouchType.Down) this.orbDragged = false
    if (e.type === TouchType.Cancel || e.touches.length > 1 || this.pointer >= 0) this.orbDragged = true
    if (e.type === TouchType.Move || e.type === TouchType.Up) {
      const p = e.changedTouches.find((t: TouchObject) => t.id === this.moveId)
      if (!p || !Number.isFinite(p.displayX) || !Number.isFinite(p.displayY)) this.orbDragged = true
      else if (Math.abs(p.displayX - this.moveX) > 6 || Math.abs(p.displayY - this.moveY) > 6) this.orbDragged = true
      else if (!this.orbDragged) {
        if (e.type === TouchType.Up) this.finishMove()
        return
      }
    }
    this.moveWindow(e)
  }
  private captureLabel(): string {
    if (this.phase !== 'recording' || this.holding) return ''
    if (this.langName && this.styleName) return this.styleName + ' → ' + this.langName
    return this.langName ? '输入为' + this.langName : this.styleName || ''
  }
  private waveHeight(i: number): number {
    const sample = this.samples[Math.abs(i - 2)]
    return 10 + 46 * (Number.isFinite(sample) ? Math.max(0, Math.min(1, sample)) : 0)
  }
  private pressedPhase: string = ''
  private orbX(glyph: string, idle: number): number {
    if (this.phase === 'idle') return idle
    if (this.gathering || this.phase === 'starting') return 90
    return glyph === 'erase' ? 54 : glyph === 'polish' ? 170 : glyph === 'translation' ? 286 : 90
  }
  private orbY(glyph: string, idle: number): number {
    if (this.phase === 'idle') return idle
    if (this.gathering || this.phase === 'starting') return 252
    return glyph === 'erase' ? 68 : glyph === 'polish' ? 85 : glyph === 'translation' ? 154 : 252
  }
  private openTool(kind: string): void {
    if (this.holding || (this.phase !== 'idle' && this.phase !== 'recording')) return
    this.toolsOpen = false
    session.changeVoicePicker(kind)
  }
  private floatingMicTouch(e: TouchEvent): void {
    // Compact is tap-to-dictate. Long presses must remain draggable, never arm a recording.
    if (e.type === TouchType.Down) this.consumed = false
    this.orbTouch(e)
    if (this.orbDragged || e.type === TouchType.Cancel) this.consumed = true
  }
  private floatingMicClick(): void {
    if (this.orbDragged || this.consumed || this.holding || this.busy()) return
    if (this.pressedPhase && this.pressedPhase !== this.phase) return
    this.toolsOpen = false
    this.tap()
  }
  @Builder private orb(glyph: string, label: string, cx: number, cy: number, available: boolean, run: () => void) {
    Button({ type: ButtonType.Circle }) {
      if (glyph === 'standard') {
        Text('←').fontSize(this.orbScale * 56 + 'vp').fontColor('#172338')
      } else if (glyph === 'enter') {
        Text('↵').fontSize(this.orbScale * 56 + 'vp').fontColor('#172338')
      } else if (this.phase === 'recording' && (glyph === 'translation' || glyph === 'polish')) {
        Text(glyph === 'translation' ? '翻译' : '润色').fontSize(31 * this.orbScale + 'vp').fontWeight(FontWeight.Medium)
          .fontColor((glyph === 'translation' ? this.langName : this.styleName) ? '#0958BA' : '#172338')
      } else {
        ImeToolIcon({ glyph: glyph, iconSize: 44 * this.orbScale,
          foreground: (glyph === 'polish' && this.styleName) || (glyph === 'translation' && this.langName) ? '#1677FF' : '#172338' })
      }
    }.width(108 * this.orbScale).height(108 * this.orbScale).padding(0)
      .backgroundColor(Color.Transparent).backdropBlur(24)
      .linearGradient({ angle: 145, colors: [['#EFFFFFFF', 0], ['#93F4FAFF', 0.55], ['#C5E4EEFA', 1]] })
      .borderRadius(54 * this.orbScale).border({ width: 1, color: '#B0FFFFFF' })
      .shadow({ radius: 5, color: '#260B2949', offsetY: 1 })
      .position({ x: (this.orbX(glyph, cx) - 54) * this.orbScale, y: (this.orbY(glyph, cy) - 54) * this.orbScale })
      .opacity(this.orbVisible(available) ? 1 : 0).scale({ x: this.orbVisible(available) ? 1 : 0.2, y: this.orbVisible(available) ? 1 : 0.2 })
      .animation({ duration: this.reducedMotion ? 0 : this.gathering ? 120 : 260, curve: Curve.EaseOut })
      .hitTestBehavior(this.orbVisible(available) ? HitTestMode.Default : HitTestMode.None)
      .accessibilityText(label).enabled(available && !this.gathering && !this.holding)
      .onTouch((e: TouchEvent) => this.orbTouch(e))
      .onClick(() => { if (this.pressedPhase === this.phase && !this.orbDragged && available && !this.gathering && !this.holding) run() })
  }
  @Builder private voiceOrb() {
    if (this.showCaptureIndicator()) {
      Row().borderRadius(93 * this.orbScale).width(186 * this.orbScale).height(186 * this.orbScale)
        .sweepGradient({ center: ['50%', '50%'], start: 0, end: 360,
          colors: [['#59DFFF', 0], ['#657EFF', 0.23], ['#AC69FF', 0.46], ['#FF82C4', 0.69], ['#FFCE97', 0.83], ['#59DFFF', 1]] })
        .rotate({ angle: this.reducedMotion ? 0 : this.levelPercent() * 2.4 })
        .blur(2 + this.levelPercent() * 0.035).opacity(0.74)
        .scale({ x: this.gathering ? 0.9 : 1, y: this.gathering ? 0.9 : 1 })
        .animation({ duration: this.reducedMotion ? 0 : 180, curve: Curve.EaseOut })
        .position({ x: -3 * this.orbScale, y: 159 * this.orbScale }).hitTestBehavior(HitTestMode.None)
    }
    Button({ type: ButtonType.Circle }) {
      if (this.cancellingHold()) {
        Text('松手取消').fontSize('14vp').fontColor(ImeTheme.error)
      } else if (this.showCaptureIndicator()) {
        Row({ space: 7 * this.orbScale }) {
          ForEach([0,1,2,3,4], (i: number) => {
            Row().width(5 * this.orbScale).height(this.waveHeight(i) * this.orbScale)
              .borderRadius(3).linearGradient({ angle: 180, colors: [['#9356FF', 0], ['#D952D4', 1]] })
              .animation({ duration: this.reducedMotion ? 0 : 75, curve: Curve.EaseOut })
          }, (i: number) => String(i))
        }.height(66 * this.orbScale).hitTestBehavior(HitTestMode.None)
      } else if (this.busy() || this.active()) {
        LoadingProgress().width(32).height(32).color(ImeTheme.candidatePrimary)
      } else {
        ImeToolIcon({ glyph: 'voice', iconSize: 78 * this.orbScale, foreground: '#172338' })
      }
    }.width(180 * this.orbScale).height(180 * this.orbScale).padding(0)
      .backgroundColor(Color.Transparent).backdropBlur(24)
      .linearGradient({ angle: 145, colors: [['#EFFFFFFF', 0], ['#93F4FAFF', 0.55], ['#C5E4EEFA', 1]] })
      .borderRadius(90 * this.orbScale)
      .border({ width: this.showCaptureIndicator() ? 2 : 1, color: this.showCaptureIndicator() ? '#B4FFFFFF' : '#CAFFFFFF' })
      .shadow({ radius: this.showCaptureIndicator() ? 5 + this.levelPercent() * 0.04 : 6, color: this.showCaptureIndicator() ? '#668762FF' : '#300B2949' })
      .scale({ x: this.gathering ? 0.92 : 1, y: this.gathering ? 0.92 : 1 })
      .animation({ duration: this.reducedMotion ? 0 : 200, curve: Curve.EaseOut })
      .position({ x: 0, y: 162 * this.orbScale }).enabled(!this.busy()).accessibilityText(this.busy() ? this.hint() : this.action())
      .onTouch((e: TouchEvent) => this.floatingMicTouch(e)).onClick(() => this.floatingMicClick())
  }
  private compactPicker(): boolean {
    return (this.phase === 'idle' || this.phase === 'recording') && !this.holding && !!this.picker
  }
  private choiceSize(): number {
    return 108 * this.orbScale
  }
  @Builder private inlineOptions(small: boolean, lift: number) {
    if (this.picker === 'translate') {
      HoldOptions({ lift: lift, intent: 'translate', system: this.systemListening, floatingSize: small ? this.choiceSize() : 0 })
    } else {
      HoldOptions({ lift: lift, intent: 'polish', system: this.systemListening, floatingSize: small ? this.choiceSize() : 0 })
    }
  }
  private orbVisible(available: boolean): boolean {
    return available && !this.gathering && this.phase !== 'starting'
  }
  @Builder private captureBadge(original: string) {
    Column() {
      Text(this.badgeOpening ? '···' : this.captureLabel() || (this.captureEnded ? '处理中' : '聆听中')).fontSize('12vp').fontColor('#172338')
        .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      if (original && !this.badgeOpening) {
        Text(original).fontSize('11vp').fontColor('#344C6B').maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis }).ellipsisMode(EllipsisMode.START)
      }
    }.justifyContent(FlexAlign.Center).width((this.badgeOpening ? 108 : 154) * this.orbScale).height(108 * this.orbScale)
      .padding({ left: 5, right: 5 }).borderRadius(54 * this.orbScale)
      .backgroundColor('#CEFAFCFF').backdropBlur(20).border({ width: 1, color: '#B0FFFFFF' })
      .position({ x: (this.badgeOpening ? 232 : 186) * this.orbScale, y: 232 * this.orbScale })
      .opacity(this.phase === 'recording' && !this.holding && !this.gathering ? 1 : 0)
      .animation({ duration: this.reducedMotion ? 0 : 210, curve: Curve.EaseOut })
      .hitTestBehavior(HitTestMode.None).accessibilityLevel(this.captureLabel() && !this.badgeOpening ? 'yes' : 'no')
  }
  @Builder private sideOption(kind: string, label: string, selected: string) {
    FloatingChoice({ label: selected ? label + ' · ' + selected : label, selected: !!selected, choiceHeight: this.choiceSize(),
      run: () => this.openTool(kind) })
  }
  @Builder private floatingView() {
    Stack() {
      if (this.result() || this.phase === 'error') {
        Column({ space: 2 }) {
          Row() {
            Row() {
              Row().width(36).height(4).borderRadius(2).backgroundColor('#92172338')
            }.layoutWeight(1).height(14).justifyContent(FlexAlign.Center)
              .accessibilityText('拖动语音键盘').onTouch((event: TouchEvent) => this.moveWindow(event))
          }.width('100%')
          Scroll() {
            Column() {
              if (this.result() && this.hint()) {
                Text(this.hint()).fontSize('13vp').fontColor(ImeTheme.error).width('100%')
              }
              Text(this.phase === 'error' ? this.status : this.transcript).fontSize('15vp').width('100%')
                .fontColor(this.phase === 'error' ? ImeTheme.error : '#172338')
            }.width('100%')
          }.width('94%').layoutWeight(1).backdropBlur(16).backgroundColor('#DDF2F7FF').borderRadius(15).padding(6).clip(true)
          Row({ space: 8 }) {
            Button('关闭').height(40).fontSize('13vp').padding(6).onClick(() => this.close())
            this.micKey()
          }
        }.width('100%').height('100%').padding(4).justifyContent(FlexAlign.Center)
          .alignItems(HorizontalAlign.Center)
          .backgroundColor(Color.Transparent)
      } else {
        Stack({ alignContent: Alignment.TopStart }) {
          Row().width('100%').height('100%').backgroundColor(Color.Transparent)
            .accessibilityText('拖动语音键盘').onTouch((event: TouchEvent) => this.moveWindow(event))
          if (this.compactPicker() || this.toolsOpen) {
            Button('←', { type: ButtonType.Circle }).width(this.choiceSize()).height(this.choiceSize())
              .padding(0).fontSize(56 * this.orbScale).fontColor('#172338').backgroundColor('#DAF1F7FF')
              .backdropBlur(20).accessibilityText('返回').onClick(() => {
                this.toolsOpen = false
                if (this.compactPicker()) session.changeVoicePicker('')
              })
            if (this.compactPicker()) {
              Column() {
                this.inlineOptions(true, 0)
              }.width(237 * this.orbScale).height(342 * this.orbScale).position({ x: 125 * this.orbScale, y: 0 })
            } else {
              Column({ space: 9 * this.orbScale }) {
                Row() {
                  FloatingChoice({ label: '悬浮键盘', choiceHeight: this.choiceSize(), run: () => {
                    this.toolsOpen = false; session.cancelVoice(); panelLayout.select('floating')
                  } })
                }.width(176 * this.orbScale)
                Row() { this.sideOption('polish', '润色方式', this.styleName) }.width(176 * this.orbScale).margin({ left: 61 * this.orbScale })
                Row() { this.sideOption('translate', '翻译语言', this.langName) }.width(176 * this.orbScale).margin({ left: 61 * this.orbScale })
              }.alignItems(HorizontalAlign.Start).position({ x: 125 * this.orbScale, y: 0 })
            }
          } else if (this.phase === 'idle') {
            this.orb('enter', '回车', 54, 54, true, () => session.enter())
            this.orb('erase', '退格', 179, 68, true, () => session.backspace())
            this.orb('polish', '润色方式与翻译语言', 274, 163, true, () => { this.toolsOpen = true })
            this.orb('standard', '返回全键盘', 286, 287, true, () => { session.cancelVoice(); panelLayout.select('standard') })
          } else if (this.phase === 'recording') {
            this.orb('erase', '删除本次听写，保留输入框原文', 54, 68, true, () => this.close())
            this.orb('polish', '润色方式', 170, 85, true, () => this.openTool('polish'))
            this.orb('translation', '翻译语言', 286, 154, true, () => this.openTool('translate'))
            this.captureBadge(this.langName ? this.compactLastLine() : '')
          } else if (this.phase !== 'inserting') {
            this.orb('erase', '删除本次听写，保留输入框原文', 54, 68, true, () => this.close())
          }
          this.voiceOrb()
        }.width(340 * this.orbScale).height(342 * this.orbScale)
      }
    }.width('100%').height('100%').backgroundColor(Color.Transparent)
      .onAreaChange((old: Area, area: Area) => this.fitOrbs(areaWidthVp(area.width, (px: number): number => this.getUIContext().px2vp(px)),
        areaWidthVp(area.height, (px: number): number => this.getUIContext().px2vp(px))))
  }
  @Builder processingKeys() {
    Button('润色').height(36).fontSize(14).onClick(() => session.changeVoicePicker('polish'))
    Button('翻译').height(36).fontSize(14).onClick(() => session.changeVoicePicker('translate'))
  }
  build() {
    if (this.compact) {
      this.floatingView()

    } else if (this.showHoldSurface()) {
      this.holdView()
    } else {
    Column({ space: this.shortSurface ? 2 : 6 }) {
      if (this.phase === 'error') {
        Text(this.status).fontSize(15).fontColor(ImeTheme.label).textAlign(TextAlign.Center)
          .width('90%').constraintSize({ maxWidth: 380 }).maxLines(3).margin({ bottom: 12 })
      } else if (this.result() && !this.shortSurface && this.transcript.length <= 32 && !this.transcript.includes('\n')) {
        Scroll() {
          Text(this.transcript).fontSize(17).fontColor(ImeTheme.label).width('100%').textAlign(TextAlign.Center)
        }.width('90%').constraintSize({ maxWidth: 460, maxHeight: 96 }).padding(10).borderRadius(12).backgroundColor(ImeTheme.key)
      } else if (this.result() || this.transcript) {
        Scroll() {
          Text(this.phase === 'error' ? this.status : this.transcript).fontSize('15vp')
            .fontColor(this.phase === 'error' ? ImeTheme.error : ImeTheme.label).width('100%')
            .textAlign(TextAlign.Start)
        }.layoutWeight(1).width('94%').padding(6).borderRadius(12).backgroundColor(ImeTheme.key)
      }
      if (this.phase !== 'error' && this.hint()) {
        Text(this.hint()).fontSize('13vp').fontWeight(FontWeight.Medium).maxLines(this.shortSurface ? 1 : 2)
          .fontColor(this.armed && this.holding ? Color.White : ImeTheme.label)
          .backgroundColor(this.armed && this.holding ? ImeTheme.error : ImeTheme.key)
          .padding({ left: 12, right: 12, top: 4, bottom: 4 }).borderRadius(14)
      }
      Row({ space: 16 }) {
        Stack() {
          if (this.busy() || (this.phase === 'starting' && !this.audioReady && !this.captureEnded && !this.cancellingHold())) {
            LoadingProgress().width(28).height(28).color(ImeTheme.accent)
          } else if (this.active() && !this.cancellingHold() && this.captureEnded) {
            ImeToolIcon({ glyph: 'square', iconSize: 24, foreground: ImeTheme.accent })
          } else if (this.showCaptureIndicator()) {
            Progress({ value: this.levelPercent(), total: 100, type: ProgressType.Ring })
              .width(32).height(32).color(this.phase === 'recording' ? ImeTheme.error : ImeTheme.accent)
              .hitTestBehavior(HitTestMode.None).accessibilityText('麦克风音量')
          }
        }.width(44).height(44)
        this.micKey()
        Button({ type: ButtonType.Circle }) {
          ImeToolIcon({ glyph: 'close', iconSize: 18, foreground: ImeTheme.label })
        }.width(44).height(44).backgroundColor(ImeTheme.functionKey).enabled(this.phase !== 'inserting')
          .visibility(this.cancellingHold() ? Visibility.Hidden : Visibility.Visible)
          .accessibilityText(this.active() ? '取消录音' : '关闭').onClick(() => this.close())
      }.justifyContent(FlexAlign.Center)
      if (this.phase === 'recording' && !this.holding) {
        Row({ space: 12 }) {
          this.processingKeys()
        }
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(ImeTheme.keyboard)
    }
  }
}

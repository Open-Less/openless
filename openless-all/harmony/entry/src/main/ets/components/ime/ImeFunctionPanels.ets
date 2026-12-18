import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { panelLayout, MAX_BOTTOM_OFFSET_VP } from '../../inputmethod/PanelLayout'
import { DEFAULT_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import type { LiveStudio } from '../../imeactor/ImeLiveController'
import { ImeClipboard } from './ImeClipboard'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeInk } from './ImeInk'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'
import { IME_TOOLS, IME_TOOLBAR_ACTIONS, ImeToolSpec, imeTool, imeToolLabel } from '../../inputmethod/ImeTools'

/** HM-S4: 长按录音态的醒目绿色（不再用红色 error 色，红色留给取消按钮）。 */
const VOICE_RECORD_GREEN: string = '#22C55E';

/**
 * Voice input page — Android Mochi V2 parity (OpenLessVoiceControls, the
 * Compose control slot installed in ImeVoicePanel): a TRANSPARENT surface
 * (no panel card, no top status/hint strips, no mode chips, no footer keys),
 * one centred ≤72vp mic circle flanked by two compact fixed slots:
 *   left  = processing indicator, else the microphone level ring while
 *           recording (empty when idle);
 *   right = the compact ✕ cancel button (enabled only while a take can be
 *           cancelled; in review it stays inert and the centre confirms).
 * The mic glyph becomes a solid square while recording (finishing), and
 * swipes on the mic resolve directions like Android (↑ RAW / ← 速记 /
 * → 云笔记 / ↓ cancel) via onTouch — tap stays a plain toggle. RAW / 速记 /
 * 云笔记 survive ONLY as swipe gestures, never as visible chips.
 *
 * The disc is the recording button: tap idle starts, tap recording finishes
 * (ordinary dictation auto-inserts in InputSession; polish/translate intents
 * land in review, where a tap confirms = 上屏). Preview-only results keep
 * their scrollable transcript under the row instead of hiding the text;
 * 复制 only appears in preview_only / outcome_unknown.
 */
@Component
export struct ImeVoice {
  @Link panel: string
  @Prop compact: boolean = false
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('voiceLevel') level: number = 0
  @LocalStorageProp('status') status: string = ''
  // Intent chosen by a mode chip while idle; applied when that take stops.
  // (InputSession.stopVoice carries polish/translate intents; RAW is ''.)
  @State private pendingIntent: string = ''
  // HM-S4: 录音中上滑三选（取消 / 润色 / 翻译）的手势状态。
  // upSwipe = 已上滑进入三选；swipeChoice = 当前高亮项（''|cancel|polish|translate）。
  @State private upSwipe: boolean = false
  @State private swipeChoice: string = ''
  aboutToDisappear(): void {
    // Panel switches (hold-to-talk page swap) must not cancel a live hold;
    // the space-bar release / panel root touch decides when recording ends.
    if (this.phase === 'recording' || this.phase === 'starting') session.detachVoiceHold()
  }
  private canCopy(): boolean {
    return this.phase === 'preview_only' || this.phase === 'outcome_unknown'
  }
  private recording(): boolean {
    return this.phase === 'recording' || this.phase === 'starting'
  }
  private processing(): boolean {
    return this.phase === 'processing' || this.phase === 'inserting'
  }
  private level01(): number {
    const value: number = this.level;
    return Number.isFinite(value) ? Math.max(0, Math.min(1, value)) : 0;
  }
  private micSize(): number {
    // Android OpenLessVoiceControls: the primary disc is
    // min(72dp, availableHeight, availableWidth - 2 side slots), clamped to
    // at least one touch target. The compact floating window (148vp) leaves
    // ≈72vp; the docked page caps at the same 72vp, ring breathing aside.
    return 72;
  }
  private ringSize(): number {
    return this.micSize() + 14 + 22 * this.level01();
  }
  private ring2Size(): number {
    return this.micSize() + 30 + 38 * this.level01();
  }
  // Right-slot ✕ is cancellable while recording/processing (Android packs
  // cancel into the single compact button: enabled = cancellable).
  private cancellable(): boolean {
    return this.recording() || this.processing() || this.phase === 'starting' ||
      this.phase === 'outcome_unknown' || this.phase === 'review';
  }
  private swipeMoved: boolean = false
  private swipeDownX: number = 0
  private swipeDownY: number = 0
  private swipePointer: number = -1
  private resetSwipe(): void {
    this.swipeMoved = false; this.swipePointer = -1
    this.upSwipe = false; this.swipeChoice = ''
  }
  private choiceLabel(): string {
    return this.swipeChoice === 'cancel' ? '取消' : this.swipeChoice === 'translate' ? '翻译' : '润色'
  }
  /** HM-S4: 录音中上滑展开三选（左 取消 · 中 润色 · 右 翻译），左右移动
   *  实时高亮对应项，松手执行；未上滑时保留原方向手势（上 = 原文直出，
   *  左 = 润色，右 = 翻译，下 = 取消）。 */
  private applyChoice(choice: string): void {
    if (choice === 'cancel') session.cancelVoice()
    else if (choice === 'translate') this.translateFinish()
    else this.polishFinish()
  }
  /** Android resolveVoiceGesture: swipe direction on the mic disc. */
  private micSwipe(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1) {
      this.resetSwipe(); return;
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.swipePointer)
    if (!point) return
    if (e.type === TouchType.Down) {
      this.swipeMoved = false; this.swipePointer = point.id
      this.upSwipe = false; this.swipeChoice = ''
      this.swipeDownX = point.x; this.swipeDownY = point.y; return
    }
    const dx = point.x - this.swipeDownX
    const dy = point.y - this.swipeDownY
    if (e.type === TouchType.Move) {
      if (Math.abs(dx) > 28 || Math.abs(dy) > 28) this.swipeMoved = true
      // 上滑超过阈值即进入三选；已进入后持续按横向偏移映射到三项。
      if (this.recording() && (this.upSwipe || (dy <= -24 && Math.abs(dy) >= Math.abs(dx)))) {
        this.upSwipe = true
        this.swipeChoice = dx < -30 ? 'cancel' : dx > 30 ? 'translate' : 'polish'
      }
      return
    }
    if (e.type === TouchType.Up) {
      const wasUp: boolean = this.upSwipe
      const choice: string = this.swipeChoice
      const moved: boolean = this.swipeMoved
      this.resetSwipe()
      if (wasUp && choice) { this.applyChoice(choice); return }
      if (!moved) return
      const horizontal = Math.abs(dx); const vertical = Math.abs(dy)
      // 快速上滑直接松手（无中间 Move 事件）：同样按三选落项，而不吞成原文直出。
      if (this.recording() && vertical >= horizontal && dy < 0) {
        this.applyChoice(dx < -30 ? 'cancel' : dx > 30 ? 'translate' : 'polish'); return
      }
      if (vertical >= horizontal && dy < 0) this.rawFinish()
      else if (vertical >= horizontal && dy > 0) { if (this.recording()) session.cancelVoice() }
      else if (dx < 0) this.polishFinish()
      else this.translateFinish()
    }
  }
  private statusText(): string {
    if (this.canCopy()) return this.status;
    if (this.transcript) return this.transcript;
    if (this.phase === 'recording') return '正在聆听…';
    if (this.phase === 'starting') return '正在准备麦克风…';
    if (this.phase === 'processing') return '正在识别…';
    if (this.phase === 'review') return '识别完成，点麦克风确认上屏';
    return this.status;
  }
  private micTap(): void {
    if (this.canCopy()) { session.copyVoice(); return; }
    if (this.phase === 'idle') session.startVoice();
    else if (this.phase === 'recording') { session.stopVoice(this.pendingIntent); this.pendingIntent = ''; }
    else if (this.phase === 'review') session.confirmVoice();
  }
  /** RAW chip: plain dictation — starts a take when idle, finishes as-is. */
  private rawFinish(): void {
    if (this.phase === 'idle') { this.pendingIntent = ''; session.startVoice(); }
    else if (this.recording()) { session.stopVoice(); this.pendingIntent = ''; }
  }
  /** 速记 chip: quietly polished note (InputSession 'polish' intent). */
  private polishFinish(): void {
    if (this.phase === 'idle') { this.pendingIntent = 'polish'; session.startVoice(); }
    else if (this.recording()) { session.stopVoice('polish'); this.pendingIntent = ''; }
  }
  /** 云笔记 chip: cloud/translate intent. */
  private translateFinish(): void {
    if (this.phase === 'idle') { this.pendingIntent = 'translate'; session.startVoice(); }
    else if (this.recording()) { session.stopVoice('translate'); this.pendingIntent = ''; }
  }
  private leaveToKeyboard(): void {
    if (this.compact) panelLayout.select('standard');
    else this.panel = '';
  }
  /** Android Mochi V2 side slots: fixed touch-target cells flanking the
   * mic so the pressed disc never shifts when level/phase updates. */
  /** Left slot: processing spinner, else the recording level arc (a real
   * Progress ring, determinate from voiceLevel), else empty. */
  @Builder leftSlot() {
    Column() {
      if (this.processing()) {
        LoadingProgress().width(24).height(24).color(ImeTheme.label)
          .accessibilityText('正在识别')
      } else if (this.recording()) {
        Progress({ value: this.level01() * 100, total: 100, type: ProgressType.Ring })
          .width(36).height(36).color(VOICE_RECORD_GREEN)
          .style({ strokeWidth: 3 })
          .accessibilityText('麦克风音量')
      }
    }.width(44).height(44).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
  }
  /** Right slot: the one compact ✕ — Android's cancellable cancel button.
   * Idle in the docked page it returns to the keyboard (the old 「键盘」
   * chip's job); in the floating window idle leaves an empty slot. */
  @Builder rightSlot() {
    Column() {
      if (this.recording() || this.processing() || this.phase === 'starting' ||
        this.phase === 'outcome_unknown' || this.phase === 'review') {
        Button({ type: ButtonType.Circle }) {
          ImeToolIcon({ glyph: 'close', iconSize: 20, foreground: '#FFFFFF' })
        }.width(44).height(44).backgroundColor(ImeTheme.error)
          .opacity(this.cancellable() ? 1 : 0.4)
          .accessibilityText('取消听写')
          .onClick(() => { if (this.cancellable()) session.cancelVoice(); })
      } else if (!this.compact) {
        Button({ type: ButtonType.Circle }) {
          ImeToolIcon({ glyph: 'close', iconSize: 20, foreground: '#FFFFFF' })
        }.width(44).height(44).backgroundColor(ImeTheme.functionKey)
          .accessibilityText('关闭语音面板')
          .onClick(() => this.leaveToKeyboard())
      }
    }.width(44).height(44).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
  }
  /** HM-S4: 录音态绿色录音条 + 清晰的上滑三选（取消 / 润色 / 翻译）。
   *  未上滑时三项为提示态；上滑后当前项高亮（取消红、润色/翻译绿），
   *  绿色条同步显示「松手确认：X」。 */
  @Builder recordingBar() {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        Text('●').fontSize('10vp').fontColor(Color.White)
        Text(this.upSwipe ? ('松手确认：' + this.choiceLabel())
          : (this.phase === 'starting' ? '正在准备麦克风…' : '正在录音 · 上滑选择'))
          .fontSize('12vp').fontColor(Color.White).fontWeight(FontWeight.Medium).maxLines(1)
      }.height(24).padding({ left: 12, right: 12 }).borderRadius(12)
        .backgroundColor(VOICE_RECORD_GREEN)
        .accessibilityText('正在录音，上滑选择取消、润色或翻译')
      Row({ space: 6 }) {
        Text('取消').fontSize('11vp')
          .fontColor(this.upSwipe && this.swipeChoice === 'cancel' ? Color.White : ImeTheme.secondary)
          .fontWeight(this.upSwipe && this.swipeChoice === 'cancel' ? FontWeight.Medium : FontWeight.Normal)
          .height(24).padding({ left: 10, right: 10 }).borderRadius(12)
          .backgroundColor(this.upSwipe && this.swipeChoice === 'cancel' ? ImeTheme.error : ImeTheme.key)
          .opacity(this.upSwipe && this.swipeChoice !== 'cancel' ? 0.4 : 1)
          .accessibilityText('上滑选择取消')
        Text('润色').fontSize('11vp')
          .fontColor(this.upSwipe && this.swipeChoice === 'polish' ? Color.White : ImeTheme.secondary)
          .fontWeight(this.upSwipe && this.swipeChoice === 'polish' ? FontWeight.Medium : FontWeight.Normal)
          .height(24).padding({ left: 10, right: 10 }).borderRadius(12)
          .backgroundColor(this.upSwipe && this.swipeChoice === 'polish' ? VOICE_RECORD_GREEN : ImeTheme.key)
          .opacity(this.upSwipe && this.swipeChoice !== 'polish' ? 0.4 : 1)
          .accessibilityText('上滑选择润色')
        Text('翻译').fontSize('11vp')
          .fontColor(this.upSwipe && this.swipeChoice === 'translate' ? Color.White : ImeTheme.secondary)
          .fontWeight(this.upSwipe && this.swipeChoice === 'translate' ? FontWeight.Medium : FontWeight.Normal)
          .height(24).padding({ left: 10, right: 10 }).borderRadius(12)
          .backgroundColor(this.upSwipe && this.swipeChoice === 'translate' ? VOICE_RECORD_GREEN : ImeTheme.key)
          .opacity(this.upSwipe && this.swipeChoice !== 'translate' ? 0.4 : 1)
          .accessibilityText('上滑选择翻译')
      }
    }
  }
  build() {
    // Transparent surface (Android Mochi V2): one centred row: level/processing
    // slot · ≤72vp mic disc · ✕ slot. While recording a green recording bar
    // and the up-swipe three-way chooser (取消 / 润色 / 翻译) sit below it.
    Column() {
      Row({ space: 12 }) {
        this.leftSlot()
        Stack({ alignContent: Alignment.Center }) {
        if (this.recording()) {
          Column().width(this.ring2Size()).height(this.ring2Size()).borderRadius(this.ring2Size() / 2)
            .backgroundColor(VOICE_RECORD_GREEN).opacity(0.18)
          Column().width(this.ringSize()).height(this.ringSize()).borderRadius(this.ringSize() / 2)
            .backgroundColor(VOICE_RECORD_GREEN).opacity(0.3)
        }
        Button({ type: ButtonType.Circle }) {
          Column({ space: 2 }) {
            ImeToolIcon({ glyph: this.recording() ? 'square' : 'voice',
              iconSize: this.micSize() * 0.42, foreground: '#FFFFFF' })
            if (this.phase === 'review') {
              Text('上屏').fontSize('12vp').fontColor(Color.White).fontWeight(FontWeight.Medium)
            }
          }.width('100%').height('100%').justifyContent(FlexAlign.Center)
        }.width(this.micSize()).height(this.micSize())
          .backgroundColor(this.recording() ? VOICE_RECORD_GREEN : '#3D7EFF')
          .opacity(this.processing() ? 0.55 : 1)
          .enabled(this.canCopy() || ['idle', 'recording', 'review'].includes(this.phase))
          .accessibilityText(this.canCopy() ? '复制全文' : this.phase === 'review' ? '确认上屏' :
            this.recording() ? '结束听写' : '开始听写')
          .onClick(() => { if (!this.swipeMoved) this.micTap(); })
          .onTouch((e: TouchEvent) => this.micSwipe(e))
        }.width(this.micSize()).height(this.micSize())
        this.rightSlot()
      }.alignItems(VerticalAlign.Center).justifyContent(FlexAlign.Center)
      if (this.recording()) {
        this.recordingBar()
      }
      if (this.canCopy()) {
        Scroll() { Text(this.transcript).fontSize('14vp').fontColor(ImeTheme.label) }
          .layoutWeight(1).width('100%').scrollBar(BarState.Off)
        Text(this.status).fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(2).width('100%')
      }
      else if (this.phase === 'review') {
        // Review needs its text visible but not as a top bar: one compact
        // line under the controls row.
        Text(this.transcript || this.statusText()).fontSize('12vp').fontColor(ImeTheme.secondary)
          .textAlign(TextAlign.Center).maxLines(1).width('100%')
          .textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(Color.Transparent)
  }
}

@Component
export struct AssistantPanel {
  @Link panel: string
  @Prop polish: boolean = false
  @State private style: string = '标准'
  private styles: string[] = ['原文', '轻度润色', '标准', '清晰结构', '正式表达']
  private langCodes: string[] = ['zh', 'en', 'ja', 'ko']
  @LocalStorageProp('actorStudio') studio: LiveStudio = { raw: '', source: 'zh', target: 'en', preview: '', status: '', ink: [] }
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('fullAccess') access: boolean = false
  @LocalStorageProp('actorPro') config: string = '{}'
  aboutToDisappear(): void {
    // HM-R3: 仅当确实有进行中的生成/已生成的预览时才取消并清状态；
    // 无输入未操作时面板卸载绝不写「已取消，原文保留」之类文案——那正是
    // 旧版取消翻译面板就莫名冒出该提示、且下次打开仍残留的根源。
    // 翻译/润色面板本身不再随工具页展开而卸载（见 InputMethodPanel
    // raised 卡常驻），这里只是最后的卸载兜底，静默清理不落文案。
    if (this.polish) {
      if (this.studio.aiBusy) session.actorAiCancel()
    } else if (this.studio.aiBusy || this.studio.preview) {
      session.actorTranslationCancel()
    }
  }
  private featureEnabled(): boolean {
    const pro = session.actorProConfig()
    return this.polish ? pro.ai_panel !== false : pro.translation !== false
  }
  private engineReady(): boolean {
    return this.access && this.featureEnabled()
  }
  /** One-tap enable: turns the live engine and this feature on, then retries. */
  private enableFeature(): void {
    session.enableAssistantFeature(this.polish ? 'ai_panel' : 'translation')
  }
  private langLabel(code: string): string {
    return code === 'en' ? '英语' : code === 'ja' ? '日语' : code === 'ko' ? '韩语' : '中文'
  }
  private selectorLabel(): string {
    // HM-P1-G: 翻译语言选择器直接显示语言名（英语/日语/韩语/中文），去掉「译为」二字。
    return this.polish ? this.style : this.langLabel(this.studio.target || 'en')
  }
  /** HM-R3: 幻影文案过滤——取消语义的残留 status 永不显示（无输入未操作
   * 时绝不莫名出现「已取消，原文保留」）；其余真实状态原样透出。 */
  private displayText(): string {
    const text: string = this.polish ? (this.studio.aiPreview || this.studio.raw || this.studio.aiStatus || '')
      : (this.studio.preview || this.studio.raw || this.studio.status || '')
    if (text.indexOf('已取消') >= 0) return this.studio.raw || ''
    return text
  }
  private selectStyle(item: string): void {
    this.style = item
  }
  private selectLanguage(code: string): void {
    session.setTranslationLanguage(code)
  }
  @Builder closeButton() {
    Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
      .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
      .onClick(() => { this.panel = '' })
  }
  /** HM-S4: 翻译目标语言 / 润色风格选择改用鸿蒙原生 bindMenu——系统
   *  浮层自动位于最顶层（绝不被下方工具栏遮挡）、自动与触发按钮对齐、
   *  原生白底无灰底；选中项由 MenuItem.selected 标记。 */
  @Builder selectorMenu() {
    Menu() {
      if (this.polish) {
        ForEach(this.styles, (item: string) => {
          MenuItem({ content: item })
            .selected(item === this.style)
            .onChange(() => this.selectStyle(item))
        }, (item: string) => 'polish-' + item)
      } else {
        ForEach(this.langCodes, (code: string) => {
          MenuItem({ content: this.langLabel(code) })
            .selected(code === this.studio.target)
            .onChange(() => this.selectLanguage(code))
        }, (code: string) => 'lang-' + code)
      }
    }
  }
  @Builder topSelector() {
    Text(this.selectorLabel() + ' ▾').fontSize('12vp').fontColor(ImeTheme.label)
      .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
      .accessibilityText(this.polish ? '润色风格选择器' : '翻译目标语言选择器')
      .bindMenu(this.selectorMenu())
  }
  /** HM-R3 右侧动作为发送箭头图标（不显示「上屏」两字）：翻译 = 把译文
   * 发送上屏；润色有预览时发送替换/插入，每步沿用既有链路。 */
  @Builder sendArrowButton() {
    Stack({ alignContent: Alignment.Center }) {
      ImeToolIcon({ glyph: 'send', iconSize: 20, foreground: '#FFFFFF' })
    }.width(44).height(40).borderRadius(12).backgroundColor(ImeTheme.accent)
    .opacity(this.sendEnabled() ? 1 : 0.35)
    .accessibilityText(this.sendHelpText())
    .onClick(() => this.sendAction())
  }
  private sendEnabled(): boolean {
    if (this.polish) return !this.studio.aiBusy
    return !!this.studio.preview
  }
  private sendHelpText(): string {
    if (this.polish) {
      return this.studio.aiPreview ? (!!this.studio.aiSelection ? '替换选中文字' : '插入润色结果') : '生成润色预览'
    }
    return '把译文上屏'
  }
  private sendAction(): void {
    if (this.polish) {
      if (this.studio.aiBusy) return
      if (this.studio.aiPreview) {
        session.actorAiApply(!!this.studio.aiSelection)
        this.panel = ''
      } else {
        session.actorAiGenerate('polish')
      }
      return
    }
    if (!this.studio.preview) return
    session.actorTranslationCommit()
  }
  build() {
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.topSelector()
        Blank()
        this.closeButton()
      }.width('100%').alignItems(VerticalAlign.Center)
      if (!this.engineReady()) {
        Row({ space: 8 }) {
          Text(!this.access ? '未开启完全访问' : '功能未开启').fontSize('12vp').fontColor(ImeTheme.secondary)
            .layoutWeight(1).maxLines(1)
          Button(this.live ? '启用' : '启用增强模式').height(34).fontSize('12vp')
            .onClick(() => this.enableFeature())
          Button('设置').height(34).fontSize('12vp').backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
        }.width('100%').alignItems(VerticalAlign.Center)
      } else {
        Row({ space: 8 }) {
          Scroll() {
            Text(this.displayText()).fontSize('13vp').maxLines(3).width('100%')
          }.layoutWeight(1).height(44).scrollBar(BarState.Off)
            .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 4, bottom: 4 })
            .accessibilityText(this.polish ? '润色预览' : '译文预览')
          this.sendArrowButton()
        }.width('100%').alignItems(VerticalAlign.Center)
      }
    }
    .width('100%').height('100%').padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .justifyContent(FlexAlign.Center)
    // HM-P1-G: 底色与候选栏/键盘默认底色统一（ImeTheme.keyboard），不再突兀异色。
    .backgroundColor(ImeTheme.keyboard)
    .borderRadius(14).clip(false)
  }
}

@Component
export struct RemoteComputerPanel {
  @Link panel: string
  @State private device: string = '选择目标电脑'
  // QA: 不放「暂无已配对电脑」/「开发电脑 · 未连接」假设备占位——前者是状态文案
  // 不是设备，后者虚构了并不存在的已配对电脑。Harmony 尚无真实配对来源，故空
  // 列表表示未配对（下方以「未配对电脑」提示）；将来接入真实配对时填入真设备，
  // 仅 1 台时 onlyDevice() 可达、deviceMenu 只列真设备。
  private devices: string[] = []
  /** HM-R3 目标电脑选择器（向左对齐）：点开紧凑选择框列出全部已配对电脑
   * 供点选；仅 1 台时选择器直接显示该设备名，点击即连接（无选择框）。
   * Harmony 尚无配对电脑传输，连接/发送保持诚实禁用提示，不虚构已发送。 */
  private onlyDevice(): string {
    return this.devices.length === 1 ? this.devices[0] : ''
  }
  private connectOnly(): void {
    const only: string = this.onlyDevice()
    if (!only) return
    this.device = only
    session.setKeyboardNotice('已选择目标电脑（未连接）')
  }
  private pickDevice(item: string): void {
    this.device = item
  }
  @Builder closeButton() {
    Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
      .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
      .onClick(() => { this.panel = '' })
  }
  /** HM-S4: 多设备列表由系统原生 bindMenu 弹出（顶层原生浮层、自动对齐）。 */
  @Builder deviceMenu() {
    Menu() {
      ForEach(this.devices, (item: string) => {
        MenuItem({ content: item })
          .selected(item === this.device)
          .onChange(() => { this.pickDevice(item); this.connectOnly() })
      }, (item: string) => 'pc-' + item)
    }
  }
  @Builder topSelector() {
    // HM-S4: 无设备时简洁显示「无电脑」；仅 1 台时直接点按连接（无选择框）；
    // 多台时用原生 bindMenu 选择，不再自绘被遮挡的浮层。
    if (this.devices.length === 0) {
      Text('无电脑').fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('目标电脑：无电脑')
    } else if (this.onlyDevice()) {
      Text(this.onlyDevice()).fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('目标电脑，点按连接')
        .onClick(() => this.connectOnly())
    } else {
      Text(this.device + ' ▾').fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('目标电脑选择器')
        .bindMenu(this.deviceMenu())
    }
  }
  build() {
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.topSelector()
        Blank()
        this.closeButton()
      }.width('100%').alignItems(VerticalAlign.Center)
      Row({ space: 8 }) {
        // HM-P1-G: 无已配对设备时简洁显示「无电脑」（选择器文案同步，
        // 不再展未配对/未连接长文案）。
        Text(this.devices.length === 0 ? '无电脑' : (this.device === '选择目标电脑' ? '无电脑' : '未连接'))
          .fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
          .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 10, bottom: 10 })
          .accessibilityText('连接状态')
        // HM-R3: 右侧发送箭头图标（不显示文字），链路与既有「发送」一致：
        // 未配对/未连接时诚实提示，绝不虚构已发送。
        Stack({ alignContent: Alignment.Center }) {
          ImeToolIcon({ glyph: 'send', iconSize: 20, foreground: '#FFFFFF' })
        }.width(44).height(40).borderRadius(12).backgroundColor(ImeTheme.accent)
          .opacity(0.35)
          .accessibilityText('发送到电脑（未配对）')
          .onClick(() => session.setKeyboardNotice('请先在电脑端开启远程输入并完成配对'))
      }.width('100%').alignItems(VerticalAlign.Center)
    }.width('100%').height('100%').padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .justifyContent(FlexAlign.Center)
    // HM-P1-G: 底色与候选栏/键盘默认底色统一（ImeTheme.keyboard），不再突兀异色。
    .backgroundColor(ImeTheme.keyboard)
    .borderRadius(14).clip(false)
  }
}

/**
 * Photo input (Android ImeCameraOcrOverlay parity). Flow:
 *  header(拍照输入 + ✕) → status line → preview-or-placeholder frame with a
 *  big shutter when idle → capture starts the REAL system camera through
 *  ImePhotoCaptureAbility (InputSession.openPhotoCapture) → the captured
 *  JPEG returns via the shared group dir, InputSession.refreshPhotoResult
 *  runs the native ime_ocr pass, and each recognised line renders as a
 *  toggle row (✓ = selected) with 全选, then:
 *    直接上屏   — selected lines verbatim
 *    润色后上屏 — local polish of the selection first (photoPolish)
 *  Re-entering the panel re-checks for a fresh capture automatically.
 */
@Component
struct PhotoInputPanel {
  @Link panel: string
  @LocalStorageProp('photoPhase') phase: string = 'idle'
  @LocalStorageProp('photoPath') photoPath: string = ''
  @LocalStorageProp('photoStatus') photoStatus: string = ''
  @LocalStorageProp('photoBlocks') blocks: string[] = []
  @LocalStorageProp('photoSelected') selected: number[] = []
  @LocalStorageProp('photoPolished') polished: string = ''
  @LocalStorageProp('photoBusy') busy: boolean = false
  aboutToAppear(): void {
    session.refreshPhotoResult()
  }
  private selectedCount(): number { return this.selected.length }
  private hasResult(): boolean { return this.blocks.length > 0 && (this.phase === 'result' || this.polished !== '') }
  private allSelected(): boolean { return this.blocks.length > 0 && this.selected.length === this.blocks.length }
  private previewUri(): string {
    return this.photoPath ? fileUriOf(this.photoPath) : '';
  }
  build() {
    Column({ space: 6 }) {
      Row() {
        ImeToolIcon({ glyph: 'photo', iconSize: 20, accent: true })
        Text('拍照输入').fontSize('15vp').fontWeight(FontWeight.Medium).layoutWeight(1).margin({ left: 8 })
        Text('✕').fontSize('16vp').fontColor(ImeTheme.secondary).width(36).height(36)
          .textAlign(TextAlign.Center).accessibilityText('关闭')
          .onClick(() => { this.panel = '工具' })
      }.width('100%').height(36).alignItems(VerticalAlign.Center)
      Text(this.photoStatus || '点“拍照”打开系统相机，把文字放进画面后拍摄')
        .fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(2).width('100%')
      // Preview frame (HM-Fix-7): the captured photo, clearly rounded and
      // larger once a result exists; an honest placeholder otherwise
      // (never a fake viewfinder). The shutter only shows pre-result.
      Stack({ alignContent: Alignment.Center }) {
        if (this.photoPath) {
          Image(this.previewUri()).width('100%').height('100%')
            .objectFit(ImageFit.Contain).borderRadius(14).clip(true)
        } else {
          Column({ space: 6 }) {
            ImeToolIcon({ glyph: 'photo', iconSize: 34, accent: true })
            Text(this.phase === 'capturing' ? '正在拍照…' : '把要识别的文字放进画面')
              .fontSize('13vp').fontColor(ImeTheme.secondary)
          }.justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
        }
        if (!this.hasResult()) {
          Button(this.phase === 'capturing' ? '…' : '拍照', { type: ButtonType.Circle })
            .width(60).height(60).fontSize('15vp')
            .backgroundColor(this.busy ? ImeTheme.secondary : ImeTheme.accent)
            .enabled(!this.busy)
            .position({ x: '50%', y: '100%' }).translate({ x: -30, y: -72 })
            .accessibilityText('拍照')
            .onClick(() => session.openPhotoCapture())
        }
      }.width('100%').height(this.hasResult() ? 120 : 150)
        .backgroundColor(ImeTheme.key).borderRadius(14).clip(true)
      if (this.hasResult()) {
        Row() {
          Text(`已识别 ${this.blocks.length} 行 · 已选 ${this.selectedCount()}`)
            .fontSize('12vp').fontColor(ImeTheme.secondary).layoutWeight(1)
          Text(this.allSelected() ? '全不选' : '全选').fontSize('13vp').fontColor(ImeTheme.accent).width(52).height(30)
            .textAlign(TextAlign.Center).accessibilityText('全选或全不选')
            .onClick(() => session.photoSelectAll())
        }.width('100%').alignItems(VerticalAlign.Center)
        Scroll() {
          Column({ space: 4 }) {
            ForEach(this.blocks, (line: string, index: number) => {
              // Tappable text line: ✓ in a tinted chip when selected (row
              // tint follows), ○ when not — tap anywhere on the row toggles.
              Row({ space: 8 }) {
                Text(this.selected.includes(index) ? '✓' : '○').fontSize('14vp')
                  .fontColor(this.selected.includes(index) ? Color.White : ImeTheme.secondary)
                  .width(22).height(22).borderRadius(11).textAlign(TextAlign.Center)
                  .backgroundColor(this.selected.includes(index) ? ImeTheme.accent : ImeTheme.panel)
                Text(line).fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
              }.width('100%').padding({ left: 8, right: 8, top: 4, bottom: 4 })
                .backgroundColor(this.selected.includes(index) ? ImeTheme.selected : ImeTheme.key)
                .borderRadius(8).accessibilityText(line + (this.selected.includes(index) ? '，已选' : '，未选'))
                .onClick(() => session.photoToggleBlock(index))
            }, (_line: string, index: number) => `ocr-${index}`)
            if (this.polished) {
              Text('润色预览：' + this.polished).fontSize('13vp').fontColor(ImeTheme.accent)
                .width('100%').padding(8).backgroundColor(ImeTheme.selected).borderRadius(8)
            }
          }.width('100%')
        }.layoutWeight(1).width('100%').scrollBar(BarState.Off)
        Row({ space: 8 }) {
          Button('重拍').layoutWeight(0.8).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .enabled(!this.busy).onClick(() => session.openPhotoCapture())
          Button('直接上屏').layoutWeight(1.2).enabled(this.selectedCount() > 0)
            .onClick(() => session.photoCommit(false))
          Button('润色后上屏').layoutWeight(1.2)
            .enabled(this.selectedCount() > 0)
            .onClick(() => session.photoPolishCommit())
        }.width('100%')
      } else if (this.phase === 'blocked') {
        Row({ space: 8 }) {
          Button('重试检测').layoutWeight(1).onClick(() => session.refreshPhotoResult())
          Button('打开设置').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
        }.width('100%')
      }
    }.width('100%').height('100%').padding({ left: 10, right: 10, top: 4, bottom: 6 })
  }
}

/** photoPath is a sandbox filesystem path; Image() needs its file:// URI. */
function fileUriOf(path: string): string {
  return path.startsWith('file://') ? path : 'file://' + path;
}

/**
 * 键盘大小与位置编辑器 (HM-R3：覆盖真实键盘四边拖拽 + 跟手预览).
 *
 * 拖动语义：
 *  - 上边手柄：调键盘高度；带顶边可见钳制（距屏幕顶的安全边距），
 *    高度再大也不能把上边线拖出画面顶部被系统遮挡；
 *  - 下边手柄：调键盘底部距离屏幕底边的距离 bottomOffset（固定形态
 *    窗口底部留白带抬高键盘，悬浮形态整窗底边距），不再当作调高；
 *  - 左/右边手柄：仅悬浮形态调宽（固定形态全宽窗口只作反馈），且
 *    手柄条本身向内偏移避开系统侧滑返回热区，触摸 Block + stopPropagation
 *    抢占消费，防止拖左右边时误触发系统返回；
 *  - 悬浮形态四边均可调宽高（上边调高保持底距、下边调距保持高，
 *    左边调宽保持右锚、右边调宽保持左锚）。
 *
 * 跟手预览（HM-R3）：按下去由白变绿的那条手柄条在 Move 时按钳制后的
 * 实际位移实时跟着手指移动（dragDx/dragDy），不再留在原位；拖动期间
 * 仍绝不逐帧 resize 原生窗口（HM-Q3 反馈振荡根因），只在覆盖层画按目标
 * 几何（真实高度/距底换算）缩放的预览框，松手（Up/Cancel）时一次性
 *  经 PanelLayout 落盘（高度 setPanelHeight、距底 setPanelBottomOffset /
 *  setFloatingBounds）。
 *
 * 坐标：TouchObject.displayX/displayY 已是 vp 的应用屏幕坐标系，切勿
 * 再除以 densityPixels（HM 复核修复，保留）。
 */
@Component
export struct ImeKeyboardResizeOverlay {
  @Link panel: string
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State private boxW: number = 0
  @State private boxH: number = 0
  @State private boxBottom: number = 0
  @State private offX: number = 0.5
  @State private activeEdge: string = ''
  @State private dragging: boolean = false
  @State private dragDx: number = 0
  @State private dragDy: number = 0
  @State private areaW: number = 0
  @State private areaH: number = 0
  // HM-P1-G: 固定形态左右内缩（vp/侧）。此前左右手柄在固定形态只作视觉
  // 反馈、松手不落盘，往内拖完全无效；现在左右拖真实改内缩量，松手经
  // persist() 落盘，并同步写 imeStorage 供 InputMethodPanel 根 padding
  // 读取（单文件锁下以存储键为接缝，面板侧后续批接线即全链生效）。
  @State private sideInset: number = 0
  private startInset: number = 0
  /** 左右内缩上限（vp/侧）：屏幕宽的 1/4 与硬上限 120 取小，保证居中
   *  内容始终留有可操作宽度，也与 PanelLayout 单手 pad 口径同源。 */
  private maxSideInset(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    return Math.max(0, Math.min(120, Math.floor(screen[0] / 4)))
  }
  private persistSideInset(): void {
    this.sideInset = this.clamp(this.sideInset, 0, this.maxSideInset())
    imeStorage.setOrCreate('keyboardSideInset', this.sideInset)
  }
  private dragEdge: string = ''
  private startTx: number = 0
  private startTy: number = 0
  private startW: number = 0
  private startH: number = 0
  private startBottom: number = 0
  private startOffX: number = 0.5

  aboutToAppear(): void { this.initFromLayout() }
  private floating(): boolean { return this.layout === 'floating' }
  private voice(): boolean { return this.layout === 'voice' }
  private initFromLayout(): void {
    this.sideInset = this.clamp(Number(imeStorage.get<number>('keyboardSideInset') || 0), 0, this.maxSideInset())
    this.boxBottom = panelLayout.panelBottomOffsetVp()
    if (this.floating()) {
      this.boxW = panelLayout.floatingWidthVp()
      this.boxH = panelLayout.floatingHeightVp()
      const offset: number[] = panelLayout.floatingOffset()
      this.offX = offset[0]
      return
    }
    const screen: number[] = panelLayout.screenSizeVp()
    this.boxW = screen[0]
    this.boxH = this.voice() ? 180 : Math.round(panelLayout.panelHeightVp())
    this.offX = 0
  }
  private clamp(value: number, min: number, max: number): number {
    return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : min
  }
  /** 固定形态高度上限：上边线不得拖出画面顶部（预留顶部工具栏/状态区
   *  ~96vp），下限仍是 220vp；屏幕极矮时下限优先（钳制区间退化为下限）。 */
  private maxFixedHeight(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    return Math.max(220, Math.min(420, screen[1] - this.startBottom - 96))
  }
  /** 距底上限：键盘底边抬升的同时上边线仍须留在画面内。 */
  private maxBottomOffset(heightVp: number): number {
    const screen: number[] = panelLayout.screenSizeVp()
    return Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - heightVp - 96))
  }
  /** 一次性应用到原生窗口并落盘：仅在松手（Up/Cancel）与重置时调用。 */
  private persist(): void {
    // HM-P1-G: 左右内缩与宽高/距底同一落盘时机（松手一次性写入）。
    this.persistSideInset()
    if (this.floating()) {
      panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom)
    } else if (!this.voice()) {
      panelLayout.setPanelHeight(Math.round(this.boxH))
      panelLayout.setPanelBottomOffset(this.boxBottom)
    }
  }
  private reset(): void {
    if (this.floating()) {
      panelLayout.resetFloatingScale()
      const screen: number[] = panelLayout.screenSizeVp()
      this.boxW = Math.min(screen[0] * 0.9, 400)
      this.boxH = 304
      this.boxBottom = panelLayout.panelBottomOffsetVp()
      this.offX = panelLayout.floatingOffset()[0]
      return
    }
    if (this.voice()) return
    panelLayout.resetPanelHeight()
    panelLayout.setPanelBottomOffset(0)
    this.boxH = DEFAULT_HEIGHT
    this.boxBottom = 0
    // HM-P1-G: 重置同时清零左右内缩并落盘。
    this.sideInset = 0
    this.persistSideInset()
  }
  private label(): string {
    if (this.voice()) return '语音悬浮窗大小固定'
    if (this.floating()) {
      return `宽 ${Math.round(this.boxW)}vp · 高 ${Math.round(this.boxH)}vp · 距底 ${Math.round(this.boxBottom)}vp`
    }
    return `高度 ${Math.round(this.boxH)}vp · 距底 ${Math.round(this.boxBottom)}vp · 左右内缩 ${Math.round(this.sideInset)}vp`
  }
  private edgeTouch(edge: string, e: TouchEvent): void {
    if (this.voice()) return
    // 抢占消费：左右边手柄已向内偏移避开系统侧滑热区，这里再在源头
    // 阻断冒泡，拖动边框绝不把手势漏给系统返回或根 Column 的移位逻辑。
    e.stopPropagation()
    const touch: TouchObject[] = e.touches
    if (!touch || touch.length === 0) return
    const tx: number = touch[0].displayX
    const ty: number = touch[0].displayY
    if (e.type === TouchType.Down) {
      this.dragEdge = edge
      this.activeEdge = edge
      this.dragging = true
      this.dragDx = 0
      this.dragDy = 0
      this.startTx = tx
      this.startTy = ty
      this.startW = this.boxW
      this.startH = this.boxH
      this.startBottom = this.boxBottom
      this.startOffX = this.offX
      this.startInset = this.sideInset
      return
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.dragEdge === edge) {
        this.dragEdge = ''
        this.activeEdge = ''
        this.dragging = false
        this.dragDx = 0
        this.dragDy = 0
        // 松手才一次性 resize 原生窗口 + 落盘（HM-Q3/HM-R3）。
        this.persist()
      }
      return
    }
    if (e.type !== TouchType.Move || this.dragEdge !== edge) return
    const dx: number = tx - this.startTx
    const dy: number = ty - this.startTy
    if (!this.floating()) {
      // Fixed/split/one-hand: 全宽窗口。上边调高（顶边钳制）、下边调距底；
      // HM-P1-G: 左右条往内拖真实减小可用宽度——左条右拖 / 右条左拖增大
      // 每侧内缩（钳制 0..maxSideInset），预览框同步内缩，松手落盘。
      if (edge === 'top') {
        this.boxH = this.clamp(this.startH - dy, 220, this.maxFixedHeight())
        // 上边实际位移 = 高度增量的负值（长高 → bar 上移为负）。
        this.dragDy = this.startH - this.boxH
      } else if (edge === 'bottom') {
        this.boxBottom = this.clamp(this.startBottom - dy, 0, this.maxBottomOffset(this.boxH))
        // 下边实际位移：距底减小 = 键盘下移为正。
        this.dragDy = this.startBottom - this.boxBottom
      } else if (edge === 'left') {
        this.sideInset = this.clamp(this.startInset + dx, 0, this.maxSideInset())
        this.dragDx = this.sideInset - this.startInset
        this.dragDy = 0
      } else if (edge === 'right') {
        this.sideInset = this.clamp(this.startInset - dx, 0, this.maxSideInset())
        this.dragDx = this.startInset - this.sideInset
        this.dragDy = 0
      } else {
        this.dragDx = 0
        this.dragDy = 0
      }
      return
    }
    // Floating: 四边均可调整宽高/距底；offX 仍由左锚位置换算，boxBottom
    // 直接是底边距屏幕底边的距离（上边拖动保持距底、下边拖动保持高度）。
    const screen: number[] = panelLayout.screenSizeVp()
    const left0: number = this.startOffX * Math.max(0, screen[0] - this.startW)
    if (edge === 'left') {
      this.boxW = this.clamp(this.startW - dx, 240, 720)
      const room: number = Math.max(0, screen[0] - this.boxW)
      const targetLeft: number = this.clamp(left0 + dx, 0, room)
      this.offX = room > 0 ? targetLeft / room : 0
      this.dragDx = targetLeft - left0
      this.dragDy = 0
    } else if (edge === 'right') {
      this.boxW = this.clamp(this.startW + dx, 240, Math.max(240, Math.min(720, screen[0] - left0)))
      const room: number = Math.max(0, screen[0] - this.boxW)
      this.offX = room > 0 ? this.clamp(left0 / room, 0, 1) : 0
      this.dragDx = this.boxW - this.startW
      this.dragDy = 0
    } else if (edge === 'top') {
      // 顶边可见钳制：上边线距屏幕顶至少留 12vp，绝不拖出画面顶部。
      const maxH: number = Math.max(220, Math.min(720, screen[1] - this.startBottom - 12))
      this.boxH = this.clamp(this.startH - dy, 220, maxH)
      this.dragDy = this.startH - this.boxH
      this.dragDx = 0
    } else if (edge === 'bottom') {
      const maxB: number = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - this.startH - 12))
      this.boxBottom = this.clamp(this.startBottom - dy, 0, maxB)
      this.dragDy = this.startBottom - this.boxBottom
      this.dragDx = 0
    } else {
      return
    }
    // 拖动中只更新覆盖层预览（跟手条 + 预览框 + 读数），松手才 persist()。
  }
  /** 预览框几何：由被拖边的实际位移（dragDx/dragDy，均已钳制）直接推出，
   *  锚在对边不动，与跟手手柄条严丝合缝。 */
  private previewRectX(): number {
    // HM-P1-G: 固定形态左右内缩时预览框左右同步内缩（按当前内缩总量定位）。
    if (!this.floating() && (this.dragEdge === 'left' || this.dragEdge === 'right')) {
      return this.sideInset
    }
    return this.dragEdge === 'left' ? this.dragDx : 0
  }
  private previewRectY(): number {
    return this.dragEdge === 'top' ? this.dragDy : 0
  }
  private previewRectW(): number {
    // HM-P1-G: 固定形态任一侧手柄拖动 → 预览框两侧同步内缩 2×当前内缩总量。
    if (!this.floating() && (this.dragEdge === 'left' || this.dragEdge === 'right')) {
      return Math.max(1, this.areaW - 2 * this.sideInset)
    }
    if (this.dragEdge === 'left') return Math.max(1, this.areaW - this.dragDx)
    if (this.dragEdge === 'right') return Math.max(1, this.areaW + this.dragDx)
    return this.areaW
  }
  private previewRectH(): number {
    if (this.dragEdge === 'top') return Math.max(1, this.areaH - this.dragDy)
    if (this.dragEdge === 'bottom') return Math.max(1, this.areaH + this.dragDy)
    return this.areaH
  }
  /** 手柄条位置：静止时贴边（左右条内偏避开系统侧滑热区）；拖动时当前
   *  边条按实际位移跟手移动，其余边条保持原位。 */
  private topBarY(): number {
    return this.dragging && this.dragEdge === 'top' ? this.dragDy - 9 : -9
  }
  private bottomBarY(): number {
    const delta: number = this.dragging && this.dragEdge === 'bottom' ? this.dragDy : 0
    return this.areaH - 9 + delta
  }
  private leftBarX(): number {
    // HM-P1-G: 固定形态静止时左条贴当前内缩边（已存内缩即真实生效位置），
    // 拖动中 delta=增量与之叠加跟手；悬浮形态保持原贴边口径。
    const base: number = this.floating() ? 0 : this.startInset
    const delta: number = this.dragging && this.dragEdge === 'left' ? this.dragDx : 0
    // 内偏 14vp：条体落在 x≈5..23，避开屏幕边缘侧滑返回热区（约前 8vp）。
    return base + delta - 9 + 14
  }
  private rightBarX(): number {
    // HM-P1-G: 固定形态右条对称——静止贴内缩边，拖动按增量跟手（向内为负）。
    const base: number = this.floating() ? 0 : this.startInset
    const delta: number = this.dragging && this.dragEdge === 'right' ? this.dragDx : 0
    return this.areaW - 9 - 14 - base + delta
  }
  @Builder edgeBar(edge: string) {
    Row()
      .width(edge === 'top' || edge === 'bottom' ? '55%' : 18)
      .height(edge === 'top' || edge === 'bottom' ? 18 : '55%')
      .justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
      .backgroundColor(this.activeEdge === edge ? ImeTheme.accent : ImeTheme.key)
      .opacity(this.voice() ? 0.4 : 1)
      .borderRadius(9)
      .border({ width: 1, color: this.activeEdge === edge ? ImeTheme.accent : ImeTheme.secondary })
      // 左右手柄 Block 抢占触摸（配合内偏位置），防止拖边误触发系统侧滑返回。
      .hitTestBehavior(edge === 'left' || edge === 'right' ? HitTestMode.Block : HitTestMode.Default)
      .accessibilityText(`拖动调整键盘${edge === 'top' ? '上边高度' : edge === 'bottom' ? '底部距底距离' : edge === 'left' ? '左边' : '右边'}`)
      .onTouch((e: TouchEvent) => this.edgeTouch(edge, e))
    if (edge === 'top' || edge === 'bottom') {
      Row().width(18).height(4).borderRadius(2)
        .backgroundColor(this.activeEdge === edge ? Color.White : ImeTheme.secondary)
        .hitTestBehavior(HitTestMode.None)
    } else {
      Row().width(4).height(12).borderRadius(2)
        .backgroundColor(this.activeEdge === edge ? Color.White : ImeTheme.secondary)
        .hitTestBehavior(HitTestMode.None)
    }
  }
  build() {
    Stack() {
      Column()
        .width('100%').height('100%')
        .backgroundColor(ImeTheme.accent).opacity(0.08)
        .hitTestBehavior(HitTestMode.Transparent).borderRadius(this.floating() ? 16 : 12)
      // 真实键盘边界描边（四边条带贴在边界上直接拖；左右条内偏避开系统热区）。
      Column()
        .width('100%').height('100%')
        .backgroundColor(Color.Transparent)
        .border({ width: this.activeEdge !== '' ? 2.5 : 1.5,
          color: this.activeEdge !== '' ? ImeTheme.accent : ImeTheme.secondary })
        .borderRadius(this.floating() ? 16 : 12).hitTestBehavior(HitTestMode.Transparent)
      // HM-R3 拖动预览框：原生窗口拖动中不动，预览框按被拖边实际位移实时
      // 长大/缩小（锚对边），与跟手绿条一致；松手落盘后与真实键盘重合。
      if (this.dragging && this.areaW > 10 && this.areaH > 10) {
        Column()
          .width(this.previewRectW()).height(this.previewRectH())
          .backgroundColor(Color.Transparent)
          .border({ width: 2.5, color: ImeTheme.accent })
          .borderRadius(this.floating() ? 16 : 12)
          .hitTestBehavior(HitTestMode.None)
          .position({ x: this.previewRectX(), y: this.previewRectY() })
      }
      Column() { this.edgeBar('top') }
        .width('100%').height(18).alignItems(HorizontalAlign.Center)
        .position({ x: 0, y: this.topBarY() })
      Column() { this.edgeBar('bottom') }
        .width('100%').height(18).alignItems(HorizontalAlign.Center)
        .position({ x: 0, y: this.bottomBarY() })
      Row() { this.edgeBar('left') }
        .width(18).height('100%').justifyContent(FlexAlign.Center)
        .position({ x: this.leftBarX(), y: 0 })
      Row() { this.edgeBar('right') }
        .width(18).height('100%').justifyContent(FlexAlign.Center)
        .position({ x: this.rightBarX(), y: 0 })
      Row({ space: 8 }) {
        Text(this.label()).fontSize('11vp').fontColor(ImeTheme.label).maxLines(1)
        Text('重置').fontSize('12vp').fontColor(ImeTheme.label).width(44).height(28)
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(14)
          .accessibilityText('恢复默认大小与位置').onClick(() => this.reset())
        Text('完成').fontSize('12vp').fontColor(Color.White).width(44).height(28)
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.accent).borderRadius(14)
          .accessibilityText('完成').onClick(() => { this.panel = '' })
      }.padding({ left: 10, right: 10, top: 5, bottom: 5 })
      .backgroundColor(ImeTheme.panel).borderRadius(16)
      .border({ width: 1, color: ImeTheme.separator })
      .shadow({ radius: 8, color: ImeTheme.shadow, offsetY: 2 })
      .position({ x: '50%', y: '50%' }).translate({ x: -95, y: -19 })
    }.width('100%').height('100%')
    .onAreaChange((_old: Area, area: Area) => {
      const w: number = Number(area.width)
      const h: number = Number(area.height)
      if (Number.isFinite(w) && w > 10) this.areaW = w
      if (Number.isFinite(h) && h > 10) this.areaH = h
    })
  }
}

/**
 * 定制工具栏 (Android ImeToolbarEditor 对齐).
 *
 * Android 只有一页，没有「键盘槽位 / 工具页面」双标签：
 *  - 顶部 54dp 横条：左「取消」、右「确认」（accent 色）；
 *  - 槽位条：MAX_VISIBLE=4 个已钉槽位（pill 图标，选中态 accent 混色）+ 空槽「＋」，
 *    每个已钉槽位右上角有「−」直接移除（Android slot() 的 tag=ime-toolbar-delete-*）；
 *  - 说明行：「已添加 N/4 · 按添加顺序排列，点 − 移除」；
 *  - 下方备选目录：4 列网格（88dp 行高、44dp 图标 pill + 标题、已添加打 ✓、
 *    accent 混色背景），点按切换加/移；满 4 时未添加项置灰（alpha .45）且点按
 *    提示「工具栏已满，请先移除一项」。
 *
 * 鸿蒙侧把「工具页面顺序/可见性」一并收进同一页的目录区（编辑工具页顺序与
 * 槽位集合）：目录里的工具同时决定工具页是否保留（✓=在工具页）与顺序
 * （目录顺序即工具页顺序，↑↓ 微调）。所有修改只落在本地草稿 draft*，
 * 点「确认」才经 session.confirmToolbarEditor 一次落盘，点「取消」
 * （Android 原生只有取消/确认、没有复位按钮）直接丢弃——这正是旧实现
 * 「双标签 + 每点即存 + 复位」与安卓不一致的根源。
 */
@Component
export struct ImeToolbarEditor {
  @Link panel: string
  // HM-Fix-6：顶部真实工具栏（ImeHeaderBar）就是编辑态预览条，草稿状态归
  // InputMethodPanel 持有并经这两条链路共享；本组件只负责下方可选网格与
  // 取消/确认的草稿语义（草稿全在 Panel，取消即丢弃、确认才落盘）。
  @Link draftSlots: string[]
  @Link draftTools: string[]
  // 顶部预览条的图标点击回调（删槽）：由 Panel 实现，同时刷新草稿与选中态。
  onRemoveSlot: (id: string) => void = (id: string) => {}
  onCancel: () => void = () => {}
  onConfirm: () => void = () => {}
  @State selected: string = ''
  @LocalStorageProp('toolbarActions') slots: string[] = []

  aboutToAppear(): void {
    // 草稿由 Panel 在进入编辑态时已初始化（initToolbarDraft），这里只补
    // 选中态：组件晚于 HeaderBar 挂载，必须在这里再同步一次草稿，避免
    // 顶部预览条挂载时草稿还是空的。
    // 草稿深拷贝：取消必须能完全回退（Android updateDraft 只改本地 visible，
    // confirm() 才写 prefs 的 ime_toolbar_order/hidden）。
    // 含空串占位的 <4 槽位是合法编辑态（删槽后为空槽），原样带入草稿，
    // slotCell 对空 id 只渲染「＋」、不渲染「−」角标，与 HeaderBar 一致。
    if ((this.draftSlots || []).length === 0 && (this.draftTools || []).length === 0) {
      this.draftSlots = (this.slots || []).filter((id: string) => id !== '').slice()
      this.draftTools = session.imeToolOrder()
    }
    this.selected = this.draftSlots.length > 0 ? this.draftSlots[0] : ''
  }

  /** 取消：丢弃草稿直接关闭，不触碰任何持久化（等价 Android onClose）。
   *  草稿状态归 Panel，这里只经回调收尾（清草稿 + 关面板）。 */
  private cancel(): void { this.onCancel() }

  /** 确认：一次落盘（槽位 + 工具页顺序/可见性），然后回工具页。 */
  private confirm(): void { this.onConfirm() }


  private slotVisible(id: string): boolean {
    return this.draftSlots.includes(id)
  }

  private reducedMotion(): boolean {
    return imeStorage.get<boolean>('imeReducedMotion') === true
  }

  /** HM-Q5：下方可选区只显示「还没上顶部」的项——已在顶部工具栏的工具
   *  直接隐藏（不再标「已添加/移除」）；顶部点掉后重新出现在下方。 */
  private catalogueVisible(): ImeToolSpec[] {
    const out: ImeToolSpec[] = []
    for (const spec of this.catalogue()) {
      if (!this.slotVisible(spec.id)) out.push(spec)
    }
    return out
  }

  /** HM-Q5：每行 4 个整齐成行（手动分行，保证不满行/隐藏项时列数稳定）。 */
  private catalogueRows(): ImeToolSpec[][] {
    const all: ImeToolSpec[] = this.catalogueVisible()
    const rows: ImeToolSpec[][] = []
    for (let i = 0; i < all.length; i += 4) rows.push(all.slice(i, i + 4))
    return rows
  }

  private addToToolbar(id: string): void {
    // HM-Q5：点下方任意工具平滑加入顶部工具栏；已满 4 项只提示不改状态。
    if (this.draftSlots.length >= 4) {
      session.setKeyboardNotice('工具栏已满，请先移除一项')
      return
    }
    this.getUIContext().animateTo({ duration: this.reducedMotion() ? 0 : 220, curve: Curve.EaseOut }, () => {
      this.draftSlots = this.draftSlots.concat([id])
    })
  }

  /**
   * 目录行：工具页顺序（draftTools）里的 IME_TOOLS 先行，再补齐隐藏的工具页
   * 工具，最后补齐仅能钉在槽位、不能进工具页的动作（IME_TOOLBAR_ACTIONS
   * 中不在 IME_TOOLS 里的 symbols/numbers/language/settings/handwriting）。
   * 之前只遍历 IME_TOOLS，这五项永远无法在编辑器里加回槽位（已钉的靠
   * slotVisible 残留显示），与「设置」默认槽位自相矛盾。仅槽位项的
   * 工具页开关置灰：它们本就不进工具页，toggleToolPage 对其无意义。
   */
  private catalogue(): ImeToolSpec[] {
    const out: ImeToolSpec[] = []
    const seen: string[] = []
    const push = (spec: ImeToolSpec): void => {
      if (this.catalogueExcluded(spec.id)) return
      if (!seen.includes(spec.id)) { seen.push(spec.id); out.push(spec) }
    }
    for (const id of this.draftTools) {
      for (const spec of IME_TOOLS) {
        if (spec.id === id) push(spec)
      }
    }
    for (const spec of IME_TOOLS) push(spec)
    for (const spec of IME_TOOLBAR_ACTIONS) push(spec)
    // Currently pinned slots first-class even if somehow absent above.
    for (const id of this.draftSlots) push(imeTool(id))
    return out
  }

  private slotOnly(id: string): boolean {
    return !IME_TOOLS.some((spec: ImeToolSpec) => spec.id === id)
  }

  private removeSlot(id: string): void {
    // 草稿只有一份（Panel 的 @Link 链路）：回调已经删过一遍时本地再删同 id
    // 是幂等的（filter 不命中即 no-op），保留 selected 同步即可。切勿在这里
    // 改成「回调负责删、本地只同步」之外的双删语义 —— 重复 filter 无害。
    this.onRemoveSlot(id)
    if (this.selected === id) {
      this.selected = this.draftSlots.length > 0 ? this.draftSlots[0] : ''
    }
  }

  // HM-R4: 「键盘选择」(modes) 与「切换输入法」(system) 从展开工具页目录
  // 删除——底部模式浮框 (ImeModeSwitcher) 已覆盖这两项的切换能力。过滤在
  // catalogue() 入口收口，工具栏编辑可选区与展开工具页都不再出现。
  private catalogueExcluded(id: string): boolean {
    return id === 'modes' || id === 'system'
  }

  private toggleCatalogue(id: string): void {
    // HM-Q5：下方网格只剩「未添加」项（已添加的已隐藏），点按一律走加入
    // 路径（满 4 时只提示）。已添加项的移除改由顶部预览条「−」角标承担，
    // 这里保留分支仅作防御（正常路径走不到）：走 removeSlot 同语义。
    if (this.slotVisible(id)) {
      this.selected = id
      this.removeSlot(id)
      return
    }
    this.selected = id
    this.addToToolbar(id)
  }



  @Builder catalogueTile(spec: ImeToolSpec) {
    // HM-R4：可选工具改为圆形预览（38vp 圆钮 + 25vp 图标，与顶部真实
    // 圆形工具栏 ImeHeaderBar / 预览条完全一致），去掉原来的方角边框
    // 卡片；图标含义文字写在圆圈外下方，不进圆内。整项仍可点加入顶部。
    Column({ space: 6 }) {
      Stack({ alignContent: Alignment.Center }) {
        ImeToolIcon({ glyph: spec.id, iconSize: ImeMetrics.TOOLBAR_ICON })
      }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
      Text(spec.label).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(1)
        .minFontSize('8vp').maxFontSize('11vp').textAlign(TextAlign.Center)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }.width('100%').height(76).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .padding({ left: 4, right: 4 })
    .opacity(this.draftSlots.length < 4 ? 1 : 0.45)
    .accessibilityText(spec.label + '，点按添加到工具栏')
    .onClick(() => this.toggleCatalogue(spec.id))
  }
  @Builder catalogueRow(row: ImeToolSpec[]) {
    Row({ space: 8 }) {
      ForEach(row, (spec: ImeToolSpec) => {
        Column() { this.catalogueTile(spec) }.layoutWeight(1)
          .transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.7, y: 0.7 })))
      }, (spec: ImeToolSpec) => spec.id)
      if (row.length < 4) {
        // 补齐空位保持列宽稳定，编辑区看起来整齐。
        ForEach([0, 1, 2, 3], (index: number) => {
          if (index >= row.length) {
            Column().layoutWeight(1).height(76).opacity(0)
          }
        }, (index: number) => `pad-${index}`)
      }
    }.width('100%')
  }
  build() {
    // HM-Fix-6 / HM-Q5 下方可选区：每行 4 个的网格、圆角边框卡片；已经在
    // 顶部工具栏的项直接隐藏（catalogueVisible 过滤），点任意项平滑加入
    // 顶部（addToToolbar 带 animateTo + .transition，满 4 提示）。顶部
    // 预览条（InputMethodPanel.toolbarPreviewBar）承担删除（「−」角标）。
    Column({ space: 6 }) {
      Text(this.draftSlots.length >= 4 ? '工具栏已满（4/4），点顶部图标的「−」移除一项后可再添加' :
        `可选工具 · 已添加 ${this.draftSlots.length}/4，点按加入顶部工具栏`)
        .fontSize('12vp').fontColor(ImeTheme.secondary).maxLines(1).width('100%')
        .textOverflow({ overflow: TextOverflow.Ellipsis })
      Scroll() {
        Column({ space: 8 }) {
          ForEach(this.catalogueRows(), (row: ImeToolSpec[], rowIndex: number) => {
            this.catalogueRow(row)
          }, (_row: ImeToolSpec[], rowIndex: number) => `row-${rowIndex}`)
          if (this.catalogueVisible().length === 0) {
            Text('全部工具都已在顶部工具栏')
              .fontSize('12vp').fontColor(ImeTheme.secondary).width('100%').textAlign(TextAlign.Center)
          }
        }.width('100%')
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    }.width('100%').layoutWeight(1).padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .backgroundColor(ImeTheme.panel).borderRadius(14)
    .border({ width: 1, color: ImeTheme.separator })
  }
}

@Component
export struct ImeFunctionPanels {
  @Link panel: string
  @Link keyboard: string
  // 工具栏编辑草稿归本组件持有（与 InputMethodPanel 的顶部预览条共享同一链路）：
  // HeaderBar 的预览条经 InputMethodPanel 的 toolbarDraft* 链路读写同一份草稿。
  @Link draftSlots: string[]
  @Link draftTools: string[]
  @LocalStorageProp('toolbarActions') storedSlots: string[] = []
  @Prop h: number = 44
  @LocalStorageProp('numberRowEnabled') digits: boolean = true
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('status') status: string = ''
  @LocalStorageProp('keyboardNotice') notice: string = ''
  @LocalStorageProp('imeTools') toolOrder: string[] = []
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State private toolPageIndex: number = 0
  private toolSwiper: SwiperController = new SwiperController()
  private layouts: string[] = ['拼音九键', '拼音二十六键', '手写', '五笔键盘', '双拼键盘', '笔画键盘']

  /** 进入「定制工具栏」时初始化草稿（深拷贝，取消可完全回退）。
   *  草稿所有权在 InputMethodPanel 的 toolbarPreviewBar 链路：Panel 在其
   *  aboutToAppear 初始化、取消时由 Panel 自行重置（其 cancelToolbarEdit
   *  会 initToolbarDraft 回滚挂载态），故本组件不再重复 init —— 再次打开
   *  编辑页时若沿用残草稿，预览条（Panel 链路）与下方网格（本链路）会分叉，
   *  因此这里在每次进入定制工具栏面板时统一经 @Link 回置 Panel 草稿。 */
  private initToolbarDraft(): void {
    this.draftSlots = (this.storedSlots || []).filter((id: string) => id !== '').slice()
    this.draftTools = session.imeToolOrder()
  }

  private removeDraftSlot(id: string): void {
    this.draftSlots = this.draftSlots.filter((item: string) => item !== id)
  }

  private cancelToolbarEdit(): void {
    // 取消必须回滚到持久化态（与 Panel 预览条的 ✕ 同语义）：只清 panel 而
    // 不重置草稿，再次打开时会把上次未确认的草稿当成新草稿。此处经同一
    // @Link 链路回置，Panel 侧预览条随之同步。
    this.initToolbarDraft()
    this.panel = ''
  }

  private confirmToolbarEdit(): void {
    session.confirmToolbarEditor(this.draftSlots.slice(), this.draftTools.slice())
    this.panel = '工具'
  }

  private tools(): string[] {
    // InputSession keeps 定制工具栏 present and filters unknown ids, so the
    // expanded page can never lose its only route to the toolbar editor.
    // HM-R4: 「键盘选择」/「切换输入法」已从展开工具页目录删除（底部模式
    // 浮框覆盖），这里把持久化旧顺序里可能残留的这两项一并过滤掉。
    return session.imeToolOrder().filter((id: string) => id !== 'modes' && id !== 'system')
  }

  /** ImeToolbarConfig: one ordered catalogue, eight tiles per page, never reordered in place. */
  private pages(): string[][] {
    const all = this.tools()
    const pages: string[][] = []
    for (let i = 0; i < all.length; i += 8) pages.push(all.slice(i, i + 8))
    return pages.length ? pages : [[]]
  }

  private runLayout(name: string): void {
    const outcome = switchKeyboardMode(name, this.live, this.actorEnabled, this.zh)
    if (outcome.notice) {
      session.setKeyboardNotice(outcome.notice)
      this.panel = '键盘'
      return
    }
    session.setKeyboardNotice('')
    this.keyboard = outcome.keyboard
    this.panel = ''
  }

  private runAction(action: string): void {
    switch (action) {
      case 'handwriting': this.keyboard = '手写'; this.panel = ''; break
      case 'floating': panelLayout.select(this.layout === 'floating' ? 'standard' : 'floating'); this.panel = ''; break
      case 'onehand': panelLayout.select('onehand'); this.panel = ''; break
      case 'system': this.panel = '键盘'; break
      case 'numberRow': session.toggleUx('numberRowEnabled'); break
      case 'selectall': session.selectAll(); break
      case 'copy': session.copySelection(); break
      case 'cut': session.cutSelection(); break
      case 'paste': session.pasteSelection(); break
      case 'sound': session.toggleKeyOption('keySound'); break
      case 'language': session.toggleLanguage(); break
      case 'settings': session.settings(); break
      default: break
    }
  }

  private select(id: string): void {
    const spec = imeTool(id)
    if (spec.action) { this.runAction(spec.action); return }
    if (spec.panel) { this.panel = spec.panel; return }
  }

  // HM-Q8: 工具页点「拍照输入」必须像工具栏槽位一样直达拍照面板并立刻拉起
  // 系统相机，而不是先切到空面板等用户再点一次「拍照」圆钮（此前表现为
  // 「点击没反应」）。面板 aboutToAppear 的 refreshPhotoResult 已在运行，
  // 这里再显式 openPhotoCapture()：其 capturing 重入守卫保证不会重复拉起。
  private selectTool(id: string): void {
    if (id === 'photo') {
      this.panel = '拍照输入'
      session.openPhotoCapture()
      return
    }
    this.select(id)
  }

  private tileLabel(id: string): string {
    // Android ensureTools shortens resize/customize and strips a locale suffix.
    if (id === 'resize' || id === 'customize') return id === 'resize' ? '大小与位置' : '工具栏'
    return imeToolLabel(id).split(' /')[0]
  }

  @Builder tile(id: string) {
    Column({ space: 3 }) {
      ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TILE_ICON })
      Text(this.tileLabel(id)).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(1)
        .minFontSize('8vp').maxFontSize('11vp').textOverflow({ overflow: TextOverflow.Ellipsis })
    }
    .width('100%').height('100%').justifyContent(FlexAlign.Center).padding({ left: 2, right: 2 })
    .backgroundColor(ImeTheme.key).borderRadius(14)
    .accessibilityText(imeToolLabel(id))
    .onClick(() => this.selectTool(id))
  }

  @Builder toolPage(items: string[]) {
    Grid() {
      ForEach(items, (id: string) => {
        GridItem() { this.tile(id) }
      }, (id: string) => id)
    }
    .columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
    .columnsGap(8).rowsGap(8).width('100%').layoutWeight(1)
  }

  @Builder layoutGrid(items: string[], cols: number) {
    Grid() {
      ForEach(items, (item: string) => {
        GridItem() {
          Text(item === '数字行' ? (this.digits ? '数字行 ✓' : '数字行') : item).fontSize('15vp')
            .fontColor(ImeTheme.label).maxLines(1).minFontSize('10vp').maxFontSize('15vp')
            .width('100%').height('100%').textAlign(TextAlign.Center).onClick(() => this.runLayout(item))
        }.backgroundColor(ImeTheme.key).borderRadius(10)
      }, (item: string) => item)
    }.columnsTemplate(cols === 3 ? '1fr 1fr 1fr' : '1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
    .columnsGap(6).rowsGap(6).layoutWeight(1).width('100%')
  }

  build() {
    Column() {
      if (this.panel === '工具') {
        // Android ImeToolPager reserves a 24dp indicator bar below the pages
        // (4dp page padding, 5dp dots centred in 24dp tap targets). A Swiper-
        // built-in indicator floats over the tiles, so the dots live in their
        // own row here and swipe changes are read back from onChange.
        Column() {
          Swiper(this.toolSwiper) {
            ForEach(this.pages(), (items: string[]) => {
              Column() {
                this.toolPage(items)
              }.padding({ left: 4, right: 4, top: 4, bottom: 0 }).layoutWeight(1).width('100%')
            }, (items: string[]) => items.join(','))
          }.loop(false).indicator(false).layoutWeight(1).width('100%')
            .onChange((index: number) => { this.toolPageIndex = index })
          Row({ space: 0 }) {
            ForEach(this.pages(), (_items: string[], index: number) => {
              Stack() {
                Text('').width(5).height(5).borderRadius(3)
                  .backgroundColor(index === this.toolPageIndex ? ImeTheme.accent : ImeTheme.secondary)
                  .opacity(index === this.toolPageIndex ? 1 : 0.25)
              }.width(24).height(24)
                .accessibilityText(`第 ${index + 1} 页，共 ${this.pages().length} 页`)
                .onClick(() => { this.toolPageIndex = index; this.toolSwiper.changeIndex(index) })
            }, (_items: string[], index: number) => `dot${index}`)
          }.height(ImeMetrics.PAGE_DOT_BAR_HEIGHT).width('100%').justifyContent(FlexAlign.Center)
            .padding({ top: ImeMetrics.PAGE_DOT_TOP_CLEARANCE })
        }.height('100%').width('100%')
      } else if (this.panel === '键盘') {
        Column({ space: 4 }) {
          if (this.notice) {
            Text(this.notice).fontSize('12vp').maxLines(2).fontColor(ImeTheme.secondary).width('100%')
          }
          // Same self-drawn float as the bottom-row 键盘 key and the 中/英 long
          // press: own layouts, other system IMEs, dim form strip. The panel
          // shell keeps its notice line; choosing a layout closes to typing.
          ImeModeSwitcher({
            currentKeyboard: this.keyboard,
            onChooseMode: (id: string) => this.runLayout(id),
            onResize: () => { this.panel = '键盘大小' },
            onClose: () => { this.panel = '' }
          })
        }.padding(10).backgroundColor(ImeTheme.panel).borderRadius(14).width('100%').layoutWeight(1)
      }
      else if (this.panel === '语音') { ImeVoice({ panel: $panel }) }
      else if (this.panel === '剪贴板') { ImeClipboard() }
      else if (this.panel === '润色') { AssistantPanel({ panel: $panel, polish: true }) }
      else if (this.panel === '翻译') { AssistantPanel({ panel: $panel, polish: false }) }
      // 「键盘大小」不再替换整页：InputMethodPanel 直接在真实键盘上叠覆盖层
      // (ImeKeyboardResizeOverlay)，这里只兜底渲染为独立页避免空窗。
      else if (this.panel === '键盘大小') { ImeKeyboardResizeOverlay({ panel: $panel }) }
      else if (this.panel === '输入到电脑') { RemoteComputerPanel({ panel: $panel }) }
      else if (this.panel === '拍照输入') { PhotoInputPanel({ panel: $panel }) }
      else if (this.panel === '定制工具栏') {
        ImeToolbarEditor({
          panel: $panel, draftSlots: $draftSlots, draftTools: $draftTools,
          onRemoveSlot: (id: string) => this.removeDraftSlot(id),
          onCancel: () => this.cancelToolbarEdit(),
          onConfirm: () => this.confirmToolbarEdit()
        })
      }
      else { ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h }) }
    }.width('100%').height('100%')
  }
}

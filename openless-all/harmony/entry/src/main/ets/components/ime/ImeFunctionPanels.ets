import { inputSession as session } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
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
  /** Android resolveVoiceGesture: swipe direction on the mic disc. */
  private micSwipe(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1) {
      this.swipeMoved = false; this.swipePointer = -1; return;
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.swipePointer)
    if (!point) return
    if (e.type === TouchType.Down) {
      this.swipeMoved = false; this.swipePointer = point.id
      this.swipeDownX = point.x; this.swipeDownY = point.y; return
    }
    const dx = point.x - this.swipeDownX
    const dy = point.y - this.swipeDownY
    if (e.type === TouchType.Move && (Math.abs(dx) > 28 || Math.abs(dy) > 28)) this.swipeMoved = true
    if (e.type === TouchType.Up && this.swipeMoved) {
      this.swipeMoved = false; this.swipePointer = -1
      const horizontal = Math.abs(dx); const vertical = Math.abs(dy)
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
          .width(36).height(36).color(ImeTheme.accent)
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
  build() {
    // Transparent surface (Android Mochi V2): no card, no status/hint
    // strips, no chips, no footer. One centred row: level/processing
    // slot · ≤72vp mic disc · ✕ slot. Preview/review text stays below.
    Column() {
      Row({ space: 12 }) {
        this.leftSlot()
        Stack({ alignContent: Alignment.Center }) {
        if (this.recording()) {
          Column().width(this.ring2Size()).height(this.ring2Size()).borderRadius(this.ring2Size() / 2)
            .backgroundColor(ImeTheme.wave).opacity(0.18)
          Column().width(this.ringSize()).height(this.ringSize()).borderRadius(this.ringSize() / 2)
            .backgroundColor(ImeTheme.wave).opacity(0.3)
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
          .backgroundColor(this.recording() ? ImeTheme.error : '#3D7EFF')
          .opacity(this.processing() ? 0.55 : 1)
          .enabled(this.canCopy() || ['idle', 'recording', 'review'].includes(this.phase))
          .accessibilityText(this.canCopy() ? '复制全文' : this.phase === 'review' ? '确认上屏' :
            this.recording() ? '结束听写' : '开始听写')
          .onClick(() => { if (!this.swipeMoved) this.micTap(); })
          .onTouch((e: TouchEvent) => this.micSwipe(e))
        }.width(this.micSize()).height(this.micSize())
        this.rightSlot()
      }.alignItems(VerticalAlign.Center).justifyContent(FlexAlign.Center)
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
struct AssistantPanel {
  @Link panel: string
  @Prop polish: boolean = false
  @State private styleOpen: boolean = false
  @State private style: string = '标准'
  private styles: string[] = ['原文', '轻度润色', '标准', '清晰结构', '正式表达']
  @LocalStorageProp('actorStudio') studio: LiveStudio = { raw: '', source: 'zh', target: 'en', preview: '', status: '', ink: [] }
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('fullAccess') access: boolean = false
  @LocalStorageProp('actorPro') config: string = '{}'
  aboutToDisappear(): void {
    if (this.polish) session.actorAiCancel()
    else session.actorTranslationCancel()
  }
  private featureEnabled(): boolean {
    const pro = session.actorProConfig()
    return this.polish ? pro.ai_panel !== false : pro.translation !== false
  }
  private engineReady(): boolean {
    return this.access && this.featureEnabled()
  }
  /** Non-live fallback (local polish / native ime_ai / local translate) is
   * fully wired in InputSession; the panel must stay usable while the live
   * engine is still starting instead of hiding behind 启用并重试. */
  private fallbackNote(): string {
    return this.live ? '' : '本地模式：无需启动输入引擎，润色 / 翻译同样可用（本地润色或系统 AI）'
  }
  /** One-tap enable: turns the live engine and this feature on, then retries. */
  private enableFeature(): void {
    session.enableAssistantFeature(this.polish ? 'ai_panel' : 'translation')
  }
  /** Raised card (Android RaisedKeyboardHost / ImeToolEditor parity): a
   * compact elevated card above the keyboard, keyboard stays typable below.
   * ✕ collapses it and releases the protruding height. */
  @Builder closeButton() {
    Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
      .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
      .onClick(() => { this.panel = '' })
  }
  build() {
    Column({ space: 6 }) {
      if (!this.engineReady()) {
        Text(!this.access ? '请先开启完全访问（设置 → 输入法 → 允许完全访问）' :
          '该功能未开启：点下方启用（本地润色 / 翻译无需先启动输入引擎）')
        Row({ space: 10 }) {
          Button(this.live ? '启用' : '启用增强模式').layoutWeight(1).onClick(() => this.enableFeature())
          Button('设置').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
          this.closeButton()
        }.width('100%')
      } else {
        if (this.fallbackNote()) {
          Text(this.fallbackNote()).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(2)
        }
        Row({ space: 6 }) {
          if (!this.polish) {
            Text(this.studio.source).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => session.actorTranslationLanguage(true))
            Text('→').fontColor(ImeTheme.label)
            Text(this.studio.target).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => session.actorTranslationLanguage(false))
            Blank()
          } else {
            Text('风格 · ' + this.style).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => this.styleOpen = !this.styleOpen)
            Text(this.studio.aiBusy ? '正在润色…' : (this.studio.aiStatus || '')).fontSize('11vp')
              .fontColor(ImeTheme.secondary).maxLines(1).layoutWeight(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
          }
          this.closeButton()
        }.width('100%').alignItems(VerticalAlign.Center)
        if (this.polish && this.styleOpen) {
          Flex({ wrap: FlexWrap.Wrap }) {
            ForEach(this.styles, (item: string) => {
              Text(item).fontSize('13vp').padding({ left: 12, right: 12, top: 7, bottom: 7 }).backgroundColor(item === this.style ? ImeTheme.accent : ImeTheme.key).fontColor(item === this.style ? Color.White : ImeTheme.label).borderRadius(14).onClick(() => { this.style = item; this.styleOpen = false })
            })
          }.width('100%').height(34)
        }
        Scroll() {
          Text(this.polish ? this.studio.aiPreview || this.studio.raw || this.studio.aiStatus || '选中文字后点击润色' :
            this.studio.preview || this.studio.raw || this.studio.status || '选择要翻译的文字')
            .fontSize('13vp').maxLines(2).width('100%')
        }.layoutWeight(1).width('100%').scrollBar(BarState.Off)
        Row({ space: 12 }) {
          if (this.polish) {
            Button('润色').layoutWeight(1).enabled(!this.studio.aiBusy).onClick(() => session.actorAiGenerate('polish'))
            Button('替换').layoutWeight(1).enabled(!!this.studio.aiPreview && !!this.studio.aiSelection).onClick(() => session.actorAiApply(true))
            Button('插入').layoutWeight(1).enabled(!!this.studio.aiPreview).onClick(() => session.actorAiApply(false))
          } else {
            Button('翻译').layoutWeight(1).onClick(() => session.actorTranslationSource())
            Button('上屏').layoutWeight(1).enabled(!!this.studio.preview).onClick(() => session.actorTranslationCommit())
          }
        }.width('100%')
      }
    }.width('100%').height('100%').padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .justifyContent(FlexAlign.Center).backgroundColor(ImeTheme.elevated)
    .borderRadius(14).border({ width: 1, color: ImeTheme.separator })
    .shadow({ radius: 6, color: ImeTheme.shadow, offsetY: 2 })
  }
}

@Component
struct RemoteComputerPanel {
  @Link panel: string
  @State private device: string = '选择目标电脑'
  @State private open: boolean = false
  private devices: string[] = ['暂无已配对电脑', '开发电脑 · 未连接']
  /** Raised status card (Android showComputerInputPanel parity): device
   * picker + connection status protrude above the keyboard; ✕ collapses
   * and releases the height. No send action is invented — Harmony has no
   * paired-computer transport yet, so the status stays honest. */
  build() {
    Column({ space: 6 }) {
      Row() {
        Text('输入到电脑').fontSize('15vp').fontWeight(FontWeight.Medium).layoutWeight(1)
        Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
          .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
          .onClick(() => { this.panel = '' })
      }.width('100%').alignItems(VerticalAlign.Center)
      Text(this.device).width('100%').height(36).padding({ left: 14, right: 14 }).backgroundColor(ImeTheme.key).borderRadius(10)
        .onClick(() => this.open = !this.open)
      if (this.open) {
        Row({ space: 6 }) {
          ForEach(this.devices, (item: string) => {
            Text(item).fontSize('12vp').layoutWeight(1).height(32).padding({ left: 10, right: 10 }).backgroundColor(ImeTheme.key).borderRadius(8)
              .onClick(() => { this.device = item; this.open = false })
          })
        }.width('100%')
      }
      Text(this.device === '选择目标电脑' ? '请先在电脑端开启远程输入并完成配对' : '连接状态：未连接')
        .fontSize('12vp').fontColor(ImeTheme.label).width('100%')
    }.width('100%').height('100%').padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .justifyContent(FlexAlign.Center).backgroundColor(ImeTheme.elevated)
    .borderRadius(14).border({ width: 1, color: ImeTheme.separator })
    .shadow({ radius: 6, color: ImeTheme.shadow, offsetY: 2 })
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
      // Preview frame: the captured photo when present, an honest
      // placeholder otherwise (never a fake viewfinder).
      Stack({ alignContent: Alignment.Center }) {
        if (this.photoPath) {
          Image(this.previewUri()).width('100%').height('100%')
            .objectFit(ImageFit.Cover).borderRadius(12)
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
      }.width('100%').height(this.hasResult() ? 96 : 150)
        .backgroundColor(ImeTheme.key).borderRadius(12)
      if (this.hasResult()) {
        Row() {
          Text(`已识别 ${this.blocks.length} 行 · 已选 ${this.selectedCount()}`)
            .fontSize('12vp').fontColor(ImeTheme.secondary).layoutWeight(1)
          Text('全选').fontSize('13vp').fontColor(ImeTheme.accent).width(52).height(30)
            .textAlign(TextAlign.Center).accessibilityText('全选或全不选')
            .onClick(() => session.photoSelectAll())
        }.width('100%').alignItems(VerticalAlign.Center)
        Scroll() {
          Column({ space: 4 }) {
            ForEach(this.blocks, (line: string, index: number) => {
              Row({ space: 8 }) {
                Text(this.selected.includes(index) ? '✓' : '○').fontSize('14vp')
                  .fontColor(this.selected.includes(index) ? ImeTheme.accent : ImeTheme.secondary)
                  .width(22).height(30).textAlign(TextAlign.Center)
                Text(line).fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
              }.width('100%').padding({ left: 8, right: 8 }).backgroundColor(ImeTheme.key)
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
          Button(this.polished ? '润色后上屏' : '润色').layoutWeight(1.2)
            .enabled(this.selectedCount() > 0)
            .onClick(() => {
              if (this.polished) session.photoCommit(true);
              else session.photoPolish();
            })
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
 * 键盘大小与位置编辑器 (Android ImeFlexShell 的鸿蒙对应面).
 *
 * No slider: a scaled preview of the real keyboard sits in a stage and each
 * of its four edges carries a handle. Dragging the top/bottom edge changes
 * the height, the left/right edge the width, and dragging a side of the
 * floating keyboard also moves its offset; every move persists immediately
 * through PanelLayout (fixed panels keep their 220..420vp height range, the
 * floating panel persists explicit width/height/offset bounds). The bottom
 * edge of a fixed panel is pinned by the system window, so there the
 * top/bottom handles adjust the height while left/right stay fixed-width.
 */
@Component
struct ImeKeyboardResizePanel {
  @Link panel: string
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State private boxW: number = 0
  @State private boxH: number = 0
  @State private offX: number = 0.5
  @State private offY: number = 0.7
  @State private activeEdge: string = ''
  @State private stageW: number = 0
  @State private stageH: number = 0
  private dragEdge: string = ''
  private startTx: number = 0
  private startTy: number = 0
  private startW: number = 0
  private startH: number = 0
  private startOffX: number = 0.5
  private startOffY: number = 0.7

  aboutToAppear(): void { this.initFromLayout() }
  private floating(): boolean { return this.layout === 'floating' }
  private voice(): boolean { return this.layout === 'voice' }
  private initFromLayout(): void {
    if (this.floating()) {
      this.boxW = panelLayout.floatingWidthVp()
      this.boxH = panelLayout.floatingHeightVp()
      const offset: number[] = panelLayout.floatingOffset()
      this.offX = offset[0]
      this.offY = offset[1]
      return
    }
    const screen: number[] = panelLayout.screenSizeVp()
    this.boxW = screen[0]
    this.boxH = this.voice() ? 180 : Math.round(panelLayout.panelHeightVp())
    this.offX = 0
    this.offY = 0
  }
  private clamp(value: number, min: number, max: number): number {
    return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : min
  }
  private persist(): void {
    if (this.floating()) {
      panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.offY)
    } else if (!this.voice()) {
      panelLayout.setPanelHeight(Math.round(this.boxH))
    }
  }
  private reset(): void {
    if (this.floating()) {
      panelLayout.resetFloatingScale()
      const screen: number[] = panelLayout.screenSizeVp()
      this.boxW = Math.min(screen[0] * 0.9, 400)
      this.boxH = 304
      return
    }
    if (this.voice()) return
    panelLayout.resetPanelHeight()
    this.boxH = DEFAULT_HEIGHT
  }
  // Preview geometry: the real keyboard (boxW x boxH vp on a boxW-wide
  // screen, at fraction offset offX/offY) scaled into the stage.
  private stageWidth(): number { return this.stageW > 10 ? this.stageW : 320 }
  private stageHeight(): number { return this.stageH > 10 ? this.stageH : 120 }
  private scaleK(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    const k: number = Math.min(this.stageWidth() / Math.max(1, screen[0]),
      this.stageHeight() / Math.max(1, screen[1]))
    return Number.isFinite(k) && k > 0 ? k : 0.1
  }
  private pvW(): number { return this.boxW * this.scaleK() }
  private pvH(): number { return this.boxH * this.scaleK() }
  private pvX(): number {
    const span: number = this.stageWidth() - this.pvW()
    return this.floating() ? this.offX * Math.max(0, span) : Math.max(0, span) / 2
  }
  private pvY(): number {
    const span: number = this.stageHeight() - this.pvH()
    return this.floating() ? this.offY * Math.max(0, span) : 0
  }
  private edgeTouch(edge: string, e: TouchEvent): void {
    if (this.voice()) return
    const touch: TouchObject[] = e.touches
    if (!touch || touch.length === 0) return
    const tx: number = touch[0].displayX !== undefined ? touch[0].displayX : touch[0].x
    const ty: number = touch[0].displayY !== undefined ? touch[0].displayY : touch[0].y
    if (e.type === TouchType.Down) {
      this.dragEdge = edge
      this.activeEdge = edge
      this.startTx = tx
      this.startTy = ty
      this.startW = this.boxW
      this.startH = this.boxH
      this.startOffX = this.offX
      this.startOffY = this.offY
      return
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.dragEdge === edge) {
        this.dragEdge = ''
        this.activeEdge = ''
        this.persist()
      }
      return
    }
    if (e.type !== TouchType.Move || this.dragEdge !== edge) return
    const k: number = this.scaleK()
    const dx: number = (tx - this.startTx) / k
    const dy: number = (ty - this.startTy) / k
    if (!this.floating()) {
      // Fixed/split/one-hand: full-width window, only the height moves.
      if (edge === 'top') this.boxH = this.clamp(this.startH - dy, 220, 420)
      else if (edge === 'bottom') this.boxH = this.clamp(this.startH + dy, 220, 420)
      else return
      this.persist()
      return
    }
    const screen: number[] = panelLayout.screenSizeVp()
    const left0: number = this.startOffX * Math.max(0, screen[0] - this.startW)
    const top0: number = this.startOffY * Math.max(0, screen[1] - this.startH)
    if (edge === 'left') {
      this.boxW = this.clamp(this.startW - dx, 240, 720)
      const room: number = screen[0] - this.boxW
      this.offX = room > 0 ? this.clamp((left0 + dx) / room, 0, 1) : 0
    } else if (edge === 'right') {
      this.boxW = this.clamp(this.startW + dx, 240, 720)
      const room: number = screen[0] - this.boxW
      this.offX = room > 0 ? this.clamp(left0 / room, 0, 1) : 0
    } else if (edge === 'top') {
      this.boxH = this.clamp(this.startH - dy, 220, 720)
      const room: number = screen[1] - this.boxH
      this.offY = room > 0 ? this.clamp((top0 + dy) / room, 0, 1) : 0
    } else if (edge === 'bottom') {
      this.boxH = this.clamp(this.startH + dy, 220, 720)
      const room: number = screen[1] - this.boxH
      this.offY = room > 0 ? this.clamp(top0 / room, 0, 1) : 0
    } else {
      return
    }
    this.persist()
  }
  private handleX(edge: string): number {
    if (edge === 'left') return this.pvX() - 9
    if (edge === 'right') return this.pvX() + this.pvW() - 9
    return this.pvX() + this.pvW() / 2 - 18
  }
  private handleY(edge: string): number {
    if (edge === 'top') return Math.max(0, this.pvY() - 9)
    if (edge === 'bottom') return this.pvY() + this.pvH() - 9
    return this.pvY() + this.pvH() / 2 - 11
  }
  private label(): string {
    if (this.voice()) return '语音悬浮窗大小固定，切换到普通键盘形态后可调节。'
    if (this.floating()) {
      return `宽 ${Math.round(this.boxW)}vp · 高 ${Math.round(this.boxH)}vp · 拖动四边调整，松开自动保存`
    }
    return `高度 ${Math.round(this.boxH)}vp · 拖动上/下边调整（左右为全宽固定）`
  }
  @Builder edgeHandle(edge: string) {
    Stack() {
      if (edge === 'top' || edge === 'bottom') {
        Row().width(18).height(4).borderRadius(2)
          .backgroundColor(this.activeEdge === edge ? Color.White : ImeTheme.secondary)
      } else {
        Row().width(4).height(12).borderRadius(2)
          .backgroundColor(this.activeEdge === edge ? Color.White : ImeTheme.secondary)
      }
    }.width(edge === 'top' || edge === 'bottom' ? 36 : 18)
    .height(edge === 'top' || edge === 'bottom' ? 18 : 22)
    .alignContent(Alignment.Center)
    .backgroundColor(this.activeEdge === edge ? ImeTheme.accent : ImeTheme.key)
    .borderRadius(9)
    .border({ width: 1, color: this.activeEdge === edge ? ImeTheme.accent : ImeTheme.secondary })
    .opacity(this.voice() ? 0.4 : 1)
    .position({ x: this.handleX(edge), y: this.handleY(edge) })
    .accessibilityText(`拖动调整键盘${edge === 'top' ? '上边' : edge === 'bottom' ? '下边' : edge === 'left' ? '左边' : '右边'}`)
    .onTouch((e: TouchEvent) => this.edgeTouch(edge, e))
  }
  build() {
    Column({ space: 8 }) {
      Text('键盘大小与位置').fontSize('16vp').fontWeight(FontWeight.Medium).width('100%')
      Stack() {
        Column().width('100%').height('100%').backgroundColor(ImeTheme.panel).borderRadius(12)
        Column({ space: 2 }) {
          if (this.pvW() > 70 && this.pvH() > 36) {
            Text('键盘预览').fontSize('11vp').fontColor(ImeTheme.secondary)
            Text(this.floating() ? `${Math.round(this.boxW)} × ${Math.round(this.boxH)}vp`
              : `${Math.round(this.boxH)}vp 高`).fontSize('11vp').fontColor(ImeTheme.label)
          }
        }.width(Math.max(0, this.pvW())).height(Math.max(0, this.pvH()))
        .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
        .backgroundColor(ImeTheme.key)
        .border({ width: this.activeEdge !== '' ? 2.5 : 1.5,
          color: this.activeEdge !== '' ? ImeTheme.accent : ImeTheme.secondary })
        .borderRadius(8).position({ x: this.pvX(), y: this.pvY() })
        this.edgeHandle('top')
        this.edgeHandle('bottom')
        this.edgeHandle('left')
        this.edgeHandle('right')
      }.width('100%').layoutWeight(1)
      .onAreaChange((_old: Area, area: Area) => {
        this.stageW = Number(area.width)
        this.stageH = Number(area.height)
      })
      Text(this.label()).fontSize('12vp').fontColor(ImeTheme.secondary).width('100%')
      Row({ space: 10 }) {
        Button('恢复默认').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
          .onClick(() => this.reset())
        Button('完成').layoutWeight(1).onClick(() => { this.panel = '' })
      }.width('100%')
    }.width('100%').height('100%').padding(12)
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
struct ImeToolbarEditor {
  @Link panel: string
  @State draftSlots: string[] = []
  @State draftTools: string[] = []
  @State selected: string = ''
  @LocalStorageProp('toolbarActions') slots: string[] = []
  @LocalStorageProp('imeTools') tools: string[] = []

  aboutToAppear(): void {
    // 草稿深拷贝：取消必须能完全回退（Android updateDraft 只改本地 visible，
    // confirm() 才写 prefs 的 ime_toolbar_order/hidden）。
    // 含空串占位的 <4 槽位是合法编辑态（删槽后为空槽），原样带入草稿，
    // slotCell 对空 id 只渲染「＋」、不渲染「−」角标，与 HeaderBar 一致。
    this.draftSlots = (this.slots || []).filter((id: string) => id !== '').slice()
    this.draftTools = session.imeToolOrder()
    this.selected = this.draftSlots.length > 0 ? this.draftSlots[0] : ''
  }

  /** 取消：丢弃草稿直接关闭，不触碰任何持久化（等价 Android onClose）。 */
  private cancel(): void { this.panel = '' }

  /** 确认：一次落盘（槽位 + 工具页顺序/可见性），然后回工具页。 */
  private confirm(): void {
    session.confirmToolbarEditor(this.draftSlots.slice(), this.draftTools.slice())
    this.panel = '工具'
  }

  /** 恢复默认（安卓无此按钮，鸿蒙此前「复位」即时清库与之冲突，故并入草稿语义）：
   *  只改草稿为默认四槽 + 默认工具顺序，仍需点「确认」才落盘。 */
  private resetDraft(): void {
    // 只改草稿（含默认四槽的 Harmony 默认值，与 IME_TOOLBAR_DEFAULT 一致）；
    // 不在此处调 session.resetImeTools——那会立刻落盘，与取消语义冲突。
    this.draftSlots = ['polish', 'translation', 'computer', 'settings']
    this.draftTools = IME_TOOLS.map((spec: ImeToolSpec) => spec.id)
    this.selected = this.draftSlots[0]
  }

  private toolVisible(id: string): boolean {
    return this.draftTools.includes(id)
  }

  private slotVisible(id: string): boolean {
    return this.draftSlots.includes(id)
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
    this.draftSlots = this.draftSlots.filter((item: string) => item !== id)
    if (this.selected === id) {
      this.selected = this.draftSlots.length > 0 ? this.draftSlots[0] : ''
    }
  }

  private toggleCatalogue(id: string): void {
    // Android tile()：已添加点按移除；未添加且未满则按添加顺序追加；满 4 时
    // 仅提示「工具栏已满，请先移除一项」而不改状态。
    if (this.slotVisible(id)) {
      this.selected = id
      this.removeSlot(id)
      return
    }
    if (this.draftSlots.length >= 4) {
      session.setKeyboardNotice('工具栏已满，请先移除一项')
      return
    }
    this.selected = id
    this.draftSlots = this.draftSlots.concat([id])
  }

  private toggleToolPage(id: string): void {
    // Slot-only actions (symbols/numbers/language/settings/handwriting) are
    // not tool-page tiles: never let their page-switch write draftTools.
    if (this.slotOnly(id)) return
    const index: number = this.draftTools.indexOf(id)
    if (index >= 0) {
      // 定制工具栏自身永远不能被藏（与 session.toggleImeTool 同一护栏）。
      if (id === 'customize' || this.draftTools.length <= 1) return
      this.draftTools = this.draftTools.filter((item: string) => item !== id)
    } else {
      this.draftTools = this.draftTools.concat([id])
    }
  }

  private moveToolPage(id: string, delta: number): void {
    if (this.slotOnly(id)) return
    const tools: string[] = this.draftTools.slice()
    const from: number = tools.indexOf(id)
    const to: number = from + delta
    if (from < 0 || to < 0 || to >= tools.length) return
    const value: string = tools[from]
    tools[from] = tools[to]
    tools[to] = value
    this.draftTools = tools
  }

  @Builder slotCell(id: string) {
    Stack({ alignContent: Alignment.TopEnd }) {
      ImeToolIcon({ glyph: id, iconSize: 20, accent: this.selected === id })
      if (id) {
        Text('−').fontSize('11vp').fontColor(Color.White).width(16).height(16)
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.secondary).borderRadius(8)
          .accessibilityText('移除' + imeToolLabel(id))
          .onClick(() => this.removeSlot(id))
      }
    }.layoutWeight(1).height(44)
    .backgroundColor(this.selected === id ? ImeTheme.selected : ImeTheme.key)
    .borderRadius(12)
    .accessibilityText(id ? `${imeToolLabel(id)}，点按选择排序` : '空槽，添加工具')
    .onClick(() => { this.selected = id })
  }

  build() {
    Column({ space: 6 }) {
      // Android top bar: 取消 left / 确认 right(accent)，54dp 带内垂直居中。
      Row() {
        Text('取消').fontSize('14vp').fontColor(ImeTheme.label).width(56).height(36)
          .textAlign(TextAlign.Center).accessibilityText('取消')
          .onClick(() => this.cancel())
        Blank()
        Text('恢复默认').fontSize('12vp').fontColor(ImeTheme.secondary).width(64).height(36)
          .textAlign(TextAlign.Center).accessibilityText('恢复默认（需再点确认）')
          .onClick(() => this.resetDraft())
        Blank()
        Text('确认').fontSize('14vp').fontColor(ImeTheme.accent).width(56).height(36)
          .textAlign(TextAlign.Center).accessibilityText('确认')
          .onClick(() => this.confirm())
      }.width('100%').height(40)

      // 已固定槽位预览（MAX_VISIBLE=4）：已钉 pill +「−」角标，空槽补「＋」凑满 4。
      Row({ space: 8 }) {
        ForEach(this.draftSlots, (id: string) => {
          this.slotCell(id)
        }, (id: string) => `slot-${id}`)
        ForEach([0, 1, 2, 3], (index: number) => {
          if (index >= this.draftSlots.length) {
            Text('＋').fontSize('18vp').fontColor(ImeTheme.secondary).layoutWeight(1).height(44)
              .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(12)
              .accessibilityText('空槽，添加工具')
          }
        }, (index: number) => `empty-${index}`)
      }.width('100%')

      Text(`已添加 ${this.draftSlots.length}/4 · 按添加顺序排列，点 − 移除`)
        .fontSize('11vp').fontColor(ImeTheme.secondary).width('100%')

      // 备选工具目录：4 列网格。同一行里 ✓ 表示已钉在工具栏槽位，点按加/移；
      // 行尾 ↑↓ + 工具页开关管理工具页的顺序与可见性（都在草稿里，确认才落盘）。
      List({ space: 4 }) {
        ForEach(this.catalogue(), (spec: ImeToolSpec) => {
          ListItem() {
            Row({ space: 4 }) {
              Stack() {
                ImeToolIcon({ glyph: spec.id, iconSize: 18 })
                if (this.slotVisible(spec.id)) {
                  Text('✓').fontSize('11vp').fontColor(ImeTheme.accent)
                }
              }.width(36).height(36).backgroundColor(this.slotVisible(spec.id) ? ImeTheme.selected : ImeTheme.key)
              .borderRadius(18)
              Text(spec.label).fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(1)
              if (!this.slotOnly(spec.id)) {
                Text('↑').fontSize('13vp').fontColor(ImeTheme.secondary).width(22).height(28).textAlign(TextAlign.Center)
                  .accessibilityText('上移' + spec.label).onClick(() => this.moveToolPage(spec.id, -1))
                Text('↓').fontSize('13vp').fontColor(ImeTheme.secondary).width(22).height(28).textAlign(TextAlign.Center)
                  .accessibilityText('下移' + spec.label).onClick(() => this.moveToolPage(spec.id, 1))
                Text(this.toolVisible(spec.id) ? '✓' : '+').fontSize('13vp')
                  .fontColor(this.toolVisible(spec.id) ? ImeTheme.accent : ImeTheme.secondary)
                  .width(24).height(28).textAlign(TextAlign.Center)
                  .accessibilityText(this.toolVisible(spec.id) ? spec.label + '，在工具页，点按隐藏' : spec.label + '，点按加入工具页')
                  .onClick(() => this.toggleToolPage(spec.id))
              } else {
                // Slot-only action: no tool-page position to manage.
                Text('槽位').fontSize('10vp').fontColor(ImeTheme.secondary).width(68).height(28).textAlign(TextAlign.Center)
              }
            }.width('100%').height(38).padding({ left: 4, right: 4 })
            .backgroundColor(this.slotVisible(spec.id) ? ImeTheme.selected : ImeTheme.key)
            .borderRadius(10)
            .opacity(this.slotVisible(spec.id) || this.draftSlots.length < 4 ? 1 : 0.45)
            .accessibilityText(spec.label + (this.slotVisible(spec.id) ? '，已添加，点按移除' : '，点按添加'))
            .onClick(() => this.toggleCatalogue(spec.id))
          }
        }, (spec: ImeToolSpec) => spec.id)
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    }.width('100%').height('100%').padding({ left: 4, right: 4, top: 2, bottom: 2 })
  }
}

@Component
export struct ImeFunctionPanels {
  @Link panel: string
  @Link keyboard: string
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

  private tools(): string[] {
    // InputSession keeps 定制工具栏 present and filters unknown ids, so the
    // expanded page can never lose its only route to the toolbar editor.
    return session.imeToolOrder()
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
    .onClick(() => this.select(id))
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
      else if (this.panel === '键盘大小') { ImeKeyboardResizePanel({ panel: $panel }) }
      else if (this.panel === '输入到电脑') { RemoteComputerPanel({ panel: $panel }) }
      else if (this.panel === '拍照输入') { PhotoInputPanel({ panel: $panel }) }
      else if (this.panel === '定制工具栏') { ImeToolbarEditor({ panel: $panel }) }
      else { ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h }) }
    }.width('100%').height('100%')
  }
}

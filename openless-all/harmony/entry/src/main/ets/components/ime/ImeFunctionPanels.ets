import { Api } from '../../data/Api'
import { StylePack } from '../../data/Types'
import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { panelLayout, MAX_BOTTOM_OFFSET_VP, raisedExtensionHeight } from '../../inputmethod/PanelLayout'
import { DEFAULT_HEIGHT, HEADER_HEIGHT, KEYBOARD_CHROME, PILL_RAISE_VP, ROW_GAP, KEY_GAP, RAISED_ASSISTANT_HEIGHT, RAISED_COMPUTER_HEIGHT } from '../../inputmethod/KeyboardMetrics'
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

/** 悬浮/固定手柄拖动的轻量节流间隔 (ms)：Move 最多约 60Hz 更新预览或
 *  平移，Up 时再按最终坐标补一次；避免高刷屏每帧重建/系统调用。 */
const RESIZE_MOVE_THROTTLE_MS: number = 16;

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
  @LocalStorageProp('keyboardPanelActualHeight') windowHeight: number = 148
  @LocalStorageProp('voicePhase') @Watch('onPhaseChange') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('voiceLevel') @Watch('onLevelChange') level: number = 0
  // jvoiceh: 横向电平条的近窗采样（最新在前），由 voiceLevel 回调推进；
  // 不用定时器、不进存储，录音结束随 cancel 自动清零。
  @State private levelBars: number[] = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0]
  private onPhaseChange(): void {
    // 新一轮录音/结束时清电平条历史，避免上一段采样尾巴闪现。
    if (this.phase === 'starting' || this.phase === 'idle') {
      this.levelBars = [0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0, 0];
    }
  }
  private onLevelChange(): void {
    const v: number = this.level01();
    const next: number[] = [v].concat(this.levelBars.slice(0, 15));
    this.levelBars = next;
  }
  @LocalStorageProp('status') status: string = ''
  // Intent chosen by a mode chip while idle; applied when that take stops.
  // (InputSession.stopVoice carries polish/translate intents; RAW is ''.)
  @State private pendingIntent: string = ''
  // HM-S4: 录音中上滑选择（润色 / 取消 / 翻译 / 保持，Android
  // ImeVoiceTargetRow 同序同色）。upSwipe = 已上滑进入选择；
  // swipeChoice = 当前命中项（''|polish|cancel|translate|hold）。
  // 保持 = Android Target.HOLD：松手锁定后仍在录音，下次点按结束。
  @State private upSwipe: boolean = false
  @State private swipeChoice: string = ''
  // 本页同步的滑选目标（InputMethodPanel 根触摸发布 voiceSlideTarget）。
  @LocalStorageProp('voiceSlideTarget') slideTarget: string = ''
  @LocalStorageProp('voiceLockedHold') locked: boolean = false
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
    if (!this.compact) return 72;
    const slots = this.windowHeight < 108 ? 34 : 64;
    return Math.max(44, Math.min(72, this.windowHeight - slots));
  }
  // jvoiceh: 三圆环已由横向电平条取代（见 voiceLevelBar），不再保留 ringSize/ring2Size。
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
  // HM-V2: 滑动结束后系统仍可能补发一次 onClick；用独立标记吞掉这次补发，
  // 避免取消/润色/翻译刚执行完又被 micTap 二次触发（取消后立刻重新开录）。
  private suppressTap: boolean = false
  private resetSwipe(): void {
    this.swipeMoved = false; this.swipePointer = -1
    this.upSwipe = false; this.swipeChoice = ''
  }
  private choiceLabel(): string {
    const c: string = this.liveChoice() || this.swipeChoice;
    return c === 'polish' ? '润色' : c === 'translate' ? '翻译' : c === 'hold' ? '保持' : '取消'
  }
  // Android ImeVoiceTargetRow 同序四目标及其标注色（选中填充色）。
  private targetIds(): string[] { return ['polish', 'cancel', 'translate', 'hold'] }
  private targetLabels(): string[] { return ['润色', '取消', '翻译', '保持'] }
  private targetColor(id: string, selected: boolean): ResourceColor {
    if (!selected) return ImeTheme.key
    return id === 'polish' ? '#7E7A90' : id === 'cancel' ? '#997071' : id === 'translate' ? '#688691' : '#608C6A'
  }
  private liveChoice(): string {
    return this.slideTarget || this.swipeChoice
  }
  /** HM-S4/安卓四目标：录音中上滑进入四选，手指落在哪一格哪一格亮起
   * （可见矩形命中，间隙不算），松手执行该格；保持只锁定录音不结束。 */
  private applyChoice(choice: string): void {
    if (choice === 'cancel') session.cancelVoice()
    else if (choice === 'translate') this.translateFinish()
    else if (choice === 'hold') session.applyVoiceSlideTarget('hold')
    else this.polishFinish()
  }
  /** 四格实测矩形发布给根触摸（[x,y,w,h] 窗口 vp，与 TouchObject.windowX/Y
   *  同系；onAreaChange 的 globalPosition 即该坐标系）。 */
  private publishTargetRects(rects: number[][]): void {
    imeStorage.setOrCreate('voiceTargetRects', rects)
  }
  private targetIndexAt(x: number, y: number): number {
    const rects: number[][] = imeStorage.get<number[][]>('voiceTargetRects') || []
    for (let i = 0; i < rects.length && i < 4; i++) {
      const r: number[] = rects[i]
      if (!r || r.length < 4) continue
      if (x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]) return i
    }
    return -1
  }
  /** Android ImeVoiceSlide/panel parity: mic disc swipe resolves by
   *  visible target rectangles (window vp). On release, a rectangle hit
   *  wins (保持 locks); a plain upward flick that missed every rectangle
   *  keeps the plain direction gestures (up=RAW, left=润色， right=翻译，
   *  down=cancel). */
  private micSwipe(e: TouchEvent): void {
    if (e.type === TouchType.Cancel || e.touches.length > 1) {
      this.suppressTap = true; this.resetSwipe(); session.setVoiceSlideTarget(''); return;
    }
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.swipePointer)
    if (!point) return
    if (e.type === TouchType.Down) {
      this.swipeMoved = false; this.suppressTap = false; this.swipePointer = point.id
      this.upSwipe = false; this.swipeChoice = ''
      this.swipeDownX = point.windowX; this.swipeDownY = point.windowY; return
    }
    const dx = point.windowX - this.swipeDownX
    const dy = point.windowY - this.swipeDownY
    const above = dy <= -24 && Math.abs(dy) >= Math.abs(dx) * 0.45
    if (e.type === TouchType.Move) {
      if (Math.abs(dx) > 28 || Math.abs(dy) > 28) { this.swipeMoved = true; this.suppressTap = true }
      if (this.recording() && (this.upSwipe || above)) {
        this.upSwipe = true
        this.suppressTap = true
        // Rect hit wins; no hit yet keeps highlight on the last cell while
        // the finger travels toward the row (gutter = no selection yet).
        const idx: number = this.targetIndexAt(point.windowX, point.windowY)
        if (idx >= 0) {
          this.swipeChoice = this.targetIds()[idx]
          session.setVoiceSlideTarget(this.swipeChoice)
        }
      }
      return
    }
    if (e.type === TouchType.Up) {
      const wasUp: boolean = this.upSwipe
      const horizontal: number = Math.abs(dx)
      const vertical: number = Math.abs(dy)
      const finalMoved: boolean = this.swipeMoved || horizontal > 28 || vertical > 28
      const upGesture: boolean = this.recording() && (wasUp || above)
      if (finalMoved || upGesture) this.suppressTap = true
      // 松手点重算矩形命中（无 Move 的快速上滑也能命中），高亮与执行一致。
      const hitIdx: number = this.targetIndexAt(point.windowX, point.windowY)
      const hit: string = hitIdx >= 0 ? this.targetIds()[hitIdx] : ''
      const activeChoice: string = this.swipeChoice
      this.resetSwipe()
      session.setVoiceSlideTarget('')
      if (hit) { this.applyChoice(hit); return }
      if (upGesture && activeChoice) { this.applyChoice(activeChoice); return }
      if (!finalMoved) return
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
  private leaveVoicePrePanel(): void {
    if (this.compact) { panelLayout.select('standard'); return; }
    const pre: string = imeStorage.get<string>('voicePrePanel') || '';
    this.panel = (pre === '数字' || pre === '符号') ? pre : '';
    imeStorage.setOrCreate('voicePrePanel', '');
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
  private leaveToKeyboard(): void { this.leaveVoicePrePanel(); }
  /** Android Mochi V2 side slots: fixed touch-target cells flanking the
   * mic so the pressed disc never shifts when level/phase updates. */
  /** Left slot: processing spinner, else the recording level arc (a real
   * Progress ring, determinate from voiceLevel), else empty. */
  @Builder leftSlot() {
    Column() {
      if (this.processing()) {
        LoadingProgress().width(24).height(24).color(ImeTheme.label)
          .accessibilityText('正在识别')
      } // jvoiceh: 左槽不再画电平圆环，横向电平条统一在 voiceLevelBar 显示。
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
  /** HM-S4/安卓 ImeVoiceTargetRow：上滑四选（润色 · 取消 · 翻译 ·
   *  保持，同序同色）——放在麦克风上方，手指自麦克风/空格上滑即可到达；
   *  只有可见格矩形算命中（间隙不算）。根触摸与本页 onTouch 共用同一组
   *  实测矩形（onAreaChange 发布 voiceTargetRects），高亮由 liveChoice()
   *  统一驱动；该行 HitTestMode.None 不单独拦截触摸。 */
  @Builder voiceChoiceRow() {
    Row({ space: 6 }) {
      ForEach(['polish', 'cancel', 'translate', 'hold'], (id: string, index: number) => {
        Text(this.targetLabels()[index]).fontSize('14vp')
          .fontColor(this.liveSelected(id) ? Color.White : ImeTheme.label)
          .fontWeight(this.liveSelected(id) ? FontWeight.Medium : FontWeight.Normal)
          .textAlign(TextAlign.Center)
          .layoutWeight(1).height(34).borderRadius(17)
          .backgroundColor(this.targetColor(id, this.liveSelected(id)))
          .border({ width: this.liveSelected(id) ? 2 : 1, color: this.liveSelected(id) ? Color.White : ImeTheme.separator })
          .accessibilityText(this.targetLabels()[index])
          .onAreaChange((_old: Area, area: Area) => this.measureTargetCell(index, area))
      }, (id: string) => 'voice-target-' + id)
    }.width('100%').height(34).padding({ left: 6, right: 6 }).justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
      .hitTestBehavior(HitTestMode.None)
  }
  private liveSelected(id: string): boolean {
    return this.liveChoice() === id
  }
  @State private voiceRects: number[][] = []
  private measureTargetCell(index: number, area: Area): void {
    const rect: number[] = [Number(area.globalPosition.x), Number(area.globalPosition.y), Number(area.width), Number(area.height)];
    const prev: number[] = this.voiceRects.length === 4 ? this.voiceRects[index] : [];
    // [hfix] 量化去重：onAreaChange 在 sub-vp 抖动下反复以近似值回调，
    // 旧实现每次都新建数组并 publishTargetRects 写 storage（触发观察者
    // 重排→新 area 循环 + 根触摸读取旧矩形抖动）。四分量变化 <0.5vp
    // 直接跳过；真实位移/尺寸变化必超过阈值。
    if (prev.length === 4 && rect.every((v: number, i: number): boolean => Math.abs(v - prev[i]) < 0.5)) return;
    const next: number[][] = this.voiceRects.length === 4 ? this.voiceRects.slice() : [[], [], [], []];
    next[index] = rect;
    this.voiceRects = next;
    this.publishTargetRects(next);
  }
  /** jvoiceh: 横向电平条取代三圆环（Android LevelView 同口径：16 采样
   * 中心对称竖条，最新值居中向两侧衰减）。数据来自 VoiceClient 的
   * RMS level 回调（voiceLevel），无电平（系统听写/不支持）时全零、
   * 条仍占位，不回退圆环。放在四格行之下、麦克风行之上，不拦截触摸。 */
  @Builder voiceLevelBar() {
    Row({ space: 3 }) {
      ForEach(this.levelBars, (v: number, index: number) => {
        Column().width(4).height(4 + 18 * Math.max(0, Math.min(1, v)))
          .borderRadius(2)
          .backgroundColor(index % 2 === 0 ? VOICE_RECORD_GREEN : '#4ADE80')
          .opacity(0.35 + 0.65 * Math.max(0, Math.min(1, v)))
      }, (v: number, index: number) => 'voice-level-' + index + '-' + v)
    }.width('100%').height(24).justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
      .accessibilityText('麦克风音量 ' + Math.round(this.level01() * 100))
      .hitTestBehavior(HitTestMode.None)
  }
  /** HM-V2: 录音状态条（下置，不占用上方三选的可达区域）。 */
  @Builder voiceStatusPill() {
    Row({ space: 6 }) {
      Text('●').fontSize('10vp').fontColor(Color.White)
      Text(this.locked ? '保持录音中 · 点麦克风结束'
        : (this.upSwipe || this.liveChoice() ? ('松手确认：' + this.choiceLabel())
        : (this.phase === 'starting' ? '正在准备麦克风…' : '正在录音')))
        .fontSize('12vp').fontColor(Color.White).fontWeight(FontWeight.Medium).maxLines(1)
    }.height(24).padding({ left: 12, right: 12 }).borderRadius(12)
      .backgroundColor(VOICE_RECORD_GREEN)
      .accessibilityText(this.locked ? '保持录音中' : (this.liveChoice() ? ('松手确认：' + this.choiceLabel()) : '正在录音'))
      .hitTestBehavior(HitTestMode.None)
  }
  build() {
    // Transparent surface (Android Mochi V2): one centred row: level/processing
    // slot · ≤72vp mic disc · ✕ slot. HM-V2: the up-swipe three-way chooser
    // (取消 / 润色 / 翻译) sits ABOVE the mic row (the natural upward-swipe
    // reach zone), status pill below it; review/preview text stays below.
    Column({ space: 6 }) {
      if (this.recording()) {
        this.voiceChoiceRow()
        this.voiceLevelBar()
        if (this.transcript) {
          // jvoiceh: 实时 partial 未确认预览（面板内，非宿主预编辑）。
          // API 23 无预览所有权回读（HarmonySpeechPreedit 原注释），故只
          // 在面板显示、不调用 setPreviewTextSync；松手确认才由
          // confirmVoice 一次上屏，取消/收键盘经 cancelVoice 清 voiceText 不留字。
          Text(this.transcript).fontSize('12vp').fontColor(ImeTheme.secondary)
            .textAlign(TextAlign.Center).maxLines(1).width('100%')
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .accessibilityText('未确认预览：' + this.transcript)
        }
      }
      Row({ space: 12 }) {
        this.leftSlot()
        Stack({ alignContent: Alignment.Center }) {
        // jvoiceh: 录音圈环已删除，改上方横向电平条；麦克风圆点本身是控制按钮，保留。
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
          .onClick(() => {
            if (this.suppressTap) { this.suppressTap = false; return }
            if (!this.swipeMoved) this.micTap()
          })
          .onTouch((e: TouchEvent) => this.micSwipe(e))
        }.width(this.micSize()).height(this.micSize())
        this.rightSlot()
      }.alignItems(VerticalAlign.Center).justifyContent(FlexAlign.Center)
      if (this.recording() && (this.phase === 'starting' || this.locked || this.upSwipe || this.liveChoice()) &&
        (!this.compact || this.windowHeight >= 108)) {
        // jvoiceh: 去掉常驻"正在录音·上滑选择"提示；仅准备/保持/悬停选择时显示状态条。
        this.voiceStatusPill()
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
  @Prop @Watch('refreshPolishSelection') polish: boolean = false
  @State private polishStyleLabel: string = ''
  @State private polishStyleId: string = ''
  @State private polishPacks: StylePack[] = []
  private styleReadEpoch: number = 0
  private polishStyleVersion: number = 0
  private polishPreviewVersion: number = -1
  // 小艺参考图：翻译输入框空态先显示「点击开始翻译」，点按进入输入态后显示
  // 「输入要翻译的内容」；纯本地视觉状态，不改动输入会话。
  @State private inputting: boolean = false
  private polishPackLabel(pack: StylePack): string {
    return pack.id === 'builtin.raw' ? '原文' : pack.name
  }

  aboutToAppear(): void { this.refreshPolishSelection() }

  private refreshPolishSelection(): void {
    if (this.polish) void this.loadPolishSelection()
  }

  private async loadPolishSelection(): Promise<void> {
    const epoch: number = ++this.styleReadEpoch
    try {
      const snapshot = await Api.settings()
      const packs = await Api.stylePacks()
      if (epoch !== this.styleReadEpoch) return
      this.polishPacks = packs
      this.polishStyleId = snapshot.preferences.activeStylePackId || ''
      const selected = packs.find((pack: StylePack) => pack.id === this.polishStyleId)
      this.polishStyleLabel = selected ? this.polishPackLabel(selected) :
        (this.polishStyleId ? '当前风格' : '原文')
    } catch (_) {
      if (epoch === this.styleReadEpoch) this.polishStyleLabel = '读取风格失败'
    }
  }
  private langCodes: string[] = ['zh', 'en', 'ja', 'ko']
  @LocalStorageProp('actorStudio') studio: LiveStudio = { raw: '', source: 'zh', target: 'en', preview: '', status: '', ink: [] }
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('fullAccess') access: boolean = false
  @LocalStorageProp('actorPro') config: string = '{}'
  aboutToDisappear(): void {
    this.styleReadEpoch++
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
  private shortLang(code: string): string {
    return code === 'en' ? '英' : code === 'ja' ? '日' : code === 'ko' ? '韩' : '中'
  }
  /** 小艺参考图 photo_3：左上语言切换胶囊显示「中 ⇌ 英」（源 ⇌ 目标）。 */
  private langPairLabel(): string {
    return this.shortLang(this.studio.source || 'zh') + ' ⇌ ' + this.shortLang(this.studio.target || 'en')
  }
  private selectorLabel(): string {
    // HM-P1-G: 翻译语言选择器直接显示语言名（英语/日语/韩语/中文），去掉「译为」二字。
    // 小艺参考图：翻译态胶囊改为语言对缩写（中 ⇌ 英），润色态仍显示风格名。
    return this.polish ? (this.polishStyleLabel || '读取风格中') : this.langPairLabel()
  }
  /** 翻译输入框占位/正文：有预览/草稿/状态时显示其文本，空态显示小艺参考
   *  图的「点击开始翻译」（未点按）/「输入要翻译的内容」（点按后）。 */
  private boxText(): string {
    const text: string = this.displayText()
    if (text !== '') return text
    return this.inputting ? '输入要翻译的内容' : '点击开始翻译'
  }
  private boxPlaceholder(): boolean {
    return this.displayText() === ''
  }
  private translationBoxTap(): void {
    if (!this.engineReady()) return
    // 小艺 photo_3 → photo_5：点按只进入输入态（占位从「点击开始翻译」切到
    // 「输入要翻译的内容」）；真正发起翻译由上屏箭头触发。
    this.inputting = true
  }
  /** 右侧发送箭头：有译文预览则上屏；否则对当前选区/草稿发起翻译。 */
  private translationArrowAction(): void {
    if (!this.engineReady()) { this.enableFeature(); return }
    if (this.studio.preview) { session.actorTranslationCommit(); return }
    this.inputting = true
    session.actorTranslationSource()
  }
  /** HM-R3: 幻影文案过滤——取消语义的残留 status 永不显示（无输入未操作
   * 时绝不莫名出现「已取消，原文保留」）；其余真实状态原样透出。 */
  private displayText(): string {
    const text: string = this.polish ? (this.studio.aiPreview || this.studio.raw || this.studio.aiStatus || '')
      : (this.studio.preview || this.studio.raw || this.studio.status || '')
    if (text.indexOf('已取消') >= 0) return this.studio.raw || ''
    return text
  }
  private async selectPolishPack(pack: StylePack): Promise<void> {
    // 风格切换立即使当前生成失效，旧结果不得继续显示或提交。
    ++this.styleReadEpoch
    ++this.polishStyleVersion
    this.polishPreviewVersion = -1
    if (this.studio.aiBusy) session.actorAiCancel()
    this.studio = Object.assign({}, this.studio, { aiPreview: '', aiStatus: '', aiBusy: false }) as LiveStudio
    const epoch: number = this.styleReadEpoch
    try {
      const snapshot = await Api.activateStylePack(pack.id)
      if (epoch !== this.styleReadEpoch) return
      this.polishStyleId = snapshot.preferences.activeStylePackId || ''
      this.polishStyleLabel = this.polishPackLabel(pack)
    } catch (_) {
      if (epoch === this.styleReadEpoch) void this.loadPolishSelection()
    }
  }
  private selectLanguage(code: string): void {
    session.setTranslationLanguage(code)
  }
  @Builder closeButton() {
    // 小艺参考图 photo_3：右上角浅底圆形 ✕ 关闭。
    Text('✕').fontSize('16vp').fontColor(ImeTheme.label).width(34).height(34)
      .textAlign(TextAlign.Center).borderRadius(17).backgroundColor(ImeTheme.key)
      .accessibilityText('关闭并收起')
      .onClick(() => { this.panel = '' })
  }
  /** HM-S4: 翻译目标语言 / 润色风格选择改用鸿蒙原生 bindMenu——系统
   *  浮层自动位于最顶层（绝不被下方工具栏遮挡）、自动与触发按钮对齐、
   *  原生白底无灰底；选中项由 MenuItem.selected 标记。 */
  @Builder selectorMenu() {
    Menu() {
      if (this.polish) {
        ForEach(this.polishPacks, (pack: StylePack) => {
          MenuItem({ content: this.polishPackLabel(pack) })
            .selected(pack.id === this.polishStyleId)
            .onChange((selected: boolean) => { if (selected) void this.selectPolishPack(pack) })
        }, (pack: StylePack) => 'polish-' + pack.id)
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
    if (this.polish) {
      Text(this.selectorLabel() + ' ▾').fontSize('12vp').fontColor(ImeTheme.label)
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('润色风格选择器')
        .bindMenu(this.selectorMenu())
    } else {
      // 小艺参考图 photo_3：左上语言切换胶囊「中 ⇌ 英 ▾」（点按选目标语言）。
      Text(this.selectorLabel() + ' ▾').fontSize('13vp').fontColor(ImeTheme.label)
        .padding({ left: 12, right: 12, top: 7, bottom: 7 })
        .backgroundColor(ImeTheme.key).borderRadius(18)
        .accessibilityText('翻译语言切换：' + this.langLabel(this.studio.source || 'zh') + '到' + this.langLabel(this.studio.target || 'en'))
        .bindMenu(this.selectorMenu())
    }
  }
  /** 小艺参考图：翻译条第二行白底圆角输入框（占位「点击开始翻译/输入要
   *  翻译的内容」+ 右侧发送箭头）；固定 44vp 槽高，展开工具面板时随
   *  raisedPanel 常驻本卡片，不增减高度、不重排，避免上下抖动。 */
  @Builder translationInputBox() {
    Row({ space: 6 }) {
      if (!this.engineReady()) {
        Text(!this.access ? '未开启完全访问' : '功能未开启').fontSize('12vp').fontColor(ImeTheme.secondary)
          .layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        Button(this.live ? '启用' : '启用增强模式').height(28).fontSize('11vp')
          .onClick(() => this.enableFeature())
        Button('设置').height(28).fontSize('11vp').backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
          .onClick(() => session.settings())
      } else {
        Text(this.boxText()).fontSize('14vp')
          .fontColor(this.boxPlaceholder() ? (this.inputting ? ImeTheme.secondary : ImeTheme.accent) : ImeTheme.label)
          .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis }).layoutWeight(1)
          .accessibilityText('翻译输入框')
          .onClick(() => this.translationBoxTap())
        Stack({ alignContent: Alignment.Center }) {
          ImeToolIcon({ glyph: 'send', iconSize: 22, accent: true })
        }.width(36).height(36)
          .accessibilityText(this.sendHelpText())
          .onClick(() => this.translationArrowAction())
      }
    }
    .width('100%').height(44).padding({ left: 14, right: 6 })
    .alignItems(VerticalAlign.Center)
    .backgroundColor(ImeTheme.elevated).borderRadius(16)
  }
  /** HM-R3 润色预览的发送箭头（白字实心按钮）；翻译条改用 translationInputBox
   *  内嵌的 accent 描边箭头。润色有预览时发送替换/插入，每步沿用既有链路。 */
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
    return this.studio.preview ? '把译文上屏' : '开始翻译'
  }
  private sendAction(): void {
    if (this.polish) {
      if (this.studio.aiBusy) return
      if (this.studio.aiPreview) {
        if (this.polishPreviewVersion !== this.polishStyleVersion) return
        session.actorAiApply(!!this.studio.aiSelection)
        this.panel = ''
      } else {
        this.polishPreviewVersion = this.polishStyleVersion
        session.actorAiGenerate('polish')
      }
      return
    }
    if (!this.studio.preview) return
    session.actorTranslationCommit()
  }
  build() {
    // HM-V2: 卡片固定高度（与 raised 占位同源）+ 两行固定槽高，任何预览/
    // 状态文案刷新都不会改变卡片自身高度或引起内部重排跳动。
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.topSelector()
        Blank()
        this.closeButton()
      }.width('100%').height(36).alignItems(VerticalAlign.Center)
      // 固定 44vp 内容槽：引擎未就绪/已就绪两态切换也不改变槽高。
      if (this.polish) {
        Row({ space: 8 }) {
          if (!this.engineReady()) {
            Text(!this.access ? '未开启完全访问' : '功能未开启').fontSize('12vp').fontColor(ImeTheme.secondary)
              .layoutWeight(1).maxLines(1)
            Button(this.live ? '启用' : '启用增强模式').height(34).fontSize('12vp')
              .onClick(() => this.enableFeature())
            Button('设置').height(34).fontSize('12vp').backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
              .onClick(() => session.settings())
          } else {
            Scroll() {
              Text(this.displayText()).fontSize('13vp').maxLines(3).width('100%')
            }.layoutWeight(1).height(44).scrollBar(BarState.Off)
              .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 4, bottom: 4 })
              .accessibilityText('润色预览')
            this.sendArrowButton()
          }
        }.width('100%').height(44).alignItems(VerticalAlign.Center)
      } else {
        // 小艺参考图：翻译条第二行固定为白底圆角输入框（44vp 槽高不变）；
        // 展开工具面板时 raisedPanel 常驻，同一槽位不增不减，故无上下抖动。
        this.translationInputBox()
      }
    }
    .width('100%').height(RAISED_ASSISTANT_HEIGHT).padding({ left: 10, right: 10, top: 6, bottom: 6 })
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
    // HM-V2: 固定卡片高度（与 raised 占位同源）+ 两行固定槽高，连接态/
    // 设备名刷新不改变卡片自身高度，不产生跳动。
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.topSelector()
        Blank()
        this.closeButton()
      }.width('100%').height(36).alignItems(VerticalAlign.Center)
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
      }.width('100%').height(44).alignItems(VerticalAlign.Center)
    }.width('100%').height(RAISED_COMPUTER_HEIGHT).padding({ left: 10, right: 10, top: 6, bottom: 6 })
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
          Button('复制').layoutWeight(0.8).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .enabled(this.selectedCount() > 0 && !this.busy).onClick(() => { void session.photoCopySelected() })
          Button('直接上屏').layoutWeight(1.2).enabled(this.selectedCount() > 0 && !this.busy)
            .onClick(() => session.photoCommit(false))
          Button('润色后上屏').layoutWeight(1.2)
            .enabled(this.selectedCount() > 0 && !this.busy)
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
 *  - 中间移动柄（原下边手柄改中线）：上下拖调键盘底部距离屏幕底边
 *    的距离 bottomOffset（固定形态窗口底部留白带抬高键盘，悬浮形态
 *    整窗平移），不再当作调高；柄位于预览框竖中线，距屏幕底边天然
 *    ≥ 键盘半高，避开系统导航条热区（原贴窗底时 bottomOffset=0
 *    会被三键导航条遮挡/抢触，见 middleBarY）；
 *  - 左/右边手柄：仅悬浮形态调宽（固定形态全宽窗口只作反馈），且
 *    手柄条本身向内偏移避开系统侧滑返回热区，触摸 Block + stopPropagation
 *    抢占消费，防止拖左右边时误触发系统返回；
 *  - 悬浮形态四边均可调宽高（上边调高保持底距、下边调距保持高，
 *    左边调宽保持右锚、右边调宽保持左锚）。
 *
 * 固定键盘：按下时冻结几何，ArkUI 实时预览，松手提交原生高度/距底。
 * 悬浮窗上下移动由 PanelLayout 合并原生请求；只有横向缩放单独画预览框。
 *
 * 坐标：TouchObject.displayX/displayY 已是 vp 的应用屏幕坐标系，切勿
 * 再除以 densityPixels（HM 复核修复，保留）。
 */
@Component
export struct ImeKeyboardResizeOverlay {
  @Link panel: string
  onPreview: (body: number, bottom: number, room: number) => void = () => {}
  private startBody: number = 0
  private reserved: boolean = false
  @LocalStorageProp('numberRowEnabled') digits: boolean = true
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State private boxW: number = 0
  @State private boxH: number = 0
  @State private boxBottom: number = 0
  @State private offX: number = 0.5
  @State private activeEdge: string = ''
  @State private dragging: boolean = false
  // HM-V2: 预览几何增量为四边统一口径——dragDx/dragDy = 预览框左上角相对
  // 原位的位移，dragW/dragH = 预览框宽/高变化量；四条手柄条直接挂在预览框
  // 四边上，任何一边拖动时预览框与手柄条严格同步跟手。
  @State private dragDx: number = 0
  @State private dragDy: number = 0
  @State private dragW: number = 0
  @State private dragH: number = 0
  @State private areaW: number = 0
  @State private areaH: number = 0
  // The host owns the only inset; cancellation restores the down snapshot.
  @LocalStorageLink('keyboardSideInset') sideInset: number = 0
  private startInset: number = 0
  /** 左右内缩上限（vp/侧）：屏幕宽的 1/4 与硬上限 120 取小，保证居中
   *  内容始终留有可操作宽度，也与 PanelLayout 单手 pad 口径同源。 */
  private maxSideInset(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    return Math.max(0, Math.min(120, Math.floor(screen[0] / 4)))
  }
  private dragEdge: string = ''
  private dragPointer: number = -1
  // 手势期间缓存屏幕几何，Move 不再逐帧调 display.getDefaultDisplaySync。
  private cachedScreenW: number = 0
  private cachedScreenH: number = 0
  private lastMoveAt: number = 0
  private lastTx: number = 0
  private lastTy: number = 0
  private movedSinceDown: boolean = false
  private startTx: number = 0
  private startTy: number = 0
  private startMidY: number = 0
  private startW: number = 0
  private startH: number = 0
  private startBottom: number = 0
  private startOffX: number = 0.5

  aboutToAppear(): void { this.initFromLayout() }
  private floating(): boolean { return this.layout === 'floating' }
  private voice(): boolean { return this.layout === 'voice' }
  /** 手势期间复用按下时缓存的屏幕尺寸，空闲时回退实时查询。 */
  private screenSize(): number[] {
    if (this.cachedScreenW > 0 && this.cachedScreenH > 0) return [this.cachedScreenW, this.cachedScreenH]
    return panelLayout.screenSizeVp()
  }
  /** HM-V2: 悬浮窗口宽度上限，与 PanelLayout.apply 的屏幕钳制同源。 */
  private floatingMaxWidth(): number {
    const screen: number[] = this.screenSize()
    return Math.max(240, Math.min(720, screen[0] - 16))
  }
  /** HM-V2: 悬浮键盘在给定宽度下实际可达到的最大高度。PanelLayout 按方键
   *  keyHeight=min(keyWidth, available) 计算行高，因此宽度不足时把
   *  float_height 调大也不会变高；预览与落盘必须按同一上限钳制。 */
  private floatingMaxHeightFor(widthVp: number): number {
    const screen: number[] = this.screenSize()
    const keyWidth: number = (widthVp - 12 - 9 * KEY_GAP) / 10
    const fittedMax: number = 4 * Math.max(12, keyWidth) + 3 * ROW_GAP + PILL_RAISE_VP + KEYBOARD_CHROME + 30
    const minPanel: number = KEYBOARD_CHROME + 3 * ROW_GAP + 4 * 12 + 30
    const panelCap: number = Math.max(minPanel, Math.floor(screen[1] * 0.65))
    const screenCap: number = Math.max(220, screen[1] - 12)
    return Math.max(220, Math.min(720, Math.min(screenCap, Math.min(panelCap, fittedMax))))
  }
  /** HM-V2: 悬浮形态下以 PanelLayout 实际发布的窗口几何为 N 基线（旧实现
   *  直接用 400×304，参照手机 360vp 宽时实际只有约 344/248，宽度起点大于
   *  屏幕导致左/右拖拽有大量死区且锚点错位）。 */
  private syncFloatingActual(): void {
    if (!this.floating()) return
    const screen: number[] = this.screenSize()
    const maxW: number = this.floatingMaxWidth()
    const kw: number = Number(imeStorage.get<number>('keyboardWidth') || 0)
    const storedW: number = kw > 0 ? kw + 12 : 0
    const fallbackW: number = Math.min(screen[0] * 0.9, panelLayout.floatingWidthVp())
    this.boxW = this.clamp(storedW > 0 ? storedW : fallbackW, 240, maxW)
    const ah: number = Number(imeStorage.get<number>('keyboardPanelActualHeight') || 0)
    const fallbackH: number = panelLayout.floatingHeightVp()
    this.boxH = this.clamp(ah > 0 ? ah : fallbackH, 220, this.floatingMaxHeightFor(this.boxW))
    this.boxBottom = panelLayout.panelBottomOffsetVp()
    const offset: number[] = panelLayout.floatingOffset()
    this.offX = offset[0]
  }
  private initFromLayout(): void {
    this.sideInset = this.clamp(Number(imeStorage.get<number>('keyboardSideInset') || 0), 0, this.maxSideInset())
    this.boxBottom = panelLayout.panelBottomOffsetVp()
    if (this.floating()) {
      this.syncFloatingActual()
      return
    }
    const screen: number[] = this.screenSize()
    this.boxW = screen[0]
    this.boxH = this.voice() ? 180 : Math.round(panelLayout.panelHeightVp())
    this.offX = 0
  }
  private clamp(value: number, min: number, max: number): number {
    return Number.isFinite(value) ? Math.max(min, Math.min(max, value)) : min
  }
  /** 固定形态高度上限：已解除 420 硬上限，按屏幕限制——上边线不得拖出
   *  画面顶部（预留顶部工具栏/状态区 ~96vp）并扣除按下时的距底距离，
   *  与 PanelLayout.maxFixedHeightVp 同口径。下限由数字行状态决定
   *  （moveEdge 内 minFixedHeight 口径），屏幕极矮时钳制区间退化为上限。 */
  private maxFixedHeight(): number {
    return panelLayout.maxFixedHeightVp(this.startBottom, this.screenSize()[1])
  }
  /** 距底上限：键盘底边抬升的同时上边线仍须留在画面内。 */
  private maxBottomOffset(heightVp: number): number {
    return panelLayout.maxFixedBottomVp(heightVp, this.screenSize()[1])
  }
  private persist(edge: string): void {
    if (this.floating()) {
      // HM-V2: 按可达到上限再钳一次并回写本地状态，落盘值与预览框严格一致，
      // 避免松手后原生窗口回弹/读数与真实键盘不符。
      const w: number = this.clamp(this.boxW, 240, this.floatingMaxWidth())
      const h: number = this.clamp(this.boxH, 220, this.floatingMaxHeightFor(w))
      const screen: number[] = this.screenSize()
      const maxB: number = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - h - 12))
      const b: number = this.clamp(this.boxBottom, 0, maxB)
      this.boxW = w; this.boxH = h; this.boxBottom = b
      panelLayout.setFloatingBounds(w, h, this.offX, b)
      return
    }
    if (edge === 'top' && this.boxH !== this.startH) {
      // DEFAULT_HEIGHT is a special value: with digits it adds a whole
      // extra band. Never cross that discontinuity in a custom resize.
      let h = Math.round(this.boxH)
      if (this.digits && h === DEFAULT_HEIGHT) h += this.boxH < this.startH ? -1 : 1
      panelLayout.setPanelHeight(h)
      this.boxH = h
    } else if (edge === 'bottom') {
      panelLayout.setPanelBottomOffset(this.boxBottom)
    }
  }
  private reset(): void {
    if (this.floating()) {
      panelLayout.resetFloatingScale()
      const screen: number[] = this.screenSize()
      const w: number = this.clamp(Math.min(screen[0] * 0.9, 400), 240, this.floatingMaxWidth())
      this.boxW = w
      this.boxH = Math.min(304, this.floatingMaxHeightFor(w))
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
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.dragPointer)
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      // HM-Fix: Up 不带坐标/手势被仲裁取消时旧实现直接 return，dragging/
      // dragEdge 永不复位——之后每个 Down 都被 "if (this.dragging) return"
      // 吞掉，四角从此完全失效。本手柄是当前拖动手柄时无条件收尾。
      if (!point && this.dragEdge !== edge) return
      if (this.dragEdge !== edge) return
      // Up may have the only displacement, or no coordinates at all.
      if (e.type === TouchType.Up && point) this.moveEdge(edge, point.displayX, point.displayY)
      else if (e.type === TouchType.Up && this.movedSinceDown) this.moveEdge(edge, this.lastTx, this.lastTy)
      if (e.type === TouchType.Cancel) {
        this.boxW = this.startW; this.boxH = this.startH; this.boxBottom = this.startBottom
        this.offX = this.startOffX; this.sideInset = this.startInset
        if (this.floating()) {
          panelLayout.setFloatingBounds(this.startW, this.startH, this.startOffX, this.startBottom)
        } else {
          panelLayout.setPanelHeight(this.startH)
          panelLayout.setPanelBottomOffset(this.startBottom)
        }
      }
      // jmove 浮窗中间柄：位移已由 moveEdge 逐帧喂 PanelLayout.drag 的独立
      // moveTo 泵（与工具栏整窗拖同一条已验证跟手链），松手只 endMove 落盘，
      // 不再 persist→setFloatingBounds 与泵互抢原生窗；Cancel 则先泵回
      // beginMove 快照（drag(0,0)）再落盘，内存值已在上方恢复为起点。
      this.dragEdge = ''; this.dragPointer = -1; this.activeEdge = ''; this.dragging = false
      this.dragDx = 0; this.dragDy = 0; this.dragW = 0; this.dragH = 0
      const vertical = edge === 'top' || edge === 'bottom' || edge === 'tl' || edge === 'tr' || edge === 'bl' || edge === 'br'
      if (this.floating() && edge === 'bottom') {
        if (e.type === TouchType.Cancel) panelLayout.drag(0, 0)
        panelLayout.endMove()
      } else if (e.type === TouchType.Up) this.persist(edge)
      if (vertical && !this.floating()) this.onPreview(-1, -1, 0)
      this.cachedScreenW = 0; this.cachedScreenH = 0
      this.movedSinceDown = false
      return
    }
    if (!point) return
    const tx: number = point.displayX
    const ty: number = point.displayY
    if (e.type === TouchType.Down) {
      if (this.dragging) return
      this.dragPointer = point.id
      // 手势期间缓存屏幕几何，Move 不逐帧调 display.getDefaultDisplaySync。
      const cached: number[] = panelLayout.screenSizeVp()
      this.cachedScreenW = cached[0]; this.cachedScreenH = cached[1]
      this.lastMoveAt = 0; this.movedSinceDown = false
      // 每次按下先把悬浮窗口几何同步到 PanelLayout 实际值，保证基准/锚点准确。
      if (this.floating()) this.syncFloatingActual()
      this.startBody = this.areaH
      if (!this.floating() && !this.voice()) {
        this.boxBottom = Math.min(this.boxBottom, this.maxBottomOffset(this.startBody + HEADER_HEIGHT + 8))
      }
      this.reserved = false
      if (!this.floating() && edge === 'top') {
        // Use the fitted height (including the default number-row bonus).
        this.boxH = this.areaH + HEADER_HEIGHT + 8
      }
      if (!this.floating() && edge === 'bottom') {
        // 底边拖起实时反馈：按下瞬间一次性预留整段抬升余量（窗口向上生
        // 长），随后每个 Move 只更新 previewBottom——抬升全程跟手，不再
        // 等首次上移才异步预留而被旧窗口裁剪、产生顿挫。
        const liftLimit = this.maxBottomOffset(this.startBody + HEADER_HEIGHT + 8)
        const room = Math.max(0, liftLimit - this.boxBottom)
        if (room > 0) {
          this.reserved = true
          this.onPreview(this.startBody, this.boxBottom, room)
        }
      }
      this.dragEdge = edge
      this.activeEdge = edge
      this.dragging = true
      this.dragDx = 0; this.dragDy = 0; this.dragW = 0; this.dragH = 0
      this.startTx = tx
      this.startTy = ty
      this.startW = this.boxW
      this.startH = this.boxH
      this.startBottom = this.boxBottom
      this.startOffX = this.offX
      this.startInset = this.sideInset
      this.startMidY = this.middleBarY()
      // jmove 浮窗中间柄拖位：beginMove 拍下 PanelLayout 当前 x/距底快照，
      // 后续 Move 只喂有效竖移给独立 moveTo 泵（见 moveEdge bottom 分支）。
      if (this.floating() && edge === 'bottom') panelLayout.beginMove()
      return
    }
    if (e.type === TouchType.Move && this.dragEdge === edge) {
      this.lastTx = tx; this.lastTy = ty; this.movedSinceDown = true
      // 预览几何直接跟随每个触摸事件；仅原生窗口更新由 PanelLayout 合并。
      this.lastMoveAt = Date.now()
      this.moveEdge(edge, tx, ty)
    }
  }
  private moveEdge(edge: string, tx: number, ty: number): void {
    const dx: number = tx - this.startTx
    const dy: number = ty - this.startTy
    if (!this.floating()) {
      if (edge === 'left' || edge === 'right') {
        this.sideInset = this.clamp(this.startInset + (edge === 'left' ? dx : -dx), 0, this.maxSideInset())
        return
      }
      const top = edge === 'top'
      const limit = top ? this.maxFixedHeight() : this.maxBottomOffset(this.startBody + HEADER_HEIGHT + 8)
      // 数字行开启时最小高度 240vp（数字行可用高阈值），保证已启用数字行
      // 永不消失；屏幕极矮时退化为上限，钳制区间不反转。
      const floor = top ? Math.min(this.digits ? 240 : 220, limit) : 0
      if (top) {
        this.boxH = this.clamp(Math.round(this.startH - dy), floor, limit)
        if (this.digits && this.boxH === DEFAULT_HEIGHT) {
          this.boxH += this.boxH < this.startH || this.boxH + 1 > limit ? -1 : 1
        }
        panelLayout.setPanelHeight(this.boxH)
      } else {
        this.boxBottom = this.clamp(Math.round(this.startBottom - dy), 0, limit)
        panelLayout.setPanelBottomOffset(this.boxBottom)
      }
      const room = !this.reserved && dy < 0 ? Math.max(0, limit - (top ? this.startH : this.startBottom)) : 0
      if (room > 0) this.reserved = true
      this.onPreview(this.startBody + (this.boxH - this.startH), this.boxBottom, room)
      return
    }
    // Floating: 四边均可调整宽高/距底；左/右改宽（对边锚定），上边改高
    // （保持底距并把窗口顶边滚进屏幕），下边调距底（保持高度、整窗平移）。
    const screen: number[] = this.screenSize()
    const maxW: number = this.floatingMaxWidth()
    const left0: number = this.startOffX * Math.max(0, screen[0] - this.startW)
    // HM-Fix 四角缩放：角柄同时调宽高，交给 moveCorner 处理。
    if (edge === 'tl' || edge === 'tr' || edge === 'bl' || edge === 'br') { this.moveCorner(edge, dx, dy); return }
    if (edge === 'left') {
      const rightEdge: number = left0 + this.startW
      this.boxW = this.clamp(this.startW - dx, 240, Math.min(maxW, rightEdge))
      const newLeft: number = this.clamp(rightEdge - this.boxW, 0, Math.max(0, screen[0] - this.boxW))
      const room: number = Math.max(0, screen[0] - this.boxW)
      this.offX = room > 0 ? this.clamp(newLeft / room, 0, 1) : 0
      this.dragDx = newLeft - left0
      this.dragW = this.boxW - this.startW
      // 宽度变窄后若原请求高度已超出新宽度能支撑的上限，随宽度同步压低高度。
      const fitH: number = this.floatingMaxHeightFor(this.boxW)
      this.boxH = Math.min(this.startH, fitH)
      this.dragH = this.boxH - this.startH
      this.dragDy = -this.dragH
    } else if (edge === 'right') {
      const maxByLeft: number = Math.max(240, Math.min(maxW, screen[0] - left0))
      this.boxW = this.clamp(this.startW + dx, 240, maxByLeft)
      const room: number = Math.max(0, screen[0] - this.boxW)
      this.offX = room > 0 ? this.clamp(left0 / room, 0, 1) : 0
      this.dragDx = 0
      this.dragW = this.boxW - this.startW
      const fitH: number = this.floatingMaxHeightFor(this.boxW)
      this.boxH = Math.min(this.startH, fitH)
      this.dragH = this.boxH - this.startH
      this.dragDy = -this.dragH
    } else if (edge === 'top') {
      // 顶边高度上限 = 当前宽度下方键布局可支撑的最大高度；同时上边线距屏顶 min 12vp。
      const maxH: number = Math.max(220, Math.min(
        this.floatingMaxHeightFor(this.boxW), screen[1] - this.startBottom - 12))
      this.boxH = this.clamp(this.startH - dy, 220, maxH)
      const maxB: number = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - this.boxH - 12))
      this.boxBottom = Math.min(this.startBottom, maxB)
    } else if (edge === 'bottom') {
      // jmove 浮窗中间柄：只吃竖移（水平忽略），距底按 MAX_BOTTOM_OFFSET 与
      // 顶边不越界（screen-高-12）双钳后喂独立 moveTo 泵——旧口径每帧
      // setFloatingBounds 排队 resize+save+moveTo，窗口迟到、松手慢半拍。
      // 泵内以 beginMove 快照为基准算距底 px，传已钳制的有效位移避免超钳漂移。
      const maxB: number = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - this.startH - 12))
      this.boxBottom = this.clamp(this.startBottom - dy, 0, maxB)
      panelLayout.drag(0, this.startBottom - this.boxBottom)
    } else {
      return
    }
    if (edge === 'top') {
      // [jqa1] Floating top handle: update the native bounds through the
      // coalescing PanelLayout queue so the keyboard follows the live preview.
      this.dragDx = 0; this.dragDy = 0; this.dragW = 0; this.dragH = 0
    }
    if (edge !== 'bottom') {
      panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom)
    }
  }
  /** HM-Fix 四角缩放（仅悬浮）：角柄宽高联动、对角锚定——tl/tr 保持底距
   *  （顶边随手移动），bl/br 随手移动改距底（顶边锚定）；宽按
   *  floatingMaxWidth/对边上限钳制，高按 floatingMaxHeightFor（与宽度同源）
   *  钳制；与四边手柄同走 setFloatingBounds 合并链，松手 persist 落盘。 */
  private moveCorner(corner: string, dx: number, dy: number): void {
    const screen: number[] = this.screenSize()
    const maxW: number = this.floatingMaxWidth()
    const left0: number = this.startOffX * Math.max(0, screen[0] - this.startW)
    const right0: number = left0 + this.startW
    const topC: boolean = corner === 'tl' || corner === 'tr'
    const leftC: boolean = corner === 'tl' || corner === 'bl'
    let w: number = this.startW
    if (leftC) {
      w = this.clamp(this.startW - dx, 240, Math.max(240, Math.min(maxW, right0)))
    } else {
      w = this.clamp(this.startW + dx, 240, Math.max(240, Math.min(maxW, screen[0] - left0)))
    }
    const fitH: number = this.floatingMaxHeightFor(w)
    let h: number
    let bottom: number
    // HM-Fix 四角高度符号（与安卓 ImeFlexShell.onTouchEvent 同口径：
    // resizeTop 时 newH = h + (-dy)，dy 为屏幕 vp 位移，向上拖 dy<0 变高）。
    // 旧实现四角统一 startH+dy：tl/tr 上拉反而变矮（"拖不动/失效"主诉），
    // 且 native setFloatingBounds 同步把真窗顶边向下移，与 ArkUI 预览框
    // 反向叠加后手柄与手指错位。现：顶角 h=startH-dy 且底距锚定；底角
    // h=startH+dy 且顶边锚定（bottom = startBottom+startH-h 防漂移）。
    if (topC) {
      const maxH: number = Math.max(220, Math.min(fitH, screen[1] - this.startBottom - 12))
      h = this.clamp(this.startH - dy, 220, maxH)
      bottom = this.startBottom
    } else {
      const maxH: number = Math.max(220, Math.min(fitH, screen[1] - 12))
      h = this.clamp(this.startH + dy, 220, maxH)
      const maxB: number = Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - h - 12))
      bottom = this.clamp(this.startBottom + this.startH - h, 0, maxB)
    }
    this.boxW = w; this.boxH = h; this.boxBottom = bottom
    const room: number = Math.max(0, screen[0] - w)
    const newLeft: number = leftC ? Math.max(0, right0 - w) : left0
    this.offX = room > 0 ? this.clamp(newLeft / room, 0, 1) : 0
    this.dragW = w - this.startW
    this.dragH = h - this.startH
    this.dragDx = newLeft - left0
    // 预览框顶边：顶角随手移动（上移 -dragH），底角顶边锚定（不动）。
    this.dragDy = topC ? -this.dragH : 0
    // Keep the actual floating keyboard aligned with the live corner preview.
    // PanelLayout coalesces successive bounds requests during the gesture.
    panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom)
    // HM-Fix: dragDx/dy/w/h also drive the ArkUI outline and handles.
  }
  /** preview frame geometry in overlay-local vp. During a drag the frame spans
   *  the target keyboard rect; when idle it matches the current geometry. */
  private previewRectX(): number {
    return this.dragging ? this.dragDx : 0
  }
  private previewRectY(): number {
    return this.dragging ? this.dragDy : 0
  }
  private previewRectW(): number {
    return Math.max(1, this.areaW + (this.dragging ? this.dragW : 0))
  }
  private previewRectH(): number {
    return Math.max(1, this.areaH + (this.dragging ? this.dragH : 0))
  }
  /** HM-V2: four handle bars are pinned to the preview rect edges, so the
   *  active bar follows the finger and the other bars stay in sync with the
   *  preview outline. Left/right are inset 14vp to avoid the system back
   *  gesture hot zone near the screen edges. */
  private topBarY(): number { return this.previewRectY() }
  // jmove 中间移动柄落位（原下边手柄贴窗底的设计作废）：柄心取预览框竖
  // 中线——停靠时距键盘底边 = 预览高/2（≥110vp，远大于三键条 28-48vp），
  // 系统导航条再高也压不到柄上；柄宽 55% 居中、竖高 18vp 不遮键行中心，
  // 与预览虚框同帧跟手。拖动期预览高随 boxBottom 增长（bottomBand 计入总高
  // 时键盘本体不变高，previewRectH 不变），故柄 Y 在拖动中恒定，手指位移
  // 经 displayY（应用屏幕 vp，SDK common.d.ts TouchObject 原注释）直算
  // boxBottom，不再叠加任何 lift 偏移——上次按 24-bottomOff 上移的 lift
  // 与手指坐标脱锚，正是「拖不动/跟手错位」的根子。
  // 浮窗时预览框即真窗（dragDx/dy/w/h 未用，moveEdge bottom 喂 moveTo 泵），
  // 柄在真窗中部同步平移；松手经 endMove 落盘。
  // 依据：@ohos.inputMethodEngine.d.ts EnhancedPanelRect.portraitInputRegion
  // 「Region where the panel receives input events … relative to the left
  // vertex」为触摸硬门（现全窗覆盖，柄必须在窗内）；@ohos.window.d.ts
  // AvoidArea「In the avoid area … does not respond to user click events」，
  // TYPE_SYSTEM 含三键导航条——贴窗底的柄落在窗底与物理底之间 strip 内
  // 时必被遮挡/抢触，中线落位从几何上绕开该区。
  private middleBarY(): number {
    return this.previewRectY() + Math.max(0, (this.previewRectH() - 18) / 2)
  }
  private leftBarX(): number { return this.previewRectX() - 9 + 14 }
  private rightBarX(): number { return this.previewRectX() + this.previewRectW() - 9 - 14 }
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
  /** HM-Fix 四角缩放：预览框四角 24vp 圆角方柄（仅悬浮），外角随键盘圆角
   *  方向加大的 8vp 圆角呼应；Block 抢占触摸，避免角柄拖动漏给根节点移位
   *  逻辑或系统侧滑。 */
  @Builder cornerBar(corner: string) {
    Stack({ alignContent: Alignment.Center }) {
      // HM-Fix: 角柄内装饰线 HitTest None——否则点在斜线上时 onTouch 只落在
      // 装饰 Row、cornerBar 的 onTouch 收不到（与四边条内装饰同口径）。
      Row().width(10).height(2.5).borderRadius(1.25)
        .backgroundColor(this.activeEdge === corner ? Color.White : ImeTheme.secondary)
        .rotate({ angle: 45 }).hitTestBehavior(HitTestMode.None)
    }
    .width(24).height(24)
    .borderRadius({ topLeft: corner === 'tl' ? 8 : 3, topRight: corner === 'tr' ? 8 : 3,
      bottomLeft: corner === 'bl' ? 8 : 3, bottomRight: corner === 'br' ? 8 : 3 })
    .backgroundColor(ImeTheme.key)
    .border({ width: 1, color: this.activeEdge === corner ? ImeTheme.accent : ImeTheme.secondary })
    .hitTestBehavior(HitTestMode.Block)
    .accessibilityText(`拖动从${corner === 'tl' ? '左上' : corner === 'tr' ? '右上' : corner === 'bl' ? '左下' : '右下'}角缩放键盘`)
    .onTouch((e: TouchEvent) => this.edgeTouch(corner, e))
  }
  build() {
    Stack() {
      Column()
        .width('100%').height('100%')
        .backgroundColor(ImeTheme.accent).opacity(0.08)
        // The real keyboard remains mounted underneath. Blank space in the
        // resize overlay must not type keys or start a long press.
        .hitTestBehavior(HitTestMode.Block).borderRadius(this.floating() ? 16 : 12)
        .onTouch((e: TouchEvent) => e.stopPropagation())
      // 真实键盘边界描边（四边条带贴在边界上直接拖；左右条内偏避开系统热区）。
      Column()
        .width('100%').height('100%')
        .backgroundColor(Color.Transparent)
        .border({ width: this.activeEdge !== '' ? 2.5 : 1.5,
          color: this.activeEdge !== '' ? ImeTheme.accent : ImeTheme.secondary })
        .borderRadius(this.floating() ? 16 : 12).hitTestBehavior(HitTestMode.Transparent)
      if (this.floating() && this.dragging && (this.activeEdge === 'left' || this.activeEdge === 'right')) {
        Column()
          .width(this.previewRectW()).height(this.previewRectH())
          .backgroundColor(Color.Transparent)
          .border({ width: 2.5, color: ImeTheme.accent })
          .borderRadius(this.floating() ? 16 : 12)
          .hitTestBehavior(HitTestMode.None)
          .position({ x: this.previewRectX(), y: this.previewRectY() })
      }
      Stack() { this.edgeBar('top') }
        .width(this.previewRectW()).height(18)
        .position({ x: this.previewRectX(), y: this.topBarY() })
      Stack() { this.edgeBar('bottom') }
        .width(this.previewRectW()).height(18)
        .position({ x: this.previewRectX(), y: this.middleBarY() })
      Stack() { this.edgeBar('left') }
        .width(18).height(this.previewRectH())
        .position({ x: this.leftBarX(), y: this.previewRectY() })
      Stack() { this.edgeBar('right') }
        .width(18).height(this.previewRectH())
        .position({ x: this.rightBarX(), y: this.previewRectY() })
      // HM-Fix 四角缩放：角柄贴在预览框四角内侧（不越出面板裁剪区）。
      if (this.floating()) {
        Stack() { this.cornerBar('tl') }
          .width(24).height(24)
          .position({ x: this.previewRectX() + 2, y: this.previewRectY() + 2 })
        Stack() { this.cornerBar('tr') }
          .width(24).height(24)
          .position({ x: this.previewRectX() + this.previewRectW() - 26, y: this.previewRectY() + 2 })
        Stack() { this.cornerBar('bl') }
          .width(24).height(24)
          .position({ x: this.previewRectX() + 2, y: this.previewRectY() + this.previewRectH() - 26 })
        Stack() { this.cornerBar('br') }
          .width(24).height(24)
          .position({ x: this.previewRectX() + this.previewRectW() - 26, y: this.previewRectY() + this.previewRectH() - 26 })
      }
      Row({ space: 8 }) {
        Text(this.label()).fontSize('11vp').fontColor(ImeTheme.label).maxLines(2).layoutWeight(1)
        Text('重置').fontSize('12vp').fontColor(ImeTheme.label).width(44).height(28)
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(14)
          .accessibilityText('恢复默认大小与位置').onClick(() => this.reset())
        Text('完成').fontSize('12vp').fontColor(Color.White).width(44).height(28)
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.accent).borderRadius(14)
          .accessibilityText('完成').onClick(() => { this.panel = '' })
      }.width('90%').constraintSize({ maxWidth: 330 }).padding({ left: 6, right: 6, top: 5, bottom: 5 })
      .backgroundColor(ImeTheme.panel).borderRadius(16)
      .border({ width: 1, color: ImeTheme.separator })
      .shadow({ radius: 8, color: ImeTheme.shadow, offsetY: 2 })
    }.width('100%').height('100%').zIndex(10)
    .onAreaChange((_old: Area, area: Area) => {
      // jmove 防布局循环：area 变化只在量化后写 @State（差异 ≥1vp 才写），
      // 否则写回触发重排→新 area→再写的自反馈（与 jfreeze trackWidth 量化
      // 同口径）；拖动中柄位由 dragDx/dy 驱动，area 静默时预览框不抖。
      const w: number = Number(area.width)
      const h: number = Number(area.height)
      if (Number.isFinite(w) && w > 10 && Math.abs(w - this.areaW) >= 1) this.areaW = w
      if (Number.isFinite(h) && h > 10 && Math.abs(h - this.areaH) >= 1) this.areaH = h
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
  @Builder draftSlotPreview() {
    Row({ space: 8 }) {
      ForEach(this.draftSlots, (id: string) => {
        Stack({ alignContent: Alignment.Center }) {
          ImeToolIcon({ glyph: id, iconSize: 22 })
          Text('−').fontSize('12vp').fontColor(Color.White).width(18).height(18)
            .textAlign(TextAlign.Center).backgroundColor('#B84A4A').borderRadius(9)
            .position({ right: -4, top: -4 }).onClick(() => this.removeSlot(id))
        }.width(42).height(42).borderRadius(21).backgroundColor(ImeTheme.key)
      }, (id: string) => 'draft-' + id)
      if (this.draftSlots.length < 4) {
        Text('+').fontSize('22vp').fontColor(ImeTheme.secondary).width(42).height(42)
          .textAlign(TextAlign.Center).borderRadius(21).backgroundColor(ImeTheme.key)
      }
    }.width('100%').height(52)
  }
  @Builder editorActions() {
    Row({ space: 10 }) {
      Button('取消').layoutWeight(1).onClick(() => this.cancel())
      Button('确认').layoutWeight(1).backgroundColor(ImeTheme.accent).fontColor(Color.White)
        .onClick(() => this.confirm())
    }.width('100%').height(40)
  }

  build() {
    // HM-Fix-6 / HM-Q5 下方可选区：每行 4 个的网格、圆角边框卡片；已经在
    // 顶部工具栏的项直接隐藏（catalogueVisible 过滤），点任意项平滑加入
    // 顶部（addToToolbar 带 animateTo + .transition，满 4 提示）。顶部
    // 预览条（InputMethodPanel.toolbarPreviewBar）承担删除（「−」角标）。
    Column({ space: 6 }) {
      this.draftSlotPreview()
      this.editorActions()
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
  @Link raisedPanel: string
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
    if (raisedExtensionHeight(spec.panel) > 0) {
      this.raisedPanel = this.raisedPanel === spec.panel ? '' : spec.panel
      this.panel = ''
      return
    }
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

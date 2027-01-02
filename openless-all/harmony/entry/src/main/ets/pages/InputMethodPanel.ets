import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'
import { ImeChoiceGrid } from '../components/ime/ImeChoiceGrid'
import { FrameCallback } from '@kit.ArkUI'
import { inputMethodEngine } from '@kit.IMEKit'
import { ImeQwertyKeyboard } from '../components/ime/ImeQwertyKeyboard'
import { ImeStrokeKeyboard } from '../components/ime/ImeStrokeKeyboard'
import { inputSession as session } from '../inputmethod/InputSession'
import { ImeTheme } from '../inputmethod/ImeTheme'
import { ImeToolIcon } from '../components/ime/ImeToolIcon'
import { ImeMetrics } from '../components/ime/ImeMetrics'
import { imeToolLabel } from '../inputmethod/ImeTools'
import { ImeT9Keyboard } from '../components/ime/ImeT9Keyboard'
import { ImeSymbolKeyboard, ImeSymbolBar } from '../components/ime/ImeSymbolKeyboard'
import { ComputerInputBar, ComputerDraftBar } from '../components/ime/ImeComputerKeyboard'
import { ImeComputerVoice } from '../components/ime/ImeComputerVoice'
import { ImeEmojiPanel } from '../components/ime/ImeEmojiPanel'
import { ImeFunctionPanels, PhotoInputPanel, ImeKeyboardResizeOverlay, ImeVoice, AssistantPanel, RemoteComputerPanel } from '../components/ime/ImeFunctionPanels'
import { panelLayout, BOTTOM_SAFE_INSET_VP, FLOAT_HANDLE_VP, raisedExtensionHeight } from '../inputmethod/PanelLayout'
import { HEADER_HEIGHT, CANDIDATE_HEIGHT, PREEDIT_HEIGHT } from '../inputmethod/KeyboardMetrics'
import { imeStorage, inputSession } from '../inputmethod/InputSession'

/** HM-W2: candidate presentation is batched onto the native frame callback,
 * so a burst of state publications renders once per frame instead of an
 * arbitrary microtask (which could land mid-layout and drop candidates). */
class ImePresentationFrame extends FrameCallback {
  private apply: () => void
  constructor(apply: () => void) { super(); this.apply = apply }
  onFrame(_time: number): void { this.apply() }
}

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State @Watch('panelChanged') panel: string = ''
  @LocalStorageProp('keyboardSideInset') sideInset: number = 0
  @State previewBody: number = -1
  @State previewBottom: number = -1
  private previewRevision: number = 0
  @State @Watch('onSurfaceChange') keyboard: string = '全键'
  // HM-U3: shared handwriting choice row (published by ImeInk), rendered in
  // the top toolbar slot so candidates replace the toolbar exactly like the
  // pinyin candidate strip does.
  @LocalStorageProp('inkCandidates') @Watch('resetInkChoice') inkWords: string[] = []
  @State private selectedInk: number = 0
  @State private inkExpanded: boolean = false
  @LocalStorageLink('computerExpanded') computerExpanded: boolean = false
  @LocalStorageProp('computerChoices') computerChoices: string[] = []
  @LocalStorageProp('computerHasMore') computerHasMore: boolean = false
  @LocalStorageProp('computerChoiceEpoch') computerChoiceEpoch: number = -1
  @LocalStorageProp('computerChoiceRevision') computerChoiceRevision: number = -1
  private inkBatch: number = 0
  private resetInkChoice(): void {
    this.inkExpanded = false
    this.inkBatch++
    this.selectedInk = 0
  }
  private pickInk(word: string, index: number): void {
    const batch = this.inkBatch
    session.replaceInk(word, () => {
      if (this.inkBatch === batch && this.inkWords[index] === word) this.selectedInk = index
    })
  }
  @LocalStorageProp('letterGestureMode') letterMode: string = 'NormalTap'
  @LocalStorageProp('preedit') inkDraft: string = ''
  // PanelLayout publishes the fitted window and extension as one geometry.
  @LocalStorageProp('keyboardPanelActualHeight') heightVp: number = 314
  @LocalStorageProp('keyboardExtensionHeight') extensionVp: number = 0
  @LocalStorageProp('keyboardBottomSafeInset') inset: number = BOTTOM_SAFE_INSET_VP
  // HM-R3: 距屏幕底边的留白带 (vp，PanelLayout 发布)——固定形态窗口底部
  // 的透明带高度，与 inset 并列计入 host Column，使下边手柄抬升键盘时
  // 按键真实上移而不是被压缩；悬浮形态为 0（整窗以距底锚定）。
  @LocalStorageProp('keyboardBottomOffset') bottomOff: number = 0
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('keyboardWidth') keyboardWidth: number = 0
  @State private widePhotoHost: boolean = false
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('chinese') @Watch('onKeyboardChange') zh: boolean = true
  @LocalStorageProp('keyboardResetRevision') @Watch('reset') keyboardResetRevision: number = 0
  // task-58 符号两级入口：symbolMore=更多页（无顶栏）；symbolStripHidden=
  // 首屏 × 已把快捷条换回正常工具栏（首屏主体保留）。均由 ImeSymbolKeyboard
  // 在进入面板时复位、在进入更多页时置位。
  @LocalStorageProp('symbolMore') symbolMore: boolean = false
  @LocalStorageLink('imeMailHint') mailHint: boolean = false
  @LocalStorageProp('nextWords') nextWords: string[] = []
  @LocalStorageProp('password') @Watch('clearMailHint') mailPassword: boolean = false
  @LocalStorageProp('editorVerified') @Watch('clearMailHint') mailVerified: boolean = false
  @LocalStorageProp('connected') @Watch('clearMailHint') mailConnected: boolean = false
  @LocalStorageProp('symbolStripHidden') symbolStripHidden: boolean = false
  @LocalStorageProp('voicePhase') @Watch('review') phase: string = 'idle'
  // The tool grid replaces the keyboard, never the independently mounted card.
  @LocalStorageProp('computerTarget') @Watch('syncRaisedCard') computerTarget: string = ''
  @LocalStorageProp('computerVoicePhase') computerVoicePhase: string = ''
  @LocalStorageProp('computerRealtime') @Watch('syncRaisedCard') computerRealtime: boolean = false
  @State @Watch('syncRaisedCard') raisedPanel: string = ''

  // HM-Fix-6 工具栏编辑草稿：顶部真实工具栏就是预览条，草稿归这里持有，
  // 与下方 ImeToolbarEditor 网格共享同一份 @Link 链路。
  @State toolbarDraftSlots: string[] = []
  @State toolbarDraftTools: string[] = []
  @State toolSection: number = 0
  private commonPages: number = 1
  private toolSwiper: SwiperController = new SwiperController()
  // HM-Fix-6 悬浮窗拖动移位：按住顶部工具栏拖动整窗（PanelLayout.beginMove/drag/endMove 持久化 x/y）。
  private movePointer: number = -1
  private moveDownX: number = 0
  private moveDownY: number = 0
  private moveLastX: number = 0
  private moveLastY: number = 0

  @LocalStorageProp('actorActive') @Watch('syncKeyboard') live: boolean = false
  @LocalStorageProp('actorPro') @Watch('syncKeyboard') pro: string = '{}'
  // Default surface (spec G1 #1.7): the persisted `keyboard_surface`
  // loaded by InputSession at editor attach. The watcher only applies it
  // while the panel has never been used this editor session, so an
  // explicit in-keyboard switch is never clobbered mid-session.
  @LocalStorageProp('keyboardSurface') @Watch('syncDefaultSurface') defaultSurface: string = 'pinyin26'
  @LocalStorageProp('onehandLeftInset') leftInset: number = 0
  @LocalStorageProp('onehandRightInset') rightInset: number = 0
  // HM-Q4: current single-hand edge, mirrored by InputSession from
  // `actorLeftHand`; the rail's switch button flips it via the session.
  @LocalStorageProp('actorLeftHand') leftHand: boolean = false
  private surfaceChanged: boolean = false
  // 宿主返回键关闭文本框后，系统可能只结束输入而未收起独立面板窗口，键盘
  // 会残留在屏幕上。面板页自行监听输入法能力的输入结束/收起事件：清掉面板
  // 内驻留页并请求收起键盘窗口（inputMethodAbility 的 keyboardHide/inputStop），
  // 下一次 keyboardShow 重新武装，避免自触发循环。
  private imeAbility?: inputMethodEngine.InputMethodAbility
  private imeHiding: boolean = false
  private readonly onHostKeyboardHide = (): void => {
    if (this.imeHiding) return
    this.imeHiding = true
    this.panel = ''
    this.raisedPanel = ''
    this.clearPreview()
    try { session.hide() } catch (_) {}
  }
  private readonly onHostKeyboardShow = (): void => {
    this.imeHiding = false
  }
  private bindHostKeyboard(): void {
    try {
      const ability = inputMethodEngine.getInputMethodAbility()
      ability.on('inputStop', this.onHostKeyboardHide)
      ability.on('keyboardHide', this.onHostKeyboardHide)
      ability.on('keyboardShow', this.onHostKeyboardShow)
      this.imeAbility = ability
    } catch (_) {
      this.imeAbility = undefined
    }
  }
  private unbindHostKeyboard(): void {
    const ability = this.imeAbility
    this.imeAbility = undefined
    if (!ability) return
    try { ability.off('inputStop', this.onHostKeyboardHide) } catch (_) {}
    try { ability.off('keyboardHide', this.onHostKeyboardHide) } catch (_) {}
    try { ability.off('keyboardShow', this.onHostKeyboardShow) } catch (_) {}
  }
  aboutToAppear(): void {
    imeStorage.setOrCreate('inkCandidates', [] as string[])
    const context = this.getUIContext()
    inputSession.bindPresentationFrame((apply: () => void): void => {
      context.postFrameCallback(new ImePresentationFrame(apply))
    })
    this.bindHostKeyboard()
    if (this.panel === '拍照输入') void panelLayout.setPhotoOverlay(true)
    this.initToolbarDraft()
    this.syncDefaultSurface()
    this.syncKeyboard()
    this.syncRaisedCard()
  }
  aboutToDisappear(): void {
    session.endComputerInput()
    this.clearMailHint()
    this.finishFloatMove()
    this.unbindHostKeyboard()
    void panelLayout.setPhotoOverlay(false)
    inputSession.unbindPresentationFrame()
  }
  /** HM-U3: leaving the Chinese handwriting surface must not leave its old
   * choice row visible behind another keyboard's toolbar. */
  private onKeyboardChange(): void {
    this.clearMailHint()
    if (!(this.keyboard === '手写' && this.zh)) {
      imeStorage.setOrCreate('inkCandidates', [] as string[])
    }
  }
  private initToolbarDraft(): void {
    const stored: string[] = imeStorage.get<string[]>('toolbarActions') || []
    this.toolbarDraftSlots = stored.slice()
    this.toolbarDraftTools = session.imeToolOrder()
  }
  private removeToolbarSlot(id: string): void {
    // HM-Q5：删槽在 animateTo 内改草稿，配合槽位 .transition() 做平滑
    // 收起/位移过渡（减动效时 raisedDuration() 为 0，瞬时完成）。
    this.getUIContext().animateTo({ duration: this.raisedDuration(), curve: Curve.EaseOut }, () => {
      this.toolbarDraftSlots = this.toolbarDraftSlots.map((item: string) => item === id ? '' : item)
    })
  }
  private cancelToolbarEdit(): void {
    this.initToolbarDraft()
    this.panel = ''
  }
  private confirmToolbarEdit(): void {
    session.confirmToolbarEditor(this.toolbarDraftSlots.slice(), this.toolbarDraftTools.slice())
    this.panel = '工具'
  }
  private raisedDuration(): number { return imeStorage.get<boolean>('imeReducedMotion') === true ? 0 : 220 }
  private clearMailHint(): void { this.mailHint = false }
  private panelChanged(): void {
    this.mailHint = false
    this.inkExpanded = false
    this.computerExpanded = false
    if (this.computerTarget && !['', '数字', '符号', '键盘'].includes(this.panel)) {
      this.panel = ''
      return
    }
    void panelLayout.setPhotoOverlay(this.panel === '拍照输入')
    if (this.panel === '工具') this.toolSection = 0
    if (this.panel === '定制工具栏') this.initToolbarDraft()
    // 模式浮框在 Raised 卡（翻译/润色）打开时，切换键盘会走 panel='键盘' 的
    // 临时面板：这是模式选择入口，不是另开大页，不能因此清掉 Raised 卡——
    // 否则 panelChanged -> syncRaisedCard -> endCardInput 会把卡片收起，
    // 在实机上表现为「翻译中点键盘键整个收起、窗口状态从已显示变隐藏」。
    if (this.panel && !['工具', '候选', '数字', '符号', '键盘'].includes(this.panel)) this.raisedPanel = ''
    if (this.panel !== '键盘大小' && this.previewBody >= 0) {
      this.previewResize(-1, -1, 0)
      this.syncRaisedCard()
    }
  }
  private syncRaisedCard(): void {

    session.endCardInput()
    const extension = this.computerTarget ? (this.computerRealtime ? 0 : HEADER_HEIGHT) : raisedExtensionHeight(this.raisedPanel)
    void panelLayout.setExtensionHeight(extension)
  }
  private syncKeyboard(): void {
    // Experimental T9 config only overrides the 26-key surface; it must
    // never pull a stroke default back into pinyin mid-focus.
    if (this.live && this.pro && this.keyboard === '全键') {
      this.keyboard = session.actorProConfig().t9 ? '九键' : '全键'
    }
  }
  private resize(): void { panelLayout.refresh() }
  private reset(): void {
    this.clearMailHint()
    this.raisedPanel = ''
    this.panel = ''
    this.clearPreview()
    this.surfaceChanged = false
    this.syncDefaultSurface()
  }
  private onSurfaceChange(): void {
    this.surfaceChanged = true
    this.onKeyboardChange()
  }
  private syncDefaultSurface(): void {
    // English/password rendering already gates Chinese surfaces on zh. Keep
    // the underlying preference ready while editor classification is pending.
    if (this.surfaceChanged) return
    if (this.defaultSurface === 'stroke') this.keyboard = '笔画键盘'
    else if (this.defaultSurface === 'pinyin9') this.keyboard = '九键'
    else this.keyboard = '全键'
    // A cached default is not an explicit choice: allow the async snapshot.
    this.surfaceChanged = false
  }
  // A toolbar swipe may page tools, never switch the input method or open private panels.
  private stepMode(direction: number): void {
    if (this.panel !== '工具') return
    if (direction > 0) this.toolSwiper.showNext()
    else if (direction < 0) this.toolSwiper.showPrevious()
  }
  private review(): void {
    // Never replace the pressed space key. Its original pointer owns the
    // entire hold, including Cancel, while the overlay blocks new key taps.
    if (this.phase === 'idle' && this.panel === '语音') this.panel = ''
  }
  private fixed(): boolean { return this.mode !== 'floating' && this.mode !== 'voice' }
  private sidePad(): number {
    if (!this.fixed()) return 0
    return Math.min(this.sideInset, Math.max(0, (this.keyboardWidth - 180) / 2))
  }
  private tail(): number { return 8 + (this.fixed() ? PREEDIT_HEIGHT : FLOAT_HANDLE_VP) }
  private bottomBand(): number {
    if (!this.fixed()) return 0
    return this.inset + (this.previewBottom >= 0 ? this.previewBottom : this.bottomOff)
  }
  private body(): number {
    if (this.fixed() && this.previewBody >= 0) return this.previewBody
    // Both values come from the same native layout pass, including in floating mode.
    const base = Math.round(this.heightVp - this.extensionVp - this.bottomBand())
    return Math.max(0, base - this.tail() - HEADER_HEIGHT)
  }
  private computerRecording(): boolean {
    return !!this.computerTarget && !!this.computerVoicePhase
  }
  private recordingOverlay(): boolean {
    return this.mode !== 'voice' && (this.computerRecording() || (!this.computerTarget && this.phase !== 'idle' && this.panel !== '语音'))
  }
  private recordingHeight(): number {
    return this.body() + HEADER_HEIGHT
  }
  private recordingLift(): number {
    // Floating reserves the drag handle above the header and 8vp below the keys.
    return this.fixed() ? Math.max(0, this.bottomBand() - 1) : this.tail() - FLOAT_HANDLE_VP
  }
  private contentHeight(): number {
    // Transfer the entire header and fixed reserve to the grid; floating mode has no reserve.
    if (this.panel === '候选') return this.body() + HEADER_HEIGHT + this.raiseHeight()
    return this.body() + (['剪贴板', '表情'].includes(this.panel) ? HEADER_HEIGHT : 0)
  }
  private cardSlot(): number {
    // HM-R4: normally the card slot follows the PUBLISHED extension (the same
    // value PanelLayout sized the native window with). Keying it to
    // raisedPanel collapsed the slot one frame before the native window
    // shrank.
    // HM-R5 (task-17): while a size preview is active the drag reserve is
    // published as extensionVp through setExtensionHeight() AND the preview
    // body already includes the requested growth (overlay feeds
    // startBody + (boxH - startH)). Adding BOTH made the host surface taller
    // than the real native window by the reserve: the top rows were clipped
    // away — the keyboard "disappeared" mid-drag — then snapped back on
    // release. The reserve alone carries the extra height, so previewing
    // the body must not also add the slot. The slot is returned to its
    // published value only once the preview is cleared (height/band landed).
    if (this.previewBody >= 0) return 0
    return Math.max(0, this.extensionVp)
  }
  private raiseHeight(): number {
    if (this.fixed() && !this.raisedPanel && this.panel === '候选') return PREEDIT_HEIGHT
    // Borrow the native window's existing transparent reserve, never key space.
    if (this.computerTarget || !this.fixed() || this.raisedPanel || this.panel || (this.keyboard === '手写' && this.zh && this.inkWords.length > 0)) return 0
    // The fixed body already excludes the full tail (8vp + preedit).
    // Reuse it for hit testing without resizing the native window.
    return this.tail()
  }
  private surfaceHeight(): number {
    // body() already excludes extension/bottomBand/tail/header; adding them
    // back (and the card slot) makes this equal the published window height
    // minus tail, so the host Column height is stable across every frame of
    // an extension toggle and never leans on raisedPanel timing.
    const content = this.body() + HEADER_HEIGHT + this.bottomBand() + this.cardSlot()
    // The safe area is a real spacer below the keys, not a top margin.
    return this.fixed() ? content : content + this.tail()
  }
  private pendingTravel: number = 0
  private clearPreview(): void {
    this.pendingTravel = 0
    this.previewRevision++
    this.previewBody = -1
    this.previewBottom = -1
  }
  private previewResize(body: number, bottom: number, headroom: number): void {
    const revision = ++this.previewRevision
    if (body >= 0) {
      this.previewBody = body
      this.previewBottom = bottom
      // The overlay sends its maximum travel only once. Consume existing transparent
      // space first: a tiny upward motion must not resize the entire dock.
      if (headroom > 0) this.pendingTravel = headroom
      const growth = body + HEADER_HEIGHT + this.tail() + this.inset + bottom - this.heightVp
      if (headroom >= 0 && this.pendingTravel > 0 && growth > panelLayout.editorSlackVp()) {
        void panelLayout.setExtensionHeight(this.pendingTravel, false)
        this.pendingTravel = 0
      }
      if (headroom < 0) this.pendingTravel = 0
      if (headroom >= 0) return
    }
    // Keep the last absolute preview until the queued height/offset writes land.
    // HM-R5 (task-17): release ONLY the drag reserve — never the raised card.
    // The old setExtensionHeight(0) here closed any live 翻译/润色/输入到电脑
    // card on every size-editor release. Ordering is explicit: await the
    // panel queue (which carries the committed setFixedBounds /
    // setPanelBottomOffset that persist() queued on this same release), then
    // drop the reserve and clear the preview in the same turn. The old
    // .then(refresh) version raced the committed writes: refresh() could run
    // before setFixedBounds landed, publishing reserve-only geometry, then
    // setFixedBounds re-applied and the keyboard jumped twice.
    void panelLayout.queueDrained().then(async () => {
      if (revision !== this.previewRevision) return
      await panelLayout.releaseDragReserve()
      if (revision === this.previewRevision) await panelLayout.refresh()
      if (revision === this.previewRevision) this.clearPreview()
    })
  }
  private numbers(): boolean {
    return this.digits
  }
  // Android splits the letter grid into equal rows, so an enabled number row is a
  // full key row instead of a short strip. The numeric layer also has five rows.
  private rows(qwerty: boolean): number {
    if (this.panel === '数字') return 5
    return qwerty && this.numbers() ? 5 : 4
  }
  private keyHeight(qwerty: boolean = false): number {
    // The qwerty column also holds the optional number row, so it owns one more gutter.
    const gaps = qwerty && this.numbers() ? 24 : this.panel === '数字' ? 24 : 18
    // A capped, vertically centered QWERTY grid leaves half the surplus above the digits.
    const rowHeight = (this.body() - gaps) / this.rows(qwerty)
    return Math.max(12, qwerty ? rowHeight : Math.min(64, rowHeight))
  }
  @Builder toolbarPreviewSlot(id: string) {
    // Six equal cells keep the four draft slots stable even on narrow panels.
    // The full cell owns the tap, including the upper-right removal badge.
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON })
        Text('−').fontSize('13vp').fontColor(Color.White).fontWeight(FontWeight.Bold)
          .width(17).height(17).borderRadius(8.5).textAlign(TextAlign.Center)
          .backgroundColor(ImeTheme.error)
          .position({ x: 21, y: 0 }).hitTestBehavior(HitTestMode.None)
      }.width(38).height(50)
    }.width('100%').height(54)
    .transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.6, y: 0.6 })))
    .accessibilityText(imeToolLabel(id) + '，点按从工具栏删除')
    .onClick(() => this.removeToolbarSlot(id))
  }
  @Builder toolbarPreviewBar() {
    // Edit only the draft; empty cells stay in place until an item is added.
    Row() {
      Stack({ alignContent: Alignment.Center }) {
        Text('✕').fontSize('16vp').fontColor(ImeTheme.label)
      }.layoutWeight(1).height(54)
        .accessibilityText('取消工具栏编辑').onClick(() => this.cancelToolbarEdit())
      ForEach([0, 1, 2, 3], (index: number) => {
        Stack({ alignContent: Alignment.Center }) {
          if (this.toolbarDraftSlots[index]) {
            this.toolbarPreviewSlot(this.toolbarDraftSlots[index])
          } else {
            Stack({ alignContent: Alignment.Center }) {
              Text('＋').fontSize('16vp').fontColor(ImeTheme.secondary)
            }.width(38).height(38)
              .accessibilityText('空槽，从下方添加工具')
          }
        }.layoutWeight(1).height(54)
      }, (index: number) => `draft-cell-${index}-${index < this.toolbarDraftSlots.length ? this.toolbarDraftSlots[index] : 'empty'}`)
      Stack({ alignContent: Alignment.Center }) {
        Text('✓').fontSize('16vp').fontColor(ImeTheme.label)
      }.layoutWeight(1).height(54)
        .accessibilityText('确认工具栏编辑').onClick(() => this.confirmToolbarEdit())
    }.height(54).width('100%').padding({ left: 4, right: 4 })
    .alignItems(VerticalAlign.Center)
  }
  // HM-Q4: the blank band PanelLayout padded on the non-keyboard edge.
  // 靠右单手（leftInset>0）留白在左，靠左单手留白在右；非单手为 0。
  @Builder nextWordBar() {
    Row() {
      Scroll() {
        Row({ space: 2 }) {
          ForEach(this.nextWords, (word: string, index: number) => {
            Text(word).fontSize('19vp').fontColor(ImeTheme.label).height(34).padding({ left: 10, right: 10 })
              .maxLines(1).flexShrink(0)
              .onClick(() => session.chooseNextWord(index, word))
          })
        }
      }.scrollable(ScrollDirection.Horizontal).align(Alignment.Start).scrollBar(BarState.Off).layoutWeight(1).height(CANDIDATE_HEIGHT)
      Divider().vertical(true).height(22).strokeWidth(0.6).color(ImeTheme.separator)
      Stack({ alignContent: Alignment.Center }) {
        Text('×').fontSize('24vp').fontColor(ImeTheme.secondary).textAlign(TextAlign.Center)
      }.width('12%').constraintSize({ minWidth: 44, maxWidth: 72 }).height(CANDIDATE_HEIGHT).accessibilityGroup(true)
        .accessibilityText('关闭联想').onClick(() => session.clearNextWords())
    }.width('100%').height(HEADER_HEIGHT).padding({ top: this.raiseHeight() ? 0 : PREEDIT_HEIGHT })
      .backgroundColor(ImeTheme.keyboard).margin({ top: this.raiseHeight() })
  }
  @Builder mailBar() {
    Row() {
      Scroll() {
        Row() {
          ForEach(['qq.com', 'gmail.com', '163.com', 'huawei.com', 'outlook.com', '126.com', 'icloud.com'], (domain: string, index: number) => {
            Text(domain).fontSize('20vp').fontColor(index === 0 ? ImeTheme.candidatePrimary : ImeTheme.label).height(40)
              .backgroundColor(index === 0 ? ImeTheme.key : Color.Transparent).borderRadius(8)
              .padding({ left: 14, right: 14 })
              .onClick(() => {
                if (!this.mailHint || this.mailPassword || !this.mailVerified || !this.mailConnected) return
                this.mailHint = false
                session.actorLiteral(domain)
              })
          })
        }
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1)
      Column().width(1).height(26).backgroundColor(ImeTheme.separator).margin({ left: 4 })
      Stack({ alignContent: Alignment.Center }) {
        Text('×').fontSize('20vp').fontColor(ImeTheme.secondary).width(28).height(28).textAlign(TextAlign.Center)
          .lineHeight(26).borderRadius(14).border({ width: 1.5, color: ImeTheme.secondary })
      }.width(44).height(44).accessibilityGroup(true)
        .accessibilityText('关闭邮箱后缀').onClick(() => { this.mailHint = false })
    }.width('100%').height(HEADER_HEIGHT).backgroundColor(ImeTheme.keyboard)
      .margin({ top: this.raiseHeight() })
  }
  /** HM-U3: top handwriting candidate strip. Same 54vp header slot as the
   * toolbar; taps replace the auto-committed glyph with the chosen word. */
  @Builder inkHeader() {
    Row() {
      Scroll() {
        Row({ space: 2 }) {
          ForEach(this.inkWords, (word: string, index: number) => {
            Text(word).fontSize('20vp').fontColor(index === this.selectedInk ? ImeTheme.candidatePrimary : ImeTheme.label)
              .textAlign(TextAlign.Center).maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .height(36).constraintSize({ minWidth: 48 })
              .padding({ left: 12, right: 12 })
              .backgroundColor(index === this.selectedInk ? ImeTheme.key : Color.Transparent).borderRadius(8)
              .accessibilityText('手写候选 ' + word + (index === this.selectedInk ? '，已选中' : ''))
              .onClick(() => this.pickInk(word, index))
          }, (word: string, index: number) => `ink:${index}:${word}`)
        }.height('100%').alignItems(VerticalAlign.Center)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        .align(Alignment.Start).layoutWeight(1).height(CANDIDATE_HEIGHT)
      Divider().vertical(true).height(22).strokeWidth(0.6).color(ImeTheme.separator)
      Text(this.inkExpanded ? '收起' : '展开').fontSize('16vp').fontColor(ImeTheme.label)
        .width(48).height(CANDIDATE_HEIGHT).textAlign(TextAlign.Center)
        .accessibilityText(this.inkExpanded ? '收起手写候选' : '展开手写候选')
        .onClick(() => { this.inkExpanded = !this.inkExpanded })
    }.height(HEADER_HEIGHT).width('100%').padding({ left: 12, right: 12 })
      .alignItems(VerticalAlign.Center)
      // The overlay replaces ImeHeaderBar, including its transparent preedit reserve.
      .margin({ top: this.raiseHeight() })
  }
  private oneHandBlank(): number {
    return this.mode === 'onehand' ? Math.max(this.leftInset, this.rightInset) : 0
  }
  private showOneHandRail(): boolean { return this.oneHandBlank() > 56 }
  @Builder oneHandRailButton(glyph: string, label: string, action: () => void) {
    Column({ space: 3 }) {
      ImeToolIcon({ glyph: glyph, iconSize: 22 })
      Text(label).fontSize(12).fontColor(ImeTheme.secondary).textAlign(TextAlign.Center).maxLines(1)
    }.width(Math.min(92, this.oneHandBlank())).constraintSize({ minHeight: 54 }).padding({ top: 6, bottom: 6 })
      .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
      // HM-R5: no white pill on the blank band — fully transparent so the
      // buttons melt into the panel ground (icon + label only).
      .backgroundColor(Color.Transparent).borderRadius(23)
      .accessibilityText(label)
      .onClick(() => action())
  }
  @Builder oneHandRail() {
    // HM-Q4: vertical rail centred in the blank band (the root Stack aligns
    // it to the blank edge). 切换另一侧手经 InputSession 落盘 actorLeftHand
    // 并实时互换左右内边距；退出单手切回 standard 标准形态并落盘——此前
    // 留白侧没有任何出口，进了单手只能去设置页改形态。
    Column() {
      if (this.body() >= 180) {
        this.oneHandRailButton('handEdit', '编辑键盘', () => { this.panel = '键盘大小' })
      }
      this.oneHandRailButton(this.leftHand ? 'handRight' : 'handLeft', this.leftHand ? '切到右手' : '切到左手',
        () => session.setActorLeftHand(!this.leftHand))
      this.oneHandRailButton('handFull', '全键盘',
        () => session.exitOneHand())
    }.width(this.oneHandBlank()).height(this.body()).margin({ bottom: this.bottomBand() })
      .justifyContent(FlexAlign.SpaceAround).alignItems(HorizontalAlign.Center)
      .hitTestBehavior(HitTestMode.Transparent)
  }
  private finishFloatMove(): void {
    if (this.movePointer < 0) return
    this.movePointer = -1
    panelLayout.endMove()
  }
  private floatMoveTouch(e: TouchEvent): void {
    // HM-Q3：大小调整态面板静止（松手才 resize），工具栏移位必须让位，避免
    // 四边手柄拖动同时触发整窗 moveTo 与原生 resize 的叠加振荡。
    // HM-Fix-6 悬浮移位：按住顶部工具栏拖动整窗。仅 floating 生效；
    // displayX/displayY 是应用屏幕坐标系（单位 vp —— SDK TouchObject
    // 文档明确标注），原生窗口随 moveTo 移动不会漂移。切勿再除以 density：
    // 那会把位移缩小 density 倍（HM 复核修复）。
    if (this.mode !== 'floating' || this.cornerId >= 0 || this.panel === '键盘大小' ||
      e.type === TouchType.Cancel || e.touches.length > 1) {
      this.finishFloatMove()
      return
    }
    const touch = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.movePointer)
    if (!touch) {
      if (e.type === TouchType.Up && !e.touches.length) this.finishFloatMove()
      return
    }
    if (e.type === TouchType.Down && e.touches.length === 1) {
      if (this.movePointer >= 0 || !Number.isFinite(touch.displayX) || !Number.isFinite(touch.displayY)) return
      this.movePointer = touch.id
      this.moveDownX = touch.displayX
      this.moveDownY = touch.displayY
      this.moveLastX = touch.displayX
      this.moveLastY = touch.displayY
      panelLayout.beginMove()
      return
    }
    if (this.movePointer !== touch.id) return
    // Up can carry a final sample even when no active touches remain.
    if ((e.type === TouchType.Move || e.type === TouchType.Up) &&
      Number.isFinite(touch.displayX) && Number.isFinite(touch.displayY) &&
      (touch.displayX !== this.moveLastX || touch.displayY !== this.moveLastY)) {
      this.moveLastX = touch.displayX
      this.moveLastY = touch.displayY
      panelLayout.drag(touch.displayX - this.moveDownX, touch.displayY - this.moveDownY)
    }
    if (e.type === TouchType.Up) this.finishFloatMove()
  }
  private cornerId: number = -1
  private cornerEdge: string = ''
  private cornerStart: number[] = []
  private cornerTouch(edge: string, e: TouchEvent): void {
    e.stopPropagation()
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.cornerId)
    if (e.type === TouchType.Down) {
      if (!point || !Number.isFinite(point.displayX) || !Number.isFinite(point.displayY) ||
        this.cornerId >= 0 || this.movePointer >= 0) return
      const offset = panelLayout.floatingOffset()
      this.cornerId = point.id
      this.cornerEdge = edge
      // HM-R4: published width/height can still be 0/stale on the first
      // frame after show or a fold; starting from them made the first
      // corner move jump. Fall back to the layout's own floating bounds.
      const publishedW = this.keyboardWidth > 0 ? this.keyboardWidth + 12 : 0
      const publishedH = this.heightVp > 0 ? this.heightVp - this.extensionVp : 0
      this.cornerStart = [publishedW > 0 ? publishedW : panelLayout.floatingWidthVp(),
        publishedH > 0 ? publishedH : panelLayout.floatingHeightVp(), offset[0], offset[1],
        point.displayX, point.displayY]
      return
    }
    if (edge !== this.cornerEdge) return
    // A coalesced final Up may only identify the other finger. Never use
    // its coordinates, but release the resize lock once no touches remain.
    if (!point && e.type !== TouchType.Cancel) {
      if (e.type !== TouchType.Up || (e.touches?.length ?? e.changedTouches.length) > 0) return
    }
    const start = this.cornerStart
    if (e.type === TouchType.Cancel) {
      panelLayout.setFloatingBounds(start[0], start[1], start[2], start[3])
    } else if (point && Number.isFinite(point.displayX) && Number.isFinite(point.displayY)) {
      const bounds = panelLayout.floatingResize(edge, start[0], start[1], start[2], start[3],
        point.displayX - start[4], point.displayY - start[5])
      panelLayout.setFloatingBounds(bounds[0], bounds[1], bounds[2], bounds[3], e.type === TouchType.Up)
      this.lastCorner = bounds
    } else if (e.type === TouchType.Up && this.lastCorner.length > 0) {
      panelLayout.setFloatingBounds(this.lastCorner[0], this.lastCorner[1], this.lastCorner[2], this.lastCorner[3])
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      this.cornerId = -1
      this.cornerEdge = ''
      this.lastCorner = []
    }
  }
  private lastCorner: number[] = []
  @Builder floatingCorner(edge: string, right: boolean, bottom: boolean) {
    Stack() {
      Row().width('100%').height('100%').backgroundColor(Color.Transparent)
        .hitTestBehavior(HitTestMode.None)
    }.width(24).height(bottom ? 16 : 28)
      .position({ x: right ? '100%' : 0, y: bottom ? '100%' : 0 })
      .markAnchor({ x: right ? 24 : 0, y: bottom ? 16 : 0 })
      .hitTestBehavior(HitTestMode.Block).accessibilityText('拖动缩放悬浮键盘')
      .onTouch((e: TouchEvent) => this.cornerTouch(edge, e))
  }
  private openFloatingVoice(): void {
    if (!session.canOpenFloatingVoice()) return
    this.panel = ''
    panelLayout.select('voice')
  }
  @Builder floatingControls() {
    Row() {
      Row({ space: 4 }) {
        Stack() {
          ImeToolIcon({ glyph: 'floatRestore', iconSize: 13, foreground: ImeTheme.label })
        }.width(24).height(24).borderRadius(12).backgroundColor(ImeTheme.separator)
        Text('恢复至全屏').fontSize('12vp').minFontSize('9vp').maxFontSize('12vp').maxLines(1).fontColor(ImeTheme.secondary).layoutWeight(1)
      }.layoutWeight(1).height('100%').accessibilityGroup(true).accessibilityText('恢复至全屏')
        .onClick(() => { this.panel = ''; panelLayout.select('standard') })
      Stack({ alignContent: Alignment.Center }) {
        Row().width(48).height(4).borderRadius(2).backgroundColor(ImeTheme.secondary).opacity(0.38)
      }.width('26%').height('100%').accessibilityText('拖动悬浮键盘')
        .hitTestBehavior(HitTestMode.Block)
        .onTouch((e: TouchEvent) => this.floatMoveTouch(e))
      Row() {
        Stack() {
          ImeToolIcon({ glyph: 'standard', iconSize: 17, foreground: ImeTheme.label })
          Stack() {
            ImeToolIcon({ glyph: 'voice', iconSize: 7, foreground: ImeTheme.key })
          }.width(10).height(10).borderRadius(5).backgroundColor(ImeTheme.label).translate({ x: 5, y: 4 })
        }.width(24).height(24).borderRadius(12).backgroundColor(ImeTheme.separator)
      }.layoutWeight(1).height('100%').justifyContent(FlexAlign.End).accessibilityGroup(true)
        .accessibilityText('语音键盘').onClick(() => this.openFloatingVoice())
    // Outer 5vp plus 19vp keeps both actions clear of the 24vp corner grips.
    }.height(FLOAT_HANDLE_VP).width('100%').padding({ left: 19, right: 19 })
  }
  build() {
    // HM-Q4: the root Column keeps every existing modifier; the one-hand
    // rail is a Stack sibling OUTSIDE that Column so it paints/hits in
    // the padding band (the Column's own padding would clip it away).
    // Bottom anchoring keeps the typing surface stationary even when native
    // resize and ArkUI state publication arrive in different frames.
    Stack({ alignContent: this.rightInset > 0 ? Alignment.BottomEnd : Alignment.BottomStart }) {
    if (this.panel === '拍照输入') {
      Stack({ alignContent: Alignment.Center }) {
        Column() {
          PhotoInputPanel({ panel: $panel })
        }.width('94%').height('92%').constraintSize({ maxWidth: this.widePhotoHost ? 1120 : 720, maxHeight: 940 })
          .backgroundColor(ImeTheme.keyboard).borderRadius(20).clip(true)
      }.width('100%').height('100%').backgroundColor('#66000000').hitTestBehavior(HitTestMode.Default)
        .onAreaChange((_old: Area, area: Area) => {
          const width = Number(area.width)
          const height = Number(area.height)
          if (width > 0 && height > 0) this.widePhotoHost = width > height
        })
    } else {
    if (this.fixed()) {
      // Keep the native draft reserve but do not paint a blank extra toolbar during dictation.
      Row().width('100%').height(this.surfaceHeight() - (this.computerRecording() ? this.cardSlot() : 0))
        .backgroundColor(ImeTheme.keyboard)
        .hitTestBehavior(HitTestMode.None)
    }
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        if (this.mode === 'floating') this.floatingControls()
        Column() {
          if (this.computerTarget) {
            if (!this.computerRealtime) {
              ComputerDraftBar()
            }
          } else if (this.raisedPanel === '输入到电脑') {
            RemoteComputerPanel({ panel: $raisedPanel })
          } else if (this.raisedPanel === '润色') {
            // Separate branches so a direct switch retires the old request and preview.
            AssistantPanel({ panel: $raisedPanel, polish: true })
          } else if (this.raisedPanel === '翻译') {
            AssistantPanel({ panel: $raisedPanel, polish: false })
          }
        }.width('100%').height(this.cardSlot()).justifyContent(FlexAlign.End).clip(true)
          .visibility(this.computerRecording() ? Visibility.Hidden : Visibility.Visible)
        if (this.computerTarget) {
          ComputerInputBar()
            .visibility(this.computerRecording() ? Visibility.Hidden : Visibility.Visible)
        } else if (this.panel === '定制工具栏') {
          // HM-Fix-6：编辑态顶部条 = 实时预览（✕ / 已固定图标点按删除 / ✓）
          this.toolbarPreviewBar()
        } else if (this.mailHint && !this.inkDraft && this.mailVerified && this.mailConnected && !this.mailPassword &&
          ((!this.panel && !this.raisedPanel && this.phase === 'idle') || this.panel === '数字' || (this.panel === '符号' && !this.symbolMore))) {
          this.mailBar()
        } else if (this.nextWords.length > 0 && this.zh && !this.live && !this.inkDraft && !this.panel && !this.raisedPanel &&
          this.phase === 'idle' && this.mailVerified && this.mailConnected && !this.mailPassword && !this.inkWords.length) {
          this.nextWordBar()
        } else if (this.panel === '符号') {
          // 实机 xymore543/xyclose543：更多页无顶栏；首屏默认快捷条，
          // × 之后顶栏换回正常工具栏，首屏主体保留。
          if (this.symbolMore) {
            // 更多页：不渲染顶栏，正文补回顶栏高度占满（见下方正文高度分支）。
          } else {
            if (this.symbolStripHidden) {
              ImeHeaderBar({ panel: $panel, raiseHeight: this.raiseHeight(), raisedPanel: $raisedPanel, onStep: (direction: number) => this.stepMode(direction) })
            } else {
              ImeSymbolBar({ panel: $panel })
            }
          }
        } else if ((this.keyboard === '手写' || (this.letterMode === 'OverlayHandwriting' && !this.inkDraft && !this.raisedPanel)) && this.zh && !this.panel && this.inkWords.length > 0) {
          // HM-U3: handwriting candidates replace the toolbar at the top,
          // matching the pinyin candidate strip instead of appearing inside
          // the handwriting body beneath it.
          this.inkHeader()
        } else if (this.panel !== '剪贴板' && this.panel !== '表情') {
          ImeHeaderBar({ panel: $panel, toolSection: this.toolSection,
            openToolSection: (index: number) => {
              this.toolSwiper.changeIndex(index === 0 ? 0 : this.commonPages + index - 1, this.raisedDuration() > 0)
            }, raiseHeight: this.raiseHeight(), raisedPanel: $raisedPanel, onStep: (direction: number) => this.stepMode(direction) })
        }
        Stack({ alignContent: Alignment.TopStart }) {
          Column() {
          if (this.panel === '候选') {
            ImeExpandedCandidates({ panel: $panel })
          } else if (this.panel === '工具') {
            ImeFunctionPanels({ panel: $panel, raisedPanel: $raisedPanel, toolSwiper: this.toolSwiper,
              onToolPage: (section: number, count: number) => { this.commonPages = count; this.toolSection = section },
              keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (this.panel === '表情') {
            // Keep interactive tabs inside the Stack; only the background extends below it.
            ImeEmojiPanel({ panel: $panel, outerLeft: 5 + this.leftInset + this.sidePad(), outerRight: 5 + this.rightInset + this.sidePad() })
          } else if (['数字', '符号'].includes(this.panel)) {
            // Android keeps the symbol page open until × closes it; the page never
            // carries a lock toggle, so it is always sticky.
            ImeSymbolKeyboard({ panel: $panel, h: this.keyHeight(),
              onMailHint: (visible: boolean) => {
                if (visible && !this.computerTarget && !this.raisedPanel && !this.inkDraft) this.panel = ''
                this.mailHint = visible && !this.computerTarget && !this.raisedPanel && !this.inkDraft
              } })
          } else if (!this.computerTarget && ((this.panel !== '键盘大小' && this.panel !== '') || (this.keyboard === '手写' && this.zh))) {
            ImeFunctionPanels({ panel: $panel, raisedPanel: $raisedPanel, shortVoice: this.contentHeight() < 224, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (!this.computerTarget && this.keyboard === '笔画键盘' && this.zh) {
            ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '九键' && this.zh) {
            ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else {
            ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers(),
              onMailAt: () => { this.mailHint = this.mailVerified && this.mailConnected && !this.mailPassword && !this.raisedPanel && !this.panel && this.phase === 'idle' },
              onAssistant: (name: string) => { this.raisedPanel = this.raisedPanel === name ? '' : name } })
          }
          // 符号更多页撤掉了顶栏，正文补回 HEADER_HEIGHT 占满整窗。
          }.height('100%').width('100%').justifyContent(this.panel === '表情' ? FlexAlign.Start : FlexAlign.Center).clip(this.panel !== '' && !['数字', '符号', '表情'].includes(this.panel))
          .onTouch((event: TouchEvent) => { if (event.type === TouchType.Down && this.mailHint) this.clearMailHint() })
          if (this.computerTarget && this.computerExpanded && this.computerChoices.length > 0) {
            ImeChoiceGrid({ expanded: $computerExpanded, computer: true, words: this.computerChoices,
              epoch: this.computerChoiceEpoch, revision: this.computerChoiceRevision, more: this.computerHasMore })
          } else if (!this.computerTarget && this.inkExpanded && this.zh && !this.panel && this.inkWords.length > 0 &&
            (this.keyboard === '手写' || (this.letterMode === 'OverlayHandwriting' && !this.inkDraft && !this.raisedPanel))) {
            ImeChoiceGrid({ expanded: $inkExpanded, words: this.inkWords, selected: this.selectedInk, revision: this.inkBatch,
              pickInk: (word: string, index: number) => this.pickInk(word, index) })
          }
          // HM-Fix-6 大小调整覆盖层：直接叠在真实键盘上（半透明 + 四边拖拽），
          // 不再占用整页替换键盘；真实键盘在其下随 PanelLayout 实时缩放。
          if (this.panel === '键盘大小') {
            ImeKeyboardResizeOverlay({ panel: $panel,
              onPreview: (body: number, bottom: number, room: number) => this.previewResize(body, bottom, room) })
          }
        // 更多页的分类栏也必须在外层触控范围内。
        }.height(this.contentHeight() + (!this.computerTarget && this.panel === '符号' && this.symbolMore ? HEADER_HEIGHT : 0)).width('100%')

        // HM-R3: 距底留白带——固定形态键盘被 bottomOffset 抬升时，窗口底部
        // 这条透明带占高，使键盘真实上移（留白不接收输入，键区不变形）。
        // .height(0) 时无布局副作用；悬浮/语音形态恒 0。
        if (this.bottomBand() > 0) {
          Column().width('100%').height(this.bottomBand())
            .backgroundColor(this.panel === '表情' ? ImeTheme.keyboard : Color.Transparent)
        }
      }
    }.width('100%').height(this.mode === 'voice' ? '100%' : this.surfaceHeight() + this.raiseHeight())
    // Single-hand edge (spec G1 #1.6): PanelLayout publishes the pad that
    // keeps the narrowed keyboard at the chosen edge; the base 5vp is the
    // ordinary content margin in every other form.
    .padding(this.mode === 'voice' ? 0 : { left: 5 + this.leftInset + this.sidePad(), right: 5 + this.rightInset + this.sidePad() })
    // The pinyin pill floats up into the reserved raise band at the very top
    // of the panel (PanelLayout sized the window for it), so keys and the
    // candidate strip keep their exact positions with or without a draft.
    // Floating voice window (Android Mochi V2): fully transparent shell,
    // only the centred mic row paints. Typing surfaces keep the panel tint.
    // HM-Q3 悬浮键盘四周圆角：外层容器统一 22vp 圆角 + 裁剪 + 柔和阴影
    // （固定/单手全宽窗口阴影被相邻面盖住、无视觉副作用）。
    .backgroundColor(this.mode === 'floating' ? ImeTheme.keyboard : Color.Transparent)
    .borderRadius(this.mode === 'floating' ? 22 : 0).clip(true)
    .shadow(this.mode === 'floating' ? { radius: 24, color: ImeTheme.shadow, offsetY: 6, offsetX: 0 } : { radius: 0, color: Color.Transparent, offsetY: 0, offsetX: 0 })
    if (this.showOneHandRail()) this.oneHandRail()
    // Both routes paint above the padded keyboard. Keep its original pointer owner mounted.
    if (this.recordingOverlay()) {
      Stack() {
        // Block new touches through empty space without blocking the action buttons above it.
        Column().width('100%').height('100%').backgroundColor(ImeTheme.keyboard).hitTestBehavior(HitTestMode.Block)
        if (this.computerRecording()) {
          ImeComputerVoice({ phase: this.computerVoicePhase, surfaceHeight: this.recordingHeight(), holdLift: this.recordingLift() })
        } else {
          ImeVoice({ panel: $panel, holdLift: this.recordingLift(), holdHeight: this.recordingHeight(),
            shortSurface: this.recordingHeight() < 224 })
        }
      }.width('100%').height(this.recordingHeight() + Math.min(1, this.bottomBand()))
        .translate({ y: -this.recordingLift() }).hitTestBehavior(HitTestMode.Default)
    }
    if (this.mode === 'floating' && !this.panel && !this.raisedPanel) {
      this.floatingCorner('top-left', false, false)
      this.floatingCorner('top-right', true, false)
      this.floatingCorner('bottom-left', false, true)
      this.floatingCorner('bottom-right', true, true)
    }
    }
    }.width('100%').height('100%')
    .backgroundColor(Color.Transparent)
    .clip(true)
  }
}

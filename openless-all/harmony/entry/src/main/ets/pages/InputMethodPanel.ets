import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'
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
import { ImeEmojiPanel } from '../components/ime/ImeEmojiPanel'
import { ImeFunctionPanels, ImeKeyboardResizeOverlay, ImeVoice, AssistantPanel, RemoteComputerPanel } from '../components/ime/ImeFunctionPanels'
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
  @State @Watch('onKeyboardChange') keyboard: string = '全键'
  // HM-U3: shared handwriting choice row (published by ImeInk), rendered in
  // the top toolbar slot so candidates replace the toolbar exactly like the
  // pinyin candidate strip does.
  @LocalStorageProp('inkCandidates') inkWords: string[] = []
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
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('chinese') @Watch('onKeyboardChange') zh: boolean = true
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('voicePhase') @Watch('review') phase: string = 'idle'
  // The tool grid replaces the keyboard, never the independently mounted card.
  @State @Watch('syncRaisedCard') raisedPanel: string = ''
  // HM-Fix-6 工具栏编辑草稿：顶部真实工具栏就是预览条，草稿归这里持有，
  // 与下方 ImeToolbarEditor 网格共享同一份 @Link 链路。
  @State toolbarDraftSlots: string[] = []
  @State toolbarDraftTools: string[] = []
  // HM-Fix-6 悬浮窗拖动移位：按住顶部工具栏拖动整窗（PanelLayout.beginMove/drag/endMove 持久化 x/y）。
  private movePointer: number = -1
  private moveDownX: number = 0
  private moveDownY: number = 0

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
  private surfaceApplied: boolean = false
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
    this.initToolbarDraft()
    this.syncKeyboard()
    this.syncRaisedCard()
  }
  aboutToDisappear(): void {
    this.unbindHostKeyboard()
    inputSession.unbindPresentationFrame()
  }
  /** HM-U3: leaving the Chinese handwriting surface must not leave its old
   * choice row visible behind another keyboard's toolbar. */
  private onKeyboardChange(): void {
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
  private panelChanged(): void {
    if (this.panel === '定制工具栏') this.initToolbarDraft()
    if (this.panel && !['工具', '候选', '数字', '符号'].includes(this.panel)) this.raisedPanel = ''
    if (this.panel !== '键盘大小' && this.previewBody >= 0) {
      this.clearPreview()
      this.syncRaisedCard()
    }
  }
  private syncRaisedCard(): void {
    void panelLayout.setExtensionHeight(raisedExtensionHeight(this.raisedPanel))
  }
  private syncKeyboard(): void {
    // Experimental T9 config only overrides the 26-key surface; it must
    // never pull a stroke default back into pinyin mid-focus.
    if (this.live && this.pro && this.keyboard === '全键') {
      this.keyboard = session.actorProConfig().t9 ? '九键' : '全键'
    }
  }
  private resize(): void { panelLayout.refresh() }
  private reset(): void { this.raisedPanel = ''; this.panel = ''; this.surfaceApplied = false; this.syncDefaultSurface() }
  private syncDefaultSurface(): void {
    // Apply the persisted default once per editor focus (spec G1 #1.7):
    // the value arrives asynchronously from InputSession's settings load,
    // so the watcher re-fires until it has been consumed. A surface the
    // user picked in-keyboard during this session is left alone.
    if (this.surfaceApplied) return
    this.surfaceApplied = true
    if (!this.zh) return
    if (this.defaultSurface === 'stroke') this.keyboard = '笔画键盘'
    else if (this.defaultSurface === 'pinyin9') this.keyboard = '九键'
    else this.keyboard = '全键'
  }
  // Android swipeInputMode(): STROKE -> CLIPBOARD -> ENGLISH, clamped at both ends.
  private modeIndex(): number {
    if (!this.zh) return 2
    if (this.keyboard === '笔画键盘') return 0
    if (this.panel === '剪贴板') return 1
    return -1
  }
  private stepMode(direction: number): void {
    const current = this.modeIndex()
    const next = Math.max(0, Math.min(2, current < 0 ? (direction > 0 ? 1 : 0) : current + direction))
    if (next === 0) {
      this.panel = ''
      this.keyboard = '笔画键盘'
      if (!this.zh) session.toggleLanguage()
    } else if (next === 1) {
      this.panel = '剪贴板'
    } else {
      this.panel = ''
      this.keyboard = '全键'
      if (this.zh) session.toggleLanguage()
    }
  }
  private review(): void {
    // Any live voice phase (starting/recording/processing) shows the voice
    // page immediately — including hold-to-talk from the space bar, which
    // previously recorded invisibly behind the keyboard.
    if (['starting', 'recording', 'processing', 'outcome_unknown'].includes(this.phase)) {
      if (this.panel !== '语音') this.panel = '语音'
      return
    }
    if (this.phase === 'review' || this.phase === 'preview_only') {
      // Auto-commit can pass through review synchronously. Don't replace the
      // keyboard for it, but do show genuine manual review / preview.
      Promise.resolve().then(() => {
        if (this.phase === 'review' || this.phase === 'preview_only') this.panel = '语音'
      })
      return
    }
    // Voice finished (inserted / cancelled / failed): leave the voice page
    // and return to the previous keyboard.
    if (this.phase === 'idle' && this.panel === '语音') this.panel = ''
  }
  private voiceHoldUp: boolean = false
  private rootTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) { this.voiceHoldUp = false; return }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.voiceHoldUp) return
      this.voiceHoldUp = true
      session.releaseVoiceHold()
    }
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
  private contentHeight(): number {
    return this.body() + (this.panel === '候选' ? CANDIDATE_HEIGHT : (this.panel === '剪贴板' ? HEADER_HEIGHT : 0))
  }
  private cardSlot(): number {
    return Math.min(this.extensionVp, raisedExtensionHeight(this.raisedPanel))
  }
  private raiseHeight(): number {
    // Borrow the native window's existing transparent reserve, never key space.
    if (!this.fixed() || this.raisedPanel || this.panel || (this.keyboard === '手写' && this.zh && this.inkWords.length > 0)) return 0
    // The fixed body already excludes the full tail (8vp + preedit).
    // Reuse it for hit testing without resizing the native window.
    return this.tail()
  }
  private surfaceHeight(): number {
    const content = this.body() + HEADER_HEIGHT + this.bottomBand() + this.cardSlot()
    // The safe area is a real spacer below the keys, not a top margin.
    return this.fixed() ? content : content + this.tail()
  }
  private clearPreview(): void {
    this.previewRevision++
    this.previewBody = -1
    this.previewBottom = -1
  }
  private previewResize(body: number, bottom: number, headroom: number): void {
    const revision = ++this.previewRevision
    if (body >= 0) {
      this.previewBody = body
      this.previewBottom = bottom
      // Reserve upward travel once, never resize the native window per move.
      if (headroom > 0) void panelLayout.setExtensionHeight(headroom)
      return
    }
    // Keep the last absolute preview until the queued height/offset writes land.
    void panelLayout.setExtensionHeight(0).then(() => panelLayout.refresh()).then(() => {
      if (revision === this.previewRevision) this.clearPreview()
    })
  }
  private numbers(): boolean {
    // A card or drag reserve must not create an extra key row.
    const available = this.body() + HEADER_HEIGHT + 8 - (this.fixed() ? 0 : PREEDIT_HEIGHT + 30 - FLOAT_HANDLE_VP)
    return this.digits && available >= 240 && (this.previewBody >= 0 || this.fits)
  }
  // HM-Fix-7: the emoji page grows by the reserved bottom band so its
  // surface reaches the window's bottom edge (the host Column is clipped
  // off for 表情, so the extra height is not cut). 0 in floating form.
  private emojiExtend(): number { return this.mode === 'floating' ? 0 : Math.max(0, this.inset) }
  // Android splits the letter grid into equal rows, so an enabled number row is a
  // full key row instead of a short strip. The numeric layer also has five rows.
  private rows(qwerty: boolean): number {
    if (this.panel === '数字') return 5
    return qwerty && this.numbers() ? 5 : 4
  }
  private keyHeight(qwerty: boolean = false): number {
    // The qwerty column also holds the optional number row, so it owns one more gutter.
    const gaps = qwerty && this.numbers() ? 24 : this.panel === '数字' ? 24 : 18
    // Android lets the grid fill the body; only clamp absurd values on tablets.
    return Math.max(12, Math.min(64, (this.body() - gaps) / this.rows(qwerty)))
  }
  @Builder toolbarPreviewSlot(id: string) {
    // HM-Q5：固定槽位单元——38vp 圆钮（与真实工具栏一致）+ 图标
    // ImeMetrics.TOOLBAR_ICON（25vp），左上角（Start/Top）叠圆形「−」
    // 角标（红色，呼应「删除」语义）；整格点击即从草稿删除。角标定位
    // 偏出格外（-5,-5），但不扩大触摸目标：点击落在整格，角标
    // HitTestMode.None 不单独拦截触摸。
    Stack() {
      Stack({ alignContent: Alignment.Center }) {
        ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON })
      }.width(38).height(38)
      Text('−').fontSize('13vp').fontColor(Color.White).fontWeight(FontWeight.Bold)
        .width(17).height(17).borderRadius(8.5).textAlign(TextAlign.Center)
        .backgroundColor(ImeTheme.error)
        .position({ x: -5, y: -5 }).hitTestBehavior(HitTestMode.None)
    }.width(38).height(38)
    .transition(TransitionEffect.OPACITY.combine(TransitionEffect.scale({ x: 0.6, y: 0.6 })))
    .accessibilityText(imeToolLabel(id) + '，点按从工具栏删除')
    .onClick(() => this.removeToolbarSlot(id))
  }
  @Builder toolbarPreviewBar() {
    // HM-Fix-6 / HM-Q5 工具栏编辑：顶部真实工具栏本身就是实时预览条——
    // 最左 ✕ 取消、最右 ✓ 确认，中间实时显示当前草稿已固定项，每项左上角
    // 带圆形「−」角标、点击即删除（只改草稿，确认才落盘；删除在
    // animateTo 内改草稿 + .transition() 平滑收起/位移）。空槽仍占位
    // 「＋」显示槽位总数（4），与下方网格的增删动画不冲突。高度与正常
    // 工具栏一致（54vp 带），编辑态不触发任何槽位功能。
    Row() {
      Stack({ alignContent: Alignment.Center }) {
        Text('✕').fontSize('16vp').fontColor(ImeTheme.label)
      }.width(38).height(38)
        .accessibilityText('取消工具栏编辑').onClick(() => this.cancelToolbarEdit())
      // Match the four stable positions in the normal header.
      Row() {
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
          }.layoutWeight(1).height(38)
        }, (index: number) => `draft-cell-${index}-${index < this.toolbarDraftSlots.length ? this.toolbarDraftSlots[index] : 'empty'}`)
      }.layoutWeight(1)
      Stack({ alignContent: Alignment.Center }) {
        Text('✓').fontSize('16vp').fontColor(Color.White)
      }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.accent)
        .accessibilityText('确认工具栏编辑').onClick(() => this.confirmToolbarEdit())
    }.height(54).width('100%').padding({ left: 12, right: 12 })
    .alignItems(VerticalAlign.Center)
  }
  // HM-Q4: the blank band PanelLayout padded on the non-keyboard edge.
  // 靠右单手（leftInset>0）留白在左，靠左单手留白在右；非单手为 0。
  /** HM-U3: top handwriting candidate strip. Same 54vp header slot as the
   * toolbar; taps replace the auto-committed glyph with the chosen word. */
  @Builder inkHeader() {
    Row() {
      Scroll() {
        Row({ space: 2 }) {
          ForEach(this.inkWords, (word: string, index: number) => {
            Text(word).fontSize('18vp').fontColor(index === 0 ? ImeTheme.blue : ImeTheme.label)
              .textAlign(TextAlign.Center).maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .height(34).constraintSize({ minWidth: 42 })
              .padding({ left: 12, right: 12 })
              .backgroundColor(index === 0 ? ImeTheme.elevated : Color.Transparent).borderRadius(8)
              .accessibilityText('手写候选 ' + word)
              .onClick(() => session.replaceInk(word))
          }, (word: string, index: number) => `ink:${index}:${word}`)
        }.height('100%').alignItems(VerticalAlign.Center)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        .align(Alignment.Start).width('100%').height(CANDIDATE_HEIGHT)
    }.height(HEADER_HEIGHT).width('100%').padding({ left: 12, right: 12 })
      .alignItems(VerticalAlign.Center)
  }
  private oneHandBlank(): number {
    return this.mode === 'onehand' ? Math.max(this.leftInset, this.rightInset) : 0
  }
  private showOneHandRail(): boolean { return this.oneHandBlank() > 56 }
  @Builder oneHandRailButton(icon: ResourceStr, label: string, action: () => void) {
    Column({ space: 3 }) {
      Image(icon).width(22).height(22).objectFit(ImageFit.Contain)
      Text(label).fontSize(11).fontColor(ImeTheme.label).textAlign(TextAlign.Center).maxLines(1)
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
        this.oneHandRailButton($r('app.media.ime_keyboard'), '编辑键盘', () => { this.panel = '键盘大小' })
      }
      this.oneHandRailButton($r('app.media.ime_switch'), this.leftHand ? '切到右手' : '切到左手',
        () => session.setActorLeftHand(!this.leftHand))
      this.oneHandRailButton($r('app.media.ime_standard'), '全键盘',
        () => session.exitOneHand())
    }.width(this.oneHandBlank()).height(this.body()).margin({ bottom: this.bottomBand() })
      .justifyContent(FlexAlign.SpaceAround).alignItems(HorizontalAlign.Center)
      .hitTestBehavior(HitTestMode.Transparent)
  }
  private floatMoveTouch(e: TouchEvent): void {
    // HM-Q3：大小调整态面板静止（松手才 resize），工具栏移位必须让位，避免
    // 四边手柄拖动同时触发整窗 moveTo 与原生 resize 的叠加振荡。
    // HM-Fix-6 悬浮移位：按住顶部工具栏拖动整窗。仅 floating 生效；
    // displayX/displayY 是应用屏幕坐标系（单位 vp —— SDK TouchObject
    // 文档明确标注），原生窗口随 moveTo 移动不会漂移。切勿再除以 density：
    // 那会把位移缩小 density 倍（HM 复核修复）。
    if (this.mode !== 'floating' || this.cornerId >= 0 || this.panel === '键盘大小' || e.type === TouchType.Cancel) {
      if (this.movePointer >= 0) panelLayout.endMove()
      this.movePointer = -1
      return
    }
    const touch = e.changedTouches[0]
    if (!touch) return
    if (e.type === TouchType.Down && e.touches.length === 1) {
      this.movePointer = touch.id
      this.moveDownX = touch.displayX
      this.moveDownY = touch.displayY
      panelLayout.beginMove()
      return
    }
    if (this.movePointer !== touch.id) return
    if (e.type === TouchType.Move) {
      panelLayout.drag(touch.displayX - this.moveDownX, touch.displayY - this.moveDownY)
    } else if (e.type === TouchType.Up) {
      this.movePointer = -1
      panelLayout.endMove()
    }
  }
  private cornerId: number = -1
  private cornerEdge: string = ''
  private cornerStart: number[] = []
  private cornerTouch(edge: string, e: TouchEvent): void {
    e.stopPropagation()
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.cornerId)
    if (e.type === TouchType.Down) {
      if (!point || this.cornerId >= 0 || this.movePointer >= 0) return
      const offset = panelLayout.floatingOffset()
      this.cornerId = point.id
      this.cornerEdge = edge
      this.cornerStart = [this.keyboardWidth + 12, this.heightVp - this.extensionVp, offset[0], offset[1],
        point.displayX, point.displayY]
      return
    }
    if (edge !== this.cornerEdge || (!point && e.changedTouches.length && e.type !== TouchType.Cancel)) return
    const start = this.cornerStart
    if (e.type === TouchType.Cancel) {
      panelLayout.setFloatingBounds(start[0], start[1], start[2], start[3])
    } else if (point) {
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
      Row().width(11).height(11).borderColor(ImeTheme.secondary)
        .borderWidth({ left: right ? 0 : 2, right: right ? 2 : 0, top: bottom ? 0 : 2, bottom: bottom ? 2 : 0 })
        .hitTestBehavior(HitTestMode.None)
    }.width(24).height(bottom ? 16 : 28)
      .position({ x: right ? '100%' : 0, y: bottom ? '100%' : 0 })
      .markAnchor({ x: right ? 24 : 0, y: bottom ? 16 : 0 })
      .hitTestBehavior(HitTestMode.Block).accessibilityText('拖动缩放悬浮键盘')
      .onTouch((e: TouchEvent) => this.cornerTouch(edge, e))
  }
  @Builder floatingControls() {
    Row() {
      Text('语音').fontSize('13vp').fontColor(ImeTheme.label).height('100%').layoutWeight(1)
        .textAlign(TextAlign.Center).onClick(() => { this.panel = ''; panelLayout.select('voice') })
      Stack({ alignContent: Alignment.Center }) {
        Row().width(48).height(4).borderRadius(2).backgroundColor(ImeTheme.secondary)
      }.layoutWeight(1).height('100%').accessibilityText('拖动悬浮键盘')
        .onTouch((e: TouchEvent) => this.floatMoveTouch(e))
      Text('恢复至全屏').fontSize('13vp').fontColor(ImeTheme.label).height('100%').layoutWeight(1)
        .textAlign(TextAlign.Center).onClick(() => { this.panel = ''; panelLayout.select('standard') })
    }.height(FLOAT_HANDLE_VP).width('100%')
  }
  build() {
    // HM-Q4: the root Column keeps every existing modifier; the one-hand
    // rail is a Stack sibling OUTSIDE that Column so it paints/hits in
    // the padding band (the Column's own padding would clip it away).
    // Bottom anchoring keeps the typing surface stationary even when native
    // resize and ArkUI state publication arrive in different frames.
    Stack({ alignContent: this.rightInset > 0 ? Alignment.BottomEnd : Alignment.BottomStart }) {
    if (this.fixed()) {
      Row().width('100%').height(this.surfaceHeight()).backgroundColor(ImeTheme.keyboard)
        .hitTestBehavior(HitTestMode.None)
    }
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        if (this.mode === 'floating') this.floatingControls()
        if (this.raisedPanel) {
          Column() {
            if (this.raisedPanel === '输入到电脑') {
              RemoteComputerPanel({ panel: $raisedPanel })
            } else {
              AssistantPanel({ panel: $raisedPanel, polish: this.raisedPanel === '润色' })
            }
          }.width('100%').height(this.cardSlot()).clip(true)
        }
        if (this.panel === '定制工具栏') {
          // HM-Fix-6：编辑态顶部条 = 实时预览（✕ / 已固定图标点按删除 / ✓）
          this.toolbarPreviewBar()
        } else if (this.panel === '符号') {
          ImeSymbolBar({ panel: $panel })
        } else if (this.keyboard === '手写' && this.zh && !this.panel && this.inkWords.length > 0) {
          // HM-U3: handwriting candidates replace the toolbar at the top,
          // matching the pinyin candidate strip instead of appearing inside
          // the handwriting body beneath it.
          this.inkHeader()
        } else if (this.panel !== '剪贴板') {
          ImeHeaderBar({ panel: $panel, raiseHeight: this.raiseHeight(), raisedPanel: $raisedPanel, onStep: (direction: number) => this.stepMode(direction) })
        }
        Stack({ alignContent: Alignment.TopStart }) {
          Column() {
          if (this.panel === '候选') {
            ImeExpandedCandidates({ panel: $panel })
          } else if (this.panel === '工具') {
            ImeFunctionPanels({ panel: $panel, raisedPanel: $raisedPanel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (this.panel === '表情') {
            // HM-Fix-7: hand the actually-applied outer insets down so the
            // emoji page can span edge to edge, and grow it by the reserved
            // bottom band so it paints to the window's bottom edge
            // (see ImeEmojiPanel / emojiExtend below).
            ImeEmojiPanel({ panel: $panel, outerLeft: 5 + this.leftInset + this.sidePad(), outerRight: 5 + this.rightInset + this.sidePad() })
          } else if (['数字', '符号'].includes(this.panel)) {
            // Android keeps the symbol page open until × closes it; the page never
            // carries a lock toggle, so it is always sticky.
            ImeSymbolKeyboard({ panel: $panel, h: this.keyHeight() })
          } else if ((this.panel !== '键盘大小' && this.panel !== '') || (this.keyboard === '手写' && this.zh)) {
            ImeFunctionPanels({ panel: $panel, raisedPanel: $raisedPanel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (this.keyboard === '笔画键盘' && this.zh) {
            ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '九键' && this.zh) {
            ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else {
            ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
          }
          }.height(this.panel === '表情' ? this.body() + this.emojiExtend() : this.contentHeight()).width('100%').justifyContent(this.panel === '表情' ? FlexAlign.Start : FlexAlign.Center).clip(this.panel !== '' && !['数字', '符号', '表情'].includes(this.panel))
          // HM-Fix-6 大小调整覆盖层：直接叠在真实键盘上（半透明 + 四边拖拽），
          // 不再占用整页替换键盘；真实键盘在其下随 PanelLayout 实时缩放。
          if (this.panel === '键盘大小') {
            ImeKeyboardResizeOverlay({ panel: $panel,
              onPreview: (body: number, bottom: number, room: number) => this.previewResize(body, bottom, room) })
          }
        }.height(this.contentHeight()).width('100%')
        // HM-R3: 距底留白带——固定形态键盘被 bottomOffset 抬升时，窗口底部
        // 这条透明带占高，使键盘真实上移（留白不接收输入，键区不变形）。
        // .height(0) 时无布局副作用；悬浮/语音形态恒 0。
        if (this.bottomBand() > 0) {
          Column().width('100%').height(this.bottomBand()).backgroundColor(Color.Transparent)
        }
      }
    }.width('100%').height(this.mode === 'voice' ? '100%' : this.surfaceHeight() + this.raiseHeight())
    // Single-hand edge (spec G1 #1.6): PanelLayout publishes the pad that
    // keeps the narrowed keyboard at the chosen edge; the base 5vp is the
    // ordinary content margin in every other form.
    .padding({ left: 5 + this.leftInset + this.sidePad(), right: 5 + this.rightInset + this.sidePad() })
    .onTouch((e: TouchEvent) => this.rootTouch(e))
    // The pinyin pill floats up into the reserved raise band at the very top
    // of the panel (PanelLayout sized the window for it), so keys and the
    // candidate strip keep their exact positions with or without a draft.
    // Floating voice window (Android Mochi V2): fully transparent shell,
    // only the centred mic row paints. Typing surfaces keep the panel tint.
    // HM-Q3 悬浮键盘四周圆角：外层容器统一 16vp 圆角 + 裁剪 + 柔和阴影
    // （固定/单手全宽窗口阴影被相邻面盖住、无视觉副作用）。
    .backgroundColor(this.mode === 'floating' ? ImeTheme.keyboard : Color.Transparent)
    .borderRadius(this.mode === 'floating' ? 16 : 0).clip(true)
    .shadow(this.mode === 'floating' ? { radius: 24, color: ImeTheme.shadow, offsetY: 6, offsetX: 0 } : { radius: 0, color: Color.Transparent, offsetY: 0, offsetX: 0 })
    if (this.showOneHandRail()) this.oneHandRail()
    if (this.mode === 'floating' && !this.panel && !this.raisedPanel) {
      this.floatingCorner('top-left', false, false)
      this.floatingCorner('top-right', true, false)
      this.floatingCorner('bottom-left', false, true)
      this.floatingCorner('bottom-right', true, true)
    }
    }.width('100%').height('100%')
    .backgroundColor(Color.Transparent)
    .clip(true)
  }
}

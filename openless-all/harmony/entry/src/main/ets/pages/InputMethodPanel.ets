import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'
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
import { panelLayout, BOTTOM_SAFE_INSET_VP, raisedExtensionHeight } from '../inputmethod/PanelLayout'
import { HEADER_HEIGHT, CANDIDATE_HEIGHT } from '../inputmethod/KeyboardMetrics'
import { imeStorage } from '../inputmethod/InputSession'

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State @Watch('syncRaisedCard') panel: string = ''
  @State @Watch('onKeyboardChange') keyboard: string = '全键'
  // HM-U3: shared handwriting choice row (published by ImeInk), rendered in
  // the top toolbar slot so candidates replace the toolbar exactly like the
  // pinyin candidate strip does.
  @LocalStorageProp('inkCandidates') inkWords: string[] = []
  // HM-Q6: native panel height INCLUDING the raised extension, published by
  // PanelLayout. The ArkUI slot height must mirror THIS (the window), not
  // the requested card height — otherwise slot and window disagree for a
  // frame and body()/keyHeight() jump at animation end.
  @LocalStorageProp('keyboardPanelActualHeight') heightVp: number = 314
  @LocalStorageProp('keyboardExtensionHeight') extensionVp: number = 0
  @LocalStorageProp('keyboardBottomSafeInset') inset: number = BOTTOM_SAFE_INSET_VP
  // HM-R3: 距屏幕底边的留白带 (vp，PanelLayout 发布)——固定形态窗口底部
  // 的透明带高度，与 inset 并列计入 host Column，使下边手柄抬升键盘时
  // 按键真实上移而不是被压缩；悬浮形态为 0（整窗以距底锚定）。
  @LocalStorageProp('keyboardBottomOffset') bottomOff: number = 0
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('chinese') @Watch('onKeyboardChange') zh: boolean = true
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('voicePhase') @Watch('review') phase: string = 'idle'
  // Raised-card animation state (HM-Fix-2): the native window grows by the
  // full target height immediately (PanelLayout), but the card itself
  // animates height 0 -> target and opacity 0 -> 1 inside that already-grown
  // window, so open/close never jumps the toolbar or the keyboard. A
  // closing card stays mounted (raisedPanel) until the fade completes.
  @State raisedHeight: number = 0
  @State raisedOpacity: number = 0
  @State raisedPanel: string = ''
  // HM-Fix-6 工具栏编辑草稿：顶部真实工具栏就是预览条，草稿归这里持有，
  // 与下方 ImeToolbarEditor 网格共享同一份 @Link 链路。
  @State toolbarDraftSlots: string[] = []
  @State toolbarDraftTools: string[] = []
  // HM-Fix-6 悬浮窗拖动移位：按住顶部工具栏拖动整窗（PanelLayout.beginMove/drag/endMove 持久化 x/y）。
  private moveActive: boolean = false
  private moveDownX: number = 0
  private moveDownY: number = 0
  // 悬浮窗经 onAreaChange 回报的 fitted 高度（vp），喂给 body()/keyHeight()。
  @State fittedHeightVp: number = 0
  private raisedAnim: number = 0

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
  aboutToAppear(): void {
    imeStorage.setOrCreate('inkCandidates', [] as string[])
    this.initToolbarDraft(); this.syncKeyboard(); this.raisedPanel = this.panel; this.raisedHeight = raisedExtensionHeight(this.panel); this.raisedOpacity = this.raisedHeight > 0 ? 1 : 0; this.syncRaisedCard() }
  /** HM-U3: leaving the Chinese handwriting surface must not leave its old
   * choice row visible behind another keyboard's toolbar. */
  private onKeyboardChange(): void {
    if (!(this.keyboard === '手写' && this.zh)) {
      imeStorage.setOrCreate('inkCandidates', [] as string[])
    }
  }
  /**
   * Translation / polish / computer-input protrude UP as a raised card
   * above the candidate strip (Android RaisedKeyboardHost parity): the
   * native window grows by the card height while the keyboard and toolbar
   * below stay fully visible and typable. Closing releases the height.
   */
  private initToolbarDraft(): void {
    const stored: string[] = imeStorage.get<string[]>('toolbarActions') || []
    this.toolbarDraftSlots = stored.filter((id: string) => id !== '').slice()
    this.toolbarDraftTools = session.imeToolOrder()
  }
  private removeToolbarSlot(id: string): void {
    // HM-Q5：删槽在 animateTo 内改草稿，配合槽位 .transition() 做平滑
    // 收起/位移过渡（减动效时 raisedDuration() 为 0，瞬时完成）。
    this.getUIContext().animateTo({ duration: this.raisedDuration(), curve: Curve.EaseOut }, () => {
      this.toolbarDraftSlots = this.toolbarDraftSlots.filter((item: string) => item !== id)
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
  /** HM-R3: 翻译/润色/输入到电脑的 raised 卡活体来源——当前面板是三者之一，
   * 或仅被工具页临时覆盖时仍以 raisedPanel 为准。点 OpenLess 图标展开工具页
   * 只多一页覆盖，不得自动收起当前翻译/润色条（raisedPanel 全程不卸载）。 */
  private raisedSource(): string {
    if (['翻译', '润色', '输入到电脑'].includes(this.panel)) return this.panel
    if (this.panel === '工具' && ['翻译', '润色', '输入到电脑'].includes(this.raisedPanel)) return this.raisedPanel
    return ''
  }
  private syncRaisedCard(): void {
    // Entering the toolbar editor must snapshot the persisted slots anew
    // (cancel rolls back to them via initToolbarDraft): without this, a
    // cancelled draft survives in @State and the preview bar / catalogue
    // reopen showing edits the user already discarded.
    if (this.panel === '定制工具栏') this.initToolbarDraft()
    // HM-R3: 工具页覆盖 raised 卡时不触发任何收起/重启动画（卡片原样常驻）。
    if (this.panel === '工具' && ['翻译', '润色', '输入到电脑'].includes(this.raisedPanel)) return
    const targetPanel: string = this.panel
    const target: number = raisedExtensionHeight(targetPanel)
    const anim: number = ++this.raisedAnim
    if (target > 0) {
      // HM-Q6: grow the native window FIRST and mount the slot only after
      // the resize lands (extensionVp published). Mounting before would
      // let body() subtract a slot the window does not have yet.
      void panelLayout.setExtensionHeight(target).then(() => {
        if (anim !== this.raisedAnim) return
        this.raisedPanel = targetPanel
        this.raisedHeight = 0
        this.raisedOpacity = 0
        this.getUIContext().animateTo({ duration: this.raisedDuration(), curve: Curve.EaseOut }, () => {
          if (anim !== this.raisedAnim) return
          this.raisedHeight = target
          this.raisedOpacity = 1
        })
      })
      return
    }
    if (!this.raisedPanel && this.extensionVp <= 0) { void panelLayout.setExtensionHeight(0); return }
    // HM-Q6 closing: shrink the card INSIDE the still-grown window, then
    // in onFinish shrink the window and only after that resize resolves
    // unmount the slot. The old setTimeout(+50) release raced the native
    // resize: the slot vanished first, body() grew by the card height for
    // a frame, and the keyboard jumped once at animation end. A reopen
    // bumps raisedAnim, so a stale finish is ignored.
    this.getUIContext().animateTo({
      duration: this.raisedDuration(), curve: Curve.EaseIn,
      onFinish: () => {
        if (anim !== this.raisedAnim) return
        void panelLayout.setExtensionHeight(0).then(() => {
          if (anim !== this.raisedAnim) return
          this.raisedPanel = ''
          this.raisedHeight = 0
          this.raisedOpacity = 0
        }).catch(() => {
          if (anim !== this.raisedAnim) return
          this.raisedPanel = ''
          this.raisedHeight = 0
          this.raisedOpacity = 0
        })
      }
    }, () => {
      if (anim !== this.raisedAnim) return
      this.raisedHeight = 0
      this.raisedOpacity = 0
    })
  }
  private raised(): boolean { return raisedExtensionHeight(this.panel) > 0 }
  private syncKeyboard(): void {
    // Experimental T9 config only overrides the 26-key surface; it must
    // never pull a stroke default back into pinyin mid-focus.
    if (this.live && this.pro && this.keyboard === '全键') {
      this.keyboard = session.actorProConfig().t9 ? '九键' : '全键'
    }
  }
  private resize(): void { panelLayout.refresh() }
  private reset(): void { this.panel = ''; this.surfaceApplied = false; this.syncDefaultSurface() }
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
  // The extension already converted panel pixels to vp. Reserve the bottom
  // inset once, plus the raised pinyin pill band (PILL_RAISE_VP) and the
  // 54vp header, so keys never move when the pill appears.
  // The raised card's band lives at the very top (above the header) inside
  // the same window, so the keyboard proper is measured from the window
  // height minus that band — key rows keep their exact pre-card height and
  // never move while the card animates (the band is a fixed slot).
  private raisedLive(): boolean { return this.raisedSource() !== '' || raisedExtensionHeight(this.panel) > 0 }
  // Slot height mirrors the NATIVE window extension (extensionVp, published
  // after resize): while the card animates the window already carries the
  // full height and the card grows inside the slot; on close the slot only
  // drops together with that same published value — never before it — so
  // body()/keyHeight() cannot see a one-frame mismatch and jump.
  private raisedSlot(): number { return Math.max(0, this.extensionVp) }
  private body(): number {
    // HM-Fix-6: overlay 直接叠在真实键盘上，body 必须用真实拟合高度而非
    // 固定面板的 heightVp 估算，否则四边手柄与真实键盘错位。悬浮形态用
    // onAreaChange 回报的 fitted 高度；其余形态走既有公式。
    if (this.mode === 'floating' && this.fittedHeightVp > 10) {
      return Math.max(0, this.fittedHeightVp - 54 - 8 - this.raisedSlot())
    }
    // HM-R3: 固定形态窗口底部多一条 bottomOffset 留白带，须从 body 扣除，
    // 否则键盘高度虚高、底部手柄拖动看起来不跟手。
    return Math.max(0, this.heightVp - this.inset - this.bottomOff - 54 - 8 - 18 - this.raisedSlot())
  }
  private bottomBand(): number {
    return this.mode === 'floating' || this.mode === 'voice' ? 0 : Math.max(0, this.bottomOff)
  }
  private numbers(): boolean { return this.digits && this.fits && this.body() >= 154 }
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
      }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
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
      }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
        .accessibilityText('取消工具栏编辑').onClick(() => this.cancelToolbarEdit())
      // HM-R4: the four slot cells use the SAME geometry as the normal
      // header (ImeHeaderBar: padding 12 + brand 38 + margin-left 14 +
      // 4 layoutWeight(1) cells + hide key 38), so edit-state icons land
      // on the exact horizontal positions they will occupy after
      // confirming. The ✕/✓ 38vp end buttons therefore stand in for the
      // brand/hide-key 38vp slots (was 36vp, which shifted every centre
      // ~1vp right).
      Row() {
        ForEach([0, 1, 2, 3], (index: number) => {
          Stack({ alignContent: Alignment.Center }) {
            if (index < this.toolbarDraftSlots.length) {
              this.toolbarPreviewSlot(this.toolbarDraftSlots[index])
            } else {
              Stack({ alignContent: Alignment.Center }) {
                Text('＋').fontSize('16vp').fontColor(ImeTheme.secondary)
              }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
                .accessibilityText('空槽，从下方添加工具')
            }
          }.layoutWeight(1).height(38)
        }, (index: number) => `draft-cell-${index}-${index < this.toolbarDraftSlots.length ? this.toolbarDraftSlots[index] : 'empty'}`)
      }.margin({ left: 14 }).layoutWeight(1)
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
            Text(word).fontSize('18vp').fontColor(index === 0 ? ImeTheme.accent : ImeTheme.label)
              .textAlign(TextAlign.Center).maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis })
              .height(34).constraintSize({ minWidth: 42 })
              .padding({ left: 12, right: 12 })
              .backgroundColor($r('app.color.ime_candidate_chip')).borderRadius(10)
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
    }.width(46).constraintSize({ minHeight: 58 }).padding({ top: 9, bottom: 9 })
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
    Column({ space: 12 }) {
      this.oneHandRailButton($r('app.media.ime_switch'), this.leftHand ? '切到右手' : '切到左手',
        () => session.setActorLeftHand(!this.leftHand))
      this.oneHandRailButton($r('app.media.ime_standard'), '退出单手',
        () => session.exitOneHand())
    }.width(this.oneHandBlank()).height('100%')
      .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
      .hitTestBehavior(HitTestMode.Transparent)
  }
  private floatMoveTouch(e: TouchEvent): void {
    // HM-Q3：大小调整态面板静止（松手才 resize），工具栏移位必须让位，避免
    // 四边手柄拖动同时触发整窗 moveTo 与原生 resize 的叠加振荡。
    // HM-Fix-6 悬浮移位：按住顶部工具栏拖动整窗。仅 floating 生效；
    // displayX/displayY 是应用屏幕坐标系（单位 vp —— SDK TouchObject
    // 文档明确标注），原生窗口随 moveTo 移动不会漂移。切勿再除以 density：
    // 那会把位移缩小 density 倍（HM 复核修复）。
    if (this.mode !== 'floating' || this.panel === '键盘大小') { if (this.moveActive) { this.moveActive = false; panelLayout.endMove() } return }
    const touch: TouchObject[] = e.touches
    if (e.type === TouchType.Down && touch.length > 0) {
      // 只有在工具栏带内按下才接管；带下方（键盘区）仍走正常输入。
      const yLocal: number = touch[0].y
      if (yLocal > 54 + 18) return
      this.moveActive = true
      this.moveDownX = touch[0].displayX
      this.moveDownY = touch[0].displayY
      panelLayout.beginMove()
      return
    }
    if (!this.moveActive) return
    if (e.type === TouchType.Move && touch.length > 0) {
      const cx: number = touch[0].displayX
      const cy: number = touch[0].displayY
      // PanelLayout.drag 吃 vp 位移（内部按 density/room 换算成 0..1 分数并钳制）。
      panelLayout.drag(cx - this.moveDownX, cy - this.moveDownY)
      return
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      this.moveActive = false
      panelLayout.endMove()
    }
  }
  build() {
    // HM-Q4: the root Column keeps every existing modifier; the one-hand
    // rail is a Stack sibling OUTSIDE that Column so it paints/hits in
    // the padding band (the Column's own padding would clip it away).
    // alignContent follows the blank edge: 靠右单手留白在左 -> TopStart,
    // 靠左单手留白在右 -> TopEnd.
    Stack({ alignContent: this.rightInset > 0 ? Alignment.TopEnd : Alignment.TopStart }) {
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        // Raised extension card at the very TOP (HM-Fix-2): translation /
        // polish / computer input protrude above the toolbar. The slot is
        // the full target height whenever the card is live (opening,
        // open or closing), so nothing below it ever jumps; the card
        // animates height/opacity inside the slot. PanelLayout already
        // grew the native window by the same target height.
        if (this.raisedPanel) {
          Column() {
            if (this.raisedSource() === '输入到电脑') {
              RemoteComputerPanel({ panel: $panel })
                .height(this.raisedHeight).width('100%').opacity(this.raisedOpacity).clip(true)
            } else {
              AssistantPanel({ panel: $panel, polish: this.raisedSource() === '润色' })
                .height(this.raisedHeight).width('100%').opacity(this.raisedOpacity).clip(true)
            }
          }.height(this.raisedSlot()).width('100%').clip(true)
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
        } else {
          ImeHeaderBar({ panel: $panel, onStep: (direction: number) => this.stepMode(direction) })
        }
        Stack({ alignContent: Alignment.TopStart }) {
          Column() {
          if (this.panel === '候选') {
            ImeExpandedCandidates({ panel: $panel })
          } else if (this.panel === '工具' && !this.raisedLive()) {
            ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (this.panel === '表情') {
            // HM-Fix-7: hand the actually-applied outer insets down so the
            // emoji page can span edge to edge, and grow it by the reserved
            // bottom band so it paints to the window's bottom edge
            // (see ImeEmojiPanel / emojiExtend below).
            ImeEmojiPanel({ panel: $panel, outerLeft: 5 + this.leftInset, outerRight: 5 + this.rightInset })
          } else if (['数字', '符号'].includes(this.panel)) {
            // Android keeps the symbol page open until × closes it; the page never
            // carries a lock toggle, so it is always sticky.
            ImeSymbolKeyboard({ panel: $panel, h: this.keyHeight() })
          } else if (this.raisedLive()) {
            // The card above owns translation/polish/computer; the keyboard
            // below stays live so the user can keep typing (e.g. editing the
            // text being translated) instead of being locked out.
            if (this.keyboard === '笔画键盘' && this.zh) {
              ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else if (this.keyboard === '九键' && this.zh) {
              ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else if (this.keyboard === '手写' && this.zh) {
              ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
            } else {
              ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
            }
          } else if (this.panel === '键盘大小') {
            // HM-Fix-6：覆盖层叠在真实键盘上，键盘本体必须照常渲染在其下并
            // 实时缩放（不能走 ImeFunctionPanels 整页替换分支）。
            if (this.keyboard === '笔画键盘' && this.zh) {
              ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else if (this.keyboard === '九键' && this.zh) {
              ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else {
              ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
            }
          } else if (this.panel || (this.keyboard === '手写' && this.zh)) {
            ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(), draftSlots: $toolbarDraftSlots, draftTools: $toolbarDraftTools })
          } else if (this.keyboard === '笔画键盘' && this.zh) {
            ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '九键' && this.zh) {
            ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else {
            ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
          }
          }.height(this.panel === '表情' ? this.body() + this.emojiExtend() : this.body()).width('100%').justifyContent(this.panel === '表情' ? FlexAlign.Start : FlexAlign.Center).clip(this.panel !== '' && !this.raisedLive() && !['数字', '符号', '表情'].includes(this.panel))
          // HM-Fix-6 大小调整覆盖层：直接叠在真实键盘上（半透明 + 四边拖拽），
          // 不再占用整页替换键盘；真实键盘在其下随 PanelLayout 实时缩放。
          if (this.panel === '键盘大小') {
            ImeKeyboardResizeOverlay({ panel: $panel })
          }
        }.height(this.body()).width('100%')
        // HM-R3: 距底留白带——固定形态键盘被 bottomOffset 抬升时，窗口底部
        // 这条透明带占高，使键盘真实上移（留白不接收输入，键区不变形）。
        // .height(0) 时无布局副作用；悬浮/语音形态恒 0。
        if (this.bottomBand() > 0) {
          Column().width('100%').height(this.bottomBand()).backgroundColor(Color.Transparent)
        }
      }
    }.width('100%').height('100%')
    // Single-hand edge (spec G1 #1.6): PanelLayout publishes the pad that
    // keeps the narrowed keyboard at the chosen edge; the base 5vp is the
    // ordinary content margin in every other form.
    .padding({ left: 5 + this.leftInset, right: 5 + this.rightInset })
    .onAreaChange((_old: Area, area: Area) => {
      const h: number = Number(area.height)
      if (Number.isFinite(h) && h > 10 && Math.abs(h - this.fittedHeightVp) > 0.5) {
        this.fittedHeightVp = h
      }
    })
    .onTouch((e: TouchEvent) => { this.floatMoveTouch(e); this.rootTouch(e) })
    // The pinyin pill floats up into the reserved raise band at the very top
    // of the panel (PanelLayout sized the window for it), so keys and the
    // candidate strip keep their exact positions with or without a draft.
    // Floating voice window (Android Mochi V2): fully transparent shell,
    // only the centred mic row paints. Typing surfaces keep the panel tint.
    // HM-Q3 悬浮键盘四周圆角：外层容器统一 16vp 圆角 + 裁剪 + 柔和阴影
    // （固定/单手全宽窗口阴影被相邻面盖住、无视觉副作用）。
    .backgroundColor(this.mode === 'voice' ? Color.Transparent : ImeTheme.keyboard)
    .borderRadius(this.mode === 'floating' ? 16 : 0).clip(true)
    .shadow(this.mode === 'floating' ? { radius: 24, color: ImeTheme.shadow, offsetY: 6, offsetX: 0 } : { radius: 0, color: Color.Transparent, offsetY: 0, offsetX: 0 })
    if (this.showOneHandRail()) this.oneHandRail()
    }.width('100%').height('100%')
  }
}

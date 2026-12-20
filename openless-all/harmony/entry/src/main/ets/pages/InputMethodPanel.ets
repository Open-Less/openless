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
import { panelLayout, BOTTOM_SAFE_INSET_VP, raisedExtensionHeight } from '../inputmethod/PanelLayout'
import { HEADER_HEIGHT, CANDIDATE_HEIGHT, PREEDIT_HEIGHT, PILL_RAISE_VP } from '../inputmethod/KeyboardMetrics'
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
  @LocalStorageProp('keyboardLayout') @Watch('layoutChanged') mode: string = 'standard'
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
  private moveActive: boolean = false
  private moveDownX: number = 0
  private moveDownY: number = 0
  // HM-Fix: 当前拖位手指 id（多指时只跟第一个落在工具栏的手指，
  // 第二根手指的 Down/Move 不再把 moveActive 打成无主漂移）。
  private movePointer: number = -1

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
    // 拍照交接期（系统相机在前）触发的收起不是宿主关闭输入框：此时清掉
    // 拍照面板会导致拍完返回后面板“立即退出”、识别结果不上屏。保留面板，
    // 返回后由 keyboardShow 补一次结果摄取。
    if (imeStorage.get<string>('photoPhase') === 'capturing') return
    this.imeHiding = true
    this.panel = ''
    this.raisedPanel = ''
    this.clearPreview()
    try { session.hide() } catch (_) {}
  }
  private readonly onHostKeyboardShow = (): void => {
    this.imeHiding = false
    // 默认打开正常键盘：只有「进行中的一次拍照」回流（capturing/
    // recognizing）才把拍照面板顶上来，并补一次 refreshPhotoResult
    // （幂等，仅刷新面板状态，绝不上屏），保证识别行出现在拍照面板。
    // blocked 是上一轮的终态失败（标记已释放、watcher 已退出），会跨
    // 编辑器残留；此前对 blocked 同样强制打开拍照面板，导致新输入框
    // 每次显示都先跳拍照页而非正常键盘。blocked 只静默补摄取：相机页
    // 「重试拍照」成功后 refreshPhotoResult 会把 phase 置为 result，
    // 那时才打开面板呈现识别行；仍失败则保持正常键盘，错误只留在拍照
    // 面板内（手动打开时可见）。refreshPhotoResult 自带 marker/busy/
    // 完全访问守卫，正常聚焦时为空转。
    const phase = imeStorage.get<string>('photoPhase')
    if (phase === 'capturing' || phase === 'recognizing') {
      if (this.panel !== '拍照输入') this.panel = '拍照输入'
      void session.refreshPhotoResult()
    } else if (phase === 'blocked') {
      void session.refreshPhotoResult().then(() => {
        const nowPhase = imeStorage.get<string>('photoPhase')
        if ((nowPhase === 'result' || nowPhase === 'recognizing') && this.panel !== '拍照输入') {
          this.panel = '拍照输入'
        }
      })
    }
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
  private layoutChanged(): void {
    this.finishFloatMove()
    if (this.previewBody >= 0) this.clearPreview()
  }
  aboutToDisappear(): void {
    this.layoutChanged()
    this.unbindHostKeyboard()
    // [hfix] 面板销毁边界：unbindPresentationFrame 只清候选前端，
    // 不清语音/宿主预览。录音中（starting/recording）面板消失多为
    // 切语音页的合法跟随（ImeKey.detachVoiceHold 语义），不可误杀；
    // 其余阶段（processing/review/preview_only/outcome_unknown）
    // 面板销毁即取消语音并路径①清预览，防留字/旧所有者污染新编辑器。
    // 收键盘权威路径 keyboardHide→suspendActor 已无条件 cancelVoice。
    const voicePhase: string = imeStorage.get<string>('voicePhase') || 'idle'
    if (voicePhase !== 'idle' && voicePhase !== 'starting' && voicePhase !== 'recording') {
      session.cancelVoice()
    }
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
  private panelChanged(): void {
    if (this.panel === '键盘大小') this.finishFloatMove()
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
  // Panel that launched voice, remembered so finishing voice returns to
  // the ORIGINAL layer — in particular the numeric page (数字) / symbol
  // page （符号） after a hold-to-talk on its space bar, instead of always
  // dropping back to the 26-key keyboard. Mirrored to imeStorage so the
  // voice page's own close action can restore it too.
  private voicePrePanel: string = ''
  // Live slide-up tracking for a hold-to-talk pointer (Android
  // ImePanelVoiceHost/ImeTypingPanel parity): the panel root sees the raw
  // pointer stream after the space key unmounts on the voice-page swap.
  // voiceTargetRects are the voice page's measured target cells published
  // as [x, y, w, h] in window vp (TouchObject.windowX/Y + Area.global-
  // Position share that system — SDK common.d.ts + ImeTouchArbiter use).
  private voiceSlidePointer: number = -1
  private voiceTargetIds: string[] = ['polish', 'cancel', 'translate', 'hold']
  private voiceRectHitTarget(x: number, y: number): string {
    const rects: number[][] = imeStorage.get<number[][]>('voiceTargetRects') || []
    for (let i = 0; i < rects.length && i < this.voiceTargetIds.length; i++) {
      const r: number[] = rects[i]
      if (!r || r.length < 4) continue
      if (x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]) return this.voiceTargetIds[i]
    }
    return ''
  }
  private review(): void {
    // Any live voice phase (starting/recording/processing) shows the voice
    // page immediately — including hold-to-talk from the space bar, which
    // previously recorded invisibly behind the keyboard.
    if (['starting', 'recording', 'processing', 'outcome_unknown'].includes(this.phase)) {
      if (this.panel !== '语音') {
        this.voicePrePanel = this.panel
        imeStorage.setOrCreate('voicePrePanel', this.panel)
        this.panel = '语音'
      }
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
    // and return to the ORIGINAL layer — hold-to-talk is usually launched
    // from the numeric/symbol page's space bar, and that layer must stay
    // after recording instead of falling back to the 26-key keyboard.
    if (this.phase === 'idle' && this.panel === '语音') {
      const restore: string = (this.voicePrePanel === '数字' || this.voicePrePanel === '符号') ?
        this.voicePrePanel : ''
      this.voicePrePanel = ''
      imeStorage.setOrCreate('voicePrePanel', '')
      this.panel = restore
    }
  }
  private voiceHoldUp: boolean = false
  private rootTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) {
      this.voiceHoldUp = false
      // Arm slide-up tracking for a hold-to-talk pointer still down when
      // the panel swaps under it (Android ImePanelVoiceHost.dispatch-
      // TouchEvent parity: the host keeps the original pointer stream).
      const phase: string = imeStorage.get<string>('voicePhase') || 'idle'
      if ((imeStorage.get<boolean>('voiceHolding') || session.voiceHoldLocked()) &&
        (phase === 'starting' || phase === 'recording') && e.touches.length === 1 && e.touches[0]) {
        this.voiceSlidePointer = e.touches[0].id
      }
      return
    }
    // Also arm on Move: the space key consumed the Down (stopPropagation)
    // before the hold fired, so the root first sees this pointer on Move.
    const phaseNow: string = imeStorage.get<string>('voicePhase') || 'idle'
    if (e.type === TouchType.Move && this.voiceSlidePointer < 0 && !this.voiceHoldUp &&
      (imeStorage.get<boolean>('voiceHolding') || session.voiceHoldLocked()) &&
      (phaseNow === 'starting' || phaseNow === 'recording') && e.changedTouches.length > 0) {
      this.voiceSlidePointer = e.changedTouches[0].id
    }
    if (this.voiceSlidePointer >= 0 && e.type !== TouchType.Down) {
      const mine: TouchObject[] = e.changedTouches.filter((p: TouchObject) => p.id === this.voiceSlidePointer)
      if (mine.length > 0 && e.type === TouchType.Move) {
        // Visible-rect hit only (Android moveInVisibleTargets): gutters and
        // the space bar itself stay NORMAL, moving onto a cell highlights it.
        session.setVoiceSlideTarget(this.voiceRectHitTarget(mine[0].windowX, mine[0].windowY))
        return
      }
      if (mine.length > 0 && (e.type === TouchType.Up || e.type === TouchType.Cancel)) {
        this.voiceSlidePointer = -1
        if (this.voiceHoldUp) return
        this.voiceHoldUp = true
        if (e.type === TouchType.Cancel) {
          // Android finish(cancelled=true) resolves to CANCEL.
          session.cancelVoice()
          return
        }
        const hit: string = this.voiceRectHitTarget(mine[0].windowX, mine[0].windowY)
        if (hit) {
          // HOLD keeps recording after lift; polish/translate/cancel end
          // the take with that intent. Normal release (no hit) is below.
          session.applyVoiceSlideTarget(hit)
          return
        }
        session.setVoiceSlideTarget('')
        session.releaseVoiceHold()
        return
      }
      if (e.type === TouchType.Cancel) {
        this.voiceSlidePointer = -1
        if (!this.voiceHoldUp) { this.voiceHoldUp = true; session.cancelVoice() }
        return
      }
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.voiceHoldUp) return
      this.voiceHoldUp = true
      session.releaseVoiceHold()
    }
  }
  private fixed(): boolean { return this.mode !== 'floating' && this.mode !== 'voice' }
  private sidePad(): number { return this.fixed() ? Math.max(0, this.sideInset) : 0 }
  // Candidate r8: the raised-pill band is real window height but paints
  // fully transparent (see the spacer below) — it is a see-through
  // reservation, not panel ground, so no grey placeholder shows above the
  // candidates when there is no draft (and PanelLayout's avoid line sits
  // below the band, so the host editor never shifts for it).
  private tail(): number { return 8 + (this.fixed() ? this.inset + PREEDIT_HEIGHT : 0) }
  private pillBand(): number {
    // Fixed form only: the window carries PILL_RAISE_VP of extra height
    // for the pill (PanelLayout). Floating/voice keep their geometry.
    return this.fixed() && this.mode !== 'voice' ? PILL_RAISE_VP : 0
  }
  private bottomBand(): number {
    if (!this.fixed()) return 0
    return this.previewBottom >= 0 ? this.previewBottom : this.bottomOff
  }
  private body(): number {
    if (this.fixed() && this.previewBody >= 0) return this.previewBody
    // Both values come from the same native layout pass, including in floating mode.
    const base = Math.round(this.heightVp - this.extensionVp - this.bottomBand())
    return Math.max(0, base - this.tail() - HEADER_HEIGHT)
  }
  private contentHeight(): number {
    return this.body() + (this.panel === '候选' ? CANDIDATE_HEIGHT : 0)
  }
  private cardSlot(): number {
    // [jedit] 开/关对称跟随 PanelLayout 同帧发布的窗口扩展高：旧"开启立即
    // 目标槽高"半帧裁切卡片、"关闭持有旧高"半帧留空槽，两次时序错位就是
    // 三卡上下抖的 ArkUI 颤动面（固定态外层已全透明，灰条理由不再成立）。
    // 开卡时窗口已先高于目标槽，卡片在窗口内以目标全高挂载并居中于槽内
    // （见 build 中 clip），槽高等于发布高后原生/ArkUI 同帧落地。
    return this.panel === '键盘大小' ? 0 : this.extensionVp
  }
  private surfaceHeight(): number {
    const content = this.body() + HEADER_HEIGHT + this.bottomBand() + this.cardSlot()
    // HM-X6: the fixed form is bottom-anchored inside the native window (outer
    // Stack alignContent BottomStart). Returning the content height WITHOUT
    // tail() moves the old dead strip under the last row to the top as the
    // reserved pill/raise band, so bottomOffset 0 makes the keys sit truly
    // flush with the screen bottom (and the resize overlay's bottom handle
    // reaches the screen edge). Floating keeps its rounded bottom margin.
    return this.fixed() ? content : content + this.tail()
  }
  private clearPreview(): void {
    void panelLayout.setResizeAvoidHeight(0)
    this.previewRevision++
    this.previewEpoch++
    this.previewBody = -1
    this.previewBottom = -1
    this.previewStartBody = -1
    this.previewStartBottom = -1
    this.previewRoom = 0
    this.previewVisibleCap = 0
    this.previewAvoidTarget = 0
    this.previewAvoidApplied = 0
    this.previewAvoidPumping = false
  }
  // r8-height: body height before the current drag (previewBody=-1 时由
  // 发布几何推出)，供 spare 扣除已增长的预览体，避免双计把工具栏顶出窗口。
  private previewStartBody: number = -1
  private previewStartBottom: number = -1
  // r9-height: 拖动期系统避让申请状态。room/可见上限在按下时锁定，不读回
  // 拖动中发布的 heightVp/extensionVp，避免回写反馈造成无限跳动。
  private previewRoom: number = 0
  private previewVisibleCap: number = 0
  private previewAvoidApplied: number = 0
  private previewAvoidTarget: number = 0
  private previewAvoidPumping: boolean = false
  private previewEpoch: number = 0
  // 拖动过程节流：同一时刻只挂一笔 setResizeAvoidHeight，期间目标只记最新值，
  // 落地后再补发最新目标（按帧合流，不堆积原生 resize）。
  private pumpPreviewAvoid(): void {
    if (this.previewAvoidPumping) return
    const epoch = this.previewEpoch
    const target = Math.max(0, Math.round(this.previewAvoidTarget))
    if (target === this.previewAvoidApplied) return
    this.previewAvoidApplied = target
    this.previewAvoidPumping = true
    void panelLayout.setResizeAvoidHeight(target).then(() => {
      if (epoch !== this.previewEpoch) return
      this.previewAvoidPumping = false
      if (Math.round(this.previewAvoidTarget) !== this.previewAvoidApplied) this.pumpPreviewAvoid()
    }).catch(() => {
      if (epoch !== this.previewEpoch) return
      this.previewAvoidPumping = false
    })
  }
  private previewResize(body: number, bottom: number, headroom: number): void {
    const revision = ++this.previewRevision
    if (body >= 0) {
      if (this.previewBody < 0) {
        this.previewStartBody = this.body()
        this.previewStartBottom = this.bottomBand()
        this.previewRoom = 0
        const screen = panelLayout.screenSizeVp()
        const baseWindow = Math.max(0, Math.round(this.heightVp - this.extensionVp))
        this.previewVisibleCap = Math.max(0, panelLayout.fixedWindowCapVp(screen[1]) - baseWindow)
        this.previewAvoidApplied = 0
        this.previewEpoch++
        this.previewAvoidPumping = false
      }
      const room = Math.max(0, Math.round(headroom))
      if (room > this.previewRoom) this.previewRoom = room
      const startBottom = this.previewStartBottom >= 0 ? this.previewStartBottom : this.bottomBand()
      // r9-height: 动态同步申请系统避让高度 = 当前预览相对按下基线的增长量
      // （上边调高加 body；下边抬起加 bottomBand），并钳在拖动余量与当前
      // 面板可见区上限内（固定形态 70% 屏高硬限），确保调高时窗口/避让线
      // 同步上移且不超出可见区被裁切。
      const limit = Math.min(this.previewRoom, this.previewVisibleCap)
      this.previewBody = Math.min(body, this.previewStartBody + limit)
      this.previewBottom = Math.min(bottom, startBottom + limit - Math.max(0, this.previewBody - this.previewStartBody))
      const growth = Math.max(0, this.previewBody - this.previewStartBody) + Math.max(0, this.previewBottom - startBottom)
      this.previewAvoidTarget = Math.max(0, Math.min(limit, Math.round(growth)))
      this.pumpPreviewAvoid()
      return
    }
    // Keep the last absolute preview until the queued height/offset writes land.
    this.previewEpoch++
    this.previewAvoidPumping = false
    this.previewAvoidTarget = 0
    void panelLayout.setResizeAvoidHeight(0).then(() => panelLayout.refresh()).then(() => {
      if (revision === this.previewRevision) this.clearPreview()
    })
  }
  private numbers(): boolean {
    // HM-Fix 缩小时保留数字行：用户开启数字行即常显，高度不足只压键高
    // （keyHeight 自带 12vp 下限），不再在 240vp 阈值处整行消失，避免大小
    // 调整预览 / 松手瞬间数字行突然消失。
    return this.digits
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
  private finishFloatMove(): void {
    this.moveActive = false
    this.movePointer = -1
    panelLayout.endMove()
  }
  private floatMoveTouch(e: TouchEvent): void {
    if (e.type === TouchType.Cancel) { this.finishFloatMove(); return }
    // HM-Q3：大小调整态面板静止（松手才 resize），工具栏移位必须让位，避免
    // 四边手柄拖动同时触发整窗 moveTo 与原生 resize 的叠加振荡。
    // HM-Fix-6 悬浮移位：按住顶部工具栏拖动整窗。仅 floating 生效；
    // displayX/displayY 是应用屏幕坐标系（单位 vp —— SDK TouchObject
    // 文档明确标注），原生窗口随 moveTo 移动不会漂移。切勿再除以 density：
    // 那会把位移缩小 density 倍（HM 复核修复）。
    if (this.mode !== 'floating' || this.panel === '键盘大小') return
    // 悬浮移位范围：仅顶部工具栏带可拖动整窗（见下方 Down 处的 windowY 门）；
    // 可滚动面板与升起卡片不参与，避免与页内滚动 / 卡片手势冲突。
    if (this.raisedPanel !== '' || ['表情', '符号', '数字', '工具', '候选', '剪贴板'].includes(this.panel)) {
      if (this.moveActive) this.finishFloatMove()
      return
    }
    const touch: TouchObject[] = e.touches
    if (e.type === TouchType.Down && touch.length > 0) {
      // HM-Fix 工具栏独占移位：Down 必须落在窗口顶部工具栏带（windowY 是
      // 窗口本地 vp 坐标，工具栏=根 Column 首行 HEADER_HEIGHT）。旧实现接受
      // 任何冒泡到根的触摸，而带 arbiter 的字母键 touch() 直接 return、
      // QWERTY 根也不 stopPropagation，于是上滑取符/滑行输入/空格拖光标的
      // 每次 Move 都同时拖走整窗——键盘跟着手指跑。只有工具栏移动才能移位。
      // HM-Fix 门限跟随顶部布局偏移：根 Column 在工具栏之前还有升起卡片槽
      // (.height(cardSlot())) 与关闭中空槽 (.height(extensionVp))，
      // 工具栏真实上界 = cardSlot + HEADER_HEIGHT。固定 54 只认工具栏自身、
      // 漏掉卡槽之下那条——开卡/关卡动画期按工具栏拖会静默失效。
      // (SDK common.d.ts TouchObject.windowY：应用窗口本地 vp。)
      const toolbarBottom: number = this.cardSlot() + HEADER_HEIGHT
      if (touch[0].windowY > toolbarBottom) return
      if (this.moveActive) return
      this.moveActive = true
      this.movePointer = touch[0].id
      this.moveDownX = touch[0].displayX
      this.moveDownY = touch[0].displayY
      panelLayout.beginMove()
      return
    }
    if (!this.moveActive) return
    // HM-Fix: 只跟 Down 时的那根手指。e.touches[0] 在多指时可能是另一根
    // 手指（另一根的手势一冒泡就把位移基准换掉）、Move 用 changedTouches
    // 按 id 取本指坐标，displayX/displayY 为应用屏幕 vp（SDK 原注释）。
    const mine: TouchObject[] = e.changedTouches.filter((p: TouchObject) => p.id === this.movePointer)
    if (e.type === TouchType.Move && mine.length > 0) {
      const cx: number = mine[0].displayX
      const cy: number = mine[0].displayY
      // PanelLayout.drag 吃 vp 位移（内部按 density/room 换算成 0..1 分数并钳制）。
      panelLayout.drag(cx - this.moveDownX, cy - this.moveDownY)
      return
    }
    if (e.type === TouchType.Up && mine.length > 0) this.finishFloatMove()
  }
  build() {
    // HM-Q4: the root Column keeps every existing modifier; the one-hand
    // rail is a Stack sibling OUTSIDE that Column so it paints/hits in
    // the padding band (the Column's own padding would clip it away).
    // Bottom anchoring keeps the typing surface stationary even when native
    // resize and ArkUI state publication arrive in different frames.
    Stack({ alignContent: this.rightInset > 0 ? Alignment.BottomEnd : Alignment.BottomStart }) {
    // 固定键盘只铺工具栏和键区，保留顶部透明带与底部距底留白。
    if (this.fixed()) {
      Column().width('100%').height(this.body() + HEADER_HEIGHT)
        .margin({ bottom: this.bottomBand() }).backgroundColor(ImeTheme.keyboard).hitTestBehavior(HitTestMode.None)
    }
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        if (this.raisedPanel) {
          Column() {
            if (this.raisedPanel === '输入到电脑') {
              RemoteComputerPanel({ panel: $raisedPanel })
            } else {
              AssistantPanel({ panel: $raisedPanel, polish: this.raisedPanel === '润色' })
            }
          }.width('100%').height(this.cardSlot()).clip(true)
        } else if (this.cardSlot() > 0) {
          // 关闭中（发布尚未落地）：空槽占住已释放的扩展高度，使根 Column
          // 子项总和恒等于 surfaceHeight()——底对齐的键盘不会因缺槽而悬浮，
          // 窗口缩回与槽位塌缩同帧完成，不留空白灰条。
          Column().width('100%').height(this.cardSlot())
        }
        if (this.panel === '定制工具栏') {
          // HM-Fix-6：编辑态顶部条 = 实时预览（✕ / 已固定图标点按删除 / ✓）
          this.toolbarPreviewBar()
        } else if (this.panel === '符号') {
          ImeSymbolBar({ panel: $panel, raisedPanel: $raisedPanel,
            onStep: (direction: number) => this.stepMode(direction) })
        } else if (this.keyboard === '手写' && this.zh && !this.panel && this.inkWords.length > 0) {
          // HM-U3: handwriting candidates replace the toolbar at the top,
          // matching the pinyin candidate strip instead of appearing inside
          // the handwriting body beneath it.
          this.inkHeader()
        } else {
          ImeHeaderBar({ panel: $panel, raisedPanel: $raisedPanel, onStep: (direction: number) => this.stepMode(direction) })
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
            ImeEmojiPanel({ panel: $panel, bodyHeight: this.body(), keyHeight: this.keyHeight(),
              outerLeft: 5 + this.leftInset + this.sidePad(), outerRight: 5 + this.rightInset + this.sidePad() })
          } else if (['数字', '符号'].includes(this.panel)) {
            // Android keeps the symbol page open until × closes it; the rail lock
            // pins the current category against flip/category switching.
            ImeSymbolKeyboard({ panel: $panel, raisedPanel: $raisedPanel,
              onStep: (direction: number) => this.stepMode(direction), h: this.keyHeight() })
          } else if (this.panel !== '键盘大小' && (this.panel || (this.keyboard === '手写' && this.zh))) {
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
    }.width('100%').height(this.mode === 'voice' ? '100%' : this.surfaceHeight())
    // Single-hand edge (spec G1 #1.6): PanelLayout publishes the pad that
    // keeps the narrowed keyboard at the chosen edge; the base 5vp is the
    // ordinary content margin in every other form.
    .padding({ left: 5 + this.leftInset + this.sidePad(), right: 5 + this.rightInset + this.sidePad(), top: this.pillBand() })
    .onTouch((e: TouchEvent) => { this.floatMoveTouch(e); this.rootTouch(e) })
    // The pinyin pill floats up into the reserved raise band at the very top
    // of the panel (PanelLayout sized the window for it), so keys and the
    // candidate strip keep their exact positions with or without a draft.
    // Floating voice window (Android Mochi V2): fully transparent shell,
    // only the centred mic row paints. Typing surfaces keep the panel tint.
    // HM-Q3 悬浮键盘四周圆角：外层容器统一 16vp 圆角 + 裁剪 + 柔和阴影
    // （固定/单手全宽窗口阴影被相邻面盖住、无视觉副作用）。
    // Candidate r8: fixed form paints the pill band transparent — top
    // padding reserves the band's height without painting panel ground
    // there. Panels that own their ground (candidates/keys via their own
    // backgrounds) are unaffected; the typed surface starts below the band.
    .backgroundColor(this.fixed() && this.mode !== 'voice' ? Color.Transparent : (this.mode === 'voice' ? Color.Transparent : ImeTheme.keyboard))
    .borderRadius(this.mode === 'floating' ? 16 : 0).clip(true)
    .shadow(this.mode === 'floating' ? { radius: 24, color: ImeTheme.shadow, offsetY: 6, offsetX: 0 } : { radius: 0, color: Color.Transparent, offsetY: 0, offsetX: 0 })
    if (this.showOneHandRail()) this.oneHandRail()
    }.width('100%').height('100%')
    // Candidate r8: the outer Stack follows the inner Column — fixed form
    // is transparent through the pill band (no grey placeholder above the
    // candidates); floating/voice keep their existing ground.
    // HM-Fix 悬浮圆角裁剪：外层 Stack 也铺键盘底色，过去方角背景把内层
    // Column 的 16vp 圆角盖住（四角露出方色）；这里补同值圆角一起裁剪。
    .backgroundColor(this.fixed() && this.mode !== 'voice' ? Color.Transparent : (this.mode === 'voice' ? Color.Transparent : ImeTheme.keyboard))
    .borderRadius(this.mode === 'floating' ? 16 : 0)
    .clip(true)
  }
}

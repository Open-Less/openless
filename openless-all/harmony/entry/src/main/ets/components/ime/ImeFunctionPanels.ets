import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { computerConnected, computerConnectionNotice, connectComputer, disconnectComputer, remoteComputers, savedPairing, sendComputerText, validComputerText } from '../../imeactor/RemoteComputerStore'
import { panelLayout, MAX_BOTTOM_OFFSET_VP, raisedExtensionHeight } from '../../inputmethod/PanelLayout'
import { DEFAULT_HEIGHT, HEADER_HEIGHT, KEYBOARD_CHROME, PILL_RAISE_VP, ROW_GAP, KEY_GAP, RAISED_COMPUTER_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import { ImeClipboard } from './ImeClipboard'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeInk } from './ImeInk'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { IME_MODES, IME_MODE_FULL_LABELS, currentKeyboardModeId, IME_FORM_IDS, IME_FORM_LABELS, switchKeyboardMode } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'
import { IME_TOOLS, IME_TOOLBAR_ACTIONS, ImeToolSpec, imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { ImeVoice } from './ImeVoicePanel'
import { AssistantPanel } from './panels/AssistantPanel'
import { PhotoInputPanel, ContainRect, containRect, photoDragHits, photoHit, photoRegionKey, photoBox, photoPreviewHeight } from './panels/PhotoInputPanel'

export { ImeVoice, AssistantPanel, PhotoInputPanel, ContainRect, containRect, photoDragHits, photoHit, photoRegionKey, photoBox, photoPreviewHeight }

@Component
export struct RemoteComputerPanel {
  @Link panel: string
  @State private device: string = '选择目标电脑'
  @State private devices: string[] = []
  @State private notice: string = '正在读取电脑列表'
  private revision: number = 0
  @State private connected: boolean = false
  @State private busy: boolean = false
  private fingerprint: string = ''
  private confirmation: number = 0
  private hidden: boolean = false
  @State private opening: boolean = true
  private openEpoch: number = 0
  aboutToAppear(): void { this.openDevices() }
  private async openDevices(): Promise<void> {
    // An empty list is not a pairing decision until lookup and automatic handoff settle.
    const epoch = ++this.openEpoch
    this.opening = true
    this.hidden = false
    const choose = imeStorage.get<boolean>('computerChooseDevice') === true
    if (choose) imeStorage.setOrCreate('computerChooseDevice', false)
    try {
      await this.refreshDevices(!choose, imeStorage.get<string>('computerLastTarget') || '')
    } finally {
      if (epoch === this.openEpoch) this.opening = false
    }
  }
  private visibilityChanged(visible: boolean): void {
    // Initial visibility must not invalidate the pending default-device lookup.
    if (!visible) {
      this.openEpoch++
      this.hidden = true
      this.closeConnection()
    } else if (this.hidden) {
      this.openDevices()
    }
  }
  aboutToDisappear(): void { this.openEpoch++; this.closeConnection() }
  private closeConnection(handedOff: boolean = false): void {
    if (handedOff) this.openEpoch++
    this.revision++
    if (!handedOff && (this.connected || this.busy)) disconnectComputer().catch(() => {})
    this.connected = false
    this.busy = false
    this.fingerprint = ''
  }
  private hideRestrictedDevices(): boolean {
    if (!session.privacyRestricted()) return false
    this.devices = []
    this.device = '选择目标电脑'
    this.notice = '请先开启完全访问'
    return true
  }
  private async refreshDevices(auto: boolean = false, preferred: string = ''): Promise<void> {
    if (this.busy || this.connected) return
    const revision = ++this.revision
    if (this.hideRestrictedDevices()) return
    const binding = session.bindingVersion()
    this.notice = '正在读取电脑列表'
    try {
      const devices = await remoteComputers()
      if (revision !== this.revision || this.hideRestrictedDevices()) return
      this.devices = devices
      const target = devices.includes(preferred) ? preferred : this.onlyDevice()
      this.device = target || '选择目标电脑'
      this.notice = devices.length ? '请选择要输入的电脑' : '暂无历史电脑 · 点按刷新'
      if (auto && target && binding === session.bindingVersion()) await this.connectAndBegin(target)
    } catch (_) {
      if (revision === this.revision && !this.hideRestrictedDevices()) {
        this.devices = []
        this.device = '选择目标电脑'
        this.notice = '读取失败，点按重试'
      }
    }
  }
  private onlyDevice(): string {
    return this.devices.length === 1 ? this.devices[0] : ''
  }
  private async pickDevice(item: string): Promise<void> {
    if (this.busy) return
    this.closeConnection()
    if (!item) { session.openComputerPairing(''); return }
    if (this.hideRestrictedDevices()) return
    this.device = item
    const revision = this.revision
    this.busy = true
    this.notice = '正在连接…'
    try {
      const pairing = await savedPairing(item)
      if (revision !== this.revision) return
      if (this.hideRestrictedDevices()) return
      await connectComputer(pairing)
      if (revision !== this.revision) return
      if (this.hideRestrictedDevices()) {
        this.closeConnection()
        return
      }
      this.connected = true
      this.fingerprint = pairing.cert_sha256 || ''
      this.notice = '已连接 · 实时仅发送本键盘确认的文字'
    } catch (error) {
      if (revision === this.revision && !this.hideRestrictedDevices()) this.notice = computerConnectionNotice(error as Error)
    } finally { if (revision === this.revision) this.busy = false }
  }
  private async connectAndBegin(item: string): Promise<void> {
    if (this.busy || !this.devices.includes(item)) return
    const binding = session.bindingVersion()
    const pending = this.pickDevice(item)
    const revision = this.revision
    await pending
    if (revision !== this.revision || !this.connected) return
    if (binding !== session.bindingVersion()) { this.notice = '输入框已切换，请重新选择'; return }
    await this.checkOrBegin(false)
  }
  private tapConnection(): void {
    if (this.busy) return
    if (this.connected) { this.checkOrBegin(); return }
    if (!this.devices.length) { this.refreshDevices(); return }
    if (this.devices.includes(this.device)) this.connectAndBegin(this.device)
  }
  private async verifyTarget(revision: number): Promise<boolean> {
    if (this.hideRestrictedDevices()) { this.closeConnection(); return false }
    const pairing = await savedPairing(this.device)
    if (revision !== this.revision) return false
    if (this.hideRestrictedDevices()) { this.closeConnection(); return false }
    if (pairing.cert_sha256 !== this.fingerprint) throw new Error('changed_device')
    const online = await computerConnected(this.device, this.fingerprint)
    if (revision !== this.revision) return false
    if (this.hideRestrictedDevices()) { this.closeConnection(); return false }
    if (!online) {
      this.closeConnection()
      this.notice = '连接已断开 · 点按重连'
    }
    return online
  }
  private async checkOrBegin(live?: boolean): Promise<void> {
    if (this.busy || !this.connected) return
    const revision = this.revision
    const binding = session.bindingVersion()
    this.busy = true
    try {
      if (!await this.verifyTarget(revision) || revision !== this.revision) return
      if (live === undefined) {
        this.notice = '已连接 · 实时仅发送本键盘确认的文字'
        return
      }
      if (binding !== session.bindingVersion()) { this.notice = '输入框已切换，请重新选择'; return }
      if (!session.beginComputerInput(this.device, this.fingerprint, live)) {
        this.notice = '暂时无法开始电脑输入，请重试'
        return
      }
      imeStorage.setOrCreate('computerLastTarget', this.device)
      // Session now owns the connection. Clear both flags before either hide callback runs.
      this.closeConnection(true)
      this.panel = ''
    } catch (_) {
      if (revision !== this.revision) return
      this.closeConnection()
      this.notice = '请检查电脑配对信息并重连'
    } finally { if (revision === this.revision) this.busy = false }
  }
  private confirmSend(): void {
    if (this.busy || !this.connected) return
    const text = session.remoteSelectionText()
    if (!validComputerText(text)) { this.notice = '请选择单行文字（最多 4096 字节）'; return }
    const revision = this.revision
    const binding = session.bindingVersion()
    const confirmation = ++this.confirmation
    const cancel = (): void => { if (confirmation === this.confirmation) this.confirmation++ }
    this.getUIContext().showAlertDialog({ title: '发送到 ' + this.device + '？', message: text,
      cancel: cancel,
      primaryButton: { value: '取消', action: cancel },
      secondaryButton: { value: '发送', action: () => {
        if (confirmation !== this.confirmation) return
        this.confirmation++
        this.sendConfirmed(text, revision, binding)
      } } })
  }
  private async sendConfirmed(text: string, revision: number, binding: number): Promise<void> {
    if (revision !== this.revision || this.busy || !this.connected) return
    if (binding !== session.bindingVersion()) { this.notice = '输入框已切换，请重新确认'; return }
    this.busy = true
    let attempted = false
    try {
      if (!await this.verifyTarget(revision) || revision !== this.revision) return
      if (binding !== session.bindingVersion() || session.remoteSelectionText() !== text) {
        this.notice = '选区有变化，请重新确认'; return
      }
      this.notice = '发送中…'
      attempted = true
      await sendComputerText(text, this.device, this.fingerprint)
      if (revision === this.revision) this.notice = '已连接 · 实时仅发送本键盘确认的文字'
    } catch (error) {
      if (revision === this.revision) {
        const reason = (error as Error).message
        if (attempted && reason === 'computer_rejected') {
          this.notice = '已连接 · 实时仅发送本键盘确认的文字'
          return
        }
        this.closeConnection()
        if (!attempted || reason === 'changed_device') this.notice = '未发送，请检查电脑配对和连接'
        else if (reason === 'invalid_text') this.notice = '未发送，请检查文字格式'
        else this.notice = '未确认上屏，请先核对电脑，勿重复发送'
      }
    } finally { if (revision === this.revision) this.busy = false }
  }
  @Builder closeButton() {
    Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
      .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
      .onClick(() => { this.openEpoch++; this.closeConnection(); this.panel = '' })
  }
  /** HM-S4: 多设备列表由系统原生 bindMenu 弹出（顶层原生浮层、自动对齐）。 */
  @Builder deviceMenu() {
    Menu() {
      ForEach(this.devices, (item: string) => {
        MenuItem({ content: item })
          .selected(item === this.device)
          .onClick(() => this.connectAndBegin(item))
      }, (item: string) => 'pc-' + item)
    }
  }
  @Builder topSelector() {
    // 主动切换时保留单台设备的选择入口。
    // 多台时用原生 bindMenu 选择，不再自绘被遮挡的浮层。
    if (this.devices.length === 0) {
      Text('＋ 添加电脑').fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('添加电脑').onClick(() => this.pickDevice(''))
    } else if (this.onlyDevice()) {
      Text(this.onlyDevice()).fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('选择目标电脑：' + this.onlyDevice())
        .onClick(() => this.connectAndBegin(this.onlyDevice()))
    } else {
      Text(this.device + ' ▾').fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 10, right: 10, top: 6, bottom: 6 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('目标电脑选择器')
        .bindMenu(this.deviceMenu())
    }
  }
  @Builder private deviceControls() {
      Row({ space: 6 }) {
        Row() { this.topSelector() }.layoutWeight(1)
        if (!this.connected) {
          Text('刷新').fontSize('13vp').fontColor(ImeTheme.label).width(40).height(36)
            .textAlign(TextAlign.Center).enabled(!this.busy).accessibilityText('刷新历史电脑')
            .onClick(() => this.refreshDevices())
          if (this.devices.length > 0) {
            Text('配对').fontSize('13vp').fontColor(ImeTheme.label).width(40).height(36)
              .textAlign(TextAlign.Center).enabled(!this.busy).accessibilityText('打开电脑配对页面')
              .onClick(() => { if (!this.busy && !this.connected) session.openComputerPairing(this.devices.includes(this.device) ? this.device : '') })
          }
        } else {
          Text('编辑后发送').fontSize('12vp').fontColor(ImeTheme.label).width(72).height(36)
            .textAlign(TextAlign.Center).enabled(!this.busy).backgroundColor(ImeTheme.key).borderRadius(8)
            .onClick(() => this.checkOrBegin(false))
          Text('实时发送').fontSize('12vp').fontColor(ImeTheme.label).width(60).height(36)
            .textAlign(TextAlign.Center).enabled(!this.busy).backgroundColor(ImeTheme.key).borderRadius(8)
            .accessibilityText('实时发送，仅发送本键盘确认的文字').onClick(() => this.checkOrBegin(true))
        }
        this.closeButton()
      }.width('100%').height(36).alignItems(VerticalAlign.Center)
      Row({ space: 8 }) {
        Text(this.notice)
          .fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
          .height(40).lineHeight('18vp')
          .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 2, bottom: 2 })
          .accessibilityText('连接状态：' + this.notice).onClick(() => this.tapConnection())
        Stack({ alignContent: Alignment.Center }) {
          ImeToolIcon({ glyph: 'send', iconSize: 20, foreground: '#FFFFFF' })
        }.width(44).height(40).borderRadius(12).backgroundColor(ImeTheme.accent)
          .opacity(this.connected && !this.busy ? 1 : 0.35)
          .enabled(this.connected && !this.busy)
          .accessibilityText((this.connected && !this.busy) ? '预览并发送选中文字到电脑' :
            (this.busy ? '正在连接或发送，暂时不可用' : '未连接电脑，发送不可用'))
          .onClick(() => this.confirmSend())
      }.width('100%').height(44).alignItems(VerticalAlign.Center)
  }
  build() {
    // Keep one fixed-height host through lookup, connection and explicit device selection.
    Column({ space: 6 }) {
      if (this.opening) {
        Row({ space: 8 }) {
          Text(this.busy || this.connected ? '正在连接电脑…' : '正在读取电脑列表…')
            .fontSize('14vp').fontColor(ImeTheme.label).layoutWeight(1).textAlign(TextAlign.Center)
          this.closeButton()
        }.width('100%').height(44)
      } else {
        this.deviceControls()
      }
    }.width('100%').height(RAISED_COMPUTER_HEIGHT).padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .onVisibleAreaChange([0], (visible: boolean) => {
      this.visibilityChanged(visible)
    })
    .justifyContent(FlexAlign.Center)
    // HM-P1-G: 底色与候选栏/键盘默认底色统一（ImeTheme.keyboard），不再突兀异色。
    .backgroundColor(ImeTheme.keyboard)
    .borderRadius(14).clip(false)
  }
}

/**
 * 键盘大小与位置编辑器 (HM-R3：覆盖真实键盘四边拖拽 + 跟手预览).
 *
 * 拖动语义：
 *  - 上边手柄：调键盘高度；带顶边可见钳制（距屏幕顶的安全边距），
 *    高度再大也不能把上边线拖出画面顶部被系统遮挡；
 *  - 下边手柄：调键盘底部距离屏幕底边的距离 bottomOffset（固定形态
 *    窗口底部留白带抬高键盘，悬浮形态整窗底边距），不再当作调高；
 *  - 固定左右对称内缩；悬浮左右固定对边，原生更新合并。
 * 固定键盘按下时冻结几何，ArkUI 实时预览，松手更新原生高度/距底。
 * 编辑事务内不写偏好，确定保存，取消或关闭恢复进入时的几何。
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
  @State private areaW: number = 0
  @State private areaH: number = 0
  // The host owns the only inset; cancellation restores the down snapshot.
  @LocalStorageLink('keyboardSideInset') sideInset: number = 0
  private startInset: number = 0
  /** 左右内缩上限（vp/侧）：屏幕宽的 1/4 与硬上限 120 取小，保证居中
   *  内容始终留有可操作宽度，也与 PanelLayout 单手 pad 口径同源。 */
  private maxSideInset(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    const width = imeStorage.get<number>('keyboardWidth') || screen[0] - 12
    return Math.max(0, Math.min(120, Math.floor(screen[0] / 4), (width - 180) / 2))
  }
  /** 操作条真实可用宽：overlay 的 onAreaChange 实测宽已含宿主按 sideInset
   *  施加的左右 padding（内收框架由此收窄）；测宽前以同口径公式兜底。 */
  private actionAvailW(): number {
    if (this.areaW > 10) return this.areaW
    const screen: number[] = panelLayout.screenSizeVp()
    const width = imeStorage.get<number>('keyboardWidth') || screen[0] - 12
    const sidePad = Math.min(this.sideInset, Math.max(0, (width - 180) / 2))
    return Math.max(0, screen[0] - 10 - 2 * sidePad)
  }
  /** 操作条宽随可用宽：封顶 216、最小 160；窄于 bar≥212 时条宽=框架宽-2
   *  （两侧各 1vp），保框架 180vp 下限可排下四键且不溢出宿主裁剪区。 */
  private actionBarW(): number {
    const avail = Math.floor(this.actionAvailW())
    if (avail >= 220) return 216
    return Math.max(160, Math.min(216, avail - 2))
  }
  private actionGap(): number {
    const w = this.actionBarW()
    return w >= 216 ? 6 : (w >= 192 ? 4 : 1)
  }
  /** 四键随条宽伸缩：bar≥192vp 时触点 ≥44vp（普通宽 48vp）；框架宽
   *  180vp 时 43.25×44vp（bar 178、间距 1vp、两侧各 1vp 内的上限，
   *  高已达 44vp）。窄段封顶 44 使 192vp 边界连续不跳变。 */
  private actionKeyW(): number {
    const w = this.actionBarW()
    if (w >= 208) return 48
    if (w >= 192) return Math.min(48, (w - 4 - 3 * this.actionGap()) / 4)
    return Math.max(36, Math.min(44, (w - 2 - 3 * this.actionGap()) / 4))
  }
  /** 普通宽键高 48vp，窄屏收至 44vp（下限即触点下限）。 */
  private actionKeyH(): number {
    return this.actionBarW() >= 216 ? 48 : 44
  }
  private dragEdge: string = ''
  private dragPointer: number = -1
  private startTx: number = 0
  private startTy: number = 0
  private startW: number = 0
  private startH: number = 0
  private startBottom: number = 0
  private startOffX: number = 0.5

  private editorClosed: boolean = false
  aboutToAppear(): void {
    this.editorClosed = false
    panelLayout.beginResizeEditor()
    this.initFromLayout()
  }
  aboutToDisappear(): void {
    if (!this.editorClosed) panelLayout.finishResizeEditor(false)
    this.onPreview(-1, -1, 0)
  }
  private closeEditor(confirm: boolean): void {
    if (this.dragging || this.editorClosed) return
    this.editorClosed = true
    panelLayout.finishResizeEditor(confirm)
    this.panel = ''
  }
  private floating(): boolean { return this.layout === 'floating' }
  private voice(): boolean { return this.layout === 'voice' }
  private floatingMaxWidth(): number {
    return Math.max(240, Math.min(720, panelLayout.screenSizeVp()[0]))
  }
  private floatingMaxHeight(): number {
    return Math.max(220, Math.min(720, Math.floor(panelLayout.screenSizeVp()[1] * 0.85)))
  }
  /** HM-V2: 悬浮形态下以 PanelLayout 实际发布的窗口几何为 N 基线（旧实现
   *  直接用 400×304，参照手机 360vp 宽时实际只有约 344/248，宽度起点大于
   *  屏幕导致左/右拖拽有大量死区且锚点错位）。 */
  private syncFloatingActual(): void {
    if (!this.floating()) return
    const screen: number[] = panelLayout.screenSizeVp()
    const maxW: number = this.floatingMaxWidth()
    const kw: number = Number(imeStorage.get<number>('keyboardWidth') || 0)
    const storedW: number = kw > 0 ? kw + 12 : 0
    const fallbackW: number = Math.min(screen[0] * 0.9, panelLayout.floatingWidthVp())
    this.boxW = this.clamp(storedW > 0 ? storedW : fallbackW, 240, maxW)
    const ah: number = Number(imeStorage.get<number>('keyboardPanelActualHeight') || 0)
    const fallbackH: number = panelLayout.floatingHeightVp()
    const extension = panelLayout.extensionHeightVp()
    this.boxH = this.clamp(ah > 0 ? ah - extension : fallbackH, 220, this.floatingMaxHeight())
    this.boxBottom = panelLayout.panelBottomOffsetVp()
    const offset: number[] = panelLayout.floatingOffset()
    this.offX = offset[0]
  }
  private initFromLayout(): void {
    this.sideInset = this.clamp(Number(imeStorage.get<number>('keyboardSideInset') || 0), 0, this.maxSideInset())
    this.boxBottom = imeStorage.get<number>('keyboardBottomOffset') ?? panelLayout.panelBottomOffsetVp()
    if (this.floating()) {
      this.syncFloatingActual()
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
  // The height cap applies to keys; the bottom gap uses remaining screen space.
  private maxFixedHeight(): number {
    const inset = imeStorage.get<number>('keyboardBottomSafeInset') || 0
    const fitted = Math.min(panelLayout.fixedCapVp(), panelLayout.fixedTravelVp() - this.boxBottom) - inset - PILL_RAISE_VP
    return Math.max(180, Math.min(720, fitted))
  }
  /** 距底上限：键盘底边抬升的同时上边线仍须留在画面内。 */
  private maxBottomOffset(heightVp: number): number {
    if (!this.floating()) {
      const inset = imeStorage.get<number>('keyboardBottomSafeInset') || 0
      return this.clamp(panelLayout.fixedTravelVp() - heightVp - inset - PILL_RAISE_VP, 0, MAX_BOTTOM_OFFSET_VP)
    }
    const screen: number[] = panelLayout.screenSizeVp()
    return Math.max(0, Math.min(MAX_BOTTOM_OFFSET_VP, screen[1] - heightVp - 96))
  }
  private persist(edge: string): void {
    if (this.floating()) {
      panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom)
      return
    }
    if (edge === 'left' || edge === 'right') panelLayout.setSideInset(this.sideInset)
    if ((edge === 'top' || edge === 'bottom') && (this.boxH !== this.startH || this.boxBottom !== this.startBottom)) {
      panelLayout.setFixedBounds(this.boxH, this.boxBottom)
    } else if (edge === 'move' && this.boxBottom !== this.startBottom) {
      panelLayout.setFixedPosition(this.boxBottom)
    }
  }
  private reset(): void {
    if (this.dragging || this.voice()) return
    if (this.floating()) {
      const screen: number[] = panelLayout.screenSizeVp()
      const w: number = this.clamp(Math.min(screen[0] * 0.9, 400), 240, this.floatingMaxWidth())
      this.boxW = w
      this.boxH = Math.min(304, this.floatingMaxHeight())
      this.boxBottom = Math.min(24, this.maxBottomOffset(this.boxH))
      this.offX = 0.5
      panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom, false)
      return
    }
    if (this.voice()) return
    panelLayout.resetPanelHeight()
    panelLayout.setFixedPosition(0)
    this.boxH = DEFAULT_HEIGHT
    this.boxBottom = 0
    // The editor transaction keeps reset in preview until confirmation.
    this.sideInset = 0
    panelLayout.setSideInset(0)
  }
  private edgeTouch(edge: string, e: TouchEvent): void {
    if (this.voice()) return
    // 抢占消费：在源头
    // 阻断冒泡，拖动边框绝不把手势漏给系统返回或根 Column 的移位逻辑。
    e.stopPropagation()
    const point = e.changedTouches.find((p: TouchObject) => e.type === TouchType.Down || p.id === this.dragPointer)
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.dragEdge !== edge || (e.type === TouchType.Up && !point &&
        (e.touches?.length ?? e.changedTouches.length) > 0)) return
      // Up may have the only displacement, or no coordinates at all.
      if (e.type === TouchType.Up && point) this.moveEdge(edge, point.displayX, point.displayY)
      if (e.type === TouchType.Cancel) {
        this.boxW = this.startW; this.boxH = this.startH; this.boxBottom = this.startBottom
        this.offX = this.startOffX; this.sideInset = this.startInset
      }
      this.dragEdge = ''; this.dragPointer = -1; this.activeEdge = ''; this.dragging = false
      const vertical = edge === 'top' || edge === 'bottom' || edge === 'move'
      if (e.type === TouchType.Up || this.floating()) this.persist(edge)
      // Negative headroom signals release without discarding the last preview.
      if (vertical && !this.floating()) {
        if (e.type === TouchType.Cancel) this.onPreview(-1, -1, 0)
        else this.onPreview(this.startBody + this.boxH - this.startH, this.boxBottom, -1)
      }
      return
    }
    if (!point) return
    const tx: number = point.displayX
    const ty: number = point.displayY
    if (!Number.isFinite(tx) || !Number.isFinite(ty)) return
    if (e.type === TouchType.Down) {
      if (this.dragging) return
      this.dragPointer = point.id
      // 每次按下先把悬浮窗口几何同步到 PanelLayout 实际值，保证基准/锚点准确。
      if (this.floating()) this.syncFloatingActual()
      this.startBody = this.areaH
      this.reserved = false
      if (!this.floating()) {
        // Convert the visible body to the same base height used by apply().
        this.boxH = this.areaH + HEADER_HEIGHT + 8
      }
      this.dragEdge = edge
      this.activeEdge = edge
      this.dragging = true
      this.startTx = tx
      this.startTy = ty
      this.startW = this.boxW
      this.startH = this.boxH
      this.startBottom = this.boxBottom
      this.startOffX = this.offX
      this.startInset = this.sideInset
      return
    }
    if (e.type === TouchType.Move && this.dragEdge === edge) this.moveEdge(edge, tx, ty)
  }
  private moveEdge(edge: string, tx: number, ty: number): void {
    if (!Number.isFinite(tx) || !Number.isFinite(ty)) return
    const dx: number = tx - this.startTx
    const dy: number = ty - this.startTy
    if (!this.floating()) {
      if (edge === 'left' || edge === 'right') {
        this.sideInset = this.clamp(this.startInset + (edge === 'left' ? dx : -dx), 0, this.maxSideInset())
        return
      }
      const top = edge === 'top'
      const bottom = edge === 'bottom'
      const limit = top ? this.maxFixedHeight() : this.maxBottomOffset(this.startBody + HEADER_HEIGHT + 8)
      if (top) this.boxH = this.clamp(this.startH - dy, 180, limit)
      else if (bottom) {
        const delta = this.clamp(-dy, -this.startBottom, this.startH - 180)
        this.boxH = this.startH - delta
        this.boxBottom = this.startBottom + delta
      } else this.boxBottom = this.clamp(this.startBottom - dy, 0, limit)
      // Reserve the entire upward range once, independently of any raised card.
      const room = !bottom && !this.reserved && dy < 0 ? Math.max(0, limit - (top ? this.startH : this.startBottom)) : 0
      if (room > 0) this.reserved = true
      this.onPreview(this.startBody + (this.boxH - this.startH), this.boxBottom, room)
      return
    }
    if (edge === 'move') {
      const screen: number[] = panelLayout.screenSizeVp()
      const room = Math.max(0, screen[0] - this.startW)
      this.offX = room > 0 ? this.clamp(this.startOffX + dx / room, 0, 1) : 0
      this.boxBottom = this.clamp(this.startBottom - dy, 0, this.maxBottomOffset(this.boxH))
    } else {
      const bounds = panelLayout.floatingResize(edge, this.startW, this.startH, this.startOffX, this.startBottom, dx, dy)
      this.boxW = Math.min(bounds[0], panelLayout.screenSizeVp()[0])
      this.boxH = bounds[1]
      this.offX = bounds[2]
      this.boxBottom = bounds[3]
    }
    panelLayout.setFloatingBounds(this.boxW, this.boxH, this.offX, this.boxBottom, false)
  }
  @Builder edgeBar(edge: string) {
    Row()
      .width(edge === 'top' || edge === 'bottom' ? '55%' : 18)
      .height(edge === 'top' || edge === 'bottom' ? 18 : '55%')
      .justifyContent(FlexAlign.Center).alignItems(VerticalAlign.Center)
      .backgroundColor(Color.Transparent)
      // 手柄贴边，触摸热区向键区扩展。
      .responseRegion({ x: edge === 'right' ? -12 : 0, y: edge === 'bottom' ? -12 : 0,
        width: edge === 'left' || edge === 'right' ? 30 : '100%', height: edge === 'top' || edge === 'bottom' ? 30 : '100%' })
      .hitTestBehavior(edge === 'left' || edge === 'right' ? HitTestMode.Block : HitTestMode.Default)
      .accessibilityText(`拖动调整键盘${edge === 'top' ? '上边高度' : edge === 'bottom' ? '底边高度' : edge === 'left' ? '左边' : '右边'}`)
      .onTouch((e: TouchEvent) => this.edgeTouch(edge, e))
    if (edge === 'top' || edge === 'bottom') {
      Column({ space: 4 }) {
        Row().width(20).height(1.5).borderRadius(1).backgroundColor(Color.White)
        Row().width(20).height(1.5).borderRadius(1).backgroundColor(Color.White)
      }.hitTestBehavior(HitTestMode.None).opacity(this.activeEdge === edge ? 1 : 0.85)
    } else {
      Row({ space: 4 }) {
        Column().height(20).width(1.5).borderRadius(1).backgroundColor(Color.White)
        Column().height(20).width(1.5).borderRadius(1).backgroundColor(Color.White)
      }.hitTestBehavior(HitTestMode.None).opacity(this.activeEdge === edge ? 1 : 0.85)
    }
  }
  @Builder resizeAction(mark: string, label: string) {
    Column({ space: 4 }) {
      Stack() {
        ImeToolIcon({ glyph: mark, iconSize: 18, foreground: Color.Black })
      }.width(34).height(34).borderRadius(17).backgroundColor(Color.White)
      Text(label).fontSize('11vp').fontColor(Color.White).maxLines(1)
    }.width(this.actionKeyW()).height(this.actionKeyH() + 8).justifyContent(FlexAlign.Center)
      .accessibilityGroup(true).accessibilityText(label)
  }
  build() {
    Stack() {
      Column()
        .width('100%').height('100%')
        .backgroundColor(Color.Black).opacity(0.59)
        // The real keyboard remains mounted underneath. Blank space in the
        // resize overlay must not type keys or start a long press.
        .hitTestBehavior(HitTestMode.Block).borderRadius(this.floating() ? 16 : 12)
        .onTouch((e: TouchEvent) => e.stopPropagation())
      Stack() { this.edgeBar('top') }
        .width('100%').height(18).position({ x: 0, y: 0 })
      Stack() { this.edgeBar('bottom') }
        .width('100%').height(18).position({ x: 0, y: this.areaH - 18 })
      Stack() { this.edgeBar('left') }
        .width(18).height('100%').position({ x: 0, y: 0 })
      Stack() { this.edgeBar('right') }
        .width(18).height('100%').position({ x: this.areaW - 18, y: 0 })
      Row({ space: this.actionGap() }) {
        Stack() { this.resizeAction('close', '取消') }
          .hitTestBehavior(HitTestMode.Block).onClick(() => this.closeEditor(false))
        Stack() { this.resizeAction('resizeReset', '重置') }
          .hitTestBehavior(HitTestMode.Block).onClick(() => this.reset())
        Stack() { this.resizeAction('resizeMove', '移动') }
          .hitTestBehavior(HitTestMode.Block).onTouch((e: TouchEvent) => this.edgeTouch('move', e))
        Stack() { this.resizeAction('resizeDone', '确定') }
          .hitTestBehavior(HitTestMode.Block).onClick(() => this.closeEditor(true))
      }.width(this.actionBarW()).height(this.actionKeyH() + 8).justifyContent(FlexAlign.Center)
    }.width('100%').height('100%').zIndex(10)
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
  @State private catalogueColumns: number = 5
  @LocalStorageProp('toolbarActions') slots: string[] = []

  aboutToAppear(): void {
    // 草稿由 Panel 在进入编辑态时已初始化（initToolbarDraft），这里只补
    // 选中态：组件晚于 HeaderBar 挂载，必须在这里再同步一次草稿，避免
    // 顶部预览条挂载时草稿还是空的。
    // 草稿深拷贝：取消必须能完全回退（Android updateDraft 只改本地 visible，
    // confirm() 才写 prefs 的 ime_toolbar_order/hidden）。
    // 含空串占位的 <4 槽位是合法编辑态（删槽后为空槽），原样带入草稿，
    // 空槽显示和移除操作均由顶部 HeaderBar 负责。
    if ((this.draftSlots || []).length === 0 && (this.draftTools || []).length === 0) {
      this.draftSlots = (this.slots || []).slice()
      this.draftTools = session.imeToolOrder()
    }
    this.selected = this.draftSlots.length > 0 ? this.draftSlots[0] : ''
  }

  /** 取消：丢弃草稿直接关闭，不触碰任何持久化（等价 Android onClose）。
   *  草稿状态归 Panel，这里只经回调收尾（清草稿 + 关面板）。 */

  /** 确认：一次落盘（槽位 + 工具页顺序/可见性），然后回工具页。 */
  private confirm(): void { this.onConfirm() }


  private slotVisible(id: string): boolean {
    return this.draftSlots.includes(id)
  }

  private slotCount(): number {
    return this.draftSlots.filter((id: string) => id !== '').length
  }

  private addToToolbar(id: string): void {
    if (this.slotVisible(id)) return
    if (this.slotCount() >= 4) {
      session.setKeyboardNotice('工具栏已满，请先移除一项')
      return
    }
    this.getUIContext().animateTo({ duration: imeStorage.get<boolean>('imeReducedMotion') ? 0 : 220, curve: Curve.EaseOut }, () => {
      const next = this.draftSlots.slice()
      const empty = next.indexOf('')
      if (empty < 0) next.push(id)
      else next[empty] = id
      this.draftSlots = next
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
    for (const id of this.draftSlots) { if (id) push(imeTool(id)) }
    return out
  }

  // HM-R4: 「键盘选择」(modes) 与「切换输入法」(system) 从展开工具页目录
  // 删除——底部模式浮框 (ImeModeSwitcher) 已覆盖这两项的切换能力。过滤在
  // catalogue() 入口收口，工具栏编辑可选区与展开工具页都不再出现。
  private catalogueExcluded(id: string): boolean {
    return id === 'modes' || id === 'system'
  }

  @Builder catalogueTile(spec: ImeToolSpec) {
    Column({ space: 4 }) {
      Stack() {
        ImeToolIcon({ glyph: spec.id, iconSize: ImeMetrics.TOOLBAR_ICON,
          foreground: this.slotVisible(spec.id) ? $r('app.color.ime_choice_highlight') : ImeTheme.label })
      }.width(44).height(44).borderRadius(9)
        .backgroundColor(this.slotVisible(spec.id) ? $r('app.color.ime_panel_selected') : ImeTheme.key)
      Text(spec.label).fontSize('12vp').fontColor(ImeTheme.label).maxLines(1)
        .minFontSize('8vp').maxFontSize('12vp').textAlign(TextAlign.Center)
    }.width('100%').alignItems(HorizontalAlign.Center)
      .enabled(!this.slotVisible(spec.id))
      .accessibilityText(spec.label + (this.slotVisible(spec.id) ? '，已添加' : '，点按添加到工具栏'))
      .onClick(() => this.addToToolbar(spec.id))
  }

  build() {
    Grid() {
      ForEach(this.catalogue(), (spec: ImeToolSpec) => {
        GridItem() {
          this.catalogueTile(spec)
        }.height(66)
      }, (spec: ImeToolSpec) => spec.id)
    }.columnsTemplate('1fr '.repeat(this.catalogueColumns).trim()).rowsGap(8)
      .onAreaChange((_old: Area, area: Area) => {
        const width = Number(area.width)
        if (width > 0) this.catalogueColumns = Math.max(1, Math.min(5, Math.floor(width / 50)))
      })
      .width('86%').constraintSize({ maxWidth: 360 }).layoutWeight(1)
      .padding({ top: 10, bottom: 10 }).scrollBar(BarState.Auto).edgeEffect(EdgeEffect.None)
      .backgroundColor($r('app.color.ime_panel_surface')).borderRadius(16)
  }
}

@Component
export struct ImeFunctionPanels {
  @Link panel: string
  @Link raisedPanel: string
  @Link keyboard: string
  @Prop shortVoice: boolean = false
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
  @LocalStorageProp('connected') connected: boolean = false
  @LocalStorageProp('editorVerified') editorVerified: boolean = false
  @LocalStorageProp('password') password: boolean = true
  @LocalStorageProp('fullAccess') fullAccess: boolean = false
  @LocalStorageProp('pendingCommit') pendingCommit: boolean = false
  @LocalStorageProp('commitNeedsConfirmation') confirmPending: boolean = false
  @LocalStorageProp('writeInFlight') writing: boolean = false
  @LocalStorageProp('voicePhase') voicePhase: string = 'idle'
  @LocalStorageProp('voiceHolding') voiceHolding: boolean = false
  @LocalStorageProp('actorBlocked') actorBlocked: boolean = false
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @State private toolPageIndex: number = 0
  @State private toolIndicator: number = 0
  toolSwiper: SwiperController = new SwiperController()
  onToolPage: (section: number, count: number) => void = () => {}
  @LocalStorageProp('imeReducedMotion') toolReducedMotion: boolean = false
  @LocalStorageProp('letterGestureMode') inkMode: string = 'NormalTap'

  /** 进入「定制工具栏」时初始化草稿（深拷贝，取消可完全回退）。
   *  草稿所有权在 InputMethodPanel 的 toolbarPreviewBar 链路：Panel 在其
   *  aboutToAppear 初始化、取消时由 Panel 自行重置（其 cancelToolbarEdit
   *  会 initToolbarDraft 回滚挂载态），故本组件不再重复 init —— 再次打开
   *  编辑页时若沿用残草稿，预览条（Panel 链路）与下方网格（本链路）会分叉，
   *  因此这里在每次进入定制工具栏面板时统一经 @Link 回置 Panel 草稿。 */
  private initToolbarDraft(): void {
    this.draftSlots = (this.storedSlots || []).slice()
    this.draftTools = session.imeToolOrder()
  }

  private removeDraftSlot(id: string): void {
    this.draftSlots = this.draftSlots.map((item: string) => item === id ? '' : item)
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
    return session.imeToolOrder().filter((id: string) => id !== 'modes' && id !== 'system').concat(['keyboardInk'])
  }

  private showToolPage(index: number): void {
    const count = this.pages().length - 2
    this.toolPageIndex = Math.max(0, Math.min(index, count + 1))
    this.indicateToolPage(this.toolPageIndex)
  }

  private indicateToolPage(index: number): void {
    const count = this.pages().length - 2
    this.toolIndicator = Math.max(0, Math.min(index, count + 1))
    this.onToolPage(Math.max(0, this.toolIndicator - count + 1), count)
  }

  /** Two rows per page, preserving the stored order across width changes. */
  private pages(): string[][] {
    const all = this.tools()
    const pages: string[][] = []
    const count = 4 * 2
    for (let i = 0; i < all.length; i += count) pages.push(all.slice(i, i + count))
    if (!pages.length) pages.push([])
    pages.push(IME_MODES, IME_FORM_IDS)
    return pages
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
      case 'handwriting': this.runLayout('手写'); break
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

  // Consume the tap once when the panel has bound its local storage.
  private selectTool(id: string): void {
    if (id === 'photo') {
      session.openPhotoCapture(false, true)
      this.panel = '拍照输入'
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
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: 4 }) {
        ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON })
        Text(this.tileLabel(id)).fontSize('13vp').fontColor(ImeTheme.label).maxLines(1)
          .minFontSize('10vp').maxFontSize('13vp').textOverflow({ overflow: TextOverflow.Ellipsis })
      }.width('100%').height('100%').constraintSize({ maxWidth: 76, maxHeight: 76 })
        .justifyContent(FlexAlign.Center).padding({ left: 2, right: 2 })
        .backgroundColor(ImeTheme.key).borderRadius(16)
    }.width('100%').height('100%')
    .accessibilityText(imeToolLabel(id))
    .onClick(() => this.selectTool(id))
  }

  private editAllowed(clipboard: boolean): boolean {
    return this.connected && this.editorVerified && !this.password && !this.live && !this.actorBlocked &&
      !this.pendingCommit && !this.confirmPending && !this.writing && !this.voiceHolding &&
      this.voicePhase === 'idle' && (!clipboard || this.fullAccess)
  }

  @Builder editKey(label: string, clipboard: boolean, action: () => void) {
    Button(label).layoutWeight(1).height(44).fontSize('14vp').fontColor(ImeTheme.label)
      .backgroundColor(ImeTheme.key).borderRadius(9).enabled(this.editAllowed(clipboard))
      .onClick(() => { if (this.editAllowed(clipboard)) action() })
  }

  @Builder editorPanel() {
    Scroll() {
      Column({ space: 6 }) {
        Row({ space: 4 }) {
          this.editKey('全选', false, () => session.selectAll())
          this.editKey('复制', true, () => session.copySelection())
          this.editKey('剪切', true, () => session.cutSelection())
          this.editKey('粘贴', true, () => session.pasteSelection())
        }.width('100%')
        Row({ space: 4 }) {
          this.editKey('左移', false, () => session.moveCursor(3))
          this.editKey('右移', false, () => session.moveCursor(4))
          this.editKey('扩展←', false, () => session.selectByMovement(3))
          this.editKey('扩展→', false, () => session.selectByMovement(4))
        }.width('100%')
        Button('返回工具').height(44).onClick(() => { this.panel = '工具' })
      }.width('100%').padding(4)
    }.width('100%').layoutWeight(1)
  }

  @Builder toolPage(items: string[]) {
    Grid() {
      ForEach(items, (id: string) => {
        GridItem() {
          if (id === 'keyboardInk') { this.keyboardInkTile() }
          else { this.tile(id) }
        }
      }, (id: string) => id)
    }
    .columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
    .columnsGap(8).rowsGap(8).width('100%').constraintSize({ maxWidth: 520 }).layoutWeight(1)
  }

  @Builder keyboardInkTile() {
    Column({ space: 4 }) {
      ImeToolIcon({ glyph: 'handwriting', iconSize: ImeMetrics.TOOLBAR_ICON,
        foreground: this.inkMode === 'OverlayHandwriting' ? ImeTheme.candidatePrimary : ImeTheme.label })
      Text('键盘手写').fontSize('13vp').minFontSize('10vp').maxFontSize('13vp').maxLines(1)
        .fontColor(this.inkMode === 'OverlayHandwriting' ? ImeTheme.candidatePrimary : ImeTheme.label)
    }.width('100%').height('100%').constraintSize({ maxWidth: 76, maxHeight: 76 })
      .justifyContent(FlexAlign.Center).borderRadius(16)
      .backgroundColor(this.inkMode === 'OverlayHandwriting' ? $r('app.color.ime_panel_selected') : ImeTheme.key)
      .accessibilityGroup(true).accessibilityText(this.inkMode === 'OverlayHandwriting' ? '键盘手写，已开启' : '键盘手写，已关闭')
      .enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.confirmPending && !this.writing)
      .onClick(() => session.toggleKeyboardInk())
  }
  private choiceSelected(id: string, forms: boolean): boolean {
    return forms ? this.layout === id : this.zh && currentKeyboardModeId(this.keyboard) === id
  }

  @Builder choicePage(items: string[], forms: boolean) {
    Grid() {
      ForEach(items, (id: string, index: number) => {
        GridItem() {
          Stack({ alignContent: Alignment.Center }) {
            Column({ space: 4 }) {
              ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON,
                foreground: this.choiceSelected(id, forms) ? ImeTheme.candidatePrimary : ImeTheme.secondary })
              Text(forms ? IME_FORM_LABELS[index] : IME_MODE_FULL_LABELS[index])
                .fontSize('14vp').minFontSize('10vp').maxFontSize('14vp').maxLines(1)
                .fontColor(this.choiceSelected(id, forms) ? ImeTheme.candidatePrimary : ImeTheme.label)
            }.width('100%').height('100%').constraintSize({ maxWidth: 88, maxHeight: 88 })
              .justifyContent(FlexAlign.Center).backgroundColor(ImeTheme.key).borderRadius(16)
          }.width('100%').height('100%').accessibilityGroup(true)
            .accessibilityText((forms ? IME_FORM_LABELS[index] : IME_MODE_FULL_LABELS[index]) +
              (this.choiceSelected(id, forms) ? '，已选中' : '，点击切换'))
            .onClick(() => {
              if (forms) { panelLayout.select(id); this.panel = '' }
              else this.runLayout(id)
            })
        }
      }, (id: string) => id)
    }.columnsTemplate('1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
      .columnsGap(8).rowsGap(8).width('100%').constraintSize({ maxWidth: 520 }).layoutWeight(1)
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
                if (items[0] === IME_MODES[0]) {
                  this.choicePage(items, false)
                } else if (items[0] === IME_FORM_IDS[0]) {
                  this.choicePage(items, true)
                } else {
                  this.toolPage(items)
                }
              }.padding({ left: 4, right: 4, top: 4, bottom: 0 }).layoutWeight(1).width('100%')
            }, (items: string[]) => items.join(','))
          }.loop(false).indicator(false).index(this.toolPageIndex).layoutWeight(1).width('100%')
            .duration(this.toolReducedMotion ? 0 : 200).curve(Curve.EaseOut)
            .onAppear(() => { this.showToolPage(this.toolPageIndex) })
            .onAnimationStart((_from: number, target: number) => { this.indicateToolPage(target) })
            .onAnimationEnd((index: number) => { this.indicateToolPage(index) })
            .onChange((index: number) => { this.showToolPage(index) })
          Row({ space: 0 }) {
            Blank().layoutWeight(1)
            ForEach(this.pages(), (_items: string[], index: number) => {
              Stack() {
                Text('').width(index === this.toolIndicator ? 16 : 5).height(5).borderRadius(3)
                  .backgroundColor(index === this.toolIndicator ? $r('app.color.ime_choice_highlight') : ImeTheme.secondary)
                  .opacity(index === this.toolIndicator ? 1 : 0.25)
                  .animation({ duration: this.toolReducedMotion ? 0 : 200, curve: Curve.EaseOut })
              }.width(24).height(24)
                .accessibilityText(`第 ${index + 1} 页，共 ${this.pages().length} 页`)
                .onClick(() => { this.toolSwiper.changeIndex(index, !this.toolReducedMotion) })
            }, (_items: string[], index: number) => `dot${index}`)
            Blank().layoutWeight(1)
          }.height(ImeMetrics.PAGE_DOT_BAR_HEIGHT).width('100%').justifyContent(FlexAlign.Center)
            .padding({ top: ImeMetrics.PAGE_DOT_TOP_CLEARANCE })
            .gesture(PanGesture({ direction: PanDirection.Horizontal, distance: 24 })
              .onActionEnd((event: GestureEvent) => {
                if (event.offsetX < -24) this.toolSwiper.showNext()
                else if (event.offsetX > 24) this.toolSwiper.showPrevious()
              }))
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
      else if (this.panel === '语音') { ImeVoice({ panel: $panel, shortSurface: this.shortVoice }) }
      else if (this.panel === '剪贴板') { ImeClipboard({ panel: $panel }) }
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

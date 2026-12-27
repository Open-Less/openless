import { inputSession as session, imeStorage } from '../../inputmethod/InputSession'
import { connectComputer, disconnectComputer, remoteComputers, savedPairing, sendComputerText, validComputerText } from '../../imeactor/RemoteComputerStore'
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

import { ImeVoice } from './ImeVoicePanel'
export { ImeVoice }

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
    .enabled(this.sendEnabled())
    .accessibilityText(this.sendHelpText() + (this.sendEnabled() ? '' : '，不可用'))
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
    // HM-V2: 卡片固定高度（与 raised 占位同源）+ 两行固定槽高，任何预览/
    // 状态文案刷新都不会改变卡片自身高度或引起内部重排跳动。
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.topSelector()
        Blank()
        this.closeButton()
      }.width('100%').height(36).alignItems(VerticalAlign.Center)
      // 固定 44vp 内容槽：引擎未就绪/已就绪两态切换也不改变槽高。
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
            Text(this.displayText()).fontSize('13vp').width('100%')
          }.layoutWeight(1).height(44).scrollBar(BarState.Off)
            .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 4, bottom: 4 })
            .accessibilityText(this.polish ? '润色预览' : '译文预览')
          this.sendArrowButton()
        }
      }.width('100%').height(44).alignItems(VerticalAlign.Center)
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
  @State private devices: string[] = []
  @State private notice: string = '正在读取电脑列表'
  private revision: number = 0
  @State private connected: boolean = false
  @State private busy: boolean = false
  private fingerprint: string = ''
  private confirmation: number = 0
  aboutToAppear(): void { this.refreshDevices() }
  aboutToDisappear(): void { this.closeConnection() }
  private closeConnection(): void {
    this.revision++
    if (this.connected || this.busy) disconnectComputer().catch(() => {})
    this.connected = false
    this.busy = false
    this.fingerprint = ''
  }
  private async refreshDevices(): Promise<void> {
    const revision = ++this.revision
    try {
      const devices = await remoteComputers()
      if (revision !== this.revision) return
      this.devices = devices
      if (!devices.includes(this.device)) this.device = devices[0] || '选择目标电脑'
      this.notice = devices.length ? '未连接 · 点按连接' : '点按添加电脑'
    } catch (_) {
      if (revision === this.revision) this.notice = '读取失败，点按重试'
    }
  }
  private onlyDevice(): string {
    return this.devices.length === 1 ? this.devices[0] : ''
  }
  private async pickDevice(item: string): Promise<void> {
    if (this.busy) return
    this.closeConnection()
    if (!item) { session.openComputerPairing(''); return }
    if (session.privacyRestricted()) { this.notice = '请先开启完全访问'; return }
    this.device = item
    const revision = this.revision
    this.busy = true
    this.notice = '正在连接…'
    try {
      const pairing = await savedPairing(item)
      if (revision !== this.revision) return
      if (session.privacyRestricted()) { this.notice = '请先开启完全访问'; return }
      await connectComputer(pairing)
      if (revision !== this.revision) return
      this.connected = true
      this.fingerprint = pairing.cert_sha256 || ''
      this.notice = '已连接 · 选中文字后发送'
    } catch (_) {
      if (revision === this.revision) this.notice = '连接失败 · 点按重新扫码'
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
    try {
      const pairing = await savedPairing(this.device)
      if (revision !== this.revision) return
      if (pairing.cert_sha256 !== this.fingerprint) throw new Error('changed_device')
      if (binding !== session.bindingVersion() || session.remoteSelectionText() !== text) {
        this.notice = '选区有变化，请重新确认'; return
      }
      this.notice = '发送中…'
      await sendComputerText(text, this.device, this.fingerprint)
      if (revision === this.revision) this.notice = '电脑已确认上屏'
    } catch (_) {
      if (revision === this.revision) {
        this.closeConnection()
        this.notice = '未确认上屏，请先检查电脑'
      }
    } finally { if (revision === this.revision) this.busy = false }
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
          .onClick(() => this.pickDevice(item))
      }, (item: string) => 'pc-' + item)
    }
  }
  @Builder topSelector() {
    // 无设备时提供添加入口；仅 1 台时直接点按连接（无选择框）；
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
        .accessibilityText('目标电脑，点按连接')
        .onClick(() => this.pickDevice(this.onlyDevice()))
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
        Text(this.notice)
          .fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
          .backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 10, bottom: 10 })
          .accessibilityText('连接状态').onClick(() => {
            if (this.notice.includes('重试')) this.refreshDevices()
            else if (this.notice.includes('扫码')) session.openComputerPairing(this.device)
            else if (!this.connected) this.pickDevice(this.devices.length ? this.device : '')
          })
        Stack({ alignContent: Alignment.Center }) {
          ImeToolIcon({ glyph: 'send', iconSize: 20, foreground: '#FFFFFF' })
        }.width(44).height(40).borderRadius(12).backgroundColor(ImeTheme.accent)
          .opacity(this.connected && !this.busy ? 1 : 0.35)
          .enabled(this.connected && !this.busy)
          .accessibilityText((this.connected && !this.busy) ? '预览并发送选中文字到电脑' :
            (this.busy ? '正在连接或发送，暂时不可用' : '未连接电脑，发送不可用'))
          .onClick(() => this.confirmSend())
      }.width('100%').height(44).alignItems(VerticalAlign.Center)
    }.width('100%').height(RAISED_COMPUTER_HEIGHT).padding({ left: 10, right: 10, top: 6, bottom: 6 })
    .onVisibleAreaChange([0], (visible: boolean) => {
      if (!visible) this.closeConnection()
      else if (!this.busy && !this.connected) this.refreshDevices()
    })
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
    this.boxBottom = panelLayout.panelBottomOffsetVp()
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
  /** Fixed height uses the same display cap as the native panel. */
  private maxFixedHeight(): number {
    const screen: number[] = panelLayout.screenSizeVp()
    const inset = imeStorage.get<number>('keyboardBottomSafeInset') || 0
    const fitted = Math.floor(screen[1] * 0.85) - inset - PILL_RAISE_VP
    return Math.max(180, Math.min(720, fitted, screen[1] - this.startBottom - inset - PILL_RAISE_VP))
  }
  /** 距底上限：键盘底边抬升的同时上边线仍须留在画面内。 */
  private maxBottomOffset(heightVp: number): number {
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
      panelLayout.setPanelBottomOffset(this.boxBottom)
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
    panelLayout.setPanelBottomOffset(0)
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
      if (this.dragEdge !== edge || (e.type === TouchType.Up && !point && e.changedTouches.length > 0)) return
      // Up may have the only displacement, or no coordinates at all.
      if (e.type === TouchType.Up && point) this.moveEdge(edge, point.displayX, point.displayY)
      if (e.type === TouchType.Cancel) {
        this.boxW = this.startW; this.boxH = this.startH; this.boxBottom = this.startBottom
        this.offX = this.startOffX; this.sideInset = this.startInset
      }
      this.dragEdge = ''; this.dragPointer = -1; this.activeEdge = ''; this.dragging = false
      const vertical = edge === 'top' || edge === 'bottom' || edge === 'move'
      if (e.type === TouchType.Up || this.floating()) this.persist(edge)
      if (vertical && !this.floating()) this.onPreview(-1, -1, 0)
      return
    }
    if (!point) return
    const tx: number = point.displayX
    const ty: number = point.displayY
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
      .backgroundColor(this.activeEdge === edge ? ImeTheme.accent : ImeTheme.key)
      .opacity(this.voice() ? 0.4 : 1)
      .borderRadius(9)
      .border({ width: 1, color: this.activeEdge === edge ? ImeTheme.accent : ImeTheme.secondary })
      // 手柄贴边，触摸热区向键区扩展。
      .responseRegion({ x: edge === 'right' ? -12 : 0, y: edge === 'bottom' ? -12 : 0,
        width: edge === 'left' || edge === 'right' ? 30 : '100%', height: edge === 'top' || edge === 'bottom' ? 30 : '100%' })
      .hitTestBehavior(edge === 'left' || edge === 'right' ? HitTestMode.Block : HitTestMode.Default)
      .accessibilityText(`拖动调整键盘${edge === 'top' ? '上边高度' : edge === 'bottom' ? '底边高度' : edge === 'left' ? '左边' : '右边'}`)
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
        // The real keyboard remains mounted underneath. Blank space in the
        // resize overlay must not type keys or start a long press.
        .hitTestBehavior(HitTestMode.Block).borderRadius(this.floating() ? 16 : 12)
        .onTouch((e: TouchEvent) => e.stopPropagation())
      // 真实键盘边界描边（四边条带贴在边界上直接拖）。
      Column()
        .width('100%').height('100%')
        .backgroundColor(Color.Transparent)
        .border({ width: this.activeEdge !== '' ? 2.5 : 1.5,
          color: this.activeEdge !== '' ? ImeTheme.accent : ImeTheme.secondary })
        .borderRadius(this.floating() ? 16 : 12).hitTestBehavior(HitTestMode.Transparent)
      Stack() { this.edgeBar('top') }
        .width('100%').height(18).position({ x: 0, y: 0 })
      Stack() { this.edgeBar('bottom') }
        .width('100%').height(18).position({ x: 0, y: this.areaH - 18 })
      Stack() { this.edgeBar('left') }
        .width(18).height('100%').position({ x: 0, y: 0 })
      Stack() { this.edgeBar('right') }
        .width(18).height('100%').position({ x: this.areaW - 18, y: 0 })
      Row({ space: this.actionGap() }) {
        Text('取消').fontSize('12vp').fontColor(ImeTheme.label).width(this.actionKeyW()).height(this.actionKeyH())
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(14)
          .accessibilityText('取消并恢复原大小与位置').onClick(() => this.closeEditor(false))
        Text('重置').fontSize('12vp').fontColor(ImeTheme.label).width(this.actionKeyW()).height(this.actionKeyH())
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(14)
          .accessibilityText('恢复默认大小与位置').onClick(() => this.reset())
        Text('移动').fontSize('12vp').fontColor(ImeTheme.label).width(this.actionKeyW()).height(this.actionKeyH())
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.key).borderRadius(14)
          .accessibilityText(this.floating() ? '拖动移动键盘' : '上下拖动移动键盘')
          .onTouch((e: TouchEvent) => this.edgeTouch('move', e))
        Text('确定').fontSize('12vp').fontColor(ImeTheme.accent).width(this.actionKeyW()).height(this.actionKeyH())
          .textAlign(TextAlign.Center).backgroundColor(ImeTheme.selected).borderRadius(14)
          .border({ width: 1, color: ImeTheme.accent })
          .accessibilityText('确定并保存大小与位置').onClick(() => this.closeEditor(true))
      }.width(this.actionBarW()).height(this.actionKeyH() + 8).justifyContent(FlexAlign.Center)
      .backgroundColor(ImeTheme.panel).borderRadius(16)
      .border({ width: 1, color: ImeTheme.separator })
      .shadow({ radius: 8, color: ImeTheme.shadow, offsetY: 2 })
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

  private slotCount(): number {
    return this.draftSlots.filter((id: string) => id !== '').length
  }

  private addToToolbar(id: string): void {
    // HM-Q5：点下方任意工具平滑加入顶部工具栏；已满 4 项只提示不改状态。
    if (this.slotCount() >= 4) {
      session.setKeyboardNotice('工具栏已满，请先移除一项')
      return
    }
    this.getUIContext().animateTo({ duration: this.reducedMotion() ? 0 : 220, curve: Curve.EaseOut }, () => {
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
      }.width(38).height(38)
      Text(spec.label).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(1)
        .minFontSize('8vp').maxFontSize('11vp').textAlign(TextAlign.Center)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
    }.width('100%').height(76).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
    .padding({ left: 4, right: 4 })
    .opacity(this.slotCount() < 4 ? 1 : 0.45)
    .enabled(this.slotCount() < 4 || this.slotVisible(spec.id))
    .accessibilityText(spec.label + (this.slotCount() < 4 ? '，点按添加到工具栏' :
      (this.slotVisible(spec.id) ? '，点按移除' : '，工具栏已满，移除一项后可添加')))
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
      Text(this.slotCount() >= 4 ? '工具栏已满（4/4），点顶部图标的「−」移除一项后可再添加' :
        `可选工具 · 已添加 ${this.slotCount()}/4，点按加入顶部工具栏`)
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
  @State private toolColumns: number = 4
  private toolSwiper: SwiperController = new SwiperController()
  private layouts: string[] = ['拼音九键', '拼音二十六键', '手写', '五笔键盘', '双拼键盘', '笔画键盘']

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
    return session.imeToolOrder().filter((id: string) => id !== 'modes' && id !== 'system')
  }

  private sizeTools(width: number): void {
    if (!Number.isFinite(width) || width <= 0) return
    // Two 4vp insets, three 8vp gaps and four 44vp touch targets.
    const columns = width < 208 ? 3 : 4
    if (columns === this.toolColumns) return
    const first = this.toolPageIndex * this.toolColumns * 2
    this.toolColumns = columns
    this.toolPageIndex = Math.min(this.pages().length - 1, Math.floor(first / (columns * 2)))
  }

  /** Two rows per page, preserving the stored order across width changes. */
  private pages(): string[][] {
    const all = this.tools()
    const pages: string[][] = []
    const count = this.toolColumns * 2
    for (let i = 0; i < all.length; i += count) pages.push(all.slice(i, i + count))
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
        GridItem() { this.tile(id) }
      }, (id: string) => id)
    }
    .columnsTemplate(this.toolColumns === 3 ? '1fr 1fr 1fr' : '1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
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
          }.loop(false).indicator(false).index(this.toolPageIndex).layoutWeight(1).width('100%')
            .onAreaChange((_old: Area, area: Area) => { this.sizeTools(Number(area.width)) })
            .onChange((index: number) => { this.toolPageIndex = index })
          Row({ space: 0 }) {
            Blank().layoutWeight(1)
            if (this.toolColumns === 4) { Blank().width(64) }
            ForEach(this.pages(), (_items: string[], index: number) => {
              Stack() {
                Text('').width(5).height(5).borderRadius(3)
                  .backgroundColor(index === this.toolPageIndex ? ImeTheme.accent : ImeTheme.secondary)
                  .opacity(index === this.toolPageIndex ? 1 : 0.25)
              }.width(24).height(24)
                .accessibilityText(`第 ${index + 1} 页，共 ${this.pages().length} 页`)
                .onClick(() => { this.toolPageIndex = index; this.toolSwiper.changeIndex(index) })
            }, (_items: string[], index: number) => `dot${index}`)
            Blank().layoutWeight(1)
            Text('文本编辑').fontSize('13vp').fontColor(ImeTheme.label).width(64).height(24)
              .textAlign(TextAlign.Center).onClick(() => { this.panel = '文本编辑' })
          }.height(ImeMetrics.PAGE_DOT_BAR_HEIGHT).width('100%').justifyContent(FlexAlign.Center)
            .padding({ top: ImeMetrics.PAGE_DOT_TOP_CLEARANCE })
        }.height('100%').width('100%')
      } else if (this.panel === '文本编辑') {
        this.editorPanel()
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

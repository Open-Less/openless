import { inputSession as session, assistantPackIssue, PolishPackOption, PolishPackCatalog } from '../../../inputmethod/InputSession'
import { RAISED_ASSISTANT_HEIGHT } from '../../../inputmethod/KeyboardMetrics'
import type { LiveStudio } from '../../../imeactor/ImeLiveController'
import { ImeTheme } from '../../../inputmethod/ImeTheme'
import { ImeToolIcon } from '../ImeToolIcon'

@Component
export struct AssistantPanel {
  @Link panel: string
  @Prop polish: boolean = false
  private langCodes: string[] = ['zh', 'en', 'ja', 'ko']
  @LocalStorageProp('actorStudio') @Watch('studioChanged') studio: LiveStudio = { raw: '', source: 'zh', target: 'en', preview: '', status: '', ink: [] }
  @LocalStorageProp('actorActive') @Watch('catalogChanged') live: boolean = false
  @LocalStorageProp('fullAccess') @Watch('catalogChanged') access: boolean = false
  @LocalStorageProp('actorPro') @Watch('catalogChanged') config: string = '{}'
  @LocalStorageProp('editorVerified') @Watch('catalogChanged') verified: boolean = false
  @LocalStorageProp('password') @Watch('catalogChanged') password: boolean = false
  @LocalStorageProp('voicePhase') @Watch('catalogChanged') voicePhase: string = ''
  @LocalStorageProp('privacyRestricted') @Watch('catalogChanged') restricted: boolean = false
  @LocalStorageProp('actorBlocked') @Watch('catalogChanged') blocked: boolean = false
  @LocalStorageProp('pendingCommit') pendingCommit: boolean = false
  @LocalStorageProp('commitNeedsConfirmation') needsConfirmation: boolean = false
  @LocalStorageProp('writeInFlight') writing: boolean = false
  @LocalStorageProp('preedit') preedit: string = ''
  private catalogActive: boolean = false
  private cardMounted: boolean = false
  @LocalStorageProp('cardText') cardText: string = ''
  @LocalStorageProp('cardEditing') cardEditing: boolean = false
  @LocalStorageProp('cardRevision') @Watch('moveCaret') cardRevision: number = 0
  @LocalStorageProp('cardCaret') cardCaret: number = 0
  private controller: TextInputController = new TextInputController()
  @State private restoreEditor: boolean = false
  private moveCaret(): void {
    const revision = this.cardRevision
    setTimeout(() => {
      if (this.cardMounted && this.cardEditing && !this.live && revision === this.cardRevision) {
        this.controller.caretPosition(this.cardCaret)
      }
    }, 0)
  }
  private assistantInstance: number = 0
  @State private packs: PolishPackOption[] = []

  @State @Watch('catalogFailed') private packIssue: string = ''
  @State private packBusy: boolean = false
  @State private styleId: string = ''
  aboutToAppear(): void {
    this.cardMounted = true
    this.catalogChanged()
  }
  private catalogChanged(): void {
    const ready = this.cardMounted && this.polish && !this.live && !this.blocked && this.engineReady() && this.verified &&
      !this.restricted && !this.password && this.voicePhase === 'idle' && !session.privacyRestricted()
    if (this.catalogActive === ready) return
    this.catalogActive = ready
    if (ready) { this.loadPacks(); return }
    this.assistantInstance++
    this.packBusy = false
    this.packIssue = ''
    this.packs = []
    this.styleId = ''
  }
  private retryPacks(): void {
    if (this.catalogActive && this.packIssue && !this.packBusy) this.loadPacks()
  }
  private packTitle(): string {
    const chosen = this.packs.find((row: PolishPackOption) => row.id === this.styleId)
    return chosen ? chosen.name : '选择风格'
  }
  private selectPack(id: string): void {
    if (!this.catalogActive || this.studio.aiBusy || !this.packs.some((row: PolishPackOption) => row.id === id)) return
    if (this.styleId === id) return
    session.actorAiCancel()
    this.styleId = id
  }
  private async loadPacks(): Promise<void> {
    if (this.packBusy || !this.polish || !this.engineReady() || session.privacyRestricted()) return
    const instance = ++this.assistantInstance
    this.packBusy = true
    this.packIssue = ''
    let expired = false
    let timer: number = -1
    try {
      const deadline = new Promise<PolishPackCatalog>((resolve) => {
        timer = setTimeout(() => { expired = true; resolve({ packs: [], truncated: false }) }, 5000)
      })
      const catalog = await Promise.race([session.polishPackOptions(), deadline])
      if (instance === this.assistantInstance && this.engineReady() && !session.privacyRestricted()) {
        // Never silently substitute a provider style for the user's active raw mode.
        const rawActive = catalog.packs.some((row: PolishPackOption) => row.id === 'builtin.raw' && row.active)
        const rows = catalog.packs.filter((row: PolishPackOption) => row.id !== 'builtin.raw')
        this.packs = rows
        this.styleId = rawActive ? '' : rows.find((row: PolishPackOption) => row.active)?.id || (rows.length ? rows[0].id : '')
        this.packIssue = expired ? '加载超时' : rows.length ? '' : catalog.truncated ? '请打开主应用同步' : '没有可用风格'
      }
    } catch (error) {
      if (instance === this.assistantInstance) {
        this.packs = []
        this.styleId = ''
        this.packIssue = assistantPackIssue(error as Error)
      }
    } finally {
      clearTimeout(timer)
      if (instance === this.assistantInstance) this.packBusy = false
    }
  }
  aboutToDisappear(): void {
    this.cardMounted = false
    this.catalogChanged()
    this.packBusy = false
    session.endCardInput()
    // HM-R3: 仅当确实有进行中的生成/已生成的预览时才取消并清状态；
    // 无输入未操作时面板卸载绝不写「已取消，原文保留」之类文案——那正是
    // 旧版取消翻译面板就莫名冒出该提示、且下次打开仍残留的根源。
    // 翻译/润色面板本身不再随工具页展开而卸载（见 InputMethodPanel
    // raised 卡常驻），这里只是最后的卸载兜底，静默清理不落文案。
    if (this.polish) {
      if (this.studio.aiBusy || this.studio.aiPreview) session.actorAiCancel()
    } else if (this.studio.aiBusy || this.studio.preview) {
      session.actorTranslationCancel(true)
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
  private displayText(): string {
    const preview = this.polish ? this.studio.aiPreview : this.studio.preview
    return preview || (this.cardEditing ? this.cardText : this.studio.raw) || (this.polish ? '点按输入' : '点按输入原文')
  }
  private writeNotice(): string {
    const message = (this.polish ? this.studio.aiStatus : this.studio.status) || ''
    if (this.studio.aiBusy || message.includes('已取消') || message.includes('预览')) return ''
    return message
  }
  private catalogFailed(): void {
    if (this.packIssue) this.showNotice(this.packIssue + '，点按重试')
  }
  private studioChanged(): void {
    const notice = this.writeNotice()
    this.showNotice(notice)
    if (this.polish && this.catalogActive && notice.startsWith('风格已变化') && !this.packBusy) {
      this.styleId = ''
      this.packs = []
      this.loadPacks()
    }
  }
  private showNotice(notice: string): void {
    if (!this.cardMounted || !notice) return
    try { this.getUIContext().getPromptAction().showToast({ message: notice, duration: 2000 }) } catch (_) {}
  }
  private selectLanguage(code: string): void {
    if (!this.cardMounted || !this.engineReady() || this.studio.aiBusy || !this.langCodes.includes(code)) return
    if (code === (this.studio.target || 'en')) {
      this.showNotice('目标语言已是' + this.langLabel(code))
      return
    }
    session.setTranslationLanguage(code)
  }
  @Builder closeButton() {
    Text('✕').fontSize('18vp').fontColor(ImeTheme.label).width(36).height(36)
      .textAlign(TextAlign.Center).accessibilityText('关闭并收起')
      .onClick(() => { this.panel = '' })
  }
  private statusText(): string {
    if (this.studio.aiBusy || this.packBusy || this.packIssue) return this.sendReason()
    const status = (this.polish ? this.studio.aiStatus : this.studio.status) || ''
    return status && !status.includes('已取消') ? status : this.sendReason()
  }
  @Builder optionMenu() {
    Menu() {
      if (this.polish) {
        ForEach(this.packs, (row: PolishPackOption) => {
          MenuItem({ content: row.name }).selected(row.id === this.styleId)
            .onChange(() => this.selectPack(row.id))
        }, (row: PolishPackOption) => row.id)
      } else {
        ForEach(this.langCodes, (code: string) => {
          MenuItem({ content: this.langLabel(code) }).selected(code === (this.studio.target || 'en'))
            .onChange(() => this.selectLanguage(code))
        }, (code: string) => code)
      }
    }.width(220)
  }
  @Builder topSelector() {
    if (this.polish && !this.live && this.engineReady() && this.packs.length > 0) {
      Text(this.packTitle() + ' ▾').fontSize('17vp').fontColor(ImeTheme.label)
        .constraintSize({ maxWidth: '50%' }).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 5, right: 5, top: 4, bottom: 4 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('风格包：' + this.packTitle()).enabled(!this.studio.aiBusy)
        .bindMenu(this.optionMenu())
    } else if (this.polish && !this.live && this.engineReady() && this.packIssue) {
      Button(this.packIssue.includes('主应用') ? '同步重试' : this.packIssue === '加载超时' ? '超时重试' : '重试')
        .height(36).fontSize('17vp').padding({ left: 5, right: 5 }).accessibilityText(this.packIssue + '，点按重试')
        .backgroundColor(ImeTheme.key).fontColor(ImeTheme.label).borderRadius(8)
        .onClick(() => this.retryPacks())
    } else if (this.polish) {
      Text('润色').fontSize('17vp').fontColor(ImeTheme.label).maxLines(1)
    } else {
      Text(this.langLabel(this.studio.target || 'en') + ' ▾').fontSize('17vp').fontColor(ImeTheme.label)
        .padding({ left: 5, right: 5, top: 4, bottom: 4 }).backgroundColor(ImeTheme.key).borderRadius(8)
        .accessibilityText('翻译目标语言选择器')
        .enabled(!this.studio.aiBusy)
        .bindMenu(this.optionMenu())
    }
  }
  /** Only the send arrow may request a write. */
  @Builder sendArrowButton() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.studio.aiBusy) {
        LoadingProgress().width(20).height(20).color('#FFFFFF')
      } else if (this.writeNotice().includes('失败') || this.writeNotice().includes('超时')) {
        Text('重试').fontSize('17vp').fontColor('#FFFFFF')
      } else {
        ImeToolIcon({ glyph: 'send', iconSize: 20, foreground: '#FFFFFF' })
      }
    }.width(44).height(40).borderRadius(12).backgroundColor(ImeTheme.accent)
    .opacity(this.sendEnabled() ? 1 : 0.35)
    .enabled(this.sendEnabled())
    .accessibilityText(this.sendHelpText() + (this.sendEnabled() ? '' : '，' + this.sendReason()))
    .onClick(() => this.sendAction())
  }
  private sendEnabled(): boolean {
    return !this.sendReason()
  }
  private sendReason(): string {
    if (this.studio.aiBusy) return this.polish ? '润色中…' : '翻译中…'
    if (this.polish) {
      if (this.live) return '事务模式暂不支持风格润色'
      if (this.blocked) return '请重新聚焦输入框'
      if (this.packBusy) return '风格尚未就绪'
      if (this.packIssue) return this.packIssue + '，请重试'
      if (!this.styleId) {
        if (this.password || this.restricted) return '隐私模式下不可润色'
        if (!this.verified) return '请先聚焦输入框'
        return this.voicePhase !== 'idle' ? '请先结束语音' : '请选择风格'
      }
      if (this.needsConfirmation || this.pendingCommit) return '请先确认上屏'
      if (this.writing || this.preedit) return '请先完成当前输入'
      if (this.cardEditing && Array.from(this.cardText).length > 1024) return '最多输入1024字'
    }
    return this.cardEditing && !this.cardText.trim() ? '请输入内容' : ''
  }
  private sendHelpText(): string {
    return this.polish ? '润色并上屏' : '翻译并上屏'
  }
  private sendAction(): void {
    if (!this.sendEnabled()) return
    if (this.polish) {
      const selected = this.packs.find((row: PolishPackOption) => row.id === this.styleId)
      if (selected) session.actorAiGenerate('polish', true, selected.id, selected.revision)
    } else if (this.live && this.studio.preview) session.actorTranslationCommit()
    else session.actorTranslationSource(true)
  }
  @Builder private draftEditor() {
    TextInput({ text: this.cardText.replace(/[\r\n]/g, ' '), placeholder: '点按输入', controller: this.controller })
      .layoutWeight(1).height('100%').fontSize('18vp').fontColor(ImeTheme.label)
      .placeholderColor(ImeTheme.secondary).backgroundColor(ImeTheme.key).borderRadius(8)
      .padding({ left: 8, right: 8, top: 4, bottom: 4 }).enableKeyboardOnFocus(false)
      .enableAutoFill(false).copyOption(CopyOptions.None).accessibilityText(this.polish ? '润色输入' : '翻译输入')
      .onFocus(() => session.beginCardInput())
      .onClick(() => session.beginCardInput())
      .onTextSelectionChange((start: number, end: number) => {
        session.cardSelection(this.cardRevision, start, end)
      })
      .onChange((value: string) => {
        if (value !== this.cardText.replace(/[\r\n]/g, ' ') && !session.cardEdit(this.cardRevision, value)) {
          this.restoreEditor = !this.restoreEditor
          this.moveCaret()
        }
      })
  }
  build() {
    Column({ space: 4 }) {
      Row({ space: 6 }) {
        if (this.engineReady()) {
          this.topSelector()
          Scroll() {
            Text(this.statusText()).fontSize('14vp').maxLines(1).fontColor(ImeTheme.secondary)
          }.layoutWeight(1).height(36).align(Alignment.Start).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        } else {
          Text(this.polish ? '润色' : '翻译').fontSize('17vp').fontColor(ImeTheme.label).layoutWeight(1)
        }
        this.closeButton()
      }.width('100%').height(36)
      Row({ space: 4 }) {
        if (!this.engineReady()) {
          Text(!this.access ? '未开启完全访问' : '功能未开启').fontSize('17vp').fontColor(ImeTheme.secondary)
            .layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          Button('启用').height(36).fontSize('17vp').onClick(() => this.enableFeature())
          Button('设置').height(36).fontSize('17vp').backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
        } else if (this.polish && this.live) {
          Text(this.sendReason()).fontSize('16vp').fontColor(ImeTheme.secondary).layoutWeight(1)
        } else {
          if (!this.live && !(this.polish ? this.studio.aiPreview : this.studio.preview) &&
            (this.cardEditing || !this.studio.raw)) {
            if (this.restoreEditor) {
              this.draftEditor()
            } else {
              this.draftEditor()
            }
          } else {
            Scroll() {
              Text(this.displayText().replace(/[\r\n]/g, ' ')).fontSize('18vp').maxLines(1).fontColor(ImeTheme.label)
            }.layoutWeight(1).height('100%').scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
              .align(Alignment.Start).backgroundColor(ImeTheme.key).borderRadius(8).padding({ left: 8, right: 8, top: 4, bottom: 4 })
              .accessibilityText(this.polish ? '润色预览' : '译文预览')
              .onClick(() => session.beginCardInput())
          }
          this.sendArrowButton()
        }
      }.width('100%').layoutWeight(1)
    }.width('100%').height(RAISED_ASSISTANT_HEIGHT).padding({ left: 6, right: 6, top: 4, bottom: 4 })
    .backgroundColor(ImeTheme.keyboard).borderRadius(14).clip(true)
  }
}

import { inputSession as session } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
import type { LiveStudio } from '../../imeactor/ImeLiveController'
import { ImeClipboard } from './ImeClipboard'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeInk } from './ImeInk'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode } from '../../inputmethod/ImeKeyboardMode'
import { ImeModeSwitcher } from './ImeModeSwitcher'
import { IME_TOOLS, IME_TOOLBAR_ACTIONS, ImeToolSpec, imeTool, imeToolLabel } from '../../inputmethod/ImeTools'

@Component
export struct ImeVoice {
  @Link panel: string
  @Prop compact: boolean = false
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('status') status: string = ''
  aboutToDisappear(): void {
    // Panel switches (hold-to-talk page swap) must not cancel a live hold;
    // the space-bar release / panel root touch decides when recording ends.
    if (this.phase === 'recording' || this.phase === 'starting') session.detachVoiceHold()
  }
  private canCopy(): boolean {
    return this.phase === 'preview_only' || this.phase === 'outcome_unknown'
  }
  private record(): void {
    if (this.phase === 'idle') session.startVoice()
    else if (this.phase === 'recording') session.stopVoice()
    else if (this.phase === 'review') session.confirmVoice()
  }
  build() {
    Column({ space: 8 }) {
      Text(this.canCopy() ? this.status : this.transcript || (this.phase === 'recording' ? '正在聆听…' : this.status))
        .maxLines(this.compact ? 1 : 2).fontSize('14vp')
      if (this.canCopy() && !this.compact) {
        Scroll() { Text(this.transcript).fontSize('14vp') }.layoutWeight(1).scrollBar(BarState.Off)
      }
      Row() {
        Text(this.phase === 'idle' ? '键盘' : this.phase === 'inserting' ? '' : '取消').enabled(this.phase !== 'inserting').layoutWeight(1).height(46).textAlign(TextAlign.Center)
          .onClick(() => {
            if (this.phase !== 'idle') session.cancelVoice()
            else if (this.compact) panelLayout.select('standard')
            else this.panel = ''
          })
        Button(this.phase === 'idle' ? '录音' : this.phase === 'recording' ? '停止' : this.phase === 'review' ? '上屏' :
          this.canCopy() ? '复制' : '…',
          { type: ButtonType.Circle }).width(this.compact ? 52 : 72).aspectRatio(1)
          .backgroundColor(this.phase === 'recording' ? ImeTheme.error : ImeTheme.accent).enabled(this.canCopy() || ['idle', 'recording', 'review'].includes(this.phase))
          .onClick(() => {
            if (this.canCopy()) session.copyVoice()
            else this.record()
          })
        Text(this.phase === 'idle' ? '⌫' : '').layoutWeight(1).height(46).enabled(this.phase === 'idle')
          .textAlign(TextAlign.Center).onClick(() => session.backspace())
      }.width('100%')
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
  }
}

@Component
struct AssistantPanel {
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
  build() {
    Column({ space: 8 }) {
      if (!this.engineReady()) {
        Text(!this.access ? '请先开启完全访问（设置 → 输入法 → 允许完全访问）' :
          '该功能未开启：点下方启用（本地润色 / 翻译无需先启动输入引擎）')
        Row({ space: 10 }) {
          Button(this.live ? '启用' : '启用增强模式').layoutWeight(1).onClick(() => this.enableFeature())
          Button('设置').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
            .onClick(() => session.settings())
        }.width('100%')
      } else {
        if (this.fallbackNote()) {
          Text(this.fallbackNote()).fontSize('11vp').fontColor(ImeTheme.secondary).maxLines(2)
        }
        Row({ space: 10 }) {
          if (!this.polish) {
            Text(this.studio.source).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => session.actorTranslationLanguage(true))
            Text('→').fontColor(ImeTheme.label)
            Text(this.studio.target).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => session.actorTranslationLanguage(false))
          } else {
            Text('风格 · ' + this.style).padding(8).backgroundColor(ImeTheme.key).borderRadius(8).onClick(() => this.styleOpen = !this.styleOpen)
          }
        }.width('100%').justifyContent(FlexAlign.Center)
        if (this.polish && this.styleOpen) {
          Flex({ wrap: FlexWrap.Wrap }) {
            ForEach(this.styles, (item: string) => {
              Text(item).fontSize('13vp').padding({ left: 12, right: 12, top: 7, bottom: 7 }).backgroundColor(item === this.style ? ImeTheme.accent : ImeTheme.key).fontColor(item === this.style ? Color.White : ImeTheme.label).borderRadius(14).onClick(() => { this.style = item; this.styleOpen = false })
            })
          }.width('100%').height(40)
        }
        Scroll() {
          Text(this.polish ? this.studio.aiPreview || this.studio.aiStatus || '选中文字后点击润色' :
            this.studio.preview || this.studio.status || '选择要翻译的文字')
        }.layoutWeight(1).scrollBar(BarState.Off)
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
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
  }
}

@Component
struct RemoteComputerPanel {
  @State private device: string = '选择目标电脑'
  @State private open: boolean = false
  private devices: string[] = ['暂无已配对电脑', '开发电脑 · 未连接']
  build() {
    Column({ space: 12 }) {
      Text('输入到电脑').fontSize('18vp').fontWeight(FontWeight.Medium)
      Text(this.device).width('100%').height(42).padding({ left: 14, right: 14 }).backgroundColor(ImeTheme.key).borderRadius(10)
        .onClick(() => this.open = !this.open)
      if (this.open) {
        Column({ space: 4 }) {
          ForEach(this.devices, (item: string) => {
            Text(item).width('100%').height(36).padding({ left: 14 }).backgroundColor(ImeTheme.key).borderRadius(8)
              .onClick(() => { this.device = item; this.open = false })
          })
        }.width('100%')
      }
      Text(this.device === '选择目标电脑' ? '请先在电脑端开启远程输入并完成配对' : '连接状态：未连接').fontSize('13vp').fontColor(ImeTheme.label)
        .layoutWeight(1).textAlign(TextAlign.Center)
    }.width('100%').height('100%').padding(12).justifyContent(FlexAlign.Start)
  }
}

/**
 * 拍照输入 entry. The camera/OCR pipeline lives in the main app (the IME
 * extension has no UIAbility and no recognition model), so the panel states the
 * real status instead of faking a capture or inserting placeholder text.
 */
@Component
struct PhotoInputPanel {
  @Link panel: string
  @LocalStorageProp('status') status: string = ''
  build() {
    Column({ space: 10 }) {
      Row({ space: 8 }) {
        ImeToolIcon({ glyph: 'photo', iconSize: 22, accent: true })
        Text('拍照输入').fontSize('16vp').fontWeight(FontWeight.Medium)
      }.width('100%')
      Text('键盘目前没有相机与文字识别通道：识图在主应用完成后再回传文本。')
        .fontSize('13vp').fontColor(ImeTheme.label).width('100%')
      Text(this.status ? `当前状态：${this.status}` : '可用入口：主应用 → 设置 → 输入法，开启识别后重新聚焦文本框。')
        .fontSize('12vp').fontColor(ImeTheme.secondary).width('100%')
      Blank()
      Row({ space: 10 }) {
        Button('打开设置').layoutWeight(1).onClick(() => session.settings())
        Button('返回').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
          .onClick(() => { this.panel = '工具' })
      }.width('100%')
    }.width('100%').height('100%').padding(12)
  }
}

/**
 * 键盘大小调节 overlay. Fixed/split/one-hand panels adjust their absolute
 * height (220..420vp) through PanelLayout.setPanelHeight, which persists;
 * the floating panel keeps its own scale instead. The current height is read
 * back from PanelLayout so the slider never shows a stale local copy.
 */
@Component
struct ImeKeyboardResizePanel {
  @Link panel: string
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @LocalStorageProp('keyboardPanelHeight') savedHeight: number = 0
  @State private heightVp: number = 0
  @State private floatingScalePct: number = 100
  aboutToAppear(): void {
    this.heightVp = Math.round(panelLayout.panelHeightVp())
    this.floatingScalePct = Math.round(panelLayout.floatingScale() * 100)
  }
  private floating(): boolean { return this.layout === 'floating' }
  private step(delta: number): void {
    if (this.floating()) {
      this.floatingScalePct = Math.max(80, Math.min(120, this.floatingScalePct + delta * 100))
      panelLayout.resize(delta)
      return
    }
    const next = Math.max(220, Math.min(420, this.heightVp + delta))
    if (next === this.heightVp) return
    this.heightVp = next
    panelLayout.setPanelHeight(next)
  }
  private reset(): void {
    if (this.floating()) {
      panelLayout.resetFloatingScale()
      this.floatingScalePct = 100
      return
    }
    panelLayout.resetPanelHeight()
    this.heightVp = Math.round(panelLayout.panelHeightVp())
  }
  @Builder stepButton(title: string, delta: number) {
    Text(title).fontSize('16vp').fontColor(ImeTheme.label).width(52).height(40).textAlign(TextAlign.Center)
      .backgroundColor(ImeTheme.key).borderRadius(10)
      .accessibilityText(title + '键盘高度')
      .onClick(() => this.step(delta))
  }
  build() {
    Column({ space: 10 }) {
      Text('键盘大小').fontSize('16vp').fontWeight(FontWeight.Medium).width('100%')
      if (this.floating()) {
        Text(`悬浮键盘缩放 ${this.floatingScalePct}%`).fontSize('13vp').fontColor(ImeTheme.secondary).width('100%')
        Text('悬浮键盘按比例缩放窗口与按键；恢复默认后回到 100%。')
          .fontSize('12vp').fontColor(ImeTheme.secondary).width('100%')
      } else if (this.layout === 'voice') {
        Text('语音悬浮窗大小固定，切换到普通键盘形态后可调节高度。')
          .fontSize('13vp').fontColor(ImeTheme.secondary).width('100%')
      } else {
        Text(`键盘高度 ${this.heightVp}vp`).fontSize('13vp').fontColor(ImeTheme.secondary).width('100%')
        Slider({
          value: this.heightVp, min: 220, max: 420, step: 1,
          style: SliderStyle.OutSet
        }).width('100%').selectedColor(ImeTheme.accent)
          .accessibilityText('键盘高度调节')
          .onChange((value: number, mode: SliderChangeMode) => {
            if (mode === SliderChangeMode.Click || mode === SliderChangeMode.Moving || mode === SliderChangeMode.End) {
              this.heightVp = Math.round(value)
              panelLayout.setPanelHeight(this.heightVp)
            }
          })
        Text('220vp（紧凑）— 420vp（高）· 立即生效并保存，下次聚焦仍保持。')
          .fontSize('12vp').fontColor(ImeTheme.secondary).width('100%')
      }
      Row({ space: 10 }) {
        if (!this.floating() && this.layout !== 'voice') {
          this.stepButton('−', -20)
          this.stepButton('+', 20)
        }
        Button('恢复默认').layoutWeight(1).backgroundColor(ImeTheme.key).fontColor(ImeTheme.label)
          .onClick(() => this.reset())
        Button('完成').layoutWeight(1).onClick(() => { this.panel = '' })
      }.width('100%')
    }.width('100%').height('100%').padding(12).justifyContent(FlexAlign.Center)
  }
}

/**
 * 定制工具栏 (Android ImeToolbarEditor). Two lanes: the four pinned slots beside
 * the OpenLess button, and the tool page order/visibility. Both persist through
 * InputSession, so nothing about the toolbar is hardcoded any more.
 */
@Component
struct ImeToolbarEditor {
  @Link panel: string
  @State tab: number = 0
  @State selected: number = 0
  @LocalStorageProp('toolbarActions') slots: string[] = []
  @LocalStorageProp('imeTools') tools: string[] = []

  private slotAt(index: number): string {
    const id = this.slots[index]
    return id ? id : ''
  }

  private assigned(action: string): boolean {
    return this.slots.includes(action)
  }

  /** Visible tool ids; an empty persisted list means the full default catalogue. */
  private activeIds(): string[] {
    if (this.tools && this.tools.length > 0) return this.tools
    return IME_TOOLS.map((spec: ImeToolSpec) => spec.id)
  }

  /** Current order first (so ↑↓ are visible), then every tool that was hidden. */
  private orderedTools(): ImeToolSpec[] {
    const out: ImeToolSpec[] = []
    const active = this.activeIds()
    for (const id of active) {
      for (const spec of IME_TOOLS) {
        if (spec.id === id && !out.includes(spec)) out.push(spec)
      }
    }
    for (const spec of IME_TOOLS) {
      if (!out.includes(spec)) out.push(spec)
    }
    return out
  }

  @Builder tabButton(index: number, title: string) {
    Text(title).fontSize('13vp').height(30).layoutWeight(1).textAlign(TextAlign.Center)
      .fontColor(this.tab === index ? Color.White : ImeTheme.label)
      .backgroundColor(this.tab === index ? ImeTheme.accent : ImeTheme.key)
      .borderRadius(8).onClick(() => { this.tab = index })
  }

  @Builder slotsLane() {
    Column({ space: 6 }) {
      Row({ space: 8 }) {
        ForEach([0, 1, 2, 3], (index: number) => {
          Stack() {
            if (this.slotAt(index)) {
              ImeToolIcon({ glyph: this.slotAt(index), iconSize: 20, accent: this.selected === index })
            } else {
              Text('＋').fontSize('18vp').fontColor(ImeTheme.secondary)
            }
          }.layoutWeight(1).height(44)
          .backgroundColor(this.selected === index ? ImeTheme.selected : ImeTheme.key)
          .borderRadius(12)
          .border({ width: 1, color: this.selected === index ? ImeTheme.accent : Color.Transparent })
          .accessibilityText(this.slotAt(index) ? `${imeToolLabel(this.slotAt(index))}，第 ${index + 1} 个槽位` :
            `空槽位，第 ${index + 1} 个槽位`)
          .onClick(() => { this.selected = index })
        }, (index: number) => `slot${index}`)
      }.width('100%')
      Row({ space: 8 }) {
        Text('← 左移').fontSize('12vp').fontColor(ImeTheme.label).height(24).layoutWeight(1).textAlign(TextAlign.Center)
          .backgroundColor(ImeTheme.key).borderRadius(8)
          .onClick(() => session.moveToolbarAction(this.selected, -1))
        Text(`第 ${this.selected + 1} 槽：点按下方工具替换`).fontSize('11vp').fontColor(ImeTheme.secondary)
          .layoutWeight(2.4).textAlign(TextAlign.Center)
        Text('右移 →').fontSize('12vp').fontColor(ImeTheme.label).height(24).layoutWeight(1).textAlign(TextAlign.Center)
          .backgroundColor(ImeTheme.key).borderRadius(8)
          .onClick(() => session.moveToolbarAction(this.selected, 1))
      }.width('100%')
      List({ space: 4 }) {
        ForEach(IME_TOOLBAR_ACTIONS, (spec: ImeToolSpec) => {
          ListItem() {
            Row({ space: 6 }) {
              ImeToolIcon({ glyph: spec.id, iconSize: 16 })
              Text(spec.label).fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(1)
              Text(this.assigned(spec.id) ? '✓' : '＋').fontSize('14vp')
                .fontColor(this.assigned(spec.id) ? ImeTheme.accent : ImeTheme.secondary)
                .width(24).height(26).textAlign(TextAlign.Center)
            }.width('100%').height(28).padding({ left: 6, right: 4 })
            .backgroundColor(this.assigned(spec.id) ? ImeTheme.selected : ImeTheme.key)
            .borderRadius(8)
            .accessibilityText(spec.label + (this.assigned(spec.id) ? '，已在工具栏' : '，点按加入槽位'))
            .onClick(() => session.setToolbarAction(this.selected, spec.id))
          }
        }, (spec: ImeToolSpec) => spec.id)
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    }.width('100%').height('100%')
  }

  @Builder toolsLane() {
    Column({ space: 4 }) {
      Text(`已保留 ${this.activeIds().length} 项 · 点按切换显示，再点 ↑↓ 调整顺序`)
        .fontSize('11vp').fontColor(ImeTheme.secondary).width('100%')
      List({ space: 4 }) {
        ForEach(this.orderedTools(), (spec: ImeToolSpec) => {
          ListItem() {
            Row({ space: 4 }) {
              ImeToolIcon({ glyph: spec.id, iconSize: 16 })
              Text(spec.label).fontSize('13vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(1)
              Text('↑').fontSize('14vp').fontColor(ImeTheme.secondary).width(24).height(26).textAlign(TextAlign.Center)
                .accessibilityText('上移' + spec.label).onClick(() => session.moveImeTool(spec.id, -1))
              Text('↓').fontSize('14vp').fontColor(ImeTheme.secondary).width(24).height(26).textAlign(TextAlign.Center)
                .accessibilityText('下移' + spec.label).onClick(() => session.moveImeTool(spec.id, 1))
              Text(this.activeIds().includes(spec.id) ? '✓' : '+')
                .fontSize('14vp')
                .fontColor(this.activeIds().includes(spec.id) ? ImeTheme.accent : ImeTheme.secondary)
                .width(26).height(26).textAlign(TextAlign.Center)
            }.width('100%').height(30).padding({ left: 6, right: 4 })
            .backgroundColor(this.activeIds().includes(spec.id) ? ImeTheme.selected : ImeTheme.key)
            .borderRadius(8)
            .onClick(() => session.toggleImeTool(spec.id))
          }
        }, (spec: ImeToolSpec, index: number) => `${index}:${spec.id}`)
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    }.width('100%').height('100%')
  }

  build() {
    Column({ space: 6 }) {
      Row({ space: 6 }) {
        this.tabButton(0, '键盘槽位')
        this.tabButton(1, '工具页面')
        Text('复位').fontSize('12vp').fontColor(ImeTheme.secondary).width(40).height(30).textAlign(TextAlign.Center)
          .onClick(() => session.resetImeTools())
      }.width('100%')
      if (this.tab === 0) {
        this.slotsLane()
      } else {
        this.toolsLane()
      }
      Row({ space: 10 }) {
        Button('完成').layoutWeight(1).onClick(() => { this.panel = '工具' })
      }.width('100%').height(30)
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
      else if (this.panel === '润色') { AssistantPanel({ polish: true }) }
      else if (this.panel === '翻译') { AssistantPanel({ polish: false }) }
      else if (this.panel === '键盘大小') { ImeKeyboardResizePanel({ panel: $panel }) }
      else if (this.panel === '输入到电脑') { RemoteComputerPanel() }
      else if (this.panel === '拍照输入') { PhotoInputPanel({ panel: $panel }) }
      else if (this.panel === '定制工具栏') { ImeToolbarEditor({ panel: $panel }) }
      else { ImeInk({ panel: $panel, keyboard: $keyboard, h: this.h }) }
    }.width('100%').height('100%')
  }
}

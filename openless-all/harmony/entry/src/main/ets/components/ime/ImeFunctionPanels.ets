import { inputSession as session } from '../../inputmethod/InputSession'
import { panelLayout } from '../../inputmethod/PanelLayout'
import type { LiveStudio } from '../../imeactor/ImeLiveController'
import { ImeClipboard } from './ImeClipboard'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeInk } from './ImeInk'

@Component
export struct ImeVoice {
  @Link panel: string
  @Prop compact: boolean = false
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  @LocalStorageProp('voiceText') transcript: string = ''
  @LocalStorageProp('status') status: string = ''
  aboutToDisappear(): void {
    if (this.phase === 'recording' || this.phase === 'starting') session.cancelVoice()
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
    return !!this.config && (this.polish ? !!pro.ai_panel : !!pro.translation)
  }
  build() {
    Column({ space: 8 }) {
      if (!this.live || !this.access || !this.featureEnabled()) {
        Text(!this.access ? '请先开启完全访问' : '请在设置中启用输入引擎和对应功能')
        Button('设置').onClick(() => session.settings())
      } else {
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
  @State notice: string = ''
  private layouts: string[] = ['拼音九键', '拼音二十六键', '手写', '五笔键盘', '双拼键盘', '笔画键盘']
  private tools: string[][] = [['键盘', '表情', '剪贴板', '语音', '手写', '数字行', '润色', '翻译'],
    ['输入到电脑', '全选', '复制', '剪切', '粘贴', '按键音', '上滑符号', '云候选'],
    ['设置']]
  private select(name: string): void {
    if (this.layouts.includes(name)) {
      const scheme = name === '五笔键盘' || name === '双拼键盘'
      if (scheme && !this.live) {
        this.notice = '五笔和双拼需在设置中启用事务输入，并在普通文本框使用'
        return
      }
      const nine = name === '拼音九键'
      if (scheme || (this.actorEnabled && (nine || name === '拼音二十六键'))) {
        const accepted = scheme ? session.selectActorScheme(name === '五笔键盘') :
          nine ? session.selectNinePinyin() : session.selectFullPinyin()
        if (!accepted) {
          this.notice = this.status || '请先确认草稿，再切换键盘'
          return
        }
      }
      if (!this.zh) session.toggleLanguage()
      this.keyboard = nine ? '九键' : name === '手写' || name === '笔画键盘' ? name : '全键'
      this.panel = ''
      return
    }
    switch (name) {
      case '数字行': session.toggleUx('numberRowEnabled'); break
      case '全选': session.selectAll(); break
      case '复制': session.copySelection(); break
      case '剪切': session.cutSelection(); break
      case '粘贴': session.pasteSelection(); break
      case '按键音': session.toggleKeyOption('keySound'); break
      case '上滑符号': session.toggleKeyOption('swipeSymbols'); break
      case '云候选': session.toggleCloudCandidates(); break
      case '设置': session.settings(); break
      default: this.panel = name
    }
  }
  @Builder grid(items: string[], cols: number) {
    Grid() {
      ForEach(items, (item: string) => {
        GridItem() {
          Text(item === '数字行' ? (this.digits ? '数字行 ✓' : '数字行') : item).fontSize('15vp')
            .fontColor(ImeTheme.label).maxLines(1).minFontSize('10vp').maxFontSize('15vp')
            .width('100%').height('100%').textAlign(TextAlign.Center).onClick(() => this.select(item))
        }.backgroundColor(ImeTheme.key).borderRadius(10)
      })
    }.columnsTemplate(cols === 3 ? '1fr 1fr 1fr' : '1fr 1fr 1fr 1fr').rowsTemplate('1fr 1fr')
    .columnsGap(6).rowsGap(6).height('100%').width('100%')
  }
  build() {
    Column() {
      if (this.panel === '工具') {
        Swiper() {
          ForEach(this.tools, (page: string[]) => {
            Column() {
              Column() { this.grid(page, 4) }.padding(10).backgroundColor(ImeTheme.panel)
                .borderRadius(14).width('100%').layoutWeight(1)
            }.padding({ left: 4, right: 4, top: 4, bottom: 22 }).height('100%').width('100%')
          })
        }.loop(false).indicator(true).height('100%').width('100%')
      } else if (this.panel === '键盘') {
        if (this.notice) { Text(this.notice).fontSize('13vp').maxLines(2).fontColor(ImeTheme.label) }
        Column() { this.grid(this.layouts, 3) }.padding(10).backgroundColor(ImeTheme.panel)
          .borderRadius(14).width('100%').layoutWeight(1)
      }
      else if (this.panel === '语音') { ImeVoice({ panel: $panel }) }
      else if (this.panel === '剪贴板') { ImeClipboard() }
      else if (this.panel === '润色') { AssistantPanel({ polish: true }) }
      else if (this.panel === '翻译') { AssistantPanel({ polish: false }) }
      else if (this.panel === '输入到电脑') { RemoteComputerPanel() }
      else { ImeInk({ panel: $panel, h: this.h }) }
    }.width('100%').height('100%')
  }
}

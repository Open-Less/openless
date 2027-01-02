import { inputSession as session } from '../../inputmethod/InputSession'
import { remoteComputers } from '../../imeactor/RemoteComputerStore'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { HEADER_HEIGHT } from '../../inputmethod/KeyboardMetrics'

@Component
export struct ComputerDraftBar {
  @LocalStorageProp('computerDraft') draft: string = ''
  @LocalStorageProp('computerChoiceEpoch') epoch: number = -1
  @LocalStorageProp('computerDraftRevision') @Watch('moveCaret') revision: number = -1
  @LocalStorageProp('computerCaret') caret: number = 0
  @LocalStorageProp('computerPaused') paused: boolean = false
  @LocalStorageProp('computerVoicePhase') voice: string = ''
  @LocalStorageProp('computerRaw') raw: string = ''
  private controller: TextInputController = new TextInputController()
  private moveCaret(): void {
    const revision = this.revision
    const epoch = this.epoch
    setTimeout(() => {
      if (revision === this.revision && epoch === this.epoch && session.computerExitCurrent(epoch)) {
        this.controller.caretPosition(this.caret)
      }
    }, 0)
  }
  @State private restore: boolean = false
  @Builder private editor() {
    TextInput({ text: this.draft, placeholder: '输入内容，点按可移动光标', controller: this.controller })
      .fontSize('16vp').width('100%').height(HEADER_HEIGHT - 10)
      .fontColor(ImeTheme.label).placeholderColor(ImeTheme.secondary).backgroundColor(ImeTheme.key)
      .padding({ left: 12, right: 12 }).borderRadius(10).enableKeyboardOnFocus(false)
      .enableAutoFill(false).copyOption(CopyOptions.None).enabled(!this.paused && !this.voice && !this.raw)
      .onTextSelectionChange((start: number, end: number) => {
        session.computerSelection(this.epoch, this.revision, start, end)
      })
      .onChange((value: string) => {
        if (value !== this.draft && !session.computerEdit(this.epoch, this.revision, value)) {
          // Recreate the field from the accepted draft after a rejected platform edit.
          this.restore = !this.restore
          this.moveCaret()
        }
      })
  }
  build() {
    if (this.restore) {
      this.editor()
    } else {
      this.editor()
    }
  }
}

@Component
export struct ComputerInputBar {
  @LocalStorageProp('computerTarget') target: string = ''
  @LocalStorageProp('computerRealtime') realtime: boolean = false
  @LocalStorageProp('computerDraft') draft: string = ''
  @LocalStorageProp('computerStatus') status: string = ''
  @LocalStorageProp('computerRaw') raw: string = ''
  @LocalStorageProp('computerChoices') choices: string[] = []
  @LocalStorageProp('computerHasMore') more: boolean = false
  @LocalStorageProp('computerChoiceRevision') @Watch('resetChoiceScroll') choiceRevision: number = -1
  @LocalStorageProp('computerChoiceEpoch') @Watch('resetChoiceScroll') choiceEpoch: number = -1
  private choiceScroller: Scroller = new Scroller()
  private choiceMounted: boolean = false
  private resetChoiceScroll(): void {
    if (this.deviceEpoch !== this.choiceEpoch) this.loadDevices()
    if (!this.choiceMounted) return
    const offset = this.choiceScroller.currentOffset()
    if (offset && offset.xOffset !== 0) this.choiceScroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }
  @LocalStorageProp('computerDraftRevision') draftRevision: number = -1
  @LocalStorageProp('computerPaused') paused: boolean = false
  @LocalStorageLink('computerExpanded') expanded: boolean = false
  @LocalStorageProp('computerVoicePhase') voicePhase: string = ''
  @State private devices: string[] = []
  @State private deviceNotice: string = '正在读取电脑列表'
  private deviceEpoch: number = -1
  private deviceRequest: number = 0

  aboutToAppear(): void { this.loadDevices() }
  aboutToDisappear(): void { this.deviceRequest++ }

  private async loadDevices(): Promise<void> {
    const request = ++this.deviceRequest
    const epoch = this.choiceEpoch
    this.deviceEpoch = epoch
    this.devices = []
    this.deviceNotice = '正在读取电脑列表'
    if (session.privacyRestricted()) { this.deviceNotice = '请先开启完全访问'; return }
    try {
      const devices = await remoteComputers()
      if (request !== this.deviceRequest || !session.computerExitCurrent(epoch)) return
      if (session.privacyRestricted()) { this.deviceNotice = '请先开启完全访问'; return }
      this.devices = devices
      this.deviceNotice = '暂无历史电脑 · 点按刷新'
    } catch (_) {
      if (request === this.deviceRequest) this.deviceNotice = '读取失败，点按重试'
    }
  }

  private deviceAction(epoch: number, target: string): () => void {
    return (): void => {
      if (target !== this.target && this.devices.includes(target) && session.computerExitCurrent(epoch) &&
        !session.privacyRestricted() && !this.raw && !this.choices.length && !this.voicePhase && !this.paused) {
        session.computerSwitchDevice(epoch, target)
      }
    }
  }

  @Builder private deviceMenu() {
    Menu() {
      if (!this.devices.length) {
        MenuItem({ content: this.deviceNotice }).onClick(() => this.loadDevices())
      } else {
        ForEach(this.devices, (item: string) => {
          MenuItem({ content: item }).selected(item === this.target)
            .onClick(this.deviceAction(this.choiceEpoch, item))
        }, (item: string) => `${this.choiceEpoch}:${item}`)
      }
    }
  }

  private exitAction(epoch: number): () => void {
    return (): void => {
      if (session.computerExitCurrent(epoch)) session.computerKey('exit')
    }
  }

  build() {
    Row({ space: 6 }) {
      if (this.paused) {
        Text(this.status).fontSize('13vp').fontColor(ImeTheme.error).layoutWeight(1)
          .maxLines(2).textOverflow({ overflow: TextOverflow.Ellipsis }).accessibilityText(this.status)
      } else {
        if (this.voicePhase) {
          Text(this.status).fontSize('14vp').fontColor(ImeTheme.label).layoutWeight(1).maxLines(2)
          Button('取消').fontSize('13vp').height(36).onClick(() => session.cancelComputerVoice(this.choiceEpoch))
          if (this.voicePhase !== 'processing') {
            Button('结束').fontSize('14vp').height(36).onClick(() => session.computerVoice(this.choiceEpoch))
          }
        } else if (this.raw || this.choices.length > 0) {
          Column() {
            Scroll(this.choiceScroller) {
              Row({ space: 8 }) {
                Text(this.raw).fontSize('14vp').fontColor(ImeTheme.secondary).maxLines(1)
                ForEach(this.choices, (word: string, index: number) => {
                  Text(word).fontSize('17vp').fontColor(index === 0 ? ImeTheme.accent : ImeTheme.label)
                    .height(this.status ? HEADER_HEIGHT - 16 : 42).padding({ left: 8, right: 8 }).maxLines(1)
                    .onClick(session.computerChoiceAction(this.choiceEpoch, this.choiceRevision, index, word))
                }, (word: string, index: number) => `${this.choiceEpoch}:${this.choiceRevision}:${index}:${word}`)
                if (this.more) {
                  Text('更多').height(this.status ? HEADER_HEIGHT - 16 : 42).padding({ left: 12, right: 12 }).fontSize('15vp').fontColor(ImeTheme.accent)
                    .accessibilityText('加载更多电脑输入候选')
                    .onClick(session.computerMoreAction(this.choiceEpoch, this.choiceRevision, this.choices.length))
                }
              }
            }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).width('100%').layoutWeight(1)
              .onAppear(() => { this.choiceMounted = true })
              .onDisAppear(() => { this.choiceMounted = false })
            if (this.status) {
              Text(this.status).height(16).fontSize('12vp').fontColor(ImeTheme.secondary)
                .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            }
          }.layoutWeight(1).height(HEADER_HEIGHT).alignItems(HorizontalAlign.Start)
          if (this.choices.length > 0) {
            Divider().vertical(true).height(22).strokeWidth(0.6).color(ImeTheme.separator)
            Stack({ alignContent: Alignment.Center }) {
              Polyline().width(24).height(24).points([[9, 5], [16, 12], [9, 19]])
                .stroke(ImeTheme.secondary).strokeWidth(2).strokeLineCap(LineCapStyle.Round)
                .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent).rotate({ angle: this.expanded ? 180 : 0 })
            }.width('12%').constraintSize({ minWidth: 44, maxWidth: 72 }).height(HEADER_HEIGHT)
              .accessibilityText(this.expanded ? '收起候选' : '展开候选')
              .onClick(() => { this.expanded = !this.expanded })
          }
        } else {
          Button(this.realtime ? '实时 ▾' : '编辑 ▾').height(34).fontSize('13vp').padding({ left: 8, right: 8 })
            .backgroundColor(ImeTheme.functionKey).fontColor(ImeTheme.accent)
            .accessibilityText(this.realtime ? '切换到编辑后发送' : '切换到实时发送')
            .onClick(() => session.computerMode(this.choiceEpoch, !this.realtime))
          Column() {
            Text(this.target + ' ▾').fontSize('14vp').fontColor(ImeTheme.label).maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis }).accessibilityText('切换电脑：' + this.target)
            if (this.status && this.status !== '编辑后发送' && this.status !== '实时发送') {
              Text(this.status).fontSize('12vp').fontColor(ImeTheme.secondary)
                .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            }
          }.layoutWeight(1).height(HEADER_HEIGHT).justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Start)
            .bindMenu(this.deviceMenu())
        }
        if (!this.realtime && !this.voicePhase && !this.raw && !this.choices.length) {
          Button('发送').height(36).fontSize('14vp').enabled(!!this.draft && !this.raw)
            .onClick(session.computerSendAction(this.choiceEpoch, this.draftRevision))
        }
      }
      if (this.paused || (!this.raw && !this.choices.length && !this.voicePhase)) {
        Button('退出').height(36).fontSize('14vp')
          .backgroundColor(ImeTheme.functionKey).fontColor(ImeTheme.label).onClick(this.exitAction(this.choiceEpoch))
      }
    }.width('100%').height(HEADER_HEIGHT)
  }
}

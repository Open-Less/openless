import { FrameCallback } from '@kit.ArkUI'
import { inputMethod } from '@kit.IMEKit'
import { inputSession as session, imeStorage } from '../inputmethod/InputSession'
import { panelLayout, raisedExtensionHeight } from '../inputmethod/PanelLayout'
import { PILL_RAISE_VP } from '../inputmethod/KeyboardMetrics'
import { imeTool, IME_TOOLBAR_DEFAULT, IME_TOOL_ORDER } from '../inputmethod/ImeTools'
import { switchKeyboardMode } from '../inputmethod/ImeKeyboardMode'
import type { LiveRow } from '../imeactor/ImeLiveController'
import { ImeThemeV2 } from '../ime_v2/ImeThemeV2'
import { ImeCandidateBar, ImeMenuTab } from '../ime_v2/ImeCandidateBar'
import { ImeQwertyV2 } from '../ime_v2/ImeQwertyV2'
import { ImeT9V2 } from '../ime_v2/ImeT9V2'
import { ImeNumSymV2 } from '../ime_v2/ImeNumSymV2'
import { ImeClipboard } from '../components/ime/ImeClipboard'
import { ImeEmojiPanel } from '../components/ime/ImeEmojiPanel'
import { ImeSymbolKeyboard } from '../components/ime/ImeSymbolKeyboard'
import { ImeInk } from '../components/ime/ImeInk'
import { ImeStrokeKeyboard } from '../components/ime/ImeStrokeKeyboard'
import { ImeVoice, ImeFunctionPanels, AssistantPanel, RemoteComputerPanel, ImeKeyboardResizeOverlay } from '../components/ime/ImeFunctionPanels'

class PresentationFrame extends FrameCallback {
  private apply: () => void
  constructor(apply: () => void) { super(); this.apply = apply }
  onFrame(_time: number): void { this.apply() }
}

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State panel: string = ''
  @State modePopup: boolean = false
  @State clipPhrases: boolean = false
  @State @Watch('resizeCard') raised: string = ''
  @State draftSlots: string[] = []
  @State draftTools: string[] = []
  @State widthVp: number = ImeThemeV2.referenceWidth
  @LocalStorageProp('keyboardExtensionHeight') extension: number = 0
  @LocalStorageProp('touchEpoch') epoch: number = 0
  @LocalStorageProp('toolbarActions') slots: string[] = IME_TOOLBAR_DEFAULT
  @LocalStorageProp('imeTools') tools: string[] = IME_TOOL_ORDER
  @LocalStorageProp('actorPro') pro: string = ''
  @State keyboard: string = '全键'
  @State expanded: boolean = false
  @State heightVp: number = ImeThemeV2.referenceHeight
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('keyboardSurface') @Watch('restore') surface: string = 'pinyin26'
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('keyboardBottomOffset') bottom: number = 0
  @LocalStorageProp('keyboardBottomSafeInset') bottomSafeInsetVp: number = 0
  @LocalStorageProp('keyboardSideInset') sideInsetVp: number = 0
  @LocalStorageProp('onehandLeftInset') left: number = 0
  @LocalStorageProp('onehandRightInset') right: number = 0
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('enterLabel') enterLabel: string = '换行'
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('preedit') draft: string = ''
  @LocalStorageProp('draftCursor') draftCursor: number = -1
  @LocalStorageProp('candidates') words: string[] = []
  private preeditViewportLeft: number = 0
  private preeditViewportWidth: number = 0
  @State private modeAnchorX: number = 12
  @State private modeAnchorY: number = 0
  @State private modeAnchorW: number = 48
  @State private panelGlobalLeft: number = 0
  @State private panelGlobalTop: number = 0
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('inkCandidates') ink: string[] = []
  @LocalStorageProp('candidateSize') level: number = 1
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') enabledActor: boolean = false
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  private holding: boolean = false
  private toolbarMoving: boolean = false
  private toolbarStartX: number = 0
  private toolbarStartY: number = 0

  private moveFloatingToolbar(event: TouchEvent): void {
    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      if (this.toolbarMoving) panelLayout.endMove()
      this.toolbarMoving = false
      return
    }
    if (this.mode !== 'floating' || this.panel === '键盘大小') return
    const touch = event.touches[0]
    if (!touch) return
    if (event.type === TouchType.Down) {
      // The candidate component also contains expanded pages. Only its header moves the window.
      if (touch.y > ImeThemeV2.headerHeight) return
      this.toolbarStartX = touch.screenX
      this.toolbarStartY = touch.screenY
      this.toolbarMoving = true
      panelLayout.beginMove()
    } else if (event.type === TouchType.Move && this.toolbarMoving) {
      panelLayout.drag(touch.screenX - this.toolbarStartX, touch.screenY - this.toolbarStartY)
    }
  }
  private resizeCard(): void { void panelLayout.setExtensionHeight(raisedExtensionHeight(this.raised)) }

  aboutToAppear(): void {
    const ui = this.getUIContext()
    session.bindPresentationFrame((apply: () => void) => ui.postFrameCallback(new PresentationFrame(apply)))
    this.reset()
  }
  aboutToDisappear(): void {
    if (this.toolbarMoving) panelLayout.endMove()
    this.toolbarMoving = false
    if (this.holding) this.voice('cancel')
    session.unbindPresentationFrame()
  }
  private resize(): void { void panelLayout.refresh() }
  private restore(): void {
    this.keyboard = this.surface === 'pinyin9' ? '九键' : this.surface === 'stroke' ? '笔画键盘' : '全键'
  }
  private reset(): void {
    if (this.holding) this.voice('cancel')
    this.panel = ''
    this.raised = ''
    this.expanded = false
    this.restore()
    imeStorage.setOrCreate('inkCandidates', [] as string[])
  }
  private pill(): number { return this.mode === 'floating' || this.mode === 'voice' ? 0 : PILL_RAISE_VP }
  private body(): number {
    return Math.max(1, this.heightVp - this.pill() - this.extension - ImeThemeV2.headerHeight - this.bottom - this.bottomSafeInsetVp)
  }
  private contentWidth(): number { return Math.max(1, this.widthVp) }
  private activeInput(): string {
    if (this.keyboard === '九键') return 't9'
    if (this.keyboard === '手写') return 'handwriting'
    if (this.keyboard === '笔画键盘') return 'stroke'
    const scheme = this.pro ? session.actorProConfig().scheme || 'full' : 'full'
    if (this.keyboard === '五笔键盘' || scheme.startsWith('wubi')) return 'wubi'
    return scheme === 'full' ? 'full' : 'double'
  }
  private labels(): string[] {
    if (this.zh && this.keyboard === '手写' && !this.panel) return this.ink
    if (this.live) return this.rows.map((row: LiveRow) => session.actorCandidateLabel(row))
    return !this.zh && this.english.length ? this.english : this.words
  }
  private choose(i: number, text: string): void {
    if (!this.connected || !text || this.labels()[i] !== text) return
    if (this.zh && this.keyboard === '手写' && !this.panel) session.replaceInk(text)
    else if (this.live) {
      const row = (imeStorage.get<LiveRow[]>('actorRows') || [])[i]
      if (row && session.actorCandidateLabel(row) === text) session.selectActorCandidate(row)
    } else if (!this.zh && this.english.length) session.englishCandidate(i, text)
    else session.selectCandidate(i, text)
  }
  private sendKey(value: string, literal: boolean): void {
    if (!literal && /^[2-9]$/.test(value)) session.t9Key(value)
    else if (!literal || /^[a-z]$/.test(value)) session.insert(value)
    else if (this.panel === '数字' && value === '.') session.insertDecimal()
    else if (/^[A-Z0-9]$/.test(value)) session.actorLiteral(value)
    else session.insertSymbol(value)
  }
  private voice(event: string): void {
    if (event === 'start') {
      if (this.phase !== 'idle' || this.holding) return
      this.holding = true
      void session.startVoice(true)
    } else if (this.holding) {
      this.holding = false
      if (event === 'end') session.releaseVoiceHold()
      else session.cancelVoiceHold()
    }
  }
  private input(id: string): void {
    const name = id === 't9' ? '拼音九键' : id === 'handwriting' ? '手写' : id === 'stroke' ? '笔画键盘' :
      id === 'wubi' ? '五笔键盘' : id === 'double' ? '双拼键盘' : '拼音二十六键'
    if (!this.live) {
      if (id === 'wubi' || id === 'double') session.selectActorScheme(id === 'wubi')
      else if (id === 't9') session.selectNinePinyin()
      else if (id === 'full') session.selectFullPinyin()
    }
    this.keyboard = switchKeyboardMode(name, this.live, this.enabledActor, this.zh).keyboard
    this.panel = ''
  }
  private open(id: string): void {
    if (id === 'back') {
      this.panel = ''
      this.modePopup = false
      return
    }
    if (id === 'modes') {
      this.modePopup = !this.modePopup
      return
    }
    const target = imeTool(id).panel
    if (raisedExtensionHeight(target)) {
      this.raised = this.raised === target ? '' : target
      this.panel = ''
      return
    }
    if (id === 'settings') session.settings()
    else if (id === 'system' || id === 'systemIme') {
      inputMethod.getSetting().showOptionalInputMethods().catch(() => { this.panel = '键盘' })
    } else if (id === 'handwriting') this.input(id)
    else if (id === 'language') session.toggleLanguage()
    else if (id === 'floating' || id === 'onehand') {
      this.panel = ''
      panelLayout.select(this.mode === id ? 'standard' : id)
    } else {
      if (id === 'customize') {
        this.draftSlots = this.slots.filter((slot: string) => !!slot)
        this.draftTools = session.imeToolOrder()
      }
      this.panel = id === 'emoji' ? '表情' : target
      if (id === 'photo') session.openPhotoCapture()
    }
  }
  private action(tab: ImeMenuTab, id: string): void {
    if (tab === ImeMenuTab.Input) this.input(id)
    else if (tab === ImeMenuTab.Form) { this.panel = ''; panelLayout.select(id) }
    else this.open(id)
  }

  private movePreeditFromTap(event: TouchEvent): void {
    if (event.type !== TouchType.Up || !event.changedTouches.length) return
    const x = event.changedTouches[0].windowX - this.preeditViewportLeft
    const count = Array.from(this.draft).length
    const position = this.preeditViewportWidth > 0 ?
      Math.round(Math.max(0, Math.min(1, x / this.preeditViewportWidth)) * count) : count
    session.movePreeditCursor(position)
  }
  private remove(n: number, swipe: boolean, repeat: boolean = false): boolean {
    if (!this.connected) return false
    // A normal tap must always reach the editor, even while another input phase is active.
    if (!swipe && !repeat) {
      session.backspace(false)
      return true
    }
    if (this.phase !== 'idle') return false
    if (swipe && this.live && !this.draft) return session.actorDeleteGesture(n, true, false)
    // Never let a swipe through a short draft spill into committed text.
    const count = swipe && this.draft ? Math.min(n, this.draft.length) : n
    for (let i = 0; i < count; i++) session.backspace(repeat)
    return true
  }

  @Builder
  private bodyView() {
    if (this.mode === 'voice' || ['processing', 'review', 'preview_only', 'outcome_unknown'].includes(this.phase)) {
      ImeVoice({ panel: $panel, compact: this.mode === 'voice' })
    } else if (['拍照输入', '定制工具栏', '语音'].includes(this.panel)) {
      ImeFunctionPanels({ panel: $panel, raisedPanel: $raised, keyboard: $keyboard,
        draftSlots: $draftSlots, draftTools: $draftTools })
    } else if (this.panel === '剪贴板') {
      Column() { ImeClipboard({ onBack: () => { this.panel = '' } }) }.layoutWeight(1).width('100%')
    } else if (this.panel === '表情') {
      ImeEmojiPanel({ panel: $panel, bodyHeight: this.body(), keyHeight: this.body() / 5 })
    } else if (this.panel === '符号') {
      ImeSymbolKeyboard({ panel: $panel, raisedPanel: $raised, h: this.body() / 5 })
    } else if (this.panel === '数字') {
      ImeNumSymV2({ symbols: false, enterLabel: this.enterLabel,
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => { this.remove(1, false) },
        onSpace: () => session.space(), onEnter: () => session.enter(),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event) })
    } else if (this.zh && this.keyboard === '手写') {
      ImeInk({ panel: $panel, keyboard: $keyboard, h: this.body() / 5, onOpenPanel: (id: string) => this.open(id) })
    } else if (this.zh && this.keyboard === '笔画键盘') {
      ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.body() / 5 })
    } else if (this.zh && this.keyboard === '九键') {
      ImeT9V2({ split: this.mode === 'split', enterLabel: this.enterLabel, busy: this.phase !== 'idle',
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => { this.remove(1, false) },
        onSpace: () => session.space(), onEnter: () => session.enter(), onSwitchMode: () => session.toggleLanguage(),
        onClearComposition: () => session.clearPreedit(this.draft),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event),
        onModeAnchor: (x: number, y: number, w: number) => { this.modeAnchorX = x; this.modeAnchorY = y; this.modeAnchorW = w } })
    } else {
      ImeQwertyV2({ english: !this.zh, composing: !!this.draft, numberRow: this.digits && this.fits,
        split: this.mode === 'split', enterLabel: this.enterLabel,
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => { this.remove(1, false) },
        onSpace: () => session.space(), onEnter: () => session.enter(), onSwitchMode: () => session.toggleLanguage(),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event),
        onModeAnchor: (x: number, y: number, w: number) => { this.modeAnchorX = x; this.modeAnchorY = y; this.modeAnchorW = w } })
    }
  }

  build() {
    Stack({ alignContent: Alignment.BottomStart }) {
      if (this.mode === 'onehand') {
        Row().width('100%').height('100%').backgroundColor(ImeThemeV2.surface)
          .hitTestBehavior(HitTestMode.None)
        if (this.left > 24 || this.right > 24) {
          Row() {
            Column({ space: 14 }) {
              Text('⇄')
                .fontSize('20vp').fontColor(ImeThemeV2.label).fontWeight(FontWeight.Medium)
                .width(44).height(44).textAlign(TextAlign.Center).borderRadius(14)
                .backgroundColor(ImeThemeV2.key).accessibilityText('切换单手方向')
                .onClick(() => { panelLayout.setLeftHand(this.left > 24) })
              Text('⛶')
                .fontSize('18vp').fontColor(ImeThemeV2.label)
                .width(44).height(44).textAlign(TextAlign.Center).borderRadius(14)
                .backgroundColor(ImeThemeV2.key).accessibilityText('恢复标准键盘')
                .onClick(() => { this.action(ImeMenuTab.Form, 'standard') })
            }
            .width(this.left > 24 ? this.left : this.right).height('100%')
            .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
          }
          .width('100%').height('100%')
          .justifyContent(this.left > 24 ? FlexAlign.Start : FlexAlign.End)
          .hitTestBehavior(HitTestMode.Transparent)
          .zIndex(2)
        }
      }
      Column() {
        if (this.pill() > 0) {
          Row() {
            if (this.draft) {
              Text(this.draft).height(this.pill()).maxLines(1).fontSize('14vp').fontColor(ImeThemeV2.label)
                .padding({ left: 10, right: 10 })
                .backgroundColor(ImeThemeV2.surface).borderRadius({ topLeft: 8, topRight: 8 })
                .hitTestBehavior(HitTestMode.Block)
                .onAreaChange((_old: Area, area: Area) => {
                  this.preeditViewportLeft = Number(area.globalPosition.x)
                  this.preeditViewportWidth = Number(area.width)
                }).onTouch((event: TouchEvent) => this.movePreeditFromTap(event))
            }
          }.width('100%').height(this.pill()).backgroundColor(Color.Transparent)
            .hitTestBehavior(this.draft ? HitTestMode.Block : HitTestMode.Transparent)
        } else if (this.draft) {
          Text(this.draft).height(PILL_RAISE_VP).maxLines(1).fontSize('14vp').fontColor(ImeThemeV2.label)
            .padding({ left: 10, right: 10 })
            .backgroundColor(ImeThemeV2.surface).alignSelf(ItemAlign.Start)
            .hitTestBehavior(HitTestMode.Block)
            .onAreaChange((_old: Area, area: Area) => {
              this.preeditViewportLeft = Number(area.globalPosition.x)
              this.preeditViewportWidth = Number(area.width)
            }).onTouch((event: TouchEvent) => this.movePreeditFromTap(event))
        }
        Column() {
        if (this.raised) {
          Column() {
            if (this.raised === '输入到电脑') {
              RemoteComputerPanel({ panel: $raised })
            } else if (this.raised) {
              AssistantPanel({ panel: $raised, polish: this.raised === '润色' })
            }
          }.width('100%').height(raisedExtensionHeight(this.raised)).backgroundColor(ImeThemeV2.surface)
            .hitTestBehavior(HitTestMode.Block).zIndex(5)
        }
        if (this.panel !== '剪贴板' && this.panel !== '定制工具栏') {
          ImeCandidateBar({ candidates: this.labels(), candidateLevel: this.level, bodyHeight: this.body(),
            slots: this.slots, tools: this.tools, activeForm: this.mode, activeInput: this.activeInput(),
            sessionEpoch: this.epoch, menuRequest: this.panel,
            onChoose: (i: number, label: string) => this.choose(i, label), onHide: () => session.hide(),
            onMore: () => { if (this.zh && !this.live && this.keyboard !== '手写') session.loadMoreCandidates() },
            onAction: (tab: ImeMenuTab, id: string) => this.action(tab, id),
            onPanelChange: (open: boolean) => {
              this.expanded = open
              if (!open && (this.panel === '键盘' || this.panel === '工具')) this.panel = ''
            } }).backgroundColor(ImeThemeV2.surface)
            .onTouch((event: TouchEvent) => this.moveFloatingToolbar(event))
        }
        if (!this.expanded) {
          Stack({ alignContent: Alignment.TopStart }) {
            Column() { this.bodyView() }.width('100%').height('100%').justifyContent(FlexAlign.Center)
              .backgroundColor(ImeThemeV2.surface)
          }.width('100%').layoutWeight(1).backgroundColor(ImeThemeV2.surface)
            .onAreaChange((_old: Area, area: Area) => { this.widthVp = Number(area.width) })
        }
        }.width('100%').layoutWeight(1).backgroundColor(ImeThemeV2.surface)
      }.width('100%').height('100%').padding({
        left: this.mode === 'floating' ? 0 : this.left + this.sideInsetVp,
        right: this.mode === 'floating' ? 0 : this.right + this.sideInsetVp,
        bottom: this.bottom + this.bottomSafeInsetVp
      })
      if (this.modePopup) {
        Stack({ alignContent: Alignment.BottomStart }) {
          Row().width('100%').height('100%').backgroundColor(Color.Transparent)
            .onClick(() => { this.modePopup = false })
          Column({ space: 6 }) {
            List({ space: 4 }) {
              ForEach([
                ['full', '拼音26键'], ['t9', '拼音9键'], ['handwriting', '手写'],
                ['wubi', '五笔'], ['double', '双拼'], ['stroke', '笔画'], ['systemIme', '系统输入法列表']
              ], (item: string[]) => {
                ListItem() {
                  Row() {
                    Text(item[1]).layoutWeight(1).fontSize('13vp').fontColor(ImeThemeV2.label)
                    if (item[0] === this.activeInput()) Text('✓').fontSize('13vp').fontColor(ImeThemeV2.accent)
                  }.width('100%').height(34).padding({ left: 12, right: 12 }).borderRadius(8)
                    .backgroundColor(item[0] === this.activeInput() ? ImeThemeV2.selected : ImeThemeV2.key)
                    .onClick(() => {
                      this.modePopup = false
                      if (item[0] === 'systemIme') this.open('systemIme')
                      else this.input(item[0])
                    })
                }
              })
            }.width('100%').height(136).scrollBar(BarState.Off)
            Row({ space: 6 }) {
              ForEach([
                ['standard', '普通'], ['split', '拇指'], ['onehand', '单手'], ['floating', '悬浮']
              ], (f: string[]) => {
                Column({ space: 2 }) {
                  Image(f[0] === 'standard' ? $r('app.media.ime_standard') :
                    f[0] === 'split' ? $r('app.media.ime_split') :
                      f[0] === 'onehand' ? $r('app.media.ime_onehand') : $r('app.media.ime_floating'))
                    .width(20).height(20).objectFit(ImageFit.Contain)
                  Text(f[1]).fontSize('10vp').fontColor(ImeThemeV2.label).maxLines(1)
                }.layoutWeight(1).height(44).justifyContent(FlexAlign.Center).borderRadius(10)
                  .backgroundColor(f[0] === this.mode ? ImeThemeV2.selected : ImeThemeV2.functionKey)
                  .onClick(() => {
                    this.modePopup = false
                    this.action(ImeMenuTab.Form, f[0])
                  })
              })
            }.width('100%')
          }.width(228).padding(10)
            .margin({
              left: Math.max(8, Math.min(Math.max(8, this.widthVp - 236), (this.modeAnchorX - this.panelGlobalLeft) + this.modeAnchorW / 2 - 114)),
              bottom: this.modeAnchorY > this.panelGlobalTop ? Math.max(54, this.heightVp - (this.modeAnchorY - this.panelGlobalTop) + 8) : 60
            })
            .borderRadius(16)
            .backgroundColor(ImeThemeV2.surface)
        }.width('100%').height('100%').zIndex(10)
      }
      if (this.panel === '键盘大小') {
        ImeKeyboardResizeOverlay({ panel: $panel,
          onPreview: (_body: number, _bottom: number, room: number) => { void panelLayout.setResizeAvoidHeight(room) } })
      }
      if (this.bottomSafeInsetVp > 0) {
        Row().width('100%').height(this.bottomSafeInsetVp).backgroundColor(ImeThemeV2.surface)
          .position({ x: 0, y: this.heightVp - this.bottomSafeInsetVp })
          .hitTestBehavior(HitTestMode.None)
      }
    }.width('100%').height('100%').backgroundColor(this.mode === 'floating' ? ImeThemeV2.surface : Color.Transparent)
      .borderRadius(this.mode === 'floating' ? 14 : 0).clip(this.mode === 'floating')
      .onAreaChange((_old: Area, area: Area) => {
        this.heightVp = Number(area.height)
        this.panelGlobalLeft = Number(area.globalPosition.x)
        this.panelGlobalTop = Number(area.globalPosition.y)
      })
  }
}

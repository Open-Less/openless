import { FrameCallback } from '@kit.ArkUI'
import { inputMethod } from '@kit.IMEKit'
import { inputSession as session, imeStorage } from '../inputmethod/InputSession'
import { panelLayout } from '../inputmethod/PanelLayout'
import { switchKeyboardMode } from '../inputmethod/ImeKeyboardMode'
import type { LiveRow } from '../imeactor/ImeLiveController'
import { ImeThemeV2 } from '../ime_v2/ImeThemeV2'
import { ImeCandidateBar, ImeMenuTab } from '../ime_v2/ImeCandidateBar'
import { ImeDeleteBar } from '../ime_v2/ImeDeleteBar'
import { ImeQwertyV2 } from '../ime_v2/ImeQwertyV2'
import { ImeT9V2 } from '../ime_v2/ImeT9V2'
import { ImeNumSymV2 } from '../ime_v2/ImeNumSymV2'
import { ImeClipboard } from '../components/ime/ImeClipboard'
import { ImeEmojiPanel } from '../components/ime/ImeEmojiPanel'
import { ImeInk } from '../components/ime/ImeInk'
import { ImeStrokeKeyboard } from '../components/ime/ImeStrokeKeyboard'
import { ImeVoice } from '../components/ime/ImeFunctionPanels'

class PresentationFrame extends FrameCallback {
  private apply: () => void
  constructor(apply: () => void) { super(); this.apply = apply }
  onFrame(_time: number): void { this.apply() }
}

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State panel: string = ''
  @State keyboard: string = '全键'
  @State expanded: boolean = false
  @State heightVp: number = ImeThemeV2.referenceHeight
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('keyboardSurface') @Watch('restore') surface: string = 'pinyin26'
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('keyboardBottomOffset') bottom: number = 0
  @LocalStorageProp('onehandLeftInset') left: number = 0
  @LocalStorageProp('onehandRightInset') right: number = 0
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('enterLabel') enterLabel: string = '换行'
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('preedit') draft: string = ''
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('inkCandidates') ink: string[] = []
  @LocalStorageProp('candidateSize') level: number = 1
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') enabledActor: boolean = false
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('voicePhase') phase: string = 'idle'
  private holding: boolean = false
  private readonly tools: string[] = ['modes', 'kaomoji', 'clipboard', 'settings', 'system', 'symbols', 'numbers']

  aboutToAppear(): void {
    const ui = this.getUIContext()
    session.bindPresentationFrame((apply: () => void) => ui.postFrameCallback(new PresentationFrame(apply)))
    this.reset()
  }
  aboutToDisappear(): void {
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
    this.restore()
    imeStorage.setOrCreate('inkCandidates', [] as string[])
  }
  private body(): number { return Math.max(1, this.heightVp - ImeThemeV2.headerHeight - this.bottom) }
  private labels(): string[] {
    if (this.zh && this.keyboard === '手写' && !this.panel) return this.ink
    if (this.live) return this.rows.map((row: LiveRow) => session.actorCandidateLabel(row))
    return !this.zh && this.english.length ? this.english : this.words
  }
  private choose(i: number): void {
    const text = this.labels()[i]
    if (!text) return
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
    this.keyboard = switchKeyboardMode(name, this.live, this.enabledActor, this.zh).keyboard
    this.panel = ''
  }
  private open(id: string): void {
    if (id === 'settings') session.settings()
    else if (id === 'system' || id === 'systemIme') inputMethod.getSetting().showOptionalInputMethods().catch(() => {})
    else if (id === 'modes') this.panel = '键盘'
    else if (id === 'emoji' || id === 'kaomoji') this.panel = '表情'
    else if (id === 'clipboard') this.panel = '剪贴板'
    else this.panel = id === 'numbers' ? '数字' : id === 'symbols' ? '符号' : ''
  }
  private action(tab: ImeMenuTab, id: string): void {
    if (tab === ImeMenuTab.Input) this.input(id)
    else if (tab === ImeMenuTab.Form) { this.panel = ''; panelLayout.select(id) }
    else this.open(id)
  }

  @Builder
  private bodyView() {
    if (this.mode === 'voice' || ['processing', 'review', 'preview_only', 'outcome_unknown'].includes(this.phase)) {
      ImeVoice({ panel: $panel, compact: this.mode === 'voice' })
    } else if (this.panel === '键盘' || this.panel === '键盘大小') {
      Button('拼音 26 键').onClick(() => this.input('full'))
      Button('拼音九键').onClick(() => this.input('t9'))
      Button(this.mode === 'split' ? '普通模式' : '拇指分裂')
        .onClick(() => this.action(ImeMenuTab.Form, this.mode === 'split' ? 'standard' : 'split'))
      Button('返回').onClick(() => { this.panel = '' })
    } else if (this.panel === '剪贴板') {
      Column() { ImeClipboard() }.layoutWeight(1).width('100%')
      Row() {
        Button('返回键盘').layoutWeight(1).onClick(() => { this.panel = '' })
        Column() {
          ImeDeleteBar({ composing: !!this.draft, bodyHeight: this.body(),
            onDelete: async (n: number): Promise<boolean> => {
              if (!this.connected) return false
              for (let i = 0; i < n; i++) session.backspace()
              return true
            }, onClear: (codes: boolean) => {
              if (codes) session.clearPreedit(this.draft)
              else session.actorClearField()
            } })
        }.width(70).height(40)
      }.height(44).width('100%')
    } else if (this.panel === '表情') {
      ImeEmojiPanel({ panel: $panel, bodyHeight: this.body(), keyHeight: this.body() / 5 })
    } else if (this.panel === '数字' || this.panel === '符号') {
      ImeNumSymV2({ symbols: this.panel === '符号', enterLabel: this.enterLabel,
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => session.backspace(),
        onSpace: () => session.space(), onEnter: () => session.enter(),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event) })
    } else if (this.zh && this.keyboard === '手写') {
      ImeInk({ panel: $panel, keyboard: $keyboard, h: this.body() / 5 })
    } else if (this.zh && this.keyboard === '笔画键盘') {
      ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.body() / 5 })
    } else if (this.zh && this.keyboard === '九键') {
      ImeT9V2({ split: this.mode === 'split', enterLabel: this.enterLabel, busy: this.phase !== 'idle',
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => session.backspace(),
        onSpace: () => session.space(), onEnter: () => session.enter(), onSwitchMode: () => session.toggleLanguage(),
        onClearComposition: () => session.clearPreedit(this.draft),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event) })
    } else {
      ImeQwertyV2({ english: !this.zh, composing: !!this.draft, numberRow: this.digits && this.fits,
        split: this.mode === 'split', enterLabel: this.enterLabel,
        onKey: (v: string, literal: boolean) => this.sendKey(v, literal), onBackspace: () => session.backspace(),
        onSpace: () => session.space(), onEnter: () => session.enter(), onSwitchMode: () => session.toggleLanguage(),
        onOpenPanel: (id: string) => this.open(id), onVoice: (event: string) => this.voice(event) })
    }
  }

  build() {
    Column() {
      ImeCandidateBar({ candidates: this.labels(), candidateLevel: this.level, bodyHeight: this.body(),
        slots: this.tools.slice(0, 4), tools: this.tools, activeForm: this.mode,
        activeInput: this.keyboard === '九键' ? 't9' : this.keyboard === '全键' ? 'full' : '',
        onChoose: (i: number) => this.choose(i), onHide: () => session.hide(),
        onAction: (tab: ImeMenuTab, id: string) => this.action(tab, id),
        onPanelChange: (open: boolean) => { this.expanded = open } })
      if (!this.expanded) {
        Column() { this.bodyView() }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
      }
    }.width('100%').height('100%').backgroundColor(ImeThemeV2.surface)
      .padding({ left: this.left, right: this.right, bottom: this.bottom })
      .onAreaChange((_old: Area, area: Area) => { this.heightVp = Number(area.height) })
  }
}

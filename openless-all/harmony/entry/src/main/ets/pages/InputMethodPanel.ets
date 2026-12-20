import { FrameCallback } from '@kit.ArkUI'
import { common, ConfigurationConstant } from '@kit.AbilityKit'
import { preferences } from '@kit.ArkData'
import { inputMethodEngine } from '@kit.IMEKit'
import { imeStorage, inputSession } from '../inputmethod/InputSession'
import { loadSystemImes, switchToSystemIme, SystemImeEntry } from '../inputmethod/ImeKeyboardMode'
import { IME_TOOLS, ImeToolSpec } from '../inputmethod/ImeTools'
import { ClipboardEntry } from '../inputmethod/ClipboardHistory'
import { panelLayout } from '../inputmethod/PanelLayout'
import { LivePoint } from '../imeactor/ImeLiveController'
import { ImeStableRoot } from '../components/ime/ImeStableRoot'
import {
  ImeFormShell,
  ImeShellCancelReason,
  ImeShellPreferences,
  openImeShellPreferences,
  readImeShellPreferences,
  saveImeShellPreferences
} from '../components/ime/ImeFormShell'
import {
  ImeInputMode,
  ImePanelKind,
  openImeModeRouterPreferences,
  persistedInputModeForPanel,
  resolveImeModeStep,
  resolvePanelForInputMode,
  saveImeInputModePreference
} from '../components/ime/ImeModeRouter'
import {
  IME_THEME_MODE_KEY,
  ImePalette,
  ImeThemeMode,
  parseImeThemeMode,
  resolveImePalette,
  resolveImeThemeDark
} from '../components/ime/ImeThemeTokens'
import {
  ImeKeyAction,
  ImeKeyActionKind,
  ImeKeyboardForm,
  ImeKeyboardLayer,
  ImeKeyboardMode,
  ImeKeyboardModeOption,
  ImeLetterCase,
  ImeTypingLanguage,
  IME_KEYBOARD_MODE_OPTIONS,
  keyboardModeForForm
} from '../components/ime/ImeKeyboardModel'
import { ImeKeyGridMode } from '../components/ime/ImeKeyGrid'
import {
  ImeTypingPanel,
  ImeTypingPanelController,
  ImeTypingSnapshot,
  ImeTypingLatinMode,
  consumeImeTypingShift,
  resolveImeTypingShiftTap,
  resolveImeTypingToggleNumbers,
  resolveImeTypingToggleSymbols,
  saveImeTypingLatinMode
} from '../components/ime/ImeTypingPanel'
import { ImeCandidateItem } from '../components/ime/ImeCandidateStrip'
import { ImeExpandedCandidate } from '../components/ime/ImeExpandedOverlay'
import {
  ImeSymbolEmojiPanel,
  ImeSymbolEmojiMode
} from '../components/ime/ImeSymbolEmojiPanel'
import {
  ImeStrokePanel,
  ImeStrokePanelController
} from '../components/ime/ImeStrokePanel'
import {
  ImeClipboardPanel,
  ImeClipboardEntry
} from '../components/ime/ImeClipboardPanel'
import {
  ImeVoicePage,
  ImeVoiceGesture
} from '../components/ime/ImeVoicePage'
import { ImeVoicePhase } from '../components/ime/ImeVoiceModel'
import {
  ImeInkCanvas,
  ImeInkCanvasController,
  ImeInkPoint,
  IME_INK_COLOR_BLACK,
  IME_INK_COLOR_BLUE,
  IME_INK_COLOR_RED
} from '../components/ime/ImeInkCanvas'
import { ImeResizePanel, ImeResizeValues } from '../components/ime/ImeResizePanel'
import { ImeUiCancelReason } from '../components/ime/ImeRenderGate'
import { ImeSurfaceSize } from '../components/ime/ImeMetricsModel'
import { ImeInsets, insetsOf } from '../components/ime/ImeInsetsModel'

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
  @LocalStorageProp('chinese') @Watch('onStorageChanged') zh: boolean = true
  @LocalStorageProp('connected') @Watch('onStorageChanged') connected: boolean = false
  @LocalStorageProp('status') @Watch('onStorageChanged') status: string = ''
  @LocalStorageProp('preedit') @Watch('onStorageChanged') preedit: string = ''
  @LocalStorageProp('draftCursor') @Watch('onStorageChanged') draftCursor: number = -1
  @LocalStorageProp('candidates') @Watch('onStorageChanged') candidates: string[] = []
  @LocalStorageProp('enterLabel') @Watch('onStorageChanged') enterLabel: string = '换行'
  @LocalStorageProp('keyboardNotice') @Watch('onStorageChanged') keyboardNotice: string = ''
  @LocalStorageProp('keyboardSurface') @Watch('onStorageChanged') keyboardSurface: string = 'pinyin26'
  @LocalStorageProp('keyFontSize') @Watch('onStorageChanged') keyFontSize: number = 22
  @LocalStorageProp('candidateSize') @Watch('onStorageChanged') candidateSize: number = 1
  @LocalStorageProp('numberRowEnabled') @Watch('onStorageChanged') digits: boolean = true
  @LocalStorageProp('shiftLock') @Watch('onStorageChanged') shiftLock: boolean = false
  @LocalStorageProp('password') @Watch('onStorageChanged') sensitive: boolean = false
  @LocalStorageProp('voicePhase') @Watch('onVoicePhaseChanged') voicePhase: string = 'idle'
  @LocalStorageProp('voiceLevel') @Watch('onStorageChanged') voiceLevel: number = 0
  @LocalStorageProp('expandedSingleOnly') @Watch('onStorageChanged') expandedSingleOnly: boolean = false
  @LocalStorageProp('expandedFilterPrefix') @Watch('onStorageChanged') expandedFilterPrefix: string = ''
  @LocalStorageProp('expandedFilterCandidates') @Watch('onStorageChanged') expandedFilterCandidates: string[] = []
  @LocalStorageProp('kaomojiRecent') @Watch('onStorageChanged') kaomojiRecent: string[] = []
  @LocalStorageProp('clipboardItems') @Watch('onClipboardItemsChanged') clipboardItems: ClipboardEntry[] = []
  @LocalStorageProp('inkWidth') @Watch('onStorageChanged') inkWidth: number = 3
  @LocalStorageProp('inkColor') @Watch('onStorageChanged') inkColor: number = 0
  @LocalStorageProp('inkFade') @Watch('onStorageChanged') inkFade: boolean = true
  @LocalStorageProp('imeReducedMotion') @Watch('onStorageChanged') reducedMotion: boolean = false
  @LocalStorageProp('keyboardPanelHeight') @Watch('onPanelHeightChanged') panelHeightVp: number = 300
  @LocalStorageProp('keyboardBottomSafeInset') @Watch('onInsetChanged') bottomSafeInset: number = 0

  @State private dark: boolean = false
  @State private paletteState: ImePalette = resolveImePalette(false)
  @State private activeKind: ImePanelKind = ImePanelKind.Typing
  @State private activeMode: ImeInputMode = ImeInputMode.English
  @State private form: ImeKeyboardForm = ImeKeyboardForm.Normal
  @State private layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS
  @State private letterCase: ImeLetterCase = ImeLetterCase.LOWER
  @State private symbolCategory: string = '常用'
  @State private candidateExpanded: boolean = false
  @State private preeditExpanded: boolean = false
  @State private extensionHeight: number = 0
  @State private inkActive: boolean = false
  @State private multiCharStacked: boolean = false
  @State private voiceReturnKind: ImePanelKind = ImePanelKind.Typing
  @State private previewHeightVp: number = 300
  @State private fontFamily: string = ''
  @State private windowInsetsState: ImeInsets = insetsOf(0, 0, 0, 0)
  @State private clipboardRows: ImeClipboardEntry[] = []
  @State private strokePreedit: string = ''
  @State private strokeTraditional: boolean = false
  @State private strokeNumberMode: boolean = false
  @State private strokeSymbolMode: boolean = false
  @State private strokeSymbolPage: number = 0
  @State private strokeSymbols: string[] = []
  @State private strokePunctuation: string[] = []
  @State private keyboardModesVisible: boolean = false
  @State private systemImePickerVisible: boolean = false
  @State private systemImeLabels: string[] = []
  @State private toolbarCustomizeVisible: boolean = false
  @State private toolbarCustomizeTools: string[] = []
  @State private toolbarCustomizeSlots: string[] = []
  private systemImeEntries: SystemImeEntry[] = []

  private readonly typingController: ImeTypingPanelController = new ImeTypingPanelController()
  private readonly strokeController: ImeStrokePanelController = new ImeStrokePanelController()
  private readonly inkController: ImeInkCanvasController = new ImeInkCanvasController()
  private readonly emptyTools: string[] = []
  private imeAbility?: inputMethodEngine.InputMethodAbility
  private imeHiding: boolean = false
  private alive: boolean = false
  // Hold-to-talk slide tracking around a pointer still down when the panel swaps
  // to the voice page (Android ImePanelVoiceHost parity).
  private voiceHoldUp: boolean = false
  private voiceSlidePointer: number = -1
  private voiceTargetIds: string[] = ['polish', 'cancel', 'translate', 'hold']

  private readonly onHostKeyboardHide = (): void => {
    if (this.imeHiding) return
    this.imeHiding = true
    this.cancelInteractions()
    this.closeToTyping()
    try { inputSession.hide() } catch (_) {}
  }
  private readonly onHostKeyboardShow = (): void => {
    this.imeHiding = false
    this.resetForFreshShow()
  }

  aboutToAppear(): void {
    this.alive = true
    imeStorage.setOrCreate('inkCandidates', [] as string[])
    this.windowInsetsState = insetsOf(0, 0, 0, Math.max(0, this.bottomSafeInset))
    this.previewHeightVp = this.panelHeightVp
    this.clipboardRows = this.buildClipboardRows()
    this.loadTheme().catch((): void => {})
    const context = this.getUIContext()
    inputSession.bindPresentationFrame((apply: () => void): void => {
      context.postFrameCallback(new ImePresentationFrame(apply))
    })
    this.bindHostKeyboard()
    this.syncAll()
    setTimeout((): void => {
      if (this.alive) this.syncAll()
    }, 0)
  }

  aboutToDisappear(): void {
    this.alive = false
    this.unbindHostKeyboard()
    const voicePhase: string = imeStorage.get<string>('voicePhase') || 'idle'
    if (voicePhase !== 'idle' && voicePhase !== 'starting' && voicePhase !== 'recording') {
      inputSession.cancelVoice()
    }
    this.cancelInteractions()
    inputSession.unbindPresentationFrame()
  }

  /* ---------------------------------------------------------------- */
  /* 主题 / 偏好                                                       */
  /* ---------------------------------------------------------------- */

  private async loadTheme(): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined
    if (context === undefined) return
    const systemDark: boolean = context.config.colorMode === ConfigurationConstant.ColorMode.COLOR_MODE_DARK
    try {
      const store: preferences.Preferences = await openImeModeRouterPreferences(context)
      const raw: preferences.ValueType = await store.get(IME_THEME_MODE_KEY, 'system')
      const text: string = typeof raw === 'string' ? raw : 'system'
      const mode: ImeThemeMode = parseImeThemeMode(text)
      this.applyThemeDark(resolveImeThemeDark(mode, systemDark))
    } catch (_) {
      this.applyThemeDark(systemDark)
    }
  }

  private applyThemeDark(dark: boolean): void {
    this.dark = dark
    this.paletteState = resolveImePalette(dark)
  }

  private async persistInputModeAsync(mode: ImeInputMode): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined
    if (context === undefined) return
    try {
      const store: preferences.Preferences = await openImeModeRouterPreferences(context)
      await saveImeInputModePreference(store, mode)
    } catch (_) {}
  }

  private persistInputMode(mode: ImeInputMode): void {
    this.persistInputModeAsync(mode).catch((): void => {})
  }

  private async persistFormAsync(form: ImeKeyboardForm): Promise<void> {
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined
    if (context === undefined) return
    try {
      const store: preferences.Preferences = await openImeShellPreferences(context)
      const current: ImeShellPreferences = await readImeShellPreferences(store)
      const next: ImeShellPreferences = {
        form: form,
        floatingXPercent: current.floatingXPercent,
        floatingY: current.floatingY,
        floatingWidthDp: current.floatingWidthDp,
        floatingHeightDp: current.floatingHeightDp,
        opacityPercent: current.opacityPercent
      }
      await saveImeShellPreferences(store, next)
    } catch (_) {}
  }

  private applyKeyboardForm(form: ImeKeyboardForm): void {
    if (this.form === form) return
    this.form = form
    this.persistFormAsync(form).catch((): void => {})
  }

  private applyExtensionHeight(heightVp: number): void {
    const height: number = Number.isFinite(heightVp) && heightVp > 0 ? heightVp : 0
    this.extensionHeight = height
    panelLayout.setExtensionHeight(height).catch((): void => {})
  }

  /* ---------------------------------------------------------------- */
  /* 宿主键盘事件                                                      */
  /* ---------------------------------------------------------------- */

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

  private resetForFreshShow(): void {
    this.cancelInteractions()
    this.keyboardModesVisible = false
    this.systemImePickerVisible = false
    this.toolbarCustomizeVisible = false
    inputSession.setClipboardPanelVisible(false)
    this.activeKind = ImePanelKind.Typing
    this.activeMode = ImeInputMode.English
    this.layer = ImeKeyboardLayer.LETTERS
    this.letterCase = ImeLetterCase.LOWER
    this.candidateExpanded = false
    this.preeditExpanded = false
    this.voiceReturnKind = ImePanelKind.Typing
    this.syncAll()
  }

  /* ---------------------------------------------------------------- */
  /* 状态变化观察                                                      */
  /* ---------------------------------------------------------------- */

  private onStorageChanged(): void {
    this.syncAll()
  }

  private onClipboardItemsChanged(): void {
    this.clipboardRows = this.buildClipboardRows()
    this.syncAll()
  }

  private onPanelHeightChanged(): void {
    if (!this.isResizing()) this.previewHeightVp = this.panelHeightVp
    this.syncAll()
  }

  private onInsetChanged(): void {
    this.windowInsetsState = insetsOf(0, 0, 0, Math.max(0, this.bottomSafeInset))
    this.syncAll()
  }

  private onVoicePhaseChanged(): void {
    this.reviewVoice()
    this.syncAll()
  }

  private reviewVoice(): void {
    const phase: string = this.voicePhase
    const active: boolean = phase === 'starting' || phase === 'recording' ||
      phase === 'processing' || phase === 'preview_only' || phase === 'outcome_unknown' ||
      phase === 'inserting' || phase === 'review'
    if (active) {
      if (this.activeKind !== ImePanelKind.Voice) {
        this.voiceReturnKind = this.activeKind
        if (this.activeKind === ImePanelKind.Clipboard) inputSession.setClipboardPanelVisible(false)
        this.activeKind = ImePanelKind.Voice
        this.activeMode = ImeInputMode.English
      }
      return
    }
    if (phase === 'idle' && this.activeKind === ImePanelKind.Voice) {
      const back: ImePanelKind = this.voiceReturnKind === ImePanelKind.Voice
        ? ImePanelKind.Typing : this.voiceReturnKind
      this.voiceReturnKind = ImePanelKind.Typing
      this.activeKind = back
      this.activeMode = persistedInputModeForPanel(back)
    }
  }

  private isResizing(): boolean {
    return this.activeKind === ImePanelKind.Resize
  }

  private isBlocked(): boolean {
    const phase: string = this.voicePhase
    return phase === 'starting' || phase === 'recording' || phase === 'processing' ||
      phase === 'inserting'
  }

  private language(): ImeTypingLanguage {
    return this.zh ? ImeTypingLanguage.PINYIN : ImeTypingLanguage.ENGLISH
  }

  private windowInsets(): ImeInsets {
    return this.windowInsetsState
  }

  /* ---------------------------------------------------------------- */
  /* 模式路由                                                          */
  /* ---------------------------------------------------------------- */

  private currentInputMode(): ImeInputMode {
    if (this.activeKind === ImePanelKind.Stroke) return ImeInputMode.Stroke
    if (this.activeKind === ImePanelKind.Clipboard) return ImeInputMode.Clipboard
    return ImeInputMode.English
  }

  private stepInputMode(direction: number): void {
    const current: ImeInputMode = this.currentInputMode()
    const next: ImeInputMode = resolveImeModeStep(current, direction)
    if (next === current) return
    this.routeTo(resolvePanelForInputMode(next), next)
  }

  private openPanel(kind: ImePanelKind): void {
    this.routeTo(kind, persistedInputModeForPanel(kind))
  }

  private closeToTyping(): void {
    this.routeTo(ImePanelKind.Typing, ImeInputMode.English)
  }

  private routeTo(kind: ImePanelKind, mode: ImeInputMode): void {
    if (this.activeKind === kind) {
      this.activeMode = mode
      return
    }
    this.typingController.cancelInteractions(ImeUiCancelReason.REPLACED)
    this.strokeController.cancelInteractions()
    this.inkController.cancelStroke()
    if (kind === ImePanelKind.Clipboard) {
      inputSession.setClipboardPanelVisible(true)
      inputSession.refreshClipboard()
    } else if (this.activeKind === ImePanelKind.Clipboard) {
      inputSession.setClipboardPanelVisible(false)
    }
    if (kind === ImePanelKind.Handwriting) {
      this.inkActive = false
    }
    if (kind === ImePanelKind.Resize) {
      this.previewHeightVp = this.panelHeightVp
    }
    this.activeKind = kind
    this.activeMode = mode
    this.persistInputMode(mode)
    if (kind === ImePanelKind.Stroke) this.syncStroke()
    if (kind === ImePanelKind.Typing) this.syncTyping()
  }

  private cancelInteractions(): void {
    this.typingController.cancelInteractions(ImeUiCancelReason.EXPLICIT)
    this.strokeController.cancelInteractions()
    this.inkController.cancelStroke()
    this.candidateExpanded = false
    this.preeditExpanded = false
    this.syncAll()
  }

  /* ---------------------------------------------------------------- */
  /* 打字面板同步                                                      */
  /* ---------------------------------------------------------------- */

  private syncAll(): void {
    if (!this.alive) return
    this.syncTyping()
    this.syncStroke()
  }

  private syncTyping(): void {
    if (!this.alive) return
    const snapshot: ImeTypingSnapshot = this.buildTypingSnapshot()
    this.typingController.render(snapshot)
    const items: ImeCandidateItem[] = this.buildCandidateItems()
    const preeditText: string = this.preedit
    const hint: string | null = this.keyboardNotice.length > 0 ? this.keyboardNotice : null
    this.typingController.submitCandidates(
      items,
      preeditText.length > 0 ? preeditText : null,
      hint,
      preeditText,
      true,
      preeditText.length > 0 ? preeditText : null
    )
  }

  private buildTypingSnapshot(): ImeTypingSnapshot {
    const snapshot: ImeTypingSnapshot = new ImeTypingSnapshot()
    snapshot.layer = this.layer
    snapshot.language = this.language()
    snapshot.letterCase = this.letterCase
    snapshot.enterLabel = this.enterLabel
    snapshot.composing = this.preedit.length > 0
    snapshot.preedit = this.preedit
    snapshot.preeditCursor = this.draftCursor
    snapshot.preeditExpanded = this.preeditExpanded
    snapshot.symbolCategory = this.symbolCategory
    snapshot.keyboardChoice = this.selectedInputChoice()
    snapshot.gridMode = this.gridModeValue()
    snapshot.allowTopNumberRow = this.digits
    snapshot.capsLockOnShiftTap = this.shiftLock
    snapshot.inputPattern = 0
    snapshot.sensitiveField = this.sensitive
    snapshot.blocked = this.isBlocked()
    snapshot.fontFamily = this.fontFamily
    snapshot.candidateExpanded = this.candidateExpanded
    snapshot.expandedDraft = this.expandedFilterPrefix.length > 0
      ? this.expandedFilterPrefix : this.preedit
    snapshot.expandedItems = this.buildExpandedItems()
    snapshot.expandedSingleOnly = this.expandedSingleOnly
    snapshot.symbolQuickValues = []
    return snapshot
  }

  private selectedInputChoice(): string {
    if (this.keyboardSurface === 'pinyin9') return 'pinyin9'
    if (this.keyboardSurface === 'stroke') return 'stroke'
    return 'pinyin26'
  }

  private gridModeValue(): ImeKeyGridMode {
    if (this.keyboardSurface === 'pinyin9') {
      return this.form === ImeKeyboardForm.Split ? ImeKeyGridMode.T9Split : ImeKeyGridMode.T9Normal
    }
    return ImeKeyGridMode.Weighted
  }

  private buildCandidateItems(): ImeCandidateItem[] {
    const items: ImeCandidateItem[] = []
    for (let i: number = 0; i < this.candidates.length; i++) {
      const label: string = this.candidates[i]
      const index: number = i
      items.push(new ImeCandidateItem(label, (): void => {
        inputSession.selectCandidate(index, label)
      }))
    }
    return items
  }

  private buildExpandedItems(): ImeExpandedCandidate[] {
    const source: string[] = this.expandedFilterCandidates.length > 0
      ? this.expandedFilterCandidates : this.candidates
    const items: ImeExpandedCandidate[] = []
    for (let i: number = 0; i < source.length; i++) {
      const label: string = source[i]
      const key: string = 'cand-' + i.toString() + '-' + label
      items.push(new ImeExpandedCandidate(label, Array.from(label).length === 1, true, false, key))
    }
    return items
  }

  /* ---------------------------------------------------------------- */
  /* 按键/文本动作                                                     */
  /* ---------------------------------------------------------------- */

  private handleKeyAction(action: ImeKeyAction): void {
    if (this.isBlocked()) return
    switch (action.kind) {
      case ImeKeyActionKind.Text:
        this.commitLiteral(action.value)
        break
      case ImeKeyActionKind.Shift:
        this.letterCase = resolveImeTypingShiftTap(this.letterCase, this.language(), this.shiftLock)
        this.syncTyping()
        break
      case ImeKeyActionKind.Backspace:
        inputSession.backspace()
        break
      case ImeKeyActionKind.Space:
        inputSession.space()
        break
      case ImeKeyActionKind.Language: {
        const wasChinese: boolean = this.zh
        inputSession.toggleLanguage()
        const nowChinese: boolean = imeStorage.get<boolean>('chinese') === true
        if (nowChinese !== wasChinese) {
          const context: common.Context | undefined =
            this.getUIContext().getHostContext() as common.Context | undefined
          if (context !== undefined) {
            saveImeTypingLatinMode(context,
              nowChinese ? ImeTypingLatinMode.PINYIN : ImeTypingLatinMode.ENGLISH).catch((): void => {})
          }
        }
        break
      }
      case ImeKeyActionKind.ToggleNumbers:
        this.layer = resolveImeTypingToggleNumbers(this.layer)
        this.syncTyping()
        break
      case ImeKeyActionKind.ToggleSymbols:
        this.layer = resolveImeTypingToggleSymbols(this.layer)
        this.syncTyping()
        break
      case ImeKeyActionKind.ShowKeyboardModes:
        this.showKeyboardModesPage()
        break
      case ImeKeyActionKind.Enter:
        inputSession.enter()
        break
      default:
        break
    }
  }

  private commitLiteral(value: string): void {
    if (value.length === 0) return
    if (this.layer === ImeKeyboardLayer.SYMBOLS) inputSession.insertSymbol(value)
    else inputSession.insert(value)
    this.letterCase = consumeImeTypingShift(this.letterCase)
    this.syncTyping()
  }

  private commitExpandedCandidate(candidate: ImeExpandedCandidate, index: number): void {
    const label: string = candidate.label
    if (this.expandedFilterCandidates.length === 0) {
      inputSession.selectCandidate(index, label)
    } else {
      inputSession.insert(label)
    }
    this.candidateExpanded = false
    this.syncTyping()
  }

  private handleToolRequest(toolId: string): void {
    switch (toolId) {
      case 'kaomoji':
        this.openPanel(ImePanelKind.Emoji)
        break
      case 'handwriting':
        this.openHandwriting()
        break
      case 'clipboard':
        this.openPanel(ImePanelKind.Clipboard)
        break
      case 'voice':
        this.openVoiceFromHost()
        break
      case 'symbols':
        this.layer = ImeKeyboardLayer.SYMBOLS
        this.openPanel(ImePanelKind.Typing)
        this.syncTyping()
        break
      case 'resize':
        this.openPanel(ImePanelKind.Resize)
        break
      case 'customize':
        this.openToolbarCustomizer()
        break
      case 'translation':
        inputSession.actorTranslationSource()
        break
      case 'polish':
        inputSession.actorAiGenerate('polish')
        break
      case 'camera':
      case 'photo':
        void inputSession.openPhotoCapture()
        break
      case 'settings':
        inputSession.settings()
        break
      case 'system':
        this.openSystemInputMethodPicker()
        break
      case 'modes':
        this.showKeyboardModesPage()
        break
      case 'language':
        this.toggleLanguageWithPersistence()
        break
      case 'floating':
        this.applyKeyboardForm(this.form === ImeKeyboardForm.Floating
          ? ImeKeyboardForm.Normal : ImeKeyboardForm.Floating)
        break
      case 'onehand':
        this.applyKeyboardForm(ImeKeyboardForm.Right)
        break
      default:
        break
    }
  }

  private persistTypingLatinMode(mode: ImeTypingLatinMode): void {
    const context: common.Context | undefined =
      this.getUIContext().getHostContext() as common.Context | undefined
    if (context === undefined) return
    saveImeTypingLatinMode(context, mode).catch((): void => {})
  }

  private toggleLanguageWithPersistence(): void {
    const wasChinese: boolean = this.zh
    inputSession.toggleLanguage()
    const nowChinese: boolean = imeStorage.get<boolean>('chinese') === true
    if (nowChinese !== wasChinese) {
      this.persistTypingLatinMode(nowChinese ? ImeTypingLatinMode.PINYIN : ImeTypingLatinMode.ENGLISH)
    }
  }

  private showKeyboardModesPage(): void {
    this.typingController.setToolsPanel(true)
    this.keyboardModesVisible = true
  }

  private closeKeyboardModesPage(): void {
    this.keyboardModesVisible = false
    this.typingController.setToolsPanel(false)
  }

  private currentKeyboardMode(): ImeKeyboardMode {
    return keyboardModeForForm(this.form)
  }

  private selectKeyboardFormMode(option: ImeKeyboardModeOption): void {
    this.applyKeyboardForm(option.form)
    this.closeKeyboardModesPage()
  }

  private openSystemInputMethodPicker(): void {
    loadSystemImes().then((entries: SystemImeEntry[]): void => {
      if (!this.alive) return
      this.systemImeEntries = entries
      const labels: string[] = []
      for (let i: number = 0; i < entries.length; i++) {
        labels.push(entries[i].label)
      }
      this.systemImeLabels = labels
      if (entries.length === 0) {
        inputSession.setKeyboardNotice('未找到可用的系统输入法')
        return
      }
      this.systemImePickerVisible = true
    }).catch((): void => {
      inputSession.setKeyboardNotice('无法读取系统输入法列表')
    })
  }

  private closeSystemInputMethodPicker(): void {
    this.systemImePickerVisible = false
  }

  private switchSystemInputMethod(index: number): void {
    this.systemImePickerVisible = false
    const entry: SystemImeEntry | undefined = this.systemImeEntries[index]
    if (entry === undefined || entry.current) return
    switchToSystemIme(entry).then((ok: boolean): void => {
      if (!ok) inputSession.setKeyboardNotice('切换系统输入法失败')
    }).catch((): void => {
      inputSession.setKeyboardNotice('切换系统输入法失败')
    })
  }

  private openToolbarCustomizer(): void {
    this.toolbarCustomizeTools = inputSession.imeToolOrder()
    const stored: string[] = imeStorage.get<string[]>('toolbarActions') || []
    this.toolbarCustomizeSlots = stored.slice()
    this.toolbarCustomizeVisible = true
    this.typingController.setToolsPanel(false)
  }

  private toggleToolbarCustomizeTool(id: string): void {
    if (id === 'customize') return
    const next: string[] = this.toolbarCustomizeTools.slice()
    const index: number = next.indexOf(id)
    if (index >= 0) {
      if (next.length <= 1) return
      next.splice(index, 1)
    } else {
      next.push(id)
    }
    this.toolbarCustomizeTools = next
  }

  private confirmToolbarCustomizer(): void {
    inputSession.confirmToolbarEditor(this.toolbarCustomizeSlots.slice(), this.toolbarCustomizeTools.slice())
    this.toolbarCustomizeVisible = false
  }

  private cancelToolbarCustomizer(): void {
    this.toolbarCustomizeVisible = false
  }

  private exitFeature(): void {
    inputSession.actorTranslationCancel()
    inputSession.actorAiCancel()
    inputSession.setVoiceSlideTarget('')
  }

  private selectKeyboardChoice(choiceId: string): void {
    if (choiceId === 'stroke') {
      inputSession.setKeyboardSurface('stroke')
      this.routeTo(ImePanelKind.Stroke, ImeInputMode.Stroke)
      return
    }
    if (choiceId === 'handwriting') {
      this.openHandwriting()
      return
    }
    if (choiceId === 'english') {
      if (this.zh) inputSession.toggleLanguage()
      this.persistTypingLatinMode(ImeTypingLatinMode.ENGLISH)
      this.layer = ImeKeyboardLayer.LETTERS
      this.routeTo(ImePanelKind.Typing, ImeInputMode.English)
      this.syncTyping()
      return
    }
    if (choiceId === 'wubi') {
      inputSession.selectActorScheme(true)
      inputSession.setKeyboardSurface('pinyin26')
      if (!this.zh) inputSession.toggleLanguage()
      this.persistTypingLatinMode(ImeTypingLatinMode.PINYIN)
      this.layer = ImeKeyboardLayer.LETTERS
      this.routeTo(ImePanelKind.Typing, ImeInputMode.English)
      this.syncTyping()
      return
    }
    if (choiceId === 'double') {
      inputSession.selectActorScheme(false)
      inputSession.setKeyboardSurface('pinyin26')
      if (!this.zh) inputSession.toggleLanguage()
      this.persistTypingLatinMode(ImeTypingLatinMode.PINYIN)
      this.layer = ImeKeyboardLayer.LETTERS
      this.routeTo(ImePanelKind.Typing, ImeInputMode.English)
      this.syncTyping()
      return
    }
    if (choiceId === 'pinyin9') {
      inputSession.selectNinePinyin()
      inputSession.setKeyboardSurface('pinyin9')
    } else if (choiceId === 'pinyin26') {
      inputSession.selectFullPinyin()
      inputSession.setKeyboardSurface('pinyin26')
    } else {
      return
    }
    if (!this.zh) inputSession.toggleLanguage()
    this.persistTypingLatinMode(ImeTypingLatinMode.PINYIN)
    this.layer = ImeKeyboardLayer.LETTERS
    this.routeTo(ImePanelKind.Typing, ImeInputMode.English)
    this.syncTyping()
  }

  private openHandwriting(): void {
    const entered: boolean = inputSession.enterHandwriting()
    if (!entered) return
    this.inkActive = false
    this.routeTo(ImePanelKind.Handwriting, ImeInputMode.English)
  }

  private openVoiceFromHost(): void {
    if (this.activeKind !== ImePanelKind.Voice) this.voiceReturnKind = this.activeKind
    this.routeTo(ImePanelKind.Voice, ImeInputMode.English)
    void inputSession.startVoice(false)
  }

  private handleVoiceFromSpace(): void {
    if (this.activeKind !== ImePanelKind.Voice) this.voiceReturnKind = this.activeKind
    this.routeTo(ImePanelKind.Voice, ImeInputMode.English)
    void inputSession.startVoice(true)
  }

  /* ---------------------------------------------------------------- */
  /* 笔画面板同步                                                      */
  /* ---------------------------------------------------------------- */

  private syncStroke(): void {
    if (!this.alive) return
    this.strokeController.render(
      this.strokePreedit,
      this.strokeTraditional,
      this.strokeNumberMode,
      this.strokeSymbolMode,
      this.strokeSymbolPage,
      1,
      this.strokeSymbols,
      this.strokePunctuation
    )
    this.strokeController.submitCandidates([])
  }

  private handleStrokeCommand(command: string): void {
    if (command === 'h' || command === 's' || command === 'p' || command === 'n' ||
      command === 'z' || command === '*') {
      this.strokePreedit += command
    } else if (command === 'segment') {
      this.strokePreedit += "'"
    } else if (command === 'clear') {
      this.strokePreedit = ''
    } else if (command === 'backspace') {
      if (this.strokePreedit.length > 0) this.strokePreedit = this.strokePreedit.slice(0, -1)
      else inputSession.backspace()
    } else if (command === 'enter') {
      inputSession.enter()
    } else if (command === 'space') {
      inputSession.space()
    } else if (command === 'numbers') {
      this.strokeNumberMode = true
      this.strokeSymbolMode = false
    } else if (command === 'symbols') {
      this.strokeNumberMode = false
      this.strokeSymbolMode = true
    } else if (command === 'toggle_symbols') {
      if (this.strokeNumberMode) {
        this.strokeNumberMode = false
        this.strokeSymbolMode = true
      } else {
        this.strokeNumberMode = false
        this.strokeSymbolMode = false
      }
    } else if (command === 'voice_hold') {
      this.handleVoiceFromSpace()
    } else if (command === 'voice') {
      this.openVoiceFromHost()
    } else if (command === 'prev') {
      this.strokeSymbolPage = Math.max(0, this.strokeSymbolPage - 1)
    } else if (command === 'next') {
      this.strokeSymbolPage = this.strokeSymbolPage + 1
    } else if (command === 'back') {
      this.closeToTyping()
      return
    }
    this.syncStroke()
  }

  /* ---------------------------------------------------------------- */
  /* 手写画布                                                          */
  /* ---------------------------------------------------------------- */

  private inkColorValue(): number {
    if (this.inkColor === 1) return IME_INK_COLOR_BLACK
    if (this.inkColor === 2) return IME_INK_COLOR_RED
    return IME_INK_COLOR_BLUE
  }

  private onInkChange(ink: ImeInkPoint[][], _breaks: number[]): void {
    const strokes: LivePoint[][] = []
    for (let s: number = 0; s < ink.length; s++) {
      const row: LivePoint[] = []
      const source: ImeInkPoint[] = ink[s]
      for (let p: number = 0; p < source.length; p++) {
        const point: LivePoint = { x: source[p].x, y: source[p].y }
        row.push(point)
      }
      strokes.push(row)
    }
    if (strokes.length > 0) inputSession.actorHandwriting(strokes)
  }

  private handleInkAction(action: ImeKeyAction): void {
    this.handleKeyAction(action)
  }

  /* ---------------------------------------------------------------- */
  /* 剪贴板 / 语音                                                     */
  /* ---------------------------------------------------------------- */

  private buildClipboardRows(): ImeClipboardEntry[] {
    const out: ImeClipboardEntry[] = []
    const source: ClipboardEntry[] = this.clipboardItems || []
    for (let i: number = 0; i < source.length; i++) {
      const item: ClipboardEntry = source[i]
      const row: ImeClipboardEntry = {
        id: item.id,
        text: item.text,
        pinned: item.pinned === true,
        usedAt: item.usedAt
      }
      out.push(row)
    }
    return out
  }

  private clipboardIdForText(text: string): string {
    for (let i: number = 0; i < this.clipboardItems.length; i++) {
      if (this.clipboardItems[i].text === text) return this.clipboardItems[i].id
    }
    return ''
  }

  private pasteClipboardText(text: string): void {
    const id: string = this.clipboardIdForText(text)
    if (id.length > 0) inputSession.pasteClipboardItem(id)
    else inputSession.insert(text)
  }

  private pinClipboardByText(text: string): boolean {
    const id: string = this.clipboardIdForText(text)
    if (id.length === 0) return false
    inputSession.pinClipboardItem(id)
    return true
  }

  private voicePhaseEnum(): ImeVoicePhase {
    switch (this.voicePhase) {
      case 'starting': return ImeVoicePhase.STARTING
      case 'recording': return ImeVoicePhase.RECORDING
      case 'processing': return ImeVoicePhase.PROCESSING
      case 'inserting': return ImeVoicePhase.SUBMITTING
      case 'preview_only': return ImeVoicePhase.PROCESSING
      case 'review': return ImeVoicePhase.PROCESSING
      case 'outcome_unknown': return ImeVoicePhase.PROCESSING
      default: return ImeVoicePhase.IDLE
    }
  }

  private handleVoiceGesture(gesture: ImeVoiceGesture): void {
    const phase: string = this.voicePhase
    if (gesture === ImeVoiceGesture.CANCEL) {
      inputSession.cancelVoice()
      return
    }
    if (gesture === ImeVoiceGesture.TAP) {
      if (phase === 'starting') {
        inputSession.releaseVoiceHold()
      } else if (phase === 'recording') {
        void inputSession.stopVoice('')
      } else if (phase === 'review') {
        inputSession.confirmVoice()
      } else if (phase === 'idle') {
        void inputSession.startVoice(false)
      }
      return
    }
    if (phase === 'idle') void inputSession.startVoice(false)
  }

  private voiceRectHitTarget(x: number, y: number): string {
    const rects: number[][] = imeStorage.get<number[][]>('voiceTargetRects') || []
    for (let i: number = 0; i < rects.length && i < this.voiceTargetIds.length; i++) {
      const r: number[] = rects[i]
      if (!r || r.length < 4) continue
      if (x >= r[0] && x < r[0] + r[2] && y >= r[1] && y < r[1] + r[3]) return this.voiceTargetIds[i]
    }
    return ''
  }

  private rootTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) {
      this.voiceHoldUp = false
      const phase: string = imeStorage.get<string>('voicePhase') || 'idle'
      if ((imeStorage.get<boolean>('voiceHolding') || inputSession.voiceHoldLocked()) &&
        (phase === 'starting' || phase === 'recording') && e.touches.length === 1 && e.touches[0]) {
        this.voiceSlidePointer = e.touches[0].id
      }
      return
    }
    const phaseNow: string = imeStorage.get<string>('voicePhase') || 'idle'
    if (e.type === TouchType.Move && this.voiceSlidePointer < 0 && !this.voiceHoldUp &&
      (imeStorage.get<boolean>('voiceHolding') || inputSession.voiceHoldLocked()) &&
      (phaseNow === 'starting' || phaseNow === 'recording') && e.changedTouches.length > 0) {
      this.voiceSlidePointer = e.changedTouches[0].id
    }
    if (this.voiceSlidePointer >= 0 && e.type !== TouchType.Down) {
      const mine: TouchObject[] = e.changedTouches.filter((p: TouchObject) => p.id === this.voiceSlidePointer)
      if (mine.length > 0 && e.type === TouchType.Move) {
        inputSession.setVoiceSlideTarget(this.voiceRectHitTarget(mine[0].windowX, mine[0].windowY))
        return
      }
      if (mine.length > 0 && (e.type === TouchType.Up || e.type === TouchType.Cancel)) {
        this.voiceSlidePointer = -1
        if (this.voiceHoldUp) return
        this.voiceHoldUp = true
        if (e.type === TouchType.Cancel) {
          inputSession.cancelVoice()
          return
        }
        const hit: string = this.voiceRectHitTarget(mine[0].windowX, mine[0].windowY)
        if (hit) {
          inputSession.applyVoiceSlideTarget(hit)
          return
        }
        inputSession.setVoiceSlideTarget('')
        inputSession.releaseVoiceHold()
        return
      }
      if (e.type === TouchType.Cancel) {
        this.voiceSlidePointer = -1
        if (!this.voiceHoldUp) {
          this.voiceHoldUp = true
          inputSession.cancelVoice()
        }
        return
      }
    }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.voiceHoldUp) return
      this.voiceHoldUp = true
      inputSession.releaseVoiceHold()
    }
  }

  /* ---------------------------------------------------------------- */
  /* 插槽可见性                                                        */
  /* ---------------------------------------------------------------- */

  private slotVisibility(kind: ImePanelKind): Visibility {
    return this.activeKind === kind ? Visibility.Visible : Visibility.Hidden
  }

  private slotZIndex(kind: ImePanelKind): number {
    return this.activeKind === kind ? 1 : 0
  }

  private slotHit(kind: ImePanelKind): HitTestMode {
    return this.activeKind === kind ? HitTestMode.Default : HitTestMode.None
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  voiceHeaderBuilder() {
    Row() {
      Text('语音输入')
        .fontSize(14)
        .fontColor(this.paletteState.text)
        .layoutWeight(1)
        .padding({ left: 12 })
      Text('返回')
        .fontSize(14)
        .fontColor(this.paletteState.accent)
        .padding({ left: 12, right: 12 })
        .onClick((): void => {
          inputSession.cancelVoice()
          this.closeToTyping()
        })
    }
    .width('100%')
    .height('100%')
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  strokeHeaderBuilder() {
    Row() {
      Text('笔画输入')
        .fontSize(14)
        .fontColor(this.paletteState.text)
        .layoutWeight(1)
        .padding({ left: 12 })
      Text('返回')
        .fontSize(14)
        .fontColor(this.paletteState.accent)
        .padding({ left: 12, right: 12 })
        .onClick((): void => {
          this.closeToTyping()
        })
    }
    .width('100%')
    .height('100%')
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  typingPanelBuilder() {
    ImeTypingPanel({
      palette: this.paletteState,
      english: false,
      form: this.form,
      fontGear: this.keyFontSize,
      candidateGear: this.candidateSize,
      reduceMotion: this.reducedMotion,
      motionBlocked: false,
      selectedInputChoice: this.selectedInputChoice(),
      visibleTools: this.emptyTools,
      clipboardText: '',
      clipboardEquation: '',
      dispatchTapActions: true,
      controller: this.typingController,
      onKeyAction: (action: ImeKeyAction): void => { this.handleKeyAction(action) },
      onT9Clear: (): void => { inputSession.clearPreedit(this.preedit) },
      onSystemInputMethod: (): void => { this.openSystemInputMethodPicker() },
      onPreeditCursor: (position: number): boolean => {
        inputSession.movePreeditCursor(position)
        return true
      },
      onCommitRawPreedit: (): void => { inputSession.commitRawPreedit(this.preedit) },
      onClearPreedit: (): void => { inputSession.clearPreedit(this.preedit) },
      onPreeditExpand: (): void => { this.preeditExpanded = true },
      onPreeditExpandedChange: (expanded: boolean): void => {
        this.preeditExpanded = expanded
        this.syncTyping()
      },
      onExpansionChanged: (expanded: boolean): void => {
        this.candidateExpanded = expanded
        this.syncTyping()
      },
      onShowKeyboardModes: (): void => { this.showKeyboardModesPage() },
      onToolRequest: (toolId: string): void => { this.handleToolRequest(toolId) },
      onTranslation: (): void => { this.handleToolRequest('translation') },
      onPolish: (): void => { this.handleToolRequest('polish') },
      onCamera: (): void => { this.handleToolRequest('camera') },
      onVoice: (): void => { this.openVoiceFromHost() },
      onKeyboardSettings: (): void => { this.handleToolRequest('settings') },
      onModeStep: (direction: number): void => { this.stepInputMode(direction) },
      onHide: (): void => { inputSession.hide() },
      onClipboardPaste: (): void => { inputSession.pasteClipboard() },
      onOpenClipboard: (): void => { this.openPanel(ImePanelKind.Clipboard) },
      onCloseTransient: (): void => { this.closeToTyping() },
      onExitFeature: (): void => { this.exitFeature() },
      onSelectKeyboardChoice: (choiceId: string): void => { this.selectKeyboardChoice(choiceId) },
      onSelectKeyboardForm: (selected: ImeKeyboardForm): void => { this.applyKeyboardForm(selected) },
      onToolPageChanged: (_page: number): void => {},
      onExpandedBack: (): void => {
        this.candidateExpanded = false
        this.syncTyping()
      },
      onExpandedToggleMode: (_singleOnly: boolean): void => { inputSession.expandedToggleMode() },
      onExpandedFilter: (source: string, query: string | null): void => {
        inputSession.expandedFilter(source, query)
      },
      onExpandedSelect: (candidate: ImeExpandedCandidate, index: number): void => {
        this.commitExpandedCandidate(candidate, index)
      },
      onExpandedForget: (_candidate: ImeExpandedCandidate, _index: number): void => {},
      onExtensionHeightChanged: (heightVp: number): void => { this.applyExtensionHeight(heightVp) },
      onRestoreEditor: (_editorId: string): void => {}
    })
  }

  @Builder
  symbolEmojiPanelBuilder(mode: ImeSymbolEmojiMode) {
    ImeSymbolEmojiPanel({
      palette: this.paletteState,
      english: false,
      mode: mode,
      blocked: this.isBlocked(),
      reduceMotion: this.reducedMotion,
      recentKaomoji: this.kaomojiRecent,
      persistPreferences: true,
      onLiteral: (text: string): boolean => {
        inputSession.insertSymbol(text)
        return true
      },
      onKaomoji: (value: string): boolean => {
        inputSession.insertKaomoji(value)
        return true
      },
      onBackspace: (): void => { inputSession.backspace() },
      onSpace: (): void => { inputSession.space() },
      onEnter: (): void => { inputSession.enter() },
      onBack: (): void => { this.closeToTyping() },
      onFeedback: (): void => { inputSession.feedback('tap') },
      onRecentChanged: (recent: string[]): void => {
        imeStorage.setOrCreate('kaomojiRecent', recent)
      }
    })
  }

  @Builder
  strokePanelBuilder() {
    ImeStrokePanel({
      palette: this.paletteState,
      english: false,
      fontGear: this.keyFontSize,
      candidateGear: this.candidateSize,
      reduceMotion: this.reducedMotion,
      panelHeightVp: 0,
      languageHoldMs: 500,
      voiceHoldMs: 500,
      repeatIntervalMs: 60,
      blocked: this.isBlocked(),
      header: (): void => { this.strokeHeaderBuilder() },
      controller: this.strokeController,
      onCommand: (command: string): void => { this.handleStrokeCommand(command) },
      onText: (text: string): void => { this.commitLiteral(text) },
      onFeedback: (): void => { inputSession.feedback('tap') },
      onKeyboardChoice: (choice: string): void => { this.selectKeyboardChoice(choice) },
      onShowModePopup: (): void => {},
      onDismissModePopup: (): void => {},
      onExpandedChanged: (_expanded: boolean): void => {},
      onStripActiveChanged: (_active: boolean): void => {}
    })
  }

  @Builder
  handwritingPanelBuilder() {
    ImeInkCanvas({
      palette: this.paletteState,
      inkWidth: this.inkWidth,
      inkColor: this.inkColorValue(),
      inkFade: this.inkFade,
      inkDynamic: true,
      freeWriting: false,
      recognitionDelayMs: 0,
      reducedMotion: this.reducedMotion,
      canvasOverlay: false,
      isEnabled: !this.isBlocked(),
      multiCharStacked: this.multiCharStacked,
      enterLabel: this.enterLabel,
      controller: this.inkController,
      onInkChange: (ink: ImeInkPoint[][], breaks: number[]): void => {
        this.onInkChange(ink, breaks)
      },
      onInkActiveChange: (active: boolean): void => { this.inkActive = active },
      onAction: (action: ImeKeyAction): void => { this.handleInkAction(action) },
      onStackModeChange: (stacked: boolean): void => { this.multiCharStacked = stacked }
    })
  }

  @Builder
  clipboardPanelBuilder() {
    ImeClipboardPanel({
      palette: this.paletteState,
      english: false,
      entries: this.clipboardRows,
      blocked: this.isBlocked() || this.sensitive,
      reduceMotion: this.reducedMotion,
      polishBusy: (): boolean => false,
      onPaste: (text: string): void => { this.pasteClipboardText(text) },
      onSavePhrase: (text: string): boolean => { return this.pinClipboardByText(text) },
      onTogglePin: (entry: ImeClipboardEntry): void => { inputSession.pinClipboardItem(entry.id) },
      onDeleteEntry: (entry: ImeClipboardEntry): void => { inputSession.deleteClipboardItem(entry.id) },
      onDeletePhrase: (entry: ImeClipboardEntry): void => { inputSession.deleteClipboardItem(entry.id) },
      onClear: (_phrases: boolean): void => { inputSession.clearClipboardHistory() },
      onBack: (): void => { this.closeToTyping() },
      onCancelPolish: (): void => {},
      onFeedback: (): void => { inputSession.feedback('tap') },
      onTabChanged: (_phrases: boolean): void => {}
    })
  }

  @Builder
  voicePageBuilder() {
    ImeVoicePage({
      palette: this.paletteState,
      englishUi: false,
      header: (): void => { this.voiceHeaderBuilder() },
      statusText: this.status,
      recording: this.voicePhase === 'recording',
      processing: this.voicePhase === 'processing' || this.voicePhase === 'inserting',
      cancellable: this.voicePhase === 'recording' || this.voicePhase === 'processing' ||
        this.voicePhase === 'starting' || this.voicePhase === 'inserting',
      canUseVoiceModes: this.voicePhase === 'idle' || this.voicePhase === 'recording',
      voiceEnabled: this.voicePhase === 'idle' || this.voicePhase === 'recording' ||
        this.voicePhase === 'starting',
      audioLevel: this.voiceLevel,
      reducedMotion: this.reducedMotion,
      phase: this.voicePhaseEnum(),
      autoReturnToKeyboard: true,
      warningVisible: this.voicePhase === 'outcome_unknown',
      warningText: this.status,
      resultVisible: this.voicePhase === 'preview_only',
      repeatIntervalMs: 60,
      useControlsSlot: false,
      pageHeightVp: 0,
      onVoiceGesture: (gesture: ImeVoiceGesture): void => { this.handleVoiceGesture(gesture) },
      onUndo: (): void => { inputSession.cancelVoice() },
      onEdit: (): void => { inputSession.confirmVoice() },
      onEnter: (): void => { inputSession.enter() },
      onBackspace: (): void => { inputSession.backspace() },
      onAt: (): void => { inputSession.insert('@') },
      onRestart: (): void => {
        inputSession.cancelVoice()
        void inputSession.startVoice(false)
      },
      onFeedback: (): void => { inputSession.feedback('tap') },
      onReturnToKeyboard: (): void => { this.closeToTyping() }
    })
  }

  @Builder
  resizePanelBuilder() {
    ImeResizePanel({
      palette: this.paletteState,
      insets: this.windowInsets(),
      english: false,
      onPreview: (values: ImeResizeValues): void => {
        this.previewHeightVp = values.heightDp
      },
      onCommit: (_values: ImeResizeValues): void => {
        panelLayout.refresh().catch((): void => {})
      },
      onClose: (): void => { this.closeToTyping() }
    })
  }

  @Builder
  draftSlotBuilder() {}

  @Builder
  formContentBuilder() {
    Stack({ alignContent: Alignment.TopStart }) {
      Stack() {
        this.typingPanelBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Typing))
      .zIndex(this.slotZIndex(ImePanelKind.Typing))
      .hitTestBehavior(this.slotHit(ImePanelKind.Typing))

      Stack() {
        this.symbolEmojiPanelBuilder(ImeSymbolEmojiMode.Symbols)
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Symbols))
      .zIndex(this.slotZIndex(ImePanelKind.Symbols))
      .hitTestBehavior(this.slotHit(ImePanelKind.Symbols))

      Stack() {
        this.symbolEmojiPanelBuilder(ImeSymbolEmojiMode.Emoji)
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Emoji))
      .zIndex(this.slotZIndex(ImePanelKind.Emoji))
      .hitTestBehavior(this.slotHit(ImePanelKind.Emoji))

      Stack() {
        this.handwritingPanelBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Handwriting))
      .zIndex(this.slotZIndex(ImePanelKind.Handwriting))
      .hitTestBehavior(this.slotHit(ImePanelKind.Handwriting))

      Stack() {
        this.strokePanelBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Stroke))
      .zIndex(this.slotZIndex(ImePanelKind.Stroke))
      .hitTestBehavior(this.slotHit(ImePanelKind.Stroke))

      Stack() {
        this.clipboardPanelBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Clipboard))
      .zIndex(this.slotZIndex(ImePanelKind.Clipboard))
      .hitTestBehavior(this.slotHit(ImePanelKind.Clipboard))

      Stack() {
        this.voicePageBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Voice))
      .zIndex(this.slotZIndex(ImePanelKind.Voice))
      .hitTestBehavior(this.slotHit(ImePanelKind.Voice))

      Stack() {
        this.resizePanelBuilder()
      }
      .width('100%').height('100%')
      .visibility(this.slotVisibility(ImePanelKind.Resize))
      .zIndex(this.slotZIndex(ImePanelKind.Resize))
      .hitTestBehavior(this.slotHit(ImePanelKind.Resize))
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.paletteState.surface)
    .clip(true)
  }

  @Builder
  keyboardSurfaceBuilder() {
    ImeFormShell({
      content: (): void => { this.formContentBuilder() },
      palette: this.paletteState,
      form: this.form,
      insets: this.windowInsets(),
      originX: 0,
      originY: 0,
      windowWidth: 0,
      windowHeight: 0,
      voiceMode: false,
      choosingText: false,
      editorOpen: this.isResizing(),
      extensionHeight: this.extensionHeight,
      hardwareOverlay: false,
      fontFamily: this.fontFamily,
      inkActive: this.inkActive,
      motionBlocked: false,
      onFormChange: (form: ImeKeyboardForm): void => { this.form = form },
      onEditKeyboard: (): void => { this.openPanel(ImePanelKind.Resize) },
      onCancelInteractions: (_reason: ImeShellCancelReason): void => { this.cancelInteractions() },
      onToggleVoice: (): void => { this.openVoiceFromHost() },
      onDock: (): void => { this.form = ImeKeyboardForm.Normal }
    })
  }

  @Builder
  systemImePickerOverlay() {
    Column({ space: 8 }) {
      Row() {
        Text('切换输入法')
          .fontSize(15)
          .fontColor(this.paletteState.text)
          .layoutWeight(1)
        Text('返回')
          .fontSize(14)
          .fontColor(this.paletteState.accent)
          .padding({ left: 12, right: 12 })
          .onClick((): void => { this.closeSystemInputMethodPicker() })
      }
      .width('100%')
      .height(40)
      .alignItems(VerticalAlign.Center)
      .padding({ left: 12, right: 4 })
      Scroll() {
        Column({ space: 6 }) {
          ForEach(this.systemImeLabels, (label: string, index: number) => {
            Button(label)
              .width('100%')
              .height(40)
              .fontSize(14)
              .fontColor(index < this.systemImeEntries.length && this.systemImeEntries[index].current
                ? this.paletteState.accent : this.paletteState.text)
              .backgroundColor(this.paletteState.key)
              .borderRadius(10)
              .onClick((): void => { this.switchSystemInputMethod(index) })
          }, (label: string, index: number): string => index.toString() + ':' + label)
        }
        .width('100%')
        .padding({ left: 12, right: 12, bottom: 8 })
      }
      .layoutWeight(1)
      .width('100%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.paletteState.surface)
    .zIndex(10)
  }

  @Builder
  keyboardModesOverlay() {
    Column({ space: 8 }) {
      Row() {
        Text('键盘模式')
          .fontSize(15)
          .fontColor(this.paletteState.text)
          .layoutWeight(1)
        Text('返回')
          .fontSize(14)
          .fontColor(this.paletteState.accent)
          .padding({ left: 12, right: 12 })
          .onClick((): void => { this.closeKeyboardModesPage() })
      }
      .width('100%')
      .height(40)
      .alignItems(VerticalAlign.Center)
      .padding({ left: 12, right: 4 })
      Column({ space: 8 }) {
        ForEach(IME_KEYBOARD_MODE_OPTIONS, (option: ImeKeyboardModeOption) => {
          Button(option.label)
            .width('100%')
            .height(42)
            .fontSize(14)
            .fontColor(this.currentKeyboardMode() === option.mode
              ? this.paletteState.accent : this.paletteState.text)
            .backgroundColor(this.paletteState.key)
            .borderRadius(10)
            .onClick((): void => { this.selectKeyboardFormMode(option) })
        }, (option: ImeKeyboardModeOption): string => option.mode)
      }
      .width('100%')
      .padding({ left: 12, right: 12, bottom: 8 })
      .layoutWeight(1)
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.paletteState.surface)
    .zIndex(10)
  }

  @Builder
  toolbarCustomizeOverlay() {
    Column({ space: 8 }) {
      Row() {
        Text('定制工具栏')
          .fontSize(15)
          .fontColor(this.paletteState.text)
          .layoutWeight(1)
        Text('取消')
          .fontSize(14)
          .fontColor(this.paletteState.secondaryText)
          .padding({ left: 10, right: 10 })
          .onClick((): void => { this.cancelToolbarCustomizer() })
        Text('完成')
          .fontSize(14)
          .fontColor(this.paletteState.accent)
          .padding({ left: 10, right: 12 })
          .onClick((): void => { this.confirmToolbarCustomizer() })
      }
      .width('100%')
      .height(40)
      .alignItems(VerticalAlign.Center)
      .padding({ left: 12, right: 4 })

      Scroll() {
        Column({ space: 6 }) {
          ForEach(IME_TOOLS, (tool: ImeToolSpec) => {
            Button((this.toolbarCustomizeTools.indexOf(tool.id) >= 0 ? '✓ ' : '＋ ') + tool.label)
              .width('100%')
              .height(38)
              .fontSize(13)
              .fontColor(tool.id === 'customize'
                ? this.paletteState.secondaryText : this.paletteState.text)
              .backgroundColor(this.paletteState.key)
              .borderRadius(10)
              .enabled(tool.id !== 'customize')
              .onClick((): void => { this.toggleToolbarCustomizeTool(tool.id) })
          }, (tool: ImeToolSpec): string => tool.id)
        }
        .width('100%')
        .padding({ left: 12, right: 12, bottom: 8 })
      }
      .layoutWeight(1)
      .width('100%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.paletteState.surface)
    .zIndex(10)
  }

  build() {
    Stack() {
      ImeStableRoot({
        palette: this.paletteState,
        insets: this.windowInsets(),
        windowWidth: 0,
        windowHeight: 0,
        originX: 0,
        originY: 0,
        applySafeArea: false,
        preferredKeyboardHeight: this.previewHeightVp > 0 ? this.previewHeightVp : this.panelHeightVp,
        desiredDraftHeight: 0,
        minimumKeyboardHeight: 220,
        draftVisible: false,
        draftKey: '',
        surfaceHeight: 0,
        onSurfaceSize: (_size: ImeSurfaceSize): void => { this.syncAll() },
        keyboard: (): void => { this.keyboardSurfaceBuilder() },
        draft: (): void => { this.draftSlotBuilder() }
      })
      if (this.systemImePickerVisible) {
        this.systemImePickerOverlay()
      }
      if (this.keyboardModesVisible) {
        this.keyboardModesOverlay()
      }
      if (this.toolbarCustomizeVisible) {
        this.toolbarCustomizeOverlay()
      }
    }
    .width('100%')
    .height('100%')
    .onTouch((e: TouchEvent): void => { this.rootTouch(e) })
  }
}

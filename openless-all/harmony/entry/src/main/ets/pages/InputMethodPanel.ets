import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'
import { ImeQwertyKeyboard } from '../components/ime/ImeQwertyKeyboard'
import { ImeStrokeKeyboard } from '../components/ime/ImeStrokeKeyboard'
import { inputSession as session } from '../inputmethod/InputSession'
import { ImeTheme } from '../inputmethod/ImeTheme'
import { ImeT9Keyboard } from '../components/ime/ImeT9Keyboard'
import { ImeSymbolKeyboard, ImeSymbolBar } from '../components/ime/ImeSymbolKeyboard'
import { ImeEmojiPanel } from '../components/ime/ImeEmojiPanel'
import { ImeFunctionPanels, ImeVoice } from '../components/ime/ImeFunctionPanels'
import { panelLayout, BOTTOM_SAFE_INSET_VP, raisedExtensionHeight } from '../inputmethod/PanelLayout'
import { imeStorage } from '../inputmethod/InputSession'

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State @Watch('syncRaisedCard') panel: string = ''
  @State keyboard: string = '全键'
  @LocalStorageProp('keyboardPanelActualHeight') heightVp: number = 314
  @LocalStorageProp('keyboardBottomSafeInset') inset: number = BOTTOM_SAFE_INSET_VP
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('voicePhase') @Watch('review') phase: string = 'idle'
  // Raised-card animation state (HM-Fix-2): the native window grows by the
  // full target height immediately (PanelLayout), but the card itself
  // animates height 0 -> target and opacity 0 -> 1 inside that already-grown
  // window, so open/close never jumps the toolbar or the keyboard. A
  // closing card stays mounted (raisedPanel) until the fade completes.
  @State raisedHeight: number = 0
  @State raisedOpacity: number = 0
  @State raisedPanel: string = ''
  private raisedAnim: number = 0

  @LocalStorageProp('actorActive') @Watch('syncKeyboard') live: boolean = false
  @LocalStorageProp('actorPro') @Watch('syncKeyboard') pro: string = '{}'
  // Default surface (spec G1 #1.7): the persisted `keyboard_surface`
  // loaded by InputSession at editor attach. The watcher only applies it
  // while the panel has never been used this editor session, so an
  // explicit in-keyboard switch is never clobbered mid-session.
  @LocalStorageProp('keyboardSurface') @Watch('syncDefaultSurface') defaultSurface: string = 'pinyin26'
  @LocalStorageProp('onehandLeftInset') leftInset: number = 0
  @LocalStorageProp('onehandRightInset') rightInset: number = 0
  private surfaceApplied: boolean = false
  aboutToAppear(): void { this.syncKeyboard(); this.raisedPanel = this.panel; this.raisedHeight = raisedExtensionHeight(this.panel); this.raisedOpacity = this.raisedHeight > 0 ? 1 : 0; this.syncRaisedCard() }
  /**
   * Translation / polish / computer-input protrude UP as a raised card
   * above the candidate strip (Android RaisedKeyboardHost parity): the
   * native window grows by the card height while the keyboard and toolbar
   * below stay fully visible and typable. Closing releases the height.
   */
  private raisedDuration(): number { return imeStorage.get<boolean>('imeReducedMotion') === true ? 0 : 220 }
  private syncRaisedCard(): void {
    const targetPanel: string = this.panel
    const target: number = raisedExtensionHeight(targetPanel)
    const anim: number = ++this.raisedAnim
    if (target > 0) {
      // The window grows at once (no per-frame native resize); all visible
      // motion happens inside it via animateTo below. Closing delays the
      // release until the fade finishes (timer below), so the window never
      // shrinks out from under the still-visible card.
      panelLayout.setExtensionHeight(target)
      this.raisedPanel = targetPanel
      // First mount of an empty (height 0) card: start at 0, then animate.
      this.getUIContext().animateTo({ duration: this.raisedDuration(), curve: Curve.EaseOut }, () => {
        if (anim !== this.raisedAnim) return
        this.raisedHeight = target
        this.raisedOpacity = 1
      })
      return
    }
    if (!this.raisedPanel) { panelLayout.setExtensionHeight(0); return }
    // Closing (or switching to a non-raised panel): fade/shrink in place,
    // then release the window height and unmount in the same tick, so the
    // keyboard below keeps its exact height. A reopen bumps raisedAnim, so
    // this finish (and the delayed window release) is ignored.
    // The timer fallback unmounts even if onFinish is somehow skipped.
    setTimeout(() => {
      if (anim !== this.raisedAnim) return
      panelLayout.setExtensionHeight(0)
      this.raisedPanel = ''
      this.raisedHeight = 0
      this.raisedOpacity = 0
    }, this.raisedDuration() + 50)
    this.getUIContext().animateTo({ duration: this.raisedDuration(), curve: Curve.EaseIn }, () => {
      if (anim !== this.raisedAnim) return
      this.raisedHeight = 0
      this.raisedOpacity = 0
    })
  }
  private raised(): boolean { return raisedExtensionHeight(this.panel) > 0 }
  private syncKeyboard(): void {
    // Experimental T9 config only overrides the 26-key surface; it must
    // never pull a stroke default back into pinyin mid-focus.
    if (this.live && this.pro && this.keyboard === '全键') {
      this.keyboard = session.actorProConfig().t9 ? '九键' : '全键'
    }
  }
  private resize(): void { panelLayout.refresh() }
  private reset(): void { this.panel = ''; this.surfaceApplied = false; this.syncDefaultSurface() }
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
  private review(): void {
    // Any live voice phase (starting/recording/processing) shows the voice
    // page immediately — including hold-to-talk from the space bar, which
    // previously recorded invisibly behind the keyboard.
    if (['starting', 'recording', 'processing', 'outcome_unknown'].includes(this.phase)) {
      if (this.panel !== '语音') this.panel = '语音'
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
    // and return to the previous keyboard.
    if (this.phase === 'idle' && this.panel === '语音') this.panel = ''
  }
  private voiceHoldUp: boolean = false
  private rootTouch(e: TouchEvent): void {
    if (e.type === TouchType.Down) { this.voiceHoldUp = false; return }
    if (e.type === TouchType.Up || e.type === TouchType.Cancel) {
      if (this.voiceHoldUp) return
      this.voiceHoldUp = true
      session.releaseVoiceHold()
    }
  }
  // The extension already converted panel pixels to vp. Reserve the bottom
  // inset once, plus the raised pinyin pill band (PILL_RAISE_VP) and the
  // 54vp header, so keys never move when the pill appears.
  // The raised card's band lives at the very top (above the header) inside
  // the same window, so the keyboard proper is measured from the window
  // height minus that band — key rows keep their exact pre-card height and
  // never move while the card animates (the band is a fixed slot).
  private raisedLive(): boolean { return raisedExtensionHeight(this.panel) > 0 || this.raisedPanel !== '' }
  // Slot height stays reserved for the whole live period (opening, open,
  // closing) so keyHeight()/body() are invariant while the card animates.
  private raisedSlot(): number { const t: number = raisedExtensionHeight(this.panel); return t > 0 ? t : raisedExtensionHeight(this.raisedPanel) }
  private body(): number { return Math.max(0, this.heightVp - this.inset - 54 - 8 - 18 - this.raisedSlot()) }
  private numbers(): boolean { return this.digits && this.fits && this.body() >= 154 }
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
  build() {
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        // Raised extension card at the very TOP (HM-Fix-2): translation /
        // polish / computer input protrude above the toolbar. The slot is
        // the full target height whenever the card is live (opening,
        // open or closing), so nothing below it ever jumps; the card
        // animates height/opacity inside the slot. PanelLayout already
        // grew the native window by the same target height.
        if (this.raisedPanel) {
          Column() {
            ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
              .height(this.raisedHeight).width('100%').opacity(this.raisedOpacity).clip(true)
          }.height(raisedExtensionHeight(this.raisedPanel)).width('100%').clip(true)
        }
        if (this.panel === '符号') {
          ImeSymbolBar({ panel: $panel })
        } else {
          ImeHeaderBar({ panel: $panel, onStep: (direction: number) => this.stepMode(direction) })
        }
        Column() {
          if (this.panel === '候选') {
            ImeExpandedCandidates({ panel: $panel })
          } else if (this.panel === '表情') {
            ImeEmojiPanel({ panel: $panel })
          } else if (['数字', '符号'].includes(this.panel)) {
            // Android keeps the symbol page open until × closes it; the page never
            // carries a lock toggle, so it is always sticky.
            ImeSymbolKeyboard({ panel: $panel, h: this.keyHeight() })
          } else if (this.raisedLive()) {
            // The card above owns translation/polish/computer; the keyboard
            // below stays live so the user can keep typing (e.g. editing the
            // text being translated) instead of being locked out.
            if (this.keyboard === '笔画键盘' && this.zh) {
              ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else if (this.keyboard === '九键' && this.zh) {
              ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else if (this.keyboard === '手写' && this.zh) {
              ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
            } else {
              ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
            }
          } else if (this.panel || (this.keyboard === '手写' && this.zh)) {
            ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '笔画键盘' && this.zh) {
            ImeStrokeKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '九键' && this.zh) {
            ImeT9Keyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else {
            ImeQwertyKeyboard({ panel: $panel, keyboard: $keyboard, h: this.keyHeight(true), digits: this.numbers() })
          }
        }.height(this.body()).width('100%').justifyContent(FlexAlign.Center).clip(this.panel !== '' && !this.raisedLive() && !['数字', '符号'].includes(this.panel))
      }
    }.width('100%').height('100%')
    // Single-hand edge (spec G1 #1.6): PanelLayout publishes the pad that
    // keeps the narrowed keyboard at the chosen edge; the base 5vp is the
    // ordinary content margin in every other form.
    .padding({ left: 5 + this.leftInset, right: 5 + this.rightInset })
    .onTouch((e: TouchEvent) => this.rootTouch(e))
    // The pinyin pill floats up into the reserved raise band at the very top
    // of the panel (PanelLayout sized the window for it), so keys and the
    // candidate strip keep their exact positions with or without a draft.
    // Floating voice window (Android Mochi V2): fully transparent shell,
    // only the centred mic row paints. Typing surfaces keep the panel tint.
    .backgroundColor(this.mode === 'voice' ? Color.Transparent : ImeTheme.keyboard)
  }
}

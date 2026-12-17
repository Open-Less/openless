import { ImeHeaderBar, ImeExpandedCandidates } from '../components/ime/ImeHeaderBar'
import { ImeQwertyKeyboard } from '../components/ime/ImeQwertyKeyboard'
import { ImeStrokeKeyboard } from '../components/ime/ImeStrokeKeyboard'
import { inputSession as session } from '../inputmethod/InputSession'
import { ImeTheme } from '../inputmethod/ImeTheme'
import { ImeT9Keyboard } from '../components/ime/ImeT9Keyboard'
import { ImeSymbolKeyboard, ImeSymbolBar } from '../components/ime/ImeSymbolKeyboard'
import { ImeFunctionPanels, ImeVoice } from '../components/ime/ImeFunctionPanels'
import { panelLayout, BOTTOM_SAFE_INSET_VP } from '../inputmethod/PanelLayout'

@Entry({ useSharedStorage: true })
@Component
struct InputMethodPanel {
  @State panel: string = ''
  @State symbolsLocked: boolean = true
  @State keyboard: string = '全键'
  @LocalStorageProp('keyboardPanelActualHeight') heightVp: number = 314
  @LocalStorageProp('keyboardBottomSafeInset') inset: number = BOTTOM_SAFE_INSET_VP
  @LocalStorageProp('keyboardLayout') mode: string = 'standard'
  @LocalStorageProp('numberRowEnabled') @Watch('resize') digits: boolean = true
  @LocalStorageProp('showNumberRow') fits: boolean = true
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('connected') @Watch('reset') connected: boolean = false
  @LocalStorageProp('voicePhase') @Watch('review') phase: string = 'idle'

  @LocalStorageProp('actorActive') @Watch('syncKeyboard') live: boolean = false
  @LocalStorageProp('actorPro') @Watch('syncKeyboard') pro: string = '{}'
  aboutToAppear(): void { this.syncKeyboard() }
  private syncKeyboard(): void {
    if (this.live && this.pro && (this.keyboard === '全键' || this.keyboard === '九键')) {
      this.keyboard = session.actorProConfig().t9 ? '九键' : '全键'
    }
  }
  private resize(): void { panelLayout.refresh() }
  private reset(): void { this.panel = '' }
  private review(): void {
    if (this.phase === 'outcome_unknown') { this.panel = '语音'; return }
    // Auto-commit can pass through review synchronously. Don't replace the keyboard for it.
    if (this.phase === 'review' || this.phase === 'preview_only') {
      Promise.resolve().then(() => {
        if (this.phase === 'review' || this.phase === 'preview_only') this.panel = '语音'
      })
    }
  }
  // The extension already converted panel pixels to vp. Reserve the bottom inset once.
  private body(): number { return Math.max(0, this.heightVp - this.inset - 54 - 8) }
  private numbers(): boolean { return this.digits && this.fits && this.body() >= 154 }
  private keyHeight(qwerty: boolean = false): number {
    return Math.max(12, Math.min(46, (this.body() - 18 - (qwerty && this.numbers() ? 34 : 0)) / 4))
  }
  build() {
    Column() {
      if (this.mode === 'voice') {
        ImeVoice({ panel: $panel, compact: true })
      } else {
        if (this.panel === '符号') {
          ImeSymbolBar({ panel: $panel, locked: $symbolsLocked })
        } else {
          ImeHeaderBar({ panel: $panel })
        }
        Column() {
          if (this.panel === '候选') {
            ImeExpandedCandidates({ panel: $panel })
          } else if (['数字', '符号', '表情'].includes(this.panel)) {
            ImeSymbolKeyboard({ panel: $panel, locked: this.symbolsLocked, h: this.keyHeight() })
          } else if (this.panel || (this.keyboard === '手写' && this.zh)) {
            ImeFunctionPanels({ panel: $panel, keyboard: $keyboard, h: this.keyHeight() })
          } else if (this.keyboard === '笔画键盘' && this.zh) {
            ImeStrokeKeyboard({ panel: $panel, h: this.keyHeight() })
          } else if (this.keyboard === '九键' && this.zh) {
            ImeT9Keyboard({ panel: $panel, h: this.keyHeight() })
          } else {
            ImeQwertyKeyboard({ panel: $panel, h: this.keyHeight(true), digits: this.numbers() })
          }
        }.height(this.body()).width('100%').justifyContent(FlexAlign.Center).clip(this.panel !== '' && !['数字', '符号', '表情'].includes(this.panel))
      }
    }.width('100%').height('100%').padding({ left: 5, right: 5 }).linearGradient({ direction: GradientDirection.Bottom, colors: [[Color.Transparent, 0],
      [Color.Transparent, this.mode === 'voice' ? 0 : 16 / this.heightVp],
      [ImeTheme.keyboard, this.mode === 'voice' ? 0 : 16 / this.heightVp], [ImeTheme.keyboard, 1]] })
  }
}

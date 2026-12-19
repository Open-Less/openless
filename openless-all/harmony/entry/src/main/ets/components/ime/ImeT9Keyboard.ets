import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'
import { ImeMetrics } from './ImeMetrics'
import { switchKeyboardMode, reportModeNotice } from '../../inputmethod/ImeKeyboardMode'

@Component
export struct ImeT9Keyboard {
  @Link panel: string
  @Link keyboard: string
  @Prop h: number = 44
  @LocalStorageProp('keyboardLayout') layout: string = 'standard'
  @LocalStorageProp('preedit') draft: string = ''
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') distance: number = 26
  @LocalStorageProp('connected') @Watch('cancelTouches') connected: boolean = false
  // HM-W2: T9 split — which pad sits on the left (false = Chinese nine-key
  // on the left, digits on the right; clicking the centre switch swaps them).
  @State swapSides: boolean = false
  private cancelTouches(): void { this.arbiter.cancel() }
  aboutToDisappear(): void { this.cancelTouches() }
  private groups: string[] = ['分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']

  private applyMode(id: string): void {
    const outcome = switchKeyboardMode(id, this.live, this.actorEnabled, this.zh)
    if (outcome.notice) {
      reportModeNotice(outcome.notice)
      this.panel = '键盘'
      return
    }
    this.keyboard = outcome.keyboard
    this.panel = ''
  }

  // HM-W2 (task 2): the old left-hand 58vp candidate-pinyin column is gone.
  // Candidates live in the top candidate strip (expanded view picks a pinyin
  // syllable), so the 3x3 grid now takes the full middle width.
  // Shared by the normal middle column and the split half's Chinese side.
  @Builder t9Grid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ForEach([0, 1, 2], (row: number) => {
        Row({ space: ImeMetrics.GAP }) {
          ForEach([1, 2, 3], (n: number) => {
            // HM-R1: a plain long press must NOT type the digit (ImeKey's
            // hold callback routes through actorLiteral/insert, which in
            // Chinese mode commits the raw digit and swallows the press —
            // that is why nig键 looked dead). Digits stay on swipe-up
            // (secondary gesture) only; the tap decodes via t9Key.
            // HM-R5: preview:true — the arbiter's hold-secondary path
            // (long press) and swipe-up path both arm the popup via
            // press(true, true), which sets `alternate` to the digit
            // hint; without preview the bubble never painted.
            // code is the unique digit, not the Latin label: duplicate
            // labels (repeated groups) used to overwrite each other's
            // arbiter registration and steal each other's taps.
            ImeKey({ label: this.groups[row * 3 + n - 1], labelSize: ImeMetrics.FUNCTION,
              hint: `${row * 3 + n}`, preview: true, glyphScale: ImeMetrics.scaleFor(this.h),
              arbiter: this.arbiter, code: `t9-${row * 3 + n}`,
              tap: () => {
                if (row === 0 && n === 1) session.insert("'")
                else session.t9Key(`${row * 3 + n}`)
              } })
          })
        }.width('100%').layoutWeight(1)
      })
    }.width('100%').layoutWeight(3)
      .onTouch((e: TouchEvent) => this.arbiter.touch(e, this.draft, this.swipe ? this.distance : 0, this.delay))
  }

  // HM-W2: split thumb pad — plain 1-9 numeric grid for the opposite thumb.
  @Builder digitGrid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ForEach([0, 1, 2], (row: number) => {
        Row({ space: ImeMetrics.GAP }) {
          ForEach([1, 2, 3], (n: number) => {
            ImeKey({ label: `${row * 3 + n}`, labelSize: ImeMetrics.DIGIT, preview: true,
              glyphScale: ImeMetrics.scaleFor(this.h),
              tap: () => session.actorLiteral(`${row * 3 + n}`) })
          })
        }.width('100%').layoutWeight(1)
      })
    }.width('100%').layoutWeight(3)
  }

  @Builder punctuationRail() {
    // Nine-key widths (normal layout): side tool rails 24% each, middle
    // 3-column pad 52% — rails widened from the old fixed 72/84vp, middle
    // shrinks moderately (~13% per key). layoutWeight only (SDK allocates
    // the space left after unweighted children proportionally); row heights
    // stay on the existing 3+1 / 1+1+2 / grid3+bottom splits (4 row units).
    Column({ space: ImeMetrics.ROW_GAP }) {
      // Left rail (normal layout): unified punctuation box + 符号 directly under it.
      Stack({ alignContent: Alignment.Center }) {
        Column() {
          ForEach(['，', '。', '？', '！'], (mark: string) => {
            Stack({ alignContent: Alignment.Center }) {
              Text(mark).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT_ROW, this.h)}vp`).fontFamily('HarmonyOS Sans').fontColor(ImeTheme.label)
                .textAlign(TextAlign.Center).maxLines(1)
            }.width('100%').layoutWeight(1)
              .onClick(() => session.insertSymbol(mark))
          })
        }.width('100%').height('100%')
      }.width('100%').layoutWeight(3)
        .backgroundColor(ImeTheme.functionKey)
        .borderRadius(ImeMetrics.RADIUS)
        .border({ width: 0.5, color: ImeTheme.stroke })
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', glyphScale: ImeMetrics.scaleFor(this.h),
        tap: () => { this.panel = '符号' } })
        .layoutWeight(1)
    }.layoutWeight(24).height('100%')
  }

  @Builder rightRail() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.backspace() })
      ImeKey({ label: '重输', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.clearPreedit(this.draft) })
      // HM-U2: right-rail enter cap is green (ImeTheme.accent via '#1CC58E'),
      // matching the main keyboard's green enter key.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 2, enterGlyph: true,
        glyphScale: ImeMetrics.scaleFor(this.h), color: '#1CC58E', tap: () => session.enter() })
    }.layoutWeight(24).height('100%')
  }

  @Builder normalBottom() {
    // Same cap scale as the 26-key bottom row: one function size, one space
    // weight. No trailing Blank: the four caps (1.1 : 1.1 : 2.8 : 1.25)
    // fill the middle column edge-to-edge, so 123's right edge lands one
    // GAP left of the right rail — flush against the tall enter cap's
    // lower half, with no empty transparent cell beside it.
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1.1, modeChoice: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, modeTap: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), onResizeKeyboard: () => { this.panel = '键盘大小' },
        chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
      // HM-U2: micSpace:false routes to ImeKey's drawn space trough, whose
      // face() wraps the Path in Stack(alignContent: Center) so the icon is
      // strictly centred both axes in the cap; hint:'0' enables swipe-up 0.
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8,
        glyphScale: ImeMetrics.scaleFor(this.h), hint: '0', micSpace: false, hold: 'voice', tap: () => session.space() })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '数字' } })
    }.width('100%').layoutWeight(1)
  }

  // HM-W2: split thumb bottom rows. Left thumb gets the punctuation and
  // panel/mode keys, right thumb gets 123 / 重输 / space / ⌫ / enter.
  @Builder splitBottomLeft() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '符号' } })
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1, modeChoice: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, modeTap: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), onResizeKeyboard: () => { this.panel = '键盘大小' },
        chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
      ImeKey({ label: this.zh ? '，' : ',', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, weight: 0.8,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.insertSymbol(this.zh ? '，' : ',') })
      ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, weight: 0.8,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.insertSymbol(this.zh ? '。' : '.') })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitBottomRight() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '数字' } })
      ImeKey({ label: '重输', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.clearPreedit(this.draft) })
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 1.8,
        glyphScale: ImeMetrics.scaleFor(this.h), hint: '0', micSpace: false, hold: 'voice', tap: () => session.space() })
      ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.backspace() })
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1.2, enterGlyph: true,
        glyphScale: ImeMetrics.scaleFor(this.h), color: '#1CC58E', tap: () => session.enter() })
    }.width('100%').layoutWeight(1)
  }

  @Builder splitLeftHalf() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.swapSides) {
        this.digitGrid()
      } else {
        this.t9Grid()
      }
      this.splitBottomLeft()
    }.width('45%').height('100%')
  }

  @Builder splitRightHalf() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.swapSides) {
        this.t9Grid()
      } else {
        this.digitGrid()
      }
      this.splitBottomRight()
    }.width('45%').height('100%')
  }

  // HM-W2: centre gap switch — tapping it swaps the digit pad and the
  // Chinese nine-key pad between the left and right halves.
  @Builder splitSwitch() {
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: 4 }) {
        Text('⇄').fontSize('20vp').fontWeight(FontWeight.Medium).fontColor(ImeTheme.label)
          .fontFamily('HarmonyOS Sans')
        Text('互换').fontSize('10vp').fontColor(ImeTheme.secondary)
          .fontFamily('HarmonyOS Sans')
      }.width(46).height(70).borderRadius(16)
        .backgroundColor(ImeTheme.key)
        .border({ width: 0.5, color: ImeTheme.stroke })
        .justifyContent(FlexAlign.Center).alignItems(HorizontalAlign.Center)
        .onClick(() => { this.swapSides = !this.swapSides })
    }.width('10%').height('100%')
  }

  build() {
    if (this.layout === 'split') {
      // HM-W2: true thumb split — two independent half keyboards with a wide
      // centre gap carrying the swap button (45% | 10% gap | 45%).
      Row() {
        this.splitLeftHalf()
        this.splitSwitch()
        this.splitRightHalf()
      }.width('100%').height('100%')
    } else {
      Row({ space: ImeMetrics.GAP }) {
        this.punctuationRail()
        // Middle: 3x3 grid over the bottom row (the old left candidate-pinyin
        // column is gone — candidates live in the top strip).
        Column({ space: ImeMetrics.ROW_GAP }) {
          this.t9Grid()
          this.normalBottom()
        }.layoutWeight(52).height('100%')
        this.rightRail()
      }.height('100%').width('100%')
    }
  }
}

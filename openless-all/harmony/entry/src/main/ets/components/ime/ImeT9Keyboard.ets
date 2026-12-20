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
  // 小艺 photo_9 split thumb — which pad sits on the left (false = the
  // punctuation + numeric keypad half on the left and the nine-key pinyin
  // half on the right; the centred circular switch swaps the two halves).
  @State swapSides: boolean = false
  private cancelTouches(): void { this.arbiter.cancel() }
  aboutToDisappear(): void { this.cancelTouches() }
  private groups: string[] = ['分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']
  // jlayh: T9 row height compensates the taller ROW_GAP exactly like
  // ImeQwertyKeyboard.rowHeight() (host h is derived with LEGACY_ROW_GAP
  // gaps, InputMethodPanel.keyHeight). Without this the 4-row T9 block
  // overflows its Column by 3*(8-6)vp and the bottom row is squeezed /
  // pushed off-screen (超屏) at the design height. All T9 glyphScale
  // call sites below read this compensated height.
  private rowHeight(): number {
    const delta: number = (ImeMetrics.ROW_GAP - ImeMetrics.LEGACY_ROW_GAP) * 3 / 4
    return this.h - delta
  }
  private keyScale(): number { return ImeMetrics.scaleFor(this.rowHeight()) }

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
              hint: `${row * 3 + n}`, preview: true, glyphScale: this.keyScale(),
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

  // 小艺 photo_9 split thumb — plain 1-9 numeric keypad (uniform 3x3, no
  // outer inset): sibling of the punctuation column inside the left half.
  @Builder digitGrid() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ForEach([0, 1, 2], (row: number) => {
        Row({ space: ImeMetrics.GAP }) {
          ForEach([1, 2, 3], (n: number) => {
            ImeKey({ label: `${row * 3 + n}`, labelSize: ImeMetrics.DIGIT, preview: true,
              glyphScale: this.keyScale(), weight: 1,
              tap: () => session.actorLiteral(`${row * 3 + n}`) })
          })
        }.width('100%').layoutWeight(1)
      })
    }.layoutWeight(3).height('100%')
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
              Text(mark).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT_ROW, this.rowHeight())}vp`).fontFamily('HarmonyOS Sans').fontColor(ImeTheme.label)
                .textAlign(TextAlign.Center).maxLines(1)
            }.width('100%').layoutWeight(1)
              .onClick(() => session.insertSymbol(mark))
          })
        }.width('100%').height('100%')
      }.width('100%').layoutWeight(3)
        .backgroundColor(ImeTheme.functionKey)
        .borderRadius(ImeMetrics.RADIUS)
        .border({ width: 0.5, color: ImeTheme.stroke })
      ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', glyphScale: this.keyScale(),
        tap: () => { this.panel = '符号' } })
        .layoutWeight(1)
    }.layoutWeight(24).height('100%')
  }

  @Builder rightRail() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
        glyphScale: this.keyScale(), tap: () => session.backspace() })
      ImeKey({ label: '重输', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
        glyphScale: this.keyScale(), tap: () => session.clearPreedit(this.draft) })
      // HM-U2: right-rail enter cap is green (ImeTheme.accent via '#1CC58E'),
      // matching the main keyboard's green enter key.
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 2, enterGlyph: true,
        glyphScale: this.keyScale(), color: '#1CC58E', tap: () => session.enter() })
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
        glyphScale: this.keyScale(), chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, modeTap: true, currentKeyboard: this.keyboard,
        glyphScale: this.keyScale(), onResizeKeyboard: () => { this.panel = '键盘大小' },
        chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
      // HM-U2: micSpace:false routes to ImeKey's drawn space trough, whose
      // face() wraps the Path in Stack(alignContent: Center) so the icon is
      // strictly centred both axes in the cap; hint:'0' enables swipe-up 0.
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8,
        glyphScale: this.keyScale(), hint: '0', micSpace: false, hold: 'voice', tap: () => session.space() })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25,
        glyphScale: this.keyScale(), tap: () => { this.panel = '数字' } })
    }.width('100%').layoutWeight(1)
  }

  // 小艺 photo_9 split thumb — left numeric half. Top: white punctuation
  // column (，。？！, one rounded bar spanning the 3 body rows) beside the
  // 3x3 digit pad; bottom: 符号 / 中英 / 地球 / 0. 4 equal columns so it
  // aligns with the right pinyin half (4 equal columns as well).
  @Builder splitPunctRail() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        ForEach(['，', '。', '？', '！'], (mark: string) => {
          Stack({ alignContent: Alignment.Center }) {
            Text(mark).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT_ROW, this.rowHeight())}vp`).fontFamily('HarmonyOS Sans').fontColor(ImeTheme.label)
              .textAlign(TextAlign.Center).maxLines(1)
          }.width('100%').layoutWeight(1)
            .onClick(() => session.insertSymbol(mark))
        })
      }.width('100%').height('100%')
    }.layoutWeight(1).height('100%')
      .backgroundColor(ImeTheme.key)
      .borderRadius(ImeMetrics.RADIUS)
      .border({ width: 0.5, color: ImeTheme.stroke })
  }

  @Builder splitDigitHalf() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Row({ space: ImeMetrics.GAP }) {
        this.splitPunctRail()
        this.digitGrid()
      }.width('100%').layoutWeight(3)
      Row({ space: ImeMetrics.GAP }) {
        ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
          glyphScale: this.keyScale(), tap: () => { this.panel = '符号' } })
        ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1, modeChoice: true, currentKeyboard: this.keyboard,
          glyphScale: this.keyScale(), chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
        // Globe key (modeTap) opens the mode / form float; resize lives inside it.
        ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, modeTap: true, currentKeyboard: this.keyboard,
          glyphScale: this.keyScale(), onResizeKeyboard: () => { this.panel = '键盘大小' },
          chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
        ImeKey({ label: '0', labelSize: ImeMetrics.DIGIT, preview: true, weight: 1,
          glyphScale: this.keyScale(), tap: () => session.actorLiteral('0') })
      }.width('100%').layoutWeight(1)
    }.width('30%').height('100%')
  }

  // 小艺 photo_9 split thumb — right nine-key pinyin half. Left 3 columns:
  // 分词/ABC/DEF ... + bottom row 0-space-mic / 。 / 表情; rightmost
  // column: 退格 / 清空 / 换行 (换行 spans two rows).
  @Builder splitPinyinHalf() {
    Row({ space: ImeMetrics.GAP }) {
      Column({ space: ImeMetrics.ROW_GAP }) {
        this.t9GridSplit()
        Row({ space: ImeMetrics.GAP }) {
          ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 1,
            glyphScale: this.keyScale(), hint: '0', micSpace: false, hold: 'voice', tap: () => session.space() })
          ImeKey({ label: this.zh ? '。' : '.', labelSize: ImeMetrics.PUNCTUATION, punctuation: true, preview: true, weight: 1,
            glyphScale: this.keyScale(), tap: () => session.insertSymbol(this.zh ? '。' : '.') })
          ImeKey({ label: '表情', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
            glyphScale: this.keyScale(), tap: () => { this.panel = '表情' } })
        }.width('100%').layoutWeight(1)
      }.layoutWeight(3).height('100%')
      Column({ space: ImeMetrics.ROW_GAP }) {
        ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6', weight: 1,
          glyphScale: this.keyScale(), tap: () => session.backspace() })
        ImeKey({ label: '清空', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6', weight: 1,
          glyphScale: this.keyScale(), tap: () => session.clearPreedit(this.draft) })
        ImeKey({ label: this.enter, labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 2,
          glyphScale: this.keyScale(), tap: () => session.enter() })
      }.layoutWeight(1).height('100%')
    }.width('30%').height('100%')
  }

  // 小艺 photo_9 right-hand pinyin pad: clean uniform 3x3 grid (no outer
  // half-key inset). Every 2-9 letter key routes through session.t9Key so
  // the tapped digit only joins the T9 composition and raw digits are never
  // force-committed to the editor while no candidate is selected (分词 keeps
  // its apostrophe separator). Digit hints stay a secondary gesture only
  // (swipe up / long-press, Android bindT9KeyGesture).
  @Builder t9GridSplit() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      ForEach([0, 1, 2], (row: number) => {
        Row({ space: ImeMetrics.GAP }) {
          ForEach([1, 2, 3], (n: number) => {
            ImeKey({ label: this.groups[row * 3 + n - 1], labelSize: ImeMetrics.FUNCTION,
              hint: `${row * 3 + n}`, preview: true, glyphScale: this.keyScale(), weight: 1,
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

  @Builder splitLeftHalf() {
    if (this.swapSides) {
      this.splitPinyinHalf()
    } else {
      this.splitDigitHalf()
    }
  }

  @Builder splitRightHalf() {
    if (this.swapSides) {
      this.splitDigitHalf()
    } else {
      this.splitPinyinHalf()
    }
  }

  // 小艺 photo_9 centre gap — blank middle with a centred circular swap toggle.
  private swapSize(): number {
    return Math.round(Math.max(26, Math.min(this.rowHeight() * 0.82, 60)) * 10) / 10
  }

  @Builder splitSwitch() {
    Stack({ alignContent: Alignment.Center }) {
      Stack({ alignContent: Alignment.Center }) {
        Row({ space: 2 }) {
          Polygon().width(6 * this.keyScale()).height(11 * this.keyScale())
            .points([[6 * this.keyScale(), 0], [6 * this.keyScale(), 11 * this.keyScale()], [0, 5.5 * this.keyScale()]])
            .stroke(ImeTheme.label).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE * this.keyScale()).fill(Color.Transparent)
          Rect().width(1.6 * this.keyScale()).height(13 * this.keyScale()).fill(ImeTheme.label)
          Polygon().width(6 * this.keyScale()).height(11 * this.keyScale())
            .points([[0, 0], [0, 11 * this.keyScale()], [6 * this.keyScale(), 5.5 * this.keyScale()]])
            .stroke(ImeTheme.label).strokeWidth(ImeMetrics.CAP_GLYPH_STROKE * this.keyScale()).fill(Color.Transparent)
        }.alignItems(VerticalAlign.Center)
      }.width(this.swapSize()).height(this.swapSize()).borderRadius(this.swapSize() / 2)
        .backgroundColor(ImeTheme.functionKey)
        .border({ width: 0.5, color: ImeTheme.stroke })
        .onClick(() => { this.swapSides = !this.swapSides })
        .accessibilityText('左右互换')
    }.width('40%').height('100%')
  }

  build() {
    if (this.layout === 'split') {
      // 小艺 photo_9 thumb split — 30% | 40% blank + centred swap | 30%,
      // left = punctuation + numeric pad (符号/中英/地球/0), right =
      // nine-key pinyin (分词/ABC…/0空格mic/。 /表情) + 退格/清空/换行.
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

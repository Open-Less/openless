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
  @LocalStorageProp('t9Queries') queries: string[] = []
  @LocalStorageProp('preedit') draft: string = ''
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  @LocalStorageProp('chinese') zh: boolean = true
  @LocalStorageProp('actorActive') live: boolean = false
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') distance: number = 26
  @LocalStorageProp('connected') @Watch('cancelTouches') connected: boolean = false
  private cancelTouches(): void { this.arbiter.cancel() }
  aboutToDisappear(): void { this.cancelTouches() }
  private groups: string[] = ['分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']

  // HM-R5 layout (three vertical columns):
  //  - left: the four punctuation marks （，。？！） merged into ONE unified
  //    rounded box (function-grey ground, no dividers between marks), with
  //    the 符号 key directly beneath the box, same width, left-aligned to it;
  //  - middle: the 3x3 digit grid plus the bottom row (中/英 · 键盘 · 空格 ·
  //    123); the bottom row fills the middle column edge-to-edge, so 123
  //    sits flush (one GAP) left of the tall enter cap — no trailing Blank
  //    reserving an empty cell under it any more;
  //  - right: ⌫ / 重输 / ↵ — exactly ONE 重输, and the enter key is a single
  //    tall cap spanning the third grid row + the bottom row (it occupies
  //    the cell the second 重输 used to waste).
  // Widths (HM-U2 rebalance): the old middle: right = layoutWeight 3 : 1.6
  // handed the right rail ~35% of the flexible width — at a 360vp panel
  // ≈106vp, far wider than one digit cap (≈64vp) — and squeezed both the
  // left rail and the digit grid. HM-R5 fixed them at 46vp/60vp, HM-T2 at
  // 58vp/72vp, which still left the middle 3x3 grid visibly too wide next
  // to the narrow rails. Now the rails carry more width: left 72vp
  // (punctuation box + 符号) and right 84vp (⌫ / 重输 / tall ↵), so the
  // middle column carries layoutWeight(1) and absorbs the difference:
  // W - 72 - 84 - 2×GAP = W - 164 (≈196vp at W=360, digit caps ≈63vp —
  // noticeably narrower, three columns better proportioned).
  @LocalStorageProp('actorEnabled') actorEnabled: boolean = false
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
  build() {
    Row({ space: ImeMetrics.GAP }) {
      // Left rail: unified punctuation box + 符号 directly under it.
      Column({ space: ImeMetrics.ROW_GAP }) {
        Stack({ alignContent: Alignment.Center }) {
          Column() {
            ForEach(['，', '。', '？', '！'], (mark: string) => {
              Stack({ alignContent: Alignment.Center }) {
                Text(mark).fontSize(`${ImeMetrics.DIGIT_ROW}vp`).fontColor(ImeTheme.label)
                  .textAlign(TextAlign.Center).maxLines(1)
              }.width('100%').layoutWeight(1)
                .onClick(() => session.insertSymbol(mark))
            })
          }.width('100%').height('100%')
        }.width('100%').layoutWeight(3)
          .backgroundColor(ImeTheme.functionKey)
          .borderRadius(ImeMetrics.RADIUS)
          .border({ width: 0.5, color: ImeTheme.stroke })
        ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', tap: () => { this.panel = '符号' } })
          .layoutWeight(1)
      }.width(72).height('100%')
      // Middle: digit grid (with the optional query rail) over the bottom row.
      Column({ space: ImeMetrics.ROW_GAP }) {
        Row({ space: ImeMetrics.GAP }) {
          if (this.queries.length) {
            List() {
              ForEach(this.queries, (q: string) => {
                ListItem() {
                  Text(q).height(40).fontSize('17vp').fontColor(ImeTheme.label).width('100%').textAlign(TextAlign.Center)
                    .onClick(() => session.t9Query(q))
                }
              })
            }.scrollBar(BarState.Off).width(58).height('100%')
          }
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
                  // hint; without preview the bubble never painted (the cap
                  // passed no preview, so the 按住上滑 digits showed nothing).
                  // code is the unique digit, not the Latin label: duplicate
                  // labels (repeated groups) used to overwrite each other's
                  // arbiter registration and steal each other's taps.
                  ImeKey({ label: this.groups[row * 3 + n - 1], labelSize: ImeMetrics.FUNCTION,
                    hint: `${row * 3 + n}`, preview: true,
                    arbiter: this.arbiter, code: `t9-${row * 3 + n}`,
                    tap: () => {
                      if (row === 0 && n === 1) session.insert("'")
                      else session.t9Key(`${row * 3 + n}`)
                    } })
                })
              }.width('100%').layoutWeight(1)
            })
          }.layoutWeight(1).height('100%')
        }.width('100%').layoutWeight(3)
        // Same cap scale as the 26-key bottom row: one function size, one space
        // weight. No trailing Blank: the four caps (1.1 : 1.1 : 2.8 : 1.25)
        // fill the middle column edge-to-edge, so 123's right edge lands one
        // GAP left of the right rail — flush against the tall enter cap's
        // lower half, with no empty transparent cell beside it.
        Row({ space: ImeMetrics.GAP }) {
          ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1.1, tap: () => session.toggleLanguage() })
          ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, modeTap: true, currentKeyboard: this.keyboard,
            chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
          // HM-U2: micSpace:false routes to ImeKey's drawn space trough, whose
          // face() wraps the Path in Stack(alignContent: Center) so the icon is
          // strictly centred both axes in the cap; hint:'0' enables swipe-up 0.
          ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8,
            hint: '0', micSpace: false, hold: 'voice', tap: () => session.space() })
          ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, tap: () => { this.panel = '数字' } })
        }.width('100%').layoutWeight(1)
      }.layoutWeight(1).height('100%')
      .onTouch((e: TouchEvent) => this.arbiter.touch(e, this.draft, this.swipe ? this.distance : 0, this.delay))
      // Right rail: ⌫ / 重输 / tall ↵ (row 3 + bottom row). One 重输 only.
      Column({ space: ImeMetrics.ROW_GAP }) {
        ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
          tap: () => session.backspace() })
        ImeKey({ label: '重输', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6',
          tap: () => session.clearPreedit(this.draft) })
        // HM-U2: right-rail enter cap is green (ImeTheme.accent via '#1CC58E'),
        // matching the main keyboard's green enter key.
        ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 2, enterGlyph: true,
          color: '#1CC58E', tap: () => session.enter() })
      }.width(84).height('100%')
    }.height('100%').width('100%')
  }
}

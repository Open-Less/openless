import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import type { LiveRow } from '../../imeactor/ImeLiveController'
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
  @LocalStorageProp('preedit') @Watch('resetReadings') draft: string = ''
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
  @Builder t9Grid(slot: string) {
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
              arbiter: this.arbiter, code: `t9-${row * 3 + n}`, keyId: `${slot}:t9-${row * 3 + n}`,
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

  @LocalStorageProp('computerTarget') computerTarget: string = ''
  @LocalStorageProp('computerRaw') @Watch('resetReadings') computerRaw: string = ''
  @LocalStorageProp('computerQueries') computerQueries: string[] = []
  @LocalStorageProp('computerChoiceEpoch') computerEpoch: number = -1
  @LocalStorageProp('computerChoiceRevision') computerRevision: number = -1
  @LocalStorageProp('t9Queries') queries: string[] = []
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  private readingScroller: Scroller = new Scroller()
  private railReadings(): string[] {
    if (this.computerTarget) return this.zh && this.connected && this.computerRaw ? this.computerQueries : []
    if (!this.zh || !this.draft || !this.connected) return []
    if (!this.live) return this.queries
    return this.rows.filter((row: LiveRow) => row.id.startsWith('t9:')).map((row: LiveRow) => row.text)
  }
  private bindReading(text: string): () => void {
    const target = this.computerTarget
    const epoch = this.computerEpoch
    const revision = this.computerRevision
    return (): void => {
      if (target !== this.computerTarget || target !== (imeStorage.get<string>('computerTarget') || '')) return
      if (target && (epoch !== imeStorage.get<number>('computerChoiceEpoch') ||
        revision !== imeStorage.get<number>('computerChoiceRevision'))) return
      this.chooseReading(text)
    }
  }

  private chooseReading(text: string): void {
    if (this.computerTarget) {
      if (this.railReadings().includes(text) && imeStorage.get<string>('computerRaw') === this.computerRaw) session.t9Query(text)
      return
    }
    if (!this.railReadings().includes(text) || imeStorage.get<string>('preedit') !== this.draft) return
    if (imeStorage.get<boolean>('actorActive') !== this.live) return
    if (this.live) {
      const rows = imeStorage.get<LiveRow[]>('actorRows') || []
      const row = rows.find((item: LiveRow) => item.id.startsWith('t9:') && item.text === text)
      if (row) session.selectActorCandidate(row)
    } else if ((imeStorage.get<string[]>('t9Queries') || []).includes(text)) {
      session.t9Query(text)
    }
  }

  private resetReadings(): void {
    if (this.readingScroller.currentOffset()) this.readingScroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }

  // Keep four readings aligned with the four punctuation targets, even in compact mode.
  private readingHeight(): number {
    return (this.h * 3 + ImeMetrics.ROW_GAP * 2) / 4
  }

  @Builder punctuationRail() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.railReadings().length > 0) {
        Scroll(this.readingScroller) {
          Column() {
            ForEach(this.railReadings(), (text: string) => {
              Text(text).fontSize('18vp').minFontSize('12vp').maxFontSize('18vp').maxLines(1)
                .textOverflow({ overflow: TextOverflow.Ellipsis }).fontColor(ImeTheme.label)
                .textAlign(TextAlign.Center).width('100%').height(this.readingHeight())
                .onClick(this.bindReading(text))
            }, (text: string, i: number) => `${this.computerTarget}:${this.computerEpoch}:${this.computerRevision}:${i}:${text}`)
          }.width('100%')
        }.width('100%').height('100%').align(Alignment.TopStart).scrollBar(BarState.Auto)
      } else {
        Column() {
          ForEach(['，', '。', '？', '！'], (mark: string) => {
            Stack({ alignContent: Alignment.Center }) {
              Text(mark).fontSize(`${ImeMetrics.scaled(ImeMetrics.DIGIT_ROW, this.h)}vp`).fontFamily('HarmonyOS Sans').fontColor(ImeTheme.label)
                .textAlign(TextAlign.Center).maxLines(1)
            }.width('100%').layoutWeight(1)
              .onClick(() => session.insertSymbol(mark))
          })
        }.width('100%').height('100%')
      }
    }.width('100%').layoutWeight(1).backgroundColor(ImeTheme.key).borderRadius(ImeMetrics.RADIUS).clip(true)
      .border({ width: 0.5, color: ImeTheme.stroke })
  }

  @Builder rightRail() {
    Column({ space: ImeMetrics.ROW_GAP }) {
      Column({ space: ImeMetrics.ROW_GAP }) {
        ImeKey({ label: '⌫', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6', weight: 1,
          glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.backspace() })
        ImeKey({ label: '清空', labelSize: ImeMetrics.FUNCTION, enterGlyph: false, color: '#BEC1C6', weight: 1,
          glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.clearPreedit(this.computerTarget ? this.computerRaw : this.draft) })
      }.width('100%').layoutWeight(1)
      ImeKey({ label: '↵', labelSize: ImeMetrics.ENTER, weight: 1, enterGlyph: true,
        glyphScale: ImeMetrics.scaleFor(this.h), color: '#BEC1C6', tap: () => session.enter() })
    }.width(this.layout === 'split' ? '11.3%' : '16.5%').height('100%')
  }

  @LocalStorageProp('keyboardWidth') keyboardWidth: number = 0
  private spaceWeight(): number {
    return this.keyboardWidth >= 400 ? 3.18 : 2.4
  }
  // 四行共三个间隙，底行与网格中的单行等高。
  private bottomHeight(): string {
    return `calc(25% - ${ImeMetrics.ROW_GAP * 0.75}vp)`
  }
  @Builder bottomRow() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, modeTap: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), onResizeKeyboard: () => { this.panel = '键盘大小' },
        chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
      // 九键空格上滑输入 0，长按仍为语音。
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: this.spaceWeight(),
        glyphScale: ImeMetrics.scaleFor(this.h), hint: '0', micSpace: true, spaceLayout: 't9', hold: 'voice', tap: () => session.space() })
      ImeKey({ label: '工具', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '工具' } })
      ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '数字' } })
    }.width('100%').height(this.bottomHeight())
  }

  @Builder splitBottomLeft() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: this.zh ? '中' : 'EN', language: true, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.toggleLanguage() })
      ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1, modeTap: true, currentKeyboard: this.keyboard,
        glyphScale: ImeMetrics.scaleFor(this.h), onResizeKeyboard: () => { this.panel = '键盘大小' },
        chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
      // 九键空格上滑输入 0，长按仍为语音。
      ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), hint: '0', micSpace: true, spaceLayout: 't9', hold: 'voice', tap: () => session.space() })
    }.width('100%').height(this.bottomHeight())
  }

  @Builder splitBottomRight() {
    Row({ space: ImeMetrics.GAP }) {
      ImeKey({ label: '0', labelSize: ImeMetrics.DIGIT, preview: true, weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.actorLiteral('0') })
      ImeKey({ label: '.', labelSize: ImeMetrics.DIGIT, preview: true, weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => session.actorLiteral('.') })
      ImeKey({ label: '工具', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
        glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '工具' } })
    }.width('100%').height(this.bottomHeight())
  }

  @Builder splitPad(left: boolean) {
    Column({ space: ImeMetrics.ROW_GAP }) {
      if (this.swapSides === left) {
        this.digitGrid()
        this.splitBottomRight()
      } else {
        this.t9Grid(left ? 'L' : 'R')
        this.splitBottomLeft()
      }
    }.layoutWeight(1).height('100%')
  }

  build() {
    Row({ space: ImeMetrics.GAP }) {
      Column({ space: ImeMetrics.ROW_GAP }) {
        this.punctuationRail()
        Row() {
          ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1,
            glyphScale: ImeMetrics.scaleFor(this.h), tap: () => { this.panel = '符号' } })
        }.width('100%').height(this.bottomHeight())
      }.width(this.layout === 'split' ? '11.3%' : '16.5%').height('100%')
      if (this.layout === 'split') {
        this.splitPad(true)
        Text('⇄').fontSize('20vp').fontColor(ImeTheme.label).textAlign(TextAlign.Center)
          .width(this.keyboardWidth >= 480 ? 48 : 32).aspectRatio(1).borderRadius(24)
          .backgroundColor(ImeTheme.separator).accessibilityText('互换拼音和数字键盘')
          .margin({ left: this.keyboardWidth >= 600 ? 16 : 0, right: this.keyboardWidth >= 600 ? 16 : 0 })
          .onClick(() => { this.cancelTouches(); this.swapSides = !this.swapSides })
        this.splitPad(false)
      } else {
        Column({ space: ImeMetrics.ROW_GAP }) {
          this.t9Grid('normal')
          this.bottomRow()
        }.layoutWeight(1).height('100%')
      }
      this.rightRail()
    }.height('100%').width('100%')
  }
}

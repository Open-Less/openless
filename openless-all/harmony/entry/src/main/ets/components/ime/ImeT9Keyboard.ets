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
  private actions: string[] = ['⌫', '重输', '回车']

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
  private action(row: number): void {
    if (row === 0) session.backspace()
    else if (row === 1) session.clearPreedit(this.draft)
    else session.enter()
  }
  build() {
    Row({ space: ImeMetrics.GAP }) {
      Column() {
        ForEach(['，', '。', '？', '！'], (mark: string) => {
          Text(mark).fontSize(`${ImeMetrics.DIGIT_ROW}vp`).fontColor(ImeTheme.label)
            .textAlign(TextAlign.Center).width('100%').layoutWeight(1)
            .onClick(() => session.insertSymbol(mark))
        })
      }.width(46).height('100%')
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
              // T9 groups are multi-character labels (ABC/分词): the same function
              // size Android's KeyCapView gives any non-single-character cap.
              ImeKey({ label: this.groups[row * 3 + n - 1], labelSize: ImeMetrics.FUNCTION,
                hint: `${row * 3 + n}`, hold: `${row * 3 + n}`,
                arbiter: this.arbiter, code: this.groups[row * 3 + n - 1].toLowerCase(),
                tap: () => {
                  if (row === 0 && n === 1) session.insert("'")
                  else session.t9Key(`${row * 3 + n}`)
                } })
            })
            ImeKey({ label: this.actions[row], labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6',
              tap: () => this.action(row) })
          }.width('100%').layoutWeight(1)
        })
        // Same cap scale as the 26-key bottom row: one function size, one space
        // weight, one enter weight, so the two layers cannot drift apart.
        Row({ space: ImeMetrics.GAP }) {
          ImeKey({ label: '符号', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, tap: () => { this.panel = '符号' } })
          ImeKey({ label: this.zh ? '中' : 'EN', language: true, weight: 1.1, modeChoice: true, currentKeyboard: this.keyboard,
            chooseMode: (id: string) => this.applyMode(id), tap: () => session.toggleLanguage() })
          ImeKey({ label: '键盘', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.1, modeTap: true, currentKeyboard: this.keyboard,
            chooseMode: (id: string) => this.applyMode(id), tap: () => {} })
          ImeKey({ label: this.holding ? '松开发送' : '空格', labelSize: ImeMetrics.SPACE, weight: 2.8,
            micSpace: false, hold: 'voice', tap: () => session.space() })
          ImeKey({ label: '123', labelSize: ImeMetrics.FUNCTION, color: '#BEC1C6', weight: 1.25, tap: () => { this.panel = '数字' } })
          ImeKey({ label: this.enter, labelSize: ImeMetrics.ENTER, weight: 1.6,
            color: ['换行', '回车', 'return', 'enter', '↵'].includes(this.enter.toLowerCase()) ? '#BEC1C6' : '#1CC58E',
            tap: () => session.enter() })
        }.width('100%').layoutWeight(1)
      }.layoutWeight(1)
      .onTouch((e: TouchEvent) => this.arbiter.touch(e, this.draft, this.swipe ? this.distance : 0, this.delay))
    }.height('100%').width('100%')
  }
}

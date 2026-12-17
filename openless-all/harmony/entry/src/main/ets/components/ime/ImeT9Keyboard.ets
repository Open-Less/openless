import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeKey } from './ImeKey'

@Component
export struct ImeT9Keyboard {
  @Link panel: string
  @Prop h: number = 44
  @LocalStorageProp('t9Queries') queries: string[] = []
  @LocalStorageProp('preedit') draft: string = ''
  @LocalStorageProp('holdDelay') delay: number = 350
  @LocalStorageProp('enterLabel') enter: string = '换行'
  @LocalStorageProp('voiceHolding') holding: boolean = false
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') distance: number = 26
  @LocalStorageProp('connected') @Watch('cancelTouches') connected: boolean = false
  private cancelTouches(): void { this.arbiter.cancel() }
  aboutToDisappear(): void { this.cancelTouches() }
  private groups: string[] = ['分词', 'ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ']
  private actions: string[] = ['⌫', '重输', '回车']

  private action(row: number): void {
    if (row === 0) session.backspace()
    else if (row === 1) session.clearPreedit(this.draft)
    else session.enter()
  }
  build() {
    Row({ space: 4 }) {
      Column() {
        ForEach(['，', '。', '？', '！'], (mark: string) => {
          Text(mark).fontSize('18vp').fontColor(ImeTheme.label).textAlign(TextAlign.Center).width('100%').layoutWeight(1)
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
      Column({ space: 6 }) {
        ForEach([0, 1, 2], (row: number) => {
          Row({ space: 4 }) {
            ForEach([1, 2, 3], (n: number) => {
              ImeKey({ label: this.groups[row * 3 + n - 1], hint: `${row * 3 + n}`, hold: `${row * 3 + n}`,
                arbiter: this.arbiter, code: this.groups[row * 3 + n - 1].toLowerCase(),
                tap: () => {
                  if (row === 0 && n === 1) session.insert("'")
                  else session.t9Key(`${row * 3 + n}`)
                } })
            })
            ImeKey({ label: this.actions[row], color: '#BEC1C6', tap: () => this.action(row) })
          }.width('100%').height(this.h)
        })
        Row({ space: 4 }) {
          ImeKey({ label: '符号', color: '#BEC1C6', tap: () => { this.panel = '符号' } })
          ImeKey({ label: this.holding ? '松开发送' : '空格', hold: 'voice', tap: () => session.space() })
          ImeKey({ label: '中', language: true, color: '#BEC1C6', tap: () => session.toggleLanguage() })
          ImeKey({ label: this.enter, color: '#BEC1C6', tap: () => session.enter() })
        }.width('100%').height(this.h)
      }.layoutWeight(1)
      .onTouch((e: TouchEvent) => this.arbiter.touch(e, this.draft, this.swipe ? this.distance : 0, this.delay))
    }.height(this.h * 4 + 18).width('100%')
  }
}

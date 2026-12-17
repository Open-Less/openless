import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeTouchArbiter } from './ImeTouchArbiter'
import { ImeKey, ImeBottomRow } from './ImeKey'

@Component
export struct ImeQwertyKeyboard {
  @Link panel: string
  @Prop h: number = 44
  @Prop digits: boolean = true
  @LocalStorageProp('chinese') @Watch('resetCase') zh: boolean = true
  @LocalStorageProp('preedit') draft: string = ''
  private arbiter: ImeTouchArbiter = new ImeTouchArbiter()
  @LocalStorageProp('swipeSymbols') swipe: boolean = true
  @LocalStorageProp('swipeDistance') distance: number = 26
  aboutToDisappear(): void { this.arbiter.cancel() }
  @State shift: number = 0
  @LocalStorageProp('connected') @Watch('resetCase') connected: boolean = false

  private resetCase(): void { this.shift = 0 }
  private changeCase(): void {
    if (this.zh && this.draft) { session.insert("'"); return }
    // Pinyin toggles literal capitals; English cycles lower → once → locked.
    this.shift = this.zh ? (this.shift === 2 ? 0 : 2) : (this.shift + 1) % 3
  }
  private typeLetter(key: string): void {
    if (this.shift) session.actorLiteral(key.toUpperCase())
    else session.insert(key)
    if (this.shift === 1) this.resetCase()
  }
  @Builder letters(keys: string, tips: string) {
    ForEach(keys.split(''), (key: string, i: number) => {
      ImeKey({ label: this.zh || this.shift ? key.toUpperCase() : key, hint: this.zh && this.digits && tips === '1234567890' ? '' : tips[i], preview: true,
        edge: keys === 'qwertyuiop' ? (i === 0 ? 1 : i === 9 ? -1 : 0) : 0, labelSize: 21,
        arbiter: this.arbiter, code: key, tap: () => this.typeLetter(key) })
    })
  }
  build() {
    Column({ space: 6 }) {
      if (this.digits) {
        Row({ space: 4 }) {
          ForEach('1234567890'.split(''), (d: string) => {
            ImeKey({ label: d, preview: true, edge: d === '1' ? 1 : d === '0' ? -1 : 0, labelSize: 16, tap: () => session.actorLiteral(d) })
          })
        }.height(28).width('100%')
      }
      Row({ space: 4 }) { this.letters('qwertyuiop', '1234567890') }.width('100%').height(this.h)
      Row({ space: 4 }) { this.letters('asdfghjkl', '~@#!%&*()') }.width('90%').height(this.h)
      Row({ space: 4 }) {
        ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.5,
          shiftState: this.zh && this.draft ? -1 : this.shift, color: '#BEC1C6', tap: () => this.changeCase() })
        this.letters('zxcvbnm', "'/-_:;?")
        ImeKey({ label: '⌫', weight: 1.5, color: '#BEC1C6', tap: () => session.backspace() })
      }.height(this.h).width('100%')
      ImeBottomRow({ panel: $panel, h: this.h })
    }.width('100%')
    .onTouch((e: TouchEvent) => this.arbiter.touch(e, this.zh && !this.shift ? this.draft : '', this.swipe ? this.distance : 0))
  }
}

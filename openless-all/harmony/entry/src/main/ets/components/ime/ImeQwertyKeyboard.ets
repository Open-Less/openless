import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeKey, ImeBottomRow } from './ImeKey'

@Component
export struct ImeQwertyKeyboard {
  @Link panel: string
  @Prop h: number = 44
  @Prop digits: boolean = true
  @LocalStorageProp('chinese') @Watch('resetCase') zh: boolean = true
  @LocalStorageProp('preedit') draft: string = ''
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
      ImeKey({ label: this.zh || this.shift ? key.toUpperCase() : key, hint: tips[i], labelSize: 21,
        tap: () => this.typeLetter(key) })
    })
  }
  build() {
    Column({ space: 6 }) {
      if (this.digits) {
        Row({ space: 4 }) {
          ForEach('1234567890'.split(''), (d: string) => {
            ImeKey({ label: d, labelSize: 16, tap: () => session.actorLiteral(d) })
          })
        }.height(28).width('100%')
      }
      Row({ space: 4 }) { this.letters('qwertyuiop', '1234567890') }.width('100%').height(this.h)
      Row({ space: 4 }) { this.letters('asdfghjkl', '~@#!%&*()') }.width('90%').height(this.h)
      Row({ space: 4 }) {
        ImeKey({ label: this.zh && this.draft ? '分词' : this.shift === 2 ? '⇪' : '⇧', weight: 1.5,
          color: this.shift ? '#95C9FF' : '#CFD5DE', tap: () => this.changeCase() })
        this.letters('zxcvbnm', "'/-_:;?")
        ImeKey({ label: '⌫', weight: 1.5, color: '#CFD5DE', tap: () => session.backspace() })
      }.height(this.h).width('100%')
      ImeBottomRow({ panel: $panel, h: this.h })
    }.width('100%')
  }
}

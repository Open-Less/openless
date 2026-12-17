import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeKey } from './ImeKey'

@Component
export struct ImeSymbolKeyboard {
  @Link panel: string
  @Prop h: number = 44
  private rows(): string[] {
    if (this.panel === '数字') return ['+123⌫', '-456%', '×789÷']
    if (this.panel === '表情') return ['😀 😄 😂 😊 😍 😘 😎 😭', '👍 👏 🤝 🙏 💪 🎉 ✨ 🔥', '❤️ 💚 🌹 ☀️ ☕ 🎂 🥳 ⌫']
    return ['，。？！：；、…', '（）《》“”～⌫', '@#￥%&*_-']
  }
  build() {
    Column({ space: 6 }) {
      ForEach(this.rows(), (row: string) => {
        Row({ space: 4 }) {
          ForEach(row.split(this.panel === '表情' ? ' ' : ''), (key: string, i: number) => {
            ImeKey({ label: key, preview: key !== '⌫', edge: i === 0 ? 1 : i === 7 ? -1 : 0, tap: () => {
              if (key === '⌫') session.backspace()
              else session.actorLiteral(key)
            } })
          })
        }.width('100%').height(this.h)
      })
      Row({ space: 4 }) {
        ImeKey({ label: '返回', tap: () => { this.panel = '' } })
        ImeKey({ label: this.panel === '数字' ? '符' : '123', tap: () => { this.panel = this.panel === '数字' ? '符号' : '数字' } })
        if (this.panel === '数字') {
          ImeKey({ label: '0', preview: true, tap: () => session.actorLiteral('0') })
          ImeKey({ label: '.', preview: true, tap: () => session.insertDecimal() })
        } else {
          ImeKey({ label: '空格', weight: 2, tap: () => session.space() })
        }
        ImeKey({ label: '换行', tap: () => session.enter() })
      }.height(this.h).width('100%')
    }
  }
}

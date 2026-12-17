import { util } from '@kit.ArkTS'
import { inputSession as session } from '../../inputmethod/InputSession'
import { ImeKey } from './ImeKey'

const MARKS = '一丨丿丶乙＊'
const CODES = 'hspnz*'

@Component
export struct ImeStrokeKeyboard {
  @Link panel: string
  @Prop h: number = 44
  @State code: string = ''
  @State words: string[] = []
  @State status: string = '正在加载笔画…'
  private table: string[] = []
  private rows: string[][] = [['一', '丨', '丿', '删除'], ['丶', '乙', '＊', '重输'], ['123', '，', '。', '语音']]

  aboutToAppear(): void { this.load() }
  private async load(): Promise<void> {
    const context = this.getUIContext().getHostContext()
    if (!context) { this.status = '笔画码表不可用'; return }
    try {
      const bytes = await context.resourceManager.getRawFileContent('stroke/han.tsv')
      this.table = util.TextDecoder.create('utf-8').decodeToString(bytes).split('\n')
      this.lookup(this.code)
    } catch (_) { this.status = '笔画码表不可用' }
  }

  private lookup(code: string): void {
    this.code = code.slice(0, 48)
    this.words = []
    if (!this.table.length) return
    this.status = this.code ? '无匹配字' : '依次输入笔画，＊代替任意一笔'
    if (!this.code) return
    const pattern = new RegExp('^' + this.code.replace(/\*/g, '[hspnz]'))
    const exact: string[] = []
    const prefix: string[] = []
    for (const row of this.table) {
      if (!pattern.test(row)) continue
      const tab = row.indexOf('\t')
      if (tab < 0) continue
      const list = tab === this.code.length ? exact : prefix
      if (list.length >= 48) continue
      const word = row.slice(tab + 1).trim()
      if (word && !list.includes(word)) list.push(word)
    }
    this.words = exact.concat(prefix.filter((word: string) => !exact.includes(word))).slice(0, 48)
  }

  private choose(word: string): void {
    if (!word) return
    session.actorLiteral(word)
    this.lookup('')
  }
  private press(key: string): void {
    const index = MARKS.indexOf(key)
    if (index >= 0) this.lookup(this.code + CODES.charAt(index))
    else if (key === '重输') this.lookup('')
    else if (key === '删除') {
      if (this.code) this.lookup(this.code.slice(0, -1))
      else session.backspace()
    } else if (key === '123') this.panel = '数字'
    else if (key === '语音') this.panel = key
    else this.choose(key)
  }
  build() {
    Column({ space: 6 }) {
      Row() {
        if (this.code) {
          Text(this.code.split('').map((c: string) => MARKS.charAt(CODES.indexOf(c))).join(''))
            .fontSize('14vp').maxLines(1).constraintSize({ maxWidth: '30%' })
        }
        Scroll() {
          Row() {
            if (!this.words.length) { Text(this.status).fontSize('13vp') }
            ForEach(this.words, (word: string) => {
              Text(word).fontSize('20vp').padding({ left: 10, right: 10 }).height(30).onClick(() => this.choose(word))
            })
          }
        }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1).align(Alignment.Start)
      }.height(30).width('100%')
      ForEach(this.rows, (row: string[]) => {
        Row({ space: 4 }) {
          ForEach(row, (key: string) => {
            ImeKey({ label: key, labelSize: key.length > 1 ? 15 : 20,
              color: key === '＊' || key.length === 1 ? '#FCFDFD' : '#BEC1C6', tap: () => this.press(key) })
          })
        }.width('100%').layoutWeight(1)
      })
      Row({ space: 4 }) {
        ImeKey({ label: '符', color: '#BEC1C6', tap: () => { this.panel = '符号' } })
        ImeKey({ label: '空格', weight: 2, hold: 'voice', tap: () => { if (this.code) this.choose(this.words[0]); else session.space() } })
        ImeKey({ label: '中', language: true, tap: () => session.toggleLanguage() })
        ImeKey({ label: '回车', labelSize: 15, color: '#BEC1C6', tap: () => session.enter() })
      }.width('100%').layoutWeight(1)
    }.width('100%').height(this.h * 4 + 18)
  }
}

import { ImeTheme } from '../../inputmethod/ImeTheme'
import { inputSession as session } from '../../inputmethod/InputSession'

// Keep the recognition surface mounted beneath this grid. Neither source is a pinyin draft.
@Component
export struct ImeChoiceGrid {
  @Link expanded: boolean
  @Prop words: string[] = []
  @Prop selected: number = 0
  @Prop revision: number = 0
  @Prop epoch: number = 0
  @Prop more: boolean = false
  computer: boolean = false
  pickInk: (word: string, index: number) => void = () => {}
  private mounted: boolean = false
  aboutToAppear(): void { this.mounted = true }
  aboutToDisappear(): void { this.mounted = false }

  private choice(epoch: number, revision: number, index: number, word: string): () => void {
    return (): void => {
      if (!this.mounted || !this.expanded || this.epoch !== epoch || this.revision !== revision ||
        this.words[index] !== word) return
      this.expanded = false
      if (this.computer) session.computerChoiceAction(epoch, revision, index, word)()
      else this.pickInk(word, index)
    }
  }

  build() {
    Row() {
      Scroll() {
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(this.words, (word: string, index: number) => {
            Text(word).fontSize('19vp').fontColor(index === this.selected ? ImeTheme.candidatePrimary : ImeTheme.label)
              .textAlign(TextAlign.Center).constraintSize({ minWidth: 56, minHeight: 46, maxWidth: '100%' })
              .padding({ left: 12, right: 12, top: 6, bottom: 6 }).flexGrow(1)
              .border({ width: { right: 0.5, bottom: 0.5 }, color: ImeTheme.separator })
              .accessibilityText((this.computer ? '电脑输入候选 ' : '手写候选 ') + word)
              .onClick(this.choice(this.epoch, this.revision, index, word))
          }, (word: string, index: number) => `${this.epoch}:${this.revision}:${this.selected}:${index}:${word}`)
          if (this.computer && this.more) {
            Text('加载更多').fontSize('16vp').fontColor(ImeTheme.accent).textAlign(TextAlign.Center)
              .width('100%').height(46)
              .onClick(session.computerMoreAction(this.epoch, this.revision, this.words.length))
          }
        }.width('100%')
      }.layoutWeight(1).height('100%').align(Alignment.TopStart).backgroundColor(ImeTheme.key)
      Text('返回').fontSize('17vp').fontColor(ImeTheme.label).textAlign(TextAlign.Center)
        .width(56).height('100%').backgroundColor(ImeTheme.functionKey).accessibilityText('收起候选')
        .onClick(() => { this.expanded = false })
    }.width('100%').height('100%').backgroundColor(ImeTheme.keyboard).hitTestBehavior(HitTestMode.Default)
  }
}

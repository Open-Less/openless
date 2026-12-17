import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { symbolOf } from '../Icons'
import type { LiveRow } from '../../imeactor/ImeLiveController'

@Component
struct Candidates {
  @Link panel: string
  expanded: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidateSize') candidateSize: number = 1
  @LocalStorageProp('candidates') words: string[] = []
  private labels(): string[] {
    return this.live ? this.rows.map((r: LiveRow) => session.actorCandidateLabel(r)) : this.words
  }
  private choose(i: number, text: string): void {
    if (this.live) {
      const row = imeStorage.get<LiveRow[]>('actorRows')?.[i]
      if (row && session.actorCandidateLabel(row) === text) session.selectActorCandidate(row)
    } else session.selectCandidate(i, text)
    this.panel = ''
  }
  @Builder items() {
    ForEach(this.labels(), (text: string, i: number) => {
      Text(text).height(36).padding({ left: 11, right: 11 }).fontSize(`${[17, 19, 23][this.candidateSize] || 19}vp`).maxLines(1)
        .fontColor(i === 0 ? ImeTheme.accent : ImeTheme.label).onClick(() => this.choose(i, text))
    }, (text: string, i: number) => `${i}:${text}`)
  }
  build() {
    Scroll() {
      if (this.expanded) {
        Flex({ wrap: FlexWrap.Wrap }) { this.items() }.width('100%')
      } else {
        Row() { this.items() }
      }
    }.scrollable(this.expanded ? ScrollDirection.Vertical : ScrollDirection.Horizontal)
    .align(Alignment.TopStart).scrollBar(BarState.Off).width('100%').height('100%')
    .onReachEnd(() => { if (!this.live) session.loadMoreCandidates() })
  }
}

@Component
export struct ImeExpandedCandidates {
  @Link panel: string
  build() { Candidates({ panel: $panel, expanded: true }) }
}

@Component
export struct ImeHeaderBar {
  @Link panel: string
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidates') words: string[] = []
  @Builder brand() {
    Image($r('app.media.openless_icon')).width(28).height(28).borderRadius(7).objectFit(ImageFit.Contain)
  }
  private actions: string[] = ['工具', '键盘', '剪贴板', '收起']
  private icons: string[] = ['close', 'keyboard', 'copy', 'chevron_down']
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
  }
  build() {
    // The native panel clips negative coordinates. Float into its transparent top gutter.
    Stack({ alignContent: Alignment.BottomStart }) {
      if (this.draft && (!this.panel || this.panel === '候选')) {
        Text(this.draft).fontColor(ImeTheme.label).fontSize('14vp').height(19).constraintSize({ maxWidth: '96%' })
          .padding({ left: 9, right: 9 }).backgroundColor(ImeTheme.keyboard).borderRadius(6)
          .position({ x: 0, y: 0 }).zIndex(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          .onClick(() => session.commitRawPreedit(this.draft))
        Row() {
          Stack() { this.brand() }.width(36).height(36).accessibilityText('OpenLess 工具')
            .onClick(() => { this.panel = '工具' })
          Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(36).textAlign(TextAlign.Center)
            .onClick(() => { this.panel = this.panel ? '' : '候选' })
        }.height(38).width('100%')
      } else {
        Row() {
          if (!this.panel && (this.live ? this.rows.length : this.words.length) > 0) {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          }
          ForEach(this.actions, (name: string, i: number) => {
            Stack() {
              if (i === 0 && !this.panel) {
                this.brand()
              } else {
                SymbolGlyph(symbolOf(this.icons[i])).fontSize('20vp')
                  .fontColor([this.panel === name ? ImeTheme.accent : ImeTheme.label])
              }
            }.width(36).height(32).borderRadius(8).backgroundColor(ImeTheme.key)
              .accessibilityText(i === 0 ? (this.panel ? '关闭' : 'OpenLess 工具') : name).onClick(() => {
                if (name === '收起') session.hide()
                else if (i === 0 && this.panel) this.panel = ''
                else this.panel = this.panel === name ? '' : name
              })
          })
        }.height(38).width('100%').justifyContent(FlexAlign.SpaceBetween).padding({ left: 4, right: 4 })
      }
    }.height(54).width('100%')
  }
}

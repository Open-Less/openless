import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { symbolOf } from '../Icons'
import type { LiveRow } from '../../imeactor/ImeLiveController'

@Component
struct Candidates {
  @Link panel: string
  expanded: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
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
      Text(text).height(36).padding({ left: 11, right: 11 }).fontSize('19vp').maxLines(1)
        .fontColor(i === 0 ? '#1CC58E' : '#E6000000').onClick(() => this.choose(i, text))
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
  private actions: string[] = ['工具', '键盘', '剪贴板', '收起']
  private icons: string[] = ['square_grid_2x2', 'keyboard', 'copy', 'chevron_down']
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
  }
  build() {
    // The native panel clips negative coordinates. Float into its transparent top gutter.
    Stack({ alignContent: Alignment.BottomStart }) {
      if (this.draft && (!this.panel || this.panel === '候选')) {
        Text(this.draft).fontColor('#E6000000').fontSize('14vp').height(19).constraintSize({ maxWidth: '96%' })
          .padding({ left: 9, right: 9 }).backgroundColor('#DADCE0').borderRadius(6)
          .position({ x: 0, y: 0 }).zIndex(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          .onClick(() => session.commitRawPreedit(this.draft))
        Row() {
          Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(36).textAlign(TextAlign.Center)
            .onClick(() => { this.panel = this.panel ? '' : '候选' })
        }.height(38).width('100%')
      } else {
        Row() {
          ForEach(this.actions, (name: string, i: number) => {
            Stack() {
              SymbolGlyph(symbolOf(i === 0 && this.panel ? 'close' : this.icons[i])).fontSize('20vp')
                .fontColor([this.panel === name ? '#1CC58E' : '#E6000000'])
            }.width(36).height(32).borderRadius(8).backgroundColor('#FCFDFD')
              .accessibilityText(i === 0 && this.panel ? '关闭' : name).onClick(() => {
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

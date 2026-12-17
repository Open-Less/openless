import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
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
        .fontColor(i === 0 ? '#1565BC' : '#161A20').onClick(() => this.choose(i, text))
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
  private actions: string[] = ['键盘', '表情', '剪贴板', '润色', '翻译', '收起']
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
  }
  build() {
    Column() {
      if (this.draft && (!this.panel || this.panel === '候选')) {
        Text(this.draft).fontColor('#000000').fontSize('14vp').height(18).width('100%').padding({ left: 10 })
          .maxLines(1).onClick(() => session.commitRawPreedit(this.draft))
        Row() {
          Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(36).textAlign(TextAlign.Center)
            .onClick(() => { this.panel = this.panel ? '' : '候选' })
        }.height(36).width('100%')
      } else {
        Row() {
          Stack() {
            if (this.panel) { Text('×').fontSize(26) }
            else { Image($r('app.media.openless_icon')).width(30).height(30).borderRadius(8) }
          }.layoutWeight(1).height(54).accessibilityText(this.panel ? '关闭' : 'OpenLess')
          .onClick(() => { this.panel = this.panel ? '' : '工具' })
          ForEach(this.actions, (name: string) => {
            Text(name === '收起' ? '⌄' : name).layoutWeight(1).height(54).textAlign(TextAlign.Center)
              .fontSize(name === '收起' ? '23vp' : '14vp').fontColor(this.panel === name ? '#13845F' : '#232934')
              .accessibilityText(name).onClick(() => {
                if (name === '收起') session.hide()
                else this.panel = this.panel === name ? '' : name
              })
          })
        }.height(54).width('100%')
      }
    }.height(54).width('100%')
  }
}

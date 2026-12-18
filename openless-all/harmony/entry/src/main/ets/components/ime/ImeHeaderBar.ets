import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import type { LiveRow } from '../../imeactor/ImeLiveController'

@Component
struct Candidates {
  @Link panel: string
  expanded: boolean = false
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidateSize') candidateSize: number = 1
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @State private trackWidth: number = 0
  // Touch-up selection: a plain tap picks the candidate. The parent header
  // PanGesture (distance 40) owns real swipes; small movement on release is a
  // tap, not a swipe, so candidates stay clickable inside the Scroll.
  private downId: number = -1
  private downX: number = 0
  private downY: number = 0
  private downAt: number = 0
  private chosenAt: number = 0
  private labels(): string[] {
    if (this.live) return this.rows.map((r: LiveRow) => session.actorCandidateLabel(r))
    if (!this.chinese && this.english.length > 0) return this.english
    return this.words
  }
  private choose(i: number, text: string): void {
    if (this.live) {
      const row = imeStorage.get<LiveRow[]>('actorRows')?.[i]
      if (row && session.actorCandidateLabel(row) === text) session.selectActorCandidate(row)
    } else if (!this.chinese && this.english.includes(text)) {
      session.englishCandidate(i, text)
    } else session.selectCandidate(i, text)
    this.panel = ''
  }
  private touch(e: TouchEvent, i: number, text: string): void {
    if (e.type === TouchType.Down) {
      const p = e.changedTouches[0]
      if (!p) return
      this.downId = p.id
      this.downX = p.x
      this.downY = p.y
      this.downAt = Date.now()
    } else if (e.type === TouchType.Up) {
      const p = e.changedTouches[0]
      if (!p || p.id !== this.downId) return
      const moved = Math.abs(p.x - this.downX) + Math.abs(p.y - this.downY)
      this.downId = -1
      if (moved > 24) return
      const now = Date.now()
      if (now - this.chosenAt < 350) return
      this.chosenAt = now
      this.choose(i, text)
    } else if (e.type === TouchType.Cancel) {
      this.downId = -1
    }
  }
  private fontVp(): number {
    return [16, 18.5, 22][this.candidateSize] || 18.5
  }
  // Full-width CJK counts as one advance, Latin as ~0.55. Mirrors the Android text
  // measurement used to decide that a label can no longer fit a single cell.
  private natural(text: string): number {
    let units = 0
    for (let i = 0; i < text.length; i++) units += text.charCodeAt(i) >= 0x2E80 ? 1 : 0.55
    return units * this.fontVp() + 20
  }
  private cell(): number {
    return this.trackWidth > 0 ? Math.max(48, this.trackWidth / 4) : 72
  }
  private wide(text: string): boolean {
    return this.trackWidth > 0 && this.natural(text) > this.cell() - 4
  }
  @Builder chip(text: string, i: number) {
    Text(text).fontSize(`${this.fontVp()}vp`).fontColor(i === 0 ? ImeTheme.accent : ImeTheme.label)
      .textAlign(TextAlign.Center)
      .onClick(() => this.choose(i, text))
      .onTouch((e: TouchEvent) => this.touch(e, i, text))
      .height(34).constraintSize({ minWidth: 42 }).padding({ left: 12, right: 12 })
      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor($r('app.color.ime_candidate_chip')).borderRadius(10)
  }
  @Builder items() {
    ForEach(this.labels(), (text: string, i: number) => {
      if (this.expanded) {
        if (this.wide(text)) {
          // A long sentence owns its whole row: no ellipsis, wraps onto as many lines as needed.
          Text(text).fontSize(`${this.fontVp()}vp`).fontColor(i === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(i, text))
            .onTouch((e: TouchEvent) => this.touch(e, i, text))
            .width('100%').constraintSize({ minHeight: 46 })
            .padding({ left: 5, right: 5, top: 6, bottom: 6 })
        } else {
          Text(text).fontSize(`${this.fontVp()}vp`).fontColor(i === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(i, text))
            .onTouch((e: TouchEvent) => this.touch(e, i, text))
            .width(this.cell()).height(46).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      } else {
        this.chip(text, i)
      }
    }, (text: string, i: number) => `${i}:${text}`)
  }
  build() {
    Scroll() {
      if (this.expanded) {
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) { this.items() }.width('100%')
      } else {
        Row({ space: 2 }) { this.items() }.height('100%')
      }
    }.scrollable(this.expanded ? ScrollDirection.Vertical : ScrollDirection.Horizontal)
    .align(Alignment.TopStart).scrollBar(BarState.Off).width('100%').height('100%')
    .onAreaChange((_previous: Area, current: Area) => { this.trackWidth = Number(current.width) })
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
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  // Android ImeKeyboardHeader.onModeStep: left/right swipe steps the input mode,
  // a downward drag dismisses the keyboard.
  onStep: (direction: number) => void = (direction: number) => {}
  @Builder brand() {
    Image($r('app.media.openless_icon')).width(26).height(26).borderRadius(6).objectFit(ImageFit.Contain)
  }
  // The four pinned slots come from InputSession (Android ImeToolbarConfig):
  // the user edits them in 定制工具栏 instead of them being hardcoded here.
  @LocalStorageProp('toolbarActions') slots: string[] = []
  private slotAt(index: number): string {
    const id = this.slots[index]
    return id ? id : ''
  }
  private runSlot(id: string): void {
    const spec = imeTool(id)
    if (spec.action === 'language') { session.toggleLanguage(); return }
    if (spec.action === 'settings') { session.settings(); return }
    if (spec.panel) this.panel = this.panel === spec.panel ? '' : spec.panel
  }
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
  }
  private hasCandidates(): boolean {
    if (this.live) return this.rows.length > 0
    if (!this.chinese && this.english.length > 0) return true
    return this.words.length > 0
  }
  build() {
    // The native panel clips negative coordinates. Float into its transparent top gutter.
    Stack({ alignContent: Alignment.BottomStart }) {
      if (this.draft && (!this.panel || this.panel === '候选')) {
        Text(this.draft).fontColor(ImeTheme.label).fontSize('13vp').height(18).constraintSize({ maxWidth: '96%' })
          .padding({ left: 9, right: 9 }).backgroundColor(ImeTheme.key).borderRadius(8)
          .position({ x: 0, y: 0 }).zIndex(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
          .onClick(() => session.commitRawPreedit(this.draft))
        Row() {
          Stack() { this.brand() }.width(32).height(32).borderRadius(9).backgroundColor(ImeTheme.key)
            .accessibilityText('OpenLess 工具').onClick(() => { this.panel = '工具' })
          Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(36).textAlign(TextAlign.Center)
            .onClick(() => { this.panel = this.panel ? '' : '候选' })
        }.height(36).width('100%')
      } else {
        Row() {
          if (!this.panel && this.hasCandidates()) {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          }
          Stack() { this.brand() }.width(30).height(30).borderRadius(9).backgroundColor(ImeTheme.key)
            .accessibilityText('OpenLess 工具').onClick(() => { this.panel = this.panel === '工具' ? '' : '工具' })
          ForEach([0, 1, 2, 3], (index: number) => {
            Stack() {
              if (this.slotAt(index)) {
                ImeToolIcon({ glyph: this.slotAt(index), iconSize: ImeMetrics.TOOLBAR_ICON,
                  accent: this.panel === imeTool(this.slotAt(index)).panel })
              }
            }.width(30).height(30).borderRadius(15).backgroundColor(ImeTheme.key)
              .accessibilityText(this.slotAt(index) ? imeToolLabel(this.slotAt(index)) : '空工具栏位')
              .onClick(() => { if (this.slotAt(index)) this.runSlot(this.slotAt(index)) })
          }, (index: number) => `pinned${index}`)
          Stack() {
            Text('⌄').fontSize(20).fontColor(ImeTheme.label)
          }.width(30).height(30).borderRadius(15).backgroundColor(ImeTheme.key)
            .accessibilityText('收起键盘').onClick(() => session.hide())
        }.height(38).width('100%').justifyContent(FlexAlign.SpaceBetween).padding({ left: 4, right: 4 })
      }
      // Invisible full-height swipe strip above the header row: owns the
      // header PanGesture so candidate taps/scrolls underneath are never
      // intercepted by gesture arbitration.
      Row().width('100%').height(54).hitTestBehavior(HitTestMode.Transparent)
        .gesture(PanGesture({ direction: PanDirection.All, distance: 40 })
          .onActionEnd((event: GestureEvent) => {
            const dx = event.offsetX
            const dy = event.offsetY
            if (dy > 100 && dy > Math.abs(dx) * 1.2) session.hide()
            else if (Math.abs(dx) > 80 && Math.abs(dx) > Math.abs(dy) * 1.4) this.onStep(dx < 0 ? 1 : -1)
          }))
    }.height(54).width('100%')
  }
}

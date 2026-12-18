import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables'
import type { LiveRow } from '../../imeactor/ImeLiveController'

interface CandidateItem {
  text: string
  index: number
}

@Component
struct Candidates {
  @Link panel: string
  expanded: boolean = false
  scroller?: Scroller
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidateSize') candidateSize: number = 1
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('expandedFilterPrefix') lockedPrefix: string = ''
  @LocalStorageProp('expandedFilterCandidates') lockedRows: string[] = []
  @LocalStorageProp('expandedSingleOnly') singleOnly: boolean = false
  @State private trackWidth: number = 0
  // Touch-up selection: a plain tap picks the candidate. The parent header
  // PanGesture (distance 40) owns real swipes; small movement on release is a
  // tap, not a swipe, so candidates stay clickable inside the Scroll.
  private downId: number = -1
  private downX: number = 0
  private downY: number = 0
  private downAt: number = 0
  private chosenAt: number = 0
  private baseLabels(): string[] {
    if (this.live) return this.rows.map((r: LiveRow) => session.actorCandidateLabel(r))
    if (!this.chinese && this.english.length > 0) return this.english
    return this.words
  }
  private isHanText(text: string): boolean {
    return text.length > 0 && Array.from(text).every((ch: string) => {
      const code = ch.charCodeAt(0)
      return code >= 0x3400 && code <= 0x9FFF
    })
  }
  // Expanded filtering mirrors Android: a locked syllable boundary keeps only
  // the candidates that segment can produce (live rows are intersected with
  // the actor's exact-spelling probe; the legacy path keeps Han labels whose
  // length fits the locked segments), and 单字 keeps single characters only.
  private visibleLabels(): CandidateItem[] {
    const all = this.baseLabels()
    const out: CandidateItem[] = []
    for (let i = 0; i < all.length; i++) {
      const text = all[i]
      if (this.expanded && this.lockedPrefix) {
        if (this.live && this.lockedRows.length > 0) {
          if (!this.lockedRows.includes(text)) continue
        } else if (!this.live) {
          if (!this.isHanText(text)) continue
          if (this.lockedPrefix.includes("'")) {
            const segments = this.lockedPrefix.split("'").filter((s: string) => s.length > 0).length
            if (Array.from(text).length > segments) continue
          } else if (Array.from(text).length > 1) continue
        }
      }
      if (this.expanded && this.singleOnly && this.isHanText(text) && Array.from(text).length > 1) continue
      out.push({ text: text, index: i })
    }
    return out
  }
  private choose(i: number, text: string): void {
    // Debounce at the single entry point: every chip binds both onTouch(Up)
    // and onClick to choose(), and the touch path alone cannot guard clicks.
    const now = Date.now()
    if (now - this.chosenAt < 350) return
    this.chosenAt = now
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
    ForEach(this.visibleLabels(), (item: CandidateItem) => {
      if (this.expanded) {
        if (this.wide(item.text)) {
          // A long sentence owns its whole row: no ellipsis, wraps onto as many lines as needed.
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width('100%').constraintSize({ minHeight: 46 })
            .padding({ left: 5, right: 5, top: 6, bottom: 6 })
        } else {
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width(this.cell()).height(46).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      } else {
        this.chip(item.text, item.index)
      }
    }, (item: CandidateItem) => `${item.index}:${item.text}`)
  }
  build() {
    Scroll(this.scroller) {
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
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('expandedFilterPrefix') locked: string = ''
  @LocalStorageProp('expandedSingleOnly') singleOnly: boolean = false
  @LocalStorageProp('chinese') chinese: boolean = true
  private scroller: Scroller = new Scroller()
  private compositionChanged(): void {
    // A new spelling invalidates any locked boundary from the previous one
    // (Android ImeExpandedCandidates.bind resets on source change).
    if (this.locked) session.expandedFilter(this.draft, null)
  }
  private remaining(): string {
    if (!this.locked) return this.draft
    const rest = pinyinRemainder(this.draft, this.locked)
    return rest === null ? this.draft : rest
  }
  private prefixes(): string[] {
    return pinyinBoundaries(this.remaining())
  }
  private showLeftRail(): boolean {
    return !!this.locked || this.prefixes().length > 0
  }
  private choosePrefix(prefix: string): void {
    const next = this.locked ? `${this.locked}'${prefix}` : prefix
    session.expandedFilter(this.draft, next)
  }
  private undoPrefix(): void {
    const cut = this.locked.lastIndexOf("'")
    const parent = cut >= 0 ? this.locked.slice(0, cut) : ''
    session.expandedFilter(this.draft, parent ? parent : null)
  }
  @State private pageOffset: number = 0
  private page(direction: number): void {
    this.pageOffset = Math.max(0, this.pageOffset + direction * 46 * 4)
    this.scroller.scrollTo({ xOffset: 0, yOffset: this.pageOffset })
  }
  private lastLocked(): string {
    return this.locked.slice(this.locked.lastIndexOf("'") + 1)
  }
  @Builder railButton(text: string, selected: boolean, action: () => void) {
    Text(text).fontSize('13vp').fontColor(selected ? ImeTheme.accent : ImeTheme.label)
      .textAlign(TextAlign.Center).width('100%').height(46).maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(selected ? ImeTheme.separator : Color.Transparent)
      .onClick(() => action())
  }
  @Builder leftRail() {
    Scroll() {
      Column() {
        if (this.locked) {
          this.railButton(this.lastLocked(), true, () => this.undoPrefix())
        }
        ForEach(this.prefixes(), (prefix: string) => {
          this.railButton(prefix, false, () => this.choosePrefix(prefix))
        }, (prefix: string) => `prefix:${prefix}`)
      }.width('100%')
    }.width(60).height('100%').scrollable(ScrollDirection.Vertical)
      .scrollBar(BarState.Off).backgroundColor(ImeTheme.panel)
  }
  @Builder rightRail() {
    Column() {
      this.railButton(this.chinese ? '返回' : 'Back', false, () => { this.panel = '' })
      this.railButton(this.chinese ? '删除' : 'Del', false, () => session.backspace())
      this.railButton(this.chinese ? (this.singleOnly ? '单字' : '全字') : (this.singleOnly ? 'Single' : 'All'),
        this.singleOnly, () => session.expandedToggleMode())
      this.railButton(this.chinese ? '上翻' : 'Up', false, () => this.page(-1))
      this.railButton(this.chinese ? '下翻' : 'Down', false, () => this.page(1))
    }.width(52).height('100%').backgroundColor(ImeTheme.panel)
  }
  build() {
    Row() {
      if (this.showLeftRail()) this.leftRail()
      Column() { Candidates({ panel: $panel, expanded: true, scroller: this.scroller }) }
        .layoutWeight(1).height('100%')
      this.rightRail()
    }.width('100%').height('100%').backgroundColor(ImeTheme.panel)
  }
}

@Component
export struct ImeHeaderBar {
  @Link panel: string
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('draftCursor') cursor: number = -1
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
  @Builder brandSlot(size: number) {
    Stack() { this.brand() }.width(size).height(size).borderRadius(9).backgroundColor(ImeTheme.key)
      .accessibilityText('OpenLess 工具').onClick(() => { this.panel = this.panel === '工具' ? '' : '工具' })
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
  private caretAt(): number {
    const count = Array.from(this.draft).length
    return this.cursor < 0 ? count : Math.min(this.cursor, count)
  }
  // Tapping the pinyin bar enters editing (Android onPreeditCursor): it moves
  // the draft caret to the tapped letter. It must never commit the raw
  // spelling — picking a candidate (or the raw row among them) is the only
  // way text reaches the host.
  private pinyinTouch(e: TouchEvent): void {
    if (e.type !== TouchType.Up) return
    const p = e.changedTouches[0]
    if (!p) return
    const count = Array.from(this.draft).length
    // 13vp Latin advances ≈7.5vp; the pill carries 9vp of leading padding.
    const position = Math.max(0, Math.min(count, Math.round((p.x - 9) / 7.5)))
    session.movePreeditCursor(position)
  }
  @Builder pinyinBar() {
    Row() {
      Text() {
        Span(Array.from(this.draft).slice(0, this.caretAt()).join('')).fontColor(ImeTheme.label)
        Span('│').fontColor(ImeTheme.accent)
        Span(Array.from(this.draft).slice(this.caretAt()).join('')).fontColor(ImeTheme.label)
      }.fontSize('13vp').layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: 9, right: 9 }).onTouch((e: TouchEvent) => this.pinyinTouch(e))
        .accessibilityText(`编辑拼音，光标 ${this.caretAt()}：${this.draft}`)
      Text('清除').fontSize('11vp').fontColor(ImeTheme.secondary).width(36).height(18)
        .textAlign(TextAlign.Center).onClick(() => session.clearPreedit(this.draft))
        .accessibilityText('清除编码')
    }.width('100%').height(18)
  }
  build() {
    // In-flow header (54vp total, shared with PanelLayout): the pinyin bar
    // stacks above the candidate strip inside the fixed panel height. No
    // element floats into a transparent top gutter, so nothing asks the
    // window for extra upward room and the two rows can never overlap.
    Stack({ alignContent: Alignment.TopStart }) {
      Column() {
        if (this.draft && (!this.panel || this.panel === '候选')) {
          this.pinyinBar()
          Row() {
            if (!this.hasCandidates()) this.brandSlot(30)
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
            Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(36).textAlign(TextAlign.Center)
              .onClick(() => { this.panel = this.panel ? '' : '候选' })
          }.height(36).width('100%')
        } else if (!this.panel && this.hasCandidates()) {
          // Candidates own the row: the brand icon (Android updateControls)
          // is hidden so every horizontal vp goes to the strip.
          Row() {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(36)
          }.height(36).width('100%')
        } else {
          Row() {
            this.brandSlot(30)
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
      }.height(54).width('100%').justifyContent(FlexAlign.Center)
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

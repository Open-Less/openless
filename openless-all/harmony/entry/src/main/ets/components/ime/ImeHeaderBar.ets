import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { ImeMetrics } from './ImeMetrics'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables'
import { pinyinDisplayMap, PinyinDisplayMap } from '../../inputmethod/PanelPresentation'
import { CANDIDATE_HEIGHT, HEADER_HEIGHT, PREEDIT_HEIGHT } from '../../inputmethod/KeyboardMetrics'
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
  @LocalStorageProp('otpSuggestion') otp: string = ''
  // Android ImeKeyboardHeader.onModeStep: left/right swipe steps the input mode,
  // a downward drag dismisses the keyboard.
  onStep: (direction: number) => void = (direction: number) => {}
  @Builder brand() {
    if (this.panel === '工具') {
      // Expanded (Android setPanelExpanded on the ⌘ button): the same slot
      // draws a downward chevron, and tapping it collapses the tool page.
      // A drawn Path, not a font glyph: the font's small ⌄ ink sits low in its
      // line box, which is exactly why it read as vertically off-centre. The
      // chevron is centred in its 24-unit box and uses the toolbar accent,
      // matching the pinned tool slots.
      // HM-Q4: enlarged to 30x30vp inside the 38vp slot (was 26vp in 36vp)
      // so the expanded chevron reads at the same weight as the brand mark.
      // Commands are re-centred for the 30-unit box (5.8/19.7 -> 24.2/19.7
      // ink spans 5.8..24.2 horizontally around centre 15).
      Path().width(30).height(30)
        .commands('M5.8 10.9 L15 20.1 L24.2 10.9')
        .stroke(ImeTheme.accent).strokeWidth(3).strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
    } else {
      // HM-Q4: enlarged to fill the 38vp slot (was 36vp in 36vp with only
      // 7vp corner radius) so the mark itself is larger and crisper.
      Image($r('app.media.openless_icon')).width(38).height(38).borderRadius(8).objectFit(ImageFit.Contain)
    }
  }
  @Builder brandSlot(size: number) {
    // HM-Q4: strictly centred in both axes — the old HM-Fix-3 left pad (5)
    // shifted the mark right of centre, and this Stack's own padding also
    // inflated the slot. The slot is now 38vp (was 36) with no inner pad,
    // so the 38vp mark / 30vp chevron sit exactly centred.
    Stack({ alignContent: Alignment.Center }) { this.brand() }
      .width(size).height(size).borderRadius(8).backgroundColor(ImeTheme.key)
      .accessibilityText(this.panel === '工具' ? '收起面板' : 'OpenLess 工具')
      .onClick(() => { this.panel = this.panel === '工具' ? '' : '工具' })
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
    if (spec.panel) {
      // HM-Q8: 点顶部拍照槽位与工具网格同语义——开面板的同时直接拉起系统
      // 相机，不再要求用户在空面板里再点一次「拍照」（已在面板内时点槽位
      // 不重复拉起，避免把正在进行的拍照关掉）。
      if (id === 'photo' && this.panel !== spec.panel) {
        this.panel = spec.panel
        session.openPhotoCapture()
        return
      }
      this.panel = this.panel === spec.panel ? '' : spec.panel
    }
  }
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
    this.followCaret()
  }
  private hasCandidates(): boolean {
    if (this.live) return this.rows.length > 0
    if (!this.chinese && this.english.length > 0) return true
    return this.words.length > 0
  }
  @State private pillScroll: number = 0
  private mapCache: PinyinDisplayMap | null = null
  private mapFor: string = ''
  // Display text with ' separators (never spaces) plus the caret translation
  // between the raw preedit and the display string. Cached per draft.
  private displayMap(): PinyinDisplayMap {
    if (this.mapFor !== this.draft) {
      this.mapFor = this.draft
      this.mapCache = pinyinDisplayMap(this.draft)
    }
    return this.mapCache as PinyinDisplayMap
  }
  private caretAt(): number {
    const count = Array.from(this.draft).length
    const raw = this.cursor < 0 ? count : Math.min(this.cursor, count)
    const map = this.displayMap()
    return raw >= 0 && raw < map.rawToDisplay.length ? map.rawToDisplay[raw] : Array.from(map.display).length
  }
  // Per-character hit boxes at a fixed 12vp advance: tapping a box puts the
  // caret before/after that char (left/right half), exactly like tapping a
  // text field. The old whole-bar estimate divided by a guessed 7.5vp advance
  // and ignored that the displayed text carried syllable spaces, so taps
  // landed on the wrong letter and later edits hit the tail.
  private charTouch(e: TouchEvent, index: number): void {
    if (e.type !== TouchType.Up) return
    const p = e.changedTouches[0]
    if (!p) return
    const map = this.displayMap()
    const displayCaret = p.x < 6 ? index : index + 1
    const raw = displayCaret >= 0 && displayCaret < map.displayToRaw.length ? map.displayToRaw[displayCaret] : Array.from(this.draft).length
    session.movePreeditCursor(raw)
    this.followCaret()
  }
  private followCaret(): void {
    const caret = this.caretAt()
    const target = Math.max(0, caret * 12 - 48)
    if (Math.abs(target - this.pillScroll) < 1) return
    this.pillScroll = target
    this.pinyinScroller.scrollTo({ xOffset: target, yOffset: 0 })
  }
  private pinyinScroller: Scroller = new Scroller()
  @Builder charCell(ch: string, index: number, caret: boolean, separator: boolean) {
    Row() {
      if (caret) {
        Text('│').fontSize('13vp').fontColor(ImeTheme.accent).width(3).height(PREEDIT_HEIGHT)
          .textAlign(TextAlign.Center).maxLines(1)
      }
      Text(ch === "'" && separator ? "'" : ch).fontSize('13vp')
        .fontColor(separator ? ImeTheme.secondary : ImeTheme.label)
        .width(12).height(PREEDIT_HEIGHT).textAlign(TextAlign.Center).maxLines(1)
        .onTouch((e: TouchEvent) => this.charTouch(e, index))
        .accessibilityText(`拼音字符 ${index + 1}`)
    }
  }
  @Builder pinyinBar() {
    Row({ space: 4 }) {
      Scroll(this.pinyinScroller) {
        Row() {
          if (this.caretAt() === 0) {
            Text('│').fontSize('13vp').fontColor(ImeTheme.accent).width(3).height(PREEDIT_HEIGHT)
              .textAlign(TextAlign.Center).maxLines(1)
          }
          ForEach(Array.from(this.displayMap().display), (ch: string, index: number) => {
            this.charCell(ch, index, this.caretAt() === index + 1, ch === "'")
          }, (ch: string, index: number) => `pc:${index}:${ch}`)
        }.height(PREEDIT_HEIGHT)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
        .width(this.pillWidth()).height(PREEDIT_HEIGHT)
        .hitTestBehavior(HitTestMode.Default)
      Text('✕').fontSize(11).fontColor(ImeTheme.secondary).width(22).height(PREEDIT_HEIGHT)
        .textAlign(TextAlign.Center).onClick(() => session.clearPreedit(this.draft))
        .accessibilityText('清除编码')
    }.alignItems(VerticalAlign.Center)
  }
  private pillWidth(): number {
    const len = Array.from(this.displayMap().display).length
    return Math.min(320, Math.max(48, len * 12 + 8))
  }
  @Builder otpChip() {
    // 验证码一键条：候选栏首位，点按逐字上屏并自动消费（见 InputSession.useOtpSuggestion）。
    Text('验证码：' + this.otp).fontSize('15vp').fontColor(Color.White)
      .padding({ left: 14, right: 14, top: 6, bottom: 6 })
      .backgroundColor(ImeTheme.accent).borderRadius(10)
      .accessibilityText('验证码 ' + this.otp + '，点按逐字上屏')
      .onClick(() => session.useOtpSuggestion())
  }
  build() {
    // The pinyin pill floats UP above the candidate strip (Android-style
    // protruding bar) instead of shrinking into the header: it is absolutely
    // positioned over a reserved raise band at the top of the panel, so the
    // candidate row keeps its exact height and Y position whether or not a
    // draft exists. PanelLayout reserves PILL_RAISE_VP of window height for
    // that band. See KeyboardMetrics.
    Stack({ alignContent: Alignment.TopStart }) {
      Column() {
        if (this.otp && !this.panel) {
          // OTP chip owns the strip at the head position; normal candidates
          // (if any) keep rendering after it once the code is consumed.
          Row().width('100%').height(PREEDIT_HEIGHT)
          Row() {
            this.otpChip()
            if (this.hasCandidates()) {
              Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            }
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else if (this.draft && (!this.panel || this.panel === '候选')) {
          // Reserved raise band: keeps the candidate row at its fixed slot.
          Row().width('100%').height(PREEDIT_HEIGHT)
          Row() {
            if (!this.hasCandidates()) this.brandSlot(38)
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            Text(this.panel === '候选' ? '⌃' : '⌄').fontSize(22).width(44).height(CANDIDATE_HEIGHT).textAlign(TextAlign.Center)
              .onClick(() => { this.panel = this.panel ? '' : '候选' })
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else if (!this.panel && (this.hasCandidates() || this.otp)) {
          // Candidates own the row: the brand icon (Android updateControls)
          // is hidden so every horizontal vp goes to the strip.
          Row().width('100%').height(PREEDIT_HEIGHT)
          Row() {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else {
          // Android onMeasure: 68-unit side padding, 36dp caps, slots start
          // 22 units after the brand. Collapsed, the pinned four sit left of
          // the hide key; expanded only the brand slot (now a chevron) and
          // the hide key stay, the four slots do not show at the same time.
          Row() {
            this.brandSlot(38)
            // HM-Q4: the four pinned slots are evenly spread across the
            // free band between the brand slot and the hide key instead of
            // clustering at the left (the old fixed space:18 Row left a
            // dead gap before the hide key). Each cell takes layoutWeight(1)
            // and centres its 38vp round slot, so the four centres sit at
            // 1/8, 3/8, 5/8, 7/8 of the band. Expanded (工具) the cells stay
            // empty and the hide key stays hidden, as before.
            Row() {
              ForEach([0, 1, 2, 3], (index: number) => {
                Stack({ alignContent: Alignment.Center }) {
                  if (this.panel !== '工具') {
                    Stack({ alignContent: Alignment.Center }) {
                      if (this.slotAt(index)) {
                        ImeToolIcon({ glyph: this.slotAt(index), iconSize: ImeMetrics.TOOLBAR_ICON,
                          accent: this.panel === imeTool(this.slotAt(index)).panel })
                      }
                    }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
                      .accessibilityText(this.slotAt(index) ? imeToolLabel(this.slotAt(index)) : '空工具栏位')
                      .onClick(() => { if (this.slotAt(index)) this.runSlot(this.slotAt(index)) })
                  }
                }.layoutWeight(1).height(38)
              }, (index: number) => `pinned${index}`)
            }.margin({ left: 14 }).layoutWeight(1)
            // HM-Fix-3: while the tool panel is expanded its brand slot already
            // shows the collapse chevron, so the rightmost hide-keyboard
            // arrow is hidden rather than showing two down arrows at once.
            if (this.panel !== '工具') {
              Stack({ alignContent: Alignment.Center }) {
                // HM-Q4: drawn 30vp chevron (was 26vp), centred in the 38vp
                // slot like brand().
                Path().width(30).height(30)
                  .commands('M5.8 10.9 L15 20.1 L24.2 10.9')
                  .stroke(ImeTheme.label).strokeWidth(3).strokeLineCap(LineCapStyle.Round)
                  .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.width(38).height(38).borderRadius(19).backgroundColor(ImeTheme.key)
                .accessibilityText('收起键盘').onClick(() => session.hide())
            }
          }.height(40).width('100%').padding({ left: 12, right: 12 })
        }
      }.height(HEADER_HEIGHT).width('100%').justifyContent(FlexAlign.Center)
      if (this.draft && (!this.panel || this.panel === '候选')) {
        Row() {
          this.pinyinBar()
        }.position({ x: 4, y: 0 }).width(this.pillWidth() + 38).height(PREEDIT_HEIGHT)
          .padding({ left: 6, right: 4 })
          .backgroundColor(ImeTheme.elevated).borderRadius(9)
          .border({ width: 1, color: ImeTheme.separator })
          .shadow({ radius: 6, color: ImeTheme.shadow, offsetY: 2 })
          .hitTestBehavior(HitTestMode.Block)
      }
      // Invisible full-height swipe strip above the header row: owns the
      // header PanGesture so candidate taps/scrolls underneath are never
      // intercepted by gesture arbitration.
      Row().width('100%').height(HEADER_HEIGHT).hitTestBehavior(HitTestMode.Transparent)
        .gesture(PanGesture({ direction: PanDirection.All, distance: 40 })
          .onActionEnd((event: GestureEvent) => {
            const dx = event.offsetX
            const dy = event.offsetY
            if (dy > 100 && dy > Math.abs(dx) * 1.2) session.hide()
            else if (Math.abs(dx) > 80 && Math.abs(dx) > Math.abs(dy) * 1.4) this.onStep(dx < 0 ? 1 : -1)
          }))
    }.height(HEADER_HEIGHT).width('100%')
  }
}

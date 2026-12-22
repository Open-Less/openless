import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { raisedExtensionHeight } from '../../inputmethod/PanelLayout'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { IME_TOOLBAR_SLOTS, imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables'
import { pinyinDisplayMap, PinyinDisplayMap } from '../../inputmethod/PanelPresentation'
import { CANDIDATE_HEIGHT, HEADER_HEIGHT, PREEDIT_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import type { LiveRow } from '../../imeactor/ImeLiveController'
import { InputMethodExtensionContext } from '@kit.IMEKit'
import { HarmonyImeLiveDecoder } from '../../imeactor/HarmonyImeLiveDecoder'

interface CandidateItem {
  text: string
  index: number
}

/** Path.commands is px while the authored chevron grid and Path box are vp. */
function scaleHeaderPathCommands(commands: string, scale: number): string {
  const tokens = commands.match(/[A-Za-z]|-?\d*\.?\d+/g)
  if (!tokens) return commands
  const out: string[] = []
  for (const token of tokens) {
    if (/^[A-Za-z]$/.test(token)) {
      out.push(token)
    } else {
      const rounded: number = Math.round(Number(token) * scale * 100) / 100
      out.push(String(rounded === 0 ? 0 : rounded))
    }
  }
  return out.join(' ')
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
  // the exact-spelling probe; legacy falls back to segment length when the
  // decoder is unavailable), and 单字 keeps single characters only.
  private visibleLabels(): CandidateItem[] {
    const all = this.baseLabels()
    const out: CandidateItem[] = []
    for (let i = 0; i < all.length; i++) {
      const text = all[i]
      // T9 controls belong to the fixed rail, not the selectable word grid.
      if (this.expanded && this.live && this.rows[i].id.startsWith('t9:')) continue
      if (this.expanded && this.lockedPrefix) {
        if (this.live || this.lockedRows.length > 0) {
          if (!this.lockedRows.includes(text)) continue
        } else {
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
  // A page is exactly one viewport wide. Keep the original candidate indices
  // across page boundaries so selection still targets the displayed revision.
  private chipWidth(item: CandidateItem): number {
    const width = Math.ceil(this.natural(item.text)) + (item.index === 0 ? 14 : 6)
    return Math.min(this.trackWidth, Math.max(42, width))
  }
  private stripPages(): CandidateItem[][] {
    const pages: CandidateItem[][] = []
    if (this.trackWidth <= 0) return pages
    let page: CandidateItem[] = []
    let used = 0
    for (const item of this.visibleLabels()) {
      const width = this.chipWidth(item)
      if (page.length > 0 && used + 2 + width > this.trackWidth) {
        pages.push(page)
        page = []
        used = 0
      }
      used += (page.length > 0 ? 2 : 0) + width
      page.push(item)
    }
    if (page.length > 0) pages.push(page)
    return pages
  }
  @Builder chip(item: CandidateItem) {
    Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.blue : ImeTheme.label)
      .textAlign(TextAlign.Center)
      .onClick(() => this.choose(item.index, item.text))
      .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
      .height(34).width(this.chipWidth(item)).padding({ left: 10, right: 10 })
      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(item.index === 0 ? ImeTheme.elevated : Color.Transparent).borderRadius(8)
  }
  @Builder items() {
    ForEach(this.visibleLabels(), (item: CandidateItem) => {
      if (this.expanded) {
        if (this.wide(item.text)) {
          // A long sentence owns its whole row: no ellipsis, wraps onto as many lines as needed.
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.blue : ImeTheme.label)
            .backgroundColor(item.index === 0 ? ImeTheme.elevated : Color.Transparent).borderRadius(8)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width('100%').constraintSize({ minHeight: 46 })
            .padding({ left: 5, right: 5, top: 6, bottom: 6 })
        } else {
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.blue : ImeTheme.label)
            .backgroundColor(item.index === 0 ? ImeTheme.elevated : Color.Transparent).borderRadius(8)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width(this.cell()).height(46).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }
    }, (item: CandidateItem) => `${item.index}:${item.text}`)
  }
  build() {
    Scroll(this.scroller) {
      if (this.expanded) {
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) { this.items() }.width('100%')
      } else {
        Row() {
          ForEach(this.stripPages(), (page: CandidateItem[]) => {
            Row({ space: 2 }) {
              ForEach(page, (item: CandidateItem) => { this.chip(item) },
                (item: CandidateItem) => `${item.index}:${item.text}`)
            }.width(this.trackWidth).height('100%')
          }, (page: CandidateItem[]) => JSON.stringify(page))
        }.height('100%')
      }
    }.scrollable(this.expanded ? ScrollDirection.Vertical : ScrollDirection.Horizontal)
    .enablePaging(!this.expanded)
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
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('t9Queries') queries: string[] = []
  @State private t9Lock: string = ''
  @LocalStorageProp('expandedSingleOnly') singleOnly: boolean = false
  @LocalStorageProp('chinese') chinese: boolean = true
  private scroller: Scroller = new Scroller()
  private probe?: HarmonyImeLiveDecoder
  private filterRevision: number = 0
  aboutToDisappear(): void {
    this.filterRevision++
    this.probe?.close()
    if (this.locked || this.singleOnly) session.expandedFilter(this.draft, null)
  }
  private filter(prefix: string | null): void {
    this.pageOffset = 0
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
    // Don't offer the previous probe's rows while the next decode is pending.
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[])
    const revision = ++this.filterRevision
    session.expandedFilter(this.draft, prefix)
    if (this.live || !prefix) return
    // Legacy preedit includes display spaces and may differ from the raw
    // encoding. Probe in an isolated decoder; never replay into the editor.
    const context = this.getUIContext().getHostContext()
    if (!context) return
    if (!this.probe) this.probe = new HarmonyImeLiveDecoder(context as InputMethodExtensionContext)
    const source = this.draft
    this.probe.decode(prefix).then((rows: string[]) => {
      if (revision !== this.filterRevision || this.live || source !== this.draft) return
      imeStorage.setOrCreate('expandedFilterCandidates', rows)
    })
  }
  private compositionChanged(): void {
    this.t9Lock = ''
    if (this.locked) this.filter(null)
  }
  private t9Options(): string[] {
    if (!this.live) return this.queries
    return this.rows.filter((row: LiveRow) => row.id.startsWith('t9:')).map((row: LiveRow) => row.text)
  }
  private chooseT9(text: string): void {
    this.pageOffset = 0
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
    if (!this.live) {
      session.t9Query(text)
      return
    }
    // Re-read the authorized row: a reused label may have a newer revision.
    const rows = imeStorage.get<LiveRow[]>('actorRows') || []
    const row = rows.find((r: LiveRow) => r.id.startsWith('t9:') && r.text === text)
    if (!row) return
    this.t9Lock = row.id === 't9:' ? '' : text
    session.selectActorCandidate(row)
  }
  private remaining(): string {
    // Rime displays syllable gaps as spaces. Normalize only for the rail;
    // the decoder verifies the original preedit against its live source.
    const spelling = this.draft.toLowerCase().replace(/^[\u3400-\u9fff\s’']+/, '').replace(/[\s’']+/g, "'").replace(/ü/g, 'v')
    if (!this.locked) return spelling
    const rest = pinyinRemainder(spelling, this.locked)
    return rest === null ? spelling : rest
  }
  private prefixes(): string[] {
    return pinyinBoundaries(this.remaining())
  }
  private showLeftRail(): boolean {
    return this.t9Options().length > 0 || !!this.locked || this.prefixes().length > 0
  }
  private choosePrefix(prefix: string): void {
    const next = this.locked ? `${this.locked}'${prefix}` : prefix
    this.filter(next)
  }
  private undoPrefix(): void {
    const cut = this.locked.lastIndexOf("'")
    const parent = cut >= 0 ? this.locked.slice(0, cut) : ''
    this.filter(parent ? parent : null)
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
        if (this.t9Options().length > 0) {
          ForEach(this.t9Options(), (text: string) => {
            this.railButton(text, this.live ? this.t9Lock === text : this.draft === text, () => this.chooseT9(text))
          }, (text: string) => `t9:${text}`)
        } else {
          if (this.locked) {
            // HM-W2: after locking a syllable the already-chosen syllable is
            // NOT highlighted any more; only the NEXT pending syllable is.
            this.railButton(this.lastLocked(), false, () => this.undoPrefix())
          }
          ForEach(this.prefixes(), (prefix: string, index: number) => {
            this.railButton(prefix, !!this.locked && index === 0, () => this.choosePrefix(prefix))
          }, (prefix: string) => `prefix:${prefix}`)
        }
      }.width('100%')
    }.width(60).height('100%').scrollable(ScrollDirection.Vertical)
      .align(Alignment.TopStart).scrollBar(BarState.Off).backgroundColor(ImeTheme.panel)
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
  @Link raisedPanel: string
  @Prop raiseHeight: number = 0
  private headerHeight(): number { return this.panel === '候选' ? PREEDIT_HEIGHT : HEADER_HEIGHT }
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('preeditCandidates') inlinePreedit: boolean = false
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
    if (this.panel === '剪贴板') {
      // HM-R4 剪贴板极简顶栏：左侧只留一个简洁返回按钮（左向 chevron，
      // 与展开态向下 chevron 同为 30x30vp 描边 Path、同粗细）。点按回键盘。
      Path().width(30).height(30)
        .commands(scaleHeaderPathCommands('M19.7 5.8 L10.5 15 L19.7 24.2', this.getUIContext().vp2px(1)))
        .stroke(ImeTheme.label).strokeWidth(3).strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
    } else if (this.panel === '工具') {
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
      // Ink spans y 8.9..21.1 (endpoint caps + round join, r=1.5) around
      // centre 15.0 in the 30-unit box — strictly centred in the 38vp slot.
      // HM-X2: 34x34 chevron (was 30x30 with an 18.4-unit ink span) so the
      // expanded/collapsed mark reads at the same weight as the brand tile.
      Path().width(34).height(34)
        .commands(scaleHeaderPathCommands('M5 11 L17 23 L29 11', this.getUIContext().vp2px(1)))
        .stroke(ImeTheme.accent).strokeWidth(3.2).strokeLineCap(LineCapStyle.Round)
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
      .accessibilityText(this.panel === '剪贴板' ? '返回键盘' : (this.panel === '工具' ? '收起面板' : 'OpenLess 工具'))
      // HM-R4: on the clipboard page the left slot is a plain back button
      // (back to the keyboard), not the tool-page toggle.
      .onClick(() => {
        if (this.panel === '剪贴板') { this.panel = ''; return }
        this.panel = this.panel === '工具' ? '' : '工具'
      })
  }
  // The four pinned slots come from InputSession (Android ImeToolbarConfig):
  // the user edits them in 定制工具栏 instead of them being hardcoded here.
  @LocalStorageProp('toolbarActions') slots: string[] = []
  private visibleSlots(): string[] {
    const result = this.slots.slice(0, IME_TOOLBAR_SLOTS)
    while (result.length < IME_TOOLBAR_SLOTS) result.push('')
    return result
  }
  // HM-S3: only highlight a slot whose tool actually owns a panel that is
  // open. Action tools (settings / language / system ...) carry panel = '',
  // which used to compare equal to the collapsed panel state '' and pinned
  // the 设置 icon permanently in the accent colour.
  private slotAccent(id: string): boolean {
    const spec = imeTool(id)
    return spec.panel !== '' && (this.panel === spec.panel || this.raisedPanel === spec.panel)
  }
  private runSlot(id: string): void {
    const spec = imeTool(id)
    if (spec.action === 'language') { session.toggleLanguage(); return }
    if (spec.action === 'settings') { session.settings(); return }
    if (raisedExtensionHeight(spec.panel) > 0) {
      this.raisedPanel = this.raisedPanel === spec.panel ? '' : spec.panel
      this.panel = ''
      return
    }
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
    // HM-T1: a new composition only resets the scroll. Measured per-character
    // advances MUST be kept: ForEach reuses the same Text nodes/keys for the
    // unchanged prefix, so clearing charWidths left every reused glyph on the
    // guessed 8/4.5vp fallback and the caret + tap boundaries drifted off the
    // real glyph edges.
    if (this.mapFor !== this.draft && this.pillScroll !== 0) {
      this.pillScroll = 0
      this.pinyinScroller.scrollTo({ xOffset: 0, yOffset: 0 })
    }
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
  // HM-R1: per-character hit mapping without per-character layout boxes.
  // The old bar gave every display char a fixed 12vp Text cell — far wider
  // than a 13vp Latin glyph — plus a '│' Text inside the caret cell, so the
  // spacing ballooned and, whenever the legacy encoding-index caret was
  // fed through the raw map, a vertical bar appeared in many cells at once.
  // Now: ONE natural-width Text (tight kerning), ONE absolute caret Rect
  // overlay positioned from measured prefix widths, and tap-to-move uses
  // the same measured boundaries (nearest boundary wins), so the caret can
  // never be drawn twice and taps land where the glyphs actually render.
  // HM-T1: @State so measured advances actually re-render the caret Rect and
  // resize the pill/Scroll to the real glyph widths.
  @State private charWidths: number[] = []
  @State private pillViewport: number = 0
  private measureChar(ch: string, index: number, area: Area): void {
    const w = Number(area.width)
    if (!Number.isFinite(w) || w <= 0) return
    const chars = Array.from(this.displayMap().display)
    if (index < 0 || index >= chars.length || chars[index] !== ch) return
    const previous = this.charWidths[index]
    if (previous !== undefined && Math.abs(previous - w) < 0.5) return
    // Reassign a copy: ArkUI V1 observes the whole-array assignment reliably.
    const next: number[] = this.charWidths.slice()
    next[index] = w
    this.charWidths = next
    this.followCaret()
  }
  private charAdvance(ch: string): number {
    // Includes the 1.5vp padding on each side of the glyph box.
    return ch === "'" ? 7.5 : 11
  }
  private atEnd(): boolean {
    return this.cursor < 0 || this.caretAt() === Array.from(this.displayMap().display).length
  }
  private caretX(): number {
    const caret = this.caretAt()
    const chars = Array.from(this.displayMap().display)
    let x = 0
    for (let i = 0; i < caret && i < chars.length; i++) {
      const measured = this.charWidths[i]
      x += measured !== undefined && measured > 0 ? measured : this.charAdvance(chars[i])
    }
    return x
  }
  private contentWidth(): number {
    const chars = Array.from(this.displayMap().display)
    let x = 0
    for (let i = 0; i < chars.length; i++) {
      const measured = this.charWidths[i]
      x += measured !== undefined && measured > 0 ? measured : this.charAdvance(chars[i])
    }
    return x
  }
  private pillDownX: number = -1
  private pillDownY: number = -1
  private pillTouch(e: TouchEvent): void {
    const first = e.changedTouches[0]
    if (!first) return
    if (e.type === TouchType.Down) { this.pillDownX = first.x; this.pillDownY = first.y; return }
    if (e.type === TouchType.Cancel) { this.pillDownX = -1; return }
    if (e.type !== TouchType.Up) return
    // A scroll drag that ends on the bar is navigation, not a caret tap.
    if (this.pillDownX >= 0 && (Math.abs(first.x - this.pillDownX) > 10 || Math.abs(first.y - this.pillDownY) > 10)) { this.pillDownX = -1; return }
    this.pillDownX = -1
    const p = first
    // first.x is relative to the Scroll viewport (the component that binds
    // onTouch); adding the current scroll offset converts it to the same
    // content coordinate system caretX()/bounds are measured in.
    const x = p.x + this.pillScroll
    const chars = Array.from(this.displayMap().display)
    const bounds: number[] = [0]
    let acc = 0
    for (let i = 0; i < chars.length; i++) {
      const measured = this.charWidths[i]
      acc += measured !== undefined && measured > 0 ? measured : this.charAdvance(chars[i])
      bounds.push(acc)
    }
    let best = 0
    let bestDist = Number.MAX_VALUE
    for (let i = 0; i < bounds.length; i++) {
      const d = Math.abs(bounds[i] - x)
      if (d < bestDist) { bestDist = d; best = i }
    }
    const map = this.displayMap()
    const raw = best >= 0 && best < map.displayToRaw.length ? map.displayToRaw[best] : Array.from(this.draft).length
    session.movePreeditCursor(raw)
    this.followCaret()
  }
  private followCaret(): void {
    const viewport = this.pillViewport > 0 ? this.pillViewport : this.pillWidth()
    const caret = this.caretX()
    let target = this.pillScroll
    if (caret < target + 2) target = Math.max(0, caret - 4)
    else if (caret > target + viewport - 6) target = caret - Math.max(12, viewport - 48)
    const maxScroll = Math.max(0, this.contentWidth() + 5 - viewport)
    target = Math.max(0, Math.min(maxScroll, target))
    if (Math.abs(target - this.pillScroll) < 1) return
    this.pillScroll = target
    this.pinyinScroller.scrollTo({ xOffset: target, yOffset: 0 })
  }
  private caretOnScreen(): boolean {
    const x = this.caretX() - this.pillScroll
    const viewport = this.pillViewport > 0 ? this.pillViewport : this.pillWidth()
    return x >= 0 && x <= viewport
  }
  private pinyinScroller: Scroller = new Scroller()
  @Builder pinyinBar() {
    Row({ space: 4 }) {
      Stack({ alignContent: Alignment.TopStart }) {
        Scroll(this.pinyinScroller) {
          Row() {
            ForEach(Array.from(this.displayMap().display), (ch: string, index: number) => {
              Text(ch).fontSize('13vp')
                .fontColor(ch === "'" ? ImeTheme.secondary : ImeTheme.label)
                .maxLines(1)
                // Keep a clear 3vp gutter between glyph boxes so the 1.6vp
                // caret, centred on a character boundary, never overlaps ink.
                .padding({ left: 1.5, right: 1.5 })
                .onAreaChange((_previous: Area, current: Area) => this.measureChar(ch, index, current))
                .accessibilityText(`拼音字符 ${index + 1}`)
            }, (ch: string, index: number) => `pc:${index}:${ch}`)
            // Lay out the trailing caret in the row, after the actual last glyph.
            // Reserve the same gutter when editing inside the composition.
            Rect().width(1.6).height(PREEDIT_HEIGHT - 4).margin({ left: 1.4, right: 2 })
              .fill(ImeTheme.accent).opacity(this.atEnd() ? 1 : 0)
              .hitTestBehavior(HitTestMode.None).accessibilityLevel('no')
          }.height(PREEDIT_HEIGHT)
        }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).align(Alignment.Start)
          .width(this.pillWidth()).height(PREEDIT_HEIGHT)
          .hitTestBehavior(HitTestMode.Default)
          // QA: 手动横滚必须实时同步 pillScroll，否则 caret Rect（caretX-pillScroll）
          // 与 pillTouch 的 `p.x+pillScroll` 点击映射都停留在旧偏移，出现错位。
          // onDidScroll 在用户滚动与 scrollTo 后都触发；赋值后 followCaret 的
          // |target-pillScroll|<1 守卫避免反向 scrollTo 死循环。
          .onDidScroll(() => { this.pillScroll = this.pinyinScroller.currentOffset().xOffset })
          .onAreaChange((_previous: Area, current: Area) => {
            const w = Number(current.width)
            if (Number.isFinite(w) && w > 0 && Math.abs(w - this.pillViewport) > 0.5) {
              this.pillViewport = w
              this.followCaret()
            }
          })
          .onTouch((e: TouchEvent) => this.pillTouch(e))
        Rect().width(1.6).height(PREEDIT_HEIGHT - 4)
          .fill(ImeTheme.accent)
          .position({ x: this.caretX() - this.pillScroll - 0.8, y: 2 })
          .opacity(!this.atEnd() && this.caretOnScreen() ? 1 : 0)
          .hitTestBehavior(HitTestMode.None)
          .accessibilityText('拼音光标')
      }.width(this.pillWidth()).height(PREEDIT_HEIGHT)
      Text('✕').fontSize(11).fontColor(ImeTheme.secondary).width(22).height(PREEDIT_HEIGHT)
        .textAlign(TextAlign.Center).onClick(() => session.clearPreedit(this.draft))
        .accessibilityText('清除编码')
    }.alignItems(VerticalAlign.Center)
  }
  @State private headerWidth: number = 0
  private inlinePill(): boolean {
    return this.inlinePreedit && this.draft.length > 0 && !this.panel && !this.otp && this.headerWidth >= 320 && this.hasCandidates()
  }
  private pillWidth(): number {
    const text = this.contentWidth()
    const available = this.inlinePill() ? this.headerWidth * 0.35 - 42 : this.headerWidth > 0 ? Math.max(48, this.headerWidth - 46) : 320
    return Math.min(320, available, Math.max(48, (text > 0 ? text : Array.from(this.displayMap().display).length * 8) + 8))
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
          if (!this.raiseHeight) { Row().width('100%').height(PREEDIT_HEIGHT) }
          Row() {
            this.otpChip()
            if (this.hasCandidates()) {
              Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            }
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else if (this.panel === '候选') {
          // Only the editable pill stays; the grid takes the entire strip.
          Row().width('100%').height(PREEDIT_HEIGHT)
        } else if (this.draft && !this.panel) {
          // In inline mode the strip is centred in the full header. Keep the
          // panel height stable so the key hit targets do not move while typing.
          if (!this.raiseHeight && !this.inlinePill()) { Row().width('100%').height(PREEDIT_HEIGHT) }
          Row() {
            if (!this.hasCandidates()) this.brandSlot(38)
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            if (this.hasCandidates()) {
              Divider().vertical(true).height(22).color(ImeTheme.separator)
              Stack({ alignContent: Alignment.Center }) {
                Path().width(24).height(24)
                  .commands(scaleHeaderPathCommands('M9 5 L16 12 L9 19', this.getUIContext().vp2px(1)))
                  .stroke(ImeTheme.secondary).strokeWidth(2).strokeLineCap(LineCapStyle.Round)
                  .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.width(44).height(CANDIDATE_HEIGHT).accessibilityText('展开候选')
                .onClick(() => { this.panel = '候选' })
            }
          }.height(CANDIDATE_HEIGHT).width('100%')
            .padding({ left: this.inlinePill() ? this.pillWidth() + 42 : 0 })
        } else if (!this.panel && (this.hasCandidates() || this.otp)) {
          // Candidates own the row: the brand icon (Android updateControls)
          // is hidden so every horizontal vp goes to the strip.
          if (!this.raiseHeight) { Row().width('100%').height(PREEDIT_HEIGHT) }
          Row() {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else {
          // Equal centres even when a pinned slot is intentionally empty.
          Row() {
            Stack({ alignContent: Alignment.Center }) { this.brandSlot(38) }
              .layoutWeight(1).height(38)
            // HM-Fix-3: while the tool panel is expanded its brand slot already
            // shows the collapse chevron, so the rightmost hide-keyboard
            // arrow is hidden rather than showing two down arrows at once.
            // HM-R4: clipboard page also hides the hide-keyboard button —
            // only the left back button remains in the top bar.
            if (this.panel !== '工具' && this.panel !== '剪贴板') {
              Row() {
                ForEach(this.visibleSlots(), (id: string) => {
                  Stack({ alignContent: Alignment.Center }) {
                    if (id) {
                      Stack({ alignContent: Alignment.Center }) {
                        ImeToolIcon({ glyph: id, iconSize: ImeMetrics.TOOLBAR_ICON, accent: this.slotAccent(id) })
                      }.width(38).height(38).accessibilityText(imeToolLabel(id))
                        .onClick(() => this.runSlot(id))
                    }
                  }.layoutWeight(1).height(38)
                }, (id: string, index: number) => `pinned:${index}:${id}`)
              }.layoutWeight(IME_TOOLBAR_SLOTS)
              Stack({ alignContent: Alignment.Center }) {
                // HM-Q4: drawn 30vp chevron (was 26vp), centred in the 38vp
                // slot like brand(). Ink centred on 15.0 as in brand().
                // HM-X2: same enlarged 34x34 chevron as the brand slot.
                Path().width(34).height(34)
                  .commands(scaleHeaderPathCommands('M5 11 L17 23 L29 11', this.getUIContext().vp2px(1)))
                  .stroke(ImeTheme.label).strokeWidth(3.2).strokeLineCap(LineCapStyle.Round)
                  .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.layoutWeight(1).height(38)
                .accessibilityText('收起键盘').onClick(() => session.hide())
            } else {
              Blank().layoutWeight(IME_TOOLBAR_SLOTS + 1)
            }
          }.height(40).width('100%').padding({ left: 1, right: 1 }).translate({ y: 3 })
        }
      }.height(this.headerHeight()).width('100%').justifyContent(FlexAlign.Center)
        .position({ x: 0, y: this.raiseHeight })
      if (this.draft && (!this.panel || this.panel === '候选')) {
        // HM-T1: clean floating capsule — no grey drop shadow band below it
        // and no grey outline; the elevated surface alone separates the pill
        // from the keyboard ground.
        Row() {
          this.pinyinBar()
        }.position({ x: 4, y: this.inlinePill() ? this.raiseHeight + (HEADER_HEIGHT - CANDIDATE_HEIGHT) / 2 : 0 })
          .width(this.pillWidth() + 38).height(this.inlinePill() ? CANDIDATE_HEIGHT : PREEDIT_HEIGHT)
          .padding({ left: 6, right: 4 })
          .backgroundColor(ImeTheme.elevated).borderRadius(9)
          // Default (not Block) so the scroll/caret and the right ✕ receive
          // taps; Default still shields the header/candidates behind the pill.
          .hitTestBehavior(HitTestMode.Default)
      }
      // Invisible full-height swipe strip above the header row: owns the
      // header PanGesture so candidate taps/scrolls underneath are never
      // intercepted by gesture arbitration.
      Row().width('100%').height(this.panel === '候选' ? 0 : HEADER_HEIGHT)
        .position({ x: 0, y: this.raiseHeight })
        .hitTestBehavior(this.inlinePill() ? HitTestMode.None : HitTestMode.Transparent)
        .gesture(PanGesture({ direction: PanDirection.All, distance: 40 })
          .onActionEnd((event: GestureEvent) => {
            const dx = event.offsetX
            const dy = event.offsetY
            if (dy > 100 && dy > Math.abs(dx) * 1.2) session.hide()
            else if (Math.abs(dx) > 80 && Math.abs(dx) > Math.abs(dy) * 1.4) this.onStep(dx < 0 ? 1 : -1)
          }))
    }.height(this.headerHeight() + this.raiseHeight).width('100%')
      .onAreaChange((_old: Area, area: Area) => { this.headerWidth = Number(area.width) })
  }
}

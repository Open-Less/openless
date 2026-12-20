import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { raisedExtensionHeight } from '../../inputmethod/PanelLayout'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables'
import { pinyinDisplayMap, PinyinDisplayMap } from '../../inputmethod/PanelPresentation'
import { CANDIDATE_HEIGHT, HEADER_HEIGHT, PREEDIT_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import type { LiveRow } from '../../imeactor/ImeLiveController'
import { InputMethodExtensionContext } from '@kit.IMEKit'
import { display, ComponentContent } from '@kit.ArkUI'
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

class ToolbarMenuOverlayArgs {
  menuX: number = 8
  menuY: number = 56
  onPick: (id: string) => void = (_id: string) => {}
  onClose: () => void = () => {}
}

@Builder
function toolbarMenuRow(args: ToolbarMenuOverlayArgs, id: string, label: string, glyph: string, divider: boolean) {
  Column() {
    Row({ space: 10 }) {
      ImeToolIcon({ glyph: glyph, iconSize: 20 })
      Text(label).fontSize('14vp').fontColor(ImeTheme.label).maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis }).layoutWeight(1)
    }
    .width('100%').height(46).padding({ left: 12, right: 12 })
    .borderRadius(10)
    .accessibilityText(label)
    .onClick(() => args.onPick(id))
    if (divider) {
      Row().width('100%').height(1).backgroundColor(ImeTheme.separator).margin({ top: 2, bottom: 2 })
    }
  }
  .width('100%')
}

/**
 * photo_4 工具栏下拉菜单：白底圆角气泡浮层，挂在窗口 OverlayManager 上以
 * 便超出 50vp 顶栏的部分也能完整显示并接收点按。分组分隔线：
 * 快捷翻译 / 润色帮写 ── 拍摄输入 / 语音键盘 ── 语音设置。
 */
@Builder
function toolbarMenuOverlay(args: ToolbarMenuOverlayArgs) {
  Stack({ alignContent: Alignment.TopStart }) {
    // 透明全窗遮罩：任意外部点按在 Down 即收起。
    Column()
      .width('100%').height('100%')
      .backgroundColor(Color.Transparent)
      .hitTestBehavior(HitTestMode.Block)
      .onTouch((e: TouchEvent) => {
        e.stopPropagation()
        if (e.type === TouchType.Down) args.onClose()
      })
    Column() {
      toolbarMenuRow(args, 'translation', '快捷翻译', 'translation', false)
      toolbarMenuRow(args, 'polish', '润色帮写', 'polish', true)
      toolbarMenuRow(args, 'photo', '拍摄输入', 'photo', false)
      toolbarMenuRow(args, 'voice', '语音键盘', 'voice', true)
      toolbarMenuRow(args, 'voicesettings', '语音设置', 'settings', false)
    }
    .width(216)
    .padding({ left: 6, right: 6, top: 6, bottom: 6 })
    .backgroundColor(ImeTheme.elevated)
    .borderRadius(16)
    .border({ width: 0.5, color: ImeTheme.separator })
    .shadow({ radius: 18, color: ImeTheme.shadow, offsetX: 0, offsetY: 6 })
    .position({ x: args.menuX, y: args.menuY })
    .hitTestBehavior(HitTestMode.Default)
  }
  .width('100%').height('100%')
  .hitTestBehavior(HitTestMode.Default)
}

@Component
struct Candidates {
  @Link panel: string
  expanded: boolean = false
  scroller?: Scroller
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidateSize') @Watch('candidateSizeChanged') candidateSize: number = 1
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('expandedFilterPrefix') lockedPrefix: string = ''
  @LocalStorageProp('expandedFilterCandidates') lockedRows: string[] = []
  @LocalStorageProp('expandedSingleOnly') singleOnly: boolean = false
  @State private trackWidth: number = 0
  // [cfix] candidateSize changes fontVp -> measured widths change, so spans
  // cached at the old size would ellipsize/overflow at the new size. Clear
  // the span cache on the size watch (track-width clears already exist).
  private candidateSizeChanged(): void { this.spanCache.clear() }
  // [jfreeze] Bounded expanded window: render at most this many cells at
  // once (Android reconcileExpanded binds only the visible window + margin).
  // onReachEnd grows the window by one page; the full list stays in storage
  // for selection, only the mounted tree is capped -> no whole-list build.
  @State private expandedWindow: number = 96
  private reachEndInFlight: boolean = false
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
  // True single-line glyph width via MeasureUtils (px, SDK
  // @ohos.arkui.UIContext MeasureUtils.measureText since 12), converted to
  // vp, plus the expanded cell's own 5vp+5vp horizontal padding. The old
  // charCode heuristic (CJK=1 advance, Latin=0.55) drifts from the real
  // font/fallback advances, so borderline labels were mis-spanned and
  // then ellipsized inside a cell that measurement said would fit.
  private natural(text: string): number {
    try {
      const px = this.getUIContext().getMeasureUtils().measureText({
        textContent: text, fontSize: `${this.fontVp()}vp`
      })
      return this.getUIContext().px2vp(px) + 10
    } catch (e) {
      let units = 0
      for (let i = 0; i < text.length; i++) units += text.charCodeAt(i) >= 0x2E80 ? 1 : 0.55
      return units * this.fontVp() + 10
    }
  }
  private cell(): number {
    return this.trackWidth > 0 ? Math.max(48, this.trackWidth / 4) : 72
  }
  // Dynamic span 1/2/3/4 mirroring Android ImeExpandedRows: up to four
  // grapheme clusters always sit in one cell; wider labels take the
  // smallest span whose measured width fits. Only a label wider than the
  // whole row (span 4) wraps onto multiple lines without truncation.
  private spanOf(text: string): number {
    if (this.trackWidth <= 0) return 1
    if (Array.from(text).length <= 4) return 1
    const natural = this.natural(text)
    const cell = this.cell()
    if (natural <= cell) return 1
    if (natural <= cell * 2) return 2
    if (natural <= cell * 3) return 3
    return 4
  }
  private wide(text: string): boolean {
    return this.spanOf(text) === 4
  }
  @Builder chip(text: string, i: number) {
    Text(text).fontSize(`${this.fontVp()}vp`).fontColor(i === 0 ? ImeTheme.accent : ImeTheme.label)
      .textAlign(TextAlign.Center)
      .onClick(() => this.choose(i, text))
      .onTouch((e: TouchEvent) => this.touch(e, i, text))
      .height(30).constraintSize({ minWidth: 42 }).padding({ left: 12, right: 12 })
      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor($r('app.color.ime_candidate_chip')).borderRadius(10)
  }
  // [grid] 展开网格分隔线对齐安卓 CandidateGrid.onDraw：1dp 级发丝线
  // (max(1px,density)) + palette.separator ⇒ 鸿蒙取本仓既有惯例
  // 0.5vp + ImeTheme.separator (ImeKey 键帽边/.border 同量)；横线=每行底
  // (含最后一行，安卓 "last row keeps its bottom rule")，竖线=列边界且
  // 不穿跨格内部——每格只画 left+bottom 两边：相邻格共享同一物理竖线
  // (right 边不画，防 1vp 双线发虚)，跨格/整行格内部不切竖线，与安卓等价。
  // 依据(华为官方公开文档检索)：ArkUI border() 支持 EdgeWidths 分边宽
  // (left/right/top/bottom) + EdgeColors 分边色 (API9+，开发者联盟
  // 「border 边框属性」条：width 各边独立)，Stroke 已含 LineCapStyle。
  private gridBorder(): EdgeWidths {
    return this.expanded ? { left: 0.5, bottom: 0.5 } : { left: 0, bottom: 0 }
  }
  // [jqa1] One synchronous measureText per cell per build. The three
  // spanOf() calls in the expanded branch each re-ran natural()->
  // measureText, so a 96-cell window paid up to 288 synchronous text
  // measures on the UI thread per rebuild — the jfreeze freeze path's
  // remaining hot spot. Width is derived from cell()*span, never
  // measured. Cache is invalidated with trackWidth/candidateSize by the
  // caller clearing it on area/candidate-source change (see below).
  private spanCache: Map<string, number> = new Map()
  private spanFor(text: string): number {
    const hit = this.spanCache.get(text)
    if (hit !== undefined) return hit
    const span = this.spanOf(text)
    if (this.spanCache.size < 512) this.spanCache.set(text, span)
    return span
  }
  @Builder items() {
    ForEach(this.expanded ? this.visibleLabels().slice(0, this.expandedWindow) : this.visibleLabels(), (item: CandidateItem) => {
      if (this.expanded) {
        if (this.spanFor(item.text) === 4) {
          // Wider than the whole row: own the row and wrap without any
          // truncation. BREAK_ALL (SDK text.d.ts: default BREAK_WORD only
          // breaks at spaces, so a long spaceless run would clip) lets
          // any character break; no maxLines/textOverflow caps the text.
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width('100%').constraintSize({ minHeight: 46, maxHeight: 138 })
            .maxLines(3)
            .wordBreak(WordBreak.BREAK_ALL)
            .padding({ left: 5, right: 5, top: 6, bottom: 6 })
            .border({ width: this.gridBorder(), color: ImeTheme.separator })
        } else if (this.spanFor(item.text) > 1) {
          // 2/3-cell span: measured to fit on one line, so no ellipsis can
          // trigger; Ellipsis stays only as a safety net for font fallback.
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width(this.cell() * this.spanFor(item.text)).height(46).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            .border({ width: this.gridBorder(), color: ImeTheme.separator })
        } else {
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? ImeTheme.accent : ImeTheme.label)
            .textAlign(TextAlign.Center).onClick(() => this.choose(item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width(this.cell()).height(46).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
            .border({ width: this.gridBorder(), color: ImeTheme.separator })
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
    .onAreaChange((_previous: Area, current: Area) => {
      // [jfreeze] Quantize width writes: sub-vp jitter (scrollbar/border)
      // must not re-run spanOf/measureText for every cell.
      const w = Math.round(Number(current.width))
      if (Math.abs(w - this.trackWidth) >= 1) { this.trackWidth = w; this.spanCache.clear() }
    })
    .onReachEnd(() => {
      if (this.reachEndInFlight) return
      this.reachEndInFlight = true
      if (this.expanded) {
        // Grow the mounted window first (cheap, local); only fetch more
        // native rows once the window already covers the whole list.
        const total = this.visibleLabels().length
        if (this.expandedWindow < total) {
          this.expandedWindow = Math.min(total, this.expandedWindow + 96)
          this.reachEndInFlight = false
          return
        }
        if (!this.live) session.loadMoreCandidates()
      } else if (!this.live) session.loadMoreCandidates()
      // [jfreeze] Single-flight latch: Scroll fires onReachEnd on edge /
      // controller / bounce (SDK scroll.d.ts); re-arm after the queue settles.
      setTimeout(() => { this.reachEndInFlight = false }, 600)
    })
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
  private lastFilterPrefix: string | null = null
  private filter(prefix: string | null): void {
    this.pageOffset = 0
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
    // Blink fix: compositionChanged() re-runs filter(null) for the SAME
    // locked prefix on every keystroke; clearing expandedFilterCandidates
    // blanked the expanded grid and the async probe then repopulated it
    // (visible flash). Only clear when the prefix actually changes — the
    // stale rows for the old prefix must go, the same-prefix rows stay.
    if (prefix !== this.lastFilterPrefix) {
      imeStorage.setOrCreate('expandedFilterCandidates', [] as string[])
    }
    this.lastFilterPrefix = prefix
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
      // [grid] 左栏与网格间竖分隔线(安卓 ImeExpandedCandidates 三栏
      // LinearLayout 同面分隔语义；本仓 ProductNavigation 同款 0.5vp 分边)。
      .border({ width: { right: 0.5 }, color: ImeTheme.separator })
  }
  // [grid] 展开态反向收起图标(对齐安卓 setExpanded 的 expand.expanded)：
  // 安卓展开后同一 44dp 右槽的 chevron 反转为 ∧(收起候选)，鸿蒙展开顶栏
  // 仅剩拼音 pill、无右槽，故落在展开区右栏首钮位置——以设置行同高(46)
  // 同位的 ∧ 描边图标(24 盒/折线与折叠态 ∨ 呈镜像：M6 15.2 L12 8.8 L18
  // 15.2，粗 2vp/secondary/圆端圆角，与折叠态右图标同参)直接可见可点，
  // 点按收起 = panel=''，与安卓 "返回"钮及 ∨/∧ 共用 closeExpanded 语义
  // 一致；其下 返回/删除/全字/翻页 顺序不变。绘制 Path 而非字形，理由同
  // 头文件 brand() 自述(字体 ⌄ 墨迹偏低、非居中)。
  @Builder collapseChevron() {
    Stack({ alignContent: Alignment.Center }) {
      Path().width(24).height(24)
        .commands(scaleHeaderPathCommands('M6 15.2 L12 8.8 L18 15.2', this.getUIContext().vp2px(1)))
        .stroke(ImeTheme.secondary).strokeWidth(2)
        .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
        .fill(Color.Transparent)
    }.width('100%').height(46)
      .accessibilityText(this.chinese ? '收起候选' : 'Collapse candidates')
      .border({ width: { bottom: 0.5 }, color: ImeTheme.separator })
      .onClick(() => { this.panel = '' })
  }
  @Builder rightRail() {
    Column() {
      this.collapseChevron()
      this.railButton(this.chinese ? '返回' : 'Back', false, () => { this.panel = '' })
      this.railButton(this.chinese ? '删除' : 'Del', false, () => session.backspace())
      this.railButton(this.chinese ? (this.singleOnly ? '单字' : '全字') : (this.singleOnly ? 'Single' : 'All'),
        this.singleOnly, () => session.expandedToggleMode())
      this.railButton(this.chinese ? '上翻' : 'Up', false, () => this.page(-1))
      this.railButton(this.chinese ? '下翻' : 'Down', false, () => this.page(1))
    }.width(52).height('100%').backgroundColor(ImeTheme.panel)
      // [grid] 右栏与网格间竖分隔线，同左栏量(0.5vp separator 分边边框)。
      .border({ width: { left: 0.5 }, color: ImeTheme.separator })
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
  private headerHeight(): number { return this.panel === '候选' ? PREEDIT_HEIGHT : HEADER_HEIGHT }
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  // Candidate r8: watch the caret itself — caret moves that do not change
  // the draft text (tap-to-move, actor setDraftCursor) must still repaint
  // the Rect and scroll it into view; previously only compositionChanged
  // ran followCaret(), so a moved caret could sit off-viewport invisible.
  @LocalStorageProp('draftCursor') @Watch('caretChanged') cursor: number = -1
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('otpSuggestion') otp: string = ''
  // HM-T9PN: host-verified nine-key estimated pinyin (live path keeps the
  // digit draft in `preedit`). Keyed by its digit draft; displayMap only
  // trusts the pair when t9(hint) provably matches, else shows raw digits.
  @LocalStorageProp('t9Hint') t9Hint: string = ''
  @LocalStorageProp('t9HintFor') t9HintFor: string = ''
  // True only while InputSession successfully mirrored this pinyin draft into
  // the target editor through setPreviewTextSync (host draws native caret).
  @LocalStorageProp('pinyinHostPreview') hostPreview: boolean = false
  // Android ImeKeyboardHeader.onModeStep: left/right swipe steps the input mode,
  // a downward drag dismisses the keyboard.
  onStep: (direction: number) => void = (direction: number) => {}
  // photo_4 工具栏下拉菜单：浮层节点挂在窗口 OverlayManager 上；菜单项动作
  // 复用 @Link panel / raisedPanel 与 session，与既有工具入口同源。
  @State private menuOpen: boolean = false
  private menuOverlay: ComponentContent<ToolbarMenuOverlayArgs> | undefined = undefined
  private menuAnchorX: number = 0
  private menuAnchorY: number = 0
  private menuGuardUntil: number = 0
  aboutToDisappear(): void {
    const content = this.menuOverlay
    this.menuOverlay = undefined
    this.menuOpen = false
    if (!content) return
    try { this.getUIContext().getOverlayManager().removeComponentContent(content) } catch (_) {}
  }
  private windowWidth(): number {
    try {
      const s = display.getDefaultDisplaySync()
      const floating: boolean = imeStorage.get<string>('keyboardLayout') === 'floating'
      const width: number = Number(imeStorage.get<number>('keyboardWidth') || 0)
      return floating && width > 0 ? width + 12 : s.width / s.densityPixels
    } catch (_) { return 360 }
  }
  private openMenu(): void {
    const menuW: number = 216
    const maxX: number = Math.max(8, this.windowWidth() - menuW - 8)
    const args = new ToolbarMenuOverlayArgs()
    args.menuX = Math.max(8, Math.min(this.menuAnchorX - menuW, maxX))
    args.menuY = Math.round(this.menuAnchorY + 6)
    args.onPick = (id: string) => this.runMenu(id)
    args.onClose = () => {
      this.menuGuardUntil = Date.now() + 300
      this.closeMenu()
    }
    try {
      if (!this.menuOverlay) {
        const content = new ComponentContent<ToolbarMenuOverlayArgs>(
          this.getUIContext(), wrapBuilder(toolbarMenuOverlay), args)
        this.menuOverlay = content
        this.getUIContext().getOverlayManager().addComponentContent(content)
      } else {
        this.menuOverlay.update(args)
      }
      this.menuOpen = true
    } catch (_) {
      this.menuOverlay = undefined
      this.menuOpen = false
    }
  }
  private closeMenu(): void {
    if (!this.menuOpen && !this.menuOverlay) return
    this.menuOpen = false
    const content = this.menuOverlay
    this.menuOverlay = undefined
    if (!content) return
    try { this.getUIContext().getOverlayManager().removeComponentContent(content) } catch (_) {}
  }
  private toggleMenu(): void {
    if (Date.now() < this.menuGuardUntil) return
    if (this.menuOpen) { this.closeMenu(); return }
    this.openMenu()
  }
  private runMenu(id: string): void {
    this.menuGuardUntil = Date.now() + 300
    this.closeMenu()
    if (id === 'translation') {
      this.raisedPanel = this.raisedPanel === '翻译' ? '' : '翻译'
      this.panel = ''
      return
    }
    if (id === 'polish') {
      this.raisedPanel = this.raisedPanel === '润色' ? '' : '润色'
      this.panel = ''
      return
    }
    if (id === 'photo') {
      this.panel = '拍照输入'
      session.openPhotoCapture()
      return
    }
    if (id === 'voice') {
      this.panel = '语音'
      return
    }
    if (id === 'voicesettings') {
      session.settings()
    }
  }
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
  private slotAt(index: number): string {
    const id = this.slots[index]
    return id ? id : ''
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
  private caretChanged(): void { this.followCaret() }
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
    // HM-T1: a new composition only resets the scroll. Measured per-character
    // advances MUST be kept: ForEach reuses the same Text nodes/keys for the
    // unchanged prefix, so clearing charWidths left every reused glyph on the
    // guessed 8/4.5vp fallback and the caret + tap boundaries drifted off the
    // real glyph edges.
    if (!this.mapFor.startsWith(this.draft + '\n') && this.pillScroll !== 0) {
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
  // Candidate r8: viewport left edge in window vp (onAreaChange
  // globalPosition.x); 0 until first measured — pillTouch then falls back
  // to the component-local touch x.
  private pillViewportLeft: number = 0
  private mapCache: PinyinDisplayMap | null = null
  private mapFor: string = ''
  // Display text with ' separators (never spaces) plus the caret translation
  // between the raw preedit and the display string. Cached per draft.
  private displayMap(): PinyinDisplayMap {
    const hintKey = this.t9HintFor === this.draft.replace(/['’]/g, '') ? this.t9HintFor + '|' + this.t9Hint : ''
    const cacheKey = this.draft + '\n' + hintKey
    if (this.mapFor !== cacheKey) {
      this.mapFor = cacheKey
      this.mapCache = pinyinDisplayMap(this.draft, hintKey ? this.t9Hint : '')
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
    // Candidate r8: precise tap coordinates. SDK common.d.ts: TouchObject.x
    // is "in the component coordinate system of the event-responsive
    // component" (the Scroll viewport, NOT scrolled content), while
    // windowX is in the current application window in vp. The caret is
    // drawn at caretX()-pillScroll inside the viewport, so the tapped
    // content position needs BOTH the live scroll offset (which
    // pillScroll tracks via onDidScroll, but lags one frame behind a
    // programmatic followCaret scrollTo) AND the viewport's own live
    // position in the window: x = (touch.windowX - viewportLeft) +
    // liveScrollX. viewportLeft comes from onAreaChange globalPosition
    // (vp, same system as windowX — cf. ImeKey.measure / ImeTouchArbiter).
    // Fall back to the component-local x when the anchor is unmeasured.
    const liveScroll = this.pinyinScroller.currentOffset().xOffset
    const localX = this.pillViewportLeft > 0
      ? (p.windowX - this.pillViewportLeft)
      : p.x
    const x = localX + liveScroll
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
    const maxScroll = Math.max(0, this.contentWidth() - viewport)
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
  private hostCaretActive(): boolean {
    // Mirroring the draft into the target editor gives the system a native
    // cursor at the composing text's end, so skip our measured caret there
    // (the source of glyph-width mismatch). Mid-draft taps keep the local
    // caret because the preview API cannot move the host caret inside text.
    if (!this.hostPreview) return false
    const count = Array.from(this.draft).length
    return this.cursor < 0 || this.cursor >= count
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
          }.height(PREEDIT_HEIGHT)
        }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
          .width(this.pillWidth()).height(PREEDIT_HEIGHT)
          .hitTestBehavior(HitTestMode.Default)
          // QA: 手动横滚必须实时同步 pillScroll，否则 caret Rect（caretX-pillScroll）
          // 与 pillTouch 的 `p.x+pillScroll` 点击映射都停留在旧偏移，出现错位。
          // onDidScroll 在用户滚动与 scrollTo 后都触发；赋值后 followCaret 的
          // |target-pillScroll|<1 守卫避免反向 scrollTo 死循环。
          .onDidScroll(() => { this.pillScroll = this.pinyinScroller.currentOffset().xOffset })
          .onAreaChange((_previous: Area, current: Area) => {
            const w = Number(current.width)
            // Candidate r8: record the viewport's left edge in window
            // coordinates (vp) so pillTouch can convert touch.windowX
            // into viewport-local coordinates independent of the
            // component-local x, which the Scroll reports pre-scroll.
            const left = Number(current.globalPosition.x)
            if (Number.isFinite(left)) this.pillViewportLeft = left
            if (Number.isFinite(w) && w > 0 && Math.abs(w - this.pillViewport) > 0.5) {
              this.pillViewport = w
              this.followCaret()
            }
          })
          .onTouch((e: TouchEvent) => this.pillTouch(e))
        Rect().width(1.6).height(PREEDIT_HEIGHT - 4)
          .fill(ImeTheme.accent)
          // Candidate r8: position the caret from the LIVE scroll offset,
          // not the @State mirror (which only refreshes on onDidScroll and
          // lags a programmatic followCaret scrollTo by a frame, drawing
          // the caret one scroll-step away from the glyphs). The mirror
          // still drives tap mapping fallback; currentOffset() is exact.
          .position({ x: this.caretX() - this.pinyinScroller.currentOffset().xOffset - 0.8, y: 2 })
          .opacity(this.caretOnScreen() && !this.hostCaretActive() ? 1 : 0)
          .hitTestBehavior(HitTestMode.None)
          .accessibilityText('拼音光标')
      }.width(this.pillWidth()).height(PREEDIT_HEIGHT)
      Text('✕').fontSize(11).fontColor(ImeTheme.secondary).width(22).height(PREEDIT_HEIGHT)
        .textAlign(TextAlign.Center).onClick(() => session.clearPreedit(this.draft))
        .accessibilityText('清除编码')
    }.alignItems(VerticalAlign.Center)
  }
  @State private headerWidth: number = 0
  private pillWidth(): number {
    const text = this.contentWidth()
    const available = this.headerWidth > 0 ? Math.max(48, this.headerWidth - 46) : 320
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
          Row().width('100%').height(PREEDIT_HEIGHT)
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
          // Reserved raise band: keeps the candidate row at its fixed slot.
          Row().width('100%').height(PREEDIT_HEIGHT)
          Row() {
            if (!this.hasCandidates()) this.brandSlot(34)
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            // [grid] 右展开图标对齐安卓 ExpandChevronButton：44dp 定宽槽 +
            // 居中描边 chevron(半宽6dp/半高3.2dp/粗2dp/圆端圆角/secondaryText)。
            // 原字体字形 '⌄'(22vp) 墨迹由字形决定、低居中——本文件 brand()
            // 已自述 "the font's small ⌄ ink sits low in its line box" —— 故改
            // 绘制 Path：24 单位盒内 ∨ 折线 M6 8.8 L12 15.2 L18 8.8 与安卓
            // (cx±6, cy∓3.2)→(cx, cy±3.2) 同形，commands 按 vp2px 缩放(同
            // brand()/hide chevron 惯例)，粗 2vp、secondary 色、圆端圆角。
            // 槽高 CANDIDATE_HEIGHT(36) 全条高、图标严格居中即"上移"到条中线，
            // 不再随字体行盒下沉。展开态(panel==='候选')本条被整行替换，故
            // 反向收起图标见 ImeExpandedCandidates.rightRail() 首钮。
            Stack({ alignContent: Alignment.Center }) {
              Path().width(24).height(24)
                .commands(scaleHeaderPathCommands('M6 8.8 L12 15.2 L18 8.8', this.getUIContext().vp2px(1)))
                .stroke(ImeTheme.secondary).strokeWidth(2)
                .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round)
                .fill(Color.Transparent)
            }.width(44).height(CANDIDATE_HEIGHT)
              .accessibilityText('展开候选')
              .onClick(() => { this.panel = '候选' })
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else if (!this.panel && (this.hasCandidates() || this.otp)) {
          // Candidates own the row: the brand icon (Android updateControls)
          // is hidden so every horizontal vp goes to the strip.
          Row().width('100%').height(PREEDIT_HEIGHT)
          Row() {
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            // Blink fix: the fixed right expand slot ALWAYS stays mounted in
            // strip branches. It used to exist only in the draft branch, so
            // every draft appear/clear mounted/unmounted it (and shifted
            // the strip) — the chevron visibly flashed with the candidates.
            // Empty slot (brand position held by nothing) keeps geometry;
            // chevron fades in only when there is something to expand.
            Text('⌄').fontSize(22).width(44).height(CANDIDATE_HEIGHT).textAlign(TextAlign.Center)
              .opacity(this.hasCandidates() ? 1 : 0)
              .accessibilityText(this.hasCandidates() ? '展开候选' : '')
              .onClick(() => { if (this.hasCandidates()) this.panel = '候选' })
          }.height(CANDIDATE_HEIGHT).width('100%')
        } else {
          // Android onMeasure: 68-unit side padding, 36dp caps, slots start
          // 22 units after the brand. Collapsed, the pinned four sit left of
          // the hide key; expanded only the brand slot (now a chevron) and
          // the hide key stay, the four slots do not show at the same time.
          Row() {
            this.brandSlot(34)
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
                  // HM-R4: clipboard page hides the four pinned slots.
                  if (this.panel !== '工具' && this.panel !== '剪贴板') {
                    // HM-S3: transparent slot (no white disc) and nothing at all
                    // for an empty slot; the glyph is enlarged to 28vp so the
                    // four tools read clearly without the round backing.
                    if (this.slotAt(index)) {
                      Stack({ alignContent: Alignment.Center }) {
                        ImeToolIcon({ glyph: this.slotAt(index), iconSize: ImeMetrics.TOOLBAR_ICON,
                          accent: this.slotAccent(this.slotAt(index)) })
                      }.width(34).height(34).backgroundColor(Color.Transparent)
                        .accessibilityText(imeToolLabel(this.slotAt(index)))
                        .onClick(() => { if (this.slotAt(index)) this.runSlot(this.slotAt(index)) })
                    }
                  }
                }.layoutWeight(1).height(34)
              }, (index: number) => `pinned${index}`)
            }.margin({ left: 14 }).layoutWeight(1)
            // photo_4 工具栏下拉菜单触发：⋯ 入口打开白底圆角气泡浮层
            // （快捷翻译 / 润色帮写 / 拍摄输入 / 语音键盘 / 语音设置）。
            // 展开工具页 / 剪贴板页与四个固定槽同守卫，不额外露出入口。
            if (this.panel !== '工具' && this.panel !== '剪贴板') {
              Stack({ alignContent: Alignment.Center }) {
                Text('⋯').fontSize(22).fontColor(this.menuOpen ? ImeTheme.accent : ImeTheme.secondary)
                  .textAlign(TextAlign.Center)
              }
              .width(34).height(34).borderRadius(17)
              .accessibilityText('工具栏下拉菜单')
              .onAreaChange((_old: Area, area: Area) => {
                const rx: number = Number(area.globalPosition.x) + Number(area.width)
                const by: number = Number(area.globalPosition.y) + Number(area.height)
                if (Number.isFinite(rx) && Number.isFinite(by)) {
                  this.menuAnchorX = rx
                  this.menuAnchorY = by
                }
              })
              .onClick(() => this.toggleMenu())
            }
            // HM-Fix-3: while the tool panel is expanded its brand slot already
            // shows the collapse chevron, so the rightmost hide-keyboard
            // arrow is hidden rather than showing two down arrows at once.
            // HM-R4: clipboard page also hides the hide-keyboard button —
            // only the left back button remains in the top bar.
            if (this.panel !== '工具' && this.panel !== '剪贴板') {
              Stack({ alignContent: Alignment.Center }) {
                // HM-Q4: drawn 30vp chevron (was 26vp), centred in the 38vp
                // slot like brand(). Ink centred on 15.0 as in brand().
                // HM-X2: same enlarged 34x34 chevron as the brand slot.
                Path().width(34).height(34)
                  .commands(scaleHeaderPathCommands('M5 11 L17 23 L29 11', this.getUIContext().vp2px(1)))
                  .stroke(ImeTheme.label).strokeWidth(3.2).strokeLineCap(LineCapStyle.Round)
                  .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.width(34).height(34)
                .accessibilityText('收起键盘').onClick(() => session.hide())
            }
          }.height(36).width('100%').padding({ left: 12, right: 12 })
        }
      }.height(this.headerHeight()).width('100%').justifyContent(FlexAlign.Center)
      if (this.draft && (!this.panel || this.panel === '候选')) {
        // HM-T1: clean floating capsule — no grey drop shadow band below it
        // and no grey outline; the elevated surface alone separates the pill
        // from the keyboard ground.
        Row() {
          this.pinyinBar()
        }.position({ x: 4, y: 0 }).width(this.pillWidth() + 38).height(PREEDIT_HEIGHT)
          .padding({ left: 6, right: 4 })
          .backgroundColor(ImeTheme.elevated).borderRadius(9)
          // Default (not Block) so the scroll/caret and the right ✕ receive
          // taps; Default still shields the header/candidates behind the pill.
          .hitTestBehavior(HitTestMode.Default)
      }
      // Invisible full-height swipe strip above the header row: owns the
      // header PanGesture so candidate taps/scrolls underneath are never
      // intercepted by gesture arbitration.
      Row().width('100%').height(this.panel === '候选' ? 0 : HEADER_HEIGHT).hitTestBehavior(HitTestMode.Transparent)
        .gesture(PanGesture({ direction: PanDirection.All, distance: 40 })
          .onActionEnd((event: GestureEvent) => {
            const dx = event.offsetX
            const dy = event.offsetY
            if (dy > 100 && dy > Math.abs(dx) * 1.2) session.hide()
            else if (Math.abs(dx) > 80 && Math.abs(dx) > Math.abs(dy) * 1.4) this.onStep(dx < 0 ? 1 : -1)
          }))
    }.height(this.headerHeight()).width('100%')
      // [hfix] 量化写 @State：无条件赋值在浮点抖动下反复触发重排→新
      // area→再写，形成自反馈（与 Candidates.trackWidth / 拖动框同口径，
      // 差异 <1vp 直接跳过）。
      .onAreaChange((_old: Area, area: Area) => {
        const w: number = Number(area.width)
        if (Number.isFinite(w) && Math.abs(w - this.headerWidth) >= 1) this.headerWidth = w
      })
  }
}

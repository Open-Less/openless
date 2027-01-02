import { curves } from '@kit.ArkUI'
import { imeStorage, inputSession as session } from '../../inputmethod/InputSession'
import { raisedExtensionHeight, panelLayout } from '../../inputmethod/PanelLayout'
import { ImeTheme } from '../../inputmethod/ImeTheme'
import { ImeToolIcon } from './ImeToolIcon'
import { ImeMetrics } from './ImeMetrics'
import { IME_TOOLBAR_SLOTS, imeTool, imeToolLabel } from '../../inputmethod/ImeTools'
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables'
import { areaWidthVp, clampCaretX, pinyinAdvance, pinyinDisplayMap, lockedPinyinMap, PinyinDisplayMap } from '../../inputmethod/PanelPresentation'
import { CANDIDATE_HEIGHT, HEADER_HEIGHT, PREEDIT_HEIGHT } from '../../inputmethod/KeyboardMetrics'
import type { LiveRow } from '../../imeactor/ImeLiveController'
import { InputMethodExtensionContext } from '@kit.IMEKit'
import { HarmonyImeLiveDecoder } from '../../imeactor/HarmonyImeLiveDecoder'

interface CandidateItem {
  text: string
  index: number
  columns?: number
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
  private stripScroller: Scroller = new Scroller()
  private previousStripLabels: CandidateItem[] = []
  private previousBaseCount: number = 0
  private lastComposition: string = ''
  @Link panel: string
  expanded: boolean = false
  @Prop expandedRowHeight: number = 46
  scroller?: Scroller
  @LocalStorageProp('actorActive') @Watch('candidateSourceChanged') live: boolean = false
  @LocalStorageLink('actorRows') @Watch('candidateSourceChanged') rows: LiveRow[] = []
  @LocalStorageProp('candidateSize') candidateSize: number = 1
  @LocalStorageProp('candidates') @Watch('candidateSourceChanged') words: string[] = []
  @LocalStorageProp('candidatesLoading') @Watch('loadingChanged') loading: boolean = false
  @LocalStorageProp('englishCandidates') @Watch('candidateSourceChanged') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('preedit') @Watch('compositionChanged') composition: string = ''
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false
  @LocalStorageProp('expandedFilterPrefix') lockedPrefix: string = ''
  @LocalStorageProp('expandedFilterCandidates') lockedRows: string[] = []
  @LocalStorageProp('expandedSingleOnly') @Watch('singleModeChanged') singleOnly: boolean = false
  @State private trackWidth: number = 0
  @State private pressedIndex: number = -1
  // Touch-up selection: a plain tap picks the candidate. Keep a short movement
  // allowance for finger jitter, while any actual scroll drag cancels the tap.
  private downId: number = -1
  private downX: number = 0
  private downY: number = 0
  private dragged: boolean = false
  private downAt: number = 0
  private chosenAt: number = 0
  // Set on any real drag/cancel: the click ArkUI still synthesizes on
  // touch-up must not select whatever chip slid under the finger.
  private suppressedClickAt: number = 0
  // Press identity snapshot taken on Down: the candidate index plus the
  // candidate text at that index in the list snapshot at press time.
  // Up / the synthesized click revalidate both against the current list;
  // cleared on every terminal path (up, cancel, drag, multi-touch end,
  // scroll takeover, resetStrip) so no candidate text survives a press.
  private downCandidateText: string = ''
  private downLive: boolean = false
  private downRow?: LiveRow
  private menuGeneration: number = 0
  private pendingMenu?: number
  private pressEpoch: number = 0
  // One-shot rejection armed when a press's identity no longer matches the
  // current list (or the round was cancelled); consumed by the next
  // chooseFromClick so the synthesized click cannot select the stale chip.
  private pressRejected: boolean = false
  private pressRejectedAt: number = 0
  // Multi-touch: a second finger must never hijack the first finger's tap
  // anchor. Once a second distinct touch lands, the whole round is
  // cancelled until every tracked finger lifts; the next fresh press is a
  // normal tap again.
  private activeIds: number[] = []
  private roundCancelled: boolean = false
  // Scroll offset at press time, so a strip scroll that takes over the
  // gesture (the pressed chip then never sees Move/Up) can be told apart
  // from finger jitter that never moved the content.
  private downScrollX: number = 0
  private downScrollY: number = 0
  private baseLabels(): string[] {
    if (this.live) return this.rows.map((r: LiveRow) => session.actorCandidateLabel(r))
    if (!this.chinese && this.english.length > 0) return this.english
    return this.words
  }
  private clearPressIdentity(): void {
    this.pressedIndex = -1
    this.downCandidateText = ''
    this.downLive = false
    this.downRow = undefined
  }
  private isHanText(text: string): boolean {
    // Unified_Ideograph, not a contiguous block range: 0x3400-0x9FFF also
    // covers U+4DC0 (hexagram), and a wide supplementary range would cover
    // unassigned holes such as U+2EE60 after Extension I. The u flag makes
    // test() see whole scalar values, so emoji and lone surrogates fail.
    return text.length > 0 && Array.from(text).every((ch: string) => /^\p{Unified_Ideograph}$/u.test(ch))
  }
  // 单字 mode keeps only the selectable single Chinese characters themselves.
  // Rows that are controls or partial-consumption segments (live ids '0',
  // 'segment:*', 'page:*', 'clip*', 'suggestion:*', 'prediction', 'glide',
  // 'clear_recall'/'delete_recall', 't9:*') never present as plain multi-Han
  // candidates, so they stay untouched; the underlying row/index/text and
  // its authority gate are never rewritten by this display-only filter.
  private isSingleHanCandidate(index: number, text: string): boolean {
    if (!this.isHanText(text) || Array.from(text).length !== 1) return false
    if (this.live) {
      const id = this.rows[index]?.id ?? ''
      if (id === '0' || id.startsWith('segment:')) return true
      return /^(\d+)$/.test(id)
    }
    return true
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
        if (this.live && this.rows[i].id.startsWith('segment:rail:')) {
          const units = this.rows[i].id.startsWith('segment:rail:first:') ? 1 : this.lockedPrefix.split("'").length
          if (Array.from(text).length !== units) continue
        } else if (this.live || session.nativeRail() || this.lockedRows.length > 0) {
          if (!this.lockedRows.includes(text)) continue
        } else {
          if (!this.isHanText(text)) continue
          if (this.lockedPrefix.includes("'")) {
            const segments = this.lockedPrefix.split("'").filter((s: string) => s.length > 0).length
            if (Array.from(text).length > segments) continue
          } else if (Array.from(text).length > 1) continue
        }
      }
      if (this.expanded && this.singleOnly && this.chinese && !this.isSingleHanCandidate(i, text)) continue
      out.push({ text: text, index: i })
    }
    return out
  }
  private resetStrip(): void {
    this.menuGeneration++
    this.downId = -1
    this.activeIds = []
    this.roundCancelled = false
    this.dragged = false
    this.suppressedClickAt = Date.now()
    this.clearPressIdentity()
    this.pressRejected = false
    this.pressRejectedAt = 0
    this.stripScroller.scrollTo({ xOffset: 0, yOffset: 0 })
    // The expanded grid scrolls on the injected scroller, not the strip one:
    // reset it too, or the last composition's offset survives a source change.
    if (this.expanded && this.scroller) this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
  }
  private singleModeChanged(): void {
    if (!this.expanded || !this.chinese) return
    // The filtered grid has new hit targets even when the source is unchanged.
    this.resetStrip()
    if (this.loading) return
    this.previousStripLabels = this.snapshotLabels(this.visibleLabels())
    this.previousBaseCount = this.baseLabels().length
  }
  private snapshotLabels(items: CandidateItem[]): CandidateItem[] {
    return items.map((item: CandidateItem): CandidateItem => ({ text: item.text, index: item.index }))
  }
  aboutToAppear(): void {
    // Watches fire only on changes after mount, so a component mounted with
    // candidates already present must seed its settled snapshot here;
    // otherwise the first true clear has no previous labels to compare.
    this.previousStripLabels = this.snapshotLabels(this.visibleLabels())
    this.previousBaseCount = this.baseLabels().length
  }
  private loadingChanged(): void {
    if (this.loading) return
    // Loading end is itself a source-settling event: re-evaluate against the
    // snapshot preserved through the loading blank window. If the source is
    // still empty this collapses; if it refilled, this settles the snapshot.
    this.candidateSourceChanged()
  }
  private candidateSourceChanged(): void {
    // Loading blank window: upstream cleared the source temporarily while
    // refilling. Preserve the settled snapshot and scroll position; the
    // loading-end watch re-evaluates once loading settles.
    if (this.loading) return
    const next = this.visibleLabels()
    const previous = this.previousStripLabels
    const previousBaseCount = this.previousBaseCount
    const isAppend = next.length >= previous.length && previous.every((item: CandidateItem, index: number) =>
      item.index === next[index].index && item.text === next[index].text)
    if (previous.length > 0 && !isAppend) this.resetStrip()
    this.previousStripLabels = this.snapshotLabels(next)
    const baseCount = this.baseLabels().length
    this.previousBaseCount = baseCount
    // Collapse the expanded panel only when the active source is truly gone:
    // visible-empty alone (filter probe, single-Han filter) with a non-empty
    // base keeps the panel, and non-candidate panels are never touched.
    // previousBaseCount keeps a filter-then-clear sequence detectable even
    // after the visible snapshot has already emptied under the filter.
    if (this.expanded && this.panel === '候选' &&
      (previous.length > 0 || previousBaseCount > 0) && next.length === 0 && baseCount === 0) {
      this.panel = ''
    }
  }
  private compositionChanged(): void {
    if (this.lastComposition !== this.composition) this.resetStrip()
    this.lastComposition = this.composition
  }
  private choose(i: number, text: string): void {
    // Re-read the editor at dispatch. A background page fetch alone does not
    // revoke visible candidates; the session still checks row/handle identity.
    if (imeStorage.get<boolean>('connected') !== true || imeStorage.get<boolean>('actorBlocked') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<boolean>('writeInFlight') || imeStorage.get<boolean>('voiceHolding') ||
      imeStorage.get<string>('voicePhase') !== 'idle') return
    // Debounce at the single entry point: every chip binds both onTouch(Up)
    // and onClick to choose(), and the touch path alone cannot guard clicks.
    const now = Date.now()
    if (now - this.chosenAt < 350) return
    // A stale slot must not dismiss the panel or debounce the next valid tap.
    const row = this.live ? imeStorage.get<LiveRow[]>('actorRows')?.[i] : undefined
    if (this.live && (!row || session.actorCandidateLabel(row) !== text)) return
    this.chosenAt = now
    if (row) {
      session.selectActorCandidate(row)
    } else if (!this.chinese && this.english.includes(text)) {
      session.englishCandidate(i, text)
    } else session.selectCandidate(i, text)
    this.panel = ''
  }
  private removeActive(id: number): void {
    this.activeIds = this.activeIds.filter((active: number) => active !== id)
  }
  aboutToDisappear(): void {
    this.menuGeneration++
  }
  private async candidateMenu(row: LiveRow, index: number, title: string): Promise<void> {
    const token = ++this.menuGeneration
    const epoch = this.pressEpoch
    if (epoch !== (imeStorage.get<number>('touchEpoch') ?? 0) || !session.canActOnCandidate(row)) return
    this.pendingMenu = token
    try {
      const result = await this.getUIContext().getPromptAction().showActionMenu({
        title: title,
        buttons: [{ text: '置顶', color: '#2563EB' }, { text: '取消置顶', color: '#2563EB' },
          { text: '降低排序', color: '#2563EB' }, { text: '屏蔽', color: '#D92D20' }]
      })
      const actions = ['pin', 'unpin', 'lower', 'block']
      if (token !== this.menuGeneration || !this.live || epoch !== (imeStorage.get<number>('touchEpoch') ?? 0) ||
        imeStorage.get<LiveRow[]>('actorRows')?.[index] !== row || session.actorCandidateLabel(row) !== title ||
        !session.canActOnCandidate(row) || !actions[result.index]) return
      session.actorCandidateAction(row, actions[result.index])
    } catch (_) { /* Dismissal must not fall through to a normal selection. */ }
    finally {
      if (this.pendingMenu === token) {
        this.pendingMenu = undefined
        if (token === this.menuGeneration) this.suppressedClickAt = Date.now()
      }
    }
  }
  private touch(e: TouchEvent, i: number, text: string): void {
    if (e.type === TouchType.Down || e.type === TouchType.Cancel) this.menuGeneration++
    const p = e.changedTouches[0]
    // A Scroll takeover can leave only a foreign pointer or an empty Cancel.
    // Retire the owner before a late Up or a synthetic click can select.
    const contactCount = e.touches?.length ?? 0
    if ((!p && e.type === TouchType.Cancel) ||
      (this.downId >= 0 && (e.type === TouchType.Move || e.type === TouchType.Up) &&
        (!p || p.id !== this.downId || contactCount > 1 || e.changedTouches.length > 1))) {
      this.downId = -1
      this.activeIds = []
      this.roundCancelled = false
      this.dragged = false
      this.pressRejected = true
      this.pressRejectedAt = Date.now()
      this.suppressedClickAt = this.pressRejectedAt
      this.clearPressIdentity()
      return
    }
    if (!p) return
    if (e.type === TouchType.Down) {
      // A dragged round whose only finger has already lifted (the chip
      // missed its Up) is dead: a new Down is a fresh press. A second
      // finger landing while the first is still tracked is multi-touch.
      const staleRound = this.dragged && !this.roundCancelled && this.downId >= 0 && p.id !== this.downId &&
        this.activeIds.length === 0
      const multi = contactCount > 1 || e.changedTouches.length > 1 ||
        (this.downId >= 0 && p.id !== this.downId && !staleRound) ||
        (this.roundCancelled && this.activeIds.length > 0 && Date.now() - this.suppressedClickAt <= 400)
      if (multi) {
        for (let k = 0; k < e.changedTouches.length; k++) {
          const id = e.changedTouches[k].id
          if (!this.activeIds.includes(id)) this.activeIds.push(id)
        }
        this.roundCancelled = true
        this.pressedIndex = -1
        this.downId = -1
        this.dragged = false
        // Do not overwrite the first finger's identity snapshot here; the
        // round is rejected instead and the snapshot is cleared when the
        // round ends (last Up/Cancel, scroll takeover, or resetStrip).
        this.pressRejected = true
        this.pressRejectedAt = Date.now()
        this.suppressedClickAt = Date.now()
        return
      }
      if (this.downId >= 0 && p.id === this.downId) return
      this.activeIds = [p.id]
      this.roundCancelled = false
      this.downId = p.id
      this.downX = p.x
      this.downY = p.y
      this.downAt = Date.now()
      this.pressEpoch = imeStorage.get<number>('touchEpoch') ?? 0
      this.dragged = false
      this.pressRejected = false
      this.pressedIndex = i
      this.downCandidateText = this.baseLabels()[i] ?? text
      this.downLive = this.live
      // Compare the same storage objects used by choose, not UI wrappers.
      this.downRow = this.live ? imeStorage.get<LiveRow[]>('actorRows')?.[i] : undefined
      const activeScroller = this.expanded && this.scroller ? this.scroller : this.stripScroller
      const offset = activeScroller.currentOffset()
      this.downScrollX = offset.xOffset
      this.downScrollY = offset.yOffset
    } else if (e.type === TouchType.Move) {
      if (this.roundCancelled) {
        this.suppressedClickAt = Date.now()
        this.clearPressIdentity()
        return
      }
      if (p.id === this.downId && Math.abs(p.x - this.downX) + Math.abs(p.y - this.downY) > 16) {
        this.dragged = true
        this.suppressedClickAt = Date.now()
        this.clearPressIdentity()
      }
    } else if (e.type === TouchType.Up) {
      this.removeActive(p.id)
      if (this.roundCancelled) {
        this.suppressedClickAt = Date.now()
        this.clearPressIdentity()
        this.dragged = false
        if (this.activeIds.length === 0) this.roundCancelled = false
        return
      }
      if (p.id !== this.downId) return
      const moved = Math.abs(p.x - this.downX) + Math.abs(p.y - this.downY)
      const dragged = this.dragged || moved > 16
      this.downId = -1
      this.dragged = false
      const pressed = this.pressedIndex
      const pressedText = this.downCandidateText
      const heldRow = this.downRow
      const sourceChanged = this.pressEpoch !== (imeStorage.get<number>('touchEpoch') ?? 0) ||
        this.downLive !== this.live || (this.live &&
        (!this.downRow || this.downRow !== imeStorage.get<LiveRow[]>('actorRows')?.[pressed]))
      this.clearPressIdentity()
      if (dragged || sourceChanged) {
        this.suppressedClickAt = Date.now()
        this.pressRejected = true
        this.pressRejectedAt = Date.now()
        return
      }
      // Revalidate the press identity against the current list: the same
      // node may have been rebound between Down and Up. Any mismatch
      // (index moved, text changed, out of range, list cleared) rejects
      // this press and arms one-shot suppression of the synthesized click.
      const current = this.baseLabels()
      if (pressed < 0 || i !== pressed || text !== pressedText || current[pressed] !== pressedText || current[i] !== pressedText) {
        this.suppressedClickAt = Date.now()
        this.pressRejected = true
        this.pressRejectedAt = Date.now()
        return
      }
      if (heldRow && Date.now() - this.downAt >= 500) {
        this.pressRejected = true
        this.suppressedClickAt = Date.now()
        this.pressRejectedAt = this.suppressedClickAt
        this.candidateMenu(heldRow, i, text)
        return
      }
      this.choose(i, text)
    } else if (e.type === TouchType.Cancel) {
      this.removeActive(p.id)
      if (this.roundCancelled) {
        this.suppressedClickAt = Date.now()
        this.clearPressIdentity()
        this.dragged = false
        if (this.activeIds.length === 0) this.roundCancelled = false
        return
      }
      this.downId = -1
      this.dragged = false
      this.suppressedClickAt = Date.now()
      this.pressRejected = true
      this.pressRejectedAt = Date.now()
      this.clearPressIdentity()
    }
  }
  // Container-level bookkeeping: when the Scroll takes over a drag, the
  // pressed chip never receives its Up, so the Scroll's own bubbled touch
  // stream is what retires the round. Selection stays in touch(); this
  // only clears tracking (and arms click suppression for the click that
  // the takeover synthesizes on lift-off).
  private trackTouch(e: TouchEvent): void {
    const p = e.changedTouches[0]
    if (!p) return
    if (e.type === TouchType.Down) {
      if (!this.activeIds.includes(p.id)) this.activeIds.push(p.id)
      return
    }
    if (e.type !== TouchType.Up && e.type !== TouchType.Cancel) return
    this.removeActive(p.id)
    if (this.activeIds.length === 0 && (this.roundCancelled || this.dragged)) {
      this.suppressedClickAt = Date.now()
      this.roundCancelled = false
      this.dragged = false
      this.downId = -1
      this.clearPressIdentity()
    }
  }
  // Scroll takeover: once the content actually moved under a held finger,
  // that finger's release must not select whatever slid beneath it. Only
  // an active press counts, so programmatic scrolls (reset, paging) and
  // finger jitter that never scrolled the strip are unaffected.
  private scrollMoved(): void {
    if (this.downId < 0 && !this.roundCancelled) return
    const activeScroller = this.expanded && this.scroller ? this.scroller : this.stripScroller
    const offset = activeScroller.currentOffset()
    if (Math.abs(offset.xOffset - this.downScrollX) + Math.abs(offset.yOffset - this.downScrollY) <= 16) return
    this.dragged = true
    this.suppressedClickAt = Date.now()
    this.clearPressIdentity()
  }
  // Click entry point distinct from the touch(Up) path: a real tap selects
  // via touch(); a click synthesized by ArkUI on touch-up after a scroll
  // drag, a multi-touch round, or a cancel (or while the strip is still
  // flinging) must never select whatever slid under the finger. Every
  // such path refreshes suppressedClickAt as it goes, so the timestamp
  // alone gates the synthesized click; accessibility (non-touch)
  // activation outside that short window still selects.
  private accessibleChoice(action: AccessibilityAction, i: number, text: string): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK) return AccessibilityActionInterceptResult.ACTION_CONTINUE
    this.chooseFromClick(i, text)
    return AccessibilityActionInterceptResult.ACTION_INTERCEPT
  }
  private chooseFromClick(i: number, text: string, source?: SourceType): void {
    // Touch Up already owns selection. A delayed synthesized click has no
    // press identity, even after the normal debounce window has expired.
    if (source !== undefined && source === SourceType.TouchScreen) return
    if (this.downId >= 0 || this.baseLabels()[i] !== text) return
    if (this.pendingMenu !== undefined && this.pendingMenu === this.menuGeneration) return
    // Consume a one-shot press rejection first: the click synthesized by
    // the rejected/cancelled press must not select. A stale flag whose
    // synthesized click never arrived expires with the same 400ms window
    // so a later pure accessibility click is not stuck behind it.
    if (this.pressRejected) {
      this.pressRejected = false
      if (Date.now() - this.pressRejectedAt <= 400) return
    }
    if (Date.now() - this.suppressedClickAt < 400) return
    this.choose(i, text)
  }
  private fontVp(): number {
    return [16, 18.5, 22][this.candidateSize] || 18.5
  }
  // Full-width CJK counts as one advance, Latin as ~0.55. Mirrors the Android text
  // measurement used to decide that a label can no longer fit a single cell.
  private natural(text: string): number {
    let units = 0
    for (let i = 0; i < text.length; i++) units += text.charCodeAt(i) >= 0x2E80 ? 1 : 0.55
    return units * this.fontVp() + (this.expanded ? 12 : 20)
  }
  private cell(): number {
    if (this.trackWidth <= 0) return 72
    // A single Han character sets the minimum; longer words already span cells.
    const minimum = Math.max(40, this.fontVp() + 16)
    const columns = Math.max(1, Math.min(6, Math.floor(this.trackWidth / minimum)))
    return this.trackWidth / columns
  }
  private spanWidth(text: string): number {
    const unit = this.cell()
    const span = Math.ceil((this.natural(text) + 4) / unit)
    return this.trackWidth > 0 ? Math.min(this.trackWidth, unit * span) : unit
  }
  // On tall panels, give short lists room without adding another page.
  private compactColumns(items: CandidateItem[]): number {
    const count = items.length
    if (this.expandedRowHeight < 60 || this.trackWidth <= 0 || count < 3 || count > 24) return 0
    const columns = Math.max(3, Math.ceil(count / 6))
    const limit = Math.round(this.trackWidth / this.cell())
    if (columns >= limit || items.some((item: CandidateItem): boolean => this.spanWidth(item.text) > this.cell())) return 0
    return count % columns === 1 && count % (columns + 1) !== 1 ? columns + 1 : columns
  }
  private gridItems(): CandidateItem[] {
    const items = this.visibleLabels()
    const columns = this.compactColumns(items)
    if (columns) {
      for (const item of items) item.columns = columns
    }
    return items
  }
  private gridWidth(item: CandidateItem): number {
    return item.columns ? this.trackWidth / item.columns : this.spanWidth(item.text)
  }
  private gridMaxWidth(item: CandidateItem): number {
    const base = this.gridWidth(item)
    // A neighbour needs at least one cell. Allow half the remaining
    // space so a pair of unequal spans can still fill the entire row.
    return base + Math.max(0, this.trackWidth - base - this.cell()) / 2
  }
  private wide(text: string): boolean {
    return this.trackWidth > 0 && this.natural(text) > this.trackWidth - 4
  }
  // Let each label keep its natural width with no viewport ceiling: an
  // over-long sentence candidate keeps its full natural width and the
  // horizontal strip scrolls so its tail can be read, instead of being
  // clamped to the viewport and ellipsized. Selection still uses the
  // original candidate index/text (identity is in choose(), not display).
  private chipWidth(item: CandidateItem): number {
    const width = Math.ceil(this.natural(item.text)) + (item.index === 0 ? 14 : 2)
    return Math.max(42, width)
  }
  @Builder chip(item: CandidateItem) {
    Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(item.index === 0 ? $r('app.color.ime_choice_highlight') : ImeTheme.label)
      .textAlign(TextAlign.Center).accessibilityText(item.text)
      .onClick((e: ClickEvent) => this.chooseFromClick(item.index, item.text, e.source))
      .onAccessibilityActionIntercept((a: AccessibilityAction) => this.accessibleChoice(a, item.index, item.text))
      .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
      .height(34).width(this.chipWidth(item)).flexShrink(0).padding({ left: 10, right: 10 })
      .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(item.index === 0 || this.pressedIndex === item.index ? ImeTheme.key : Color.Transparent).borderRadius(8)
      .shadow(this.pressedIndex === item.index
        ? { radius: 5, color: ImeTheme.shadow, offsetX: 0, offsetY: 2 }
        : { radius: 0, color: Color.Transparent, offsetX: 0, offsetY: 0 })
      .scale({ x: this.pressedIndex === item.index && !this.reducedMotion ? 0.97 : 1, y: this.pressedIndex === item.index && !this.reducedMotion ? 0.97 : 1 })
      .animation({ duration: this.reducedMotion ? 0 : 180,
        curve: this.pressedIndex === item.index ? Curve.EaseOut : curves.springMotion(0.36, 0.78) })
  }
  @Builder items() {
    ForEach(this.gridItems(), (item: CandidateItem) => {
      if (this.expanded) {
        if (this.wide(item.text)) {
          // A long sentence owns its whole row: no ellipsis, wraps onto as many lines as needed.
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(ImeTheme.label)
            .border({ width: { right: 0.5, bottom: 0.5 }, color: ImeTheme.separator })
            .textAlign(TextAlign.Center).accessibilityText(item.text)
            .onClick((e: ClickEvent) => this.chooseFromClick(item.index, item.text, e.source))
            .onAccessibilityActionIntercept((a: AccessibilityAction) => this.accessibleChoice(a, item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width('100%').constraintSize({ minHeight: this.expandedRowHeight })
            .padding({ left: 5, right: 5, top: 6, bottom: 6 })
        } else {
          Text(item.text).fontSize(`${this.fontVp()}vp`).fontColor(ImeTheme.label)
            .border({ width: { right: 0.5, bottom: 0.5 }, color: ImeTheme.separator })
            .textAlign(TextAlign.Center).accessibilityText(item.text)
            .onClick((e: ClickEvent) => this.chooseFromClick(item.index, item.text, e.source))
            .onAccessibilityActionIntercept((a: AccessibilityAction) => this.accessibleChoice(a, item.index, item.text))
            .onTouch((e: TouchEvent) => this.touch(e, item.index, item.text))
            .width(this.gridWidth(item)).flexGrow(1)
            .constraintSize({ maxWidth: this.gridMaxWidth(item) })
            .height(this.expandedRowHeight).padding({ left: 5, right: 5 })
            .maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        }
      }
    }, (item: CandidateItem) => `${item.columns || 0}:${item.index}:${item.text}`)
  }
  build() {
    Scroll(this.expanded ? this.scroller : this.stripScroller) {
      if (this.expanded) {
        Flex({ wrap: FlexWrap.Wrap, alignItems: ItemAlign.Center }) { this.items() }.width('100%')
      } else {
        Row({ space: 2 }) {
          ForEach(this.visibleLabels(), (item: CandidateItem) => { this.chip(item) },
            (item: CandidateItem) => `${item.index}:${item.text}`)
          // Half-viewport tail: the last candidate can reach the left-hand
          // resting position instead of stopping a full viewport short.
          Blank().width(Math.max(0, this.trackWidth / 2 - 4)).height(1)
        }.height('100%')
      }
    }.scrollable(this.expanded ? ScrollDirection.Vertical : ScrollDirection.Horizontal)
    .onDidScroll(() => this.scrollMoved())
    .onTouch((e: TouchEvent) => this.trackTouch(e))
    .enablePaging(false)
    .edgeEffect(EdgeEffect.Spring)
    .align(Alignment.TopStart).scrollBar(BarState.Off).width('100%').height('100%')
      .onAreaChange((_previous: Area, current: Area) => {
        this.trackWidth = areaWidthVp(current.width, (px: number): number => this.getUIContext().px2vp(px))
      })
    .onReachEnd(() => { if (!this.live) session.loadMoreCandidates() })
  }
}

@Component
export struct ImeExpandedCandidates {
  @Link panel: string
  @LocalStorageProp('imeReducedMotion') reducedMotion: boolean = false
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('expandedFilterPrefix') locked: string = ''
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageLink('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('t9Queries') queries: string[] = []
  @State private t9Lock: string = ''
  @LocalStorageProp('expandedSingleOnly') singleOnly: boolean = false
  @LocalStorageProp('chinese') chinese: boolean = true
  private scroller: Scroller = new Scroller()
  private syllableScroller: Scroller = new Scroller()
  private probe?: HarmonyImeLiveDecoder
  private filterRevision: number = 0
  aboutToDisappear(): void {
    this.filterRevision++
    this.probe?.close()
    if (this.locked || this.singleOnly) session.expandedFilter(this.draft, null)
  }
  private filter(prefix: string | null): void {
    if (this.locked || prefix) this.syllableScroller.scrollTo({ xOffset: 0, yOffset: 0 })
    this.scroller.scrollTo({ xOffset: 0, yOffset: 0 })
    // Don't offer the previous probe's rows while the next decode is pending.
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[])
    const revision = ++this.filterRevision
    session.expandedFilter(this.draft, prefix)
    if (this.live || session.nativeRail() || !prefix) return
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
    // New input (including the first keystroke into an empty draft and any
    // change while expanded, e.g. backspace) resets the single-Han toggle
    // to 全部. T9 syllable locks reset alongside it via filter(null).
    if (this.locked || this.singleOnly) this.filter(null)
  }
  private t9Options(): string[] {
    if (!this.live) return this.queries
    return this.rows.filter((row: LiveRow) => row.id.startsWith('t9:')).map((row: LiveRow) => row.text)
  }
  private chooseT9(text: string): void {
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
    return this.afterPath(this.locked)
  }
  private afterPath(path: string): string {
    // Rime displays syllable gaps as spaces. Normalize only for the rail;
    // the decoder verifies the original preedit against its live source.
    const spelling = this.draft.toLowerCase().replace(/^[\u3400-\u9fff\s’']+/, '').replace(/[\s’']+/g, "'").replace(/ü/g, 'v')
    if (!path) return spelling
    const rest = pinyinRemainder(spelling, path, session.nativeRail())
    return rest === null ? spelling : rest
  }
  private parentPath(): string {
    return this.locked.slice(0, Math.max(0, this.locked.lastIndexOf("'")))
  }
  // At the end, keep the final syllable editable instead of hiding its list.
  private prefixes(): string[] {
    const spelling = this.remaining() || this.afterPath(this.parentPath())
    return pinyinBoundaries(spelling, session.nativeRail())
  }
  private selectedPrefix(prefix: string): boolean {
    return !!this.locked && !this.remaining() && this.locked.slice(this.locked.lastIndexOf("'") + 1) === prefix
  }
  private showLeftRail(): boolean {
    return this.t9Options().length > 0 || this.prefixes().length > 0
  }
  private choosePrefix(prefix: string): void {
    if (session.nativeRail() && imeStorage.get<boolean>('pendingCommit')) return
    const base = this.remaining() ? this.locked : this.parentPath()
    const next = base ? `${base}'${prefix}` : prefix
    if (next !== this.locked || session.canRetryRail(next)) this.filter(next)
  }
  private undoPrefix(): void {
    if (session.nativeRail() && imeStorage.get<boolean>('pendingCommit')) return
    const parent = this.parentPath()
    this.filter(parent ? parent : null)
  }
  private railBackspace(): void {
    if (this.locked) this.undoPrefix()
    else session.backspace()
  }
  @State private viewportHeight: number = 276
  private candidatePitch(): number {
    return Math.max(40, this.viewportHeight / 6)
  }
  private page(direction: number): void {
    // A filtered grid can already fit on screen. A clamped scroll then emits
    // no new reach-end event. The session guards loading, scope and exhaustion.
    if (direction > 0 && this.scroller.isAtEnd()) {
      session.loadMoreCandidates()
      return
    }
    // Read the clamped viewport after swipes and edge hits, not the last request.
    const current = this.scroller.currentOffset()?.yOffset ?? 0
    const pitch = this.candidatePitch()
    const rows = Math.max(1, Math.floor(this.viewportHeight / pitch + 0.000001))
    this.scroller.scrollTo({ xOffset: 0, yOffset: Math.max(0, current + direction * pitch * rows),
      animation: this.reducedMotion ? false : { duration: 160, curve: Curve.EaseOut } })
  }
  @Builder railIcon(icon: Resource, name: string, action: () => void) {
    Stack({ alignContent: Alignment.Center }) {
      SymbolGlyph(icon).fontSize('24vp').fontColor([ImeTheme.label]).accessibilityLevel('no')
    }.width('100%').layoutWeight(1).backgroundColor(ImeTheme.functionKey).borderRadius(8)
      .accessibilityGroup(true).accessibilityText(name).onClick(() => action())
  }
  // Only the action rail should stretch. A short spelling list stays at the top.
  @Builder spellingButton(text: string, selected: boolean, action: () => void) {
    Text(text).fontSize('19vp').minFontSize('12vp').maxFontSize('19vp').fontColor(selected ? $r('app.color.ime_choice_highlight') : ImeTheme.label)
      .textAlign(TextAlign.Center).width('100%').height(this.candidatePitch()).maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(selected ? ImeTheme.separator : Color.Transparent)
      .onClick(() => action())
  }
  @Builder leftRail() {
    Scroll(this.syllableScroller) {
      Column() {
        if (this.t9Options().length > 0) {
          ForEach(this.t9Options(), (text: string) => {
            this.spellingButton(text, this.live ? this.t9Lock === text : this.draft === text, () => this.chooseT9(text))
          }, (text: string) => `t9:${text}`)
        } else {
          ForEach(this.prefixes(), (prefix: string) => {
            this.spellingButton(prefix, this.selectedPrefix(prefix), () => this.choosePrefix(prefix))
          }, (prefix: string) => `prefix:${this.locked}:${prefix}`)
        }
      }.width('100%')
    }.width('15%').constraintSize({ minWidth: 48 }).height('100%').scrollable(ScrollDirection.Vertical)
      .align(Alignment.TopStart).scrollBar(BarState.Off).backgroundColor(ImeTheme.functionKey).borderRadius(8).clip(true)
  }
  @Builder rightRail() {
    Column({ space: 6 }) {
      Text(this.chinese ? '返回' : 'Back').fontSize('18vp').fontColor(ImeTheme.label)
        .textAlign(TextAlign.Center).width('100%').layoutWeight(1).maxLines(1)
        .backgroundColor(ImeTheme.functionKey).borderRadius(8).onClick(() => { this.panel = '' })
      this.railIcon($r('sys.symbol.delete_left'), this.chinese ? '退格' : 'Delete', () => this.railBackspace())
      if (this.chinese) {
        Row() {
          Text('全').fontSize(this.singleOnly ? '13vp' : '19vp').fontColor(this.singleOnly ? ImeTheme.secondary : ImeTheme.label)
          Text('/').fontSize('13vp').fontColor(ImeTheme.secondary)
          Text('单').fontSize(this.singleOnly ? '19vp' : '13vp').fontColor(this.singleOnly ? ImeTheme.label : ImeTheme.secondary)
        }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center).backgroundColor(ImeTheme.functionKey).borderRadius(8)
          .accessibilityGroup(true).accessibilityText(this.singleOnly ? '当前仅单字，切换至全部候选' : '当前全部候选，切换至仅单字')
          .onClick(() => session.expandedToggleMode())
      }
      Column({ space: 6 }) {
        this.railIcon($r('sys.symbol.arrow_up'), this.chinese ? '上翻' : 'Page up', () => this.page(-1))
        this.railIcon($r('sys.symbol.arrow_down'), this.chinese ? '下翻' : 'Page down', () => this.page(1))
      }.width('100%').layoutWeight(2)
    }.width('15%').constraintSize({ minWidth: 48 }).height('100%')
  }
  build() {
    Row({ space: 6 }) {
      if (this.showLeftRail()) this.leftRail()
      Column() { Candidates({ panel: $panel, expanded: true, expandedRowHeight: this.candidatePitch(), scroller: this.scroller }) }
        .layoutWeight(1).height('100%').backgroundColor(ImeTheme.key).borderRadius(8).clip(true)
        .onAreaChange((_old: Area, area: Area) => {
          const height = areaWidthVp(area.height, (px: number): number => this.getUIContext().px2vp(px))
          if (height > 0) this.viewportHeight = height
        })
      this.rightRail()
    }.width('100%').height('100%').padding({ top: 4 }).backgroundColor(ImeTheme.keyboard)
  }
}

@Component
export struct ImeHeaderBar {
  @Prop toolSection: number = 0
  @LocalStorageProp('imeReducedMotion') toolReducedMotion: boolean = false
  openToolSection: (index: number) => void = () => {}
  @Link panel: string
  @Link raisedPanel: string
  @Prop raiseHeight: number = 0
  private headerHeight(): number { return this.panel === '候选' ? 0 : HEADER_HEIGHT }
  @LocalStorageProp('preedit') @Watch('compositionChanged') draft: string = ''
  @LocalStorageProp('draftCursor') @Watch('cursorChanged') cursor: number = -1
  @LocalStorageProp('expandedFilterPrefix') @Watch('compositionChanged') manualPath: string = ''
  @LocalStorageProp('actorActive') live: boolean = false
  @LocalStorageProp('actorRows') rows: LiveRow[] = []
  @LocalStorageProp('candidates') words: string[] = []
  @LocalStorageProp('englishCandidates') english: string[] = []
  @LocalStorageProp('chinese') chinese: boolean = true
  @LocalStorageProp('otpSuggestion') otp: string = ''
  // Only the open tool pager accepts horizontal steps. Keyboard modes and
  // pinned actions require explicit taps; a downward drag still dismisses.
  onStep: (direction: number) => void = (direction: number) => {}
  @Builder
  private collapseMark(tint: Resource, size: number) {
    // Centre 16 × 8 vp of ink without shrinking the surrounding hit area.
    Path().width(24).height(24)
      .commands(scaleHeaderPathCommands('M4 8 L12 16 L20 8', this.getUIContext().vp2px(1)))
      .stroke(tint).strokeWidth(2).strokeLineCap(LineCapStyle.Round)
      .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
      .scale({ x: size / 38, y: size / 38 })
  }

  @Builder brand() {
    if (this.panel === '剪贴板') {
      // Clipboard only needs a back button.
      Path().width(30).height(30)
        .commands(scaleHeaderPathCommands('M19.7 5.8 L10.5 15 L19.7 24.2', this.getUIContext().vp2px(1)))
        .stroke(ImeTheme.label).strokeWidth(3).strokeLineCap(LineCapStyle.Round)
        .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
    } else {
      // Both marks share one fixed target. Only the artwork animates.
      Image($r('app.media.openless_icon')).width(38).height(38).borderRadius(8).objectFit(ImageFit.Contain)
        .opacity(this.panel === '工具' ? 0 : 1)
        .scale({ x: this.panel === '工具' ? 0.78 : 1, y: this.panel === '工具' ? 0.78 : 1 })
        .animation({ duration: this.toolReducedMotion ? 0 : 200, curve: Curve.EaseOut })
        .hitTestBehavior(HitTestMode.None)
      Stack({ alignContent: Alignment.Center }) {
        Circle().width(34).height(34).fill(ImeTheme.label).opacity(0.06)
        Path().width(24).height(24)
          .commands(scaleHeaderPathCommands('M5 15.5 L12 8.5 L19 15.5', this.getUIContext().vp2px(1)))
          .stroke(ImeTheme.label).strokeWidth(1.7).strokeLineCap(LineCapStyle.Round)
          .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
      }.width(38).height(38)
        .opacity(this.panel === '工具' ? 1 : 0)
        .scale({ x: this.panel === '工具' ? 1 : 0.78, y: this.panel === '工具' ? 1 : 0.78 })
        .animation({ duration: this.toolReducedMotion ? 0 : 200, curve: Curve.EaseOut })
        .hitTestBehavior(HitTestMode.None)
    }
  }
  private toolbarSize(): number {
    if (!Number.isFinite(this.headerWidth) || this.headerWidth <= 0) return 38
    return Math.max(1, Math.min(38, Math.floor((this.headerWidth - 2) / (IME_TOOLBAR_SLOTS + 2))))
  }
  @Builder brandSlot(size: number) {
    // HM-Q4: strictly centred in both axes — the old HM-Fix-3 left pad (5)
    // shifted the mark right of centre, and this Stack's own padding also
    // inflated the slot. The slot is now 38vp (was 36) with no inner pad,
    // so the 38vp mark / 30vp chevron sit exactly centred.
    Stack({ alignContent: Alignment.Center }) {
      Stack() { this.brand() }.width(38).height(38).scale({ x: size / 38, y: size / 38 })
    }
      .width(size).height(38).borderRadius(8)
      .backgroundColor(this.panel === '剪贴板' ? ImeTheme.key : Color.Transparent)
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
        session.openPhotoCapture(false, true)
        this.panel = spec.panel
        return
      }
      this.panel = this.panel === spec.panel ? '' : spec.panel
    }
  }
  private compositionChanged(): void {
    if (!this.draft && this.panel === '候选') this.panel = ''
    this.pillDownX = -1 // A pending tap belongs to the previous spelling.
    this.charWidthRevision++
    const previous = Array.from(this.mapCache?.display || '')
    if (!this.draft) this.clearPillArea()
    const current = Array.from(this.displayMap().display)
    this.charWidths = current.map((ch: string, i: number): number => previous[i] === ch ? this.charWidths[i] || 0 : 0)
    this.tappedBoundary = -1
    if (!this.draft) {
      this.editing = false
      this.pillViewport = 0
      this.pillScroll = 0
      return
    }
    this.followCaret()
  }
  private cursorChanged(): void {
    if (this.draft) this.followCaret()
  }
  @State private editing: boolean = false
  @State private tappedBoundary: number = -1
  private editHeight(): number {
    // The entire header, including the margin above its first chip, belongs to candidates.
    if (this.editing && this.raiseHeight > 0) return this.raiseHeight
    return PREEDIT_HEIGHT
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
    const path = this.manualPath && session.nativeRail() ? this.manualPath : ''
    const key = `${path}:${this.draft}`
    if (!this.mapCache || this.mapFor !== key) {
      this.mapFor = key
      this.mapCache = path ? lockedPinyinMap(this.draft, path) : pinyinDisplayMap(this.draft)
    }
    return this.mapCache as PinyinDisplayMap
  }
  private caretAt(): number {
    const count = Array.from(this.draft).length
    const raw = this.cursor < 0 ? count : Math.min(this.cursor, count)
    const map = this.displayMap()
    // A synthetic apostrophe has two visual sides but only one raw boundary.
    if (this.tappedBoundary >= 0 && map.displayToRaw[this.tappedBoundary] === raw) return this.tappedBoundary
    return raw >= 0 && raw < map.rawToDisplay.length ? map.rawToDisplay[raw] : Array.from(map.display).length
  }
  @State private charWidths: number[] = []
  @State private pillViewport: number = 0
  // Laid-out width (vp) of the pinyin Row incl. its 2/3vp padding. The
  // caret is clamped to it so an estimate overshoot can never draw the
  // caret past the white background (device: 32 meaningless letters put
  // the estimated end caret 112px beyond the last glyph).
  @State private rowWidth: number = 0
  @State private charWidthRevision: number = 0
  private measureChar(revision: number, ch: string, index: number, area: Area): void {
    if (revision !== this.charWidthRevision) return
    // Area lengths are strings ("21.00vp"/"42.00px"); Number(area.width)
    // was NaN for every glyph, so no measured width ever landed and the
    // flat 11vp estimate drew the caret for the whole string.
    const w = areaWidthVp(area.width, (px: number): number => this.getUIContext().px2vp(px))
    if (!Number.isFinite(w) || w <= 0) return
    const chars = Array.from(this.displayMap().display)
    if (index < 0 || index >= chars.length || chars[index] !== ch) return
    const previous = this.charWidths[index]
    if (previous !== undefined && Math.abs(previous - w) < 0.01) return
    // Reassign a copy: ArkUI V1 observes the whole-array assignment reliably.
    const next: number[] = this.charWidths.slice()
    next[index] = w
    this.charWidths = next
    this.followCaret()
  }
  private charAdvance(ch: string): number {
    // Estimate only until the glyph's real width lands (see pinyinAdvance).
    return pinyinAdvance(ch) - (3 - 2 * this.glyphInset(ch))
  }
  private glyphInset(ch: string): number {
    if (ch === "'") return 2
    return this.editing ? 1.5 : 0.5
  }
  private boundaries(): number[] {
    const chars = Array.from(this.displayMap().display)
    const bounds: number[] = [2] // leading caret gutter in the scroll content
    for (let i = 0; i < chars.length; i++) {
      const measured = this.charWidths[i]
      bounds.push(bounds[i] + (measured > 0 ? measured : this.charAdvance(chars[i])))
    }
    // Reconcile estimates and glyph rounding with the actual padded row.
    const width = bounds[bounds.length - 1] - 2
    if (this.rowWidth > 5 && width > 0) {
      const scale = (this.rowWidth - 5) / width
      for (let i = 1; i < bounds.length; i++) bounds[i] = 2 + (bounds[i] - 2) * scale
    }
    return bounds
  }
  private caretX(): number {
    const raw: number = this.boundaries()[this.caretAt()]
    // Never draw past the laid-out row (white background ends at rowWidth);
    // before the Row has laid out, rowWidth is 0 and the raw value stands.
    return this.rowWidth > 0 ? clampCaretX(raw, this.rowWidth) : raw
  }
  private contentWidth(): number {
    const bounds = this.boundaries()
    return bounds[bounds.length - 1] + 3
  }
  private pillDownX: number = -1
  private pillDownY: number = -1
  private pillFinger: number = -1
  private pillTouch(e: TouchEvent): void {
    const first = e.changedTouches[0]
    if (!first || e.type === TouchType.Cancel || e.changedTouches.length > 1 || (e.touches?.length ?? 0) > 1) {
      this.pillDownX = -1
      return
    }
    if (e.type === TouchType.Down) {
      this.pillFinger = first.id
      this.pillDownX = first.x
      this.pillDownY = first.y
      return
    }
    if (this.pillDownX < 0) return
    if (first.id !== this.pillFinger || Math.abs(first.x - this.pillDownX) > 10 || Math.abs(first.y - this.pillDownY) > 10) {
      this.pillDownX = -1
      return
    }
    if (e.type !== TouchType.Up) return
    this.pillDownX = -1
    const x = first.x + this.pinyinScroller.currentOffset().xOffset
    const bounds = this.boundaries()
    let best = 0
    let bestDist = Number.MAX_VALUE
    for (let i = 0; i < bounds.length; i++) {
      const d = Math.abs(bounds[i] - x)
      if (d < bestDist) { bestDist = d; best = i }
    }
    const map = this.displayMap()
    const raw = best >= 0 && best < map.displayToRaw.length ? map.displayToRaw[best] : Array.from(this.draft).length
    this.tappedBoundary = best
    if (!this.editing) {
      this.editing = true
      this.charWidthRevision++
      this.charWidths = []
    }
    if (this.blinkTimer !== -1) this.restartBlink()
    session.movePreeditCursor(raw)
  }
  private followCaret(): void {
    if (!this.draft || !this.pillViewport || (this.panel && this.panel !== '候选')) return
    const viewport = this.pillViewport
    const caret = this.caretX()
    let target = this.pillScroll
    if (caret < target + 2) target = Math.max(0, caret - 4)
    else if (caret > target + viewport - 6) target = caret - Math.max(12, viewport - 48)
    const maxScroll = Math.max(0, this.contentWidth() - viewport)
    target = Math.max(0, Math.min(maxScroll, target))
    if (Math.abs(target - this.pillScroll) < 1) return
    this.pinyinScroller.scrollTo({ xOffset: target, yOffset: 0 })
  }
  private pinyinScroller: Scroller = new Scroller()
  private pillLeftVp: number = 0
  private pillTopVp: number = 0
  private pillHeightVp: number = 0
  private syncPillArea(): void {
    if (!this.draft || this.raiseHeight <= 0 || this.pillHeightVp <= 0) return
    panelLayout.setPillArea(this.pillLeftVp, this.pillTopVp, Math.min(this.rowWidth, this.pillViewport), this.pillHeightVp)
  }
  private clearPillArea(): void {
    this.pillHeightVp = 0
    panelLayout.setPillArea(0, 0, 0, 0)
  }
  @State private caretVisible: boolean = true
  private blinkTimer: number = -1
  private stopBlink(): void {
    if (this.blinkTimer !== -1) clearInterval(this.blinkTimer)
    this.blinkTimer = -1
  }
  private restartBlink(): void {
    this.stopBlink()
    this.caretVisible = true
    this.blinkTimer = setInterval(() => { this.caretVisible = !this.caretVisible }, 500)
  }
  aboutToDisappear(): void {
    this.stopBlink()
    this.clearPillArea()
  }
  private editFontSize(): string {
    return this.editing && this.editHeight() >= 24 ? '17vp' : '13vp'
  }
  @Builder pinyinBar(widthRevision: number) {
    Scroll(this.pinyinScroller) {
      Stack({ alignContent: Alignment.Start }) {
        Row() {
          ForEach(Array.from(this.displayMap().display), (ch: string, index: number) => {
            Text(ch).fontSize(this.editFontSize()).fontWeight(FontWeight.Medium)
              .fontColor(index < (this.displayMap().lockedEnd ?? 0) ? $r('app.color.ime_choice_highlight') : ImeTheme.label)
              .decoration({ type: index < (this.displayMap().lockedEnd ?? 0) ? TextDecorationType.Underline : TextDecorationType.None })
              .maxLines(1).padding({ left: this.glyphInset(ch), right: this.glyphInset(ch) })
              .onAreaChange((_previous: Area, current: Area) => this.measureChar(widthRevision, ch, index, current))
              .accessibilityText(`拼音字符 ${index + 1}`)
          }, (ch: string, index: number) => `pc:${widthRevision}:${index}:${ch}`)
        }.padding({ left: 2, right: 3 }).height(this.editHeight())
          .backgroundColor($r('app.color.ime_preedit_surface')).borderRadius(4)
          .onAreaChange((_previous: Area, current: Area) => {
            const w = areaWidthVp(current.width, (px: number): number => this.getUIContext().px2vp(px))
            if (w > 0 && Math.abs(w - this.rowWidth) > 0.5) {
              this.rowWidth = w
              this.syncPillArea()
              this.followCaret()
            }
          })
        // Keep the only caret inside the scroll content so it moves with the ink.
        if (this.editing) {
          Rect().width(2).height(Math.min(24, this.editHeight() - 4))
            .fill($r('app.color.ime_choice_highlight')).stroke(Color.Transparent).strokeWidth(0)
            .opacity(this.caretVisible ? 1 : 0)
            .offset({ x: this.caretX() - 1 })
            .hitTestBehavior(HitTestMode.None).accessibilityText('拼音光标')
            .onAppear(() => this.restartBlink())
            .onDisAppear(() => this.stopBlink())
        }
      }
    }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).align(Alignment.Start)
      .width(this.pillWidth()).height(this.editHeight())
      .onDidScroll(() => { this.pillScroll = this.pinyinScroller.currentOffset().xOffset })
      .onAreaChange((_previous: Area, current: Area) => {
        const w = areaWidthVp(current.width, (px: number): number => this.getUIContext().px2vp(px))
        if (Number.isFinite(w) && w > 0 && Math.abs(w - this.pillViewport) > 0.5) {
          this.pillViewport = w
          this.followCaret()
        }
        this.pillLeftVp = areaWidthVp(current.globalPosition.x, (px: number): number => this.getUIContext().px2vp(px))
        this.pillTopVp = areaWidthVp(current.globalPosition.y, (px: number): number => this.getUIContext().px2vp(px))
        this.pillHeightVp = areaWidthVp(current.height, (px: number): number => this.getUIContext().px2vp(px))
        this.syncPillArea()
      })
      .onTouch((e: TouchEvent) => this.pillTouch(e))
  }
  @State private headerWidth: number = 0
  private pillWidth(): number {
    return this.headerWidth > 0 ? Math.max(1, this.headerWidth - 8) : 320
  }
  @Builder otpChip() {
    // 验证码一键条：候选栏首位，点按逐字上屏并自动消费（见 InputSession.useOtpSuggestion）。
    Text('验证码已就绪，点按填入').fontSize('15vp').fontColor(Color.White)
      .padding({ left: 14, right: 14, top: 6, bottom: 6 })
      .backgroundColor(ImeTheme.accent).borderRadius(10)
      .accessibilityText('验证码已就绪，请勿向他人透露，点按逐字上屏')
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
          // Keep composition watchers mounted, but leave the entire header to the grid.
          Row().width('100%').height(0)
        } else if (this.draft && !this.panel) {
          // In inline mode the strip is centred in the full header. Keep the
          // panel height stable so the key hit targets do not move while typing.
          if (!this.raiseHeight) { Row().width('100%').height(PREEDIT_HEIGHT) }
          Row() {
            if (!this.hasCandidates()) this.brandSlot(38)
            Column() { Candidates({ panel: $panel }) }.layoutWeight(1).height(CANDIDATE_HEIGHT)
            if (this.hasCandidates()) {
              Divider().vertical(true).height(22).strokeWidth(0.6).color(ImeTheme.separator)
              Stack({ alignContent: Alignment.Center }) {
                Path().width(24).height(24)
                  .commands(scaleHeaderPathCommands('M9 5 L16 12 L9 19', this.getUIContext().vp2px(1)))
                  .stroke(ImeTheme.secondary).strokeWidth(2).strokeLineCap(LineCapStyle.Round)
                  .strokeLineJoin(LineJoinStyle.Round).fill(Color.Transparent)
              }.width('12%').constraintSize({ minWidth: 44, maxWidth: 72 }).height(CANDIDATE_HEIGHT).accessibilityText('展开候选')
                .onClick(() => { this.panel = '候选' })
            }
          }.height(CANDIDATE_HEIGHT).width('100%')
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
            Stack({ alignContent: Alignment.Center }) { this.brandSlot(this.toolbarSize()) }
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
                        ImeToolIcon({ glyph: id, iconSize: Math.min(this.toolbarSize(), ImeMetrics.TOOLBAR_ICON), accent: this.slotAccent(id) })
                      }.width(this.toolbarSize()).height(38).accessibilityText(imeToolLabel(id))
                        .onClick(() => this.runSlot(id))
                    }
                  }.layoutWeight(1).height(38)
                }, (id: string, index: number) => `pinned:${index}:${id}`)
              }.layoutWeight(IME_TOOLBAR_SLOTS)
              Stack({ alignContent: Alignment.Center }) {
                Row() {
                  Divider().vertical(true).height(26).strokeWidth(0.6).color(ImeTheme.separator)
                  Blank()
                }.width('100%').hitTestBehavior(HitTestMode.None)
                this.collapseMark(ImeTheme.secondary, this.toolbarSize())
              }.layoutWeight(1).height(38)
                .accessibilityText('收起键盘').onClick(() => session.hide())
            } else if (this.panel === '工具') {
              Stack() {
                Stack({ alignContent: Alignment.Start }) {
                  Row().width('33.333%').height(34).borderRadius(17).backgroundColor(ImeTheme.key)
                    .translate({ x: `${this.toolSection * 100}%` })
                    .animation({ duration: this.toolReducedMotion ? 0 : 200, curve: Curve.EaseOut })
                    .hitTestBehavior(HitTestMode.None)
                  Row() {
                    ForEach(['常用功能', '输入方式', '键盘模式'], (name: string, index: number) => {
                      Text(name).fontSize('14vp').maxFontSize('14vp').minFontSize('9vp').maxLines(1)
                        .fontWeight(this.toolSection === index ? FontWeight.Medium : FontWeight.Regular)
                        .fontColor(this.toolSection === index ? ImeTheme.label : ImeTheme.secondary)
                        .layoutWeight(1).height(38).textAlign(TextAlign.Center)
                        .accessibilityText(name + (this.toolSection === index ? '，已选中' : ''))
                        .onClick(() => this.openToolSection(index))
                    }, (name: string) => name)
                  }.width('100%')
                }.width('100%').constraintSize({ maxWidth: 328 }).height(38).padding({ left: 2, right: 2 })
                  .borderRadius(19).backgroundColor(ImeTheme.separator).clip(true)
              }.layoutWeight(IME_TOOLBAR_SLOTS)
              Blank().layoutWeight(1)
            } else {
              Blank().layoutWeight(IME_TOOLBAR_SLOTS + 1)
            }
          }.height(40).width('100%').padding({ left: 1, right: 1 })
        }
      }.height(this.headerHeight()).width('100%').justifyContent(FlexAlign.Center)
        .position({ x: 0, y: this.panel === '候选' ? 0 : this.raiseHeight })
      if (this.draft && !this.panel) {
        Row() {
          this.pinyinBar(this.charWidthRevision)
        }.position({ x: -5, y: this.editing ? 0 : Math.max(0, this.raiseHeight - PREEDIT_HEIGHT) })
          .width(this.pillWidth()).height(this.editHeight())
          .backgroundColor(Color.Transparent)
          .onDisAppear(() => this.clearPillArea())
          .hitTestBehavior(HitTestMode.Default)
      }
      // Invisible full-height swipe strip above the header row: owns the
      // header PanGesture so candidate taps/scrolls underneath are never
      // intercepted by gesture arbitration.
      Row().width('100%').height(this.panel === '候选' ? 0 : (this.editing ? CANDIDATE_HEIGHT : HEADER_HEIGHT))
        .position({ x: 0, y: this.raiseHeight + (this.editing ? (HEADER_HEIGHT - CANDIDATE_HEIGHT) / 2 : 0) })
        .hitTestBehavior(HitTestMode.Transparent)
        .gesture(PanGesture({ direction: PanDirection.All, distance: 40 })
          .onActionEnd((event: GestureEvent) => {
            const dx = event.offsetX
            const dy = event.offsetY
            if (dy > 100 && dy > Math.abs(dx) * 1.2) session.hide()
            else if (this.panel === '工具' && Math.abs(dx) > 80 && Math.abs(dx) > Math.abs(dy) * 1.4) {
              this.onStep(dx < 0 ? 1 : -1)
            }
          }))
    }.height(this.headerHeight() + (this.panel === '候选' ? 0 : this.raiseHeight)).width('100%')
    .onAreaChange((_old: Area, area: Area) => {
      this.headerWidth = areaWidthVp(area.width, (px: number): number => this.getUIContext().px2vp(px))
    })
  }
}

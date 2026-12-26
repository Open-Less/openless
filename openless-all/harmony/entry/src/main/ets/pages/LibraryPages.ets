import {
  CorrectionRuleRow,
  VocabularyRow
} from '../components/library/LibraryPresentation';
import { Fmt } from '../common/Format';
import { LoginSession, LoginSnapshot } from '../data/LoginSession';
import { symbolOf } from '../components/Icons';
import { curves, LengthMetrics } from '@kit.ArkUI';
import { Layout, Leading, Motion, Palette, Radius, Size, Space, Type } from '../common/Theme';
import {
  Banner,
  CardPressModifier,
  IconButton,
  PressFeedback,
  CheckMark,
  CapsuleTrack,
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
  PageScaffold,
  PrimaryButton,
  RowItem,
  SearchField,
  Segmented,
  SettingSwitch,
  SheetTitle,
  Skeleton,
  Surface,
  Tag,
  TextButton,
  TonalButton,
  notify
} from '../components/Kit';
import { Nav } from '../components/Nav';
import { Store } from '../common/Store';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { Api, PendingCorrection, VocabPreset } from '../data/Api';
import { CorrectionRule, DictionaryEntry, MarketplacePack, SettingsSnapshot, StylePack, StylePackExample, MarketplaceDetail } from '../data/Types';
import { StyleEditing } from '../data/StyleEditing';
import { InstalledStyleCard } from '../components/library/InstalledStyleCard';
import { MarketStyleCard } from '../components/library/MarketStyleCard';
import { MemorySections } from '../components/library/MemorySections';
import { MarketSearchBar } from '../components/library/MarketSearchBar';

/**
 * Library surfaces: 词典 / 纠正规则 / 风格（风格包 + 风格市场同页）.
 *
 * Ported from `ios/App/VocabularyView.swift` and `ios/App/StyleLibraryView.swift`
 * rather than re-designed: the same inline page title with one trailing 44pt
 * button, the same search field + segmented filter above the list, the same
 * phrase-first dictionary rows and the same style cards (`StyleSummary` next to
 * a 36pt sparkles tile, one trailing capsule, a 使用中 badge).
 *
 * The only structural adaptation is Harmony-specific and pre-existing: wide
 * windows keep a right detail column and compact windows lift the same detail
 * body into a `bindSheet`, so one sheet anchor per page switches content through
 * `sheetMode` and two sheets can never stack. Every mutation still goes through
 * the typed `Api` façade — no entry, rule or pack lost a button.
 */

const SHEET_ADD: string = 'add';
const SHEET_DETAIL: string = 'detail';
const SHEET_PRESETS: string = 'presets';
const STYLE_PROMPT_TEMPLATE: string = '将口语转写整理为自然、简洁的书面表达。去除语气词、重复停顿与自我修正，完整保留原意、专有名词与数字，不增添原文未提及的信息。';
const STYLE_TEMPLATE_EXAMPLES: StylePackExample[] = [
  { title: '示例 1', input: '呃那个明天下午三点吧，咱们同步一下移动端的设计稿，重点对齐一下首页卡片和那个键盘手势。',
    output: '明天下午三点同步移动端设计稿，重点对齐首页卡片与键盘手势。' },
  { title: '示例 2', input: '然后就是这个词条别重复添加，嗯，还有搜索框放下面比较顺手。',
    output: '词条避免重复添加，搜索框放在页面下方更顺手。' }
];
const SHEET_EDIT: string = 'edit';
const SHEET_CONFIRM: string = 'confirm';
const SHEET_SUGGEST: string = 'suggest';
const SHEET_MARKET: string = 'market';
const SHEET_STYLE_CONTENT: string = 'style-content';

/**
 * iOS `VocabularySource.filters` — `.all`, `.learned`, `.manual`.
 * Core classifies an entry by its note marker, exactly like
 * `CoreVocabularyEntry.classifiedSource` (`shared_types::LEARNED_VOCAB_NOTE`).
 */
const VOCAB_SOURCES: string[] = ['全部', '自动记忆', '手动添加'];


const LEARNED_VOCAB_NOTE: string = '从手改中自动收集';

const LIBRARY_FILTERS: string[] = ['全部', '已启用', '已停用'];
const MARKET_SORTS: string[] = ['按热度', '最新'];

/**
 * 词典：`VocabularyView` 的本机词条列表 + 增删启停 + 只读预设词组。
 *
 * `xl`/`lg` 时左侧列表右侧详情；窄屏点行把同一份详情抬进半模态。
 */
@Component
export struct VocabPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @StorageLink('keyboardVisible') keyboardVisible: boolean = false;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;

  @State private entries: DictionaryEntry[] = [];
  @State private trashPressed: boolean = false;
  @State private vocabMoreOpen: boolean = false;
  @State private vocabMorePress: PressFeedback = new PressFeedback();
  @State private presets: VocabPreset[] = [];
  @State private query: string = '';
  /** Optional search is opened from the native More menu. */
  @State private searchOpen: boolean = false;
  /** Index into `VOCAB_SOURCES` (iOS `VocabularySource.filters`). */
  @State private correctionsOpen: boolean = false;
  @State private source: number = 0;
  @State private error: string = '';
  @State private loading: boolean = false;
  @State private busy: boolean = false;
  @State private selectedId: string = '';
  @State @Watch('onSheetOwnership') private sheetOpen: boolean = false;
  private onSheetOwnership(): void {
    if (this.sheetOpen) Nav.acquireOverlay('library-sheet');
  }
  @State private sheetMode: string = SHEET_ADD;
  @State private draft: string = '';
  @State private editDraft: string = '';
  @State private editingPhrase: boolean = false;
  @State private confirmTitle: string = '';
  @State private confirmMessage: string = '';
  @State private confirmLabel: string = '删除';
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  private confirmIds: string[] = [];
  private confirmKind: string = '';
  private confirmController?: CustomDialogController;

  private openConfirmDialog(): void {
    this.confirmController = new CustomDialogController({
      builder: ConfirmDialog({ title: this.confirmTitle, message: this.confirmMessage, confirmLabel: this.confirmLabel,
        onCancel: () => this.dismissConfirm(), onConfirm: () => this.acceptConfirm(),
        onGone: () => { this.confirmController = undefined; Nav.releaseOverlay('vocab-confirm'); } }),
      customStyle: true, alignment: DialogAlignment.Center, autoCancel: true,
      openAnimation: { duration: this.reduceMotion ? 0 : 200, curve: Curve.EaseOut },
      closeAnimation: { duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseIn },
      cancel: () => this.dismissConfirm()
    });
    this.confirmController.open();
  }
  @StorageLink('vocabSelecting') selecting: boolean = false;
  @State private selectedIds: string[] = [];
  @State private fadingIds: string[] = [];
  @State private collapsingIds: string[] = [];
  private viewActive: boolean = false;
  private readGeneration: number = 0;

  aboutToAppear(): void {
    this.viewActive = true;
    Store.put<boolean>('vocabSelecting', false);
    Store.put<number>('vocabFilesTick', (AppStorage.get<number>('vocabFilesTick') ?? 0) + 1);
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.readGeneration++;
    this.confirmController?.close();
    Store.put<boolean>('vocabSelecting', false);
  }

  // Returning to the dictionary page / app foreground: MemorySections stays
  // mounted and re-reads the shared IME vocabulary file via this tick.
  onPageShow(): void {
    if (!this.viewActive) return;
    Store.put<number>('vocabFilesTick', (AppStorage.get<number>('vocabFilesTick') ?? 0) + 1);
  }

  private onOverlayBack(): void {
    if (this.deleteConfirmOpen) this.dismissConfirm();
    else if (!this.busy) this.closeSheet();
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private async reload(): Promise<void> {
    if (!this.viewActive) return;
    const generation: number = ++this.readGeneration;
    this.loading = true;
    try {
      const entries: DictionaryEntry[] = await Api.vocabulary();
      let presets: VocabPreset[] = [];
      try { presets = await Api.vocabularyPresets(); } catch (error) { presets = []; }
      if (!this.viewActive || generation !== this.readGeneration) return;
      this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }, () => {
        this.entries = entries;
        this.presets = presets;
      });
      this.error = '';
    } catch (error) {
      if (this.viewActive && generation === this.readGeneration) this.error = (error as Error).message;
    } finally {
      if (this.viewActive && generation === this.readGeneration) this.loading = false;
    }
  }

  /** iOS `CoreVocabularyEntry.classifiedSource`, with Core's note-marker fallback. */
  private sourceOf(entry: DictionaryEntry): string {
    const note: string | null | undefined = entry.note;
    if (note !== undefined && note !== null && note === LEARNED_VOCAB_NOTE) return 'learned';
    return 'manual';
  }

  private filtered(): DictionaryEntry[] {
    const needle: string = this.query.trim().toLowerCase();
    const result: DictionaryEntry[] = [];
    const entries: DictionaryEntry[] = this.entries;
    const source: number = this.source;
    for (let index = 0; index < entries.length; index++) {
      const entry: DictionaryEntry = entries[index];
      const origin: string = this.sourceOf(entry);
      if (source === 1 && origin !== 'learned') continue;
      if (source === 2 && origin !== 'manual') continue;
      if (needle.length > 0 && entry.phrase.toLowerCase().indexOf(needle) < 0) continue;
      result.push(entry);
    }
    return result;
  }

  /** `-1` when the selection is empty or the entry disappeared after a reload. */
  private detailIndex(): number {
    const entries: DictionaryEntry[] = this.entries;
    const selectedId: string = this.selectedId;
    for (let index = 0; index < entries.length; index++) {
      if (entries[index].id === selectedId) return index;
    }
    return -1;
  }

  private detailPhrase(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.entries[index].phrase;
  }

  private detailEnabled(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.entries[index].enabled === true;
  }

  private detailHits(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return (this.entries[index].hits ?? 0).toString() + ' 次命中';
  }

  private detailSince(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return Fmt.relative(this.entries[index].createdAt ?? '');
  }

  private detailSource(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return this.sourceOf(this.entries[index]) === 'learned' ? '自动添加' : '手动添加';
  }

  private openSheet(mode: string): void {
    if (!this.sheetOpen && Nav.ownsOverlay('library-sheet')) return;
    this.sheetMode = mode;
    this.sheetOpen = true;
  }

  private closeSheet(): void {
    this.sheetOpen = false;
  }

  private selectEntry(id: string): void {
    if (this.busy) return;
    if (this.selecting) {
      this.toggleSelection(id);
      return;
    }
    this.selectedId = id;
    this.editDraft = this.detailPhrase();
    this.editingPhrase = true;
    if (!this.isWide()) this.openSheet(SHEET_DETAIL);
  }

  private startEditPhrase(): void {
    const current: string = this.detailPhrase();
    if (current.length === 0) return;
    this.editDraft = current;
    this.editingPhrase = true;
  }

  private phraseError(value: string, excludingId: string = ''): string {
    const phrase: string = value.trim();
    if (phrase.length === 0) return '请输入词条';
    if (phrase.length > 20) return '词条最多 20 字符';
    const normalized: string = phrase.toLowerCase();
    const entries: DictionaryEntry[] = this.entries;
    for (let index: number = 0; index < entries.length; index++) {
      const entry: DictionaryEntry = entries[index];
      if (entry.id !== excludingId && entry.phrase.trim().toLowerCase() === normalized) return '词条已存在';
    }
    return '';
  }

  private async saveEditedPhrase(): Promise<void> {
    const id: string = this.selectedId;
    const next: string = this.editDraft.trim();
    if (id.length === 0 || this.busy) return;
    const validation: string = this.phraseError(next, id);
    if (validation.length > 0) { notify(validation); return; }
    this.busy = true;
    try {
      if (next !== this.detailPhrase()) await Api.updateVocabulary(id, next);
      this.editingPhrase = false;
      this.editDraft = '';
      this.closeSheet();
      notify('已更新词条');
      await this.reload();
    } catch (error) {
      const message: string = (error as Error).message;
      this.error = message;
      notify('更新失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async add(): Promise<void> {
    const phrase: string = this.draft.trim();
    if (this.busy) return;
    const validation: string = this.phraseError(phrase);
    if (validation.length > 0) { notify(validation); return; }
    this.busy = true;
    try {
      await Api.addVocabulary(phrase);
      this.draft = '';
      this.closeSheet();
      notify('已添加「' + phrase + '」');
      await this.reload();
    } catch (error) {
      const message: string = (error as Error).message;
      this.error = message;
      notify('添加失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async setEnabled(enabled: boolean): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0 || this.busy) return;
    this.busy = true;
    try {
      await Api.setVocabularyEnabled(id, enabled);
      this.entries = this.entries.map((entry: DictionaryEntry): DictionaryEntry => {
        if (entry.id !== id) return entry;
        return { id: entry.id, phrase: entry.phrase, enabled: enabled, note: entry.note,
          hits: entry.hits, createdAt: entry.createdAt };
      });
      notify(enabled ? '已启用该词条' : '已停用该词条');
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    } finally {
      this.busy = false;
    }
  }

  private deleteConfirmOpen: boolean = false;

  private openConfirmation(kind: string, ids: string[], title: string, message: string): void {
    if (this.busy || this.deleteConfirmOpen || Nav.ownsOverlay('vocab-confirm') || ids.length === 0) return;
    this.confirmKind = kind;
    this.confirmIds = ids.slice();
    this.confirmTitle = title;
    this.confirmMessage = message;
    this.confirmLabel = kind === 'all' ? '清空词典' : '删除';
    this.deleteConfirmOpen = true;
    Nav.acquireOverlay('vocab-confirm');
    this.openConfirmDialog();
  }

  private dismissConfirm(): void {
    this.deleteConfirmOpen = false;
    this.confirmIds = [];
    this.confirmKind = '';
    this.confirmController?.close();
    // Release only from ConfirmDialog's disappearance callback.
  }

  private acceptConfirm(): void {
    if (!this.deleteConfirmOpen || this.busy) return;
    const ids: string[] = this.confirmIds.slice();
    const kind: string = this.confirmKind;
    this.dismissConfirm();
    if (kind === 'single' && ids.length === 1) this.removeSelected(ids[0]);
    else this.removeBatch(ids, kind === 'all');
  }

  private confirmRemoveSelected(): void {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    this.openConfirmation('single', [id], '删除词条？', '将删除「' + this.detailPhrase() + '」，此操作不可撤销。');
  }

  private async removeSelected(id: string): Promise<void> {
    // A delayed confirmation must never delete a newly selected word.
    if (id.length === 0 || id !== this.selectedId || this.busy) return;
    this.busy = true;
    this.readGeneration++;
    this.loading = false;
    try {
      await Api.removeVocabulary(id);
      if (!this.viewActive) return;
      if (this.selectedId === id) {
        this.selectedId = '';
        this.closeSheet();
      }
      await this.applyConfirmedRemoval([id]);
      notify('已删除词条');
    } catch (error) {
      this.error = (error as Error).message;
      notify('删除失败：' + this.error);
    } finally {
      this.busy = false;
    }
  }

  private enterSelection(): void {
    if (this.busy) return;
    this.selectedIds = [];
    this.query = '';
    this.searchOpen = false;
    Store.put<boolean>('vocabSelecting', true);
  }

  private exitSelection(): void {
    if (this.busy) return;
    this.selectedIds = [];
    Store.put<boolean>('vocabSelecting', false);
  }

  private toggleSelection(id: string): void {
    if (this.busy || !this.entries.some((entry: DictionaryEntry) => entry.id === id)) return;
    this.selectedIds = this.selectedIds.indexOf(id) >= 0
      ? this.selectedIds.filter((value: string) => value !== id) : this.selectedIds.concat([id]);
  }

  private allSelected(): boolean {
    const entries: DictionaryEntry[] = this.filtered();
    const selected: string[] = this.selectedIds;
    return entries.length > 0 && entries.every((entry: DictionaryEntry) => selected.indexOf(entry.id) >= 0);
  }

  private toggleAll(): void {
    if (this.busy) return;
    this.selectedIds = this.allSelected() ? [] : this.filtered().map((entry: DictionaryEntry) => entry.id);
  }

  private confirmBatchDelete(): void {
    const ids: string[] = this.selectedIds.slice();
    this.openConfirmation('selected', ids, '删除 ' + ids.length.toString() + ' 个词条？',
      '所选词条将从本机词典中删除，此操作不可撤销。');
  }

  private confirmClear(): void {
    const ids: string[] = this.entries.map((entry: DictionaryEntry) => entry.id);
    this.openConfirmation('all', ids, '清空词典？', '将删除全部 ' + ids.length.toString() + ' 个词条，此操作不可撤销。');
  }

  private async removeBatch(ids: string[], clearing: boolean = false): Promise<void> {
    if (this.busy || ids.length === 0 || (!clearing && (!this.selecting ||
      ids.some((id: string) => this.selectedIds.indexOf(id) < 0)))) return;
    this.busy = true;
    // A read started before deletion must not republish already-deleted rows.
    this.readGeneration++;
    this.loading = false;
    Store.put<boolean>('vocabBatchBusy', true);
    const removed: string[] = [];
    try {
      for (let index: number = 0; index < ids.length; index++) {
        await Api.removeVocabulary(ids[index]);
        removed.push(ids[index]);
      }
      if (this.viewActive) notify('已删除 ' + removed.length.toString() + ' 个词条');
    } catch (error) {
      if (this.viewActive) {
        this.error = '已删除 ' + removed.length.toString() + ' 项，其余未删除：' + (error as Error).message;
        notify(this.error);
      }
    } finally {
      if (this.viewActive) {
        // Only animate/remove IDs confirmed by Core; failed selections survive.
        await this.applyConfirmedRemoval(removed);
        this.busy = false;
      }
      Store.put<boolean>('vocabBatchBusy', false);
    }
  }

  private finishRemoval(ids: string[]): void {
    this.entries = this.entries.filter((entry: DictionaryEntry) => ids.indexOf(entry.id) < 0);
    this.selectedIds = this.selectedIds.filter((id: string) => ids.indexOf(id) < 0);
    this.fadingIds = [];
    this.collapsingIds = [];
    if (this.selectedIds.length === 0) Store.put<boolean>('vocabSelecting', false);
  }

  /** Keep every stable-ID row mounted until it is transparent and zero-height.
   * No refetch, no new keys, no lateral fly-out or scale which can overlap text.
   * Await completion so repeat deletion/filter/navigation cannot race the reflow.
   */
  private async applyConfirmedRemoval(ids: string[]): Promise<void> {
    if (ids.length === 0) return;
    if (this.reduceMotion) {
      if (this.viewActive) this.finishRemoval(ids);
      return;
    }
    await new Promise<void>((resolve: () => void) => {
      this.getUIContext().animateTo({ duration: Motion.quick, curve: Curve.EaseOut, onFinish: () => {
        if (!this.viewActive) { resolve(); return; }
        this.getUIContext().animateTo({ duration: Motion.base, curve: Curve.EaseInOut, onFinish: () => {
          if (this.viewActive) this.finishRemoval(ids);
          resolve();
        } }, () => { this.collapsingIds = ids.slice(); });
      } }, () => { this.fadingIds = ids.slice(); });
    });
  }

  private rowTransition(): TransitionEffect {
    // Removal itself is already invisible/zero-height; this guards insertions
    // and filter changes without adding a second spatial exit animation.
    return TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : Motion.quick });
  }

  build() {
    Column({ space: Space.sm }) {
      this.vocabToolbar()
      if (this.searchOpen && !this.selecting) {
        SearchField({ placeholder: this.source === 1 ? '搜索词条、分类或词包' : '搜索词条', value: this.query, onInput: (value: string) => { this.query = value; } })
      }
      this.sourceTrack()
      if (this.error.length > 0) {
        ErrorNote({ message: this.error, onRetry: () => this.reload() })
      }
      Scroll() {
        Column({ space: Space.sm }) {
          if (this.source === 1 && !this.selecting) {
            MemorySections({ presets: this.presets, query: this.query, reduceMotion: this.reduceMotion })
            if (this.filtered().length > 0) {
              Group() {
                Button((this.correctionsOpen || this.query.trim() ? '⌄ ' : '› ') + '手改自动收集 · ' + this.filtered().length + ' 词')
                  .type(ButtonType.Normal).width('100%').height(52).fontColor(Palette.text2()).backgroundColor(Color.Transparent)
                  .onClick(() => {
                    this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.EaseInOut }, () => {
                      this.correctionsOpen = !this.correctionsOpen;
                    });
                  })
              }
              if (this.correctionsOpen || this.query.trim().length > 0) {
                if (this.isWide()) {
                  this.wideBody()
                } else {
                  this.narrowBody()
                }
              }
            }
          } else if (this.isWide() && !this.selecting) {
            this.wideBody()
          } else {
            this.narrowBody()
          }
        }
        .width('100%')
        .padding({ bottom: this.selecting ? Space.md : Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }
      .width('100%').layoutWeight(1).align(Alignment.TopStart)
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
      if (this.selecting) {
        this.selectionFooter()
      }
      this.sheetHost()
    }
    .width('100%').height('100%')
    .padding({ left: Space.md, right: Space.md })
  }

  @Builder
  vocabToolbar() {
    Row({ space: 10 }) {
      Text(this.selecting ? '选择词条' : '词典').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold)
        .fontColor(Palette.text1()).layoutWeight(1).maxLines(1)
      if (this.selecting) {
        this.orb('check', this.allSelected() ? '取消全选' : '全选', () => this.toggleAll())
        this.orb('close', '退出选择', () => this.exitSelection())
      } else {
        this.orb(this.searchOpen ? 'close' : 'search', this.searchOpen ? '关闭搜索' : '搜索词条', () => {
          this.searchOpen = !this.searchOpen;
          if (!this.searchOpen) this.query = '';
        })
        this.orb('add', '添加新词', () => { this.draft = ''; this.openSheet(SHEET_ADD); })
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.history_more')).width(20).height(20).fillColor($r('app.color.subpage_ink'))
        }
        .id('vocab-more').width(44).height(44)
        .constraintSize({ minWidth: 44, maxWidth: 44, minHeight: 44, maxHeight: 44 })
        .flexShrink(0).borderRadius(22).padding(0).stateEffect(false)
        .backgroundColor(this.vocabMorePress.glassFill())
        .scale({ x: this.vocabMorePress.glassScale(), y: this.vocabMorePress.glassScale() })
        .onTouch((event: TouchEvent) => this.vocabMorePress.touch(this.getUIContext(), event, '', 1.06))
        .onHover((inside: boolean) => this.vocabMorePress.hover(this.getUIContext(), inside))
        .animation({ duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseOut })
        .borderWidth(0.75).borderColor(Palette.glassEdge())
        .accessibilityText('更多')
        // Custom popup (same shape as History cornerMenu) so all three rows
        // share one left inset — native MenuItem insets cannot be matched.
        .bindPopup(this.vocabMoreOpen, { builder: this.vocabularyMenu, placement: Placement.BottomRight,
          width: 212, radius: 24, popupColor: $r('app.color.subpage_glass'), backgroundBlurStyle: BlurStyle.COMPONENT_THICK, enableArrow: false, autoCancel: true,
          onStateChange: (event) => { this.vocabMoreOpen = event.isVisible; } })
      }
    }.width('100%').padding({ top: Space.xs, bottom: Space.xxs }).enabled(!this.busy)
  }

  @Builder
  vocabularyMenu() {
    // One Column, one 14vp left inset for every row: the two items above
    // 「清空词库」 now start at exactly the same x as its four characters.
    Column() {
      this.vocabMenuRow('词库预设', false, false, () => { this.vocabMoreOpen = false; this.openSheet(SHEET_PRESETS); })
      this.vocabMenuRow('选择词条', false, false, () => { this.vocabMoreOpen = false; this.enterSelection(); })
      Divider().color(Palette.line()).margin({ top: 4, bottom: 4 })
      this.vocabMenuRow('清空词库', true, true, () => { this.vocabMoreOpen = false; this.confirmClear(); })
    }.width('100%').padding(8)
  }

  @Builder
  vocabMenuRow(label: string, danger: boolean, showTrash: boolean, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 10 }) {
        Text(label).fontSize(16).fontWeight(500).fontColor(danger ? Palette.danger() : Palette.text1())
          .layoutWeight(1)
        if (showTrash) {
          this.vocabTrash(17, false)
        }
      }.width('100%')
    }.width('100%').height(44).borderRadius(20).padding({ left: 14, right: 14 })
      .backgroundColor(Color.Transparent)
      .attributeModifier(new CardPressModifier(1, false, 0.97, 0.97))
      .hoverEffect(HoverEffect.Highlight)
      .enabled(!danger || this.entries.length > 0)
      .accessibilityText(label)
      .onClick(() => action())
  }

  @Builder
  vocabTrash(size: number, pressed: boolean) {
    Stack({ alignContent: Alignment.Top }) {
      Stack() {
        Row().width(size * 10 / 16).height(size * 10 / 16)
          .borderRadius({ topLeft: 2, topRight: 2, bottomLeft: 4, bottomRight: 4 })
          .backgroundColor(Palette.danger()).opacity(0.35)
        Row({ space: size / 12 }) {
          ForEach([0, 1], () => {
            Row().width(size / 12).height(size * 5 / 16).borderRadius(1).backgroundColor(Palette.danger())
          })
        }
      }.offset({ y: size * 5 / 16 })
      Column() {
        Row().width(size * 3 / 16).height(size * 1.5 / 16).borderRadius(1).backgroundColor(Palette.danger())
        Row().width(size * 12 / 16).height(size * 1.5 / 16).borderRadius(1).backgroundColor(Palette.danger())
      }
      .rotate({ angle: pressed ? -6 : 0, centerX: 0, centerY: '100%' })
      .translate({ y: size * (pressed ? 0.75 : 1) / 16 })
      .animation({ duration: pressed ? 100 : 240, curve: Curve.EaseOut })
    }.width(size).height(size)
  }

  @Builder
  selectionFooter() {
    Stack({ alignContent: Alignment.End }) {
      Text('已选中 ' + this.selectedIds.length.toString() + ' 条').fontSize(Type.label)
        .fontColor(Palette.text1()).width('100%').textAlign(TextAlign.Center)
      Button({ type: ButtonType.Circle, stateEffect: false }) {
        this.vocabTrash(19, this.trashPressed)
      }
      .width(44).height(44).backgroundColor(Color.Transparent)
      .accessibilityText(this.busy ? '删除中' : '删除所选词条')
      .enabled(!this.busy && this.selectedIds.length > 0)
      .opacity(this.busy || this.selectedIds.length === 0 ? 0.35 : 1)
      .scale({ x: this.trashPressed ? 0.9 : 1, y: this.trashPressed ? 0.9 : 1 })
      .animation({ duration: 140, curve: Curve.EaseOut })
      .onTouch((event: TouchEvent) => {
        if (event.type === TouchType.Down) this.trashPressed = true;
        if (event.type === TouchType.Up || event.type === TouchType.Cancel) this.trashPressed = false;
      })
      .onClick(() => this.confirmBatchDelete())
    }
    .width('100%').constraintSize({ minHeight: 48 }).padding({ left: Space.xs, right: Space.xs })
    .backgroundColor(Palette.card()).borderRadius(Radius.card).clip(true)
    .margin({ bottom: 0 })
  }

  @Builder
  orb(symbol: string, label: string, action: () => void) {
    IconButton({ symbol: symbol, onTap: action }).id('vocab-action-' + symbol).accessibilityText(label)
  }

  // ForEach reuses stale row content if the key only contains the ID.
  private entryKey(entry: DictionaryEntry): string {
    return entry.id + ':' + (entry.enabled ? '1' : '0') + ':' + entry.phrase;
  }

  @Builder
  narrowBody() {
    Column() {
      if (this.entries.length === 0) {
        EmptyHint({
          symbol: 'vocab',
          title: this.loading ? '正在读取词典…' : '还没有词条',
          hint: '添加人名、术语或缩写，语音识别会自动优先命中。'
        })
      } else if (this.filtered().length === 0) {
        EmptyHint({ symbol: 'vocab', title: '没有匹配的词条', hint: '试试其他来源或搜索词。' })
      } else {
        Group() {
          Column() {
            ForEach(this.filtered(), (entry: DictionaryEntry, index: number) => {
              Column() {
                this.wordRow(entry)
                if (index < this.filtered().length - 1) {
                  Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 18, right: 18 })
                }
              }
              .width('100%').height(this.collapsingIds.indexOf(entry.id) >= 0 ? 0 : undefined)
              .opacity(this.fadingIds.indexOf(entry.id) >= 0 ? 0 : 1)
              .clip(true).transition(this.rowTransition())
            }, (entry: DictionaryEntry) => this.entryKey(entry))
          }.width('100%')
        }
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  entryAction(label: string, icon: Resource, ink: ResourceColor, action: () => void) {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Row() {
        Text(label).fontSize(16).fontWeight(FontWeight.Medium).fontColor(ink)
        Image(icon).width(17).height(17).fillColor(ink)
      }.width('100%').justifyContent(FlexAlign.SpaceBetween)
    }.width('100%').constraintSize({ minHeight: 48 }).padding({ left: 6, right: 6 })
      .borderRadius(12).backgroundColor(Color.Transparent).hoverEffect(HoverEffect.Highlight)
      .enabled(!this.busy).accessibilityText(label).onClick(action)
  }

  @Builder
  sourceTrack() {
    Stack({ alignContent: Alignment.Start }) {
      // Move by a full cell, including the 3vp gap.
      Row() {
        Row().width('100%').height(34).borderRadius(17).backgroundColor(Palette.card())
          .border({ width: 0.75, color: Palette.surfaceEdge() })
          .shadow({ radius: 8, offsetY: 2, color: '#171C3872' })
      }.width('33.333333%').padding({ left: 1.5, right: 1.5 })
        .translate({ x: (this.source * 100).toString() + '%' })
        .animation({ duration: 280, curve: Curve.FastOutSlowIn })
        .hitTestBehavior(HitTestMode.None)
      Row() {
        ForEach(VOCAB_SOURCES, (label: string, index: number) => {
          Button({ type: ButtonType.Capsule, stateEffect: false }) {
            Row({ space: 4 }) {
              if (index !== 0) {
                Image(index === 1 ? $r('app.media.vocab_sparkles') : $r('app.media.edit_pencil'))
                  .width(13).height(13).fillColor(index === this.source ? Palette.text1() : Palette.text2())
              }
              Text(label).minFontSize(11).maxFontSize(14).maxLines(1)
                .fontWeight(index === this.source ? 600 : 500)
                .fontColor(index === this.source ? Palette.text1() : Palette.text2())
            }.width('100%').justifyContent(FlexAlign.Center)
          }.layoutWeight(1).height(34).padding(0).backgroundColor(Color.Transparent)
            .accessibilitySelected(index === this.source).accessibilityText(label)
            .onClick(() => {
              if (this.busy || index === this.source) return;
              this.source = index;
              this.selectedIds = [];
            })
        }, (label: string) => label)
      }.width('100%')
    }.width('100%').padding({ left: 2.5, right: 2.5, top: 4, bottom: 4 })
      .backgroundColor(Palette.control()).borderRadius(21)
  }

  @Builder
  wordRow(entry: DictionaryEntry) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 12 }) {
        if (this.selecting) {
          // The enclosing native Button owns the single row selection action.
          Stack() {
            Checkbox().select(this.selectedIds.indexOf(entry.id) >= 0)
              .shape(CheckBoxShape.CIRCLE).selectedColor(Palette.accent())
              .unselectedColor(Palette.lineStrong()).mark({ strokeColor: Color.Transparent })
              .width(24).height(24).margin(0).focusable(false).accessibilityLevel('no')
            if (this.selectedIds.indexOf(entry.id) >= 0) {
              CheckMark({ iconSize: 13, ink: Palette.onAccent() })
            }
          }.hitTestBehavior(HitTestMode.None)
        }
        Text(entry.phrase).fontSize(Type.body)
          .fontColor(entry.enabled === true ? Palette.text1() : (this.selecting ? Palette.text2() : Palette.text3()))
          .layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        if (entry.enabled !== true) {
          if (this.selecting) {
            Text('已停用').fontSize(Type.caption).fontColor(Palette.text3())
          } else {
            Text('停用').fontSize(12).fontWeight(FontWeight.Medium).fontColor(Palette.text3()).offset({ y: -10 })
          }
        }
      }
      .width('100%').height('100%').padding({ left: 18, right: 18 })
    }
    .width('100%').height(54).padding(0).borderRadius(0).clip(true)
    .backgroundColor(this.selecting && this.selectedIds.indexOf(entry.id) >= 0 ? Palette.accentSoft() : Color.Transparent)
    // Keep native press feedback full-size; Group clips the outer corners.
    .accessibilityText(entry.phrase + (this.selecting ? '，选择词条' : '，编辑词条'))
    .accessibilitySelected(this.selecting && this.selectedIds.indexOf(entry.id) >= 0)
    .onClick(() => this.selectEntry(entry.id))
  }

  @Builder
  wideBody() {
    Row({ space: Space.md }) {
      Column() {
        this.listBody()
      }
      .width(360)
      .layoutWeight(0)

      if (this.selectedId.length > 0) {
        Column() {
          this.detailBody(true)
        }
        .layoutWeight(1)
      } else {
        Column() {
          EmptyHint({ symbol: 'vocab', title: '选一个词条', hint: '左侧列表里点开任意一条' })
        }
        .layoutWeight(1)
        .justifyContent(FlexAlign.Start)
      }
    }
    .width('100%')
    .alignItems(VerticalAlign.Top)
  }

  /** iOS vocabulary cards: phrase first, source marker, disabled state greyed out. */
  @Builder
  listBody() {
    if (this.entries.length === 0) {
      EmptyHint({
        symbol: 'vocab',
        title: this.loading ? '正在读取词典…' : '还没有词条',
        hint: '添加人名、术语或缩写，语音识别会自动优先命中。'
      })
    } else if (this.filtered().length === 0) {
      EmptyHint({ symbol: 'vocab', title: '没有匹配的词条', hint: '试试其他来源或搜索词。' })
    } else {
      Column({ space: Space.xxs }) {
        ForEach(this.filtered(), (entry: DictionaryEntry) => {
          VocabularyRow({
            phrase: entry.phrase,
            isEnabled: entry.enabled === true,
            selected: this.selectedId === entry.id,
            onSelect: () => {
              this.selectEntry(entry.id);
            }
          })
        }, (entry: DictionaryEntry) => this.entryKey(entry))
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
    }
  }

  /** iOS `VocabularyDetails`: 词条 / 详细信息 sections, note, enable toggle, delete. */
  @Builder
  detailBody(inline: boolean) {
    Scroll() {
      Column({ space: Space.sm }) {
        this.detailSectionTitle('词条')
        Group({ radius: Radius.control }) {
          Column({ space: Space.xs }) {
            if (this.editingPhrase) {
              Column({ space: Space.sm }) {
                InputField({
                  label: '修改词条',
                  placeholder: '输入专有名词或短语',
                  value: this.editDraft,
                  onInput: (value: string) => {
                    this.editDraft = value;
                  }
                })
                if (this.phraseError(this.editDraft, this.selectedId).length > 0) {
                  Text(this.phraseError(this.editDraft, this.selectedId))
                    .fontSize(Type.caption).fontColor(Palette.danger()).width('100%')
                }
                Row({ space: Space.sm }) {
                  PrimaryButton({
                    label: this.busy ? '保存中…' : '保存',
                    usable: !this.busy && this.phraseError(this.editDraft, this.selectedId).length === 0,
                    onTap: () => {
                      this.saveEditedPhrase();
                    }
                  })
                  TextButton({
                    label: '取消',
                    tone: 'quiet',
                    usable: !this.busy,
                    onTap: () => {
                      this.editingPhrase = false;
                      this.editDraft = '';
                    }
                  })
                }
                .width('100%')
              }
              .width('100%')
              .padding(Space.md)
            } else {
              Row({ space: Space.sm }) {
                Text(this.detailPhrase())
                  .fontSize(Type.section)
                  .lineHeight(Leading.section)
                  .fontWeight(FontWeight.Medium)
                  .fontColor(Palette.text1())
                  .layoutWeight(1)
                  .copyOption(CopyOptions.LocalDevice)
                TextButton({
                  label: '编辑',
                  icon: $r('app.media.edit_pencil'),
                  usable: !this.busy,
                  onTap: () => {
                    this.startEditPhrase();
                  }
                })
              }
              .width('100%')
              .padding(Space.md)
              .alignItems(VerticalAlign.Center)
            }
          }
          .width('100%')
          .alignItems(HorizontalAlign.Start)
        }

        this.detailSectionTitle('详细信息')
        Group({ radius: Radius.control }) {
          RowItem({ title: '添加方式', value: this.detailSource(), showDivider: true })
          RowItem({ title: '状态', value: this.detailEnabled() ? '已启用' : '已停用', showDivider: true })
          RowItem({ title: '使用次数', value: this.detailHits(), showDivider: true })
          RowItem({ title: '添加时间', value: this.detailSince(), showDivider: false })
        }

        SettingSwitch({
          label: '参与转写替换',
          hint: '停用后仍保留词条，但不会被替换',
          checked: this.detailEnabled(),
          showDivider: false,
          onToggle: (value: boolean) => {
            this.setEnabled(value);
          }
        })

        Text('确认后的中文词条会用于键盘候选。')
          .fontSize(Type.caption)
          .lineHeight(Leading.caption)
          .fontColor(Palette.text2())
          .width('100%')
          .padding({ left: 4, top: Space.xs })

        TextButton({
          label: '删除词条',
          symbol: 'delete',
          tone: 'danger',
          usable: this.selectedId.length > 0 && !this.busy,
          onTap: () => {
            this.confirmRemoveSelected();
          }
        })
        .width('100%')

        if (inline) {
          Row() {
            PrimaryButton({
              label: '完成',
              usable: true,
              onTap: () => {
                this.selectedId = '';
              }
            })
          }
          .width('100%')
          .padding({ top: Space.xs })
        }
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
    }
    .width('100%')
    .layoutWeight(1)
    .scrollBar(BarState.Off)
  }

  /** iOS `Section("…")` header above an inset-grouped card. */
  @Builder
  detailSectionTitle(title: string) {
    Text(title)
      .fontSize(Type.caption)
      .lineHeight(Leading.caption)
      .fontColor(Palette.text2())
      .width('100%')
      .padding({ left: 4, top: Space.xs })
  }

  @Builder
  sheetHost() {
    Row()
      .width(0)
      .height(0)
      .position({ x: 0, y: 0 })
      .bindSheet($$this.sheetOpen, this.vocabularySheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 560 : '100%',
        height: SheetSize.FIT_CONTENT,
        dragBar: false,
        showClose: false,
        radius: LengthMetrics.vp(Radius.sheet),
        onDisappear: () => {
          this.sheetOpen = false;
          Nav.releaseOverlay('library-sheet');
        }
      })
  }

  @Builder
  vocabularySheet() {
    if (this.sheetMode === SHEET_PRESETS) {
      Column({ space: Space.sm }) {
        Row() {
          Text('词库预设').layoutWeight(1).fontSize(Type.cardTitle).fontColor(Palette.text1())
          TextButton({ label: '关闭', onTap: () => this.closeSheet() })
        }.width('100%')
        Text('预设在鸿蒙端只读。选择词条可复制到添加表单，不会修改同步预设。')
          .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
        if (this.presets.length === 0) {
          Text(this.loading ? '正在读取…' : '暂无可用预设').fontColor(Palette.text2())
        } else {
          Scroll() {
            Column({ space: Space.sm }) {
              ForEach(this.presets, (preset: VocabPreset) => {
                Column() {
                  Text((preset.name || '未命名预设') + (preset.enabled === false ? ' · 已停用' : ''))
                    .fontSize(Type.label).fontColor(Palette.text1()).width('100%')
                  if (preset.url) {
                    Text((preset.sourceProject ? preset.sourceProject + ' · ' : '') +
                      '在线开源词库，在下方「添加专业词库」整库下载' + (preset.description ? ' · ' + preset.description : ''))
                      .fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
                  }
                  ForEach(preset.phrases ?? [], (phrase: string) => {
                    RowItem({ title: phrase, showChevron: true, onTap: () => {
                      this.draft = phrase;
                      this.sheetMode = SHEET_ADD;
                    } })
                  })
                }.width('100%')
              }, (preset: VocabPreset) => preset.id)
            }.width('100%')
          }.width('100%').constraintSize({ maxHeight: 320 })
        }
      }.width('100%').padding(Space.md)
    } else { this.sheetBody() }
  }

  private formValue(): string {
    return this.sheetMode === SHEET_DETAIL ? this.editDraft : this.draft;
  }

  private formError(): string {
    return this.phraseError(this.formValue(), this.sheetMode === SHEET_DETAIL ? this.selectedId : '');
  }

  @Builder
  sheetBody() {
    Column({ space: Space.sm }) {
      Row({ space: Space.xs }) {
        IconButton({ symbol: 'close', onTap: () => this.closeSheet() }).accessibilityText('取消').enabled(!this.busy)
        Text(this.sheetMode === SHEET_DETAIL ? '编辑词条' : '添加新词')
          .fontSize(Type.cardTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
          .layoutWeight(1).textAlign(TextAlign.Center)
        IconButton({ symbol: 'check', tint: 'accent', onTap: () => {
          if (this.sheetMode === SHEET_DETAIL) this.saveEditedPhrase(); else this.add();
        } }).accessibilityText('保存词条').enabled(!this.busy && this.formError().length === 0)
      }.width('100%')
      Row({ space: Space.xs }) {
        TextInput({ text: this.formValue(), placeholder: '支持中、英文组合，最多 20 字符' })
          .layoutWeight(1).height(52).fontSize(Type.label).fontColor(Palette.text1())
          .backgroundColor(Color.Transparent).padding({ left: Space.md, right: Space.xs })
          .enabled(!this.busy)
          .onChange((value: string) => { if (this.sheetMode === SHEET_DETAIL) this.editDraft = value; else this.draft = value; })
        Text(this.formValue().length.toString() + '/20').fontSize(Type.caption2).fontColor(Palette.text3())
          .margin({ right: Space.md })
      }.width('100%').height(52).backgroundColor(Palette.card())
      .border({ width: 1, color: Palette.line(), radius: 26 }).clip(true)
      if (this.formValue().trim().length > 0 && this.formError().length > 0) {
        Text(this.formError()).fontSize(Type.caption).fontColor(Palette.danger()).width('100%')
      }
      if (this.sheetMode === SHEET_DETAIL) {
        Column() {
          Divider().strokeWidth(0.5).color(Palette.line())
          this.entryAction(this.detailEnabled() ? '停用词条' : '启用词条',
            this.detailEnabled() ? $r('app.media.vocab_stop') : $r('app.media.vocab_check'), Palette.text1(),
            () => this.setEnabled(!this.detailEnabled()))
          Divider().strokeWidth(0.5).color(Palette.line()).opacity(0.55).width('calc(100% - 12vp)')
          this.entryAction('删除词条', $r('app.media.vocab_trash'), Palette.danger(), () => this.confirmRemoveSelected())
        }.width('100%')
      }
    }
    .width('100%').padding({ left: Space.md, right: Space.md, top: Space.md, bottom: Space.md })
    .alignItems(HorizontalAlign.Start)
  }
}

@Component
export struct CorrectionsPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;

  @State private rules: CorrectionRule[] = [];
  @State private pending: PendingCorrection[] = [];
  @State private pattern: string = '';
  @State private replacement: string = '';
  @State private query: string = '';
  @State private filter: number = 0;
  @State private error: string = '';
  @State private loading: boolean = false;
  @State private busy: boolean = false;
  @State private selectedId: string = '';
  @State @Watch('onSheetOwnership') private sheetOpen: boolean = false;
  private onSheetOwnership(): void {
    if (this.sheetOpen) Nav.acquireOverlay('library-sheet');
  }
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  private onOverlayBack(): void { if (!this.busy) this.closeSheet(); }
  @State private sheetMode: string = SHEET_ADD;

  aboutToAppear(): void {
    this.reload();
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private async reload(): Promise<void> {
    this.loading = true;
    try {
      this.rules = await Api.correctionRules();
      this.pending = await Api.pendingCorrections();
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.loading = false;
    }
  }

  private filtered(): CorrectionRule[] {
    const needle: string = this.query.trim().toLowerCase();
    const result: CorrectionRule[] = [];
    for (let index = 0; index < this.rules.length; index++) {
      const rule: CorrectionRule = this.rules[index];
      if (this.filter === 1 && rule.enabled !== true) continue;
      if (this.filter === 2 && rule.enabled === true) continue;
      if (needle.length > 0 &&
        (rule.pattern + ' ' + rule.replacement).toLowerCase().indexOf(needle) < 0) continue;
      result.push(rule);
    }
    return result;
  }

  private detailIndex(): number {
    for (let index = 0; index < this.rules.length; index++) {
      if (this.rules[index].id === this.selectedId) return index;
    }
    return -1;
  }

  private detailPattern(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.rules[index].pattern;
  }

  private detailReplacement(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.rules[index].replacement;
  }

  private detailEnabled(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.rules[index].enabled === true;
  }

  private detailLearned(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.rules[index].source === 'learned';
  }

  private detailSince(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return Fmt.relative(this.rules[index].createdAt ?? '');
  }

  private openSheet(mode: string): void {
    if (!this.sheetOpen && Nav.ownsOverlay('library-sheet')) return;
    this.sheetMode = mode;
    this.sheetOpen = true;
  }

  private closeSheet(): void {
    this.sheetOpen = false;
  }

  private selectRule(id: string): void {
    this.selectedId = id;
    if (!this.isWide()) this.openSheet(SHEET_DETAIL);
  }

  private async add(): Promise<void> {
    const pattern: string = this.pattern.trim();
    const replacement: string = this.replacement.trim();
    if (pattern.length === 0) return;
    this.busy = true;
    try {
      await Api.addCorrectionRule(pattern, replacement);
      this.pattern = '';
      this.replacement = '';
      this.closeSheet();
      notify('已添加纠正规则');
      await this.reload();
    } catch (error) {
      const message: string = (error as Error).message;
      this.error = message;
      notify('添加失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async setEnabled(enabled: boolean): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    try {
      await Api.setCorrectionRuleEnabled(id, enabled);
      notify(enabled ? '规则已启用' : '规则已停用');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async removeSelected(): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    try {
      await Api.removeCorrectionRule(id);
      this.selectedId = '';
      this.closeSheet();
      notify('已删除规则');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('删除失败：' + this.error);
    }
  }

  private async acceptSuggestion(id: string): Promise<void> {
    try {
      await Api.acceptCorrection(id);
      notify('已采纳为规则');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async rejectSuggestion(id: string): Promise<void> {
    try {
      await Api.rejectCorrection(id);
      notify('已忽略该建议');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    }
  }

  private async dismissAllSuggestions(): Promise<void> {
    if (this.busy || this.pending.length === 0) return;
    this.busy = true;
    try {
      await Api.dismissSuggestions();
      notify('已忽略全部建议');
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('操作失败：' + this.error);
    } finally {
      this.busy = false;
    }
  }

  build() {
    PageScaffold({
      title: '纠正规则',
      subtitle: this.rules.length.toString() + ' 条规则 · 在润色前替换',
      actionLabel: '新建规则',
      actionSymbol: 'add',
      scrollable: false,
      gap: Space.sm,
      onAction: () => {
        this.pattern = '';
        this.replacement = '';
        this.openSheet(SHEET_ADD);
      }
    }) {
      if (this.error.length > 0) {
        ErrorNote({
          message: this.error,
          onRetry: () => {
            this.reload();
          }
        })
      }
      this.filterRow()
      if (this.isWide()) {
        this.wideBody()
      } else {
        this.narrowBody()
      }
      this.sheetHost()
    }
  }

  @Builder
  filterRow() {
    Column({ space: Space.sm }) {
      SearchField({
        placeholder: '搜索规则，例如错字或正确写法',
        value: this.query,
        onInput: (value: string) => {
          this.query = value;
        }
      })
      Segmented({
        items: LIBRARY_FILTERS,
        selected: this.filter,
        onSelect: (index: number) => {
          this.filter = index;
        }
      })
      Row({ space: Space.sm }) {
        TonalButton({
          label: this.pending.length > 0 ? '学习建议 ' + this.pending.length.toString() : '学习建议',
          symbol: 'sparkles',
          usable: this.pending.length > 0,
          onTap: () => {
            this.openSheet(SHEET_SUGGEST);
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  narrowBody() {
    Scroll() {
      Column({ space: Space.sm }) {
        this.listBody()
      }
      .width('100%')
      .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
    }
    .width('100%')
    .layoutWeight(1)
    .align(Alignment.Top)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.Spring)
  }

  @Builder
  wideBody() {
    Row({ space: Space.md }) {
      Column() {
        Scroll() {
          Column({ space: Space.sm }) {
            this.listBody()
          }
          .width('100%')
          .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
        }
        .width('100%')
        .layoutWeight(1)
        .align(Alignment.Top)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      }
      .layoutWeight(5)
      .height('100%')

      Column() {
        if (this.detailIndex() >= 0) {
          Scroll() {
            Surface({ inset: Space.md }) {
              this.detailBody()
            }
          }
          .width('100%')
          .layoutWeight(1)
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        } else {
          Surface({ inset: Space.md }) {
            EmptyHint({
              symbol: 'corrections',
              title: '选一条规则',
              hint: '右侧可以启停或删除这条替换规则'
            })
          }
        }
      }
      .layoutWeight(4)
      .height('100%')
    }
    .width('100%')
    .layoutWeight(1)
    .alignItems(VerticalAlign.Top)
  }

  @Builder
  listBody() {
    if (this.loading && this.rules.length === 0) {
      Skeleton({ rows: 4 })
    } else if (this.filtered().length === 0) {
      if (this.rules.length === 0) {
        EmptyHint({
          symbol: 'corrections',
          title: '还没有规则',
          hint: '规则越具体越好，避免误伤正常文本'
        })
      } else {
        EmptyHint({
          symbol: 'search',
          title: '没有匹配的规则',
          hint: '换个关键词，或把筛选切回「全部」'
        })
      }
    } else {
      // Same row geometry as 词典: the replacement is the big line and the
      // original pattern sits above it, struck through.
      Group() {
        ForEach(this.filtered(), (rule: CorrectionRule, index: number) => {
          CorrectionRuleRow({
            pattern: rule.pattern,
            replacement: rule.replacement,
            source: rule.source === 'learned' ? 'learned' : 'manual',
            isEnabled: rule.enabled === true,
            selected: this.selectedId === rule.id,
            divider: index < this.filtered().length - 1,
            onSelect: () => {
              this.selectRule(rule.id);
            }
          })
        }, (rule: CorrectionRule) => rule.id)
      }
      Text('点按规则可查看来源、启停或删除。')
        .fontSize(Type.caption)
        .lineHeight(Leading.caption)
        .fontColor(Palette.text2())
        .width('100%')
    }
  }

  @Builder
  detailBody() {
    Column({ space: Space.sm }) {
      Column({ space: Space.xs }) {
        Text(this.detailPattern())
          .fontSize(Type.cardTitle)
          .lineHeight(Leading.cardTitle)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.text2())
          .decoration({ type: TextDecorationType.LineThrough, color: Palette.text3() })
          .width('100%')
        Text('↓')
          .fontSize(Type.caption)
          .fontColor(Palette.text3())
        Text(this.detailReplacement())
          .fontSize(Type.cardTitle)
          .lineHeight(Leading.cardTitle)
          .fontWeight(FontWeight.Medium)
          .fontColor(Palette.text1())
          .width('100%')
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)

      Row({ space: Space.xs }) {
        if (this.detailLearned()) {
          Tag({ text: '自动学习', tone: 'accent' })
        } else {
          Tag({ text: '手动添加', tone: 'neutral' })
        }
        Tag({
          text: this.detailEnabled() ? '已启用' : '已停用',
          tone: this.detailEnabled() ? 'success' : 'neutral'
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)

      Text('创建于 ' + this.detailSince())
        .fontSize(Type.caption)
        .lineHeight(Leading.caption)
        .fontColor(Palette.text3())
        .width('100%')

      SettingSwitch({
        label: '启用这条规则',
        hint: '停用后润色阶段会跳过它',
        checked: this.detailEnabled(),
        showDivider: false,
        onToggle: (value: boolean) => {
          this.setEnabled(value);
        }
      })

      Row({ space: Space.sm }) {
        if (!this.isWide()) {
          PrimaryButton({
            label: '完成',
            onTap: () => {
              this.closeSheet();
            }
          })
        }
        TextButton({
          label: '删除规则',
          symbol: 'trash',
          tone: 'danger',
          onTap: () => {
            this.removeSelected();
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  @Builder
  addBody() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '新建规则',
        hint: '把「听错的样子」替换成「正确的写法」'
      })
      InputField({
        label: '错误的写法',
        placeholder: '例如「霍姆式」',
        value: this.pattern,
        onInput: (value: string) => {
          this.pattern = value;
        }
      })
      InputField({
        label: '正确的写法',
        placeholder: '例如「HarmonyOS」',
        value: this.replacement,
        onInput: (value: string) => {
          this.replacement = value;
        }
      })
      Row({ space: Space.sm }) {
        PrimaryButton({
          label: this.busy ? '保存中…' : '添加规则',
          usable: !this.busy && this.pattern.trim().length > 0,
          onTap: () => {
            this.add();
          }
        })
        TextButton({
          label: '取消',
          tone: 'quiet',
          onTap: () => {
            this.closeSheet();
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.End)
    }
    .width('100%')
  }

  @Builder
  suggestionsBody() {
    Scroll() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '学习建议',
        hint: '模型从历史里发现的重复纠正，采纳后成为规则'
      })
      if (this.pending.length === 0) {
        EmptyHint({
          symbol: 'sparkles',
          title: '暂时没有新建议',
          hint: '多改几处同样的错字，模型会把它提出来'
        })
      } else {
        Column({ space: Space.sm }) {
          Row() {
            TextButton({
              label: '全部忽略',
              tone: 'quiet',
              usable: !this.busy,
              onTap: () => {
                this.dismissAllSuggestions();
              }
            })
          }
          .width('100%')
          .justifyContent(FlexAlign.End)
          ForEach(this.pending, (item: PendingCorrection) => {
            Surface({ inset: Space.sm }) {
              Column({ space: Space.xs }) {
                Text(item.pattern + ' → ' + item.replacement)
                  .fontSize(Type.body)
                  .lineHeight(Leading.body)
                  .fontColor(Palette.text1())
                  .width('100%')
                Row({ space: Space.xs }) {
                  TonalButton({
                    label: '接受',
                    symbol: 'check',
                    onTap: () => {
                      this.acceptSuggestion(item.id);
                    }
                  })
                  TextButton({
                    label: '忽略',
                    tone: 'quiet',
                    onTap: () => {
                      this.rejectSuggestion(item.id);
                    }
                  })
                }
                .width('100%')
                .justifyContent(FlexAlign.Start)
              }
              .width('100%')
              .alignItems(HorizontalAlign.Start)
            }
          }, (item: PendingCorrection) => item.id)
        }
        .width('100%')
      }
    }
    .width('100%')
    }
    .width('100%')
    .scrollBar(BarState.Off)
  }

  @Builder
  sheetBody() {
    Column({ space: Space.md }) {
      if (this.sheetMode === SHEET_ADD) {
        this.addBody()
      } else if (this.sheetMode === SHEET_SUGGEST) {
        this.suggestionsBody()
      } else if (this.sheetMode === SHEET_DETAIL) {
        this.detailBody()
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xl })
  }

  @Builder
  sheetHost() {
    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.sheetOpen, this.sheetBody, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 560 : '100%',
        height: this.isWide() ? SheetSize.FIT_CONTENT : SheetSize.MEDIUM,
        dragBar: true,
        showClose: this.sheetMode !== SHEET_DETAIL,
        radius: LengthMetrics.vp(Radius.sheet),
        onDisappear: () => {
          this.sheetOpen = false;
          Nav.releaseOverlay('library-sheet');
        }
      })
  }
}

/**
 * 风格：`StyleLibraryView` 的「我的风格 / 风格市场」两段同页。
 *
 * 页标题固定为「风格」；顶部是一条钉住的搜索框 + 与 Dock 双向绑定的 `styleSection`
 * 分段（0 = 我的风格，1 = 风格市场）。卡片是 iOS `StyleCard` + `StyleSummary`：
 * 36pt 图标块、名称与「使用中」徽标、三行简介、caption 元信息，右侧一枚 capsule。
 * 两段共用一个 sheet 锚点与同一套两栏骨架，切段只按需首次加载市场。
 */
@Component
export struct StylePage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @StorageLink('backendRevision') revision: number = 0;

  /** 当前段：0 = 我的风格，1 = 风格市场。 */
  @StorageLink('styleSection') @Watch('onStyleSection') segment: number = 0;
  @State private error: string = '';

  // ── 本地风格包 ────────────────────────────────────────────────────────────
  @State private query: string = '';
  @State private filter: number = 0;
  @State private packs: StylePack[] = [];
  @StorageLink('reduceMotion') reduceStyleMotion: boolean = false;
  @State private stylesEditing: boolean = false;
  @State private creatingStyle: boolean = false;
  @State private createTab: number = 0;
  @State private contentTab: number = 0;
  @State private styleScrolled: boolean = false;
  private styleScroller: Scroller = new Scroller();
  @State private active: string = '';
  @State private loading: boolean = false;
  @State private busy: boolean = false;
  @State private selectedId: string = '';
  @State private newName: string = '';
  @State private newPrompt: string = '';
  @State private draftPrompt: string = '';
  private editId: string = '';
  private viewActive: boolean = false;
  private readGeneration: number = 0;
  private marketGeneration: number = 0;
  private marketSearchTimer: number = -1;
  @StorageLink('githubLogin') @Watch('onLoginSnapshot') loginSnapshot: LoginSnapshot = new LoginSnapshot();

  private onLoginSnapshot(): void {
    this.loginBusy = this.loginSnapshot.busy;
    this.loginCode = this.loginSnapshot.code;
    this.loginState = this.loginSnapshot.message;
    if (this.loginSnapshot.login.length > 0) {
      this.signedIn = true;
      if (this.viewActive && this.segment === 1) this.reloadMarket();
    }
  }

  // ── 风格市场（原独立的市场页状态，整组搬入本页） ─────────────────────────
  @State private marketQuery: string = '';
  private marketSort: string = '';
  @State private marketPacks: MarketplacePack[] = [];
  @State private marketSelectedId: string = '';
  @State private marketSelectedPack: MarketplacePack | undefined = undefined;
  @State private marketLoading: boolean = false;
  private marketLoadedKey: string | undefined = undefined;
  @State private marketError: string = '';
  @State private marketRefreshing: boolean = false;
  @State private marketSearchExpanded: boolean = false;
  @StorageLink('marketView') marketView: string = 'list';
  @State private marketContentTab: number = 0;
  @State private marketLimit: number = 50;
  @State private marketHasMore: boolean = false;
  @State private marketDetailData: MarketplaceDetail | undefined = undefined;
  @State private marketDetailLoading: boolean = false;
  @State private marketDetailError: string = '';
  private marketDetailGeneration: number = 0;
  @State private signedIn: boolean = false;
  @State private loginState: string = '';
  @State private loginCode: string = '';
  @State private loginBusy: boolean = false;
  @State private likedIds: string[] = [];
  @State private confirmedLikeCounts: Map<string, number> = new Map();

  // ── 两段共用的半模态：一个锚点 + sheetMode 决定内容 ───────────────────────
  @State @Watch('onSheetOwnership') private sheetOpen: boolean = false;
  private onSheetOwnership(): void {
    if (this.sheetOpen) Nav.acquireOverlay('library-sheet');
  }
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  private onOverlayBack(): void { if (!this.busy) this.closeSheet(); }
  @State private sheetMode: string = SHEET_DETAIL;

  aboutToAppear(): void {
    this.viewActive = true;
    this.onLoginSnapshot();
    LoginSession.resume();
    this.reload();
    this.onStyleSection();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.readGeneration++;
    this.marketGeneration++;
    this.marketDetailGeneration++;
    this.marketLoading = false;
    this.marketRefreshing = false;
    if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
    this.marketSearchTimer = -1;
    // Polling belongs to the process, not this page.
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private onStyleSection(): void {
    if (this.segment !== 1) {
      this.marketGeneration++;
      this.marketDetailGeneration++;
      this.marketDetailLoading = false;
      this.marketView = 'list';
      if (this.sheetMode === SHEET_MARKET) this.sheetOpen = false;
      this.marketLoading = false;
      this.marketRefreshing = false;
      if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
      this.marketSearchTimer = -1;
    } else if (!this.marketLoading && this.marketLoadedKey !== this.marketKey(this.marketQuery, this.marketSort)) {
      this.reloadMarket();
    }
  }

  /** iOS `PinnedSearchBar` 的占位文案只有一句「搜索风格」。 */
  private searchPlaceholder(): string {
    return '搜索风格';
  }

  private searchValue(): string {
    return this.segment === 1 ? this.marketQuery : this.query;
  }

  private onSearchInput(value: string): void {
    if (this.segment === 1) {
      this.marketQuery = value;
      this.marketGeneration++;
      if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
      this.marketSearchTimer = -1;
      if (value.trim().length === 0) {
        this.reloadMarket();
      } else {
        this.marketSearchTimer = setTimeout(() => {
          this.marketSearchTimer = -1;
          this.reloadMarket();
        }, 300);
      }
      return;
    }
    this.query = value;
  }

  // ── 本地风格包 ────────────────────────────────────────────────────────────

  private async reload(): Promise<void> {
    const generation: number = ++this.readGeneration;
    this.loading = true;
    try {
      const packs: StylePack[] = await Api.stylePacks();
      const snapshot: SettingsSnapshot = await Api.settings();
      if (!this.viewActive || generation !== this.readGeneration) return;
      this.packs = packs;
      this.active = snapshot.preferences.activeStylePackId ?? '';
      this.error = '';
    } catch (error) {
      if (this.viewActive && generation === this.readGeneration) this.error = (error as Error).message;
    } finally {
      if (generation === this.readGeneration) this.loading = false;
    }
  }

  private filtered(): StylePack[] {
    const needle: string = this.query.trim().toLowerCase();
    const result: StylePack[] = [];
    for (let index = 0; index < this.packs.length; index++) {
      const pack: StylePack = this.packs[index];
      if (this.filter === 1 && pack.enabled === false) continue;
      if (this.filter === 2 && pack.enabled !== false) continue;
      if (needle.length > 0 &&
        (pack.name + ' ' + (pack.description ?? '')).toLowerCase().indexOf(needle) < 0) continue;
      result.push(pack);
    }
    return result;
  }

  private detailIndex(): number {
    for (let index = 0; index < this.packs.length; index++) {
      if (this.packs[index].id === this.selectedId) return index;
    }
    return -1;
  }

  private styleName(pack: StylePack): string {
    switch (pack.id) {
      case 'builtin.raw': return '原文';
      case 'builtin.light': return '口语精简';
      case 'builtin.formal': return '商务邮件';
      case 'builtin.structured': return '要点纪要';
      default: return pack.name;
    }
  }

  private styleDescription(pack: StylePack): string {
    switch (pack.id) {
      case 'builtin.raw': return '保留原始转写';
      case 'builtin.light': return '去语气词，保持自然';
      case 'builtin.formal': return '清晰礼貌的邮件格式';
      case 'builtin.structured': return '整理为条理要点';
      default: return pack.description ?? '';
    }
  }

  private detailName(): string {
    const index: number = this.detailIndex();
    return index < 0 ? '' : this.styleName(this.packs[index]);
  }

  private detailDescription(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return this.styleDescription(this.packs[index]);
  }

  private detailPrompt(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    return this.packs[index].prompt;
  }

  private detailEnabled(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.packs[index].enabled !== false;
  }

  private detailBuiltIn(): boolean {
    const index: number = this.detailIndex();
    return index >= 0 && this.packs[index].kind === 'builtin';
  }

  private detailActive(): boolean {
    return this.selectedId.length > 0 && this.selectedId === this.active;
  }

  private openSheet(mode: string): void {
    if (this.busy || (!this.sheetOpen && Nav.ownsOverlay('library-sheet'))) return;
    this.sheetMode = mode;
    this.sheetOpen = true;
  }

  private closeSheet(): void {
    if (this.busy) return;
    this.sheetOpen = false;
  }

  private selectPack(id: string): void {
    if (this.busy) return;
    this.selectedId = id;
    this.draftPrompt = '';
    if (!this.isWide()) this.openSheet(SHEET_DETAIL);
  }

  private openContent(tab: number): void {
    if (this.busy || this.detailIndex() < 0) return;
    this.contentTab = tab;
    this.openSheet(SHEET_STYLE_CONTENT);
  }

  private examplesText(): string {
    const index: number = this.detailIndex();
    if (index < 0) return '';
    const examples: StylePackExample[] = this.packs[index].examples ?? [];
    return examples.map((example: StylePackExample) => (example.title ? example.title + '\n' : '') +
      '原文\n' + example.input + '\n\n结果\n' + example.output).join('\n\n');
  }

  private async copyStyleContent(): Promise<void> {
    const text: string = this.contentTab === 0 ? this.detailPrompt() : this.examplesText();
    if (text.length === 0) return;
    try { await Api.copyText(text); notify('已复制内容'); }
    catch (error) { notify('复制失败：' + (error as Error).message); }
  }

  private startEdit(): void {
    if (this.busy || this.detailIndex() < 0) return;
    this.editId = this.selectedId;
    this.draftPrompt = this.detailPrompt();
    this.openSheet(SHEET_EDIT);
  }

  private startCreate(): void {
    if (this.busy) return;
    this.newName = '';
    this.newPrompt = STYLE_PROMPT_TEMPLATE;
    this.createTab = 0;
    this.creatingStyle = true;
  }

  private async createPack(): Promise<void> {
    const name: string = this.newName.trim();
    const prompt: string = this.newPrompt;
    if (name.length === 0 || this.busy) return;
    this.busy = true;
    try {
      await Api.createStylePack(name, prompt);
      if (!this.viewActive) return;
      this.newName = '';
      this.newPrompt = '';
      this.creatingStyle = false;
      notify('已创建风格「' + name + '」');
      await this.reload();
    } catch (error) {
      if (this.viewActive) {
        this.error = (error as Error).message;
        notify('创建失败：' + this.error);
      }
    } finally {
      this.busy = false;
    }
  }

  private async savePrompt(): Promise<void> {
    const id: string = this.editId;
    const prompt: string = this.draftPrompt;
    if (id.length === 0 || this.busy) return;
    this.busy = true;
    try {
      await Api.updateStylePrompt(id, prompt);
      if (!this.viewActive) return;
      if (this.editId === id && this.sheetMode === SHEET_EDIT) this.sheetOpen = false;
      notify('提示词已保存');
      await this.reload();
    } catch (error) {
      if (this.viewActive) {
        this.error = (error as Error).message;
        notify('保存失败：' + this.error);
      }
    } finally {
      this.busy = false;
    }
  }

  private async setEnabled(enabled: boolean): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0 || this.busy) return;
    this.busy = true;
    try {
      await Api.setStylePackEnabled(id, enabled);
      if (!this.viewActive) return;
      notify(enabled ? '风格已启用' : '风格已停用');
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('操作失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async activate(id: string): Promise<void> {
    if (id.length === 0 || id === this.active || this.busy) return;
    this.busy = true;
    try {
      await Api.activateStylePack(id);
      if (!this.viewActive) return;
      notify('已切换为当前风格');
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('切换失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async exportZip(id: string, name: string): Promise<void> {
    if (id.length === 0 || this.busy) return;
    this.busy = true;
    try { const note: string = await Api.exportStylePack(id, name); if (this.viewActive) notify(note); }
    catch (error) { if (this.viewActive) { this.error = (error as Error).message; notify('导出失败：' + this.error); } }
    finally { this.busy = false; }
  }

  private async importZip(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try {
      const note: string = await Api.importStylePack();
      if (!this.viewActive) return;
      notify(note);
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('导入失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async resetBuiltinSelected(): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0 || this.busy || !this.detailBuiltIn()) return;
    this.busy = true;
    try {
      await Api.resetBuiltinStylePack(id);
      if (!this.viewActive) return;
      notify('已恢复内置风格默认提示词');
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('恢复失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async removeSelected(): Promise<void> {
    const id: string = this.selectedId;
    if (id.length === 0 || this.busy || this.detailBuiltIn()) return;
    this.busy = true;
    try {
      await Api.deleteStylePack(id);
      if (!this.viewActive) return;
      if (this.selectedId === id) { this.selectedId = ''; this.sheetOpen = false; }
      notify('已删除风格包');
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('删除失败：' + this.error); }
    } finally { this.busy = false; }
  }

  // ── 风格市场 ──────────────────────────────────────────────────────────────

  private marketKey(query: string, sort: string): string {
    return JSON.stringify([query.trim(), sort]);
  }

  private async reloadMarket(resetLimit: boolean = true): Promise<void> {
    if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
    this.marketSearchTimer = -1;
    const generation: number = ++this.marketGeneration;
    const query: string = this.marketQuery.trim();
    const sort: string = this.marketSort;
    const key: string = this.marketKey(query, sort);
    if (this.marketLoadedKey !== key) {
      this.marketPacks = [];
      this.marketHasMore = false;
      this.marketLoadedKey = undefined;
    }
    if (resetLimit) this.marketLimit = 50;
    const limit: number = this.marketLimit;
    const before: number = this.marketPacks.length;
    this.marketLoading = true;
    this.marketError = '';
    try {
      // Fetch the list first: supplementary account status must not delay or
      // fail the public catalogue.
      const packs: MarketplacePack[] = await Api.marketplace(query, sort, limit);
      if (!this.viewActive || generation !== this.marketGeneration) return;
      const seen: Set<string> = new Set<string>();
      const unique: MarketplacePack[] = packs.filter((pack: MarketplacePack) => {
        if (seen.has(pack.id)) return false;
        seen.add(pack.id);
        return true;
      });
      this.marketPacks = unique;
      this.marketError = '';
      this.marketHasMore = packs.length >= limit && limit < 500 && (resetLimit || unique.length > before);
      this.marketLoadedKey = key;
      // Supplemental auth must not hold the public list in its loading state.
      this.refreshMarketAuth(generation);
    } catch (error) {
      if (!this.viewActive || generation !== this.marketGeneration) return;
      const reason: string = (error as Error).message;
      console.error('[OpenLess Market] list failed: ' + reason);
      this.marketError = '风格市场加载失败：' + reason;
    } finally {
      if (generation === this.marketGeneration) {
        this.marketLoading = false;
        this.marketRefreshing = false;
      }
    }
  }

  private async refreshMarketAuth(generation: number): Promise<void> {
    try {
      const auth = await Api.marketplaceAuthStatus();
      if (!this.viewActive || generation !== this.marketGeneration || this.loginBusy) return;
      this.signedIn = auth.signedIn === true;
      this.loginState = this.signedIn
        ? (this.loginState.startsWith('已登录') ? this.loginState : '已登录 GitHub') : '';
    } catch (error) {
      console.warn('[OpenLess Market] account status unavailable');
    }
  }

  private loadMoreMarket(): void {
    if (this.marketLoading || this.busy || !this.marketHasMore || this.marketSearchTimer >= 0) return;
    this.marketLimit = Math.min(500, this.marketLimit + 50);
    this.reloadMarket(false);
  }

  private visibleMarket(): MarketplacePack[] {
    return this.marketPacks;
  }

  private marketActive(pack: MarketplacePack): boolean {
    const installed: StylePack | undefined = this.packs.find((local: StylePack) => StyleEditing.installed(pack, [local]));
    return installed !== undefined && installed.id === this.active && installed.enabled !== false;
  }

  private async loadMarketDetail(id: string): Promise<void> {
    const generation: number = ++this.marketDetailGeneration;
    this.marketDetailData = undefined;
    this.marketDetailError = '';
    this.marketDetailLoading = true;
    try {
      // Yield the first frame to the card summary before entering the native bridge.
      await new Promise<void>((resolve) => { setTimeout(() => resolve(), 32); });
      if (!this.viewActive || generation !== this.marketDetailGeneration || this.marketView === 'list') return;
      const detail: MarketplaceDetail = await Api.marketplaceDetail(id);
      if (!this.viewActive || generation !== this.marketDetailGeneration || id !== this.marketSelectedId) return;
      this.marketDetailData = detail;
    } catch (error) {
      if (this.viewActive && generation === this.marketDetailGeneration) this.marketDetailError = (error as Error).message;
    } finally {
      if (generation === this.marketDetailGeneration) this.marketDetailLoading = false;
    }
  }

  private loginLabel(): string {
    if (this.loginState.length > 0) return this.loginState;
    return 'GitHub 登录';
  }

  private cancelLogin(): void {
    LoginSession.cancel().catch(() => notify('取消登录失败，请重试'));
  }

  private async startLogin(): Promise<void> {
    if (this.loginBusy || this.busy || !this.viewActive) return;
    await LoginSession.start();
  }

  private async toggleLogin(): Promise<void> {
    if (this.loginBusy || this.busy) return;
    if (this.signedIn) {
      this.loginBusy = true;
      try {
        await Api.marketplaceLogout();
        LoginSession.signedOut();
        if (!this.viewActive) return;
        this.signedIn = false;
        this.loginState = '';
        this.loginCode = '';
        this.likedIds = [];
        notify('已退出 GitHub');
      } catch (error) {
        if (this.viewActive) { this.error = (error as Error).message; notify('退出失败：' + this.error); }
      } finally { this.loginBusy = false; }
      if (this.viewActive) await this.reloadMarket();
      return;
    }
    await this.startLogin();
  }

  private marketDetailIndex(): number {
    for (let index = 0; index < this.marketPacks.length; index++) {
      if (this.marketPacks[index].id === this.marketSelectedId) return index;
    }
    return -1;
  }

  private selectedMarketSummary(): MarketplacePack | undefined {
    if (this.marketDetailData?.id === this.marketSelectedId) return this.marketDetailData;
    if (this.marketSelectedPack?.id === this.marketSelectedId) return this.marketSelectedPack;
    return this.marketPacks.find((pack: MarketplacePack) => pack.id === this.marketSelectedId);
  }

  private marketDetailName(): string {
    return this.selectedMarketSummary()?.name ?? '';
  }

  private marketDetailDescription(): string {
    return this.selectedMarketSummary()?.description ?? '';
  }

  private marketDetailMeta(): string {
    const pack: MarketplacePack | undefined = this.selectedMarketSummary();
    if (pack === undefined) return '';
    return (pack.authorLogin || '社区') + ' · 下载 ' + (pack.downloadCount ?? 0).toString() + ' · 喜欢 ' +
      (this.confirmedLikeCounts.get(pack.id) ?? pack.likeCount ?? 0).toString();
  }

  private selectMarketPack(pack: MarketplacePack): void {
    if (this.busy || this.marketView !== 'list') return;
    const id = pack.id;
    const reuse = this.marketSelectedId === id && (this.marketDetailLoading || this.marketDetailData?.id === id);
    this.marketSelectedId = id;
    this.marketSelectedPack = pack;
    if (this.marketSearchExpanded) this.getUIContext().getFocusController().clearFocus();
    this.marketView = 'detail';
    if (!reuse) this.loadMarketDetail(id);
  }

  private async downloadMarketDetail(): Promise<void> {
    if (this.busy) return;
    this.busy = true;
    try { notify(await Api.downloadMarketplacePack(this.marketSelectedId, this.marketDetailName())); }
    catch (error) { notify('下载失败：' + (error as Error).message); }
    finally { this.busy = false; }
  }

  private closeMarketSearch(): void {
    this.onSearchInput('');
    this.marketSearchExpanded = false;
    this.getUIContext().getFocusController().clearFocus();
  }

  private installedMarketPack(): StylePack | undefined {
    const remote: MarketplacePack | undefined = this.selectedMarketSummary();
    if (remote === undefined) return undefined;
    return this.packs.find((local: StylePack) => StyleEditing.installed(remote, [local]));
  }

  private marketPrimaryLabel(): string {
    if (this.busy) return '处理中…';
    const local: StylePack | undefined = this.installedMarketPack();
    if (local === undefined) return '下载并安装';
    return local.id === this.active && local.enabled !== false ? '当前使用' : '使用此风格';
  }

  private async marketPrimaryAction(): Promise<void> {
    if (this.busy) return;
    const local: StylePack | undefined = this.installedMarketPack();
    if (local === undefined) { await this.install(this.marketSelectedId); return; }
    if (local.id === this.active && local.enabled !== false) return;
    this.busy = true;
    let failure: string = '';
    try {
      if (local.enabled === false) await Api.setStylePackEnabled(local.id, true);
      await Api.activateStylePack(local.id);
    } catch (error) { failure = (error as Error).message; }
    finally {
      if (this.viewActive) {
        await this.reload();
        if (failure.length > 0) { this.error = failure; notify('切换失败：' + failure); }
        else notify('已使用此风格');
      }
      this.busy = false;
    }
  }

  private openMarketContent(tab: number): void {
    this.marketContentTab = tab;
    this.marketView = 'content';
  }

  private marketContentText(): string {
    const local: StylePack | undefined = this.installedMarketPack();
    if (this.marketContentTab === 0) return this.marketDetailData?.prompt ?? local?.prompt ?? '';
    const examples: StylePackExample[] = local?.examples ?? [];
    return examples.map((example: StylePackExample) => (example.title ? example.title + '\n' : '') +
      '原文\n' + example.input + '\n\n结果\n' + example.output).join('\n\n');
  }

  private async copyMarketContent(): Promise<void> {
    const text: string = this.marketContentText();
    if (text.length === 0) return;
    try { await Api.copyText(text); notify('已复制内容'); }
    catch (error) { notify('复制失败：' + (error as Error).message); }
  }

  private marketInstalled(pack: MarketplacePack): boolean {
    return StyleEditing.installed(pack, this.packs);
  }

  private marketLiked(id: string): boolean {
    return this.likedIds.indexOf(id) >= 0;
  }

  private async install(id: string): Promise<void> {
    if (id.length === 0 || this.busy) return;
    const pack: MarketplacePack | undefined = this.marketSelectedId === id ? this.selectedMarketSummary()
      : this.marketPacks.find((item: MarketplacePack) => item.id === id);
    if (pack === undefined || this.marketInstalled(pack)) return;
    this.busy = true;
    try {
      await Api.installMarketplacePack(id);
      if (!this.viewActive) return;
      notify('已安装到本机');
      // Installed badges derive from the confirmed local pack snapshot. Do not
      // replace the market list, query, selection or scroll state on return.
      await this.reload();
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('安装失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async like(id: string): Promise<void> {
    if (id.length === 0 || this.busy) return;
    this.busy = true;
    try {
      const result = await Api.likePack(id);
      if (!this.viewActive) return;
      this.likedIds = this.likedIds.filter((old: string) => old !== id);
      if (result.alreadyLiked) this.likedIds = this.likedIds.concat([id]);
      this.confirmedLikeCounts.set(id, result.likeCount);
      notify(result.alreadyLiked ? '已点赞' : '已取消点赞');
    } catch (error) {
      if (this.viewActive) { this.error = (error as Error).message; notify('点赞操作失败：' + this.error); }
    } finally { this.busy = false; }
  }

  build() {
    if (this.segment === 0) {
      this.stylesRoot()
    } else {
      this.marketRoot()
    }
  }

  @Builder
  stylesRoot() {
    Column({ space: Space.sm }) {
      this.stylesToolbar()
      Scroll(this.styleScroller) {
        Column({ space: 12 }) {
          Text('风格').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold).fontColor(Palette.text1()).width('100%')
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => this.reload() })
          }
          this.localListBody()
          if (!this.loading && this.packs.length === 0) {
            PrimaryButton({ label: '浏览风格市场', onTap: () => Nav.go(Nav.MARKET) })
            TextButton({ label: '导入风格', tone: 'quiet', onTap: () => this.importZip() })
          }
          if (this.isWide() && this.detailIndex() >= 0) {
            Surface({ inset: Space.md }) { this.localDetailBody() }
          }
        }
        .width('100%').padding({ top: Space.xs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      }
      .id('installed-style-list').width('100%').layoutWeight(1).align(Alignment.Top)
      .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
      .onDidScroll(() => { this.styleScrolled = this.styleScroller.currentOffset().yOffset > 20; })
      Stack() {
        this.sheetHost()
      }.width(0).height(0).position({ x: 0, y: 0 })
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
  }

  @Builder
  stylesToolbar() {
    Stack({ alignContent: Alignment.Center }) {
      Text('风格').fontSize(Type.navTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
        .opacity(this.styleScrolled ? 1 : 0).hitTestBehavior(HitTestMode.None)
      Row() {
        Blank().layoutWeight(1)
        Button({ type: ButtonType.Circle }) {
          Stack() {
            Image($r('app.media.edit_pencil')).width(18).height(18).fillColor($r('app.color.subpage_ink'))
              .opacity(this.stylesEditing ? 0 : 1)
              .animation({ duration: this.reduceStyleMotion ? 0 : 180, curve: Curve.EaseOut })
              .rotate({ angle: this.stylesEditing ? 90 : 0 })
              .scale({ x: this.stylesEditing ? 0.45 : 1, y: this.stylesEditing ? 0.45 : 1 })
              .animation({ duration: this.reduceStyleMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
            Stack() {
              Row().width(13.3).height(1.65).borderRadius(1).backgroundColor(Palette.text1())
              Row().height(13.3).width(1.65).borderRadius(1).backgroundColor(Palette.text1())
            }.width(18).height(18).opacity(this.stylesEditing ? 1 : 0)
              .animation({ duration: this.reduceStyleMotion ? 0 : 180, curve: Curve.EaseOut })
              .rotate({ angle: this.stylesEditing ? 45 : -45 })
              .scale({ x: this.stylesEditing ? 1 : 0.45, y: this.stylesEditing ? 1 : 0.45 })
              .animation({ duration: this.reduceStyleMotion ? 0 : 280, curve: curves.cubicBezierCurve(0.2, 1.45, 0.35, 1) })
          }
        }.width(44).height(44).padding(0).backgroundColor($r('app.color.subpage_glass'))
          .border({ width: 0.75, color: Palette.glassEdge() })
          .id('style-edit-mode').accessibilityText(this.stylesEditing ? '完成编辑' : '编辑风格').enabled(!this.busy)
          .onClick(() => { this.stylesEditing = !this.stylesEditing; })
        Stack({ alignContent: Alignment.End }) {
          Button({ type: ButtonType.Circle }) {
            Stack() {
              Row().width(12.8).height(1.74).borderRadius(1).backgroundColor(Palette.accent())
              Row().height(12.8).width(1.74).borderRadius(1).backgroundColor(Palette.accent())
            }
          }.width(44).height(44).padding(0).backgroundColor($r('app.color.subpage_glass'))
            .border({ width: 0.75, color: Palette.glassEdge() })
            .id('style-import-open').accessibilityText('导入风格包').enabled(!this.busy && !this.stylesEditing)
            .onClick(() => { this.importZip(); })
        }.height(44).clip(true).opacity(this.stylesEditing ? 0 : 1)
          .animation({ duration: this.reduceStyleMotion ? 0 : 180, curve: Curve.EaseOut })
          .width(this.stylesEditing ? 0 : 54).translate({ x: this.stylesEditing ? 18 : 0 })
          .scale({ x: this.stylesEditing ? 0.5 : 1, y: this.stylesEditing ? 0.5 : 1 })
          .animation({ duration: this.reduceStyleMotion ? 0 : 300, curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) })
      }.width('100%').bindContentCover($$this.creatingStyle, this.createBody, {
        onAppear: () => { Nav.acquireOverlay('style-create'); },
        onDisappear: () => { Nav.releaseOverlay('style-create'); }
      })
    }.width('100%').height(52)
  }

  @Builder
  marketRoot() {
    Stack() {
      Column() { this.marketListRoot() }.width('100%').height('100%')
        .visibility(this.marketView === 'list' ? Visibility.Visible : Visibility.Hidden)
      if (this.marketView === 'detail') {
        this.marketDetailBody()
      } else if (this.marketView === 'content') {
        this.marketContentBody()
      }
    }.width('100%').height('100%')
  }

  @Builder
  marketListRoot() {
    Column({ space: Space.sm }) {
      Row({ space: 10 }) {
        IconButton({ symbol: 'chevron_left', onTap: () => Nav.back() }).accessibilityText('返回')
        Text('风格市场').fontSize(Type.navTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
          .layoutWeight(1).textAlign(TextAlign.Center)
        Row().width(44).height(44).hitTestBehavior(HitTestMode.None)
      }.width('100%').height(52)
      if (this.loginCode.length > 0) {
        Banner({ title: '在 GitHub 输入授权码', text: this.loginCode, action: '复制',
          onAction: () => { Api.copyText(this.loginCode); } })
      }
      Stack({ alignContent: Alignment.Bottom }) {
        Refresh({ refreshing: $$this.marketRefreshing }) {
          Scroll() {
            Column({ space: 12 }) {
              if (this.marketError.length > 0) {
                ErrorNote({ message: '无法加载风格市场：' + this.marketError, onRetry: () => this.reloadMarket() })
              }
              this.marketListBody()
              if (this.marketHasMore) {
                TextButton({ label: this.marketLoading ? '加载中…' : '加载更多', tone: 'quiet',
                  usable: !this.marketLoading, onTap: () => this.loadMoreMarket() })
              }
            }.width('100%').padding({ top: Space.xs, bottom: 80 })
          }.width('100%').height('100%').scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
            .onScrollEdge((edge: Edge) => { if (edge === Edge.Bottom) this.loadMoreMarket(); })
        }.width('100%').height('100%').clip(true).onRefreshing(() => this.reloadMarket())
        MarketSearchBar({ value: $marketQuery, expanded: this.marketSearchExpanded,
          onExpand: () => { this.marketSearchExpanded = true; },
          onInput: (value: string) => this.onSearchInput(value), onClose: () => this.closeMarketSearch() })
      }.width('100%').layoutWeight(1)
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
  }

  /**
   * 一条搜索行 + 段切换 + 段内独占的筛选/动作。搜索框始终单独一行，
   * 动作按钮一律走 `Flex` 换行，不会把输入框挤窄。
   */
  @Builder
  filterRow() {
    Column({ space: Space.xs }) {
      SearchField({
        placeholder: this.searchPlaceholder(),
        value: this.searchValue(),
        onInput: (value: string) => {
          this.onSearchInput(value);
        }
      })

      if (this.segment === 1) {
        if (this.loginCode.length > 0) {
          Banner({
            title: '在浏览器输入配对码',
            text: this.loginCode,
            action: '复制配对码',
            actionSymbol: 'copy',
            onAction: () => {
              Api.copyText(this.loginCode);
              notify('已复制配对码');
            }
          })
        }

      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  /** Legacy account footer (no category or ordering controls). */
  @Builder
  marketFooter() {
    Row() {
      SymbolGlyph(symbolOf('person'))
        .fontSize(Size.iconSmall)
        .fontColor([Palette.text2()])
      TextButton({
        label: this.loginBusy ? '取消授权' : this.loginLabel(),
        tone: 'quiet',
        usable: !this.busy,
        onTap: () => {
          if (this.loginBusy) this.cancelLogin();
          else this.toggleLogin();
        }
      })
    }
    .width('100%')
    .padding({ top: Space.sm })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  narrowBody() {
    Scroll() {
      Column({ space: Space.sm }) {
        this.listBody()
        this.marketFooter()
      }
      .width('100%')
      .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
    }
    .width('100%')
    .layoutWeight(1)
    .align(Alignment.Top)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.Spring)
  }

  @Builder
  wideBody() {
    Row({ space: Space.md }) {
      Column() {
        Scroll() {
          Column({ space: Space.sm }) {
            this.listBody()
            this.marketFooter()
          }
          .width('100%')
          .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
        }
        .width('100%')
        .layoutWeight(1)
        .align(Alignment.Top)
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.Spring)
      }
      .layoutWeight(5)
      .height('100%')

      this.detailPane()
    }
    .width('100%')
    .layoutWeight(1)
    .alignItems(VerticalAlign.Top)
  }

  /** 右栏：按段取各自的选中项；没有选中就提示。 */
  @Builder
  detailPane() {
    Column() {
      if (this.segment === 1) {
        if (this.marketDetailIndex() >= 0) {
          Scroll() {
            Column() {
              Surface({ inset: Space.md }) {
                this.marketDetailBody()
              }
            }
            .width('100%')
            .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
          }
          .width('100%')
          .layoutWeight(1)
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        } else {
          Surface({ inset: Space.md }) {
            EmptyHint({
              symbol: 'marketplace',
              title: '选一个社区风格包',
              hint: '右侧显示作者、下载量与安装、点赞操作'
            })
          }
        }
      } else {
        if (this.detailIndex() >= 0) {
          Scroll() {
            Column() {
              Surface({ inset: Space.md }) {
                this.localDetailBody()
              }
            }
            .width('100%')
            .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
          }
          .width('100%')
          .layoutWeight(1)
          .align(Alignment.Top)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.Spring)
        } else {
            EmptyHint({
              symbol: 'style',
              title: '选一个风格包',
              hint: '右侧可以改提示词、设为当前风格或导出 ZIP'
            })
        }
      }
    }
    .layoutWeight(4)
    .height('100%')
  }

  @Builder
  listBody() {
    if (this.segment === 1) {
      this.marketListBody()
    } else {
      this.localListBody()
    }
  }

  @Builder
  localListBody() {
    if (this.loading && this.packs.length === 0) {
      Skeleton({ rows: 4 })
    } else if (this.packs.length === 0) {
      EmptyHint({
        symbol: this.packs.length === 0 ? 'style' : 'search',
        title: this.packs.length === 0 ? '还没有添加风格' : '没有匹配的风格',
        hint: this.packs.length === 0
          ? '去风格市场挑选模板，或用右上角加号导入风格文件。'
          : '试试其他关键词。'
      })
    } else {
      Column({ space: 12 }) {
        ForEach(this.packs, (pack: StylePack, index: number) => {
          InstalledStyleCard({
            reduceMotion: this.reduceStyleMotion, actionDelay: Math.min(index, 6) * 24,
            name: this.styleName(pack), description: this.styleDescription(pack),
            active: pack.id === this.active && pack.enabled !== false,
            editing: this.stylesEditing, removable: pack.kind !== 'builtin',
            usable: !this.busy, disabled: pack.enabled === false,
            onOpen: () => this.selectPack(pack.id),
            onUse: () => this.activate(pack.id),
            onRemove: () => { this.selectedId = pack.id; this.openSheet(SHEET_CONFIRM); }
          })
        }, (pack: StylePack) => pack.id)
      }
      .width('100%')
    }
  }

  @Builder
  marketListBody() {
    if (this.marketLoading && this.marketPacks.length === 0) {
      Column({ space: Space.sm }) {
        LoadingProgress().width(36).height(36).color(Palette.accent())
        Text('正在加载风格市场…')
          .fontSize(Type.label).fontColor(Palette.text2())
      }.width('100%').padding({ top: 56, bottom: 56 }).justifyContent(FlexAlign.Center)
    } else if (this.visibleMarket().length === 0 && this.marketError.length === 0) {
      Column({ space: 10 }) {
        Stack({ alignContent: Alignment.TopStart }) {
          Row().width(52).height(32).borderRadius(10).backgroundColor(Palette.bgElevated())
            .border({ width: 1, color: Palette.line() }).shadow({ radius: 3, offsetY: 2, color: '#0F000000' })
            .position({ x: 14, y: 14 })
          Row().width(11.5).height(11.5).borderRadius(6).border({ width: 1.5, color: '#7A869D' })
            .position({ x: 21.25, y: 24.25 })
          Row().width(6.45).height(1.5).borderRadius(1).backgroundColor('#7A869D')
            .rotate({ angle: 45 }).position({ x: 29.5, y: 35 })
          Row().width(20).height(4).borderRadius(2).backgroundColor('#857A869D').position({ x: 38, y: 24 })
          Row().width(14).height(4).borderRadius(2).backgroundColor('#247A869D').position({ x: 38, y: 32 })
        }.width(80).height(60).accessibilityLevel('no')
        Text(this.marketQuery.trim() ? '未找到「' + this.marketQuery.trim() + '」相关风格' : '未找到相关风格')
          .fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.text1()).textAlign(TextAlign.Center)
        Text('换个场景关键词试试，或清空后浏览全部模板。').fontSize(Type.label).fontColor(Palette.text2())
          .textAlign(TextAlign.Center)
        Button('清空搜索', { type: ButtonType.Capsule }).height(38).padding({ left: 18, right: 18 })
          .backgroundColor(Palette.bgElevated()).fontColor(Palette.text1()).fontSize(Type.label)
          .border({ width: 0.5, color: Palette.lineStrong() }).onClick(() => this.onSearchInput(''))
      }.width('100%').padding({ top: 56, bottom: 56 })
    } else {
      Column({ space: 12 }) {
        ForEach(this.visibleMarket(), (pack: MarketplacePack) => {
          MarketStyleCard({ name: pack.name, description: pack.description ?? '', author: pack.authorLogin || '社区',
            downloads: pack.downloadCount ?? 0, installed: this.marketInstalled(pack), active: this.marketActive(pack), busy: this.busy,
            liked: this.marketLiked(pack.id), likes: this.confirmedLikeCounts.get(pack.id) ?? pack.likeCount ?? 0,
            onOpen: () => this.selectMarketPack(pack), onInstall: () => this.install(pack.id), onLike: () => this.like(pack.id) })
        }, (pack: MarketplacePack) => pack.id)
      }.width('100%')
    }
  }

  /** 本地风格包详情，宽屏右栏与窄屏 sheet 共用。 */
  @Builder
  localDetailBody() {
    Column({ space: Space.sm }) {
      Text(this.detailName())
        .fontSize(Type.cardTitle)
        .lineHeight(Leading.cardTitle)
        .fontWeight(FontWeight.Medium)
        .fontColor(Palette.text1())
        .width('100%')

      Row({ space: Space.xs }) {
        if (this.detailActive()) {
          Tag({ text: '使用中', tone: 'accent' })
        }
        if (this.detailBuiltIn()) {
          Tag({ text: '内置', tone: 'neutral' })
        } else {
          Tag({ text: '自定义', tone: 'neutral' })
        }
        Tag({
          text: this.detailEnabled() ? '已启用' : '已停用',
          tone: this.detailEnabled() ? 'success' : 'neutral'
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)

      if (this.detailDescription().length > 0) {
        Text(this.detailDescription())
          .fontSize(Type.label)
          .lineHeight(Leading.label)
          .fontColor(Palette.text2())
          .width('100%')
      }

      Group() {
        RowItem({ title: '语音提示词', showChevron: true, onTap: () => this.openContent(0) })
        RowItem({ title: '使用示例', showChevron: true, showDivider: false, onTap: () => this.openContent(1) })
      }

      SettingSwitch({
        label: '启用这个风格',
        hint: '停用后不会出现在切换列表里',
        checked: this.detailEnabled(),
        showDivider: false,
        onToggle: (value: boolean) => {
          this.setEnabled(value);
        }
      })

      Row({ space: Space.sm }) {
        if (!this.detailActive()) {
          TonalButton({
            label: '设为当前风格',
            symbol: 'check',
            usable: !this.busy && this.detailEnabled(),
            onTap: () => {
              this.activate(this.selectedId);
            }
          })
        }
        TonalButton({
          label: '编辑提示词',
          symbol: 'edit',
          usable: !this.busy,
          onTap: () => this.startEdit()
        })
        .id('style-edit-open')
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)

      Row({ space: Space.sm }) {
        TextButton({
          label: '导出 ZIP',
          symbol: 'copy',
          tone: 'quiet',
          onTap: () => {
            this.exportZip(this.selectedId, this.detailName());
          }
        })
        if (this.detailBuiltIn()) {
          TextButton({
            label: '恢复默认',
            symbol: 'refresh',
            tone: 'quiet',
            usable: !this.busy,
            onTap: () => {
              this.resetBuiltinSelected();
            }
          })
        } else {
          TextButton({
            label: '删除',
            symbol: 'trash',
            tone: 'danger',
            usable: !this.busy,
            onTap: () => {
              this.openSheet(SHEET_CONFIRM);
            }
          })
        }
        if (!this.isWide()) {
          TextButton({
            label: '关闭',
            tone: 'quiet',
            onTap: () => {
              this.closeSheet();
            }
          })
        }
      }
      .width('100%')
      .justifyContent(FlexAlign.Start)
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }

  /** 市场风格包详情，宽屏右栏与窄屏 sheet 共用。 */
  @Builder
  marketDetailBody() {
    Column({ space: Space.md }) {
      Row({ space: 4 }) {
        this.marketTool('close', '关闭', true, () => { this.marketView = 'list'; })
        Text(this.marketDetailName()).fontSize(Type.navTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
          .layoutWeight(1).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
        this.marketTool(this.marketLiked(this.marketSelectedId) ? 'heart_fill' : 'heart',
          this.marketLiked(this.marketSelectedId) ? '取消收藏' : '收藏', !this.busy, () => this.like(this.marketSelectedId))
        this.marketTool('download', '下载到本地', !this.busy, () => this.downloadMarketDetail())
        this.marketTool(this.installedMarketPack() ? 'check' : 'install', this.installedMarketPack() ? '已安装' : '安装到本地',
          !this.busy && !this.installedMarketPack(), () => this.install(this.marketSelectedId))
      }.width('100%').height(52)
      Scroll() {
        Column({ space: Space.md }) {
          Surface({ inset: Space.md }) {
            Column({ space: 10 }) {
              Row({ space: 12 }) {
                Column() {
                  SymbolGlyph(symbolOf('style')).fontSize(Size.icon).fontColor([Palette.accent()])
                }.width(36).height(36).justifyContent(FlexAlign.Center)
                  .backgroundColor(Palette.accentSoft()).borderRadius(Radius.control)
                Column({ space: Space.xxs }) {
                  Text(this.marketDetailName()).fontSize(Size.toolbarIcon).fontWeight(FontWeight.Bold).fontColor(Palette.text1()).width('100%')
                  Text(this.marketDetailDescription()).fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text2()).width('100%')
                }.layoutWeight(1).alignItems(HorizontalAlign.Start)
              }.width('100%')
              Text(this.marketDetailMeta()).fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
            }.width('100%')
          }
          Group() {
            RowItem({ title: '语音提示词', showChevron: true, onTap: () => this.openMarketContent(0) })
            RowItem({ title: '使用示例', showChevron: true, showDivider: false, onTap: () => this.openMarketContent(1) })

          }
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => this.reload() })
          }
          PrimaryButton({ label: this.marketPrimaryLabel(),
            usable: !this.busy && this.marketSelectedId.length > 0 && this.marketPrimaryLabel() !== '当前使用',
            onTap: () => this.marketPrimaryAction() })
            .width('100%').height(48).id('market-detail-primary')
        }.width('100%').padding({ bottom: Space.md })
      }.width('100%').layoutWeight(1).align(Alignment.Top).scrollBar(BarState.Off)
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
  }

  @Builder
  marketTool(icon: string, label: string, usable: boolean, action: () => void) {
    Button({ type: ButtonType.Circle }) {
      SymbolGlyph(symbolOf(icon)).fontSize(20).fontColor([icon === 'heart_fill' ? Palette.accent() : Palette.text1()])
    }.width(44).height(44).padding(0).backgroundColor($r('app.color.subpage_glass'))
      .accessibilityText(label).enabled(usable).onClick(() => action())
  }

  @Builder
  marketDetailHeader(title: string) {
    Row({ space: Space.sm }) {
      IconButton({ symbol: 'chevron_left', onTap: () => Nav.back() }).accessibilityText('返回').enabled(!this.busy)
      Text(title).fontSize(Type.navTitle).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
        .layoutWeight(1).textAlign(TextAlign.Center).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      Row().width(44).height(44).hitTestBehavior(HitTestMode.None)
    }.width('100%').height(52)
  }

  @Builder
  marketContentBody() {
    Column({ space: Space.md }) {
      this.marketDetailHeader(this.marketContentTab === 0 ? '语音提示词' : '使用示例')
      CapsuleTrack({ chips: [{ label: '语音提示词', symbol: '', tint: 'neutral' }, { label: '使用示例', symbol: '', tint: 'neutral' }],
        selected: this.marketContentTab, onSelect: (index: number) => { this.marketContentTab = index; } })
      Scroll() {
        Column({ space: Space.md }) {
          if (this.marketDetailLoading && this.marketContentTab === 0) {
            Skeleton({ rows: 3 })
          } else if (this.marketDetailError.length > 0 && this.marketContentTab === 0) {
            ErrorNote({ message: this.marketDetailError, onRetry: () => this.loadMarketDetail(this.marketSelectedId) })
          } else {
            Surface({ inset: Space.md }) {
              Text(this.marketContentText() || (this.marketContentTab === 0 ? '暂无语音提示词' :
                (this.installedMarketPack() === undefined ? '安装后可查看使用示例' : '暂无使用示例')))
                .fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1())
                .width('100%').copyOption(CopyOptions.LocalDevice)
            }
          }
        }.width('100%')
      }.width('100%').layoutWeight(1).align(Alignment.Top).scrollBar(BarState.Off)
      TextButton({ label: '复制内容', tone: 'quiet', usable: this.marketContentText().length > 0,
        onTap: () => this.copyMarketContent() })
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
  }

  private async copyCreateTab(): Promise<void> {
    const prompt: boolean = this.createTab === 0;
    const text: string = prompt ? this.newPrompt : STYLE_TEMPLATE_EXAMPLES.map((ex: StylePackExample) =>
      ex.title + '\n口述原文\n' + ex.input + '\n润色输出\n' + ex.output).join('\n\n');
    try {
      await Api.copyText(text);
      notify(prompt ? '已复制语音提示词' : '已复制使用示例');
    } catch (error) { notify('复制失败：' + (error as Error).message); }
  }

  @Builder
  createBody() {
    Column({ space: 12 }) {
      Row() {
        IconButton({ symbol: 'chevron_left', onTap: () => { this.creatingStyle = false; } })
          .enabled(!this.busy).accessibilityText('返回')
        Text(this.createTab === 0 ? '语音提示词' : '使用示例').fontSize(Type.navTitle).fontColor(Palette.text1())
          .fontWeight(FontWeight.Medium).layoutWeight(1).textAlign(TextAlign.Center)
        IconButton({ symbol: 'copy', onTap: () => this.copyCreateTab() }).accessibilityText('复制内容')
          .enabled(this.createTab !== 0 || this.newPrompt.length > 0)
      }.width('100%').height(52)
      Segmented({ items: ['语音提示词', '使用示例'], selected: this.createTab,
        onSelect: (index: number) => { this.createTab = index; } })
      Scroll() {
        Column({ space: 12 }) {
          if (this.createTab === 0) {
            Surface({ inset: Space.md }) {
              Column({ space: 12 }) {
                Row() {
                  Text('语音提示词').fontSize(Type.label).fontWeight(FontWeight.Medium).fontColor(Palette.text1())
                  Blank()
                  Text('v1.2.0').fontSize(Type.caption).fontColor(Palette.text2())
                }.width('100%')
                TextArea({ text: this.newPrompt }).width('100%').padding(0).backgroundColor(Color.Transparent)
                  .fontSize(Type.body).fontColor(Palette.text1()).lineHeight(Leading.body)
                  .onChange((value: string) => { this.newPrompt = value; })
              }.width('100%')
            }
            InputField({ label: '名称', placeholder: '例如「工作邮件」', value: this.newName,
              onInput: (value: string) => { this.newName = value; } })
            PrimaryButton({ label: this.busy ? '保存中…' : '保存风格',
              usable: !this.busy && this.newName.trim().length > 0, onTap: () => this.createPack() })
              .id('style-create-save')
          } else {
            ForEach(STYLE_TEMPLATE_EXAMPLES, (ex: StylePackExample) => {
              Surface({ inset: Space.md }) {
                Column({ space: 12 }) {
                  Text(ex.title ?? '').fontSize(Type.caption).fontColor(Palette.text2()).fontWeight(FontWeight.Medium)
                  Column({ space: 4 }) {
                    Text('口述原文').fontSize(Type.caption).fontColor(Palette.text2())
                    Text(ex.input).fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.text2())
                  }.width('100%').alignItems(HorizontalAlign.Start)
                  Divider().strokeWidth(0.5).color(Palette.line()).opacity(0.55)
                  Column({ space: 4 }) {
                    Text('润色输出').fontSize(Type.caption).fontColor(Palette.accent())
                    Text(ex.output).fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1())
                  }.width('100%').alignItems(HorizontalAlign.Start)
                }.width('100%').alignItems(HorizontalAlign.Start)
              }
            }, (ex: StylePackExample) => ex.input)
          }
        }.width('100%').padding({ bottom: Space.xl })
      }.width('100%').layoutWeight(1).align(Alignment.Top).scrollBar(BarState.Off)
    }.width('100%').height('100%').backgroundColor(Palette.bg()).padding({ left: Space.md, right: Space.md })
  }

  @Builder
  editBody() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '编辑提示词',
        hint: this.detailName()
      })
      InputField({
        label: '系统提示词',
        placeholder: '你是一位…，把口语整理成…',
        value: this.draftPrompt,
        multiline: true,
        onInput: (value: string) => {
          this.draftPrompt = value;
        }
      })
      Row({ space: Space.sm }) {
        PrimaryButton({
          label: this.busy ? '保存中…' : '保存',
          usable: !this.busy,
          onTap: () => {
            this.savePrompt();
          }
        })
        .id('style-edit-save')
        TextButton({
          label: '取消',
          tone: 'quiet',
          usable: !this.busy,
          onTap: () => {
            this.openSheet(SHEET_DETAIL);
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.End)
    }
    .width('100%')
  }

  @Builder
  confirmBody() {
    Column({ space: Space.md }) {
      SheetTitle({
        title: '删除风格包',
        hint: '删除后提示词与设置都无法恢复；内置风格可以重新安装'
      })
      Text('「' + this.detailName() + '」将从本机移除。')
        .fontSize(Type.body)
        .lineHeight(Leading.body)
        .fontColor(Palette.text2())
        .width('100%')
      Row({ space: Space.sm }) {
        PrimaryButton({
          label: '删除',
          destructive: true,
          usable: !this.busy,
          onTap: () => {
            this.removeSelected();
          }
        })
        TextButton({
          label: '取消',
          tone: 'quiet',
          usable: !this.busy,
          onTap: () => {
            this.openSheet(SHEET_DETAIL);
          }
        })
      }
      .width('100%')
      .justifyContent(FlexAlign.End)
    }
    .width('100%')
  }

  @Builder
  styleContentBody() {
    Column({ space: Space.md }) {
      SheetTitle({ title: this.detailName(), actionLabel: '返回详情', onAction: () => this.openSheet(SHEET_DETAIL) })
      Segmented({ items: ['语音提示词', '使用示例'], selected: this.contentTab,
        onSelect: (index: number) => { this.contentTab = index; } })
      Scroll() {
        Text(this.contentTab === 0 ? this.detailPrompt() : (this.examplesText() || '暂无使用示例'))
          .fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1())
          .width('100%').copyOption(CopyOptions.LocalDevice)
      }.width('100%').constraintSize({ maxHeight: 420 }).scrollBar(BarState.Auto)
      TextButton({ label: '复制内容', tone: 'quiet',
        usable: (this.contentTab === 0 ? this.detailPrompt() : this.examplesText()).length > 0,
        onTap: () => this.copyStyleContent() })
    }.width('100%')
  }

  @Builder
  sheetBody() {
    Column({ space: Space.md }) {
      if (this.sheetMode === SHEET_DETAIL) {
        SheetTitle({
          title: '风格详情',
          actionLabel: '完成',
          onAction: () => {
            this.closeSheet();
          }
        })
        .id('style-detail-done')
        this.localDetailBody()
      } else if (this.sheetMode === SHEET_EDIT) {
        this.editBody()
      } else if (this.sheetMode === SHEET_CONFIRM) {
        this.confirmBody()
      } else if (this.sheetMode === SHEET_MARKET) {
        this.marketDetailBody()
      } else if (this.sheetMode === SHEET_STYLE_CONTENT) {
        this.styleContentBody()
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xl })
  }

  @Builder
  sheetHost() {
    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.sheetOpen, this.sheetBody, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 560 : '100%',
        height: this.isWide() ? SheetSize.FIT_CONTENT : SheetSize.MEDIUM,
        dragBar: true,
        showClose: this.sheetMode !== SHEET_DETAIL,
        radius: LengthMetrics.vp(Radius.sheet),
        onDisappear: () => {
          this.sheetOpen = false;
          Nav.releaseOverlay('library-sheet');
        }
      })
  }
}

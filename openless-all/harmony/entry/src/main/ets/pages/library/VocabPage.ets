import { VocabularyRow } from '../../components/library/LibraryPresentation';
import { Fmt } from '../../common/Format';
import { LengthMetrics } from '@kit.ArkUI';
import { Layout, Leading, Motion, Palette, Radius, Space, Type } from '../../common/Theme';
import {
  CardPressModifier,
  IconButton,
  PressFeedback,
  CheckMark,
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
  PrimaryButton,
  RowItem,
  SearchField,
  SettingSwitch,
  TextButton,
  notify
} from '../../components/Kit';
import { Nav } from '../../components/Nav';
import { Store } from '../../common/Store';
import { ConfirmDialog } from '../../components/ConfirmDialog';
import { Api, mergeVocabPresetStore, VocabPreset, VocabPresetStore } from '../../data/Api';
import { DictionaryEntry } from '../../data/Types';
import { MemorySections } from '../../components/library/MemorySections';
import { SHEET_ADD, SHEET_DETAIL } from './SheetModes';
import { readLibraryList } from './ReadLibraryList';

const SHEET_PRESETS: string = 'presets';
/**
 * iOS `VocabularySource.filters` — `.all`, `.learned`, `.manual`.
 * Core classifies an entry by its note marker, exactly like
 * `CoreVocabularyEntry.classifiedSource` (`shared_types::LEARNED_VOCAB_NOTE`).
 */
const VOCAB_SOURCES: string[] = ['全部', '自动记忆', '手动添加'];


const LEARNED_VOCAB_NOTE: string = '从手改中自动收集';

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
  @StorageLink('backendRevision') @Watch('onBackendRevision') revision: number = 0;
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
  private editOriginalId: string = '';
  private editOriginalPhrase: string = '';
  @State private confirmTitle: string = '';
  @State private confirmMessage: string = '';
  @State private confirmLabel: string = '删除';
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  private confirmIds: string[] = [];
  private confirmPhrases: Map<string, string> = new Map<string, string>();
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
  // Selection writes always replace the array. Reuse its index across all row bindings.
  private indexedSelection: string[] = [];
  private selectedSet: Set<string> = new Set<string>();
  @State private fadingIds: string[] = [];
  @State private collapsingIds: string[] = [];
  private viewActive: boolean = false;
  private vocabVisit: number = 0;
  private readGeneration: number = 0;
  private enabledDuringRead: Map<string, boolean> = new Map<string, boolean>();

  aboutToAppear(): void {
    this.viewActive = true;
    Store.put<boolean>('vocabSelecting', false);
    Store.put<number>('vocabFilesTick', (AppStorage.get<number>('vocabFilesTick') ?? 0) + 1);
    this.reload();
  }

  private endRemoval?: () => void;

  aboutToDisappear(): void {
    this.viewActive = false;
    this.vocabVisit++;
    this.endRemoval?.();
    this.fadingIds = [];
    this.collapsingIds = [];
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
    // Any portrait window (phoneLayout === portrait) uses a single column.
    return !this.phoneLayout && this.bp !== Layout.SM && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  private onBackendRevision(): void {
    if (this.viewActive && !this.busy) this.reload();
  }

  private async reload(): Promise<void> {
    if (!this.viewActive) return;
    const generation: number = ++this.readGeneration;
    this.enabledDuringRead.clear();
    this.error = '';
    this.loading = true;
    try {
      const entries: DictionaryEntry[] = await readLibraryList('list_vocab') as DictionaryEntry[];
      if (!this.viewActive || generation !== this.readGeneration) return;
      if (this.enabledDuringRead.size > 0) {
        for (const entry of entries) {
          const enabled = this.enabledDuringRead.get(entry.id);
          if (enabled !== undefined) entry.enabled = enabled;
        }
        this.enabledDuringRead.clear();
      }
      const apply = (): void => {
        this.entries = entries;
        if (this.selectedIds.length > 0) {
          const visible = new Set<string>(this.filtered().map((entry: DictionaryEntry) => entry.id));
          this.selectedIds = this.selectedIds.filter((id: string) => visible.has(id));
        }
      };
      if (this.reduceMotion) apply();
      else this.getUIContext().animateTo({ duration: Motion.base, curve: Curve.EaseInOut }, apply);
      this.loading = false;
      try {
        const store = await readLibraryList('list_vocab_presets') as VocabPresetStore;
        if (this.viewActive && generation === this.readGeneration) this.presets = mergeVocabPresetStore(store);
      } catch (error) {
        if (this.viewActive && generation === this.readGeneration && !this.error) this.error = '词典预设读取失败，请重试';
      }
    } catch (error) {
      if (this.viewActive && generation === this.readGeneration && !this.error) this.error = (error as Error).message;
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

  private matchesVocab(entry: DictionaryEntry, source: number, needle: string): boolean {
    const origin: string = this.sourceOf(entry);
    if (source === 1 && origin !== 'learned') return false;
    if (source === 2 && origin !== 'manual') return false;
    return !needle || entry.phrase.toLowerCase().includes(needle);
  }

  private filtered(): DictionaryEntry[] {
    const needle: string = this.query.trim().toLowerCase();
    const source: number = this.source;
    return this.entries.filter((entry: DictionaryEntry): boolean => this.matchesVocab(entry, source, needle));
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
    if (!this.entries.some((entry: DictionaryEntry) => entry.id === id)) return;
    this.selectedId = id;
    this.startEditPhrase();
    if (!this.isWide()) this.openSheet(SHEET_DETAIL);
  }

  private startEditPhrase(): void {
    const current: string = this.detailPhrase();
    if (current.length === 0) return;
    this.editOriginalId = this.selectedId;
    this.editOriginalPhrase = current;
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
    const visit = this.vocabVisit;
    const draft = this.editDraft;
    const next: string = draft.trim();
    if (!this.viewActive || !this.editingPhrase || id.length === 0 || this.busy) return;
    if (id !== this.editOriginalId || this.detailPhrase() !== this.editOriginalPhrase) {
      notify('词条已变化，未保存。请复制草稿后重新打开词条');
      return;
    }
    const validation: string = this.phraseError(next, id);
    if (validation.length > 0) { notify(validation); return; }
    this.busy = true;
    try {
      if (next !== this.detailPhrase()) await Api.updateVocabulary(id, next);
      if (!this.viewActive || visit !== this.vocabVisit || id !== this.selectedId || !this.editingPhrase) return;
      if (this.editDraft !== draft) {
        this.editOriginalPhrase = next;
        notify('上次修改已保存，当前草稿尚未保存');
        await this.reload();
        return;
      }
      this.editingPhrase = false;
      this.editDraft = '';
      this.closeSheet();
      notify('已更新词条');
      await this.reload();
    } catch (error) {
      if (!this.viewActive || visit !== this.vocabVisit || id !== this.selectedId || !this.editingPhrase) return;
      const message: string = (error as Error).message;
      this.error = message;
      notify('更新失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async add(): Promise<void> {
    if (!this.viewActive || !this.sheetOpen || this.sheetMode !== SHEET_ADD || this.busy) return;
    const visit = this.vocabVisit;
    const draft = this.draft;
    const phrase: string = draft.trim();
    const current = (): boolean => this.viewActive && visit === this.vocabVisit && this.sheetOpen &&
      this.sheetMode === SHEET_ADD && this.draft === draft;
    const validation: string = this.phraseError(phrase);
    if (validation.length > 0) { notify(validation); return; }
    this.busy = true;
    try {
      await Api.addVocabulary(phrase);
      if (!current()) return;
      this.draft = '';
      this.closeSheet();
      notify('已添加「' + phrase + '」');
      await this.reload();
    } catch (error) {
      if (!current()) return;
      const message: string = (error as Error).message;
      this.error = message;
      notify('添加失败：' + message);
    } finally {
      this.busy = false;
    }
  }

  private async setEnabled(enabled: boolean): Promise<void> {
    const id: string = this.selectedId;
    if (!this.viewActive || id.length === 0 || this.busy || this.detailIndex() < 0) return;
    const visit = this.vocabVisit;
    this.busy = true;
    try {
      await Api.setVocabularyEnabled(id, enabled);
      if (!this.viewActive || visit !== this.vocabVisit) return;
      if (this.loading) this.enabledDuringRead.set(id, enabled);
      this.entries = this.entries.map((entry: DictionaryEntry): DictionaryEntry => {
        if (entry.id !== id) return entry;
        return { id: entry.id, phrase: entry.phrase, enabled: enabled, note: entry.note,
          hits: entry.hits, createdAt: entry.createdAt };
      });
      notify(enabled ? '已启用该词条' : '已停用该词条');
    } catch (error) {
      if (!this.viewActive || visit !== this.vocabVisit) return;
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
    const selected = new Set<string>(ids);
    this.confirmPhrases.clear();
    for (const entry of this.entries) {
      if (selected.has(entry.id)) this.confirmPhrases.set(entry.id, entry.phrase);
    }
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
    this.confirmPhrases.clear();
    this.confirmKind = '';
    this.confirmController?.close();
    // Release only from ConfirmDialog's disappearance callback.
  }

  private acceptConfirm(): void {
    if (!this.deleteConfirmOpen || this.busy) return;
    const ids: string[] = this.confirmIds.slice();
    const kind: string = this.confirmKind;
    const phrase: string = this.confirmPhrases.get(ids[0]) || '';
    const complete = this.confirmPhrases.size === ids.length;
    for (const entry of this.entries) {
      if (this.confirmPhrases.get(entry.id) === entry.phrase) this.confirmPhrases.delete(entry.id);
    }
    const unchanged = complete && this.confirmPhrases.size === 0;
    this.dismissConfirm();
    if (!this.viewActive) return;
    if (!unchanged) {
      notify('词条已变化，未删除，请重新确认');
      return;
    }
    if (kind === 'single' && ids.length === 1) this.removeSelected(ids[0], phrase);
    else this.removeBatch(ids, kind === 'all');
  }

  private confirmRemoveSelected(): void {
    const id: string = this.selectedId;
    if (id.length === 0) return;
    this.openConfirmation('single', [id], '删除词条？', '将删除「' + this.detailPhrase() + '」，此操作不可撤销。');
  }

  private async removeSelected(id: string, phrase: string): Promise<void> {
    // A delayed confirmation must never delete a newly selected word.
    if (!this.viewActive || id.length === 0 || id !== this.selectedId || this.busy) return;
    if (!phrase || this.detailPhrase() !== phrase) {
      notify('词条已变化，未删除，请重新确认');
      return;
    }
    const visit = this.vocabVisit;
    this.busy = true;
    this.readGeneration++;
    this.loading = false;
    try {
      await Api.removeVocabulary(id);
      if (!this.viewActive || visit !== this.vocabVisit) return;
      if (this.selectedId === id) {
        this.selectedId = '';
        this.closeSheet();
      }
      await this.applyConfirmedRemoval([id]);
      if (this.viewActive && visit === this.vocabVisit) notify('已删除词条');
    } catch (error) {
      if (!this.viewActive || visit !== this.vocabVisit) return;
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
    if (this.busy || !this.selecting) return;
    const entry = this.entries.find((item: DictionaryEntry) => item.id === id);
    if (!entry || !this.matchesVocab(entry, this.source, this.query.trim().toLowerCase())) return;
    this.selectedIds = this.selectedIds.indexOf(id) >= 0
      ? this.selectedIds.filter((value: string) => value !== id) : this.selectedIds.concat([id]);
  }

  private selectionIndex(): Set<string> {
    const ids = this.selectedIds;
    if (ids !== this.indexedSelection) {
      this.indexedSelection = ids;
      this.selectedSet = new Set<string>(ids);
    }
    return this.selectedSet;
  }

  private allSelected(entries: DictionaryEntry[] = this.filtered()): boolean {
    if (!entries.length || this.selectedIds.length < entries.length) return false;
    const selected = this.selectionIndex();
    return entries.every((entry: DictionaryEntry) => selected.has(entry.id));
  }

  private toggleAll(): void {
    if (this.busy || !this.selecting) return;
    const entries = this.filtered();
    this.selectedIds = this.allSelected(entries) ? [] : entries.map((entry: DictionaryEntry) => entry.id);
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

  private lastBatchError: string = '';

  private async removeBatch(ids: string[], clearing: boolean = false): Promise<void> {
    if (this.busy || ids.length === 0 || !this.viewActive) return;
    if (!clearing && !this.selecting) return;
    const expected = new Set<string>(clearing ? this.entries.map((entry: DictionaryEntry) => entry.id) : this.selectedIds);
    if (ids.length !== expected.size || ids.some((id: string) => !expected.delete(id))) return;
    const visit = this.vocabVisit;
    this.busy = true;
    // A read started before deletion must not republish already-deleted rows.
    this.readGeneration++;
    this.loading = false;
    if (this.lastBatchError && this.error === this.lastBatchError) this.error = '';
    this.lastBatchError = '';
    Store.put<boolean>('vocabBatchBusy', true);
    const removed: string[] = [];
    try {
      for (let index: number = 0; index < ids.length; index++) {
        await Api.removeVocabulary(ids[index]);
        removed.push(ids[index]);
      }
      if (this.viewActive && visit === this.vocabVisit) notify('已删除 ' + removed.length.toString() + ' 个词条');
    } catch (error) {
      if (this.viewActive && visit === this.vocabVisit) {
        this.error = '已删除 ' + removed.length.toString() + ' 项，其余未删除：' + (error as Error).message;
        this.lastBatchError = this.error;
        notify(this.error);
      }
    } finally {
      try {
        // Only animate/remove IDs confirmed by Core; failed selections survive.
        if (this.viewActive && visit === this.vocabVisit) await this.applyConfirmedRemoval(removed);
      } finally {
        this.busy = false;
        Store.put<boolean>('vocabBatchBusy', false);
      }
    }
  }

  private finishRemoval(ids: string[]): void {
    const removed = new Set<string>(ids);
    this.entries = this.entries.filter((entry: DictionaryEntry) => !removed.has(entry.id));
    this.selectedIds = this.selectedIds.filter((id: string) => !removed.has(id));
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
    const visit = this.vocabVisit;
    await new Promise<void>((resolve: () => void) => {
      this.endRemoval = resolve;
      this.getUIContext().animateTo({ duration: Motion.quick, curve: Curve.EaseOut, onFinish: () => {
        if (!this.viewActive || visit !== this.vocabVisit) { resolve(); return; }
        this.getUIContext().animateTo({ duration: Motion.base, curve: Curve.EaseInOut, onFinish: () => {
          if (this.viewActive && visit === this.vocabVisit) this.finishRemoval(ids);
          resolve();
        } }, () => { this.collapsingIds = ids.slice(); });
      } }, () => { this.fadingIds = ids.slice(); });
    });
    this.endRemoval = undefined;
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
        .onClick(() => { this.vocabMoreOpen = true; })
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
    this.vocabRows(this.filtered())
  }

  @Builder
  vocabRows(rows: DictionaryEntry[]) {
    Column() {
      if (this.entries.length === 0) {
        EmptyHint({
          symbol: 'vocab',
          title: this.loading ? '正在读取词典…' : '还没有词条',
          hint: '添加人名、术语或缩写，语音识别会自动优先命中。'
        })
      } else if (rows.length === 0) {
        EmptyHint({ symbol: 'vocab', title: '没有匹配的词条', hint: '试试其他来源或搜索词。' })
      } else {
        Group() {
          Column() {
            ForEach(rows, (entry: DictionaryEntry, index: number) => {
              Column() {
                this.wordRow(entry)
                if (index < rows.length - 1) {
                  Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: 18, right: 18 })
                }
              }
              .width('100%').height(this.collapsingIds.indexOf(entry.id) >= 0 ? 0 : undefined)
              .opacity(this.fadingIds.indexOf(entry.id) >= 0 ? 0 : 1)
              .clip(true).transition(this.rowTransition())
            }, (entry: DictionaryEntry, index: number) => this.entryKey(entry) + (index === rows.length - 1 ? ':last' : ':row'))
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
            Checkbox().select(this.selectionIndex().has(entry.id))
              .shape(CheckBoxShape.CIRCLE).selectedColor(Palette.accent())
              .unselectedColor(Palette.lineStrong()).mark({ strokeColor: Color.Transparent })
              .width(24).height(24).margin(0).focusable(false).accessibilityLevel('no')
            if (this.selectionIndex().has(entry.id)) {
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
    .backgroundColor(this.selecting && this.selectionIndex().has(entry.id) ? Palette.accentSoft() : Color.Transparent)
    // Keep native press feedback full-size; Group clips the outer corners.
    .accessibilityText(entry.phrase + (this.selecting ? '，选择词条' : '，编辑词条'))
    .accessibilitySelected(this.selecting && this.selectionIndex().has(entry.id))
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

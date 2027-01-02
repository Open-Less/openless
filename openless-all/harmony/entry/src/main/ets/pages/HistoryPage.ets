import { Nav } from '../components/Nav';
import { symbolOf } from '../components/Icons';
import { LengthMetrics } from '@kit.ArkUI';
import { MarketSearchBar } from '../components/library/MarketSearchBar';
import { DATE_OPTIONS, HistoryDateFilter } from '../components/history/HistoryDateFilter';
import { HistoryDetail } from '../components/history/HistoryDetail';
import { HistoryNoteComposer } from '../components/history/HistoryNoteComposer';
import { HistoryPreviewCard } from '../components/history/HistoryPreviewCard';
import { common } from '@kit.AbilityKit';
import { AudioPlayback } from '../common/AudioPlayback';
import { DictationInbox } from '../common/DictationInbox';
import { Draft } from '../common/Draft';
import { Store } from '../common/Store';
import { Layout, Motion, Palette, Radius, Size, Space, Type } from '../common/Theme';
import {
  EmptyHint,
  CardPressModifier,
  PressFeedback,
  PrimaryButton,
  ErrorNote,
  Group,
  RowItem,
  SheetTitle,
  Skeleton,
  TextButton,
  notify
} from '../components/Kit';
import { ConfirmDialog } from '../components/ConfirmDialog';
import { Api } from '../data/Api';
import { HistoryEntry, SettingsSnapshot, StylePack, UserPreferences } from '../data/Types';

/** Fixed width of the list column on lg/xl; the detail takes the rest. */
const LIST_WIDTH: number = 360;

/** Type-ahead draft save: short enough to survive a swipe away, long enough to batch. */
const DRAFT_DEBOUNCE_MS: number = 400;

const SHEET_WIDTH_WIDE: number = 420;
const STYLE_SHEET_WIDTH_WIDE: number = 540;
const MENU_MORE: string = 'more';

function pad2(value: number): string {
  return value < 10 ? '0' + value.toString() : value.toString();
}

/** iOS `entry.date?.formatted(date: .abbreviated, time: .shortened)`. */
function formattedDate(iso: string): string {
  if (iso.length === 0) return '时间未知';
  const date: Date = new Date(iso);
  if (Number.isNaN(date.getTime())) return '时间未知';
  return date.getFullYear().toString() + '年' + (date.getMonth() + 1).toString() + '月' +
    date.getDate().toString() + '日 ' + pad2(date.getHours()) + ':' + pad2(date.getMinutes());
}

/** iOS `HistoryFormatting.duration`: 42秒 / 1分05秒 / 1小时02分. */
function durationText(ms: number | null | undefined): string {
  if (ms === undefined || ms === null || !Number.isFinite(ms) || ms < 0) return '';
  const seconds: number = Math.floor(ms / 1000);
  if (seconds >= 3600) {
    return Math.floor(seconds / 3600).toString() + '小时' +
      Math.floor((seconds % 3600) / 60).toString() + '分';
  }
  if (seconds >= 60) return Math.floor(seconds / 60).toString() + '分' + (seconds % 60).toString() + '秒';
  return seconds.toString() + '秒';
}

/** DatePicker value: 2026-11-23. */
function dayLabel(date: Date): string {
  return date.getFullYear().toString() + '-' + pad2(date.getMonth() + 1) + '-' + pad2(date.getDate());
}

interface HistoryListRow {
  key: string;
  entry: HistoryEntry;
  count: number;
  first: boolean;
}

/** Native history workspace: date-grouped cards, pinned search and a readable
 * mobile document detail (right column in wide windows). Core owns persistence;
 * confirmed snapshots drive a separate, non-blocking list transition.
 * `detailId` remains shared with system back; 速记 drafts stay local.
 */
@Component
export struct HistoryPage {
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('phoneLayout') phoneLayout: boolean = true;
  @StorageLink('detailId') @Watch('onDetailChange') detailId: string = '';
  @StorageLink('backendRevision') @Watch('onRevision') revision: number = 0;
  @StorageLink('dictPhase') phase: string = 'idle';
  @StorageLink('dictError') dictError: string = '';

  @State private presentedDetailId: string = '';
  @State private tab: number = 0;
  @State @Watch('presentSnapshot') private entries: HistoryEntry[] = [];
  @State private listSnapshot: HistoryEntry[] = [];
  @State private styles: StylePack[] = [];
  @State private query: string = '';
  @State private searchExpanded: boolean = false;
  @State private historyScrolled: boolean = false;
  private historyScroller: Scroller = new Scroller();
  @State private cornerOpen: boolean = false;
  @State private cornerPress: PressFeedback = new PressFeedback();
  @State private batchPress: PressFeedback = new PressFeedback();
  @State private dateChipPress: PressFeedback = new PressFeedback();
  @State private selecting: boolean = false;
  @State private selectedIds: string[] = [];
  private deleteIds: string[] = [];
  @State private appliedQuery: string = '';
  @State private dateMode: number = 0;
  private get dateFilter(): boolean { return this.dateMode !== 0; }
  @State private startDate: Date = new Date();
  @State private endDate: Date = new Date();
  @State @Watch('onSheetOpen') private menuOpen: boolean = false;
  @State private menuMode: string = MENU_MORE;
  @State @Watch('onSheetOpen') private styleOpen: boolean = false;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  @State private deleteOpen: boolean = false;
  @State private confirmTitle: string = '';
  @State private confirmMessage: string = '';
  private filterLabel(): string {
    if (this.dateMode !== 4) return DATE_OPTIONS[this.dateMode];
    return [this.startDate, this.endDate].map((date: Date) =>
      `${String(date.getMonth() + 1).padStart(2, '0')}/${String(date.getDate()).padStart(2, '0')}`).join(' – ');
  }
  private clearTarget: boolean = false;
  @State private mutationBusy: boolean = false;
  private readGeneration: number = 0;
  private confirmController?: CustomDialogController;

  private openConfirmDialog(): void {
    this.confirmController = new CustomDialogController({
      builder: ConfirmDialog({ title: this.confirmTitle, message: this.confirmMessage,
        onCancel: () => this.dismissConfirm(), onConfirm: () => this.confirmDelete(),
        onGone: () => { this.confirmController = undefined; Nav.releaseOverlay('history-confirm'); } }),
      customStyle: true, alignment: DialogAlignment.Center, autoCancel: true,
      openAnimation: { duration: this.reduceMotion ? 0 : 200, curve: Curve.EaseOut },
      closeAnimation: { duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseIn },
      cancel: () => this.dismissConfirm()
    });
    this.confirmController.open();
  }
  @State private busy: boolean = false;
  @State private error: string = '';
  @State private detailError: string = '';
  @State private loading: boolean = true;
  @State private prefs: UserPreferences = {};
  @State private playing: boolean = false;
  @State private repolished: string = '';
  @State private repolishedStyle: string = '';
  @State private note: string = '';
  @State private noteError: string = '';
  @State private noteBusy: boolean = false;
  private audio: AudioPlayback = new AudioPlayback();
  private draftTimer: number = -1;
  private searchTimer: number = -1;
  private pageActive: boolean = false;
  private dictationSession: string = '';
  private pageGeneration: number = 0;
  private detailGeneration: number = 0;
  private playbackGeneration: number = 0;

  aboutToAppear(): void {
    this.pageActive = true;
    this.pageGeneration++;
    this.presentedDetailId = this.detailId;
    const now: Date = new Date();
    this.endDate = now;
    this.startDate = new Date(now.getFullYear(), now.getMonth(), now.getDate());
    this.reload();
    this.restoreDraft();
  }

  aboutToDisappear(): void {
    this.pageActive = false;
    this.pageGeneration++;
    if (this.dictationSession.length > 0) Api.cancelDictation(this.dictationSession).catch(() => {});
    this.dictationSession = '';
    this.noteBusy = false;
    this.menuOpen = false;
    this.styleOpen = false;
    this.readGeneration++;
    this.dismissConfirm();
    this.invalidateDetailActions();
    this.flushDraft();
    this.cancelSearch();
  }

  /** Another page changed the backend (settings, credentials); pick it up. */
  private onRevision(): void {
    this.reload();
  }

  /** A different record was opened: stale polish output must not follow it. */
  private onDetailChange(): void {
    if (this.presentedDetailId !== this.detailId) {
      this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.base, curve: Curve.Friction }, () => {
        this.presentedDetailId = this.detailId;
      });
    }
    this.invalidateDetailActions();
    this.styleOpen = false;
    this.dismissConfirm();
    this.repolished = '';
    this.repolishedStyle = '';
    this.detailError = '';
  }

  /** Selection changes invalidate UI results, not already-confirmed Core work. */
  private invalidateDetailActions(): void {
    this.detailGeneration++;
    this.playbackGeneration++;
    this.playing = false;
    this.busy = false;
    this.audio.stop();
  }

  private ownsDetail(id: string, generation: number): boolean {
    return this.pageActive && this.detailId === id && this.detailGeneration === generation;
  }

  private async reload(): Promise<void> {
    if (!this.pageActive || this.mutationBusy) return;
    const generation: number = ++this.readGeneration;
    this.loading = true;
    try {
      const entries: HistoryEntry[] = await Api.history();
      if (!this.pageActive || generation !== this.readGeneration) return;
      this.entries = entries.slice().sort((a: HistoryEntry, b: HistoryEntry) => this.entryTime(b) - this.entryTime(a));
      if (this.selecting) {
        const visible = new Set(this.filteredEntries().map((item: HistoryEntry) => item.id));
        this.selectedIds = this.selectedIds.filter((id: string) => visible.has(id));
      }
      this.error = '';
      if (this.detailId.length > 0 && this.activeEntry() === undefined) Store.put<string>('detailId', '');
      const settings: SettingsSnapshot = await Api.settings();
      if (!this.pageActive || generation !== this.readGeneration) return;
      this.prefs = settings.preferences;
    } catch (error) {
      if (this.pageActive && generation === this.readGeneration) this.error = (error as Error).message;
    } finally {
      if (this.pageActive && generation === this.readGeneration) this.loading = false;
    }
    try {
      const styles: StylePack[] = await Api.stylePacks();
      if (this.pageActive && generation === this.readGeneration) this.styles = styles;
    } catch (error) {
      if (this.pageActive && generation === this.readGeneration) this.styles = [];
    }
  }

  private entryTime(entry: HistoryEntry): number {
    const value: number = new Date(entry.createdAt).getTime();
    return Number.isNaN(value) ? 0 : value;
  }

  private dateGroup(entry: HistoryEntry): string {
    const date: Date = new Date(entry.createdAt);
    if (Number.isNaN(date.getTime())) return '时间未知';
    const today: Date = new Date();
    const yesterday: Date = new Date(today.getFullYear(), today.getMonth(), today.getDate() - 1);
    if (dayLabel(date) === dayLabel(today)) return '今天';
    if (dayLabel(date) === dayLabel(yesterday)) return '昨天';
    return '更早';
  }

  // Only the presentation layer animates. Core commits never depend on frame callbacks.
  private presentSnapshot(): void {
    const next = this.entries.slice();
    if (this.reduceMotion || !this.mutationBusy || !this.pageActive) {
      this.listSnapshot = next;
      return;
    }
    try {
      this.getUIContext().animateTo({ duration: Motion.base, curve: Curve.Friction }, () => {
        this.listSnapshot = next;
      });
    } catch {
      // A detached render context cannot invalidate a confirmed operation.
      this.listSnapshot = next;
    }
  }

  private cardExit(): TransitionEffect {
    if (this.reduceMotion) return TransitionEffect.IDENTITY;
    return TransitionEffect.asymmetric(TransitionEffect.IDENTITY,
      TransitionEffect.rotate({ x: 1, y: 0, z: 0, angle: -70, centerY: '0%' })
        .combine(TransitionEffect.translate({ y: -18 })).combine(TransitionEffect.OPACITY)
        .animation({ duration: Motion.base, curve: Curve.Friction }));
  }

  private entryClock(entry: HistoryEntry): string {
    const date: Date = new Date(entry.createdAt);
    return Number.isNaN(date.getTime()) ? '--:--' : pad2(date.getHours()) + ':' + pad2(date.getMinutes());
  }

  /** True while a record replaces the list (compact windows only). */
  private detailOpen(): boolean {
    return !this.isWide() && !this.selecting && this.tab === 0 && this.activeEntry() !== undefined;
  }

  private isWide(): boolean {
    // Portrait tablets present the phone UI, so they stay single-column too.
    return !this.phoneLayout && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  // ── Mobile bottom search: filter immediately; close clears query and focus ──

  private onQuery(value: string): void {
    this.query = value;
    this.cancelSearch();
    this.appliedQuery = value;
  }

  private closeSearch(): void {
    this.onQuery('');
    this.searchExpanded = false;
    this.getUIContext().getFocusController().clearFocus();
  }

  private styleName(entry: HistoryEntry): string {
    const id: string = entry.stylePackId ?? '';
    if (id.length === 0) return '';
    return this.styles.find((style: StylePack) => style.id === id)?.name ?? '已移除的风格';
  }

  private selectEntry(entry: HistoryEntry): void {
    if (this.mutationBusy) return;
    if (this.selecting) {
      this.selectedIds = this.selectedIds.indexOf(entry.id) >= 0 ?
        this.selectedIds.filter((id: string) => id !== entry.id) : this.selectedIds.concat([entry.id]);
      return;
    }
    this.audio.stop();
    this.playing = false;
    Store.put<string>('detailId', entry.id);
  }

  private requestSelectedDelete(): void {
    if (this.selectedIds.length === 0 || this.mutationBusy) return;
    this.requestDelete('', false, this.selectedIds);
  }

  private copySelected(): void {
    const text: string = this.entries.filter((entry: HistoryEntry) => this.selectedIds.indexOf(entry.id) >= 0)
      .map((entry: HistoryEntry) => this.displayText(entry)).join('\n\n');
    this.copy(text, '已复制所选记录');
  }

  private cancelSearch(): void {
    if (this.searchTimer === -1) return;
    clearTimeout(this.searchTimer);
    this.searchTimer = -1;
  }

  // ── Date filter (iOS start-of-day..next-day window) ────────────────────────

  private rangeStart(): number {
    return new Date(this.startDate.getFullYear(), this.startDate.getMonth(),
      this.startDate.getDate()).getTime();
  }

  private rangeEnd(): number {
    // Calendar next-day boundary also handles daylight-saving transitions.
    return new Date(this.endDate.getFullYear(), this.endDate.getMonth(),
      this.endDate.getDate() + 1).getTime();
  }


  // ── Local filtering ────────────────────────────────────────────────────────

  private filteredEntries(entries: HistoryEntry[] = this.entries): HistoryEntry[] {
    const needle: string = this.appliedQuery.trim().toLowerCase();
    const from: number = this.rangeStart();
    const to: number = this.rangeEnd();
    const result: HistoryEntry[] = [];
    const dateFilter: boolean = this.dateFilter;
    for (let index = 0; index < entries.length; index++) {
      const entry: HistoryEntry = entries[index];
      if (dateFilter) {
        const created: number = new Date(entry.createdAt).getTime();
        if (isNaN(created) || created < from || created >= to) continue;
      }
      if (needle.length > 0) {
        const text: string = (entry.finalText + ' ' + (entry.rawTranscript ?? '') + ' ' +
          (entry.asrTranscript ?? '') + ' ' + (entry.appName ?? '') + ' ' + this.styleName(entry) + ' ' +
          this.dateGroup(entry) + ' ' + formattedDate(entry.createdAt)).toLowerCase();
        if (text.indexOf(needle) < 0) continue;
      }
      result.push(entry);
    }
    return result;
  }

  private activeEntry(): HistoryEntry | undefined {
    if (this.presentedDetailId.length === 0) return undefined;
    for (let index = 0; index < this.entries.length; index++) {
      if (this.entries[index].id === this.presentedDetailId) return this.entries[index];
    }
    return undefined;
  }

  // ── Entry formatting, straight from HistoryModels.swift ────────────────────

  private hasError(entry: HistoryEntry): boolean {
    const code: string | null | undefined = entry.errorCode;
    return code !== undefined && code !== null && code.length > 0;
  }

  /** iOS `entry.displayText`. */
  private displayText(entry: HistoryEntry): string {
    if (entry.finalText.length > 0) return entry.finalText;
    return entry.rawTranscript ?? '';
  }

  /** iOS `entry.originalText` = `asrTranscript ?? rawTranscript`. */
  private originalText(entry: HistoryEntry): string {
    const asr: string | null | undefined = entry.asrTranscript;
    if (asr !== undefined && asr !== null && asr.length > 0) return asr;
    return entry.rawTranscript ?? '';
  }

  /** iOS `entry.statusTitle`. */
  private statusTitle(entry: HistoryEntry): string {
    const code: string = entry.errorCode ?? '';
    if (code.length === 0) return '已完成';
    if (code === 'recording') return '未完成录音';
    if (code === 'cancelled') return '已取消';
    if (code === 'transcribeFailed') return '识别未完成';
    if (code === 'emptyTranscript') return '未识别到文字';
    if (code === 'polishFailed') return '未完成润色 · 原文已保留';
    if (code === 'insertFailed') return '文字已保留，输入未完成';
    return '未完成';
  }

  private hasAudio(entry: HistoryEntry): boolean {
    return entry.hasAudioRecording === true;
  }

  private canPolish(): boolean {
    const provider: string = this.prefs.activeLlmProvider ?? '';
    return provider.length > 0;
  }

  // ── Detail props (the component itself stays presentational) ────────────────

  private detailStatus(): string {
    const entry = this.activeEntry();
    return entry === undefined ? '' : this.statusTitle(entry);
  }

  private detailDate(): string {
    const entry = this.activeEntry();
    return entry === undefined ? '' : formattedDate(entry.createdAt);
  }

  private detailDuration(): string {
    const entry = this.activeEntry();
    return entry === undefined ? '' : durationText(entry.durationMs);
  }

  private detailFinal(): string {
    const entry = this.activeEntry();
    return entry === undefined ? '' : entry.finalText;
  }

  private detailOriginal(): string {
    const entry = this.activeEntry();
    return entry === undefined ? '' : this.originalText(entry);
  }

  private detailHasAudio(): boolean {
    const entry = this.activeEntry();
    return entry === undefined ? false : this.hasAudio(entry);
  }

  private detailShowRepolish(): boolean {
    const entry = this.activeEntry();
    if (entry === undefined) return false;
    return (entry.rawTranscript ?? '').length > 0;
  }

  // ── Actions ────────────────────────────────────────────────────────────────

  private async copy(text: string, done: string): Promise<void> {
    if (text.length === 0) return;
    try {
      await Api.copyText(text);
      notify(done);
    } catch (error) {
      this.detailError = (error as Error).message;
      notify('复制失败：' + this.detailError);
    }
  }

  private copyFinal(): void {
    const entry = this.activeEntry();
    if (entry === undefined) return;
    this.copy(entry.finalText.length > 0 ? entry.finalText : this.originalText(entry), '已复制文本');
  }

  private copyOriginal(): void {
    const entry = this.activeEntry();
    if (entry === undefined) return;
    this.copy(this.originalText(entry), '已复制识别原文');
  }

  private copyRepolished(): void {
    this.copy(this.repolished, '已复制润色结果');
  }

  private async refresh(): Promise<void> {
    this.menuOpen = false;
    await this.reload();
  }

  private onSheetOpen(): void {
    if (this.menuOpen) Nav.acquireOverlay('history-menu');
    if (this.styleOpen) Nav.acquireOverlay('history-style');
  }

  private onOverlayBack(): void {
    if (this.deleteOpen) this.dismissConfirm();
    else if (this.styleOpen) this.styleOpen = false;
    else if (this.menuOpen) this.menuOpen = false;
  }

  private dismissConfirm(): void {
    this.confirmController?.close();
    this.deleteOpen = false;
    this.clearTarget = false;
    this.deleteIds = [];
  }

  private requestDelete(id: string, clear: boolean = false, selection?: string[]): void {
    if (this.busy || this.mutationBusy || !this.pageActive || Nav.ownsOverlay('history-confirm')) return;
    const ids = clear ? [] : (selection ?? [id]).filter((target: string) =>
      this.entries.some((entry: HistoryEntry) => entry.id === target));
    if (clear ? this.entries.length === 0 : ids.length === 0) return;
    this.deleteIds = ids;
    this.clearTarget = clear;
    this.confirmTitle = clear ? '清空识别历史？' : selection ? '删除所选 ' + ids.length.toString() + ' 条记录？' : '删除这条记录？';
    this.confirmMessage = clear ? '识别记录及其录音将被删除。速记、词典和活动统计会保留。此操作不可撤销。' :
      (selection ? '所选记录' : '这条记录') + '及其录音将从本机删除。此操作不可撤销。';
    this.deleteOpen = true;
    Nav.acquireOverlay('history-confirm');
    this.openConfirmDialog();
  }

  private async confirmDelete(): Promise<void> {
    if (!this.deleteOpen || this.busy || this.mutationBusy || !this.pageActive) return;
    // Snapshot the confirmed target before closing the modal or awaiting Core.
    const generation = this.pageGeneration;
    const clear: boolean = this.clearTarget;
    const ids: string[] = this.deleteIds.slice();
    if (ids.some((target: string) => !this.entries.some((entry: HistoryEntry) => entry.id === target))) {
      this.dismissConfirm();
      return;
    }
    this.mutationBusy = true;
    this.busy = true;
    this.readGeneration++;
    this.loading = false;
    this.dismissConfirm();
    const confirmedIds: string[] = [];
    let cleanupFailed = false;
    let snapshot: HistoryEntry[] | undefined = undefined;
    let reconcile = false;
    this.playbackGeneration++;
    try {
      await this.audio.stop();
      this.playing = false;
      if (clear) {
        const result = await Api.clearHistory();
        cleanupFailed = result.cleanupFailed;
        if (result.remaining) {
          snapshot = result.remaining.slice().sort((a: HistoryEntry, b: HistoryEntry) => this.entryTime(b) - this.entryTime(a));
          const retained = new Set(snapshot.map((row: HistoryEntry) => row.id));
          confirmedIds.push(...this.entries.filter((entry: HistoryEntry) => !retained.has(entry.id))
            .map((entry: HistoryEntry) => entry.id));
        } else reconcile = true;
      } else {
        for (const target of ids) {
          const result = await Api.deleteHistoryEntry(target);
          cleanupFailed = cleanupFailed || result.cleanupFailed;
          confirmedIds.push(target);
        }
      }
      if (!this.pageActive || generation !== this.pageGeneration) return;
      this.error = '';
      this.selectedIds = [];
      this.selecting = false;
      if (!cleanupFailed) notify(clear ? '已清空识别历史' : '已删除');
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration) {
        this.error = (error as Error).message;
        if (clear || ids.indexOf(this.detailId) >= 0) this.detailError = this.error;
      }
    } finally {
      // Even a partially failed batch removes only Core-confirmed IDs, in one exit.
      const current = this.pageActive && generation === this.pageGeneration;
      if (current && (confirmedIds.length > 0 || snapshot !== undefined)) {
        if (confirmedIds.indexOf(this.detailId) >= 0) Store.put<string>('detailId', '');
        if (snapshot !== undefined) this.entries = snapshot;
        else this.applyConfirmedRemoval(confirmedIds);
        this.selectedIds = this.selectedIds.filter((target: string) => confirmedIds.indexOf(target) < 0);
      }
      this.mutationBusy = false;
      this.busy = false;
      if (this.pageActive) {
        if (reconcile || !current) await this.reload();
        if (current && cleanupFailed) notify('记录已删除，但部分录音文件未能清理');
      }
    }
  }

  private finishRemoval(ids: string[]): void {
    const removed = new Set(ids);
    this.entries = this.entries.filter((entry: HistoryEntry) => !removed.has(entry.id));
  }

  private applyConfirmedRemoval(ids: string[]): void {
    // List transition is presentation only; never await an animation callback to commit.
    this.finishRemoval(ids);
  }

  private async togglePlayback(entry: HistoryEntry): Promise<void> {
    if (!this.pageActive || this.mutationBusy || this.detailId !== entry.id) return;
    const detailGeneration: number = this.detailGeneration;
    const playbackGeneration: number = ++this.playbackGeneration;
    if (this.playing) {
      await this.audio.stop();
      if (playbackGeneration === this.playbackGeneration) this.playing = false;
      return;
    }
    this.detailError = '';
    try {
      const payload = await Api.readRecording(entry.id);
      if (!this.ownsDetail(entry.id, detailGeneration) ||
        playbackGeneration !== this.playbackGeneration) return;
      await this.audio.play(payload.path, payload.size, (playing: boolean) => {
        if (this.ownsDetail(entry.id, detailGeneration) &&
          playbackGeneration === this.playbackGeneration) this.playing = playing;
      });
    } catch (error) {
      if (!this.ownsDetail(entry.id, detailGeneration) ||
        playbackGeneration !== this.playbackGeneration) return;
      this.playing = false;
      this.detailError = (error as Error).message;
    }
  }

  private async repolish(entry: HistoryEntry, style: StylePack): Promise<void> {
    if (this.busy || this.mutationBusy || !this.pageActive || this.detailId !== entry.id) return;
    const generation: number = this.detailGeneration;
    this.styleOpen = false;
    this.busy = true;
    this.detailError = '';
    this.repolished = '';
    this.repolishedStyle = style.name;
    try {
      const raw: string = entry.rawTranscript ?? '';
      const source: string = raw.length > 0 ? raw : entry.finalText;
      const result: string = await Api.repolish(source, style.id);
      if (!this.ownsDetail(entry.id, generation)) return;
      this.repolished = result;
      notify('已重新润色');
    } catch (error) {
      if (this.ownsDetail(entry.id, generation)) this.detailError = (error as Error).message;
    } finally {
      if (this.ownsDetail(entry.id, generation)) this.busy = false;
    }
  }

  private async retranscribe(entry: HistoryEntry): Promise<void> {
    if (this.busy || this.mutationBusy || !this.pageActive || this.detailId !== entry.id) return;
    const generation: number = this.detailGeneration;
    this.busy = true;
    this.detailError = '';
    try {
      await Api.retranscribe(entry.id);
      if (!this.ownsDetail(entry.id, generation)) return;
      await this.reload();
      if (this.ownsDetail(entry.id, generation)) notify('已重新转写');
    } catch (error) {
      if (this.ownsDetail(entry.id, generation)) this.detailError = (error as Error).message;
    } finally {
      if (this.ownsDetail(entry.id, generation)) this.busy = false;
    }
  }

  private openStyleMenu(): void {
    if (this.busy || this.mutationBusy || !this.canPolish()) return;
    this.styleOpen = true;
  }

  private applyStyle(style: StylePack): void {
    const entry = this.activeEntry();
    if (entry === undefined) return;
    this.repolish(entry, style);
  }

  // ── 速记 (quick note) ──────────────────────────────────────────────────────

  private async dictate(): Promise<void> {
    if (this.noteBusy || !this.pageActive) return;
    const generation = this.pageGeneration;
    this.noteBusy = true;
    this.noteError = '';
    try {
      if (this.phase === 'idle' || this.dictError.length > 0) {
        const session = DictationInbox.session('history');
        this.dictationSession = session;
        const context = this.draftContext();
        if (context === undefined) throw new Error('应用上下文未就绪');
        const starting = Api.startDictation(session);
        this.receiveDictation(session, generation, context);
        await starting;
      } else {
        await Api.stopDictation(this.dictationSession);
      }
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration) this.noteError = (error as Error).message;
    } finally {
      if (this.pageActive && generation === this.pageGeneration) this.noteBusy = false;
    }
  }

  private async receiveDictation(session: string, generation: number, context: common.UIAbilityContext): Promise<void> {
    try {
      const voice = await Api.takeDictationCompletion(session);
      const text: string = voice.polishedText || voice.rawText;
      if (text.length === 0) return;
      await DictationInbox.append(context, 'history', text);
      if (this.pageActive && generation === this.pageGeneration && session === this.dictationSession) {
        await this.acceptDictation(generation);
      }
    } catch (error) {
      if (this.pageActive && generation === this.pageGeneration && session === this.dictationSession) this.noteError = (error as Error).message;
    }
  }

  private async acceptDictation(generation: number): Promise<void> {
    const context = this.draftContext();
    if (context === undefined) return;
    await DictationInbox.accept(context, 'history', (text: string): boolean => {
      if (!this.pageActive || generation !== this.pageGeneration) return false;
      this.note = this.note.length > 0 ? this.note + '\n' + text : text;
      this.scheduleDraftSave();
      notify('已追加一段');
      return true;
    });
  }

  private onNoteInput(value: string): void {
    this.note = value;
    this.scheduleDraftSave();
  }

  private copyNote(): void {
    if (this.note.length === 0) return;
    this.copy(this.note, '已复制全部内容');
  }

  private clearNote(): void {
    if (this.note.length === 0) return;
    this.note = '';
    this.cancelDraftSave();
    const context: common.UIAbilityContext | undefined = this.draftContext();
    if (context !== undefined) Draft.clear(context);
    notify('已清空草稿');
  }

  private noteHint(): string {
    if (this.phase === 'recording') return '正在录音，点一下结束并追加';
    if (this.phase === 'starting') return '正在准备麦克风…';
    if (this.phase === 'processing') return '正在转写，稍后追加到末尾';
    return '语音会追加到末尾 · 草稿自动保存';
  }

  /** The note only owns its own error; a leftover dictError is shown when idle. */
  private noteStatusText(): string {
    if (this.noteError.length > 0) return this.noteError;
    if (this.phase === 'idle') return this.dictError;
    return '';
  }

  private canDictate(): boolean {
    return !this.noteBusy && this.phase !== 'processing';
  }

  private draftContext(): common.UIAbilityContext | undefined {
    try {
      const context = this.getUIContext().getHostContext();
      if (context === undefined) return undefined;
      return context as common.UIAbilityContext;
    } catch (error) {
      return undefined;
    }
  }

  private async restoreDraft(): Promise<void> {
    const context: common.UIAbilityContext | undefined = this.draftContext();
    if (context === undefined) return;
    const generation = this.pageGeneration;
    try {
      const stored: string = await Draft.load(context);
      if (!this.pageActive || generation !== this.pageGeneration) return;
      // A keystroke that beat the disk wins: never overwrite a fresh edit.
      if (stored.length > 0 && this.note.length === 0) this.note = stored;
      await this.acceptDictation(generation);
    } catch (error) {
      console.warn('[OpenLess History] draft restore failed');
    }
  }

  private scheduleDraftSave(): void {
    this.cancelDraftSave();
    this.draftTimer = setTimeout(() => {
      this.draftTimer = -1;
      this.persistDraft();
    }, DRAFT_DEBOUNCE_MS);
  }

  private cancelDraftSave(): void {
    if (this.draftTimer === -1) return;
    clearTimeout(this.draftTimer);
    this.draftTimer = -1;
  }

  /** Leaving or switching tabs writes a pending keystroke immediately. */
  private flushDraft(): void {
    if (this.draftTimer === -1) return;
    this.cancelDraftSave();
    this.persistDraft();
  }

  private persistDraft(): void {
    const context: common.UIAbilityContext | undefined = this.draftContext();
    if (context === undefined) return;
    if (this.note.length === 0) {
      Draft.clear(context);
      return;
    }
    Draft.save(context, this.note);
  }

  // ── Build ──────────────────────────────────────────────────────────────────

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      // Keep the list and its scroll/search state mounted when opening a record.
      Column({ space: Space.sm }) {
        this.historyHeader()
        if (this.tab === 0) {
          this.recordsPane()
        } else {
          this.quickNotePane()
        }
      }.width('100%').height('100%').visibility(this.detailOpen() ? Visibility.Hidden : Visibility.Visible)
        .enabled(!this.detailOpen()).hitTestBehavior(this.detailOpen() ? HitTestMode.None : HitTestMode.Default)
      if (this.detailOpen()) {
        Column() {
          this.detailComponent()
        }.width('100%').height('100%')
          .transition(TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : Motion.quick }))
      }
      Stack() {
        this.sheetHost()
      }.width(0).height(0).position({ x: 0, y: 0 })
    }.width('100%').height('100%').padding({ left: 14, right: 14 })
  }

  @Styles
  historyGlass() {
    .backgroundColor($r('app.color.subpage_glass')).backdropBlur(18)
    .borderRadius(24).borderWidth(0.75).borderColor(Palette.glassEdge())
    .shadow({ radius: 10, offsetY: 3, color: $r('app.color.c_dock_shadow') })
  }

  @Builder
  historyHeader() {
    Row({ space: 10 }) {
      if (this.selecting) {
        Blank().width(98)
        Text('选择记录')
          .fontSize(17).fontWeight(FontWeight.Bold).textAlign(TextAlign.Center)
          .fontColor($r('app.color.subpage_ink')).layoutWeight(1)
      } else {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.translation_back')).width(20).height(20).fillColor(Palette.text1())
        }.width(44).height(44).historyGlass()
          .stateEffect(false).attributeModifier(new CardPressModifier(1, false, 0.92, 0.90))
          .onClick(() => { if (this.tab === 1) { this.flushDraft(); this.tab = 0; } else Nav.back(); })
          .accessibilityText('返回')
        Text(this.tab === 1 ? '速记' : '历史').fontSize(17).fontWeight(600).textAlign(TextAlign.Center).layoutWeight(1)
          .fontColor($r('app.color.subpage_ink')).opacity(this.historyScrolled || this.tab === 1 ? 1 : 0)
          .translate({ y: this.historyScrolled ? 0 : 4 })
          .animation({ duration: this.reduceMotion ? 0 : 210, curve: Curve.EaseOut })
          .accessibilityLevel(this.historyScrolled || this.tab === 1 ? 'yes' : 'no')
      }
      if (this.tab === 1) {
        Blank().width(44)
      } else if (this.selecting) {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_check')).width(19).height(19)
            .fillColor(this.allSelected() ? Palette.accent() : Palette.text1())
        }.width(44).height(44).historyGlass().backgroundColor(this.allSelected() ? $r('app.color.subpage_soft') : $r('app.color.subpage_glass'))
          .attributeModifier(new CardPressModifier(1, false, 0.92, 0.90))
          .borderColor(this.allSelected() ? $r('app.color.subpage_edge') : Palette.glassEdge())
          .stateEffect(false).enabled(!this.mutationBusy && this.filteredEntries().length > 0)
          .accessibilityText(this.allSelected() ? '取消全选' : '全选')
          .onClick(() => { this.selectedIds = this.allSelected() ? [] : this.filteredEntries().map((entry: HistoryEntry) => entry.id); })
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(18).height(18).fillColor(Palette.text1())
        }.width(44).height(44).historyGlass().accessibilityText('退出选择').stateEffect(false)
          .attributeModifier(new CardPressModifier(1, false, 0.92, 0.90))
          .onClick(() => { this.selecting = false; this.selectedIds = []; })
      } else {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.history_more')).width(19).height(19).fillColor($r('app.color.subpage_ink'))
        }.width(44).height(44).historyGlass().stateEffect(false)
          // glass-nav-btn parity with Kit.IconButton: hover lifts, press pops up.
          .backgroundColor(this.cornerPress.glassFill())
          .scale({ x: this.cornerPress.glassScale(), y: this.cornerPress.glassScale() })
          .onTouch((event: TouchEvent) => this.cornerPress.touch(this.getUIContext(), event, '', 1.06))
          .onHover((inside: boolean) => this.cornerPress.hover(this.getUIContext(), inside))
          .animation({ duration: this.reduceMotion ? 0 : 140, curve: Curve.EaseOut })
          .accessibilityText('更多操作').onClick(() => {
            this.getUIContext().getFocusController().clearFocus();
            this.cornerOpen = !this.cornerOpen;
          })
          .bindPopup(this.cornerOpen, { builder: this.cornerMenu, placement: Placement.BottomRight,
            width: this.dateFilter ? 248 : 212, radius: 24, popupColor: $r('app.color.subpage_glass'), backgroundBlurStyle: BlurStyle.COMPONENT_THICK, enableArrow: false, autoCancel: true,
            onStateChange: (event) => { this.cornerOpen = event.isVisible; } })
      }
    }.height(52).width('100%')
  }

  @Builder
  cornerMenu() {
    Column() {
      this.cornerAction('选择记录', 'checkmark_square', false, () => {
        this.cornerOpen = false; this.beginSelection();
      })
      this.cornerAction('按日期筛选', 'calendar', false, () => {
        this.cornerOpen = false; this.menuMode = 'date'; this.menuOpen = true;
      })
      this.cornerAction('速记', 'quicknote', false, () => { this.cornerOpen = false; this.tab = 1; })
      Divider().color(Palette.line()).margin({ top: 4, bottom: 4 })
      this.cornerAction('清空历史', 'trash', true, () => {
        this.cornerOpen = false; this.requestDelete('', true);
      })
    }.width('100%').padding(8)
  }

  @Builder
  cornerAction(label: string, icon: string, danger: boolean, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 10 }) {
        Text(label).fontSize(16).fontWeight(500).fontColor(danger ? Palette.danger() : Palette.text1()).layoutWeight(1)
        if (icon === 'calendar' && this.dateFilter) {
          Text(this.filterLabel()).fontSize(12).fontWeight(600).fontColor(Palette.accent())
        }
        if (icon === 'quicknote') {
          SymbolGlyph(symbolOf(icon)).fontSize(17).fontColor([Palette.text1()])
        } else {
          Image(danger ? $r('app.media.history_delete') : icon === 'calendar' ?
            $r('app.media.history_calendar') : $r('app.media.history_select'))
            .width(17).height(17).fillColor(danger ? Palette.danger() : Palette.text1())
        }
      }.width('100%')
    }.width('100%').height(44).borderRadius(20).padding({ left: 14, right: 14 })
      // Popover rows answer press like the wireframe menu (scale 0.97).
      .attributeModifier(new CardPressModifier(1, false, 0.97, 0.97))
      .hoverEffect(HoverEffect.Highlight)
      .backgroundColor(Color.Transparent).enabled(!this.mutationBusy)
      .onClick(() => action())
  }

  private beginSelection(id: string = ''): void {
    if (this.selecting || this.mutationBusy) return;
    this.getUIContext().getFocusController().clearFocus();
    this.searchExpanded = false;
    this.selectedIds = id ? [id] : [];
    this.selecting = true;
  }

  private allSelected(): boolean {
    return this.selectedIds.length > 0 && this.selectedIds.length === this.filteredEntries().length;
  }

  @Builder
  historyTitle() {
    Text(this.selecting ? '选择记录' : '历史').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold).width('100%').fontColor($r('app.color.subpage_ink'))
  }

  @Builder
  recordsPane() {
    if (this.isWide()) {
      this.errorNote()
      Row({ space: Space.md }) {
        Column() {
          this.listPane()
        }
        .width(LIST_WIDTH)
        .height('100%')

        Column() {
          this.detailSlot()
        }
        .layoutWeight(1)
        .height('100%')
      }
      .width('100%')
      .layoutWeight(1)
      .alignItems(VerticalAlign.Top)
      this.historyToolbar()
    } else {
      this.errorNote()
      Stack({ alignContent: Alignment.Bottom }) {
        Column() {
          this.listPane()
        }.width('100%').height('100%').padding({ left: 2, right: 2,
          bottom: this.filteredEntries().length === 0 ? 92 : 0 }).clip(true)
        this.historyToolbar()
      }.width('100%').layoutWeight(1)
    }
  }

  @Builder
  historyToolbar() {
    Stack() {
      if (this.selecting) this.batchActions()
      else this.historySearch()
    }.width('100%').height(64).margin({ bottom: Math.max(0, (this.selecting ? 16 : 14) - this.navBarBottomVp) })
  }

  @Builder
  batchActions() {
    Row({ space: 10 }) {
      this.batchButton(false)
      Text(this.selectedIds.length > 0 ? `已选 ${this.selectedIds.length} 条` : '选择记录')
        .layoutWeight(1).height(48).historyGlass().textAlign(TextAlign.Center)
        .fontSize(15).fontWeight(600).fontColor(Palette.text1())
      this.batchButton(true)
    }.width('100%').height(52)
  }

  @Builder
  batchButton(danger: boolean) {
    Button({ type: ButtonType.Circle }) {
      Image(danger ? $r('app.media.history_delete') : $r('app.media.history_copy'))
        .width(danger ? 19 : 18).height(danger ? 19 : 18).fillColor(danger ? Palette.danger() : Palette.text1())
    }.width(48).height(48).historyGlass()
      // Batch delete/copy: wireframe circle 0.92 press; disabled keeps 0.36 dim.
      .backgroundColor(this.batchPress.glassFill())
      .scale({ x: this.batchPress.glassScale(), y: this.batchPress.glassScale() })
      .onTouch((event: TouchEvent) => this.batchPress.touch(this.getUIContext(), event, '', 0.92))
      .onHover((inside: boolean) => this.batchPress.hover(this.getUIContext(), inside))
      .animation({ duration: this.reduceMotion ? 0 : 120, curve: Curve.EaseOut })
      .opacity(this.selectedIds.length > 0 && !this.mutationBusy ? 1 : 0.36)
      .stateEffect(false)
      .enabled(this.selectedIds.length > 0 && !this.mutationBusy)
      .accessibilityText(danger ? '删除所选记录' : '复制所选记录')
      .onClick(() => { if (danger) this.requestSelectedDelete(); else this.copySelected(); })
  }

  @Builder
  historySearch() {
    MarketSearchBar({ placeholder: '搜索历史记录…', value: $query, expanded: this.searchExpanded,
      inputId: 'history-search-input', closeId: 'history-search-close',
      onExpand: () => { this.searchExpanded = true; },
      onInput: (value: string) => this.onQuery(value), onClose: () => this.closeSearch() })
  }

  @Builder
  filterArea() {
    Row() {
      Row({ space: 8 }) {
        Image($r('app.media.history_calendar')).width(14).height(14).fillColor(Palette.accent())
        Text(this.filterLabel()).fontSize(13).fontWeight(600).fontColor(Palette.accent())
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(11).height(11).fillColor(Palette.accent())
        }.width(20).height(20).padding(0).backgroundColor('#240B3CE8')
          // Wireframe `.date-chip-clear:active` scale(0.90).
          .scale({ x: this.dateChipPress.scale, y: this.dateChipPress.scale })
          .onTouch((event: TouchEvent) => this.dateChipPress.touch(this.getUIContext(), event, '', 0.90))
          .responseRegion({ x: -6, y: -6, width: 32, height: 32 })
          .accessibilityText('清除日期筛选：' + this.filterLabel()).onClick(() => { this.dateMode = 0; })
      }.height(32).borderRadius(16).padding({ left: 12, right: 8 })
        .backgroundColor(this.dateChipPress.hovered ? $r('app.color.subpage_edge') : $r('app.color.subpage_soft'))
        .onHover((inside: boolean) => this.dateChipPress.hover(this.getUIContext(), inside))
        .animation({ duration: this.reduceMotion ? 0 : 120, curve: Curve.EaseOut })
        .borderWidth(0.75).borderColor($r('app.color.subpage_edge'))
    }.width('100%')
  }

  @Builder
  errorNote() {
    if (this.error.length > 0) {
      ErrorNote({
        message: this.error,
        onRetry: () => {
          this.reload();
        }
      })
    }
  }

  @Builder
  listPane() {
    if (this.filteredEntries(this.listSnapshot).length === 0) {
      this.historyTitle()
      if (this.dateFilter) this.filterArea()
    }
    if (this.loading && this.listSnapshot.length === 0) {
      Skeleton({ rows: 4 })
    } else if (this.listSnapshot.length === 0) {
      Scroll() {
        Column() {
          EmptyHint({
            symbol: 'history',
            // HM-R2: enlarged history emblem, strictly centred.
            iconSize: 40,
            iconTile: 88,
            title: '暂无历史记录',
            hint: '切换至 OpenLess 键盘说话，转写结果会自动保存在这里。'
          })
          PrimaryButton({ label: '前往添加键盘', onTap: () => Nav.go('settings-installation') })
        }.width('100%').padding({ left: 24, right: 24, bottom: 48 })
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    } else if (this.filteredEntries(this.listSnapshot).length === 0) {
      Column() {
        EmptyHint({ symbol: 'search', title: this.appliedQuery.trim() ? '未找到「' + this.appliedQuery.trim() + '」相关记录' : '「' + this.filterLabel() + '」暂无记录',
          hint: '检查关键词拼写，或放宽日期范围查看全部历史。' })
        TextButton({ label: this.appliedQuery.trim() ? '清空搜索' : '清除筛选', onTap: () => {
          if (this.appliedQuery.trim()) {
            this.cancelSearch();
            this.query = '';
            this.appliedQuery = '';
          } else {
            this.dateMode = 0;
          }
        } })
        if (this.appliedQuery.trim() && this.dateFilter) {
          TextButton({ label: '查看全部', onTap: () => { this.closeSearch(); this.dateMode = 0; } })
        }
      }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
    } else {
      this.recordList(this.filteredEntries(this.listSnapshot))
    }
  }

  // Headers have their own identity: a changed count must not recreate a surviving card.
  private historyRows(entries: HistoryEntry[]): HistoryListRow[] {
    const rows: HistoryListRow[] = [];
    let start = 0;
    while (start < entries.length) {
      const label = this.dateGroup(entries[start]);
      let end = start + 1;
      while (end < entries.length && this.dateGroup(entries[end]) === label) end++;
      if (!this.selecting) {
        rows.push({ key: 'group:' + label + ':' + (end - start).toString() + ':' + entries[start].id,
          entry: entries[start], count: end - start, first: start === 0 });
      }
      for (let i = start; i < end; i++) {
        rows.push({ key: 'card:' + entries[i].id, entry: entries[i], count: 0, first: false });
      }
      start = end;
    }
    return rows;
  }

  @Builder
  recordCard(entry: HistoryEntry) {
    HistoryPreviewCard({
      timestamp: this.entryClock(entry),
      appName: entry.appName ?? '',
      styleName: this.styleName(entry),
      selecting: this.selecting,
      usable: !this.mutationBusy,
      onCopy: () => this.copy(this.displayText(entry), '已复制文本'),
      onDelete: () => this.requestDelete(entry.id),
      onLongPress: () => this.beginSelection(entry.id),
      hasAudio: this.hasAudio(entry),
      duration: durationText(entry.durationMs) || '时长未知',
      text: this.displayText(entry),
      status: this.statusTitle(entry),
      failed: this.hasError(entry),
      selected: this.selecting ? this.selectedIds.indexOf(entry.id) >= 0 : this.detailId === entry.id,
      onSelect: () => this.selectEntry(entry)
    })
  }

  @Builder
  recordList(entries: HistoryEntry[]) {
      List({ space: 10, scroller: this.historyScroller }) {
        ListItem() { this.historyTitle() }.padding({ bottom: 4 })
        if (this.dateFilter) {
          ListItem() { this.filterArea() }.padding({ bottom: 4 })
        }
        ForEach(this.historyRows(entries), (row: HistoryListRow) => {
          if (row.count > 0) {
            ListItem() {
              Row() {
                Text(this.dateGroup(row.entry)).fontSize(13).fontWeight(600)
                  .fontColor($r('app.color.subpage_secondary')).layoutWeight(1)
                Text(row.count.toString() + ' 条').fontSize(11)
                  .fontColor($r('app.color.subpage_secondary')).fontFeature('"tnum" 1')
              }.width('100%').padding({ top: row.first ? 2 : 6, left: 6, right: 6, bottom: 2 })
            }
          } else {
            ListItem() { this.recordCard(row.entry) }
              .renderGroup(true)
              .transition(this.cardExit())
          }
        }, (row: HistoryListRow) => row.key)
      }
      .width('100%')
      .layoutWeight(1)
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.Spring)
      .contentEndOffset(this.isWide() ? 0 : 92)
      .cachedCount(6)
      .onDidScroll(() => { this.historyScrolled = this.historyScroller.currentOffset().yOffset > 20; })
      .onDisAppear(() => { this.historyScrolled = false; })
  }

  /** Wide right column: the open record, or a hint until one is picked. */
  @Builder
  detailSlot() {
    if (this.activeEntry() === undefined) {
      Column() {
        EmptyHint({
          symbol: 'history',
          // HM-R2: enlarged history emblem, strictly centred.
          iconSize: 40,
          iconTile: 88,
          title: '选一条记录',
          hint: '左侧列表里点开任意一条'
        })
      }
      .width('100%')
      .layoutWeight(1)
      .justifyContent(FlexAlign.Center)
    } else {
      this.detailComponent()
    }
  }

  /** One detail component for both presentations (narrow replacement / wide column). */
  @Builder
  detailComponent() {
    HistoryDetail({
      recordId: this.presentedDetailId,
      showHeading: this.isWide(),
      appName: this.activeEntry()?.appName ?? '',
      failed: this.activeEntry() !== undefined && this.hasError(this.activeEntry()!),
      correctedText: this.activeEntry()?.rawTranscript ?? '',
      onCopyCorrected: () => this.copy(this.activeEntry()?.rawTranscript ?? '', '已复制纠错文本'),
      status: this.detailStatus(),
      date: this.detailDate(),
      duration: this.detailDuration(),
      finalText: this.detailFinal(),
      originalText: this.detailOriginal(),
      hasAudio: this.detailHasAudio(),
      playing: this.playing,
      busy: this.busy || this.mutationBusy,
      canPolish: this.canPolish(),
      showRepolish: this.detailShowRepolish(),
      styleLabel: this.repolishedStyle,
      repolished: this.repolished,
      failure: this.detailError,
      onPlay: () => {
        const entry = this.activeEntry();
        if (entry !== undefined) this.togglePlayback(entry);
      },
      onCopyFinal: () => {
        this.copyFinal();
      },
      onCopyOriginal: () => {
        this.copyOriginal();
      },
      onCopyRepolished: () => {
        this.copyRepolished();
      },
      onRetranscribe: () => {
        const entry = this.activeEntry();
        if (entry !== undefined) this.retranscribe(entry);
      },
      onPickStyle: () => {
        this.openStyleMenu();
      },
      onDelete: () => {
        const entry = this.activeEntry();
        if (entry !== undefined) this.requestDelete(entry.id);
      }
    })
  }

  @Builder
  quickNotePane() {
    Scroll() {
      Column({ space: Space.md }) {
        HistoryNoteComposer({
          text: this.note,
          hint: this.noteHint(),
          phase: this.phase,
          statusText: this.noteStatusText(),
          canDictate: this.canDictate(),
          onInput: (value: string) => {
            this.onNoteInput(value);
          },
          onDictate: () => {
            this.dictate();
          },
          onCopy: () => {
            this.copyNote();
          },
          onClear: () => {
            this.clearNote();
          }
        })
      }
      .width('100%')
      .alignItems(HorizontalAlign.Start)
      .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
    }
    .width('100%')
    .layoutWeight(1)
    .align(Alignment.Top)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.Spring)
  }

  // ── Modal layer: one anchor per concern, never two sheets stacked ───────────

  @Builder
  sheetHost() {
    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.menuOpen, this.menuSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? SHEET_WIDTH_WIDE : '100%',
        height: this.menuMode === 'date' || this.isWide() ? SheetSize.FIT_CONTENT : SheetSize.MEDIUM,
        dragBar: true,
        radius: LengthMetrics.vp(Radius.sheet),
        showClose: this.menuMode !== 'date',
        onDisappear: () => {
          this.menuOpen = false;
          this.menuMode = MENU_MORE;
          Nav.releaseOverlay('history-menu');
        }
      })

    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.styleOpen, this.styleSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? STYLE_SHEET_WIDTH_WIDE : '100%',
        height: this.isWide() ? SheetSize.LARGE : SheetSize.MEDIUM,
        dragBar: true,
        radius: LengthMetrics.vp(Radius.sheet),
        showClose: true,
        onDisappear: () => {
          this.styleOpen = false;
          Nav.releaseOverlay('history-style');
        }
      })

  }

  @Builder
  menuSheet() {
    Column({ space: Space.md }) {
      if (this.menuMode === 'date') {
        HistoryDateFilter({
          entries: this.entries, initialMode: this.dateMode, initialStart: this.startDate, initialEnd: this.endDate,
          onClose: () => { this.menuOpen = false; },
          onApply: (mode: number, start: Date, end: Date) => {
            this.startDate = start;
            this.endDate = end;
            this.dateMode = mode;
            this.menuOpen = false;
            this.historyScroller.scrollEdge(Edge.Top);
          }
        })
      } else {
      if (this.menuMode === MENU_MORE) {
        RowItem({
          symbol: 'edit',
          title: '速记',
          subtitle: '草稿只留在本机，不进云同步',
          showChevron: true,
          showDivider: false,
          onTap: () => {
            this.menuOpen = false;
            this.tab = 1;
          }
        })
      }
      Column({ space: Space.md }) {
        SheetTitle({ title: '历史管理' })
        Group() {
          Column() {
            RowItem({
              symbol: 'refresh',
              title: '刷新',
              subtitle: this.loading ? '正在读取历史…' : '',
              showDivider: true,
              muted: this.loading,
              onTap: () => {
                this.refresh();
              }
            })
            RowItem({
              symbol: 'trash',
              title: '清空历史',
              subtitle: '删除本机全部识别记录及其录音',
              showDivider: false,
              muted: this.entries.length === 0 || this.busy,
              onTap: () => {
                if (this.entries.length === 0 || this.busy) return;
                this.menuOpen = false;
                this.requestDelete('', true);
              }
            })
          }
          .width('100%')
        }
        TextButton({
          label: '取消',
          tone: 'quiet',
          onTap: () => {
            this.menuOpen = false;
          }
        })
      }
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xl })
  }

  @Builder
  styleSheet() {
    Scroll() {
    Column({ space: Space.md }) {
      SheetTitle({ title: '重新润色', hint: '选择风格后立即重新润色这条记录' })
      if (this.styles.length === 0) {
        EmptyHint({
          symbol: 'style',
          title: '还没有可用的风格',
          hint: '在「风格」里准备好文字模型和风格包后再试'
        })
      } else {
        Group() {
          Column() {
            ForEach(this.styles, (style: StylePack, index: number) => {
              RowItem({
                title: style.name,
                subtitle: style.description ?? '',
                value: this.repolishedStyle === style.name ? '已用在下方' : '',
                showDivider: index < this.styles.length - 1,
                onTap: () => {
                  this.applyStyle(style);
                }
              })
            }, (style: StylePack) => style.id)
          }
          .width('100%')
        }
      }
      TextButton({
        label: '取消',
        onTap: () => {
          this.styleOpen = false;
        }
      })
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xl })
    }
    .width('100%')
    .scrollBar(BarState.Off)
  }

}

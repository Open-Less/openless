import { LoginSession, LoginSnapshot } from '../../data/LoginSession';
import { symbolOf } from '../../components/Icons';
import { curves, LengthMetrics } from '@kit.ArkUI';
import { Layout, Leading, Palette, Radius, Size, Space, Type } from '../../common/Theme';
import {
  Banner,
  IconButton,
  CapsuleTrack,
  EmptyHint,
  ErrorNote,
  Group,
  InputField,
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
} from '../../components/Kit';
import { Nav } from '../../components/Nav';
import { Api } from '../../data/Api';
import { MarketplacePack, SettingsSnapshot, StylePack, StylePackExample, MarketplaceDetail } from '../../data/Types';
import { StyleEditing } from '../../data/StyleEditing';
import { AdaptivePanes } from '../../common/AdaptivePanes';
import { InstalledStyleCard } from '../../components/library/InstalledStyleCard';
import { MarketStyleCard } from '../../components/library/MarketStyleCard';
import { MarketSearchBar } from '../../components/library/MarketSearchBar';
import { SHEET_DETAIL } from './SheetModes';
import { readLibraryList } from './ReadLibraryList';

const STYLE_PROMPT_TEMPLATE: string = '将口语转写整理为自然、简洁的书面表达。去除语气词、重复停顿与自我修正，完整保留原意、专有名词与数字，不增添原文未提及的信息。';
const STYLE_TEMPLATE_EXAMPLES: StylePackExample[] = [
  { title: '示例 1', input: '呃那个明天下午三点吧，咱们同步一下移动端的设计稿，重点对齐一下首页卡片和那个键盘手势。',
    output: '明天下午三点同步移动端设计稿，重点对齐首页卡片与键盘手势。' },
  { title: '示例 2', input: '然后就是这个词条别重复添加，嗯，还有搜索框放下面比较顺手。',
    output: '词条避免重复添加，搜索框放在页面下方更顺手。' }
];
const SHEET_EDIT: string = 'edit';
const SHEET_CONFIRM: string = 'confirm';
const SHEET_MARKET: string = 'market';
const SHEET_STYLE_CONTENT: string = 'style-content';
const MARKET_SORTS: string[] = ['按热度', '最新'];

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
  @StorageLink('backendRevision') @Watch('onBackendRevision') revision: number = 0;
  @StorageLink('foldHalf') foldHalf: boolean = false;
  /** Shell width before symmetric page gutters (rail already excluded by parent). */
  @State private stylesPageWidth: number = 0;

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
  private styleVisit: number = 0;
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
  private marketRetryMore: boolean = false;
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
    if (this.marketView !== 'list' && this.marketSelectedId && !this.marketDetailData &&
      !this.marketDetailLoading && !this.marketDetailError) {
      this.loadMarketDetail(this.marketSelectedId);
    }
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.styleVisit++;
    this.readGeneration++;
    this.marketGeneration++;
    this.marketDetailGeneration++;
    this.marketDetailLoading = false;
    this.marketLoading = false;
    this.marketRefreshing = false;
    if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
    this.marketSearchTimer = -1;
    // Polling belongs to the process, not this page.
  }

  private isWide(): boolean {
    // phoneLayout === portrait: any portrait window (incl. 1600x2560 portrait tablet) stays single-column.
    if (this.phoneLayout || this.bp === Layout.SM) return false;
    if (this.stylesPageWidth > 0) return this.stylesDirectoryWidth() > 0;
    return !this.foldHalf && (this.bp === Layout.LG || this.bp === Layout.XL);
  }

  /** Left directory width (0 = single column); split columns are spaced 24vp apart. */
  private stylesDirectoryWidth(): number {
    return AdaptivePanes.directory(this.stylesPageWidth, this.foldHalf);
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
        this.clearMismatchedMarket(this.marketKey(value, this.marketSort));
        this.marketLoading = true;
        this.marketError = '';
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

  private onBackendRevision(): void {
    if (this.viewActive && !this.busy) {
      this.reload();
      if (this.segment === 1) this.reloadMarket();
    }
  }

  private async reload(): Promise<void> {
    if (!this.viewActive) return;
    const generation: number = ++this.readGeneration;
    this.error = '';
    this.loading = true;
    try {
      const packs: StylePack[] = await readLibraryList('list_style_packs') as StylePack[];
      if (generation !== this.readGeneration) return;
      this.packs = packs;
      this.loading = false;
      const snapshot = await readLibraryList('get_settings_snapshot') as SettingsSnapshot;
      if (generation !== this.readGeneration) return;
      const preferences = snapshot.preferences;
      if (!preferences || typeof preferences !== 'object' || Array.isArray(preferences) ||
        (preferences.activeStylePackId !== undefined && typeof preferences.activeStylePackId !== 'string')) {
        throw new Error('当前风格读取异常，请重试');
      }
      this.active = preferences.activeStylePackId ?? '';
    } catch (error) {
      if (generation === this.readGeneration && !this.error) this.error = (error as Error).message;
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
    const visit: number = this.styleVisit;
    this.busy = true;
    try {
      await Api.activateStylePack(id);
      if (!this.viewActive || visit !== this.styleVisit) return;
      this.active = id;
      notify('已切换为当前风格');
      await this.reload();
    } catch (error) {
      if (this.viewActive && visit === this.styleVisit) { this.error = (error as Error).message; notify('切换失败：' + this.error); }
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

  private clearMismatchedMarket(key: string): void {
    if (this.marketLoadedKey !== key) {
      this.marketPacks = [];
      this.marketHasMore = false;
      this.marketLoadedKey = undefined;
    }
  }

  private async reloadMarket(resetLimit: boolean = true): Promise<void> {
    if (this.marketSearchTimer >= 0) clearTimeout(this.marketSearchTimer);
    this.marketSearchTimer = -1;
    const generation: number = ++this.marketGeneration;
    const query: string = this.marketQuery.trim();
    const sort: string = this.marketSort;
    const key: string = this.marketKey(query, sort);
    this.clearMismatchedMarket(key);
    const limit: number = resetLimit ? 50 : Math.min(500, this.marketLimit + 50);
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
      this.marketLimit = limit;
      this.marketRetryMore = false;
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
      this.marketRetryMore = !resetLimit;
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

  private retryMarket(): void {
    if (this.marketLoading || !this.marketError) return;
    if (this.marketRetryMore) this.loadMoreMarket();
    else this.reloadMarket();
  }

  private loadMoreMarket(): void {
    if (this.marketLoading || this.busy || !this.marketHasMore || this.marketSearchTimer >= 0) return;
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
    const visit: number = this.styleVisit;
    const id: string = this.marketSelectedId;
    this.busy = true;
    let message: string = '';
    try { message = await Api.downloadMarketplacePack(id, this.marketDetailName()); }
    catch (error) { message = '下载失败：' + (error as Error).message; }
    finally { this.busy = false; }
    if (this.viewActive && visit === this.styleVisit && this.marketView !== 'list' && id === this.marketSelectedId) {
      notify(message);
    }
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
    const visit: number = this.styleVisit;
    this.busy = true;
    let failure: string = '';
    try {
      if (local.enabled === false) await Api.setStylePackEnabled(local.id, true);
      if (!this.viewActive || visit !== this.styleVisit) return;
      await Api.activateStylePack(local.id);
      if (this.viewActive && visit === this.styleVisit) this.active = local.id;
    } catch (error) { failure = (error as Error).message; }
    finally {
      if (this.viewActive && visit === this.styleVisit) {
        const refresh = this.reload();
        const generation: number = this.readGeneration;
        await refresh;
        if (this.viewActive && generation === this.readGeneration) {
          if (failure.length > 0) { this.error = failure; notify('切换失败：' + failure); }
          else notify('已使用此风格');
        }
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
    const visit: number = this.styleVisit;
    this.busy = true;
    try {
      await Api.installMarketplacePack(id);
      if (!this.viewActive || visit !== this.styleVisit) return;
      notify('已安装到本机');
      // Installed badges derive from the confirmed local pack snapshot. Do not
      // replace the market list, query, selection or scroll state on return.
      await this.reload();
    } catch (error) {
      if (this.viewActive && visit === this.styleVisit) { this.error = (error as Error).message; notify('安装失败：' + this.error); }
    } finally { this.busy = false; }
  }

  private async like(id: string): Promise<void> {
    if (id.length === 0 || this.busy) return;
    const visit: number = this.styleVisit;
    this.busy = true;
    try {
      const result = await Api.likePack(id);
      if (!this.viewActive || visit !== this.styleVisit) return;
      this.likedIds = this.likedIds.filter((old: string) => old !== id);
      if (result.alreadyLiked) this.likedIds = this.likedIds.concat([id]);
      this.confirmedLikeCounts.set(id, result.likeCount);
      notify(result.alreadyLiked ? '已点赞' : '已取消点赞');
    } catch (error) {
      if (this.viewActive && visit === this.styleVisit) { this.error = (error as Error).message; notify('点赞操作失败：' + this.error); }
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
      if (this.isWide()) {
        Row({ space: 24 }) {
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
            }
            .width('100%').padding({ top: Space.xs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
          }
          .id('installed-style-directory').width(this.stylesDirectoryWidth()).height('100%')
          .align(Alignment.Top).scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
          .onDidScroll(() => { this.styleScrolled = this.styleScroller.currentOffset().yOffset > 20; })

          Scroll() {
            Column() {
              if (this.detailIndex() >= 0) {
                Surface({ inset: Space.md }) { this.localDetailBody() }
              } else {
                Surface({ inset: Space.md }) {
                  EmptyHint({
                    symbol: 'style',
                    title: '选一个风格包',
                    hint: '右侧可以改提示词、设为当前风格或导出 ZIP'
                  })
                }
              }
            }
            .width('100%').padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
          }
          .id('installed-style-detail-pane').layoutWeight(1).height('100%').align(Alignment.Top)
          .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
        }
        .id('installed-style-split').width('100%').layoutWeight(1).alignItems(VerticalAlign.Top)
      } else {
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
          }
          .width('100%').padding({ top: Space.xs, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
        }
        .id('installed-style-list').width('100%').layoutWeight(1).align(Alignment.Top)
        .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
        .onDidScroll(() => { this.styleScrolled = this.styleScroller.currentOffset().yOffset > 20; })
      }
      Stack() {
        this.sheetHost()
      }.width(0).height(0).position({ x: 0, y: 0 })
    }.width('100%').height('100%').padding({ left: Space.md, right: Space.md })
    .onAreaChange((_old: Area, area: Area) => {
      const width: number = Math.floor(Number(area.width));
      if (width > 0 && width !== this.stylesPageWidth) this.stylesPageWidth = width;
    })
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
                ErrorNote({ message: this.marketError, onRetry: () => this.retryMarket() })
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

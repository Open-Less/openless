/**
 * ImeExpandedOverlay —— T16 展开候选覆盖层（HarmonyOS ArkUI）
 *
 * 对齐安卓真源：
 * - ImeExpandedCandidates.kt：三栏结构——左拼音音节选择竖轨（60dp，无音节且
 *   未选前缀时 GONE 不占位）、中间候选视口（弹性占满）、右操作竖轨（52dp，
 *   返回/删除/全字模式切换/上翻/下翻五键等权各占 1/5）；翻页步长 46dp；
 *   showMode(single) 状态去重；enabledNow() 门禁；filter(source, query) 回调；
 *   bind(draft) 草稿变化重置音节选择；resetFilter() 清空选择并通知过滤。
 * - ImeExpandedRows.kt / ImeExpandedGridLayout.ets（T17）：6 列动态跨度网格；
 *   1-2 字素占 1 列、3-4 字素占 2 列、长句独占整行；放不下整格换行。
 *
 * 交互契约：
 * - 仅覆盖键盘区：调用方将本组件作为键盘区域 Stack 的顶层子节点挂载，
 *   根宽高 100%（或显式 heightVp）且 zIndex 置顶，不撑高面板总高度；
 *   关闭（visible=false）后不渲染、不拦截触摸，并清空左轨选择与单字过滤。
 * - 长句单格放不下独占整行，必要时在整行内换行完整显示（行高随换行数增长，
 *   短候选保持 46vp 固定行高）。
 * - 所有候选点击/长按/操作键/音节轨点击均先过 enabledNow() 门禁，并校验
 *   当前候选列表（authorized / label / contentKey）后派发，阻断态或过期
 *   候选不会误提交。
 * - 关闭/重开、切换全字/单字、换草稿时清空过渡态：不残留旧候选、阻断态。
 *
 * ArkUI 要点：
 * - 根为 Row（左轨 + 中间 Stack/Scroll + 右轨 Column）；中间网格用 Stack
 *   绝对定位每行竖线/横线/候选 Button，绘制左右外边框与 6 列基础网格线；
 * - 网格与音节轨用 Scroll + Scroller（scrollTo 页翻 / 复位）；仅当绑定后
 *   才执行滚动复位；
 * - 颜色全部来自 T01 ImePalette（数字 ARGB），字号来自 T02 candidateSp(gear)。
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import { candidateSp } from './ImeMetricsModel';
import { estimateTextWidth } from './ImeTextUtils';
import {
  IME_EXPANDED_GRID_COLUMNS,
  ImeExpandedGridLayout,
  ImeExpandedItemRange
} from './ImeExpandedGridLayout';
import { pinyinBoundaries, pinyinRemainder } from '../../inputmethod/PinyinSyllables';

/* ------------------------------------------------------------------ */
/* 几何 / 排版常量（安卓 dp → 鸿蒙 vp 1:1）                             */
/* ------------------------------------------------------------------ */

/** 左音节轨宽度（安卓 ImeExpandedCandidates dp(60)）。 */
export const IME_EXPANDED_LEFT_RAIL_WIDTH_VP: number = 60;
/** 右操作轨宽度（安卓 dp(52)）。 */
export const IME_EXPANDED_RIGHT_RAIL_WIDTH_VP: number = 52;
/** 候选单行基准高度（安卓 dp(46)）。 */
export const IME_EXPANDED_ROW_HEIGHT_VP: number = 46;
/** 左轨每个音节行高（安卓 dp(46)）。 */
export const IME_EXPANDED_RAIL_ROW_HEIGHT_VP: number = 46;
/** 上下翻页步长（安卓 dp(46)）。 */
export const IME_EXPANDED_PAGE_STEP_VP: number = 46;
/** 候选格左右内边距总和（安卓 dp(2)×2）。 */
export const IME_EXPANDED_CELL_PADDING_H_VP: number = 4;
/** 右轨按钮字号（安卓 textSize 15f）。 */
export const IME_EXPANDED_ACTION_FONT_VP: number = 15;
/** 左轨音节字号（安卓 textSize 15f）。 */
export const IME_EXPANDED_RAIL_FONT_VP: number = 15;
/** 翻页动画时长；减少动效时置 0。 */
export const IME_EXPANDED_PAGE_ANIMATION_MS: number = 180;

/* ------------------------------------------------------------------ */
/* 对外数据与控制器                                                     */
/* ------------------------------------------------------------------ */

/**
 * 单个展开候选（宿主维护，覆盖层只读渲染）。
 * `singleChar` 控制单字模式过滤；`authorized=false` 的候选不展示且不可点；
 * `forgettable` 标记是否允许长按遗忘；`contentKey` 参与过期点击校验。
 */
export class ImeExpandedCandidate {
  label: string;
  singleChar: boolean;
  authorized: boolean;
  forgettable: boolean;
  contentKey: string;

  constructor(
    label: string = '',
    singleChar: boolean = false,
    authorized: boolean = true,
    forgettable: boolean = false,
    contentKey: string = ''
  ) {
    this.label = label;
    this.singleChar = singleChar;
    this.authorized = authorized;
    this.forgettable = forgettable;
    this.contentKey = contentKey;
  }
}

/**
 * 覆盖层命令控制器（等价安卓 ImeExpandedCandidates 的方法入口）：
 * showMode(single) / bind(draft) / resetFilter()。
 */
export class ImeExpandedOverlayController {
  private modeHandler: ((single: boolean) => void) | null = null;
  private bindHandler: ((draft: string) => void) | null = null;
  private resetHandler: (() => void) | null = null;

  attach(
    modeHandler: (single: boolean) => void,
    bindHandler: (draft: string) => void,
    resetHandler: () => void
  ): void {
    this.modeHandler = modeHandler;
    this.bindHandler = bindHandler;
    this.resetHandler = resetHandler;
  }

  detach(): void {
    this.modeHandler = null;
    this.bindHandler = null;
    this.resetHandler = null;
  }

  /** 对齐 Android showMode(single)：仅状态不同才更新。 */
  showMode(single: boolean): void {
    const handler: ((single: boolean) => void) | null = this.modeHandler;
    if (handler !== null) {
      handler(single);
    }
  }

  /** 对齐 Android bind(draft)：草稿变化时重置音节选择并重建左轨。 */
  bind(draft: string): void {
    const handler: ((draft: string) => void) | null = this.bindHandler;
    if (handler !== null) {
      handler(draft);
    }
  }

  /** 对齐 Android resetFilter()：清空已选前缀并通知 filter(source, null)。 */
  resetFilter(): void {
    const handler: (() => void) | null = this.resetHandler;
    if (handler !== null) {
      handler();
    }
  }
}

/* ------------------------------------------------------------------ */
/* 内部渲染数据                                                         */
/* ------------------------------------------------------------------ */

/** 右操作轨按钮序号（顺序即竖轨从上到下顺序）。 */
export enum ImeExpandedAction {
  Back = 0,
  Delete = 1,
  Mode = 2,
  PageUp = 3,
  PageDown = 4
}

/** 左音节轨条目（undo 已选前缀 + 候选前缀）。 */
export class ImeExpandedRailEntry {
  readonly key: string;
  readonly id: string;
  readonly label: string;
  readonly nextPath: string | null;
  readonly selected: boolean;
  readonly source: string;
  readonly path: string | null;

  constructor(
    key: string,
    id: string,
    label: string,
    nextPath: string | null,
    selected: boolean,
    source: string,
    path: string | null
  ) {
    this.key = key;
    this.id = id;
    this.label = label;
    this.nextPath = nextPath;
    this.selected = selected;
    this.source = source;
    this.path = path;
  }
}

/** 网格候选格（已算好绝对位置与换行参数）。 */
export class ImeExpandedGridCell {
  readonly key: string;
  readonly label: string;
  readonly contentKey: string;
  readonly visibleIndex: number;
  readonly left: number;
  readonly width: number;
  readonly span: number;
  readonly lineHeight: number;
  readonly maxLines: number;

  constructor(
    key: string,
    label: string,
    contentKey: string,
    visibleIndex: number,
    left: number,
    width: number,
    span: number,
    lineHeight: number,
    maxLines: number
  ) {
    this.key = key;
    this.label = label;
    this.contentKey = contentKey;
    this.visibleIndex = visibleIndex;
    this.left = left;
    this.width = width;
    this.span = span;
    this.lineHeight = lineHeight;
    this.maxLines = maxLines;
  }
}

/** 网格单行（含该行全部格与竖线 x 坐标）。 */
export class ImeExpandedGridRow {
  readonly key: string;
  readonly width: number;
  readonly height: number;
  readonly lineXs: number[];
  readonly cells: ImeExpandedGridCell[];

  constructor(
    key: string,
    width: number,
    height: number,
    lineXs: number[],
    cells: ImeExpandedGridCell[]
  ) {
    this.key = key;
    this.width = width;
    this.height = height;
    this.lineXs = lineXs;
    this.cells = cells;
  }
}

/* ------------------------------------------------------------------ */
/* 组件                                                                 */
/* ------------------------------------------------------------------ */

@Component
export struct ImeExpandedOverlay {
  /** 语义调色板（T01）；默认亮色。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 是否展开显示；false 时不渲染、不拦截触摸，并清空过渡态。 */
  @Prop @Watch('handleVisibleChange') visible: boolean = true;
  /** 当前原始拼音草稿（左轨据此提供可锁定音节）。 */
  @Prop @Watch('handleDraftChange') draft: string = '';
  /** 当前候选列表（宿主按最新数据派发；authorized=false 自动隐藏）。 */
  @Prop @Watch('handleItemsChange') items: ImeExpandedCandidate[] = [];
  /** 单字模式显示态（controlled；与 showMode(single) 去重同步）。 */
  @Prop @Watch('handleSingleOnlyChange') singleOnly: boolean = false;
  /** 候选字号档（0 小 16 / 1 中 18.5 / 2 大 22，T02 candidateSp）。 */
  @Prop candidateGear: number = 1;
  /** 英文 UI 标签（Android englishUi）。 */
  @Prop english: boolean = false;
  /** 减少动效：翻页动画时长归零。 */
  @Prop reduceMotion: boolean = false;
  /** 可选显式高度（vp）；<=0 时使用 100% 填满键盘区宿主容器。 */
  @Prop heightVp: number = 0;

  /** 交互门禁（Android enabledNow）：返回 false 时全部按钮/候选/音节键失效。 */
  enabledNow: () => boolean = (): boolean => true;
  /** 返回键（右侧 返回 / Android collapse）。 */
  onBack: () => void = (): void => {};
  /** 删除键（右侧 ⌫ / Android delete）。 */
  onDelete: () => void = (): void => {};
  /** 全字/单字模式切换回调（携带切换后的 singleOnly 值）。 */
  onToggleMode: (singleOnly: boolean) => void = (_singleOnly: boolean): void => {};
  /** 左音节轨过滤回调：filter(source, query)，query 为选中路径或 null。 */
  onFilter: (source: string, query: string | null) => void =
    (_source: string, _query: string | null): void => {};
  /** 候选提交回调（index 为当前过滤列表中的位置）。 */
  onSelect: (candidate: ImeExpandedCandidate, index: number) => void =
    (_candidate: ImeExpandedCandidate, _index: number): void => {};
  /** 候选长按遗忘回调（仅 forgettable 候选触发）。 */
  onForget: (candidate: ImeExpandedCandidate, index: number) => void =
    (_candidate: ImeExpandedCandidate, _index: number): void => {};
  /** 可选命令控制器（showMode/bind/resetFilter）。 */
  controller: ImeExpandedOverlayController | null = null;

  @State private modeSingle: boolean = false;
  @State private railEntries: ImeExpandedRailEntry[] = [];
  @State private gridRows: ImeExpandedGridRow[] = [];

  private gridScroller: Scroller = new Scroller();
  private railScroller: Scroller = new Scroller();
  private sourceDraft: string = '';
  private selectedPath: string | null = null;
  private gridWidth: number = 0;
  private gridViewportHeight: number = 0;
  private layoutHeight: number = 0;
  private gridMounted: boolean = false;
  private railMounted: boolean = false;
  private pendingGridScrollReset: boolean = true;
  private pendingRailScrollReset: boolean = true;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    const controller: ImeExpandedOverlayController | null = this.controller;
    if (controller !== null) {
      controller.attach(
        (single: boolean): void => {
          this.showMode(single);
        },
        (draft: string): void => {
          this.bind(draft);
        },
        (): void => {
          this.resetFilter();
        }
      );
    }
    this.bind(this.draft);
    this.showMode(this.singleOnly);
    this.rebuildRail();
    this.rebuildLayout();
  }

  aboutToDisappear(): void {
    const controller: ImeExpandedOverlayController | null = this.controller;
    if (controller !== null) {
      controller.detach();
    }
    this.gridMounted = false;
    this.railMounted = false;
  }

  /* ---------------------------------------------------------------- */
  /* 状态监听                                                          */
  /* ---------------------------------------------------------------- */

  private handleVisibleChange(): void {
    if (!this.visible) {
      this.showMode(false);
      this.resetFilter();
    } else {
      this.rebuildLayout();
    }
    this.resetGridScroll();
  }

  private handleDraftChange(): void {
    this.bind(this.draft);
  }

  private handleItemsChange(): void {
    this.rebuildLayout();
  }

  private handleSingleOnlyChange(): void {
    this.showMode(this.singleOnly);
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（等价 Android ImeExpandedCandidates API）                 */
  /* ---------------------------------------------------------------- */

  /** 对齐 Android showMode(single)：状态去重，不同才更新并重建过滤。 */
  showMode(single: boolean): void {
    const next: boolean = single === true;
    if (this.modeSingle === next) {
      return;
    }
    this.modeSingle = next;
    this.rebuildLayout();
  }

  /** 对齐 Android bind(draft)：草稿变化时重置左轨选择并重建音节轨。 */
  bind(draft: string): void {
    if (this.sourceDraft === draft) {
      return;
    }
    this.sourceDraft = draft;
    this.selectedPath = null;
    this.rebuildRail();
  }

  /** 对齐 Android resetFilter()：清空已选前缀并通知宿主取消过滤。 */
  resetFilter(): void {
    if (this.selectedPath === null) {
      return;
    }
    this.selectedPath = null;
    this.rebuildRail();
    this.onFilter(this.sourceDraft, null);
  }

  /* ---------------------------------------------------------------- */
  /* 左侧拼音音节竖轨                                                   */
  /* ---------------------------------------------------------------- */

  private rebuildRail(): void {
    const source: string = this.sourceDraft;
    const path: string | null = this.selectedPath;
    const remaining: string | null = path === null ? source : pinyinRemainder(source, path);
    const prefixes: string[] = remaining === null ? [] : pinyinBoundaries(remaining);
    const entries: ImeExpandedRailEntry[] = [];
    if (path !== null && path.length > 0) {
      // 已选路径：显示末音节作为撤销项；再次点击回到上一层（首层回到 null）。
      const quote: number = path.lastIndexOf("'");
      const last: string = quote >= 0 ? path.substring(quote + 1) : path;
      const undoNext: string | null = quote > 0 ? path.substring(0, quote) : null;
      entries.push(new ImeExpandedRailEntry(
        'undo-' + last + '-' + path,
        'ime-expanded-undo-prefix',
        last,
        undoNext,
        true,
        source,
        path
      ));
    }
    for (let i: number = 0; i < prefixes.length; i++) {
      const prefix: string = prefixes[i];
      const nextPath: string = path === null ? prefix : path + "'" + prefix;
      entries.push(new ImeExpandedRailEntry(
        'prefix-' + prefix + '-' + (path === null ? '' : path),
        'ime-expanded-prefix-' + prefix,
        prefix,
        nextPath,
        false,
        source,
        path
      ));
    }
    this.railEntries = entries;
    this.resetRailScroll();
  }

  private chooseRailEntry(entry: ImeExpandedRailEntry): void {
    if (!this.canInteract()) {
      return;
    }
    // 闭包代次校验（Android choose）：来源/路径已变时丢弃旧条目点击。
    if (this.sourceDraft !== entry.source || this.selectedPath !== entry.path) {
      return;
    }
    this.selectedPath = entry.nextPath;
    this.rebuildRail();
    this.onFilter(this.sourceDraft, entry.nextPath);
  }

  /* ---------------------------------------------------------------- */
  /* 中间 6 列动态跨度候选网格                                           */
  /* ---------------------------------------------------------------- */

  private displayedCandidates(): ImeExpandedCandidate[] {
    const items: ImeExpandedCandidate[] = this.items;
    const singleOnly: boolean = this.modeSingle;
    const displayed: ImeExpandedCandidate[] = [];
    for (let i: number = 0; i < items.length; i++) {
      const candidate: ImeExpandedCandidate = items[i];
      if (!candidate.authorized) {
        continue;
      }
      if (singleOnly && !candidate.singleChar) {
        continue;
      }
      displayed.push(candidate);
    }
    return displayed;
  }

  private rebuildLayout(): void {
    const candidates: ImeExpandedCandidate[] = this.displayedCandidates();
    const labels: string[] = [];
    for (let i: number = 0; i < candidates.length; i++) {
      labels.push(candidates[i].label);
    }
    const width: number = this.gridWidth;
    if (width <= 0 || labels.length === 0) {
      this.gridRows = [];
      this.layoutHeight = 0;
      return;
    }
    const columns: number = IME_EXPANDED_GRID_COLUMNS;
    const columnWidth: number = width / columns;
    const layout: ImeExpandedGridLayout = ImeExpandedGridLayout.build(
      labels,
      width,
      columnWidth,
      IME_EXPANDED_ROW_HEIGHT_VP,
      columns
    );
    const fontSize: number = this.candidateFontSize();
    const rows: ImeExpandedGridRow[] = [];
    let totalHeight: number = 0;
    for (let r: number = 0; r < layout.rowCount; r++) {
      const range: ImeExpandedItemRange = layout.rowItemRange(r);
      let rowHeight: number = IME_EXPANDED_ROW_HEIGHT_VP;
      const cells: ImeExpandedGridCell[] = [];
      for (let i: number = range.start; i < range.end; i++) {
        const label: string = labels[i];
        const candidate: ImeExpandedCandidate = candidates[i];
        const cellWidth: number = layout.width[i];
        const span: number = layout.span[i];
        const fullRow: boolean = span >= columns;
        let maxLines: number = 1;
        let lineHeight: number = fontSize + 10;
        if (fullRow) {
          // 长句独占整行后仍超出整行宽度时换行完整显示（T16 契约）。
          const wrapLineHeight: number = Math.ceil(fontSize * 1.34);
          const usableWidth: number = Math.max(1, cellWidth - IME_EXPANDED_CELL_PADDING_H_VP - 4);
          const naturalWidth: number = estimateTextWidth(label, fontSize);
          const lines: number = Math.max(1, Math.ceil(naturalWidth / usableWidth));
          maxLines = lines;
          lineHeight = wrapLineHeight;
          const neededHeight: number = lines * wrapLineHeight + 6;
          if (neededHeight > rowHeight) {
            rowHeight = neededHeight;
          }
        }
        const cellKey: string = 'c' + i.toString() + ':' + label + ':' + candidate.contentKey +
          ':' + layout.left[i].toFixed(2) + ':' + cellWidth.toFixed(2) + ':' + span.toString();
        cells.push(new ImeExpandedGridCell(
          cellKey,
          label,
          candidate.contentKey,
          i,
          layout.left[i],
          cellWidth,
          span,
          lineHeight,
          maxLines
        ));
      }
      const lineXs: number[] = this.rowLinePositions(layout, range, width, columns, columnWidth);
      let rowKey: string = 'r' + r.toString() + ':' + width.toFixed(2) + ':' + rowHeight.toFixed(2);
      for (let c: number = 0; c < cells.length; c++) {
        rowKey += ':' + cells[c].key;
      }
      rows.push(new ImeExpandedGridRow(rowKey, width, rowHeight, lineXs, cells));
      totalHeight += rowHeight;
    }
    this.gridRows = rows;
    this.layoutHeight = totalHeight;
  }

  /**
   * 计算一行内所有竖分隔线的 x 坐标（对齐 Android CandidateGrid.onDraw）：
   * 外边框左右（0/width）、每个候选格边界、以及未被加宽格覆盖的 6 列基础
   * 网格线；1vp 线宽半像素居中并钳制在 [0, width-1]，外框完整可见。
   */
  private rowLinePositions(
    layout: ImeExpandedGridLayout,
    range: ImeExpandedItemRange,
    width: number,
    columns: number,
    columnWidth: number
  ): number[] {
    if (width <= 0) {
      return [];
    }
    const marks: number[] = [0, width];
    for (let i: number = range.start; i < range.end; i++) {
      marks.push(layout.left[i]);
      marks.push(layout.left[i] + layout.width[i]);
    }
    for (let c: number = 1; c < columns; c++) {
      const x: number = c * columnWidth;
      if (x <= 0 || x >= width) {
        continue;
      }
      let interior: boolean = false;
      for (let i: number = range.start; i < range.end; i++) {
        const start: number = layout.left[i];
        const end: number = start + layout.width[i];
        if (x > start + 0.01 && x < end - 0.01) {
          interior = true;
          break;
        }
      }
      if (!interior) {
        marks.push(x);
      }
    }
    marks.sort((a: number, b: number): number => a - b);
    const maxLineX: number = Math.max(0, width - 1);
    const positions: number[] = [];
    for (let i: number = 0; i < marks.length; i++) {
      let mark: number = marks[i];
      if (mark < 0) {
        mark = 0;
      }
      if (mark > width) {
        mark = width;
      }
      let lineX: number = mark - 0.5;
      if (lineX < 0) {
        lineX = 0;
      }
      if (lineX > maxLineX) {
        lineX = maxLineX;
      }
      if (positions.length === 0 || Math.abs(positions[positions.length - 1] - lineX) > 0.01) {
        positions.push(lineX);
      }
    }
    return positions;
  }

  private handleViewportArea(width: number, height: number): void {
    const safeWidth: number = Number.isFinite(width) ? Math.max(0, width) : 0;
    const safeHeight: number = Number.isFinite(height) ? Math.max(0, height) : 0;
    if (Math.abs(safeHeight - this.gridViewportHeight) > 0.01) {
      this.gridViewportHeight = safeHeight;
    }
    if (safeWidth > 0 && Math.abs(safeWidth - this.gridWidth) > 0.01) {
      this.gridWidth = safeWidth;
      this.rebuildLayout();
    }
  }

  /* ---------------------------------------------------------------- */
  /* 交互门禁 / 候选选择 / 翻页                                        */
  /* ---------------------------------------------------------------- */

  private candidateFontSize(): number {
    return candidateSp(this.candidateGear);
  }

  private canInteract(): boolean {
    if (!this.visible) {
      return false;
    }
    return this.enabledNow();
  }

  private selectCell(cell: ImeExpandedGridCell): void {
    if (!this.canInteract()) {
      return;
    }
    // 用最新候选列表校验，杜绝旧标签/新数据错配与阻断态误提交。
    const current: ImeExpandedCandidate[] = this.displayedCandidates();
    if (cell.visibleIndex < 0 || cell.visibleIndex >= current.length) {
      return;
    }
    const candidate: ImeExpandedCandidate = current[cell.visibleIndex];
    if (!candidate.authorized || candidate.label !== cell.label ||
      candidate.contentKey !== cell.contentKey) {
      return;
    }
    this.onSelect(candidate, cell.visibleIndex);
  }

  private forgetCell(cell: ImeExpandedGridCell): void {
    if (!this.canInteract()) {
      return;
    }
    const current: ImeExpandedCandidate[] = this.displayedCandidates();
    if (cell.visibleIndex < 0 || cell.visibleIndex >= current.length) {
      return;
    }
    const candidate: ImeExpandedCandidate = current[cell.visibleIndex];
    if (!candidate.authorized || !candidate.forgettable || candidate.label !== cell.label ||
      candidate.contentKey !== cell.contentKey) {
      return;
    }
    this.onForget(candidate, cell.visibleIndex);
  }

  private performAction(action: ImeExpandedAction): void {
    if (!this.canInteract()) {
      return;
    }
    if (action === ImeExpandedAction.Back) {
      this.onBack();
      return;
    }
    if (action === ImeExpandedAction.Delete) {
      this.onDelete();
      return;
    }
    if (action === ImeExpandedAction.Mode) {
      const next: boolean = !this.modeSingle;
      this.showMode(next);
      this.resetGridScroll();
      this.onToggleMode(next);
      return;
    }
    if (action === ImeExpandedAction.PageUp) {
      this.pageGrid(-1);
      return;
    }
    this.pageGrid(1);
  }

  /** 安卓 buildActions 翻页：步长 46vp × 视口可容纳整行数。 */
  private pageGrid(direction: number): void {
    const stepDirection: number = direction < 0 ? -1 : 1;
    const rowsPerPage: number = Math.max(1, Math.floor(this.gridViewportHeight / IME_EXPANDED_PAGE_STEP_VP));
    const delta: number = stepDirection * rowsPerPage * IME_EXPANDED_PAGE_STEP_VP;
    const current: OffsetResult | undefined = this.gridScroller.offset();
    const currentY: number = current !== undefined && Number.isFinite(current.yOffset) ? current.yOffset : 0;
    const maxOffset: number = Math.max(0, this.layoutHeight - this.gridViewportHeight);
    let target: number = currentY + delta;
    if (!Number.isFinite(target)) {
      target = 0;
    }
    target = Math.max(0, Math.min(target, maxOffset));
    const animationOptions: ScrollAnimationOptions = {
      duration: this.reduceMotion ? 0 : IME_EXPANDED_PAGE_ANIMATION_MS,
      curve: Curve.EaseOut
    };
    const options: ScrollOptions = {
      xOffset: 0,
      yOffset: target,
      animation: animationOptions
    };
    this.gridScroller.scrollTo(options);
  }

  private resetGridScroll(): void {
    this.pendingGridScrollReset = true;
    this.flushGridScrollReset();
  }

  private flushGridScrollReset(): void {
    if (!this.pendingGridScrollReset || !this.gridMounted) {
      return;
    }
    this.pendingGridScrollReset = false;
    const options: ScrollOptions = { xOffset: 0, yOffset: 0, animation: false };
    this.gridScroller.scrollTo(options);
  }

  private resetRailScroll(): void {
    this.pendingRailScrollReset = true;
    this.flushRailScrollReset();
  }

  private flushRailScrollReset(): void {
    if (!this.pendingRailScrollReset || !this.railMounted) {
      return;
    }
    this.pendingRailScrollReset = false;
    const options: ScrollOptions = { xOffset: 0, yOffset: 0, animation: false };
    this.railScroller.scrollTo(options);
  }

  /* ---------------------------------------------------------------- */
  /* 文案 / 状态映射                                                   */
  /* ---------------------------------------------------------------- */

  private actionLabel(action: ImeExpandedAction): string {
    if (action === ImeExpandedAction.Back) {
      return this.english ? 'Back' : '返回';
    }
    if (action === ImeExpandedAction.Delete) {
      return this.english ? 'Del' : '⌫';
    }
    if (action === ImeExpandedAction.Mode) {
      if (this.english) {
        return this.modeSingle ? 'Single' : 'All';
      }
      return this.modeSingle ? '单字' : '全字';
    }
    if (action === ImeExpandedAction.PageUp) {
      return this.english ? 'Up' : '↑';
    }
    return this.english ? 'Down' : '↓';
  }

  private actionAccessibility(action: ImeExpandedAction): string {
    if (action === ImeExpandedAction.Back) {
      return this.english ? 'Back' : '返回';
    }
    if (action === ImeExpandedAction.Delete) {
      return this.english ? 'Delete' : '删除';
    }
    if (action === ImeExpandedAction.Mode) {
      if (this.english) {
        return this.modeSingle ? 'Show all candidates' : 'Show single characters';
      }
      return this.modeSingle ? '切换到全字' : '切换到单字';
    }
    if (action === ImeExpandedAction.PageUp) {
      return this.english ? 'Page up' : '上翻';
    }
    return this.english ? 'Page down' : '下翻';
  }

  private actionId(action: ImeExpandedAction): string {
    if (action === ImeExpandedAction.Back) {
      return 'ime-expanded-back';
    }
    if (action === ImeExpandedAction.Delete) {
      return 'ime-expanded-delete';
    }
    if (action === ImeExpandedAction.Mode) {
      return 'ime-expanded-mode';
    }
    if (action === ImeExpandedAction.PageUp) {
      return 'ime-expanded-up';
    }
    return 'ime-expanded-down';
  }

  private actionWeight(action: ImeExpandedAction): FontWeight {
    if (action === ImeExpandedAction.Mode && this.modeSingle) {
      return FontWeight.Bold;
    }
    return FontWeight.Normal;
  }

  private actionFill(action: ImeExpandedAction): number | Color {
    if (action === ImeExpandedAction.Mode && this.modeSingle) {
      return this.palette.key;
    }
    return Color.Transparent;
  }

  /** 展开格透明底：仅保留网格发丝线，按下态交给 Button 原生 stateEffect。 */
  private cellFill(): number | Color {
    return Color.Transparent;
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  railButton(entry: ImeExpandedRailEntry) {
    Button({ type: ButtonType.Normal }) {
      Text(entry.label)
        .fontSize(IME_EXPANDED_RAIL_FONT_VP)
        .fontColor(this.palette.text)
        .fontWeight(entry.selected ? FontWeight.Bold : FontWeight.Normal)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .width('100%')
    .height(IME_EXPANDED_RAIL_ROW_HEIGHT_VP)
    .padding(0)
    .backgroundColor(entry.selected ? this.palette.key : Color.Transparent)
    .borderRadius(0)
    .focusable(true)
    .id(entry.id)
    .accessibilityText(entry.label)
    .accessibilitySelected(entry.selected)
    .onClick(() => {
      this.chooseRailEntry(entry);
    })
  }

  @Builder
  gridCell(cell: ImeExpandedGridCell, height: number) {
    Button({ type: ButtonType.Normal }) {
      Text(cell.label)
        .fontSize(this.candidateFontSize())
        .fontColor(this.palette.text)
        .fontWeight(FontWeight.Normal)
        .lineHeight(cell.lineHeight)
        .maxLines(cell.maxLines)
        .wordBreak(WordBreak.BREAK_ALL)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
        .padding({
          left: IME_EXPANDED_CELL_PADDING_H_VP / 2,
          right: IME_EXPANDED_CELL_PADDING_H_VP / 2
        })
    }
    .width(cell.width)
    .height(height)
    .padding(0)
    .backgroundColor(this.cellFill())
    .borderRadius(0)
    .focusable(true)
    .position({ x: cell.left, y: 0 })
    .id('ime-expanded-cell-' + cell.visibleIndex.toString())
    .accessibilityText(cell.label)
    .onClick(() => {
      this.selectCell(cell);
    })
    .gesture(
      LongPressGesture({ repeat: false, fingers: 1, duration: 500 })
        .onAction((_event: GestureEvent) => {
          this.forgetCell(cell);
        })
    )
  }

  @Builder
  gridRow(row: ImeExpandedGridRow) {
    Stack({ alignContent: Alignment.TopStart }) {
      ForEach(row.lineXs, (x: number, index: number) => {
        Divider()
          .vertical(true)
          .width(1)
          .height(row.height)
          .strokeWidth(1)
          .color(this.palette.separator)
          .position({ x: x, y: 0 })
      }, (x: number, index: number) => 'v' + index.toString() + ':' + x.toFixed(2))
      Divider()
        .vertical(false)
        .width(row.width)
        .height(1)
        .strokeWidth(1)
        .color(this.palette.separator)
        .position({ x: 0, y: Math.max(0, row.height - 1) })
      ForEach(row.cells, (cell: ImeExpandedGridCell) => {
        this.gridCell(cell, row.height)
      }, (cell: ImeExpandedGridCell) => cell.key)
    }
    .width(row.width)
    .height(row.height)
  }

  @Builder
  actionButton(action: ImeExpandedAction) {
    Button({ type: ButtonType.Normal }) {
      Text(this.actionLabel(action))
        .fontSize(IME_EXPANDED_ACTION_FONT_VP)
        .fontColor(this.palette.text)
        .fontWeight(this.actionWeight(action))
        .maxLines(1)
        .textAlign(TextAlign.Center)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .width('100%')
    }
    .width('100%')
    .layoutWeight(1)
    .padding(0)
    .backgroundColor(this.actionFill(action))
    .borderRadius(0)
    .focusable(true)
    .id(this.actionId(action))
    .accessibilityText(this.actionAccessibility(action))
    .accessibilitySelected(action === ImeExpandedAction.Mode && this.modeSingle)
    .onClick(() => {
      this.performAction(action);
    })
  }

  build() {
    if (this.visible) {
      Row() {
        if (this.railEntries.length > 0) {
          Scroll(this.railScroller) {
            Column() {
              ForEach(this.railEntries, (entry: ImeExpandedRailEntry) => {
                this.railButton(entry)
              }, (entry: ImeExpandedRailEntry) => entry.key)
            }
            .width('100%')
          }
          .width(IME_EXPANDED_LEFT_RAIL_WIDTH_VP)
          .height('100%')
          .scrollable(ScrollDirection.Vertical)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.None)
          .clip(true)
          .onAppear(() => {
            this.railMounted = true;
            this.flushRailScrollReset();
          })
          .onDisAppear(() => {
            this.railMounted = false;
          })
        }

        Stack({ alignContent: Alignment.TopStart }) {
          Scroll(this.gridScroller) {
            Column() {
              ForEach(this.gridRows, (row: ImeExpandedGridRow) => {
                this.gridRow(row)
              }, (row: ImeExpandedGridRow) => row.key)
            }
            .width('100%')
            .alignItems(HorizontalAlign.Start)
          }
          .width('100%')
          .height('100%')
          .scrollable(ScrollDirection.Vertical)
          .scrollBar(BarState.Off)
          .edgeEffect(EdgeEffect.None)
          .clip(true)
          .onAppear(() => {
            this.gridMounted = true;
            this.flushGridScrollReset();
          })
          .onDisAppear(() => {
            this.gridMounted = false;
          })
        }
        .layoutWeight(1)
        .height('100%')
        .backgroundColor(this.palette.surface)
        .clip(true)
        .onAreaChange((_oldValue: Area, newValue: Area) => {
          const width: number = Number(newValue.width) || 0;
          const height: number = Number(newValue.height) || 0;
          this.handleViewportArea(width, height);
        })

        Column() {
          this.actionButton(ImeExpandedAction.Back)
          this.actionButton(ImeExpandedAction.Delete)
          this.actionButton(ImeExpandedAction.Mode)
          this.actionButton(ImeExpandedAction.PageUp)
          this.actionButton(ImeExpandedAction.PageDown)
        }
        .width(IME_EXPANDED_RIGHT_RAIL_WIDTH_VP)
        .height('100%')
        .alignItems(HorizontalAlign.Center)
        .id('ime-expanded-actions')
      }
      .width('100%')
      .height(this.heightVp > 0 ? this.heightVp : '100%')
      .backgroundColor(this.palette.surface)
      .clip(true)
      .zIndex(2)
      .onTouch((_event: TouchEvent) => {
        // 覆盖层消费触摸，阻断穿透到下方键盘。
      })
    }
  }
}

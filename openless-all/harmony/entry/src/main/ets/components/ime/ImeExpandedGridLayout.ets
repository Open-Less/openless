/**
 * ImeExpandedGridLayout —— T17 展开候选 6 列网格布局器（纯算法，无 UI）
 *
 * 对齐安卓真源：
 * - ImeExpandedRows.kt：count/left[]/width[]/row[]/span[]/lines[]/
 *   rowTop[]/rowHeight[]/rowFirst[]/rowLast[]；build(...) 中 minCell 钳制；
 *   visible(top, bottom) 二分可见行；行高恒定 [lineHeight]，永不因长标签
 *   换行或增高。
 * - ImeExpandedWindow.kt：分页窗口 `position(slot)` 环形定位（重叠格保留
 *   各自的 View 与绝对 y）。
 *
 * 鸿蒙规格（本文件）：
 * - 固定 6 列网格、固定单行行高；
 * - 水平跨度由候选字素数量决定：1-2 字占 1 列、3-4 字占 2 列、
 *   长句（5 字及以上）独占整行 6 列；
 * - 放不下当前行剩余列时整格换到下一行，绝不跨行撕裂；行尾留白保持空白；
 * - 尺寸单位全部为 vp（对齐安卓 dp 1:1）。
 *
 * 纯模型：不依赖 ArkUI 组件、引擎或存储，可直接单测。
 */

import { graphemeCount } from './ImeTextUtils';

/** 展开候选网格固定列数。 */
export const IME_EXPANDED_GRID_COLUMNS: number = 6;

/** 短候选（1-2 字素）跨度：1 列。 */
export const IME_EXPANDED_GRID_SPAN_SHORT: number = 1;

/** 中等候选（3-4 字素）跨度：2 列。 */
export const IME_EXPANDED_GRID_SPAN_MEDIUM: number = 2;

/** 长句独占整行时的最小字素数阈值（5 字及以上视为长句）。 */
export const IME_EXPANDED_GRID_LONG_MIN_GRAPHEMES: number = 5;

const GRID_EPSILON: number = 1e-6;

function sanitizeColumns(columns: number): number {
  if (!Number.isFinite(columns) || columns < 1) {
    return IME_EXPANDED_GRID_COLUMNS;
  }
  return Math.max(1, Math.floor(columns));
}

function sanitizePositive(value: number, fallback: number): number {
  return Number.isFinite(value) && value > 0 ? value : fallback;
}

function sanitizeGraphemeTotal(total: number): number {
  if (!Number.isFinite(total) || total <= 0) {
    return 0;
  }
  return Math.floor(total);
}

/**
 * 按字素数量计算 6 列网格的水平跨度：
 * - 0-2 字素：1 列；
 * - 3-4 字素：2 列；
 * - 5 字及以上（长句）：整行 [columns] 列（默认 6 列）。
 *
 * 返回值钳制在 [1, columns]，非有限/负数输入按 0 处理（占 1 列）。
 */
export function expandedCandidateSpanForCount(
  graphemeTotal: number,
  columns: number = IME_EXPANDED_GRID_COLUMNS,
): number {
  const safeColumns: number = sanitizeColumns(columns);
  const total: number = sanitizeGraphemeTotal(graphemeTotal);
  if (total <= 2) {
    return IME_EXPANDED_GRID_SPAN_SHORT;
  }
  if (total < IME_EXPANDED_GRID_LONG_MIN_GRAPHEMES) {
    return Math.min(IME_EXPANDED_GRID_SPAN_MEDIUM, safeColumns);
  }
  return safeColumns;
}

/**
 * 按候选文本的字素数量计算跨度；字素安全（emoji/组合字符不按 UTF-16
 * 码元数误判），复用 ImeTextUtils.graphemeCount。
 */
export function expandedCandidateSpanForLabel(
  label: string,
  columns: number = IME_EXPANDED_GRID_COLUMNS,
): number {
  return expandedCandidateSpanForCount(graphemeCount(label), columns);
}

/** 连续区间 `[start, end)`（end 为开区间）；空区间表现为 end <= start。 */
export interface ImeExpandedItemRange {
  readonly start: number;
  readonly end: number;
}

/** 区间是否为空。 */
export function isExpandedRangeEmpty(range: ImeExpandedItemRange): boolean {
  return range.end <= range.start;
}

/**
 * 展开候选布局结果（不可变输出）。所有数组长度均为 [count]（行表为
 * [rowCount]）。
 */
export class ImeExpandedGridLayout {
  /** 候选总数。 */
  readonly count: number;
  /** 基础网格列数（默认 6）。 */
  readonly columns: number;
  /** 行外总宽（vp）。 */
  readonly fullWidth: number;
  /** 单列基础格宽（vp，已钳制到 [1, fullWidth]）。 */
  readonly columnWidth: number;
  /** 固定单行高度（vp）。 */
  readonly lineHeight: number;
  /** 每项在其行内的水平起点（vp）。 */
  readonly left: number[];
  /** 每项外宽（vp），最小一个基础列，最大整行。 */
  readonly width: number[];
  /** 每项所属行索引。 */
  readonly row: number[];
  /** 每项覆盖的整列数，1..[columns]。 */
  readonly span: number[];
  /** 每项所需行数；固定单行高度下恒为 1。 */
  readonly lines: number[];
  /** 每行顶部 y（vp）。 */
  readonly rowTop: number[];
  /** 每行高度（vp，恒为 [lineHeight]）。 */
  readonly rowHeight: number[];
  /** 每行首项索引（含）。 */
  readonly rowFirst: number[];
  /** 每行末项后一位索引（不含）。 */
  readonly rowLast: number[];

  constructor(
    count: number,
    columns: number,
    fullWidth: number,
    columnWidth: number,
    lineHeight: number,
    left: number[],
    width: number[],
    row: number[],
    span: number[],
    lines: number[],
    rowTop: number[],
    rowHeight: number[],
    rowFirst: number[],
    rowLast: number[],
  ) {
    this.count = count;
    this.columns = columns;
    this.fullWidth = fullWidth;
    this.columnWidth = columnWidth;
    this.lineHeight = lineHeight;
    this.left = left;
    this.width = width;
    this.row = row;
    this.span = span;
    this.lines = lines;
    this.rowTop = rowTop;
    this.rowHeight = rowHeight;
    this.rowFirst = rowFirst;
    this.rowLast = rowLast;
  }

  /** 总行数。 */
  get rowCount(): number {
    return this.rowHeight.length;
  }

  /** 布局总高（vp）；空布局为 0。 */
  get height(): number {
    if (this.rowHeight.length === 0) {
      return 0;
    }
    const last: number = this.rowHeight.length - 1;
    return this.rowTop[last] + this.rowHeight[last];
  }

  /** 是否没有任何候选。 */
  get isEmpty(): boolean {
    return this.count <= 0;
  }

  /**
   * 构建展开候选网格。
   *
   * @param labels 候选标签（按字素数量决定水平跨度）。
   * @param fullWidth 单行总外宽（vp）；非有限/非正值回退 0 并钳到至少 1。
   * @param columnWidth 单列基础格宽（vp）；缺省/非正时回退 fullWidth/columns；
   *   最终钳制在 [1, fullWidth]（对齐安卓 minCell 钳制）。
   * @param lineHeight 固定单行高度（vp）；缺省/非正值回退 1。
   * @param columns 网格列数，默认 6。
   */
  static build(
    labels: string[],
    fullWidth: number,
    columnWidth: number,
    lineHeight: number,
    columns: number = IME_EXPANDED_GRID_COLUMNS,
  ): ImeExpandedGridLayout {
    const safeColumns: number = sanitizeColumns(columns);
    const safeFullWidth: number = Math.max(
      1,
      Number.isFinite(fullWidth) && fullWidth > 0 ? fullWidth : 0,
    );
    const fallbackColumn: number = safeFullWidth / safeColumns;
    const rawColumn: number = sanitizePositive(columnWidth, fallbackColumn);
    const minCell: number = Math.min(Math.max(rawColumn, 1), safeFullWidth);
    const fixedLineHeight: number = sanitizePositive(lineHeight, 1);
    const count: number = labels.length;

    const left: number[] = [];
    const width: number[] = [];
    const row: number[] = [];
    const span: number[] = [];
    const lines: number[] = [];
    const rowTop: number[] = [];
    const rowHeight: number[] = [];
    const rowFirst: number[] = [];
    const rowLast: number[] = [];

    let rowIndex: number = 0;
    let rowStartItem: number = 0;
    let x: number = 0;
    let y: number = 0;

    for (let i: number = 0; i < count; i++) {
      const itemSpan: number = expandedCandidateSpanForLabel(labels[i], safeColumns);
      // 长句独占整行（6 列=整行宽）；其余按跨度乘基础列宽。
      const requested: number = itemSpan >= safeColumns
        ? safeFullWidth
        : Math.min(itemSpan * minCell, safeFullWidth);
      // 当前行剩余宽度放不下该格时整格换行，绝不跨行撕裂。
      if (x > 0 && x + requested > safeFullWidth + GRID_EPSILON) {
        rowTop.push(y);
        rowHeight.push(fixedLineHeight);
        rowFirst.push(rowStartItem);
        rowLast.push(i);
        y += fixedLineHeight;
        rowIndex += 1;
        rowStartItem = i;
        x = 0;
      }
      const cellWidth: number = Math.min(requested, Math.max(0, safeFullWidth - x));
      row.push(rowIndex);
      left.push(x);
      width.push(cellWidth);
      span.push(itemSpan);
      lines.push(1);
      x += cellWidth;
      if (x >= safeFullWidth - GRID_EPSILON) {
        rowTop.push(y);
        rowHeight.push(fixedLineHeight);
        rowFirst.push(rowStartItem);
        rowLast.push(i + 1);
        y += fixedLineHeight;
        rowIndex += 1;
        rowStartItem = i + 1;
        x = 0;
      }
    }
    if (rowStartItem < count) {
      // 收尾未写满的尾行。
      rowTop.push(y);
      rowHeight.push(fixedLineHeight);
      rowFirst.push(rowStartItem);
      rowLast.push(count);
    }

    return new ImeExpandedGridLayout(
      count,
      safeColumns,
      safeFullWidth,
      minCell,
      fixedLineHeight,
      left,
      width,
      row,
      span,
      lines,
      rowTop,
      rowHeight,
      rowFirst,
      rowLast,
    );
  }

  /** 与 `[top, bottom)` 相交的连续行区间 `[rowStart, rowEnd)`。 */
  visibleRows(top: number, bottom: number): ImeExpandedItemRange {
    const empty: ImeExpandedItemRange = { start: 0, end: 0 };
    const rows: number = this.rowHeight.length;
    if (this.count <= 0 || rows === 0) {
      return empty;
    }
    const topVp: number = Number.isFinite(top) ? top : 0;
    const bottomVp: number = Number.isFinite(bottom) ? bottom : 0;
    if (bottomVp <= topVp) {
      return empty;
    }
    // 二分找到第一条底边越过 top 的行。
    let lo: number = 0;
    let hi: number = rows;
    while (lo < hi) {
      const mid: number = Math.floor((lo + hi) / 2);
      if (this.rowTop[mid] + this.rowHeight[mid] <= topVp) {
        lo = mid + 1;
      } else {
        hi = mid;
      }
    }
    if (lo >= rows) {
      return empty;
    }
    let end: number = lo;
    while (end < rows && this.rowTop[end] < bottomVp) {
      end++;
    }
    if (end <= lo) {
      return empty;
    }
    const range: ImeExpandedItemRange = { start: lo, end: end };
    return range;
  }

  /**
   * 与 `[top, bottom)` 相交的连续候选区间 `[start, end)`（end 为开区间），
   * 供 LazyForEach/Grid 仅渲染可见项。空区间为 `{ start: 0, end: 0 }`。
   */
  visible(top: number, bottom: number): ImeExpandedItemRange {
    const rows: ImeExpandedItemRange = this.visibleRows(top, bottom);
    if (rows.end <= rows.start) {
      return { start: 0, end: 0 };
    }
    const startItem: number = this.rowFirst[rows.start];
    const endItem: number = this.rowLast[rows.end - 1];
    const range: ImeExpandedItemRange = { start: startItem, end: endItem };
    return range;
  }

  /** 指定行的候选区间 `[start, end)`；越界行返回空区间。 */
  rowItemRange(rowIndex: number): ImeExpandedItemRange {
    if (!Number.isFinite(rowIndex) || rowIndex < 0 || rowIndex >= this.rowHeight.length) {
      return { start: 0, end: 0 };
    }
    const index: number = Math.floor(rowIndex);
    const range: ImeExpandedItemRange = {
      start: this.rowFirst[index],
      end: this.rowLast[index],
    };
    return range;
  }
}

/**
 * 环形候选槽窗口（镜像安卓 ImeExpandedWindow）：重叠格保留各自的 View
 * 与绝对 y。`position(slot)` 把任意槽位映射到 `[start, end)` 内。
 */
export class ImeExpandedWindow {
  readonly start: number;
  readonly end: number;
  readonly height: number;

  constructor(start: number, end: number, height: number) {
    const safeStart: number = Number.isFinite(start) ? Math.floor(start) : 0;
    const safeEnd: number = Number.isFinite(end) ? Math.floor(end) : safeStart;
    this.start = safeStart;
    this.end = Math.max(safeStart, safeEnd);
    this.height = Number.isFinite(height) && height > 0 ? height : 0;
  }

  /** 窗口槽位数量。 */
  get size(): number {
    return this.end - this.start;
  }

  /** 窗口是否没有槽位。 */
  get isEmpty(): boolean {
    return this.end <= this.start;
  }

  /** 把任意槽位号环形映射到 `[start, end)`；空窗口回退到 [start]。 */
  position(slot: number): number {
    const span: number = this.size;
    if (span <= 0) {
      return this.start;
    }
    const raw: number = Number.isFinite(slot) ? Math.floor(slot) : this.start;
    const offset: number = ((raw - this.start) % span + span) % span;
    return this.start + offset;
  }
}

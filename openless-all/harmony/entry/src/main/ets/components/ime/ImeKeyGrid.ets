/**
 * ImeKeyGrid —— T19 加权键网格（HarmonyOS ArkUI）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - ImeTypingPanel.kt `KeyGrid`（L2701+）：按 weight 分配列宽，4 行设计高
 *   [156,158,158,156] / 其他 156，按键边距 max(5,h/24) 上限 h/8，水平键隙
 *   字母层 3.5 / 其他 3 且不超过 w/40；A-L 第二行外半键内缩 0.5；分体形态
 *   中央缝宽 w/7、左右半区各自权重分配、外半键内缩 0.5 而中缝贴齐；数字层
 *   走 ImeNumericGeometry 五列归一化几何；每个 Cell 同时输出 visual/base 盒、
 *   letter 与 cluster，供 T04/T22 命中场与手势仲裁消费。
 * - ImeFiveColumnBoard（L31-118）：5 列 4 行、可选列权重、rowSpan 合并格、
 *   行高 h/4、键间隙 max(3,w/150)、分体时外列 25% 额外内缩。
 * - ImeTypingPanel.setExperimentalT9（L1163-1385）：
 *   * 普通九键：5 列权重 [1.05,0.9667,0.9667,0.9667,1.05]，左列 4 个标点合并
 *     在 3 行高白条内 + 底行 符号；中列 2-9 九键组 + 空格；右列 ⌫/重输/回车
 *     (rowSpan=2)。
 *   * 分体拇指九键：5 列权重 [0.85,2.4,0.95,2.4,1.0]——左列 4 标点合并条 +
 *     符号；中间两列是 3×4 数字盘与九键组（空格组）盘；中央列是 ⇄互换 透明键；
 *     右列 ⌫ / 清空 / 换行(2 行高)；**互换只交换中间数字盘与九键空格组盘**，
 *     左右轨与中央互换键保持不动。
 *   * 分体数字键：`t9-digit-*` 使用明确白底（#FFFFFFFF）与深色字，独立于暗色
 *     主题的 palette.key；右侧九键盘底行 空格 / 。 / 表情 三列对齐；左侧
 *     数字盘底行 中/EN / 🌐 / 0 三列对齐，左轨底行保留 符号。
 * - ImeTypingPanel.splitLayout（L1069-1098）：26 键分体在中央缝复制 G/V，
 *   拆分 Space，并把 Shift（或分词）与退格的权重降为 1。
 * - ImeNumericGeometry.kt：运算符 + - * / 占左列上 3 行均分 4 份，1-9 为
 *   3×3，⌫/@/. 占右列四分之一，底行 5 列均分。
 * - ImeDynamicHitField.kt：本文件不保留文本/轨迹，仅输出不可变 Cell 几何
 *   （id/visual/base/letter/cluster），语义命中场由 T04/T22 负责。
 *
 * 交互契约：
 * - UI 导航键（`mode_numbers`、t9-system、t9-swap）不提交文本：swap 由本组件
 *   内部切换，system 走独立回调/宿主路由；
 * - 多指、Cancel、窗口拆卸、布局/形态/语言输入变化都会取消当前交互并清空
 *   按压视觉；
 * - 原始触摸事件（含 grid 本地坐标、pointerId、时间戳）通过 onRawTouch 上抛
 *   T04/T22；同时保留干净点按的 onKeyTap 通道供宿主按需接线；
 * - 阻塞（blocked）态整体 α0.4 且不响应按下/提交（T30 笔画禁用复用）。
 *
 * ArkTS 类型安全：所有字段/参数/返回值显式类型；无 any、无 bitwise、无引擎
 * 或存储依赖；所有几何值单位为 vp（安卓 dp 1:1）。
 */

import {
  ImeKeyAction,
  ImeKeyActionKind,
  ImeKeySpec,
  ImeKeyboardForm,
  ImeKeyboardLayer,
  ImeLetterCase
} from './ImeKeyboardModel';
import {
  ImePalette,
  imeKeyRadius,
  imePaletteBorder,
  imePaletteIsDark,
  imePaletteSecondaryLabel,
  imePaletteShadow,
  resolveImePalette
} from './ImeThemeTokens';
import {
  IME_FIVE_ROW_COUNT,
  IME_KEY_FONT_DEFAULT_SIZE,
  IME_ROW_DESIGN_HEIGHT_SINGLE,
  IME_ROW_DESIGN_HEIGHTS,
  IME_SPLIT_HALF_KEY_INSET,
  IME_T9_NORMAL_COLUMN_WEIGHTS,
  IME_T9_SPLIT_COLUMN_WEIGHTS,
  IME_T9_SPLIT_OUTER_INSET,
  fiveColumnGapVp,
  horizontalGapVp,
  keyEdgeInsetVp,
  keyFontScale,
  keyGapVp,
  rowHeight,
  rowTop,
  splitGapVp
} from './ImeMetricsModel';

/* ------------------------------------------------------------------ */
/* 常量（安卓 dp → 鸿蒙 vp 1:1 / 语义色）                               */
/* ------------------------------------------------------------------ */

/** 分体九键数字键：白底（独立于暗色主题 key）。 */
export const IME_KEY_GRID_WHITE_DIGIT_FILL: number = 0xFFFFFFFF;
/** 分体九键数字键按下态（浅灰）。 */
export const IME_KEY_GRID_WHITE_DIGIT_PRESSED_FILL: number = 0xFFE3E5EA;
/** 分体九键数字键主字色。 */
export const IME_KEY_GRID_WHITE_DIGIT_LABEL: number = 0xE6000000;
/** 分体九键数字键副字色。 */
export const IME_KEY_GRID_WHITE_DIGIT_SECONDARY: number = 0x99000000;
/** 分体九键数字键描边。 */
export const IME_KEY_GRID_WHITE_DIGIT_BORDER: number = 0x1F000000;
/** 透明占位色（ARGB）。 */
export const IME_KEY_GRID_TRANSPARENT: number = 0x00000000;

/** T9 九键组（对齐 ImeChineseCodes.groups）。 */
export const IME_T9_GROUPS: string[] = ['ABC', 'DEF', 'GHI', 'JKL', 'MNO', 'PQRS', 'TUV', 'WXYZ'];
/** T9 左侧合并标点条（自上而下，对齐 setExperimentalT9 的 left rail）。 */
export const IME_T9_RAIL_MARKS: string[] = ['，', '。', '？', '！'];
/** 分体九键内部边距（LinearLayout margin dp(1)）。 */
export const IME_T9_SPLIT_INNER_PAD_VP: number = 1;
/** 分体九键内部键隙（左右各 1vp margin 合成 2vp）。 */
export const IME_T9_SPLIT_INNER_GAP_VP: number = 2;
/** 中央互换键最小宽。 */
export const IME_T9_SWAP_MIN_WIDTH_VP: number = 12;
/** 中央互换键最小高。 */
export const IME_T9_SWAP_MIN_HEIGHT_VP: number = 40;
/** 中央互换键最大高。 */
export const IME_T9_SWAP_MAX_HEIGHT_VP: number = 96;
/** 中央互换键高度占面板高比例。 */
export const IME_T9_SWAP_HEIGHT_RATIO: number = 0.26;

/* ------------------------------------------------------------------ */
/* 枚举 / 外部类型                                                     */
/* ------------------------------------------------------------------ */

/** 键网格布局模式。 */
export enum ImeKeyGridMode {
  /** 加权行网格：26 键 / 数字层（自动识别）/ 符号页 / 笔画自定义行。 */
  Weighted = 'weighted',
  /** 普通九键（5 列盘）。 */
  T9Normal = 't9_normal',
  /** 分体拇指九键（5 列嵌套盘，可互换中间两列）。 */
  T9Split = 't9_split',
  /** 自定义五列盘（T30 笔画 rowSpan 合并格复用）。 */
  FiveColumn = 'five_column'
}

/** 单元格视觉类型（供 T18 键帽/主题解析使用）。 */
export enum ImeKeyCellTone {
  Normal = 'normal',
  Auxiliary = 'auxiliary',
  Enter = 'enter',
  /** 分体九键白底数字键。 */
  Digit = 'digit',
  /** 九键左侧标点条标记。 */
  Rail = 'rail',
  /** 分体九键中央 ⇄互换 透明键。 */
  Swap = 'swap'
}

/** 原始触摸相位（上抛 T04）。 */
export enum ImeKeyTouchPhase {
  Down = 'down',
  Move = 'move',
  Up = 'up',
  Cancel = 'cancel'
}

/** 上抛给 T04/T22 的原始触摸样本（vp 坐标，相对网格左上角）。 */
export interface ImeKeyGridTouchSample {
  readonly phase: ImeKeyTouchPhase;
  readonly cellId: string;
  readonly pointerId: number;
  readonly x: number;
  readonly y: number;
  readonly timeMs: number;
  readonly spec: ImeKeySpec;
  readonly reason: string;
}

/* ------------------------------------------------------------------ */
/* 几何 / 单元格 / 布局结果                                            */
/* ------------------------------------------------------------------ */

/** 轴对齐矩形盒（vp）。 */
export class ImeGridBox {
  readonly left: number;
  readonly top: number;
  readonly right: number;
  readonly bottom: number;

  constructor(left: number, top: number, right: number, bottom: number) {
    this.left = left;
    this.top = top;
    this.right = right;
    this.bottom = bottom;
  }

  width(): number {
    return this.right - this.left;
  }

  height(): number {
    return this.bottom - this.top;
  }

  contains(x: number, y: number): boolean {
    return x >= this.left && x < this.right && y >= this.top && y < this.bottom;
  }
}

/** 单个键格：几何 + 语义 + 命中场兼容字段。 */
export class ImeKeyGridCell {
  readonly spec: ImeKeySpec;
  readonly id: string;
  readonly left: number;
  readonly top: number;
  readonly width: number;
  readonly height: number;
  /** 命中基础盒（对齐 ImeDynamicHitField.Cell.base）。 */
  readonly base: ImeGridBox;
  readonly row: number;
  readonly col: number;
  readonly rowSpan: number;
  readonly colSpan: number;
  readonly tone: ImeKeyCellTone;
  /** 是否数字层归一化几何。 */
  readonly numeric: boolean;
  /** 是否可参与拼音滑行/字母命中的单字母键。 */
  readonly letter: boolean;
  /** 分体左右半区（0 左 / 1 右）。 */
  readonly cluster: number;

  constructor(
    spec: ImeKeySpec,
    left: number,
    top: number,
    width: number,
    height: number,
    base: ImeGridBox,
    row: number = 0,
    col: number = 0,
    rowSpan: number = 1,
    colSpan: number = 1,
    tone: ImeKeyCellTone = ImeKeyCellTone.Normal,
    numeric: boolean = false,
    letter: boolean = false,
    cluster: number = 0
  ) {
    this.spec = spec;
    this.id = spec.id;
    this.left = left;
    this.top = top;
    this.width = width;
    this.height = height;
    this.base = base;
    this.row = row;
    this.col = col;
    this.rowSpan = rowSpan;
    this.colSpan = colSpan;
    this.tone = tone;
    this.numeric = numeric;
    this.letter = letter;
    this.cluster = cluster;
  }

  right(): number {
    return this.left + this.width;
  }

  bottom(): number {
    return this.top + this.height;
  }

  contains(x: number, y: number): boolean {
    return x >= this.left && x < this.left + this.width && y >= this.top && y < this.top + this.height;
  }

  /** 用于 ForEach 稳定键的可读几何签名。 */
  renderKey(): string {
    return this.id + ':' + this.left.toFixed(2) + ',' + this.top.toFixed(2) + ',' +
      this.width.toFixed(2) + ',' + this.height.toFixed(2);
  }
}

/** 不可变布局结果。 */
export class ImeKeyGridLayout {
  readonly cells: ImeKeyGridCell[];
  readonly width: number;
  readonly height: number;
  readonly mode: ImeKeyGridMode;
  readonly revision: number;

  constructor(
    cells: ImeKeyGridCell[],
    width: number,
    height: number,
    mode: ImeKeyGridMode,
    revision: number
  ) {
    this.cells = cells;
    this.width = width;
    this.height = height;
    this.mode = mode;
    this.revision = revision;
  }

  find(id: string): ImeKeyGridCell | undefined {
    for (let i: number = 0; i < this.cells.length; i++) {
      if (this.cells[i].id === id) {
        return this.cells[i];
      }
    }
    return undefined;
  }

  cellAt(x: number, y: number): ImeKeyGridCell | undefined {
    for (let i: number = 0; i < this.cells.length; i++) {
      if (this.cells[i].base.contains(x, y)) {
        return this.cells[i];
      }
    }
    return undefined;
  }

  letterCellAt(x: number, y: number): ImeKeyGridCell | undefined {
    for (let i: number = 0; i < this.cells.length; i++) {
      if (this.cells[i].letter && this.cells[i].base.contains(x, y)) {
        return this.cells[i];
      }
    }
    return undefined;
  }
}

/** 五列盘槽位（col/row 从 0 开始，rowSpan 支持跨行合并）。 */
export class ImeFiveColumnSlot {
  readonly spec: ImeKeySpec;
  readonly col: number;
  readonly row: number;
  readonly rowSpan: number;

  constructor(spec: ImeKeySpec, col: number, row: number, rowSpan: number = 1) {
    this.spec = spec;
    this.col = col;
    this.row = row;
    this.rowSpan = rowSpan;
  }
}

/** 加权行布局选项。 */
export interface ImeWeightedLayoutOptions {
  /** 第二行（A-L）是否半键内缩（字母层传 true）。 */
  readonly inset: boolean;
  /** 分体形态（中央缝 w/7 + 左右半区）。 */
  readonly split: boolean;
  /** 是否字母层（水平键隙 3.5 而非 3）。 */
  readonly letters: boolean;
}

/** 默认断言加权选项。 */
export function defaultImeWeightedLayoutOptions(): ImeWeightedLayoutOptions {
  return { inset: true, split: false, letters: true };
}

/* ------------------------------------------------------------------ */
/* 纯几何辅助                                                          */
/* ------------------------------------------------------------------ */

let layoutSerial: number = 0;

function nextLayoutRevision(): number {
  layoutSerial += 1;
  return layoutSerial;
}

function finiteNumber(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

function positiveNumber(value: number, fallback: number): number {
  const v: number = finiteNumber(value, fallback);
  return v > 0 ? v : fallback;
}

function nonNegative(value: number): number {
  const v: number = finiteNumber(value, 0);
  return v > 0 ? v : 0;
}

function weightOf(spec: ImeKeySpec): number {
  const w: number = spec.weight;
  return Number.isFinite(w) && w > 0 ? w : 1;
}

function isDigitChar(ch: string): boolean {
  if (ch.length !== 1) {
    return false;
  }
  const code: number = ch.charCodeAt(0);
  return code >= 48 && code <= 57;
}

function isLetterSpec(spec: ImeKeySpec): boolean {
  if (spec.action.kind !== ImeKeyActionKind.Text) {
    return false;
  }
  const value: string = spec.action.value.toLowerCase();
  if (value.length !== 1) {
    return false;
  }
  const code: number = value.charCodeAt(0);
  return code >= 97 && code <= 122;
}

function toneForSpec(spec: ImeKeySpec, numeric: boolean): ImeKeyCellTone {
  if (numeric) {
    return spec.action.kind === ImeKeyActionKind.Enter ? ImeKeyCellTone.Enter : ImeKeyCellTone.Normal;
  }
  if (spec.action.kind === ImeKeyActionKind.Enter) {
    return ImeKeyCellTone.Enter;
  }
  if (spec.auxiliary) {
    return ImeKeyCellTone.Auxiliary;
  }
  return ImeKeyCellTone.Normal;
}

/* ------------------------------------------------------------------ */
/* 加权行布局（KeyGrid 等价）                                           */
/* ------------------------------------------------------------------ */

/** 是否为数字层（出现 number_0 即走 ImeNumericGeometry 归一化几何）。 */
export function isImeNumericRows(rows: ImeKeySpec[][]): boolean {
  for (let r: number = 0; r < rows.length; r++) {
    for (let c: number = 0; c < rows[r].length; c++) {
      if (rows[r][c].id === 'number_0') {
        return true;
      }
    }
  }
  return false;
}

/** 26 键分体布局：中央复制 G/V、拆分 Space、Shift/退格权重降为 1。 */
export function splitImeLetterRows(rows: ImeKeySpec[][]): ImeKeySpec[][] {
  const result: ImeKeySpec[][] = [];
  for (let r: number = 0; r < rows.length; r++) {
    const row: ImeKeySpec[] = rows[r];
    let gIndex: number = -1;
    let vIndex: number = -1;
    let spaceIndex: number = -1;
    for (let i: number = 0; i < row.length; i++) {
      const spec: ImeKeySpec = row[i];
      if (spec.id === 'letters_r2_c5') {
        gIndex = i;
      }
      if (spec.id === 'letters_r3_c4') {
        vIndex = i;
      }
      if (spec.id === 'space' && spec.action.kind === ImeKeyActionKind.Space) {
        spaceIndex = i;
      }
    }
    const next: ImeKeySpec[] = [];
    if (gIndex >= 0) {
      for (let i: number = 0; i < row.length; i++) {
        const spec: ImeKeySpec = row[i];
        next.push(spec);
        if (i === gIndex) {
          next.push(new ImeKeySpec('letters_r2_g_right', spec.label, spec.action, spec.weight,
            spec.secondary, spec.auxiliary, spec.shiftCase));
        }
      }
    } else if (vIndex >= 0) {
      let shiftIndex: number = -1;
      for (let i: number = 0; i < row.length; i++) {
        if (row[i].id === 'shift' || row[i].id === 'syllable_separator') {
          shiftIndex = i;
        }
      }
      const adjusted: ImeKeySpec[] = [];
      for (let i: number = 0; i < row.length; i++) {
        const spec: ImeKeySpec = row[i];
        if (i === shiftIndex) {
          adjusted.push(spec.withWeight(1));
        } else if (spec.action.kind === ImeKeyActionKind.Backspace) {
          adjusted.push(spec.withWeight(1));
        } else {
          adjusted.push(spec);
        }
      }
      for (let i: number = 0; i < adjusted.length; i++) {
        const spec: ImeKeySpec = adjusted[i];
        next.push(spec);
        if (i === vIndex) {
          next.push(new ImeKeySpec('letters_r3_v_right', spec.label, spec.action, spec.weight,
            spec.secondary, spec.auxiliary, spec.shiftCase));
        }
      }
    } else if (spaceIndex >= 0) {
      for (let i: number = 0; i < row.length; i++) {
        const spec: ImeKeySpec = row[i];
        next.push(spec);
        if (i === spaceIndex) {
          next.push(new ImeKeySpec('space_right', spec.label, spec.action, spec.weight,
            spec.secondary, spec.auxiliary, spec.shiftCase));
        }
      }
    } else {
      for (let i: number = 0; i < row.length; i++) {
        next.push(row[i]);
      }
    }
    result.push(next);
  }
  return result;
}

/**
 * 加权行网格（26 键 / 符号页 / 笔画自定义行）。
 * 行高采用安卓设计高 [156,158,158,156]（恰好 4 行）或 156；列宽按 weight；
 * 第二行 A-L（或顶部数字行存在时的下一行）可外半键内缩；分体形态按中线分成
 * 左右半区并留出 w/7 中央缝。
 */
export function layoutImeWeightedRows(
  rows: ImeKeySpec[][],
  width: number,
  height: number,
  options: ImeWeightedLayoutOptions
): ImeKeyGridLayout {
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  if (w <= 0 || h <= 0 || rows.length === 0) {
    return new ImeKeyGridLayout([], w, h, ImeKeyGridMode.Weighted, nextLayoutRevision());
  }

  const rowCount: number = rows.length;
  const heights: number[] = [];
  for (let i: number = 0; i < rowCount; i++) {
    heights.push(rowCount === 4 ? IME_ROW_DESIGN_HEIGHTS[i] : IME_ROW_DESIGN_HEIGHT_SINGLE);
  }
  let designTotal: number = 0;
  for (let i: number = 0; i < heights.length; i++) {
    designTotal += heights[i];
  }
  const verticalScale: number = designTotal > 0 ? h / designTotal : 1;
  const edgeInset: number = keyEdgeInsetVp(w);
  const splitGap: number = options.split ? splitGapVp(w) : 0;
  const usableWidth: number = Math.max(0, w - splitGap - 2 * edgeInset);
  const gap: number = horizontalGapVp(w, options.letters);
  const firstRow: ImeKeySpec[] = rows[0];
  const secondRowIndex: number = firstRow.length > 0 && firstRow[0].id.startsWith('top_number_') ? 2 : 1;

  const cells: ImeKeyGridCell[] = [];
  let startDesign: number = 0;
  for (let r: number = 0; r < rowCount; r++) {
    const row: ImeKeySpec[] = rows[r];
    const rowDesign: number = heights[r];
    const keyTop: number = rowTop(startDesign, verticalScale);
    const keyHeight: number = Math.max(1, rowHeight(startDesign, rowDesign, verticalScale));
    const rowTopBand: number = startDesign * verticalScale;
    const rowBottomBand: number = (startDesign + rowDesign) * verticalScale;
    if (row.length > 0) {
      const rowLefts: number[] = [];
      const rowWidths: number[] = [];
      if (options.split) {
        const splitIndex: number = Math.floor(row.length / 2);
        const insetExtra: number = options.inset && r === secondRowIndex ? IME_SPLIT_HALF_KEY_INSET : 0;
        let leftWeight: number = 0;
        let rightWeight: number = 0;
        for (let c: number = 0; c < splitIndex; c++) {
          leftWeight += weightOf(row[c]);
        }
        for (let c: number = splitIndex; c < row.length; c++) {
          rightWeight += weightOf(row[c]);
        }
        const leftSum: number = Math.max(0.001, leftWeight) + insetExtra;
        const rightSum: number = Math.max(0.001, rightWeight) + insetExtra;
        const half: number = usableWidth / 2;
        const unitLeft: number = half / leftSum;
        const unitRight: number = half / rightSum;
        let xLeft: number = edgeInset + (insetExtra > 0 ? unitLeft * IME_SPLIT_HALF_KEY_INSET : 0);
        let xRight: number = edgeInset + half + splitGap;
        for (let c: number = 0; c < row.length; c++) {
          const weight: number = weightOf(row[c]);
          const unit: number = c < splitIndex ? unitLeft : unitRight;
          const start: number = c < splitIndex ? xLeft : xRight;
          const keyWidth: number = Math.max(1, Math.floor(unit * weight - gap));
          const keyLeft: number = Math.floor(start + gap / 2);
          rowLefts.push(keyLeft);
          rowWidths.push(keyWidth);
          if (c < splitIndex) {
            xLeft += unit * weight;
          } else {
            xRight += unit * weight;
          }
        }
      } else {
        const inset: boolean = options.inset && r === secondRowIndex;
        let rowWeight: number = 0;
        for (let c: number = 0; c < row.length; c++) {
          rowWeight += weightOf(row[c]);
        }
        const unit: number = usableWidth / (Math.max(0.001, rowWeight) + (inset ? 1 : 0));
        let x: number = edgeInset + (inset ? unit / 2 : 0);
        for (let c: number = 0; c < row.length; c++) {
          const weight: number = weightOf(row[c]);
          const keyWidth: number = Math.max(1, Math.floor(unit * weight - gap));
          const keyLeft: number = Math.floor(x + gap / 2);
          rowLefts.push(keyLeft);
          rowWidths.push(keyWidth);
          x += unit * weight;
        }
      }
      const splitIndexForCluster: number = options.split ? Math.floor(row.length / 2) : -1;
      for (let c: number = 0; c < row.length; c++) {
        const spec: ImeKeySpec = row[c];
        const keyLeft: number = rowLefts[c];
        const keyWidth: number = rowWidths[c];
        const keyRight: number = keyLeft + keyWidth;
        const splitRight: boolean = splitGap > 0 && c === splitIndexForCluster;
        const splitLeft: boolean = splitGap > 0 && c === splitIndexForCluster - 1;
        let baseLeft: number;
        if (splitRight) {
          baseLeft = keyLeft;
        } else if (c === 0) {
          baseLeft = 0;
        } else {
          baseLeft = (rowLefts[c - 1] + rowWidths[c - 1] + keyLeft) / 2;
        }
        let baseRight: number;
        if (splitLeft) {
          baseRight = keyRight;
        } else if (c === row.length - 1) {
          baseRight = w;
        } else {
          baseRight = (keyRight + rowLefts[c + 1]) / 2;
        }
        if (baseRight < baseLeft + 0.001) {
          baseRight = baseLeft + 0.001;
        }
        const base: ImeGridBox = new ImeGridBox(baseLeft, rowTopBand, baseRight, rowBottomBand);
        const cluster: number = options.split && splitGap > 0 && c >= splitIndexForCluster ? 1 : 0;
        cells.push(new ImeKeyGridCell(
          spec,
          keyLeft,
          keyTop,
          keyWidth,
          keyHeight,
          base,
          r,
          c,
          1,
          1,
          toneForSpec(spec, false),
          false,
          isLetterSpec(spec),
          cluster
        ));
      }
    }
    startDesign += rowDesign;
  }
  return new ImeKeyGridLayout(cells, w, h, ImeKeyGridMode.Weighted, nextLayoutRevision());
}

/* ------------------------------------------------------------------ */
/* 数字层归一化布局（ImeNumericGeometry 等价）                          */
/* ------------------------------------------------------------------ */

/** 数字层 5 列归一化布局：+ - * / 左列四分，1-9 为 3×3，⌫/@/. 右列四分，底行 5 列。 */
export function layoutImeNumericRows(rows: ImeKeySpec[][], width: number, height: number): ImeKeyGridLayout {
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  if (w <= 0 || h <= 0 || rows.length === 0) {
    return new ImeKeyGridLayout([], w, h, ImeKeyGridMode.Weighted, nextLayoutRevision());
  }
  const boxes: Map<string, ImeGridBox> = new Map<string, ImeGridBox>();
  const colW: number = w / 5;
  const operators: string[] = ['+', '-', '*', '/'];
  for (let i: number = 0; i < operators.length; i++) {
    const top: number = h * 0.1875 * i;
    const bottom: number = h * 0.1875 * (i + 1);
    boxes.set('numeric_symbol_' + operators[i], new ImeGridBox(0, top, colW, bottom));
  }
  for (let n: number = 1; n <= 9; n++) {
    const idx: number = n - 1;
    const row: number = Math.floor(idx / 3);
    const col: number = (idx % 3) + 1;
    boxes.set('number_' + n.toString(), new ImeGridBox(
      col * colW,
      h * 0.25 * row,
      (col + 1) * colW,
      h * 0.25 * (row + 1)
    ));
  }
  const rightIds: string[] = ['backspace', 'numeric_symbol_@', 'numeric_symbol_.'];
  for (let i: number = 0; i < rightIds.length; i++) {
    boxes.set(rightIds[i], new ImeGridBox(4 * colW, h * 0.25 * i, 5 * colW, h * 0.25 * (i + 1)));
  }
  const bottomRow: ImeKeySpec[] = rows[rows.length - 1];
  for (let c: number = 0; c < bottomRow.length; c++) {
    boxes.set(bottomRow[c].id, new ImeGridBox(c * colW, h * 0.75, (c + 1) * colW, h));
  }

  const gap: number = keyGapVp(w);
  const cells: ImeKeyGridCell[] = [];
  for (let r: number = 0; r < rows.length; r++) {
    for (let c: number = 0; c < rows[r].length; c++) {
      const spec: ImeKeySpec = rows[r][c];
      const raw: ImeGridBox | undefined = boxes.get(spec.id);
      if (raw === undefined) {
        continue;
      }
      const keyLeft: number = Math.floor(raw.left + gap / 2);
      const keyTop: number = Math.floor(raw.top + gap / 2);
      const keyWidth: number = Math.max(1, Math.floor(raw.width() - gap));
      const keyHeight: number = Math.max(1, Math.floor(raw.height() - gap));
      const base: ImeGridBox = new ImeGridBox(raw.left, raw.top, raw.right, raw.bottom);
      cells.push(new ImeKeyGridCell(
        spec,
        keyLeft,
        keyTop,
        keyWidth,
        keyHeight,
        base,
        r,
        c,
        1,
        1,
        toneForSpec(spec, true),
        true,
        false,
        0
      ));
    }
  }
  return new ImeKeyGridLayout(cells, w, h, ImeKeyGridMode.Weighted, nextLayoutRevision());
}

/** 自动分流：数字层走归一化几何，其他走加权行。 */
export function layoutImeRows(
  rows: ImeKeySpec[][],
  width: number,
  height: number,
  options: ImeWeightedLayoutOptions
): ImeKeyGridLayout {
  if (isImeNumericRows(rows)) {
    return layoutImeNumericRows(rows, width, height);
  }
  return layoutImeWeightedRows(rows, width, height, options);
}

/* ------------------------------------------------------------------ */
/* 五列盘布局（ImeFiveColumnBoard 等价）                                */
/* ------------------------------------------------------------------ */

/**
 * 5 列 × 4 行盘：支持可选列权重、rowSpan 合并格与分体行外半键内缩。
 * 键隙 max(3, w/150)，行高 h/4；合并格高度按 unitH * rowSpan - gap。
 */
export function layoutImeFiveColumnBoard(
  slots: ImeFiveColumnSlot[],
  width: number,
  height: number,
  columnWeights?: number[],
  splitInsetRows?: boolean[]
): ImeKeyGridLayout {
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  if (w <= 0 || h <= 0 || slots.length === 0) {
    return new ImeKeyGridLayout([], w, h, ImeKeyGridMode.FiveColumn, nextLayoutRevision());
  }
  const weights: number[] = [];
  let weightTotal: number = 0;
  for (let col: number = 0; col < 5; col++) {
    let wt: number = 1;
    if (columnWeights !== undefined && col < columnWeights.length) {
      const raw: number = columnWeights[col];
      if (Number.isFinite(raw) && raw > 0) {
        wt = raw;
      }
    }
    weights.push(wt);
    weightTotal += wt;
  }
  if (!(weightTotal > 0)) {
    weightTotal = 5;
  }
  const colLefts: number[] = [0, 0, 0, 0, 0];
  const colWidths: number[] = [0, 0, 0, 0, 0];
  let acc: number = 0;
  for (let col: number = 0; col < 5; col++) {
    const cw: number = w * weights[col] / weightTotal;
    colLefts[col] = acc;
    colWidths[col] = cw;
    acc += cw;
  }
  const gap: number = fiveColumnGapVp(w);
  const unitH: number = h / IME_FIVE_ROW_COUNT;
  const cells: ImeKeyGridCell[] = [];
  for (let s: number = 0; s < slots.length; s++) {
    const slot: ImeFiveColumnSlot = slots[s];
    if (!Number.isFinite(slot.col) || slot.col < 0 || slot.col >= 5) {
      continue;
    }
    if (!Number.isFinite(slot.row) || slot.row < 0) {
      continue;
    }
    const col: number = Math.floor(slot.col);
    const row: number = Math.floor(slot.row);
    const rowSpan: number = Number.isFinite(slot.rowSpan) && slot.rowSpan >= 1 ? Math.floor(slot.rowSpan) : 1;
    const colW: number = colWidths[col];
    const colLeft: number = colLefts[col];
    const colRight: number = colLeft + colW;
    let insetW: number = 0;
    if (splitInsetRows !== undefined && row < splitInsetRows.length && splitInsetRows[row] === true) {
      if (col === 0 || col === 1 || col === 3 || col === 4) {
        insetW = colW * IME_T9_SPLIT_OUTER_INSET;
      }
    }
    let left: number = Math.floor(colLeft + gap / 2 + ((col === 0 || col === 1) ? insetW : 0));
    let right: number = Math.floor(colRight - gap / 2 - ((col === 4 || col === 3) ? insetW : 0));
    if (right < left + 1) {
      right = left + 1;
    }
    const top: number = Math.floor(row * unitH + gap / 2);
    let bottom: number = Math.floor((row + rowSpan) * unitH - gap / 2);
    if (bottom < top + 1) {
      bottom = top + 1;
    }
    const cellW: number = right - left;
    const cellH: number = bottom - top;
    const box: ImeGridBox = new ImeGridBox(left, top, right, bottom);
    cells.push(new ImeKeyGridCell(
      slot.spec,
      left,
      top,
      cellW,
      cellH,
      box,
      row,
      col,
      rowSpan,
      1,
      toneForSpec(slot.spec, false),
      false,
      isLetterSpec(slot.spec),
      0
    ));
  }
  return new ImeKeyGridLayout(cells, w, h, ImeKeyGridMode.FiveColumn, nextLayoutRevision());
}

/* ------------------------------------------------------------------ */
/* 九键（T9）键规格 / 普通九键 / 分体拇指九键                           */
/* ------------------------------------------------------------------ */

function t9BlockValue(index: number): string {
  if (index <= 0) {
    return '分词';
  }
  const groupIndex: number = index - 1;
  const group: string = groupIndex >= 0 && groupIndex < IME_T9_GROUPS.length ? IME_T9_GROUPS[groupIndex] : '';
  return (index + 1).toString() + ' ' + group;
}

/**
 * 九键 `keyFor(value)`：与安卓 setExperimentalT9 内 keyFor 一一对应。
 * 返回 id `t9-<value lowercase>`、label（去数字前缀/中英切换）、首字符数字副标。
 */
export function buildImeT9KeySpec(value: string, english: boolean): ImeKeySpec {
  const id: string = 't9-' + value.toLowerCase();
  let action: ImeKeyAction;
  if (value === '⌫') {
    action = ImeKeyAction.BACKSPACE;
  } else if (value === '空格') {
    action = ImeKeyAction.SPACE;
  } else if (value === '中/EN' || value === '键盘') {
    action = ImeKeyAction.LANGUAGE;
  } else if (value === '分词') {
    action = ImeKeyAction.text("'");
  } else if (value === '符号' || value === '表情') {
    action = ImeKeyAction.TOGGLE_SYMBOLS;
  } else if (value === '123') {
    action = ImeKeyAction.TOGGLE_NUMBERS;
  } else if (value === '回车' || value === '换行') {
    action = ImeKeyAction.ENTER;
  } else if (value === '重输' || value === '清空') {
    action = ImeKeyAction.text('');
  } else {
    action = ImeKeyAction.text(value.length > 0 ? value.charAt(0) : '');
  }

  let label: string = value;
  if (value === '中/EN') {
    label = english ? '中/EN' : '中/英';
  } else {
    const space: number = value.indexOf(' ');
    if (space >= 0) {
      label = value.substring(space + 1);
    }
  }

  let secondary: string | null = null;
  if (value === '分词') {
    secondary = '1';
  } else if (value === '空格') {
    secondary = '0';
  } else if (value.length > 0 && isDigitChar(value.charAt(0))) {
    secondary = value.charAt(0);
  }

  let auxiliary: boolean = false;
  if (value === '⌫' || value === '重输' || value === '清空' || value === '换行' || value === '表情' ||
    value === '符号' || value === '123' || value === '中/EN' || value === '键盘') {
    auxiliary = true;
  }
  return new ImeKeySpec(id, label, action, 1, secondary, auxiliary);
}

/** 分体数字键（literalDecimal=true，白底由 tone=Digit 呈现）。 */
export function buildImeT9DigitSpec(n: number): ImeKeySpec {
  const value: string = n.toString();
  return new ImeKeySpec('t9-digit-' + value, value, ImeKeyAction.text(value, true), 1, value, false);
}

/** 分体九键左侧底行地球键（切换输入法）。 */
export function buildImeT9SystemSpec(): ImeKeySpec {
  return new ImeKeySpec('t9-system', '🌐', ImeKeyAction.SHOW_KEYBOARD_MODES, 1, null, true);
}

/** 分体九键中央 ⇄互换 键（仅交换中间数字盘与九键空格组盘，不提交文本）。 */
export function buildImeT9SwapSpec(): ImeKeySpec {
  return new ImeKeySpec('t9-swap', '⇄\n互换', ImeKeyAction.SHOW_KEYBOARD_MODES, 1, null, true);
}

/** 分体九键右侧底行标点（英文 "." / 中文 "。"）。 */
export function buildImeT9SplitPunctSpec(mark: string): ImeKeySpec {
  return new ImeKeySpec('t9-split-punct-' + mark, mark, ImeKeyAction.text(mark), 1, null, false);
}

/** 展开左侧 4 个标点标记为一个合并白条内的独立可点格。 */
function createRailCells(
  left: number,
  top: number,
  width: number,
  height: number,
  pad: number,
  gap: number
): ImeKeyGridCell[] {
  const cells: ImeKeyGridCell[] = [];
  const innerW: number = Math.max(1, Math.floor(width - 2 * pad));
  let markH: number = Math.floor((height - 2 * pad - 3 * gap) / 4);
  if (!(markH >= 2)) {
    markH = Math.max(1, Math.floor((height - 2 * pad) / 4));
  }
  const x: number = Math.floor(left + pad);
  for (let i: number = 0; i < IME_T9_RAIL_MARKS.length; i++) {
    const mark: string = IME_T9_RAIL_MARKS[i];
    const spec: ImeKeySpec = new ImeKeySpec(
      't9-punct-rail-' + i.toString(),
      mark,
      ImeKeyAction.text(mark),
      1,
      null,
      false
    );
    const y: number = Math.floor(top + pad + i * (markH + gap));
    const box: ImeGridBox = new ImeGridBox(x, y, x + innerW, y + markH);
    cells.push(new ImeKeyGridCell(
      spec,
      x,
      y,
      innerW,
      markH,
      box,
      0,
      0,
      1,
      1,
      ImeKeyCellTone.Rail,
      false,
      false,
      0
    ));
  }
  return cells;
}

/** 普通九键（5 列盘）：左轨标点+符号，中三列九键组，右轨 ⌫/重输/回车(rowSpan=2)。 */
export function buildImeT9NormalLayout(width: number, height: number, english: boolean): ImeKeyGridLayout {
  const slots: ImeFiveColumnSlot[] = [];
  const placeholder: ImeKeySpec = new ImeKeySpec('t9-rail-placeholder', '', ImeKeyAction.text(''), 1, null, false);
  slots.push(new ImeFiveColumnSlot(placeholder, 0, 0, 3));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('符号', english), 0, 3));

  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(0), english), 1, 0));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(3), english), 1, 1));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(6), english), 1, 2));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('中/EN', english), 1, 3));

  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(1), english), 2, 0));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(4), english), 2, 1));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(7), english), 2, 2));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('空格', english), 2, 3));

  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(2), english), 3, 0));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(5), english), 3, 1));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec(t9BlockValue(8), english), 3, 2));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('123', english), 3, 3));

  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('⌫', english), 4, 0));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('重输', english), 4, 1));
  slots.push(new ImeFiveColumnSlot(buildImeT9KeySpec('回车', english), 4, 2, 2));

  const base: ImeKeyGridLayout = layoutImeFiveColumnBoard(slots, width, height, IME_T9_NORMAL_COLUMN_WEIGHTS);
  let railIndex: number = -1;
  for (let i: number = 0; i < base.cells.length; i++) {
    if (base.cells[i].id === 't9-rail-placeholder') {
      railIndex = i;
      break;
    }
  }
  if (railIndex < 0) {
    return new ImeKeyGridLayout(base.cells, base.width, base.height, ImeKeyGridMode.T9Normal, base.revision);
  }
  const placeholderCell: ImeKeyGridCell = base.cells[railIndex];
  const railCells: ImeKeyGridCell[] = createRailCells(
    placeholderCell.left,
    placeholderCell.top,
    placeholderCell.width,
    placeholderCell.height,
    3,
    2
  );
  const merged: ImeKeyGridCell[] = [];
  for (let i: number = 0; i < base.cells.length; i++) {
    if (i === railIndex) {
      for (let j: number = 0; j < railCells.length; j++) {
        merged.push(railCells[j]);
      }
    } else {
      merged.push(base.cells[i]);
    }
  }
  return new ImeKeyGridLayout(merged, base.width, base.height, ImeKeyGridMode.T9Normal, base.revision);
}

function layoutColumnsInto(weights: number[], width: number, lefts: number[], widths: number[]): void {
  let total: number = 0;
  for (let i: number = 0; i < weights.length; i++) {
    const v: number = weights[i];
    total += Number.isFinite(v) && v > 0 ? v : 1;
  }
  if (!(total > 0)) {
    total = 1;
  }
  let x: number = 0;
  for (let i: number = 0; i < weights.length; i++) {
    const raw: number = weights[i];
    const wt: number = Number.isFinite(raw) && raw > 0 ? raw : 1;
    const w: number = width * wt / total;
    lefts.push(x);
    widths.push(w);
    x += w;
  }
}

function pushSplitCell(
  cells: ImeKeyGridCell[],
  spec: ImeKeySpec,
  left: number,
  top: number,
  width: number,
  height: number,
  row: number,
  col: number,
  tone: ImeKeyCellTone,
  numeric: boolean,
  cluster: number
): void {
  const l: number = Math.floor(left);
  const t: number = Math.floor(top);
  const w: number = Math.max(1, Math.floor(width));
  const h: number = Math.max(1, Math.floor(height));
  const box: ImeGridBox = new ImeGridBox(l, t, l + w, t + h);
  const resolvedTone: ImeKeyCellTone = tone === ImeKeyCellTone.Normal ? toneForSpec(spec, false) : tone;
  cells.push(new ImeKeyGridCell(spec, l, t, w, h, box, row, col, 1, 1, resolvedTone, numeric, false, cluster));
}

/** 分体左侧 3×4 数字盘：1-9 白底数字，底行 中/EN + 🌐 + 0 三列对齐。 */
function appendT9DigitsPad(
  cells: ImeKeyGridCell[],
  colLeft: number,
  colW: number,
  height: number,
  english: boolean
): void {
  const pad: number = IME_T9_SPLIT_INNER_PAD_VP;
  const gap: number = IME_T9_SPLIT_INNER_GAP_VP;
  const keyW: number = (colW - 2 * pad - 2 * gap) / 3;
  const rowH: number = height / 4;
  for (let r: number = 0; r < 4; r++) {
    for (let c: number = 0; c < 3; c++) {
      let spec: ImeKeySpec;
      if (r < 3) {
        spec = buildImeT9DigitSpec(r * 3 + c + 1);
      } else if (c === 0) {
        spec = buildImeT9KeySpec('中/EN', english);
      } else if (c === 1) {
        spec = buildImeT9SystemSpec();
      } else {
        spec = buildImeT9DigitSpec(0);
      }
      const tone: ImeKeyCellTone = (r < 3 || c === 2) ? ImeKeyCellTone.Digit : ImeKeyCellTone.Normal;
      const left: number = colLeft + pad + c * (keyW + gap);
      const top: number = r * rowH + pad;
      pushSplitCell(cells, spec, left, top, keyW, rowH - 2 * pad, r, c, tone, false, 0);
    }
  }
}

/** 分体右侧 3×4 九键组盘：分词/2-9 组，底行 空格 / 。 / 表情 三列对齐。 */
function appendT9PinyinPad(
  cells: ImeKeyGridCell[],
  colLeft: number,
  colW: number,
  height: number,
  english: boolean
): void {
  const pad: number = IME_T9_SPLIT_INNER_PAD_VP;
  const gap: number = IME_T9_SPLIT_INNER_GAP_VP;
  const keyW: number = (colW - 2 * pad - 2 * gap) / 3;
  const rowH: number = height / 4;
  for (let r: number = 0; r < 4; r++) {
    for (let c: number = 0; c < 3; c++) {
      let spec: ImeKeySpec;
      if (r < 3) {
        spec = buildImeT9KeySpec(t9BlockValue(r * 3 + c), english);
      } else if (c === 0) {
        spec = buildImeT9KeySpec('空格', english);
      } else if (c === 1) {
        spec = buildImeT9SplitPunctSpec(english ? '.' : '。');
      } else {
        spec = buildImeT9KeySpec('表情', english);
      }
      const left: number = colLeft + pad + c * (keyW + gap);
      const top: number = r * rowH + pad;
      pushSplitCell(cells, spec, left, top, keyW, rowH - 2 * pad, r, c, ImeKeyCellTone.Normal, false, 0);
    }
  }
}

/** 分体右轨：⌫(1) / 清空(1) / 换行(2) 纵向等权。 */
function appendT9SplitActions(
  cells: ImeKeyGridCell[],
  colLeft: number,
  colW: number,
  height: number,
  english: boolean
): void {
  const values: string[] = ['⌫', '清空', '换行'];
  const weights: number[] = [1, 1, 2];
  const pad: number = IME_T9_SPLIT_INNER_PAD_VP;
  const gap: number = IME_T9_SPLIT_INNER_GAP_VP;
  const count: number = values.length;
  const available: number = Math.max(1, height - 2 * pad - (count - 1) * gap);
  const totalWeight: number = 4;
  let y: number = pad;
  for (let i: number = 0; i < count; i++) {
    const share: number = Math.max(1, Math.floor(available * weights[i] / totalWeight));
    pushSplitCell(
      cells,
      buildImeT9KeySpec(values[i], english),
      colLeft + pad,
      y,
      colW - 2 * pad,
      share,
      i,
      4,
      ImeKeyCellTone.Normal,
      false,
      0
    );
    y += share + gap;
  }
}

/**
 * 分体拇指九键：5 列权重 [0.85,2.4,0.95,2.4,1.0]。
 * - col0：4 标点合并条 + 底行 符号；
 * - col1 / col3：3×4 数字盘与九键组盘，`swapSides=true` 时仅这两列互换；
 * - col2：中央 ⇄互换 透明键；
 * - col4：⌫ / 清空 / 换行(2 行高)。
 */
export function buildImeT9SplitLayout(
  width: number,
  height: number,
  english: boolean,
  swapSides: boolean = false
): ImeKeyGridLayout {
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  const mode: ImeKeyGridMode = ImeKeyGridMode.T9Split;
  if (w <= 0 || h <= 0) {
    return new ImeKeyGridLayout([], w, h, mode, nextLayoutRevision());
  }
  const colLefts: number[] = [];
  const colWidths: number[] = [];
  layoutColumnsInto(IME_T9_SPLIT_COLUMN_WEIGHTS, w, colLefts, colWidths);
  const cells: ImeKeyGridCell[] = [];
  const pad: number = IME_T9_SPLIT_INNER_PAD_VP;
  const railH: number = h * 0.75;

  // 左轨：4 标点合并条占上三行，符号占底行。
  const railCells: ImeKeyGridCell[] = createRailCells(colLefts[0], 0, colWidths[0], railH, 3, 2);
  for (let i: number = 0; i < railCells.length; i++) {
    cells.push(railCells[i]);
  }
  pushSplitCell(
    cells,
    buildImeT9KeySpec('符号', english),
    colLefts[0] + pad,
    railH + pad,
    colWidths[0] - 2 * pad,
    h * 0.25 - 2 * pad,
    3,
    0,
    ImeKeyCellTone.Normal,
    false,
    0
  );

  // 中间两列：仅互换数字盘与九键空格组盘。
  if (!swapSides) {
    appendT9DigitsPad(cells, colLefts[1], colWidths[1], h, english);
    appendT9PinyinPad(cells, colLefts[3], colWidths[3], h, english);
  } else {
    appendT9PinyinPad(cells, colLefts[1], colWidths[1], h, english);
    appendT9DigitsPad(cells, colLefts[3], colWidths[3], h, english);
  }

  // 中央互换键：居中透明，不参与左右整列互换。
  const swapW: number = Math.max(IME_T9_SWAP_MIN_WIDTH_VP, colWidths[2] - 4);
  let swapH: number = Math.min(
    Math.max(IME_T9_SWAP_MIN_HEIGHT_VP, h * IME_T9_SWAP_HEIGHT_RATIO),
    IME_T9_SWAP_MAX_HEIGHT_VP
  );
  if (swapH > h - 8) {
    swapH = Math.max(1, h - 8);
  }
  const swapX: number = colLefts[2] + (colWidths[2] - swapW) / 2;
  const swapY: number = (h - swapH) / 2;
  pushSplitCell(cells, buildImeT9SwapSpec(), swapX, swapY, swapW, swapH, 0, 2, ImeKeyCellTone.Swap, false, 0);

  // 右轨：⌫ / 清空 / 换行(2 行高)。
  appendT9SplitActions(cells, colLefts[4], colWidths[4], h, english);
  return new ImeKeyGridLayout(cells, w, h, mode, nextLayoutRevision());
}

/* ------------------------------------------------------------------ */
/* 键帽视觉解析（无 UI 纯函数，供组件/T18 对齐）                        */
/* ------------------------------------------------------------------ */

/** 键帽视觉解析选项。 */
export interface ImeKeyVisualOptions {
  readonly gridWidth: number;
  readonly gridHeight: number;
  readonly layer: ImeKeyboardLayer;
  readonly english: boolean;
  readonly fontGear: number;
  readonly pressed: boolean;
}

/** 单键解析后的视觉属性。 */
export interface ImeKeyVisual {
  readonly label: string;
  readonly secondary: string;
  readonly fontSize: number;
  readonly secondaryFontSize: number;
  readonly fill: number;
  readonly textColor: number;
  readonly secondaryColor: number;
  readonly borderColor: number;
  readonly borderWidth: number;
  readonly radius: number;
  readonly shadowColor: number;
  readonly shadowRadius: number;
  readonly shadowOffsetY: number;
}

function fitVisualFontSize(
  label: string,
  baseSize: number,
  maxWidth: number,
  maxHeight: number,
  minSize: number
): number {
  let size: number = Number.isFinite(baseSize) && baseSize > 0 ? baseSize : minSize;
  if (maxHeight >= minSize && size > maxHeight) {
    size = maxHeight;
  }
  if (size < minSize) {
    size = minSize;
  }
  let longest: number = 1;
  const lines: string[] = label.split('\n');
  for (let i: number = 0; i < lines.length; i++) {
    if (lines[i].length > longest) {
      longest = lines[i].length;
    }
  }
  const estimated: number = longest * size * 0.62;
  if (estimated > maxWidth && estimated > 0) {
    size = Math.max(minSize, size * maxWidth / estimated);
    if (maxHeight >= minSize && size > maxHeight) {
      size = maxHeight;
    }
  }
  return size;
}

/**
 * 解析单键视觉：对齐 KeyCapView.onDraw 的颜色/字号/副字符/圆角/阴影分支，
 * 并叠加分体数字键白底、标点合并条与中央互换键的特殊视觉。
 */
export function resolveImeKeyVisual(
  cell: ImeKeyGridCell,
  palette: ImePalette,
  options: ImeKeyVisualOptions
): ImeKeyVisual {
  const spec: ImeKeySpec = cell.spec;
  const kind: ImeKeyActionKind = spec.action.kind;
  const dark: boolean = imePaletteIsDark(palette);
  const gridW: number = positiveNumber(options.gridWidth, 360);
  const gridH: number = positiveNumber(options.gridHeight, 300);
  const designScale: number = Math.max(0.1, Math.min(gridW / 1080, gridH / 628));
  const fontScale: number = keyFontScale(options.fontGear);
  const radius: number = cell.numeric ? 5.5 : imeKeyRadius(gridW, gridH);
  const maxLabelW: number = Math.max(10, cell.width - 8);
  const maxLabelH: number = cell.height * 0.52;
  const pressed: boolean = options.pressed;
  const secondaryFontSize: number = Math.max(8, Math.min(16, 28 * designScale));

  if (cell.tone === ImeKeyCellTone.Digit) {
    const fill: number = pressed ? IME_KEY_GRID_WHITE_DIGIT_PRESSED_FILL : IME_KEY_GRID_WHITE_DIGIT_FILL;
    let secondary: string = spec.secondary !== null && cell.height >= 28 ? spec.secondary : '';
    if (spec.id.startsWith('t9-') && secondary === '1') {
      secondary = '';
    }
    const fontSize: number = fitVisualFontSize(
      spec.label,
      56 * designScale * fontScale,
      maxLabelW,
      maxLabelH,
      10.5
    );
    return {
      label: spec.label,
      secondary: secondary,
      fontSize: fontSize,
      secondaryFontSize: secondaryFontSize,
      fill: fill,
      textColor: IME_KEY_GRID_WHITE_DIGIT_LABEL,
      secondaryColor: IME_KEY_GRID_WHITE_DIGIT_SECONDARY,
      borderColor: IME_KEY_GRID_WHITE_DIGIT_BORDER,
      borderWidth: 1,
      radius: radius,
      shadowColor: imePaletteShadow(palette, false, false),
      shadowRadius: 2,
      shadowOffsetY: 1
    };
  }

  if (cell.tone === ImeKeyCellTone.Rail) {
    const railFont: number = Math.max(10, Math.min(18, cell.height * 0.5));
    return {
      label: spec.label,
      secondary: '',
      fontSize: railFont,
      secondaryFontSize: 8,
      fill: palette.key,
      textColor: palette.text,
      secondaryColor: palette.secondaryText,
      borderColor: imePaletteBorder(palette, false),
      borderWidth: 0,
      radius: Math.max(4, Math.min(10, Math.min(cell.width, cell.height) * 0.22)),
      shadowColor: IME_KEY_GRID_TRANSPARENT,
      shadowRadius: 0,
      shadowOffsetY: 0
    };
  }

  if (cell.tone === ImeKeyCellTone.Swap) {
    return {
      label: spec.label,
      secondary: '',
      fontSize: 13,
      secondaryFontSize: 8,
      fill: IME_KEY_GRID_TRANSPARENT,
      textColor: palette.secondaryText,
      secondaryColor: palette.secondaryText,
      borderColor: IME_KEY_GRID_TRANSPARENT,
      borderWidth: 0,
      radius: 8,
      shadowColor: IME_KEY_GRID_TRANSPARENT,
      shadowRadius: 0,
      shadowOffsetY: 0
    };
  }

  const isReturnToLetters: boolean = spec.id === 'mode_numbers' &&
    (options.layer !== ImeKeyboardLayer.LETTERS || cell.numeric);
  const enterLabelLower: string = spec.label.toLowerCase();
  const isLabeledReturn: boolean = enterLabelLower === '换行' || enterLabelLower === '回车' ||
    enterLabelLower === 'return' || enterLabelLower === 'enter' || enterLabelLower === '↵';
  const isEnter: boolean = isReturnToLetters ||
    (kind === ImeKeyActionKind.Enter && !isLabeledReturn);
  const isFunction: boolean = spec.auxiliary || kind === ImeKeyActionKind.Enter;
  const isShiftActive: boolean = kind === ImeKeyActionKind.Shift && spec.shiftCase !== ImeLetterCase.LOWER;

  let normalFill: number;
  if (cell.numeric) {
    if (isEnter) {
      normalFill = dark ? 0xFF54565A : 0xFFC4C8CF;
    } else if (isFunction || kind === ImeKeyActionKind.Space) {
      normalFill = palette.auxiliary;
    } else {
      normalFill = palette.key;
    }
  } else if (isEnter) {
    normalFill = palette.accent;
  } else if (isShiftActive) {
    normalFill = palette.key;
  } else if (isFunction) {
    normalFill = palette.auxiliary;
  } else {
    normalFill = palette.key;
  }
  let fill: number = normalFill;
  if (pressed) {
    if (isEnter || isFunction) {
      fill = palette.key;
    } else {
      fill = palette.pressed;
    }
  }

  let textColor: number;
  if (isEnter && !cell.numeric && !pressed) {
    textColor = dark ? 0xFF000000 : 0xFFFFFFFF;
  } else if (kind === ImeKeyActionKind.Space) {
    textColor = palette.secondaryText;
  } else {
    textColor = palette.text;
  }

  let label: string = spec.label;
  if (kind === ImeKeyActionKind.Space && !spec.id.startsWith('t9-')) {
    label = options.english ? 'Space' : '空格';
  }
  let secondary: string = spec.secondary !== null ? spec.secondary : '';
  if (spec.id.startsWith('t9-') && secondary === '1') {
    secondary = '';
  }
  if (cell.height < 28) {
    secondary = '';
  }

  let baseFont: number;
  if (cell.numeric) {
    const single: boolean = label.length === 1 && !spec.auxiliary && kind !== ImeKeyActionKind.Space;
    baseFont = Math.min(single ? 17 : 13, cell.height * 0.40);
  } else {
    const isSingle: boolean = label.length === 1 && !spec.auxiliary && kind !== ImeKeyActionKind.Space;
    baseFont = (isSingle ? 56 : 44) * designScale * fontScale;
  }
  const fontSize: number = fitVisualFontSize(label, baseFont, maxLabelW, maxLabelH, 10.5);
  const shadowColor: number = imePaletteShadow(palette, isFunction, isEnter && !cell.numeric);

  return {
    label: label,
    secondary: secondary,
    fontSize: fontSize,
    secondaryFontSize: secondaryFontSize,
    fill: fill,
    textColor: textColor,
    secondaryColor: imePaletteSecondaryLabel(palette),
    borderColor: imePaletteBorder(palette, isFunction && !isEnter),
    borderWidth: 1,
    radius: radius,
    shadowColor: shadowColor,
    shadowRadius: cell.numeric ? 1 : 2,
    shadowOffsetY: cell.numeric ? 0.5 : 1
  };
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

const GRID_TOUCH_MULTI_REASON: string = 'multi';

/**
 * 弹性按键网格组件。
 *
 * 宿主可直接传 `layout = ImeKeyboardLayouts.rows(...)` 渲染 26 键/数字/符号层，
 * 也可用 `mode = T9Normal / T9Split` 渲染九键（`form=Split` 自动切换分体），
 * 或者用 `mode = FiveColumn + fiveColumnSlots` 复用五列 rowSpan 盘（笔画）。
 */
@Component
export struct ImeKeyGrid {
  /** 语义调色板；主题切换只换色，不重建布局。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 加权行数据源（Weighted 模式）。 */
  @Prop @Watch('handleLayoutInputChange') layout: ImeKeySpec[][] = [];
  /** 网格模式。 */
  @Prop @Watch('handleLayoutInputChange') mode: ImeKeyGridMode = ImeKeyGridMode.Weighted;
  /** 当前层（决定字母键隙、数字层几何与 enter 高亮）。 */
  @Prop @Watch('handleLayoutInputChange') layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS;
  /** 键盘形态（Split 时 26 键走分体几何，九键自动切分体拇指盘）。 */
  @Prop @Watch('handleLayoutInputChange') form: ImeKeyboardForm = ImeKeyboardForm.Normal;
  /** 第二行是否半键内缩（对齐 setKeys(layout, layer == LETTERS)）。 */
  @Prop @Watch('handleLayoutInputChange') insetSecondRow: boolean = true;
  /** 英文界面文案（空格/中英/分体标点）。 */
  @Prop @Watch('handleLayoutInputChange') english: boolean = false;
  /** 键字号档（20/22/24/26，对应 keyFontScale）。 */
  @Prop @Watch('handleLayoutInputChange') fontGear: number = IME_KEY_FONT_DEFAULT_SIZE;
  /** 五列盘槽位（FiveColumn 模式）。 */
  @Prop @Watch('handleLayoutInputChange') fiveColumnSlots: ImeFiveColumnSlot[] = [];
  /** 五列盘可选列权重（空数组 = 等宽）。 */
  @Prop @Watch('handleLayoutInputChange') columnWeights: number[] = [];
  /** 五列盘分体行内缩标记（空数组 = 全部贴齐）。 */
  @Prop @Watch('handleLayoutInputChange') splitInsetRows: boolean[] = [];
  /** 可选固定宽（vp，>0 时覆盖 onAreaChange 实测宽，供测试/宿主预算）。 */
  @Prop @Watch('handleLayoutInputChange') overrideWidth: number = 0;
  /** 可选固定高（vp，>0 时覆盖 onAreaChange 实测高）。 */
  @Prop @Watch('handleLayoutInputChange') overrideHeight: number = 0;
  /** 分体九键中间两列是否已互换（受控）。 */
  @Prop @Watch('handleSwapPropChange') t9SwapSides: boolean = false;
  /** 阻塞态：视觉 α0.4，按下/提交全部禁用。 */
  @Prop @Watch('handleBlockedChange') blocked: boolean = false;

  /** 干净点按（未移出键）回调；宿主可仅接 onRawTouch + T22 而忽略本通道。 */
  onKeyTap?: (spec: ImeKeySpec) => void;
  /** 原始触摸上抛 T04/T22（vp 网格坐标 + 指针 + 时间戳）。 */
  onRawTouch?: (sample: ImeKeyGridTouchSample) => void;
  /** 分体九键 ⇄互换 状态变化。 */
  onT9SwapSidesChange?: (swapped: boolean) => void;
  /** 九键 重输/清空 回调；未绑定时回退 onKeyTap。 */
  onT9Clear?: () => void;
  /** 分体九键 🌐 地球键回调；未绑定时回退 onKeyTap。 */
  onSystemInputMethod?: () => void;

  @State private cells: ImeKeyGridCell[] = [];
  @State private pressedIds: string[] = [];
  @State private localSwapSides: boolean = false;
  @State private viewWidth: number = 0;
  @State private viewHeight: number = 0;

  private activePointers: Map<number, string> = new Map<number, string>();
  private lastTouchByPointer: Map<number, ImeKeyGridTouchSample> = new Map<number, ImeKeyGridTouchSample>();
  private multiTouchActive: boolean = false;
  private cachedLayout: ImeKeyGridLayout | null = null;
  private alive: boolean = true;

  /* ---------------------------------------------------------------- */
  /* 生命周期 / 响应式刷新                                             */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.alive = true;
    this.localSwapSides = this.t9SwapSides;
    this.rebuildLayout();
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.cancelTouch('detach');
  }

  private handleLayoutInputChange(): void {
    this.cancelTouch('layout');
    this.rebuildLayout();
  }

  private handleSwapPropChange(): void {
    if (this.localSwapSides !== this.t9SwapSides) {
      this.localSwapSides = this.t9SwapSides;
      this.cancelTouch('swap');
      this.rebuildLayout();
    }
  }

  private handleBlockedChange(): void {
    if (this.blocked) {
      this.cancelTouch('blocked');
    }
  }

  private effectiveWidth(): number {
    const raw: number = this.overrideWidth > 0 ? this.overrideWidth : this.viewWidth;
    return Number.isFinite(raw) && raw > 0 ? raw : 0;
  }

  private effectiveHeight(): number {
    const raw: number = this.overrideHeight > 0 ? this.overrideHeight : this.viewHeight;
    return Number.isFinite(raw) && raw > 0 ? raw : 0;
  }

  private resolvedFontScale(): number {
    return keyFontScale(this.fontGear);
  }

  private computeLayout(width: number, height: number): ImeKeyGridLayout {
    const letters: boolean = this.layer === ImeKeyboardLayer.LETTERS;
    if (this.mode === ImeKeyGridMode.T9Split ||
      (this.mode === ImeKeyGridMode.T9Normal && this.form === ImeKeyboardForm.Split)) {
      return buildImeT9SplitLayout(width, height, this.english, this.localSwapSides);
    }
    if (this.mode === ImeKeyGridMode.T9Normal) {
      return buildImeT9NormalLayout(width, height, this.english);
    }
    if (this.mode === ImeKeyGridMode.FiveColumn) {
      return layoutImeFiveColumnBoard(
        this.fiveColumnSlots,
        width,
        height,
        this.columnWeights,
        this.splitInsetRows
      );
    }
    let rows: ImeKeySpec[][] = this.layout;
    if (letters && this.form === ImeKeyboardForm.Split) {
      rows = splitImeLetterRows(rows);
    }
    const options: ImeWeightedLayoutOptions = {
      inset: this.insetSecondRow,
      split: this.form === ImeKeyboardForm.Split,
      letters: letters
    };
    return layoutImeRows(rows, width, height, options);
  }

  private rebuildLayout(): void {
    const width: number = this.effectiveWidth();
    const height: number = this.effectiveHeight();
    if (width <= 0 || height <= 0) {
      this.cachedLayout = null;
      if (this.cells.length > 0) {
        this.cells = [];
      }
      return;
    }
    const next: ImeKeyGridLayout = this.computeLayout(width, height);
    this.cachedLayout = next;
    this.cells = next.cells;
  }

  private handleAreaChange(rawWidth: number, rawHeight: number): void {
    const width: number = Number.isFinite(rawWidth) && rawWidth > 0 ? rawWidth : 0;
    const height: number = Number.isFinite(rawHeight) && rawHeight > 0 ? rawHeight : 0;
    if (width === this.viewWidth && height === this.viewHeight) {
      return;
    }
    this.cancelTouch('resize');
    this.viewWidth = width;
    this.viewHeight = height;
    this.rebuildLayout();
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（对齐 KeyGrid.cancelTouch / invalidateActions）           */
  /* ---------------------------------------------------------------- */

  /** 取消全部进行中的按压并通知 T04/T22 对应指针 Cancel。 */
  cancelTouch(reason: string = 'cancel'): void {
    const pointers: number[] = [];
    this.activePointers.forEach((_cellId: string, pointerId: number) => {
      pointers.push(pointerId);
    });
    const handler: ((sample: ImeKeyGridTouchSample) => void) | undefined = this.onRawTouch;
    for (let i: number = 0; i < pointers.length; i++) {
      const pointerId: number = pointers[i];
      const last: ImeKeyGridTouchSample | undefined = this.lastTouchByPointer.get(pointerId);
      if (last !== undefined && handler !== undefined) {
        handler({
          phase: ImeKeyTouchPhase.Cancel,
          cellId: last.cellId,
          pointerId: pointerId,
          x: last.x,
          y: last.y,
          timeMs: Date.now(),
          spec: last.spec,
          reason: reason
        });
      }
      this.lastTouchByPointer.delete(pointerId);
    }
    this.activePointers.clear();
    this.multiTouchActive = false;
    if (this.pressedIds.length > 0) {
      this.pressedIds = [];
    }
  }

  /** 兼容其它 Txx 组件的统一取消入口。 */
  cancelInteractions(): void {
    this.cancelTouch('interactions');
  }

  /** 对齐 KeyGrid.pointerIsActive：当前是否存在未结束的按压指针。 */
  hasActiveTouch(): boolean {
    return this.activePointers.size > 0;
  }

  /** 对齐 KeyGrid.invalidateActions：直接取消所有在途按键动作。 */
  invalidateActions(): void {
    this.cancelTouch('invalidate');
  }

  /* ---------------------------------------------------------------- */
  /* 触摸：本地按压视觉 + 原始事件上抛 T04/T22                          */
  /* ---------------------------------------------------------------- */

  private refreshPressed(): void {
    const pressed: string[] = [];
    this.activePointers.forEach((cellId: string) => {
      pressed.push(cellId);
    });
    this.pressedIds = pressed;
  }

  private isPressed(id: string): boolean {
    for (let i: number = 0; i < this.pressedIds.length; i++) {
      if (this.pressedIds[i] === id) {
        return true;
      }
    }
    return false;
  }

  private findCell(id: string): ImeKeyGridCell | undefined {
    if (this.cachedLayout !== null) {
      return this.cachedLayout.find(id);
    }
    for (let i: number = 0; i < this.cells.length; i++) {
      if (this.cells[i].id === id) {
        return this.cells[i];
      }
    }
    return undefined;
  }

  private cellAt(x: number, y: number): ImeKeyGridCell | undefined {
    if (this.cachedLayout !== null) {
      return this.cachedLayout.cellAt(x, y);
    }
    for (let i: number = 0; i < this.cells.length; i++) {
      if (this.cells[i].base.contains(x, y)) {
        return this.cells[i];
      }
    }
    return undefined;
  }

  private emitTouchSample(
    phase: ImeKeyTouchPhase,
    cell: ImeKeyGridCell,
    pointerId: number,
    gridX: number,
    gridY: number,
    timeMs: number,
    reason: string
  ): void {
    const handler: ((sample: ImeKeyGridTouchSample) => void) | undefined = this.onRawTouch;
    const sample: ImeKeyGridTouchSample = {
      phase: phase,
      cellId: cell.id,
      pointerId: pointerId,
      x: gridX,
      y: gridY,
      timeMs: timeMs,
      spec: cell.spec,
      reason: reason
    };
    if (phase === ImeKeyTouchPhase.Down || phase === ImeKeyTouchPhase.Move) {
      this.lastTouchByPointer.set(pointerId, sample);
    } else {
      this.lastTouchByPointer.delete(pointerId);
    }
    if (handler !== undefined) {
      handler(sample);
    }
  }

  private eventTimeMs(event: TouchEvent): number {
    return Number.isFinite(event.timestamp) ? event.timestamp : Date.now();
  }

  private firstTouch(event: TouchEvent): TouchObject | null {
    if (event.changedTouches.length > 0) {
      return event.changedTouches[0];
    }
    if (event.touches.length > 0) {
      return event.touches[0];
    }
    return null;
  }

  private liftedTouch(event: TouchEvent): TouchObject | null {
    if (event.changedTouches.length > 0) {
      return event.changedTouches[0];
    }
    if (event.touches.length > 0) {
      return event.touches[0];
    }
    return null;
  }

  private handleKeyTouch(cell: ImeKeyGridCell, event: TouchEvent): void {
    if (!this.alive) {
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.cancelTouch('cancel');
      return;
    }
    if (event.type === TouchType.Down) {
      this.handleKeyDown(cell, event);
      return;
    }
    if (event.type === TouchType.Move) {
      this.handleKeyMove(cell, event);
      return;
    }
    if (event.type === TouchType.Up) {
      this.handleKeyUp(cell, event);
      return;
    }
  }

  private handleKeyDown(cell: ImeKeyGridCell, event: TouchEvent): void {
    if (this.blocked) {
      return;
    }
    const touch: TouchObject | null = this.firstTouch(event);
    if (touch === null) {
      return;
    }
    if (event.touches.length > 1 || this.activePointers.size > 0) {
      // 多指或重复 DOWN：取消已有交互并压制新指针，不产生任何提交。
      this.cancelTouch(GRID_TOUCH_MULTI_REASON);
      this.multiTouchActive = true;
      return;
    }
    this.multiTouchActive = false;
    this.activePointers.set(touch.id, cell.id);
    this.refreshPressed();
    this.emitTouchSample(
      ImeKeyTouchPhase.Down,
      cell,
      touch.id,
      cell.left + touch.x,
      cell.top + touch.y,
      this.eventTimeMs(event),
      ''
    );
  }

  private handleKeyMove(cell: ImeKeyGridCell, event: TouchEvent): void {
    if (!this.alive || this.blocked || this.multiTouchActive) {
      return;
    }
    const touch: TouchObject | null = this.firstTouch(event);
    if (touch === null) {
      return;
    }
    const activeId: string | undefined = this.activePointers.get(touch.id);
    if (activeId === undefined) {
      return;
    }
    const activeCell: ImeKeyGridCell | undefined = this.findCell(activeId);
    const target: ImeKeyGridCell = activeCell !== undefined ? activeCell : cell;
    this.emitTouchSample(
      ImeKeyTouchPhase.Move,
      target,
      touch.id,
      target.left + touch.x,
      target.top + touch.y,
      this.eventTimeMs(event),
      ''
    );
  }

  private handleKeyUp(cell: ImeKeyGridCell, event: TouchEvent): void {
    if (!this.alive || this.multiTouchActive || this.blocked) {
      return;
    }
    const touch: TouchObject | null = this.liftedTouch(event);
    if (touch === null) {
      return;
    }
    const activeId: string | undefined = this.activePointers.get(touch.id);
    if (activeId === undefined) {
      return;
    }
    const gridX: number = cell.left + touch.x;
    const gridY: number = cell.top + touch.y;
    this.activePointers.delete(touch.id);
    this.refreshPressed();
    this.emitTouchSample(
      ImeKeyTouchPhase.Up,
      cell,
      touch.id,
      gridX,
      gridY,
      this.eventTimeMs(event),
      ''
    );
    const hit: ImeKeyGridCell | undefined = this.cellAt(gridX, gridY);
    const inside: boolean = hit !== undefined && hit.id === activeId;
    if (inside && this.activePointers.size === 0) {
      this.performTap(cell);
    }
  }

  private performTap(cell: ImeKeyGridCell): void {
    if (this.blocked) {
      return;
    }
    const spec: ImeKeySpec = cell.spec;
    if (spec.id === 't9-swap') {
      // 仅交换中间数字盘与九键空格组盘：由布局函数按 localSwapSides 重算。
      this.localSwapSides = !this.localSwapSides;
      this.rebuildLayout();
      const swapHandler: ((swapped: boolean) => void) | undefined = this.onT9SwapSidesChange;
      if (swapHandler !== undefined) {
        swapHandler(this.localSwapSides);
      }
      return;
    }
    if (spec.id === 't9-system') {
      const systemHandler: (() => void) | undefined = this.onSystemInputMethod;
      if (systemHandler !== undefined) {
        systemHandler();
        return;
      }
    }
    if (spec.id === 't9-重输' || spec.id === 't9-清空') {
      const clearHandler: (() => void) | undefined = this.onT9Clear;
      if (clearHandler !== undefined) {
        clearHandler();
        return;
      }
    }
    const tapHandler: ((spec: ImeKeySpec) => void) | undefined = this.onKeyTap;
    if (tapHandler !== undefined) {
      tapHandler(spec);
    }
  }

  /* ---------------------------------------------------------------- */
  /* 视觉辅助                                                          */
  /* ---------------------------------------------------------------- */

  private visual(cell: ImeKeyGridCell): ImeKeyVisual {
    const options: ImeKeyVisualOptions = {
      gridWidth: this.effectiveWidth(),
      gridHeight: this.effectiveHeight(),
      layer: this.layer,
      english: this.english,
      fontGear: this.fontGear,
      pressed: !this.blocked && this.isPressed(cell.id)
    };
    return resolveImeKeyVisual(cell, this.palette, options);
  }

  private paletteStamp(): string {
    const p: ImePalette = this.palette;
    return p.surface.toString() + '/' + p.key.toString() + '/' + p.auxiliary.toString() + '/' +
      p.accent.toString() + '/' + p.text.toString() + '/' + p.secondaryText.toString() + '/' +
      p.separator.toString() + '/' + p.pressed.toString() + '/' + p.error.toString();
  }

  private cellKey(cell: ImeKeyGridCell): string {
    const pressed: string = this.isPressed(cell.id) ? '1' : '0';
    const spec: ImeKeySpec = cell.spec;
    const secondary: string = spec.secondary !== null ? spec.secondary : '';
    return cell.renderKey() + '|' + spec.label + '|' + secondary + '|' + cell.tone + '|' +
      (spec.auxiliary ? 'x' : 'n') + '|' + spec.shiftCase + '|' + pressed + '|' + (this.blocked ? 'b' : 'a') + '|' +
      (this.english ? 'en' : 'zh') + '|' + this.layer + '|' + this.form + '|' +
      (this.localSwapSides ? 'sw' : 'nm') + '|' + this.resolvedFontScale().toString() + '|' + this.paletteStamp();
  }

  private secondaryX(cell: ImeKeyGridCell): number {
    const v: ImeKeyVisual = this.visual(cell);
    const width: number = v.secondary.length * v.secondaryFontSize * 0.62 + 2;
    return Math.max(2, cell.width - width);
  }

  private cellAccessibility(cell: ImeKeyGridCell): string {
    const v: ImeKeyVisual = this.visual(cell);
    return v.secondary.length > 0 ? v.label + ' ' + v.secondary : v.label;
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  keyCell(cell: ImeKeyGridCell) {
    Stack({ alignContent: Alignment.Center }) {
      Text(this.visual(cell).label)
        .fontSize(this.visual(cell).fontSize)
        .fontColor(this.visual(cell).textColor)
        .fontWeight(FontWeight.Normal)
        .maxLines(this.visual(cell).label.indexOf('\n') >= 0 ? 2 : 1)
        .textAlign(TextAlign.Center)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .width('100%')
      if (this.visual(cell).secondary.length > 0) {
        Text(this.visual(cell).secondary)
          .fontSize(this.visual(cell).secondaryFontSize)
          .fontColor(this.visual(cell).secondaryColor)
          .maxLines(1)
          .textAlign(TextAlign.End)
          .position({ x: this.secondaryX(cell), y: 2 })
          .hitTestBehavior(HitTestMode.None)
      }
    }
    .width(cell.width)
    .height(cell.height)
    .backgroundColor(this.visual(cell).fill)
    .borderRadius(this.visual(cell).radius)
    .border({
      width: this.visual(cell).borderWidth,
      color: this.visual(cell).borderColor
    })
    .shadow({
      radius: this.visual(cell).shadowRadius,
      color: this.visual(cell).shadowColor,
      offsetX: 0,
      offsetY: this.visual(cell).shadowOffsetY
    })
    .clip(true)
    .opacity(this.blocked ? 0.4 : 1)
    .position({ x: cell.left, y: cell.top })
    .focusable(true)
    .id('ime-key-' + cell.id)
    .accessibilityText(this.cellAccessibility(cell))
    .onTouch((event: TouchEvent) => {
      this.handleKeyTouch(cell, event);
    })
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      ForEach(this.cells, (cell: ImeKeyGridCell) => {
        this.keyCell(cell)
      }, (cell: ImeKeyGridCell) => this.cellKey(cell))
    }
    .width('100%')
    .height('100%')
    .clip(true)
    .id('ime-key-grid')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      const height: number = Number(newValue.height) || 0;
      this.handleAreaChange(width, height);
    })
  }
}

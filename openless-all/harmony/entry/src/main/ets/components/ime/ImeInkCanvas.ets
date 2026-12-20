/**
 * ImeInkCanvas —— T29 手写画布（HarmonyOS ArkUI）
 *
 * 对齐安卓真源（android-native-main-ui 最新版）：
 * - `ImeHandwritingView.kt`（148 行）：`Ink(x,y,time,width)` 显示样本与归一化
 *   识别负载**分离**（显示样本永不进入识别负载）；归一化比例 `scale = max(w,h)`，
 *   保持笔迹纵横比；笔宽 `ime_ink_width` 1–8dp 默认 3；`scheduleCommit` 600ms
 *   提交截止；`acceptsCandidatesFor(ink)` 防绘制中/等待中误提交；`flushRecognition`；
 *   `freeWriting` 背景色切换（`0xFFE6E8EC`，无十字参考线）；动态笔锋（速度因子
 *   `1.2/(1+speed*0.55)` 钳制 0.45–1.2，宽度平滑 `0.65/0.35`）与笔迹柔和淡化
 *   （700ms 后线性变淡至 α85，保留识别笔画，1300ms 内渐隐重绘）；描边圆头圆角。
 * - `ImeInkOptions.kt`（72 行）：`ime_ink_stack` / `ime_ink_horizontal` 多字分组
 *   （停顿 700ms 边界或横向 0.10 间隔分组，最多 5 组），`breaks` 不进入坐标；
 *   `ImeInkReader` 的 `label` 语义由宿主持有（本组件只产出候选无关的笔迹负载）。
 * - `ImeOverlayInkGate.kt`（72 行）：叠加手写门禁——笔迹仅在手指明确离开按键后
 *   接管；字母键保留上滑副字符（陡峭上滑 `-dy > |dx| × 1.4` 永不转笔迹）。
 * - `ImeTypingPanel.kt` `showHandwritingKeyboard`：
 *   - 画布左上角胶囊：切换「多字叠写 / 单字」（对应 `ime_ink_stack` 停顿分组）；
 *   - 右侧竖排 56vp：退格 `⌫`（优先退笔，无笔画时回退 Backspace）、`，`、`。`、
 *     `？`、`！`（随「半/全」切换全角/半角，字号 21sp）；
 *   - 底部 48vp 八键行：符号、清空、退笔、中/英、空格、半/全、123、回车
 *     （空格 `palette.key` 权重 2，其余 `palette.auxiliary`，回车 accent
 *     `0xFF2878ED` 白字，圆角 8vp，键左右 2vp、上下 3vp 间距）。
 * - 叠加模式（`overlay=true`）只有透明画布、不画背景/参考线/控件，也不吃触摸，
 *   由宿主经控制器 `feedDown/feedMove/feedUp/feedCancel` 注入事件。
 *
 * 交互契约：
 * - 绘制中/等待识别时 `setInk` 与 `acceptsCandidatesFor` 均门禁；早先识别返回的
 *   较短前缀只视为确认，绝不抹掉更新的笔画。
 * - 多指按下/取消取消当前笔画；窗口拆卸取消笔画并清定时器；笔画数上限 32、
 *   总点数上限 4096、单笔 256 点（超限按隔点抽稀，保留末端钩）。
 * - 控件按键均经 `isEnabled` 门禁；发送动作前先 `flushRecognition()`（对齐安卓
 *   `send()`）；「清空」清空画布并回传空负载；「退笔」仅退最后一笔。
 * - 减少动效（`reducedMotion=true`）冻结淡化动画并保持不透明墨迹。
 *
 * ArkTS 类型安全：全部显式类型；无 any/unknown；颜色为 0xAARRGGBB 无符号数值，
 * 不用位运算；所有对象字面量对应显式接口/类；仅依赖 T01/T03 纯模型。
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import { ImeKeyAction } from './ImeKeyboardModel';

/* ------------------------------------------------------------------ */
/* 几何 / 行为常量（安卓 dp → 鸿蒙 vp 1:1）                            */
/* ------------------------------------------------------------------ */

/** 默认笔宽（Android `ime_ink_width` 默认 3dp）。 */
export const IME_INK_DEFAULT_WIDTH_VP: number = 3;
/** 笔宽下限（Android `coerceIn(1, 8)`）。 */
export const IME_INK_WIDTH_MIN_VP: number = 1;
/** 笔宽上限。 */
export const IME_INK_WIDTH_MAX_VP: number = 8;
/** 默认笔色：蓝（Android `0xff2865ba`）。 */
export const IME_INK_COLOR_BLUE: number = 0xFF2865BA;
/** 可选笔色：黑（Android `0xff252525`）。 */
export const IME_INK_COLOR_BLACK: number = 0xFF252525;
/** 可选笔色：红（Android `0xffa33b36`）。 */
export const IME_INK_COLOR_RED: number = 0xFFA33B36;
/** 默认笔色（蓝）。 */
export const IME_INK_DEFAULT_COLOR: number = IME_INK_COLOR_BLUE;
/** 自动提交截止（Android `restartCommitDeadline` 600ms）。 */
export const IME_INK_COMMIT_DEADLINE_MS: number = 600;
/** 多字叠写停顿边界阈值（Android `>= 700` ms）。 */
export const IME_INK_STACK_PAUSE_MS: number = 700;
/** 单次会话最大笔画数（Android `strokes.size >= 32`）。 */
export const IME_INK_MAX_STROKES: number = 32;
/** 单次会话最大总点数（Android `>= 4096`）。 */
export const IME_INK_MAX_POINTS: number = 4096;
/** 单笔最大点数（Android `s.size >= 256` 后抽稀）。 */
export const IME_INK_MAX_STROKE_POINTS: number = 256;
/** 采样最小间距（Android `density` × 1dp，vp 1:1）。 */
export const IME_INK_MIN_SAMPLE_DISTANCE_VP: number = 1;
/** 自由手写背景色（Android `setBackgroundColor(0xffe6e8ec)`）。 */
export const IME_INK_FREE_WRITING_BG: number = 0xFFE6E8EC;
/** 十字参考线颜色（Android `guide.color = 0xffc9ccd1`）。 */
export const IME_INK_GUIDE_COLOR: number = 0xFFC9CCD1;
/** 默认背景渐变顶色（Android `0xfff8f9fa`）。 */
export const IME_INK_GRADIENT_TOP: number = 0xFFF8F9FA;
/** 默认背景渐变底色（Android `0xffeceef1`）。 */
export const IME_INK_GRADIENT_BOTTOM: number = 0xFFECEEF1;
/** 画布描边色（Android `setStroke(1, 0xffc8cbd0)`）。 */
export const IME_INK_BORDER_COLOR: number = 0xFFC8CBD0;
/** 画布圆角（Android `cornerRadius = 12 * density`）。 */
export const IME_INK_CANVAS_RADIUS_VP: number = 12;
/** 画布左外边距（Android canvas margins `dp(4)` 左）。 */
export const IME_INK_CANVAS_LEFT_MARGIN_VP: number = 4;
/** 画布描边宽度（Android 1dp）。 */
export const IME_INK_BORDER_WIDTH_VP: number = 1;
/** 右侧竖排宽度（Android `FrameLayout.LayoutParams(dp(56), -1)`）。 */
export const IME_INK_SIDE_WIDTH_VP: number = 56;
/** 底部键行高度（Android `FrameLayout.LayoutParams(MATCH_PARENT, dp(48))`）。 */
export const IME_INK_BOTTOM_ROW_HEIGHT_VP: number = 48;
/** 右侧竖排标点字号（Android `label(title, 21f)`）。 */
export const IME_INK_SIDE_FONT_FP: number = 21;
/** 底部键行字号（Android `label(title, 15f)`）。 */
export const IME_INK_BOTTOM_FONT_FP: number = 15;
/** 底部按键圆角（Android `cornerRadius = dpf(8f)`）。 */
export const IME_INK_KEY_RADIUS_VP: number = 8;
/** 底部按键左右间距（Android margins `dp(2)` 两侧）。 */
export const IME_INK_KEY_MARGIN_H_VP: number = 2;
/** 底部按键上下间距（Android margins `dp(3)` 上下）。 */
export const IME_INK_KEY_MARGIN_V_VP: number = 3;
/** 左上胶囊圆角（Android `cornerRadius = dpf(7f)`）。 */
export const IME_INK_CAPSULE_RADIUS_VP: number = 7;
/** 左上胶囊左右内边距（Android `setPadding(dp(9), dp(3), dp(9), dp(3))`）。 */
export const IME_INK_CAPSULE_PADDING_H_VP: number = 9;
/** 左上胶囊上下内边距。 */
export const IME_INK_CAPSULE_PADDING_V_VP: number = 3;
/** 左上胶囊距左边缘（Android margins `dp(12)` 左）。 */
export const IME_INK_CAPSULE_MARGIN_LEFT_VP: number = 12;
/** 左上胶囊距上边缘（Android margins `dp(8)` 上）。 */
export const IME_INK_CAPSULE_MARGIN_TOP_VP: number = 8;
/** 左上胶囊字号（Android `label("自由手写", 12f)` 同规格）。 */
export const IME_INK_CAPSULE_FONT_FP: number = 12;
/** 左上胶囊文字色（Android `0xff545962`）。 */
export const IME_INK_CAPSULE_TEXT_COLOR: number = 0xFF545962;
/** 左上胶囊底色（Android 白色）。 */
export const IME_INK_CAPSULE_BG: number = 0xFFFFFFFF;
/** 回车键强调色（Android `0xff2878ed`）。 */
export const IME_INK_ENTER_COLOR: number = 0xFF2878ED;
/** 回车键文字色（Android 白色）。 */
export const IME_INK_ENTER_TEXT_COLOR: number = 0xFFFFFFFF;
/** 淡化开始前的完全不透明时长（Android `age - 700`）。 */
export const IME_INK_FADE_START_MS: number = 700;
/** 淡化从 α255 降到 α85 的时长（Android `/ 600`）。 */
export const IME_INK_FADE_SPAN_MS: number = 600;
/** 淡化下限 α（Android `coerceIn(85, 255)`）。 */
export const IME_INK_FADE_MIN_ALPHA: number = 85;
/** 淡化动画持续时长（Android `age < 1300`）。 */
export const IME_INK_FADE_ANIMATION_MS: number = 1300;
/** 淡化渐隐重绘帧间隔（约 60fps）。 */
export const IME_INK_FRAME_MS: number = 16;
/** 多字分组上限（Android `groups.size < 5`）。 */
export const IME_INK_MAX_GROUPS: number = 5;
/** 横向多字分组的最小水平间隔（Android `.10f` 归一化比例）。 */
export const IME_INK_HORIZONTAL_GAP: number = 0.10;

/** 跨端共享偏好键（由宿主读写后经 @Prop 下发，本组件不直接触碰存储）。 */
export const IME_INK_PREF_WIDTH: string = 'ime_ink_width';
export const IME_INK_PREF_COLOR: string = 'ime_ink_color';
export const IME_INK_PREF_FADE: string = 'ime_ink_fade';
export const IME_INK_PREF_DYNAMIC: string = 'ime_ink_dynamic';
export const IME_INK_PREF_STACK: string = 'ime_ink_stack';
export const IME_INK_PREF_HORIZONTAL: string = 'ime_ink_horizontal';

/** 十字参考线虚线模式（Android `DashPathEffect(floatArrayOf(9f, 8f), 0f)`）。 */
const INK_GUIDE_DASH: number[] = [9, 8];
/** 清空虚线设置。 */
const INK_EMPTY_DASH: number[] = [];
/** 全角标点（右侧竖排，Android `marks`）。 */
const INK_FULL_WIDTH_MARKS: string[] = ['，', '。', '？', '！'];
/** 半角标点（「半/全」切换后的 Android `ascii`）。 */
const INK_ASCII_MARKS: string[] = [',', '.', '?', '!'];
/** 右侧竖排按钮序号：0 = 退格，1..4 = 标点。 */
const INK_SIDE_INDICES: number[] = [0, 1, 2, 3, 4];

/* ------------------------------------------------------------------ */
/* 对外数据模型                                                         */
/* ------------------------------------------------------------------ */

/** 归一化识别坐标点（0..1 / scale，与安卓 `Pair<Float, Float>` 对齐）。 */
export interface ImeInkPoint {
  x: number;
  y: number;
}

/** 显示用墨迹样本（绝不进入识别负载，Android `Ink`）。 */
export interface ImeInkSample {
  x: number;
  y: number;
  time: number;
  width: number;
}

/** 一次识别快照：`strokes` 为归一化笔画；`breaks` 为停顿边界（位于笔画之间）。 */
export interface ImeInkSnapshot {
  strokes: ImeInkPoint[][];
  breaks: number[];
}

/** 底部按键规格（八键行）。 */
export class ImeInkKeySpec {
  readonly id: string;
  readonly label: string;
  readonly weight: number;
  readonly accent: boolean;
  readonly space: boolean;

  constructor(
    id: string,
    label: string,
    weight: number = 1,
    accent: boolean = false,
    space: boolean = false
  ) {
    this.id = id;
    this.label = label;
    this.weight = weight;
    this.accent = accent;
    this.space = space;
  }
}

/** 底部八键行：符号、清空、退笔、中/英、空格、半/全、123、回车。 */
const INK_BOTTOM_KEYS: ImeInkKeySpec[] = [
  new ImeInkKeySpec('symbols', '符号', 1),
  new ImeInkKeySpec('clear', '清空', 1),
  new ImeInkKeySpec('backstroke', '退笔', 1),
  new ImeInkKeySpec('language', '中/英', 1.1),
  new ImeInkKeySpec('space', '空格', 2, false, true),
  new ImeInkKeySpec('width', '半/全', 1),
  new ImeInkKeySpec('numbers', '123', 1),
  new ImeInkKeySpec('enter', '回车', 1.15, true)
];

/* ------------------------------------------------------------------ */
/* 纯工具函数                                                          */
/* ------------------------------------------------------------------ */

/** 数值钳制；非有限值回退 min。 */
function clampNumber(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) return min;
  if (value < min) return min;
  if (value > max) return max;
  return value;
}

/** 合法化笔宽：非有限值回退默认 3，范围钳制 [1, 8]（Android `coerceIn(1, 8)`）。 */
export function clampImeInkWidth(width: number): number {
  if (!Number.isFinite(width)) return IME_INK_DEFAULT_WIDTH_VP;
  return clampNumber(width, IME_INK_WIDTH_MIN_VP, IME_INK_WIDTH_MAX_VP);
}

/** 合法化笔色：仅允许蓝/黑/红，其余回退默认蓝。 */
export function normalizeImeInkColor(color: number): number {
  if (color === IME_INK_COLOR_BLACK || color === IME_INK_COLOR_RED ||
    color === IME_INK_COLOR_BLUE) {
    return color;
  }
  return IME_INK_DEFAULT_COLOR;
}

/**
 * 将 0xAARRGGBB 数字色转为 Canvas 可用的 rgba() 字符串。
 * 不使用位运算：ArkTS 位运算会得到有符号 32 位整数，破坏高 alpha 的颜色。
 * `alpha` 为 0..1 透明度覆盖（省略时采用颜色自带 alpha）。
 */
export function imeInkColorCss(color: number, alphaOverride: number = -1): string {
  const value: number = Number.isFinite(color) ? Math.floor(color) : 0;
  const alphaByte: number = Math.floor(value / 16777216) % 256;
  const red: number = Math.floor(value / 65536) % 256;
  const green: number = Math.floor(value / 256) % 256;
  const blue: number = Math.floor(value) % 256;
  let alpha: number = alphaByte / 255;
  if (Number.isFinite(alphaOverride) && alphaOverride >= 0) {
    alpha = Math.min(1, alphaOverride);
  }
  return 'rgba(' + red.toString() + ', ' + green.toString() + ', ' + blue.toString() +
    ', ' + alpha.toFixed(3) + ')';
}

/** 构造归一化点。 */
function makeInkPoint(x: number, y: number): ImeInkPoint {
  return { x: x, y: y };
}

/** 构造显示样本。 */
function makeInkSample(x: number, y: number, time: number, width: number): ImeInkSample {
  return { x: x, y: y, time: time, width: width };
}

/** 构造快照。 */
function makeInkSnapshot(strokes: ImeInkPoint[][], breaks: number[]): ImeInkSnapshot {
  return { strokes: strokes, breaks: breaks };
}

/** 深拷贝笔画数组。 */
export function copyImeInkStrokes(ink: ImeInkPoint[][]): ImeInkPoint[][] {
  const result: ImeInkPoint[][] = [];
  for (let i: number = 0; i < ink.length; i++) {
    const source: ImeInkPoint[] = ink[i];
    const copy: ImeInkPoint[] = [];
    for (let j: number = 0; j < source.length; j++) {
      copy.push(makeInkPoint(source[j].x, source[j].y));
    }
    result.push(copy);
  }
  return result;
}

/** 深拷贝笔画区间 [from, to)。 */
function copyImeInkRange(ink: ImeInkPoint[][], from: number, to: number): ImeInkPoint[][] {
  const result: ImeInkPoint[][] = [];
  for (let i: number = from; i < to; i++) {
    const source: ImeInkPoint[] = ink[i];
    const copy: ImeInkPoint[] = [];
    for (let j: number = 0; j < source.length; j++) {
      copy.push(makeInkPoint(source[j].x, source[j].y));
    }
    result.push(copy);
  }
  return result;
}

/** 判断两个归一化笔画数组是否完全相等（安卓 `strokes == ink` 语义）。 */
export function sameImeInkStrokes(a: ImeInkPoint[][], b: ImeInkPoint[][]): boolean {
  if (a.length !== b.length) return false;
  for (let i: number = 0; i < a.length; i++) {
    const sa: ImeInkPoint[] = a[i];
    const sb: ImeInkPoint[] = b[i];
    if (sa.length !== sb.length) return false;
    for (let j: number = 0; j < sa.length; j++) {
      if (sa[j].x !== sb[j].x || sa[j].y !== sb[j].y) return false;
    }
  }
  return true;
}

/** `prefix` 是否为 `full` 的严格前缀（同长或更长返回 false）。 */
function isStrictImeInkPrefix(prefix: ImeInkPoint[][], full: ImeInkPoint[][]): boolean {
  if (prefix.length >= full.length) return false;
  for (let i: number = 0; i < prefix.length; i++) {
    const sp: ImeInkPoint[] = prefix[i];
    const sf: ImeInkPoint[] = full[i];
    if (sp.length !== sf.length) return false;
    for (let j: number = 0; j < sp.length; j++) {
      if (sp[j].x !== sf[j].x || sp[j].y !== sf[j].y) return false;
    }
  }
  return true;
}

/** 全部笔画的总点数。 */
export function inkTotalPoints(strokes: ImeInkPoint[][]): number {
  let total: number = 0;
  for (let i: number = 0; i < strokes.length; i++) {
    total += strokes[i].length;
  }
  return total;
}

/** 边界号是否在列表中。 */
function containsNumber(values: number[], target: number): boolean {
  for (let i: number = 0; i < values.length; i++) {
    if (values[i] === target) return true;
  }
  return false;
}

/**
 * 多字手写分组（对齐 `ImeInkOptions.groups`）：
 * - 空笔画返回整段单组；
 * - `stack=true` 时按 `breaks` 停顿边界分组；
 * - `horizontal=true` 时按水平间隔 `> 0.10` 分组；
 * - 最多 5 组，超出部分并入末组；若任何笔画为空则返回整段单组。
 */
export function imeInkGroups(
  ink: ImeInkPoint[][],
  breaks: number[],
  stack: boolean,
  horizontal: boolean = false
): ImeInkPoint[][][] {
  const groups: ImeInkPoint[][][] = [];
  if (ink.length === 0) return groups;
  for (let i: number = 0; i < ink.length; i++) {
    if (ink[i].length === 0) {
      groups.push(copyImeInkStrokes(ink));
      return groups;
    }
  }
  let start: number = 0;
  let right: number = 0;
  for (let i: number = 0; i < ink.length; i++) {
    const stroke: ImeInkPoint[] = ink[i];
    let minX: number = Number.POSITIVE_INFINITY;
    let maxX: number = Number.NEGATIVE_INFINITY;
    for (let j: number = 0; j < stroke.length; j++) {
      const x: number = stroke[j].x;
      if (x < minX) minX = x;
      if (x > maxX) maxX = x;
    }
    if (i > start && groups.length < IME_INK_MAX_GROUPS &&
      ((stack && containsNumber(breaks, i)) ||
        (horizontal && minX > right + IME_INK_HORIZONTAL_GAP))) {
      groups.push(copyImeInkRange(ink, start, i));
      start = i;
      right = 0;
    }
    if (maxX > right) right = maxX;
  }
  groups.push(copyImeInkRange(ink, start, ink.length));
  return groups;
}

/* ------------------------------------------------------------------ */
/* 叠加手写门禁（对齐 ImeOverlayInkGate.kt）                            */
/* ------------------------------------------------------------------ */

/**
 * 分离叠加手写与普通字母键手势路径：
 * 起于字母键的连续手势仅在明确离开按键（超过 slop）后才转为笔画；
 * 在此之前按键保留所有权，长按/上滑照常生效；拥有上滑副字符的按键额外保留
 * 陡峭上滑（`-dy > |dx| × SWIPE_RISE`）；空格行不可进入手写。
 */
export class ImeOverlayInkGate {
  /** 与仲裁器上滑判定同一斜率比（Android `SWIPE_RISE = 1.4f`）。 */
  static readonly SWIPE_RISE: number = 1.4;

  private readonly activationSlop: number;
  pointer: number = -1;
  armed: boolean = false;
  claiming: boolean = false;
  private upSwipeReserved: boolean = false;
  private startX: number = 0;
  private startY: number = 0;
  private threshold: number = 0;

  constructor(activationSlop: number) {
    this.activationSlop = Number.isFinite(activationSlop) && activationSlop >= 0
      ? activationSlop
      : 0;
    this.threshold = this.activationSlop;
  }

  /** 开始跟踪一个触点；`slop < 0` 或非有限时回退构造时的 `activationSlop`。 */
  begin(
    id: number,
    x: number,
    y: number,
    eligible: boolean,
    upSwipe: boolean = false,
    slop: number = -1
  ): void {
    this.pointer = id;
    this.startX = x;
    this.startY = y;
    this.threshold = Number.isFinite(slop) && slop >= 0 ? slop : this.activationSlop;
    this.armed = eligible && Number.isFinite(x) && Number.isFinite(y);
    this.upSwipeReserved = this.armed && upSwipe;
    this.claiming = false;
  }

  /** 位移决定性超过阈值且按键仍拥有手势流时转为笔画（只触发一次）。 */
  claim(x: number, y: number, keyOwnsStream: boolean): boolean {
    if (!this.armed || this.claiming || !keyOwnsStream) return false;
    if (!Number.isFinite(x) || !Number.isFinite(y)) return false;
    const dx: number = x - this.startX;
    const dy: number = y - this.startY;
    if (Math.sqrt(dx * dx + dy * dy) <= this.threshold) return false;
    if (this.upSwipeReserved && dy < 0 &&
      -dy > Math.abs(dx) * ImeOverlayInkGate.SWIPE_RISE) {
      return false;
    }
    this.armed = false;
    this.claiming = true;
    return true;
  }

  /** 按键已提交自身手势：永不事后转墨迹。 */
  abandon(): void {
    this.armed = false;
    this.upSwipeReserved = false;
  }

  /** 触点结束复位。 */
  end(): void {
    this.pointer = -1;
    this.armed = false;
    this.claiming = false;
    this.upSwipeReserved = false;
  }
}

/* ------------------------------------------------------------------ */
/* 命令控制器（等价安卓 ImeHandwritingView 的公开方法入口）              */
/* ------------------------------------------------------------------ */

/** 画布对控制器暴露的命令绑定（由组件在 aboutToAppear 填充）。 */
export class ImeInkCanvasBinding {
  reset: () => void = (): void => {};
  clear: () => void = (): void => {};
  backstroke: () => boolean = (): boolean => false;
  setInk: (ink: ImeInkPoint[][], breaks: number[]) => void =
    (_ink: ImeInkPoint[][], _breaks: number[]): void => {};
  flushRecognition: () => void = (): void => {};
  acceptsCandidatesFor: (ink: ImeInkPoint[][]) => boolean =
    (_ink: ImeInkPoint[][]): boolean => false;
  cancelStroke: () => void = (): void => {};
  feedDown: (x: number, y: number, timeMs: number) => boolean =
    (_x: number, _y: number, _timeMs: number): boolean => false;
  feedMove: (x: number, y: number, timeMs: number) => void =
    (_x: number, _y: number, _timeMs: number): void => {};
  feedUp: (x: number, y: number, timeMs: number) => void =
    (_x: number, _y: number, _timeMs: number): void => {};
  feedCancel: () => void = (): void => {};
  scheduleCommit: (action: () => void) => void =
    (_action: () => void): void => {};
}

/** 宿主命令控制器：未挂载时各方法安全降级。 */
export class ImeInkCanvasController {
  private binding: ImeInkCanvasBinding | null = null;

  /** 绑定已挂载的画布实例。 */
  attach(binding: ImeInkCanvasBinding): void {
    this.binding = binding;
  }

  /** 画布卸载时解除绑定。 */
  detach(): void {
    this.binding = null;
  }

  /** 复位画布（停止定时器、丢弃全部笔画，不回传负载）。 */
  reset(): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.reset();
  }

  /** 清空画布并回传空识别负载。 */
  clear(): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.clear();
  }

  /** 退最后一笔；返回是否确实退掉一笔。 */
  backstroke(): boolean {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) return binding.backstroke();
    return false;
  }

  /** 宿主下发受控墨迹（识别结果回显/会话恢复）；默认不含停顿边界。 */
  setInk(ink: ImeInkPoint[][], breaks: number[] = []): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.setInk(ink, breaks);
  }

  /** 若有等待中的延迟识别则立即执行。 */
  flushRecognition(): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.flushRecognition();
  }

  /** 当前画布是否仍对应该候选负载（非绘制中/非等待中且笔画完全一致）。 */
  acceptsCandidatesFor(ink: ImeInkPoint[][]): boolean {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) return binding.acceptsCandidatesFor(ink);
    return false;
  }

  /** 取消进行中的笔画（多指/取消事件）。 */
  cancelStroke(): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.cancelStroke();
  }

  /** 叠加模式事件注入：按下（返回是否接受为新笔画）。 */
  feedDown(x: number, y: number, timeMs: number): boolean {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) return binding.feedDown(x, y, timeMs);
    return false;
  }

  /** 叠加模式事件注入：移动。 */
  feedMove(x: number, y: number, timeMs: number): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.feedMove(x, y, timeMs);
  }

  /** 叠加模式事件注入：抬起。 */
  feedUp(x: number, y: number, timeMs: number): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.feedUp(x, y, timeMs);
  }

  /** 叠加模式事件注入：取消。 */
  feedCancel(): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.feedCancel();
  }

  /** 安排在提交截止（最后一次抬笔 + 600ms）执行动作；已有定时器被替换。 */
  scheduleCommit(action: () => void): void {
    const binding: ImeInkCanvasBinding | null = this.binding;
    if (binding !== null) binding.scheduleCommit(action);
  }
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeInkCanvas {
  /** 语义调色板（T01）；默认浅色自包含。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 基础笔宽（vp，对应 `ime_ink_width` 1–8 默认 3）。 */
  @Prop @Watch('handleInkOptionChanged') inkWidth: number = IME_INK_DEFAULT_WIDTH_VP;
  /** 笔色（0xAARRGGBB，蓝/黑/红，对应 `ime_ink_color` 默认蓝）。 */
  @Prop @Watch('handleInkOptionChanged') inkColor: number = IME_INK_DEFAULT_COLOR;
  /** 笔迹柔和淡化（对应 `ime_ink_fade` 默认 true）。 */
  @Prop @Watch('handleInkOptionChanged') inkFade: boolean = true;
  /** 动态笔锋（速度因子，对应 `ime_ink_dynamic` 默认 true）。 */
  @Prop @Watch('handleInkOptionChanged') inkDynamic: boolean = true;
  /** 自由手写背景色切换（无参考线；叠加模式恒透明）。 */
  @Prop @Watch('handleInkOptionChanged') freeWriting: boolean = false;
  /** 识别延迟（ms；0 = 抬笔立即识别，对应安卓 `recognitionDelayMs`）。 */
  @Prop @Watch('handleInkOptionChanged') recognitionDelayMs: number = 0;
  /** 减少动效门禁：真时冻结淡化动画并保持墨迹不透明。 */
  @Prop @Watch('handleInkOptionChanged') reducedMotion: boolean = false;
  /** 叠加模式：仅透明画布，不吃触摸，事件由控制器注入。 */
  @Prop @Watch('handleOverlayChanged') canvasOverlay: boolean = false;
  /** 交互/视觉可用门禁（blocked / listening / processing 时 false）。 */
  @Prop @Watch('handleEnabledChanged') isEnabled: boolean = true;
  /** 多字叠写开关（受控同步，对应 `ime_ink_stack` 默认 false = 单字）。 */
  @Prop @Watch('handleStackedPropChanged') multiCharStacked: boolean = false;
  /** 回车键标签（随编辑器 action：回车/前往/搜索/发送/完成/下一步）。 */
  @Prop enterLabel: string = '回车';

  /** 识别负载回调：归一化笔画 + 停顿边界（边界不进入坐标）。 */
  onInkChange: (ink: ImeInkPoint[][], breaks: number[]) => void =
    (_ink: ImeInkPoint[][], _breaks: number[]): void => {};
  /** 新笔画开始（安卓 `onStrokeStart`）。 */
  onStrokeStart: () => void = (): void => {};
  /** 笔画进行态变化回调（供外壳压制拖动/光标滑动）。 */
  onInkActiveChange: (active: boolean) => void = (_active: boolean): void => {};
  /** 手写面板按键动作（对齐 T03 ImeKeyAction）。 */
  onAction: (action: ImeKeyAction) => void = (_action: ImeKeyAction): void => {};
  /** 多字叠写/单字胶囊切换通知（宿主可持久化 `ime_ink_stack`）。 */
  onStackModeChange: (stacked: boolean) => void = (_stacked: boolean): void => {};

  /** 可选命令控制器（宿主绑定后调用 reset/clear/setInk/feed* 等）。 */
  controller: ImeInkCanvasController | null = null;

  /** 胶囊本地状态：多字叠写（true）/ 单字（false），接受 `multiCharStacked` 同步。 */
  @State private stackedLocal: boolean = false;
  /** 「半/全」标点宽度本地状态：true = 全角（Android `fullWidth = true`）。 */
  @State private fullWidthMarks: boolean = true;

  private context: CanvasRenderingContext2D =
    new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private canvasReady: boolean = false;
  private canvasWidth: number = 0;
  private canvasHeight: number = 0;
  /** 归一化识别笔画（每笔为点列表）；显示样本另存 `display`，永不混入。 */
  private strokes: ImeInkPoint[][] = [];
  /** 显示样本（含时间/笔宽），与 `strokes` 同长同索引。 */
  private display: ImeInkSample[][] = [];
  /** 多字停顿边界（笔画索引）。 */
  private pauses: number[] = [];
  private drawing: boolean = false;
  private pointer: number = -1;
  private waiting: boolean = false;
  private commitAt: number = 0;
  private recognitionTimerId: number = -1;
  private commitTimerId: number = -1;
  private fadeTimerId: number = -1;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.stackedLocal = this.multiCharStacked;
    const controller: ImeInkCanvasController | null = this.controller;
    if (controller !== null) {
      const binding: ImeInkCanvasBinding = new ImeInkCanvasBinding();
      binding.reset = (): void => {
        this.reset();
      };
      binding.clear = (): void => {
        this.clear();
      };
      binding.backstroke = (): boolean => {
        return this.backstroke();
      };
      binding.setInk = (ink: ImeInkPoint[][], breaks: number[]): void => {
        this.setInk(ink, breaks);
      };
      binding.flushRecognition = (): void => {
        this.flushRecognition();
      };
      binding.acceptsCandidatesFor = (ink: ImeInkPoint[][]): boolean => {
        return this.acceptsCandidatesFor(ink);
      };
      binding.cancelStroke = (): void => {
        this.cancelStroke();
      };
      binding.feedDown = (x: number, y: number, timeMs: number): boolean => {
        return this.feedDown(x, y, timeMs);
      };
      binding.feedMove = (x: number, y: number, timeMs: number): void => {
        this.feedMove(x, y, timeMs);
      };
      binding.feedUp = (x: number, y: number, timeMs: number): void => {
        this.feedUp(x, y, timeMs);
      };
      binding.feedCancel = (): void => {
        this.feedCancel();
      };
      binding.scheduleCommit = (action: () => void): void => {
        this.scheduleCommit(action);
      };
      controller.attach(binding);
    }
  }

  aboutToDisappear(): void {
    const controller: ImeInkCanvasController | null = this.controller;
    if (controller !== null) {
      controller.detach();
    }
    // 对齐 Android onDetachedFromWindow：绘制中取消笔画，随后清空全部定时器。
    this.canvasReady = false;
    this.cancelStroke();
    this.stopTimer();
    this.clearFadeTimer();
  }

  /* ---------------------------------------------------------------- */
  /* 属性变化（@Watch）                                                */
  /* ---------------------------------------------------------------- */

  private handleInkOptionChanged(): void {
    this.redraw();
  }

  private handleOverlayChanged(): void {
    this.cancelStroke();
    this.redraw();
  }

  private handleEnabledChanged(): void {
    if (!this.isEnabled) {
      this.cancelStroke();
      this.stopTimer();
    }
    this.redraw();
  }

  private handleStackedPropChanged(): void {
    if (this.stackedLocal !== this.multiCharStacked) {
      this.stackedLocal = this.multiCharStacked;
    }
  }

  /* ---------------------------------------------------------------- */
  /* 基础度量                                                          */
  /* ---------------------------------------------------------------- */

  /** 归一化比例：`max(width, height)` 至少 1（Android `scale`）。 */
  private inkScale(): number {
    const longest: number = Math.max(this.canvasWidth, this.canvasHeight);
    return longest > 1 ? longest : 1;
  }

  /** 当前基础笔宽（vp，钳制 1..8 默认 3）。 */
  private baseWidth(): number {
    return clampImeInkWidth(this.inkWidth);
  }

  /** 当前笔色（蓝/黑/红规范化）。 */
  private inkColorValue(): number {
    return normalizeImeInkColor(this.inkColor);
  }

  /** 是否启用淡化（减少动效时禁用，保持墨迹不透明）。 */
  private fadeEnabled(): boolean {
    return this.inkFade && !this.reducedMotion;
  }

  /* ---------------------------------------------------------------- */
  /* 定时器                                                            */
  /* ---------------------------------------------------------------- */

  private stopRecognitionTimer(): void {
    if (this.recognitionTimerId !== -1) {
      clearTimeout(this.recognitionTimerId);
      this.recognitionTimerId = -1;
    }
  }

  private stopCommitTimer(): void {
    if (this.commitTimerId !== -1) {
      clearTimeout(this.commitTimerId);
      this.commitTimerId = -1;
    }
  }

  /** 对齐 Android stopTimer：移除识别与自动提交定时器，清等待态。 */
  private stopTimer(): void {
    this.stopRecognitionTimer();
    this.stopCommitTimer();
    this.waiting = false;
  }

  private clearFadeTimer(): void {
    if (this.fadeTimerId !== -1) {
      clearTimeout(this.fadeTimerId);
      this.fadeTimerId = -1;
    }
  }

  /** 淡化渐隐：仍在动画窗口内则安排下一帧重绘（减少动效/无淡化时不安排）。 */
  private syncFadeTimer(animate: boolean): void {
    if (!animate || this.reducedMotion) {
      this.clearFadeTimer();
      return;
    }
    if (this.fadeTimerId !== -1) return;
    this.fadeTimerId = setTimeout(() => {
      this.fadeTimerId = -1;
      this.redraw();
    }, IME_INK_FRAME_MS);
  }

  /* ---------------------------------------------------------------- */
  /* 笔迹数据                                                          */
  /* ---------------------------------------------------------------- */

  private removePause(index: number): void {
    const kept: number[] = [];
    for (let i: number = 0; i < this.pauses.length; i++) {
      if (this.pauses[i] !== index) kept.push(this.pauses[i]);
    }
    this.pauses = kept;
  }

  private latestDisplaySample(): ImeInkSample | null {
    if (this.display.length === 0) return null;
    const lastStroke: ImeInkSample[] = this.display[this.display.length - 1];
    if (lastStroke.length === 0) return null;
    return lastStroke[lastStroke.length - 1];
  }

  /** 当前快照（深拷贝；停顿边界过滤到当前笔画数以内，对齐 Android `snapshot`）。 */
  private buildSnapshot(): ImeInkSnapshot {
    const strokesCopy: ImeInkPoint[][] = copyImeInkStrokes(this.strokes);
    const breaks: number[] = [];
    for (let i: number = 0; i < this.pauses.length; i++) {
      const boundary: number = this.pauses[i];
      if (boundary < this.strokes.length) breaks.push(boundary);
    }
    return makeInkSnapshot(strokesCopy, breaks);
  }

  private runRecognition(): void {
    this.waiting = false;
    this.recognitionTimerId = -1;
    const snapshot: ImeInkSnapshot = this.buildSnapshot();
    this.onInkChange(snapshot.strokes, snapshot.breaks);
  }

  /** 抬笔：重设 600ms 提交截止；延迟 0 立即识别，否则进入等待态并起定时器。 */
  private penUp(): void {
    this.stopTimer();
    this.commitAt = Date.now() + IME_INK_COMMIT_DEADLINE_MS;
    if (this.recognitionDelayMs <= 0) {
      this.runRecognition();
      return;
    }
    this.waiting = true;
    this.recognitionTimerId = setTimeout(() => {
      this.recognitionTimerId = -1;
      this.runRecognition();
    }, this.recognitionDelayMs);
  }

  /* ---------------------------------------------------------------- */
  /* 采样                                                              */
  /* ---------------------------------------------------------------- */

  /**
   * 记录一个触摸点：
   * - 坐标钳制到画布内并按 `max(w,h)` 归一化；
   * - 移动中距上一点不足 1vp 时丢弃；
   * - 单笔 ≥256 点或总点数 ≥4096 时隔点抽稀（保留末端钩，不截断长曲线）；
   * - 速度笔锋：`factor = clamp(1.2 / (1 + speed * 0.55), 0.45, 1.2)`，关闭动态时 1；
   * - 宽度平滑：`last.width * 0.65 + target * 0.35`。
   */
  private samplePoint(
    stroke: ImeInkPoint[],
    samples: ImeInkSample[],
    px: number,
    py: number,
    time: number,
    end: boolean
  ): void {
    if (!Number.isFinite(px) || !Number.isFinite(py)) return;
    const scale: number = this.inkScale();
    if (!(scale > 0) || !(this.canvasWidth > 0) || !(this.canvasHeight > 0)) return;
    const clampedX: number = clampNumber(px, 0, this.canvasWidth);
    const clampedY: number = clampNumber(py, 0, this.canvasHeight);
    const x: number = clampedX / scale;
    const y: number = clampedY / scale;
    const last: ImeInkSample | null = samples.length > 0 ? samples[samples.length - 1] : null;
    if (last !== null && !end) {
      const ddx: number = (x - last.x) * scale;
      const ddy: number = (y - last.y) * scale;
      if (Math.sqrt(ddx * ddx + ddy * ddy) < IME_INK_MIN_SAMPLE_DISTANCE_VP) return;
    }
    if (stroke.length >= IME_INK_MAX_STROKE_POINTS ||
      inkTotalPoints(this.strokes) >= IME_INK_MAX_POINTS) {
      if (stroke.length < 3) {
        if (stroke.length > 0) {
          stroke.pop();
          if (samples.length > 0) samples.pop();
        } else {
          return;
        }
      } else {
        for (let i: number = stroke.length - 2; i >= 1; i -= 2) {
          stroke.splice(i, 1);
          if (samples.length > i) samples.splice(i, 1);
        }
      }
    }
    let dt: number = 0;
    if (last !== null) dt = time - last.time;
    let speed: number = 0;
    if (last !== null && dt > 0) {
      const dx: number = (x - last.x) * scale;
      const dy: number = (y - last.y) * scale;
      speed = Math.sqrt(dx * dx + dy * dy) / dt;
    }
    const base: number = this.baseWidth();
    let factor: number = 1;
    if (this.inkDynamic) {
      factor = clampNumber(1.2 / (1 + speed * 0.55), 0.45, 1.2);
    }
    const target: number = base * factor;
    const width: number = last !== null ? last.width * 0.65 + target * 0.35 : target;
    stroke.push(makeInkPoint(x, y));
    samples.push(makeInkSample(x, y, time, width));
  }

  /** 向最后一笔（当前笔画）追加一个点。 */
  private sampleIntoLast(px: number, py: number, time: number, end: boolean): void {
    if (this.strokes.length === 0 || this.display.length === 0) return;
    this.samplePoint(
      this.strokes[this.strokes.length - 1],
      this.display[this.display.length - 1],
      px,
      py,
      time,
      end
    );
  }

  /* ---------------------------------------------------------------- */
  /* 对外公开方法（控制器/宿主直接调用）                                */
  /* ---------------------------------------------------------------- */

  /**
   * 宿主下发受控墨迹（识别回显/会话恢复）：
   * - 绘制中/等待中直接忽略；
   * - 与当前完全一致忽略；
   * - 早先识别的较短前缀（`ink.length < strokes.length` 且逐笔前缀相等）忽略，
   *   绝不抹掉更新的笔画；
   * - 其余情况清空停顿、深拷贝笔画并用基础笔宽重建显示样本。
   */
  setInk(ink: ImeInkPoint[][], breaks: number[] = []): void {
    if (this.drawing || this.waiting) return;
    if (sameImeInkStrokes(this.strokes, ink)) return;
    if (ink.length > 0 && ink.length < this.strokes.length &&
      isStrictImeInkPrefix(ink, this.strokes)) {
      return;
    }
    this.pauses = [];
    for (let i: number = 0; i < breaks.length; i++) {
      const boundary: number = breaks[i];
      if (Number.isFinite(boundary) && boundary >= 0 && boundary < ink.length) {
        this.pauses.push(Math.trunc(boundary));
      }
    }
    this.strokes = copyImeInkStrokes(ink);
    this.display = [];
    const now: number = Date.now();
    const width: number = this.baseWidth();
    for (let i: number = 0; i < this.strokes.length; i++) {
      const stroke: ImeInkPoint[] = this.strokes[i];
      const samples: ImeInkSample[] = [];
      for (let j: number = 0; j < stroke.length; j++) {
        samples.push(makeInkSample(stroke[j].x, stroke[j].y, now, width));
      }
      this.display.push(samples);
    }
    this.redraw();
  }

  /** 复位：停定时器、终止绘制、丢弃全部笔画与边界（不触发负载回调）。 */
  reset(): void {
    this.stopTimer();
    const wasDrawing: boolean = this.drawing;
    this.drawing = false;
    this.pointer = -1;
    this.pauses = [];
    this.strokes = [];
    this.display = [];
    this.redraw();
    if (wasDrawing) this.onInkActiveChange(false);
  }

  /** 清空：复位后回传空识别负载（对齐 Android `clear()`）。 */
  clear(): void {
    this.reset();
    const emptyStrokes: ImeInkPoint[][] = [];
    const emptyBreaks: number[] = [];
    this.onInkChange(emptyStrokes, emptyBreaks);
  }

  /**
   * 退最后一笔（对齐 Android `backstroke()`）：
   * 无笔画返回 false；否则停止定时器/终止绘制、移除最后一笔与末边界、
   * 重设 600ms 提交截止、回传快照并返回 true。
   */
  backstroke(): boolean {
    if (this.strokes.length === 0) return false;
    this.stopTimer();
    const wasDrawing: boolean = this.drawing;
    this.drawing = false;
    this.pointer = -1;
    this.strokes.pop();
    if (this.display.length > 0) this.display.pop();
    this.removePause(this.strokes.length);
    this.commitAt = Date.now() + IME_INK_COMMIT_DEADLINE_MS;
    this.redraw();
    const snapshot: ImeInkSnapshot = this.buildSnapshot();
    this.onInkChange(snapshot.strokes, snapshot.breaks);
    if (wasDrawing) this.onInkActiveChange(false);
    return true;
  }

  /**
   * 防误提交门禁：非绘制中、非等待中且当前笔画与 `ink` 完全一致（Android
   * `!drawing && !waiting && strokes == ink`）。
   */
  acceptsCandidatesFor(ink: ImeInkPoint[][]): boolean {
    return !this.drawing && !this.waiting && sameImeInkStrokes(this.strokes, ink);
  }

  /** 若延迟识别尚在等待则立即取消定时器并执行识别回调。 */
  flushRecognition(): void {
    if (!this.waiting) return;
    this.stopTimer();
    this.runRecognition();
  }

  /**
   * 在提交截止（最后一次抬笔 + 600ms）执行动作（Android `scheduleCommit`）：
   * 先移除旧定时器，再以 `max(0, commitAt - now)` 延时执行；回调前清空定时器句柄。
   */
  scheduleCommit(action: () => void): void {
    this.stopCommitTimer();
    const delay: number = Math.max(0, this.commitAt - Date.now());
    this.commitTimerId = setTimeout(() => {
      this.commitTimerId = -1;
      action();
    }, delay);
  }

  /**
   * 取消进行中的笔画（对齐 Android `cancelStroke`）：
   * 移除最后一笔；若配置了识别延迟且仍有剩余笔画则按抬笔流程重启识别；
   * 复位绘制态并重绘。
   */
  cancelStroke(): void {
    const wasDrawing: boolean = this.drawing;
    if (this.drawing && this.strokes.length > 0) {
      this.strokes.pop();
      if (this.display.length > 0) this.display.pop();
      if (this.recognitionDelayMs > 0 && this.strokes.length > 0) {
        this.penUp();
      }
    }
    this.drawing = false;
    this.pointer = -1;
    this.redraw();
    if (wasDrawing) this.onInkActiveChange(false);
  }

  /**
   * 按下（对齐 Android `feed` ACTION_DOWN）：
   * 上限 32 笔 / 4096 点；触发 `onStrokeStart`；移除同索引旧边界；
   * 上一笔末端距本次按下 ≥700ms 且启用多字叠写时记录停顿边界；
   * 停止定时器、建立新笔画并采首点。
   */
  feedDown(x: number, y: number, timeMs: number, pointerId: number = 0): boolean {
    if (!this.isEnabled || !(this.canvasWidth > 0) || !(this.canvasHeight > 0)) return false;
    if (this.strokes.length >= IME_INK_MAX_STROKES ||
      inkTotalPoints(this.strokes) >= IME_INK_MAX_POINTS) {
      return false;
    }
    const time: number = Number.isFinite(timeMs) ? timeMs : Date.now();
    this.onStrokeStart();
    const newIndex: number = this.strokes.length;
    this.removePause(newIndex);
    const last: ImeInkSample | null = this.latestDisplaySample();
    if (last !== null && time - last.time >= IME_INK_STACK_PAUSE_MS && this.stackedLocal) {
      this.pauses.push(newIndex);
    }
    this.stopTimer();
    this.drawing = true;
    this.pointer = pointerId;
    this.strokes.push([]);
    this.display.push([]);
    this.sampleIntoLast(x, y, time, false);
    this.onInkActiveChange(true);
    this.redraw();
    return true;
  }

  /** 移动（对齐 Android `feed` ACTION_MOVE）：仅绘制中且指针匹配时采点。 */
  feedMove(x: number, y: number, timeMs: number, pointerId: number = 0): void {
    if (!this.isEnabled || !this.drawing || this.pointer !== pointerId) return;
    const time: number = Number.isFinite(timeMs) ? timeMs : Date.now();
    this.sampleIntoLast(x, y, time, false);
    this.redraw();
  }

  /** 抬起（对齐 Android `feed` ACTION_UP）：采末点（end=true），复位绘制态并触发识别流程。 */
  feedUp(x: number, y: number, timeMs: number, pointerId: number = 0): void {
    if (!this.isEnabled || !this.drawing || this.pointer !== pointerId) return;
    const time: number = Number.isFinite(timeMs) ? timeMs : Date.now();
    this.sampleIntoLast(x, y, time, true);
    this.drawing = false;
    this.pointer = -1;
    this.penUp();
    this.redraw();
    this.onInkActiveChange(false);
  }

  /** 取消（对齐 Android `feed` ACTION_CANCEL）。 */
  feedCancel(): void {
    this.cancelStroke();
  }

  /** 取消交互：终止当前笔画并清除识别/提交定时器（外壳切换/收起时调用）。 */
  cancelInteractions(): void {
    this.cancelStroke();
    this.stopTimer();
  }

  /** 宿主/测试注入停顿边界（仅用于恢复 TimedInk 快照，边界过滤到当前笔画数内）。 */
  setInkBreaks(breaks: number[]): void {
    if (this.drawing || this.waiting) return;
    this.pauses = [];
    for (let i: number = 0; i < breaks.length; i++) {
      const boundary: number = breaks[i];
      if (Number.isFinite(boundary) && boundary >= 0 && boundary < this.strokes.length) {
        this.pauses.push(Math.trunc(boundary));
      }
    }
  }

  /* ---------------------------------------------------------------- */
  /* 手写面板按键                                                      */
  /* ---------------------------------------------------------------- */

  /** 发送动作前先冲刷延迟识别（对齐 Android `send()`）。 */
  private sendAction(action: ImeKeyAction): void {
    if (!this.isEnabled) return;
    this.flushRecognition();
    this.onAction(action);
  }

  private toggleStackMode(): void {
    if (!this.isEnabled) return;
    const next: boolean = !this.stackedLocal;
    this.stackedLocal = next;
    this.onStackModeChange(next);
    this.redraw();
  }

  private resolveMarks(): string[] {
    return this.fullWidthMarks ? INK_FULL_WIDTH_MARKS : INK_ASCII_MARKS;
  }

  private sideLabel(index: number): string {
    if (index === 0) return '⌫';
    const marks: string[] = this.resolveMarks();
    const markIndex: number = index - 1;
    return markIndex >= 0 && markIndex < marks.length ? marks[markIndex] : '';
  }

  private sideAccessibility(index: number): string {
    if (index === 0) return '退格，无笔画时删除字符';
    const label: string = this.sideLabel(index);
    return '标点 ' + label;
  }

  /**
   * 右侧竖排按键（对齐 Android `ime-handwriting-side`）：
   * 0 = 退格：优先退笔，无笔画时回退 Backspace；
   * 1..4 = 标点（全角/半角随「半/全」切换），发送前先冲刷识别。
   */
  private handleSideKey(index: number): void {
    if (!this.isEnabled) return;
    if (index === 0) {
      if (!this.backstroke()) {
        this.onAction(ImeKeyAction.BACKSPACE);
      }
      return;
    }
    const marks: string[] = this.resolveMarks();
    const markIndex: number = index - 1;
    if (markIndex >= 0 && markIndex < marks.length) {
      this.sendAction(ImeKeyAction.text(marks[markIndex]));
    }
  }

  private bottomKeyLabel(key: ImeInkKeySpec): string {
    return key.id === 'enter' ? this.enterLabel : key.label;
  }

  /**
   * 底部八键行动作（对齐 Android 8 键行 + 最新手写面板补充键）：
   * 符号 ToggleSymbols / 清空 clear / 退笔 backstroke / 中/英 Language /
   * 空格 Space / 半/全 切换标点全半角 / 123 ToggleNumbers / 回车 Enter。
   */
  private handleBottomKey(id: string): void {
    if (!this.isEnabled) return;
    if (id === 'symbols') {
      this.sendAction(ImeKeyAction.TOGGLE_SYMBOLS);
    } else if (id === 'clear') {
      this.clear();
    } else if (id === 'backstroke') {
      this.backstroke();
    } else if (id === 'language') {
      this.sendAction(ImeKeyAction.LANGUAGE);
    } else if (id === 'space') {
      this.sendAction(ImeKeyAction.SPACE);
    } else if (id === 'width') {
      this.fullWidthMarks = !this.fullWidthMarks;
    } else if (id === 'numbers') {
      this.sendAction(ImeKeyAction.TOGGLE_NUMBERS);
    } else if (id === 'enter') {
      this.sendAction(ImeKeyAction.ENTER);
    }
  }

  /* ---------------------------------------------------------------- */
  /* Canvas 触摸采集（面板模式）                                       */
  /* ---------------------------------------------------------------- */

  private firstTouchOf(event: TouchEvent): TouchObject | null {
    if (event.changedTouches.length > 0) return event.changedTouches[0];
    if (event.touches.length > 0) return event.touches[0];
    return null;
  }

  private findTouchById(list: TouchObject[], id: number): TouchObject | null {
    for (let i: number = 0; i < list.length; i++) {
      if (list[i].id === id) return list[i];
    }
    return null;
  }

  private activeTouchOf(event: TouchEvent): TouchObject | null {
    const inTouches: TouchObject | null = this.findTouchById(event.touches, this.pointer);
    if (inTouches !== null) return inTouches;
    return this.findTouchById(event.changedTouches, this.pointer);
  }

  private liftedTouchOf(event: TouchEvent): TouchObject | null {
    const inChanged: TouchObject | null = this.findTouchById(event.changedTouches, this.pointer);
    if (inChanged !== null) return inChanged;
    return this.findTouchById(event.touches, this.pointer);
  }

  /**
   * 面板画布触摸分发：单指绘制；多指/取消取消当前笔画；
   * 指针丢失按取消处理（对齐 Android `findPointerIndex < 0 → cancelStroke`）。
   */
  private handleCanvasTouch(event: TouchEvent): void {
    if (!this.isEnabled) return;
    const time: number = Date.now();
    if (event.type === TouchType.Down) {
      if (event.touches.length > 1) {
        this.cancelStroke();
        return;
      }
      if (this.drawing) {
        this.cancelStroke();
        return;
      }
      const touch: TouchObject | null = this.firstTouchOf(event);
      if (touch === null) return;
      this.feedDown(touch.x, touch.y, time, touch.id);
      return;
    }
    if (event.type === TouchType.Move) {
      if (!this.drawing) return;
      if (event.touches.length > 1) {
        this.cancelStroke();
        return;
      }
      const touch: TouchObject | null = this.activeTouchOf(event);
      if (touch === null) {
        this.cancelStroke();
        return;
      }
      this.feedMove(touch.x, touch.y, time, this.pointer);
      return;
    }
    if (event.type === TouchType.Up) {
      if (!this.drawing) return;
      const touch: TouchObject | null = this.liftedTouchOf(event);
      if (touch === null) {
        this.cancelStroke();
        return;
      }
      this.feedUp(touch.x, touch.y, time, this.pointer);
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.cancelStroke();
    }
  }

  /* ---------------------------------------------------------------- */
  /* Canvas 绘制                                                       */
  /* ---------------------------------------------------------------- */

  private updateCanvasSize(newValue: Area): void {
    const width: number = Number(newValue.width) || 0;
    const height: number = Number(newValue.height) || 0;
    if (width > 0) this.canvasWidth = width;
    if (height > 0) this.canvasHeight = height;
    this.redraw();
  }

  /** 背景：叠加模式不绘制；自由手写纯色 `0xFFE6E8EC`；否则顶到底浅灰渐变。 */
  private drawBackground(ctx: CanvasRenderingContext2D, width: number, height: number): void {
    if (this.canvasOverlay) return;
    if (this.freeWriting) {
      ctx.fillStyle = imeInkColorCss(IME_INK_FREE_WRITING_BG);
      ctx.fillRect(0, 0, width, height);
      return;
    }
    const gradient: CanvasGradient = ctx.createLinearGradient(0, 0, 0, height);
    gradient.addColorStop(0, imeInkColorCss(IME_INK_GRADIENT_TOP));
    gradient.addColorStop(1, imeInkColorCss(IME_INK_GRADIENT_BOTTOM));
    ctx.fillStyle = gradient;
    ctx.fillRect(0, 0, width, height);
  }

  /** 十字虚线参考线（仅面板模式且非自由手写，Android `!overlay && !freeWriting`）。 */
  private drawGuides(ctx: CanvasRenderingContext2D, width: number, height: number): void {
    if (this.canvasOverlay || this.freeWriting) return;
    ctx.strokeStyle = imeInkColorCss(IME_INK_GUIDE_COLOR);
    ctx.lineWidth = 1;
    ctx.setLineDash(INK_GUIDE_DASH);
    ctx.beginPath();
    ctx.moveTo(width / 2, 0);
    ctx.lineTo(width / 2, height);
    ctx.moveTo(0, height / 2);
    ctx.lineTo(width, height / 2);
    ctx.stroke();
    ctx.setLineDash(INK_EMPTY_DASH);
  }

  /**
   * 绘制全部可见笔画（对齐 Android `onDraw`）：
   * - 停顿边界之前的分组隐藏（`visibleFrom = max(breaks < display.length)`）；
   * - 透明度：非淡化或当前活动笔 = 1；否则 700ms 后按 `(255 - (age-700)*170/600)`
   *   从 255 降至 85（/255），1300ms 内继续动画；
   * - 单点笔画画实心圆（半径 = width/2）；多点逐段圆头连线（线宽 = 两样本均值）；
   * - 返回是否仍需渐隐重绘。
   */
  private drawStrokes(ctx: CanvasRenderingContext2D): boolean {
    const scale: number = this.inkScale();
    const now: number = Date.now();
    const fade: boolean = this.fadeEnabled();
    let animate: boolean = false;
    let maxPause: number = 0;
    for (let i: number = 0; i < this.pauses.length; i++) {
      const boundary: number = this.pauses[i];
      if (boundary < this.display.length && boundary > maxPause) maxPause = boundary;
    }
    const visibleFrom: number = maxPause;
    const color: number = this.inkColorValue();
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    for (let index: number = 0; index < this.display.length; index++) {
      const samples: ImeInkSample[] = this.display[index];
      if (index < visibleFrom || samples.length === 0) continue;
      const lastSample: ImeInkSample = samples[samples.length - 1];
      const age: number = Math.max(0, now - lastSample.time);
      const active: boolean = this.drawing && index === this.display.length - 1;
      let alpha: number = 1;
      if (fade && !active) {
        const rawAlpha: number = 255 - Math.max(0, age - IME_INK_FADE_START_MS) * 170 /
          IME_INK_FADE_SPAN_MS;
        alpha = clampNumber(rawAlpha, IME_INK_FADE_MIN_ALPHA, 255) / 255;
        if (age < IME_INK_FADE_ANIMATION_MS) animate = true;
      }
      const inkCss: string = imeInkColorCss(color, alpha);
      ctx.strokeStyle = inkCss;
      ctx.fillStyle = inkCss;
      if (samples.length === 1) {
        const only: ImeInkSample = samples[0];
        ctx.beginPath();
        ctx.arc(only.x * scale, only.y * scale, Math.max(only.width / 2, 0.5), 0, Math.PI * 2);
        ctx.fill();
      }
      for (let i: number = 1; i < samples.length; i++) {
        const a: ImeInkSample = samples[i - 1];
        const b: ImeInkSample = samples[i];
        ctx.lineWidth = Math.max((a.width + b.width) / 2, 0.5);
        ctx.beginPath();
        ctx.moveTo(a.x * scale, a.y * scale);
        ctx.lineTo(b.x * scale, b.y * scale);
        ctx.stroke();
      }
    }
    return animate;
  }

  private redraw(): void {
    if (!this.canvasReady) return;
    const width: number = this.canvasWidth;
    const height: number = this.canvasHeight;
    if (!(width > 0) || !(height > 0)) return;
    const ctx: CanvasRenderingContext2D = this.context;
    ctx.clearRect(0, 0, width, height);
    this.drawBackground(ctx, width, height);
    this.drawGuides(ctx, width, height);
    const animate: boolean = this.drawStrokes(ctx);
    this.syncFadeTimer(animate);
  }

  /* ---------------------------------------------------------------- */
  /* 视图                                                              */
  /* ---------------------------------------------------------------- */

  @Builder
  sideKey(index: number) {
    Button({ type: ButtonType.Normal }) {
      Text(this.sideLabel(index))
        .fontSize(IME_INK_SIDE_FONT_FP)
        .fontColor(this.palette.text)
        .maxLines(1)
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .width('100%')
    .layoutWeight(1)
    .padding(0)
    .backgroundColor(Color.Transparent)
    .borderRadius(0)
    .focusable(true)
    .enabled(this.isEnabled)
    .accessibilityText(this.sideAccessibility(index))
    .onClick(() => {
      this.handleSideKey(index);
    })
  }

  @Builder
  bottomKey(key: ImeInkKeySpec) {
    Button({ type: ButtonType.Normal }) {
      Text(this.bottomKeyLabel(key))
        .fontSize(IME_INK_BOTTOM_FONT_FP)
        .fontColor(key.accent ? IME_INK_ENTER_TEXT_COLOR : this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .layoutWeight(key.weight)
    .height(IME_INK_BOTTOM_ROW_HEIGHT_VP - IME_INK_KEY_MARGIN_V_VP * 2)
    .padding(0)
    .margin({
      left: IME_INK_KEY_MARGIN_H_VP,
      right: IME_INK_KEY_MARGIN_H_VP,
      top: IME_INK_KEY_MARGIN_V_VP,
      bottom: IME_INK_KEY_MARGIN_V_VP
    })
    .backgroundColor(key.accent ? IME_INK_ENTER_COLOR :
      (key.space ? this.palette.key : this.palette.auxiliary))
    .borderRadius(IME_INK_KEY_RADIUS_VP)
    .focusable(true)
    .enabled(this.isEnabled)
    .accessibilityText(this.bottomKeyLabel(key))
    .onClick(() => {
      this.handleBottomKey(key.id);
    })
  }

  @Builder
  inkCanvasSurface() {
    Canvas(this.context)
      .width('100%')
      .height('100%')
      .focusable(!this.canvasOverlay)
      .hitTestBehavior(this.canvasOverlay ? HitTestMode.None : HitTestMode.Default)
      .accessibilityText('手写画板，支持多笔画')
      .onReady(() => {
        this.canvasReady = true;
        this.redraw();
      })
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        this.updateCanvasSize(newValue);
      })
      .onTouch((event: TouchEvent) => {
        if (!this.canvasOverlay) this.handleCanvasTouch(event);
      })
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.canvasOverlay) {
        this.inkCanvasSurface()
      } else {
        Column() {
          Row() {
            Stack() {
              this.inkCanvasSurface()
            }
            .layoutWeight(1)
            .height('100%')
            .margin({ left: IME_INK_CANVAS_LEFT_MARGIN_VP })
            .borderRadius(IME_INK_CANVAS_RADIUS_VP)
            .clip(true)
            .border({ width: IME_INK_BORDER_WIDTH_VP, color: IME_INK_BORDER_COLOR })

            Column() {
              ForEach(INK_SIDE_INDICES, (index: number) => {
                this.sideKey(index)
              }, (index: number) => 'ink-side-' + index.toString() + ':' + this.sideLabel(index))
            }
            .width(IME_INK_SIDE_WIDTH_VP)
            .height('100%')
            .opacity(this.isEnabled ? 1 : 0.45)
          }
          .width('100%')
          .layoutWeight(1)

          Row() {
            ForEach(INK_BOTTOM_KEYS, (key: ImeInkKeySpec) => {
              this.bottomKey(key)
            }, (key: ImeInkKeySpec) => key.id + ':' + this.bottomKeyLabel(key))
          }
          .width('100%')
          .height(IME_INK_BOTTOM_ROW_HEIGHT_VP)
          .opacity(this.isEnabled ? 1 : 0.45)
        }
        .width('100%')
        .height('100%')

        Button({ type: ButtonType.Normal }) {
          Text(this.stackedLocal ? '多字叠写' : '单字')
            .fontSize(IME_INK_CAPSULE_FONT_FP)
            .fontColor(IME_INK_CAPSULE_TEXT_COLOR)
            .maxLines(1)
            .textAlign(TextAlign.Center)
        }
        .padding({
          left: IME_INK_CAPSULE_PADDING_H_VP,
          right: IME_INK_CAPSULE_PADDING_H_VP,
          top: IME_INK_CAPSULE_PADDING_V_VP,
          bottom: IME_INK_CAPSULE_PADDING_V_VP
        })
        .backgroundColor(IME_INK_CAPSULE_BG)
        .borderRadius(IME_INK_CAPSULE_RADIUS_VP)
        .position({
          x: IME_INK_CAPSULE_MARGIN_LEFT_VP,
          y: IME_INK_CAPSULE_MARGIN_TOP_VP
        })
        .focusable(true)
        .enabled(this.isEnabled)
        .opacity(this.isEnabled ? 1 : 0.45)
        .accessibilityText('手写模式：' + (this.stackedLocal ? '多字叠写' : '单字') + '，点击切换')
        .onClick(() => {
          this.toggleStackMode();
        })
      }
    }
    .width('100%')
    .height('100%')
  }
}

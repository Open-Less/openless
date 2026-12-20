/**
 * ImeMetricsModel —— T02 尺寸 / 排版 / 键几何纯模型
 *
 * 纯模型文件：无 UI、无框架组件依赖，可直接单测。
 * 坐标与尺寸单位全部为 vp（对齐安卓 dp 1:1，不再乘 density）。
 *
 * 对齐安卓真源：
 * - OpenLessImeService.kt：keyboard_height_dp 220–420 / 默认 300，
 *   keyboard_raise_dp 0–120 / 默认 0，keyboard_side_inset_dp 0–64
 * - ImeSurfaceLayout.kt：resolve(preferredKeyboard, desiredDraft, available, minimumKeyboard)
 * - ImeKeyboardModels.kt：ImePalette.keyRadius = round(16 × min(w/1080, h/628))
 * - ImeKeyGeometry.kt：keyFontScale 20/22/24/26 → 0.82/1.0/1.09/1.18，
 *   TILE_GAP_DP=12、PREEDIT_SP=15、EXPANDED_SP=19、tilePitch、
 *   rowTop/rowHeight 对称内缩 8×scale（行间距 16×scale）、inkOrigin、punctuationBaseline
 * - ImeRenderState.kt：Typography 候选 16/18.5/22、正文 16、说明 13、工具 11
 * - ImePresentation.kt：单手 24% 宽、悬浮 20% 宽，悬浮偏移默认 0.5
 * - ImeTypingPanel.kt：九键 21%/58%/21% 与列权重、分体缝宽 width/7、
 *   外半键内缩 0.5、九键分体列权重、键边距/水平键隙
 * - ImeFiveColumnBoard：5 列 4 行、行高 h/4、键隙 max(3vp, w/150)
 *
 * 交互契约：
 * - 高度单一来源，仅扩展（landscape / 体验差异）；任何模式切换不改变总高度；
 * - 重复测量不缩小（resolveSurfaceSize 为幂等纯函数，输入稳定则输出稳定）；
 * - 键圆角使用设计空间双通道公式，绝不退化为固定 dp。
 */

/* ------------------------------------------------------------------ */
/* 键盘高度 / 抬升 / 侧内缩                                             */
/* ------------------------------------------------------------------ */

/** 键盘高度偏好键（与安卓同名，值 1:1 转为 vp）。 */
export const IME_KEYBOARD_HEIGHT_KEY: string = 'keyboard_height_dp';
/** 默认键盘高度（vp）。 */
export const IME_KEYBOARD_HEIGHT_DEFAULT_VP: number = 300;
/** 最小键盘高度（vp，草稿挤压时保留）。 */
export const IME_KEYBOARD_HEIGHT_MIN_VP: number = 220;
/** 最大键盘高度（vp）。 */
export const IME_KEYBOARD_HEIGHT_MAX_VP: number = 420;

/** 键盘抬升偏好键（与安卓同名，值 1:1 转为 vp）。 */
export const IME_KEYBOARD_RAISE_KEY: string = 'keyboard_raise_dp';
/** 默认抬升（vp）。 */
export const IME_KEYBOARD_RAISE_DEFAULT_VP: number = 0;
/** 最小抬升（vp）。 */
export const IME_KEYBOARD_RAISE_MIN_VP: number = 0;
/** 最大抬升（vp）。 */
export const IME_KEYBOARD_RAISE_MAX_VP: number = 120;

/** 键盘侧边内缩偏好键（与安卓同名）。 */
export const IME_KEYBOARD_SIDE_INSET_KEY: string = 'keyboard_side_inset_dp';
/** 侧边内缩上限（vp，对齐安卓 0..64 coercion）。 */
export const IME_KEYBOARD_SIDE_INSET_MAX_VP: number = 64;

function clampNumber(value: number, min: number, max: number): number {
  return Math.min(Math.max(value, min), max);
}

function finiteOr(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

/** 将任意高度钳制到 220–420vp；非有限值回退到默认 300vp。 */
export function resolveKeyboardHeight(
  preferredVp: number = IME_KEYBOARD_HEIGHT_DEFAULT_VP,
): number {
  const raw: number = finiteOr(preferredVp, IME_KEYBOARD_HEIGHT_DEFAULT_VP);
  return clampNumber(raw, IME_KEYBOARD_HEIGHT_MIN_VP, IME_KEYBOARD_HEIGHT_MAX_VP);
}

/** 将任意抬升钳制到 0–120vp；非有限值回退到默认 0vp。 */
export function resolveKeyboardRaise(
  preferredVp: number = IME_KEYBOARD_RAISE_DEFAULT_VP,
): number {
  const raw: number = finiteOr(preferredVp, IME_KEYBOARD_RAISE_DEFAULT_VP);
  return clampNumber(raw, IME_KEYBOARD_RAISE_MIN_VP, IME_KEYBOARD_RAISE_MAX_VP);
}

/** 将侧边内缩钳制到 0–64vp；非有限值回退到 0vp。 */
export function resolveKeyboardSideInset(insetVp: number): number {
  const raw: number = finiteOr(insetVp, 0);
  return clampNumber(raw, 0, IME_KEYBOARD_SIDE_INSET_MAX_VP);
}

/* ------------------------------------------------------------------ */
/* 面板高度分配（键盘 + 草稿）                                           */
/* ------------------------------------------------------------------ */

/** `resolveSurfaceSize` 的结果（vp）：键盘高、草稿高及其总和。 */
export interface ImeSurfaceSize {
  keyboard: number;
  draft: number;
  total: number;
}

/**
 * 纯函数，镜像 ImeSurfaceLayout.resolve：
 * - available 先下限钳到 0；
 * - preferredKeyboard 上限受 available 限制；
 * - reservedKeys = minimumKeyboard 钳在 [0, preferred]；
 * - desiredDraft 上限为 limit - reservedKeys；
 * - keyboard 让位给 draft，但绝不击穿 minimumKeyboard（除非 available 本身不足）。
 */
export function resolveSurfaceSize(
  preferredKeyboard: number,
  desiredDraft: number,
  available: number,
  minimumKeyboard: number = IME_KEYBOARD_HEIGHT_MIN_VP,
): ImeSurfaceSize {
  const safeAvailable: number = finiteOr(available, 0);
  const limit: number = Math.max(0, safeAvailable);
  const preferred: number = clampNumber(
    finiteOr(preferredKeyboard, 0),
    0,
    limit,
  );
  const reservedKeys: number = clampNumber(
    finiteOr(minimumKeyboard, 0),
    0,
    preferred,
  );
  const draft: number = clampNumber(
    finiteOr(desiredDraft, 0),
    0,
    limit - reservedKeys,
  );
  const keyboard: number = Math.min(preferred, limit - draft);
  const result: ImeSurfaceSize = {
    keyboard: keyboard,
    draft: draft,
    total: keyboard + draft,
  };
  return result;
}

/* ------------------------------------------------------------------ */
/* 字号档                                                              */
/* ------------------------------------------------------------------ */

/** 按键字号档：小 20 / 标准 22 / 大 24 / 特大 26（偏好键 `ime_key_font_size`）。 */
export const IME_KEY_FONT_SIZES: number[] = [20, 22, 24, 26];
/** 默认按键字号档（标准 22 → 缩放 1.0）。 */
export const IME_KEY_FONT_DEFAULT_SIZE: number = 22;
/** 按键字号缩放下限。 */
export const IME_KEY_FONT_SCALE_MIN: number = 0.8;
/** 按键字号缩放上限。 */
export const IME_KEY_FONT_SCALE_MAX: number = 1.2;

/**
 * 按键字号档 → 主字形缩放系数。
 * 20 → 0.82、22 → 1.0、24 → 1.09、26 → 1.18，未知档 → 1.0，统一 clamp [0.8, 1.2]。
 * （仅缩放主字形；角标保持设计缩放，见 Android ImeTypingPanel。）
 */
export function keyFontScale(size: number): number {
  let scale: number = 1.0;
  if (size === 20) {
    scale = 0.82;
  } else if (size === 22) {
    scale = 1.0;
  } else if (size === 24) {
    scale = 1.09;
  } else if (size === 26) {
    scale = 1.18;
  }
  return clampNumber(scale, IME_KEY_FONT_SCALE_MIN, IME_KEY_FONT_SCALE_MAX);
}

/** 候选字号小档（gear 0）。 */
export const IME_CANDIDATE_SP_SMALL: number = 16;
/** 候选字号中档（gear 1，默认）。 */
export const IME_CANDIDATE_SP_MEDIUM: number = 18.5;
/** 候选字号大档（gear 2）。 */
export const IME_CANDIDATE_SP_LARGE: number = 22;
/** 正文字号（preedit 草稿 / 卡片刻度）。 */
export const IME_BODY_SP: number = 16;
/** 说明字号。 */
export const IME_CAPTION_SP: number = 13;
/** 工具字号。 */
export const IME_TOOL_SP: number = 11;
/** preedit 胶囊收起字号。 */
export const IME_PREEDIT_SP: number = 15;
/** preedit 胶囊展开字号。 */
export const IME_EXPANDED_SP: number = 19;

/** 候选字号档：0 → 16sp，2 → 22sp，其它（含 1/未知）→ 18.5sp。 */
export function candidateSp(gear: number): number {
  if (gear === 0) {
    return IME_CANDIDATE_SP_SMALL;
  }
  if (gear === 2) {
    return IME_CANDIDATE_SP_LARGE;
  }
  return IME_CANDIDATE_SP_MEDIUM;
}

/* ------------------------------------------------------------------ */
/* 键圆角与设计空间                                                     */
/* ------------------------------------------------------------------ */

/** 键设计空间宽（安卓 keyRadius 分母）。 */
export const IME_KEY_DESIGN_WIDTH: number = 1080;
/** 键设计空间高（安卓 keyRadius 分母，等于四行设计高之和）。 */
export const IME_KEY_DESIGN_HEIGHT: number = 628;
/** 键圆角设计常量（16 个设计单位，再乘双通道缩放）。 */
export const IME_KEY_RADIUS_DESIGN: number = 16;

/**
 * 键圆角公式（输入 vp；设计空间双通道，禁用固定 dp）：
 * round(16 × min(width / 1080, height / 628))。
 * 负值/非有限值按 0 处理。
 */
export function keyRadius(widthVp: number, heightVp: number): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  const height: number = Math.max(0, finiteOr(heightVp, 0));
  const scale: number = Math.min(
    width / IME_KEY_DESIGN_WIDTH,
    height / IME_KEY_DESIGN_HEIGHT,
  );
  return Math.round(IME_KEY_RADIUS_DESIGN * scale);
}

/* ------------------------------------------------------------------ */
/* 行高 / 行间距 / 键几何                                               */
/* ------------------------------------------------------------------ */

/**
 * 四行按键设计高度（vp 设计单位；156+158+158+156 = 628）。
 * 其他层（如 3 行符号/数字盘）每行统一 156。
 */
export const IME_ROW_DESIGN_HEIGHTS: number[] = [156, 158, 158, 156];
/** 单行设计高度（非 4 行布局使用）。 */
export const IME_ROW_DESIGN_HEIGHT_SINGLE: number = 156;
/** 每行上下各内缩的设计量（对称内缩 8×scale）。 */
export const IME_ROW_INSET_DESIGN: number = 8;
/** 相邻行之间的设计间距（上下各 8，合计 16×scale）。 */
export const IME_ROW_SPACING_DESIGN: number = 16;
/** 工具槽/瓦片间距（vp）。 */
export const IME_TILE_GAP_VP: number = 12;
/** 数字/符号层键间隙（vp）。 */
export const IME_KEY_GAP_VP: number = 3;
/** 字母层水平键间隙（vp）。 */
export const IME_LETTER_GAP_VP: number = 3.5;
/** 键间隙按宽度收缩的分母（w / 40）。 */
export const IME_GAP_WIDTH_DIVISOR: number = 40;

function rowInset(scale: number): number {
  // 对齐 Kotlin (8 * scale + .5f).toInt()（正数截断即 floor）。
  return Math.floor(IME_ROW_INSET_DESIGN * scale + 0.5);
}

/** 单侧行内缩（vp）：round(8 × scale)。 */
export function rowEdgeInset(scale: number): number {
  return rowInset(scale);
}

/** 行间距（vp）：上下各 8×scale，合计 16×scale。 */
export function rowSpacing(scale: number): number {
  return 2 * rowInset(scale);
}

/** 行顶坐标：先对共享行边界取整，再应用对称内缩。 */
export function rowTop(startDesign: number, scale: number): number {
  return Math.floor(startDesign * scale) + rowInset(scale);
}

/** 行高：相邻共享边界差再减去上下 2×8×scale。 */
export function rowHeight(
  startDesign: number,
  heightDesign: number,
  scale: number,
): number {
  return Math.floor((startDesign + heightDesign) * scale)
    - Math.floor(startDesign * scale)
    - 2 * rowInset(scale);
}

/** 五列盘（九键/笔画）列数。 */
export const IME_FIVE_COLUMN_COUNT: number = 5;
/** 五列盘行数（底行均分 4 行高，unitH = h/4）。 */
export const IME_FIVE_ROW_COUNT: number = 4;
/** 五列盘键间隙下限（vp）。 */
export const IME_FIVE_COLUMN_GAP_MIN_VP: number = 3;
/** 五列盘键间隙按宽度增长的分母（w/150）。 */
export const IME_FIVE_COLUMN_GAP_DIVISOR: number = 150;

/** 五列盘键间隙：max(3vp, width / 150)。 */
export function fiveColumnGapVp(widthVp: number): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  return Math.max(IME_FIVE_COLUMN_GAP_MIN_VP, width / IME_FIVE_COLUMN_GAP_DIVISOR);
}

/** 五列盘单行高度：height / 4。 */
export function fiveColumnRowHeightVp(heightVp: number): number {
  const height: number = Math.max(0, finiteOr(heightVp, 0));
  return height / IME_FIVE_ROW_COUNT;
}

/**
 * 瓦片节距（vp）：min(maxSide + gap, width / 4, height / 2)，下限 1。
 * 用于工具栏槽位等每行 4 个、每列 2 个的方形瓦片。
 */
export function tilePitch(
  widthVp: number,
  heightVp: number,
  maxSide: number,
  gap: number,
): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  const height: number = Math.max(0, finiteOr(heightVp, 0));
  return Math.max(
    1,
    Math.min(
      maxSide + gap,
      Math.min(Math.floor(width / 4), Math.floor(height / 2)),
    ),
  );
}

/** 键左边距内缩：max(5vp, width/24)，上限 width/8（对齐 KeyGrid.edgeInset）。 */
export const IME_KEY_EDGE_INSET_MIN_VP: number = 5;
/** 键边距内缩增长分母（width/24）。 */
export const IME_KEY_EDGE_INSET_DIVISOR: number = 24;
/** 键边距内缩上限分母（width/8）。 */
export const IME_KEY_EDGE_INSET_MAX_DIVISOR: number = 8;

export function keyEdgeInsetVp(widthVp: number): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  return Math.min(
    Math.max(IME_KEY_EDGE_INSET_MIN_VP, width / IME_KEY_EDGE_INSET_DIVISOR),
    width / IME_KEY_EDGE_INSET_MAX_DIVISOR,
  );
}

/** 非字母层水平键隙：dp(3) 且不超过 width/40。 */
export function keyGapVp(widthVp: number): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  return Math.min(IME_KEY_GAP_VP, width / IME_GAP_WIDTH_DIVISOR);
}

/** 水平键隙：字母层 3.5vp、其他层 3vp，均不超过 width/40。 */
export function horizontalGapVp(widthVp: number, letters: boolean): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  const preferred: number = letters ? IME_LETTER_GAP_VP : IME_KEY_GAP_VP;
  return Math.min(preferred, width / IME_GAP_WIDTH_DIVISOR);
}

/**
 * 将左对齐的字形原点（或基线）平移到可见墨迹居中位置。
 * 对齐 ImeKeyGeometry.inkOrigin(size, low, high) = (size - low - high) / 2。
 */
export function inkOrigin(size: number, low: number, high: number): number {
  return (size - low - high) / 2;
}

/**
 * 标点（，。）基线：墨迹居中基线 + 4×density。
 * 鸿蒙 vp 1:1 设计下 density 传 1（默认）。
 */
export function punctuationBaseline(
  height: number,
  top: number,
  bottom: number,
  density: number = 1,
): number {
  return inkOrigin(height, top, bottom) + 4 * density;
}

/* ------------------------------------------------------------------ */
/* 键盘形态比例：单手 / 悬浮 / 分体 / 九键 / 26 键                        */
/* ------------------------------------------------------------------ */

/** 左/右单手形态：左右合计留白占宽度的 24%。 */
export const IME_ONE_HAND_WIDTH_RATIO: number = 0.24;
/** 悬浮形态：左右合计留白占宽度的 20%。 */
export const IME_FLOATING_WIDTH_RATIO: number = 0.20;
/** 悬浮水平偏移默认值（0=靠左，1=靠右，0.5=居中）。 */
export const IME_FLOATING_OFFSET_DEFAULT: number = 0.5;

/** 键盘形态（与 ImePresentation.ImeKeyboardForm 对齐的纯模型枚举）。 */
export enum ImeMetricForm {
  Normal = 0,
  Left = 1,
  Right = 2,
  Floating = 3,
  Split = 4,
}

/** 形态左右留白（vp）。 */
export interface ImeFormInsets {
  left: number;
  right: number;
}

/** 形态宽度留白比例：单手 0.24、悬浮 0.20、普通/分体 0。 */
export function formWidthRatio(form: ImeMetricForm): number {
  if (form === ImeMetricForm.Left || form === ImeMetricForm.Right) {
    return IME_ONE_HAND_WIDTH_RATIO;
  }
  if (form === ImeMetricForm.Floating) {
    return IME_FLOATING_WIDTH_RATIO;
  }
  return 0;
}

/**
 * 形态左右留白（vp），镜像 ImePresentation.ImeKeyboardForm.insets：
 * - gap = floor(max(0, width) × ratio)；
 * - Right → left = gap、right = 0；
 * - Floating → left = floor(gap × clamp(offset, 0, 1))，right = gap - left；
 * - 其它 → left = right = 0。
 */
export function resolveFormInsets(
  widthVp: number,
  form: ImeMetricForm,
  floatingOffset: number = IME_FLOATING_OFFSET_DEFAULT,
): ImeFormInsets {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  const ratio: number = formWidthRatio(form);
  const gap: number = Math.floor(width * ratio);
  const offset: number = clampNumber(
    finiteOr(floatingOffset, IME_FLOATING_OFFSET_DEFAULT),
    0,
    1,
  );
  let left: number = 0;
  if (form === ImeMetricForm.Right) {
    left = gap;
  } else if (form === ImeMetricForm.Floating) {
    left = Math.floor(gap * offset);
  }
  const result: ImeFormInsets = { left: left, right: gap - left };
  return result;
}

/** 九键普通形态：左右工具轨各占 21%（中间数字/字母盘约 58%）。 */
export const IME_T9_RAIL_RATIO: number = 0.21;
/** 九键普通形态：中间盘占比约 58%（21/58/21）。 */
export const IME_T9_PAD_RATIO: number = 0.58;
/**
 * 九键普通形态 5 列权重（总 5.0）：[1.05, 0.9667, 0.9667, 0.9667, 1.05]；
 * 对应 ImeTypingPanel 的 ImeFiveColumnBoard(columnWeights)。
 */
export const IME_T9_NORMAL_COLUMN_WEIGHTS: number[] = [
  1.05, 0.9667, 0.9667, 0.9667, 1.05,
];
/**
 * 九键拇指分体列权重（总 7.6）：
 * 标点轨 0.85 / 数字盘 2.4 / 中缝互换 0.95 / 拼音盘 2.4 / 动作轨 1.0。
 * （参考鸿蒙 45/10/45 半区 + 10% 中央换位键语义。）
 */
export const IME_T9_SPLIT_COLUMN_WEIGHTS: number[] = [
  0.85, 2.4, 0.95, 2.4, 1.0,
];
/** 九键分体：单侧数字/拼音盘权重。 */
export const IME_T9_SPLIT_HALF_WEIGHT: number = 2.4;
/** 九键分体：中央换位键权重。 */
export const IME_T9_SPLIT_SWAP_WEIGHT: number = 0.95;
/** 九键分体：外侧槽位额外内缩（占列宽 25%）。 */
export const IME_T9_SPLIT_OUTER_INSET: number = 0.25;

/** 分体中央缝宽分母：缝宽 = width / 7。 */
export const IME_SPLIT_GAP_DIVISOR: number = 7;
/** 分体 A-L 行外半键内缩（相对该半区单键宽的 0.5 倍，中缝不动）。 */
export const IME_SPLIT_HALF_KEY_INSET: number = 0.5;
/** 普通 26 键 A-L 行外半键内缩（实际布局按 usableWidth / (权重和 + 1) 的半键留白）。 */
export const IME_LETTER_SECOND_ROW_INSET: number = 0.5;

/** 分体中央缝宽（vp）：width / 7。 */
export function splitGapVp(widthVp: number): number {
  const width: number = Math.max(0, finiteOr(widthVp, 0));
  return width / IME_SPLIT_GAP_DIVISOR;
}

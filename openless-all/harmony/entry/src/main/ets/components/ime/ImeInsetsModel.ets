/**
 * ImeInsetsModel —— T08 insets / 安全区 / 浮层钳制 / 键盘尺寸与位置调整范围
 *
 * 纯模型文件：无 UI、无框架组件依赖，可直接单测。
 * 坐标与尺寸单位全部为 vp（对齐安卓 dp 1:1，不再乘 density）。
 *
 * 对齐安卓真源：
 * - ImeWindowGeometry.kt：Insets / Frame / safeLocal / popup
 * - ImeGestureInsets.kt：fourSides（systemBars+cutout 与 mandatorySystemGestures 逐边 max）、
 *   bottom（含华为手势条 40dp 兜底）、clipTouchableRegion（用已布局 host 尺寸而非 decor）
 * - ImeVisibleGeometry.kt：root-local 可见矩形（非屏幕坐标）
 * - OpenLessImeService.kt：keyboard_height_dp 220–420/默认 300、keyboard_raise_dp 0–120/默认 0
 * - ImeFlexShell.kt：悬浮最小/最大高度、railReserve、lift 可用空间、bottom 锚定
 *
 * 交互契约：
 * - insets 只预留一次：框架已应用的偏移先减去，再做局部预留，绝不重复扣减；
 * - 触摸裁剪不得切掉最后一行键（使用 host 已布局高度并减去其已预留的底部 spacer 一次）；
 * - 弹窗 / 展开层 / 悬浮键盘一律钳制在安全区内，尺寸超界先收缩再定位。
 */

/** 四边 insets（vp，窗口坐标）。 */
export interface ImeInsets {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** 矩形帧（vp，窗口坐标或 root-local 坐标，视调用场景而定）。 */
export interface ImeFrame {
  left: number;
  top: number;
  right: number;
  bottom: number;
}

/** 二维位置（vp）。 */
export interface ImePosition {
  x: number;
  y: number;
}

/** 闭区间范围。 */
export interface ImeRange {
  min: number;
  max: number;
}

/** 键盘高度/抬升/位置可调整范围（vp）。 */
export interface ImeKeyboardAdjustmentRange {
  minHeight: number;
  maxHeight: number;
  minRaise: number;
  maxRaise: number;
  minX: number;
  maxX: number;
  minY: number;
  maxY: number;
}

/** 键盘尺寸/抬升偏好常量（对齐 OpenLessImeService.kt L5565-5577）。 */
export const IME_PREF_KEYBOARD_HEIGHT_DP: string = 'keyboard_height_dp';
export const IME_DEFAULT_KEYBOARD_HEIGHT_DP: number = 300;
export const IME_MIN_KEYBOARD_HEIGHT_DP: number = 220;
export const IME_MAX_KEYBOARD_HEIGHT_DP: number = 420;
export const IME_PREF_KEYBOARD_RAISE_DP: string = 'keyboard_raise_dp';
export const IME_DEFAULT_KEYBOARD_RAISE_DP: number = 0;
export const IME_MIN_KEYBOARD_RAISE_DP: number = 0;
export const IME_MAX_KEYBOARD_RAISE_DP: number = 120;

/** 悬浮键盘尺寸范围（对齐 ImeFlexShell.kt onMeasure）。 */
export const IME_FLOATING_MIN_HEIGHT_DP: number = 260;
export const IME_FLOATING_MAX_HEIGHT_DP: number = 520;
export const IME_FLOATING_MIN_WIDTH_DP: number = 316;

/** 隐藏导航条 / 强制手势的华为兜底高度（对齐 ImeGestureInsets.bottom）。 */
export const IME_GESTURE_FALLBACK_DP: number = 40;

/** 停靠尺寸编辑侧边内缩上限（对齐 ImeDockedPositionEditor）。 */
export const IME_SIDE_INSET_MAX_DP: number = 64;

function clampNumber(value: number, min: number, max: number): number {
  if (!Number.isFinite(value)) {
    return min;
  }
  const low: number = Math.min(min, max);
  const high: number = Math.max(min, max);
  if (value < low) {
    return low;
  }
  if (value > high) {
    return high;
  }
  return value;
}

function clamp01(value: number): number {
  return clampNumber(value, 0, 1);
}

function nonNegative(value: number): number {
  return clampNumber(value, 0, Number.MAX_SAFE_INTEGER);
}

/** 零 insets。 */
export function zeroInsets(): ImeInsets {
  return { left: 0, top: 0, right: 0, bottom: 0 };
}

/** 构造 insets（负值按 0 归一）。 */
export function insetsOf(left: number, top: number, right: number, bottom: number): ImeInsets {
  return {
    left: nonNegative(left),
    top: nonNegative(top),
    right: nonNegative(right),
    bottom: nonNegative(bottom)
  };
}

/** 逐边取三者最大值（对齐 ImeGestureInsets.fourSides：bars+cutout 与 mandatoryGestures 逐边 max）。 */
export function mergeGestureInsets(bars: ImeInsets, cutout: ImeInsets, mandatoryGestures: ImeInsets): ImeInsets {
  return {
    left: Math.max(nonNegative(bars.left), Math.max(nonNegative(cutout.left), nonNegative(mandatoryGestures.left))),
    top: Math.max(nonNegative(bars.top), Math.max(nonNegative(cutout.top), nonNegative(mandatoryGestures.top))),
    right: Math.max(nonNegative(bars.right), Math.max(nonNegative(cutout.right), nonNegative(mandatoryGestures.right))),
    bottom: Math.max(nonNegative(bars.bottom), Math.max(nonNegative(cutout.bottom), nonNegative(mandatoryGestures.bottom)))
  };
}

/** 系统栏 + 刘海/挖孔 与 强制手势区的逐边 max（不含华为兜底）。 */
export function fourSides(barsAndCutout: ImeInsets, mandatoryGestures: ImeInsets): ImeInsets {
  return mergeGestureInsets(barsAndCutout, zeroInsets(), mandatoryGestures);
}

/**
 * 底部 insets：navigationBars 与 mandatorySystemGestures 取 max；
 * 当系统上报 0 且处于华为手势导航时使用布局测得的兜底高度，缺失时回退 40vp。
 */
export function bottomInset(
  bars: ImeInsets,
  mandatoryGestures: ImeInsets,
  huaweiGestureNavigation: boolean,
  measuredFallbackDp: number = 0
): number {
  const reported: number = Math.max(nonNegative(bars.bottom), nonNegative(mandatoryGestures.bottom));
  if (reported > 0 || !huaweiGestureNavigation) {
    return reported;
  }
  const fallback: number = nonNegative(measuredFallbackDp);
  return fallback > 0 ? fallback : IME_GESTURE_FALLBACK_DP;
}

/** 帧宽（不小于 0）。 */
export function frameWidth(frame: ImeFrame): number {
  return Math.max(0, frame.right - frame.left);
}

/** 帧高（不小于 0）。 */
export function frameHeight(frame: ImeFrame): number {
  return Math.max(0, frame.bottom - frame.top);
}

/** 空帧。 */
export function emptyFrame(left: number = 0, top: number = 0): ImeFrame {
  return { left: left, top: top, right: left, bottom: top };
}

/**
 * 一次性预留安全区（对齐 ImeWindowGeometry.safeLocal）：
 * 框架已应用的偏移 origin 先从 insets 中减去，再钳制到局部尺寸；
 * 本地坐标原点为 (0,0)，返回 root-local 安全帧。
 */
export function safeLocal(
  width: number,
  height: number,
  originX: number,
  originY: number,
  windowWidth: number,
  windowHeight: number,
  insets: ImeInsets
): ImeFrame {
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  const ox: number = Number.isFinite(originX) ? originX : 0;
  const oy: number = Number.isFinite(originY) ? originY : 0;
  const ww: number = Number.isFinite(windowWidth) ? windowWidth : 0;
  const wh: number = Number.isFinite(windowHeight) ? windowHeight : 0;
  const left: number = clampNumber(nonNegative(insets.left) - ox, 0, w);
  const top: number = clampNumber(nonNegative(insets.top) - oy, 0, h);
  const right: number = clampNumber(ww - nonNegative(insets.right) - ox, left, Math.max(left, w));
  const bottom: number = clampNumber(wh - nonNegative(insets.bottom) - oy, top, Math.max(top, h));
  return { left: left, top: top, right: right, bottom: bottom };
}

/** T12/T16/T32 约定入口：与 safeLocal 等价。 */
export function safeFrame(
  width: number,
  height: number,
  originX: number,
  originY: number,
  windowWidth: number,
  windowHeight: number,
  insets: ImeInsets
): ImeFrame {
  return safeLocal(width, height, originX, originY, windowWidth, windowHeight, insets);
}

/**
 * 弹窗钳制（对齐 ImeWindowGeometry.popup）：
 * 尺寸先收缩到安全帧内，再在安全帧内钳制锚点，任意角落都不越界。
 */
export function popup(anchorX: number, anchorY: number, width: number, height: number, safe: ImeFrame): ImeFrame {
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);
  const w: number = clampNumber(nonNegative(width), 0, safeW);
  const h: number = clampNumber(nonNegative(height), 0, safeH);
  const ax: number = Number.isFinite(anchorX) ? Math.trunc(anchorX) : safe.left;
  const ay: number = Number.isFinite(anchorY) ? Math.trunc(anchorY) : safe.top;
  const x: number = clampNumber(ax, safe.left, safe.right - w);
  const y: number = clampNumber(ay, safe.top, safe.bottom - h);
  return { left: x, top: y, right: x + w, bottom: y + h };
}

/** T12/T16/T32 约定入口：与 popup 等价。 */
export function clampPopup(anchorX: number, anchorY: number, width: number, height: number, safe: ImeFrame): ImeFrame {
  return popup(anchorX, anchorY, width, height, safe);
}

/** 位置约束到安全帧内（尺寸超界先收缩），返回左上角坐标。 */
export function clampPosition(desiredX: number, desiredY: number, width: number, height: number, safe: ImeFrame): ImePosition {
  const frame: ImeFrame = popup(desiredX, desiredY, width, height, safe);
  return { x: frame.left, y: frame.top };
}

/** 悬浮键盘位置：x 由 0–1 归一化偏移决定，y 由距底抬升量决定，均钳制在安全帧内。 */
export function floatingPosition(
  offsetX: number,
  lift: number,
  width: number,
  height: number,
  safe: ImeFrame,
  railReserve: number = 0
): ImePosition {
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);
  const rail: number = clampNumber(nonNegative(railReserve), 0, safeH);
  const w: number = clampNumber(nonNegative(width), 0, safeW);
  const h: number = clampNumber(nonNegative(height), 0, Math.max(0, safeH - rail));
  const gap: number = Math.max(0, safeW - w);
  const x: number = safe.left + Math.round(gap * clamp01(offsetX));
  const room: number = Math.max(0, safeH - rail - h);
  const liftClamped: number = clampNumber(nonNegative(lift), 0, room);
  const y: number = safe.top + rail + (room - liftClamped);
  return { x: x, y: y };
}

/** 键盘高度偏好归一：越界取边界，非法回退默认 300（对齐 panelHeightDp）。 */
export function resolveKeyboardHeightDp(value: number): number {
  if (!Number.isFinite(value)) {
    return IME_DEFAULT_KEYBOARD_HEIGHT_DP;
  }
  return clampNumber(value, IME_MIN_KEYBOARD_HEIGHT_DP, IME_MAX_KEYBOARD_HEIGHT_DP);
}

/** 键盘抬升偏好归一：0–120，非法回退默认 0（对齐 raiseHeightDp）。 */
export function resolveKeyboardRaiseDp(value: number): number {
  if (!Number.isFinite(value)) {
    return IME_DEFAULT_KEYBOARD_RAISE_DP;
  }
  return clampNumber(value, IME_MIN_KEYBOARD_RAISE_DP, IME_MAX_KEYBOARD_RAISE_DP);
}

/** 停靠键盘高度可调范围：220–420，并受安全帧高度约束（AC-09 无裁切）。 */
export function keyboardHeightRange(safeHeight: number = 0): ImeRange {
  const limit: number = nonNegative(safeHeight);
  if (limit <= 0) {
    return { min: IME_MIN_KEYBOARD_HEIGHT_DP, max: IME_MAX_KEYBOARD_HEIGHT_DP };
  }
  const min: number = Math.min(IME_MIN_KEYBOARD_HEIGHT_DP, limit);
  const max: number = Math.min(IME_MAX_KEYBOARD_HEIGHT_DP, Math.max(min, limit));
  return { min: min, max: max };
}

/** 悬浮键盘高度可调范围：260–520，并受可用高度约束。 */
export function floatingHeightRange(availableHeight: number): ImeRange {
  const limit: number = nonNegative(availableHeight);
  const min: number = Math.min(IME_FLOATING_MIN_HEIGHT_DP, limit);
  const max: number = Math.min(IME_FLOATING_MAX_HEIGHT_DP, Math.max(min, limit));
  return { min: min, max: max };
}

/** 键盘 body 上方可用于抬升/抬起的空间（对齐 ImeFlexShell.kt room）。 */
export function liftRoom(safe: ImeFrame, visualHeight: number, railReserve: number = 0): number {
  const safeH: number = frameHeight(safe);
  const rail: number = nonNegative(railReserve);
  return Math.max(0, safeH - rail - nonNegative(visualHeight));
}

/** 停靠键盘底部锚定的 y 坐标（对齐 ImeFlexShell.kt bottom-anchor）。 */
export function dockedBottomY(safe: ImeFrame, visualHeight: number): number {
  return Math.max(safe.top, safe.bottom - nonNegative(visualHeight));
}

/**
 * 键盘高度/抬升/位置完整调整范围：
 * - 高度：停靠 220–420（或悬浮 260–520）并按安全帧收缩；
 * - 抬升：0–120 且不超过 liftRoom；
 * - 位置：x/y 在安全帧内可移动区间（悬浮 rail 上方预留）。
 */
export function keyboardAdjustmentRange(
  safe: ImeFrame,
  width: number,
  height: number,
  railReserve: number = 0,
  floating: boolean = false
): ImeKeyboardAdjustmentRange {
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);
  const rail: number = clampNumber(nonNegative(railReserve), 0, safeH);
  const usableH: number = Math.max(0, safeH - rail);
  const heightRange: ImeRange = floating ? floatingHeightRange(usableH) : keyboardHeightRange(usableH);
  const currentH: number = clampNumber(nonNegative(height), heightRange.min, heightRange.max);
  const currentW: number = clampNumber(nonNegative(width), 0, safeW);
  const room: number = Math.max(0, usableH - currentH);
  const minY: number = safe.top + rail;
  const maxY: number = minY + room;
  const minX: number = safe.left;
  const maxX: number = safe.left + Math.max(0, safeW - currentW);
  return {
    minHeight: heightRange.min,
    maxHeight: heightRange.max,
    minRaise: IME_MIN_KEYBOARD_RAISE_DP,
    maxRaise: Math.min(IME_MAX_KEYBOARD_RAISE_DP, room),
    minX: minX,
    maxX: maxX,
    minY: minY,
    maxY: maxY
  };
}

/**
 * 触摸区域裁剪：与已布局 host 尺寸求交（对齐 ImeGestureInsets.clipTouchableRegion）。
 * host 已预留的底部 spacer 按 paddingBottom 扣减一次，裁剪不会切掉最后一行键。
 */
export function clipTouchableToHost(
  region: ImeFrame,
  hostLeft: number,
  hostTop: number,
  hostWidth: number,
  hostHeight: number,
  hostPaddingBottom: number
): ImeFrame {
  const hostRight: number = hostLeft + nonNegative(hostWidth);
  const safeHostHeight: number = Math.max(0, nonNegative(hostHeight) - nonNegative(hostPaddingBottom));
  const hostBottom: number = hostTop + safeHostHeight;
  const left: number = Math.max(region.left, hostLeft);
  const top: number = Math.max(region.top, hostTop);
  const right: number = Math.max(left, Math.min(region.right, hostRight));
  const bottom: number = Math.max(top, Math.min(region.bottom, hostBottom));
  return { left: left, top: top, right: right, bottom: bottom };
}

/** 矩形帧求交（空交集退化为点，不产生负宽高）。 */
export function intersectFrames(a: ImeFrame, b: ImeFrame): ImeFrame {
  const left: number = Math.max(a.left, b.left);
  const top: number = Math.max(a.top, b.top);
  const right: number = Math.max(left, Math.min(a.right, b.right));
  const bottom: number = Math.max(top, Math.min(a.bottom, b.bottom));
  return { left: left, top: top, right: right, bottom: bottom };
}

/** 平移帧（root-local 与 window 坐标互转，对齐 ImeVisibleGeometry.visible）。 */
export function translateFrame(frame: ImeFrame, dx: number, dy: number): ImeFrame {
  return { left: frame.left + dx, top: frame.top + dy, right: frame.right + dx, bottom: frame.bottom + dy };
}

/** root-local 可见矩形转为 window 坐标（不改变尺寸）。 */
export function rootLocalToWindow(frame: ImeFrame, rootOriginX: number, rootOriginY: number): ImeFrame {
  return translateFrame(frame, rootOriginX, rootOriginY);
}

/** 可见帧：空尺寸返回 null；否则平移 root 原点。 */
export function visibleFrame(
  viewLeft: number,
  viewTop: number,
  viewWidth: number,
  viewHeight: number,
  rootOriginX: number,
  rootOriginY: number
): ImeFrame | null {
  const w: number = nonNegative(viewWidth);
  const h: number = nonNegative(viewHeight);
  if (w <= 0 || h <= 0) {
    return null;
  }
  return {
    left: viewLeft + rootOriginX,
    top: viewTop + rootOriginY,
    right: viewLeft + rootOriginX + w,
    bottom: viewTop + rootOriginY + h
  };
}

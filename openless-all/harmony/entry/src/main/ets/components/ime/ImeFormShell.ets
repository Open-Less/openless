/**
 * ImeFormShell —— T12 键盘形态 / 悬浮外壳（ArkUI）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - ImeFlexShell.kt：拥有每页实际交互矩形；`form` 读 `ime_keyboard_form`；
 *   悬浮尺寸独立于停靠高度；角部把手覆盖内容不外扩；insets 变化才重排；
 *   悬浮拖拽偏移 `ime_floating_x/y`、宽高 `ime_floating_width_dp/height_dp`、
 *   透明度 `ime_floating_opacity`；`editorBaselineHeight` footprint 固定防窗口跳动；
 *   `dragHardwareTools`；motion gate 阻断时下发 CANCEL。
 * - ImePresentation.kt：`ImeKeyboardForm = Normal/Left/Right/Floating/Split`；
 *   `insets()`：Left/Right 24%、Floating 20% 宽；`ImeLocalFont` 四档。
 * - ImeFloatingControls.kt：悬浮控制条（透明度 45–100、切换/停靠、
 *   `switchAllowed = !capture && !busy`）。
 *
 * 交互契约：
 * - 普通 / 单手 / 悬浮 / 拇指 4 种模式对应 Normal / Left|Right / Floating / Split；
 * - 单手留白区三按钮：编辑键盘 / 切换方向 / 全键盘；
 * - 悬浮圆角（12vp）裁剪，顶部 rail 拖动、四角 32vp 热区缩放；拖拽期间仅预览，
 *   释放后才提交偏好，不改变提交的 Unicode（纯展示层，不触碰按键语义）；
 * - 手写笔迹进行中（inkActive）压制外壳拖动/缩放；motion gate 阻断时取消手势并
 *   下发 CANCEL；insets 只有变化时才重排；
 * - 字体切换经 `@Prop fontFamily` 下发（并提供 `@Provide('imeFontFamily')` 给注入内容）。
 *
 * 依赖：T01（ImeThemeTokens）、T02（ImeMetricsModel）、T03（ImeKeyboardModel）、
 * T08（ImeInsetsModel）。内容经 `@BuilderParam content` 注入，避免依赖其他面板文件。
 */

import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';
import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import {
  ImeMetricForm,
  ImeFormInsets,
  resolveFormInsets
} from './ImeMetricsModel';
import {
  ImeFrame,
  ImeInsets,
  ImePosition,
  zeroInsets,
  insetsOf,
  safeFrame,
  floatingPosition,
  liftRoom,
  frameWidth,
  frameHeight,
  IME_FLOATING_MIN_HEIGHT_DP,
  IME_FLOATING_MAX_HEIGHT_DP,
  IME_FLOATING_MIN_WIDTH_DP,
  IME_MIN_KEYBOARD_HEIGHT_DP,
  IME_MAX_KEYBOARD_HEIGHT_DP
} from './ImeInsetsModel';
import {
  ImeKeyboardForm,
  ImeKeyboardMode,
  parseImeKeyboardForm
} from './ImeKeyboardModel';

// ---------------------------------------------------------------------------
// 偏好键与几何/交互常量（存储名与键名对齐安卓 openless_ime_ui）
// ---------------------------------------------------------------------------

/** 与安卓一致的偏好存储名（升级不丢配置）。 */
export const IME_SHELL_PREFERENCES_NAME: string = 'openless_ime_ui';
/** 当前键盘形态（枚举名 Normal/Left/Right/Floating/Split）。 */
export const IME_SHELL_FORM_KEY: string = 'ime_keyboard_form';
/** 悬浮横向偏移（0–100，100=靠右），默认 50（居中）。 */
export const IME_SHELL_FLOATING_X_KEY: string = 'ime_floating_x';
/** 悬浮距底抬升量（vp，>=0）。 */
export const IME_SHELL_FLOATING_Y_KEY: string = 'ime_floating_y';
/** 悬浮键盘宽度（vp；0 表示自动 = 安全宽 × 0.8）。 */
export const IME_SHELL_FLOATING_WIDTH_KEY: string = 'ime_floating_width_dp';
/** 悬浮键盘高度（vp；0 表示自动 = 内容高度）。 */
export const IME_SHELL_FLOATING_HEIGHT_KEY: string = 'ime_floating_height_dp';
/** 悬浮透明度百分比（45–100）。 */
export const IME_SHELL_FLOATING_OPACITY_KEY: string = 'ime_floating_opacity';

export const IME_FLOATING_OPACITY_MIN: number = 45;
export const IME_FLOATING_OPACITY_MAX: number = 100;
export const IME_FLOATING_OPACITY_DEFAULT: number = 100;
export const IME_FLOATING_X_DEFAULT_PERCENT: number = 50;
/** 悬浮默认宽度比例（安全宽 × 0.8，即左右合计 20% 留白）。 */
export const IME_FLOATING_DEFAULT_WIDTH_RATIO: number = 0.8;
/** 悬浮顶部控制条（rail）高度上限。 */
export const IME_FLOATING_RAIL_HEIGHT_VP: number = 40;
/** 悬浮 rail 左右按钮宽度（Android dp(48)）。 */
export const IME_FLOATING_RAIL_BUTTON_VP: number = 48;
/** 单手留白区按钮列高度上限（Android dp(160)）。 */
export const IME_HAND_CONTROLS_MAX_HEIGHT_VP: number = 160;
/** 悬浮圆角半径（Android dp(12)）。 */
export const IME_SHELL_CORNER_RADIUS_VP: number = 12;
/** 悬浮角部把手热区（32vp，覆盖内容不外扩）。 */
export const IME_SHELL_CORNER_GRIP_VP: number = 32;
/** 悬浮上方透明占位（preedit）上限（Android dp(52)）。 */
export const IME_SHELL_MAX_OVERHANG_VP: number = 52;
/** 停靠高度编辑预留范围（420 - 220），footprint 固定用。 */
export const IME_SHELL_EDITOR_PREVIEW_ROOM_VP: number = IME_MAX_KEYBOARD_HEIGHT_DP - IME_MIN_KEYBOARD_HEIGHT_DP;
/** 悬浮拖动/缩放起手 slop（vp）。 */
export const IME_SHELL_DRAG_SLOP_VP: number = 8;
/** 紧凑硬件工具条默认尺寸（Android bar widthDp/heightDp）。 */
export const IME_HARDWARE_TOOL_WIDTH_VP: number = 168;
export const IME_HARDWARE_TOOL_HEIGHT_VP: number = 40;
/** 悬浮角部热区索引（0=左上 1=右上 2=左下 3=右下）。 */
const IME_SHELL_GRIP_INDICES: number[] = [0, 1, 2, 3];

// ---------------------------------------------------------------------------
// 纯模型：形态、字体、悬浮策略、偏好快照
// ---------------------------------------------------------------------------

/** 外壳取消交互原因（用于通知内容取消触控/按键，对齐 CancelReason）。 */
export enum ImeShellCancelReason {
  Geometry = 'geometry',
  Form = 'form',
  Motion = 'motion',
  Detach = 'detach'
}

/** 单手留白（按钮所在）边的位置。 */
export enum ImeShellGutterSide {
  None = 'none',
  Left = 'left',
  Right = 'right'
}

/** 本地字体四档（镜像 ImePresentation.ImeLocalFont）。 */
export enum ImeLocalFont {
  System = 'System',
  Sans = 'Sans',
  Serif = 'Serif',
  Mono = 'Mono'
}

export function imeLocalFontTitle(font: ImeLocalFont): string {
  if (font === ImeLocalFont.Sans) return '无衬线';
  if (font === ImeLocalFont.Serif) return '衬线';
  if (font === ImeLocalFont.Mono) return '等宽';
  return '系统默认';
}

/** 下发到 ArkUI fontFamily 的字体名；系统默认返回空串（由调用方回退默认字体）。 */
export function imeLocalFontFamily(font: ImeLocalFont): string {
  if (font === ImeLocalFont.Sans) return 'sans-serif';
  if (font === ImeLocalFont.Serif) return 'serif';
  if (font === ImeLocalFont.Mono) return 'monospace';
  return '';
}

export function nextImeLocalFont(font: ImeLocalFont): ImeLocalFont {
  if (font === ImeLocalFont.System) return ImeLocalFont.Sans;
  if (font === ImeLocalFont.Sans) return ImeLocalFont.Serif;
  if (font === ImeLocalFont.Serif) return ImeLocalFont.Mono;
  return ImeLocalFont.System;
}

/** 持久化 `ime_keyboard_form` 的取值（枚举名，与 parseImeKeyboardForm 互逆）。 */
export function imeShellFormPreference(form: ImeKeyboardForm): string {
  if (form === ImeKeyboardForm.Left) return 'Left';
  if (form === ImeKeyboardForm.Right) return 'Right';
  if (form === ImeKeyboardForm.Floating) return 'Floating';
  if (form === ImeKeyboardForm.Split) return 'Split';
  return 'Normal';
}

/** 形态展示标题（对齐 ImeKeyboardForm.title）。 */
export function imeShellFormTitle(form: ImeKeyboardForm): string {
  if (form === ImeKeyboardForm.Left) return '左单手';
  if (form === ImeKeyboardForm.Right) return '右单手';
  if (form === ImeKeyboardForm.Floating) return '悬浮';
  if (form === ImeKeyboardForm.Split) return '拇指分体';
  return '普通';
}

/** 形态循环（镜像 ImeKeyboardForm.next()）。 */
export function nextImeShellForm(form: ImeKeyboardForm): ImeKeyboardForm {
  if (form === ImeKeyboardForm.Normal) return ImeKeyboardForm.Left;
  if (form === ImeKeyboardForm.Left) return ImeKeyboardForm.Right;
  if (form === ImeKeyboardForm.Right) return ImeKeyboardForm.Floating;
  if (form === ImeKeyboardForm.Floating) return ImeKeyboardForm.Split;
  return ImeKeyboardForm.Normal;
}

/** 切换单手方向（Left ↔ Right；非单手时回落到 Left）。 */
export function toggleImeShellHandSide(form: ImeKeyboardForm): ImeKeyboardForm {
  if (form === ImeKeyboardForm.Left) return ImeKeyboardForm.Right;
  return ImeKeyboardForm.Left;
}

/**
 * 模式选择落到具体形态（普通/单手/悬浮/拇指 4 种模式）：
 * 单手保留当前左右手方向（未指定时默认 Right，对齐安卓 selectKeyboardForm(Right)）。
 */
export function imeShellFormForMode(form: ImeKeyboardForm, mode: ImeKeyboardMode): ImeKeyboardForm {
  if (mode === ImeKeyboardMode.OneHand) {
    if (form === ImeKeyboardForm.Left) return ImeKeyboardForm.Left;
    return ImeKeyboardForm.Right;
  }
  if (mode === ImeKeyboardMode.Floating) return ImeKeyboardForm.Floating;
  if (mode === ImeKeyboardMode.Thumb) return ImeKeyboardForm.Split;
  return ImeKeyboardForm.Normal;
}

/** ImeKeyboardForm → ImeMetricForm（T02 形态留白模型）。 */
export function imeShellMetricForm(form: ImeKeyboardForm): ImeMetricForm {
  if (form === ImeKeyboardForm.Left) return ImeMetricForm.Left;
  if (form === ImeKeyboardForm.Right) return ImeMetricForm.Right;
  if (form === ImeKeyboardForm.Floating) return ImeMetricForm.Floating;
  if (form === ImeKeyboardForm.Split) return ImeMetricForm.Split;
  return ImeMetricForm.Normal;
}

/**
 * 形态左右留白（vp），镜像 ImeKeyboardForm.insets：
 * 单手 Left/Right 24%、悬浮 20%、普通/拇指 0。
 */
export function imeShellFormInsets(
  form: ImeKeyboardForm,
  widthVp: number,
  floatingOffset: number = 0.5
): ImeFormInsets {
  return resolveFormInsets(widthVp, imeShellMetricForm(form), floatingOffset);
}

/** 悬浮透明度收敛到 45–100（整数百分比，对齐 ImeFloatingPolicy.opacity）。 */
export function clampImeFloatingOpacity(percent: number): number {
  return Math.round(clampNumber(percent, IME_FLOATING_OPACITY_MIN, IME_FLOATING_OPACITY_MAX));
}

/** 悬浮透明度作用到内容 alpha：仅悬浮形态生效，其余恒为 1。 */
export function imeFloatingAlpha(floating: boolean, percent: number): number {
  if (!floating) return 1;
  return clampImeFloatingOpacity(percent) / 100;
}

/** 悬浮切换门禁（对齐 ImeFloatingPolicy.switchAllowed）：采集或忙碌中禁止切换。 */
export function imeFloatingSwitchAllowed(capture: boolean, busy: boolean): boolean {
  return !capture && !busy;
}

/** 悬浮/形态偏好快照（存储键一一对应安卓 openless_ime_ui）。 */
export interface ImeShellPreferences {
  form: ImeKeyboardForm;
  floatingXPercent: number;
  floatingY: number;
  floatingWidthDp: number;
  floatingHeightDp: number;
  opacityPercent: number;
}

export function defaultImeShellPreferences(): ImeShellPreferences {
  return {
    form: ImeKeyboardForm.Normal,
    floatingXPercent: IME_FLOATING_X_DEFAULT_PERCENT,
    floatingY: 0,
    floatingWidthDp: 0,
    floatingHeightDp: 0,
    opacityPercent: IME_FLOATING_OPACITY_DEFAULT
  };
}

/** 偏好归一：越界/非法取边界或默认值。 */
export function normalizeImeShellPreferences(value: ImeShellPreferences): ImeShellPreferences {
  return {
    form: value.form,
    floatingXPercent: Math.round(clampNumber(value.floatingXPercent, 0, 100)),
    floatingY: Math.round(Math.max(0, finiteOr(value.floatingY, 0))),
    floatingWidthDp: Math.round(Math.max(0, finiteOr(value.floatingWidthDp, 0))),
    floatingHeightDp: Math.round(Math.max(0, finiteOr(value.floatingHeightDp, 0))),
    opacityPercent: clampImeFloatingOpacity(value.opacityPercent)
  };
}

/** 打开 openless_ime_ui 偏好库（形态 / 悬浮位置尺寸 / 透明度）。 */
export async function openImeShellPreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_SHELL_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

async function readNumberPreference(
  store: preferences.Preferences,
  key: string,
  fallback: number
): Promise<number> {
  const raw: preferences.ValueType = await store.get(key, fallback);
  if (typeof raw === 'number' && Number.isFinite(raw)) {
    return raw;
  }
  return fallback;
}

/** 读取形态与悬浮偏好快照（缺失键回退默认值并归一）。 */
export async function readImeShellPreferences(store: preferences.Preferences): Promise<ImeShellPreferences> {
  const rawForm: preferences.ValueType = await store.get(IME_SHELL_FORM_KEY, 'Normal');
  const formText: string = typeof rawForm === 'string' ? rawForm : 'Normal';
  const form: ImeKeyboardForm = parseImeKeyboardForm(formText);
  const xPercent: number = await readNumberPreference(
    store, IME_SHELL_FLOATING_X_KEY, IME_FLOATING_X_DEFAULT_PERCENT);
  const y: number = await readNumberPreference(store, IME_SHELL_FLOATING_Y_KEY, 0);
  const width: number = await readNumberPreference(store, IME_SHELL_FLOATING_WIDTH_KEY, 0);
  const height: number = await readNumberPreference(store, IME_SHELL_FLOATING_HEIGHT_KEY, 0);
  const opacity: number = await readNumberPreference(
    store, IME_SHELL_FLOATING_OPACITY_KEY, IME_FLOATING_OPACITY_DEFAULT);
  return normalizeImeShellPreferences({
    form: form,
    floatingXPercent: xPercent,
    floatingY: y,
    floatingWidthDp: width,
    floatingHeightDp: height,
    opacityPercent: opacity
  });
}

/** 写入形态与悬浮偏好并 flush（释放拖拽/缩放、切换形态时调用）。 */
export async function saveImeShellPreferences(
  store: preferences.Preferences,
  value: ImeShellPreferences
): Promise<void> {
  const normalized: ImeShellPreferences = normalizeImeShellPreferences(value);
  await store.put(IME_SHELL_FORM_KEY, imeShellFormPreference(normalized.form));
  await store.put(IME_SHELL_FLOATING_X_KEY, normalized.floatingXPercent);
  await store.put(IME_SHELL_FLOATING_Y_KEY, normalized.floatingY);
  await store.put(IME_SHELL_FLOATING_WIDTH_KEY, normalized.floatingWidthDp);
  await store.put(IME_SHELL_FLOATING_HEIGHT_KEY, normalized.floatingHeightDp);
  await store.put(IME_SHELL_FLOATING_OPACITY_KEY, normalized.opacityPercent);
  await store.flush();
}

// ---------------------------------------------------------------------------
// 纯模型：外壳几何（安全区 / 停靠留白 / 悬浮位置与缩放 / footprint）
// ---------------------------------------------------------------------------

/** 矩形（vp，root-local；用于悬浮尺寸预览与角部缩放）。 */
export interface ImeShellRect {
  left: number;
  top: number;
  width: number;
  height: number;
}

/** 外壳几何输入（全部为 vp；内容高度经 onAreaChange 实测）。 */
export interface ImeShellGeometryInput {
  width: number;
  height: number;
  originX: number;
  originY: number;
  windowWidth: number;
  windowHeight: number;
  insets: ImeInsets;
  form: ImeKeyboardForm;
  offsetX: number;
  lift: number;
  floatingWidthDp: number;
  floatingHeightDp: number;
  resizeRect: ImeShellRect | null;
  contentHeight: number;
  opacityPercent: number;
  voiceMode: boolean;
  choosingText: boolean;
  editorOpen: boolean;
  editorBaselineHeight: number;
  extensionHeight: number;
  hardwareOverlay: boolean;
  hardwareToolFrame: ImeShellRect | null;
}

/** 外壳几何结果（供渲染与 onBoundsChanged 回调）。 */
export interface ImeShellGeometry {
  safe: ImeFrame;
  bottomInset: number;
  form: ImeKeyboardForm;
  floating: boolean;
  hardwareOverlay: boolean;
  absolute: boolean;
  bodyLeft: number;
  bodyTop: number;
  bodyWidth: number;
  bodyHeight: number;
  bodyBounds: ImeFrame;
  bodyMinHeight: number;
  bodyMaxHeight: number;
  bodyRadius: number;
  opacity: number;
  insets: ImeFormInsets;
  gutterSide: ImeShellGutterSide;
  handControlsLeft: number;
  handControlsTop: number;
  handControlsWidth: number;
  handControlsHeight: number;
  handControlsBottomMargin: number;
  railReserve: number;
  railVisible: boolean;
  railLeft: number;
  railTop: number;
  railWidth: number;
  railHeight: number;
  gripsVisible: boolean;
  overhang: number;
  headroom: number;
  editorBaselineHeight: number;
  footprintHeight: number;
}

export function defaultImeShellGeometry(): ImeShellGeometry {
  return {
    safe: { left: 0, top: 0, right: 0, bottom: 0 },
    bottomInset: 0,
    form: ImeKeyboardForm.Normal,
    floating: false,
    hardwareOverlay: false,
    absolute: false,
    bodyLeft: 0,
    bodyTop: 0,
    bodyWidth: 0,
    bodyHeight: 0,
    bodyBounds: { left: 0, top: 0, right: 0, bottom: 0 },
    bodyMinHeight: IME_FLOATING_MIN_HEIGHT_DP,
    bodyMaxHeight: IME_FLOATING_MAX_HEIGHT_DP,
    bodyRadius: 0,
    opacity: 1,
    insets: { left: 0, right: 0 },
    gutterSide: ImeShellGutterSide.None,
    handControlsLeft: 0,
    handControlsTop: 0,
    handControlsWidth: 0,
    handControlsHeight: 0,
    handControlsBottomMargin: 0,
    railReserve: 0,
    railVisible: false,
    railLeft: 0,
    railTop: 0,
    railWidth: 0,
    railHeight: 0,
    gripsVisible: false,
    overhang: 0,
    headroom: 0,
    editorBaselineHeight: 0,
    footprintHeight: 0
  };
}

function finiteOr(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

function clampNumber(value: number, min: number, max: number): number {
  const safe: number = finiteOr(value, min);
  const low: number = Math.min(min, max);
  const high: number = Math.max(min, max);
  return Math.min(high, Math.max(low, safe));
}

function clamp01(value: number): number {
  return clampNumber(value, 0, 1);
}

/**
 * 安全区解析，镜像 ImeFlexShell.onMeasure：
 * insets 全 0 时直接用本地矩形；否则经 T08 safeFrame 只预留一次（先扣 origin）。
 */
export function resolveShellSafeFrame(
  width: number,
  height: number,
  originX: number,
  originY: number,
  windowWidth: number,
  windowHeight: number,
  insets: ImeInsets
): ImeFrame {
  const w: number = Math.max(0, finiteOr(width, 0));
  const h: number = Math.max(0, finiteOr(height, 0));
  if (insets.left === 0 && insets.top === 0 && insets.right === 0 && insets.bottom === 0) {
    return { left: 0, top: 0, right: w, bottom: h };
  }
  const ox: number = finiteOr(originX, 0);
  const oy: number = finiteOr(originY, 0);
  const ww: number = windowWidth > 0 ? windowWidth : w + ox;
  const wh: number = windowHeight > 0 ? windowHeight : h + oy;
  return safeFrame(w, h, ox, oy, ww, wh, insets);
}

/**
 * 悬浮键盘宽度（vp）：已保存宽度 > 0 优先，否则安全宽 × 0.8；
 * 下限 min(316, 安全宽)，上限安全宽（对齐 ImeFlexShell.onMeasure）。
 */
export function resolveFloatingWidthVp(safeWidth: number, floatingWidthDp: number): number {
  const safeW: number = Math.max(0, finiteOr(safeWidth, 0));
  if (safeW <= 0) return 0;
  const saved: number = finiteOr(floatingWidthDp, 0);
  const raw: number = saved > 0 ? saved : Math.floor(safeW * IME_FLOATING_DEFAULT_WIDTH_RATIO);
  const minW: number = Math.min(safeW, IME_FLOATING_MIN_WIDTH_DP);
  return clampNumber(raw, minW, safeW);
}

/**
 * 悬浮键盘高度（vp）：已保存高度 > 0 优先；否则用实测内容高度；
 * 范围 [min(260, 可用高), min(520, 可用高)]，未知时取最小高度兜底。
 */
export function resolveFloatingHeightVp(
  contentHeight: number,
  safeHeight: number,
  railReserve: number,
  floatingHeightDp: number
): number {
  const maxH: number = Math.max(1, finiteOr(safeHeight, 0) - Math.max(0, finiteOr(railReserve, 0)));
  const low: number = Math.min(maxH, IME_FLOATING_MIN_HEIGHT_DP);
  const high: number = Math.max(low, Math.min(maxH, IME_FLOATING_MAX_HEIGHT_DP));
  const saved: number = finiteOr(floatingHeightDp, 0);
  if (saved > 0) {
    return clampNumber(saved, low, high);
  }
  const measured: number = finiteOr(contentHeight, 0);
  if (measured > 0) {
    return clampNumber(measured, low, high);
  }
  return low;
}

/** 将任意矩形钳制在安全区内（宽高先收缩再定位，供硬件工具条用）。 */
function clampRectToSafe(rect: ImeShellRect, safe: ImeFrame): ImeShellRect {
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);
  const width: number = clampNumber(rect.width, 0, safeW);
  const height: number = clampNumber(rect.height, 0, safeH);
  const maxLeft: number = Math.max(safe.left, safe.right - width);
  const maxTop: number = Math.max(safe.top, safe.bottom - height);
  const left: number = clampNumber(rect.left, safe.left, maxLeft);
  const top: number = clampNumber(rect.top, safe.top, maxTop);
  return { left: left, top: top, width: width, height: height };
}

/**
 * 悬浮缩放预览矩形钳制：宽 [min(316, safeW), safeW]、高 [min(260, maxH), min(520, maxH)]，
 * 位置限制在安全帧内且位于 rail 预留下方。
 */
export function resolveImeShellResizeRect(
  rect: ImeShellRect,
  safe: ImeFrame,
  railReserve: number
): ImeShellRect {
  const safeW: number = frameWidth(safe);
  const rail: number = Math.max(0, finiteOr(railReserve, 0));
  const usableH: number = Math.max(1, frameHeight(safe) - rail);
  const safeH: number = Math.max(0, frameHeight(safe) - rail);
  const minW: number = Math.min(safeW, IME_FLOATING_MIN_WIDTH_DP);
  const width: number = clampNumber(rect.width, minW, Math.max(minW, safeW));
  const maxLeft: number = Math.max(safe.left, safe.right - width);
  const left: number = clampNumber(rect.left, safe.left, maxLeft);
  const lowH: number = Math.min(usableH, IME_FLOATING_MIN_HEIGHT_DP);
  const highH: number = Math.max(lowH, Math.min(usableH, IME_FLOATING_MAX_HEIGHT_DP));
  const height: number = clampNumber(rect.height, lowH, highH);
  const minTop: number = safe.top + rail;
  const maxTop: number = Math.max(minTop, safe.top + safeH - height);
  const top: number = clampNumber(rect.top, minTop, maxTop);
  return { left: left, top: top, width: width, height: height };
}

/**
 * 完整外壳几何解析（纯函数，镜像 ImeFlexShell onMeasure/onLayout）：
 * - 停靠：安全帧内底部锚定；单手 Left/Right 用 24% 留白与按钮列；普通/拇指铺满；
 * - 悬浮：圆角 12、20% 默认留白（80% 宽）、rail 上置、四角把手覆盖内容；
 * - 硬件工具条：按给定矩形钳制在安全区；
 * - footprint：停靠时 content + headroom + top inset + bottom inset；
 *   大小与位置编辑器打开期间保持 editorBaselineHeight 稳定，防窗口弹跳。
 */
export function resolveShellGeometry(input: ImeShellGeometryInput): ImeShellGeometry {
  const width: number = Math.max(0, finiteOr(input.width, 0));
  const height: number = Math.max(0, finiteOr(input.height, 0));
  const safe: ImeFrame = resolveShellSafeFrame(
    width, height, input.originX, input.originY, input.windowWidth, input.windowHeight, input.insets);
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);
  const hud: boolean = input.hardwareOverlay;
  const form: ImeKeyboardForm = hud ? ImeKeyboardForm.Normal : input.form;
  const floating: boolean = form === ImeKeyboardForm.Floating;
  const bottomInset: number = Math.max(0, height - safe.bottom);

  let bodyLeft: number = safe.left;
  let bodyTop: number = safe.bottom;
  let bodyWidth: number = safeW;
  let bodyHeight: number = Math.max(0, finiteOr(input.contentHeight, 0));
  let bodyMinHeight: number = IME_FLOATING_MIN_HEIGHT_DP;
  let bodyMaxHeight: number = IME_FLOATING_MAX_HEIGHT_DP;
  let bodyRadius: number = 0;
  let opacity: number = 1;
  let insets: ImeFormInsets = { left: 0, right: 0 };
  let gutterSide: ImeShellGutterSide = ImeShellGutterSide.None;
  let handControlsLeft: number = 0;
  let handControlsTop: number = 0;
  let handControlsWidth: number = 0;
  let handControlsHeight: number = 0;
  let handControlsBottomMargin: number = 0;
  let railReserve: number = 0;
  let railVisible: boolean = false;
  let railLeft: number = 0;
  let railTop: number = 0;
  let railWidth: number = 0;
  let railHeight: number = 0;
  let gripsVisible: boolean = false;
  const overhang: number = hud || floating
    ? 0
    : Math.min(IME_SHELL_MAX_OVERHANG_VP, Math.max(0, safeH - 1));
  let headroom: number = 0;
  let editorBaseline: number = finiteOr(input.editorBaselineHeight, 0);

  if (hud) {
    // 紧凑硬件工具条：宽度/高度独立于停靠高度，按工具位置钳制在安全区。
    bodyWidth = Math.min(IME_HARDWARE_TOOL_WIDTH_VP, safeW);
    bodyHeight = Math.min(IME_HARDWARE_TOOL_HEIGHT_VP, safeH);
    const raw: ImeShellRect = input.hardwareToolFrame !== null
      ? input.hardwareToolFrame
      : {
        left: safe.left,
        top: Math.max(safe.top, safe.bottom - bodyHeight),
        width: bodyWidth,
        height: bodyHeight
      };
    const clamped: ImeShellRect = clampRectToSafe(raw, safe);
    bodyLeft = clamped.left;
    bodyTop = clamped.top;
    bodyWidth = clamped.width;
    bodyHeight = clamped.height;
  } else if (floating) {
    railReserve = input.voiceMode ? 0 : Math.min(IME_FLOATING_RAIL_HEIGHT_VP, Math.floor(safeH / 4));
    const maxAvailH: number = Math.max(1, safeH - railReserve);
    bodyMinHeight = Math.min(maxAvailH, IME_FLOATING_MIN_HEIGHT_DP);
    bodyMaxHeight = Math.max(bodyMinHeight, Math.min(maxAvailH, IME_FLOATING_MAX_HEIGHT_DP));
    bodyWidth = resolveFloatingWidthVp(safeW, input.floatingWidthDp);
    bodyHeight = resolveFloatingHeightVp(input.contentHeight, safeH, railReserve, input.floatingHeightDp);
    if (input.resizeRect !== null) {
      const resolved: ImeShellRect = resolveImeShellResizeRect(input.resizeRect, safe, railReserve);
      bodyLeft = resolved.left;
      bodyTop = resolved.top;
      bodyWidth = resolved.width;
      bodyHeight = resolved.height;
    } else {
      const pos: ImePosition = floatingPosition(
        input.offsetX, input.lift, bodyWidth, bodyHeight, safe, railReserve);
      bodyLeft = pos.x;
      bodyTop = pos.y;
    }
    bodyRadius = IME_SHELL_CORNER_RADIUS_VP;
    opacity = imeFloatingAlpha(true, input.opacityPercent);
    insets = imeShellFormInsets(ImeKeyboardForm.Floating, safeW, input.offsetX);
    railVisible = !input.voiceMode && !input.choosingText && railReserve > 0;
    railLeft = bodyLeft;
    railTop = Math.max(safe.top, bodyTop - railReserve);
    railWidth = bodyWidth;
    railHeight = railReserve;
    gripsVisible = !input.voiceMode;
  } else if (form === ImeKeyboardForm.Left || form === ImeKeyboardForm.Right) {
    // 单手：留白 24%（Left=键盘靠左留白在右；Right=键盘靠右留白在左）。
    insets = imeShellFormInsets(form, safeW, 0.5);
    bodyWidth = Math.max(0, safeW - insets.left - insets.right);
    bodyLeft = safe.left + insets.left;
    bodyTop = Math.max(safe.top, safe.bottom - bodyHeight);
    gutterSide = form === ImeKeyboardForm.Right ? ImeShellGutterSide.Left : ImeShellGutterSide.Right;
    handControlsWidth = form === ImeKeyboardForm.Right ? insets.left : insets.right;
    handControlsLeft = form === ImeKeyboardForm.Right ? safe.left : bodyLeft + bodyWidth;
    const cap: number = Math.min(IME_HAND_CONTROLS_MAX_HEIGHT_VP, safeH);
    handControlsHeight = bodyHeight > 0 ? Math.min(cap, bodyHeight) : cap;
    handControlsHeight = Math.max(0, handControlsHeight);
    handControlsBottomMargin = Math.max(0, Math.floor((bodyHeight - handControlsHeight) / 2));
    handControlsTop = bodyHeight > 0
      ? bodyTop + handControlsBottomMargin
      : bodyTop;
  } else {
    // 普通 / 拇指分体：铺满安全宽（分体缝由键网格自身处理）。
    bodyWidth = safeW;
    bodyLeft = safe.left;
    bodyTop = Math.max(safe.top, safe.bottom - bodyHeight);
  }

  const normalHeadroom: number = (!hud && !floating)
    ? Math.max(0, Math.max(overhang, IME_SHELL_EDITOR_PREVIEW_ROOM_VP) -
      Math.max(0, finiteOr(input.extensionHeight, 0)))
    : 0;
  if (!hud && !floating && input.editorOpen) {
    if (editorBaseline <= 0) {
      editorBaseline = bodyHeight + normalHeadroom;
    }
    headroom = Math.max(0, editorBaseline - bodyHeight);
  } else {
    editorBaseline = 0;
    headroom = normalHeadroom;
  }
  const footprintHeight: number = hud
    ? bodyHeight
    : (floating ? bodyHeight + railReserve : bodyHeight + headroom + safe.top + bottomInset);

  const bodyBounds: ImeFrame = {
    left: bodyLeft,
    top: bodyTop,
    right: bodyLeft + bodyWidth,
    bottom: bodyTop + bodyHeight
  };
  return {
    safe: safe,
    bottomInset: bottomInset,
    form: form,
    floating: floating,
    hardwareOverlay: hud,
    absolute: floating || hud,
    bodyLeft: bodyLeft,
    bodyTop: bodyTop,
    bodyWidth: bodyWidth,
    bodyHeight: bodyHeight,
    bodyBounds: bodyBounds,
    bodyMinHeight: bodyMinHeight,
    bodyMaxHeight: bodyMaxHeight,
    bodyRadius: bodyRadius,
    opacity: opacity,
    insets: insets,
    gutterSide: gutterSide,
    handControlsLeft: handControlsLeft,
    handControlsTop: handControlsTop,
    handControlsWidth: handControlsWidth,
    handControlsHeight: handControlsHeight,
    handControlsBottomMargin: handControlsBottomMargin,
    railReserve: railReserve,
    railVisible: railVisible,
    railLeft: railLeft,
    railTop: railTop,
    railWidth: railWidth,
    railHeight: railHeight,
    gripsVisible: gripsVisible,
    overhang: overhang,
    headroom: headroom,
    editorBaselineHeight: editorBaseline,
    footprintHeight: footprintHeight
  };
}

/** 硬件工具条拖动（对齐 ImeFlexShell.dragHardwareTools）：位移后钳制在安全区。 */
export function dragHardwareToolFrame(
  current: ImeShellRect,
  dx: number,
  dy: number,
  safe: ImeFrame
): ImeShellRect {
  const moved: ImeShellRect = {
    left: current.left + finiteOr(dx, 0),
    top: current.top + finiteOr(dy, 0),
    width: current.width,
    height: current.height
  };
  return clampRectToSafe(moved, safe);
}

function sameFrame(a: ImeFrame, b: ImeFrame): boolean {
  return a.left === b.left && a.top === b.top && a.right === b.right && a.bottom === b.bottom;
}

function sameInsets(a: ImeInsets, b: ImeInsets): boolean {
  return a.left === b.left && a.top === b.top && a.right === b.right && a.bottom === b.bottom;
}

function sameGeometry(a: ImeShellGeometry, b: ImeShellGeometry): boolean {
  return a.form === b.form &&
    a.floating === b.floating &&
    a.hardwareOverlay === b.hardwareOverlay &&
    a.absolute === b.absolute &&
    a.bodyLeft === b.bodyLeft &&
    a.bodyTop === b.bodyTop &&
    a.bodyWidth === b.bodyWidth &&
    a.bodyHeight === b.bodyHeight &&
    a.bodyMinHeight === b.bodyMinHeight &&
    a.bodyMaxHeight === b.bodyMaxHeight &&
    a.bodyRadius === b.bodyRadius &&
    a.opacity === b.opacity &&
    a.insets.left === b.insets.left &&
    a.insets.right === b.insets.right &&
    a.gutterSide === b.gutterSide &&
    a.handControlsLeft === b.handControlsLeft &&
    a.handControlsTop === b.handControlsTop &&
    a.handControlsWidth === b.handControlsWidth &&
    a.handControlsHeight === b.handControlsHeight &&
    a.handControlsBottomMargin === b.handControlsBottomMargin &&
    a.railReserve === b.railReserve &&
    a.railVisible === b.railVisible &&
    a.railLeft === b.railLeft &&
    a.railTop === b.railTop &&
    a.railWidth === b.railWidth &&
    a.railHeight === b.railHeight &&
    a.gripsVisible === b.gripsVisible &&
    a.overhang === b.overhang &&
    a.headroom === b.headroom &&
    a.editorBaselineHeight === b.editorBaselineHeight &&
    a.footprintHeight === b.footprintHeight &&
    a.bottomInset === b.bottomInset &&
    sameFrame(a.safe, b.safe) &&
    sameFrame(a.bodyBounds, b.bodyBounds);
}

// ---------------------------------------------------------------------------
// 触控辅助（原始窗口坐标 + 多指/取消处理）
// ---------------------------------------------------------------------------

function firstTouchObject(event: TouchEvent): TouchObject | null {
  if (event.touches.length > 0) {
    return event.touches[0];
  }
  if (event.changedTouches.length > 0) {
    return event.changedTouches[0];
  }
  return null;
}

/** 原始窗口坐标（悬浮外壳移动时组件本地坐标会漂移，必须用 windowX/windowY）。 */
function touchRawX(touch: TouchObject): number {
  return Number.isFinite(touch.windowX) ? touch.windowX : touch.x;
}

function touchRawY(touch: TouchObject): number {
  return Number.isFinite(touch.windowY) ? touch.windowY : touch.y;
}

/** 未注入内容时的稳定空槽（不产生额外节点行为）。 */
@Builder
function emptyShellContent() {}

@Component
export struct ImeFormShell {
  /** 注入的键盘内容（T11 路由后的键盘/面板）；外壳只拥有交互矩形不重建内容。 */
  @BuilderParam content: () => void = emptyShellContent;

  /** 语义调色板（默认亮色；父组件下发 dark/light 解析结果）。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 形态（读 ime_keyboard_form 后由父组件下发；本地操作经 onFormChange 回传）。 */
  @Prop @Watch('handleFormPropChange') form: ImeKeyboardForm = ImeKeyboardForm.Normal;
  /** 窗口安全区 insets（vp）；只有变化时才重排。 */
  @Prop @Watch('handleLayoutInputChange') insets: ImeInsets = zeroInsets();
  /** 根在窗口中的原点与窗口尺寸（vp）；未知时按本地尺寸兜底。 */
  @Prop @Watch('handleLayoutInputChange') originX: number = 0;
  @Prop @Watch('handleLayoutInputChange') originY: number = 0;
  @Prop @Watch('handleLayoutInputChange') windowWidth: number = 0;
  @Prop @Watch('handleLayoutInputChange') windowHeight: number = 0;
  /** 悬浮语音形态：隐藏 rail、不预留 rail 高度。 */
  @Prop @Watch('handleLayoutInputChange') voiceMode: boolean = false;
  /** 预编辑胶囊替换 rail 时保持占用（railReserve 不变、rail 隐藏）。 */
  @Prop @Watch('handleLayoutInputChange') choosingText: boolean = false;
  /** 大小与位置编辑器打开：footprint 固定防窗口跳动。 */
  @Prop @Watch('handleLayoutInputChange') editorOpen: boolean = false;
  /** 工具扩展高度（vp）：从 headroom 中扣除以保持 footprint 恒定。 */
  @Prop @Watch('handleLayoutInputChange') extensionHeight: number = 0;
  /** 紧凑硬件工具条模式：形态强制 Normal、按工具条尺寸显示。 */
  @Prop @Watch('handleLayoutInputChange') hardwareOverlay: boolean = false;
  /** 字体切换经 @Prop 下发（并把同一值 @Provide 给注入内容）。 */
  @Prop @Watch('handleFontFamilyChange') fontFamily: string = '';
  /** 手写笔迹进行中：压制外壳拖动/缩放。 */
  @Prop @Watch('handleInkActiveChange') inkActive: boolean = false;
  /** motion gate 阻断：取消当前手势并下发 CANCEL。 */
  @Prop @Watch('handleMotionBlockedChange') motionBlocked: boolean = false;

  /** 供注入内容 @Consume('imeFontFamily') 的字体下发通道。 */
  @Provide('imeFontFamily') providedFontFamily: string = '';

  /** 形态变化回调（发起方同时已写入偏好）。 */
  onFormChange: (form: ImeKeyboardForm) => void = (form: ImeKeyboardForm) => {};
  /** 单手「编辑键盘」：打开停靠尺寸/位置编辑器（由宿主实现）。 */
  onEditKeyboard: () => void = () => {};
  /** 几何变化/运动阻断时通知内容取消交互（对齐 cancelContentTouches）。 */
  onCancelInteractions: (reason: ImeShellCancelReason) => void = (reason: ImeShellCancelReason) => {};
  /** 几何变化回调（实际交互矩形、footprint 等）。 */
  onBoundsChanged: (geometry: ImeShellGeometry) => void = (geometry: ImeShellGeometry) => {};
  /** 悬浮 rail 切换语音/打字（父组件切换 voiceMode）。 */
  onToggleVoice: () => void = () => {};
  /** 悬浮停靠回调（形态已切回 Normal 后触发）。 */
  onDock: () => void = () => {};
  /** 悬浮透明度变化回调（45–100）。 */
  onFloatingOpacityChange: (percent: number) => void = (percent: number) => {};

  @State private geometry: ImeShellGeometry = defaultImeShellGeometry();
  @State private activeForm: ImeKeyboardForm = ImeKeyboardForm.Normal;
  @State private floatingOffsetX: number = IME_FLOATING_X_DEFAULT_PERCENT / 100;
  @State private liftVp: number = 0;
  @State private floatingWidthDp: number = 0;
  @State private floatingHeightDp: number = 0;
  @State private opacityPercent: number = IME_FLOATING_OPACITY_DEFAULT;
  @State private previewResizeActive: boolean = false;
  @State private previewResizeLeft: number = 0;
  @State private previewResizeTop: number = 0;
  @State private previewResizeWidth: number = 0;
  @State private previewResizeHeight: number = 0;
  @State private contentHeight: number = 0;
  @State private rootWidth: number = 0;
  @State private rootHeight: number = 0;

  private appliedInsets: ImeInsets = zeroInsets();
  private editorBaselineHeight: number = 0;
  private hardwareToolRect: ImeShellRect | null = null;

  // 手势会话状态（非渲染状态）
  private railTracking: boolean = false;
  private dragging: boolean = false;
  private resizing: boolean = false;
  private resizeLeft: boolean = false;
  private resizeTop: boolean = false;
  private downX: number = 0;
  private downY: number = 0;
  private downOffsetX: number = 0.5;
  private downLift: number = 0;
  private downRect: ImeShellRect = { left: 0, top: 0, width: 0, height: 0 };

  // 偏好持久化与生命周期
  private store: preferences.Preferences | null = null;
  private loading: boolean = false;
  private dirty: boolean = false;
  private alive: boolean = false;

  aboutToAppear(): void {
    this.alive = true;
    this.providedFontFamily = this.fontFamily;
    this.activeForm = this.form;
    this.appliedInsets = insetsOf(this.insets.left, this.insets.top, this.insets.right, this.insets.bottom);
    this.recompute();
    this.loadPreferences();
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.finishGesture(false);
    this.onCancelInteractions(ImeShellCancelReason.Detach);
  }

  // -------------------------------------------------------------------------
  // 偏好加载/保存（openless_ime_ui）
  // -------------------------------------------------------------------------

  private async loadPreferences(): Promise<void> {
    if (this.loading) return;
    this.loading = true;
    try {
      const context: common.UIAbilityContext =
        this.getUIContext().getHostContext() as common.UIAbilityContext;
      const store: preferences.Preferences = await openImeShellPreferences(context);
      if (!this.alive) return;
      this.store = store;
      if (!this.dirty) {
        const loaded: ImeShellPreferences = await readImeShellPreferences(store);
        if (!this.alive) return;
        if (!this.dirty) {
          this.applyPreferences(loaded);
        }
      }
      if (this.dirty) {
        await saveImeShellPreferences(store, this.snapshotPreferences());
      }
    } catch (_) {
      console.warn('[OpenLess IME] ImeFormShell preferences unavailable');
    } finally {
      this.loading = false;
    }
  }

  private applyPreferences(value: ImeShellPreferences): void {
    const normalized: ImeShellPreferences = normalizeImeShellPreferences(value);
    this.floatingOffsetX = normalized.floatingXPercent / 100;
    this.liftVp = normalized.floatingY;
    this.floatingWidthDp = normalized.floatingWidthDp;
    this.floatingHeightDp = normalized.floatingHeightDp;
    this.opacityPercent = normalized.opacityPercent;
    if (normalized.form !== this.activeForm) {
      this.activeForm = normalized.form;
      this.onFormChange(normalized.form);
    }
    this.recompute();
  }

  private snapshotPreferences(): ImeShellPreferences {
    const value: ImeShellPreferences = {
      form: this.activeForm,
      floatingXPercent: Math.round(clamp01(this.floatingOffsetX) * 100),
      floatingY: Math.round(Math.max(0, this.liftVp)),
      floatingWidthDp: Math.round(Math.max(0, this.floatingWidthDp)),
      floatingHeightDp: Math.round(Math.max(0, this.floatingHeightDp)),
      opacityPercent: clampImeFloatingOpacity(this.opacityPercent)
    };
    return normalizeImeShellPreferences(value);
  }

  private persistPreferences(): void {
    this.writePreferences();
  }

  private async writePreferences(): Promise<void> {
    const store: preferences.Preferences | null = this.store;
    if (store === null) return;
    try {
      await saveImeShellPreferences(store, this.snapshotPreferences());
    } catch (_) {
      // 写入失败不阻塞交互；下一次交互会再次提交当前快照，不伪造保存成功。
    }
  }

  // -------------------------------------------------------------------------
  // 几何计算与回调
  // -------------------------------------------------------------------------

  private resizeRectForGeometry(): ImeShellRect | null {
    if (!this.previewResizeActive) return null;
    return {
      left: this.previewResizeLeft,
      top: this.previewResizeTop,
      width: this.previewResizeWidth,
      height: this.previewResizeHeight
    };
  }

  private geometryInput(): ImeShellGeometryInput {
    const resizeRect: ImeShellRect | null = this.resizeRectForGeometry();
    const input: ImeShellGeometryInput = {
      width: this.rootWidth,
      height: this.rootHeight,
      originX: this.originX,
      originY: this.originY,
      windowWidth: this.windowWidth,
      windowHeight: this.windowHeight,
      insets: this.appliedInsets,
      form: this.activeForm,
      offsetX: this.floatingOffsetX,
      lift: this.liftVp,
      floatingWidthDp: this.floatingWidthDp,
      floatingHeightDp: this.floatingHeightDp,
      resizeRect: resizeRect,
      contentHeight: this.contentHeight,
      opacityPercent: this.opacityPercent,
      voiceMode: this.voiceMode,
      choosingText: this.choosingText,
      editorOpen: this.editorOpen,
      editorBaselineHeight: this.editorBaselineHeight,
      extensionHeight: this.extensionHeight,
      hardwareOverlay: this.hardwareOverlay,
      hardwareToolFrame: this.hardwareToolRect
    };
    return input;
  }

  private recompute(): void {
    const next: ImeShellGeometry = resolveShellGeometry(this.geometryInput());
    this.editorBaselineHeight = next.editorBaselineHeight;
    if (sameGeometry(this.geometry, next)) return;
    this.geometry = next;
    this.onBoundsChanged(next);
  }

  private handleLayoutInputChange(): void {
    const nextInsets: ImeInsets =
      insetsOf(this.insets.left, this.insets.top, this.insets.right, this.insets.bottom);
    if (!sameInsets(this.appliedInsets, nextInsets)) {
      this.appliedInsets = nextInsets;
    }
    this.recompute();
  }

  private handleFormPropChange(): void {
    if (this.form === this.activeForm) return;
    if (this.railTracking || this.resizing || this.dragging) {
      this.finishGesture(false);
    }
    this.activeForm = this.form;
    this.previewResizeActive = false;
    this.onCancelInteractions(ImeShellCancelReason.Form);
    this.recompute();
  }

  private handleFontFamilyChange(): void {
    this.providedFontFamily = this.fontFamily;
  }

  private handleInkActiveChange(): void {
    if (this.inkActive && (this.railTracking || this.resizing)) {
      this.finishGesture(false);
    }
  }

  private handleMotionBlockedChange(): void {
    if (!this.motionBlocked) return;
    if (this.railTracking || this.resizing || this.dragging) {
      this.finishGesture(false);
    }
    this.onCancelInteractions(ImeShellCancelReason.Motion);
  }

  private handleRootAreaChange(width: number, height: number): void {
    const w: number = Number.isFinite(width) ? Math.max(0, width) : 0;
    const h: number = Number.isFinite(height) ? Math.max(0, height) : 0;
    if (Math.abs(w - this.rootWidth) < 0.01 && Math.abs(h - this.rootHeight) < 0.01) return;
    this.rootWidth = w;
    this.rootHeight = h;
    this.recompute();
  }

  private updateContentHeight(height: number): void {
    if (!Number.isFinite(height) || height <= 0) return;
    if (Math.abs(height - this.contentHeight) < 0.5) return;
    this.contentHeight = height;
    this.recompute();
  }

  // -------------------------------------------------------------------------
  // 形态切换 / 悬浮控制
  // -------------------------------------------------------------------------

  private changeForm(next: ImeKeyboardForm): void {
    if (next === this.activeForm) return;
    if (this.railTracking || this.resizing || this.dragging) {
      this.finishGesture(false);
    }
    this.activeForm = next;
    this.previewResizeActive = false;
    this.dirty = true;
    this.onCancelInteractions(ImeShellCancelReason.Form);
    this.recompute();
    this.onFormChange(next);
    this.persistPreferences();
  }

  /** 公开形态切换入口（宿主/工具栏键盘模式选择）。 */
  applyForm(form: ImeKeyboardForm): void {
    this.changeForm(form);
  }

  /** 公开模式选择入口（普通/单手/悬浮/拇指）。 */
  selectMode(mode: ImeKeyboardMode): void {
    this.changeForm(imeShellFormForMode(this.activeForm, mode));
  }

  /** 单手：切换左右方向（Left ↔ Right，持久化）。 */
  toggleHandSide(): void {
    this.changeForm(toggleImeShellHandSide(this.activeForm));
  }

  /** 单手：退出到全键盘（Normal，持久化）。 */
  exitOneHand(): void {
    this.changeForm(ImeKeyboardForm.Normal);
  }

  /** 单手：编辑键盘（打开停靠尺寸/位置编辑器）。 */
  editKeyboard(): void {
    this.onEditKeyboard();
  }

  /** 悬浮：切换语音/打字（父组件变更 voiceMode）。 */
  toggleVoice(): void {
    this.onToggleVoice();
  }

  /** 悬浮：恢复到底部停靠。 */
  dockFloating(): void {
    this.changeForm(ImeKeyboardForm.Normal);
    this.onDock();
  }

  /** 设置悬浮透明度（45–100 百分比），立即预览并持久化。 */
  applyFloatingOpacity(percent: number): void {
    const next: number = clampImeFloatingOpacity(percent);
    if (next === this.opacityPercent) return;
    this.opacityPercent = next;
    this.dirty = true;
    this.recompute();
    this.onFloatingOpacityChange(next);
    this.persistPreferences();
  }

  /** 紧凑硬件工具条拖动（位移后钳制安全区）。 */
  dragHardwareTools(dx: number, dy: number): void {
    if (!this.hardwareOverlay) return;
    const safe: ImeFrame = this.geometry.safe;
    const current: ImeShellRect = this.hardwareToolRect !== null
      ? this.hardwareToolRect
      : {
        left: this.geometry.bodyLeft,
        top: this.geometry.bodyTop,
        width: this.geometry.bodyWidth,
        height: this.geometry.bodyHeight
      };
    this.hardwareToolRect = dragHardwareToolFrame(current, dx, dy, safe);
    this.recompute();
  }

  /** 强制重新解析几何（宿主窗口变化/显示变化后可调用）。 */
  refreshGeometry(): void {
    this.recompute();
  }

  /** 取消全部外壳手势（不持久化预览）。 */
  cancelInteractions(): void {
    if (this.railTracking || this.resizing || this.dragging) {
      this.finishGesture(false);
    }
  }

  /** 当前实际交互矩形（root-local，vp）。 */
  touchBounds(): ImeFrame {
    return this.geometry.bodyBounds;
  }

  /** 完整窗口安全区（root-local，vp）；草稿/胶囊可延伸到 body 上方。 */
  safeWindowBounds(): ImeFrame {
    return this.geometry.safe;
  }

  currentForm(): ImeKeyboardForm {
    return this.activeForm;
  }

  // -------------------------------------------------------------------------
  // 悬浮拖动 / 四角缩放（.onTouch 原始窗口坐标）
  // -------------------------------------------------------------------------

  private onRailTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      if (!this.geometry.floating || this.motionBlocked || this.inkActive) return;
      if (event.touches.length > 1) return;
      const t: TouchObject | null = firstTouchObject(event);
      if (t === null) return;
      this.railTracking = true;
      this.dragging = false;
      this.resizing = false;
      this.previewResizeActive = false;
      this.downX = touchRawX(t);
      this.downY = touchRawY(t);
      this.downOffsetX = this.floatingOffsetX;
      this.downLift = this.liftVp;
      return;
    }
    if (!this.railTracking) return;
    if (event.type === TouchType.Move) {
      if (this.motionBlocked) {
        this.finishGesture(false);
        this.onCancelInteractions(ImeShellCancelReason.Motion);
        return;
      }
      if (event.touches.length > 1) {
        this.finishGesture(true);
        return;
      }
      const t: TouchObject | null = firstTouchObject(event);
      if (t === null) return;
      const dx: number = touchRawX(t) - this.downX;
      const dy: number = touchRawY(t) - this.downY;
      if (!this.dragging) {
        if (Math.max(Math.abs(dx), Math.abs(dy)) <= IME_SHELL_DRAG_SLOP_VP) return;
        this.dragging = true;
        this.onCancelInteractions(ImeShellCancelReason.Geometry);
      }
      this.applyDragDelta(dx, dy);
      return;
    }
    if (event.type === TouchType.Up) {
      this.finishGesture(true);
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.finishGesture(false);
      return;
    }
  }

  private applyDragDelta(dx: number, dy: number): void {
    const safeW: number = frameWidth(this.geometry.safe);
    const travel: number = Math.max(1, safeW - this.geometry.bodyWidth);
    this.floatingOffsetX = clamp01(this.downOffsetX + dx / travel);
    const room: number = liftRoom(this.geometry.safe, this.geometry.bodyHeight, this.geometry.railReserve);
    this.liftVp = clampNumber(this.downLift - dy, 0, room);
    this.recompute();
  }

  private onGripTouch(event: TouchEvent, index: number): void {
    if (event.type === TouchType.Down) {
      if (!this.geometry.gripsVisible || this.motionBlocked || this.inkActive) return;
      if (event.touches.length > 1) return;
      const t: TouchObject | null = firstTouchObject(event);
      if (t === null) return;
      const b: ImeShellGeometry = this.geometry;
      this.railTracking = false;
      this.dragging = false;
      this.resizing = true;
      this.resizeLeft = index % 2 === 0;
      this.resizeTop = index < 2;
      this.previewResizeActive = false;
      this.downX = touchRawX(t);
      this.downY = touchRawY(t);
      this.downOffsetX = this.floatingOffsetX;
      this.downLift = this.liftVp;
      this.downRect = {
        left: b.bodyLeft,
        top: b.bodyTop,
        width: b.bodyWidth,
        height: b.bodyHeight
      };
      return;
    }
    if (!this.resizing) return;
    if (event.type === TouchType.Move) {
      if (this.motionBlocked) {
        this.finishGesture(false);
        this.onCancelInteractions(ImeShellCancelReason.Motion);
        return;
      }
      if (event.touches.length > 1) {
        this.finishGesture(true);
        return;
      }
      const t: TouchObject | null = firstTouchObject(event);
      if (t === null) return;
      const dx: number = touchRawX(t) - this.downX;
      const dy: number = touchRawY(t) - this.downY;
      if (!this.dragging) {
        if (Math.max(Math.abs(dx), Math.abs(dy)) <= IME_SHELL_DRAG_SLOP_VP) return;
        this.dragging = true;
        this.onCancelInteractions(ImeShellCancelReason.Geometry);
      }
      this.applyResizeDelta(dx, dy);
      return;
    }
    if (event.type === TouchType.Up) {
      this.finishGesture(true);
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.finishGesture(false);
      return;
    }
  }

  private applyResizeDelta(dx: number, dy: number): void {
    const origin: ImeShellRect = this.downRect;
    const safe: ImeFrame = this.geometry.safe;
    const railReserve: number = this.geometry.railReserve;
    const horizontalEdge: number = this.resizeLeft ? origin.left + origin.width : origin.left;
    const maxWidth: number = this.resizeLeft
      ? Math.max(1, horizontalEdge - safe.left)
      : Math.max(1, safe.right - horizontalEdge);
    const minWidth: number = Math.min(maxWidth, IME_FLOATING_MIN_WIDTH_DP);
    const requestedWidth: number = origin.width + (this.resizeLeft ? -dx : dx);
    const newWidth: number = clampNumber(requestedWidth, minWidth, maxWidth);

    const verticalEdge: number = this.resizeTop ? origin.top : origin.top + origin.height;
    const maxHeight: number = this.resizeTop
      ? Math.max(1, verticalEdge - safe.top - railReserve)
      : Math.max(1, safe.bottom - origin.top);
    const minHeight: number = Math.min(maxHeight, IME_FLOATING_MIN_HEIGHT_DP);
    const capHeight: number = Math.max(minHeight, Math.min(maxHeight, IME_FLOATING_MAX_HEIGHT_DP));
    const requestedHeight: number = origin.height + (this.resizeTop ? -dy : dy);
    const newHeight: number = clampNumber(requestedHeight, minHeight, capHeight);

    const newLeft: number = this.resizeLeft ? origin.left + origin.width - newWidth : origin.left;
    const newTop: number = this.resizeTop ? origin.top + origin.height - newHeight : origin.top;
    this.previewResizeActive = true;
    this.previewResizeLeft = newLeft;
    this.previewResizeTop = newTop;
    this.previewResizeWidth = newWidth;
    this.previewResizeHeight = newHeight;
    this.recompute();
  }

  /** 结束拖拽/缩放：persist=true 提交偏好；false 还原预览（取消永不落盘）。 */
  private finishGesture(persist: boolean): void {
    const moved: boolean = this.dragging;
    const wasResizing: boolean = this.resizing;
    const hadPreview: boolean = this.previewResizeActive;
    const rect: ImeShellRect = {
      left: this.previewResizeLeft,
      top: this.previewResizeTop,
      width: this.previewResizeWidth,
      height: this.previewResizeHeight
    };
    if (moved && persist) {
      if (wasResizing && hadPreview) {
        const safe: ImeFrame = this.geometry.safe;
        this.floatingWidthDp = Math.round(rect.width);
        this.floatingHeightDp = Math.round(Math.max(IME_FLOATING_MIN_HEIGHT_DP, rect.height));
        const travel: number = Math.max(1, frameWidth(safe) - rect.width);
        this.floatingOffsetX = clamp01((rect.left - safe.left) / travel);
        this.liftVp = Math.max(0, safe.bottom - (rect.top + rect.height));
      }
      this.dirty = true;
      this.persistPreferences();
    } else if (moved && !persist) {
      this.floatingOffsetX = this.downOffsetX;
      this.liftVp = this.downLift;
    }
    this.railTracking = false;
    this.dragging = false;
    this.resizing = false;
    this.previewResizeActive = false;
    this.previewResizeLeft = 0;
    this.previewResizeTop = 0;
    this.previewResizeWidth = 0;
    this.previewResizeHeight = 0;
    this.recompute();
  }

  // -------------------------------------------------------------------------
  // 渲染辅助
  // -------------------------------------------------------------------------

  /** 字体：provided（@Provide）优先，其次 @Prop，最后系统默认族。 */
  private labelFamily(): string {
    if (this.providedFontFamily.length > 0) return this.providedFontFamily;
    if (this.fontFamily.length > 0) return this.fontFamily;
    return 'HarmonyOS Sans';
  }

  private oneHandGutterWidth(): number {
    return Math.max(this.geometry.insets.left, this.geometry.insets.right);
  }

  private hasFixedFloatingHeight(): boolean {
    return this.geometry.floating && (this.floatingHeightDp > 0 || this.previewResizeActive);
  }

  /** 悬浮体上圆角：rail 可见时与 rail 直缝相接（外壳整体外圆角由 rail 顶角承担）。 */
  private bodyTopRadius(): number {
    return this.geometry.railVisible ? 0 : this.geometry.bodyRadius;
  }

  private gripLeft(index: number): number {
    if (index % 2 === 0) return this.geometry.bodyLeft;
    return this.geometry.bodyLeft + this.geometry.bodyWidth - IME_SHELL_CORNER_GRIP_VP;
  }

  private gripTop(index: number): number {
    if (index < 2) return this.geometry.bodyTop;
    return this.geometry.bodyTop + this.geometry.bodyHeight - IME_SHELL_CORNER_GRIP_VP;
  }

  private gripLabel(index: number): string {
    if (index === 0) return '拖动左上角调整键盘大小';
    if (index === 1) return '拖动右上角调整键盘大小';
    if (index === 2) return '拖动左下角调整键盘大小';
    return '拖动右下角调整键盘大小';
  }

  // -------------------------------------------------------------------------
  // Builders
  // -------------------------------------------------------------------------

  /** 停靠形态（普通 / 单手 / 拇指分体）：Row 左右留白占位，底部锚定。 */
  @Builder
  dockedBody() {
    Column() {
      Row() {
        if (this.geometry.insets.left > 0) {
          this.oneHandGutter()
        }
        Column() {
          this.content()
        }
        .width(this.geometry.bodyWidth)
        .onAreaChange((_oldValue: Area, newValue: Area) => {
          const height: number = Number(newValue.height) || 0;
          this.updateContentHeight(height);
        })
        if (this.geometry.insets.right > 0) {
          this.oneHandGutter()
        }
      }
      .width('100%')
      .alignItems(VerticalAlign.Bottom)
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.End)
    .padding({
      left: Math.max(0, this.geometry.safe.left),
      top: Math.max(0, this.geometry.safe.top),
      right: Math.max(0, this.rootWidth - this.geometry.safe.right),
      bottom: Math.max(0, this.rootHeight - this.geometry.safe.bottom)
    })
  }

  /** 单手留白区三按钮：编辑键盘 / 切换方向 / 全键盘（落盘跟随）。 */
  @Builder
  oneHandGutter() {
    Column({ space: 4 }) {
      Button({ type: ButtonType.Normal, stateEffect: true }) {
        Text('编辑键盘')
          .fontSize(12)
          .fontColor(this.palette.text)
          .fontFamily(this.labelFamily())
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
      }
      .layoutWeight(1)
      .width('100%')
      .padding(0)
      .backgroundColor(this.palette.key)
      .borderRadius(8)
      .accessibilityText('编辑键盘')
      .onClick(() => {
        this.editKeyboard();
      })

      Button({ type: ButtonType.Normal, stateEffect: true }) {
        Text('切换方向')
          .fontSize(12)
          .fontColor(this.palette.text)
          .fontFamily(this.labelFamily())
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
      }
      .layoutWeight(1)
      .width('100%')
      .padding(0)
      .backgroundColor(this.palette.key)
      .borderRadius(8)
      .accessibilityText('切换单手方向')
      .onClick(() => {
        this.toggleHandSide();
      })

      Button({ type: ButtonType.Normal, stateEffect: true }) {
        Text('全键盘')
          .fontSize(12)
          .fontColor(this.palette.text)
          .fontFamily(this.labelFamily())
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
      }
      .layoutWeight(1)
      .width('100%')
      .padding(0)
      .backgroundColor(this.palette.key)
      .borderRadius(8)
      .accessibilityText('退出单手，全键盘')
      .onClick(() => {
        this.exitOneHand();
      })
    }
    .width(this.oneHandGutterWidth())
    .height(this.geometry.handControlsHeight)
    .margin({ bottom: this.geometry.handControlsBottomMargin })
    .padding(2)
    .backgroundColor(this.palette.surface)
    .alignItems(HorizontalAlign.Center)
  }

  /** 悬浮顶部 rail：语音/打字切换 + 中间拖动区 + 停靠。 */
  @Builder
  floatingRail() {
    Row() {
      Button({ type: ButtonType.Normal, stateEffect: true }) {
        Text('语音')
          .fontSize(12)
          .fontColor(this.palette.text)
          .fontFamily(this.labelFamily())
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .width(IME_FLOATING_RAIL_BUTTON_VP)
      .height('100%')
      .padding(0)
      .backgroundColor(this.palette.surface)
      .borderRadius(0)
      .accessibilityText('切换到语音键盘')
      .onClick(() => {
        this.toggleVoice();
      })

      Row() {
        Row()
          .width(28)
          .height(4)
          .borderRadius(2)
          .backgroundColor(this.palette.secondaryText)
      }
      .layoutWeight(1)
      .height('100%')
      .justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center)
      .accessibilityText('拖动悬浮键盘')
      .onTouch((event: TouchEvent) => {
        this.onRailTouch(event);
      })

      Button({ type: ButtonType.Normal, stateEffect: true }) {
        Text('停靠')
          .fontSize(12)
          .fontColor(this.palette.text)
          .fontFamily(this.labelFamily())
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .width(IME_FLOATING_RAIL_BUTTON_VP)
      .height('100%')
      .padding(0)
      .backgroundColor(this.palette.surface)
      .borderRadius(0)
      .accessibilityText('恢复到底部停靠')
      .onClick(() => {
        this.dockFloating();
      })
    }
    .width(this.geometry.railWidth)
    .height(this.geometry.railHeight)
    .position({ x: this.geometry.railLeft, y: this.geometry.railTop })
    .backgroundColor(this.palette.surface)
    .borderRadius({
      topLeft: IME_SHELL_CORNER_RADIUS_VP,
      topRight: IME_SHELL_CORNER_RADIUS_VP,
      bottomLeft: 0,
      bottomRight: 0
    })
    .clip(true)
    .opacity(this.geometry.opacity)
  }

  /** 悬浮主体：圆角裁剪，固定/自适应高度；拖动只改预览偏移。 */
  @Builder
  floatingBody() {
    Stack() {
      if (this.hasFixedFloatingHeight()) {
        Column() {
          this.content()
        }
        .width(this.geometry.bodyWidth)
        .height(this.geometry.bodyHeight)
        .onAreaChange((_oldValue: Area, newValue: Area) => {
          const height: number = Number(newValue.height) || 0;
          this.updateContentHeight(height);
        })
      } else {
        Column() {
          this.content()
        }
        .width(this.geometry.bodyWidth)
        .constraintSize({
          minHeight: this.geometry.bodyMinHeight,
          maxHeight: this.geometry.bodyMaxHeight
        })
        .onAreaChange((_oldValue: Area, newValue: Area) => {
          const height: number = Number(newValue.height) || 0;
          this.updateContentHeight(height);
        })
      }
    }
    .width(this.geometry.bodyWidth)
    .position({ x: this.geometry.bodyLeft, y: this.geometry.bodyTop })
    .backgroundColor(this.palette.surface)
    .borderRadius({
      topLeft: this.bodyTopRadius(),
      topRight: this.bodyTopRadius(),
      bottomLeft: this.geometry.bodyRadius,
      bottomRight: this.geometry.bodyRadius
    })
    .clip(true)
    .opacity(this.geometry.opacity)
  }

  /** 紧凑硬件工具条（不参与形态留白/圆角裁剪）。 */
  @Builder
  hardwareBody() {
    Column() {
      this.content()
    }
    .width(this.geometry.bodyWidth)
    .height(this.geometry.bodyHeight)
    .position({ x: this.geometry.bodyLeft, y: this.geometry.bodyTop })
  }

  /** 四角缩放把手：32vp 热区覆盖内容角部，不外扩交互矩形。 */
  @Builder
  cornerGrips() {
    ForEach(IME_SHELL_GRIP_INDICES, (index: number) => {
      Stack() {
      }
      .width(IME_SHELL_CORNER_GRIP_VP)
      .height(IME_SHELL_CORNER_GRIP_VP)
      .position({ x: this.gripLeft(index), y: this.gripTop(index) })
      .accessibilityText(this.gripLabel(index))
      .onTouch((event: TouchEvent) => {
        this.onGripTouch(event, index);
      })
    }, (index: number) => 'ime-shell-grip-' + index.toString())
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.geometry.absolute) {
        if (this.geometry.hardwareOverlay) {
          this.hardwareBody()
        } else {
          if (this.geometry.railVisible) {
            this.floatingRail()
          }
          this.floatingBody()
          if (this.geometry.gripsVisible) {
            this.cornerGrips()
          }
        }
      } else {
        this.dockedBody()
      }
    }
    .width('100%')
    .height('100%')
    .clip(true)
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      const height: number = Number(newValue.height) || 0;
      this.handleRootAreaChange(width, height);
    })
  }
}

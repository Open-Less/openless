/**
 * ImeResizePanel —— T35 键盘大小与位置编辑层（HarmonyOS ArkUI）
 *
 * 对齐安卓真源 ImeDockedPositionEditor.kt（dp → vp 1:1）与 T35 规格：
 * - 实时非打字覆盖层：仅给活动键盘帧外区域压暗（0x99000000），帧本身不遮罩，
 *   尺寸/位置实时跟随；覆盖层自身不改变父布局（根 100%×100%，全部绝对定位）。
 * - 底部中间三按钮：左「重置」恢复默认高度/抬升/侧内收；中「高度」按住上下
 *   拖动调整键盘高度（220–420vp，受安全区钳制）；右「确认」关闭编辑层。
 * - 左右边缘拖动对称调整宽度：内缩键 `keyboard_side_inset_dp`（0–64vp），
 *   左边缘向右、右边缘向左增宽内缩，实时预览。
 * - 拖拽采用「起手快照 + 绝对位移」，并用 windowX/windowY（回退本地 x/y）原始
 *   坐标，即使宿主面板在拖动中移动/缩放也不会累积漂移或跳动；仅在数值真变
 *   化时派发预览；释放时先把最终值对齐预览再落盘，提交值与预览值完全一致，
 *   不 resize IME 窗口（对齐 ImeFlexShell editorBaselineHeight 防弹跳注释）。
 * - 原值备份（hadHeight/hadRaise/hadSideInset）支持 cancel() 回滚；重置立即清空
 *   三个偏好键并实时预览；确认/取消经队列保证偏好落盘顺序。
 *
 * 依赖：T01（ImeThemeTokens）、T02（ImeMetricsModel）、T08（ImeInsetsModel）。
 * 纯函数（布局/拖拽数学/常量/偏好快照）可独立单测，组件不直接持有引擎对象。
 *
 * 宿主契约：
 * - 编辑层打开期间保持固定 footprint（`editorOpen`/`editorBaselineHeight`），
 *   仅按 onPreview 实时调整键盘主体，关闭/提交后不重建窗口，避免弹跳；
 * - onPreview(values) 在预览值变化时同步派发；onCommit(values) 在释放/重置后
 *   派发；onClose() 在确认或 cancel() 完成落盘后派发。
 */

import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';
import {
  ImePalette,
  imePaletteBorder,
  resolveImePalette
} from './ImeThemeTokens';
import {
  IME_KEYBOARD_HEIGHT_DEFAULT_VP,
  IME_KEYBOARD_HEIGHT_KEY,
  IME_KEYBOARD_HEIGHT_MAX_VP,
  IME_KEYBOARD_HEIGHT_MIN_VP,
  IME_KEYBOARD_RAISE_DEFAULT_VP,
  IME_KEYBOARD_RAISE_KEY,
  IME_KEYBOARD_SIDE_INSET_KEY,
  IME_KEYBOARD_SIDE_INSET_MAX_VP,
  resolveKeyboardHeight,
  resolveKeyboardRaise,
  resolveKeyboardSideInset
} from './ImeMetricsModel';
import {
  ImeFrame,
  ImeInsets,
  ImeRange,
  frameHeight,
  frameWidth,
  insetsOf,
  keyboardHeightRange,
  safeFrame,
  zeroInsets
} from './ImeInsetsModel';

/* ------------------------------------------------------------------ */
/* 常量（安卓 dp → 鸿蒙 vp 1:1）                                        */
/* ------------------------------------------------------------------ */

/** 与安卓 `openless_ime_ui` 一致的偏好存储名。 */
export const IME_RESIZE_PREFERENCES_NAME: string = 'openless_ime_ui';
/** 覆盖层根标识（对齐安卓 `ime-position-editor`）。 */
export const IME_RESIZE_EDITOR_ID: string = 'ime-position-editor';
export const IME_RESIZE_LEFT_HANDLE_ID: string = 'ime-position-left';
export const IME_RESIZE_RIGHT_HANDLE_ID: string = 'ime-position-right';
export const IME_RESIZE_RESET_ID: string = 'ime-position-reset';
export const IME_RESIZE_HEIGHT_ID: string = 'ime-position-height';
export const IME_RESIZE_CONFIRM_ID: string = 'ime-position-confirm';
export const IME_RESIZE_STATUS_ID: string = 'ime-position-status';
export const IME_RESIZE_ACTIONS_ID: string = 'ime-position-actions';

/** 左右侧边拖拽热区宽（Android `SIDE_HANDLE_DP = 32`）。 */
export const IME_RESIZE_SIDE_HANDLE_VP: number = 32;
/** 动作条按钮高（Android `ACTION_HEIGHT_DP = 88`）。 */
export const IME_RESIZE_ACTION_HEIGHT_VP: number = 88;
/** 单个动作按钮设计宽（三按钮居中聚集）。 */
export const IME_RESIZE_ACTION_BUTTON_WIDTH_VP: number = 96;
/** 动作条圆角（与 T35 卡片视觉一致）。 */
export const IME_RESIZE_ACTION_RADIUS_VP: number = 16;
/** 状态条距活动键盘帧顶部偏移（Android `STATUS_TOP_DP = 30`）。 */
export const IME_RESIZE_STATUS_TOP_VP: number = 30;
/** 状态条高度（Android `STATUS_HEIGHT_DP = 32`）。 */
export const IME_RESIZE_STATUS_HEIGHT_VP: number = 32;
/** 侧边/底部通用边距（Android `EDGE_MARGIN_DP = 24`）。 */
export const IME_RESIZE_EDGE_MARGIN_VP: number = 24;
/** 活动键盘轮廓描边（Android `strokeWidth = dp(2)`）。 */
export const IME_RESIZE_FRAME_STROKE_VP: number = 2;
/** 动作条描边（发丝边）。 */
export const IME_RESIZE_ACTION_BORDER_VP: number = 1;
/** 帧外压暗（Android `0x99000000`）。 */
export const IME_RESIZE_DIM_COLOR: number = 0x99000000;
/** 空闲态轮廓/把手颜色（Android Color.WHITE）。 */
export const IME_RESIZE_FRAME_COLOR: number = 0xFFFFFFFF;
/** 动作条阴影颜色。 */
export const IME_RESIZE_ACTION_SHADOW_COLOR: number = 0x40000000;
/** 左右把手三条横线：臂长 14、线厚 2、线距 3（Android onDraw 参数）。 */
export const IME_RESIZE_GRIP_ARM_VP: number = 14;
export const IME_RESIZE_GRIP_THICKNESS_VP: number = 2;
export const IME_RESIZE_GRIP_GAP_VP: number = 3;
/** 按钮符号/标签字号（Android TextView 22f 符号 + 12sp 说明）。 */
export const IME_RESIZE_SYMBOL_FP: number = 22;
export const IME_RESIZE_LABEL_FP: number = 12;
/** 状态条字号（Android 12sp）。 */
export const IME_RESIZE_STATUS_FP: number = 12;

/* ------------------------------------------------------------------ */
/* 纯几何 / 拖拽数学（可单测）                                          */
/* ------------------------------------------------------------------ */

function finiteNumber(value: number, fallback: number): number {
  return Number.isFinite(value) ? value : fallback;
}

function clampNumber(value: number, min: number, max: number): number {
  const low: number = Math.min(min, max);
  const high: number = Math.max(min, max);
  if (!Number.isFinite(value)) {
    return low;
  }
  if (value < low) {
    return low;
  }
  if (value > high) {
    return high;
  }
  return value;
}

function nonNegative(value: number): number {
  return Math.max(0, finiteNumber(value, 0));
}

/** 构造非负宽高矩形（帧坐标，vp）。 */
export function imeResizeFrame(left: number, top: number, width: number, height: number): ImeFrame {
  const l: number = finiteNumber(left, 0);
  const t: number = finiteNumber(top, 0);
  const w: number = nonNegative(width);
  const h: number = nonNegative(height);
  return { left: l, top: t, right: l + w, bottom: t + h };
}

/** 键盘尺寸/位置偏好快照（vp，1:1 对应安卓 dp）。 */
export interface ImeResizeValues {
  readonly heightDp: number;
  readonly raiseDp: number;
  readonly sideInsetDp: number;
}

/** 默认值：高度 300、抬升 0、侧内收 0（对齐 OpenLessImeService 常量）。 */
export function defaultImeResizeValues(): ImeResizeValues {
  return {
    heightDp: IME_KEYBOARD_HEIGHT_DEFAULT_VP,
    raiseDp: IME_KEYBOARD_RAISE_DEFAULT_VP,
    sideInsetDp: 0
  };
}

/** 归一化：高度 220–420、抬升 0–120、侧内收 0–64，非法回退默认。 */
export function normalizeImeResizeValues(values: ImeResizeValues): ImeResizeValues {
  return {
    heightDp: resolveKeyboardHeight(values.heightDp),
    raiseDp: resolveKeyboardRaise(values.raiseDp),
    sideInsetDp: resolveKeyboardSideInset(values.sideInsetDp)
  };
}

/** 偏好原值备份（含键是否存在的 had 标记，供取消回滚精确恢复）。 */
export interface ImeResizeSnapshot {
  readonly values: ImeResizeValues;
  readonly hadHeight: boolean;
  readonly hadRaise: boolean;
  readonly hadSideInset: boolean;
}

export function defaultImeResizeSnapshot(): ImeResizeSnapshot {
  return {
    values: defaultImeResizeValues(),
    hadHeight: false,
    hadRaise: false,
    hadSideInset: false
  };
}

/**
 * 高度拖拽数学（纯函数）：上拖增大高度、下拖减小；起点快照 + 绝对位移，
 * 不做逐帧累加，杜绝漂移；结果四舍五入并钳制到 heightRange。
 */
export function imeResizeHeightForDrag(
  startHeightDp: number,
  startY: number,
  currentY: number,
  range: ImeRange
): number {
  const delta: number = finiteNumber(startY, 0) - finiteNumber(currentY, 0);
  const next: number = Math.round(finiteNumber(startHeightDp, IME_KEYBOARD_HEIGHT_DEFAULT_VP) + delta);
  return clampNumber(next, range.min, range.max);
}

/**
 * 侧边拖拽数学（纯函数）：左边缘向右 / 右边缘向左增加对称内收量，
 * 结果钳制到 0..maxInset（最大 64vp 且不超过半宽）。
 */
export function imeResizeSideInsetForDrag(
  startInsetDp: number,
  startX: number,
  currentX: number,
  fromLeft: boolean,
  maxInset: number
): number {
  const delta: number = (finiteNumber(currentX, 0) - finiteNumber(startX, 0)) * (fromLeft ? 1 : -1);
  const next: number = Math.round(finiteNumber(startInsetDp, 0) + delta);
  return clampNumber(next, 0, Math.max(0, Math.floor(finiteNumber(maxInset, 0))));
}

/** 布局输入（全部 vp，根内局部坐标）。 */
export interface ImeResizeLayoutInput {
  readonly width: number;
  readonly height: number;
  readonly insets: ImeInsets;
  readonly values: ImeResizeValues;
}

/** 布局结果：活动键盘帧、把手/状态条/动作条/四向压暗带，均为根内局部坐标。 */
export interface ImeResizeLayout {
  readonly safe: ImeFrame;
  readonly frame: ImeFrame;
  readonly frameWidth: number;
  readonly frameHeight: number;
  readonly heightRange: ImeRange;
  readonly maxSideInset: number;
  readonly sideHandleWidth: number;
  readonly leftHandle: ImeFrame;
  readonly rightHandle: ImeFrame;
  readonly status: ImeFrame;
  readonly actionBar: ImeFrame;
  readonly resetButton: ImeFrame;
  readonly heightButton: ImeFrame;
  readonly confirmButton: ImeFrame;
  readonly dimTop: ImeFrame;
  readonly dimBottom: ImeFrame;
  readonly dimLeft: ImeFrame;
  readonly dimRight: ImeFrame;
}

/**
 * 解析编辑层布局（纯函数，镜像 ImeDockedPositionEditor.syncFrame）：
 * - 安全区经 T08 safeFrame 钳制，仅预留一次；
 * - 活动帧底边锚定在安全帧底部，高度按键盘高度自底向上生长，左右按对称内收收窄；
 * - 左右把手各 32vp 热区覆盖帧边缘；状态条在帧顶 30vp 高 32vp；
 * - 底部居中三按钮动作条，高 88vp，最大宽 3×96vp，边距 24vp；
 * - 帧外四向压暗带（根内局部坐标）。
 */
export function resolveImeResizeLayout(input: ImeResizeLayoutInput): ImeResizeLayout {
  const width: number = nonNegative(input.width);
  const height: number = nonNegative(input.height);
  const insets: ImeInsets = insetsOf(
    input.insets.left,
    input.insets.top,
    input.insets.right,
    input.insets.bottom
  );
  const safe: ImeFrame = safeFrame(width, height, 0, 0, width, height, insets);
  const safeW: number = frameWidth(safe);
  const safeH: number = frameHeight(safe);

  const heightRange: ImeRange = keyboardHeightRange(safeH);
  const heightDp: number = clampNumber(
    resolveKeyboardHeight(input.values.heightDp),
    heightRange.min,
    heightRange.max
  );
  const maxSideInset: number = Math.min(
    IME_KEYBOARD_SIDE_INSET_MAX_VP,
    Math.max(0, Math.floor(safeW / 2))
  );
  const sideInset: number = clampNumber(
    resolveKeyboardSideInset(input.values.sideInsetDp),
    0,
    maxSideInset
  );

  const frameLeft: number = safe.left + sideInset;
  const frameRight: number = Math.max(frameLeft, safe.right - sideInset);
  const frameTop: number = Math.max(safe.top, safe.bottom - heightDp);
  const frame: ImeFrame = {
    left: frameLeft,
    top: frameTop,
    right: frameRight,
    bottom: safe.bottom
  };
  const frameW: number = frameWidth(frame);
  const frameH: number = frameHeight(frame);

  const sideHandleWidth: number = Math.min(
    IME_RESIZE_SIDE_HANDLE_VP,
    Math.max(0, Math.floor(frameW / 2))
  );
  const leftHandle: ImeFrame = imeResizeFrame(frame.left, frame.top, sideHandleWidth, frameH);
  const rightHandle: ImeFrame = imeResizeFrame(
    frame.right - sideHandleWidth,
    frame.top,
    sideHandleWidth,
    frameH
  );

  const statusHeight: number = Math.min(IME_RESIZE_STATUS_HEIGHT_VP, frameH);
  const statusTop: number = frame.top + Math.min(
    IME_RESIZE_STATUS_TOP_VP,
    Math.max(0, frameH - statusHeight)
  );
  const statusInset: number = Math.min(4, Math.floor(frameW / 2));
  const status: ImeFrame = imeResizeFrame(
    frame.left + statusInset,
    statusTop,
    Math.max(0, frameW - statusInset * 2),
    statusHeight
  );

  const margin: number = Math.min(IME_RESIZE_EDGE_MARGIN_VP, Math.floor(frameW / 2));
  const availableWidth: number = Math.max(0, frameW - margin * 2);
  const barWidth: number = Math.min(availableWidth, IME_RESIZE_ACTION_BUTTON_WIDTH_VP * 3);
  const barLeft: number = frame.left + (frameW - barWidth) / 2;
  const barHeight: number = Math.min(IME_RESIZE_ACTION_HEIGHT_VP, frameH);
  const barBottomMargin: number = Math.min(IME_RESIZE_EDGE_MARGIN_VP, Math.max(0, frameH - barHeight));
  const barTop: number = frame.bottom - barBottomMargin - barHeight;
  const actionBar: ImeFrame = imeResizeFrame(barLeft, barTop, barWidth, barHeight);
  const buttonWidth: number = barWidth / 3;
  const resetButton: ImeFrame = imeResizeFrame(actionBar.left, actionBar.top, buttonWidth, barHeight);
  const heightButton: ImeFrame = imeResizeFrame(
    actionBar.left + buttonWidth,
    actionBar.top,
    buttonWidth,
    barHeight
  );
  const confirmButton: ImeFrame = imeResizeFrame(
    actionBar.left + buttonWidth * 2,
    actionBar.top,
    buttonWidth,
    barHeight
  );

  const dimTop: ImeFrame = imeResizeFrame(0, 0, width, frame.top);
  const dimBottom: ImeFrame = imeResizeFrame(
    0,
    frame.bottom,
    width,
    Math.max(0, height - frame.bottom)
  );
  const dimLeft: ImeFrame = imeResizeFrame(0, frame.top, frame.left, frameH);
  const dimRight: ImeFrame = imeResizeFrame(
    frame.right,
    frame.top,
    Math.max(0, width - frame.right),
    frameH
  );

  return {
    safe: safe,
    frame: frame,
    frameWidth: frameW,
    frameHeight: frameH,
    heightRange: heightRange,
    maxSideInset: maxSideInset,
    sideHandleWidth: sideHandleWidth,
    leftHandle: leftHandle,
    rightHandle: rightHandle,
    status: status,
    actionBar: actionBar,
    resetButton: resetButton,
    heightButton: heightButton,
    confirmButton: confirmButton,
    dimTop: dimTop,
    dimBottom: dimBottom,
    dimLeft: dimLeft,
    dimRight: dimRight
  };
}

/* ------------------------------------------------------------------ */
/* 偏好读写（openless_ime_ui，键名与安卓一致）                          */
/* ------------------------------------------------------------------ */

export async function openImeResizePreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_RESIZE_PREFERENCES_NAME };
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

async function deletePreferenceIfPresent(store: preferences.Preferences, key: string): Promise<void> {
  if (await store.has(key)) {
    await store.delete(key);
  }
}

/** 读取原值快照（含 had* 存在标记），缺失键回退默认值并归一。 */
export async function readImeResizeSnapshot(store: preferences.Preferences): Promise<ImeResizeSnapshot> {
  const hadHeight: boolean = await store.has(IME_KEYBOARD_HEIGHT_KEY);
  const hadRaise: boolean = await store.has(IME_KEYBOARD_RAISE_KEY);
  const hadSideInset: boolean = await store.has(IME_KEYBOARD_SIDE_INSET_KEY);
  const height: number = await readNumberPreference(
    store,
    IME_KEYBOARD_HEIGHT_KEY,
    IME_KEYBOARD_HEIGHT_DEFAULT_VP
  );
  const raise: number = await readNumberPreference(
    store,
    IME_KEYBOARD_RAISE_KEY,
    IME_KEYBOARD_RAISE_DEFAULT_VP
  );
  const sideInset: number = await readNumberPreference(store, IME_KEYBOARD_SIDE_INSET_KEY, 0);
  return {
    values: normalizeImeResizeValues({
      heightDp: height,
      raiseDp: raise,
      sideInsetDp: sideInset
    }),
    hadHeight: hadHeight,
    hadRaise: hadRaise,
    hadSideInset: hadSideInset
  };
}

/** 写入完整的三个尺寸键并 flush。 */
export async function saveImeResizeValues(
  store: preferences.Preferences,
  values: ImeResizeValues
): Promise<void> {
  const normalized: ImeResizeValues = normalizeImeResizeValues(values);
  await store.put(IME_KEYBOARD_HEIGHT_KEY, normalized.heightDp);
  await store.put(IME_KEYBOARD_RAISE_KEY, normalized.raiseDp);
  await store.put(IME_KEYBOARD_SIDE_INSET_KEY, normalized.sideInsetDp);
  await store.flush();
}

/** 重置：删除三个尺寸键（恢复默认 300/0/0）并 flush。 */
export async function clearImeResizePreferences(store: preferences.Preferences): Promise<void> {
  await deletePreferenceIfPresent(store, IME_KEYBOARD_HEIGHT_KEY);
  await deletePreferenceIfPresent(store, IME_KEYBOARD_RAISE_KEY);
  await deletePreferenceIfPresent(store, IME_KEYBOARD_SIDE_INSET_KEY);
  await store.flush();
}

/** 取消回滚：按 had* 精确恢复原值（原来不存在的键重新删除）。 */
export async function restoreImeResizeSnapshot(
  store: preferences.Preferences,
  snapshot: ImeResizeSnapshot
): Promise<void> {
  const values: ImeResizeValues = normalizeImeResizeValues(snapshot.values);
  if (snapshot.hadHeight) {
    await store.put(IME_KEYBOARD_HEIGHT_KEY, values.heightDp);
  } else {
    await deletePreferenceIfPresent(store, IME_KEYBOARD_HEIGHT_KEY);
  }
  if (snapshot.hadRaise) {
    await store.put(IME_KEYBOARD_RAISE_KEY, values.raiseDp);
  } else {
    await deletePreferenceIfPresent(store, IME_KEYBOARD_RAISE_KEY);
  }
  if (snapshot.hadSideInset) {
    await store.put(IME_KEYBOARD_SIDE_INSET_KEY, values.sideInsetDp);
  } else {
    await deletePreferenceIfPresent(store, IME_KEYBOARD_SIDE_INSET_KEY);
  }
  await store.flush();
}

/* ------------------------------------------------------------------ */
/* 触控辅助                                                             */
/* ------------------------------------------------------------------ */

export enum ImeResizeDragKind {
  None = 'none',
  Height = 'height',
  Left = 'left',
  Right = 'right'
}

function firstTouchObject(event: TouchEvent): TouchObject | null {
  if (event.touches.length > 0) {
    return event.touches[0];
  }
  if (event.changedTouches.length > 0) {
    return event.changedTouches[0];
  }
  return null;
}

function findTouchById(list: TouchObject[], id: number): TouchObject | null {
  for (let i: number = 0; i < list.length; i++) {
    if (list[i].id === id) {
      return list[i];
    }
  }
  return null;
}

function liftedTouchObject(event: TouchEvent, id: number): TouchObject | null {
  const changed: TouchObject | null = findTouchById(event.changedTouches, id);
  if (changed !== null) {
    return changed;
  }
  return findTouchById(event.touches, id);
}

/** 原始窗口坐标（面板自身移动/缩放时本地坐标漂移，必须用 windowX/windowY）。 */
function touchRawX(touch: TouchObject): number {
  return Number.isFinite(touch.windowX) ? touch.windowX : touch.x;
}

function touchRawY(touch: TouchObject): number {
  return Number.isFinite(touch.windowY) ? touch.windowY : touch.y;
}

/* ------------------------------------------------------------------ */
/* 组件                                                                 */
/* ------------------------------------------------------------------ */

@Component
export struct ImeResizePanel {
  /** 语义调色板（T01），默认亮色。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 窗口/根安全区 insets（T08）；仅预留一次，用于活动帧钳制。 */
  @Prop insets: ImeInsets = zeroInsets();
  /** 英文界面文案开关。 */
  @Prop english: boolean = false;

  /** 实时预览值（每次数值变化同步派发，不含动画，宿主直接跟随重排主体）。 */
  onPreview: (values: ImeResizeValues) => void = (values: ImeResizeValues) => {};
  /** 释放/重置落盘后的提交值。 */
  onCommit: (values: ImeResizeValues) => void = (values: ImeResizeValues) => {};
  /** 确认关闭或 cancel() 完成落盘后回调。 */
  onClose: () => void = () => {};

  @State private previewHeight: number = IME_KEYBOARD_HEIGHT_DEFAULT_VP;
  @State private previewRaise: number = IME_KEYBOARD_RAISE_DEFAULT_VP;
  @State private previewSideInset: number = 0;
  @State private dragKind: ImeResizeDragKind = ImeResizeDragKind.None;
  @State private rootWidth: number = 0;
  @State private rootHeight: number = 0;
  @State private ready: boolean = false;

  private store: preferences.Preferences | null = null;
  private originalSnapshot: ImeResizeSnapshot = defaultImeResizeSnapshot();
  private alive: boolean = true;
  private loading: boolean = false;
  private dirty: boolean = false;
  private closed: boolean = false;
  private queue: Promise<void> = Promise.resolve();
  private dragPointerId: number = -1;
  private dragStartHeight: number = IME_KEYBOARD_HEIGHT_DEFAULT_VP;
  private dragStartRaise: number = IME_KEYBOARD_RAISE_DEFAULT_VP;
  private dragStartInset: number = 0;
  private dragStartCoord: number = 0;
  private dragHeightRange: ImeRange = {
    min: IME_KEYBOARD_HEIGHT_MIN_VP,
    max: IME_KEYBOARD_HEIGHT_MAX_VP
  };
  private dragMaxSideInset: number = IME_KEYBOARD_SIDE_INSET_MAX_VP;

  aboutToAppear(): void {
    this.alive = true;
    this.enqueue(async (): Promise<void> => {
      await this.loadPreferences();
    });
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.abandonActiveDrag();
  }

  // -------------------------------------------------------------------------
  // 偏好队列与加载
  // -------------------------------------------------------------------------

  private enqueue(task: () => Promise<void>): void {
    this.queue = this.queue.then(task).catch((): void => {
      console.warn('[OpenLess IME] ImeResizePanel preferences unavailable');
    });
  }

  private async loadPreferences(): Promise<void> {
    if (this.loading) {
      return;
    }
    this.loading = true;
    try {
      const host = this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
      if (host === undefined) {
        return;
      }
      const store: preferences.Preferences = await openImeResizePreferences(host);
      this.store = store;
      const snapshot: ImeResizeSnapshot = await readImeResizeSnapshot(store);
      this.originalSnapshot = snapshot;
      if (this.alive && !this.dirty) {
        this.applyPreview(snapshot.values, true);
      }
    } catch (_) {
      console.warn('[OpenLess IME] ImeResizePanel preferences unavailable');
    } finally {
      this.loading = false;
      if (this.alive) {
        this.ready = true;
      }
    }
  }

  private persistHeight(heightDp: number): void {
    const value: number = resolveKeyboardHeight(heightDp);
    this.enqueue(async (): Promise<void> => {
      const store: preferences.Preferences | null = this.store;
      if (store === null) {
        return;
      }
      await store.put(IME_KEYBOARD_HEIGHT_KEY, value);
      await store.flush();
    });
  }

  private persistSideInset(insetDp: number): void {
    const value: number = resolveKeyboardSideInset(insetDp);
    this.enqueue(async (): Promise<void> => {
      const store: preferences.Preferences | null = this.store;
      if (store === null) {
        return;
      }
      await store.put(IME_KEYBOARD_SIDE_INSET_KEY, value);
      await store.flush();
    });
  }

  // -------------------------------------------------------------------------
  // 预览状态
  // -------------------------------------------------------------------------

  private valuesSnapshot(): ImeResizeValues {
    return {
      heightDp: this.previewHeight,
      raiseDp: this.previewRaise,
      sideInsetDp: this.previewSideInset
    };
  }

  /** 当前预览值（供宿主主动查询）。 */
  currentValues(): ImeResizeValues {
    return this.valuesSnapshot();
  }

  private applyPreview(values: ImeResizeValues, notify: boolean): void {
    const normalized: ImeResizeValues = normalizeImeResizeValues(values);
    const height: number = normalized.heightDp;
    const raise: number = normalized.raiseDp;
    const inset: number = normalized.sideInsetDp;
    const changed: boolean = height !== this.previewHeight ||
      raise !== this.previewRaise ||
      inset !== this.previewSideInset;
    if (!changed) {
      return;
    }
    this.previewHeight = height;
    this.previewRaise = raise;
    this.previewSideInset = inset;
    if (notify && this.alive) {
      this.onPreview(this.valuesSnapshot());
    }
  }

  private resolveLayout(): ImeResizeLayout {
    return resolveImeResizeLayout({
      width: this.rootWidth,
      height: this.rootHeight,
      insets: this.insets,
      values: this.valuesSnapshot()
    });
  }

  // -------------------------------------------------------------------------
  // 拖拽（起手快照 + 绝对位移，window 原始坐标）
  // -------------------------------------------------------------------------

  private beginDrag(kind: ImeResizeDragKind, touch: TouchObject): void {
    const layout: ImeResizeLayout = this.resolveLayout();
    this.dragKind = kind;
    this.dragPointerId = touch.id;
    this.dragStartHeight = this.previewHeight;
    this.dragStartRaise = this.previewRaise;
    this.dragStartInset = this.previewSideInset;
    this.dragStartCoord = kind === ImeResizeDragKind.Height ? touchRawY(touch) : touchRawX(touch);
    // 起手即固定钳制范围：拖动期间即使宿主根尺寸抖动，限位/预览也不漂移。
    this.dragHeightRange = layout.heightRange;
    this.dragMaxSideInset = layout.maxSideInset;
    this.dirty = true;
  }

  private trackDrag(touch: TouchObject): void {
    if (this.dragKind === ImeResizeDragKind.None) {
      return;
    }
    if (this.dragKind === ImeResizeDragKind.Height) {
      const nextHeight: number = imeResizeHeightForDrag(
        this.dragStartHeight,
        this.dragStartCoord,
        touchRawY(touch),
        this.dragHeightRange
      );
      if (nextHeight !== this.previewHeight) {
        this.previewHeight = nextHeight;
        if (this.alive) {
          this.onPreview(this.valuesSnapshot());
        }
      }
      return;
    }
    const fromLeft: boolean = this.dragKind === ImeResizeDragKind.Left;
    const nextInset: number = imeResizeSideInsetForDrag(
      this.dragStartInset,
      this.dragStartCoord,
      touchRawX(touch),
      fromLeft,
      this.dragMaxSideInset
    );
    if (nextInset !== this.previewSideInset) {
      this.previewSideInset = nextInset;
      if (this.alive) {
        this.onPreview(this.valuesSnapshot());
      }
    }
  }

  private finishDrag(): void {
    const kind: ImeResizeDragKind = this.dragKind;
    if (kind === ImeResizeDragKind.None) {
      return;
    }
    this.dragKind = ImeResizeDragKind.None;
    this.dragPointerId = -1;
    if (kind === ImeResizeDragKind.Height) {
      if (this.previewHeight !== this.dragStartHeight) {
        this.persistHeight(this.previewHeight);
        if (this.alive) {
          this.onCommit(this.valuesSnapshot());
        }
      }
      return;
    }
    if (this.previewSideInset !== this.dragStartInset) {
      this.persistSideInset(this.previewSideInset);
      if (this.alive) {
        this.onCommit(this.valuesSnapshot());
      }
    }
  }

  /** 中止拖拽但不改预览（用于即将覆盖预览值的重置/取消/拆卸）。 */
  private abandonActiveDrag(): void {
    if (this.dragKind === ImeResizeDragKind.None) {
      return;
    }
    this.dragKind = ImeResizeDragKind.None;
    this.dragPointerId = -1;
  }

  /** 手势取消：回到起手时已提交的预览值并通知宿主，不落盘。 */
  private cancelActiveDrag(): void {
    if (this.dragKind === ImeResizeDragKind.None) {
      return;
    }
    this.dragKind = ImeResizeDragKind.None;
    this.dragPointerId = -1;
    const changed: boolean = this.previewHeight !== this.dragStartHeight ||
      this.previewRaise !== this.dragStartRaise ||
      this.previewSideInset !== this.dragStartInset;
    this.previewHeight = this.dragStartHeight;
    this.previewRaise = this.dragStartRaise;
    this.previewSideInset = this.dragStartInset;
    if (changed && this.alive) {
      this.onPreview(this.valuesSnapshot());
    }
  }

  private onHandleTouch(event: TouchEvent, kind: ImeResizeDragKind): void {
    if (event.type === TouchType.Down) {
      if (this.dragKind !== ImeResizeDragKind.None) {
        return;
      }
      if (event.touches.length > 1) {
        return;
      }
      const touch: TouchObject | null = firstTouchObject(event);
      if (touch === null) {
        return;
      }
      this.beginDrag(kind, touch);
      return;
    }
    if (this.dragKind !== kind) {
      return;
    }
    if (event.type === TouchType.Move) {
      if (event.touches.length > 1) {
        this.cancelActiveDrag();
        return;
      }
      const touch: TouchObject | null = findTouchById(event.touches, this.dragPointerId);
      if (touch === null) {
        return;
      }
      this.trackDrag(touch);
      return;
    }
    if (event.type === TouchType.Up) {
      const lifted: TouchObject | null = liftedTouchObject(event, this.dragPointerId);
      if (lifted === null) {
        this.cancelActiveDrag();
        return;
      }
      this.trackDrag(lifted);
      this.finishDrag();
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.cancelActiveDrag();
    }
  }

  // -------------------------------------------------------------------------
  // 动作：重置 / 确认 / 取消
  // -------------------------------------------------------------------------

  private onReset(): void {
    if (!this.ready || this.closed) {
      return;
    }
    this.abandonActiveDrag();
    this.dirty = true;
    this.applyPreview(defaultImeResizeValues(), true);
    this.enqueue(async (): Promise<void> => {
      const store: preferences.Preferences | null = this.store;
      if (store === null) {
        return;
      }
      await clearImeResizePreferences(store);
    });
    if (this.alive) {
      this.onCommit(this.valuesSnapshot());
    }
  }

  private onConfirm(): void {
    if (this.closed) {
      return;
    }
    this.finishDrag();
    this.closed = true;
    this.dirty = true;
    this.enqueue(async (): Promise<void> => {
      if (!this.alive) {
        return;
      }
      this.onCommit(this.valuesSnapshot());
      this.onClose();
    });
  }

  /** 取消并回滚到打开编辑层时的偏好原值（供宿主返回键/外部关闭调用）。 */
  cancel(): void {
    if (this.closed) {
      return;
    }
    this.abandonActiveDrag();
    this.closed = true;
    this.dirty = true;
    this.enqueue(async (): Promise<void> => {
      const snapshot: ImeResizeSnapshot = this.originalSnapshot;
      if (this.alive) {
        const changed: boolean = this.previewHeight !== snapshot.values.heightDp ||
          this.previewRaise !== snapshot.values.raiseDp ||
          this.previewSideInset !== snapshot.values.sideInsetDp;
        this.previewHeight = snapshot.values.heightDp;
        this.previewRaise = snapshot.values.raiseDp;
        this.previewSideInset = snapshot.values.sideInsetDp;
        if (changed) {
          this.onPreview(this.valuesSnapshot());
        }
      }
      const store: preferences.Preferences | null = this.store;
      if (store !== null) {
        await restoreImeResizeSnapshot(store, snapshot);
      }
      if (this.alive) {
        this.onCommit(this.valuesSnapshot());
        this.onClose();
      }
    });
  }

  // -------------------------------------------------------------------------
  // 尺寸实测与文案
  // -------------------------------------------------------------------------

  private handleRootAreaChange(width: number, height: number): void {
    const w: number = Number.isFinite(width) ? Math.max(0, width) : 0;
    const h: number = Number.isFinite(height) ? Math.max(0, height) : 0;
    if (w === this.rootWidth && h === this.rootHeight) {
      return;
    }
    this.rootWidth = w;
    this.rootHeight = h;
  }

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  private statusText(): string {
    const height: number = Math.round(this.previewHeight);
    const inset: number = Math.round(this.previewSideInset);
    const raise: number = Math.round(this.previewRaise);
    if (raise > 0) {
      return this.localized(
        `高度 ${height} · 抬高 ${raise} · 内收 ${inset}`,
        `Height ${height} · Raise ${raise} · Inset ${inset}`
      );
    }
    return this.localized(
      `高度 ${height} · 内收 ${inset}`,
      `Height ${height} · Inset ${inset}`
    );
  }

  private frameColor(): number {
    return this.dragKind === ImeResizeDragKind.None ? IME_RESIZE_FRAME_COLOR : this.palette.accent;
  }

  private handleIndicatorColor(kind: ImeResizeDragKind): number {
    return this.dragKind === kind ? this.palette.accent : IME_RESIZE_FRAME_COLOR;
  }

  // -------------------------------------------------------------------------
  // Builders
  // -------------------------------------------------------------------------

  @Builder
  dimSegment(rect: ImeFrame) {
    Row()
      .width(rect.right - rect.left)
      .height(rect.bottom - rect.top)
      .position({ x: rect.left, y: rect.top })
      .backgroundColor(IME_RESIZE_DIM_COLOR)
      .hitTestBehavior(HitTestMode.None)
  }

  @Builder
  frameOutline(layout: ImeResizeLayout) {
    Row()
      .width(layout.frameWidth)
      .height(layout.frameHeight)
      .position({ x: layout.frame.left, y: layout.frame.top })
      .border({
        width: IME_RESIZE_FRAME_STROKE_VP,
        color: this.frameColor()
      })
      .backgroundColor(Color.Transparent)
      .hitTestBehavior(HitTestMode.None)
      .id('ime-position-frame')
  }

  @Builder
  sideHandle(rect: ImeFrame, kind: ImeResizeDragKind) {
    Stack({ alignContent: Alignment.Center }) {
      Column({ space: IME_RESIZE_GRIP_GAP_VP }) {
        Row()
          .width(IME_RESIZE_GRIP_ARM_VP)
          .height(IME_RESIZE_GRIP_THICKNESS_VP)
          .borderRadius(IME_RESIZE_GRIP_THICKNESS_VP / 2)
          .backgroundColor(this.handleIndicatorColor(kind))
        Row()
          .width(IME_RESIZE_GRIP_ARM_VP)
          .height(IME_RESIZE_GRIP_THICKNESS_VP)
          .borderRadius(IME_RESIZE_GRIP_THICKNESS_VP / 2)
          .backgroundColor(this.handleIndicatorColor(kind))
        Row()
          .width(IME_RESIZE_GRIP_ARM_VP)
          .height(IME_RESIZE_GRIP_THICKNESS_VP)
          .borderRadius(IME_RESIZE_GRIP_THICKNESS_VP / 2)
          .backgroundColor(this.handleIndicatorColor(kind))
      }
      .justifyContent(FlexAlign.Center)
      .alignItems(HorizontalAlign.Center)
    }
    .width(rect.right - rect.left)
    .height(rect.bottom - rect.top)
    .position({ x: rect.left, y: rect.top })
    .backgroundColor(Color.Transparent)
    .focusable(true)
    .id(kind === ImeResizeDragKind.Left ? IME_RESIZE_LEFT_HANDLE_ID : IME_RESIZE_RIGHT_HANDLE_ID)
    .accessibilityText(kind === ImeResizeDragKind.Left
      ? this.localized('左右拖动左边缘调整键盘宽度', 'Drag the left edge to adjust keyboard width')
      : this.localized('左右拖动右边缘调整键盘宽度', 'Drag the right edge to adjust keyboard width'))
    .onTouch((event: TouchEvent) => {
      this.onHandleTouch(event, kind);
    })
  }

  @Builder
  statusBar(layout: ImeResizeLayout) {
    Row() {
      Text(this.statusText())
        .fontSize(IME_RESIZE_STATUS_FP)
        .fontColor(this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .width(layout.status.right - layout.status.left)
    .height(layout.status.bottom - layout.status.top)
    .position({ x: layout.status.left, y: layout.status.top })
    .padding({ left: 8, right: 8 })
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.auxiliary)
    .borderRadius(IME_RESIZE_ACTION_RADIUS_VP)
    .hitTestBehavior(HitTestMode.None)
    .id(IME_RESIZE_STATUS_ID)
    .accessibilityText(this.statusText())
  }

  @Builder
  resetControl() {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Column({ space: 2 }) {
        Text('↶')
          .fontSize(IME_RESIZE_SYMBOL_FP)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textAlign(TextAlign.Center)
        Text(this.localized('重置', 'Reset'))
          .fontSize(IME_RESIZE_LABEL_FP)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
      }
      .width('100%')
      .height('100%')
      .justifyContent(FlexAlign.Center)
      .alignItems(HorizontalAlign.Center)
    }
    .layoutWeight(1)
    .height('100%')
    .padding(0)
    .backgroundColor(Color.Transparent)
    .borderRadius(0)
    .focusable(true)
    .id(IME_RESIZE_RESET_ID)
    .accessibilityText(this.localized('重置键盘大小与位置', 'Reset keyboard size and position'))
    .onClick(() => {
      this.onReset();
    })
  }

  @Builder
  heightControl() {
    Column({ space: 2 }) {
      Text('↕')
        .fontSize(IME_RESIZE_SYMBOL_FP)
        .fontColor(this.dragKind === ImeResizeDragKind.Height ? this.palette.accent : this.palette.text)
        .maxLines(1)
        .textAlign(TextAlign.Center)
      Text(this.localized('高度', 'Height'))
        .fontSize(IME_RESIZE_LABEL_FP)
        .fontColor(this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
    }
    .layoutWeight(1)
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .alignItems(HorizontalAlign.Center)
    .backgroundColor(this.dragKind === ImeResizeDragKind.Height ? this.palette.pressed : Color.Transparent)
    .focusable(true)
    .id(IME_RESIZE_HEIGHT_ID)
    .accessibilityText(this.localized(
      '按住上下拖动调整键盘高度',
      'Press and drag up or down to adjust keyboard height'
    ))
    .onTouch((event: TouchEvent) => {
      this.onHandleTouch(event, ImeResizeDragKind.Height);
    })
  }

  @Builder
  confirmControl() {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Column({ space: 2 }) {
        Text('✓')
          .fontSize(IME_RESIZE_SYMBOL_FP)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textAlign(TextAlign.Center)
        Text(this.localized('确认', 'Confirm'))
          .fontSize(IME_RESIZE_LABEL_FP)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
      }
      .width('100%')
      .height('100%')
      .justifyContent(FlexAlign.Center)
      .alignItems(HorizontalAlign.Center)
    }
    .layoutWeight(1)
    .height('100%')
    .padding(0)
    .backgroundColor(Color.Transparent)
    .borderRadius(0)
    .focusable(true)
    .id(IME_RESIZE_CONFIRM_ID)
    .accessibilityText(this.localized('确认键盘大小与位置', 'Confirm keyboard size and position'))
    .onClick(() => {
      this.onConfirm();
    })
  }

  @Builder
  actionBar(layout: ImeResizeLayout) {
    Row() {
      this.resetControl()
      this.heightControl()
      this.confirmControl()
    }
    .width(layout.actionBar.right - layout.actionBar.left)
    .height(layout.actionBar.bottom - layout.actionBar.top)
    .position({ x: layout.actionBar.left, y: layout.actionBar.top })
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.surface)
    .borderRadius(IME_RESIZE_ACTION_RADIUS_VP)
    .border({
      width: IME_RESIZE_ACTION_BORDER_VP,
      color: imePaletteBorder(this.palette, true)
    })
    .shadow({
      radius: 12,
      color: IME_RESIZE_ACTION_SHADOW_COLOR,
      offsetX: 0,
      offsetY: 4
    })
    .clip(true)
    .zIndex(10)
    .id(IME_RESIZE_ACTIONS_ID)
  }

  @Builder
  resizeOverlay(layout: ImeResizeLayout) {
    Stack({ alignContent: Alignment.TopStart }) {
      if (layout.dimTop.right > layout.dimTop.left && layout.dimTop.bottom > layout.dimTop.top) {
        this.dimSegment(layout.dimTop)
      }
      if (layout.dimBottom.right > layout.dimBottom.left && layout.dimBottom.bottom > layout.dimBottom.top) {
        this.dimSegment(layout.dimBottom)
      }
      if (layout.dimLeft.right > layout.dimLeft.left && layout.dimLeft.bottom > layout.dimLeft.top) {
        this.dimSegment(layout.dimLeft)
      }
      if (layout.dimRight.right > layout.dimRight.left && layout.dimRight.bottom > layout.dimRight.top) {
        this.dimSegment(layout.dimRight)
      }
      if (layout.frameWidth > 0 && layout.frameHeight > 0) {
        this.frameOutline(layout)
      }
      if (layout.leftHandle.right > layout.leftHandle.left &&
        layout.leftHandle.bottom > layout.leftHandle.top) {
        this.sideHandle(layout.leftHandle, ImeResizeDragKind.Left)
      }
      if (layout.rightHandle.right > layout.rightHandle.left &&
        layout.rightHandle.bottom > layout.rightHandle.top) {
        this.sideHandle(layout.rightHandle, ImeResizeDragKind.Right)
      }
      if (layout.status.right > layout.status.left && layout.status.bottom > layout.status.top) {
        this.statusBar(layout)
      }
      if (layout.actionBar.right > layout.actionBar.left &&
        layout.actionBar.bottom > layout.actionBar.top) {
        this.actionBar(layout)
      }
    }
    .width('100%')
    .height('100%')
  }

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.ready) {
        this.resizeOverlay(this.resolveLayout())
      }
    }
    .width('100%')
    .height('100%')
    .hitTestBehavior(HitTestMode.Block)
    .onTouch((_event: TouchEvent) => {
      // 覆盖层消费空白区域触摸，阻断穿透到下方键盘。
    })
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      const height: number = Number(newValue.height) || 0;
      this.handleRootAreaChange(width, height);
    })
    .id(IME_RESIZE_EDITOR_ID)
  }
}

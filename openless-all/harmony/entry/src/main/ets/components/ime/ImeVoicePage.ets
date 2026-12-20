/**
 * ImeVoicePage —— T25 语音输入页（HarmonyOS ArkUI，全新重写）
 *
 * 对齐安卓真源 `ImeVoicePanel.kt`（dp → vp 1:1，android-native-main-ui / PR #1513）：
 * - 根 `Column` 固定段高 + 背景 `palette.surface`：
 *   · header 40vp（`@BuilderParam header` 注入，等价 Android 构造参数 header）；
 *   · status 30vp（13sp secondaryText，中心单行，等价 `status`）；
 *   · modeHint 行 22vp（11sp secondaryText，默认「上滑 RAW · 左滑速记 · 右滑云笔记 · 下滑取消」，
 *     英文双份；面板高度 < 300vp 时收起该行，对齐 `onSizeChanged` compact 逻辑）；
 *   · chips 行 34vp（RAW / 速记 / 云笔记 / 取消；chip 高 28、圆角 15、左右内边距 14、
 *     4vp 外边距、`palette.auxiliary` 底、12sp `palette.text`；取消默认禁用 α0.4）；
 *   · body `Stack`（`layoutWeight(1)`，等价 Android FrameLayout 权重 1）：
 *     中心圆形麦克风按钮（`ImeMicButton`，默认 150vp，按 body 可用高动态钳制 0..190vp，
 *     对齐 `resizeVoiceButton`：`bodyHeight - 8 - resultHeight - warningHeight`）；
 *     顶部居中 warning（12sp `palette.error`，可点击重试，对齐 `warning`）；
 *     底部居中 resultRow（`palette.auxiliary` 圆角 14，撤销 / 编辑 accent 13sp，对齐 `resultRow`）；
 *   · footer 46vp（`@` 权重 1、换行 1.6、⌫ 1.6，键高 38、圆角 6、3vp 外边距、左右 6/上下 3 内边距，
 *     对齐 footer 权重布局）。
 * - `renderAvailability` 语义映射为响应式 props（`recording`/`processing`/`cancellable`/
 *   `canUseVoiceModes`/`voiceEnabled`）：取消 chip 仅 `cancellable` 可用；模式 chips 仅
 *   `canUseVoiceModes` 可用；footer 键与 undo/edit 仅 `!recording && !processing` 可用；
 *   禁用态统一 α0.4（T01 `ImeSemanticTokens.disabled`）。
 * - `renderControls(epoch, requestId, snapshot, canFinish, processingLabel, capture, label)`
 *   对应 `useControlsSlot` + `@BuilderParam controls` 槽位：槽位生效时隐藏取消 chip、
 *   用注入控件替换中心麦克风按钮，并按 warning/result 实测高调整槽位上下内边距
 *   （等价 Android 调整 slot layoutParams margin）；同时导出纯模型
 *   `ImeVoiceActions` / `ImeVoiceControlState` / `buildImeVoiceControlState` 供宿主计算槽位状态。
 * - `applyInteractionPolicy` 映射为 `repeatIntervalMs` prop：值变化时先中止旧 repeat 与按下态，
 *   相同值不影响进行中的交互；⌫ 连发复用 T04 `InteractionPolicy`（30–200ms，默认 60ms）
 *   与长按延迟（默认 500ms，等价 `ViewConfiguration.getLongPressTimeout`）。
 * - footer 键触摸：DOWN 即反馈一次 `onFeedback`，UP 依据「仍覆盖在本键内且未进入连发」提交动作
 *   （对齐 Android `commit = backspacePressed && !backspaceRepeating && inside`）；
 *   Move 出界即停止连发并复位按下态；Cancel/多指中止且不提交；原生 `onClick` 仅用于
 *   无障碍/键盘点击，触摸后短窗口内的原生 click 被忽略，避免重复反馈或重复动作。
 * - 麦克风按钮手势（对齐 Android `ImeVoiceButton.resolveGesture`）：阈值 28vp；
 *   TAP / 上滑 RAW（录音且云笔记 armed 时为 REVIEW_CLOUD）/ 下滑 CANCEL（仅录音时）/
 *   左滑 QUICK_NOTE / 右滑 CLOUD_NOTE，终点坐标判定、Cancel 不提交。
 *   依赖 T24 `ImeMicButton` 仅作绘制与按下态，手势由本页原始触摸坐标解析（等价 Android 按钮内解析）。
 *   注：上滑润色/取消/翻译/保持的目标行覆盖层属于 T26（ImeVoiceSlide / ImeVoiceOverlay）。
 * - 自动返回主键盘：`phase` 从非终态进入终态（DONE / CANCELLED / ERROR）且
 *   `autoReturnToKeyboard` 为 true 时回调 `onReturnToKeyboard`；页面不直接操作引擎，
 *   实际返回由宿主外壳执行（对齐「Views 不直接调用 native」约束）。
 * - 文案中英双份（`englishUi`）。
 *
 * ArkTS 类型安全：全部显式类型；无 any/unknown、无位运算、无引擎/存储依赖；
 * 颜色为 T01 的无符号 0xAARRGGBB 数值；依赖 T01（ImeThemeTokens）、T04（ImeGestureModel）、
 * T06（ImeVoiceModel）、T24（ImeMicButton）。
 */

import { ImePalette, ImeSemanticTokens, imePaletteIsDark, resolveImePalette } from './ImeThemeTokens';
import { InteractionPolicy } from './ImeGestureModel';
import { ImeMicButton, IME_MIC_DEFAULT_SIZE_VP } from './ImeMicButton';
import {
  ImeVoiceMode,
  ImeVoicePhase,
  ImeVoiceUiSnapshot,
  normalizeVoiceLevel
} from './ImeVoiceModel';

/* ------------------------------------------------------------------ */
/* 几何 / 样式常量（安卓 dp → 鸿蒙 vp 1:1）                            */
/* ------------------------------------------------------------------ */

/** 头部槽高度（Android `dp(40)`）。 */
export const IME_VOICE_HEADER_HEIGHT_VP: number = 40;
/** 状态文字高度（Android `dp(30)`）。 */
export const IME_VOICE_STATUS_HEIGHT_VP: number = 30;
/** 手势提示行高度（Android `dp(22)`）。 */
export const IME_VOICE_MODE_HINT_HEIGHT_VP: number = 22;
/** chips 行高度（Android `dp(34)`）。 */
export const IME_VOICE_CHIPS_HEIGHT_VP: number = 34;
/** 单个 chip 高度（Android `dp(28)`）。 */
export const IME_VOICE_CHIP_HEIGHT_VP: number = 28;
/** chip 圆角（Android `dp(15)`）。 */
export const IME_VOICE_CHIP_RADIUS_VP: number = 15;
/** chip 左右内边距（Android `dp(14)`）。 */
export const IME_VOICE_CHIP_PADDING_H_VP: number = 14;
/** chip 左右外边距（Android `marginStart/marginEnd = dp(4)`）。 */
export const IME_VOICE_CHIP_MARGIN_H_VP: number = 4;
/** chip 字号（Android `12f`）。 */
export const IME_VOICE_CHIP_FONT_VP: number = 12;
/** chips 行左右内边距（Android `dp(8)`）。 */
export const IME_VOICE_CHIPS_PADDING_H_VP: number = 8;
/** chips 行上下内边距（Android `dp(2)`）。 */
export const IME_VOICE_CHIPS_PADDING_V_VP: number = 2;
/** body 高度计算预留（Android `bodyHeight - dp(8)`）。 */
export const IME_VOICE_BODY_INSET_VP: number = 8;
/** 圆形麦克风按钮最大直径（Android `coerceIn(0, dp(190))`）。 */
export const IME_VOICE_BUTTON_MAX_VP: number = 190;
/** 圆形麦克风按钮默认直径（Android `dp(150)`；与 T24 默认值一致）。 */
export const IME_VOICE_BUTTON_DEFAULT_VP: number = IME_MIC_DEFAULT_SIZE_VP;
/** warning 字号（Android `12f`）。 */
export const IME_VOICE_WARNING_FONT_VP: number = 12;
/** warning 左右内边距（Android `dp(8)`）。 */
export const IME_VOICE_WARNING_PADDING_H_VP: number = 8;
/** warning 上下内边距（Android `dp(2)`）。 */
export const IME_VOICE_WARNING_PADDING_V_VP: number = 2;
/** resultRow 圆角（Android `dp(14)`）。 */
export const IME_VOICE_RESULT_RADIUS_VP: number = 14;
/** resultRow 左右内边距（Android `dp(8)`）。 */
export const IME_VOICE_RESULT_PADDING_H_VP: number = 8;
/** resultRow 上下内边距（Android `dp(2)`）。 */
export const IME_VOICE_RESULT_PADDING_V_VP: number = 2;
/** 撤销/编辑动作文字字号（Android `13f`）。 */
export const IME_VOICE_ACTION_FONT_VP: number = 13;
/** 撤销/编辑动作文字左右内边距（Android `dp(14)`）。 */
export const IME_VOICE_ACTION_PADDING_H_VP: number = 14;
/** 撤销/编辑动作文字上下内边距（Android `dp(6)`）。 */
export const IME_VOICE_ACTION_PADDING_V_VP: number = 6;
/** footer 行高度（Android `dp(46)`）。 */
export const IME_VOICE_FOOTER_HEIGHT_VP: number = 46;
/** footer 左右内边距（Android `dp(6)`）。 */
export const IME_VOICE_FOOTER_PADDING_H_VP: number = 6;
/** footer 上下内边距（Android `dp(3)`）。 */
export const IME_VOICE_FOOTER_PADDING_V_VP: number = 3;
/** footer 键高度（Android `dp(38)`）。 */
export const IME_VOICE_FOOTER_KEY_HEIGHT_VP: number = 38;
/** footer 键圆角（Android `dp(6)`）。 */
export const IME_VOICE_FOOTER_KEY_RADIUS_VP: number = 6;
/** footer 键左右外边距（Android `marginStart/marginEnd = dp(3)`）。 */
export const IME_VOICE_FOOTER_KEY_MARGIN_H_VP: number = 3;
/** footer 键字号（Android `17f`）。 */
export const IME_VOICE_FOOTER_KEY_FONT_VP: number = 17;
/** footer 键权重（Android `@` 1、换行 1.6、⌫ 1.6）。 */
export const IME_VOICE_FOOTER_AT_WEIGHT: number = 1;
export const IME_VOICE_FOOTER_ENTER_WEIGHT: number = 1.6;
export const IME_VOICE_FOOTER_BACKSPACE_WEIGHT: number = 1.6;
/** 小屏面板高度阈值：< 300vp 收起 modeHint 行（Android `dp(300)`）。 */
export const IME_VOICE_COMPACT_HEIGHT_VP: number = 300;
/** 按钮手势判定阈值（Android `max(touchSlop, dp(28))`；touchSlop 通常远小于 28）。 */
export const IME_VOICE_GESTURE_THRESHOLD_VP: number = 28;
/** footer 长按首次连发延迟（Android `ViewConfiguration.getLongPressTimeout()` 回退 500ms）。 */
export const IME_VOICE_HOLD_DELAY_MS: number = 500;
/** 触摸 UP 后原生 click 的结算窗口（用于避免触摸与原生 click 重复触发）。 */
export const IME_VOICE_FOOTER_SETTLE_MS: number = 120;
/** 控制槽文案截断上限（Android `label.take(256)`）。 */
export const IME_VOICE_CONTROL_LABEL_LIMIT: number = 256;

/* ------------------------------------------------------------------ */
/* 纯模型（对齐 Android ImeVoiceButton.kt / ImeVoicePanel.kt）         */
/* ------------------------------------------------------------------ */

/** 麦克风按钮手势（Android `ImeVoiceGesture`）。 */
export enum ImeVoiceGesture {
  TAP = 0,
  RAW = 1,
  QUICK_NOTE = 2,
  CLOUD_NOTE = 3,
  REVIEW_CLOUD = 4,
  CANCEL = 5
}

/** footer 功能键（按 Row 顺序）。 */
export enum ImeVoiceFooterKey {
  AT = 0,
  ENTER = 1,
  BACKSPACE = 2
}

/**
 * 语音手势纯解析（对齐 Android `ImeVoiceButton.resolveGesture`）：
 * 阈值内为 TAP；垂直优先：上滑 RAW（录音且云笔记 armed → REVIEW_CLOUD），
 * 下滑仅录音时 CANCEL；水平：左滑 QUICK_NOTE / 右滑 CLOUD_NOTE。
 */
export function resolveImeVoiceGesture(
  dx: number,
  dy: number,
  threshold: number,
  recording: boolean,
  cloud: boolean
): ImeVoiceGesture | null {
  const safeThreshold: number = Number.isFinite(threshold) && threshold > 0
    ? threshold
    : IME_VOICE_GESTURE_THRESHOLD_VP;
  const safeDx: number = Number.isFinite(dx) ? dx : 0;
  const safeDy: number = Number.isFinite(dy) ? dy : 0;
  const horizontal: number = Math.abs(safeDx);
  const vertical: number = Math.abs(safeDy);
  if (horizontal < safeThreshold && vertical < safeThreshold) {
    return ImeVoiceGesture.TAP;
  }
  if (vertical >= horizontal && safeDy < 0) {
    return recording && cloud ? ImeVoiceGesture.REVIEW_CLOUD : ImeVoiceGesture.RAW;
  }
  if (vertical >= horizontal && safeDy > 0) {
    return recording ? ImeVoiceGesture.CANCEL : null;
  }
  if (safeDx < 0) {
    return ImeVoiceGesture.QUICK_NOTE;
  }
  return ImeVoiceGesture.CLOUD_NOTE;
}

/** 语音进行中的阶段（非终态）。 */
export function isActiveVoicePhase(phase: ImeVoicePhase): boolean {
  return phase === ImeVoicePhase.STARTING || phase === ImeVoicePhase.RECORDING ||
    phase === ImeVoicePhase.PROCESSING || phase === ImeVoicePhase.SUBMITTING;
}

/** 语音终态阶段（完成/取消/错误）。 */
export function isTerminalVoicePhase(phase: ImeVoicePhase): boolean {
  return phase === ImeVoicePhase.DONE || phase === ImeVoicePhase.CANCELLED ||
    phase === ImeVoicePhase.ERROR;
}

/**
 * 语音控制槽动作快照（对齐 Android `ImeVoiceActions`）：
 * `enabled = canStart || canFinish`；CANCEL 需 canCancel；REVIEW_CLOUD 需
 * canFinish 且当前模式为 CLOUD_NOTE。
 */
export class ImeVoiceActions {
  readonly epoch: number;
  readonly requestId: number;
  readonly canStart: boolean;
  readonly canFinish: boolean;
  readonly canCancel: boolean;
  readonly mode: ImeVoiceMode;

  constructor(
    epoch: number,
    requestId: number,
    canStart: boolean,
    canFinish: boolean,
    canCancel: boolean,
    mode: ImeVoiceMode
  ) {
    this.epoch = epoch;
    this.requestId = requestId;
    this.canStart = canStart;
    this.canFinish = canFinish;
    this.canCancel = canCancel;
    this.mode = mode;
  }

  isEnabled(): boolean {
    return this.canStart || this.canFinish;
  }

  accepts(gesture: ImeVoiceGesture): boolean {
    if (gesture === ImeVoiceGesture.CANCEL) {
      return this.canCancel;
    }
    if (gesture === ImeVoiceGesture.REVIEW_CLOUD) {
      return this.canFinish && this.mode === ImeVoiceMode.CLOUD_NOTE;
    }
    return this.isEnabled();
  }
}

/** 控制槽渲染状态（对齐 Android `ImeVoiceControlState`）。 */
export class ImeVoiceControlState {
  readonly actions: ImeVoiceActions;
  readonly label: string;
  readonly processingLabel: string | null;
  readonly level: number | null;
  readonly dark: boolean;
  readonly english: boolean;

  constructor(
    actions: ImeVoiceActions,
    label: string,
    processingLabel: string | null,
    level: number | null,
    dark: boolean,
    english: boolean
  ) {
    this.actions = actions;
    this.label = label;
    this.processingLabel = processingLabel;
    this.level = level;
    this.dark = dark;
    this.english = english;
  }
}

/**
 * 由 `(epoch, requestId, snapshot, canFinish, processingLabel, capture, label)` 构建槽位状态
 * （对齐 Android `ImeVoicePanel.renderControls` 的入参语义；文案截断到 256 字符）。
 */
export function buildImeVoiceControlState(
  epoch: number,
  requestId: number,
  snapshot: ImeVoiceUiSnapshot,
  canFinish: boolean,
  processingLabel: string | null,
  capture: boolean,
  label: string,
  palette: ImePalette,
  english: boolean
): ImeVoiceControlState {
  const safeLabel: string = label.length > IME_VOICE_CONTROL_LABEL_LIMIT
    ? label.substring(0, IME_VOICE_CONTROL_LABEL_LIMIT)
    : label;
  const safeProcessing: string | null = processingLabel === null
    ? null
    : (processingLabel.length > IME_VOICE_CONTROL_LABEL_LIMIT
      ? processingLabel.substring(0, IME_VOICE_CONTROL_LABEL_LIMIT)
      : processingLabel);
  const level: number | null = capture ? normalizeVoiceLevel(snapshot.audioLevel) : null;
  return new ImeVoiceControlState(
    new ImeVoiceActions(
      epoch,
      requestId,
      snapshot.canStart,
      canFinish,
      snapshot.canCancel,
      snapshot.mode
    ),
    safeLabel,
    safeProcessing,
    level,
    imePaletteIsDark(palette),
    english
  );
}

/* ------------------------------------------------------------------ */
/* 工具函数                                                            */
/* ------------------------------------------------------------------ */

/** 解析 ArkUI Area 长度（vp）；非法/未知值回退 0。 */
function parseVpLength(value: Length): number {
  if (typeof value === 'number') {
    return Number.isFinite(value) ? value : 0;
  }
  if (typeof value === 'string') {
    const parsed: number = Number.parseFloat(value);
    return Number.isFinite(parsed) ? parsed : 0;
  }
  return 0;
}

/** 空头部槽默认实现：未注入时保持稳定空树，不产生额外节点行为。 */
@Builder
function emptyImeVoiceHeader() {}

/** 空控制槽默认实现：`useControlsSlot` 为 false 时不会渲染。 */
@Builder
function emptyImeVoiceControls() {}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeVoicePage {
  /* ---------------- T01 主题 / 本地化 ---------------- */

  /** 语义调色板（T01）；默认浅色用于自包含预览。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 英文 UI（全部文案中英双份，对齐 Android englishUi）。 */
  @Prop englishUi: boolean = false;

  /* ---------------- 槽位 ---------------- */

  /** 头部槽（40vp 固定高度，等价 Android 构造参数 header）。 */
  @BuilderParam header: () => void = emptyImeVoiceHeader;
  /** 控制槽（仅 `useControlsSlot` 为 true 时渲染，等价 Android `controlFactory` 槽）。 */
  @BuilderParam controls: () => void = emptyImeVoiceControls;

  /* ---------------- T06 投影后的响应式输入 ---------------- */

  /** 状态行文本（等价 Android `status.text`）。 */
  @Prop statusText: string = '';
  /** 状态行是否显示（等价服务层 `status.visibility = if (busy || capture) VISIBLE else GONE`）。 */
  @Prop statusVisible: boolean = true;
  /** 是否正在录音（等价 `renderAvailability` recording / capture）。 */
  @Prop @Watch('onAvailabilityChanged') recording: boolean = false;
  /** 是否正在处理（识别/润色中，等价 `renderAvailability` processing / busy）。 */
  @Prop @Watch('onAvailabilityChanged') processing: boolean = false;
  /** 取消 chip 是否可用（等价 `cancellable = snapshot.canCancel`；默认禁用 α0.4）。 */
  @Prop @Watch('onAvailabilityChanged') cancellable: boolean = false;
  /** RAW/速记/云笔记 chips 是否可用（等价 `canUseVoiceModes = recording || !processing`）。 */
  @Prop @Watch('onAvailabilityChanged') canUseVoiceModes: boolean = true;
  /** 麦克风按钮是否可用（等价 `snapshot.canStart || (ownsRequest && recording)`）。 */
  @Prop @Watch('onAvailabilityChanged') voiceEnabled: boolean = true;
  /** 真实采集电平（0..1，越界/非有限值由 T06 归一化钳制；静音阈值 0.02 在 T24 内处理）。 */
  @Prop audioLevel: number = 0;
  /** 当前 armed 模式（供 T24 圆形按钮状态环着色）。 */
  @Prop rawModeActive: boolean = false;
  @Prop quickNoteActive: boolean = false;
  @Prop cloudNoteActive: boolean = false;
  /** 减少动效门禁（透传 T24 处理态旋转）。 */
  @Prop reducedMotion: boolean = false;
  /** 语音阶段（T06）；仅用于「完成后自动返回主键盘」钩子判定。 */
  @Prop @Watch('onVoicePhaseChanged') phase: ImeVoicePhase = ImeVoicePhase.IDLE;
  /** 终态时是否回调 `onReturnToKeyboard`（实际返回主键盘由宿主外壳执行）。 */
  @Prop autoReturnToKeyboard: boolean = true;

  /* ---------------- 警告 / 结果行 / 策略 / 槽位开关 ---------------- */

  /** 顶部 warning 是否可见（语音暂不可用/静音提示等，对齐 Android `warning`）。 */
  @Prop @Watch('onWarningVisibilityChanged') warningVisible: boolean = false;
  /** warning 文案；空串使用内置中英文默认文案。 */
  @Prop warningText: string = '';
  /** 底部撤销/编辑结果行是否可见（等价 Android `resultRow` visibility）。 */
  @Prop @Watch('onResultVisibilityChanged') resultVisible: boolean = false;
  /** 连发节奏（ms，T04 `InteractionPolicy` 钳制 30–200，默认 60；对齐 `applyInteractionPolicy`）。 */
  @Prop @Watch('onRepeatPolicyChanged') repeatIntervalMs: number = InteractionPolicy.DEFAULT_REPEAT_MS;
  /** 是否启用注入控制槽（等价 Android `controlFactory != null`）。 */
  @Prop @Watch('onControlsSlotChanged') useControlsSlot: boolean = false;
  /** 可选固定页面高度（vp）；<= 0 时高度 100% 填满宿主容器。 */
  @Prop pageHeightVp: number = 0;

  /* ---------------- 回调（Views 不直接调用 native） ---------------- */

  /** 麦克风按钮手势回调（TAP / RAW / QUICK_NOTE / CLOUD_NOTE / REVIEW_CLOUD / CANCEL）。 */
  onVoiceGesture: (gesture: ImeVoiceGesture) => void = (_gesture: ImeVoiceGesture): void => {};
  /** 结果行撤销。 */
  onUndo: () => void = (): void => {};
  /** 结果行编辑。 */
  onEdit: () => void = (): void => {};
  /** footer 换行键。 */
  onEnter: () => void = (): void => {};
  /** footer ⌫ 键（单击与连发脉冲各调用一次）。 */
  onBackspace: () => void = (): void => {};
  /** footer @ 键。 */
  onAt: () => void = (): void => {};
  /** warning 点击重试。 */
  onRestart: () => void = (): void => {};
  /** 触觉/按键反馈（仅 footer 键 DOWN 与连发脉冲，对齐 Android onFeedback）。 */
  onFeedback: () => void = (): void => {};
  /** 自动返回主键盘请求（宿主负责实际切换回主键盘）。 */
  onReturnToKeyboard: () => void = (): void => {};

  /* ---------------- 本地状态 ---------------- */

  @State private pageHeight: number = 0;
  @State private voiceButtonSize: number = IME_VOICE_BUTTON_DEFAULT_VP;
  @State private warningHeight: number = 0;
  @State private resultHeight: number = 0;
  @State private pressedFooterKey: number = -1;

  private bodyHeight: number = 0;
  private policy: InteractionPolicy = InteractionPolicy.DEFAULT;
  private previousPhase: ImeVoicePhase = ImeVoicePhase.IDLE;
  private viewAttached: boolean = false;

  /* footer 连发 / 提交状态 */
  private backspacePressed: boolean = false;
  private backspaceRepeating: boolean = false;
  private repeatTimerId: number = -1;
  private footerSettleTimerId: number = -1;
  private footerFeedbackGiven: boolean = false;
  private ignoreNextFooterClick: boolean = false;
  private footerKeyWidths: number[] = [0, 0, 0];
  private footerKeyHeights: number[] = [0, 0, 0];

  /* 麦克风按钮手势追踪 */
  private voiceTracking: boolean = false;
  private voicePointerId: number = -1;
  private voiceDownX: number = 0;
  private voiceDownY: number = 0;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.viewAttached = true;
    this.policy = InteractionPolicy.fromStoredRepeat(this.repeatIntervalMs);
    this.previousPhase = this.phase;
    this.recomputeVoiceButtonSize();
  }

  aboutToDisappear(): void {
    this.viewAttached = false;
    this.cancelInteractions();
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令                                                          */
  /* ---------------------------------------------------------------- */

  /**
   * 页面切换/失焦/窗口拆卸时中止本页全部进行中的交互（对齐 T04 取消契约）：
   * 停止 ⌫ 连发、复位按下态、清除麦克风手势追踪，不产生任何提交。
   */
  cancelInteractions(): void {
    this.stopBackspaceRepeat();
    this.clearFooterSettleTimer();
    this.pressedFooterKey = -1;
    this.footerFeedbackGiven = false;
    this.ignoreNextFooterClick = false;
    this.resetVoiceGesture();
  }

  /* ---------------------------------------------------------------- */
  /* T01 token / 文案                                                  */
  /* ---------------------------------------------------------------- */

  private tokens(): ImeSemanticTokens {
    return new ImeSemanticTokens(this.palette);
  }

  private disabledAlpha(): number {
    return this.tokens().disabled.alpha;
  }

  private statusFontSize(): number {
    return this.tokens().typography.captionSp;
  }

  private modeHintFontSize(): number {
    return this.tokens().typography.toolSp;
  }

  private modeHintText(): string {
    return this.englishUi
      ? 'Swipe ↑ RAW · ← Quick note · → Cloud · ↓ Cancel'
      : '上滑 RAW · 左滑速记 · 右滑云笔记 · 下滑取消';
  }

  private quickNoteLabel(): string {
    return this.englishUi ? 'Quick note' : '速记';
  }

  private cloudNoteLabel(): string {
    return this.englishUi ? 'Cloud note' : '云笔记';
  }

  private cancelLabel(): string {
    return this.englishUi ? 'Cancel' : '取消';
  }

  private cancelAccessibilityLabel(): string {
    return this.englishUi ? 'Cancel dictation' : '取消听写';
  }

  private enterLabel(): string {
    return this.englishUi ? 'Enter' : '换行';
  }

  private undoLabel(): string {
    return this.englishUi ? 'Undo' : '撤销';
  }

  private editLabel(): string {
    return this.englishUi ? 'Edit' : '编辑';
  }

  private warningLabel(): string {
    if (this.warningText.length > 0) {
      return this.warningText;
    }
    return this.englishUi ? 'Voice unavailable. Tap to retry' : '语音暂不可用，点击重试';
  }

  private statusAccessibilityText(): string {
    if (this.useControlsSlot && this.statusText.length > 0) {
      return this.statusText;
    }
    return this.englishUi ? 'Voice status' : '语音状态';
  }

  private voiceButtonAccessibility(): string {
    if (this.recording) {
      return this.englishUi ? 'Finish dictation' : '结束听写';
    }
    if (this.processing) {
      return this.englishUi ? 'Processing dictation' : '正在处理听写';
    }
    return this.englishUi ? 'Start dictation' : '开始听写';
  }

  /* ---------------------------------------------------------------- */
  /* 可用性（对齐 Android renderAvailability）                         */
  /* ---------------------------------------------------------------- */

  /** 编辑类动作（footer 键与 undo/edit）仅非录音非处理可用。 */
  private editingAllowed(): boolean {
    return !this.recording && !this.processing;
  }

  private cancelEnabled(): boolean {
    return this.cancellable;
  }

  private modesEnabled(): boolean {
    return this.canUseVoiceModes;
  }

  private footerKeyFill(key: ImeVoiceFooterKey): number {
    return this.pressedFooterKey === key ? this.palette.pressed : this.palette.key;
  }

  private footerKeyId(key: ImeVoiceFooterKey): string {
    if (key === ImeVoiceFooterKey.AT) {
      return 'ime-voice-key-at';
    }
    if (key === ImeVoiceFooterKey.ENTER) {
      return 'ime-voice-key-enter';
    }
    return 'ime-voice-key-backspace';
  }

  /* ---------------------------------------------------------------- */
  /* @Watch 处理                                                       */
  /* ---------------------------------------------------------------- */

  /** 可用性变化：禁用编辑类动作时中止连发与按下态（对齐 renderAvailability）。 */
  private onAvailabilityChanged(): void {
    if (!this.editingAllowed()) {
      this.stopBackspaceRepeat();
      this.pressedFooterKey = -1;
      this.footerFeedbackGiven = false;
    }
    if (!this.voiceEnabled) {
      this.resetVoiceGesture();
    }
  }

  /** 统一互动策略：值变化先中止旧 repeat / 按下态；相同值不影响进行中的交互。 */
  private onRepeatPolicyChanged(): void {
    const next: InteractionPolicy = InteractionPolicy.fromStoredRepeat(this.repeatIntervalMs);
    if (next.repeatIntervalMs === this.policy.repeatIntervalMs) {
      return;
    }
    this.stopBackspaceRepeat();
    this.pressedFooterKey = -1;
    this.footerFeedbackGiven = false;
    this.ignoreNextFooterClick = false;
    this.policy = next;
  }

  private onWarningVisibilityChanged(): void {
    if (!this.warningVisible) {
      this.warningHeight = 0;
    }
    this.recomputeVoiceButtonSize();
  }

  private onResultVisibilityChanged(): void {
    if (!this.resultVisible) {
      this.resultHeight = 0;
    }
    this.recomputeVoiceButtonSize();
  }

  private onControlsSlotChanged(): void {
    this.recomputeVoiceButtonSize();
  }

  /** 非终态进入终态时发出「自动返回主键盘」请求（宿主执行实际切换）。 */
  private onVoicePhaseChanged(): void {
    const previous: ImeVoicePhase = this.previousPhase;
    this.previousPhase = this.phase;
    if (!this.autoReturnToKeyboard) {
      return;
    }
    if (!isTerminalVoicePhase(previous) && isTerminalVoicePhase(this.phase)) {
      this.onReturnToKeyboard();
    }
  }

  /* ---------------------------------------------------------------- */
  /* 尺寸（对齐 Android resizeVoiceButton / onSizeChanged）            */
  /* ---------------------------------------------------------------- */

  private measuredPageHeight(): number {
    return this.pageHeight > 0 ? this.pageHeight : this.pageHeightVp;
  }

  /** 小屏（< 300vp）收起 modeHint 行，把高度让给中心按钮与 footer。 */
  private isCompact(): boolean {
    const height: number = this.measuredPageHeight();
    return height > 0 && height < IME_VOICE_COMPACT_HEIGHT_VP;
  }

  /**
   * 按 body 可用高度钳制圆形按钮直径 0..190vp：
   * available = bodyHeight - 8 - resultHeight(可见时) - warningHeight(可见时)。
   * 控制槽生效时由槽位上下内边距约束（等价 Android 调整 slot margin 后返回）。
   */
  private recomputeVoiceButtonSize(): void {
    if (!(this.bodyHeight > 0)) {
      return;
    }
    if (this.useControlsSlot) {
      return;
    }
    const resultHeight: number = this.resultVisible ? this.resultHeight : 0;
    const warningHeight: number = this.warningVisible ? this.warningHeight : 0;
    const available: number = this.bodyHeight - IME_VOICE_BODY_INSET_VP - resultHeight - warningHeight;
    const clamped: number = Math.max(0, Math.min(IME_VOICE_BUTTON_MAX_VP, available));
    if (clamped <= 0) {
      return;
    }
    if (Math.abs(clamped - this.voiceButtonSize) < 0.01) {
      return;
    }
    this.voiceButtonSize = clamped;
  }

  private controlsTopInset(): number {
    return this.warningVisible ? this.warningHeight : 0;
  }

  private controlsBottomInset(): number {
    return this.resultVisible ? this.resultHeight : 0;
  }

  private buttonLevel(): number {
    return normalizeVoiceLevel(this.audioLevel);
  }

  /* ---------------------------------------------------------------- */
  /* footer 触摸 / 连发 / 提交（对齐 Android footerKey + backspaceRepeat） */
  /* ---------------------------------------------------------------- */

  private isInsideFooterKey(key: ImeVoiceFooterKey, touch: TouchObject): boolean {
    const width: number = this.footerKeyWidths[key];
    const height: number = this.footerKeyHeights[key];
    if (!(width > 0) || !(height > 0)) {
      return true;
    }
    return touch.x >= 0 && touch.y >= 0 && touch.x < width && touch.y < height;
  }

  private handleFooterTouch(key: ImeVoiceFooterKey, event: TouchEvent): void {
    if (!this.editingAllowed()) {
      this.stopBackspaceRepeat();
      this.pressedFooterKey = -1;
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.stopBackspaceRepeat();
      this.pressedFooterKey = -1;
      this.footerFeedbackGiven = false;
      this.ignoreNextFooterClick = false;
      this.clearFooterSettleTimer();
      return;
    }
    if (event.type === TouchType.Down) {
      this.stopBackspaceRepeat();
      this.clearFooterSettleTimer();
      this.ignoreNextFooterClick = false;
      if (event.touches.length !== 1) {
        this.pressedFooterKey = -1;
        this.footerFeedbackGiven = false;
        return;
      }
      this.pressedFooterKey = key;
      this.backspacePressed = true;
      this.backspaceRepeating = false;
      this.onFeedback();
      this.footerFeedbackGiven = true;
      if (key === ImeVoiceFooterKey.BACKSPACE) {
        this.scheduleBackspaceRepeat(IME_VOICE_HOLD_DELAY_MS);
      }
      return;
    }
    if (event.type === TouchType.Move) {
      if (event.touches.length !== 1) {
        this.stopBackspaceRepeat();
        this.pressedFooterKey = -1;
        return;
      }
      const point: TouchObject = event.touches[0];
      if (!this.isInsideFooterKey(key, point)) {
        this.stopBackspaceRepeat();
        if (this.pressedFooterKey === key) {
          this.pressedFooterKey = -1;
        }
      }
      return;
    }
    if (event.type === TouchType.Up) {
      let inside: boolean = false;
      if (event.changedTouches.length > 0) {
        inside = this.isInsideFooterKey(key, event.changedTouches[0]);
      }
      const pressedHere: boolean = this.pressedFooterKey === key;
      const commit: boolean = this.editingAllowed() && this.backspacePressed &&
        !this.backspaceRepeating && inside && pressedHere;
      this.stopBackspaceRepeat();
      if (pressedHere) {
        this.pressedFooterKey = -1;
      }
      if (commit) {
        this.onFooterAction(key);
      }
      // 触摸路径已自行判定提交；同一次触摸产生的原生 click 必须被忽略，避免重复动作。
      this.ignoreNextFooterClick = true;
      this.scheduleFooterSettle();
    }
  }

  /** 原生 click：无障碍/键盘激活走此路径；触摸后的短窗口 click 被忽略。 */
  private handleFooterClick(key: ImeVoiceFooterKey): void {
    if (!this.editingAllowed()) {
      return;
    }
    if (this.ignoreNextFooterClick) {
      this.ignoreNextFooterClick = false;
      this.footerFeedbackGiven = false;
      return;
    }
    if (!this.footerFeedbackGiven) {
      this.onFeedback();
    }
    this.footerFeedbackGiven = false;
    this.onFooterAction(key);
  }

  private onFooterAction(key: ImeVoiceFooterKey): void {
    if (!this.editingAllowed()) {
      return;
    }
    if (key === ImeVoiceFooterKey.AT) {
      this.onAt();
    } else if (key === ImeVoiceFooterKey.ENTER) {
      this.onEnter();
    } else {
      this.onBackspace();
    }
  }

  private scheduleBackspaceRepeat(delayMs: number): void {
    this.clearRepeatTimer();
    if (!this.viewAttached) {
      return;
    }
    this.repeatTimerId = setTimeout((): void => {
      this.repeatTimerId = -1;
      this.runBackspaceRepeat();
    }, delayMs);
  }

  private runBackspaceRepeat(): void {
    if (!this.backspacePressed || !this.viewAttached || !this.editingAllowed()) {
      return;
    }
    this.backspaceRepeating = true;
    this.onBackspace();
    this.onFeedback();
    // 动作可能同步触发宿主 applyInteractionPolicy（不同值）/禁用/隐藏：排期前重新校验。
    if (this.backspacePressed && this.viewAttached && this.editingAllowed()) {
      this.scheduleBackspaceRepeat(this.policy.repeatIntervalMs);
    }
  }

  private clearRepeatTimer(): void {
    if (this.repeatTimerId !== -1) {
      clearTimeout(this.repeatTimerId);
      this.repeatTimerId = -1;
    }
  }

  private stopBackspaceRepeat(): void {
    this.clearRepeatTimer();
    this.backspacePressed = false;
    this.backspaceRepeating = false;
  }

  private clearFooterSettleTimer(): void {
    if (this.footerSettleTimerId !== -1) {
      clearTimeout(this.footerSettleTimerId);
      this.footerSettleTimerId = -1;
    }
  }

  private scheduleFooterSettle(): void {
    this.clearFooterSettleTimer();
    this.footerSettleTimerId = setTimeout((): void => {
      this.footerSettleTimerId = -1;
      this.ignoreNextFooterClick = false;
      this.footerFeedbackGiven = false;
    }, IME_VOICE_FOOTER_SETTLE_MS);
  }

  /* ---------------------------------------------------------------- */
  /* 麦克风按钮手势（对齐 Android ImeVoiceButton touch 路径）          */
  /* ---------------------------------------------------------------- */

  private resetVoiceGesture(): void {
    this.voiceTracking = false;
    this.voicePointerId = -1;
    this.voiceDownX = 0;
    this.voiceDownY = 0;
  }

  private findVoiceTouch(event: TouchEvent): TouchObject | null {
    for (let i: number = 0; i < event.changedTouches.length; i++) {
      const touch: TouchObject = event.changedTouches[i];
      if (touch.id === this.voicePointerId) {
        return touch;
      }
    }
    for (let i: number = 0; i < event.touches.length; i++) {
      const touch: TouchObject = event.touches[i];
      if (touch.id === this.voicePointerId) {
        return touch;
      }
    }
    return null;
  }

  private onVoiceTouch(event: TouchEvent): void {
    if (!this.voiceEnabled) {
      this.resetVoiceGesture();
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.resetVoiceGesture();
      return;
    }
    if (event.type === TouchType.Down) {
      this.resetVoiceGesture();
      if (event.touches.length !== 1) {
        return;
      }
      const point: TouchObject = event.touches[0];
      this.voiceTracking = true;
      this.voicePointerId = point.id;
      this.voiceDownX = point.x;
      this.voiceDownY = point.y;
      return;
    }
    if (event.type === TouchType.Move) {
      if (this.voiceTracking && event.touches.length !== 1) {
        this.resetVoiceGesture();
      }
      return;
    }
    if (event.type === TouchType.Up) {
      if (!this.voiceTracking) {
        this.resetVoiceGesture();
        return;
      }
      const lifted: TouchObject | null = this.findVoiceTouch(event);
      if (lifted === null) {
        this.resetVoiceGesture();
        return;
      }
      const dx: number = lifted.x - this.voiceDownX;
      const dy: number = lifted.y - this.voiceDownY;
      const recording: boolean = this.recording;
      const cloud: boolean = this.cloudNoteActive;
      this.resetVoiceGesture();
      const gesture: ImeVoiceGesture | null = resolveImeVoiceGesture(
        dx,
        dy,
        IME_VOICE_GESTURE_THRESHOLD_VP,
        recording,
        cloud
      );
      if (gesture !== null) {
        this.onVoiceGesture(gesture);
      }
    }
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  headerSlot() {
    Column() {
      this.header()
    }
    .width('100%')
    .height(IME_VOICE_HEADER_HEIGHT_VP)
    .justifyContent(FlexAlign.Center)
    .id('ime-voice-header')
  }

  @Builder
  statusRow() {
    Text(this.statusText)
      .width('100%')
      .height(IME_VOICE_STATUS_HEIGHT_VP)
      .fontSize(this.statusFontSize())
      .fontColor(this.palette.secondaryText)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .id('ime-voice-status')
      .accessibilityText(this.statusAccessibilityText())
  }

  @Builder
  modeHintRow() {
    Row() {
      Text(this.modeHintText())
        .fontSize(this.modeHintFontSize())
        .fontColor(this.palette.secondaryText)
        .maxLines(1)
        .textAlign(TextAlign.Center)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .width('100%')
        .accessibilityText(this.modeHintText())
    }
    .width('100%')
    .height(IME_VOICE_MODE_HINT_HEIGHT_VP)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .id('ime-voice-mode-hint')
  }

  @Builder
  modeChip(
    label: string,
    accessibilityLabel: string,
    gesture: ImeVoiceGesture,
    enabled: boolean,
    chipId: string
  ) {
    Text(label)
      .fontSize(IME_VOICE_CHIP_FONT_VP)
      .fontColor(this.palette.text)
      .maxLines(1)
      .height(IME_VOICE_CHIP_HEIGHT_VP)
      .padding({
        left: IME_VOICE_CHIP_PADDING_H_VP,
        right: IME_VOICE_CHIP_PADDING_H_VP,
        top: 0,
        bottom: 0
      })
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .backgroundColor(this.palette.auxiliary)
      .borderRadius(IME_VOICE_CHIP_RADIUS_VP)
      .margin({ left: IME_VOICE_CHIP_MARGIN_H_VP, right: IME_VOICE_CHIP_MARGIN_H_VP })
      .enabled(enabled)
      .opacity(enabled ? 1 : this.disabledAlpha())
      .focusable(true)
      .id(chipId)
      .accessibilityText(accessibilityLabel)
      .onClick(() => {
        if (!enabled) {
          return;
        }
        this.onVoiceGesture(gesture);
      })
  }

  @Builder
  chipsRow() {
    Row() {
      this.modeChip('RAW', 'RAW', ImeVoiceGesture.RAW, this.modesEnabled(), 'ime-voice-chip-raw')
      this.modeChip(
        this.quickNoteLabel(),
        this.quickNoteLabel(),
        ImeVoiceGesture.QUICK_NOTE,
        this.modesEnabled(),
        'ime-voice-chip-quick'
      )
      this.modeChip(
        this.cloudNoteLabel(),
        this.cloudNoteLabel(),
        ImeVoiceGesture.CLOUD_NOTE,
        this.modesEnabled(),
        'ime-voice-chip-cloud'
      )
      if (!this.useControlsSlot) {
        this.modeChip(
          this.cancelLabel(),
          this.cancelAccessibilityLabel(),
          ImeVoiceGesture.CANCEL,
          this.cancelEnabled(),
          'ime-voice-cancel'
        )
      }
    }
    .width('100%')
    .height(IME_VOICE_CHIPS_HEIGHT_VP)
    .padding({
      left: IME_VOICE_CHIPS_PADDING_H_VP,
      right: IME_VOICE_CHIPS_PADDING_H_VP,
      top: IME_VOICE_CHIPS_PADDING_V_VP,
      bottom: IME_VOICE_CHIPS_PADDING_V_VP
    })
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .id('ime-voice-chips')
  }

  @Builder
  voiceButtonView() {
    Stack() {
      ImeMicButton({
        palette: this.palette,
        level: this.buttonLevel(),
        isRecording: this.recording,
        isProcessing: this.processing,
        rawModeActive: this.rawModeActive,
        quickNoteActive: this.quickNoteActive,
        cloudNoteActive: this.cloudNoteActive,
        reducedMotion: this.reducedMotion,
        buttonSize: this.voiceButtonSize,
        isEnabled: this.voiceEnabled
      })
    }
    .width(this.voiceButtonSize)
    .height(this.voiceButtonSize)
    .focusable(true)
    .id('ime-voice-button')
    .accessibilityGroup(true)
    .accessibilityText(this.voiceButtonAccessibility())
    .onTouch((event: TouchEvent) => {
      this.onVoiceTouch(event);
    })
  }

  @Builder
  warningView() {
    Text(this.warningLabel())
      .fontSize(IME_VOICE_WARNING_FONT_VP)
      .fontColor(this.palette.error)
      .maxLines(1)
      .textAlign(TextAlign.Center)
      .padding({
        left: IME_VOICE_WARNING_PADDING_H_VP,
        right: IME_VOICE_WARNING_PADDING_H_VP,
        top: IME_VOICE_WARNING_PADDING_V_VP,
        bottom: IME_VOICE_WARNING_PADDING_V_VP
      })
      .align(Alignment.Top)
      .focusable(true)
      .id('ime-voice-warning')
      .accessibilityText(this.warningLabel())
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const height: number = parseVpLength(newValue.height);
        if (height > 0 && Math.abs(height - this.warningHeight) > 0.01) {
          this.warningHeight = height;
          this.recomputeVoiceButtonSize();
        }
      })
      .onClick(() => {
        this.onRestart();
      })
  }

  @Builder
  actionButton(label: string, isUndo: boolean, buttonId: string) {
    Text(label)
      .fontSize(IME_VOICE_ACTION_FONT_VP)
      .fontColor(this.palette.accent)
      .maxLines(1)
      .textAlign(TextAlign.Center)
      .padding({
        left: IME_VOICE_ACTION_PADDING_H_VP,
        right: IME_VOICE_ACTION_PADDING_H_VP,
        top: IME_VOICE_ACTION_PADDING_V_VP,
        bottom: IME_VOICE_ACTION_PADDING_V_VP
      })
      .align(Alignment.Center)
      .enabled(this.editingAllowed())
      .opacity(this.editingAllowed() ? 1 : this.disabledAlpha())
      .focusable(true)
      .id(buttonId)
      .accessibilityText(label)
      .onClick(() => {
        if (!this.editingAllowed()) {
          return;
        }
        if (isUndo) {
          this.onUndo();
        } else {
          this.onEdit();
        }
      })
  }

  @Builder
  resultRow() {
    Row() {
      this.actionButton(this.undoLabel(), true, 'ime-voice-undo')
      this.actionButton(this.editLabel(), false, 'ime-voice-edit')
    }
    .padding({
      left: IME_VOICE_RESULT_PADDING_H_VP,
      right: IME_VOICE_RESULT_PADDING_H_VP,
      top: IME_VOICE_RESULT_PADDING_V_VP,
      bottom: IME_VOICE_RESULT_PADDING_V_VP
    })
    .backgroundColor(this.palette.auxiliary)
    .borderRadius(IME_VOICE_RESULT_RADIUS_VP)
    .alignItems(VerticalAlign.Center)
    .align(Alignment.Bottom)
    .id('ime-voice-result')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const height: number = parseVpLength(newValue.height);
      if (height > 0 && Math.abs(height - this.resultHeight) > 0.01) {
        this.resultHeight = height;
        this.recomputeVoiceButtonSize();
      }
    })
  }

  @Builder
  bodyStack() {
    Stack({ alignContent: Alignment.Center }) {
      if (this.useControlsSlot) {
        Column() {
          this.controls()
        }
        .width('100%')
        .height('100%')
        .padding({
          top: this.controlsTopInset(),
          bottom: this.controlsBottomInset()
        })
        .id('ime-voice-controls-slot')
      } else {
        this.voiceButtonView()
      }

      if (this.warningVisible) {
        this.warningView()
      }

      if (this.resultVisible) {
        this.resultRow()
      }
    }
    .width('100%')
    .layoutWeight(1)
    .id('ime-voice-body')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const height: number = parseVpLength(newValue.height);
      if (height > 0 && Math.abs(height - this.bodyHeight) > 0.01) {
        this.bodyHeight = height;
        this.recomputeVoiceButtonSize();
      }
    })
  }

  @Builder
  footerKeyView(key: ImeVoiceFooterKey, label: string, weight: number) {
    Text(label)
      .fontSize(IME_VOICE_FOOTER_KEY_FONT_VP)
      .fontColor(this.palette.text)
      .maxLines(1)
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .height(IME_VOICE_FOOTER_KEY_HEIGHT_VP)
      .layoutWeight(weight)
      .margin({
        left: IME_VOICE_FOOTER_KEY_MARGIN_H_VP,
        right: IME_VOICE_FOOTER_KEY_MARGIN_H_VP
      })
      .backgroundColor(this.footerKeyFill(key))
      .borderRadius(IME_VOICE_FOOTER_KEY_RADIUS_VP)
      .enabled(this.editingAllowed())
      .opacity(this.editingAllowed() ? 1 : this.disabledAlpha())
      .focusable(true)
      .id(this.footerKeyId(key))
      .accessibilityText(label)
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const width: number = parseVpLength(newValue.width);
        const height: number = parseVpLength(newValue.height);
        if (width > 0) {
          this.footerKeyWidths[key] = width;
        }
        if (height > 0) {
          this.footerKeyHeights[key] = height;
        }
      })
      .onTouch((event: TouchEvent) => {
        this.handleFooterTouch(key, event);
      })
      .onClick(() => {
        this.handleFooterClick(key);
      })
  }

  @Builder
  footerRow() {
    Row() {
      this.footerKeyView(ImeVoiceFooterKey.AT, '@', IME_VOICE_FOOTER_AT_WEIGHT)
      this.footerKeyView(ImeVoiceFooterKey.ENTER, this.enterLabel(), IME_VOICE_FOOTER_ENTER_WEIGHT)
      this.footerKeyView(ImeVoiceFooterKey.BACKSPACE, '⌫', IME_VOICE_FOOTER_BACKSPACE_WEIGHT)
    }
    .width('100%')
    .height(IME_VOICE_FOOTER_HEIGHT_VP)
    .padding({
      left: IME_VOICE_FOOTER_PADDING_H_VP,
      right: IME_VOICE_FOOTER_PADDING_H_VP,
      top: IME_VOICE_FOOTER_PADDING_V_VP,
      bottom: IME_VOICE_FOOTER_PADDING_V_VP
    })
    .alignItems(VerticalAlign.Center)
    .id('ime-voice-footer')
  }

  build() {
    Column() {
      this.headerSlot()
      if (this.statusVisible) {
        this.statusRow()
      }
      if (!this.isCompact()) {
        this.modeHintRow()
      }
      this.chipsRow()
      this.bodyStack()
      this.footerRow()
    }
    .width('100%')
    .height(this.pageHeightVp > 0 ? this.pageHeightVp : '100%')
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-voice-page')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const height: number = parseVpLength(newValue.height);
      if (height > 0 && Math.abs(height - this.pageHeight) > 0.01) {
        this.pageHeight = height;
      }
    })
  }
}

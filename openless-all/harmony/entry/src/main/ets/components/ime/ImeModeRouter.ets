/**
 * ImeModeRouter —— T11 模式路由壳（HarmonyOS ArkUI，全新重写）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - OpenLessImeService.kt：
 *   · L89 `InputMode = VOICE/STROKE/CLIPBOARD/ENGLISH`（落盘值小写）；
 *   · L1578-1637 `onCreateInputView()` / `rebuildSurfaceContent()`：稳定输入根下
 *     只按 `inputMode` 换展示内容——ENGLISH→键盘、STROKE→笔画、CLIPBOARD→剪贴板、
 *     VOICE→键盘+语音；`presentationBeforeConfiguration` 在重建前抓取、重建后回灌；
 *   · L1605-1630 `panelVoiceHost`（非打字页包装）/ speech 草稿容器（保持指针流）；
 *   · L868 / L1636 / L1781-1790 `appliedKeyboardFootprintKey`：footprint 未变走原地
 *     刷新（本壳因内容槽常驻挂载天然不重建，无需重建判断）；
 *   · L1010-1015 `restoreInputMode()`：**每次新显示都回到主键盘 ENGLISH**，
 *     剪贴板/笔画等临时面板仅会话内有效，存储的 input_mode 只作旧版本兼容；
 *   · L1004-1008 `saveInputMode()`：写 `openless_ime_ui` 的 `input_mode`；
 *   · L1755-1790 `routeToolbarAction()`：符号/键盘选择/其他工具先切回 ENGLISH
 *     再打开子面板；`clipboard` 直接切 CLIPBOARD；语音走独立入口；
 *   · L1812-1815 `refreshInputView(slideDirection)` + `ImePanelMotion.slide()`：
 *     切换后新内容从 `±宽度` 平移到 0，时长 180ms（reduced motion → 0）；
 *     运动前先向旧内容下发 ACTION_CANCEL；
 *   · L1823-1835 `buildModeToggle()`：按 InputMode 枚举序数差决定滑动方向；
 *   · L1837-1876 `selectInputMode()/applyInputMode()`：先 cancelInteractions，
 *     语音选中落盘仍为 ENGLISH，重置英文层/拼音草稿/笔画/剪贴板选择/Shift 等；
 *   · L1880-1884 `swipeInputMode()`：头部横滑顺序 `[STROKE, CLIPBOARD, ENGLISH]`，
 *     两端钳制不回绕；
 *   · L1537-1567 `onConfigurationChanged()`：配置变更前保存 Presentation、重建后恢复。
 * - ImePanelMotion.kt：`ImePanelMotion.slide(offset)` 只对内容层做水平滑入/滑出
 *   （头部固定不随动），`ImeMotionGate` 记录运动中的子树直到动画结束；
 *   `ImeSemanticTokens.Motion.resolve(reduced)` 给 180ms / reduced→0。
 * - ImePanelVoiceHost.kt：非网格页（语音/剪贴板等）保持原始指针流，松手按终点判定；
 *   本组件只维护“内容槽常驻 + 路由状态”，指针语义由各面板与 T04/T22/T26 负责。
 *
 * 面板路由（8 个常驻内容槽，均通过 @BuilderParam 由宿主注入，避免硬依赖其他面板文件）：
 * - 主模式面板（对应 InputMode）：Typing（ENGLISH）、Stroke（STROKE）、
 *   Clipboard（CLIPBOARD）、Voice（选中 VOICE，但持久化模式仍为 ENGLISH）；
 * - 瞬态子面板（属于打字键盘工具/本地层，对应 routeToolbarAction/openTool）：
 *   Symbols（符号页）、Emoji（表情/颜文字）、Handwriting（手写画布）、
 *   Resize（键盘大小与位置编辑）。
 *
 * 无闪烁契约：
 * - 根为 `Stack`，8 个内容槽**始终挂载**，切换只改 `.visibility` / `.zIndex` /
 *   `.hitTestBehavior` / `.translate`，不增删节点、不重建子树，子面板内部状态
 *   （候选/滚动/工具页/草稿）跨切换保留；
 * - 根底色使用 `palette.surface`，切换帧不会露出空白/白色闪屏；
 * - 滑动动画仅作用于新激活槽（与 ImePanelMotion 只动内容层一致），
 *   起始偏移 ±实测宽、180ms EaseOut（或 reduced motion/阻断 → 0）、
 *   动画前先经 `onCancelInteractions(Switch)` 取消旧交互；
 * - `ImePanelMotionGate` 标记运动中面板直到动画结束（等价 ImeMotionGate），
 *   阻断态（motionBlocked）或宽度变化立即取消运动并复位 translate。
 *
 * 存储契约：
 * - 偏好库 `openless_ime_ui`，键 `input_mode`（值与安卓 `mode.name.lowercase()` 一致，
 *   VOICE 落盘为 ENGLISH）；写失败不影响路由；
 * - `restoreInputMode` 语义：新显示由宿主调 `resetForFreshShow()` 回到 Typing/ENGLISH，
 *   不写偏好。
 *
 * 依赖：T01（ImeThemeTokens：ImePalette / ImeMotion / resolveImePalette）。
 * ArkTS 严格类型：全部显式类型；无 any/unknown；颜色为 0xAARRGGBB 无符号数值；
 * 几何单位 vp（安卓 dp 1:1）；无引擎对象持有（与宿主/面板通过回调交互）。
 */

import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';
import { ImeMotion, ImePalette, resolveImePalette } from './ImeThemeTokens';

/* ------------------------------------------------------------------ */
/* 常量与偏好键（与安卓 openless_ime_ui 完全一致）                      */
/* ------------------------------------------------------------------ */

/** 偏好库名（安卓 getSharedPreferences("openless_ime_ui")）。 */
export const IME_MODE_ROUTER_PREFERENCES_NAME: string = 'openless_ime_ui';
/** 输入模式偏好键（安卓 saveInputMode/restoreInputMode 读写同一键）。 */
export const IME_INPUT_MODE_PREF_KEY: string = 'input_mode';
/** 滑入动画起始偏移落到下一帧再启动（1 帧 ≈ 16ms；仅驱动动画，不持有提交权）。 */
export const IME_MODE_SLIDE_FRAME_DELAY_MS: number = 16;

/* ------------------------------------------------------------------ */
/* 纯模型：输入模式 / 面板种类 / 路由 / 动效门禁 / Presentation          */
/* ------------------------------------------------------------------ */

/** 安卓 `OpenLessImeService.InputMode`（L89）；值即落盘小写名。 */
export enum ImeInputMode {
  English = 'english',
  Stroke = 'stroke',
  Clipboard = 'clipboard',
  Voice = 'voice'
}

/**
 * 路由目标面板（8 槽，全部常驻挂载）。
 * Typing/Stroke/Clipboard/Voice 对应 InputMode 路由结果；
 * Symbols/Emoji/Handwriting/Resize 为打字键盘上的瞬态子面板（T23/T29/T28/T12）。
 */
export enum ImePanelKind {
  Typing = 'typing',
  Symbols = 'symbols',
  Emoji = 'emoji',
  Handwriting = 'handwriting',
  Stroke = 'stroke',
  Clipboard = 'clipboard',
  Voice = 'voice',
  Resize = 'resize'
}

/** 常驻槽固定顺序（与 build() 中 Stack 叠放顺序一致，不随切换变化）。 */
export const IME_ALL_PANEL_KINDS: ImePanelKind[] = [
  ImePanelKind.Typing,
  ImePanelKind.Symbols,
  ImePanelKind.Emoji,
  ImePanelKind.Handwriting,
  ImePanelKind.Stroke,
  ImePanelKind.Clipboard,
  ImePanelKind.Voice,
  ImePanelKind.Resize
];

/** 头部横滑模式步进顺序（安卓 swipeInputMode L1881）。 */
export const IME_MODE_SWIPE_ORDER: ImeInputMode[] = [
  ImeInputMode.Stroke,
  ImeInputMode.Clipboard,
  ImeInputMode.English
];

/** 取消交互原因（宿主据此通知各面板 cancelInteractions）。 */
export enum ImeModeCancelReason {
  Explicit = 'explicit',
  Switch = 'switch',
  Motion = 'motion',
  Geometry = 'geometry',
  Configuration = 'configuration',
  Detach = 'detach',
  FreshShow = 'fresh-show'
}

/** 输入模式路由结果：持久化模式 + 实际展示面板。 */
export interface ImeModeRoute {
  /** 落盘 `input_mode` 的值（VOICE → english，对齐 applyInputMode）。 */
  readonly mode: ImeInputMode;
  /** 展示的面板槽。 */
  readonly panel: ImePanelKind;
}

/** 安卓 InputMode 枚举声明序（VOICE=0, STROKE=1, CLIPBOARD=2, ENGLISH=3）。 */
export function imeInputModeOrdinal(mode: ImeInputMode): number {
  switch (mode) {
    case ImeInputMode.Voice:
      return 0;
    case ImeInputMode.Stroke:
      return 1;
    case ImeInputMode.Clipboard:
      return 2;
    case ImeInputMode.English:
      return 3;
    default:
      return 3;
  }
}

/** 落盘字符串（对齐 saveInputMode 的 `mode.name.lowercase()`）。 */
export function imeInputModePreferenceValue(mode: ImeInputMode): string {
  switch (mode) {
    case ImeInputMode.Stroke:
      return 'stroke';
    case ImeInputMode.Clipboard:
      return 'clipboard';
    case ImeInputMode.Voice:
      return 'voice';
    default:
      return 'english';
  }
}

/**
 * 解析存储的 `input_mode`（兼容大小写与历史值）；
 * 缺失/未知值回退 ENGLISH（对齐 restoreInputMode 的新显示默认主键盘）。
 */
export function parseImeInputMode(raw: string | undefined): ImeInputMode {
  if (raw === undefined || raw.length === 0) {
    return ImeInputMode.English;
  }
  const normalized: string = raw.toLowerCase();
  if (normalized === 'stroke') {
    return ImeInputMode.Stroke;
  }
  if (normalized === 'clipboard') {
    return ImeInputMode.Clipboard;
  }
  if (normalized === 'voice') {
    return ImeInputMode.Voice;
  }
  if (normalized === 'english') {
    return ImeInputMode.English;
  }
  return ImeInputMode.English;
}

/**
 * 头部横滑步进（对齐 Android swipeInputMode）：
 * 顺序 [STROKE, CLIPBOARD, ENGLISH]，`|direction|` 归一为 ±1，两端钳制不回绕；
 * 当前模式不在顺序内（如 VOICE）时按 indexOf(-1).coerceAtLeast(0)=0 兜底，
 * 与安卓 `modes[(indexOf(inputMode).coerceAtLeast(0) + direction).coerceIn(0, 2)]` 完全一致。
 */
export function resolveImeModeStep(current: ImeInputMode, direction: number): ImeInputMode {
  const step: number = direction > 0 ? 1 : direction < 0 ? -1 : 0;
  const found: number = IME_MODE_SWIPE_ORDER.indexOf(current);
  const base: number = found >= 0 ? found : 0;
  const lastIndex: number = IME_MODE_SWIPE_ORDER.length - 1;
  const nextIndex: number = Math.max(0, Math.min(lastIndex, base + step));
  return IME_MODE_SWIPE_ORDER[nextIndex];
}

/**
 * 模式切换滑动方向（对齐 buildModeToggle L1823-1835）：
 * 按 Android InputMode 枚举序数比较，选中序数更大 → +1（从右滑入），
 * 更小 → -1（从左滑入），相同 → 0（无方向）。
 */
export function resolveImeModeToggleDirection(current: ImeInputMode, selected: ImeInputMode): number {
  const currentOrdinal: number = imeInputModeOrdinal(current);
  const selectedOrdinal: number = imeInputModeOrdinal(selected);
  if (selectedOrdinal > currentOrdinal) {
    return 1;
  }
  if (selectedOrdinal < currentOrdinal) {
    return -1;
  }
  return 0;
}

/** 瞬态子面板：属于打字键盘工具层，展开时持久化模式必须为 ENGLISH。 */
export function isTransientPanel(kind: ImePanelKind): boolean {
  return kind === ImePanelKind.Symbols ||
    kind === ImePanelKind.Emoji ||
    kind === ImePanelKind.Handwriting ||
    kind === ImePanelKind.Resize;
}

/** InputMode → 展示面板（VOICE 展示语音页；其余一一对应）。 */
export function resolvePanelForInputMode(mode: ImeInputMode): ImePanelKind {
  switch (mode) {
    case ImeInputMode.Stroke:
      return ImePanelKind.Stroke;
    case ImeInputMode.Clipboard:
      return ImePanelKind.Clipboard;
    case ImeInputMode.Voice:
      return ImePanelKind.Voice;
    default:
      return ImePanelKind.Typing;
  }
}

/**
 * 面板 → 持久化 input_mode：
 * - Stroke / Clipboard 各自落盘；
 * - Typing / Voice / 瞬态子面板全部落盘 english
 *   （对齐 routeToolbarAction 先切 ENGLISH，以及 applyInputMode 对 VOICE 的映射）。
 */
export function persistedInputModeForPanel(kind: ImePanelKind): ImeInputMode {
  if (kind === ImePanelKind.Stroke) {
    return ImeInputMode.Stroke;
  }
  if (kind === ImePanelKind.Clipboard) {
    return ImeInputMode.Clipboard;
  }
  return ImeInputMode.English;
}

/** 由面板种类解析路由（持久化模式 + 面板）。 */
export function resolvePanelRoute(kind: ImePanelKind): ImeModeRoute {
  const route: ImeModeRoute = {
    mode: persistedInputModeForPanel(kind),
    panel: kind
  };
  return route;
}

/**
 * 滑入起始偏移（vp）：对齐 ImePanelMotion.slide(width * direction)。
 * - reduced motion / 未测得宽度 / direction==0 → 0（不产生动画）；
 * - 方向归一为 ±1；宽度使用本路由壳实测宽（安卓用屏幕宽）。
 */
export function imeModeSlideOffsetVp(direction: number, widthVp: number, reducedMotion: boolean): number {
  const finiteWidth: number = Number.isFinite(widthVp) && widthVp > 0 ? widthVp : 0;
  if (reducedMotion || finiteWidth <= 0) {
    return 0;
  }
  const step: number = direction > 0 ? 1 : direction < 0 ? -1 : 0;
  if (step === 0) {
    return 0;
  }
  return step * finiteWidth;
}

/**
 * 动效门禁（纯模型，镜像 ImePanelMotion.kt 的 ImeMotionGate）：
 * 记录正在滑入的面板直到动画结束；期间 `blocked(kind)` 为 true，
 * 新触摸流在 UP 之前应被消费（由宿主/手势层查询）。
 */
export class ImePanelMotionGate {
  private readonly moving: Map<ImePanelKind, number> = new Map<ImePanelKind, number>();
  private sequence: number = 0;

  /** 开始一次运动，返回本次票据（结束/取消须携带同一票据）。 */
  begin(kind: ImePanelKind): number {
    this.sequence++;
    this.moving.set(kind, this.sequence);
    return this.sequence;
  }

  /** 结束运动；票据不匹配（已被新动画顶替）时忽略。 */
  end(kind: ImePanelKind, ticket: number): void {
    if (this.moving.get(kind) === ticket) {
      this.moving.delete(kind);
    }
  }

  /** 该面板是否正在运动中（对齐 ImeMotionGate.blocked）。 */
  blocked(kind: ImePanelKind): boolean {
    return this.moving.has(kind);
  }

  /** 是否仍有任意面板在运动中。 */
  blockedAny(): boolean {
    return this.moving.size > 0;
  }

  /** 清空全部门禁（取消/拆卸/恢复配置时调用）。 */
  clear(): void {
    this.moving.clear();
  }
}

/**
 * 路由展示态（对应 Android `presentationBeforeConfiguration`）：
 * - mode/panel：本壳当前路由状态；
 * - typing：T21 打字面板 Presentation（tools/feature/ai/ink/position/scroll/editor/computer）
 *   的不透明令牌，由宿主经 `onCapturePresentation` / `onRestorePresentation` 进出，
 *   避免本壳硬依赖 T21。
 */
export class ImeModePresentation {
  readonly mode: ImeInputMode;
  readonly panel: ImePanelKind;
  readonly typing: string | null;

  constructor(
    mode: ImeInputMode = ImeInputMode.English,
    panel: ImePanelKind = ImePanelKind.Typing,
    typing: string | null = null
  ) {
    this.mode = mode;
    this.panel = panel;
    this.typing = typing;
  }

  /** 结构化相等（配置变更/重建去重用）。 */
  equals(other: ImeModePresentation | null): boolean {
    if (other === null) {
      return false;
    }
    return this.mode === other.mode &&
      this.panel === other.panel &&
      this.typing === other.typing;
  }
}

/* ------------------------------------------------------------------ */
/* 偏好读写（openless_ime_ui.input_mode，兼容安卓升级不丢配置）         */
/* ------------------------------------------------------------------ */

/** 打开 openless_ime_ui 偏好库。 */
export async function openImeModeRouterPreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_MODE_ROUTER_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

/** 读取已存储的 input_mode（缺失/非法回退 ENGLISH）。 */
export async function readImeInputModePreference(store: preferences.Preferences): Promise<ImeInputMode> {
  const raw: preferences.ValueType = await store.get(IME_INPUT_MODE_PREF_KEY, ImeInputMode.English);
  const text: string = typeof raw === 'string' ? raw : ImeInputMode.English;
  return parseImeInputMode(text);
}

/** 写入 input_mode 并 flush（对应 Android saveInputMode().apply()）。 */
export async function saveImeInputModePreference(store: preferences.Preferences, mode: ImeInputMode): Promise<void> {
  await store.put(IME_INPUT_MODE_PREF_KEY, imeInputModePreferenceValue(mode));
  await store.flush();
}

/* ------------------------------------------------------------------ */
/* 组件：T11 模式路由壳                                                */
/* ------------------------------------------------------------------ */

/** 未注入内容时的空槽（保持稳定空树，不产生额外节点行为）。 */
@Builder
function emptyModeRouterSlot() {}

@Component
export struct ImeModeRouter {
  /** 语义调色板（T01）；切换主题只换色不重建根（AC-08）。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 减少动效（T01 ImeMotion.resolve(reduced) → 0ms）；平台动效关闭时为 true。 */
  @Prop reduceMotion: boolean = false;
  /** 动效门禁阻断（宿主手势/窗口门禁）；变 true 时立即取消运动并复位位移。 */
  @Prop @Watch('handleMotionBlockedChange') motionBlocked: boolean = false;

  /** 路由完成后的通知（面板/持久化模式）；宿主据此同步头部/状态栏。 */
  onPanelChange: (panel: ImePanelKind, mode: ImeInputMode) => void =
    (_panel: ImePanelKind, _mode: ImeInputMode): void => {};
  /**
   * 取消交互（对齐 Android cancelInteractions）：
   * 切换、阻断、几何变化、配置恢复、拆卸、新显示时触发；宿主在此取消
   * 头部/键盘/笔画/剪贴板/语音/候选条等当前瞬态手势与定时器。
   */
  onCancelInteractions: (reason: ImeModeCancelReason) => void =
    (_reason: ImeModeCancelReason): void => {};
  /** 抓取 T21 Presentation 不透明令牌（配置变更前保存展示态）。 */
  onCapturePresentation: () => string | null = (): string | null => null;
  /** 回灌 T21 Presentation 不透明令牌（配置变更后恢复展示态）。 */
  onRestorePresentation: (typing: string | null) => void =
    (_typing: string | null): void => {};

  /** 打字主键盘槽（T21：头部/候选/preedit/网格/子面板）。 */
  @BuilderParam typingSlot: () => void = emptyModeRouterSlot;
  /** 符号页槽（T23：符号三层与分类）。 */
  @BuilderParam symbolsSlot: () => void = emptyModeRouterSlot;
  /** 表情/颜文字槽（T23 ImeKaomojiPanel）。 */
  @BuilderParam emojiSlot: () => void = emptyModeRouterSlot;
  /** 手写画布槽（T29 ImeInkCanvas / ImeHandwritingView）。 */
  @BuilderParam handwritingSlot: () => void = emptyModeRouterSlot;
  /** 笔画面板槽（T28 ImeStrokePanel）。 */
  @BuilderParam strokeSlot: () => void = emptyModeRouterSlot;
  /** 剪贴板/常用语面板槽（T30 ImeClipboardPanel）。 */
  @BuilderParam clipboardSlot: () => void = emptyModeRouterSlot;
  /** 语音页槽（T25 ImeVoicePage / T27 流式草稿）。 */
  @BuilderParam voiceSlot: () => void = emptyModeRouterSlot;
  /** 调整大小/停靠位置编辑槽（T12/T31 resize、ImeDockedPositionEditor）。 */
  @BuilderParam resizeSlot: () => void = emptyModeRouterSlot;

  /** 当前展示面板（初始主键盘，绝不恢复上次临时面板）。 */
  @State private activePanel: ImePanelKind = ImePanelKind.Typing;
  /** 当前持久化输入模式（VOICE 展示时仍为 English，对齐 applyInputMode）。 */
  @State private activeMode: ImeInputMode = ImeInputMode.English;
  /** 当前激活面板的滑入位移（vp）；仅作用于 active 槽的 translate。 */
  @State private slideX: number = 0;

  /** 本壳实测宽度（vp），作为滑入起始偏移基准。 */
  private panelWidth: number = 0;
  /** 下一帧启动滑入动画的定时器 id（-1 表示无）。 */
  private slideTimer: number = -1;
  /** 正在运动的面板（无运动时为 null）。 */
  private slideKind: ImePanelKind | null = null;
  /** 正在运动的面板票据（与 motionGate 对应）。 */
  private slideTicket: number = 0;
  /** 动效门禁（运动中的面板直到动画结束）。 */
  private readonly motionGate: ImePanelMotionGate = new ImePanelMotionGate();
  /** 是否仍挂载（离屏后丢弃迟到的异步写入/动画）。 */
  private alive: boolean = false;
  /** 偏好写入代次：仅最新一次写入生效，避免旧模式覆盖新模式。 */
  private persistEpoch: number = 0;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.alive = true;
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.persistEpoch++;
    this.clearSlideMotion();
    this.motionGate.clear();
    this.slideX = 0;
    this.onCancelInteractions(ImeModeCancelReason.Detach);
  }

  /* ---------------------------------------------------------------- */
  /* 对外路由 API（宿主/头部/模式栏调用）                               */
  /* ---------------------------------------------------------------- */

  /** 当前面板。 */
  currentPanel(): ImePanelKind {
    return this.activePanel;
  }

  /** 当前持久化输入模式。 */
  currentMode(): ImeInputMode {
    return this.activeMode;
  }

  /** 是否处于面板滑入运动中（等价 ImeMotionGate.blockedAny）。 */
  isMotionBlocked(): boolean {
    return this.motionGate.blockedAny() || this.slideTimer >= 0;
  }

  /**
   * 选择输入模式（对齐 Android selectInputMode/applyInputMode）：
   * - 持久化 input_mode（VOICE 落盘 english）；
   * - 先取消旧交互再切面板，避免切换瞬间旧按键/手势误提交；
   * - slideDirection 非 0 时新面板自对应侧滑入（+1 从右、-1 从左）；
   * - 目标面板与已持久化模式均未变化时不重建、不闪烁、不取消。
   */
  selectInputMode(selected: ImeInputMode, slideDirection: number | null = null): void {
    const panel: ImePanelKind = resolvePanelForInputMode(selected);
    const route: ImeModeRoute = resolvePanelRoute(panel);
    this.applyRoute(route, slideDirection, true);
  }

  /**
   * 选择面板（8 槽通用入口，对齐 routeToolbarAction/openTool 组合路由）：
   * - Typing/Stroke/Clipboard/Voice 走输入模式路由（持久化对齐 selectInputMode）；
   * - Symbols/Emoji/Handwriting/Resize 是打字键盘瞬态子面板：
   *   若当前持久化模式非 english，先归位 english 并持久化（对齐
   *   `if (inputMode != ENGLISH) selectInputMode(ENGLISH)` 后再开工具）。
   */
  selectPanel(kind: ImePanelKind, slideDirection: number | null = null): void {
    const route: ImeModeRoute = resolvePanelRoute(kind);
    const persist: boolean = isTransientPanel(kind) ? route.mode !== this.activeMode : true;
    this.applyRoute(route, slideDirection, persist);
  }

  /**
   * 关闭瞬态子面板/语音页回到主键盘（不写偏好）：
   * 已在主键盘/笔画/剪贴板时不做任何事。
   */
  closeTransient(slideDirection: number | null = null): void {
    if (this.activePanel === ImePanelKind.Typing ||
      this.activePanel === ImePanelKind.Stroke ||
      this.activePanel === ImePanelKind.Clipboard) {
      return;
    }
    this.applyRoute(resolvePanelRoute(ImePanelKind.Typing), slideDirection, false);
  }

  /**
   * 头部横滑步进（对齐 Android swipeInputMode L1880-1884）：
   * 顺序 [STROKE, CLIPBOARD, ENGLISH]，两端钳制不回绕；
   * +1 = 向左滑（前进到下一模式），-1 = 向右滑（回退）；
   * 模式不变时（如 ENGLISH 继续 +1）不做任何切换，瞬态面板保持不动。
   */
  modeStep(direction: number): void {
    const next: ImeInputMode = resolveImeModeStep(this.activeMode, direction);
    if (next !== this.activeMode) {
      this.selectInputMode(next, direction);
    }
  }

  /**
   * 新一次显示（宿主 keyboardShow / onStopInput 后重新显示时调用）：
   * 对齐 Android restoreInputMode L1010-1015 —— 始终回到主键盘 ENGLISH，
   * 剪贴板/笔画/语音/子面板仅会话内有效；不写 input_mode。
   */
  resetForFreshShow(): void {
    const changed: boolean = this.activePanel !== ImePanelKind.Typing ||
      this.activeMode !== ImeInputMode.English;
    this.cancelInteractions(ImeModeCancelReason.FreshShow);
    this.activeMode = ImeInputMode.English;
    this.activePanel = ImePanelKind.Typing;
    if (changed) {
      this.onPanelChange(ImePanelKind.Typing, ImeInputMode.English);
    }
  }

  /**
   * 抓取展示态（配置变更/重建前调用，对应 Android presentationBeforeConfiguration）：
   * 路由状态 + 宿主回调抓取 T21 Presentation 令牌（tools/feature/ai/ink/position/
   * scroll/editor/computer，本壳不解析内容）。
   */
  presentation(): ImeModePresentation {
    const typing: string | null = this.onCapturePresentation();
    return new ImeModePresentation(this.activeMode, this.activePanel, typing);
  }

  /**
   * 恢复展示态（配置变更/重建后调用，对齐 restorePresentation）：
   * 无滑动动画、不写偏好；先取消旧交互，再回灌 T21 Presentation 令牌。
   */
  restorePresentation(state: ImeModePresentation | null): void {
    if (state === null) {
      return;
    }
    this.cancelInteractions(ImeModeCancelReason.Configuration);
    this.activeMode = state.mode;
    this.activePanel = state.panel;
    this.onRestorePresentation(state.typing);
    this.onPanelChange(state.panel, state.mode);
  }

  /**
   * 取消全部瞬态交互（对齐 Android cancelInteractions）：
   * 清理滑入定时器、动效门禁、位移复位，并通知宿主取消各面板手势/连发/长按。
   */
  cancelInteractions(reason: ImeModeCancelReason = ImeModeCancelReason.Explicit): void {
    this.clearSlideMotion();
    this.motionGate.clear();
    this.slideX = 0;
    this.onCancelInteractions(reason);
  }

  /* ---------------------------------------------------------------- */
  /* 内部路由与动效                                                    */
  /* ---------------------------------------------------------------- */

  /** 原子应用路由：持久化 → 变更检测 → 取消旧交互 → 切槽 → 滑入 → 通知。 */
  private applyRoute(route: ImeModeRoute, slideDirection: number | null, persist: boolean): void {
    if (persist) {
      this.persistInputMode(route.mode);
    }
    if (route.panel === this.activePanel && route.mode === this.activeMode) {
      // 目标未变化：不重建、不取消、不闪烁（对齐 ImeModeBar 重复点击去重语义）。
      return;
    }
    // 先在旧面板仍持有交互时下发取消，再移动几何（对齐 ImePanelMotion.slide 头两步）。
    this.cancelInteractions(ImeModeCancelReason.Switch);
    this.activeMode = route.mode;
    const direction: number = slideDirection === null ? 0 : slideDirection;
    const offset: number = this.motionBlocked
      ? 0
      : imeModeSlideOffsetVp(direction, this.panelWidth, this.reduceMotion);
    this.activePanel = route.panel;
    if (offset === 0) {
      this.clearSlideMotion();
      this.slideX = 0;
    } else {
      this.beginSlide(route.panel, offset);
    }
    this.onPanelChange(route.panel, route.mode);
  }

  /**
   * 启动滑入：新激活槽先以 offset 渲染一帧，下一帧经 animateTo 回到 0
   * （对齐 ImePanelMotion.slide：translationX = offset → 0，180ms，decelerate）。
   */
  private beginSlide(kind: ImePanelKind, offset: number): void {
    this.clearSlideMotion();
    this.slideX = offset;
    const ticket: number = this.motionGate.begin(kind);
    this.slideKind = kind;
    this.slideTicket = ticket;
    this.slideTimer = setTimeout((): void => {
      this.slideTimer = -1;
      if (!this.alive || this.slideKind !== kind || this.slideTicket !== ticket) {
        return;
      }
      const motion: ImeMotion = ImeMotion.resolve(this.reduceMotion);
      const duration: number = this.motionBlocked ? 0 : motion.durationMs;
      if (duration <= 0) {
        this.slideX = 0;
        this.endSlideMotion(kind, ticket);
        return;
      }
      this.getUIContext().animateTo({
        duration: duration,
        curve: Curve.EaseOut,
        onFinish: (): void => {
          this.endSlideMotion(kind, ticket);
        }
      }, (): void => {
        this.slideX = 0;
      });
    }, IME_MODE_SLIDE_FRAME_DELAY_MS);
  }

  /** 结束一次滑入（票据匹配才释放门禁）。 */
  private endSlideMotion(kind: ImePanelKind, ticket: number): void {
    if (this.slideKind !== kind || this.slideTicket !== ticket) {
      return;
    }
    this.motionGate.end(kind, ticket);
    this.slideKind = null;
    this.slideTicket = 0;
  }

  /** 清理滑入定时器/票据并释放门禁（不改 slideX，由调用方决定复位）。 */
  private clearSlideMotion(): void {
    if (this.slideTimer >= 0) {
      clearTimeout(this.slideTimer);
      this.slideTimer = -1;
    }
    if (this.slideKind !== null && this.slideTicket > 0) {
      this.motionGate.end(this.slideKind, this.slideTicket);
    }
    this.slideKind = null;
    this.slideTicket = 0;
  }

  /** 动效门禁阻断：立即取消运动/交互并复位位移（对齐门禁下发 CANCEL）。 */
  private handleMotionBlockedChange(): void {
    if (!this.motionBlocked) {
      return;
    }
    this.cancelInteractions(ImeModeCancelReason.Motion);
  }

  /** 宽度变化（旋转/分屏/形态切换）：更新滑入基准；运动/偏移中立即取消复位。 */
  private handleRootAreaChange(width: number): void {
    const normalizedWidth: number = Number.isFinite(width) && width > 0 ? width : 0;
    if (normalizedWidth === this.panelWidth) {
      return;
    }
    const wasMoving: boolean = this.slideX !== 0 || this.motionGate.blockedAny() || this.slideTimer >= 0;
    this.panelWidth = normalizedWidth;
    if (wasMoving) {
      this.cancelInteractions(ImeModeCancelReason.Geometry);
    }
  }

  /** 异步写入 input_mode（失败静默：兼容写入不得影响路由/显示）。 */
  private persistInputMode(mode: ImeInputMode): void {
    this.persistModeAsync(mode).catch((): void => {});
  }

  private async persistModeAsync(mode: ImeInputMode): Promise<void> {
    const epoch: number = ++this.persistEpoch;
    try {
      const context: common.UIAbilityContext | undefined =
        this.getUIContext().getHostContext() as common.UIAbilityContext | undefined;
      if (context === undefined) {
        return;
      }
      const store: preferences.Preferences = await openImeModeRouterPreferences(context);
      if (!this.alive || epoch !== this.persistEpoch) {
        return;
      }
      await saveImeInputModePreference(store, mode);
    } catch (_) {
      // input_mode 仅作跨端兼容写入；失败不打断当前面板切换。
    }
  }

  /* ---------------------------------------------------------------- */
  /* 槽状态辅助（常驻挂载，仅切换可见性/层级/命中/位移）               */
  /* ---------------------------------------------------------------- */

  private panelVisibility(kind: ImePanelKind): Visibility {
    return this.activePanel === kind ? Visibility.Visible : Visibility.Hidden;
  }

  private panelZIndex(kind: ImePanelKind): number {
    return this.activePanel === kind ? 1 : 0;
  }

  private panelHitTest(kind: ImePanelKind): HitTestMode {
    return this.activePanel === kind ? HitTestMode.Default : HitTestMode.None;
  }

  private panelTranslate(kind: ImePanelKind): number {
    return this.activePanel === kind ? this.slideX : 0;
  }

  /* ---------------------------------------------------------------- */
  /* 视图                                                              */
  /* ---------------------------------------------------------------- */

  build() {
    // 稳定根：8 个内容槽始终挂载、绝不增删/重建；切换只改 visibility/zIndex/
    // hitTestBehavior/translate，避免闪屏与子面板状态丢失。
    Stack({ alignContent: Alignment.TopStart }) {
      Stack({ alignContent: Alignment.TopStart }) {
        this.typingSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Typing))
      .zIndex(this.panelZIndex(ImePanelKind.Typing))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Typing))
      .translate({ x: this.panelTranslate(ImePanelKind.Typing), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.symbolsSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Symbols))
      .zIndex(this.panelZIndex(ImePanelKind.Symbols))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Symbols))
      .translate({ x: this.panelTranslate(ImePanelKind.Symbols), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.emojiSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Emoji))
      .zIndex(this.panelZIndex(ImePanelKind.Emoji))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Emoji))
      .translate({ x: this.panelTranslate(ImePanelKind.Emoji), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.handwritingSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Handwriting))
      .zIndex(this.panelZIndex(ImePanelKind.Handwriting))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Handwriting))
      .translate({ x: this.panelTranslate(ImePanelKind.Handwriting), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.strokeSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Stroke))
      .zIndex(this.panelZIndex(ImePanelKind.Stroke))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Stroke))
      .translate({ x: this.panelTranslate(ImePanelKind.Stroke), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.clipboardSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Clipboard))
      .zIndex(this.panelZIndex(ImePanelKind.Clipboard))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Clipboard))
      .translate({ x: this.panelTranslate(ImePanelKind.Clipboard), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.voiceSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Voice))
      .zIndex(this.panelZIndex(ImePanelKind.Voice))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Voice))
      .translate({ x: this.panelTranslate(ImePanelKind.Voice), y: 0 })

      Stack({ alignContent: Alignment.TopStart }) {
        this.resizeSlot()
      }
      .width('100%')
      .height('100%')
      .visibility(this.panelVisibility(ImePanelKind.Resize))
      .zIndex(this.panelZIndex(ImePanelKind.Resize))
      .hitTestBehavior(this.panelHitTest(ImePanelKind.Resize))
      .translate({ x: this.panelTranslate(ImePanelKind.Resize), y: 0 })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-mode-router')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      this.handleRootAreaChange(width);
    })
  }
}

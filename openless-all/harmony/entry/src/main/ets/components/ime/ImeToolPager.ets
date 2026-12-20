/**
 * ImeToolPager —— T31 三段工具分页器（HarmonyOS ArkUI）
 *
 * 对齐安卓真源 ImeToolPager.kt（dp → vp 1:1）：
 * - 三段标签行：常用功能 / 输入方式 / 键盘模式（palette.auxiliary 或
 *   0xFFE6E8EC 轨道，圆角 16，内边距 3；选中项白底/键色底、圆角 13、粗体，
 *   12sp，9–12 自适应字号）。
 * - 常用功能：工具瓦片轮播页，视口宽 >= 8*44 + 7*间距 时 2×8，否则 2×4；
 *   白底圆角 16 卡片（深色为 key 色）、1vp 阴影、图标 + 11sp 次文字标签；
 *   页面懒建（只渲染已进入过的页，未进入页仅占位），轮播指示点（活动 16×5，
 *   非活动 5×5，α 1/0.25，可点击）。
 * - 输入方式：仅 6 项（拼音九键/拼音二十六键/手写/五笔键盘/双拼键盘/笔画键盘），
 *   3 列居中白底圆角 14 卡片、48vp 高、选中 accent 粗体 + 0x22 accent 底色。
 * - 键盘模式：仅 4 项（普通/单手/悬浮/拇指），同样 3 列居中网格；
 *   选中匹配 `ime_keyboard_form`（Left/Right 都归单手）。
 * - 横滑切页禁止惯性穿透：一次滑动最多切一页；仅 0.8 宽/快速滑动或取消判定，
 *   越界钳制；取消/方向失败回弹起始页；动画时长 180ms，减少动效/门禁阻断时 0。
 * - 形态选择持久化 `ime_keyboard_form`（openless_ime_ui）；选择输入方式或
 *   键盘形态后关闭瞬态 UI 并复位到常用功能标签（closeToolsAndResetTab）。
 *
 * 交互契约：
 * - 工具面板展开不改变面板总高（本组件根 100% 填满宿主键盘区）；
 * - 会话/输入方式/形态选择、关闭瞬态 UI 均经回调交给宿主，组件不直接
 *   持有引擎对象；
 * - 跨页滑动不误触瓦片点击（Tap 可点，横向拖动切页由原始触摸事件判定）。
 *
 * 依赖：T01（ImeThemeTokens）、T02（ImeMetricsModel）、T03（ImeKeyboardModel）、
 * T07（ImeToolbarModel 三段元数据/输入方式/形态/双语文案）。
 */

import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';
import { ImePalette, imePaletteIsDark, resolveImePalette } from './ImeThemeTokens';
import { IME_TILE_GAP_VP } from './ImeMetricsModel';
import { ImeKeyboardForm, parseImeKeyboardForm } from './ImeKeyboardModel';
import {
  IME_INPUT_MODE_CHOICES,
  IME_KEYBOARD_MODE_CHOICES,
  IME_TOOLBAR_SECTION_COMMON,
  IME_TOOLBAR_SECTIONS,
  imeLocalizedText,
  imeToolbarToolLabel
} from './ImeToolbarModel';

/* ------------------------------------------------------------------ */
/* 几何 / 排版常量（安卓 dp → 鸿蒙 vp 1:1）                             */
/* ------------------------------------------------------------------ */

/** 瓦片最大边长（Android ImeToolPager.kt IME_TILE_DP = 62）。 */
export const IME_TOOL_TILE_VP: number = 62;
/** 工具页左右内边距（Android dp(10)）。 */
export const IME_TOOL_PAGE_PADDING_VP: number = 10;
/** 工具页上下内边距（Android dp(4)）。 */
export const IME_TOOL_PAGE_VERTICAL_PADDING_VP: number = 4;
/** 标签行高度（Android IME_TOOLBAR_ROW_DP = 36）。 */
export const IME_TOOL_HEADER_ROW_VP: number = 36;
/** 标签轨道高度（Android TextView 轨道 dp(32)）。 */
export const IME_TOOL_TAB_TRACK_HEIGHT_VP: number = 32;
/** 标签轨道内边距（Android dp(3)）。 */
export const IME_TOOL_TAB_TRACK_PADDING_VP: number = 3;
/** 标签轨道圆角（Android dp(16)）。 */
export const IME_TOOL_TAB_TRACK_RADIUS_VP: number = 16;
/** 标签项圆角（Android dp(13)）。 */
export const IME_TOOL_TAB_ITEM_RADIUS_VP: number = 13;
/** 标签项高度（轨道 32 减去上下 3vp 内边距）。 */
export const IME_TOOL_TAB_ITEM_HEIGHT_VP: number = IME_TOOL_TAB_TRACK_HEIGHT_VP - IME_TOOL_TAB_TRACK_PADDING_VP * 2;
/** 标签项水平内边距（Android dp(8)）。 */
export const IME_TOOL_TAB_PADDING_H_VP: number = 8;
/** 标签字号（Android 12sp，自动缩小下限 9sp）。 */
export const IME_TOOL_TAB_FONT_VP: number = 12;
/** 标签字号下限（Android auto-size 9sp）。 */
export const IME_TOOL_TAB_FONT_MIN_VP: number = 9;
/** 指标行高度（Android dp(24)）。 */
export const IME_TOOL_INDICATOR_ROW_VP: number = 24;
/** 指标点槽宽（Android dp(24)）。 */
export const IME_TOOL_DOT_SLOT_VP: number = 24;
/** 活动指标点宽（Android dp(16)）。 */
export const IME_TOOL_DOT_ACTIVE_WIDTH_VP: number = 16;
/** 非活动指标点宽（Android dp(5)）。 */
export const IME_TOOL_DOT_INACTIVE_WIDTH_VP: number = 5;
/** 指标点高（Android dp(5)）。 */
export const IME_TOOL_DOT_HEIGHT_VP: number = 5;
/** 指标点圆角（Android dp(3)）。 */
export const IME_TOOL_DOT_RADIUS_VP: number = 3;
/** 窄屏瓦片最小宽判定（Android IME_MIN_WIDE_TILE_DP = 44）。 */
export const IME_TOOL_MIN_WIDE_TILE_VP: number = 44;
/** 瓦片圆角（Android dp(16)）。 */
export const IME_TOOL_TILE_RADIUS_VP: number = 16;
/** 瓦片标签高度（Android 标签 TextView dp(24)）。 */
export const IME_TOOL_TILE_LABEL_HEIGHT_VP: number = 24;
/** 瓦片标签字号（Android semanticTokens.typography.toolSp = 11）。 */
export const IME_TOOL_TILE_LABEL_FONT_VP: number = 11;
/** 选项卡片圆角（Android dp(14)）。 */
export const IME_TOOL_OPTION_RADIUS_VP: number = 14;
/** 选项卡片高度（Android dp(48)）。 */
export const IME_TOOL_OPTION_HEIGHT_VP: number = 48;
/** 选项卡片外边距（Android dp(4)）。 */
export const IME_TOOL_OPTION_MARGIN_VP: number = 4;
/** 选项卡片字号（Android textSize 14f）。 */
export const IME_TOOL_OPTION_FONT_VP: number = 14;
/** 触摸 slop（与安卓 ViewConfiguration scaledTouchSlop 对齐的常用 8vp）。 */
export const IME_TOOL_TOUCH_SLOP_VP: number = 8;
/** 快速滑动最小速度（Android scaledMinimumFlingVelocity 默认 50dp/s）。 */
export const IME_TOOL_MIN_FLING_VELOCITY_VP: number = 50;
/** 切页所需最小滑动比例（Android distance > width * 0.2）。 */
export const IME_TOOL_SWIPE_DISTANCE_RATIO: number = 0.2;
/** 翻页动画时长（对齐 T01 ImeMotion.NORMAL_DURATION_MS = 180）。 */
export const IME_TOOL_PAGE_ANIMATION_MS: number = 180;
/** 未测量时的回退宽度/高度（仅用于首帧几何，测量后即替换）。 */
const IME_TOOL_FALLBACK_WIDTH_VP: number = 360;
const IME_TOOL_FALLBACK_HEIGHT_VP: number = 220;
/** 选项网格每行列数（Android optionGrid chunked(3)）。 */
const IME_TOOL_OPTION_COLUMNS: number = 3;
/** 白底卡片（Android Color.WHITE）。 */
const IME_TOOL_CARD_WHITE: number = 0xFFFFFFFF;
/** 浅色标签轨道底色（Android 0xFFE6E8EC）。 */
const IME_TOOL_TRACK_LIGHT: number = 0xFFE6E8EC;
/** 选中键盘模式时 `ime_keyboard_form` 偏好键（对齐安卓）。 */
export const IME_TOOL_PAGER_KEYBOARD_FORM_KEY: string = 'ime_keyboard_form';
/** 偏好存储名（与安卓 openless_ime_ui 一致）。 */
export const IME_TOOL_PAGER_PREFERENCES_NAME: string = 'openless_ime_ui';
/** 瓦片阴影颜色（轻抬升，对应 Android elevation 1dp）。 */
const IME_TOOL_TILE_SHADOW: number = 0x1A000000;

/** 三段标签标题（对齐安卓 tabLabels = 常用功能 / 输入方式 / 键盘模式）。 */
export const IME_TOOL_TAB_LABELS_ZH: string[] = ['常用功能', '输入方式', '键盘模式'];
/** 三段标签英文标题。 */
export const IME_TOOL_TAB_LABELS_EN: string[] = ['Tools', 'Input modes', 'Keyboard modes'];

/* ------------------------------------------------------------------ */
/* 纯模型：分页/几何/滑动判定/偏好                                      */
/* ------------------------------------------------------------------ */

/** 常用功能工具瓦片条目（id 对应 ImeToolbarConfig.tools 键）。 */
export interface ImeToolOptionEntry {
  id: string;
  label: string;
}

/** `ime_keyboard_form` 偏好值（枚举名 → 文本）。 */
export function imeToolKeyboardFormPreference(form: ImeKeyboardForm): string {
  if (form === ImeKeyboardForm.Left) return 'Left';
  if (form === ImeKeyboardForm.Right) return 'Right';
  if (form === ImeKeyboardForm.Floating) return 'Floating';
  if (form === ImeKeyboardForm.Split) return 'Split';
  return 'Normal';
}

/**
 * 形态 → 键盘模式页稳定 id（Left/Right 都归单手，对齐 Android
 * ImeToolPager.buildKeyboardModes 的 activeId 映射）。
 */
export function imeToolKeyboardModeId(form: ImeKeyboardForm): string {
  if (form === ImeKeyboardForm.Floating) return 'floating';
  if (form === ImeKeyboardForm.Split) return 'thumb';
  if (form === ImeKeyboardForm.Left || form === ImeKeyboardForm.Right) return 'onehand';
  return 'normal';
}

/** 三段标签文案（英文/中文，取 T07 分段元数据标题）。 */
export function imeToolTabLabels(english: boolean = false): string[] {
  const labels: string[] = [];
  for (const section of IME_TOOLBAR_SECTIONS) {
    labels.push(imeLocalizedText(section.title, english));
  }
  if (labels.length === 3) {
    return labels;
  }
  return english ? IME_TOOL_TAB_LABELS_EN : IME_TOOL_TAB_LABELS_ZH;
}

/** 常用功能条目 id 列表（从 T07 三段元数据 common 段读取）。 */
function resolveToolPagerToolIds(): string[] {
  for (const section of IME_TOOLBAR_SECTIONS) {
    if (section.id === IME_TOOLBAR_SECTION_COMMON) {
      return section.itemIds;
    }
  }
  return [];
}

/** 常用功能工具条目 id（顺序与安卓 ImeToolbarConfig.tools 一致）。 */
export const IME_TOOL_PAGER_TOOL_IDS: string[] = resolveToolPagerToolIds();

/** 瓦片网格几何（vp）：pitch 为瓦片+间距，side 为瓦片边长。 */
export interface ImeToolGridGeometry {
  readonly columns: number;
  readonly pitch: number;
  readonly side: number;
  readonly gap: number;
  readonly pagePadding: number;
}

/**
 * 宽屏判定（对齐 Android fitsWideGrid）：
 * 可用宽 >= 8 × 最小宽瓦片 + 7 × 间距 时用 2×8，否则回退 2×4。
 */
export function fitsWideToolGrid(widthVp: number): boolean {
  const width: number = Number.isFinite(widthVp) && widthVp > 0 ? widthVp : 0;
  const available: number = width - IME_TOOL_PAGE_PADDING_VP * 2;
  return available >= 8 * IME_TOOL_MIN_WIDE_TILE_VP + 7 * IME_TILE_GAP_VP;
}

/** 按可用宽返回列数：宽屏 8，窄屏 4。 */
export function toolGridColumns(widthVp: number): number {
  return fitsWideToolGrid(widthVp) ? 8 : 4;
}

/** 单页容量（2 行 × 列数，对齐 Android columns * 2）。 */
export function toolPageCapacity(columns: number): number {
  const safeColumns: number = Number.isFinite(columns) && columns > 0 ? Math.floor(columns) : 4;
  return safeColumns * 2;
}

/** 总页数（对齐 Android pageCount：ceil(itemCount / capacity)）。 */
export function toolPageCount(itemCount: number, columns: number): number {
  const count: number = Number.isFinite(itemCount) ? Math.floor(itemCount) : 0;
  if (count <= 0) {
    return 0;
  }
  const capacity: number = toolPageCapacity(columns);
  if (capacity <= 0) {
    return 0;
  }
  return Math.ceil(count / capacity);
}

/**
 * 计算瓦片几何（对齐 Android onMeasure 的 pitch 计算）：
 * pitch = min(62 + gap, 可用宽 / 列数, 可用高 / 2)，side = pitch - gap。
 * heightVp 传入本组件内容区高度（已不含 36 标签行与 24 指标行）。
 */
export function resolveToolGridGeometry(
  widthVp: number,
  heightVp: number,
  columns: number
): ImeToolGridGeometry {
  const gap: number = IME_TILE_GAP_VP;
  const pagePadding: number = IME_TOOL_PAGE_PADDING_VP;
  const safeColumns: number = columns === 8 ? 8 : 4;
  const safeWidth: number = Number.isFinite(widthVp) && widthVp > 0 ? widthVp : IME_TOOL_FALLBACK_WIDTH_VP;
  const safeHeight: number = Number.isFinite(heightVp) && heightVp > 0 ? heightVp : IME_TOOL_FALLBACK_HEIGHT_VP;
  const availableWidth: number = Math.max(1, safeWidth - pagePadding * 2);
  const availableHeight: number = Math.max(
    1,
    safeHeight - IME_TOOL_PAGE_VERTICAL_PADDING_VP * 2
  );
  const maxPitch: number = IME_TOOL_TILE_VP + gap;
  const pitch: number = Math.max(
    1,
    Math.min(maxPitch, Math.min(availableWidth / safeColumns, availableHeight / 2))
  );
  const side: number = Math.max(1, pitch - gap);
  return { columns: safeColumns, pitch, side, gap, pagePadding };
}

/** 页索引钳制到 [0, maxPage]。 */
export function clampToolPage(index: number, maxPage: number): number {
  const limit: number = Number.isFinite(maxPage) && maxPage > 0 ? Math.floor(maxPage) : 0;
  if (!Number.isFinite(index)) {
    return 0;
  }
  const rounded: number = Math.trunc(index);
  if (rounded < 0) {
    return 0;
  }
  if (rounded > limit) {
    return limit;
  }
  return rounded;
}

/**
 * 滑动松手后的目标页（对齐 Android dispatchTouchEvent ACTION_UP 判定）：
 * - distance = 起点X - 终点X（正=向左滑→下一页）；
 * - velocity = 向左为正的 vp/s；
 * - 需超过 touchSlop，且（距离 > 0.2×页宽 或 速度 > 最小滑动速度）才切一页；
 * - 目标始终钳制到 [0, pageCount-1]。
 */
export function resolveToolSwipeTarget(
  startPage: number,
  distanceX: number,
  velocityX: number,
  pageWidth: number,
  pageCount: number,
  touchSlop: number = IME_TOOL_TOUCH_SLOP_VP,
  minFlingVelocity: number = IME_TOOL_MIN_FLING_VELOCITY_VP
): number {
  const count: number = Number.isFinite(pageCount) ? Math.max(0, Math.floor(pageCount)) : 0;
  const maxPage: number = Math.max(0, count - 1);
  const base: number = clampToolPage(startPage, maxPage);
  if (count <= 0 || !Number.isFinite(pageWidth) || pageWidth <= 0) {
    return base;
  }
  const distance: number = Number.isFinite(distanceX) ? distanceX : 0;
  const velocity: number = Number.isFinite(velocityX) ? velocityX : 0;
  const absDistance: number = Math.abs(distance);
  const absVelocity: number = Math.abs(velocity);
  const passed: boolean = absDistance > touchSlop &&
    (absDistance > pageWidth * IME_TOOL_SWIPE_DISTANCE_RATIO || absVelocity > minFlingVelocity);
  if (!passed) {
    return base;
  }
  let step: number = 0;
  if (distance > 0) {
    step = 1;
  } else if (distance < 0) {
    step = -1;
  }
  return clampToolPage(base + step, maxPage);
}

/** 打开 openless_ime_ui 偏好库（形态持久化）。 */
export async function openImeToolPagerPreferences(
  context: common.Context
): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_TOOL_PAGER_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

/** 持久化键盘形态到 `ime_keyboard_form` 并 flush。 */
export async function saveImeToolPagerKeyboardForm(
  context: common.Context,
  form: ImeKeyboardForm
): Promise<void> {
  const store: preferences.Preferences = await openImeToolPagerPreferences(context);
  await store.put(IME_TOOL_PAGER_KEYBOARD_FORM_KEY, imeToolKeyboardFormPreference(form));
  await store.flush();
}

/** 读取持久化的键盘形态（缺失/非法回退 Normal）。 */
export async function readImeToolPagerKeyboardForm(
  context: common.Context
): Promise<ImeKeyboardForm> {
  const store: preferences.Preferences = await openImeToolPagerPreferences(context);
  const raw: preferences.ValueType = await store.get(IME_TOOL_PAGER_KEYBOARD_FORM_KEY, 'Normal');
  const text: string = typeof raw === 'string' ? raw : 'Normal';
  return parseImeKeyboardForm(text);
}

/** 选项列表按每行 count 个切块（保持声明顺序）。 */
function chunkToolOptions(entries: ImeToolOptionEntry[], perRow: number): ImeToolOptionEntry[][] {
  const rows: ImeToolOptionEntry[][] = [];
  let index: number = 0;
  while (index < entries.length) {
    rows.push(entries.slice(index, index + perRow));
    index += perRow;
  }
  return rows;
}

/**
 * 高亮底色（对齐 Android `(palette.accent and 0x00ffffff) or 0x22000000`）：
 * 不使用位运算（ArkTS 位运算为有符号 32 位，会破坏不透明色值）。
 */
export function imeToolAccentTint(accent: number): number {
  const rgb: number = accent % 0x1000000;
  return 0x22000000 + rgb;
}

/** 首个触点（touches 优先，回退 changedTouches）。 */
function firstTouchPoint(event: TouchEvent): TouchObject | null {
  if (event.touches.length > 0) {
    return event.touches[0];
  }
  if (event.changedTouches.length > 0) {
    return event.changedTouches[0];
  }
  return null;
}

/** 抬手触点（changedTouches 优先，回退 touches）。 */
function liftedTouchPoint(event: TouchEvent): TouchObject | null {
  if (event.changedTouches.length > 0) {
    return event.changedTouches[0];
  }
  if (event.touches.length > 0) {
    return event.touches[0];
  }
  return null;
}

/* ------------------------------------------------------------------ */
/* 组件                                                                 */
/* ------------------------------------------------------------------ */

@Component
export struct ImeToolPager {
  /** 语义调色板（T01），默认亮色。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 英文 UI 文案开关（标签/工具标题/无障碍文案）。 */
  @Prop english: boolean = false;
  /** 当前选中的输入方式 id（六种之一；空串表示无高亮）。 */
  @Prop @Watch('handleInputChoicePropChange') selectedInputChoice: string = '';
  /** 当前键盘形态（持久化 `ime_keyboard_form` 的值）。 */
  @Prop @Watch('handleSelectedFormPropChange') selectedKeyboardForm: ImeKeyboardForm = ImeKeyboardForm.Normal;
  /** 形态选择是否写回 `ime_keyboard_form` 偏好。 */
  @Prop persistFormPreference: boolean = true;
  /** 减少动效（T01 motion.reduced）：翻页动画时长归零。 */
  @Prop reduceMotion: boolean = false;
  /** 动效门禁阻断（ImeMotionGate.blocked）：阻断滑动并取消当前手势。 */
  @Prop @Watch('handleMotionBlockedChange') motionBlocked: boolean = false;

  /** 常用功能瓦片点击回调（传入 ime_toolbar 工具 id）。 */
  onToolAction: (toolId: string) => void = (_toolId: string): void => {};
  /** 输入方式选择回调（传入 ImeKeyboardChoices id，六种之一）。 */
  onSelectKeyboardChoice: (choiceId: string) => void = (_choiceId: string): void => {};
  /** 键盘形态选择回调（形态已同步持久化并复位标签）。 */
  onSelectKeyboardForm: (form: ImeKeyboardForm) => void =
    (_form: ImeKeyboardForm): void => {};
  /** 关闭宿主瞬态 UI（对应 Android hostPanel().closeTransientUi()）。 */
  onCloseTransient: () => void = (): void => {};
  /** 当前页变化回调（翻页/滑动/点击指示点后触发）。 */
  onPageChanged: (page: number) => void = (_page: number): void => {};

  /** 当前标签索引：0 常用功能 / 1 输入方式 / 2 键盘模式。 */
  @State private selectedTab: number = 0;
  /** 当前工具页索引。 */
  @State private selectedPage: number = 0;
  /** 拖动期间的横向位移（vp，向右为正）。 */
  @State private dragOffsetVp: number = 0;
  /** 内容区实测宽（vp）。 */
  @State private contentWidth: number = 0;
  /** 内容区实测高（vp，已不含标签行与指标行）。 */
  @State private contentHeight: number = 0;
  /** 当前网格列数：宽屏 8 / 窄屏 4。 */
  @State private gridColumns: number = 4;
  /** 已建页索引（懒建页：仅进入过的页渲染瓦片）。 */
  @State private createdPages: number[] = [];
  /** 当前高亮的输入方式 id（本地即时反馈，随 prop 同步）。 */
  @State private activeInputChoice: string = '';
  /** 当前选中的键盘形态（本地即时反馈，随 prop 同步）。 */
  @State private activeKeyboardForm: ImeKeyboardForm = ImeKeyboardForm.Normal;

  // 滑动跟踪（非渲染状态）
  private touchActive: boolean = false;
  private gatedStream: boolean = false;
  private horizontalLocked: boolean = false;
  private verticalRejected: boolean = false;
  private startX: number = 0;
  private startY: number = 0;
  private startPage: number = 0;
  private lastSampleX: number = 0;
  private lastSampleTimeNs: number = 0;
  private lastVelocityX: number = 0;

  /* ---------------------------------------------------------------- */
  /* 生命周期与 prop 同步                                              */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.activeInputChoice = this.selectedInputChoice;
    this.activeKeyboardForm = this.selectedKeyboardForm;
    this.rebuildPages();
  }

  aboutToDisappear(): void {
    this.resetTouchState();
    this.gatedStream = false;
    this.dragOffsetVp = 0;
  }

  private handleInputChoicePropChange(): void {
    this.activeInputChoice = this.selectedInputChoice;
  }

  private handleSelectedFormPropChange(): void {
    this.activeKeyboardForm = this.selectedKeyboardForm;
  }

  private handleMotionBlockedChange(): void {
    if (!this.motionBlocked) {
      return;
    }
    this.resetTouchState();
    this.gatedStream = false;
    this.dragOffsetVp = 0;
  }

  /* ---------------------------------------------------------------- */
  /* 模型与几何辅助                                                    */
  /* ---------------------------------------------------------------- */

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  private totalPages(): number {
    return toolPageCount(IME_TOOL_PAGER_TOOL_IDS.length, this.gridColumns);
  }

  private pageWidth(): number {
    return this.contentWidth > 0 ? this.contentWidth : IME_TOOL_FALLBACK_WIDTH_VP;
  }

  private gridGeometry(): ImeToolGridGeometry {
    const width: number = this.contentWidth > 0 ? this.contentWidth : IME_TOOL_FALLBACK_WIDTH_VP;
    const height: number = this.contentHeight > 0 ? this.contentHeight : IME_TOOL_FALLBACK_HEIGHT_VP;
    return resolveToolGridGeometry(width, height, this.gridColumns);
  }

  private tileSide(): number {
    return this.gridGeometry().side;
  }

  private tileIconSize(): number {
    const side: number = this.tileSide();
    const iconAreaHeight: number = Math.max(4, side - IME_TOOL_TILE_LABEL_HEIGHT_VP);
    return Math.max(12, Math.min(side * 0.42, iconAreaHeight * 0.72));
  }

  private pagerTranslateX(): number {
    return -this.selectedPage * this.pageWidth() + this.dragOffsetVp;
  }

  private pageIndices(): number[] {
    const indices: number[] = [];
    const count: number = this.totalPages();
    for (let index = 0; index < count; index++) {
      indices.push(index);
    }
    return indices;
  }

  /** 页内某行的单元格 id（空串表示空槽位，用于保持 2×N 网格对齐）。 */
  private pageRowCells(pageIndex: number, rowIndex: number): string[] {
    const columns: number = this.gridColumns;
    const capacity: number = toolPageCapacity(columns);
    const totalItems: number = IME_TOOL_PAGER_TOOL_IDS.length;
    const cells: string[] = [];
    for (let column = 0; column < columns; column++) {
      const itemIndex: number = pageIndex * capacity + rowIndex * columns + column;
      cells.push(itemIndex >= 0 && itemIndex < totalItems ? IME_TOOL_PAGER_TOOL_IDS[itemIndex] : '');
    }
    return cells;
  }

  private isPageCreated(pageIndex: number): boolean {
    return this.createdPages.indexOf(pageIndex) >= 0;
  }

  /** 懒建页：记录页索引（对齐 Android created 集合与 ensurePage）。 */
  private ensurePage(pageIndex: number): void {
    const count: number = this.totalPages();
    if (count <= 0 || pageIndex < 0 || pageIndex >= count) {
      return;
    }
    if (this.createdPages.indexOf(pageIndex) >= 0) {
      return;
    }
    const next: number[] = this.createdPages.slice();
    next.push(pageIndex);
    next.sort((a: number, b: number): number => a - b);
    this.createdPages = next;
  }

  /** 已创建页数（对齐 Android createdPageCount）。 */
  createdPageCount(): number {
    return this.createdPages.length;
  }

  /** 已创建瓦片总数（对齐 Android createdTileCount）。 */
  createdTileCount(): number {
    const capacity: number = toolPageCapacity(this.gridColumns);
    const totalItems: number = IME_TOOL_PAGER_TOOL_IDS.length;
    let total: number = 0;
    for (const pageIndex of this.createdPages) {
      const start: number = pageIndex * capacity;
      if (start < totalItems) {
        total += Math.min(capacity, totalItems - start);
      }
    }
    return total;
  }

  /** 列数变化时重建页占位、钳制当前页并确保当前页已建。 */
  private rebuildPages(): void {
    this.resetTouchState();
    this.gatedStream = false;
    this.dragOffsetVp = 0;
    this.createdPages = [];
    const maxPage: number = Math.max(0, this.totalPages() - 1);
    let nextPage: number = Number.isFinite(this.selectedPage) ? this.selectedPage : 0;
    if (nextPage < 0) {
      nextPage = 0;
    }
    if (nextPage > maxPage) {
      nextPage = maxPage;
    }
    this.selectedPage = nextPage;
    this.ensurePage(this.selectedPage);
  }

  /* ---------------------------------------------------------------- */
  /* 颜色与文案辅助                                                    */
  /* ---------------------------------------------------------------- */

  private tabTrackColor(): number {
    return imePaletteIsDark(this.palette) ? this.palette.auxiliary : IME_TOOL_TRACK_LIGHT;
  }

  private tabSelectedFill(): number {
    return imePaletteIsDark(this.palette) ? this.palette.key : IME_TOOL_CARD_WHITE;
  }

  private tileFill(): number {
    return imePaletteIsDark(this.palette) ? this.palette.key : IME_TOOL_CARD_WHITE;
  }

  private optionFill(active: boolean): number {
    return active ? imeToolAccentTint(this.palette.accent) : this.palette.key;
  }

  private optionSelectedSuffix(): string {
    return this.localized('，已选中', ', selected');
  }

  private optionSwitchSuffix(): string {
    return this.localized('，点击切换', ', tap to switch');
  }

  private pageDescription(index: number): string {
    const total: number = Math.max(1, this.totalPages());
    return this.english
      ? 'Page ' + (index + 1).toString() + ' of ' + total.toString()
      : '第 ' + (index + 1).toString() + ' 页，共 ' + total.toString() + ' 页';
  }

  private tabLabels(): string[] {
    return imeToolTabLabels(this.english);
  }

  private tabKey(label: string, index: number): string {
    return index.toString() + ':' + label + ':' + (index === this.selectedTab ? '1' : '0');
  }

  private toolPageKey(pageIndex: number): string {
    return pageIndex.toString() + ':' + this.gridColumns.toString() + ':' +
      Math.round(this.gridGeometry().side).toString() + ':' +
      (this.english ? 'en' : 'zh') + ':' + (this.isPageCreated(pageIndex) ? '1' : '0');
  }

  private dotKey(index: number): string {
    return index.toString() + ':' + (index === this.selectedPage ? '1' : '0') + ':' +
      this.totalPages().toString();
  }

  private toolLabel(id: string): string {
    if (id === 'resize') {
      return this.localized('大小与位置', 'Size & position');
    }
    if (id === 'customize') {
      return this.localized('工具栏', 'Toolbar');
    }
    return imeToolbarToolLabel(id, this.english);
  }

  private toolIcon(id: string): Resource {
    switch (id) {
      case 'camera':
        return $r('app.media.ime_camera');
      case 'kaomoji':
        return $r('app.media.ime_emoji');
      case 'resize':
        return $r('app.media.ime_split');
      case 'modes':
        return $r('app.media.ime_keyboard');
      case 'customize':
        return $r('app.media.ime_tools');
      case 'clipboard':
        return $r('app.media.ime_clipboard');
      case 'translation':
        return $r('app.media.ime_language');
      case 'polish':
        return $r('app.media.ime_polish');
      case 'computer':
        return $r('app.media.ime_cloud');
      case 'floating':
        return $r('app.media.ime_floating');
      case 'onehand':
        return $r('app.media.ime_onehand');
      case 'system':
        return $r('app.media.ime_switch');
      default:
        return $r('app.media.ime_tools');
    }
  }

  /* ---------------------------------------------------------------- */
  /* 输入方式 / 键盘模式数据                                           */
  /* ---------------------------------------------------------------- */

  private inputOptionEntries(): ImeToolOptionEntry[] {
    const entries: ImeToolOptionEntry[] = [];
    for (const choice of IME_INPUT_MODE_CHOICES) {
      entries.push({ id: choice.id, label: imeLocalizedText(choice.label, this.english) });
    }
    return entries;
  }

  private keyboardOptionEntries(): ImeToolOptionEntry[] {
    const entries: ImeToolOptionEntry[] = [];
    for (const choice of IME_KEYBOARD_MODE_CHOICES) {
      entries.push({ id: choice.id, label: imeLocalizedText(choice.label, this.english) });
    }
    return entries;
  }

  private inputRows(): ImeToolOptionEntry[][] {
    return chunkToolOptions(this.inputOptionEntries(), IME_TOOL_OPTION_COLUMNS);
  }

  private keyboardRows(): ImeToolOptionEntry[][] {
    return chunkToolOptions(this.keyboardOptionEntries(), IME_TOOL_OPTION_COLUMNS);
  }

  private emptyOptionSlots(count: number): number[] {
    const slots: number[] = [];
    const remaining: number = Math.max(0, IME_TOOL_OPTION_COLUMNS - count);
    for (let slot = 0; slot < remaining; slot++) {
      slots.push(slot);
    }
    return slots;
  }

  private activeKeyboardModeId(): string {
    return imeToolKeyboardModeId(this.activeKeyboardForm);
  }

  private optionActive(id: string, keyboardPage: boolean): boolean {
    return keyboardPage ? id === this.activeKeyboardModeId() : id === this.activeInputChoice;
  }

  private optionTagPrefix(keyboardPage: boolean): string {
    return keyboardPage ? 'ime-tools-keyboard-form' : 'ime-tools-input';
  }

  private inputRowKey(row: ImeToolOptionEntry[], rowIndex: number): string {
    const parts: string[] = [];
    for (const entry of row) {
      parts.push(entry.id + (entry.id === this.activeInputChoice ? '*' : ''));
    }
    return rowIndex.toString() + ':' + (this.english ? 'en' : 'zh') + ':' + parts.join(',');
  }

  private keyboardRowKey(row: ImeToolOptionEntry[], rowIndex: number): string {
    const activeId: string = this.activeKeyboardModeId();
    const parts: string[] = [];
    for (const entry of row) {
      parts.push(entry.id + (entry.id === activeId ? '*' : ''));
    }
    return rowIndex.toString() + ':' + (this.english ? 'en' : 'zh') + ':' + parts.join(',');
  }

  private isInputChoiceId(id: string): boolean {
    for (const choice of IME_INPUT_MODE_CHOICES) {
      if (choice.id === id) {
        return true;
      }
    }
    return false;
  }

  private keyboardFormForModeId(id: string): ImeKeyboardForm | null {
    for (const choice of IME_KEYBOARD_MODE_CHOICES) {
      if (choice.id === id) {
        return parseImeKeyboardForm(choice.form);
      }
    }
    return null;
  }

  /* ---------------------------------------------------------------- */
  /* 选择与关闭逻辑（对齐 Android selectKeyboardChoice/Form）           */
  /* ---------------------------------------------------------------- */

  private tapInputMode(id: string): void {
    this.selectKeyboardChoice(id);
  }

  private tapKeyboardMode(id: string): void {
    const form: ImeKeyboardForm | null = this.keyboardFormForModeId(id);
    if (form === null) {
      return;
    }
    this.selectKeyboardForm(form);
  }

  /** 选择输入方式：校验六项之一，关闭瞬态 UI 并复位标签为常用功能。 */
  selectKeyboardChoice(choiceId: string): void {
    if (!this.isInputChoiceId(choiceId)) {
      return;
    }
    this.closeToolsAndResetTab();
    this.activeInputChoice = choiceId;
    this.onSelectKeyboardChoice(choiceId);
  }

  /** 选择键盘形态：关闭瞬态 UI、更新本地态、持久化并通知宿主。 */
  selectKeyboardForm(form: ImeKeyboardForm): void {
    this.closeToolsAndResetTab();
    this.activeKeyboardForm = form;
    this.persistKeyboardForm(form);
    this.onSelectKeyboardForm(form);
  }

  private async persistKeyboardForm(form: ImeKeyboardForm): Promise<void> {
    if (!this.persistFormPreference) {
      return;
    }
    try {
      const context: common.Context | undefined =
        this.getUIContext().getHostContext() as common.Context | undefined;
      if (context === undefined) {
        return;
      }
      await saveImeToolPagerKeyboardForm(context, form);
    } catch (_) {
      console.warn('[OpenLess IME] ImeToolPager keyboard form preference unavailable');
    }
  }

  /** 关闭宿主瞬态 UI 并复位到常用功能标签（对齐 closeToolsAndResetTab）。 */
  closeToolsAndResetTab(): void {
    this.onCloseTransient();
    this.cancelInteractions();
    if (this.selectedTab !== 0) {
      this.selectTab(0);
    }
  }

  /** 全量取消当前滑动跟踪（供宿主切面板/销毁时调用）。 */
  cancelInteractions(): void {
    this.resetTouchState();
    this.gatedStream = false;
    this.dragOffsetVp = 0;
  }

  /* ---------------------------------------------------------------- */
  /* 标签与分页（对齐 selectTab/showPage）                              */
  /* ---------------------------------------------------------------- */

  /** 切换标签（同标签/越界忽略）；切回常用功能时无动画归位当前页。 */
  selectTab(index: number): void {
    const labels: string[] = this.tabLabels();
    if (index < 0 || index >= labels.length || index === this.selectedTab) {
      return;
    }
    this.cancelInteractions();
    this.selectedTab = index;
    if (index === 0) {
      this.showPage(this.selectedPage, false);
    }
  }

  /**
   * 显示指定工具页（对齐 Android showPage(index, animate)）：
   * 钳制范围、懒建目标页、阻断旧触摸流、按减少动效/门禁决定是否 180ms 动画。
   */
  showPage(index: number, animate: boolean = true): void {
    const maxPage: number = Math.max(0, this.totalPages() - 1);
    const next: number = clampToolPage(index, maxPage);
    const previous: number = this.selectedPage;
    if (this.touchActive) {
      this.gatedStream = true;
      this.resetTouchState();
    }
    if (next !== previous || this.dragOffsetVp !== 0) {
      this.ensurePage(next);
      const duration: number = animate && !this.reduceMotion && !this.motionBlocked
        ? IME_TOOL_PAGE_ANIMATION_MS
        : 0;
      if (duration > 0) {
        this.getUIContext().animateTo({ duration: duration, curve: Curve.EaseOut }, () => {
          this.selectedPage = next;
          this.dragOffsetVp = 0;
        });
      } else {
        this.selectedPage = next;
        this.dragOffsetVp = 0;
      }
    }
    this.ensurePage(this.selectedPage);
    if (next !== previous) {
      this.onPageChanged(next);
    }
  }

  /* ---------------------------------------------------------------- */
  /* 横向滑动（原始触摸事件，禁惯性穿透/一次一页/取消回弹）             */
  /* ---------------------------------------------------------------- */

  private resetTouchState(): void {
    this.touchActive = false;
    this.horizontalLocked = false;
    this.verticalRejected = false;
  }

  private handleContentArea(width: number, height: number): void {
    const safeWidth: number = Number.isFinite(width) && width > 0 ? width : 0;
    const safeHeight: number = Number.isFinite(height) && height > 0 ? height : 0;
    if (safeWidth === this.contentWidth && safeHeight === this.contentHeight) {
      return;
    }
    this.contentWidth = safeWidth;
    this.contentHeight = safeHeight;
    if (safeWidth <= 0) {
      return;
    }
    const nextColumns: number = toolGridColumns(safeWidth);
    if (nextColumns !== this.gridColumns) {
      this.gridColumns = nextColumns;
      this.rebuildPages();
    }
  }

  private updateVelocity(x: number, timestampNs: number): void {
    const now: number = Number.isFinite(timestampNs) ? timestampNs : 0;
    const last: number = this.lastSampleTimeNs;
    if (now > 0 && last > 0 && now > last) {
      const seconds: number = (now - last) / 1000000000;
      if (seconds > 0.0001) {
        const velocity: number = (this.lastSampleX - x) / seconds;
        if (Number.isFinite(velocity)) {
          this.lastVelocityX = velocity;
        }
        this.lastSampleX = x;
        this.lastSampleTimeNs = now;
        return;
      }
      this.lastSampleX = x;
      return;
    }
    this.lastSampleX = x;
    if (now > 0) {
      this.lastSampleTimeNs = now;
    }
  }

  private onPagerTouch(event: TouchEvent): void {
    if (this.motionBlocked) {
      if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.gatedStream = false;
      } else {
        this.gatedStream = true;
      }
      this.resetTouchState();
      this.dragOffsetVp = 0;
      return;
    }
    if (this.gatedStream) {
      if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
        this.gatedStream = false;
      }
      return;
    }
    const type: TouchType = event.type;
    if (type === TouchType.Down) {
      this.handlePagerDown(event);
    } else if (type === TouchType.Move) {
      this.handlePagerMove(event);
    } else if (type === TouchType.Up) {
      this.handlePagerUp(event, false);
    } else if (type === TouchType.Cancel) {
      this.handlePagerUp(event, true);
    }
  }

  private handlePagerDown(event: TouchEvent): void {
    if (event.touches.length !== 1) {
      this.resetTouchState();
      return;
    }
    const point: TouchObject | null = firstTouchPoint(event);
    if (point === null || this.totalPages() <= 1) {
      this.resetTouchState();
      return;
    }
    this.touchActive = true;
    this.horizontalLocked = false;
    this.verticalRejected = false;
    this.startX = point.x;
    this.startY = point.y;
    this.startPage = clampToolPage(this.selectedPage, Math.max(0, this.totalPages() - 1));
    this.lastSampleX = point.x;
    this.lastSampleTimeNs = Number.isFinite(event.timestamp) ? event.timestamp : 0;
    this.lastVelocityX = 0;
    this.dragOffsetVp = 0;
  }

  private handlePagerMove(event: TouchEvent): void {
    if (!this.touchActive) {
      return;
    }
    if (event.touches.length !== 1) {
      this.resetTouchState();
      this.dragOffsetVp = 0;
      return;
    }
    const point: TouchObject | null = firstTouchPoint(event);
    if (point === null) {
      return;
    }
    const dx: number = point.x - this.startX;
    const dy: number = point.y - this.startY;
    if (!this.horizontalLocked && !this.verticalRejected) {
      if (Math.abs(dx) > IME_TOOL_TOUCH_SLOP_VP || Math.abs(dy) > IME_TOOL_TOUCH_SLOP_VP) {
        if (Math.abs(dx) > Math.abs(dy)) {
          this.horizontalLocked = true;
        } else {
          this.verticalRejected = true;
        }
      }
    }
    this.updateVelocity(point.x, event.timestamp);
    if (this.verticalRejected || !this.horizontalLocked) {
      return;
    }
    const width: number = this.pageWidth();
    if (width <= 0) {
      return;
    }
    const maxPage: number = Math.max(0, this.totalPages() - 1);
    let offset: number = dx;
    if ((this.startPage <= 0 && offset > 0) || (this.startPage >= maxPage && offset < 0)) {
      offset = 0;
    }
    if (offset > width) {
      offset = width;
    }
    if (offset < -width) {
      offset = -width;
    }
    this.dragOffsetVp = offset;
  }

  private handlePagerUp(event: TouchEvent, cancelled: boolean): void {
    if (!this.touchActive) {
      return;
    }
    this.touchActive = false;
    let target: number = this.startPage;
    if (!cancelled && !this.verticalRejected && this.horizontalLocked) {
      const lifted: TouchObject | null = liftedTouchPoint(event);
      if (lifted !== null) {
        const distance: number = this.startX - lifted.x;
        target = resolveToolSwipeTarget(
          this.startPage,
          distance,
          this.lastVelocityX,
          this.pageWidth(),
          this.totalPages(),
          IME_TOOL_TOUCH_SLOP_VP,
          IME_TOOL_MIN_FLING_VELOCITY_VP
        );
      }
    }
    this.horizontalLocked = false;
    this.verticalRejected = false;
    this.showPage(target, true);
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  tabButton(label: string, index: number) {
    Button({ type: ButtonType.Normal }) {
      Text(label)
        .fontSize(IME_TOOL_TAB_FONT_VP)
        .minFontSize(IME_TOOL_TAB_FONT_MIN_VP)
        .maxFontSize(IME_TOOL_TAB_FONT_VP)
        .fontColor(index === this.selectedTab ? this.palette.text : this.palette.secondaryText)
        .fontWeight(index === this.selectedTab ? FontWeight.Bold : FontWeight.Normal)
        .maxLines(1)
        .textAlign(TextAlign.Center)
    }
    .height(IME_TOOL_TAB_ITEM_HEIGHT_VP)
    .padding({ left: IME_TOOL_TAB_PADDING_H_VP, right: IME_TOOL_TAB_PADDING_H_VP })
    .stateEffect(false)
    .backgroundColor(index === this.selectedTab ? this.tabSelectedFill() : Color.Transparent)
    .borderRadius(IME_TOOL_TAB_ITEM_RADIUS_VP)
    .id('ime-tools-tab-' + index.toString())
    .focusable(true)
    .accessibilityText(index === this.selectedTab
      ? label + this.optionSelectedSuffix()
      : label)
    .accessibilitySelected(index === this.selectedTab)
    .onClick(() => {
      this.selectTab(index);
    })
  }

  @Builder
  headerRow() {
    Row() {
      Row() {
        ForEach(this.tabLabels(), (label: string, index: number) => {
          this.tabButton(label, index)
        }, (label: string, index: number) => this.tabKey(label, index))
      }
      .height(IME_TOOL_TAB_TRACK_HEIGHT_VP)
      .padding(IME_TOOL_TAB_TRACK_PADDING_VP)
      .backgroundColor(this.tabTrackColor())
      .borderRadius(IME_TOOL_TAB_TRACK_RADIUS_VP)
      .alignItems(VerticalAlign.Center)
      .id('ime-tools-tabs')
    }
    .width('100%')
    .height(IME_TOOL_HEADER_ROW_VP)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .id('ime-tools-header')
  }

  @Builder
  toolTile(id: string) {
    Column() {
      Stack({ alignContent: Alignment.Center }) {
        Image(this.toolIcon(id))
          .width(this.tileIconSize())
          .height(this.tileIconSize())
          .objectFit(ImageFit.Contain)
          .fillColor(this.palette.text)
      }
      .width('100%')
      .layoutWeight(1)

      Text(this.toolLabel(id))
        .fontSize(IME_TOOL_TILE_LABEL_FONT_VP)
        .fontColor(this.palette.secondaryText)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
        .height(IME_TOOL_TILE_LABEL_HEIGHT_VP)
    }
    .width(this.tileSide())
    .height(this.tileSide())
    .padding({ left: 2, right: 2 })
    .justifyContent(FlexAlign.Center)
    .alignItems(HorizontalAlign.Center)
    .backgroundColor(this.tileFill())
    .borderRadius(IME_TOOL_TILE_RADIUS_VP)
    .shadow({
      radius: 2,
      color: IME_TOOL_TILE_SHADOW,
      offsetX: 0,
      offsetY: 1
    })
    .id('ime-tool-tile-' + id)
    .focusable(true)
    .accessibilityText(this.toolLabel(id))
    .onClick(() => {
      this.onToolAction(id);
    })
  }

  @Builder
  toolRow(pageIndex: number, rowIndex: number) {
    Row({ space: this.gridGeometry().gap }) {
      ForEach(this.pageRowCells(pageIndex, rowIndex), (cell: string) => {
        if (cell.length > 0) {
          this.toolTile(cell)
        } else {
          Stack() {}
            .width(this.gridGeometry().side)
            .height(this.gridGeometry().side)
        }
      }, (cell: string, columnIndex: number) =>
        pageIndex.toString() + ':' + rowIndex.toString() + ':' + columnIndex.toString() + ':' + cell)
    }
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  toolPage(pageIndex: number) {
    Column() {
      if (this.isPageCreated(pageIndex)) {
        Column({ space: this.gridGeometry().gap }) {
          this.toolRow(pageIndex, 0)
          this.toolRow(pageIndex, 1)
        }
        .justifyContent(FlexAlign.Center)
        .alignItems(HorizontalAlign.Center)
      }
    }
    .width(this.pageWidth())
    .height('100%')
    .padding({
      left: IME_TOOL_PAGE_PADDING_VP,
      right: IME_TOOL_PAGE_PADDING_VP,
      top: IME_TOOL_PAGE_VERTICAL_PADDING_VP,
      bottom: IME_TOOL_PAGE_VERTICAL_PADDING_VP
    })
    .justifyContent(FlexAlign.Center)
    .alignItems(HorizontalAlign.Center)
    .id('ime-tool-page-' + pageIndex.toString())
  }

  @Builder
  toolsViewport() {
    Stack({ alignContent: Alignment.TopStart }) {
      Row() {
        ForEach(this.pageIndices(), (pageIndex: number) => {
          this.toolPage(pageIndex)
        }, (pageIndex: number) => this.toolPageKey(pageIndex))
      }
      .width(this.totalPages() * this.pageWidth())
      .height('100%')
      .translate({ x: this.pagerTranslateX(), y: 0 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .height('100%')
    .clip(true)
    .id('ime-tool-page-scroll')
    .onTouch((event: TouchEvent) => {
      this.onPagerTouch(event);
    })
  }

  @Builder
  pageDot(index: number) {
    Stack({ alignContent: Alignment.Center }) {
      Stack() {}
        .width(index === this.selectedPage
          ? IME_TOOL_DOT_ACTIVE_WIDTH_VP
          : IME_TOOL_DOT_INACTIVE_WIDTH_VP)
        .height(IME_TOOL_DOT_HEIGHT_VP)
        .backgroundColor(index === this.selectedPage ? this.palette.accent : this.palette.secondaryText)
        .borderRadius(IME_TOOL_DOT_RADIUS_VP)
        .opacity(index === this.selectedPage ? 1 : 0.25)
    }
    .width(IME_TOOL_DOT_SLOT_VP)
    .height(IME_TOOL_INDICATOR_ROW_VP)
    .focusable(true)
    .id('ime-tool-page-dot-' + index.toString())
    .accessibilityText(this.pageDescription(index))
    .accessibilitySelected(index === this.selectedPage)
    .onClick(() => {
      this.showPage(index, true);
    })
  }

  @Builder
  indicatorsRow() {
    Row() {
      ForEach(this.pageIndices(), (index: number) => {
        this.pageDot(index)
      }, (index: number) => this.dotKey(index))
    }
    .width('100%')
    .height(IME_TOOL_INDICATOR_ROW_VP)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
    .id('ime-tool-page-indicators')
  }

  @Builder
  optionCard(id: string, label: string, active: boolean, keyboardPage: boolean) {
    Button({ type: ButtonType.Normal }) {
      Text(label)
        .fontSize(IME_TOOL_OPTION_FONT_VP)
        .fontColor(active ? this.palette.accent : this.palette.text)
        .fontWeight(active ? FontWeight.Bold : FontWeight.Normal)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .layoutWeight(1)
    .height(IME_TOOL_OPTION_HEIGHT_VP)
    .margin({
      left: IME_TOOL_OPTION_MARGIN_VP,
      right: IME_TOOL_OPTION_MARGIN_VP,
      top: IME_TOOL_OPTION_MARGIN_VP,
      bottom: IME_TOOL_OPTION_MARGIN_VP
    })
    .padding({ left: 6, right: 6 })
    .stateEffect(false)
    .backgroundColor(this.optionFill(active))
    .borderRadius(IME_TOOL_OPTION_RADIUS_VP)
    .id(this.optionTagPrefix(keyboardPage) + '-' + id)
    .focusable(true)
    .accessibilityText(label + (active ? this.optionSelectedSuffix() : this.optionSwitchSuffix()))
    .accessibilitySelected(active)
    .onClick(() => {
      if (keyboardPage) {
        this.tapKeyboardMode(id);
      } else {
        this.tapInputMode(id);
      }
    })
  }

  @Builder
  optionRow(row: ImeToolOptionEntry[], keyboardPage: boolean) {
    Row() {
      ForEach(row, (entry: ImeToolOptionEntry) => {
        this.optionCard(
          entry.id,
          entry.label,
          this.optionActive(entry.id, keyboardPage),
          keyboardPage
        )
      }, (entry: ImeToolOptionEntry) =>
        entry.id + ':' + (this.optionActive(entry.id, keyboardPage) ? '1' : '0') + ':' +
          (this.english ? 'en' : 'zh'))
      ForEach(this.emptyOptionSlots(row.length), (_slot: number) => {
        Stack() {}
          .layoutWeight(1)
          .height(IME_TOOL_OPTION_HEIGHT_VP)
          .margin({
            left: IME_TOOL_OPTION_MARGIN_VP,
            right: IME_TOOL_OPTION_MARGIN_VP,
            top: IME_TOOL_OPTION_MARGIN_VP,
            bottom: IME_TOOL_OPTION_MARGIN_VP
          })
      }, (_slot: number, slotIndex: number) => 'empty:' + slotIndex.toString())
    }
    .width('100%')
  }

  @Builder
  optionGrid(keyboardPage: boolean) {
    Scroll() {
      Column() {
        if (keyboardPage) {
          ForEach(this.keyboardRows(), (row: ImeToolOptionEntry[]) => {
            this.optionRow(row, true)
          }, (row: ImeToolOptionEntry[], rowIndex: number) => this.keyboardRowKey(row, rowIndex))
        } else {
          ForEach(this.inputRows(), (row: ImeToolOptionEntry[]) => {
            this.optionRow(row, false)
          }, (row: ImeToolOptionEntry[], rowIndex: number) => this.inputRowKey(row, rowIndex))
        }
      }
      .width('100%')
      .padding({
        left: IME_TOOL_PAGE_PADDING_VP,
        right: IME_TOOL_PAGE_PADDING_VP,
        top: 6,
        bottom: 6
      })
    }
    .width('100%')
    .height('100%')
    .scrollable(ScrollDirection.Vertical)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.None)
    .id(keyboardPage ? 'ime-tools-keyboard-form' : 'ime-tools-input')
  }

  build() {
    Column() {
      this.headerRow()

      Stack() {
        if (this.selectedTab === 0) {
          this.toolsViewport()
        } else if (this.selectedTab === 1) {
          this.optionGrid(false)
        } else {
          this.optionGrid(true)
        }
      }
      .width('100%')
      .layoutWeight(1)
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const width: number = Number(newValue.width) || 0;
        const height: number = Number(newValue.height) || 0;
        this.handleContentArea(width, height);
      })

      if (this.selectedTab === 0) {
        this.indicatorsRow()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .id('ime-tool-pager')
  }
}

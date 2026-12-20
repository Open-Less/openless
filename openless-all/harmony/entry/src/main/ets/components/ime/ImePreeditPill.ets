/**
 * ImePreeditPill —— T20 预编辑拼音胶囊（HarmonyOS ArkUI）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - ImeTypingPanel.kt `measurePill`（L253-297）：
 *   收起高 36vp / 展开高 42vp；字号 15fp / 19fp；收起最大宽为可用宽 72%，
 *   展开为可用宽 100%；可用宽 = 宿主宽 - 左右 2vp 外边距（共 4vp）；
 *   内容宽度自适应（文本 + 左右 12vp 内边距 + 清除按钮）。
 * - ImeTypingPanel.kt `preeditBar` / `preeditLabel` / `preeditClear`
 *   （L1463-1784）：
 *   6vp 圆角、白底（亮色 palette.key）、发丝浅灰边、2vp 浮起阴影、
 *   内容单行；展开后绘制 1.5vp accent 光标；清除按钮 28vp 宽；
 *   标签左右 12vp、上下 5vp 内边距。
 * - ImeTypingPanel.kt 标签点击/拖动：光标按字素安全映射为码点索引，
 *   通过 `onPreeditCursor` 回调交给 T21 编排；回调拒绝点击时按安卓逻辑
 *   退化为 `onCommitRawPreedit`（仅点击，不用于拖动）。
 *
 * 视觉与布局契约（任务补充要求）：
 * - **向上浮出、不挤压候选条**：根节点是 0 高度的透明锚点（宽 100%），
 *   胶囊绝对定位在锚点左下角并向上延伸 `-height`；不参与父 Column 布局，
 *   因而不会压缩候选条或键网格。宿主只需把本组件放进覆盖用 `Stack`
 *   （zIndex 置顶）并把锚点放在候选条上沿即可。
 * - 6vp 圆角；亮色为白底 + 浅灰描边；暗色沿用 T01 palette.key 与
 *   palette.separator，避免暗色主题出现刺眼白块。
 * - 收起/展开状态由组件本地维护，同时接受 `expanded` 受控同步，并通过
 *   `onExpand` / `onExpandedChange` 通知宿主（宿主可据此隐藏头部）。
 * - 预编辑文本为空或 `visible=false` 时不渲染胶囊且触摸区域归零；清空时
 *   自动收起，避免残留展开态。
 *
 * ArkTS 类型安全：全部显式类型；颜色为 T01 的无符号 ARGB 数值；
 * 无 bitwise、无 any、无定时器、无引擎/存储依赖。
 */

import { ImePalette, imePaletteIsDark, resolveImePalette } from './ImeThemeTokens';
import {
  codePointCount,
  estimateTextWidth,
  graphemeBoundaries,
  graphemeBoundaryFloor
} from './ImeTextUtils';

/* ------------------------------------------------------------------ */
/* 几何 / 样式常量（安卓 dp → 鸿蒙 vp 1:1）                            */
/* ------------------------------------------------------------------ */

/** 收起态胶囊高度（Android dp(36)）。 */
export const IME_PREEDIT_PILL_COLLAPSED_HEIGHT_VP: number = 36;
/** 展开态胶囊高度（Android dp(42)）。 */
export const IME_PREEDIT_PILL_EXPANDED_HEIGHT_VP: number = 42;
/** 收起态字号（Android PREEDIT_SP = 15）。 */
export const IME_PREEDIT_PILL_COLLAPSED_FONT_FP: number = 15;
/** 展开态字号（Android EXPANDED_SP = 19）。 */
export const IME_PREEDIT_PILL_EXPANDED_FONT_FP: number = 19;
/** 胶囊圆角（Android GradientDrawable cornerRadius dp(6)）。 */
export const IME_PREEDIT_PILL_RADIUS_VP: number = 6;
/** 距宿主左右边缘的外缩（Android marginStart dp(2) + 右侧 2，合计 4）。 */
export const IME_PREEDIT_PILL_INSET_H_VP: number = 4;
/** 胶囊距父锚点左侧的起始偏移（Android marginStart dp(2)）。 */
export const IME_PREEDIT_PILL_MARGIN_START_VP: number = 2;
/** 收起态最大宽占可用宽比例（Android 0.72）。 */
export const IME_PREEDIT_PILL_COLLAPSED_MAX_RATIO: number = 0.72;
/** 文本左右内边距（Android label paddingLeft/Right dp(12)）。 */
export const IME_PREEDIT_PILL_PADDING_H_VP: number = 12;
/** 文本上下内边距（Android label paddingTop/Bottom dp(5)）。 */
export const IME_PREEDIT_PILL_PADDING_V_VP: number = 5;
/** 清除按钮宽度（Android preeditClear dp(28)）。 */
export const IME_PREEDIT_PILL_CLEAR_WIDTH_VP: number = 28;
/** 清除按钮字号（Android label("✕", 18f)）。 */
export const IME_PREEDIT_PILL_CLEAR_FONT_FP: number = 18;
/** 描边宽度（亮色浅灰边）。 */
export const IME_PREEDIT_PILL_BORDER_WIDTH_VP: number = 1;
/** 亮色浅灰描边颜色（白底上的发丝边）。 */
export const IME_PREEDIT_PILL_LIGHT_BORDER_COLOR: number = 0xFFD9DCE2;
/** 胶囊浮起阴影颜色（Android elevation 2dp 的轻量替代）。 */
export const IME_PREEDIT_PILL_SHADOW_COLOR: number = 0x26000000;
/** 展开态光标宽度（Android caret paint strokeWidth dpf(1.5)）。 */
export const IME_PREEDIT_PILL_CARET_WIDTH_VP: number = 1.5;
/** 胶囊左上的无障碍/测试标识（对齐 Android tag）。 */
export const IME_PREEDIT_PILL_ID: string = 'ime-preedit-pill';

/* ------------------------------------------------------------------ */
/* 纯几何模型（可单测）                                                 */
/* ------------------------------------------------------------------ */

/** 预编辑胶囊的单次测量结果（vp / fp），对齐 Android `measurePill`。 */
export interface ImePreeditPillMetrics {
  /** 当前是否展开。 */
  readonly expanded: boolean;
  /** 文本字号（fp）。 */
  readonly fontSize: number;
  /** 胶囊高度（vp）：36 或 42。 */
  readonly height: number;
  /** 可用宽度（vp）：宿主宽 - 4vp，非负。 */
  readonly availableWidth: number;
  /** 当前状态下的最大宽（vp）：收起 72%，展开 100%。 */
  readonly maxWidth: number;
  /** 自适应内容宽（vp）：文本估计宽 + 左右 12vp + 清除按钮宽。 */
  readonly contentWidth: number;
  /** 最终胶囊宽（vp）：收起 min(内容宽, 72%)；展开 100% 可用宽。 */
  readonly width: number;
  /** 清除按钮占宽（vp）：28 或 0（隐藏时）。 */
  readonly clearWidth: number;
}

function finiteNonNegative(value: number): number {
  return Number.isFinite(value) && value > 0 ? value : 0;
}

/**
 * 计算预编辑胶囊尺寸（纯函数）。
 *
 * - `hostWidthVp` 为组件根锚点实测宽度（vp）；
 * - 可用宽 = max(0, hostWidth - 4)（Android `width - padding - dp(4)`）；
 * - 收起最大宽 = floor(available * 0.72)，展开 = available；
 * - 内容宽 = ceil(estimateTextWidth(text, fontSize)) + 24 + clearWidth；
 * - 空文本宽高仍返回规范尺寸（宽度 0），由组件层决定不渲染。
 */
export function resolveImePreeditPillMetrics(
  text: string,
  expanded: boolean,
  hostWidthVp: number,
  showClear: boolean = true
): ImePreeditPillMetrics {
  const height: number = expanded
    ? IME_PREEDIT_PILL_EXPANDED_HEIGHT_VP
    : IME_PREEDIT_PILL_COLLAPSED_HEIGHT_VP;
  const fontSize: number = expanded
    ? IME_PREEDIT_PILL_EXPANDED_FONT_FP
    : IME_PREEDIT_PILL_COLLAPSED_FONT_FP;
  const hostWidth: number = finiteNonNegative(hostWidthVp);
  const availableWidth: number = Math.max(0, hostWidth - IME_PREEDIT_PILL_INSET_H_VP);
  const maxWidth: number = expanded
    ? availableWidth
    : Math.floor(availableWidth * IME_PREEDIT_PILL_COLLAPSED_MAX_RATIO);
  const clearWidth: number = showClear && text.length > 0
    ? IME_PREEDIT_PILL_CLEAR_WIDTH_VP
    : 0;
  const contentWidth: number = text.length > 0
    ? Math.ceil(estimateTextWidth(text, fontSize)) +
      IME_PREEDIT_PILL_PADDING_H_VP * 2 +
      clearWidth
    : 0;
  const width: number = expanded
    ? maxWidth
    : Math.min(contentWidth, maxWidth);
  return {
    expanded: expanded,
    fontSize: fontSize,
    height: height,
    availableWidth: availableWidth,
    maxWidth: maxWidth,
    contentWidth: contentWidth,
    width: width,
    clearWidth: clearWidth
  };
}

/**
 * 按点击 x 坐标（相对文本起点，vp）解析码点光标索引。
 * 光标仅落在字素簇边界，避免把 emoji/组合符切成半个字素。
 */
export function resolveImePreeditCursorAtXVp(
  text: string,
  xVp: number,
  fontSizeVp: number,
  maxTextWidthVp: number
): number {
  const total: number = codePointCount(text);
  if (text.length === 0 || total === 0) {
    return 0;
  }
  const maxWidth: number = finiteNonNegative(maxTextWidthVp);
  const rawX: number = Number.isFinite(xVp) ? xVp : 0;
  const clampedX: number = maxWidth > 0
    ? Math.max(0, Math.min(maxWidth, rawX))
    : Math.max(0, rawX);
  if (maxWidth > 0 && clampedX >= maxWidth - 0.5) {
    return total;
  }
  const boundaries: number[] = graphemeBoundaries(text);
  let previous: number = 0;
  let previousWidth: number = 0;
  let bestCursor: number = 0;
  let bestDistance: number = clampedX;
  for (let i: number = 0; i < boundaries.length; i++) {
    const boundary: number = boundaries[i];
    const width: number = estimateTextWidth(text.substring(0, boundary), fontSizeVp);
    const centerWidth: number = (previousWidth + width) / 2;
    if (clampedX >= centerWidth) {
      bestCursor = codePointCount(text.substring(0, boundary));
      bestDistance = Math.abs(width - clampedX);
    } else {
      const distance: number = Math.abs(previousWidth - clampedX);
      if (distance < bestDistance) {
        bestCursor = codePointCount(text.substring(0, previous));
        bestDistance = distance;
      }
      // 命中当前字素前已足够接近，无需继续向后扫描。
      if (width > clampedX) {
        break;
      }
    }
    previous = boundary;
    previousWidth = width;
  }
  return Math.max(0, Math.min(total, bestCursor));
}

/**
 * 将码点光标索引换算为文本起点后的水平偏移（vp），供展开态光标绘制。
 * 索引越界收敛到 [0, 总码点数]；落在字素簇内部时回退到簇起点。
 */
export function resolveImePreeditCaretXVp(
  text: string,
  cursor: number,
  fontSizeVp: number,
  maxTextWidthVp: number
): number {
  const total: number = codePointCount(text);
  const rawCursor: number = Number.isFinite(cursor) ? Math.trunc(cursor) : total;
  const clampedCursor: number = cursor < 0
    ? total
    : Math.max(0, Math.min(total, rawCursor));
  const prefix: string = Array.from(text).slice(0, clampedCursor).join('');
  const boundary: number = graphemeBoundaryFloor(text, prefix.length);
  const width: number = estimateTextWidth(text.substring(0, boundary), fontSizeVp);
  const maxWidth: number = finiteNonNegative(maxTextWidthVp);
  if (maxWidth <= 0) {
    return Math.max(0, width);
  }
  return Math.max(0, Math.min(maxWidth, width));
}

/** 亮色浅灰边；暗色沿用 palette.separator，保持主题一致。 */
export function resolveImePreeditPillBorderColor(palette: ImePalette): number {
  return imePaletteIsDark(palette)
    ? palette.separator
    : IME_PREEDIT_PILL_LIGHT_BORDER_COLOR;
}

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

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImePreeditPill {
  /** 语义调色板（T01）；亮色 key=白底，默认亮色自包含。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 预编辑显示文本（格式化后的拼音/编码；空串隐藏整个胶囊）。 */
  @Prop @Watch('handleTextChange') text: string = '';
  /** 受控展开态：变化时同步到本地展开状态；本地点击也会经回调回传。 */
  @Prop @Watch('handleExpandedPropChange') expanded: boolean = false;
  /** 码点光标位置（对齐 Android draftCursor）；-1 表示末尾。 */
  @Prop cursor: number = -1;
  /** 是否允许展示（false 时隐藏，不占用触摸/布局）。 */
  @Prop visible: boolean = true;
  /** 是否允许交互；false 时胶囊半透明且不派发任何回调。 */
  @Prop enabled: boolean = true;
  /** 是否显示清除按钮；默认显示，宿主可关闭以对齐 Android GONE 行为。 */
  @Prop showClear: boolean = true;
  /** 外部可显式覆盖宿主可用宽度（vp）；<=0 时使用 onAreaChange 实测宽。 */
  @Prop maxWidthVp: number = 0;
  /** 英文界面文案（无障碍描述）。 */
  @Prop english: boolean = false;

  /** 收起态点击胶囊文本时触发（首次展开）。 */
  onExpand: () => void = (): void => {};
  /** 展开态变化通知（true=展开，false=清空/收起），供 T21 隐藏头部等。 */
  onExpandedChange: (expanded: boolean) => void =
    (_expanded: boolean): void => {};
  /** 清除编码回调（Android onClearPreedit）。 */
  onClear: () => void = (): void => {};
  /**
   * 光标移动回调（参数为 text 的码点索引，0..codePointCount）。
   * 返回 true 表示宿主已接受；false 时点击按安卓语义退化为原文确认。
   */
  onPreeditCursor: (position: number) => boolean =
    (_position: number): boolean => true;
  /** onPreeditCursor 返回 false 时的原文确认回调（Android onCommitRawPreedit）。 */
  onCommitRawPreedit: () => void = (): void => {};

  @State private localExpanded: boolean = false;
  @State private hostWidth: number = 360;

  private activePointerId: number = -1;
  private dragSource: string = '';
  private dragStartX: number = 0;
  private dragLastCursor: number = -1;
  private dragMoved: boolean = false;

  aboutToAppear(): void {
    this.localExpanded = this.expanded;
  }

  aboutToDisappear(): void {
    this.cancelInteractions();
  }

  /** 对齐 Android updatePreeditVisibility：清空文本时收起并通知宿主。 */
  private handleTextChange(): void {
    if (this.text.length === 0) {
      this.cancelInteractions();
      if (this.localExpanded) {
        this.localExpanded = false;
        this.onExpandedChange(false);
      }
    }
  }

  /** 受控 expanded 同步到本地；本地展开后父组件回传 true 不会重复通知。 */
  private handleExpandedPropChange(): void {
    this.localExpanded = this.expanded;
    if (!this.expanded) {
      this.cancelInteractions();
    }
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（对齐其它 IME 组件的命令式入口）                           */
  /* ---------------------------------------------------------------- */

  /** 展开胶囊（已展开/禁用/空文本时去重）。 */
  expand(): void {
    if (!this.enabled || this.shown() === false || this.localExpanded) {
      return;
    }
    this.localExpanded = true;
    this.onExpand();
    this.onExpandedChange(true);
  }

  /** 收起胶囊并取消拖动（展开态变化时通知宿主）。 */
  collapse(): void {
    this.cancelInteractions();
    if (!this.localExpanded) {
      return;
    }
    this.localExpanded = false;
    this.onExpandedChange(false);
  }

  /** 取消进行中的光标拖动，不触发提交（对齐 cancelInteractions）。 */
  cancelInteractions(): void {
    this.activePointerId = -1;
    this.dragSource = '';
    this.dragStartX = 0;
    this.dragLastCursor = -1;
    this.dragMoved = false;
  }

  /* ---------------------------------------------------------------- */
  /* 测量与状态辅助                                                     */
  /* ---------------------------------------------------------------- */

  private isExpanded(): boolean {
    return this.localExpanded;
  }

  /** 仅在可见、启用且文本非空时渲染。 */
  private shown(): boolean {
    return this.visible && this.enabled && this.text.length > 0;
  }

  private hostWidthNow(): number {
    const override: number = finiteNonNegative(this.maxWidthVp);
    return override > 0 ? override : this.hostWidth;
  }

  private metrics(): ImePreeditPillMetrics {
    return resolveImePreeditPillMetrics(
      this.text,
      this.isExpanded(),
      this.hostWidthNow(),
      this.showClear
    );
  }

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  private cursorIndex(): number {
    const total: number = codePointCount(this.text);
    if (!Number.isFinite(this.cursor) || this.cursor < 0) {
      return total;
    }
    return Math.max(0, Math.min(total, Math.trunc(this.cursor)));
  }

  private textMaxWidth(m: ImePreeditPillMetrics): number {
    const contentStackWidth: number = Math.max(
      0,
      m.width - m.clearWidth
    );
    return Math.max(
      0,
      contentStackWidth - IME_PREEDIT_PILL_PADDING_H_VP * 2
    );
  }

  private caretHeight(m: ImePreeditPillMetrics): number {
    return Math.max(12, m.fontSize + 2);
  }

  private caretX(m: ImePreeditPillMetrics): number {
    return IME_PREEDIT_PILL_PADDING_H_VP + resolveImePreeditCaretXVp(
      this.text,
      this.cursor,
      m.fontSize,
      this.textMaxWidth(m)
    );
  }

  private caretY(m: ImePreeditPillMetrics): number {
    return Math.max(0, (m.height - this.caretHeight(m)) / 2);
  }

  private accessibilityDescription(): string {
    const cursor: number = this.cursorIndex();
    if (this.english) {
      return 'Edit pinyin, cursor ' + cursor.toString() + ': ' + this.text;
    }
    return '编辑拼音，光标 ' + cursor.toString() + '：' + this.text;
  }

  /** 根锚点为 0 高；扩展响应区覆盖向上浮出的胶囊，避免拦截下方候选条。 */
  private touchRegion(): Rectangle {
    if (!this.shown()) {
      return {
        x: 0,
        y: 0,
        width: 0,
        height: 0
      };
    }
    const m: ImePreeditPillMetrics = this.metrics();
    return {
      x: IME_PREEDIT_PILL_MARGIN_START_VP,
      y: -m.height,
      width: m.width,
      height: m.height
    };
  }

  /* ---------------------------------------------------------------- */
  /* 光标点击 / 拖动（本地坐标 → 字素安全码点索引）                     */
  /* ---------------------------------------------------------------- */

  private emitCursor(next: number, allowCommitRaw: boolean): boolean {
    const total: number = codePointCount(this.text);
    const clamped: number = Math.max(0, Math.min(total, next));
    const accepted: boolean = this.onPreeditCursor(clamped);
    if (!accepted && allowCommitRaw) {
      this.onCommitRawPreedit();
    }
    return accepted;
  }

  private cursorForLocalX(localX: number, m: ImePreeditPillMetrics): number {
    return resolveImePreeditCursorAtXVp(
      this.text,
      localX - IME_PREEDIT_PILL_PADDING_H_VP,
      m.fontSize,
      this.textMaxWidth(m)
    );
  }

  private matchingTouch(event: TouchEvent, pointerId: number): TouchObject | null {
    for (let i: number = 0; i < event.touches.length; i++) {
      const touch: TouchObject = event.touches[i];
      if (touch.id === pointerId) {
        return touch;
      }
    }
    for (let i: number = 0; i < event.changedTouches.length; i++) {
      const touch: TouchObject = event.changedTouches[i];
      if (touch.id === pointerId) {
        return touch;
      }
    }
    return null;
  }

  private onContentTouch(event: TouchEvent): void {
    if (!this.shown()) {
      this.cancelInteractions();
      return;
    }
    if (event.type === TouchType.Cancel) {
      this.cancelInteractions();
      return;
    }
    if (event.type === TouchType.Down) {
      if (event.touches.length !== 1) {
        this.cancelInteractions();
        return;
      }
      const point: TouchObject = event.touches[0];
      this.activePointerId = point.id;
      this.dragSource = this.text;
      this.dragStartX = point.x;
      this.dragLastCursor = this.cursorIndex();
      this.dragMoved = false;
      return;
    }
    if (this.activePointerId < 0 || this.dragSource !== this.text) {
      this.cancelInteractions();
      return;
    }
    const point: TouchObject | null = this.matchingTouch(event, this.activePointerId);
    if (point === null || event.touches.length > 1) {
      this.cancelInteractions();
      return;
    }
    const m: ImePreeditPillMetrics = this.metrics();
    if (!this.isExpanded()) {
      if (event.type === TouchType.Up) {
        const collapsedMetrics: ImePreeditPillMetrics = m;
        const next: number = this.cursorForLocalX(point.x, collapsedMetrics);
        this.cancelInteractions();
        this.expand();
        this.emitCursor(next, true);
      }
      return;
    }
    if (event.type === TouchType.Move) {
      // 展开态拖动光标：先越过 4vp 抖动阈值，忽略未移动的轻微触点。
      if (!this.dragMoved && Math.abs(point.x - this.dragStartX) <= 4) {
        return;
      }
      this.dragMoved = true;
      const next: number = this.cursorForLocalX(point.x, m);
      if (next !== this.dragLastCursor) {
        if (this.emitCursor(next, false)) {
          this.dragLastCursor = next;
        }
      }
      return;
    }
    if (event.type === TouchType.Up) {
      const wasDragging: boolean = this.dragMoved;
      const lastCursor: number = this.dragLastCursor;
      const next: number = this.cursorForLocalX(point.x, m);
      this.cancelInteractions();
      if (wasDragging) {
        if (next !== lastCursor) {
          this.emitCursor(next, false);
        }
      } else {
        // 点击（未拖动）：接受则定位光标，拒绝则按安卓语义确认原文。
        this.emitCursor(next, true);
      }
    }
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  clearButton() {
    Button({ type: ButtonType.Normal, stateEffect: true }) {
      Text('✕')
        .fontSize(IME_PREEDIT_PILL_CLEAR_FONT_FP)
        .fontColor(this.palette.secondaryText)
        .maxLines(1)
        .textAlign(TextAlign.Center)
    }
    .width(IME_PREEDIT_PILL_CLEAR_WIDTH_VP)
    .height(IME_PREEDIT_PILL_CLEAR_WIDTH_VP)
    .padding(0)
    .backgroundColor(Color.Transparent)
    .borderRadius(IME_PREEDIT_PILL_CLEAR_WIDTH_VP / 2)
    .focusable(true)
    .id('ime-preedit-clear')
    .accessibilityText(this.localized('清除编码', 'Clear pinyin'))
    .onClick(() => {
      if (!this.shown()) {
        return;
      }
      this.cancelInteractions();
      this.onClear();
    })
  }

  @Builder
  pillContent(m: ImePreeditPillMetrics) {
    Row() {
      Stack({ alignContent: Alignment.Start }) {
        Text(this.text)
          .fontSize(m.fontSize)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Start)
          .width('100%')
          .padding({
            left: IME_PREEDIT_PILL_PADDING_H_VP,
            right: IME_PREEDIT_PILL_PADDING_H_VP,
            top: IME_PREEDIT_PILL_PADDING_V_VP,
            bottom: IME_PREEDIT_PILL_PADDING_V_VP
          })
          .id('ime-cand-preedit')
        if (this.isExpanded() && this.text.length > 0) {
          Row()
            .width(IME_PREEDIT_PILL_CARET_WIDTH_VP)
            .height(this.caretHeight(m))
            .backgroundColor(this.palette.accent)
            .borderRadius(IME_PREEDIT_PILL_CARET_WIDTH_VP / 2)
            .position({
              x: this.caretX(m),
              y: this.caretY(m)
            })
            .hitTestBehavior(HitTestMode.None)
            .id('ime-preedit-caret')
        }
      }
      .layoutWeight(1)
      .height('100%')
      .clip(true)
      .onTouch((event: TouchEvent) => {
        this.onContentTouch(event);
      })

      if (m.clearWidth > 0) {
        this.clearButton()
      }
    }
    .width(m.width)
    .height(m.height)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.key)
    .borderRadius(IME_PREEDIT_PILL_RADIUS_VP)
    .border({
      width: IME_PREEDIT_PILL_BORDER_WIDTH_VP,
      color: resolveImePreeditPillBorderColor(this.palette)
    })
    .shadow({
      radius: 8,
      color: IME_PREEDIT_PILL_SHADOW_COLOR,
      offsetX: 0,
      offsetY: 2
    })
    .clip(true)
    .opacity(this.enabled ? 1 : 0.4)
    .focusable(true)
    .id(IME_PREEDIT_PILL_ID)
    .accessibilityGroup(true)
    .accessibilityText(this.accessibilityDescription())
    .position({
      x: IME_PREEDIT_PILL_MARGIN_START_VP,
      y: -m.height
    })
    .zIndex(30)
  }

  build() {
    // 0 高度锚点：不占父布局高，胶囊从锚点底部向上浮出，不挤压候选条。
    Stack({ alignContent: Alignment.BottomStart }) {
      if (this.shown()) {
        this.pillContent(this.metrics())
      }
    }
    .width('100%')
    .height(0)
    .clip(false)
    .hitTestBehavior(HitTestMode.Transparent)
    .responseRegion(this.touchRegion())
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = parseVpLength(newValue.width);
      if (width > 0 && width !== this.hostWidth) {
        this.hostWidth = width;
      }
    })
    .id('ime-preedit-headroom')
    .zIndex(30)
  }
}

/**
 * ImeCandidateStrip —— T15 单行候选条（HarmonyOS ArkUI）
 *
 * 对齐安卓真源 `ImeCandidateStrip.kt`：
 * - 固定单行候选条（高度 36vp，chips 高 28vp、圆角 10、最小宽 42vp、左右内边距
 *   12vp、项间 2vp 间隔）；首项文字用 accent 高亮，其余用正文色。
 * - 按文本宽度估算动态占宽：经 T09 `estimateCandidateSlotWidth`（`ceil(文本宽) +
 *   24vp`，下限 42vp，再加 2vp 间隔）并用 T05 `ImeNaturalWidthCache` 缓存自然宽度。
 * - 左右分隔线：候选项右侧与候选区/展开槽之间各绘制 1vp 竖直发丝线
 *   （`palette.separator`）。
 * - 防闪烁：`ImeDisplayLease`（一显示 + 一延迟）与 `ImeExposureLease` 冻结候选
 *   集合；相同帧（同组合、标签、identity、singleChar、forget 存在位）静默刷新
 *   授权回调而不触发任何状态写入；新帧未到达前保留上一帧，绝不先清空。
 * - 右侧展开按钮：44vp 固定槽，Canvas 手绘 chevron / 收起 / 关闭联想（X）图标，
 *   禁用时 0.35 透明度；点击经 `onExpansionChanged` 回调宿主（T11/T16）。
 * - 英文候选长按 = 遗忘自定义词（AC-04）：`LongPressGesture` 经 identity 授权
 *   校验后调用 `forget`。
 * - 阻断态 / 交互禁用 / 过期候选不误提交；翻页后点击按最新数据解析（当前槽
 *   identity/label 校验 + 最新 grant 回调派发，旧标签不会提交旧字符）。
 * - preedit / hint / 快捷粘贴 chip 控件：空候选且 preedit 为空时展示 hint 或
 *   quick chip（粘贴 + 关闭），preedit 非空时按安卓 `updateHint` 隐藏。
 *
 * 纯 ArkTS 严格类型：数字色 0xAARRGGBB，绝不使用位运算；无 any/unknown。
 */

import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import { candidateSp } from './ImeMetricsModel';
import {
  IME_CANDIDATE_HORIZONTAL_PADDING_VP,
  IME_CANDIDATE_MIN_WIDTH_VP,
  IME_CANDIDATE_SLOT_GAP_VP,
  codePointCount,
  estimateCandidateSlotWidth
} from './ImeTextUtils';
import {
  ImeCandidateIdentity,
  ImeDisplayLease,
  ImeExposureLease,
  ImeNaturalWidthCache,
  ImeNaturalWidthKey,
  ImeUiCancelReason,
  ImeUiTrace,
  ImeUiTraceEvent
} from './ImeRenderGate';

/* ------------------------------------------------------------------ */
/* 几何 / 排版常量（安卓 dp → 鸿蒙 vp 1:1）                             */
/* ------------------------------------------------------------------ */

/** 候选条固定单行高度（安卓 minimumHeight dp(36)）。 */
export const IME_CANDIDATE_STRIP_HEIGHT_VP: number = 36;
/** 候选条左内边距（安卓 setPadding dp(10)）。 */
export const IME_CANDIDATE_STRIP_PADDING_START_VP: number = 10;
/** 候选条右内边距（安卓 setPadding dp(12)）。 */
export const IME_CANDIDATE_STRIP_PADDING_END_VP: number = 12;
/** 候选 chip 高度（36 - 上下各 4vp，安卓 rowTrack 子项 margin 4）。 */
export const IME_CANDIDATE_CELL_HEIGHT_VP: number = 28;
/** 候选 chip 圆角（安卓 dp(10)）。 */
export const IME_CANDIDATE_CELL_RADIUS_VP: number = 10;
/** 候选 chip 单侧水平内边距（安卓 dp(12)）。 */
export const IME_CANDIDATE_CELL_PADDING_H_VP: number = 12;
/** 候选间 / 主区与展开槽之间的竖直分隔线宽（vp）。 */
export const IME_CANDIDATE_DIVIDER_WIDTH_VP: number = 1;
/** 竖直分隔线高度（vp）。 */
export const IME_CANDIDATE_DIVIDER_HEIGHT_VP: number = 18;
/** 右侧展开按钮槽宽（安卓 dp(44) / 视觉复审槽宽 44）。 */
export const IME_CANDIDATE_EXPAND_WIDTH_VP: number = 44;
/** 展开 chevron 半宽（安卓 dpf(6f)）。 */
export const IME_CANDIDATE_CHEVRON_HALF_WIDTH_VP: number = 6;
/** 展开 chevron 半高（安卓 dpf(3.2f)）。 */
export const IME_CANDIDATE_CHEVRON_HALF_HEIGHT_VP: number = 3.2;
/** 展开 chevron 描边宽（安卓 dpf(2f)）。 */
export const IME_CANDIDATE_CHEVRON_STROKE_VP: number = 2;
/** 不可交互候选透明度（安卓 0.4）。 */
export const IME_CANDIDATE_DISABLED_ALPHA: number = 0.4;
/** 展开按钮禁用透明度（安卓 0.35）。 */
export const IME_CANDIDATE_EXPAND_DISABLED_ALPHA: number = 0.35;
/** 候选 chip 底色 alpha 字节（安卓 argb(110, key) ≈ 43%）。 */
export const IME_CANDIDATE_CHIP_ALPHA_BYTE: number = 110;
/** hint 字号（安卓 13f）。 */
export const IME_CANDIDATE_HINT_FONT_VP: number = 13;
/** 快捷粘贴 chip 主文案字号（安卓 13f）。 */
export const IME_CANDIDATE_CHIP_FONT_VP: number = 13;
/** 快捷粘贴 chip 关闭文案字号（安卓 11f）。 */
export const IME_CANDIDATE_CHIP_CLOSE_FONT_VP: number = 11;
/** 快捷粘贴 chip 圆角（安卓 dp(14)）。 */
export const IME_CANDIDATE_CHIP_RADIUS_VP: number = 14;
/** 快捷粘贴 chip 主文案最大宽（安卓 dp(220)）。 */
export const IME_CANDIDATE_CHIP_MAX_WIDTH_VP: number = 220;
/** 分页触发提前量（安卓 dp(120)）。 */
export const IME_CANDIDATE_PAGINATION_EDGE_VP: number = 120;
/** 长按遗忘延迟（与 T16 / 安卓默认 longPressTimeout 回退 500ms 一致）。 */
export const IME_CANDIDATE_LONG_PRESS_MS: number = 500;

/* ------------------------------------------------------------------ */
/* 纯工具函数                                                          */
/* ------------------------------------------------------------------ */

/** 用 alpha 字节替换 0xAARRGGBB 颜色透明度（全程算术，避免有符号位运算）。 */
function withAlphaByte(color: number, alphaByte: number): number {
  const value: number = Number.isFinite(color) ? Math.floor(color) : 0;
  const red: number = Math.floor(value / 65536) % 256;
  const green: number = Math.floor(value / 256) % 256;
  const blue: number = Math.floor(value) % 256;
  const alpha: number = Math.min(255, Math.max(0, Math.floor(alphaByte)));
  return alpha * 16777216 + red * 65536 + green * 256 + blue;
}

/** 将 0xAARRGGBB 数字色转为 Canvas 可用的 rgba() 字符串。 */
function candidateColorCss(color: number): string {
  const value: number = Number.isFinite(color) ? Math.floor(color) : 0;
  const alphaByte: number = Math.floor(value / 16777216) % 256;
  const red: number = Math.floor(value / 65536) % 256;
  const green: number = Math.floor(value / 256) % 256;
  const blue: number = Math.floor(value) % 256;
  const alpha: number = alphaByte / 255;
  return 'rgba(' + red.toString() + ', ' + green.toString() + ', ' + blue.toString() +
    ', ' + alpha.toFixed(3) + ')';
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

let candidateIdentitySequence: number = 0;

/* ------------------------------------------------------------------ */
/* 对外数据模型                                                        */
/* ------------------------------------------------------------------ */

/**
 * 单个候选（宿主构造并提交）。
 * - `eligible` 语义由 `authorized` 表达：false 不展示且不可点。
 * - `singleChar` 默认按 Unicode 码点数 == 1 计算（对齐安卓
 *   `label.codePointCount(0, label.length) == 1`）。
 * - `forget` 非空时该候选支持长按遗忘（AC-04，英文自定义词）。
 * - `identity` 区分同一标签的不同提交授权；未提供时生成稳定默认 identity。
 */
export class ImeCandidateItem {
  readonly label: string;
  readonly select: () => void;
  readonly forget: (() => void) | null;
  readonly identity: ImeCandidateIdentity;
  readonly singleChar: boolean;
  readonly authorized: boolean;

  constructor(
    label: string,
    select: () => void = (): void => {},
    forget: (() => void) | null = null,
    identity: ImeCandidateIdentity | null = null,
    singleChar: boolean | null = null,
    authorized: boolean = true
  ) {
    this.label = label;
    this.select = select;
    this.forget = forget;
    this.authorized = authorized;
    this.singleChar = singleChar !== null ? singleChar : codePointCount(label) === 1;
    if (identity !== null) {
      this.identity = identity;
    } else {
      candidateIdentitySequence++;
      const id: string = candidateIdentitySequence.toString();
      this.identity = new ImeCandidateIdentity(label, 'unknown', id, id);
    }
  }
}

/** 候选显示帧快照（显示租约的载荷）。 */
class ImeCandidateDisplay {
  readonly items: ImeCandidateItem[];
  readonly preedit: string;
  readonly hint: string | null;
  readonly composition: string;

  constructor(items: ImeCandidateItem[], preedit: string, hint: string | null, composition: string) {
    this.items = items.slice();
    this.preedit = preedit;
    this.hint = hint;
    this.composition = composition;
  }
}

/** 行内候选渲染单元（纯数据，不含回调，事件按 identity 回到最新 grant 解析）。 */
class ImeCandidateRowCell {
  readonly key: string;
  readonly index: number;
  readonly label: string;
  readonly presentationId: string;
  readonly contentKey: string;
  readonly singleChar: boolean;
  readonly forgettable: boolean;
  readonly primary: boolean;
  readonly authorized: boolean;
  readonly width: number;
  readonly slotWidth: number;

  constructor(
    key: string,
    index: number,
    label: string,
    presentationId: string,
    contentKey: string,
    singleChar: boolean,
    forgettable: boolean,
    primary: boolean,
    authorized: boolean,
    width: number,
    slotWidth: number
  ) {
    this.key = key;
    this.index = index;
    this.label = label;
    this.presentationId = presentationId;
    this.contentKey = contentKey;
    this.singleChar = singleChar;
    this.forgettable = forgettable;
    this.primary = primary;
    this.authorized = authorized;
    this.width = width;
    this.slotWidth = slotWidth;
  }
}

/* ------------------------------------------------------------------ */
/* 控制器（等价安卓命令式 API）                                          */
/* ------------------------------------------------------------------ */

/** 组件挂载到控制器时注册的回调集合。 */
export class ImeCandidateStripHandler {
  submit: (items: ImeCandidateItem[], preedit: string, emptyHint: string | null,
    composition: string, displayFrame: boolean) => void =
    (_items: ImeCandidateItem[], _preedit: string, _emptyHint: string | null,
      _composition: string, _displayFrame: boolean): void => {};
  setBlocked: (blocked: boolean) => void = (_blocked: boolean): void => {};
  setEmptyHint: (text: string) => void = (_text: string): void => {};
  setQuickChip: (label: string | null, onPaste: () => void, onDismiss: () => void) => void =
    (_label: string | null, _onPaste: () => void, _onDismiss: () => void): void => {};
  setPredictionDismiss: (action: (() => void) | null) => void =
    (_action: (() => void) | null): void => {};
  setPagination: (loader: (() => void) | null, source: string) => void =
    (_loader: (() => void) | null, _source: string): void => {};
  setRetryablePagination: (loader: ((done: () => void) => void) | null,
    source: string, expandedOnly: boolean) => void =
    (_loader: ((done: () => void) => void) | null, _source: string,
      _expandedOnly: boolean): void => {};
  closeExpanded: () => void = (): void => {};
  cancelInteractions: (reason: ImeUiCancelReason) => void =
    (_reason: ImeUiCancelReason): void => {};
  trimRenderCaches: () => void = (): void => {};
}

/** 宿主持有的候选条控制器；组件 aboutToAppear 时 attach，aboutToDisappear 时 detach。 */
export class ImeCandidateStripController {
  private handler: ImeCandidateStripHandler | null = null;

  attach(handler: ImeCandidateStripHandler): void {
    this.handler = handler;
  }

  detach(): void {
    this.handler = null;
  }

  submit(items: ImeCandidateItem[], preedit: string = '', emptyHint: string | null = null,
    composition: string = '', displayFrame: boolean = false): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.submit(items, preedit, emptyHint, composition, displayFrame);
    }
  }

  setBlocked(blocked: boolean): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setBlocked(blocked);
    }
  }

  setEmptyHint(text: string): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setEmptyHint(text);
    }
  }

  setQuickChip(label: string | null, onPaste: () => void = (): void => {},
    onDismiss: () => void = (): void => {}): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setQuickChip(label, onPaste, onDismiss);
    }
  }

  setPredictionDismiss(action: (() => void) | null): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setPredictionDismiss(action);
    }
  }

  setPagination(loader: (() => void) | null, source: string = ''): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setPagination(loader, source);
    }
  }

  setRetryablePagination(loader: ((done: () => void) => void) | null,
    source: string = '', expandedOnly: boolean = false): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.setRetryablePagination(loader, source, expandedOnly);
    }
  }

  closeExpanded(): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.closeExpanded();
    }
  }

  cancelInteractions(reason: ImeUiCancelReason = ImeUiCancelReason.EXPLICIT): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.cancelInteractions(reason);
    }
  }

  trimRenderCaches(): void {
    const handler: ImeCandidateStripHandler | null = this.handler;
    if (handler !== null) {
      handler.trimRenderCaches();
    }
  }
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeCandidateStrip {
  /** 语义调色板（T01）；默认亮色自包含。 */
  @Prop @Watch('handlePaletteChange') palette: ImePalette = resolveImePalette(false);
  /** 英文界面文案（无障碍描述）。 */
  @Prop english: boolean = false;
  /** 候选字号档（0 小 16 / 1 中 18.5 / 2 大 22，T02 candidateSp）。 */
  @Prop @Watch('handleCandidateGearChange') candidateGear: number = 1;
  /** 组合态标志（对齐安卓 composing；退出组合且无候选时清空单字过滤）。 */
  @Prop @Watch('handleComposingChange') composing: boolean = false;
  /** 受控阻断态（对齐安卓 setBlocked / isBlocked）。 */
  @Prop @Watch('handleBlockedChange') blocked: boolean = false;
  /** 受控展开态（与本地切换去重同步）。 */
  @Prop @Watch('handleExpandedPropChange') expanded: boolean = false;
  /** 显示字体族；空串回退系统默认（HarmonyOS Sans）。 */
  @Prop @Watch('handleFontFamilyChange') fontFamily: string = '';

  /** preedit 光标回调占位（对齐安卓构造参数，T20 负责胶囊光标）。 */
  onPreeditCursor: (position: number) => void = (_position: number): void => {};
  /** 展开状态变化回调（供 T11/T16 控制展开覆盖层显隐）。 */
  onExpansionChanged: (expanded: boolean) => void = (_expanded: boolean): void => {};
  /** 可选命令控制器（submit/setBlocked/setQuickChip/setPagination/...）。 */
  controller: ImeCandidateStripController | null = null;

  /* ---------------- 响应式渲染状态 ---------------- */

  @State private cells: ImeCandidateRowCell[] = [];
  @State private currentPreedit: string = '';
  @State private hintText: string = '';
  @State private quickChipText: string = '';
  @State private interactionDisabled: boolean = false;
  @State private blockedImperative: boolean = false;
  @State private expandedLocal: boolean = false;
  @State private predictionDismissActive: boolean = false;
  @State private pressedIndex: number = -1;
  @State private pressedPresentationId: string = '';

  /* ---------------- 租约 / 缓存 / 内部状态 ---------------- */

  private uiTrace: ImeUiTrace = new ImeUiTrace();
  private widthCache: ImeNaturalWidthCache = new ImeNaturalWidthCache(512, 256 * 1024);
  private displayLease: ImeDisplayLease<ImeCandidateDisplay> =
    new ImeDisplayLease<ImeCandidateDisplay>();
  private exposureLease: ImeExposureLease<ImeCandidateItem> =
    new ImeExposureLease<ImeCandidateItem>((value: ImeCandidateItem): ImeCandidateIdentity => value.identity);

  private queueDisplay: ImeCandidateDisplay | null = null;
  private renderPending: boolean = false;
  private exposureKey: string = '';
  private displayedItems: ImeCandidateItem[] = [];
  private grants: ImeCandidateItem[] = [];
  private emptyHintText: string = '';
  private quickChipPaste: (() => void) | null = null;
  private quickChipDismiss: (() => void) | null = null;
  private dismissPrediction: (() => void) | null = null;
  private loadMore: ((done: () => void) => void) | null = null;
  private expandedPageOnly: boolean = false;
  private paginationSource: string = '';
  private pageRequestActive: boolean = false;
  private singleCharOnly: boolean = false;
  private suppressClick: boolean = false;
  private pressedContentKey: string = '';
  private candidateScroller: Scroller = new Scroller();
  private scrollMounted: boolean = false;
  private viewportWidth: number = 0;
  private contentWidth: number = 0;
  private scrollOffset: number = 0;

  private expandContext: CanvasRenderingContext2D =
    new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private expandCanvasReady: boolean = false;
  private expandWidth: number = IME_CANDIDATE_EXPAND_WIDTH_VP;
  private expandHeight: number = IME_CANDIDATE_STRIP_HEIGHT_VP;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.widthCache = new ImeNaturalWidthCache(512, 256 * 1024, this.uiTrace);
    this.displayLease = new ImeDisplayLease<ImeCandidateDisplay>(this.uiTrace);
    this.expandedLocal = this.expanded === true;
    const controller: ImeCandidateStripController | null = this.controller;
    if (controller !== null) {
      const handler: ImeCandidateStripHandler = new ImeCandidateStripHandler();
      handler.submit = (items: ImeCandidateItem[], preedit: string, emptyHint: string | null,
        composition: string, displayFrame: boolean): void => {
        this.submit(items, preedit, emptyHint, composition, displayFrame);
      };
      handler.setBlocked = (blocked: boolean): void => {
        this.setBlocked(blocked);
      };
      handler.setEmptyHint = (text: string): void => {
        this.setEmptyHint(text);
      };
      handler.setQuickChip = (label: string | null, onPaste: () => void, onDismiss: () => void): void => {
        this.setQuickChip(label, onPaste, onDismiss);
      };
      handler.setPredictionDismiss = (action: (() => void) | null): void => {
        this.setPredictionDismiss(action);
      };
      handler.setPagination = (loader: (() => void) | null, source: string): void => {
        this.setPagination(loader, source);
      };
      handler.setRetryablePagination = (loader: ((done: () => void) => void) | null,
        source: string, expandedOnly: boolean): void => {
        this.setRetryablePagination(loader, source, expandedOnly);
      };
      handler.closeExpanded = (): void => {
        this.closeExpanded();
      };
      handler.cancelInteractions = (reason: ImeUiCancelReason): void => {
        this.cancelInteractions(reason);
      };
      handler.trimRenderCaches = (): void => {
        this.trimRenderCaches();
      };
      controller.attach(handler);
    }
  }

  aboutToDisappear(): void {
    const controller: ImeCandidateStripController | null = this.controller;
    if (controller !== null) {
      controller.detach();
    }
    this.scrollMounted = false;
    this.expandCanvasReady = false;
    const wasDisabled: boolean = this.interactionDisabled;
    this.cancelInteractions(ImeUiCancelReason.DETACHED);
    // 卸载取消手势，不保留宿主授权状态的副作用（对齐安卓 onDetachedFromWindow）。
    this.interactionDisabled = wasDisabled;
    this.widthCache.clear();
  }

  /* ---------------------------------------------------------------- */
  /* @Watch 属性变化                                                   */
  /* ---------------------------------------------------------------- */

  private handleCandidateGearChange(): void {
    this.widthCache.clear();
    this.rebuildCells();
    this.redrawExpand();
  }

  private handlePaletteChange(): void {
    this.redrawExpand();
  }

  private handleComposingChange(): void {
    if (!this.composing && this.displayedItems.length === 0) {
      this.singleCharOnly = false;
    }
    this.redrawExpand();
  }

  private handleBlockedChange(): void {
    if (this.blocked === true) {
      this.cancelInteractions(ImeUiCancelReason.EXPLICIT);
    } else {
      this.redrawExpand();
    }
  }

  private handleExpandedPropChange(): void {
    const next: boolean = this.expanded === true;
    if (this.expandedLocal === next) {
      return;
    }
    this.expandedLocal = next;
    this.redrawExpand();
  }

  private handleFontFamilyChange(): void {
    this.widthCache.clear();
    this.rebuildCells();
    this.redrawExpand();
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（对齐安卓 ImeCandidateStrip API）                         */
  /* ---------------------------------------------------------------- */

  /** 提交一帧候选；相同帧只刷新授权回调，不写状态（防闪烁）。 */
  submit(items: ImeCandidateItem[], preedit: string = '', emptyHint: string | null = null,
    composition: string = '', displayFrame: boolean = false): void {
    const frameComposition: string = composition.length > 0 ? composition : preedit;
    if (!this.displayLease.active && this.queueDisplay === null &&
      frameComposition === this.exposureKey &&
      this.unchangedDisplay(items, preedit, emptyHint)) {
      this.refreshItemGrants(items);
      return;
    }
    this.uiTrace.record(ImeUiTraceEvent.SNAPSHOT_OFFER);
    const display: ImeCandidateDisplay =
      new ImeCandidateDisplay(items, preedit, emptyHint, frameComposition);
    const next: ImeCandidateDisplay | null = this.displayLease.offer(display);
    if (next === null) {
      // 显示租约占用中（按下未抬起）：保留上一帧与已按下项，直到释放再应用。
      this.uiTrace.record(ImeUiTraceEvent.LEASE_DEFER);
      return;
    }
    this.applyDisplay(next, displayFrame);
  }

  /** 对齐安卓 setEmptyHint：空候选且无 preedit 时展示的空提示。 */
  setEmptyHint(text: string): void {
    if (this.emptyHintText === text) {
      return;
    }
    this.emptyHintText = text;
    this.hintText = text;
  }

  /** 对齐安卓 setQuickChip：空候选时展示的快捷粘贴 chip（label 空白视为隐藏）。 */
  setQuickChip(label: string | null, onPaste: () => void = (): void => {},
    onDismiss: () => void = (): void => {}): void {
    const normalized: string | null =
      label !== null && label.trim().length > 0 ? label : null;
    this.quickChipPaste = normalized !== null ? onPaste : null;
    this.quickChipDismiss = normalized !== null ? onDismiss : null;
    this.quickChipText = normalized !== null ? normalized : '';
  }

  /** 对齐安卓 setBlocked：阻断态取消交互并关闭展开。 */
  setBlocked(blocked: boolean): void {
    const next: boolean = blocked === true;
    if (this.blockedImperative === next) {
      return;
    }
    this.blockedImperative = next;
    if (next) {
      this.cancelInteractions(ImeUiCancelReason.EXPLICIT);
    } else {
      this.redrawExpand();
    }
  }

  /** 对齐安卓 setPredictionDismiss：展开按钮点击改为关闭联想（X 图标）。 */
  setPredictionDismiss(action: (() => void) | null): void {
    const had: boolean = this.dismissPrediction !== null;
    const has: boolean = action !== null;
    if (had === has) {
      return;
    }
    this.dismissPrediction = action;
    this.predictionDismissActive = has;
    if (has && this.expandedLocal) {
      this.setExpanded(false);
    }
    this.redrawExpand();
  }

  /** 对齐安卓 setPagination：简单分页加载器（完成后自动复位请求门禁）。 */
  setPagination(loader: (() => void) | null, source: string = ''): void {
    if (loader === null) {
      this.setRetryablePagination(null, source, false);
      return;
    }
    const invoke: () => void = loader;
    this.setRetryablePagination((done: () => void): void => {
      invoke();
      done();
    }, source, false);
  }

  /** 对齐安卓 setRetryablePagination：可重试加载器（完成回调由宿主触发）。 */
  setRetryablePagination(loader: ((done: () => void) => void) | null,
    source: string = '', expandedOnly: boolean = false): void {
    this.loadMore = null;
    this.expandedPageOnly = expandedOnly;
    if (this.paginationSource !== source) {
      this.paginationSource = source;
      if (!this.displayLease.active) {
        this.resetScrollToStart();
      }
    }
    this.loadMore = loader;
    this.pageRequestActive = false;
  }

  /** 展开过滤当前是否仅单字（对齐安卓 singleCharOnly 状态）。 */
  singleCharFilter(): boolean {
    return this.singleCharOnly;
  }

  /** 对齐安卓 closeExpanded：收起候选展开。 */
  closeExpanded(): void {
    this.setExpanded(false);
  }

  /** 对齐安卓 cancelInteractions：取消按下态、租约与展开，阻断后续误提交。 */
  cancelInteractions(reason: ImeUiCancelReason = ImeUiCancelReason.EXPLICIT): void {
    this.uiTrace.cancel(reason);
    if (reason === ImeUiCancelReason.GEOMETRY) {
      this.releaseDisplay();
    } else {
      this.displayLease.cancel();
    }
    this.setExpanded(false);
    this.pressedIndex = -1;
    this.pressedPresentationId = '';
    this.pressedContentKey = '';
    this.suppressClick = false;
    if (reason !== ImeUiCancelReason.GEOMETRY) {
      this.interactionDisabled = true;
    }
    this.redrawExpand();
  }

  /** 对齐安卓 trimRenderCaches：清空自然宽度缓存并重建行（租约占用时不重建）。 */
  trimRenderCaches(): void {
    this.widthCache.clear();
    if (this.displayLease.active) {
      return;
    }
    this.rebuildCells();
    this.uiTrace.record(ImeUiTraceEvent.CACHE_CLEAR);
  }

  /* ---------------------------------------------------------------- */
  /* 显示租约与帧应用                                                   */
  /* ---------------------------------------------------------------- */

  private applyDisplay(display: ImeCandidateDisplay, _displayFrame: boolean): void {
    if (this.queueDisplay !== null) {
      this.uiTrace.record(ImeUiTraceEvent.SNAPSHOT_REPLACED);
    }
    this.queueDisplay = display;
    this.renderQueued();
  }

  private renderQueued(): void {
    if (this.renderPending) {
      return;
    }
    this.renderPending = true;
    let processed: boolean = false;
    try {
      let guard: number = 0;
      while (this.queueDisplay !== null && guard < 4) {
        const next: ImeCandidateDisplay | null = this.queueDisplay;
        this.queueDisplay = null;
        guard++;
        if (next === null) {
          break;
        }
        if (this.displayLease.active) {
          this.displayLease.offer(next);
          break;
        }
        this.applyDisplayNow(next);
        processed = true;
      }
    } finally {
      this.renderPending = false;
    }
    if (processed) {
      this.loadNearEnd(false);
    }
  }

  private applyDisplayNow(next: ImeCandidateDisplay): void {
    this.uiTrace.record(ImeUiTraceEvent.SNAPSHOT_APPLY);
    if (this.exposureKey !== next.composition) {
      this.resetScrollToStart();
    }
    this.exposureKey = next.composition;
    const authorized: ImeCandidateItem[] = [];
    for (let i: number = 0; i < next.items.length; i++) {
      const item: ImeCandidateItem = next.items[i];
      if (item.authorized) {
        authorized.push(item);
      }
    }
    this.displayedItems = this.exposureLease.offer(
      next.composition,
      authorized,
      (_value: ImeCandidateItem): ImeCandidateItem | null => null
    );
    this.grants = this.displayedItems.slice();
    this.currentPreedit = next.preedit;
    if (next.hint !== null) {
      this.emptyHintText = next.hint;
      this.hintText = next.hint;
    }
    this.interactionDisabled = false;
    if (!this.composing && this.displayedItems.length === 0) {
      this.singleCharOnly = false;
    }
    this.rebuildCells();
  }

  private releaseDisplay(): void {
    const released: ImeCandidateDisplay | null = this.displayLease.release();
    if (released !== null) {
      this.applyDisplay(released, true);
      this.uiTrace.record(ImeUiTraceEvent.LEASE_APPLY);
    }
  }

  private unchangedDisplay(nextItems: ImeCandidateItem[], nextPreedit: string,
    nextHint: string | null): boolean {
    if (this.currentPreedit !== nextPreedit) {
      return false;
    }
    if (nextHint !== null && this.emptyHintText !== nextHint) {
      return false;
    }
    const incoming: ImeCandidateItem[] = [];
    for (let i: number = 0; i < nextItems.length; i++) {
      if (nextItems[i].authorized) {
        incoming.push(nextItems[i]);
      }
    }
    if (this.displayedItems.length !== incoming.length) {
      return false;
    }
    for (let i: number = 0; i < this.displayedItems.length; i++) {
      const shown: ImeCandidateItem = this.displayedItems[i];
      const candidate: ImeCandidateItem = incoming[i];
      if (shown.label !== candidate.label ||
        !shown.identity.equals(candidate.identity) ||
        shown.singleChar !== candidate.singleChar ||
        (shown.forget !== null) !== (candidate.forget !== null)) {
        return false;
      }
    }
    return true;
  }

  private refreshItemGrants(nextItems: ImeCandidateItem[]): void {
    const incoming: ImeCandidateItem[] = [];
    for (let i: number = 0; i < nextItems.length; i++) {
      if (nextItems[i].authorized) {
        incoming.push(nextItems[i]);
      }
    }
    this.displayedItems = this.exposureLease.offer(
      this.exposureKey,
      incoming,
      (_value: ImeCandidateItem): ImeCandidateItem | null => null
    );
    this.grants = this.displayedItems.slice();
  }

  /* ---------------------------------------------------------------- */
  /* 触摸租约（按下冻结当前帧，抬起后应用延迟帧）                         */
  /* ---------------------------------------------------------------- */

  private dispatchLeaseDown(): void {
    this.releaseDisplay();
    if (this.queueDisplay !== null) {
      this.renderQueued();
    }
    this.displayLease.begin();
    this.uiTrace.record(ImeUiTraceEvent.TOUCH_DOWN);
  }

  private dispatchLeaseUp(up: boolean): void {
    this.uiTrace.record(up ? ImeUiTraceEvent.TOUCH_UP : ImeUiTraceEvent.TOUCH_CANCEL);
    this.pressedIndex = -1;
    this.pressedPresentationId = '';
    this.pressedContentKey = '';
    this.releaseDisplay();
    this.loadNearEnd(false);
  }

  private handleCellTouch(cell: ImeCandidateRowCell, event: TouchEvent): void {
    if (this.isBlocked() || this.interactionDisabled) {
      return;
    }
    if (event.type === TouchType.Down) {
      this.suppressClick = false;
      this.pressedIndex = cell.index;
      this.pressedPresentationId = cell.presentationId;
      this.pressedContentKey = cell.contentKey;
      this.dispatchLeaseDown();
    } else if (event.type === TouchType.Up) {
      this.dispatchLeaseUp(true);
    } else if (event.type === TouchType.Cancel) {
      this.dispatchLeaseUp(false);
    }
  }

  /* ---------------------------------------------------------------- */
  /* 候选点击 / 长按遗忘（按最新 grant 派发）                            */
  /* ---------------------------------------------------------------- */

  private sameGrantSlot(a: ImeCandidateIdentity, b: ImeCandidateIdentity): boolean {
    return a.source === b.source &&
      a.presentationId === b.presentationId &&
      a.contentKey === b.contentKey;
  }

  private currentItemForCell(cell: ImeCandidateRowCell): ImeCandidateItem | null {
    if (cell.index < 0 || cell.index >= this.displayedItems.length) {
      return null;
    }
    const item: ImeCandidateItem = this.displayedItems[cell.index];
    if (!item.authorized) {
      return null;
    }
    if (item.label !== cell.label ||
      item.identity.presentationId !== cell.presentationId ||
      item.identity.contentKey !== cell.contentKey) {
      return null;
    }
    return item;
  }

  private currentGrant(pressed: ImeCandidateItem): ImeCandidateItem | null {
    if (!pressed.authorized) {
      return null;
    }
    const pending: ImeCandidateDisplay | null = this.displayLease.pending;
    if (pending !== null) {
      if (pending.composition !== this.exposureKey) {
        return null;
      }
      for (let i: number = 0; i < pending.items.length; i++) {
        const candidate: ImeCandidateItem = pending.items[i];
        if (candidate.authorized && this.sameGrantSlot(candidate.identity, pressed.identity)) {
          return candidate;
        }
      }
      return null;
    }
    for (let i: number = 0; i < this.grants.length; i++) {
      const candidate: ImeCandidateItem = this.grants[i];
      if (candidate.authorized && this.sameGrantSlot(candidate.identity, pressed.identity)) {
        return candidate;
      }
    }
    return pressed;
  }

  private handleCellSelect(cell: ImeCandidateRowCell): void {
    if (this.suppressClick) {
      this.suppressClick = false;
      return;
    }
    if (!this.cellEnabled(cell)) {
      return;
    }
    const item: ImeCandidateItem | null = this.currentItemForCell(cell);
    if (item === null) {
      return;
    }
    const grant: ImeCandidateItem | null = this.currentGrant(item);
    if (grant === null) {
      return;
    }
    grant.select();
  }

  private handleCellForget(cell: ImeCandidateRowCell): void {
    if (!this.cellEnabled(cell)) {
      return;
    }
    const item: ImeCandidateItem | null = this.currentItemForCell(cell);
    if (item === null) {
      return;
    }
    const grant: ImeCandidateItem | null = this.currentGrant(item);
    if (grant === null || grant.forget === null) {
      return;
    }
    this.suppressClick = true;
    const forget: () => void = grant.forget;
    forget();
  }

  /* ---------------------------------------------------------------- */
  /* 展开按钮                                                          */
  /* ---------------------------------------------------------------- */

  private expandEnabled(): boolean {
    return this.cells.length > 0 && !this.isBlocked() && !this.interactionDisabled;
  }

  private handleExpandTap(): void {
    if (this.isBlocked() || this.interactionDisabled) {
      return;
    }
    const dismiss: (() => void) | null = this.dismissPrediction;
    if (dismiss !== null) {
      dismiss();
      return;
    }
    if (this.cells.length === 0) {
      return;
    }
    this.setExpanded(!this.expandedLocal);
  }

  private setExpanded(show: boolean): void {
    const wanted: boolean = show && !this.isBlocked() &&
      !this.interactionDisabled && this.cells.length > 0;
    if (wanted === this.expandedLocal) {
      return;
    }
    this.expandedLocal = wanted;
    this.redrawExpand();
    this.onExpansionChanged(wanted);
  }

  private expandDescription(): string {
    if (this.predictionDismissActive) {
      return this.english ? 'Dismiss suggestion' : '关闭联想';
    }
    if (this.english) {
      return this.expandedLocal ? 'Collapse candidates' : 'Expand candidates';
    }
    return this.expandedLocal ? '收起候选' : '展开候选';
  }

  private redrawExpand(): void {
    if (!this.expandCanvasReady) {
      return;
    }
    const width: number = this.expandWidth;
    const height: number = this.expandHeight;
    if (!(width > 0) || !(height > 0)) {
      return;
    }
    const ctx: CanvasRenderingContext2D = this.expandContext;
    ctx.clearRect(0, 0, width, height);
    const enabled: boolean = this.expandEnabled();
    const color: number = enabled ? this.palette.secondaryText : this.palette.separator;
    ctx.strokeStyle = candidateColorCss(color);
    ctx.lineWidth = IME_CANDIDATE_CHEVRON_STROKE_VP;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    const cx: number = width / 2;
    const cy: number = height / 2;
    const halfW: number = IME_CANDIDATE_CHEVRON_HALF_WIDTH_VP;
    const halfH: number = IME_CANDIDATE_CHEVRON_HALF_HEIGHT_VP;
    ctx.beginPath();
    if (this.predictionDismissActive) {
      ctx.moveTo(cx - halfW, cy - halfW);
      ctx.lineTo(cx + halfW, cy + halfW);
      ctx.moveTo(cx + halfW, cy - halfW);
      ctx.lineTo(cx - halfW, cy + halfW);
    } else if (this.expandedLocal) {
      ctx.moveTo(cx - halfW, cy + halfH);
      ctx.lineTo(cx, cy - halfH);
      ctx.lineTo(cx + halfW, cy + halfH);
    } else {
      ctx.moveTo(cx - halfW, cy - halfH);
      ctx.lineTo(cx, cy + halfH);
      ctx.lineTo(cx + halfW, cy - halfH);
    }
    ctx.stroke();
  }

  /* ---------------------------------------------------------------- */
  /* 分页                                                              */
  /* ---------------------------------------------------------------- */

  private loadNearEnd(force: boolean = false): void {
    if (!this.expandedLocal && (this.displayLease.active || this.expandedPageOnly)) {
      return;
    }
    if (this.renderPending || !this.scrollMounted || this.isBlocked() ||
      this.interactionDisabled || this.pageRequestActive || this.displayedItems.length === 0) {
      return;
    }
    const loader: ((done: () => void) => void) | null = this.loadMore;
    if (loader === null) {
      return;
    }
    let trigger: boolean = force;
    if (!trigger) {
      if (!(this.viewportWidth > 0)) {
        return;
      }
      const remaining: number = this.contentWidth - this.scrollOffset - this.viewportWidth;
      trigger = remaining <= IME_CANDIDATE_PAGINATION_EDGE_VP;
    }
    if (!trigger) {
      return;
    }
    this.pageRequestActive = true;
    loader((): void => {
      this.pageRequestActive = false;
    });
  }

  private resetScrollToStart(): void {
    this.scrollOffset = 0;
    if (this.scrollMounted) {
      const options: ScrollOptions = { xOffset: 0, yOffset: 0, animation: false };
      this.candidateScroller.scrollTo(options);
    }
  }

  /* ---------------------------------------------------------------- */
  /* 行几何 / 状态映射                                                  */
  /* ---------------------------------------------------------------- */

  private isBlocked(): boolean {
    return this.blocked === true || this.blockedImperative === true;
  }

  private canInteract(): boolean {
    return !this.isBlocked() && !this.interactionDisabled;
  }

  private labelFamily(): string {
    return this.fontFamily.length > 0 ? this.fontFamily : 'HarmonyOS Sans';
  }

  private measureSlotWidth(label: string, fontSize: number): number {
    const key: ImeNaturalWidthKey = new ImeNaturalWidthKey(
      label,
      this.labelFamily(),
      fontSize,
      1,
      0,
      0,
      '',
      null,
      0,
      0
    );
    return this.widthCache.width(key, (): number => {
      return estimateCandidateSlotWidth(
        label,
        fontSize,
        IME_CANDIDATE_HORIZONTAL_PADDING_VP,
        IME_CANDIDATE_MIN_WIDTH_VP,
        IME_CANDIDATE_SLOT_GAP_VP
      );
    });
  }

  private rebuildCells(): void {
    const fontSize: number = candidateSp(this.candidateGear);
    const cells: ImeCandidateRowCell[] = [];
    let contentWidth: number = 0;
    for (let i: number = 0; i < this.displayedItems.length; i++) {
      const item: ImeCandidateItem = this.displayedItems[i];
      if (!item.authorized) {
        continue;
      }
      const slotBase: number = this.measureSlotWidth(item.label, fontSize);
      const chipWidth: number = Math.max(
        IME_CANDIDATE_MIN_WIDTH_VP,
        slotBase - IME_CANDIDATE_SLOT_GAP_VP
      );
      const slotWidth: number = slotBase + IME_CANDIDATE_DIVIDER_WIDTH_VP;
      const key: string = i.toString() + ':' +
        item.identity.presentationId + ':' +
        item.identity.contentKey + ':' +
        item.label + ':' + fontSize.toString();
      cells.push(new ImeCandidateRowCell(
        key,
        i,
        item.label,
        item.identity.presentationId,
        item.identity.contentKey,
        item.singleChar,
        item.forget !== null,
        i === 0,
        item.authorized,
        chipWidth,
        slotWidth
      ));
      contentWidth += slotWidth;
    }
    this.cells = cells;
    this.contentWidth = contentWidth;
    this.redrawExpand();
  }

  private cellEnabled(cell: ImeCandidateRowCell): boolean {
    return !this.isBlocked() && !this.interactionDisabled && cell.authorized;
  }

  private cellBackground(cell: ImeCandidateRowCell): number {
    const enabled: boolean = this.cellEnabled(cell);
    if (enabled && this.pressedIndex === cell.index &&
      this.pressedPresentationId === cell.presentationId &&
      this.pressedContentKey === cell.contentKey) {
      return this.palette.pressed;
    }
    return withAlphaByte(this.palette.key, IME_CANDIDATE_CHIP_ALPHA_BYTE);
  }

  private showingEmpty(): boolean {
    return this.cells.length === 0 && this.currentPreedit.length === 0;
  }

  private defaultHint(): string {
    return '';
  }

  private displayHint(): string {
    return this.hintText.length > 0 ? this.hintText : this.defaultHint();
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  candidateCell(cell: ImeCandidateRowCell) {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Text(cell.label)
          .fontSize(candidateSp(this.candidateGear))
          .fontFamily(this.labelFamily())
          .fontColor(cell.primary ? this.palette.accent : this.palette.text)
          .fontWeight(FontWeight.Normal)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Center)
          .width('100%')
      }
      .width(cell.width)
      .height(IME_CANDIDATE_CELL_HEIGHT_VP)
      .padding({
        left: IME_CANDIDATE_CELL_PADDING_H_VP,
        right: IME_CANDIDATE_CELL_PADDING_H_VP
      })
      .backgroundColor(this.cellBackground(cell))
      .borderRadius(IME_CANDIDATE_CELL_RADIUS_VP)
      .stateEffect(false)
      .focusable(true)
      .enabled(this.cellEnabled(cell))
      .opacity(this.cellEnabled(cell) ? 1 : IME_CANDIDATE_DISABLED_ALPHA)
      .id('ime-cand-' + cell.index.toString())
      .accessibilityText(cell.label)
      .onTouch((event: TouchEvent) => {
        this.handleCellTouch(cell, event);
      })
      .onClick(() => {
        this.handleCellSelect(cell);
      })
      .gesture(
        LongPressGesture({ repeat: false, fingers: 1, duration: IME_CANDIDATE_LONG_PRESS_MS })
          .onAction((_event: GestureEvent) => {
            this.handleCellForget(cell);
          })
      )

      Divider()
        .vertical(true)
        .width(IME_CANDIDATE_DIVIDER_WIDTH_VP)
        .height(IME_CANDIDATE_DIVIDER_HEIGHT_VP)
        .strokeWidth(IME_CANDIDATE_DIVIDER_WIDTH_VP)
        .color(this.palette.separator)
        .margin({ left: 1, right: 1 })
    }
    .width(cell.slotWidth)
    .height(IME_CANDIDATE_STRIP_HEIGHT_VP)
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  hintView() {
    Text(this.displayHint())
      .fontSize(IME_CANDIDATE_HINT_FONT_VP)
      .fontFamily(this.labelFamily())
      .fontColor(this.palette.secondaryText)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .padding({ left: 10, right: 10 })
      .id('ime-cand-hint')
      .accessibilityText(this.displayHint())
  }

  @Builder
  quickChipView() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Text(this.quickChipText)
          .fontSize(IME_CANDIDATE_CHIP_FONT_VP)
          .fontFamily(this.labelFamily())
          .fontWeight(FontWeight.Bold)
          .fontColor(this.palette.accent)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Start)
      }
      .height(IME_CANDIDATE_CELL_HEIGHT_VP)
      .constraintSize({ maxWidth: IME_CANDIDATE_CHIP_MAX_WIDTH_VP })
      .padding({ left: 10, right: 4 })
      .backgroundColor(Color.Transparent)
      .stateEffect(false)
      .focusable(true)
      .enabled(this.canInteract())
      .id('ime-cand-quick-chip')
      .accessibilityText(this.quickChipText)
      .onClick(() => {
        if (!this.canInteract()) {
          return;
        }
        const paste: (() => void) | null = this.quickChipPaste;
        if (paste !== null) {
          paste();
        }
      })

      Button({ type: ButtonType.Normal }) {
        Text('✕')
          .fontSize(IME_CANDIDATE_CHIP_CLOSE_FONT_VP)
          .fontColor(this.palette.secondaryText)
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .height(IME_CANDIDATE_CELL_HEIGHT_VP)
      .padding({ left: 8, right: 6 })
      .backgroundColor(Color.Transparent)
      .stateEffect(false)
      .focusable(true)
      .enabled(this.canInteract())
      .accessibilityText(this.english ? 'Dismiss suggestion' : '关闭快捷粘贴')
      .onClick(() => {
        if (!this.canInteract()) {
          return;
        }
        const dismiss: (() => void) | null = this.quickChipDismiss;
        if (dismiss !== null) {
          dismiss();
        }
      })
    }
    .height(IME_CANDIDATE_CELL_HEIGHT_VP)
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.auxiliary)
    .borderRadius(IME_CANDIDATE_CHIP_RADIUS_VP)
    .clip(true)
    .opacity(this.canInteract() ? 1 : IME_CANDIDATE_DISABLED_ALPHA)
  }

  @Builder
  expandButton() {
    Canvas(this.expandContext)
      .width(IME_CANDIDATE_EXPAND_WIDTH_VP)
      .height(IME_CANDIDATE_STRIP_HEIGHT_VP)
      .enabled(this.expandEnabled())
      .opacity(this.expandEnabled() ? 1 : IME_CANDIDATE_EXPAND_DISABLED_ALPHA)
      .focusable(true)
      .id('ime-cand-expand')
      .accessibilityText(this.expandDescription())
      .onReady(() => {
        this.expandCanvasReady = true;
        this.redrawExpand();
      })
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const width: number = parseVpLength(newValue.width);
        const height: number = parseVpLength(newValue.height);
        if (width > 0) {
          this.expandWidth = width;
        }
        if (height > 0) {
          this.expandHeight = height;
        }
        this.redrawExpand();
      })
      .onClick(() => {
        this.handleExpandTap();
      })
  }

  build() {
    Row() {
      Scroll(this.candidateScroller) {
        Row() {
          if (this.showingEmpty()) {
            if (this.quickChipText.length > 0) {
              this.quickChipView()
            } else if (this.displayHint().length > 0) {
              this.hintView()
            }
          } else {
            ForEach(this.cells, (cell: ImeCandidateRowCell) => {
              this.candidateCell(cell)
            }, (cell: ImeCandidateRowCell) => cell.key)
          }
        }
        .height(IME_CANDIDATE_STRIP_HEIGHT_VP)
        .alignItems(VerticalAlign.Center)
      }
      .layoutWeight(1)
      .height(IME_CANDIDATE_STRIP_HEIGHT_VP)
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.None)
      .clip(true)
      .id('ime-candidate-horizontal-scroll')
      .onAppear(() => {
        this.scrollMounted = true;
        this.loadNearEnd(false);
      })
      .onDisAppear(() => {
        this.scrollMounted = false;
      })
      .onScroll((xOffset: number, _yOffset: number) => {
        this.scrollOffset = Number.isFinite(xOffset) ? xOffset : 0;
        this.loadNearEnd(false);
      })
      .onScrollStop(() => {
        this.loadNearEnd(false);
      })
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        const width: number = parseVpLength(newValue.width);
        if (width > 0) {
          this.viewportWidth = width;
          this.loadNearEnd(false);
        }
      })

      Divider()
        .vertical(true)
        .width(IME_CANDIDATE_DIVIDER_WIDTH_VP)
        .height(IME_CANDIDATE_DIVIDER_HEIGHT_VP)
        .strokeWidth(IME_CANDIDATE_DIVIDER_WIDTH_VP)
        .color(this.palette.separator)

      this.expandButton()
    }
    .width('100%')
    .height(IME_CANDIDATE_STRIP_HEIGHT_VP)
    .padding({
      left: IME_CANDIDATE_STRIP_PADDING_START_VP,
      right: IME_CANDIDATE_STRIP_PADDING_END_VP
    })
    .alignItems(VerticalAlign.Center)
    .backgroundColor(Color.Transparent)
    .clip(true)
    .id('ime-candidate-strip')
  }
}

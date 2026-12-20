/**
 * ImeStrokePanel —— T28 笔画面板（HarmonyOS ArkUI 全新实现）
 *
 * 对齐安卓真源 `ImeStrokePanel.kt`（dp → vp 1:1）与 `StrokeInputController.kt`
 * （组合/查询/学习/提交/装配由宿主负责；本组件只做面板与逐键交互）：
 * - 三几何 `Geometry = STROKE / NUMBER / SYMBOL`：
 *   · STROKE 五列盘（rowSpan 合并格由 T19 ImeKeyGrid FiveColumn 承载）：
 *     行 1 一丨丿丶乛（数字 + 字形双行标签，命令 h/s/p/n/z）；
 *     行 2 通配(*)/分词/：/清空/⌫；行 3 固定标点 ，。？！+ 回车 rowSpan=2
 *     （accent 绿）；行 4 符号/中英/空格/123（回车占下半）。
 *   · NUMBER 5 列 × 4 行：@123 / :456 / ,789 / +0.，尾部 退格/回车/语音/
 *     符号(toggle_symbols)/返回(back)。
 *   · SYMBOL 5 列 × 4 行：3×4 符号页 + 第 5 列 退格/回车/语音；第 4 行
 *     ▲ / 页码指示（pageIndicatorText）/ ▼ / 数字(toggle_symbols) / 返回。
 * - 命令字符串与安卓一致：h/s/p/n/z/* /segment/clear/backspace/enter/
 *   symbols/numbers/voice/voice_hold/toggle_symbols/back/prev/next。
 * - 顶部 54vp 工具条：宿主头部槽（@BuilderParam header）+ 候选条覆盖行
 *   （笔画预览 17sp accent 左侧截断 + T15 ImeCandidateStrip + ✕ 清除 38vp）；
 *   无候选且无 preedit 时隐藏候选行露出头部（对齐 Android syncToolbarState）。
 * - 复用 T15 候选条：每次 refreshStrip 重建 ImeCandidateItem 闭包（同标签
 *   控件但始终更新回调），由 T15 的租约/曝光门禁保证旧候选不误提交；
 *   本组件再用 selectionEpoch 校验点击时帧一致性。
 * - 展开覆盖：`setExpandedOverlay/closeExpandedOverlay`；展开时在 bodyHost
 *   顶层渲染 T16 `ImeExpandedOverlay`（仅覆盖键盘区，不改面板总高）。
 * - 符号页指示：`pageIndicatorText(page, pageCount)` 纯函数 + 第 4 行第 2 列
 *   居中文本覆盖（不拦截触摸）。
 * - 语言键（中/英）：长按或上滑 → `onShowModePopup()`（T32 回调注入）；
 *   轻点 → `onKeyboardChoice('english')`。空格键：长按 → `voice_hold`；
 *   上滑 → 文本 `0`；轻点 → `space`。语音键/数字页符号键长按或上滑 →
 *   模式弹窗。数字/符号页退格长按连发（T04 InteractionPolicy 30–200ms）。
 * - 繁简切换：`render(... traditional ...)` 透传并保存，实际输出字符转换由宿主
 *   （`outputScript`）负责，面板不自行转换候选/提交文本。
 * - blocked 态：T19 键网格整盘禁用并 α0.4；清除键/候选条同步禁用置灰；
 *   进入 blocked 取消全部交互、关闭展开覆盖并通知宿主收起模式弹窗。
 *
 * ArkTS 类型安全：全部显式类型；无 any/unknown、无位运算、无存储/引擎依赖；
 * 颜色为 T01 无符号 0xAARRGGBB 数值；仅依赖 T01/T03/T04/T09/T15/T16/T19。
 */

import {
  ImeKeyAction,
  ImeKeySpec,
  ImeKeyboardForm,
  ImeKeyboardLayer
} from './ImeKeyboardModel';
import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import {
  ImeKeyGrid,
  ImeKeyGridMode,
  ImeKeyGridTouchSample,
  ImeKeyTouchPhase,
  ImeFiveColumnSlot
} from './ImeKeyGrid';
import {
  ImeCandidateItem,
  ImeCandidateStrip,
  ImeCandidateStripController
} from './ImeCandidateStrip';
import { ImeCandidateIdentity } from './ImeRenderGate';
import {
  ImeExpandedCandidate,
  ImeExpandedOverlay
} from './ImeExpandedOverlay';
import { InteractionPolicy } from './ImeGestureModel';
import { estimateTextWidth } from './ImeTextUtils';
import { IME_KEY_FONT_DEFAULT_SIZE } from './ImeMetricsModel';

/* ------------------------------------------------------------------ */
/* 几何 / 行为常量（安卓 dp → 鸿蒙 vp 1:1）                            */
/* ------------------------------------------------------------------ */

/** 顶部工具条总高（Android `LayoutParams(MATCH_PARENT, dp(54))`）。 */
export const IME_STROKE_STRIP_HEIGHT_VP: number = 54;
/** 顶部工具条与键盘区分隔线高（Android `dp(1)`）。 */
export const IME_STROKE_DIVIDER_HEIGHT_VP: number = 1;
/** 面板内边距（Android `setPadding(dp(4), dp(4), dp(4), dp(4))`）。 */
export const IME_STROKE_PANEL_PADDING_VP: number = 4;
/** 笔画预览字号（Android `textSize = 17f`）。 */
export const IME_STROKE_PREVIEW_FONT_VP: number = 17;
/** 清除编码键槽宽（Android `LayoutParams(dp(38), MATCH_PARENT)`）。 */
export const IME_STROKE_CLEAR_WIDTH_VP: number = 38;
/** 清除编码键字号（Android `textSize = 15f`）。 */
export const IME_STROKE_CLEAR_FONT_VP: number = 15;
/** 预览/候选条水平权重（Android 预览 .52f，候选条 1f）。 */
export const IME_STROKE_PREVIEW_WEIGHT: number = 52;
/** 候选条水平权重。 */
export const IME_STROKE_STRIP_WEIGHT: number = 100;
/** 五列盘列数（Android ImeFiveColumnBoard）。 */
export const IME_STROKE_COLUMN_COUNT: number = 5;
/** 五列盘行数（Android ImeFiveColumnBoard）。 */
export const IME_STROKE_ROW_COUNT: number = 4;
/** 语言键长按默认延迟（Android `ViewConfiguration.getLongPressTimeout()` 回退）。 */
export const IME_STROKE_LANGUAGE_HOLD_MS_DEFAULT: number = 500;
/** 语言键长按延迟下限（Android `coerceIn(200, 1000)`）。 */
export const IME_STROKE_LANGUAGE_HOLD_MS_MIN: number = 200;
/** 语言键长按延迟上限。 */
export const IME_STROKE_LANGUAGE_HOLD_MS_MAX: number = 1000;
/** 空格长按语音默认延迟（Android `spaceVoiceHoldMs` 回退 500ms）。 */
export const IME_STROKE_VOICE_HOLD_MS_DEFAULT: number = 500;
/** 数字/符号页退格连发前长按延迟（Android 命令键默认 holdDelayMs）。 */
export const IME_STROKE_BACKSPACE_HOLD_MS: number = 500;
/** 上滑手势触发阈值（vp；对齐 Android `max(touchSlop, dp(10))`）。 */
export const IME_STROKE_SWIPE_UP_VP: number = 10;
/** 上滑方向比（对齐 Android `abs(dy) > abs(dx) * 0.55`）。 */
export const IME_STROKE_SWIPE_RATIO: number = 0.55;
/** 阻断态透明度（Android `alpha = 0.45f`）。 */
export const IME_STROKE_BLOCKED_ALPHA: number = 0.45;
/** 符号页指示字号（Android `textSize = 13f`）。 */
export const IME_STROKE_PAGE_FONT_VP: number = 13;
/** 固定标点（Android `fixedMarks = listOf("，", "。", "？", "！")`）。 */
export const IME_STROKE_FIXED_MARKS: string[] = ['，', '。', '？', '！'];

/** 输入模式几何（对齐 Android `ImeStrokePanel.Geometry`）。 */
export enum ImeStrokeGeometry {
  STROKE = 'stroke',
  NUMBER = 'number',
  SYMBOL = 'symbol'
}

/** 按键附加手势类别（由原始触摸样本解析，不依赖 ArkUI 手势识别器）。 */
export enum ImeStrokeGesture {
  NONE = 0,
  /** 中/英：长按或上滑打开模式弹窗。 */
  LANGUAGE = 1,
  /** 空格：长按 voice_hold，上滑提交 0。 */
  SPACE = 2,
  /** 语音/数字页符号：长按或上滑打开模式弹窗。 */
  VOICE_POPUP = 3,
  /** 数字/符号页退格：长按连发。 */
  BACKSPACE_REPEAT = 4
}

/* ------------------------------------------------------------------ */
/* 对外数据模型                                                        */
/* ------------------------------------------------------------------ */

/** 单个笔画候选（对齐 Android `ImeStrokePanel.Candidate(label, select)`）。 */
export class ImeStrokeCandidate {
  readonly label: string;
  readonly select: () => void;

  constructor(label: string, select: () => void = (): void => {}) {
    this.label = label;
    this.select = select;
  }
}

/* ------------------------------------------------------------------ */
/* 纯工具函数                                                          */
/* ------------------------------------------------------------------ */

/** 三几何解析（symbolMode 优先于 numberMode，对齐 Android render）。 */
export function resolveImeStrokeGeometry(numberMode: boolean, symbolMode: boolean): ImeStrokeGeometry {
  if (symbolMode === true) {
    return ImeStrokeGeometry.SYMBOL;
  }
  if (numberMode === true) {
    return ImeStrokeGeometry.NUMBER;
  }
  return ImeStrokeGeometry.STROKE;
}

/** 归一化符号页总数（至少 1，向下取整）。 */
export function normalizeStrokePageCount(pageCount: number): number {
  if (!Number.isFinite(pageCount) || pageCount < 1) {
    return 1;
  }
  return Math.floor(pageCount);
}

/** 归一化当前符号页索引到 [0, count-1]，非有限值归 0。 */
export function normalizeStrokeSymbolPage(page: number, pageCount: number): number {
  const count: number = normalizeStrokePageCount(pageCount);
  if (!Number.isFinite(page)) {
    return 0;
  }
  const raw: number = Math.floor(page) % count;
  return raw < 0 ? raw + count : raw;
}

/** 符号页指示文本（Android `pageIndicatorText`：`"${page + 1}/${count}"`）。 */
export function pageIndicatorText(page: number, pageCount: number): string {
  const count: number = normalizeStrokePageCount(pageCount);
  const normalized: number = normalizeStrokeSymbolPage(page, count);
  return (normalized + 1).toString() + '/' + count.toString();
}

/** 符号页指示无障碍描述（Android `pageIndicatorDescription`）。 */
export function pageIndicatorDescription(page: number, pageCount: number, english: boolean): string {
  const count: number = normalizeStrokePageCount(pageCount);
  const normalized: number = normalizeStrokeSymbolPage(page, count);
  if (english) {
    return 'Page ' + (normalized + 1).toString() + ' of ' + count.toString();
  }
  return '第 ' + (normalized + 1).toString() + ' 页，共 ' + count.toString() + ' 页';
}

/** 符号页循环翻页（Android `(page + delta).mod(count)`）。 */
export function strokeSymbolPageAfter(page: number, pageCount: number, delta: number): number {
  const count: number = normalizeStrokePageCount(pageCount);
  const current: number = normalizeStrokeSymbolPage(page, count);
  const step: number = Number.isFinite(delta) ? Math.trunc(delta) : 0;
  const raw: number = (current + step) % count;
  return raw < 0 ? raw + count : raw;
}

/** 长按延迟钳制：非有限值取 fallback，再钳到 200..1000ms（Android `coerceIn`）。 */
export function normalizeStrokeHoldMs(value: number, fallback: number): number {
  let source: number = IME_STROKE_LANGUAGE_HOLD_MS_DEFAULT;
  if (Number.isFinite(value)) {
    source = Math.round(value);
  } else if (Number.isFinite(fallback)) {
    source = Math.round(fallback);
  }
  return Math.min(
    IME_STROKE_LANGUAGE_HOLD_MS_MAX,
    Math.max(IME_STROKE_LANGUAGE_HOLD_MS_MIN, source)
  );
}

/**
 * 笔画预览左侧截断（对齐 Android `ellipsize = TEXT_TRUNCATE_START`）：
 * 文本超出可用宽时从左侧按字符裁掉，保留尾部编码并前置省略号。
 * 宽度未知（<=0）时原样返回；换行/空白由调用方保证（笔画编码为单行）。
 */
export function strokePreeditDisplay(text: string, maxWidthVp: number, fontSizeVp: number): string {
  if (text.length === 0) {
    return '';
  }
  if (!Number.isFinite(maxWidthVp) || maxWidthVp <= 0) {
    return text;
  }
  if (estimateTextWidth(text, fontSizeVp) <= maxWidthVp) {
    return text;
  }
  const ellipsis: string = '…';
  const budget: number = maxWidthVp - estimateTextWidth(ellipsis, fontSizeVp);
  if (budget <= 0) {
    return ellipsis;
  }
  let start: number = text.length;
  let used: number = 0;
  while (start > 0) {
    const ch: string = text.charAt(start - 1);
    const width: number = estimateTextWidth(ch, fontSizeVp);
    if (used + width > budget) {
      break;
    }
    used += width;
    start--;
  }
  if (start >= text.length) {
    return ellipsis;
  }
  return ellipsis + text.substring(start);
}

/** 两个字符串数组逐项相等。 */
function sameStringArray(a: string[], b: string[]): boolean {
  if (a.length !== b.length) {
    return false;
  }
  for (let i: number = 0; i < a.length; i++) {
    if (a[i] !== b[i]) {
      return false;
    }
  }
  return true;
}

/** 解析 ArkUI Area 的 vp 长度（number / '123vp' / '123'）；未知值 → 0。 */
function parseStrokeLength(value: Length): number {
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
/* 五列盘槽位构建（纯函数，供渲染与测试）                               */
/* ------------------------------------------------------------------ */

/** 命令键规格：动作值携带安卓一致的命令字符串。 */
function strokeCommandSpec(
  id: string,
  label: string,
  command: string,
  auxiliary: boolean,
  secondary: string | null = null
): ImeKeySpec {
  return new ImeKeySpec(id, label, ImeKeyAction.text(command), 1, secondary, auxiliary);
}

/** 文本键规格：动作值携带提交文本；id 以 `stroke-text-` 前缀区分文本通道。 */
function strokeTextSpec(
  id: string,
  label: string,
  auxiliary: boolean,
  literalDecimal: boolean = false
): ImeKeySpec {
  return new ImeKeySpec(id, label, ImeKeyAction.text(label, literalDecimal), 1, null, auxiliary);
}

/** 笔画主体 STROKE 五列盘（对照 Android buildStrokeBody）。 */
function buildStrokeGeometrySlots(english: boolean): ImeFiveColumnSlot[] {
  const slots: ImeFiveColumnSlot[] = [];
  const glyphs: string[] = ['一', '丨', '丿', '丶', '乛'];
  const commands: string[] = ['h', 's', 'p', 'n', 'z'];

  // 行 1：五个基本笔画（数字 + 字形双行标签；白底主键）。
  for (let i: number = 0; i < glyphs.length; i++) {
    const digit: string = (i + 1).toString();
    const spec: ImeKeySpec = new ImeKeySpec(
      'stroke-cmd-' + commands[i],
      digit + '\n' + glyphs[i],
      ImeKeyAction.text(commands[i]),
      1,
      null,
      false
    );
    slots.push(new ImeFiveColumnSlot(spec, i, 0));
  }

  // 行 2：通配(*) / 分词 / ： / 清空 / ⌫。
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec(
      'stroke-cmd-*',
      '*',
      ImeKeyAction.text('*'),
      1,
      english ? 'Wild' : '通配',
      false
    ),
    0,
    1
  ));
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec('stroke-cmd-segment', '7\n分词', ImeKeyAction.text('segment'), 1, null, true),
    1,
    1
  ));
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec('stroke-text-colon', '8\n：', ImeKeyAction.text('：'), 1, null, true),
    2,
    1
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-clear', '清空', 'clear', true),
    3,
    1
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-backspace', '⌫', 'backspace', true),
    4,
    1
  ));

  // 行 3：固定标点 ，。？！ + 回车（rowSpan=2，accent 绿）。
  for (let i: number = 0; i < IME_STROKE_FIXED_MARKS.length; i++) {
    const mark: string = IME_STROKE_FIXED_MARKS[i];
    slots.push(new ImeFiveColumnSlot(
      strokeTextSpec('stroke-text-mark-' + i.toString(), mark, false),
      i,
      2
    ));
  }
  // 回车：kind=Enter + id 'mode_numbers' 且网格 layer 非 LETTERS 时命中 T19
  // resolveImeKeyVisual 的 accent 高亮分支（与 Android accent=true 一致）。
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec('mode_numbers', '回车', ImeKeyAction.ENTER, 1, null, false),
    4,
    2,
    2
  ));

  // 行 4：符号 / 中/英 / 空格 / 123（回车占第 5 列下半，rowSpan=2）。
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-symbols', '符号', 'symbols', true),
    0,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec(
      'stroke-cmd-language',
      english ? '中/EN' : '中/英',
      ImeKeyAction.LANGUAGE,
      1,
      null,
      true
    ),
    1,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    new ImeKeySpec(
      'stroke-cmd-space',
      english ? 'Space' : '空格',
      ImeKeyAction.SPACE,
      1,
      '0',
      false
    ),
    2,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-numbers', '123', 'numbers', true),
    3,
    3
  ));
  return slots;
}

/** 数字几何 NUMBER 五列盘（对照 Android buildNumberBody 4 行 × 5 列）。 */
function buildNumberGeometrySlots(): ImeFiveColumnSlot[] {
  const slots: ImeFiveColumnSlot[] = [];

  // 行 1：@ 1 2 3 + 退格。
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-at', '@', true), 0, 0));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-1', '1', true, true), 1, 0));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-2', '2', true, true), 2, 0));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-3', '3', true, true), 3, 0));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-backspace', '退格', 'backspace', true),
    4,
    0
  ));

  // 行 2：: 4 5 6 + 回车。
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-colon', ':', true), 0, 1));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-4', '4', true, true), 1, 1));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-5', '5', true, true), 2, 1));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-6', '6', true, true), 3, 1));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-enter', '回车', 'enter', true),
    4,
    1
  ));

  // 行 3：, 7 8 9 + 语音。
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-comma', ',', true), 0, 2));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-7', '7', true, true), 1, 2));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-8', '8', true, true), 2, 2));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-9', '9', true, true), 3, 2));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-voice', '语音', 'voice', true),
    4,
    2
  ));

  // 行 4：+ 0 . + 符号(toggle_symbols) + 返回。
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-plus', '+', true), 0, 3));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-0', '0', true, true), 1, 3));
  slots.push(new ImeFiveColumnSlot(strokeTextSpec('stroke-text-num-dot', '.', true), 2, 3));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-toggle_symbols', '符号', 'toggle_symbols', true),
    3,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-back', '返回', 'back', true),
    4,
    3
  ));
  return slots;
}

/** 符号几何 SYMBOL 五列盘（3×4 符号页 + 第 5 列命令 + 第 4 行导航）。 */
function buildSymbolGeometrySlots(symbols: string[]): ImeFiveColumnSlot[] {
  const slots: ImeFiveColumnSlot[] = [];
  const commandLabels: string[] = ['退格', '回车', '语音'];
  const commandValues: string[] = ['backspace', 'enter', 'voice'];
  const commandIds: string[] = [
    'stroke-cmd-backspace',
    'stroke-cmd-enter',
    'stroke-cmd-voice'
  ];

  for (let row: number = 0; row < 3; row++) {
    for (let col: number = 0; col < 4; col++) {
      const index: number = row * 4 + col;
      if (index < symbols.length) {
        const label: string = symbols[index];
        if (label.length > 0) {
          slots.push(new ImeFiveColumnSlot(
            strokeTextSpec('stroke-text-symbol-' + index.toString(), label, true),
            col,
            row
          ));
        }
      }
    }
    slots.push(new ImeFiveColumnSlot(
      strokeCommandSpec(commandIds[row], commandLabels[row], commandValues[row], true),
      4,
      row
    ));
  }

  // 第 4 行：▲ prev / （第 2 列：pageIndicatorText 覆盖文本）/ ▼ next /
  // 数字 toggle_symbols / 返回 back。第 2 列不建槽位，由文本覆盖层占据。
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-prev', '▲', 'prev', true),
    0,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-next', '▼', 'next', true),
    2,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-toggle_symbols', '数字', 'toggle_symbols', true),
    3,
    3
  ));
  slots.push(new ImeFiveColumnSlot(
    strokeCommandSpec('stroke-cmd-back', '返回', 'back', true),
    4,
    3
  ));
  return slots;
}

/**
 * 按几何构建五列盘槽位（纯函数）。
 * `english` 仅影响 STROKE 盘的中/EN 与 space/Wild 文案（对齐 Android ui()）。
 */
export function buildImeStrokeBoardSlots(
  geometry: ImeStrokeGeometry,
  english: boolean,
  symbols: string[]
): ImeFiveColumnSlot[] {
  if (geometry === ImeStrokeGeometry.NUMBER) {
    return buildNumberGeometrySlots();
  }
  if (geometry === ImeStrokeGeometry.SYMBOL) {
    return buildSymbolGeometrySlots(symbols);
  }
  return buildStrokeGeometrySlots(english === true);
}

/* ------------------------------------------------------------------ */
/* 宿主控制器（命令式 API，对齐 Android ImeStrokePanel 公开面）         */
/* ------------------------------------------------------------------ */

/** 面板挂载后由组件填充的回调集合（未挂载时全部安全降级为空操作）。 */
export class ImeStrokePanelHandler {
  render: (
    preedit: string,
    traditional: boolean,
    numberMode: boolean,
    symbolMode: boolean,
    symbolPage: number,
    symbolPageCount: number,
    symbols: string[],
    punctuation: string[]
  ) => void = (
    _preedit: string,
    _traditional: boolean,
    _numberMode: boolean,
    _symbolMode: boolean,
    _symbolPage: number,
    _symbolPageCount: number,
    _symbols: string[],
    _punctuation: string[]
  ): void => {};
  submitCandidates: (items: ImeStrokeCandidate[]) => void =
    (_items: ImeStrokeCandidate[]): void => {};
  applyInteractionPolicy: (policy: InteractionPolicy) => void =
    (_policy: InteractionPolicy): void => {};
  cancelInteractions: () => void = (): void => {};
  setBlocked: (blocked: boolean) => void = (_blocked: boolean): void => {};
  setExpandedOverlay: (expanded: boolean) => void = (_expanded: boolean): void => {};
  closeExpandedOverlay: () => void = (): void => {};
}

/** 宿主持有的面板控制器；aboutToAppear attach，aboutToDisappear detach。 */
export class ImeStrokePanelController {
  private handler: ImeStrokePanelHandler | null = null;

  attach(handler: ImeStrokePanelHandler): void {
    this.handler = handler;
  }

  detach(): void {
    this.handler = null;
  }

  render(
    preedit: string,
    traditional: boolean,
    numberMode: boolean,
    symbolMode: boolean,
    symbolPage: number,
    symbolPageCount: number,
    symbols: string[],
    punctuation: string[]
  ): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.render(
        preedit,
        traditional,
        numberMode,
        symbolMode,
        symbolPage,
        symbolPageCount,
        symbols,
        punctuation
      );
    }
  }

  submitCandidates(items: ImeStrokeCandidate[]): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.submitCandidates(items);
    }
  }

  applyInteractionPolicy(policy: InteractionPolicy): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.applyInteractionPolicy(policy);
    }
  }

  cancelInteractions(): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.cancelInteractions();
    }
  }

  setBlocked(blocked: boolean): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setBlocked(blocked);
    }
  }

  setExpandedOverlay(expanded: boolean): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setExpandedOverlay(expanded);
    }
  }

  closeExpandedOverlay(): void {
    const handler: ImeStrokePanelHandler | null = this.handler;
    if (handler !== null) {
      handler.closeExpandedOverlay();
    }
  }
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

/** 未注入头部槽时的稳定空树。 */
@Builder
function emptyImeStrokeHeader() {}

@Component
export struct ImeStrokePanel {
  /* ---------------- T01 主题 / 本地化 / 字体档 ---------------- */

  /** 语义调色板（T01）；主题切换只换色，不重建键位语义。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 英文界面文案（Android englishUi）。 */
  @Prop @Watch('handleEnglishChange') english: boolean = false;
  /** 键字号档（T02：20/22/24/26，透传 T19）。 */
  @Prop fontGear: number = IME_KEY_FONT_DEFAULT_SIZE;
  /** 候选字号档（T02 candidateSp gear 0/1/2，透传 T15/T16）。 */
  @Prop candidateGear: number = 1;
  /** 减少动效门禁（透传 T16）。 */
  @Prop reduceMotion: boolean = false;
  /** 可选固定面板高（vp）；<=0 时 100% 填满宿主容器。 */
  @Prop panelHeightVp: number = 0;

  /* ---------------- 交互策略属性 ---------------- */

  /** 语言键长按延迟（ms，钳制 200..1000；对齐 Android languageHoldDelay）。 */
  @Prop languageHoldMs: number = IME_STROKE_LANGUAGE_HOLD_MS_DEFAULT;
  /** 空格长按语音延迟（ms，钳制 200..1000；对齐 Android spaceVoiceHoldMs）。 */
  @Prop voiceHoldMs: number = IME_STROKE_VOICE_HOLD_MS_DEFAULT;
  /** 连发节奏（ms，T04 InteractionPolicy 钳制 30..200 默认 60）。 */
  @Prop @Watch('handleRepeatIntervalChange') repeatIntervalMs: number = InteractionPolicy.DEFAULT_REPEAT_MS;
  /** 阻断态（隐私/密码字段等）：全盘禁用、候选置灰、取消交互并关闭覆盖。 */
  @Prop @Watch('handleBlockedPropChange') blocked: boolean = false;

  /* ---------------- 槽位 / 回调 ---------------- */

  /** 可选宿主头部槽（Android 构造参数 header，候选行覆盖其上）。 */
  @BuilderParam header: () => void = emptyImeStrokeHeader;

  /** 笔画/控制命令回调（命令字符串与安卓一致）。 */
  onCommand: (command: string) => void = (_command: string): void => {};
  /** 直接文本回调（标点、数字/符号页文本键、空格上滑 0 等）。 */
  onText: (text: string) => void = (_text: string): void => {};
  /** 标点/符号页切换通知（Android 构造参数 onPunctuationPage，预留给宿主）。 */
  onPunctuationPage: (page: number) => void = (_page: number): void => {};
  /** 按键反馈（触发一次轻反馈；DOWN/UP 不双重）。 */
  onFeedback: () => void = (): void => {};
  /** 输入方式/键盘选择（语言键轻点 → 'english'；Android onKeyboardChoice）。 */
  onKeyboardChoice: (choice: string) => void = (_choice: string): void => {};
  /** 语言键/语音键长按或上滑 → 打开 T32 模式/形态弹窗（回调注入）。 */
  onShowModePopup: () => void = (): void => {};
  /** 取消交互/阻断/展开收起时通知宿主关闭模式弹窗（Android dismissKeyboardModePopup）。 */
  onDismissModePopup: () => void = (): void => {};
  /** 展开覆盖层显隐变化（供宿主同步可访问性/头部状态）。 */
  onExpandedChanged: (expanded: boolean) => void = (_expanded: boolean): void => {};
  /** 顶部候选/预览工具条是否激活（false 时露出宿主头部）。 */
  onStripActiveChanged: (active: boolean) => void = (_active: boolean): void => {};

  /** 可选命令控制器（宿主绑定后调用 render/submitCandidates/...）。 */
  controller: ImeStrokePanelController | null = null;

  /* ---------------- 响应式状态 ---------------- */

  @State private preeditText: string = '';
  @State private traditional: boolean = false;
  @State private geometry: ImeStrokeGeometry = ImeStrokeGeometry.STROKE;
  @State private symbolPage: number = 0;
  @State private symbolPageCount: number = 1;
  @State private symbols: string[] = [];
  @State private slots: ImeFiveColumnSlot[] = [];
  @State private lastCandidates: ImeStrokeCandidate[] = [];
  @State private blockedNow: boolean = false;
  @State private expanded: boolean = false;
  @State private expandedItems: ImeExpandedCandidate[] = [];
  @State private expandedSingleOnly: boolean = false;
  @State private bodyWidth: number = 0;
  @State private bodyHeight: number = 0;
  @State private previewWidth: number = 0;

  /* ---------------- 非响应式内部状态 ---------------- */

  private alive: boolean = false;
  private stripController: ImeCandidateStripController = new ImeCandidateStripController();
  private selectionEpoch: number = 0;
  private lastToolbarActive: boolean = false;
  private repeatPolicy: InteractionPolicy = InteractionPolicy.DEFAULT;
  private expandedIndexByKey: Map<string, number> = new Map<string, number>();

  /* 原始触摸手势跟踪（由 T19 onRawTouch 样本驱动） */
  private pointerId: number = -1;
  private gestureKeyId: string = '';
  private gestureKind: ImeStrokeGesture = ImeStrokeGesture.NONE;
  private downX: number = 0;
  private downY: number = 0;
  private gestureHandled: boolean = false;
  private suppressNextTap: boolean = false;
  private holdTimerId: number = -1;
  private repeatTimerId: number = -1;
  private repeating: boolean = false;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.alive = true;
    this.blockedNow = this.blocked === true;
    this.repeatPolicy = new InteractionPolicy(this.repeatIntervalMs);
    this.lastToolbarActive = this.toolbarActive();
    this.rebuildSlots();
    const controller: ImeStrokePanelController | null = this.controller;
    if (controller !== null) {
      const handler: ImeStrokePanelHandler = new ImeStrokePanelHandler();
      handler.render = (
        preedit: string,
        traditional: boolean,
        numberMode: boolean,
        symbolMode: boolean,
        symbolPage: number,
        symbolPageCount: number,
        symbols: string[],
        punctuation: string[]
      ): void => {
        this.render(
          preedit,
          traditional,
          numberMode,
          symbolMode,
          symbolPage,
          symbolPageCount,
          symbols,
          punctuation
        );
      };
      handler.submitCandidates = (items: ImeStrokeCandidate[]): void => {
        this.submitCandidates(items);
      };
      handler.applyInteractionPolicy = (policy: InteractionPolicy): void => {
        this.applyInteractionPolicy(policy);
      };
      handler.cancelInteractions = (): void => {
        this.cancelInteractions();
      };
      handler.setBlocked = (blocked: boolean): void => {
        this.setBlocked(blocked);
      };
      handler.setExpandedOverlay = (expanded: boolean): void => {
        this.setExpandedOverlay(expanded);
      };
      handler.closeExpandedOverlay = (): void => {
        this.closeExpandedOverlay();
      };
      controller.attach(handler);
    }
  }

  aboutToDisappear(): void {
    this.alive = false;
    const controller: ImeStrokePanelController | null = this.controller;
    if (controller !== null) {
      controller.detach();
    }
    this.resetGestureTracking();
    this.suppressNextTap = false;
  }

  /* ---------------------------------------------------------------- */
  /* @Watch 属性变化                                                   */
  /* ---------------------------------------------------------------- */

  private handleEnglishChange(): void {
    if (!this.alive) {
      return;
    }
    this.rebuildSlots();
    this.refreshStrip();
  }

  private handleRepeatIntervalChange(): void {
    this.repeatPolicy = new InteractionPolicy(this.repeatIntervalMs);
  }

  private handleBlockedPropChange(): void {
    this.setBlocked(this.blocked === true);
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（对齐 Android ImeStrokePanel API）                        */
  /* ---------------------------------------------------------------- */

  /**
   * 渲染一帧：状态/候选/阻断变化经响应式重绘；仅几何变化重建键盘。
   * traditional 由宿主负责文本转换，面板保存供查询（isTraditional）。
   * punctuation 保留签名（Android fixedMarks 固定，不使用该参数）。
   */
  render(
    preedit: string,
    traditional: boolean,
    numberMode: boolean,
    symbolMode: boolean,
    symbolPage: number,
    symbolPageCount: number,
    symbols: string[],
    _punctuation: string[]
  ): void {
    if (!this.alive) {
      return;
    }
    const nextGeometry: ImeStrokeGeometry =
      resolveImeStrokeGeometry(numberMode === true, symbolMode === true);
    const nextPageCount: number = normalizeStrokePageCount(symbolPageCount);
    const nextPage: number = normalizeStrokeSymbolPage(symbolPage, nextPageCount);
    const nextSymbols: string[] = [];
    for (let i: number = 0; i < symbols.length; i++) {
      nextSymbols.push(symbols[i]);
    }

    const geometryChanged: boolean = nextGeometry !== this.geometry;
    const symbolDataChanged: boolean = !sameStringArray(this.symbols, nextSymbols) ||
      nextPage !== this.symbolPage || nextPageCount !== this.symbolPageCount;
    const preeditChanged: boolean = this.preeditText !== preedit;

    this.traditional = traditional === true;
    this.preeditText = preedit;
    this.symbolPage = nextPage;
    this.symbolPageCount = nextPageCount;
    this.symbols = nextSymbols;

    if (geometryChanged) {
      this.cancelInteractionsInternal(false);
      this.geometry = nextGeometry;
      this.rebuildSlots();
    } else if (symbolDataChanged && this.geometry === ImeStrokeGeometry.SYMBOL) {
      this.rebuildSlots();
    }

    if (geometryChanged || preeditChanged) {
      this.lastCandidates = [];
      this.selectionEpoch++;
      this.closeExpandedOverlay();
    }
    this.refreshStrip();
  }

  /** 提交候选列表（宿主为每项提供已脚本转换标签与提交闭包）。 */
  submitCandidates(items: ImeStrokeCandidate[]): void {
    if (!this.alive) {
      return;
    }
    const copy: ImeStrokeCandidate[] = [];
    for (let i: number = 0; i < items.length; i++) {
      copy.push(items[i]);
    }
    this.selectionEpoch++;
    this.lastCandidates = copy;
    this.refreshStrip();
  }

  /** 应用交互策略：连发节奏变化先取消全部在途交互（对齐 Android）。 */
  applyInteractionPolicy(policy: InteractionPolicy): void {
    if (!this.alive) {
      return;
    }
    if (policy.repeatIntervalMs === this.repeatPolicy.repeatIntervalMs) {
      return;
    }
    this.cancelInteractionsInternal(true);
    this.repeatPolicy = new InteractionPolicy(policy.repeatIntervalMs);
    this.refreshStrip();
  }

  /** 取消全部在途交互（定时器/按压/候选租约/展开覆盖/模式弹窗）。 */
  cancelInteractions(): void {
    if (!this.alive) {
      return;
    }
    this.cancelInteractionsInternal(true);
  }

  /** 设置阻断态：进入时取消交互并关闭展开/弹窗；候选与键帽同步禁用置灰。 */
  setBlocked(blocked: boolean): void {
    if (!this.alive) {
      return;
    }
    const next: boolean = blocked === true;
    if (this.blockedNow === next) {
      return;
    }
    if (next) {
      this.cancelInteractionsInternal(false);
    }
    this.blockedNow = next;
    this.stripController.setBlocked(next);
    this.refreshStrip();
  }

  /** 展开/收起候选覆盖层（仅覆盖键盘区，不改变面板总高）。 */
  setExpandedOverlay(expanded: boolean): void {
    if (!this.alive) {
      return;
    }
    const wanted: boolean = expanded === true && !this.blockedNow && this.lastCandidates.length > 0;
    if (this.expanded === wanted) {
      return;
    }
    this.expanded = wanted;
    if (wanted) {
      this.rebuildExpandedItems();
    } else {
      this.expandedSingleOnly = false;
      this.expandedItems = [];
      this.expandedIndexByKey.clear();
    }
    this.onExpandedChanged(wanted);
  }

  /** 收起候选覆盖层，并同步收起 T15 候选条内部展开态。 */
  closeExpandedOverlay(): void {
    if (this.expanded) {
      this.setExpandedOverlay(false);
    }
    this.stripController.closeExpanded();
  }

  /** 当前繁简输出态（由最近一次 render 传入；转换由宿主完成）。 */
  isTraditional(): boolean {
    return this.traditional;
  }

  /* ---------------------------------------------------------------- */
  /* 渲染辅助                                                          */
  /* ---------------------------------------------------------------- */

  private rebuildSlots(): void {
    this.slots = buildImeStrokeBoardSlots(this.geometry, this.english, this.symbols);
  }

  private toolbarActive(): boolean {
    return this.preeditText.length > 0 || this.lastCandidates.length > 0;
  }

  private syncToolbarState(): void {
    const active: boolean = this.toolbarActive();
    if (active === this.lastToolbarActive) {
      return;
    }
    this.lastToolbarActive = active;
    this.onStripActiveChanged(active);
  }

  private syncStripEmptyHint(): void {
    this.stripController.setEmptyHint(this.english ? 'Candidates appear here' : '候选显示在这里');
  }

  /** 候选条始终以最新闭包刷新（同标签帧由 T15 就地更新授权回调）。 */
  private refreshStrip(): void {
    this.syncStripEmptyHint();
    const items: ImeCandidateItem[] = [];
    const epoch: number = this.selectionEpoch;
    for (let i: number = 0; i < this.lastCandidates.length; i++) {
      const candidate: ImeStrokeCandidate = this.lastCandidates[i];
      const select: () => void = (): void => {
        if (!this.alive || this.blockedNow || this.selectionEpoch !== epoch) {
          return;
        }
        candidate.select();
      };
      const identity: ImeCandidateIdentity = new ImeCandidateIdentity(
        candidate.label + '\u0000' + i.toString(),
        'stroke',
        'stroke-' + i.toString(),
        this.selectionEpoch.toString() + ':' + candidate.label
      );
      items.push(new ImeCandidateItem(candidate.label, select, null, identity, null, true));
    }
    this.stripController.submit(items, this.preeditText, null, this.preeditText, false);
    if (this.expanded) {
      if (this.lastCandidates.length === 0) {
        this.closeExpandedOverlay();
      } else {
        this.rebuildExpandedItems();
      }
    } else if (this.expandedItems.length > 0) {
      this.expandedItems = [];
      this.expandedIndexByKey.clear();
    }
    this.syncToolbarState();
  }

  private rebuildExpandedItems(): void {
    const next: ImeExpandedCandidate[] = [];
    this.expandedIndexByKey.clear();
    const prefix: string = 'stroke-' + this.selectionEpoch.toString() + '-';
    for (let i: number = 0; i < this.lastCandidates.length; i++) {
      const label: string = this.lastCandidates[i].label;
      const key: string = prefix + i.toString();
      next.push(new ImeExpandedCandidate(label, label.length === 1, !this.blockedNow, false, key));
      this.expandedIndexByKey.set(key, i);
    }
    this.expandedItems = next;
  }

  private gridLayer(): ImeKeyboardLayer {
    return this.geometry === ImeStrokeGeometry.SYMBOL
      ? ImeKeyboardLayer.SYMBOLS
      : ImeKeyboardLayer.NUMBERS;
  }

  private preeditDisplay(): string {
    return strokePreeditDisplay(this.preeditText, this.previewWidth, IME_STROKE_PREVIEW_FONT_VP);
  }

  /* ---------------------------------------------------------------- */
  /* 展开覆盖交互                                                      */
  /* ---------------------------------------------------------------- */

  private handleExpansionChanged(expanded: boolean): void {
    this.setExpandedOverlay(expanded === true);
  }

  private handleExpandedSelect(candidate: ImeExpandedCandidate): void {
    if (!this.alive || this.blockedNow || !this.expanded) {
      return;
    }
    const index: number | undefined = this.expandedIndexByKey.get(candidate.contentKey);
    if (index === undefined || index < 0 || index >= this.lastCandidates.length) {
      return;
    }
    const selected: ImeStrokeCandidate = this.lastCandidates[index];
    if (selected.label !== candidate.label) {
      return;
    }
    selected.select();
  }

  /* ---------------------------------------------------------------- */
  /* 按键命令 / 文本派发                                               */
  /* ---------------------------------------------------------------- */

  private commitCommand(command: string): void {
    if (!this.alive || this.blockedNow || command.length === 0) {
      return;
    }
    this.onFeedback();
    this.onCommand(command);
  }

  private commitText(text: string): void {
    if (!this.alive || this.blockedNow || text.length === 0) {
      return;
    }
    this.onFeedback();
    this.onText(text);
  }

  private dispatchSpecTap(spec: ImeKeySpec): void {
    const id: string = spec.id;
    if (id === 'stroke-cmd-language') {
      if (!this.alive || this.blockedNow) {
        return;
      }
      this.onFeedback();
      this.onKeyboardChoice('english');
      return;
    }
    if (id === 'stroke-cmd-space') {
      this.commitCommand('space');
      return;
    }
    if (id === 'mode_numbers') {
      this.commitCommand('enter');
      return;
    }
    if (id.startsWith('stroke-text-')) {
      this.commitText(spec.action.value);
      return;
    }
    if (id.startsWith('stroke-cmd-')) {
      this.commitCommand(spec.action.value);
    }
  }

  private handleKeyTap(spec: ImeKeySpec): void {
    if (!this.alive || this.blockedNow) {
      this.suppressNextTap = false;
      return;
    }
    if (this.suppressNextTap) {
      this.suppressNextTap = false;
      return;
    }
    this.dispatchSpecTap(spec);
  }

  /* ---------------------------------------------------------------- */
  /* 原始触摸手势（T19 onRawTouch 样本）                                */
  /* ---------------------------------------------------------------- */

  private gestureKindFor(spec: ImeKeySpec): ImeStrokeGesture {
    const id: string = spec.id;
    if (id === 'stroke-cmd-language') {
      return ImeStrokeGesture.LANGUAGE;
    }
    if (id === 'stroke-cmd-space') {
      return ImeStrokeGesture.SPACE;
    }
    if (id === 'stroke-cmd-voice') {
      return ImeStrokeGesture.VOICE_POPUP;
    }
    if (id === 'stroke-cmd-toggle_symbols' && this.geometry === ImeStrokeGeometry.NUMBER) {
      return ImeStrokeGesture.VOICE_POPUP;
    }
    if (id === 'stroke-cmd-backspace' && this.geometry !== ImeStrokeGeometry.STROKE) {
      return ImeStrokeGesture.BACKSPACE_REPEAT;
    }
    return ImeStrokeGesture.NONE;
  }

  private languageHoldDelay(): number {
    return normalizeStrokeHoldMs(this.languageHoldMs, IME_STROKE_LANGUAGE_HOLD_MS_DEFAULT);
  }

  private voiceHoldDelay(): number {
    return normalizeStrokeHoldMs(this.voiceHoldMs, IME_STROKE_VOICE_HOLD_MS_DEFAULT);
  }

  private clearHoldTimer(): void {
    if (this.holdTimerId >= 0) {
      clearTimeout(this.holdTimerId);
      this.holdTimerId = -1;
    }
  }

  private clearRepeatTimer(): void {
    if (this.repeatTimerId >= 0) {
      clearTimeout(this.repeatTimerId);
      this.repeatTimerId = -1;
    }
  }

  private resetGestureTracking(): void {
    this.clearHoldTimer();
    this.clearRepeatTimer();
    this.repeating = false;
    this.gestureHandled = false;
    this.pointerId = -1;
    this.gestureKeyId = '';
    this.gestureKind = ImeStrokeGesture.NONE;
    this.downX = 0;
    this.downY = 0;
  }

  private startHoldTimer(delayMs: number): void {
    this.clearHoldTimer();
    const pointer: number = this.pointerId;
    const keyId: string = this.gestureKeyId;
    this.holdTimerId = setTimeout((): void => {
      this.holdTimerId = -1;
      if (!this.alive || this.blockedNow) {
        return;
      }
      if (this.pointerId !== pointer || this.gestureKeyId !== keyId || this.gestureHandled) {
        return;
      }
      this.triggerHoldGesture();
    }, delayMs);
  }

  private triggerHoldGesture(): void {
    if (!this.alive || this.blockedNow) {
      return;
    }
    const kind: ImeStrokeGesture = this.gestureKind;
    this.gestureHandled = true;
    if (kind === ImeStrokeGesture.LANGUAGE || kind === ImeStrokeGesture.VOICE_POPUP) {
      this.onFeedback();
      this.onShowModePopup();
      return;
    }
    if (kind === ImeStrokeGesture.SPACE) {
      this.commitCommand('voice_hold');
      return;
    }
    if (kind === ImeStrokeGesture.BACKSPACE_REPEAT) {
      this.repeating = true;
      this.commitCommand('backspace');
      this.scheduleRepeatTick();
    }
  }

  private scheduleRepeatTick(): void {
    this.clearRepeatTimer();
    const pointer: number = this.pointerId;
    const keyId: string = this.gestureKeyId;
    this.repeatTimerId = setTimeout((): void => {
      this.repeatTimerId = -1;
      if (!this.alive || this.blockedNow || !this.repeating) {
        return;
      }
      if (this.pointerId !== pointer || this.gestureKeyId !== keyId) {
        return;
      }
      this.commitCommand('backspace');
      if (this.repeating) {
        this.scheduleRepeatTick();
      }
    }, this.repeatPolicy.repeatIntervalMs);
  }

  private triggerSwipeUp(): void {
    if (!this.alive || this.blockedNow) {
      return;
    }
    const kind: ImeStrokeGesture = this.gestureKind;
    this.gestureHandled = true;
    this.clearHoldTimer();
    if (kind === ImeStrokeGesture.SPACE) {
      this.commitText('0');
      return;
    }
    if (kind === ImeStrokeGesture.LANGUAGE || kind === ImeStrokeGesture.VOICE_POPUP) {
      this.onFeedback();
      this.onShowModePopup();
    }
  }

  private handleGestureDown(sample: ImeKeyGridTouchSample): void {
    this.suppressNextTap = false;
    this.resetGestureTracking();
    if (!this.alive || this.blockedNow) {
      return;
    }
    const kind: ImeStrokeGesture = this.gestureKindFor(sample.spec);
    this.pointerId = sample.pointerId;
    this.gestureKeyId = sample.spec.id;
    this.gestureKind = kind;
    this.downX = sample.x;
    this.downY = sample.y;
    this.gestureHandled = false;
    if (kind === ImeStrokeGesture.LANGUAGE || kind === ImeStrokeGesture.VOICE_POPUP) {
      this.startHoldTimer(this.languageHoldDelay());
    } else if (kind === ImeStrokeGesture.SPACE) {
      this.startHoldTimer(this.voiceHoldDelay());
    } else if (kind === ImeStrokeGesture.BACKSPACE_REPEAT) {
      this.startHoldTimer(IME_STROKE_BACKSPACE_HOLD_MS);
    }
  }

  private handleGestureMove(sample: ImeKeyGridTouchSample): void {
    if (sample.pointerId !== this.pointerId || this.gestureHandled) {
      return;
    }
    const kind: ImeStrokeGesture = this.gestureKind;
    if (kind !== ImeStrokeGesture.LANGUAGE &&
      kind !== ImeStrokeGesture.SPACE &&
      kind !== ImeStrokeGesture.VOICE_POPUP) {
      return;
    }
    const dy: number = sample.y - this.downY;
    const dx: number = sample.x - this.downX;
    if (dy < -IME_STROKE_SWIPE_UP_VP && Math.abs(dy) > Math.abs(dx) * IME_STROKE_SWIPE_RATIO) {
      this.triggerSwipeUp();
    }
  }

  private handleGestureUp(sample: ImeKeyGridTouchSample): void {
    if (sample.pointerId !== this.pointerId) {
      return;
    }
    const handled: boolean = this.gestureHandled;
    this.resetGestureTracking();
    this.suppressNextTap = handled;
  }

  private handleGestureCancel(): void {
    this.resetGestureTracking();
    this.suppressNextTap = false;
  }

  private handleRawTouch(sample: ImeKeyGridTouchSample): void {
    if (!this.alive) {
      return;
    }
    if (sample.phase === ImeKeyTouchPhase.Down) {
      this.handleGestureDown(sample);
    } else if (sample.phase === ImeKeyTouchPhase.Move) {
      this.handleGestureMove(sample);
    } else if (sample.phase === ImeKeyTouchPhase.Up) {
      this.handleGestureUp(sample);
    } else if (sample.phase === ImeKeyTouchPhase.Cancel) {
      this.handleGestureCancel();
    }
  }

  /* ---------------------------------------------------------------- */
  /* 取消交互内部实现                                                  */
  /* ---------------------------------------------------------------- */

  private cancelInteractionsInternal(rebuildGrid: boolean): void {
    this.resetGestureTracking();
    this.suppressNextTap = false;
    this.onDismissModePopup();
    this.closeExpandedOverlay();
    this.stripController.cancelInteractions();
    if (rebuildGrid && this.alive) {
      // 重新赋值五列槽位触发 T19 @Watch，取消网格内进行中的按压视觉。
      this.rebuildSlots();
    }
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  candidateRow() {
    Row() {
      if (this.preeditText.length > 0) {
        Text(this.preeditDisplay())
          .fontSize(IME_STROKE_PREVIEW_FONT_VP)
          .fontColor(this.palette.accent)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .textAlign(TextAlign.Start)
          .layoutWeight(IME_STROKE_PREVIEW_WEIGHT)
          .height('100%')
          .id('ime-stroke-preedit')
          .accessibilityText(this.preeditText)
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            const width: number = parseStrokeLength(newValue.width);
            if (width > 0 && Math.abs(width - this.previewWidth) > 0.5) {
              this.previewWidth = width;
            }
          })
      }

      Column() {
        ImeCandidateStrip({
          palette: this.palette,
          english: this.english,
          candidateGear: this.candidateGear,
          composing: this.preeditText.length > 0,
          blocked: this.blockedNow,
          expanded: this.expanded,
          onExpansionChanged: (expanded: boolean): void => {
            this.handleExpansionChanged(expanded);
          },
          controller: this.stripController
        })
      }
      .layoutWeight(IME_STROKE_STRIP_WEIGHT)
      .height('100%')
      .justifyContent(FlexAlign.Center)

      Button({ type: ButtonType.Normal }) {
        Text('✕')
          .fontSize(IME_STROKE_CLEAR_FONT_VP)
          .fontColor(this.palette.secondaryText)
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .width(IME_STROKE_CLEAR_WIDTH_VP)
      .height('100%')
      .padding(0)
      .backgroundColor(Color.Transparent)
      .stateEffect(false)
      .visibility(this.preeditText.length > 0 ? Visibility.Visible : Visibility.Hidden)
      .enabled(!this.blockedNow)
      .opacity(this.blockedNow ? IME_STROKE_BLOCKED_ALPHA : 1)
      .id('ime-stroke-clear')
      .accessibilityText(this.english ? 'Clear input' : '清除输入')
      .onClick(() => {
        this.commitCommand('clear');
      })
    }
    .width('100%')
    .height('100%')
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.surface)
    .visibility(this.toolbarActive() ? Visibility.Visible : Visibility.None)
    .id('ime-stroke-candidate-row')
  }

  @Builder
  topSlot() {
    Stack({ alignContent: Alignment.TopStart }) {
      this.header()
      this.candidateRow()
    }
    .width('100%')
    .height(IME_STROKE_STRIP_HEIGHT_VP)
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-stroke-top-slot')
  }

  @Builder
  gridLayerView() {
    Stack({ alignContent: Alignment.TopStart }) {
      ImeKeyGrid({
        palette: this.palette,
        mode: ImeKeyGridMode.FiveColumn,
        layer: this.gridLayer(),
        form: ImeKeyboardForm.Normal,
        english: this.english,
        fontGear: this.fontGear,
        fiveColumnSlots: this.slots,
        blocked: this.blockedNow,
        onKeyTap: (spec: ImeKeySpec): void => {
          this.handleKeyTap(spec);
        },
        onRawTouch: (sample: ImeKeyGridTouchSample): void => {
          this.handleRawTouch(sample);
        }
      })
    }
    .width('100%')
    .height('100%')
  }

  @Builder
  pageIndicatorOverlay() {
    if (this.geometry === ImeStrokeGeometry.SYMBOL &&
      this.bodyWidth > 0 && this.bodyHeight > 0) {
      Stack({ alignContent: Alignment.Center }) {
        Text(pageIndicatorText(this.symbolPage, this.symbolPageCount))
          .fontSize(IME_STROKE_PAGE_FONT_VP)
          .fontColor(this.palette.secondaryText)
          .maxLines(1)
          .textAlign(TextAlign.Center)
          .accessibilityText(
            pageIndicatorDescription(this.symbolPage, this.symbolPageCount, this.english)
          )
      }
      .width(this.bodyWidth / IME_STROKE_COLUMN_COUNT)
      .height(this.bodyHeight / IME_STROKE_ROW_COUNT)
      .position({
        x: this.bodyWidth / IME_STROKE_COLUMN_COUNT,
        y: this.bodyHeight * 3 / IME_STROKE_ROW_COUNT
      })
      .hitTestBehavior(HitTestMode.None)
      .id('ime-stroke-page-indicator')
    }
  }

  @Builder
  expandedOverlayView() {
    if (this.expanded) {
      Stack() {
        ImeExpandedOverlay({
          palette: this.palette,
          visible: true,
          draft: '',
          items: this.expandedItems,
          singleOnly: this.expandedSingleOnly,
          candidateGear: this.candidateGear,
          english: this.english,
          reduceMotion: this.reduceMotion,
          heightVp: 0,
          enabledNow: (): boolean => {
            return this.alive && !this.blockedNow && this.expanded;
          },
          onBack: (): void => {
            this.closeExpandedOverlay();
          },
          onDelete: (): void => {
            // Android 笔画面板未给展开覆盖层绑定删除动作：保持无操作。
          },
          onToggleMode: (singleOnly: boolean): void => {
            this.expandedSingleOnly = singleOnly === true;
          },
          onFilter: (_source: string, _query: string | null): void => {
            // 笔画编码没有拼音音节轨可过滤。
          },
          onSelect: (candidate: ImeExpandedCandidate, _index: number): void => {
            this.handleExpandedSelect(candidate);
          },
          onForget: (_candidate: ImeExpandedCandidate, _index: number): void => {
            // 笔画候选不支持长按遗忘（对齐 Android forget=null）。
          }
        })
      }
      .width('100%')
      .height('100%')
      .position({ x: 0, y: 0 })
      .zIndex(2)
      .id('ime-stroke-expanded-overlay')
    }
  }

  @Builder
  bodyHost() {
    Stack({ alignContent: Alignment.TopStart }) {
      this.gridLayerView()
      this.pageIndicatorOverlay()
      this.expandedOverlayView()
    }
    .width('100%')
    .layoutWeight(1)
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-stroke-body-host')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = parseStrokeLength(newValue.width);
      const height: number = parseStrokeLength(newValue.height);
      if (width > 0 && Math.abs(width - this.bodyWidth) > 0.5) {
        this.bodyWidth = width;
      }
      if (height > 0 && Math.abs(height - this.bodyHeight) > 0.5) {
        this.bodyHeight = height;
      }
    })
  }

  build() {
    Column() {
      this.topSlot()
      Divider()
        .vertical(false)
        .strokeWidth(IME_STROKE_DIVIDER_HEIGHT_VP)
        .color(this.palette.separator)
        .height(IME_STROKE_DIVIDER_HEIGHT_VP)
        .width('100%')
      this.bodyHost()
    }
    .width('100%')
    .height(this.panelHeightVp > 0 ? this.panelHeightVp : '100%')
    .padding(IME_STROKE_PANEL_PADDING_VP)
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-stroke-panel')
    .onAppear(() => {
      this.syncStripEmptyHint();
      this.refreshStrip();
    })
  }
}

/**
 * ImeTypingPanel —— T21 打字主面板（HarmonyOS ArkUI）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513）：
 * - ImeTypingPanel.kt 主体：
 *   * 三层切换 LETTERS / NUMBERS / SYMBOLS（renderKeyboard(layer, language,
 *     letterCase, enterLabel, english, keyboardChoice)）；
 *   * 中英切换 / LatinInputMode（存储键 `latin_input_mode`：pinyin / english；
 *     缺失时按界面语言回退）；
 *   * Shift 三态 LOWER / SHIFT / CAPS_LOCK，可配置单击 Shift 直接锁定大写；
 *   * enter 标签随编辑器 action（搜索 / 发送 / 完成 / 下一步 / 前往 / 换行）；
 *   * 顶部数字行可关（`allowTopNumberRow`，不取消长按/上滑）；
 *   * 符号快捷行 symbolQuickRow（符号页独占顶部条，左内缩 0；其余页候选条
 *     左内缩 contentWidth / 6）；
 *   * 字体应用 setLocalFont：同步候选条 fontFamily 与键帽（ImeKeyGrid 跟随
 *     fontGear / palette）；
 *   * 候选提交 submitCandidates + applyCandidates：经 T05 ImeFrameMailbox
 *     合帧（容量 1 显示邮箱），CandidateOffer 结构对齐安卓 L1996-1999；
 *   * 子面板开关 toolsPanel / localPanel / aiPanelFrame / studioInkFrame /
 *     computerPanelFrame；Presentation 纯对象 presentation()/restorePresentation()
 *     （安卓 L299-330）；
 *   * coversCandidates() / hasReplacingPanel() 候选条遮蔽逻辑；
 *   * trimRenderCaches(severe) 释放可重建 UI 缓存，不动模型/输入事务。
 * - 数据/布局模型：ImeKeyboardModel.ets（T03：ImeKeyboardLayouts.rows /
 *   symbolPage、ImeEditorFieldPolicy、ImeLetterCase、ImeTypingLanguage）；
 * - 渲染门禁/租约：ImeRenderGate.ets（T05：ImeFrameMailbox、ImeUiTrace）；
 * - 子组件：ImeHeader（T13 头部）、ImeCandidateStrip（T15 候选条）、
 *   ImePreeditPill（T20 预编辑胶囊）、ImeKeyGrid（T19 键网格）、
 *   ImeExpandedOverlay（T16 展开候选覆盖层）、ImeToolPager（T30 工具分页器）。
 *
 * 交互契约：
 * - S2 单一 render(snapshot) 产出 UI：宿主每次状态变化构造 ImeTypingSnapshot
 *   并调用 controller.render(snapshot)；组件不直接篡改文案，所有显示值来自
 *   snapshot / props。
 * - 按键点击通过 onKeyAction 上抛宿主（Shift/Language/ToggleNumbers/
 *   ToggleSymbols/Enter/Backspace/Space/Text），由宿主推进状态后再次 render；
 *   ShowKeyboardModes、symbol_category_* 与 numeric_emoji 是展现层语义，由
 *   本面板本地拦截，绝不作为文本提交。
 * - 数字键永远按字面数字提交（top_number_* / number_* / numeric_symbol_ 的
 *   + - * / . 走 onDirectKey，不进入拼音组合）。
 * - 密码/隐私字段保护：sensitiveField=true 时布局强制英文；ImeEditorFieldPolicy
 *   数字/电话/日期字段优先数字页（resolveImeTypingFieldPolicy 供宿主在
 *   onStartInput 时取初始投影，不覆盖用户偏好）。
 * - 默认打字语言持久化：readImeTypingLatinMode / saveImeTypingLatinMode
 *   使用 `openless_ime_ui` 的 `latin_input_mode` 键，值对齐安卓
 *   `pinyin` / `english`。
 * - 展开候选只覆盖键盘区不改总高：展开时顶部槽 Visibility.None 让 body
 *   铺满，关闭后恢复。
 * - 状态变化经投影：所有回调（onKeyAction / onPreeditCursor /
 *   onExpansionChanged / onToolRequest ...）只通知宿主，不直接改宿主数据。
 *
 * ArkUI 要点：
 * - `Column` 组装：顶部槽（ImeHeader + 候选条 + 符号快捷行同槽叠加，对齐
 *   安卓 topSlot 54dp）→ 预编辑胶囊（0 高度锚点向上浮出，不挤压候选条）→
 *   键盘体 `Stack`（ImeKeyGrid 基底 + 展开覆盖层 / 工具页 / 子面板覆盖层，
 *   用 `visibility` 切换不重建网格）。
 * - 所有尺寸 dp → vp 1:1；颜色只来自 T01 ImePalette。
 * - ArkTS 类型安全：全部字段/参数/返回值显式类型；无 any、无 bitwise、无
 *   引擎对象依赖。
 */

import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import {
  ImeEditorFieldPolicy,
  ImeKeyAction,
  ImeKeyActionKind,
  ImeKeyboardForm,
  ImeKeyboardLayer,
  ImeKeyboardLayouts,
  ImeKeySpec,
  ImeLetterCase,
  ImeTypingLanguage
} from './ImeKeyboardModel';
import {
  ImeFrameMailbox,
  ImeUiCancelReason,
  ImeUiTrace,
  ImeUiTraceEvent
} from './ImeRenderGate';
import { ImePalette, resolveImePalette } from './ImeThemeTokens';
import { IME_KEY_FONT_DEFAULT_SIZE } from './ImeMetricsModel';
import { ImeHeader } from './ImeHeader';
import {
  ImeCandidateItem,
  ImeCandidateStrip,
  ImeCandidateStripController
} from './ImeCandidateStrip';
import { ImePreeditPill } from './ImePreeditPill';
import {
  ImeFiveColumnSlot,
  ImeKeyGrid,
  ImeKeyGridMode,
  ImeKeyGridTouchSample
} from './ImeKeyGrid';
import {
  ImeExpandedCandidate,
  ImeExpandedOverlay,
  ImeExpandedOverlayController
} from './ImeExpandedOverlay';
import { ImeToolPager } from './ImeToolPager';

/* ------------------------------------------------------------------ */
/* 常量（安卓 dp → 鸿蒙 vp 1:1）                                        */
/* ------------------------------------------------------------------ */

/** 顶部槽高度（安卓 ImeTypingPanel topSlot dp(54)）。 */
export const IME_TYPING_TOP_SLOT_HEIGHT_VP: number = 54;
/** 候选条左内缩除数（安卓 backInset = contentWidth / 6）。 */
export const IME_TYPING_BACK_INSET_DIVISOR: number = 6;
/** 符号快捷行字号（安卓 textSize 19f）。 */
export const IME_TYPING_SYMBOL_QUICK_FONT_VP: number = 19;
/** 符号快捷行关闭按钮字号（安卓 textSize 25f）。 */
export const IME_TYPING_SYMBOL_CLOSE_FONT_VP: number = 25;
/** 符号快捷行关闭按钮宽度（安卓 dp(38)）。 */
export const IME_TYPING_SYMBOL_CLOSE_WIDTH_VP: number = 38;
/** 符号快捷行左右内边距（安卓 dp(12)）。 */
export const IME_TYPING_SYMBOL_QUICK_PADDING_H_VP: number = 12;
/** 符号快捷行最多展示的符号数（安卓 take(8)）。 */
export const IME_TYPING_SYMBOL_QUICK_MAX_VALUES: number = 8;
/** 无特性会话时符号快捷行默认符号（安卓 L1153）。 */
export const IME_TYPING_SYMBOL_QUICK_DEFAULT_VALUES: string[] = ['?', "'", '×', ':', '.', '-', '/'];
/** 顶部数字行数字序列。 */
export const IME_TYPING_TOP_NUMBER_DIGITS: string = '1234567890';
/** 默认符号分类。 */
export const IME_TYPING_DEFAULT_SYMBOL_CATEGORY: string = '常用';
/** 默认 enter 标签（安卓 ui("换行","Return")）。 */
export const IME_TYPING_DEFAULT_ENTER_LABEL_ZH: string = '换行';
export const IME_TYPING_DEFAULT_ENTER_LABEL_EN: string = 'Return';
/** 面板/子层节点 id（对齐安卓 tag）。 */
export const IME_TYPING_PANEL_ID: string = 'ime-typing-panel';
export const IME_TYPING_TOP_SLOT_ID: string = 'ime-typing-top-slot';
export const IME_TYPING_SYMBOL_QUICK_ID: string = 'ime-symbol-shortcuts';
export const IME_TYPING_TOOLS_PANEL_ID: string = 'ime-tools-panel';
export const IME_TYPING_AI_PANEL_ID: string = 'ime-ai-panel-frame';
export const IME_TYPING_COMPUTER_PANEL_ID: string = 'ime-computer-panel';
export const IME_TYPING_INK_FRAME_ID: string = 'ime-studio-ink-frame';
export const IME_TYPING_POSITION_EDITOR_ID: string = 'ime-position-editor';
/** 工具编辑器标记（对齐安卓 toolEditor.tag）。 */
export const IME_TYPING_EDITOR_POLISH: string = 'ime-polish-extension';
export const IME_TYPING_EDITOR_TRANSLATION: string = 'ime-translation-extension';
/** 扩展条高度（安卓 COMPUTER_EXTENSION_HEIGHT_DP=84 / ImeToolEditor.HEIGHT_DP=112 / 214）。 */
export const IME_TYPING_COMPUTER_EXTENSION_HEIGHT_VP: number = 84;
export const IME_TYPING_TOOL_EDITOR_HEIGHT_VP: number = 112;
export const IME_TYPING_AI_PANEL_HEIGHT_VP: number = 214;
/** 默认打字语言持久化：存储名与键名（对齐安卓 openless_ime_ui / latin_input_mode）。 */
export const IME_TYPING_PREFERENCES_NAME: string = 'openless_ime_ui';
export const IME_TYPING_LATIN_MODE_KEY: string = 'latin_input_mode';

/* ------------------------------------------------------------------ */
/* 对外数据模型                                                         */
/* ------------------------------------------------------------------ */

/** 中英切换的拉丁输入模式（对齐安卓 LatinInputMode）。 */
export enum ImeTypingLatinMode {
  ENGLISH = 'english',
  PINYIN = 'pinyin'
}

/** 无状态场景的合法 enter 标签文案（供宿主解析 InputClient 编辑器 action）。 */
export enum ImeTypingEnterAction {
  RETURN = 'return',
  SEARCH = 'search',
  SEND = 'send',
  GO = 'go',
  NEXT = 'next',
  DONE = 'done',
  PREVIOUS = 'previous'
}

/**
 * 打字键盘渲染快照（S2 单一 render(snapshot) 输入）。
 * 字段与安卓 renderKeyboard 参数及本面板渲染状态一一对应；默认构造即合法
 * 拼音 26 键小写字母页。
 */
export class ImeTypingSnapshot {
  /** 当前键盘层（默认 LETTERS）。 */
  layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS;
  /** 当前打字语言（默认 PINYIN）。 */
  language: ImeTypingLanguage = ImeTypingLanguage.PINYIN;
  /** 字母大小写三态（默认 LOWER）。 */
  letterCase: ImeLetterCase = ImeLetterCase.LOWER;
  /** enter 键标签（随编辑器 action 变化，由宿主经 InputClient 回调解析）。 */
  enterLabel: string = IME_TYPING_DEFAULT_ENTER_LABEL_ZH;
  /** 是否处于组合态（拼音组合态下 shift 位变「分词」键）。 */
  composing: boolean = false;
  /** 预编辑文本（显示在 T20 胶囊中）。 */
  preedit: string = '';
  /** 预编辑码点光标位置（-1 表示末尾）。 */
  preeditCursor: number = -1;
  /** 预编辑胶囊展开态。 */
  preeditExpanded: boolean = false;
  /** 符号页当前分类。 */
  symbolCategory: string = IME_TYPING_DEFAULT_SYMBOL_CATEGORY;
  /** 输入方式 id（wubi/double 用于 hintMode 辅助标注）。 */
  keyboardChoice: string = '';
  /** 键网格模式（加权行 / 九键 / 分体九键 / 五列盘）。 */
  gridMode: ImeKeyGridMode = ImeKeyGridMode.Weighted;
  /** 五列盘槽位（FiveColumn 模式）。 */
  fiveColumnSlots: ImeFiveColumnSlot[] = [];
  /** 五列盘可选列权重。 */
  columnWeights: number[] = [];
  /** 五列盘分体行内缩标记。 */
  splitInsetRows: boolean[] = [];
  /** 分体九键中间两列是否互换。 */
  t9SwapSides: boolean = false;
  /** 是否启用顶部数字行（偏好 `ime_number_row`）。 */
  allowTopNumberRow: boolean = false;
  /** 单击 Shift 是否直接锁定大写（可配置）。 */
  capsLockOnShiftTap: boolean = false;
  /** 编辑器 inputPattern（ImeEditorFieldPolicy 判定数字/电话/日期字段）。 */
  inputPattern: number = 0;
  /** 敏感字段（密码/隐私），强制英文布局并禁用学习。 */
  sensitiveField: boolean = false;
  /** 阻塞态（录音/处理/可用性受限）：整体禁用交互。 */
  blocked: boolean = false;
  /** 显示字体族（空串回退系统默认）。 */
  fontFamily: string = '';
  /** 候选展开覆盖层可见态。 */
  candidateExpanded: boolean = false;
  /** 展开覆盖层音节绑定草稿。 */
  expandedDraft: string = '';
  /** 展开覆盖层候选列表。 */
  expandedItems: ImeExpandedCandidate[] = [];
  /** 展开覆盖层单字模式。 */
  expandedSingleOnly: boolean = false;
  /** 符号页快捷行符号值（空数组用默认 7 个符号）。 */
  symbolQuickValues: string[] = [];
}

/**
 * 候选提交帧载荷（对齐安卓 CandidateOffer L1996-1999）。
 * 经 T05 ImeFrameMailbox 容量 1 邮箱合帧后由 applyCandidates 应用。
 */
export class ImeTypingCandidateOffer {
  readonly items: ImeCandidateItem[];
  readonly preedit: string | null;
  readonly hint: string | null;
  readonly composition: string;
  readonly formatted: string | null;

  constructor(
    items: ImeCandidateItem[],
    preedit: string | null,
    hint: string | null = null,
    composition: string = '',
    formatted: string | null = null
  ) {
    this.items = items.slice();
    this.preedit = preedit;
    this.hint = hint;
    this.composition = composition;
    this.formatted = formatted;
  }
}

/**
 * 子面板展示态（对齐安卓 ImeTypingPanel.Presentation L299-330）。
 * 纯数据对象，可在配置变更/重建时保存并恢复。
 */
export class ImeTypingPresentation {
  tools: boolean;
  feature: boolean;
  ai: boolean;
  ink: boolean;
  position: boolean;
  scroll: number;
  editor: string | null;
  computer: boolean;

  constructor(
    tools: boolean = false,
    feature: boolean = false,
    ai: boolean = false,
    ink: boolean = false,
    position: boolean = false,
    scroll: number = 0,
    editor: string | null = null,
    computer: boolean = false
  ) {
    this.tools = tools;
    this.feature = feature;
    this.ai = ai;
    this.ink = ink;
    this.position = position;
    this.scroll = scroll;
    this.editor = editor;
    this.computer = computer;
  }

  equals(other: ImeTypingPresentation): boolean {
    return this.tools === other.tools &&
      this.feature === other.feature &&
      this.ai === other.ai &&
      this.ink === other.ink &&
      this.position === other.position &&
      this.scroll === other.scroll &&
      this.editor === other.editor &&
      this.computer === other.computer;
  }
}

/** 字段适配投影结果（密码/隐私与数字字段保护）。 */
export class ImeTypingFieldPolicyResult {
  readonly numeric: boolean;
  readonly sensitive: boolean;
  readonly preferEnglish: boolean;
  readonly preferNumericLayer: boolean;
  readonly learningAllowed: boolean;

  constructor(
    numeric: boolean,
    sensitive: boolean,
    preferEnglish: boolean,
    preferNumericLayer: boolean,
    learningAllowed: boolean
  ) {
    this.numeric = numeric;
    this.sensitive = sensitive;
    this.preferEnglish = preferEnglish;
    this.preferNumericLayer = preferNumericLayer;
    this.learningAllowed = learningAllowed;
  }
}

/* ------------------------------------------------------------------ */
/* 纯函数辅助（对齐安卓 service / panel 语义，可独立单测）              */
/* ------------------------------------------------------------------ */

/** 解析 ArkUI Area 长度（vp）；未知返回 0。 */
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

function sameNumberArray(a: number[], b: number[]): boolean {
  if (a === b) {
    return true;
  }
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

function sameStringArray(a: string[], b: string[]): boolean {
  if (a === b) {
    return true;
  }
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

function sameBooleanArray(a: boolean[], b: boolean[]): boolean {
  if (a === b) {
    return true;
  }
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

function sameFiveColumnSlots(a: ImeFiveColumnSlot[], b: ImeFiveColumnSlot[]): boolean {
  if (a === b) {
    return true;
  }
  if (a.length !== b.length) {
    return false;
  }
  for (let i: number = 0; i < a.length; i++) {
    const x: ImeFiveColumnSlot = a[i];
    const y: ImeFiveColumnSlot = b[i];
    if (x.col !== y.col || x.row !== y.row || x.rowSpan !== y.rowSpan) {
      return false;
    }
    if (x.spec.id !== y.spec.id || x.spec.label !== y.spec.label ||
      x.spec.action.kind !== y.spec.action.kind || x.spec.action.value !== y.spec.action.value) {
      return false;
    }
  }
  return true;
}

function sameExpandedItems(a: ImeExpandedCandidate[], b: ImeExpandedCandidate[]): boolean {
  if (a === b) {
    return true;
  }
  if (a.length !== b.length) {
    return false;
  }
  for (let i: number = 0; i < a.length; i++) {
    const x: ImeExpandedCandidate = a[i];
    const y: ImeExpandedCandidate = b[i];
    if (x.label !== y.label || x.singleChar !== y.singleChar ||
      x.authorized !== y.authorized || x.forgettable !== y.forgettable ||
      x.contentKey !== y.contentKey) {
      return false;
    }
  }
  return true;
}

/**
 * 编辑器 action → enter 标签（对齐安卓 OpenLessImeService.editorActionLabel）。
 * 多行/无 enter action → 换行/Return；search/send/go/next/done 对应中英文案。
 */
export function resolveImeTypingEnterLabel(
  editorAction: string,
  english: boolean,
  multiline: boolean = false
): string {
  const action: string = editorAction.toLowerCase();
  if (multiline || action === 'newline' || action === 'return' ||
    action === 'enter' || action === '') {
    return english ? IME_TYPING_DEFAULT_ENTER_LABEL_EN : IME_TYPING_DEFAULT_ENTER_LABEL_ZH;
  }
  switch (action) {
    case 'search':
      return english ? 'Search' : '搜索';
    case 'send':
      return english ? 'Send' : '发送';
    case 'go':
      return english ? 'Go' : '前往';
    case 'next':
      return english ? 'Next' : '下一项';
    case 'done':
      return english ? 'Done' : '完成';
    case 'previous':
      return english ? 'Previous' : '上一项';
    default:
      return english ? IME_TYPING_DEFAULT_ENTER_LABEL_EN : IME_TYPING_DEFAULT_ENTER_LABEL_ZH;
  }
}

/**
 * Shift 三态推进（对齐安卓 cycleEnglishShift）：
 * - 拼音模式：CAPS_LOCK ⇄ LOWER；
 * - 英文模式：LOWER → SHIFT → CAPS_LOCK → LOWER；
 * - capsLockOnShiftTap=true（可配置单击直接锁定大写）：
 *   LOWER/SHIFT → CAPS_LOCK，CAPS_LOCK → LOWER。
 */
export function resolveImeTypingShiftTap(
  current: ImeLetterCase,
  language: ImeTypingLanguage,
  capsLockOnShiftTap: boolean = false
): ImeLetterCase {
  if (language === ImeTypingLanguage.PINYIN) {
    return current === ImeLetterCase.CAPS_LOCK ? ImeLetterCase.LOWER : ImeLetterCase.CAPS_LOCK;
  }
  if (capsLockOnShiftTap) {
    return current === ImeLetterCase.CAPS_LOCK ? ImeLetterCase.LOWER : ImeLetterCase.CAPS_LOCK;
  }
  if (current === ImeLetterCase.LOWER) {
    return ImeLetterCase.SHIFT;
  }
  if (current === ImeLetterCase.SHIFT) {
    return ImeLetterCase.CAPS_LOCK;
  }
  return ImeLetterCase.LOWER;
}

/** 一次字母/文本提交后消耗一次性 Shift（CAPS_LOCK 保持）。 */
export function consumeImeTypingShift(current: ImeLetterCase): ImeLetterCase {
  return current === ImeLetterCase.SHIFT ? ImeLetterCase.LOWER : current;
}

/** 数字层切换：始终在 LETTERS ⇄ 非 LETTERS 间跳转（对齐安卓 handleEnglishBottomModeToggle）。 */
export function resolveImeTypingToggleNumbers(layer: ImeKeyboardLayer): ImeKeyboardLayer {
  return layer === ImeKeyboardLayer.LETTERS ? ImeKeyboardLayer.NUMBERS : ImeKeyboardLayer.LETTERS;
}

/** 符号层切换：SYMBOLS → NUMBERS，其余 → SYMBOLS（对齐安卓 handleEnglishRow3ModeToggle）。 */
export function resolveImeTypingToggleSymbols(layer: ImeKeyboardLayer): ImeKeyboardLayer {
  return layer === ImeKeyboardLayer.SYMBOLS ? ImeKeyboardLayer.NUMBERS : ImeKeyboardLayer.SYMBOLS;
}

/** 中英模式切换。 */
export function toggledImeTypingLatinMode(mode: ImeTypingLatinMode): ImeTypingLatinMode {
  return mode === ImeTypingLatinMode.PINYIN ? ImeTypingLatinMode.ENGLISH : ImeTypingLatinMode.PINYIN;
}

/** 解析持久化 `latin_input_mode` 值；缺失/非法按界面语言回退（对齐 restoreLatinInputMode）。 */
export function parseImeTypingLatinMode(raw: string | undefined, englishUi: boolean): ImeTypingLatinMode {
  if (raw === 'pinyin') {
    return ImeTypingLatinMode.PINYIN;
  }
  if (raw === 'english') {
    return ImeTypingLatinMode.ENGLISH;
  }
  return englishUi ? ImeTypingLatinMode.ENGLISH : ImeTypingLatinMode.PINYIN;
}

/** 持久化存储值（对齐 saveLatinInputMode 写入 name.lowercase()）。 */
export function imeTypingLatinModeStorageValue(mode: ImeTypingLatinMode): string {
  return mode === ImeTypingLatinMode.PINYIN ? 'pinyin' : 'english';
}

/**
 * 字段适配投影（ImeEditorFieldPolicy + 密码/隐私保护）：
 * - 数字/电话/日期/数字密码/小数/验证码字段 → numeric=true，优先数字层；
 * - 密码/隐私或数字字段 → preferEnglish=true（对齐安卓 onStartInput 强制英文）；
 * - 敏感字段或显式关闭个性化学习 → learningAllowed=false。
 */
export function resolveImeTypingFieldPolicy(
  inputPattern: number,
  sensitiveField: boolean,
  noPersonalizedLearning: boolean = false
): ImeTypingFieldPolicyResult {
  const numeric: boolean = ImeEditorFieldPolicy.prefersNumeric(inputPattern);
  const sensitive: boolean = sensitiveField || numeric;
  return new ImeTypingFieldPolicyResult(
    numeric,
    sensitive,
    sensitive,
    numeric,
    !sensitive && !noPersonalizedLearning
  );
}

/** 顶部数字行（对齐安卓 renderKeyboard 的 top_number_*，不进入拼音组合）。 */
export function buildImeTypingTopNumberRow(): ImeKeySpec[] {
  const row: ImeKeySpec[] = [];
  for (let i: number = 0; i < IME_TYPING_TOP_NUMBER_DIGITS.length; i++) {
    const digit: string = IME_TYPING_TOP_NUMBER_DIGITS.charAt(i);
    row.push(new ImeKeySpec('top_number_' + i.toString(), digit, ImeKeyAction.text(digit)));
  }
  return row;
}

/** 候选条左内缩：contentWidth / 6（符号页快捷行占位时为 0）。 */
export function resolveImeTypingBackInset(contentWidth: number): number {
  if (!Number.isFinite(contentWidth) || contentWidth <= 0) {
    return 0;
  }
  return Math.floor(contentWidth / IME_TYPING_BACK_INSET_DIVISOR);
}

/**
 * 由快照计算键位行（对齐安卓 renderKeyboard 的 baseLayout/formedLayout/layout）：
 * - SYMBOLS：symbolPage(symbolCategory)；
 * - 其他：rows(layer, language, letterCase, enterLabel, composing)；
 * - LETTERS 且 allowTopNumberRow：行首追加 10 键数字行（不影响长按/上滑）。
 * 分体形态不在此处复制 G/V，由 ImeKeyGrid 的 splitImeLetterRows 处理。
 */
export function resolveImeTypingLayout(snapshot: ImeTypingSnapshot): ImeKeySpec[][] {
  if (snapshot.layer === ImeKeyboardLayer.SYMBOLS) {
    const category: string = snapshot.symbolCategory.length > 0
      ? snapshot.symbolCategory : IME_TYPING_DEFAULT_SYMBOL_CATEGORY;
    return ImeKeyboardLayouts.symbolPage(category);
  }
  const language: ImeTypingLanguage = snapshot.sensitiveField
    ? ImeTypingLanguage.ENGLISH : snapshot.language;
  const composing: boolean = snapshot.composing || snapshot.preedit.length > 0;
  const enterLabel: string = snapshot.enterLabel.length > 0
    ? snapshot.enterLabel : IME_TYPING_DEFAULT_ENTER_LABEL_ZH;
  const rows: ImeKeySpec[][] = ImeKeyboardLayouts.rows(
    snapshot.layer,
    language,
    snapshot.letterCase,
    enterLabel,
    composing
  );
  if (snapshot.layer === ImeKeyboardLayer.LETTERS && snapshot.allowTopNumberRow) {
    const result: ImeKeySpec[][] = [buildImeTypingTopNumberRow()];
    for (let i: number = 0; i < rows.length; i++) {
      result.push(rows[i]);
    }
    return result;
  }
  return rows;
}

/** 打开 `openless_ime_ui` 偏好库。 */
export async function openImeTypingPreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_TYPING_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

/** 读取默认打字语言；缺失/失败回退界面语言。 */
export async function readImeTypingLatinMode(
  context: common.Context,
  englishUi: boolean
): Promise<ImeTypingLatinMode> {
  try {
    const store: preferences.Preferences = await openImeTypingPreferences(context);
    const raw: preferences.ValueType = await store.get(IME_TYPING_LATIN_MODE_KEY, '');
    const text: string = typeof raw === 'string' ? raw : '';
    return parseImeTypingLatinMode(text, englishUi);
  } catch (_) {
    return parseImeTypingLatinMode('', englishUi);
  }
}

/** 持久化默认打字语言到 `latin_input_mode`（pinyin / english）。 */
export async function saveImeTypingLatinMode(
  context: common.Context,
  mode: ImeTypingLatinMode
): Promise<void> {
  try {
    const store: preferences.Preferences = await openImeTypingPreferences(context);
    await store.put(IME_TYPING_LATIN_MODE_KEY, imeTypingLatinModeStorageValue(mode));
    await store.flush();
  } catch (_) {
    // 持久化失败不影响当前会话的显示模式。
  }
}

/* ------------------------------------------------------------------ */
/* 控制器（等价安卓命令式 API）                                          */
/* ------------------------------------------------------------------ */

/** 组件挂载到控制器时注册的回调集合。 */
export class ImeTypingPanelHandler {
  render: (snapshot: ImeTypingSnapshot) => void = (_snapshot: ImeTypingSnapshot): void => {};
  presentation: () => ImeTypingPresentation = (): ImeTypingPresentation => new ImeTypingPresentation();
  restorePresentation: (state: ImeTypingPresentation) => void =
    (_state: ImeTypingPresentation): void => {};
  coversCandidates: () => boolean = (): boolean => false;
  hasReplacingPanel: () => boolean = (): boolean => false;
  trimRenderCaches: (severe: boolean) => void = (_severe: boolean): void => {};
  submitCandidates: (items: ImeCandidateItem[], preedit: string | null, statusHint: string | null,
    composition: string, displayFrame: boolean, formatted: string | null) => void =
    (_items: ImeCandidateItem[], _preedit: string | null, _statusHint: string | null,
      _composition: string, _displayFrame: boolean, _formatted: string | null): void => {};
  setBlocked: (blocked: boolean) => void = (_blocked: boolean): void => {};
  setFontFamily: (fontFamily: string) => void = (_fontFamily: string): void => {};
  openTool: (toolId: string) => void = (_toolId: string): void => {};
  closePanels: () => void = (): void => {};
  setToolsPanel: (visible: boolean) => void = (_visible: boolean): void => {};
  setLocalPanel: (visible: boolean) => void = (_visible: boolean): void => {};
  setAiPanel: (visible: boolean) => void = (_visible: boolean): void => {};
  setStudioInk: (visible: boolean) => void = (_visible: boolean): void => {};
  setComputerPanel: (visible: boolean) => void = (_visible: boolean): void => {};
  setSymbolCategory: (category: string) => void = (_category: string): void => {};
  closeExpanded: () => void = (): void => {};
  cancelInteractions: (reason: ImeUiCancelReason) => void =
    (_reason: ImeUiCancelReason): void => {};
  setEmptyHint: (text: string) => void = (_text: string): void => {};
  setQuickChip: (label: string | null, onPaste: () => void, onDismiss: () => void) => void =
    (_label: string | null, _onPaste: () => void, _onDismiss: () => void): void => {};
  setPagination: (loader: (() => void) | null, source: string) => void =
    (_loader: (() => void) | null, _source: string): void => {};
  setRetryablePagination: (loader: ((done: () => void) => void) | null,
    source: string, expandedOnly: boolean) => void =
    (_loader: ((done: () => void) => void) | null, _source: string,
      _expandedOnly: boolean): void => {};
  setPredictionDismiss: (action: (() => void) | null) => void =
    (_action: (() => void) | null): void => {};
  setExpanded: (expanded: boolean) => void = (_expanded: boolean): void => {};
}

/** 宿主持有的打字面板控制器；组件 aboutToAppear 时 attach，aboutToDisappear 时 detach。 */
export class ImeTypingPanelController {
  private handler: ImeTypingPanelHandler | null = null;

  attach(handler: ImeTypingPanelHandler): void {
    this.handler = handler;
  }

  detach(): void {
    this.handler = null;
  }

  /** S2 单一投影入口：由快照产出 UI。 */
  render(snapshot: ImeTypingSnapshot): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.render(snapshot);
    }
  }

  /** 保存当前子面板展示态。 */
  presentation(): ImeTypingPresentation {
    const handler: ImeTypingPanelHandler | null = this.handler;
    return handler !== null ? handler.presentation() : new ImeTypingPresentation();
  }

  /** 恢复子面板展示态（配置变更/重建）。 */
  restorePresentation(state: ImeTypingPresentation): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.restorePresentation(state);
    }
  }

  /** 候选条是否被当前层/子面板遮蔽。 */
  coversCandidates(): boolean {
    const handler: ImeTypingPanelHandler | null = this.handler;
    return handler !== null ? handler.coversCandidates() : false;
  }

  /** 是否有替换键面、可折叠头部的子面板。 */
  hasReplacingPanel(): boolean {
    const handler: ImeTypingPanelHandler | null = this.handler;
    return handler !== null ? handler.hasReplacingPanel() : false;
  }

  /** 释放可重建 UI 缓存（severe=true 额外取消键面交互）。 */
  trimRenderCaches(severe: boolean = false): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.trimRenderCaches(severe);
    }
  }

  /** 提交候选（经 T05 mailbox 合帧；displayFrame=true 立即应用）。 */
  submitCandidates(
    items: ImeCandidateItem[],
    preedit: string | null = null,
    statusHint: string | null = null,
    composition: string = '',
    displayFrame: boolean = false,
    formatted: string | null = null
  ): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.submitCandidates(items, preedit, statusHint, composition, displayFrame, formatted);
    }
  }

  setBlocked(blocked: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setBlocked(blocked);
    }
  }

  setFontFamily(fontFamily: string): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setFontFamily(fontFamily);
    }
  }

  /** 对齐安卓 setLocalFont：同步候选条与键帽字体。 */
  setLocalFont(fontFamily: string): void {
    this.setFontFamily(fontFamily);
  }

  /** 对齐安卓 openTool：按工具 id 路由（含本地面板/动作）。 */
  openTool(toolId: string): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.openTool(toolId);
    }
  }

  closePanels(): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.closePanels();
    }
  }

  setToolsPanel(visible: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setToolsPanel(visible);
    }
  }

  setLocalPanel(visible: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setLocalPanel(visible);
    }
  }

  setAiPanel(visible: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setAiPanel(visible);
    }
  }

  setStudioInk(visible: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setStudioInk(visible);
    }
  }

  setComputerPanel(visible: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setComputerPanel(visible);
    }
  }

  setSymbolCategory(category: string): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setSymbolCategory(category);
    }
  }

  closeExpanded(): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.closeExpanded();
    }
  }

  cancelInteractions(reason: ImeUiCancelReason = ImeUiCancelReason.EXPLICIT): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.cancelInteractions(reason);
    }
  }

  setEmptyHint(text: string): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setEmptyHint(text);
    }
  }

  setQuickChip(
    label: string | null,
    onPaste: () => void = (): void => {},
    onDismiss: () => void = (): void => {}
  ): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setQuickChip(label, onPaste, onDismiss);
    }
  }

  setPagination(loader: (() => void) | null, source: string = ''): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setPagination(loader, source);
    }
  }

  setRetryablePagination(
    loader: ((done: () => void) => void) | null,
    source: string = '',
    expandedOnly: boolean = false
  ): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setRetryablePagination(loader, source, expandedOnly);
    }
  }

  setPredictionDismiss(action: (() => void) | null): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setPredictionDismiss(action);
    }
  }

  setExpanded(expanded: boolean): void {
    const handler: ImeTypingPanelHandler | null = this.handler;
    if (handler !== null) {
      handler.setExpanded(expanded);
    }
  }
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeTypingPanel {
  /** 语义调色板（T01）；主题切换只换色不重建根。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 英文界面文案开关。 */
  @Prop english: boolean = false;
  /** 键盘形态（Normal/Left/Right/Floating/Split，由外壳下发）。 */
  @Prop form: ImeKeyboardForm = ImeKeyboardForm.Normal;
  /** 键字号档（20/22/24/26，对应 ImeKeyGrid fontGear）。 */
  @Prop fontGear: number = IME_KEY_FONT_DEFAULT_SIZE;
  /** 候选字号档（0 小 16 / 1 中 18.5 / 2 大 22）。 */
  @Prop candidateGear: number = 1;
  /** 减少动效（T01 motion.reduced）。 */
  @Prop reduceMotion: boolean = false;
  /** 动效门禁阻断（ImeMotionGate.blocked）。 */
  @Prop motionBlocked: boolean = false;
  /** 当前选中的输入方式 id（工具分页器高亮）。 */
  @Prop selectedInputChoice: string = '';
  /** 持久化的可见工具 id（透传头部；空数组由头部自行读偏好）。 */
  @Prop visibleTools: string[] = [];
  /** 剪贴板胶囊主文案（透传头部）。 */
  @Prop clipboardText: string = '';
  /** 剪贴板公式文案（非空时符号快捷行让位，对齐 Android equationVisible）。 */
  @Prop clipboardEquation: string = '';
  /**
   * 是否由面板把干净点按分发为 onKeyAction（默认 true）。
   * 宿主若用 T22 + onRawTouch 全量仲裁点击语义，置 false 避免重复派发；
   * ShowKeyboardModes / symbol_category_* / numeric_emoji 等展现层本地拦截
   * 始终生效。
   */
  @Prop dispatchTapActions: boolean = true;

  /** 可选命令控制器（全量命令式 API）。 */
  controller: ImeTypingPanelController | null = null;

  /* ---------------- 交互回调（全部由宿主注入，只通知不改宿主状态） ---------------- */

  /** 键位动作上抛（Text/Shift/Backspace/Space/Language/ToggleNumbers/ToggleSymbols/Enter）。 */
  onKeyAction: (action: ImeKeyAction) => void = (_action: ImeKeyAction): void => {};
  /** 字面数字/运算符直通（对齐安卓 onDirectKey）；未绑定时回退 onKeyAction。 */
  onDirectKey?: (value: string) => void;
  /** 原始触摸上抛 T04/T22（vp 网格坐标 + 指针 + 时间戳）。 */
  onRawTouch?: (sample: ImeKeyGridTouchSample) => void;
  /** 九键 重输/清空 回调。 */
  onT9Clear: () => void = (): void => {};
  /** 九键 分体互换状态变化。 */
  onT9SwapSidesChange: (swapped: boolean) => void = (_swapped: boolean): void => {};
  /** 切换系统输入法（🌐 / system 工具）。 */
  onSystemInputMethod: () => void = (): void => {};
  /** 预编辑光标移动请求；返回 false 时按安卓语义确认原文。 */
  onPreeditCursor: (position: number) => boolean = (_position: number): boolean => true;
  /** 原文确认（onPreeditCursor 被拒绝或用户点胶囊）。 */
  onCommitRawPreedit: () => void = (): void => {};
  /** 清除编码。 */
  onClearPreedit: () => void = (): void => {};
  /** 胶囊首次展开通知。 */
  onPreeditExpand: () => void = (): void => {};
  /** 胶囊展开态变化通知（宿主可据此隐藏头部）。 */
  onPreeditExpandedChange: (expanded: boolean) => void = (_expanded: boolean): void => {};
  /** 展开候选覆盖层显隐变化。 */
  onExpansionChanged: (expanded: boolean) => void = (_expanded: boolean): void => {};
  /** 打开键盘模式/形态选择弹窗（ShowKeyboardModes 按键，纯展现层）。 */
  onShowKeyboardModes: () => void = (): void => {};
  /** 工具请求（polish/translation/handwriting/kaomoji/customize/...）。 */
  onToolRequest: (toolId: string) => void = (_toolId: string): void => {};
  /** 头部工具动作转发（翻译 / 润色 / 拍照 / 语音）。 */
  onTranslation: () => void = (): void => {};
  onPolish: () => void = (): void => {};
  onCamera: () => void = (): void => {};
  onVoice: () => void = (): void => {};
  onKeyboardSettings: () => void = (): void => {};
  onModeStep: (direction: number) => void = (_direction: number): void => {};
  onHide: () => void = (): void => {};
  onClipboardPaste: () => void = (): void => {};
  onOpenClipboard: () => void = (): void => {};
  onCloseTransient: () => void = (): void => {};
  onExitFeature: () => void = (): void => {};
  onSelectKeyboardChoice: (choiceId: string) => void = (_choiceId: string): void => {};
  onSelectKeyboardForm: (selected: ImeKeyboardForm) => void =
    (_selected: ImeKeyboardForm): void => {};
  onToolPageChanged: (page: number) => void = (_page: number): void => {};
  /** 展开候选操作回调。 */
  onExpandedBack: () => void = (): void => {};
  onExpandedToggleMode: (singleOnly: boolean) => void = (_singleOnly: boolean): void => {};
  onExpandedFilter: (source: string, query: string | null) => void =
    (_source: string, _query: string | null): void => {};
  onExpandedSelect: (candidate: ImeExpandedCandidate, index: number) => void =
    (_candidate: ImeExpandedCandidate, _index: number): void => {};
  onExpandedForget: (candidate: ImeExpandedCandidate, index: number) => void =
    (_candidate: ImeExpandedCandidate, _index: number): void => {};
  /** 扩展条高度变化（AI 工具编辑器 / 输入到电脑；vp）。 */
  onExtensionHeightChanged: (heightVp: number) => void = (_heightVp: number): void => {};
  /** 恢复展示态时重建编辑器会话（宿主若有 feature studio 会话）。 */
  onRestoreEditor: (editorId: string) => void = (_editorId: string): void => {};

  /* ---------------- 渲染状态（全部由 render(snapshot) 投影） ---------------- */

  @State private layer: ImeKeyboardLayer = ImeKeyboardLayer.LETTERS;
  @State private language: ImeTypingLanguage = ImeTypingLanguage.PINYIN;
  @State private letterCase: ImeLetterCase = ImeLetterCase.LOWER;
  @State private enterLabel: string = IME_TYPING_DEFAULT_ENTER_LABEL_ZH;
  @State private composing: boolean = false;
  @State private preedit: string = '';
  @State private preeditCursor: number = -1;
  @State private preeditExpanded: boolean = false;
  @State private symbolCategory: string = IME_TYPING_DEFAULT_SYMBOL_CATEGORY;
  @State private keyboardChoice: string = '';
  @State private gridRows: ImeKeySpec[][] = [];
  @State private gridMode: ImeKeyGridMode = ImeKeyGridMode.Weighted;
  @State private fiveColumnSlots: ImeFiveColumnSlot[] = [];
  @State private columnWeights: number[] = [];
  @State private splitInsetRows: boolean[] = [];
  @State private t9SwapSides: boolean = false;
  @State private allowTopNumberRow: boolean = false;
  @State private capsLockOnShiftTap: boolean = false;
  @State private inputPattern: number = 0;
  @State private sensitiveField: boolean = false;
  @State private blocked: boolean = false;
  @State private fontFamily: string = '';
  @State private candidateExpanded: boolean = false;
  @State private expandedDraft: string = '';
  @State private expandedItems: ImeExpandedCandidate[] = [];
  @State private expandedSingleOnly: boolean = false;
  @State private symbolQuickValues: string[] = [];

  /* ---------------- 候选呈现状态（applyCandidates 投影） ---------------- */

  @State private candidateCount: number = 0;
  @State private mathCandidates: boolean = false;
  @State private quickChipVisible: boolean = false;

  /* ---------------- 子面板展示态（Presentation） ---------------- */

  @State private toolsVisible: boolean = false;
  @State private featureOpen: boolean = false;
  @State private aiVisible: boolean = false;
  @State private inkVisible: boolean = false;
  @State private positionVisible: boolean = false;
  @State private positionScroll: number = 0;
  @State private editorId: string = '';
  @State private computerVisible: boolean = false;
  @State private panelWidth: number = 0;

  /* ---------------- 内部非渲染状态 ---------------- */

  private uiTrace: ImeUiTrace = new ImeUiTrace();
  private candidateStripController: ImeCandidateStripController =
    new ImeCandidateStripController();
  private expandedController: ImeExpandedOverlayController =
    new ImeExpandedOverlayController();
  private candidateMailbox: ImeFrameMailbox<ImeTypingCandidateOffer> | null = null;
  private alive: boolean = true;
  private lastSnapshotSymbolCategory: string = '';
  private gridLayoutSignature: string = '';

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.alive = true;
    this.refreshGridRows();
    this.candidateMailbox = new ImeFrameMailbox<ImeTypingCandidateOffer>(
      (task: () => void): void => {
        setTimeout((): void => {
          task();
        }, 16);
      },
      (offer: ImeTypingCandidateOffer): void => {
        this.applyCandidates(offer);
      },
      this.uiTrace
    );
    const controller: ImeTypingPanelController | null = this.controller;
    if (controller !== null) {
      controller.attach(this.createHandler());
    }
  }

  aboutToDisappear(): void {
    this.alive = false;
    const mailbox: ImeFrameMailbox<ImeTypingCandidateOffer> | null = this.candidateMailbox;
    if (mailbox !== null) {
      mailbox.cancel();
    }
    this.candidateMailbox = null;
    this.candidateStripController.cancelInteractions(ImeUiCancelReason.DETACHED);
    const controller: ImeTypingPanelController | null = this.controller;
    if (controller !== null) {
      controller.detach();
    }
  }

  private createHandler(): ImeTypingPanelHandler {
    const handler: ImeTypingPanelHandler = new ImeTypingPanelHandler();
    handler.render = (snapshot: ImeTypingSnapshot): void => {
      this.applySnapshot(snapshot);
    };
    handler.presentation = (): ImeTypingPresentation => {
      return this.currentPresentation();
    };
    handler.restorePresentation = (state: ImeTypingPresentation): void => {
      this.applyPresentation(state);
    };
    handler.coversCandidates = (): boolean => {
      return this.coversCandidatesInternal();
    };
    handler.hasReplacingPanel = (): boolean => {
      return this.hasReplacingPanelInternal();
    };
    handler.trimRenderCaches = (severe: boolean): void => {
      this.trimRenderCachesInternal(severe);
    };
    handler.submitCandidates = (
      items: ImeCandidateItem[],
      preedit: string | null,
      statusHint: string | null,
      composition: string,
      displayFrame: boolean,
      formatted: string | null
    ): void => {
      this.submitCandidatesInternal(items, preedit, statusHint, composition, displayFrame, formatted);
    };
    handler.setBlocked = (blocked: boolean): void => {
      this.blocked = blocked;
      this.candidateStripController.setBlocked(blocked);
      if (blocked) {
        this.candidateExpanded = false;
      }
    };
    handler.setFontFamily = (fontFamily: string): void => {
      this.setFontFamilyInternal(fontFamily);
    };
    handler.openTool = (toolId: string): void => {
      this.handleToolbarAction(toolId);
    };
    handler.closePanels = (): void => {
      this.closePanelsInternal();
    };
    handler.setToolsPanel = (visible: boolean): void => {
      this.toolsVisible = visible;
      if (visible) {
        this.cancelInteractionsInternal(ImeUiCancelReason.REPLACED);
      }
    };
    handler.setLocalPanel = (visible: boolean): void => {
      this.positionVisible = visible;
    };
    handler.setAiPanel = (visible: boolean): void => {
      this.aiVisible = visible;
      this.notifyExtensionHeight();
    };
    handler.setStudioInk = (visible: boolean): void => {
      this.inkVisible = visible;
    };
    handler.setComputerPanel = (visible: boolean): void => {
      this.computerVisible = visible;
      this.notifyExtensionHeight();
    };
    handler.setSymbolCategory = (category: string): void => {
      this.applySymbolCategory(category);
    };
    handler.closeExpanded = (): void => {
      this.closeExpandedOverlay();
    };
    handler.cancelInteractions = (reason: ImeUiCancelReason): void => {
      this.cancelInteractionsInternal(reason);
    };
    handler.setEmptyHint = (text: string): void => {
      this.candidateStripController.setEmptyHint(text);
    };
    handler.setQuickChip = (label: string | null, onPaste: () => void, onDismiss: () => void): void => {
      this.handleSetQuickChip(label, onPaste, onDismiss);
    };
    handler.setPagination = (loader: (() => void) | null, source: string): void => {
      this.candidateStripController.setPagination(loader, source);
    };
    handler.setRetryablePagination = (
      loader: ((done: () => void) => void) | null,
      source: string,
      expandedOnly: boolean
    ): void => {
      this.candidateStripController.setRetryablePagination(loader, source, expandedOnly);
    };
    handler.setPredictionDismiss = (action: (() => void) | null): void => {
      this.candidateStripController.setPredictionDismiss(action);
    };
    handler.setExpanded = (expanded: boolean): void => {
      this.candidateExpanded = expanded;
      if (!expanded) {
        this.candidateStripController.closeExpanded();
      }
    };
    return handler;
  }

  /* ---------------------------------------------------------------- */
  /* S2 投影：render(snapshot)                                          */
  /* ---------------------------------------------------------------- */

  private buildGridRows(): ImeKeySpec[][] {
    const snapshot: ImeTypingSnapshot = new ImeTypingSnapshot();
    snapshot.layer = this.layer;
    snapshot.language = this.language;
    snapshot.letterCase = this.letterCase;
    snapshot.enterLabel = this.enterLabel;
    snapshot.composing = this.composing;
    snapshot.preedit = this.preedit;
    snapshot.symbolCategory = this.symbolCategory;
    snapshot.allowTopNumberRow = this.allowTopNumberRow;
    snapshot.sensitiveField = this.sensitiveField;
    return resolveImeTypingLayout(snapshot);
  }

  private rowsSignature(rows: ImeKeySpec[][]): string {
    let signature: string = '';
    for (let r: number = 0; r < rows.length; r++) {
      const row: ImeKeySpec[] = rows[r];
      signature += row.length.toString() + ':';
      for (let c: number = 0; c < row.length; c++) {
        const spec: ImeKeySpec = row[c];
        signature += spec.id + '|' + spec.label + '|' + spec.action.kind + '|' +
          spec.action.value + '|' + spec.weight.toString() + '|' +
          (spec.secondary !== null ? spec.secondary : '') + '|' +
          (spec.auxiliary ? '1' : '0') + '|' + spec.shiftCase + ';';
      }
    }
    return signature;
  }

  /** 仅在布局实际变化时更新 gridRows，避免候选合帧/重复投影误取消按键。 */
  private refreshGridRows(): void {
    const next: ImeKeySpec[][] = this.buildGridRows();
    const signature: string = this.rowsSignature(next);
    if (signature === this.gridLayoutSignature) {
      return;
    }
    this.gridLayoutSignature = signature;
    this.gridRows = next;
  }

  /** 对齐安卓 renderKeyboard：单一快照投影，不直改宿主数据。 */
  private applySnapshot(snapshot: ImeTypingSnapshot): void {
    if (!this.alive) {
      return;
    }
    const previousLayer: ImeKeyboardLayer = this.layer;
    const previousLanguage: ImeTypingLanguage = this.language;
    const language: ImeTypingLanguage = snapshot.sensitiveField
      ? ImeTypingLanguage.ENGLISH : snapshot.language;
    // 符号分类由面板本地维护（对齐安卓 symbolCategory）：仅当快照带来
    // 新的非空分类时覆盖，重复同一快照值不覆盖用户在符号页里的选择。
    let category: string = this.symbolCategory;
    if (snapshot.symbolCategory.length > 0 &&
      snapshot.symbolCategory !== this.lastSnapshotSymbolCategory) {
      category = snapshot.symbolCategory;
      this.lastSnapshotSymbolCategory = snapshot.symbolCategory;
    }
    if (category.length === 0) {
      category = IME_TYPING_DEFAULT_SYMBOL_CATEGORY;
    }
    const composing: boolean = snapshot.composing || snapshot.preedit.length > 0;
    const enterLabel: string = snapshot.enterLabel.length > 0
      ? snapshot.enterLabel : this.localized(IME_TYPING_DEFAULT_ENTER_LABEL_ZH, IME_TYPING_DEFAULT_ENTER_LABEL_EN);

    this.layer = snapshot.layer;
    this.language = language;
    this.letterCase = snapshot.letterCase;
    this.enterLabel = enterLabel;
    this.composing = composing;
    this.preedit = snapshot.preedit;
    this.preeditCursor = snapshot.preeditCursor;
    this.preeditExpanded = snapshot.preedit.length > 0 && snapshot.preeditExpanded && !snapshot.blocked;
    this.symbolCategory = category;
    this.keyboardChoice = snapshot.keyboardChoice;
    this.gridMode = snapshot.gridMode;
    if (!sameFiveColumnSlots(this.fiveColumnSlots, snapshot.fiveColumnSlots)) {
      this.fiveColumnSlots = snapshot.fiveColumnSlots.slice();
    }
    if (!sameNumberArray(this.columnWeights, snapshot.columnWeights)) {
      this.columnWeights = snapshot.columnWeights.slice();
    }
    if (!sameBooleanArray(this.splitInsetRows, snapshot.splitInsetRows)) {
      this.splitInsetRows = snapshot.splitInsetRows.slice();
    }
    this.t9SwapSides = snapshot.t9SwapSides;
    this.allowTopNumberRow = snapshot.allowTopNumberRow;
    this.capsLockOnShiftTap = snapshot.capsLockOnShiftTap;
    this.inputPattern = snapshot.inputPattern;
    this.sensitiveField = snapshot.sensitiveField;
    this.blocked = snapshot.blocked;
    this.fontFamily = snapshot.fontFamily;
    this.candidateExpanded = snapshot.candidateExpanded;
    this.expandedDraft = snapshot.expandedDraft;
    if (!sameExpandedItems(this.expandedItems, snapshot.expandedItems)) {
      this.expandedItems = snapshot.expandedItems.slice();
    }
    this.expandedSingleOnly = snapshot.expandedSingleOnly;
    if (!sameStringArray(this.symbolQuickValues, snapshot.symbolQuickValues)) {
      this.symbolQuickValues = snapshot.symbolQuickValues.slice();
    }
    this.refreshGridRows();
    this.candidateStripController.setBlocked(snapshot.blocked);

    if (previousLayer !== snapshot.layer || previousLanguage !== language) {
      // 层/语言切换：旧指针语义失效，取消在途按键（对齐安卓 cancelInteractions）。
      this.cancelGridTouch();
      if (snapshot.layer !== ImeKeyboardLayer.LETTERS) {
        this.candidateStripController.closeExpanded();
        if (this.candidateExpanded) {
          this.candidateExpanded = false;
          this.onExpansionChanged(false);
        }
      }
    }
    if (snapshot.preedit.length === 0) {
      this.preeditExpanded = false;
    }
  }

  /* ---------------------------------------------------------------- */
  /* Presentation 保存/恢复                                             */
  /* ---------------------------------------------------------------- */

  private currentPresentation(): ImeTypingPresentation {
    return new ImeTypingPresentation(
      this.toolsVisible,
      this.featureOpen,
      this.aiVisible,
      this.inkVisible,
      this.positionVisible,
      this.positionScroll,
      this.editorId.length > 0 ? this.editorId : null,
      this.computerVisible
    );
  }

  /** 对齐安卓 restorePresentation L305-330。 */
  private applyPresentation(state: ImeTypingPresentation): void {
    this.toolsVisible = state.tools;
    this.featureOpen = state.feature;
    this.editorId = state.editor !== null ? state.editor : '';
    this.aiVisible = state.ai;
    this.computerVisible = state.computer;
    this.inkVisible = state.ink;
    this.positionVisible = state.position;
    this.positionScroll = state.scroll;
    if (state.editor !== null) {
      this.onRestoreEditor(state.editor);
    }
    this.notifyExtensionHeight();
  }

  private extensionHeightVp(): number {
    let height: number = 0;
    if (this.aiVisible) {
      height += this.editorId.length > 0
        ? IME_TYPING_TOOL_EDITOR_HEIGHT_VP : IME_TYPING_AI_PANEL_HEIGHT_VP;
    }
    if (this.computerVisible) {
      height += IME_TYPING_COMPUTER_EXTENSION_HEIGHT_VP;
    }
    return height;
  }

  private notifyExtensionHeight(): void {
    this.onExtensionHeightChanged(this.extensionHeightVp());
  }

  /* ---------------------------------------------------------------- */
  /* 面板/子层显隐与遮蔽逻辑                                             */
  /* ---------------------------------------------------------------- */

  private hasSubPanelInternal(): boolean {
    return this.toolsVisible || this.positionVisible || this.aiVisible ||
      this.computerVisible || this.inkVisible;
  }

  /** 对齐安卓 hasReplacingPanel：替换键面且折叠头部的子面板。 */
  private hasReplacingPanelInternal(): boolean {
    return this.hasSubPanelInternal() &&
      !(this.aiVisible && this.editorId.length > 0) &&
      !this.computerVisible;
  }

  /** 对齐安卓 coversCandidates：非字母层或子面板覆盖键面时遮蔽候选条。 */
  private coversCandidatesInternal(): boolean {
    return this.layer !== ImeKeyboardLayer.LETTERS || this.toolsVisible || this.positionVisible;
  }

  private headerExpanded(): boolean {
    const nested: boolean = this.hasReplacingPanelInternal() || this.candidateExpanded;
    return nested || this.layer !== ImeKeyboardLayer.LETTERS;
  }

  private headerAllowChip(): boolean {
    return !(this.hasReplacingPanelInternal() || this.candidateExpanded);
  }

  private headerHidden(): boolean {
    return this.preeditExpanded && this.preeditVisible();
  }

  private preeditVisible(): boolean {
    return this.preedit.length > 0 && !this.blocked && !this.candidateExpanded &&
      !this.featureOpen && !this.inkVisible && !this.hasSubPanelInternal() &&
      !this.coversCandidatesInternal();
  }

  private candidateStripVisible(): boolean {
    if (this.candidateExpanded) {
      return false;
    }
    const hasContent: boolean = this.candidateCount > 0 || this.preedit.length > 0 ||
      this.quickChipVisible;
    if (!hasContent) {
      return false;
    }
    const showMath: boolean = this.mathCandidates && !this.hasSubPanelInternal() &&
      this.layer !== ImeKeyboardLayer.LETTERS;
    return !this.coversCandidatesInternal() || showMath;
  }

  /** 符号快捷行：仅符号页、无子面板、无公式胶囊、非数学候选时显示。 */
  private symbolQuickVisible(): boolean {
    if (this.layer !== ImeKeyboardLayer.SYMBOLS) {
      return false;
    }
    if (this.hasSubPanelInternal() || this.candidateExpanded) {
      return false;
    }
    if (this.clipboardEquation.trim().length > 0) {
      return false;
    }
    if (this.mathCandidates) {
      return false;
    }
    return true;
  }

  private candidateLeftInsetVp(): number {
    if (this.hasSubPanelInternal() || this.layer !== ImeKeyboardLayer.LETTERS) {
      return resolveImeTypingBackInset(this.panelWidth);
    }
    return 0;
  }

  private resolvedSymbolQuickValues(): string[] {
    const source: string[] = this.symbolQuickValues.length > 0
      ? this.symbolQuickValues : IME_TYPING_SYMBOL_QUICK_DEFAULT_VALUES;
    const limit: number = Math.min(source.length, IME_TYPING_SYMBOL_QUICK_MAX_VALUES);
    const values: string[] = [];
    for (let i: number = 0; i < limit; i++) {
      values.push(source[i]);
    }
    return values;
  }

  private bodyReplacement(): boolean {
    return this.candidateExpanded || this.toolsVisible || this.positionVisible ||
      this.inkVisible || this.aiVisible || this.computerVisible;
  }

  /* ---------------------------------------------------------------- */
  /* 候选提交（T05 mailbox lease）                                      */
  /* ---------------------------------------------------------------- */

  private submitCandidatesInternal(
    items: ImeCandidateItem[],
    preedit: string | null,
    statusHint: string | null,
    composition: string,
    displayFrame: boolean,
    formatted: string | null
  ): void {
    if (!this.alive) {
      return;
    }
    const offer: ImeTypingCandidateOffer = new ImeTypingCandidateOffer(
      items,
      preedit,
      statusHint,
      composition,
      formatted
    );
    const mailbox: ImeFrameMailbox<ImeTypingCandidateOffer> | null = this.candidateMailbox;
    if (mailbox === null) {
      this.applyCandidates(offer);
      return;
    }
    if (displayFrame) {
      // 服务端已持有容量 1 帧，避免再叠加一帧 VSync 延迟（对齐安卓 L2007）。
      mailbox.cancel();
      this.applyCandidates(offer);
    } else {
      mailbox.offer(offer);
    }
  }

  /** 对齐安卓 applyCandidates：应用候选帧（结构一致的候选条/胶囊/展开态）。 */
  private applyCandidates(offer: ImeTypingCandidateOffer): void {
    if (!this.alive) {
      return;
    }
    const preeditText: string = offer.formatted !== null && offer.formatted.length > 0
      ? offer.formatted
      : (offer.preedit !== null ? offer.preedit : '');
    this.preedit = preeditText;
    if (preeditText.length === 0) {
      this.preeditExpanded = false;
      this.preeditCursor = -1;
    } else if (this.preeditCursor < 0) {
      this.preeditCursor = -1;
    }
    this.composing = preeditText.length > 0;
    this.candidateCount = offer.items.length;
    this.mathCandidates = offer.items.length > 0 &&
      offer.items[0].identity.source === 'actor:math';
    const prediction: boolean = this.isPredictionItems(offer.items);
    this.candidateStripController.setPredictionDismiss(
      prediction ? (): void => {
        this.onClearPreedit();
      } : null
    );
    const emptyHint: string | null = this.isProblemHint(offer.hint) ? offer.hint : null;
    // 候选条 preedit 传 null：编码由 T20 胶囊独立展示（对齐安卓 L2058）。
    this.candidateStripController.submit(
      offer.items,
      '',
      emptyHint,
      offer.composition,
      true
    );
    this.candidateStripController.setBlocked(this.blocked);
    this.refreshGridRows();
  }

  private isPredictionItems(items: ImeCandidateItem[]): boolean {
    if (items.length === 0) {
      return false;
    }
    for (let i: number = 0; i < items.length; i++) {
      const source: string = items[i].identity.source;
      if (source !== 'actor:prediction' && source !== 'rime-prediction') {
        return false;
      }
    }
    return true;
  }

  /** 对齐安卓 inputStatus 的异常提示关键词判定。 */
  private isProblemHint(hint: string | null): boolean {
    if (hint === null || hint.length === 0) {
      return false;
    }
    const keywords: string[] = [
      '未知', '未完成', '不可用', '未确认', '不再支持', '繁忙', '失败', '未识别', '未接收'
    ];
    for (let i: number = 0; i < keywords.length; i++) {
      if (hint.indexOf(keywords[i]) >= 0) {
        return true;
      }
    }
    return false;
  }

  private handleSetQuickChip(
    label: string | null,
    onPaste: () => void,
    onDismiss: () => void
  ): void {
    const visible: boolean = label !== null && label.trim().length > 0 && this.preedit.length === 0;
    this.quickChipVisible = visible;
    this.candidateStripController.setQuickChip(visible ? label : null, onPaste, onDismiss);
  }

  /* ---------------------------------------------------------------- */
  /* 键动作分发（本地拦截展现层语义，其余上抛宿主）                       */
  /* ---------------------------------------------------------------- */

  /** 对齐安卓 completeKey：本地拦截 none/text 语义并分发。 */
  private handleGridKeyTap(spec: ImeKeySpec): void {
    if (this.blocked) {
      return;
    }
    if (spec.id === 'numeric_emoji') {
      this.onToolRequest('kaomoji');
      return;
    }
    if (spec.action.kind === ImeKeyActionKind.ShowKeyboardModes) {
      // 纯展现语义：打开键盘模式/形态弹窗，绝不转发给宿主当文本。
      this.onShowKeyboardModes();
      return;
    }
    if (spec.id.startsWith('symbol_category_')) {
      const raw: string = spec.id.substring('symbol_category_'.length);
      const index: number = Number.parseInt(raw, 10);
      if (!Number.isNaN(index) && index >= 0 &&
        index < ImeKeyboardLayouts.symbolCategories.length) {
        this.applySymbolCategory(ImeKeyboardLayouts.symbolCategories[index]);
      }
      return;
    }
    if (!this.dispatchTapActions) {
      return;
    }
    const action: ImeKeyAction = spec.action;
    if (action.kind === ImeKeyActionKind.Text && this.isDirectLiteralKey(spec, action.value)) {
      const direct: ((value: string) => void) | undefined = this.onDirectKey;
      if (direct !== undefined) {
        direct(action.value);
        return;
      }
    }
    this.onKeyAction(action);
  }

  private isDirectLiteralKey(spec: ImeKeySpec, value: string): boolean {
    if (spec.id.startsWith('top_number_') || spec.id.startsWith('number_')) {
      return true;
    }
    if (spec.id.startsWith('numeric_symbol_')) {
      return value === '+' || value === '-' || value === '*' || value === '/' || value === '.';
    }
    return false;
  }

  private emitKeyAction(action: ImeKeyAction): void {
    if (this.blocked) {
      return;
    }
    this.onKeyAction(action);
  }

  private applySymbolCategory(category: string): void {
    if (this.blocked || category.length === 0 || category === this.symbolCategory) {
      return;
    }
    this.symbolCategory = category;
    this.refreshGridRows();
  }

  private handleSymbolQuickTap(value: string): void {
    if (this.blocked) {
      return;
    }
    this.onKeyAction(ImeKeyAction.text(value));
  }

  /* ---------------------------------------------------------------- */
  /* 子面板路由（对齐安卓 openTool / onTools）                           */
  /* ---------------------------------------------------------------- */

  /** 头部品牌键：有子面板/展开候选/非字母层先收起，否则打开工具面板。 */
  private handleHeaderTools(): void {
    if (this.blocked) {
      return;
    }
    if (this.hasSubPanelInternal() || this.candidateExpanded ||
      this.layer !== ImeKeyboardLayer.LETTERS) {
      this.closePanelsInternal();
      if (this.layer !== ImeKeyboardLayer.LETTERS) {
        this.emitKeyAction(ImeKeyAction.TOGGLE_NUMBERS);
      }
      return;
    }
    this.cancelGridTouch();
    this.candidateStripController.closeExpanded();
    this.toolsVisible = true;
  }

  private handleToolbarAction(toolId: string): void {
    if (this.blocked) {
      return;
    }
    if (toolId === 'voice') {
      this.onVoice();
      return;
    }
    const computerWasShowing: boolean = toolId === 'computer' && this.computerVisible;
    this.closePanelsInternal();
    if (computerWasShowing) {
      return;
    }
    switch (toolId) {
      case 'system':
        this.onSystemInputMethod();
        break;
      case 'settings':
        this.onKeyboardSettings();
        break;
      case 'resize':
        this.positionVisible = true;
        break;
      case 'numbers':
        if (this.layer === ImeKeyboardLayer.LETTERS) {
          this.emitKeyAction(ImeKeyAction.TOGGLE_NUMBERS);
        } else if (this.layer === ImeKeyboardLayer.SYMBOLS) {
          this.emitKeyAction(ImeKeyAction.TOGGLE_SYMBOLS);
        }
        break;
      case 'symbols':
        if (this.layer !== ImeKeyboardLayer.SYMBOLS) {
          this.emitKeyAction(ImeKeyAction.TOGGLE_SYMBOLS);
        }
        break;
      case 'language':
        this.emitKeyAction(ImeKeyAction.LANGUAGE);
        break;
      case 'kaomoji':
        this.onToolRequest('kaomoji');
        break;
      case 'clipboard':
        this.onOpenClipboard();
        break;
      case 'camera':
        this.onCamera();
        break;
      case 'computer':
        this.computerVisible = true;
        break;
      case 'customize':
        this.onToolRequest('customize');
        break;
      case 'modes':
        this.onShowKeyboardModes();
        break;
      case 'floating':
        this.onSelectKeyboardForm(
          this.form === ImeKeyboardForm.Floating
            ? ImeKeyboardForm.Normal : ImeKeyboardForm.Floating
        );
        break;
      case 'onehand':
        this.onSelectKeyboardForm(ImeKeyboardForm.Right);
        break;
      case 'polish':
        this.featureOpen = true;
        this.aiVisible = true;
        this.editorId = IME_TYPING_EDITOR_POLISH;
        this.onToolRequest('polish');
        break;
      case 'translation':
        this.featureOpen = true;
        this.aiVisible = true;
        this.editorId = IME_TYPING_EDITOR_TRANSLATION;
        this.onToolRequest('translation');
        break;
      case 'handwriting':
        this.featureOpen = true;
        this.inkVisible = true;
        this.onToolRequest('handwriting');
        break;
      default:
        this.onToolRequest(toolId);
        break;
    }
    this.notifyExtensionHeight();
  }

  /** 对齐安卓 closePanels：收起全部子面板与展开候选，退出特性会话。 */
  private closePanelsInternal(): void {
    this.uiTrace.cancel(ImeUiCancelReason.EXPLICIT);
    this.cancelGridTouch();
    if (this.featureOpen) {
      this.featureOpen = false;
      this.onExitFeature();
    }
    this.toolsVisible = false;
    this.candidateStripController.closeExpanded();
    this.positionVisible = false;
    this.aiVisible = false;
    this.inkVisible = false;
    this.computerVisible = false;
    this.editorId = '';
    if (this.candidateExpanded) {
      this.candidateExpanded = false;
      this.onExpansionChanged(false);
    }
    this.notifyExtensionHeight();
  }

  /* ---------------------------------------------------------------- */
  /* 取消/缓存/字体                                                     */
  /* ---------------------------------------------------------------- */

  private cancelGridTouch(): void {
    // 重新投影键位行触发 ImeKeyGrid @Watch(handleLayoutInputChange)：
    // 取消在途指针并重建布局（对齐安卓 grid.cancelTouch）。
    const next: ImeKeySpec[][] = this.buildGridRows();
    this.gridLayoutSignature = this.rowsSignature(next);
    this.gridRows = next;
  }

  private cancelInteractionsInternal(reason: ImeUiCancelReason): void {
    this.uiTrace.cancel(reason);
    this.candidateStripController.cancelInteractions(reason);
    this.cancelGridTouch();
  }

  /** 对齐安卓 trimRenderCaches(severe)：释放可重建 UI 缓存，不动模型。 */
  private trimRenderCachesInternal(severe: boolean): void {
    this.candidateStripController.trimRenderCaches();
    if (severe) {
      this.cancelGridTouch();
    }
    this.uiTrace.record(ImeUiTraceEvent.CACHE_CLEAR, severe ? 1 : 0);
  }

  /** 对齐安卓 setLocalFont：候选条 fontFamily 与键帽同源更新。 */
  private setFontFamilyInternal(fontFamily: string): void {
    if (this.fontFamily === fontFamily) {
      return;
    }
    this.fontFamily = fontFamily;
    this.cancelGridTouch();
  }

  private closeExpandedOverlay(): void {
    const wasExpanded: boolean = this.candidateExpanded;
    this.candidateExpanded = false;
    this.candidateStripController.closeExpanded();
    if (wasExpanded) {
      this.onExpansionChanged(false);
    }
  }

  private handleStripExpansionChanged(expanded: boolean): void {
    if (this.candidateExpanded === expanded) {
      return;
    }
    this.candidateExpanded = expanded;
    this.onExpansionChanged(expanded);
  }

  private handlePreeditCursorFromStrip(position: number): void {
    const accepted: boolean = this.onPreeditCursor(position);
    if (!accepted) {
      this.onCommitRawPreedit();
    }
  }

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  /** 当前 hintMode（wubi/double 辅助标注，对齐安卓 nextHintMode）。 */
  currentHintMode(): string | null {
    if (this.language !== ImeTypingLanguage.PINYIN) {
      return null;
    }
    if (this.keyboardChoice === 'double' || this.keyboardChoice === 'wubi') {
      return this.keyboardChoice;
    }
    return null;
  }

  /** 计算下一次 Shift 点击后的字母大小写态（供宿主或本地测试复用）。 */
  nextLetterCase(): ImeLetterCase {
    return resolveImeTypingShiftTap(this.letterCase, this.language, this.capsLockOnShiftTap);
  }

  /** 当前字段策略投影（供宿主检查）。 */
  fieldPolicy(): ImeTypingFieldPolicyResult {
    return resolveImeTypingFieldPolicy(this.inputPattern, this.sensitiveField);
  }

  getCurrentPresentation(): ImeTypingPresentation {
    return this.currentPresentation();
  }

  /* ---------------------------------------------------------------- */
  /* Builders                                                          */
  /* ---------------------------------------------------------------- */

  @Builder
  symbolQuickRow() {
    Row() {
      ForEach(this.resolvedSymbolQuickValues(), (value: string, index: number) => {
        Text(value)
          .fontSize(IME_TYPING_SYMBOL_QUICK_FONT_VP)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textAlign(TextAlign.Center)
          .layoutWeight(1)
          .height('100%')
          .focusable(true)
          .accessibilityText(value)
          .onClick(() => {
            this.handleSymbolQuickTap(value);
          })
      }, (value: string, index: number) => 'symbol-quick-' + index.toString() + '-' + value)

      Text('×')
        .fontSize(IME_TYPING_SYMBOL_CLOSE_FONT_VP)
        .fontColor(this.palette.secondaryText)
        .maxLines(1)
        .textAlign(TextAlign.Center)
        .width(IME_TYPING_SYMBOL_CLOSE_WIDTH_VP)
        .height('100%')
        .focusable(true)
        .accessibilityText(this.localized('返回字母键盘', 'Back to letters'))
        .onClick(() => {
          this.emitKeyAction(ImeKeyAction.TOGGLE_NUMBERS);
        })
    }
    .width('100%')
    .height('100%')
    .padding({
      left: IME_TYPING_SYMBOL_QUICK_PADDING_H_VP,
      right: IME_TYPING_SYMBOL_QUICK_PADDING_H_VP
    })
    .alignItems(VerticalAlign.Center)
    .backgroundColor(this.palette.surface)
    .id(IME_TYPING_SYMBOL_QUICK_ID)
  }

  @Builder
  topSlot() {
    Stack({ alignContent: Alignment.Center }) {
      // 共享头部（T13）：候选激活/展开/子面板时折叠品牌与隐藏键。
      Stack() {
        ImeHeader({
          palette: this.palette,
          english: this.english,
          expanded: this.headerExpanded(),
          allowExpandedChip: this.headerAllowChip(),
          topLeftHidden: this.symbolQuickVisible(),
          candidatesActive: this.candidateStripVisible(),
          clipboardText: this.clipboardText,
          clipboardEquation: this.clipboardEquation,
          visibleTools: this.visibleTools,
          onTools: (): void => {
            this.handleHeaderTools();
          },
          onToolbarAction: (id: string): void => {
            this.handleToolbarAction(id);
          },
          onTranslation: (): void => {
            this.onTranslation();
          },
          onPolish: (): void => {
            this.onPolish();
          },
          onCamera: (): void => {
            this.onCamera();
          },
          onVoice: (): void => {
            this.onVoice();
          },
          onKeyboardSettings: (): void => {
            this.onKeyboardSettings();
          },
          onModeStep: (direction: number): void => {
            this.onModeStep(direction);
          },
          onHide: (): void => {
            this.onHide();
          },
          onClipboardPaste: (): void => {
            this.onClipboardPaste();
          }
        })
      }
      .width('100%')
      .height(36)
      .visibility(this.headerHidden() ? Visibility.Hidden : Visibility.Visible)

      // 候选条（T15）：与头部同槽叠加，非字母层/子面板时左内缩 contentWidth/6。
      // 始终挂载（visibility 切换而非销毁），保留候选租约/展开态与控制器。
      Row() {
        ImeCandidateStrip({
          palette: this.palette,
          english: this.english,
          candidateGear: this.candidateGear,
          composing: this.composing,
          blocked: this.blocked,
          expanded: this.candidateExpanded,
          fontFamily: this.fontFamily,
          onPreeditCursor: (position: number): void => {
            this.handlePreeditCursorFromStrip(position);
          },
          onExpansionChanged: (expanded: boolean): void => {
            this.handleStripExpansionChanged(expanded);
          },
          controller: this.candidateStripController
        })
      }
      .width('100%')
      .height(36)
      .padding({ left: this.candidateLeftInsetVp() })
      .alignItems(VerticalAlign.Center)
      .visibility(this.candidateStripVisible() ? Visibility.Visible : Visibility.None)

      // 符号快捷行（symbolQuickRow）：符号页独占顶部条。
      if (this.symbolQuickVisible()) {
        this.symbolQuickRow()
      }
    }
    .width('100%')
    .height(IME_TYPING_TOP_SLOT_HEIGHT_VP)
    .clip(false)
    .visibility(this.candidateExpanded ? Visibility.None : Visibility.Visible)
    .id(IME_TYPING_TOP_SLOT_ID)
  }

  @Builder
  panelFrame(id: string, visible: boolean) {
    Stack() {
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .id(id)
    .visibility(visible ? Visibility.Visible : Visibility.None)
    .zIndex(2)
    .hitTestBehavior(HitTestMode.Block)
    .onTouch((_event: TouchEvent): void => {
      // 覆盖层消费触摸，阻断穿透到下方键网格。
    })
  }

  @Builder
  toolsOverlay() {
    Stack() {
      ImeToolPager({
        palette: this.palette,
        english: this.english,
        selectedInputChoice: this.selectedInputChoice,
        selectedKeyboardForm: this.form,
        persistFormPreference: true,
        reduceMotion: this.reduceMotion,
        motionBlocked: this.motionBlocked,
        onToolAction: (toolId: string): void => {
          this.handleToolbarAction(toolId);
        },
        onSelectKeyboardChoice: (choiceId: string): void => {
          this.onSelectKeyboardChoice(choiceId);
        },
        onSelectKeyboardForm: (selected: ImeKeyboardForm): void => {
          this.onSelectKeyboardForm(selected);
        },
        onCloseTransient: (): void => {
          this.onCloseTransient();
        },
        onPageChanged: (page: number): void => {
          this.onToolPageChanged(page);
        }
      })
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .visibility(this.toolsVisible ? Visibility.Visible : Visibility.None)
    .zIndex(3)
    .id(IME_TYPING_TOOLS_PANEL_ID)
  }

  @Builder
  bodyStack() {
    Stack({ alignContent: Alignment.TopStart }) {
      ImeKeyGrid({
        palette: this.palette,
        layout: this.gridRows,
        mode: this.gridMode,
        layer: this.layer,
        form: this.form,
        insetSecondRow: this.layer === ImeKeyboardLayer.LETTERS,
        english: this.english,
        fontGear: this.fontGear,
        fiveColumnSlots: this.fiveColumnSlots,
        columnWeights: this.columnWeights,
        splitInsetRows: this.splitInsetRows,
        t9SwapSides: this.t9SwapSides,
        blocked: this.blocked,
        onKeyTap: (spec: ImeKeySpec): void => {
          this.handleGridKeyTap(spec);
        },
        onRawTouch: (sample: ImeKeyGridTouchSample): void => {
          const handler: ((sample: ImeKeyGridTouchSample) => void) | undefined = this.onRawTouch;
          if (handler !== undefined) {
            handler(sample);
          }
        },
        onT9SwapSidesChange: (swapped: boolean): void => {
          this.t9SwapSides = swapped;
          this.onT9SwapSidesChange(swapped);
        },
        onT9Clear: (): void => {
          this.onT9Clear();
        },
        onSystemInputMethod: (): void => {
          this.onSystemInputMethod();
        }
      })

      // 手写/特性画布覆盖层（T29 内容由集成注入，本面板管理覆盖与展示态）。
      this.panelFrame(IME_TYPING_INK_FRAME_ID, this.inkVisible)

      // 展开候选覆盖层（T16）：仅覆盖键盘区，不改总高。
      ImeExpandedOverlay({
        palette: this.palette,
        visible: this.candidateExpanded,
        draft: this.expandedDraft.length > 0 ? this.expandedDraft : this.preedit,
        items: this.expandedItems,
        singleOnly: this.expandedSingleOnly,
        candidateGear: this.candidateGear,
        english: this.english,
        reduceMotion: this.reduceMotion,
        heightVp: 0,
        enabledNow: (): boolean => !this.blocked,
        onBack: (): void => {
          this.closeExpandedOverlay();
          this.onExpandedBack();
        },
        onDelete: (): void => {
          this.emitKeyAction(ImeKeyAction.BACKSPACE);
        },
        onToggleMode: (singleOnly: boolean): void => {
          this.expandedSingleOnly = singleOnly;
          this.onExpandedToggleMode(singleOnly);
        },
        onFilter: (source: string, query: string | null): void => {
          this.onExpandedFilter(source, query);
        },
        onSelect: (candidate: ImeExpandedCandidate, index: number): void => {
          this.onExpandedSelect(candidate, index);
        },
        onForget: (candidate: ImeExpandedCandidate, index: number): void => {
          this.onExpandedForget(candidate, index);
        },
        controller: this.expandedController
      })

      // 键盘大小与位置编辑覆盖层（localPanel）。
      this.panelFrame(IME_TYPING_POSITION_EDITOR_ID, this.positionVisible)
      // 润色/翻译编辑器扩展条（aiPanelFrame）。
      this.panelFrame(IME_TYPING_AI_PANEL_ID, this.aiVisible)
      // 输入到电脑扩展条（computerPanelFrame）。
      this.panelFrame(IME_TYPING_COMPUTER_PANEL_ID, this.computerVisible)
      // 工具分页器（toolsPanel）置顶。
      this.toolsOverlay()
    }
    .width('100%')
    .layoutWeight(1)
    .backgroundColor(this.bodyReplacement() ? this.palette.surface : Color.Transparent)
    .clip(true)
  }

  build() {
    Column() {
      // 顶部槽：头部 + 候选条 + 符号快捷行同槽叠加（Android topSlot）。
      this.topSlot()

      // 预编辑胶囊（T20）：0 高度锚点，从锚点底部向上浮出覆盖顶部槽，
      // 不占布局高度、不挤压候选条与键网格。
      ImePreeditPill({
        palette: this.palette,
        english: this.english,
        text: this.preedit,
        expanded: this.preeditExpanded,
        cursor: this.preeditCursor,
        visible: this.preeditVisible(),
        isEnabled: !this.blocked,
        showClear: true,
        maxWidthVp: 0,
        onExpand: (): void => {
          this.onPreeditExpand();
        },
        onExpandedChange: (expanded: boolean): void => {
          this.preeditExpanded = expanded;
          this.onPreeditExpandedChange(expanded);
        },
        onClear: (): void => {
          this.onClearPreedit();
        },
        onPreeditCursor: (position: number): boolean => {
          return this.onPreeditCursor(position);
        },
        onCommitRawPreedit: (): void => {
          this.onCommitRawPreedit();
        }
      })

      // 键盘体：键网格基底 + 覆盖层（展开候选 / 工具页 / 子面板）。
      this.bodyStack()
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .clip(false)
    .id(IME_TYPING_PANEL_ID)
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = parseVpLength(newValue.width);
      if (width > 0 && width !== this.panelWidth) {
        this.panelWidth = width;
      }
    })
  }
}


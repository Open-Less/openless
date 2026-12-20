/**
 * ImeSymbolEmojiPanel —— T23 符号页与颜文字/表情面板（HarmonyOS ArkUI 全新实现）
 *
 * 对齐安卓真源（android-native-main-ui / PR #1513，dp → vp 1:1）：
 * - ImeKeyboardModels.kt `ImeKeyboardLayouts.symbolPage(category)` 与
 *   `symbolCategories`（8 分类：常用 / 中 / 英 / 括号 / 货币 / 数学 / 拼音 / 日文；
 *   分类图标 map 与 `symbolCategory_*` 选中态一致）；数据经 T03
 *   `ImeKeyboardModel.ets` 的 `ImeKeyboardLayouts.symbolPage` 取得并重排为
 *   全屏 8 列 × 4 行（photo_6）。
 * - ImeKaomojiPanel.kt（68 行）：独立面板（不是 Unicode Emoji 联想）；
 *   heading 30vp（14sp secondaryText）、内容区 Scroll、tabs 行 38vp（返回键
 *   44×32、圆角 7、accent 底；tab 44×32 间距 4；水平滚动）、6 个分类
 *   （常用含 emoji / 开心 / 卖萌 / 无奈 / 惊讶 / 庆祝）+ 最近；「常用」8 列
 *   25sp、其余分类 3 列 14sp，行高 38vp；空最近提示「暂无最近使用」；
 *   最近使用 ≤ 24 有界（`ime_kaomoji_recent`，换行分隔）；insert 回调返回
 *   false 时不更新最近；小艺浅灰底 palette.surface（亮色 0xFFD3D5DA）。
 * - ImeTypingPanel.kt `symbolQuickRow`：快捷符号行（页面切换/更多符号），
 *   面板保留三层切换语义（返回字母层由宿主 onBack 处理）。
 *
 * 交互契约（对照 T23）：
 * - 符号/数字面板两层页（photo_1 → photo_6）：
 *   1) 初始层 photo_1：顶部快捷符号行（默认 8 个常用符号 + 38vp 无描边关闭键），四行主键
 *      —— 1..0 数字行 / `- / : ; ( ) — “ ”` 符号行 / 更多 + `@ … ~ 、 ? ! .`
 *      + 退格 / 返回 + `，` + 空格（麦克风图标）+ `。` + 换行；点击「更多」进入
 *      全屏符号页；
 *   2) 全屏符号页 photo_6：8 列 × 4 行符号网格（复用 T19 `ImeKeyGrid`，数据源
 *      `symbolPage(category)`），右侧竖轨「返回 / ↑↓ / 锁定」，底部「退格 + 8 分类行」
 *      （水平滚动 + clip 防越界）；↑/↓ 按行滚动并钳制滚动偏移；
 *   3) 锁定守卫：全屏页锁定后，返回/关闭请求被 `resolveImeSymbolBack` 拦截，
 *      仅提示「已锁定，请先解锁」，必须再次点击锁定键解锁；所有返回路径统一走
 *      `requestBack()`，宿主可调用同一入口获得一致守卫。
 * - 数字键始终提交字面数字（literalDecimal），UI 导航键（更多/返回/退格/
 *   换行/锁定/分类）绝不作为文本提交。
 * - 表情/颜文字面板：点击先经 `onKaomoji` 回调，返回 true 才更新最近并回传
 *   `onRecentChanged`；`blocked` 阻断时全部交互置灰且不提交。
 * - 频率：两套本机使用频率分别排序/清除（page 页面快捷符号 / sidebar T9 侧栏），
 *   经 preferences 持久化（`openless_ime_ui`：`ime_symbol_freq_page`、
 *   `ime_symbol_freq_sidebar`），排序/清除为纯函数可单测。
 * - clip 防越界：根 Stack、主面板、全屏网格 Scroll、表情内容 Scroll 全部
 *   `.clip(true)`；表情面板高度 100% 填满可用键盘容器；
 *   全屏符号网格内容高按行高累加，滚动偏移由 `imeClampScrollOffset` 钳制。
 *
 * 依赖：T01（ImeThemeTokens）、T03（ImeKeyboardModel）、T19（ImeKeyGrid）。
 */

import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import {
  IME_SYMBOL_CATEGORIES,
  ImeKeyAction,
  ImeKeyActionKind,
  ImeKeySpec,
  ImeKeyboardForm,
  ImeKeyboardLayer,
  ImeKeyboardLayouts
} from './ImeKeyboardModel';
import {
  ImePalette,
  ImeSemanticTokens,
  imeKeyRadius,
  imePaletteBorder,
  resolveImePalette
} from './ImeThemeTokens';
import { ImeKeyGrid, ImeKeyGridMode } from './ImeKeyGrid';

/* ------------------------------------------------------------------ */
/* 常量（安卓 dp → 鸿蒙 vp 1:1）                                        */
/* ------------------------------------------------------------------ */

/** 偏好存储名（与安卓 openless_ime_ui 一致）。 */
export const IME_SYMBOL_EMOJI_PREFERENCES_NAME: string = 'openless_ime_ui';
/** 颜文字最近使用偏好键（对齐安卓 ImeKaomojiPanel `ime_kaomoji_recent`）。 */
export const IME_KAOMOJI_RECENT_KEY: string = 'ime_kaomoji_recent';
/** 符号频率偏好键：页面快捷符号（page）与 T9 侧栏（sidebar）分开两套。 */
export const IME_SYMBOL_FREQ_PAGE_KEY: string = 'ime_symbol_freq_page';
export const IME_SYMBOL_FREQ_SIDEBAR_KEY: string = 'ime_symbol_freq_sidebar';

/** 最近使用上限（T23 / Android take(24)）。 */
export const IME_KAOMOJI_RECENT_LIMIT: number = 24;
/** 单个频率排序上限。 */
export const IME_SYMBOL_FREQUENCY_LIMIT: number = 24;

/** 颜文字面板固定段高（安卓 ImeKaomojiPanel：heading 30dp / tabs 38dp / 行 38dp）。 */
export const IME_KAOMOJI_HEADING_HEIGHT_VP: number = 30;
export const IME_KAOMOJI_TABS_HEIGHT_VP: number = 38;
export const IME_KAOMOJI_ROW_HEIGHT_VP: number = 38;
export const IME_KAOMOJI_PADDING_H_VP: number = 16;
export const IME_KAOMOJI_PADDING_BOTTOM_VP: number = 4;
export const IME_KAOMOJI_TAB_WIDTH_VP: number = 44;
export const IME_KAOMOJI_TAB_HEIGHT_VP: number = 32;
export const IME_KAOMOJI_TAB_RADIUS_VP: number = 7;
export const IME_KAOMOJI_TAB_GAP_VP: number = 4;
export const IME_KAOMOJI_HEADING_FONT_VP: number = 14;
export const IME_KAOMOJI_TAB_FONT_VP: number = 13;
export const IME_KAOMOJI_BACK_FONT_VP: number = 23;
export const IME_KAOMOJI_EMOJI_FONT_VP: number = 25;
export const IME_KAOMOJI_FACE_FONT_VP: number = 14;
export const IME_KAOMOJI_EMPTY_FONT_VP: number = 15;
export const IME_KAOMOJI_EMOJI_COLUMNS: number = 8;
export const IME_KAOMOJI_FACE_COLUMNS: number = 3;

/** 最近/常用分类名（数据键保持中文，对齐 Android groups）。 */
export const IME_KAOMOJI_CATEGORY_RECENT: string = '最近';
export const IME_KAOMOJI_CATEGORY_COMMON: string = '常用';

/** 符号主面板（photo_1）尺寸。 */
export const IME_SYMBOL_QUICK_ROW_HEIGHT_VP: number = 34;
export const IME_SYMBOL_PRIMARY_GAP_VP: number = 4;
export const IME_SYMBOL_PRIMARY_PADDING_H_VP: number = 6;
export const IME_SYMBOL_QUICK_FONT_VP: number = 19;
export const IME_SYMBOL_QUICK_MAX: number = 8;
export const IME_SYMBOL_QUICK_CLOSE_WIDTH_VP: number = 38;
export const IME_SYMBOL_QUICK_CLOSE_FONT_VP: number = 25;

/** 全屏符号页（photo_6）尺寸。 */
export const IME_SYMBOL_FULL_COLUMNS: number = 8;
export const IME_SYMBOL_FULL_ROWS: number = 4;
export const IME_SYMBOL_FULL_ROW_HEIGHT_VP: number = 52;
export const IME_SYMBOL_RAIL_WIDTH_VP: number = 68;
export const IME_SYMBOL_RAIL_GAP_VP: number = 4;
export const IME_SYMBOL_CATEGORY_ROW_HEIGHT_VP: number = 38;
export const IME_SYMBOL_CATEGORY_ITEM_WIDTH_VP: number = 44;
export const IME_SYMBOL_CATEGORY_ITEM_HEIGHT_VP: number = 30;
export const IME_SYMBOL_LOCK_NOTICE_MS: number = 1200;
export const IME_SYMBOL_TRANSPARENT: number = 0x00000000;

/** 符号主面板固定键行（photo_1）。 */
export const IME_SYMBOL_PRIMARY_DIGITS: string[] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'];
export const IME_SYMBOL_PRIMARY_ROW2: string[] = ['-', '/', ':', ';', '(', ')', '—', '“', '”'];
export const IME_SYMBOL_PRIMARY_ROW3: string[] = ['@', '…', '~', '、', '?', '!', '.'];

/** 快捷符号行默认顺序（photo_1 顶部；实际顺序可被 page 频率重排或宿主覆盖）。 */
export const IME_SYMBOL_QUICK_DEFAULTS: string[] = [
  '，', '。', '？', '！', '、', '；', '：', '…'
];

/** photo_6 全屏「常用」4×8 符号（32 键，按图逐行）。 */
export const IME_SYMBOL_FULL_COMMON_ROWS: string[][] = [
  [',', '。', '.', '°', '”', '“', '+', '\\'],
  ['!', '*', '×', '÷', '@', '…', 'π', '['],
  [']', '[', ',', '/', '《', '%', '"', ';'],
  ["'", '=', '.', ')', '`', '#', '!', '}']
];

/* ------------------------------------------------------------------ */
/* 枚举 / 数据结构                                                      */
/* ------------------------------------------------------------------ */

/** 面板模式：符号/数字面板 或 表情/颜文字面板。 */
export enum ImeSymbolEmojiMode {
  Symbols = 'symbols',
  Emoji = 'emoji'
}

/** 符号面板两层页：主层（photo_1，带「更多」）/ 全屏符号页（photo_6）。 */
export enum ImeSymbolSheetLevel {
  Primary = 'primary',
  FullScreen = 'fullScreen'
}

/** 两套本机符号频率通道（对齐安卓 symbolLayout('page'/'sidebar')）。 */
export enum ImeSymbolFrequencyChannel {
  Page = 'page',
  Sidebar = 'sidebar'
}

/** 分类组：名称 + 固定值列表。 */
export class ImeKaomojiGroup {
  readonly name: string;
  readonly values: string[];

  constructor(name: string, values: string[]) {
    this.name = name;
    this.values = values;
  }
}

/** 颜文字分组数据（6 分类，对齐 Android ImeKaomojiPanel.groups）。 */
export const IME_KAOMOJI_GROUPS: ImeKaomojiGroup[] = [
  new ImeKaomojiGroup('常用', [
    '😀', '🥹', '😊', '😉', '😘', '😝', '🤓', '😎', '😅', '😌',
    '🥰', '😂', '😇', '😍', '🤪', '🥸', '🤣', '🙂', '😋', '🤩',
    '😭', '😳', '🥳', '❤️', '👍', '🙏', '🎉', '🌹', '☀️', '🍰',
    '⚽', '🚩', '🤗', '😚', '😜', '🤔', '😢', '😮', '😛', '🥲'
  ]),
  new ImeKaomojiGroup('开心', [
    '(＾▽＾)', '(*^▽^*)', '(≧▽≦)', 'ヽ(・∀・)ﾉ', '(⌒‿⌒)', '(✧∀✧)', '(*≧ω≦*)', '(o´▽`o)'
  ]),
  new ImeKaomojiGroup('卖萌', [
    '(｡･ω･｡)', '(=^･ω･^=)', '(๑•̀ㅂ•́)و✧', '(づ｡◕‿‿◕｡)づ',
    '(⁄ ⁄•⁄ω⁄•⁄ ⁄)', '(・ω<)', '(◕‿◕)', 'ʕ•ᴥ•ʔ'
  ]),
  new ImeKaomojiGroup('无奈', [
    '╮(￣▽￣)╭', '┐(￣ヘ￣)┌', '(；一_一)', '(￣ω￣;)',
    '(눈_눈)', '(¬_¬)', '(；￣Д￣)', '(ー_ー)'
  ]),
  new ImeKaomojiGroup('惊讶', [
    'Σ(°ロ°)', '(⊙_⊙)', 'Σ(ﾟДﾟ)', '(°ロ°) !', '(O_O;)', '(・_・ヾ', '(ﾟοﾟ人))', '(⊙ω⊙)'
  ]),
  new ImeKaomojiGroup('庆祝', [
    'ヽ(*・ω・)ﾉ', '٩(◕‿◕｡)۶', '(ﾉ◕ヮ◕)ﾉ*:･ﾟ✧',
    '☆*:.｡.o(≧▽≦)o.｡.:*☆', '＼(＾▽＾)／', '(ﾉ´ヮ`)ﾉ*: ･ﾟ', '(*・ω・)ﾉ', '(＾▽＾)っ♪'
  ])
];

/** 会话结束时保留的颜文字标签顺序（含最近，对齐 Android tab 顺序）。 */
export const IME_KAOMOJI_TABS: string[] = [
  IME_KAOMOJI_CATEGORY_RECENT,
  '常用',
  '开心',
  '卖萌',
  '无奈',
  '惊讶',
  '庆祝'
];

/**
 * 返回键解算结果（纯值对象）：锁定守卫 + 两层页返回。
 * - allowed=false：被锁定守卫拦截，停在原层并提示；
 * - exitPanel=true：离开整个符号/表情面板（宿主 onBack）；
 * - 否则 nextLevel 为返回后的层级。
 */
export class ImeSymbolBackResult {
  readonly allowed: boolean;
  readonly nextLevel: ImeSymbolSheetLevel;
  readonly exitPanel: boolean;

  constructor(allowed: boolean, nextLevel: ImeSymbolSheetLevel, exitPanel: boolean) {
    this.allowed = allowed;
    this.nextLevel = nextLevel;
    this.exitPanel = exitPanel;
  }
}

/* ------------------------------------------------------------------ */
/* 纯函数：锁定守卫 / 滚动钳制 / 分类图标                                */
/* ------------------------------------------------------------------ */

/** 数值钳制（非有限输入回退 fallback）。 */
export function clampImeSymbolNumber(value: number, min: number, max: number, fallback: number = min): number {
  if (!Number.isFinite(value)) {
    return fallback;
  }
  if (value < min) {
    return min;
  }
  if (value > max) {
    return max;
  }
  return value;
}

/**
 * 返回键锁定守卫（纯函数）：
 * 全屏符号页锁定后拒绝返回/关闭；未锁定则退回主层；主层返回则离场。
 * 上层另需处理 blocked（阻断态直接返回 false）。
 */
export function resolveImeSymbolBack(level: ImeSymbolSheetLevel, locked: boolean): ImeSymbolBackResult {
  if (level === ImeSymbolSheetLevel.FullScreen) {
    if (locked) {
      return new ImeSymbolBackResult(false, ImeSymbolSheetLevel.FullScreen, false);
    }
    return new ImeSymbolBackResult(true, ImeSymbolSheetLevel.Primary, false);
  }
  return new ImeSymbolBackResult(true, ImeSymbolSheetLevel.Primary, true);
}

/** 当前层级是否因锁定而禁止返回/关闭（供宿主做硬件返回守卫）。 */
export function imeSymbolBackBlockedByLock(level: ImeSymbolSheetLevel, locked: boolean): boolean {
  return level === ImeSymbolSheetLevel.FullScreen && locked;
}

/** 滚动偏移钳制：禁止越出 [0, max(0, contentHeight - viewportHeight)]。 */
export function imeClampScrollOffset(
  offset: number,
  contentHeight: number,
  viewportHeight: number
): number {
  const safeContent: number = Number.isFinite(contentHeight) && contentHeight > 0 ? contentHeight : 0;
  const safeViewport: number = Number.isFinite(viewportHeight) && viewportHeight > 0 ? viewportHeight : 0;
  const maxOffset: number = Math.max(0, safeContent - safeViewport);
  return clampImeSymbolNumber(offset, 0, maxOffset, 0);
}

/** 表情内容总高（heading + 行数 × 行高 + tabs + 底内边距）。 */
export function imeEmojiContentHeight(rowCount: number): number {
  const rows: number = Number.isFinite(rowCount) && rowCount > 0 ? Math.floor(rowCount) : 0;
  return IME_KAOMOJI_HEADING_HEIGHT_VP + rows * IME_KAOMOJI_ROW_HEIGHT_VP +
    IME_KAOMOJI_TABS_HEIGHT_VP + IME_KAOMOJI_PADDING_BOTTOM_VP;
}

/**
 * 表情面板高度解析（贴合高度不越界）：
 * available<=0（未测得/未指定）时返回内容高；否则取 min(content, available)。
 */
export function resolveImeEmojiPanelHeight(contentHeight: number, availableHeight: number): number {
  const content: number = Number.isFinite(contentHeight) && contentHeight > 0 ? contentHeight : 0;
  if (!Number.isFinite(availableHeight) || availableHeight <= 0) {
    return content;
  }
  return Math.min(content, availableHeight);
}

/** 全屏符号内容总高（按行高 × 行数；空数据至少保留 1 行防 0 尺寸）。 */
export function imeSymbolFullContentHeight(rowCount: number): number {
  const rows: number = Number.isFinite(rowCount) && rowCount > 0 ? Math.floor(rowCount) : 1;
  return rows * IME_SYMBOL_FULL_ROW_HEIGHT_VP;
}

/** 符号分类图标标签（对齐 Android symbolPage 的 when(title) 映射）。 */
export function imeSymbolCategoryIcon(title: string): string {
  if (title === '常用') return '◷';
  if (title === '括号') return '{}';
  if (title === '货币') return '$¥';
  if (title === '数学') return '+−';
  if (title === '拼音') return 'ǎ';
  if (title === '日文') return 'あ';
  return title;
}

/** 分类键无障碍文案（中英双份）。 */
export function imeSymbolCategoryAccessibility(title: string, english: boolean): string {
  return english ? ('Symbol category: ' + title) : ('符号分类：' + title);
}

/** 0xAARRGGBB 数值色 → Canvas 用 rgba() 字符串（不做位运算）。 */
export function imeSymbolArgbCss(argb: number): string {
  const value: number = Number.isFinite(argb) && argb >= 0 ? Math.floor(argb) : 0;
  const alpha: number = Math.floor(value / 0x1000000) % 256;
  const red: number = Math.floor(value / 0x10000) % 256;
  const green: number = Math.floor(value / 0x100) % 256;
  const blue: number = Math.floor(value) % 256;
  const alphaText: string = (alpha / 255).toFixed(3);
  return 'rgba(' + red.toString() + ', ' + green.toString() + ', ' + blue.toString() + ', ' + alphaText + ')';
}

/* ------------------------------------------------------------------ */
/* 纯函数：符号页数据（数据源 ImeKeyboardLayouts.symbolPage）             */
/* ------------------------------------------------------------------ */

/** 扁平化 symbolPage(category) 的文本键（排除 123/退格/分类/返回等导航键）。 */
function flattenSymbolPage(category: string): string[] {
  const page: ImeKeySpec[][] = ImeKeyboardLayouts.symbolPage(category);
  const values: string[] = [];
  for (let r: number = 0; r < page.length; r++) {
    const row: ImeKeySpec[] = page[r];
    for (let c: number = 0; c < row.length; c++) {
      const spec: ImeKeySpec = row[c];
      if (spec.id.startsWith('symbol_category_') || spec.id === 'mode_numbers') {
        continue;
      }
      if (spec.action.kind !== ImeKeyActionKind.Text) {
        continue;
      }
      if (spec.id === 'mode_numbers_row3') {
        continue;
      }
      const value: string = spec.action.value.length > 0 ? spec.action.value : spec.label;
      if (value.length > 0) {
        values.push(value);
      }
    }
  }
  return values;
}

/**
 * 全屏符号页取值：
 * - 「常用」使用 photo_6 的 4×8 常用符号；
 * - 其余 7 分类由 T03 `symbolPage(category)` 扁平化得到（最多 32 个）。
 */
export function imeSymbolFullValues(category: string): string[] {
  const common: string[] = [];
  if (category === '常用') {
    for (let r: number = 0; r < IME_SYMBOL_FULL_COMMON_ROWS.length; r++) {
      const row: string[] = IME_SYMBOL_FULL_COMMON_ROWS[r];
      for (let c: number = 0; c < row.length; c++) {
        common.push(row[c]);
      }
    }
    return common;
  }
  const values: string[] = flattenSymbolPage(category);
  const limit: number = IME_SYMBOL_FULL_COLUMNS * IME_SYMBOL_FULL_ROWS;
  if (values.length === 0) {
    for (let r: number = 0; r < IME_SYMBOL_FULL_COMMON_ROWS.length; r++) {
      const row: string[] = IME_SYMBOL_FULL_COMMON_ROWS[r];
      for (let c: number = 0; c < row.length; c++) {
        common.push(row[c]);
      }
    }
    return common.slice(0, limit);
  }
  return values.slice(0, limit);
}

/**
 * 构建全屏符号页 8 列网格行（ImeKeyGrid 数据源；最多 4 行）。
 * 行内不足 8 键时用空白普通键补齐，保持 8 列对齐不拉伸（空白键提交空串被忽略）。
 */
export function buildImeSymbolFullRows(category: string): ImeKeySpec[][] {
  const values: string[] = imeSymbolFullValues(category);
  const rows: ImeKeySpec[][] = [];
  for (let r: number = 0; r < IME_SYMBOL_FULL_ROWS; r++) {
    const row: ImeKeySpec[] = [];
    for (let c: number = 0; c < IME_SYMBOL_FULL_COLUMNS; c++) {
      const index: number = r * IME_SYMBOL_FULL_COLUMNS + c;
      if (index >= values.length) {
        break;
      }
      const value: string = values[index];
      row.push(new ImeKeySpec(
        'symbol_full_' + r.toString() + '_' + c.toString(),
        value,
        ImeKeyAction.text(value)
      ));
    }
    if (row.length > 0) {
      while (row.length < IME_SYMBOL_FULL_COLUMNS) {
        const column: number = row.length;
        row.push(new ImeKeySpec(
          'symbol_full_blank_' + r.toString() + '_' + column.toString(),
          '',
          ImeKeyAction.text('')
        ));
      }
      rows.push(row);
    }
  }
  return rows;
}

/* ------------------------------------------------------------------ */
/* 纯函数：颜文字数据 / 最近使用                                         */
/* ------------------------------------------------------------------ */

/** 全部已知颜文字/emoji 值（校验最近列表用）。 */
export function imeKaomojiKnownValues(): string[] {
  const known: string[] = [];
  for (let g: number = 0; g < IME_KAOMOJI_GROUPS.length; g++) {
    const values: string[] = IME_KAOMOJI_GROUPS[g].values;
    for (let i: number = 0; i < values.length; i++) {
      known.push(values[i]);
    }
  }
  return known;
}

/** 最近使用清洗：仅保留已知值、去重、≤24（对齐 Android recent 逻辑）。 */
export function imeSanitizeKaomojiRecent(raw: string[]): string[] {
  const known: string[] = imeKaomojiKnownValues();
  const result: string[] = [];
  for (let i: number = 0; i < raw.length; i++) {
    const value: string = raw[i];
    if (value.length === 0) {
      continue;
    }
    if (known.indexOf(value) < 0) {
      continue;
    }
    if (result.indexOf(value) >= 0) {
      continue;
    }
    result.push(value);
    if (result.length >= IME_KAOMOJI_RECENT_LIMIT) {
      break;
    }
  }
  return result;
}

/** 选中某颜文字/emoji 后的最近列表：置顶 + 去重 + 仅已知 + ≤24。 */
export function imeKaomojiRecentAfterPick(current: string[], picked: string): string[] {
  const known: string[] = imeKaomojiKnownValues();
  const merged: string[] = [];
  merged.push(picked);
  for (let i: number = 0; i < current.length; i++) {
    merged.push(current[i]);
  }
  const result: string[] = [];
  for (let i: number = 0; i < merged.length; i++) {
    const value: string = merged[i];
    if (value.length === 0 || known.indexOf(value) < 0) {
      continue;
    }
    if (result.indexOf(value) >= 0) {
      continue;
    }
    result.push(value);
    if (result.length >= IME_KAOMOJI_RECENT_LIMIT) {
      break;
    }
  }
  return result;
}

/** 分类取值：最近 → 清洗后的最近；分组 → 固定值；未知 → 空。 */
export function imeKaomojiValues(category: string, recent: string[]): string[] {
  if (category === IME_KAOMOJI_CATEGORY_RECENT) {
    return imeSanitizeKaomojiRecent(recent);
  }
  for (let g: number = 0; g < IME_KAOMOJI_GROUPS.length; g++) {
    const group: ImeKaomojiGroup = IME_KAOMOJI_GROUPS[g];
    if (group.name === category) {
      return group.values;
    }
  }
  return [];
}

/** 分类列数：常用 8 列；最近与颜文字分类 3 列（对齐 Android）。 */
export function imeKaomojiColumns(category: string): number {
  return category === IME_KAOMOJI_CATEGORY_COMMON ? IME_KAOMOJI_EMOJI_COLUMNS : IME_KAOMOJI_FACE_COLUMNS;
}

/** 分类行数据：按列数切块（最多保留该分类全部行）。 */
export function imeKaomojiRows(category: string, recent: string[]): string[][] {
  const values: string[] = imeKaomojiValues(category, recent);
  const columns: number = imeKaomojiColumns(category);
  const rows: string[][] = [];
  let index: number = 0;
  while (index < values.length) {
    rows.push(values.slice(index, index + columns));
    index += columns;
  }
  return rows;
}

/* ------------------------------------------------------------------ */
/* 纯函数：符号频率排序 / 清除                                           */
/* ------------------------------------------------------------------ */

/** 按本机频率顺序重排候选符号：频率中命中的在前，其余按候选原序补齐。 */
export function imeSortSymbolsByFrequency(candidates: string[], frequencyOrder: string[]): string[] {
  const result: string[] = [];
  for (let i: number = 0; i < frequencyOrder.length; i++) {
    const symbol: string = frequencyOrder[i];
    if (candidates.indexOf(symbol) >= 0 && result.indexOf(symbol) < 0) {
      result.push(symbol);
    }
  }
  for (let i: number = 0; i < candidates.length; i++) {
    const symbol: string = candidates[i];
    if (result.indexOf(symbol) < 0) {
      result.push(symbol);
    }
  }
  return result;
}

/** 记录一次符号使用：置顶 + 去重 + 上限。 */
export function imeRecordSymbolFrequency(
  current: string[],
  symbol: string,
  limit: number = IME_SYMBOL_FREQUENCY_LIMIT
): string[] {
  const cap: number = Number.isFinite(limit) && limit > 0 ? Math.floor(limit) : IME_SYMBOL_FREQUENCY_LIMIT;
  const result: string[] = [];
  if (symbol.length > 0) {
    result.push(symbol);
  }
  for (let i: number = 0; i < current.length; i++) {
    const value: string = current[i];
    if (value.length === 0 || result.indexOf(value) >= 0) {
      continue;
    }
    result.push(value);
    if (result.length >= cap) {
      break;
    }
  }
  return result;
}

/** 解析频率偏好文本（换行分隔、去空去重、有界）。 */
export function parseImeSymbolFrequency(raw: string): string[] {
  const result: string[] = [];
  if (raw.length === 0) {
    return result;
  }
  const parts: string[] = raw.split('\n');
  for (let i: number = 0; i < parts.length; i++) {
    const value: string = parts[i].trim();
    if (value.length === 0 || result.indexOf(value) >= 0) {
      continue;
    }
    result.push(value);
    if (result.length >= IME_SYMBOL_FREQUENCY_LIMIT) {
      break;
    }
  }
  return result;
}

/** 序列化频率列表（换行分隔）。 */
export function formatImeSymbolFrequency(values: string[]): string {
  const parts: string[] = [];
  for (let i: number = 0; i < values.length && parts.length < IME_SYMBOL_FREQUENCY_LIMIT; i++) {
    const value: string = values[i];
    if (value.length > 0 && parts.indexOf(value) < 0) {
      parts.push(value);
    }
  }
  return parts.join('\n');
}

/** 解析最近颜文字偏好文本（换行分隔 + 清洗）。 */
export function parseImeKaomojiRecent(raw: string): string[] {
  if (raw.length === 0) {
    return [];
  }
  return imeSanitizeKaomojiRecent(raw.split('\n'));
}

/* ------------------------------------------------------------------ */
/* preferences 持久化辅助（键对齐安卓；宿主可复用）                       */
/* ------------------------------------------------------------------ */

/** 打开 openless_ime_ui 偏好库。 */
export async function openImeSymbolEmojiPreferences(
  context: common.Context
): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_SYMBOL_EMOJI_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

function preferenceString(raw: preferences.ValueType): string {
  return typeof raw === 'string' ? raw : '';
}

/** 读取最近颜文字（≤24，已知值过滤）。 */
export async function readImeKaomojiRecent(context: common.Context): Promise<string[]> {
  const store: preferences.Preferences = await openImeSymbolEmojiPreferences(context);
  const raw: preferences.ValueType = await store.get(IME_KAOMOJI_RECENT_KEY, '');
  return parseImeKaomojiRecent(preferenceString(raw));
}

/** 保存最近颜文字（≤24，换行分隔，对齐 Android `ime_kaomoji_recent`）。 */
export async function saveImeKaomojiRecent(context: common.Context, values: string[]): Promise<void> {
  const store: preferences.Preferences = await openImeSymbolEmojiPreferences(context);
  const sanitized: string[] = imeSanitizeKaomojiRecent(values);
  await store.put(IME_KAOMOJI_RECENT_KEY, sanitized.join('\n'));
  await store.flush();
}

/** 读取指定通道符号频率顺序。 */
export async function readImeSymbolFrequency(
  context: common.Context,
  channel: ImeSymbolFrequencyChannel
): Promise<string[]> {
  const store: preferences.Preferences = await openImeSymbolEmojiPreferences(context);
  const key: string = channel === ImeSymbolFrequencyChannel.Page
    ? IME_SYMBOL_FREQ_PAGE_KEY : IME_SYMBOL_FREQ_SIDEBAR_KEY;
  const raw: preferences.ValueType = await store.get(key, '');
  return parseImeSymbolFrequency(preferenceString(raw));
}

/** 保存指定通道符号频率顺序。 */
export async function saveImeSymbolFrequency(
  context: common.Context,
  channel: ImeSymbolFrequencyChannel,
  values: string[]
): Promise<void> {
  const store: preferences.Preferences = await openImeSymbolEmojiPreferences(context);
  const key: string = channel === ImeSymbolFrequencyChannel.Page
    ? IME_SYMBOL_FREQ_PAGE_KEY : IME_SYMBOL_FREQ_SIDEBAR_KEY;
  await store.put(key, formatImeSymbolFrequency(values));
  await store.flush();
}

/** 清除指定通道符号频率（仅该通道，另一通道保留）。 */
export async function resetImeSymbolFrequency(
  context: common.Context,
  channel: ImeSymbolFrequencyChannel
): Promise<void> {
  await saveImeSymbolFrequency(context, channel, []);
}

/** 清除两套符号频率与最近颜文字（对应「清除两套符号频率」入口）。 */
export async function resetAllImeSymbolEmojiPreferences(context: common.Context): Promise<void> {
  const store: preferences.Preferences = await openImeSymbolEmojiPreferences(context);
  await store.put(IME_SYMBOL_FREQ_PAGE_KEY, '');
  await store.put(IME_SYMBOL_FREQ_SIDEBAR_KEY, '');
  await store.put(IME_KAOMOJI_RECENT_KEY, '');
  await store.flush();
}

/* ------------------------------------------------------------------ */
/* 组件                                                                */
/* ------------------------------------------------------------------ */

@Component
export struct ImeSymbolEmojiPanel {
  /* ---------------- T01 主题 / 语言 / 模式 ---------------- */

  /** 语义色板（T01）；亮色 surface 0xFFD3D5DA 即小艺浅灰底。 */
  @Prop @Watch('handlePaletteChange') palette: ImePalette = resolveImePalette(false);
  /** 英文 UI。 */
  @Prop english: boolean = false;
  /** 当前面板模式：符号/数字 或 表情/颜文字（由宿主控制）。 */
  @Prop @Watch('handleModeChange') mode: ImeSymbolEmojiMode = ImeSymbolEmojiMode.Symbols;
  /** 阻断态（隐私/密码字段/面板不可用）：全部交互禁用并置灰。 */
  @Prop @Watch('handleBlockedChange') blocked: boolean = false;
  /** 减少动效（T01 motion.reduced）：滚动动画关闭。 */
  @Prop reduceMotion: boolean = false;
  /** 可选页面高度（vp）；>0 时根高度固定为此值，<=0 时 100% 填满宿主。 */
  @Prop availableHeightVp: number = 0;
  /** 页面快捷符号（宿主按 page 频率排好序；空数组时使用内置默认 + 本地频率）。 */
  @Prop @Watch('handleQuickSymbolsChange') quickSymbols: string[] = [];
  /** 宿主传入的最近颜文字（≤24；空时可由 preferences 恢复）。 */
  @Prop @Watch('handleRecentPropChange') recentKaomoji: string[] = [];
  /** 是否从 preferences 恢复/持久化最近与符号频率。 */
  @Prop persistPreferences: boolean = true;

  /* ---------------- 回调（Views 不直接调用 native） ---------------- */

  /** 符号文本提交（符号/数字/主面板键）；返回 false 表示未接受，不记频率。 */
  onLiteral: (text: string) => boolean = (_text: string): boolean => true;
  /** 颜文字/emoji 提交；返回 false 表示未接受，不更新最近。 */
  onKaomoji: (value: string) => boolean = (_value: string): boolean => true;
  /** 退格。 */
  onBackspace: () => void = (): void => {};
  /** 空格（主面板空格键；长按语音由宿主绑定）。 */
  onSpace: () => void = (): void => {};
  /** 换行/回车。 */
  onEnter: () => void = (): void => {};
  /** 离场返回（主层返回、表情返回、关闭快捷行等）。 */
  onBack: () => void = (): void => {};
  /** 通用轻反馈。 */
  onFeedback: () => void = (): void => {};
  /** 最近颜文字变更（宿主可写回 preferences / imeStorage）。 */
  onRecentChanged: (recent: string[]) => void = (_recent: string[]): void => {};
  /** 某通道符号频率变更。 */
  onFrequencyChanged: (channel: ImeSymbolFrequencyChannel, values: string[]) => void =
    (_channel: ImeSymbolFrequencyChannel, _values: string[]): void => {};
  /** 某通道符号频率已清除。 */
  onFrequencyReset: (channel: ImeSymbolFrequencyChannel) => void =
    (_channel: ImeSymbolFrequencyChannel): void => {};
  /** 是否进入全屏符号页（供宿主关闭候选展开/处理返回键）。 */
  onFullScreenChanged: (full: boolean) => void = (_full: boolean): void => {};

  /* ---------------- 渲染状态 ---------------- */

  /** 符号页当前层级（photo_1 主层 / photo_6 全屏）。 */
  @State private symbolLevel: ImeSymbolSheetLevel = ImeSymbolSheetLevel.Primary;
  /** 全屏符号页当前分类。 */
  @State private symbolCategory: string = IME_SYMBOL_CATEGORIES[0];
  /** 全屏符号页数据行（8 列 × ≤4 行，ImeKeyGrid 数据源）。 */
  @State private fullRows: ImeKeySpec[][] = buildImeSymbolFullRows(IME_SYMBOL_CATEGORIES[0]);
  /** 全屏符号页锁定态（锁定守卫）。 */
  @State private locked: boolean = false;
  /** 全屏符号页滚动偏移（vp）。 */
  @State private symbolScrollOffset: number = 0;
  /** 当前按下的主面板键 id。 */
  @State private pressedKey: string = '';
  /** 表情面板当前分类（默认常用）。 */
  @State private emojiCategory: string = IME_KAOMOJI_CATEGORY_COMMON;
  /** 最近使用颜文字（≤24）。 */
  @State private recent: string[] = [];
  /** 页面符号频率顺序（page 通道）。 */
  @State private pageFrequency: string[] = [];
  /** T9 侧栏符号频率顺序（sidebar 通道；供侧栏复用/清除）。 */
  @State private sidebarFrequency: string[] = [];
  /** 守卫提示文案（空串不显示）。 */
  @State private notice: string = '';
  /** 根容器实测高（vp）。 */
  @State private panelHeight: number = 0;
  /** 根容器实测宽（vp）。 */
  @State private panelWidth: number = 0;

  /* ---------------- 非渲染状态 ---------------- */

  private alive: boolean = true;
  private noticeTimerId: number = -1;
  private fullViewportHeight: number = 0;
  private symbolScroller: Scroller = new Scroller();
  private micContext: CanvasRenderingContext2D =
    new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private lockContext: CanvasRenderingContext2D =
    new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private micReady: boolean = false;
  private lockReady: boolean = false;

  /* ---------------------------------------------------------------- */
  /* 生命周期                                                          */
  /* ---------------------------------------------------------------- */

  aboutToAppear(): void {
    this.alive = true;
    this.recent = imeSanitizeKaomojiRecent(this.recentKaomoji);
    this.symbolCategory = IME_SYMBOL_CATEGORIES[0];
    this.fullRows = buildImeSymbolFullRows(this.symbolCategory);
    if (this.persistPreferences) {
      this.loadStoredPreferences();
    }
  }

  aboutToDisappear(): void {
    this.alive = false;
    this.clearNoticeTimer();
    this.micReady = false;
    this.lockReady = false;
    this.pressedKey = '';
  }

  private handlePaletteChange(): void {
    this.drawMicGlyph();
    this.drawLockGlyph();
  }

  private handleModeChange(): void {
    this.clearNoticeTimer();
    this.notice = '';
    this.pressedKey = '';
    const wasFull: boolean = this.symbolLevel === ImeSymbolSheetLevel.FullScreen;
    this.symbolLevel = ImeSymbolSheetLevel.Primary;
    this.locked = false;
    this.symbolScrollOffset = 0;
    if (wasFull) {
      this.onFullScreenChanged(false);
    }
  }

  private handleBlockedChange(): void {
    if (this.blocked) {
      this.pressedKey = '';
      this.clearNoticeTimer();
      this.notice = '';
    }
  }

  private handleQuickSymbolsChange(): void {
    this.pressedKey = '';
  }

  private handleRecentPropChange(): void {
    this.recent = imeSanitizeKaomojiRecent(this.recentKaomoji);
  }

  /* ---------------------------------------------------------------- */
  /* 公开命令（宿主可直接调用）                                         */
  /* ---------------------------------------------------------------- */

  /**
   * 统一返回入口（锁定守卫）：表情模式 → 离场；全屏符号页 → 锁定则拦截，
   * 否则退回主层；主层 → 离场。返回值表示是否已处理（false=被阻断/锁定）。
   */
  requestBack(): boolean {
    if (this.blocked) {
      return false;
    }
    if (this.mode === ImeSymbolEmojiMode.Emoji) {
      this.onBack();
      return true;
    }
    const result: ImeSymbolBackResult = resolveImeSymbolBack(this.symbolLevel, this.locked);
    if (!result.allowed) {
      this.showNotice(this.english ? 'Locked. Unlock first.' : '已锁定，请先解锁');
      return false;
    }
    if (result.exitPanel) {
      this.onBack();
      return true;
    }
    const wasFull: boolean = this.symbolLevel === ImeSymbolSheetLevel.FullScreen;
    this.symbolLevel = result.nextLevel;
    this.locked = false;
    this.symbolScrollOffset = 0;
    this.fullViewportHeight = 0;
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: 0, animation: false });
    if (wasFull) {
      this.onFullScreenChanged(false);
    }
    this.onFeedback();
    return true;
  }

  /** 进入全屏符号页（photo_6）：默认「常用」、未锁定、滚动归零。 */
  openMoreSymbols(): void {
    if (this.blocked) {
      return;
    }
    this.symbolCategory = IME_SYMBOL_CATEGORIES[0];
    this.fullRows = buildImeSymbolFullRows(this.symbolCategory);
    this.locked = false;
    this.symbolScrollOffset = 0;
    this.fullViewportHeight = 0;
    this.symbolLevel = ImeSymbolSheetLevel.FullScreen;
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: 0, animation: false });
    this.drawLockGlyph();
    this.onFullScreenChanged(true);
  }

  /** 关闭全屏符号页；锁定态被守卫拒绝并提示。 */
  closeMoreSymbols(): boolean {
    if (this.blocked) {
      return false;
    }
    if (this.locked) {
      this.showNotice(this.english ? 'Locked. Unlock first.' : '已锁定，请先解锁');
      return false;
    }
    if (this.symbolLevel === ImeSymbolSheetLevel.FullScreen) {
      this.symbolLevel = ImeSymbolSheetLevel.Primary;
      this.symbolScrollOffset = 0;
      this.symbolScroller.scrollTo({ xOffset: 0, yOffset: 0, animation: false });
      this.onFullScreenChanged(false);
    }
    return true;
  }

  /** 设置全屏符号页锁定态（仅全屏页有效；供宿主/测试驱动守卫）。 */
  setLocked(value: boolean): void {
    if (this.symbolLevel !== ImeSymbolSheetLevel.FullScreen) {
      this.locked = false;
      this.drawLockGlyph();
      return;
    }
    this.locked = value;
    this.drawLockGlyph();
  }

  /** 取消全部瞬态交互（宿主面板切换/窗口拆卸时调用）：关闭全屏、解锁、清提示。 */
  cancelInteractions(): void {
    this.clearNoticeTimer();
    this.notice = '';
    this.pressedKey = '';
    const wasFull: boolean = this.symbolLevel === ImeSymbolSheetLevel.FullScreen;
    this.symbolLevel = ImeSymbolSheetLevel.Primary;
    this.locked = false;
    this.symbolScrollOffset = 0;
    if (wasFull) {
      this.onFullScreenChanged(false);
    }
  }

  /** 清除指定通道符号频率（page 页面快捷符号 / sidebar T9 侧栏，各自独立）。 */
  resetSymbolFrequency(channel: ImeSymbolFrequencyChannel): void {
    if (channel === ImeSymbolFrequencyChannel.Page) {
      this.pageFrequency = [];
    } else if (channel === ImeSymbolFrequencyChannel.Sidebar) {
      this.sidebarFrequency = [];
    }
    this.onFrequencyReset(channel);
    this.onFrequencyChanged(channel, []);
    this.persistSymbolFrequency(channel, []);
  }

  /** 清除最近颜文字。 */
  resetKaomojiRecent(): void {
    this.recent = [];
    this.onRecentChanged(this.recent);
    this.persistKaomojiRecent(this.recent);
  }

  /** 供 T9 侧栏通道复用：记录一次符号使用并持久化（与 page 频率互不影响）。 */
  recordSymbolFrequency(channel: ImeSymbolFrequencyChannel, symbol: string): void {
    if (symbol.length === 0) {
      return;
    }
    if (channel === ImeSymbolFrequencyChannel.Sidebar) {
      this.sidebarFrequency = imeRecordSymbolFrequency(this.sidebarFrequency, symbol);
      this.onFrequencyChanged(channel, this.sidebarFrequency);
      this.persistSymbolFrequency(channel, this.sidebarFrequency);
      return;
    }
    this.pageFrequency = imeRecordSymbolFrequency(this.pageFrequency, symbol);
    this.onFrequencyChanged(channel, this.pageFrequency);
    this.persistSymbolFrequency(channel, this.pageFrequency);
  }

  /* ---------------------------------------------------------------- */
  /* 内部逻辑                                                          */
  /* ---------------------------------------------------------------- */

  private tokens(): ImeSemanticTokens {
    return new ImeSemanticTokens(this.palette);
  }

  private localizedBack(): string {
    return this.english ? 'Back' : '返回';
  }

  private localizedMore(): string {
    return this.english ? 'More' : '更多';
  }

  private localizedEnter(): string {
    return this.english ? 'Enter' : '换行';
  }

  private availableHeight(): number {
    if (Number.isFinite(this.availableHeightVp) && this.availableHeightVp > 0) {
      return this.availableHeightVp;
    }
    return Number.isFinite(this.panelHeight) && this.panelHeight > 0 ? this.panelHeight : 0;
  }

  private primaryKeyRadius(): number {
    const width: number = this.panelWidth > 0 ? this.panelWidth : 360;
    const height: number = this.panelHeight > 0 ? this.panelHeight : 240;
    const radius: number = imeKeyRadius(width, height);
    return radius > 4 ? radius : 4;
  }

  private primaryKeyFill(id: string, auxiliary: boolean): number {
    if (this.pressedKey === id) {
      return this.palette.pressed;
    }
    return auxiliary ? this.palette.auxiliary : this.palette.key;
  }

  private handlePrimaryTouch(id: string, event: TouchEvent): void {
    if (event.type === TouchType.Down) {
      this.pressedKey = this.blocked ? '' : id;
      return;
    }
    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      if (this.pressedKey === id) {
        this.pressedKey = '';
      }
    }
  }

  private handlePrimaryTap(id: string, label: string): void {
    if (this.blocked) {
      return;
    }
    if (id === 'more') {
      this.onFeedback();
      this.openMoreSymbols();
      return;
    }
    if (id === 'back') {
      this.onFeedback();
      this.requestBack();
      return;
    }
    if (id === 'backspace') {
      this.onFeedback();
      this.onBackspace();
      return;
    }
    if (id === 'enter') {
      this.onFeedback();
      this.onEnter();
      return;
    }
    if (id === 'comma' || id === 'period') {
      this.submitSymbol(label);
      return;
    }
    this.submitSymbol(label);
  }

  private submitSymbol(symbol: string): void {
    if (this.blocked || symbol.length === 0) {
      return;
    }
    const accepted: boolean = this.onLiteral(symbol);
    if (!accepted) {
      return;
    }
    this.onFeedback();
    this.recordSymbolFrequency(ImeSymbolFrequencyChannel.Page, symbol);
  }

  private handleFullSymbolTap(spec: ImeKeySpec): void {
    if (this.blocked) {
      return;
    }
    if (spec.action.kind !== ImeKeyActionKind.Text) {
      return;
    }
    const value: string = spec.action.value.length > 0 ? spec.action.value : spec.label;
    this.submitSymbol(value);
  }

  private quickRowSymbols(): string[] {
    const base: string[] = this.quickSymbols.length > 0
      ? this.quickSymbols
      : imeSortSymbolsByFrequency(IME_SYMBOL_QUICK_DEFAULTS, this.pageFrequency);
    const result: string[] = [];
    for (let i: number = 0; i < base.length && result.length < IME_SYMBOL_QUICK_MAX; i++) {
      const value: string = base[i];
      if (value.length > 0) {
        result.push(value);
      }
    }
    if (result.length === 0) {
      for (let i: number = 0; i < IME_SYMBOL_QUICK_DEFAULTS.length && result.length < IME_SYMBOL_QUICK_MAX; i++) {
        result.push(IME_SYMBOL_QUICK_DEFAULTS[i]);
      }
    }
    return result;
  }

  private selectSymbolCategory(title: string): void {
    if (this.blocked) {
      return;
    }
    let next: string = title;
    if (IME_SYMBOL_CATEGORIES.indexOf(next) < 0) {
      next = IME_SYMBOL_CATEGORIES[0];
    }
    if (next === this.symbolCategory) {
      return;
    }
    this.symbolCategory = next;
    this.fullRows = buildImeSymbolFullRows(next);
    this.symbolScrollOffset = 0;
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: 0, animation: false });
    this.onFeedback();
  }

  private toggleLock(): void {
    if (this.blocked || this.symbolLevel !== ImeSymbolSheetLevel.FullScreen) {
      return;
    }
    this.locked = !this.locked;
    this.onFeedback();
    this.drawLockGlyph();
    this.showNotice(this.locked
      ? (this.english ? 'Symbol page locked' : '符号页已锁定')
      : (this.english ? 'Unlocked' : '已解锁'));
  }

  private fullContentHeight(): number {
    return imeSymbolFullContentHeight(this.fullRows.length);
  }

  private scrollFullSymbols(direction: number): void {
    if (this.blocked) {
      return;
    }
    const contentHeight: number = this.fullContentHeight();
    const viewport: number = this.fullViewportHeight > 0 ? this.fullViewportHeight : contentHeight;
    const offsetResult: OffsetResult | undefined = this.symbolScroller.currentOffset();
    const current: number = offsetResult !== undefined && Number.isFinite(offsetResult.yOffset)
      ? offsetResult.yOffset : this.symbolScrollOffset;
    const rawNext: number = current + direction * IME_SYMBOL_FULL_ROW_HEIGHT_VP;
    const next: number = imeClampScrollOffset(rawNext, contentHeight, viewport);
    if (next === current) {
      return;
    }
    this.symbolScrollOffset = next;
    this.symbolScroller.scrollTo({ xOffset: 0, yOffset: next, animation: !this.reduceMotion });
    this.onFeedback();
  }

  private emojiColumns(): number {
    return imeKaomojiColumns(this.emojiCategory);
  }

  private emojiRows(): string[][] {
    return imeKaomojiRows(this.emojiCategory, this.recent);
  }

  private emojiHeadingText(): string {
    if (this.emojiCategory === IME_KAOMOJI_CATEGORY_COMMON ||
      this.emojiCategory === IME_KAOMOJI_CATEGORY_RECENT) {
      return this.emojiCategory;
    }
    return this.english ? ('Kaomoji · ' + this.emojiCategory) : ('颜文字 · ' + this.emojiCategory);
  }

  private emojiCellWidth(): string {
    return this.emojiColumns() === IME_KAOMOJI_EMOJI_COLUMNS ? '12.5%' : '33.33%';
  }

  private emojiFontSize(): number {
    return this.emojiColumns() === IME_KAOMOJI_EMOJI_COLUMNS
      ? IME_KAOMOJI_EMOJI_FONT_VP : IME_KAOMOJI_FACE_FONT_VP;
  }

  private emojiTabLabel(category: string): string {
    return category === IME_KAOMOJI_CATEGORY_RECENT ? '◷' : category;
  }

  private selectEmojiCategory(category: string): void {
    if (this.blocked) {
      return;
    }
    if (category !== IME_KAOMOJI_CATEGORY_RECENT && IME_KAOMOJI_TABS.indexOf(category) < 0) {
      return;
    }
    if (category === this.emojiCategory) {
      return;
    }
    this.emojiCategory = category;
    this.onFeedback();
  }

  private pickKaomoji(value: string): void {
    if (this.blocked || value.length === 0) {
      return;
    }
    const accepted: boolean = this.onKaomoji(value);
    if (!accepted) {
      return;
    }
    this.recent = imeKaomojiRecentAfterPick(this.recent, value);
    this.onRecentChanged(this.recent);
    this.onFeedback();
    this.persistKaomojiRecent(this.recent);
  }

  private showNotice(text: string): void {
    this.clearNoticeTimer();
    this.notice = text;
    if (text.length === 0) {
      return;
    }
    this.noticeTimerId = setTimeout(() => {
      this.noticeTimerId = -1;
      this.notice = '';
    }, IME_SYMBOL_LOCK_NOTICE_MS);
  }

  private clearNoticeTimer(): void {
    if (this.noticeTimerId >= 0) {
      clearTimeout(this.noticeTimerId);
      this.noticeTimerId = -1;
    }
  }

  /* ---------------- preferences（容错：无 context 时静默跳过） -------- */

  private contextOrNull(): common.Context | null {
    try {
      return getContext(this) as common.Context;
    } catch (_error) {
      return null;
    }
  }

  private loadStoredPreferences(): void {
    const context: common.Context | null = this.contextOrNull();
    if (context === null) {
      return;
    }
    this.loadStoredPreferencesAsync(context);
  }

  private async loadStoredPreferencesAsync(context: common.Context): Promise<void> {
    try {
      const page: string[] = await readImeSymbolFrequency(context, ImeSymbolFrequencyChannel.Page);
      const sidebar: string[] = await readImeSymbolFrequency(context, ImeSymbolFrequencyChannel.Sidebar);
      const recent: string[] = this.recent.length > 0
        ? this.recent : await readImeKaomojiRecent(context);
      if (!this.alive) {
        return;
      }
      if (page.length > 0) {
        this.pageFrequency = page;
      }
      if (sidebar.length > 0) {
        this.sidebarFrequency = sidebar;
      }
      if (this.recent.length === 0 && recent.length > 0) {
        this.recent = recent;
      }
    } catch (_error) {
      // 偏好读取失败不影响面板渲染与交互。
    }
  }

  private persistKaomojiRecent(values: string[]): void {
    if (!this.persistPreferences) {
      return;
    }
    const context: common.Context | null = this.contextOrNull();
    if (context === null) {
      return;
    }
    this.saveKaomojiRecentAsync(context, values);
  }

  private async saveKaomojiRecentAsync(context: common.Context, values: string[]): Promise<void> {
    try {
      await saveImeKaomojiRecent(context, values);
    } catch (_error) {
      // 持久化失败不阻断上屏。
    }
  }

  private persistSymbolFrequency(channel: ImeSymbolFrequencyChannel, values: string[]): void {
    if (!this.persistPreferences) {
      return;
    }
    const context: common.Context | null = this.contextOrNull();
    if (context === null) {
      return;
    }
    this.saveSymbolFrequencyAsync(context, channel, values);
  }

  private async saveSymbolFrequencyAsync(
    context: common.Context,
    channel: ImeSymbolFrequencyChannel,
    values: string[]
  ): Promise<void> {
    try {
      await saveImeSymbolFrequency(context, channel, values);
    } catch (_error) {
      // 持久化失败不阻断输入。
    }
  }

  /* ---------------- Canvas 矢量图标（禁系统字体图标） ---------------- */

  private drawMicGlyph(): void {
    if (!this.micReady) {
      return;
    }
    const ctx: CanvasRenderingContext2D = this.micContext;
    const color: string = imeSymbolArgbCss(this.palette.secondaryText);
    ctx.clearRect(0, 0, 18, 18);
    ctx.strokeStyle = color;
    ctx.fillStyle = color;
    ctx.lineWidth = 1.6;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    // 胶囊
    ctx.beginPath();
    ctx.arc(9, 5.8, 2.6, Math.PI, 0, false);
    ctx.lineTo(11.6, 9.2);
    ctx.arc(9, 9.2, 2.6, 0, Math.PI, false);
    ctx.closePath();
    ctx.fill();
    // U 形支架
    ctx.beginPath();
    ctx.arc(9, 9.4, 5.0, 0, Math.PI, false);
    ctx.stroke();
    // 竖杆
    ctx.beginPath();
    ctx.moveTo(9, 14.4);
    ctx.lineTo(9, 16.8);
    ctx.stroke();
  }

  private drawLockGlyph(): void {
    if (!this.lockReady) {
      return;
    }
    const ctx: CanvasRenderingContext2D = this.lockContext;
    const color: string = imeSymbolArgbCss(this.locked ? this.palette.accent : this.palette.text);
    ctx.clearRect(0, 0, 22, 22);
    ctx.strokeStyle = color;
    ctx.fillStyle = color;
    ctx.lineWidth = 1.8;
    ctx.lineCap = 'round';
    ctx.lineJoin = 'round';
    // 锁梁
    ctx.beginPath();
    ctx.arc(11, 9.4, 4.2, Math.PI, 0, false);
    ctx.stroke();
    if (this.locked) {
      ctx.beginPath();
      ctx.moveTo(6.8, 9.4);
      ctx.lineTo(6.8, 11.2);
      ctx.moveTo(15.2, 9.4);
      ctx.lineTo(15.2, 11.2);
      ctx.stroke();
    } else {
      ctx.beginPath();
      ctx.moveTo(15.2, 9.4);
      ctx.lineTo(15.2, 11.2);
      ctx.stroke();
    }
    // 锁体（用线段闭合绘制，避免依赖 rect 实现）
    ctx.beginPath();
    ctx.moveTo(5, 11.6);
    ctx.lineTo(17, 11.6);
    ctx.lineTo(17, 19.6);
    ctx.lineTo(5, 19.6);
    ctx.closePath();
    ctx.stroke();
    // 锁孔
    ctx.beginPath();
    ctx.arc(11, 14.8, 1.4, 0, Math.PI * 2);
    ctx.fill();
    ctx.beginPath();
    ctx.moveTo(11, 15.8);
    ctx.lineTo(11, 17.4);
    ctx.stroke();
  }

  /* ---------------------------------------------------------------- */
  /* Builders：符号主面板（photo_1）                                    */
  /* ---------------------------------------------------------------- */

  @Builder
  quickRow() {
    Row() {
      ForEach(this.quickRowSymbols(), (symbol: string, index: number) => {
        Text(symbol)
          .layoutWeight(1)
          .height('100%')
          .fontSize(IME_SYMBOL_QUICK_FONT_VP)
          .fontColor(this.palette.text)
          .textAlign(TextAlign.Center)
          .align(Alignment.Center)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .opacity(this.blocked ? 0.4 : 1)
          .focusable(true)
          .id('ime-symbol-quick-' + index.toString())
          .accessibilityText(symbol)
          .onClick(() => {
            if (this.blocked) {
              return;
            }
            this.submitSymbol(symbol);
          })
      }, (symbol: string, index: number) => 'quick:' + index.toString() + ':' + symbol)
      Stack({ alignContent: Alignment.Center }) {
        Text('×')
          .width('100%')
          .height('100%')
          .fontSize(IME_SYMBOL_QUICK_CLOSE_FONT_VP)
          .fontColor(this.palette.secondaryText)
          .textAlign(TextAlign.Center)
          .align(Alignment.Center)
      }
      .width(IME_SYMBOL_QUICK_CLOSE_WIDTH_VP)
      .height('100%')
      .opacity(this.blocked ? 0.4 : 1)
      .focusable(true)
      .id('ime-symbol-quick-close')
      .accessibilityText(this.english ? 'Back to keyboard' : '返回字母键盘')
      .onClick(() => {
        if (!this.blocked) {
          this.requestBack();
        }
      })
    }
    .width('100%')
    .height(IME_SYMBOL_QUICK_ROW_HEIGHT_VP)
    .padding({ left: 8, right: 4 })
    .alignItems(VerticalAlign.Center)
    .clip(true)
    .id('ime-symbol-quick-row')
  }

  @Builder
  primaryTextKey(id: string, label: string, weight: number, auxiliary: boolean, fontSize: number) {
    Text(label)
      .layoutWeight(weight)
      .height('100%')
      .fontSize(fontSize)
      .fontColor(this.palette.text)
      .fontWeight(FontWeight.Normal)
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(this.primaryKeyFill(id, auxiliary))
      .borderRadius(this.primaryKeyRadius())
      .border({ width: 1, color: imePaletteBorder(this.palette, auxiliary) })
      .clip(true)
      .opacity(this.blocked ? 0.4 : 1)
      .focusable(true)
      .id('ime-symbol-primary-' + id)
      .accessibilityText(label)
      .onTouch((event: TouchEvent) => {
        this.handlePrimaryTouch(id, event);
      })
      .onClick(() => {
        this.handlePrimaryTap(id, label);
      })
  }

  @Builder
  spaceKey() {
    Stack({ alignContent: Alignment.Center }) {
      Canvas(this.micContext)
        .width(18)
        .height(18)
        .onReady(() => {
          this.micReady = true;
          this.drawMicGlyph();
        })
    }
    .layoutWeight(3.6)
    .height('100%')
    .backgroundColor(this.primaryKeyFill('space', false))
    .borderRadius(this.primaryKeyRadius())
    .border({ width: 1, color: imePaletteBorder(this.palette, false) })
    .clip(true)
    .opacity(this.blocked ? 0.4 : 1)
    .focusable(true)
    .id('ime-symbol-primary-space')
    .accessibilityText(this.english ? 'Space' : '空格')
    .onTouch((event: TouchEvent) => {
      this.handlePrimaryTouch('space', event);
    })
    .onClick(() => {
      if (this.blocked) {
        return;
      }
      this.onFeedback();
      this.onSpace();
    })
  }

  @Builder
  primarySymbolPanel() {
    Column() {
      this.quickRow()
      Column({ space: IME_SYMBOL_PRIMARY_GAP_VP }) {
        Row({ space: IME_SYMBOL_PRIMARY_GAP_VP }) {
          ForEach(IME_SYMBOL_PRIMARY_DIGITS, (digit: string) => {
            this.primaryTextKey('digit_' + digit, digit, 1, false, 20)
          }, (digit: string) => 'digit:' + digit)
        }
        .width('100%')
        .layoutWeight(1)
        .alignItems(VerticalAlign.Center)

        Row({ space: IME_SYMBOL_PRIMARY_GAP_VP }) {
          ForEach(IME_SYMBOL_PRIMARY_ROW2, (symbol: string, index: number) => {
            this.primaryTextKey('row2_' + index.toString(), symbol, 1, false, 18)
          }, (symbol: string, index: number) => 'row2:' + index.toString() + ':' + symbol)
        }
        .width('100%')
        .layoutWeight(1)
        .padding({ left: 20, right: 20 })
        .alignItems(VerticalAlign.Center)

        Row({ space: IME_SYMBOL_PRIMARY_GAP_VP }) {
          this.primaryTextKey('more', this.localizedMore(), 1.25, true, 14)
          ForEach(IME_SYMBOL_PRIMARY_ROW3, (symbol: string, index: number) => {
            this.primaryTextKey('row3_' + index.toString(), symbol, 1, false, 18)
          }, (symbol: string, index: number) => 'row3:' + index.toString() + ':' + symbol)
          this.primaryTextKey('backspace', '⌫', 1.25, true, 20)
        }
        .width('100%')
        .layoutWeight(1)
        .alignItems(VerticalAlign.Center)

        Row({ space: IME_SYMBOL_PRIMARY_GAP_VP }) {
          this.primaryTextKey('back', this.localizedBack(), 1.4, true, 14)
          this.primaryTextKey('comma', '，', 1, false, 18)
          this.spaceKey()
          this.primaryTextKey('period', '。', 1, false, 18)
          this.primaryTextKey('enter', this.localizedEnter(), 1.4, true, 14)
        }
        .width('100%')
        .layoutWeight(1)
        .alignItems(VerticalAlign.Center)
      }
      .layoutWeight(1)
      .width('100%')
      .padding({
        left: IME_SYMBOL_PRIMARY_PADDING_H_VP,
        right: IME_SYMBOL_PRIMARY_PADDING_H_VP,
        top: 4,
        bottom: 6
      })
      .clip(true)
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-symbol-primary-panel')
  }

  /* ---------------------------------------------------------------- */
  /* Builders：全屏符号页（photo_6）                                    */
  /* ---------------------------------------------------------------- */

  @Builder
  railBackButton() {
    Text(this.localizedBack())
      .width('100%')
      .height(44)
      .fontSize(14)
      .fontColor(this.palette.text)
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(this.palette.auxiliary)
      .borderRadius(8)
      .clip(true)
      .opacity(this.blocked ? 0.4 : 1)
      .focusable(true)
      .id('ime-symbol-rail-back')
      .accessibilityText(this.localizedBack())
      .onClick(() => {
        if (this.blocked) {
          return;
        }
        this.onFeedback();
        this.requestBack();
      })
  }

  @Builder
  railArrowButton(label: string, direction: number) {
    Text(label)
      .width('100%')
      .layoutWeight(1)
      .fontSize(18)
      .fontColor(this.palette.text)
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .maxLines(1)
      .focusable(true)
      .id(direction < 0 ? 'ime-symbol-rail-up' : 'ime-symbol-rail-down')
      .accessibilityText(direction < 0
        ? (this.english ? 'Scroll symbols up' : '向上翻符号')
        : (this.english ? 'Scroll symbols down' : '向下翻符号'))
      .onClick(() => {
        if (this.blocked) {
          return;
        }
        this.scrollFullSymbols(direction);
      })
  }

  @Builder
  railLockButton() {
    Stack({ alignContent: Alignment.Center }) {
      Canvas(this.lockContext)
        .width(22)
        .height(22)
        .onReady(() => {
          this.lockReady = true;
          this.drawLockGlyph();
        })
    }
    .width('100%')
    .height(44)
    .backgroundColor(this.locked ? this.palette.accent : this.palette.auxiliary)
    .borderRadius(8)
    .clip(true)
    .opacity(this.blocked ? 0.4 : 1)
    .focusable(true)
    .id('ime-symbol-rail-lock')
    .accessibilityText(this.locked
      ? (this.english ? 'Unlock symbol page' : '解锁符号页')
      : (this.english ? 'Lock symbol page' : '锁定符号页'))
    .onClick(() => {
      this.toggleLock();
    })
  }

  @Builder
  symbolRail() {
    Column({ space: IME_SYMBOL_RAIL_GAP_VP }) {
      this.railBackButton()
      Column() {
        this.railArrowButton('↑', -1)
        this.railArrowButton('↓', 1)
      }
      .width('100%')
      .layoutWeight(1)
      .backgroundColor(this.palette.auxiliary)
      .borderRadius(8)
      .clip(true)
      .opacity(this.blocked ? 0.4 : 1)

      this.railLockButton()
    }
    .width(IME_SYMBOL_RAIL_WIDTH_VP)
    .height('100%')
    .padding({ left: 4, right: 6, top: 6, bottom: 4 })
    .clip(true)
    .id('ime-symbol-rail')
  }

  @Builder
  symbolCategoryChip(title: string) {
    Text(imeSymbolCategoryIcon(title))
      .width(IME_SYMBOL_CATEGORY_ITEM_WIDTH_VP)
      .height(IME_SYMBOL_CATEGORY_ITEM_HEIGHT_VP)
      .fontSize(14)
      .fontColor(this.symbolCategory === title ? this.palette.text : this.palette.secondaryText)
      .fontWeight(this.symbolCategory === title ? FontWeight.Medium : FontWeight.Normal)
      .textAlign(TextAlign.Center)
      .align(Alignment.Center)
      .maxLines(1)
      .textOverflow({ overflow: TextOverflow.Ellipsis })
      .backgroundColor(this.symbolCategory === title ? this.palette.auxiliary : IME_SYMBOL_TRANSPARENT)
      .borderRadius(8)
      .margin({ right: 2 })
      .clip(true)
      .opacity(this.blocked ? 0.4 : 1)
      .focusable(true)
      .id('ime-symbol-category-' + title)
      .accessibilityText(imeSymbolCategoryAccessibility(title, this.english))
      .onClick(() => {
        this.selectSymbolCategory(title);
      })
  }

  @Builder
  symbolCategoryRow() {
    Row() {
      Text('⌫')
        .width(IME_SYMBOL_CATEGORY_ITEM_WIDTH_VP)
        .height(IME_SYMBOL_CATEGORY_ITEM_HEIGHT_VP)
        .fontSize(18)
        .fontColor(this.palette.text)
        .textAlign(TextAlign.Center)
        .align(Alignment.Center)
        .maxLines(1)
        .backgroundColor(this.palette.auxiliary)
        .borderRadius(8)
        .margin({ left: 8, right: 4 })
        .clip(true)
        .opacity(this.blocked ? 0.4 : 1)
        .focusable(true)
        .id('ime-symbol-full-backspace')
        .accessibilityText(this.english ? 'Backspace' : '退格')
        .onClick(() => {
          if (this.blocked) {
            return;
          }
          this.onFeedback();
          this.onBackspace();
        })

      Scroll() {
        Row() {
          ForEach(IME_SYMBOL_CATEGORIES, (title: string) => {
            this.symbolCategoryChip(title)
          }, (title: string) =>
            'symbol-cat:' + title + ':' + (this.symbolCategory === title ? '1' : '0'))
        }
        .height(IME_SYMBOL_CATEGORY_ROW_HEIGHT_VP)
        .padding({ left: 4, right: 8 })
        .alignItems(VerticalAlign.Center)
      }
      .layoutWeight(1)
      .height(IME_SYMBOL_CATEGORY_ROW_HEIGHT_VP)
      .scrollable(ScrollDirection.Horizontal)
      .scrollBar(BarState.Off)
      .clip(true)
      .id('ime-symbol-category-row')
    }
    .width('100%')
    .height(IME_SYMBOL_CATEGORY_ROW_HEIGHT_VP)
    .alignItems(VerticalAlign.Center)
    .clip(true)
  }

  @Builder
  fullSymbolPanel() {
    Column() {
      Row() {
        Stack() {
          Scroll(this.symbolScroller) {
            Column() {
              ImeKeyGrid({
                palette: this.palette,
                layout: this.fullRows,
                mode: ImeKeyGridMode.Weighted,
                layer: ImeKeyboardLayer.SYMBOLS,
                form: ImeKeyboardForm.Normal,
                insetSecondRow: false,
                english: this.english,
                blocked: this.blocked,
                onKeyTap: (spec: ImeKeySpec): void => {
                  this.handleFullSymbolTap(spec);
                }
              })
                .width('100%')
                .height(this.fullContentHeight())
            }
            .width('100%')
            .height(this.fullContentHeight())
          }
          .width('100%')
          .height('100%')
          .scrollBar(BarState.Off)
          .clip(true)
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            const height: number = Number(newValue.height) || 0;
            if (height > 0) {
              this.fullViewportHeight = height;
              const clamped: number = imeClampScrollOffset(
                this.symbolScrollOffset,
                this.fullContentHeight(),
                height
              );
              if (clamped !== this.symbolScrollOffset) {
                this.symbolScrollOffset = clamped;
                this.symbolScroller.scrollTo({
                  xOffset: 0,
                  yOffset: clamped,
                  animation: false
                });
              }
            }
          })
          .id('ime-symbol-full-scroll')
        }
        .layoutWeight(1)
        .height('100%')
        .padding({ left: 6, top: 6, bottom: 4 })
        .clip(true)

        this.symbolRail()
      }
      .layoutWeight(1)
      .width('100%')
      .clip(true)

      this.symbolCategoryRow()
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-symbol-full-panel')
  }

  /* ---------------------------------------------------------------- */
  /* Builders：表情 / 颜文字面板（ImeKaomojiPanel）                      */
  /* ---------------------------------------------------------------- */

  @Builder
  emojiRowView(row: string[], rowIndex: number) {
    Row() {
      ForEach(row, (value: string, columnIndex: number) => {
        Text(value)
          .width(this.emojiCellWidth())
          .height(IME_KAOMOJI_ROW_HEIGHT_VP)
          .fontSize(this.emojiFontSize())
          .fontColor(this.palette.text)
          .textAlign(TextAlign.Center)
          .align(Alignment.Center)
          .maxLines(1)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .opacity(this.blocked ? 0.4 : 1)
          .focusable(true)
          .id('ime-kaomoji-' + rowIndex.toString() + '-' + columnIndex.toString())
          .accessibilityText((this.english ? 'Insert ' : '输入 ') + value)
          .onClick(() => {
            if (this.blocked) {
              return;
            }
            this.pickKaomoji(value);
          })
      }, (value: string, columnIndex: number) =>
        'kaomoji-cell:' + rowIndex.toString() + ':' + columnIndex.toString() + ':' + value)
    }
    .width('100%')
    .height(IME_KAOMOJI_ROW_HEIGHT_VP)
    .alignItems(VerticalAlign.Center)
    .clip(true)
  }

  @Builder
  emojiTabsRow() {
    Scroll() {
      Row() {
        Text('←')
          .width(IME_KAOMOJI_TAB_WIDTH_VP)
          .height(IME_KAOMOJI_TAB_HEIGHT_VP)
          .fontSize(IME_KAOMOJI_BACK_FONT_VP)
          .fontColor(this.tokens().selectedLabel)
          .textAlign(TextAlign.Center)
          .align(Alignment.Center)
          .maxLines(1)
          .backgroundColor(this.palette.accent)
          .borderRadius(IME_KAOMOJI_TAB_RADIUS_VP)
          .margin({ right: IME_KAOMOJI_TAB_GAP_VP })
          .clip(true)
          .opacity(this.blocked ? 0.4 : 1)
          .focusable(true)
          .id('ime-kaomoji-back')
          .accessibilityText(this.localizedBack())
          .onClick(() => {
            if (this.blocked) {
              return;
            }
            this.onBack();
          })

        ForEach(IME_KAOMOJI_TABS, (category: string) => {
          Text(this.emojiTabLabel(category))
            .width(IME_KAOMOJI_TAB_WIDTH_VP)
            .height(IME_KAOMOJI_TAB_HEIGHT_VP)
            .fontSize(IME_KAOMOJI_TAB_FONT_VP)
            .fontColor(this.emojiCategory === category ? this.palette.text : this.palette.secondaryText)
            .fontWeight(this.emojiCategory === category ? FontWeight.Medium : FontWeight.Normal)
            .textAlign(TextAlign.Center)
            .align(Alignment.Center)
            .maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
            .backgroundColor(this.emojiCategory === category
              ? this.palette.auxiliary : IME_SYMBOL_TRANSPARENT)
            .borderRadius(IME_KAOMOJI_TAB_RADIUS_VP)
            .margin({ right: IME_KAOMOJI_TAB_GAP_VP })
            .clip(true)
            .opacity(this.blocked ? 0.4 : 1)
            .focusable(true)
            .id('ime-kaomoji-tab-' + category)
            .accessibilityText(category)
            .onClick(() => {
              this.selectEmojiCategory(category);
            })
        }, (category: string) =>
          'kaomoji-tab:' + category + ':' + (this.emojiCategory === category ? '1' : '0'))
      }
      .height(IME_KAOMOJI_TABS_HEIGHT_VP)
      .padding({ left: IME_KAOMOJI_PADDING_H_VP, right: IME_KAOMOJI_PADDING_H_VP })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .height(IME_KAOMOJI_TABS_HEIGHT_VP)
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .clip(true)
    .id('ime-kaomoji-tabs')
  }

  @Builder
  emojiPanel() {
    Column() {
      Text(this.emojiHeadingText())
        .width('100%')
        .height(IME_KAOMOJI_HEADING_HEIGHT_VP)
        .fontSize(IME_KAOMOJI_HEADING_FONT_VP)
        .fontColor(this.palette.secondaryText)
        .textAlign(TextAlign.Start)
        .align(Alignment.Center)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .padding({ left: IME_KAOMOJI_PADDING_H_VP, right: IME_KAOMOJI_PADDING_H_VP })
        .clip(true)
        .id('ime-kaomoji-heading')
        .accessibilityText(this.emojiHeadingText())

      if (this.emojiRows().length === 0) {
        Text('暂无最近使用')
          .width('100%')
          .height(IME_KAOMOJI_ROW_HEIGHT_VP)
          .fontSize(IME_KAOMOJI_EMPTY_FONT_VP)
          .fontColor(this.palette.secondaryText)
          .textAlign(TextAlign.Center)
          .clip(true)
          .id('ime-kaomoji-empty')
      } else {
        Scroll() {
          Column() {
            ForEach(this.emojiRows(), (row: string[], rowIndex: number) => {
              this.emojiRowView(row, rowIndex)
            }, (row: string[], rowIndex: number) =>
              'kaomoji-row:' + rowIndex.toString() + ':' + row.join('|'))
          }
          .width('100%')
          .clip(true)
        }
        .layoutWeight(1)
        .width('100%')
        .padding({ left: IME_KAOMOJI_PADDING_H_VP, right: IME_KAOMOJI_PADDING_H_VP })
        .scrollBar(BarState.Off)
        .clip(true)
        .id('ime-kaomoji-scroll')
      }

      this.emojiTabsRow()
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .padding({ bottom: IME_KAOMOJI_PADDING_BOTTOM_VP })
    .clip(true)
    .id('ime-kaomoji-panel')
  }

  /* ---------------------------------------------------------------- */
  /* Builders：守卫提示                                                 */
  /* ---------------------------------------------------------------- */

  @Builder
  noticeToast() {
    Row() {
      Text(this.notice)
        .fontSize(12)
        .fontColor(this.palette.text)
        .padding({ left: 12, right: 12, top: 5, bottom: 5 })
        .backgroundColor(this.palette.auxiliary)
        .borderRadius(12)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .clip(true)
    }
    .width('100%')
    .justifyContent(FlexAlign.Center)
    .position({ x: 0, y: 6 })
    .hitTestBehavior(HitTestMode.None)
    .clip(true)
    .id('ime-symbol-notice')
  }

  /* ---------------------------------------------------------------- */
  /* 视图                                                              */
  /* ---------------------------------------------------------------- */

  build() {
    Stack({ alignContent: Alignment.TopStart }) {
      if (this.mode === ImeSymbolEmojiMode.Emoji) {
        this.emojiPanel()
      } else if (this.symbolLevel === ImeSymbolSheetLevel.FullScreen) {
        this.fullSymbolPanel()
      } else {
        this.primarySymbolPanel()
      }
      if (this.notice.length > 0) {
        this.noticeToast()
      }
    }
    .width('100%')
    .height(this.availableHeightVp > 0 ? this.availableHeightVp : '100%')
    .backgroundColor(this.palette.surface)
    .clip(true)
    .id('ime-symbol-emoji-panel')
    .onAreaChange((_oldValue: Area, newValue: Area) => {
      const width: number = Number(newValue.width) || 0;
      const height: number = Number(newValue.height) || 0;
      if (width > 0 && Math.abs(width - this.panelWidth) > 0.01) {
        this.panelWidth = width;
      }
      if (height > 0 && Math.abs(height - this.panelHeight) > 0.01) {
        this.panelHeight = height;
      }
    })
  }
}

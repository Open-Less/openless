/**
 * ImeClipboardPanel —— T30 剪贴板 / 常用语面板（HarmonyOS ArkUI 全新实现）
 *
 * 对齐安卓真源 openless-all/android/kotlin/ImeClipboardPanel.kt（dp → vp 1:1）：
 * - 顶部 54vp 条：居中的胶囊选择框（剪贴板 / 常用语，胶囊底色 palette.key、
 *   圆角 17、内边距 3、左右各留 60vp），选中项下方一块滑动指示条
 *   （圆角 14、accent 半透明 0x33，进度在 180ms 内插值；reduced motion /
 *   未挂载时直接落位）；常用语页右侧显示 36×34 的“＋”新增按钮（圆角 8）。
 * - 标签文案（14sp）随指示条进度在 secondaryText ↔ accent 之间插值，
 *   透明度 0.72 → 1.0，选中项粗体。
 * - 剪贴板页分类行：全部 / 最近（最近 3 快捷） / 文本 / 数字 / 链接；
 *   历史条目上限 200（`IME_CLIP_HISTORY_LIMIT`）。
 * - 列表（Scroll + Column）：条目卡 8vp 圆角、palette.key 底、最小高 48vp、
 *   15sp 两行截断；预览文本经 T09 `previewText` 按字素安全截断（最多 96 个字素），
 *   置顶/收藏条目带“↑  ”前缀。点击卡片直接上屏（最近历史仅在上屏成功后由
 *   宿主播更新，本组件不提前改序）。
 * - 行操作（显式按钮，无滑动删除手势）：
 *   · 剪贴板条目：删除 / 润色 / 保存为常用语（收藏），三个 36×40 图标键
 *     （palette.key 与 text 16% 混合的胶囊底、T18 图标键语义：删除=error 色）。
 *   · 常用语条目：置顶↔取消置顶 / 编辑 / 删除，三枚独立圆角 12 的 13sp 文字键。
 * - 长按剪贴板条目（非 blocked、非润色中）打开润色菜单：说明“润色会将此条文字
 *   发送至已配置的 AI 服务”+ 使用默认风格包润色 / 选择风格包润色 / 取消；
 *   回调通过 `stillValid` 闭包校验代际令牌与操作代际，过期回调不得写入编辑器。
 * - 覆盖预览：`showPreview(text, confirm)` 用顶层 Stack 覆盖（保留面板总高），
 *   全文可滚动 + 取消 / 上屏双键（上屏需校验代际、overlay 归属与 blocked）；
 *   润色菜单同样以覆盖层呈现，小高度可滚动。
 * - 底部动作条：清空（只移除未收藏/未置顶条目，收藏保留；无可清内容时禁用）
 *   与返回。
 *
 * 交互契约：
 * - 历史 ≤ 200；最近 3 快捷（最近分类）；单条收藏（保存为常用语）/ 删除；
 *   清空保留收藏（filter pinned）。
 * - 敏感剪贴板标记过滤、隐私/密码字段禁用历史推荐与学习由宿主负责：宿主只把
 *   已过滤的条目经 `entries` / `render(...)` 下发；隐私字段期间调用
 *   `setBlocked(true)`（全部行与动作失效并置灰，清空/新增禁用），
 *   `clearPrivateContent(token)` 立即清空展示且阻断交互。
 * - 显式复制/导入：本组件从不读取系统剪贴板，只消费宿主传入的条目。
 * - 代际令牌：`generation`（渲染代际，行闭包/预览确认据此防过期）与
 *   `actionGeneration`（操作代际，润色菜单/异步润色回调据此防过期）；
 *   `rowCurrent(rendered)` 统一校验代际 + 已挂载 + 未阻断 + 无覆盖层。
 * - 所有按钮点击前均经 `isBlocked()` / `rowCurrent` 门禁，阻断态不误触。
 *
 * ArkUI 要点：
 * - 根 Stack 承载“内容 Column + 顶层覆盖层”，高度 100% 填满宿主键盘区；
 * - 标签/指示条/分类行/列表/底部动作条全部使用 palette 语义色，浅灰底
 *   （亮色 surface 0xFFD3D5DA）；指示条动画经 `animateTo` 并受 reduced motion 门禁；
 * - 指示条宽度由胶囊 `onAreaChange` 实测（宽度 − 6vp 后二分），未测得前居左占半；
 * - 列表滚动位置在数据更新时经 `setTimeout(0)` 异步恢复，reset 时回到顶部。
 *
 * 依赖：T01（ImeThemeTokens：ImePalette / ImeSemanticTokens / ImeMotion）、
 *       T09（ImeTextUtils：previewText 字素安全预览）。
 */

import {
  ImeMotion,
  ImePalette,
  ImeSemanticTokens,
  resolveImePalette
} from './ImeThemeTokens';
import { previewText } from './ImeTextUtils';

/* ------------------------------------------------------------------ */
/* 常量（安卓 dp → 鸿蒙 vp 1:1）                                        */
/* ------------------------------------------------------------------ */

/** 剪贴板历史上限（交互契约：历史 ≤ 200）。 */
export const IME_CLIP_HISTORY_LIMIT: number = 200;
/** 最近分类 / 最近快捷条数。 */
export const IME_CLIP_RECENT_COUNT: number = 3;
/** 列表预览的最大字素数（安卓 `ImeClipboardPanel.PREVIEW_GRAPHEMES`）。 */
export const IME_CLIP_PREVIEW_GRAPHEMES: number = 96;

/** 顶部选择条总高（安卓 `dp(54)`，与打字工具栏同高，避免头部跳动）。 */
export const IME_CLIP_STRIP_HEIGHT_VP: number = 54;
/** 胶囊选择框高度（安卓 `dp(34)`）。 */
export const IME_CLIP_TAB_PILL_HEIGHT_VP: number = 34;
/** 胶囊圆角（安卓 `dp(17)`）。 */
export const IME_CLIP_TAB_PILL_RADIUS_VP: number = 17;
/** 指示条圆角（安卓 `dp(14)`）。 */
export const IME_CLIP_TAB_INDICATOR_RADIUS_VP: number = 14;
/** 胶囊内边距（安卓 `dp(3)`）。 */
export const IME_CLIP_TAB_PADDING_VP: number = 3;
/** 胶囊左右各留的边距（安卓 `dp(60)`）。 */
export const IME_CLIP_TAB_SIDE_MARGIN_VP: number = 60;
/** 标签字号（安卓 `14f`）。 */
export const IME_CLIP_TAB_FONT_VP: number = 14;
/** 新增常用语按钮宽（安卓 `dp(36)`）。 */
export const IME_CLIP_ADD_BUTTON_WIDTH_VP: number = 36;
/** 新增常用语按钮高（安卓 `dp(34)`）。 */
export const IME_CLIP_ADD_BUTTON_HEIGHT_VP: number = 34;
/** 新增常用语按钮圆角（安卓 `button()` 圆角 `dp(8)`）。 */
export const IME_CLIP_ADD_BUTTON_RADIUS_VP: number = 8;
/** 新增常用语按钮距右边缘（安卓 `dp(14)`）。 */
export const IME_CLIP_ADD_BUTTON_MARGIN_RIGHT_VP: number = 14;

/** 分类行高度。 */
export const IME_CLIP_CATEGORY_HEIGHT_VP: number = 32;
/** 分类芯片高度。 */
export const IME_CLIP_CATEGORY_CHIP_HEIGHT_VP: number = 26;
/** 分类芯片圆角。 */
export const IME_CLIP_CATEGORY_CHIP_RADIUS_VP: number = 13;
/** 分类芯片字号。 */
export const IME_CLIP_CATEGORY_FONT_VP: number = 12;

/** 条目卡圆角（安卓 `applyButton` 圆角 `dp(8)`）。 */
export const IME_CLIP_CARD_RADIUS_VP: number = 8;
/** 条目卡最小高度（安卓 `dp(48)`）。 */
export const IME_CLIP_CARD_MIN_HEIGHT_VP: number = 48;
/** 条目正文 / 预览字号（安卓 `15f`）。 */
export const IME_CLIP_ROW_FONT_VP: number = 15;
/** 条目左右外边距（安卓 `dp(12)`）。 */
export const IME_CLIP_ROW_SIDE_MARGIN_VP: number = 12;
/** 条目上下外边距（安卓 `dp(2)`）。 */
export const IME_CLIP_ROW_VERTICAL_GAP_VP: number = 2;

/** 剪贴板行操作胶囊圆角（安卓 `dp(10)`）。 */
export const IME_CLIP_ACTIONS_RADIUS_VP: number = 10;
/** 行内图标尺寸（安卓 `dp(22)`）。 */
export const IME_CLIP_ACTION_ICON_SIZE_VP: number = 22;
/** 行内图标键宽（紧凑图标键）。 */
export const IME_CLIP_ACTION_BUTTON_WIDTH_VP: number = 36;
/** 行内图标键高。 */
export const IME_CLIP_ACTION_BUTTON_HEIGHT_VP: number = 40;
/** 行操作胶囊底色混合比例（安卓 `ArgbEvaluator.evaluate(.16f, key, text)`）。 */
export const IME_CLIP_ACTION_FILL_RATIO: number = 0.16;

/** 常用语行操作键圆角（安卓 `capsule(dp(12), palette.key)`）。 */
export const IME_CLIP_PHRASE_ACTION_RADIUS_VP: number = 12;
/** 常用语行操作键字号（安卓 `13f`）。 */
export const IME_CLIP_PHRASE_ACTION_FONT_VP: number = 13;
/** 常用语行操作键高。 */
export const IME_CLIP_PHRASE_ACTION_HEIGHT_VP: number = 40;

/** 底部动作条高度。 */
export const IME_CLIP_BOTTOM_BAR_HEIGHT_VP: number = 52;
/** 底部动作条按钮高度。 */
export const IME_CLIP_BOTTOM_BUTTON_HEIGHT_VP: number = 40;
/** 底部动作条按钮圆角。 */
export const IME_CLIP_BOTTOM_BUTTON_RADIUS_VP: number = 10;

/** 空态高度（安卓 `dp(48)`）。 */
export const IME_CLIP_EMPTY_HEIGHT_VP: number = 48;
/** 空态字号（安卓 `15f`）。 */
export const IME_CLIP_EMPTY_FONT_VP: number = 15;

/** 覆盖层底部按钮高度（安卓 `dp(48)`）。 */
export const IME_CLIP_OVERLAY_BUTTON_HEIGHT_VP: number = 48;
/** 润色菜单取消键高度（安卓 `dp(44)`）。 */
export const IME_CLIP_POLISH_CANCEL_HEIGHT_VP: number = 44;
/** 覆盖层按钮圆角（安卓 `dp(8)`）。 */
export const IME_CLIP_OVERLAY_BUTTON_RADIUS_VP: number = 8;

/** 指示条 accent 透明度（安卓 `palette.accent and 0x33FFFFFF`）。 */
export const IME_CLIP_TAB_INDICATOR_ALPHA: number = 0x33;
/** 未选中标签最低透明度（安卓 `0.72f`）。 */
export const IME_CLIP_TAB_ALPHA_MIN: number = 0.72;
/** 阻断态行透明度（安卓 `0.45f`）。 */
export const IME_CLIP_BLOCKED_ALPHA: number = 0.45;
/** 指示条动画时长（安卓 `ValueAnimator.duration = 180L`）。 */
export const IME_CLIP_TAB_ANIMATION_MS: number = 180;

/* ------------------------------------------------------------------ */
/* 公共类型与纯函数                                                     */
/* ------------------------------------------------------------------ */

/** 剪贴板 / 常用语条目（宿主 ClipboardEntry 同形：id / text / pinned / usedAt）。 */
export interface ImeClipboardEntry {
  /** 稳定标识（宿主 ClipboardEntry.id；常用语可复用或自生成）。 */
  id: string;
  /** 完整文本（上屏始终使用它，绝不用预览截断结果）。 */
  text: string;
  /** 剪贴板：已收藏；常用语：已置顶。清空/阻断时收藏与置顶条目保留。 */
  pinned: boolean;
  /** 最近使用时间（毫秒），用于“最近”分类排序。 */
  usedAt: number;
}

/** 剪贴板分类（全部 / 最近 / 文本 / 数字 / 链接）。 */
export enum ImeClipboardCategory {
  All = 'all',
  Recent = 'recent',
  Text = 'text',
  Number = 'number',
  Link = 'link'
}

/** 顶层覆盖层种类。 */
export enum ImeClipboardOverlay {
  None = 'none',
  Preview = 'preview',
  Polish = 'polish'
}

/** 分类行顺序。 */
export const IME_CLIP_CATEGORIES: ImeClipboardCategory[] = [
  ImeClipboardCategory.All,
  ImeClipboardCategory.Recent,
  ImeClipboardCategory.Text,
  ImeClipboardCategory.Number,
  ImeClipboardCategory.Link
];

function clampByte(value: number): number {
  if (!Number.isFinite(value)) return 0;
  return Math.max(0, Math.min(255, Math.round(value)));
}

function channelOf(value: number, shift: number): number {
  return Math.floor(value / Math.pow(2, shift)) % 256;
}

function packArgb(a: number, r: number, g: number, b: number): number {
  return clampByte(a) * 16777216 + clampByte(r) * 65536 + clampByte(g) * 256 + clampByte(b);
}

/**
 * 安卓 `ArgbEvaluator.evaluate(fraction, from, to)`：逐通道（含 alpha）线性插值。
 * fraction 越界钳制到 [0, 1]。
 */
export function blendImeArgb(from: number, to: number, fraction: number): number {
  const t: number = Number.isFinite(fraction) ? Math.max(0, Math.min(1, fraction)) : 0;
  const a: number = channelOf(from, 24) + (channelOf(to, 24) - channelOf(from, 24)) * t;
  const r: number = channelOf(from, 16) + (channelOf(to, 16) - channelOf(from, 16)) * t;
  const g: number = channelOf(from, 8) + (channelOf(to, 8) - channelOf(from, 8)) * t;
  const b: number = channelOf(from, 0) + (channelOf(to, 0) - channelOf(from, 0)) * t;
  return packArgb(a, r, g, b);
}

/** 用给定 alpha 覆盖 ARGB 颜色（安卓 `color and 0x00FFFFFF or alpha`）。 */
export function tintImeAlpha(color: number, alpha: number): number {
  return packArgb(alpha, channelOf(color, 16), channelOf(color, 8), channelOf(color, 0));
}

/** 按字素上限生成列表预览（不用于上屏文本）。 */
export function previewClipboardEntry(text: string, pinned: boolean): string {
  const shown: string = previewText(text, IME_CLIP_PREVIEW_GRAPHEMES);
  return pinned ? '↑  ' + shown : shown;
}

/** 分类判定：链接 / 纯数字（含正负号、千分位、小数、百分号、货币符号）/ 其余为文本。 */
export function classifyImeClipboardText(text: string): ImeClipboardCategory {
  const trimmed: string = text.trim();
  if (trimmed.length === 0) return ImeClipboardCategory.Text;
  const lower: string = trimmed.toLowerCase();
  if (lower.startsWith('http://') || lower.startsWith('https://') ||
    lower.startsWith('www.') || lower.startsWith('mailto:')) {
    return ImeClipboardCategory.Link;
  }
  let digits: number = 0;
  let dots: number = 0;
  for (let i = 0; i < trimmed.length; i++) {
    const ch: string = trimmed.charAt(i);
    if (ch >= '0' && ch <= '9') {
      digits++;
      continue;
    }
    if (ch === '.') {
      dots++;
      if (dots > 1) return ImeClipboardCategory.Text;
      continue;
    }
    if (ch === '+' || ch === '-' || ch === ',' || ch === ' ' || ch === '%' ||
      ch === '¥' || ch === '$' || ch === '€' || ch === '£') {
      continue;
    }
    return ImeClipboardCategory.Text;
  }
  return digits > 0 ? ImeClipboardCategory.Number : ImeClipboardCategory.Text;
}

/** 过滤空文本并截断到历史上限（≤ 200），复制条目避免与宿主共享引用。 */
export function clampImeClipboardEntries(rows: ImeClipboardEntry[]): ImeClipboardEntry[] {
  const out: ImeClipboardEntry[] = [];
  for (let i = 0; i < rows.length && out.length < IME_CLIP_HISTORY_LIMIT; i++) {
    const row: ImeClipboardEntry = rows[i];
    if (row.text.length === 0) continue;
    const copy: ImeClipboardEntry = {
      id: row.id,
      text: row.text,
      pinned: row.pinned,
      usedAt: row.usedAt
    };
    out.push(copy);
  }
  return out;
}

/** 解析 ArkUI Area 的 vp 长度（number / '123vp' / '123'）；未知值 → 0。 */
function parseLengthVp(value: Length): number {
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
export struct ImeClipboardPanel {
  /** T01 语义色板（亮色为浅灰底 surface 0xFFD3D5DA；暗色 0xFF1D1D20）。 */
  @Prop palette: ImePalette = resolveImePalette(false);
  /** 英文 UI（false 为中文）。 */
  @Prop english: boolean = false;
  /** 剪贴板历史（宿主已过滤敏感项；只展示前 200 条）。 */
  @Prop @Watch('handleEntriesPropChange') entries: ImeClipboardEntry[] = [];
  /** 常用语条目（pinned 表示置顶）。 */
  @Prop @Watch('handlePhrasesPropChange') phrases: ImeClipboardEntry[] = [];
  /** 阻断态（隐私/密码字段、隐私清空等）：禁用全部交互并置灰行。 */
  @Prop @Watch('handleBlockedPropChange') blocked: boolean = false;
  /** 减少动效（T01 motion.reduced）：指示条动画时长归零。 */
  @Prop reduceMotion: boolean = false;

  /** 润色是否进行中（宿主状态；进行中禁止再次打开润色/菜单）。 */
  polishBusy: () => boolean = (): boolean => false;
  /** 上屏回调：文本插入编辑器（宿主仅在提交成功后更新最近历史）。 */
  onPaste: (text: string) => void = (_text: string): void => {};
  /** 收藏（保存为常用语）；返回 false 表示拒绝保存（不切换页）。 */
  onSavePhrase: (text: string) => boolean = (_text: string): boolean => true;
  /** 常用语置顶/取消置顶。 */
  onTogglePin: (entry: ImeClipboardEntry) => void = (_entry: ImeClipboardEntry): void => {};
  /** 删除剪贴板条目。 */
  onDeleteEntry: (entry: ImeClipboardEntry) => void = (_entry: ImeClipboardEntry): void => {};
  /** 删除常用语。 */
  onDeletePhrase: (entry: ImeClipboardEntry) => void = (_entry: ImeClipboardEntry): void => {};
  /** 编辑常用语（null 表示新增）。 */
  onEditPhrase: (entry: ImeClipboardEntry | null) => void =
    (_entry: ImeClipboardEntry | null): void => {};
  /** 润色请求：chooseStyle=true 表示打开风格包选择，false 用默认风格包。 */
  onPolish: (text: string, chooseStyle: boolean, stillValid: () => boolean) => void =
    (_text: string, _chooseStyle: boolean, _stillValid: () => boolean): void => {};
  /** 取消润色/预览（宿主清理润色状态）。 */
  onCancelPolish: () => void = (): void => {};
  /** 通用轻反馈（宿主播放点击反馈）。 */
  onFeedback: () => void = (): void => {};
  /** 清空当前列表（保留收藏/置顶）；phrases=true 表示常用语列表。 */
  onClear: (phrases: boolean) => void = (_phrases: boolean): void => {};
  /** 返回（回到主键盘）。 */
  onBack: () => void = (): void => {};
  /** 标签切换通知。 */
  onTabChanged: (phrases: boolean) => void = (_phrases: boolean): void => {};

  /* --------------------------- 渲染状态 --------------------------- */

  @State private clipRows: ImeClipboardEntry[] = [];
  @State private phraseRows: ImeClipboardEntry[] = [];
  @State private showingPhrases: boolean = false;
  @State private category: ImeClipboardCategory = ImeClipboardCategory.All;
  @State private overlayState: ImeClipboardOverlay = ImeClipboardOverlay.None;
  @State private previewContent: string = '';
  @State private polishTarget: string = '';
  /** 标签指示条进度：0 = 剪贴板，1 = 常用语。 */
  @State private tabProgress: number = 0;
  /** 胶囊实测内宽的一半（vp）；未测得前为 0（指示条按 50% 宽度占左）。 */
  @State private tabColumnVp: number = 0;
  /** 内部阻断态（与 `blocked` 同步，可经 `setBlocked` 独立设置）。 */
  @State private blockedNow: boolean = false;
  /** 渲染代际：数据/分类/标签变化即自增，行闭包与预览确认据此防过期。 */
  @State private generation: number = 0;

  /** 操作代际：行点击/润色菜单/清空等操作自增，异步润色回调据此防过期。 */
  private actionGeneration: number = 0;
  /** 编辑会话令牌（Android `editorToken`）：render 换 token 时重置到剪贴板页。 */
  private editorToken: number | null = null;
  /** 是否已挂载（对应 Android `isAttachedToWindow && isShown`）。 */
  private attached: boolean = false;
  private listScroller: Scroller = new Scroller();
  private previewConfirm: () => void = (): void => {};
  private previewHasConfirm: boolean = false;
  private previewRendered: number = 0;
  private polishRendered: number = 0;
  private polishAction: number = 0;
  private scrollTimer: number = -1;

  /* --------------------------- 生命周期 --------------------------- */

  aboutToAppear(): void {
    this.attached = true;
    this.blockedNow = this.blocked;
    this.clipRows = clampImeClipboardEntries(this.entries);
    this.phraseRows = clampImeClipboardEntries(this.phrases);
    this.tabProgress = this.showingPhrases ? 1 : 0;
  }

  aboutToDisappear(): void {
    this.attached = false;
    if (this.scrollTimer >= 0) {
      clearTimeout(this.scrollTimer);
      this.scrollTimer = -1;
    }
    this.cancelInteractions();
  }

  private handleEntriesPropChange(): void {
    const savedOffset: number = this.currentScrollOffset();
    this.clipRows = clampImeClipboardEntries(this.entries);
    this.cancelInteractions();
    this.restoreScroll(savedOffset);
  }

  private handlePhrasesPropChange(): void {
    const savedOffset: number = this.currentScrollOffset();
    this.phraseRows = clampImeClipboardEntries(this.phrases);
    this.cancelInteractions();
    if (this.showingPhrases) {
      this.restoreScroll(savedOffset);
    }
  }

  private handleBlockedPropChange(): void {
    this.setBlocked(this.blocked);
  }

  /* --------------------------- 对外命令 --------------------------- */

  /**
   * 对应安卓 `render(token, entries, reset, animateTabs)`：
   * 换编辑会话 token 时回到剪贴板页；reset=true 滚回顶部，否则保持原滚动位置；
   * animateTabs 控制标签指示条是否播放动效；随后取消全部瞬态交互并自增代际。
   */
  render(token: number, entries: ImeClipboardEntry[], reset: boolean = false,
    animateTabs: boolean = false): void {
    const sameSession: boolean = token === this.editorToken;
    if (!sameSession) {
      this.showingPhrases = false;
      this.category = ImeClipboardCategory.All;
    }
    const savedOffset: number = reset || !sameSession ? 0 : this.currentScrollOffset();
    this.clipRows = clampImeClipboardEntries(entries);
    this.syncTabs(animateTabs);
    this.cancelInteractions();
    this.editorToken = token;
    this.restoreScroll(savedOffset);
  }

  /** 打开常用语页（安卓 `showPhrases()`）。 */
  showPhrases(): void {
    this.switchTab(true, true);
  }

  /** 隐私清空：清空展示的剪贴板与常用语、阻断交互并记录新 token。 */
  clearPrivateContent(token: number): void {
    this.showingPhrases = false;
    this.category = ImeClipboardCategory.All;
    this.setBlocked(true);
    this.clipRows = [];
    this.phraseRows = [];
    this.render(token, [], true, false);
  }

  /** 设置阻断态（安卓 `setBlocked`）：进入阻断时取消润色、关闭覆盖层并作废旧操作。 */
  setBlocked(value: boolean): void {
    const wasBlocked: boolean = this.isBlocked();
    if (value && !wasBlocked) {
      this.onCancelPolish();
      this.actionGeneration = this.actionGeneration + 1;
      this.dismissOverlay();
      this.generation = this.generation + 1;
    }
    this.blockedNow = value;
  }

  /** 取消全部瞬态交互（安卓 `cancelInteractions`）：润色、覆盖层、滚动恢复、代际推进。 */
  cancelInteractions(): void {
    this.onCancelPolish();
    this.generation = this.generation + 1;
    this.actionGeneration = this.actionGeneration + 1;
    this.dismissOverlay();
    if (this.scrollTimer >= 0) {
      clearTimeout(this.scrollTimer);
      this.scrollTimer = -1;
    }
  }

  /** 打开全文预览覆盖层（安卓 `showPreview(text, confirm)`）。 */
  showPreview(text: string, confirm: () => void): void {
    this.dismissOverlay();
    this.previewRendered = this.generation;
    this.previewConfirm = confirm;
    this.previewHasConfirm = true;
    this.previewContent = text;
    this.polishTarget = '';
    this.overlayState = ImeClipboardOverlay.Preview;
  }

  /** 关闭预览/润色覆盖层并取消润色（安卓 `dismissPreview()`）。 */
  dismissPreview(): boolean {
    const dismissed: boolean = this.dismissOverlay();
    if (!dismissed && !this.polishBusy()) {
      return false;
    }
    this.onCancelPolish();
    this.actionGeneration = this.actionGeneration + 1;
    return true;
  }

  /** 打开润色菜单覆盖层（安卓 `showPolishMenu(text, rendered)`）。 */
  showPolishMenu(text: string, rendered: number): void {
    if (!this.rowCurrent(rendered) || this.polishBusy()) {
      return;
    }
    this.actionGeneration = this.actionGeneration + 1;
    this.polishAction = this.actionGeneration;
    this.polishRendered = rendered;
    this.polishTarget = text;
    this.previewHasConfirm = false;
    this.previewContent = '';
    this.overlayState = ImeClipboardOverlay.Polish;
  }

  /* --------------------------- 基础辅助 --------------------------- */

  private localized(zh: string, en: string): string {
    return this.english ? en : zh;
  }

  private semanticTokens(): ImeSemanticTokens {
    return new ImeSemanticTokens(this.palette);
  }

  private isBlocked(): boolean {
    return this.blockedNow;
  }

  /** Android `rowCurrent(rendered)`：代际一致 + 已挂载 + 未阻断 + 无覆盖层。 */
  private rowCurrent(rendered: number): boolean {
    return rendered === this.generation && this.attached && !this.isBlocked() &&
      this.overlayState === ImeClipboardOverlay.None;
  }

  private currentScrollOffset(): number {
    const current: OffsetResult | undefined = this.listScroller.currentOffset();
    const y: number = current !== undefined && Number.isFinite(current.yOffset) ? current.yOffset : 0;
    return y > 0 ? y : 0;
  }

  private scrollToTop(): void {
    const options: ScrollOptions = { xOffset: 0, yOffset: 0 };
    this.listScroller.scrollTo(options);
  }

  /** 数据刷新后下一帧恢复旧滚动位置（代际变化则放弃），reset 时 offset=0 直接跳过。 */
  private restoreScroll(offset: number): void {
    if (!(offset > 0) || !this.attached) {
      return;
    }
    const expected: number = this.generation;
    if (this.scrollTimer >= 0) {
      clearTimeout(this.scrollTimer);
    }
    this.scrollTimer = setTimeout((): void => {
      this.scrollTimer = -1;
      if (this.generation === expected && this.attached) {
        const options: ScrollOptions = { xOffset: 0, yOffset: offset };
        this.listScroller.scrollTo(options);
      }
    }, 0);
  }

  /** 胶囊实测宽度 → 指示条单列宽度（内宽二分取整；为 0 时忽略）。 */
  private measureTabPill(width: number): void {
    const inner: number = width - IME_CLIP_TAB_PADDING_VP * 2;
    const column: number = Math.floor(inner / 2);
    if (column > 0 && column !== this.tabColumnVp) {
      this.tabColumnVp = column;
    }
  }

  private indicatorWidth(): Length {
    return this.tabColumnVp > 0 ? this.tabColumnVp : '50%';
  }

  private syncTabs(animate: boolean): void {
    const target: number = this.showingPhrases ? 1 : 0;
    if (this.tabProgress === target) {
      return;
    }
    const motion: ImeMotion = ImeMotion.resolve(this.reduceMotion);
    const duration: number = animate && this.attached ? motion.durationMs : 0;
    if (duration <= 0) {
      this.tabProgress = target;
      return;
    }
    this.getUIContext().animateTo({ duration: duration, curve: Curve.EaseOut }, () => {
      this.tabProgress = target;
    });
  }

  /** 标签选中程度：常用语页 → progress，剪贴板页 → 1 - progress。 */
  private tabSelectionAmount(phrases: boolean): number {
    const progress: number = Math.max(0, Math.min(1, this.tabProgress));
    return phrases ? progress : 1 - progress;
  }

  private tabLabelColor(phrases: boolean): number {
    return blendImeArgb(this.palette.secondaryText, this.palette.accent,
      this.tabSelectionAmount(phrases));
  }

  private tabLabelOpacity(phrases: boolean): number {
    return IME_CLIP_TAB_ALPHA_MIN +
      (1 - IME_CLIP_TAB_ALPHA_MIN) * this.tabSelectionAmount(phrases);
  }

  private categoryLabel(category: ImeClipboardCategory): string {
    switch (category) {
      case ImeClipboardCategory.Recent:
        return this.localized('最近', 'Recent');
      case ImeClipboardCategory.Text:
        return this.localized('文本', 'Text');
      case ImeClipboardCategory.Number:
        return this.localized('数字', 'Numbers');
      case ImeClipboardCategory.Link:
        return this.localized('链接', 'Links');
      default:
        return this.localized('全部', 'All');
    }
  }

  private categoryKey(category: ImeClipboardCategory): string {
    switch (category) {
      case ImeClipboardCategory.Recent:
        return 'recent';
      case ImeClipboardCategory.Text:
        return 'text';
      case ImeClipboardCategory.Number:
        return 'number';
      case ImeClipboardCategory.Link:
        return 'link';
      default:
        return 'all';
    }
  }

  private visibleRows(): ImeClipboardEntry[] {
    if (this.showingPhrases) {
      return this.phraseRows;
    }
    const all: ImeClipboardEntry[] = this.clipRows;
    if (this.category === ImeClipboardCategory.All) {
      return all;
    }
    if (this.category === ImeClipboardCategory.Recent) {
      const recent: ImeClipboardEntry[] = all.slice();
      recent.sort((a: ImeClipboardEntry, b: ImeClipboardEntry): number => b.usedAt - a.usedAt);
      return recent.slice(0, IME_CLIP_RECENT_COUNT);
    }
    const filter: ImeClipboardCategory = this.category;
    return all.filter((row: ImeClipboardEntry): boolean =>
      classifyImeClipboardText(row.text) === filter);
  }

  private isEmpty(): boolean {
    return this.visibleRows().length === 0;
  }

  private emptyLabel(): string {
    return this.showingPhrases
      ? this.localized('暂无常用语，点 ＋ 新增', 'Tap + to add a phrase')
      : this.localized('暂无剪贴板记录', 'No clipboard history');
  }

  private rowPreview(entry: ImeClipboardEntry): string {
    return previewClipboardEntry(entry.text, entry.pinned);
  }

  private rowKey(entry: ImeClipboardEntry, index: number): string {
    return (this.showingPhrases ? 'p' : 'c') + ':' + this.categoryKey(this.category) + ':' +
      this.generation.toString() + ':' + (this.isBlocked() ? 'b' : 'u') + ':' +
      index.toString() + ':' + entry.id + ':' + entry.text.length.toString();
  }

  private rowItemId(entry: ImeClipboardEntry, index: number): string {
    if (this.showingPhrases) {
      return 'ime-phrase-item-' + index.toString();
    }
    return 'ime-clip-item-' + index.toString();
  }

  private actionsFill(): number {
    return blendImeArgb(this.palette.key, this.palette.text, IME_CLIP_ACTION_FILL_RATIO);
  }

  private canClear(): boolean {
    if (this.isBlocked()) {
      return false;
    }
    const source: ImeClipboardEntry[] = this.showingPhrases ? this.phraseRows : this.clipRows;
    return source.some((row: ImeClipboardEntry): boolean => !row.pinned);
  }

  private actionIcon(kind: string): Resource {
    if (kind === 'delete') {
      return $r('app.media.ime_trash');
    }
    if (kind === 'polish') {
      return $r('app.media.ime_polish');
    }
    return $r('app.media.ime_phrase');
  }

  private actionColor(kind: string): number {
    return kind === 'delete' ? this.palette.error : this.palette.text;
  }

  private actionLabel(kind: string): string {
    if (kind === 'delete') {
      return this.localized('删除', 'Delete');
    }
    if (kind === 'polish') {
      return this.localized('润色', 'Polish');
    }
    return this.localized('保存为常用语', 'Save phrase');
  }

  private actionId(kind: string, index: number): string {
    if (this.showingPhrases) {
      return 'ime-phrase-' + kind + '-' + index.toString();
    }
    return 'ime-clip-' + kind + '-' + index.toString();
  }

  private phraseActionLabel(kind: string, entry: ImeClipboardEntry): string {
    if (kind === 'pin') {
      return entry.pinned
        ? this.localized('取消置顶', 'Unpin')
        : this.localized('置顶', 'Pin');
    }
    if (kind === 'edit') {
      return this.localized('编辑', 'Edit');
    }
    return this.localized('删除', 'Delete');
  }

  /* --------------------------- 交互动作 --------------------------- */

  private switchTab(phrases: boolean, animate: boolean): void {
    if (this.isBlocked() || this.showingPhrases === phrases) {
      return;
    }
    this.onFeedback();
    this.showingPhrases = phrases;
    this.category = ImeClipboardCategory.All;
    this.syncTabs(animate);
    this.generation = this.generation + 1;
    this.onCancelPolish();
    this.actionGeneration = this.actionGeneration + 1;
    this.dismissOverlay();
    this.scrollToTop();
    this.onTabChanged(phrases);
  }

  private addPhrase(): void {
    if (this.isBlocked()) {
      return;
    }
    this.onFeedback();
    this.onEditPhrase(null);
  }

  private selectCategory(category: ImeClipboardCategory): void {
    if (this.isBlocked() || this.category === category) {
      return;
    }
    this.onFeedback();
    this.category = category;
    this.generation = this.generation + 1;
    this.onCancelPolish();
    this.actionGeneration = this.actionGeneration + 1;
    this.dismissOverlay();
    this.scrollToTop();
  }

  /** 列表项点击上屏：只派发完整 `entry.text`，不修改最近顺序（宿主播成功后更新）。 */
  private pressRow(entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered)) {
      return;
    }
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    this.onPaste(entry.text);
  }

  private runClipAction(kind: string, entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered)) {
      return;
    }
    if (kind === 'delete') {
      this.deleteClip(entry, rendered);
      return;
    }
    if (kind === 'polish') {
      this.openPolishMenuFromAction(entry, rendered);
      return;
    }
    if (kind === 'save') {
      this.savePhrase(entry, rendered);
    }
  }

  private deleteClip(entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered)) {
      return;
    }
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    this.clipRows = this.clipRows.filter((row: ImeClipboardEntry): boolean =>
      row.text !== entry.text);
    this.generation = this.generation + 1;
    this.restoreScroll(this.currentScrollOffset());
    this.onDeleteEntry(entry);
  }

  private openPolishMenuByLongPress(entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered) || this.polishBusy()) {
      return;
    }
    this.showPolishMenu(entry.text, rendered);
  }

  private openPolishMenuFromAction(entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered) || this.polishBusy()) {
      return;
    }
    this.onFeedback();
    this.showPolishMenu(entry.text, rendered);
  }

  /** 保存为常用语：成功后本地插入并切到常用语页（安卓 `phrases.save` + `switch(true)`）。 */
  private savePhrase(entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered)) {
      return;
    }
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    const saved: boolean = this.onSavePhrase(entry.text);
    if (!saved) {
      return;
    }
    const exists: boolean = this.phraseRows.some((row: ImeClipboardEntry): boolean =>
      row.text === entry.text);
    if (!exists) {
      const fallbackId: string = entry.text.length.toString() + '-' + Date.now().toString();
      const created: ImeClipboardEntry = {
        id: 'phrase-' + (entry.id.length > 0 ? entry.id : fallbackId),
        text: entry.text,
        pinned: false,
        usedAt: Date.now()
      };
      const next: ImeClipboardEntry[] = this.phraseRows.slice();
      next.unshift(created);
      this.phraseRows = next;
    }
    this.showingPhrases = true;
    this.category = ImeClipboardCategory.All;
    this.syncTabs(true);
    this.generation = this.generation + 1;
    this.onCancelPolish();
    this.actionGeneration = this.actionGeneration + 1;
    this.dismissOverlay();
    this.scrollToTop();
    this.onTabChanged(true);
  }

  private runPhraseAction(kind: string, entry: ImeClipboardEntry, rendered: number): void {
    if (!this.rowCurrent(rendered)) {
      return;
    }
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    if (kind === 'pin') {
      const toggled: boolean = !entry.pinned;
      this.phraseRows = this.phraseRows.map((row: ImeClipboardEntry): ImeClipboardEntry => {
        if (row.text !== entry.text) {
          return row;
        }
        const changed: ImeClipboardEntry = {
          id: row.id,
          text: row.text,
          pinned: toggled,
          usedAt: row.usedAt
        };
        return changed;
      });
      this.generation = this.generation + 1;
      this.restoreScroll(this.currentScrollOffset());
      this.onTogglePin(entry);
      return;
    }
    if (kind === 'edit') {
      this.onEditPhrase(entry);
      return;
    }
    if (kind === 'delete') {
      this.phraseRows = this.phraseRows.filter((row: ImeClipboardEntry): boolean =>
        row.text !== entry.text);
      this.generation = this.generation + 1;
      this.restoreScroll(this.currentScrollOffset());
      this.onDeletePhrase(entry);
    }
  }

  /** 清空当前列表但保留收藏/置顶条目（交互契约：清空保留收藏）。 */
  private clearCurrent(): void {
    if (this.isBlocked() || !this.canClear()) {
      return;
    }
    const phrases: boolean = this.showingPhrases;
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    if (phrases) {
      this.phraseRows = this.phraseRows.filter((row: ImeClipboardEntry): boolean => row.pinned);
    } else {
      this.clipRows = this.clipRows.filter((row: ImeClipboardEntry): boolean => row.pinned);
    }
    this.generation = this.generation + 1;
    this.onCancelPolish();
    this.dismissOverlay();
    this.scrollToTop();
    this.onClear(phrases);
  }

  private goBack(): void {
    if (this.isBlocked()) {
      return;
    }
    this.onFeedback();
    this.onBack();
  }

  private choosePolish(useStylePicker: boolean): void {
    if (this.overlayState !== ImeClipboardOverlay.Polish || this.isBlocked()) {
      return;
    }
    if (this.polishAction !== this.actionGeneration) {
      return;
    }
    const text: string = this.polishTarget;
    const rendered: number = this.polishRendered;
    const action: number = this.polishAction;
    this.onFeedback();
    this.dismissOverlay();
    this.onPolish(text, useStylePicker, (): boolean => this.polishStillValid(rendered, action));
  }

  private polishStillValid(rendered: number, action: number): boolean {
    return rendered === this.generation && action === this.actionGeneration &&
      this.attached && !this.isBlocked() && this.overlayState === ImeClipboardOverlay.None;
  }

  private confirmPreview(): void {
    if (this.overlayState !== ImeClipboardOverlay.Preview || !this.attached || this.isBlocked()) {
      return;
    }
    if (this.previewRendered !== this.generation) {
      return;
    }
    if (!this.previewHasConfirm) {
      return;
    }
    const run: () => void = this.previewConfirm;
    this.onFeedback();
    this.actionGeneration = this.actionGeneration + 1;
    this.dismissOverlay();
    run();
  }

  private dismissOverlay(): boolean {
    if (this.overlayState === ImeClipboardOverlay.None) {
      return false;
    }
    this.overlayState = ImeClipboardOverlay.None;
    this.previewHasConfirm = false;
    this.previewContent = '';
    this.polishTarget = '';
    return true;
  }

  /* --------------------------- 构建块 --------------------------- */

  @Builder
  tabButton(phrases: boolean, label: string, id: string) {
    Button({ type: ButtonType.Normal }) {
      Text(label)
        .fontSize(IME_CLIP_TAB_FONT_VP)
        .fontWeight(this.showingPhrases === phrases ? FontWeight.Bold : FontWeight.Normal)
        .fontColor(this.tabLabelColor(phrases))
        .opacity(this.tabLabelOpacity(phrases))
        .maxLines(1)
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .layoutWeight(1)
    .height('100%')
    .padding(0)
    .backgroundColor(0x00000000)
    .borderRadius(IME_CLIP_TAB_INDICATOR_RADIUS_VP)
    .stateEffect(false)
    .focusable(true)
    .id(id)
    .accessibilityText(label)
    .accessibilitySelected(this.showingPhrases === phrases)
    .onClick(() => {
      this.switchTab(phrases, true);
    })
  }

  @Builder
  topStrip() {
    Row() {
      // 居中胶囊选择框：剪贴板 | 常用语（选中项下方滑动指示条）。
      Stack({ alignContent: Alignment.Start }) {
        Row()
          .width(this.indicatorWidth())
          .height('100%')
          .borderRadius(IME_CLIP_TAB_INDICATOR_RADIUS_VP)
          .backgroundColor(tintImeAlpha(this.palette.accent, IME_CLIP_TAB_INDICATOR_ALPHA))
          .translate({ x: this.tabProgress * this.tabColumnVp, y: 0 })
        Row() {
          this.tabButton(false, this.localized('剪贴板', 'Clipboard'), 'ime-tab-clips')
          this.tabButton(true, this.localized('常用语', 'Phrases'), 'ime-tab-phrases')
        }
        .width('100%')
        .height('100%')
        .alignItems(VerticalAlign.Center)
      }
      .layoutWeight(1)
      .height(IME_CLIP_TAB_PILL_HEIGHT_VP)
      .padding(IME_CLIP_TAB_PADDING_VP)
      .backgroundColor(this.palette.key)
      .borderRadius(IME_CLIP_TAB_PILL_RADIUS_VP)
      .clip(true)
      .id('ime-clip-tab-pill')
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        this.measureTabPill(parseLengthVp(newValue.width));
      })

      // 常用语页的新增按钮（与胶囊右侧 60vp 留白区域对齐）。
      Row() {
        if (this.showingPhrases) {
          Button({ type: ButtonType.Normal }) {
            Text('＋')
              .fontSize(16)
              .fontColor(this.palette.text)
              .maxLines(1)
              .textAlign(TextAlign.Center)
          }
          .width(IME_CLIP_ADD_BUTTON_WIDTH_VP)
          .height(IME_CLIP_ADD_BUTTON_HEIGHT_VP)
          .padding(0)
          .backgroundColor(this.palette.key)
          .borderRadius(IME_CLIP_ADD_BUTTON_RADIUS_VP)
          .opacity(this.isBlocked() ? IME_CLIP_BLOCKED_ALPHA : 1)
          .focusable(true)
          .id('ime-phrase-add')
          .accessibilityText(this.localized('新增常用语', 'Add phrase'))
          .onClick(() => {
            this.addPhrase();
          })
        }
      }
      .width(IME_CLIP_TAB_SIDE_MARGIN_VP)
      .height('100%')
      .justifyContent(FlexAlign.End)
      .padding({ right: IME_CLIP_ADD_BUTTON_MARGIN_RIGHT_VP })
    }
    .width('100%')
    .height(IME_CLIP_STRIP_HEIGHT_VP)
    .padding({ left: IME_CLIP_TAB_SIDE_MARGIN_VP })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  categoryBar() {
    Scroll() {
      Row() {
        ForEach(IME_CLIP_CATEGORIES, (category: ImeClipboardCategory) => {
          Button({ type: ButtonType.Normal }) {
            Text(this.categoryLabel(category))
              .fontSize(IME_CLIP_CATEGORY_FONT_VP)
              .fontWeight(this.category === category ? FontWeight.Bold : FontWeight.Normal)
              .fontColor(this.category === category ? this.palette.accent : this.palette.secondaryText)
              .maxLines(1)
              .textAlign(TextAlign.Center)
          }
          .height(IME_CLIP_CATEGORY_CHIP_HEIGHT_VP)
          .padding({ left: 10, right: 10 })
          .margin({ left: 4, right: 4 })
          .backgroundColor(this.category === category ? this.palette.key : 0x00000000)
          .borderRadius(IME_CLIP_CATEGORY_CHIP_RADIUS_VP)
          .stateEffect(false)
          .focusable(true)
          .id('ime-clip-category-' + this.categoryKey(category))
          .accessibilityText(this.categoryLabel(category))
          .accessibilitySelected(this.category === category)
          .onClick(() => {
            this.selectCategory(category);
          })
        }, (category: ImeClipboardCategory) =>
          this.categoryKey(category) + ':' + (this.category === category ? 'on' : 'off'))
      }
      .padding({ left: 8, right: 8 })
      .height(IME_CLIP_CATEGORY_HEIGHT_VP)
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .height(IME_CLIP_CATEGORY_HEIGHT_VP)
    .scrollable(ScrollDirection.Horizontal)
    .scrollBar(BarState.Off)
    .edgeEffect(EdgeEffect.None)
    .opacity(this.isBlocked() ? IME_CLIP_BLOCKED_ALPHA : 1)
  }

  @Builder
  emptyState(label: string) {
    Row() {
      Text(label)
        .fontSize(IME_CLIP_EMPTY_FONT_VP)
        .fontColor(this.palette.secondaryText)
        .textAlign(TextAlign.Center)
    }
    .width('100%')
    .height(IME_CLIP_EMPTY_HEIGHT_VP)
    .justifyContent(FlexAlign.Center)
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  clipActionButton(kind: string, entry: ImeClipboardEntry, index: number, rendered: number) {
    Button({ type: ButtonType.Normal }) {
      Image(this.actionIcon(kind))
        .width(IME_CLIP_ACTION_ICON_SIZE_VP)
        .height(IME_CLIP_ACTION_ICON_SIZE_VP)
        .objectFit(ImageFit.Contain)
        .fillColor(this.actionColor(kind))
    }
    .width(IME_CLIP_ACTION_BUTTON_WIDTH_VP)
    .height(IME_CLIP_ACTION_BUTTON_HEIGHT_VP)
    .padding(0)
    .backgroundColor(0x00000000)
    .borderRadius(IME_CLIP_ACTIONS_RADIUS_VP)
    .stateEffect(false)
    .focusable(true)
    .id(this.actionId(kind, index))
    .accessibilityText(this.actionLabel(kind))
    .onClick(() => {
      this.runClipAction(kind, entry, rendered);
    })
  }

  @Builder
  phraseActionButton(kind: string, entry: ImeClipboardEntry, index: number, rendered: number) {
    Button({ type: ButtonType.Normal }) {
      Text(this.phraseActionLabel(kind, entry))
        .fontSize(IME_CLIP_PHRASE_ACTION_FONT_VP)
        .fontColor(kind === 'delete' ? this.palette.error : this.palette.text)
        .maxLines(1)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
    }
    .height(IME_CLIP_PHRASE_ACTION_HEIGHT_VP)
    .padding({ left: 6, right: 6 })
    .margin({ left: 3, right: 3 })
    .backgroundColor(this.palette.key)
    .borderRadius(IME_CLIP_PHRASE_ACTION_RADIUS_VP)
    .stateEffect(false)
    .focusable(true)
    .id(this.actionId(kind, index))
    .accessibilityText(this.phraseActionLabel(kind, entry))
    .onClick(() => {
      this.runPhraseAction(kind, entry, rendered);
    })
  }

  @Builder
  clipboardRow(entry: ImeClipboardEntry, index: number, rendered: number, phrases: boolean) {
    Row() {
      // 条目卡：点击上屏；长按（仅剪贴板条目）打开润色菜单。
      Button({ type: ButtonType.Normal }) {
        Text(this.rowPreview(entry))
          .fontSize(IME_CLIP_ROW_FONT_VP)
          .fontColor(this.palette.text)
          .textAlign(TextAlign.Start)
          .maxLines(2)
          .textOverflow({ overflow: TextOverflow.Ellipsis })
          .width('100%')
      }
      .layoutWeight(1)
      .constraintSize({ minHeight: IME_CLIP_CARD_MIN_HEIGHT_VP })
      .padding({ left: 12, right: 12, top: 6, bottom: 6 })
      .backgroundColor(this.palette.key)
      .borderRadius(IME_CLIP_CARD_RADIUS_VP)
      .stateEffect(true)
      .focusable(true)
      .id(this.rowItemId(entry, index))
      .accessibilityText(entry.text)
      .onClick(() => {
        this.pressRow(entry, rendered);
      })
      .gesture(
        LongPressGesture({ repeat: false, fingers: 1, duration: 500 })
          .onAction((_event: GestureEvent) => {
            if (!phrases) {
              this.openPolishMenuByLongPress(entry, rendered);
            }
          })
      )

      if (phrases) {
        this.phraseActionButton('pin', entry, index, rendered)
        this.phraseActionButton('edit', entry, index, rendered)
        this.phraseActionButton('delete', entry, index, rendered)
      } else {
        Row() {
          this.clipActionButton('delete', entry, index, rendered)
          this.clipActionButton('polish', entry, index, rendered)
          this.clipActionButton('save', entry, index, rendered)
        }
        .height(IME_CLIP_ACTION_BUTTON_HEIGHT_VP)
        .padding({ left: 2, right: 2 })
        .backgroundColor(this.actionsFill())
        .borderRadius(IME_CLIP_ACTIONS_RADIUS_VP)
        .margin({ left: 6 })
        .alignItems(VerticalAlign.Center)
      }
    }
    .width('100%')
    .padding({
      left: IME_CLIP_ROW_SIDE_MARGIN_VP,
      right: IME_CLIP_ROW_SIDE_MARGIN_VP,
      top: IME_CLIP_ROW_VERTICAL_GAP_VP,
      bottom: IME_CLIP_ROW_VERTICAL_GAP_VP
    })
    .alignItems(VerticalAlign.Center)
    .opacity(this.isBlocked() ? IME_CLIP_BLOCKED_ALPHA : 1)
  }

  @Builder
  bottomBar() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Text(this.localized('清空', 'Clear'))
          .fontSize(14)
          .fontColor(this.palette.error)
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .layoutWeight(1)
      .height(IME_CLIP_BOTTOM_BUTTON_HEIGHT_VP)
      .padding(0)
      .margin({ right: 8 })
      .backgroundColor(this.palette.key)
      .borderRadius(IME_CLIP_BOTTOM_BUTTON_RADIUS_VP)
      .opacity(this.canClear() ? 1 : IME_CLIP_BLOCKED_ALPHA)
      .enabled(this.canClear())
      .focusable(true)
      .id('ime-clip-clear')
      .accessibilityText(this.localized('清空', 'Clear'))
      .onClick(() => {
        this.clearCurrent();
      })

      Button({ type: ButtonType.Normal }) {
        Text(this.localized('返回', 'Back'))
          .fontSize(14)
          .fontColor(this.palette.text)
          .maxLines(1)
          .textAlign(TextAlign.Center)
      }
      .layoutWeight(1)
      .height(IME_CLIP_BOTTOM_BUTTON_HEIGHT_VP)
      .padding(0)
      .backgroundColor(this.palette.key)
      .borderRadius(IME_CLIP_BOTTOM_BUTTON_RADIUS_VP)
      .opacity(this.isBlocked() ? IME_CLIP_BLOCKED_ALPHA : 1)
      .focusable(true)
      .id('ime-clip-back')
      .accessibilityText(this.localized('返回', 'Back'))
      .onClick(() => {
        this.goBack();
      })
    }
    .width('100%')
    .height(IME_CLIP_BOTTOM_BAR_HEIGHT_VP)
    .padding({ left: 12, right: 12, top: 6, bottom: 6 })
    .alignItems(VerticalAlign.Center)
  }

  @Builder
  polishChoice(label: string, id: string, useStylePicker: boolean) {
    Button({ type: ButtonType.Normal }) {
      Text(label)
        .fontSize(15)
        .fontColor(this.palette.text)
        .maxLines(2)
        .textOverflow({ overflow: TextOverflow.Ellipsis })
        .textAlign(TextAlign.Center)
        .width('100%')
    }
    .width('100%')
    .height(IME_CLIP_CARD_MIN_HEIGHT_VP)
    .padding({ left: 8, right: 8 })
    .margin({ top: 4 })
    .backgroundColor(this.palette.key)
    .borderRadius(IME_CLIP_OVERLAY_BUTTON_RADIUS_VP)
    .focusable(true)
    .id(id)
    .accessibilityText(label)
    .onClick(() => {
      this.choosePolish(useStylePicker);
    })
  }

  @Builder
  previewOverlay() {
    Column() {
      Scroll() {
        Text(this.previewContent)
          .fontSize(IME_CLIP_ROW_FONT_VP)
          .fontColor(this.palette.text)
          .padding({ left: 12, right: 12, top: 8, bottom: 8 })
          .width('100%')
          .id('ime-clipboard-preview-text')
      }
      .layoutWeight(1)
      .width('100%')
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.None)

      Row() {
        Button({ type: ButtonType.Normal }) {
          Text(this.localized('取消', 'Cancel'))
            .fontSize(15)
            .fontColor(this.palette.text)
            .maxLines(1)
            .textAlign(TextAlign.Center)
        }
        .layoutWeight(1)
        .height(IME_CLIP_OVERLAY_BUTTON_HEIGHT_VP)
        .padding(0)
        .backgroundColor(this.palette.key)
        .borderRadius(IME_CLIP_OVERLAY_BUTTON_RADIUS_VP)
        .focusable(true)
        .id('ime-clipboard-preview-cancel')
        .accessibilityText(this.localized('取消', 'Cancel'))
        .onClick(() => {
          this.onFeedback();
          this.dismissPreview();
        })

        Button({ type: ButtonType.Normal }) {
          Text(this.localized('上屏', 'Insert'))
            .fontSize(15)
            .fontWeight(FontWeight.Bold)
            .fontColor(this.semanticTokens().selectedLabel)
            .maxLines(1)
            .textAlign(TextAlign.Center)
        }
        .layoutWeight(1)
        .height(IME_CLIP_OVERLAY_BUTTON_HEIGHT_VP)
        .padding(0)
        .margin({ left: 8 })
        .backgroundColor(this.semanticTokens().selectedFill)
        .borderRadius(IME_CLIP_OVERLAY_BUTTON_RADIUS_VP)
        .focusable(true)
        .id('ime-clipboard-preview-confirm')
        .accessibilityText(this.localized('上屏', 'Insert'))
        .onClick(() => {
          this.confirmPreview();
        })
      }
      .width('100%')
      .padding({ left: 12, right: 12, top: 8, bottom: 10 })
      .alignItems(VerticalAlign.Center)
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .id('ime-clipboard-preview')
  }

  @Builder
  polishOverlay() {
    Column() {
      Scroll() {
        Column() {
          Text(this.localized('润色会将此条文字发送至已配置的 AI 服务',
            'Polish sends this entry to your configured AI provider'))
            .fontSize(12)
            .fontColor(this.palette.secondaryText)
            .textAlign(TextAlign.Center)
            .width('100%')
            .padding({ left: 6, right: 6, bottom: 4 })
          this.polishChoice(this.localized('使用默认风格包润色',
            'Polish with default style'), 'ime-clipboard-polish-default', false)
          this.polishChoice(this.localized('选择风格包润色',
            'Choose a style to polish'), 'ime-clipboard-polish-choose', true)
          Button({ type: ButtonType.Normal }) {
            Text(this.localized('取消', 'Cancel'))
              .fontSize(15)
              .fontColor(this.palette.text)
              .maxLines(1)
              .textAlign(TextAlign.Center)
              .width('100%')
          }
          .width('100%')
          .height(IME_CLIP_POLISH_CANCEL_HEIGHT_VP)
          .padding({ left: 8, right: 8 })
          .margin({ top: 4 })
          .backgroundColor(this.palette.key)
          .borderRadius(IME_CLIP_OVERLAY_BUTTON_RADIUS_VP)
          .focusable(true)
          .id('ime-clipboard-polish-cancel')
          .accessibilityText(this.localized('取消', 'Cancel'))
          .onClick(() => {
            this.onFeedback();
            this.dismissPreview();
          })
        }
        .width('100%')
        .padding({ left: 6, right: 6, bottom: 4 })
      }
      .layoutWeight(1)
      .width('100%')
      .scrollBar(BarState.Off)
      .edgeEffect(EdgeEffect.None)
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .id('ime-clipboard-polish-menu')
  }

  build() {
    Stack() {
      Column() {
        this.topStrip()

        if (!this.showingPhrases) {
          this.categoryBar()
        }

        Scroll(this.listScroller) {
          Column() {
            if (this.isEmpty()) {
              this.emptyState(this.emptyLabel())
            } else {
              ForEach(this.visibleRows(), (entry: ImeClipboardEntry, index: number) => {
                this.clipboardRow(entry, index, this.generation, this.showingPhrases)
              }, (entry: ImeClipboardEntry, index: number) => this.rowKey(entry, index))
            }
          }
          .width('100%')
          .padding({ top: 4, bottom: 6 })
        }
        .layoutWeight(1)
        .width('100%')
        .scrollBar(BarState.Off)
        .edgeEffect(EdgeEffect.None)
        .id('ime-clipboard-list')

        Divider()
          .strokeWidth(1)
          .color(this.palette.separator)

        this.bottomBar()
      }
      .width('100%')
      .height('100%')
      .backgroundColor(this.palette.surface)

      if (this.overlayState === ImeClipboardOverlay.Preview) {
        this.previewOverlay()
      } else if (this.overlayState === ImeClipboardOverlay.Polish) {
        this.polishOverlay()
      }
    }
    .width('100%')
    .height('100%')
    .backgroundColor(this.palette.surface)
    .id('ime-clipboard-panel')
  }
}

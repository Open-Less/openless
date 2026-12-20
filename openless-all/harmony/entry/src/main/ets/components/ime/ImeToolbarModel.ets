/**
 * ImeToolbarModel —— T07 工具栏配置与目标模型
 *
 * 纯模型文件：不包含任何 ArkUI 组件、引擎对象或视图逻辑；仅使用
 * @kit.ArkData 的 preferences 读写持久化配置（存储名对齐安卓
 * `openless_ime_ui`），可独立单测。
 *
 * 对齐安卓真源：
 * - ImeToolbarConfig.kt：MAX_VISIBLE=4、tools/labels 两张映射、order()/visible() 默认值
 * - ImeTranslationTargets.kt：翻译目标语言模型（native-translation-page / targets）
 * - ImeStylePicker.kt：润色风格数据部分（list_style_packs 的 enabled/active 过滤）
 * - ImeToolPager.kt：常用功能 / 输入方式 / 键盘模式三段元数据
 *   （ImeKeyboardChoices 六种输入方式 + 普通/单手/悬浮/拇指四种形态）
 *
 * 交互契约：
 * - 最多 4 个可见工具槽；order 读取时过滤未知槽并按 labels 补全去重；
 *   visible 再按隐藏集合过滤后截取前 4 个。
 * - 按 labels 过滤会自然退休旧版本残留槽（如 phrases），
 *   语音拥有专属入口与手势，不在工具栏映射中。
 * - 定制工具栏的显隐/排序持久化到 ime_toolbar_order / ime_toolbar_hidden，
 *   配置编辑不触发任何采集行为。
 * - 标签提供中英双份（zh/en），由调用方按界面语言选择。
 */

import { preferences } from '@kit.ArkData';
import { common } from '@kit.AbilityKit';

/** 与安卓一致的偏好存储名与键名（升级不丢配置）。 */
export const IME_UI_PREFERENCES_NAME: string = 'openless_ime_ui';
export const IME_TOOLBAR_ORDER_KEY: string = 'ime_toolbar_order';
export const IME_TOOLBAR_HIDDEN_KEY: string = 'ime_toolbar_hidden';

/** 工具栏最多可见槽数（对齐 ImeToolbarConfig.MAX_VISIBLE）。 */
export const IME_TOOLBAR_MAX_VISIBLE: number = 4;

/** 默认顺序：camera 追加在既有槽之后，不挤占默认 4 槽。 */
export const IME_TOOLBAR_DEFAULT_ORDER: string =
  'polish,translation,computer,settings,kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,camera,system';

/** 默认隐藏集合（含已退休的 phrases，以及不在 tools 中的 symbols）。 */
export const IME_TOOLBAR_DEFAULT_HIDDEN: string =
  'kaomoji,numbers,language,clipboard,modes,floating,onehand,handwriting,system,phrases,symbols';

/** 中英双份文案。 */
export interface ImeLocalizedText {
  zh: string;
  en: string;
}

/** 带 id 的工具/标签项（保持声明顺序，等价安卓 LinkedHashMap）。 */
export interface ImeToolbarEntry {
  id: string;
  label: ImeLocalizedText;
}

/** 工具栏视图快照（纯数据）。 */
export interface ImeToolbarSnapshot {
  /** 补全并去重后的全部标签顺序。 */
  order: string[];
  /** 解析后的隐藏集合（保留原始顺序，去重）。 */
  hidden: string[];
  /** 实际展示的前 <=4 个槽。 */
  visible: string[];
}

/** 定制工具栏确认后待落盘的取值。 */
export interface ImeToolbarPersistValues {
  order: string;
  hidden: string;
  visible: string[];
}

/** 输入方式选项元数据（对齐 ImeKeyboardChoices.all）。 */
export interface ImeInputModeChoice {
  id: string;
  label: ImeLocalizedText;
}

/** 键盘形态选项元数据（对齐 ImeToolPager.buildKeyboardModes）。 */
export interface ImeKeyboardModeChoice {
  id: string;
  label: ImeLocalizedText;
  /** ImeKeyboardForm 成员名：Normal / Left / Right / Floating / Split。 */
  form: string;
}

/** 三段元数据：常用功能 / 输入方式 / 键盘模式。 */
export interface ImeToolbarSectionMeta {
  id: string;
  title: ImeLocalizedText;
  itemIds: string[];
}

export const IME_TOOLBAR_SECTION_COMMON: string = 'common';
export const IME_TOOLBAR_SECTION_INPUT: string = 'input';
export const IME_TOOLBAR_SECTION_KEYBOARD: string = 'keyboard';

/**
 * 工具面板（常用功能）条目，顺序与安卓 ImeToolbarConfig.tools 一致。
 * 语音不在其中：它有独立入口与手势。
 */
export const IME_TOOLBAR_TOOLS: ImeToolbarEntry[] = [
  { id: 'camera', label: { zh: '拍照输入', en: 'Photo input' } },
  { id: 'kaomoji', label: { zh: '表情', en: 'Emoji' } },
  { id: 'resize', label: { zh: '键盘大小与位置', en: 'Keyboard size & position' } },
  { id: 'modes', label: { zh: '键盘选择', en: 'Keyboard choice' } },
  { id: 'customize', label: { zh: '定制工具栏', en: 'Customize toolbar' } },
  { id: 'clipboard', label: { zh: '剪切板', en: 'Clipboard' } },
  { id: 'translation', label: { zh: '翻译', en: 'Translate' } },
  { id: 'polish', label: { zh: '润色', en: 'Polish' } },
  { id: 'computer', label: { zh: '输入到电脑', en: 'Type to computer' } },
  { id: 'floating', label: { zh: '悬浮键盘', en: 'Floating keyboard' } },
  { id: 'onehand', label: { zh: '单手模式', en: 'One-hand mode' } },
  { id: 'system', label: { zh: '切换输入法', en: 'Switch input method' } }
];

/**
 * 工具栏槽位标签表，顺序与安卓 ImeToolbarConfig.labels 一致。
 * order() 以本表键集合过滤旧配置并补全缺失槽；编辑工具栏也从本表取标题。
 */
export const IME_TOOLBAR_LABELS: ImeToolbarEntry[] = [
  { id: 'camera', label: { zh: '拍照输入', en: 'Photo input' } },
  { id: 'symbols', label: { zh: '常用符号', en: 'Symbols' } },
  { id: 'polish', label: { zh: '润色', en: 'Polish' } },
  { id: 'translation', label: { zh: '翻译', en: 'Translate' } },
  { id: 'computer', label: { zh: '输入到电脑', en: 'Type to computer' } },
  { id: 'settings', label: { zh: '键盘设置', en: 'Keyboard settings' } },
  { id: 'kaomoji', label: { zh: '表情', en: 'Emoji' } },
  { id: 'numbers', label: { zh: '数字键盘', en: 'Number pad' } },
  { id: 'language', label: { zh: '中 / 英', en: 'Chinese / English' } },
  { id: 'clipboard', label: { zh: '剪切板', en: 'Clipboard' } },
  { id: 'modes', label: { zh: '键盘选择', en: 'Keyboard choice' } },
  { id: 'floating', label: { zh: '悬浮键盘', en: 'Floating keyboard' } },
  { id: 'onehand', label: { zh: '单手模式', en: 'One-hand mode' } },
  { id: 'handwriting', label: { zh: '手写找字', en: 'Handwriting' } },
  { id: 'system', label: { zh: '切换输入法', en: 'Switch input method' } }
];

/** 输入方式页：六种输入方式（对齐 ImeKeyboardChoices.all）。 */
export const IME_INPUT_MODE_CHOICES: ImeInputModeChoice[] = [
  { id: 'pinyin9', label: { zh: '拼音九键', en: 'Pinyin 9-key' } },
  { id: 'pinyin26', label: { zh: '拼音二十六键', en: 'Pinyin 26-key' } },
  { id: 'handwriting', label: { zh: '手写', en: 'Handwriting' } },
  { id: 'wubi', label: { zh: '五笔键盘', en: 'Wubi keyboard' } },
  { id: 'double', label: { zh: '双拼键盘', en: 'Double pinyin keyboard' } },
  { id: 'stroke', label: { zh: '笔画键盘', en: 'Stroke keyboard' } }
];

/** 键盘模式页：普通 / 单手 / 悬浮 / 拇指四种形态（对齐 ImeToolPager）。 */
export const IME_KEYBOARD_MODE_CHOICES: ImeKeyboardModeChoice[] = [
  { id: 'normal', label: { zh: '普通模式', en: 'Normal' }, form: 'Normal' },
  { id: 'onehand', label: { zh: '单手模式', en: 'One-hand' }, form: 'Right' },
  { id: 'floating', label: { zh: '悬浮模式', en: 'Floating' }, form: 'Floating' },
  { id: 'thumb', label: { zh: '拇指模式', en: 'Thumb' }, form: 'Split' }
];

/** 工具面板三段元数据（常用功能 / 输入方式 / 键盘模式）。 */
export const IME_TOOLBAR_SECTIONS: ImeToolbarSectionMeta[] = [
  {
    id: IME_TOOLBAR_SECTION_COMMON,
    title: { zh: '常用功能', en: 'Tools' },
    itemIds: ['camera', 'kaomoji', 'resize', 'modes', 'customize', 'clipboard',
      'translation', 'polish', 'computer', 'floating', 'onehand', 'system']
  },
  {
    id: IME_TOOLBAR_SECTION_INPUT,
    title: { zh: '输入方式', en: 'Input modes' },
    itemIds: ['pinyin9', 'pinyin26', 'handwriting', 'wubi', 'double', 'stroke']
  },
  {
    id: IME_TOOLBAR_SECTION_KEYBOARD,
    title: { zh: '键盘模式', en: 'Keyboard modes' },
    itemIds: ['normal', 'onehand', 'floating', 'thumb']
  }
];

/** 翻译/润色浮层的行高与可见行数常量（对齐 ImeTranslationTargets / ImeStylePicker）。 */
export const IME_TRANSLATION_ROW_DP: number = 40;
export const IME_TRANSLATION_MAX_VISIBLE_ROWS: number = 4;
export const IME_TRANSLATION_POPUP_RADIUS_DP: number = 12;
export const IME_TRANSLATION_ROW_TEXT_SP: number = 14;

/** 翻译目标数据的只读存储名（主应用写入，输入法只读，不改主应用设置）。 */
export const IME_TRANSLATION_PREFERENCES_NAME: string = 'native-translation-page';
export const IME_TRANSLATION_TARGETS_KEY: string = 'targets';

/** 输入法翻译后端当前支持的四种语言基础码。 */
export const IME_TRANSLATION_SUPPORTED_CODES: string[] = ['zh', 'en', 'ja', 'ko'];

/** 翻译设置目录中的语言。 */
export interface ImeTranslationCatalogItem {
  code: string;
  nativeName: string;
}

/** get_native_translation_config 的 value 模型。 */
export interface ImeTranslationConfigModel {
  targetLanguage: string;
  catalog: ImeTranslationCatalogItem[];
}

/** 翻译目标语言（name 为原始保存名/代码，code 为基础语言码）。 */
export interface ImeTranslationTarget {
  name: string;
  code: string;
}

/** 润色风格包数据项（对齐 list_style_packs 行）。 */
export interface ImeStylePackOption {
  id: string;
  name: string;
  enabled: boolean;
  active: boolean;
}

interface RawStylePackRow {
  id?: string | null;
  name?: string | null;
  enabled?: boolean | null;
  active?: boolean | null;
}

interface RawTranslationCatalogItem {
  code?: string | null;
  nativeName?: string | null;
}

interface RawTranslationConfigValue {
  targetLanguage?: string | null;
  catalog?: RawTranslationCatalogItem[] | null;
}

/** 选择双语文案。 */
export function imeLocalizedText(text: ImeLocalizedText, english: boolean = false): string {
  return english ? text.en : text.zh;
}

/** 查找工具定义；未知 id 返回 undefined。 */
export function findImeToolbarTool(id: string): ImeToolbarEntry | undefined {
  for (const entry of IME_TOOLBAR_TOOLS) {
    if (entry.id === id) {
      return entry;
    }
  }
  return undefined;
}

/** 查找槽位标签定义；未知 id 返回 undefined。 */
export function findImeToolbarLabel(id: string): ImeToolbarEntry | undefined {
  for (const entry of IME_TOOLBAR_LABELS) {
    if (entry.id === id) {
      return entry;
    }
  }
  return undefined;
}

/** 是否为有效槽位标签（对齐 Android labels.containsKey）。 */
export function isImeToolbarLabelId(id: string): boolean {
  return findImeToolbarLabel(id) !== undefined;
}

/** 槽位标签文案；未知 id 回退为 id 本身。 */
export function imeToolbarLabel(id: string, english: boolean = false): string {
  const entry: ImeToolbarEntry | undefined = findImeToolbarLabel(id);
  return entry === undefined ? id : imeLocalizedText(entry.label, english);
}

/** 工具页条目标签文案；未知 id 回退到槽位标签或 id 本身。 */
export function imeToolbarToolLabel(id: string, english: boolean = false): string {
  const entry: ImeToolbarEntry | undefined = findImeToolbarTool(id);
  return entry === undefined ? imeToolbarLabel(id, english) : imeLocalizedText(entry.label, english);
}

/** 按 id 查找三段元数据。 */
export function findImeToolbarSection(id: string): ImeToolbarSectionMeta | undefined {
  for (const section of IME_TOOLBAR_SECTIONS) {
    if (section.id === id) {
      return section;
    }
  }
  return undefined;
}

/**
 * 解析 ime_toolbar_order：
 * 1) 按 labels 过滤未知/已退休槽并去重；
 * 2) 追加 labels 中缺失的槽，保证返回完整顺序（对齐 order()）。
 * 注意：空串会得到 labels 原始顺序，这与安卓 `orEmpty().split(',')` 行为一致。
 */
export function parseImeToolbarOrder(raw: string): string[] {
  const result: string[] = [];
  const seen: Set<string> = new Set<string>();
  const tokens: string[] = raw.length > 0 ? raw.split(',') : [];
  for (const token of tokens) {
    const id: string = token.trim();
    if (isImeToolbarLabelId(id) && !seen.has(id)) {
      seen.add(id);
      result.push(id);
    }
  }
  for (const entry of IME_TOOLBAR_LABELS) {
    if (!seen.has(entry.id)) {
      seen.add(entry.id);
      result.push(entry.id);
    }
  }
  return result;
}

/** 解析 order；raw 缺失（undefined）时使用安卓默认顺序。 */
export function resolveImeToolbarOrder(raw: string | undefined): string[] {
  return parseImeToolbarOrder(raw === undefined ? IME_TOOLBAR_DEFAULT_ORDER : raw);
}

/** 解析 ime_toolbar_hidden（逗号分隔，去重保序）。 */
export function parseImeToolbarHidden(raw: string): string[] {
  const result: string[] = [];
  if (raw.length === 0) {
    return result;
  }
  for (const token of raw.split(',')) {
    const id: string = token.trim();
    if (id.length > 0 && result.indexOf(id) < 0) {
      result.push(id);
    }
  }
  return result;
}

/**
 * 由原始配置构造工具栏快照：
 * order 补全去重 → 过滤 hidden → 截取前 MAX_VISIBLE 个可见槽。
 */
export function buildImeToolbarSnapshot(orderRaw: string, hiddenRaw: string): ImeToolbarSnapshot {
  const order: string[] = parseImeToolbarOrder(orderRaw);
  const hidden: string[] = parseImeToolbarHidden(hiddenRaw);
  const hiddenSet: Set<string> = new Set<string>(hidden);
  const visible: string[] = [];
  for (const id of order) {
    if (!hiddenSet.has(id)) {
      visible.push(id);
      if (visible.length >= IME_TOOLBAR_MAX_VISIBLE) {
        break;
      }
    }
  }
  return { order, hidden, visible };
}

/** 仅计算可见槽（对齐 visible(prefs)）。 */
export function resolveImeToolbarVisible(orderRaw: string, hiddenRaw: string): string[] {
  return buildImeToolbarSnapshot(orderRaw, hiddenRaw).visible;
}

/**
 * 定制工具栏确认时生成落盘值（对齐 ImeToolbarEditor.confirm）：
 * - 过滤非法/重复项并强制 <=4 个可见槽；
 * - order = 可见槽 + 当前完整顺序中剩余槽；
 * - hidden = 全部标签键中不在可见槽内的项。
 */
export function buildImeToolbarPersistValues(visibleInput: string[], currentOrderRaw: string): ImeToolbarPersistValues {
  const visible: string[] = [];
  const visibleSet: Set<string> = new Set<string>();
  for (const token of visibleInput) {
    const id: string = token.trim();
    if (isImeToolbarLabelId(id) && !visibleSet.has(id) && visible.length < IME_TOOLBAR_MAX_VISIBLE) {
      visibleSet.add(id);
      visible.push(id);
    }
  }
  const rest: string[] = parseImeToolbarOrder(currentOrderRaw)
    .filter((id: string) => !visibleSet.has(id));
  const order: string = visible.concat(rest).join(',');
  const hidden: string = IME_TOOLBAR_LABELS
    .filter((entry: ImeToolbarEntry) => !visibleSet.has(entry.id))
    .map((entry: ImeToolbarEntry) => entry.id)
    .join(',');
  return { order, hidden, visible };
}

/** 键盘形态名映射到模式页 id（Left/Right 都归单手）。 */
export function keyboardModeIdForForm(form: string): string {
  if (form === 'Left' || form === 'Right') {
    return 'onehand';
  }
  if (form === 'Split') {
    return 'thumb';
  }
  if (form === 'Floating') {
    return 'floating';
  }
  return 'normal';
}

/** 模式页 id 映射到持久化形态名（默认 Normal）。 */
export function keyboardFormForModeId(modeId: string): string {
  for (const choice of IME_KEYBOARD_MODE_CHOICES) {
    if (choice.id === modeId) {
      return choice.form;
    }
  }
  return 'Normal';
}

/** 判断模式 id 是否匹配当前形态（对齐 FormOption.matches）。 */
export function keyboardModeMatchesForm(modeId: string, form: string): boolean {
  if (modeId === 'onehand') {
    return form === 'Left' || form === 'Right';
  }
  return keyboardFormForModeId(modeId) === form;
}

function readPreferenceText(value: preferences.ValueType, fallback: string): string {
  return typeof value === 'string' ? value : fallback;
}

/** 打开 openless_ime_ui 偏好库（工具栏/工具配置）。 */
export async function openImeToolbarPreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_UI_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

/** 读取工具栏完整快照（order/hidden/visible）。 */
export async function readImeToolbarSnapshot(prefs: preferences.Preferences): Promise<ImeToolbarSnapshot> {
  const orderRaw: string = readPreferenceText(
    await prefs.get(IME_TOOLBAR_ORDER_KEY, IME_TOOLBAR_DEFAULT_ORDER),
    IME_TOOLBAR_DEFAULT_ORDER
  );
  const hiddenRaw: string = readPreferenceText(
    await prefs.get(IME_TOOLBAR_HIDDEN_KEY, IME_TOOLBAR_DEFAULT_HIDDEN),
    IME_TOOLBAR_DEFAULT_HIDDEN
  );
  return buildImeToolbarSnapshot(orderRaw, hiddenRaw);
}

/** 读取补全去重后的完整工具栏顺序。 */
export async function readImeToolbarOrder(prefs: preferences.Preferences): Promise<string[]> {
  const snapshot: ImeToolbarSnapshot = await readImeToolbarSnapshot(prefs);
  return snapshot.order;
}

/** 读取前 <=4 个可见槽。 */
export async function readImeToolbarVisible(prefs: preferences.Preferences): Promise<string[]> {
  const snapshot: ImeToolbarSnapshot = await readImeToolbarSnapshot(prefs);
  return snapshot.visible;
}

/**
 * 持久化定制工具栏结果（写 ime_toolbar_order / ime_toolbar_hidden 并 flush）。
 * 失败向上抛出，由调用方展示失败状态，不伪造保存成功。
 */
export async function saveImeToolbarConfig(
  prefs: preferences.Preferences,
  visible: string[]
): Promise<ImeToolbarPersistValues> {
  const orderRaw: string = readPreferenceText(
    await prefs.get(IME_TOOLBAR_ORDER_KEY, IME_TOOLBAR_DEFAULT_ORDER),
    IME_TOOLBAR_DEFAULT_ORDER
  );
  const next: ImeToolbarPersistValues = buildImeToolbarPersistValues(visible, orderRaw);
  await prefs.put(IME_TOOLBAR_ORDER_KEY, next.order);
  await prefs.put(IME_TOOLBAR_HIDDEN_KEY, next.hidden);
  await prefs.flush();
  return next;
}

/** 提取基础语言码（对齐 substringBefore('-')，兼容下划线分隔）。 */
export function translationBaseCode(code: string): string {
  const normalized: string = code.trim().split('_').join('-');
  const dash: number = normalized.indexOf('-');
  return dash >= 0 ? normalized.substring(0, dash) : normalized;
}

/** 当前输入法后端支持的翻译目标语言码。 */
export function isSupportedTranslationCode(code: string): boolean {
  return IME_TRANSLATION_SUPPORTED_CODES.indexOf(translationBaseCode(code)) >= 0;
}

/** 解析 native-translation-page 中保存的 targets JSON 数组。 */
export function parseTranslationTargetNames(raw: string): string[] {
  const result: string[] = [];
  if (raw.length === 0) {
    return result;
  }
  let parsed: Array<string | null> | null = null;
  try {
    parsed = JSON.parse(raw) as Array<string | null> | null;
  } catch (_) {
    return result;
  }
  if (parsed === null || !Array.isArray(parsed)) {
    return result;
  }
  for (const item of parsed) {
    if (typeof item === 'string' && item.length > 0) {
      result.push(item);
    }
  }
  return result;
}

/**
 * 解析目标名列表：savedRaw 缺失时使用配置的默认目标语言；
 * 已保存时以保存值为准（空数组保持为空，不回退默认值）。
 */
export function resolveTranslationTargetNames(savedRaw: string | undefined, defaultLanguage: string): string[] {
  if (savedRaw === undefined) {
    return [defaultLanguage];
  }
  return parseTranslationTargetNames(savedRaw);
}

/**
 * 将保存的目标名/代码匹配到目录并映射为基础语言码，
 * 保持顺序并去重（对齐 ImeTranslationTargets.load）。
 */
export function matchTranslationTargets(names: string[], config: ImeTranslationConfigModel): ImeTranslationTarget[] {
  const result: ImeTranslationTarget[] = [];
  const seenNames: string[] = [];
  const seenCodes: string[] = [];
  for (const name of names) {
    for (const item of config.catalog) {
      if (item.nativeName === name || item.code === name) {
        const code: string = translationBaseCode(item.code);
        const seenIndex: number = seenNames.indexOf(name);
        if (seenIndex >= 0 && seenCodes[seenIndex] === code) {
          break;
        }
        seenNames.push(name);
        seenCodes.push(code);
        result.push({ name, code });
        break;
      }
    }
  }
  return result;
}

/** 解析保存值并直接得到匹配后的目标语言列表。 */
export function resolveTranslationTargets(
  savedRaw: string | undefined,
  config: ImeTranslationConfigModel
): ImeTranslationTarget[] {
  return matchTranslationTargets(resolveTranslationTargetNames(savedRaw, config.targetLanguage), config);
}

/** 解析 native 配置 value JSON（{ targetLanguage, catalog }）；非法时返回 undefined。 */
export function parseTranslationConfigValue(rawJson: string): ImeTranslationConfigModel | undefined {
  let raw: RawTranslationConfigValue | null = null;
  try {
    raw = JSON.parse(rawJson) as RawTranslationConfigValue | null;
  } catch (_) {
    return undefined;
  }
  if (raw === null) {
    return undefined;
  }
  if (!Array.isArray(raw.catalog)) {
    return undefined;
  }
  const catalog: ImeTranslationCatalogItem[] = [];
  for (const item of raw.catalog) {
    const code: string = typeof item.code === 'string' ? item.code : '';
    const nativeName: string = typeof item.nativeName === 'string' ? item.nativeName : '';
    if (code.length > 0) {
      catalog.push({ code, nativeName });
    }
  }
  return {
    targetLanguage: typeof raw.targetLanguage === 'string' ? raw.targetLanguage : '',
    catalog
  };
}

/** 打开翻译目标只读偏好库（native-translation-page）。 */
export async function openImeTranslationPreferences(context: common.Context): Promise<preferences.Preferences> {
  const options: preferences.Options = { name: IME_TRANSLATION_PREFERENCES_NAME };
  return preferences.getPreferences(context, options);
}

/** 读取保存的翻译目标名；键缺失时回退配置默认目标语言。 */
export async function readImeTranslationTargetNames(
  prefs: preferences.Preferences,
  config: ImeTranslationConfigModel
): Promise<string[]> {
  const present: boolean = await prefs.has(IME_TRANSLATION_TARGETS_KEY);
  if (!present) {
    return [config.targetLanguage];
  }
  const rawValue: preferences.ValueType = await prefs.get(IME_TRANSLATION_TARGETS_KEY, '');
  const raw: string = readPreferenceText(rawValue, '');
  return parseTranslationTargetNames(raw);
}

/** 读取并匹配翻译目标语言（只读，不写主应用设置）。 */
export async function readImeTranslationTargets(
  prefs: preferences.Preferences,
  config: ImeTranslationConfigModel
): Promise<ImeTranslationTarget[]> {
  const names: string[] = await readImeTranslationTargetNames(prefs, config);
  return matchTranslationTargets(names, config);
}

/** 首次初始化选中的翻译目标语言：第一个受支持的语言码。 */
export function pickInitialTranslationCode(targets: ImeTranslationTarget[]): string | undefined {
  for (const target of targets) {
    if (isSupportedTranslationCode(target.code)) {
      return target.code;
    }
  }
  return undefined;
}

/** 目标语言名按界面语言本地化（近似安卓 imeLocalizedLanguageName）。 */
export function imeLocalizedLanguageName(code: string, english: boolean): string {
  const tag: string = translationBaseCode(code);
  if (tag.length === 0) {
    return code;
  }
  if (english) {
    if (tag === 'zh') return 'Chinese';
    if (tag === 'en') return 'English';
    if (tag === 'ja') return 'Japanese';
    if (tag === 'ko') return 'Korean';
    if (tag === 'fr') return 'French';
    if (tag === 'de') return 'German';
    if (tag === 'es') return 'Spanish';
    if (tag === 'ru') return 'Russian';
    if (tag === 'pt') return 'Portuguese';
    if (tag === 'it') return 'Italian';
    if (tag === 'ar') return 'Arabic';
    if (tag === 'th') return 'Thai';
    if (tag === 'vi') return 'Vietnamese';
    return code;
  }
  if (tag === 'zh') return '中文';
  if (tag === 'en') return '英语';
  if (tag === 'ja') return '日语';
  if (tag === 'ko') return '韩语';
  if (tag === 'fr') return '法语';
  if (tag === 'de') return '德语';
  if (tag === 'es') return '西班牙语';
  if (tag === 'ru') return '俄语';
  if (tag === 'pt') return '葡萄牙语';
  if (tag === 'it') return '意大利语';
  if (tag === 'ar') return '阿拉伯语';
  if (tag === 'th') return '泰语';
  if (tag === 'vi') return '越南语';
  return code;
}

/** 解析 list_style_packs 返回的 JSON 数组（enabled 默认 true）。 */
export function parseStylePackRows(rawJson: string): ImeStylePackOption[] {
  const result: ImeStylePackOption[] = [];
  let parsed: RawStylePackRow[] | null = null;
  try {
    parsed = JSON.parse(rawJson) as RawStylePackRow[] | null;
  } catch (_) {
    return result;
  }
  if (parsed === null || !Array.isArray(parsed)) {
    return result;
  }
  for (const raw of parsed) {
    const id: string = typeof raw.id === 'string' ? raw.id : '';
    const name: string = typeof raw.name === 'string' ? raw.name : '';
    if (id.length === 0 && name.length === 0) {
      continue;
    }
    result.push({
      id,
      name,
      enabled: raw.enabled !== false,
      active: raw.active === true
    });
  }
  return result;
}

/** 仅保留 enabled 风格包（对齐 ImeStylePicker.enabledStyles 过滤）。 */
export function filterEnabledStylePacks(rows: ImeStylePackOption[]): ImeStylePackOption[] {
  return rows.filter((row: ImeStylePackOption) => row.enabled);
}

/** 默认风格包：首个 enabled 且 active 的项，否则第一个 enabled 项。 */
export function defaultStylePack(rows: ImeStylePackOption[]): ImeStylePackOption | undefined {
  const enabled: ImeStylePackOption[] = filterEnabledStylePacks(rows);
  for (const row of enabled) {
    if (row.active) {
      return row;
    }
  }
  return enabled.length > 0 ? enabled[0] : undefined;
}

/** 风格菜单显示文案（active 前缀勾选，对齐 ImeStylePicker 菜单）。 */
export function stylePackDisplayName(row: ImeStylePackOption): string {
  return (row.active ? '✓  ' : '     ') + row.name;
}

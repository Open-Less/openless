/**
 * ImeKeyboardModel —— T03 键盘布局纯模型
 *
 * 纯模型文件：无 UI、无 ArkUI 框架、无引擎/存储依赖，可独立单测。
 *
 * 对齐安卓真源：
 * - ImeKeyboardModels.kt：ImeKeyboardLayer / ImeLetterCase / ImeTypingLanguage、
 *   ImeKeyAction（Text/Shift/Backspace/Space/Language/ToggleNumbers/ToggleSymbols/
 *   ShowKeyboardModes/Enter）、ImeKeySpec（id/label/action/weight/secondary/
 *   auxiliary/shiftCase）、ImeKeyboardLayouts.rows() 与 symbolPage(category)
 * - ImeKeyboardPicker.kt：ImeKeyboardChoices.all 六种输入方式
 * - ImeToolPager.kt buildKeyboardModes：四种键盘模式（普通/单手/悬浮/拇指）
 * - ImePresentation.kt：ImeKeyboardForm 五形态及其左右 insets
 * - ImeEditorFieldPolicy.kt：数字/电话/日期字段临时数字页（不覆盖用户偏好）
 * - ImeKeyboardModeConfig.kt：输入方式到 actor 编码方案 / 九键开关的纯映射
 *
 * 交互契约：
 * - 数字层每个数字键都是字面数字（literalDecimal），永不进入九宫格汉字组合；
 * - 拼音模式下字母键标签大写展示、提交值小写文本；
 * - 拼音组合态（composing=true）时 shift 位变为「分词」键，提交单引号 `'`；
 * - UI 导航键（如数字层的「返回」/「←」使用 ToggleNumbers）由网格拦截，
 *   绝不作为文本提交；
 * - 键盘模式/形态只是布局纯数据，切换不改变面板总高（由外壳负责）。
 *
 * 说明：Kotlin 的 sealed class / data object / data class / copy 在 ArkTS 中
 * 分别以 `kind` 判别联合类、静态单例、显式字段类与 with* 复制方法等价表达。
 */

/** 键盘三层：字母 / 数字 / 符号（ImeKeyboardLayer）。 */
export enum ImeKeyboardLayer {
  LETTERS = 'LETTERS',
  NUMBERS = 'NUMBERS',
  SYMBOLS = 'SYMBOLS'
}

/** 字母大小写三态：小写 / 一次 Shift / 大写锁定（ImeLetterCase）。 */
export enum ImeLetterCase {
  LOWER = 'LOWER',
  SHIFT = 'SHIFT',
  CAPS_LOCK = 'CAPS_LOCK'
}

/** 打字语言：英文 / 拼音（ImeTypingLanguage）。 */
export enum ImeTypingLanguage {
  ENGLISH = 'ENGLISH',
  PINYIN = 'PINYIN'
}

/** 按键语义动作分支（对应安卓 sealed ImeKeyAction 的九个分支）。 */
export enum ImeKeyActionKind {
  Text = 'Text',
  Shift = 'Shift',
  Backspace = 'Backspace',
  Space = 'Space',
  Language = 'Language',
  ToggleNumbers = 'ToggleNumbers',
  ToggleSymbols = 'ToggleSymbols',
  ShowKeyboardModes = 'ShowKeyboardModes',
  Enter = 'Enter'
}

/**
 * 按键动作。等价于安卓 sealed ImeKeyAction：
 * - Text：提交文本（`value`，可带 `literalDecimal`）；
 * - 其余为无参动作，直接引用静态单例（SHIFT/BACKSPACE/...），不重复分配。
 */
export class ImeKeyAction {
  readonly kind: ImeKeyActionKind;
  /** 仅 Text 分支有意义：提交的文本；非 Text 分支为空串。 */
  readonly value: string;
  /** 仅 Text 分支有意义：是否作为字面数字提交（数字层永不走九宫格汉字）。 */
  readonly literalDecimal: boolean;

  constructor(kind: ImeKeyActionKind, value: string = '', literalDecimal: boolean = false) {
    this.kind = kind;
    this.value = value;
    this.literalDecimal = literalDecimal;
  }

  /** Text 动作工厂（唯一需要携带数据的动作）。 */
  static text(value: string, literalDecimal: boolean = false): ImeKeyAction {
    return new ImeKeyAction(ImeKeyActionKind.Text, value, literalDecimal);
  }

  static readonly SHIFT: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.Shift);
  static readonly BACKSPACE: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.Backspace);
  static readonly SPACE: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.Space);
  static readonly LANGUAGE: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.Language);
  static readonly TOGGLE_NUMBERS: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.ToggleNumbers);
  static readonly TOGGLE_SYMBOLS: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.ToggleSymbols);
  static readonly SHOW_KEYBOARD_MODES: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.ShowKeyboardModes);
  static readonly ENTER: ImeKeyAction = new ImeKeyAction(ImeKeyActionKind.Enter);

  /** 是否为可提交文本的按键动作。 */
  isText(): boolean {
    return this.kind === ImeKeyActionKind.Text;
  }
}

/**
 * 单个键帽的布局规格，字段与安卓 ImeKeySpec 一一对应。
 * `weight` 提供给网格做 `layoutWeight` 列宽分配；`secondary` 为上滑副字符；
 * `auxiliary` 为功能/辅助键（配色与描边不同）；`shiftCase` 记录该键渲染时的
 * 大小写状态（LOWER 与 SHIFT 共用标签但需要不同重绘）。
 */
export class ImeKeySpec {
  readonly id: string;
  readonly label: string;
  readonly action: ImeKeyAction;
  readonly weight: number;
  readonly secondary: string | null;
  readonly auxiliary: boolean;
  readonly shiftCase: ImeLetterCase;

  constructor(
    id: string,
    label: string,
    action: ImeKeyAction,
    weight: number = 1,
    secondary: string | null = null,
    auxiliary: boolean = false,
    shiftCase: ImeLetterCase = ImeLetterCase.LOWER
  ) {
    this.id = id;
    this.label = label;
    this.action = action;
    this.weight = weight;
    this.secondary = secondary;
    this.auxiliary = auxiliary;
    this.shiftCase = shiftCase;
  }

  /** 等价于 Kotlin `key.copy(action = ...)`。 */
  withAction(action: ImeKeyAction): ImeKeySpec {
    return new ImeKeySpec(this.id, this.label, action, this.weight, this.secondary, this.auxiliary, this.shiftCase);
  }

  /** 等价于 Kotlin `key.copy(label = ...)`。 */
  withLabel(label: string): ImeKeySpec {
    return new ImeKeySpec(this.id, label, this.action, this.weight, this.secondary, this.auxiliary, this.shiftCase);
  }

  /** 等价于 Kotlin `key.copy(weight = ...)`。 */
  withWeight(weight: number): ImeKeySpec {
    return new ImeKeySpec(this.id, this.label, this.action, weight, this.secondary, this.auxiliary, this.shiftCase);
  }
}

// ---------------------------------------------------------------------------
// 布局权重（对齐 ImeKeyboardLayouts 常量）
// ---------------------------------------------------------------------------

/** 普通键默认权重（字母/数字/标点/底行部分键）。 */
export const IME_KEY_WEIGHT_DEFAULT: number = 1;

/** Shift / 分词键权重（SHIFT_WEIGHT = 1.5）。 */
export const IME_SHIFT_WEIGHT: number = 1.5;

/** 退格键权重（BACKSPACE_WEIGHT = 1.5）。 */
export const IME_BACKSPACE_WEIGHT: number = 1.5;

/** 符号第三行 `123` 切换键权重（ROW_TOGGLE_WEIGHT = 1.5）。 */
export const IME_ROW_TOGGLE_WEIGHT: number = 1.5;

/** 字母底行中/EN 语言键权重 1.1。 */
export const IME_LANGUAGE_WEIGHT: number = 1.1;

/** 字母底行空格键权重 3.0。 */
export const IME_SPACE_WEIGHT: number = 3.0;

/** 字母底行回车键权重 1.6。 */
export const IME_ENTER_WEIGHT: number = 1.6;

/** 字母底行 `123` 切换键权重 1。 */
export const IME_BOTTOM_TOGGLE_WEIGHT: number = 1;

/** 非字母底行 `←` 切换键权重 1.4。 */
export const IME_BOTTOM_RETURN_WEIGHT: number = 1.4;

/** 符号分类行 `←` 返回键权重 1.35。 */
export const IME_SYMBOL_CATEGORY_BACK_WEIGHT: number = 1.35;

/** 符号分类列表（顺序即分类行的键序，对齐 Android symbolCategories）。 */
export const IME_SYMBOL_CATEGORIES: string[] = ['常用', '中', '英', '括号', '货币', '数学', '拼音', '日文'];

// ---------------------------------------------------------------------------
// 六种输入方式（ImeKeyboardChoices.all）
// ---------------------------------------------------------------------------

/** 键盘选择项：稳定 id + 展示文案。 */
export interface ImeKeyboardChoice {
  readonly id: string;
  readonly label: string;
}

export const IME_KEYBOARD_CHOICE_PINYIN9: string = 'pinyin9';
export const IME_KEYBOARD_CHOICE_PINYIN26: string = 'pinyin26';
export const IME_KEYBOARD_CHOICE_HANDWRITING: string = 'handwriting';
export const IME_KEYBOARD_CHOICE_WUBI: string = 'wubi';
export const IME_KEYBOARD_CHOICE_DOUBLE: string = 'double';
export const IME_KEYBOARD_CHOICE_STROKE: string = 'stroke';
/** 仅用于回到英文键盘的 actor 激活值，不在六种选择网格中展示。 */
export const IME_KEYBOARD_CHOICE_ENGLISH: string = 'english';

/** 六种输入方式（拼音九键/拼音二十六键/手写/五笔键盘/双拼键盘/笔画键盘）。 */
export const IME_KEYBOARD_CHOICES: ImeKeyboardChoice[] = [
  { id: IME_KEYBOARD_CHOICE_PINYIN9, label: '拼音九键' },
  { id: IME_KEYBOARD_CHOICE_PINYIN26, label: '拼音二十六键' },
  { id: IME_KEYBOARD_CHOICE_HANDWRITING, label: '手写' },
  { id: IME_KEYBOARD_CHOICE_WUBI, label: '五笔键盘' },
  { id: IME_KEYBOARD_CHOICE_DOUBLE, label: '双拼键盘' },
  { id: IME_KEYBOARD_CHOICE_STROKE, label: '笔画键盘' }
];

// ---------------------------------------------------------------------------
// 四种键盘模式（普通/单手/悬浮/拇指）与五形态（ImeKeyboardForm）
// ---------------------------------------------------------------------------

/** 键盘形态（持久化 `ime_keyboard_form` 取枚举名，对齐 ImePresentation.ImeKeyboardForm）。 */
export enum ImeKeyboardForm {
  Normal = 'Normal',
  Left = 'Left',
  Right = 'Right',
  Floating = 'Floating',
  Split = 'Split'
}

/** 键盘模式页四种模式 id（对齐 ImeToolPager.buildKeyboardModes 的稳定 id）。 */
export enum ImeKeyboardMode {
  Normal = 'normal',
  OneHand = 'onehand',
  Floating = 'floating',
  Thumb = 'thumb'
}

/** 键盘模式选项：稳定 id、文案、落到实际形态。 */
export interface ImeKeyboardModeOption {
  readonly mode: ImeKeyboardMode;
  readonly label: string;
  readonly form: ImeKeyboardForm;
}

export const IME_KEYBOARD_MODE_OPTIONS: ImeKeyboardModeOption[] = [
  { mode: ImeKeyboardMode.Normal, label: '普通模式', form: ImeKeyboardForm.Normal },
  { mode: ImeKeyboardMode.OneHand, label: '单手模式', form: ImeKeyboardForm.Right },
  { mode: ImeKeyboardMode.Floating, label: '悬浮模式', form: ImeKeyboardForm.Floating },
  { mode: ImeKeyboardMode.Thumb, label: '拇指模式', form: ImeKeyboardForm.Split }
];

/** 形态左右内缩（vp；width 为面板宽，floatingOffset 为悬浮横向偏移比例 0..1）。 */
export interface ImeKeyboardSideInsets {
  readonly left: number;
  readonly right: number;
}

/** 解析持久化的 `ime_keyboard_form`（按枚举名匹配，未知回退 Normal）。 */
export function parseImeKeyboardForm(raw: string | undefined): ImeKeyboardForm {
  if (raw === 'Left') return ImeKeyboardForm.Left;
  if (raw === 'Right') return ImeKeyboardForm.Right;
  if (raw === 'Floating') return ImeKeyboardForm.Floating;
  if (raw === 'Split') return ImeKeyboardForm.Split;
  return ImeKeyboardForm.Normal;
}

/** 形态 → 键盘模式（左/右单手都归入单手模式）。 */
export function keyboardModeForForm(form: ImeKeyboardForm): ImeKeyboardMode {
  if (form === ImeKeyboardForm.Floating) return ImeKeyboardMode.Floating;
  if (form === ImeKeyboardForm.Split) return ImeKeyboardMode.Thumb;
  if (form === ImeKeyboardForm.Left || form === ImeKeyboardForm.Right) return ImeKeyboardMode.OneHand;
  return ImeKeyboardMode.Normal;
}

/** 键盘模式 → 形态（单手默认右侧，对齐安卓 selectKeyboardForm(Right)）。 */
export function formForKeyboardMode(mode: ImeKeyboardMode): ImeKeyboardForm {
  if (mode === ImeKeyboardMode.OneHand) return ImeKeyboardForm.Right;
  if (mode === ImeKeyboardMode.Floating) return ImeKeyboardForm.Floating;
  if (mode === ImeKeyboardMode.Thumb) return ImeKeyboardForm.Split;
  return ImeKeyboardForm.Normal;
}

/** 键盘模式展示文案。 */
export function keyboardModeLabel(mode: ImeKeyboardMode): string {
  if (mode === ImeKeyboardMode.OneHand) return '单手模式';
  if (mode === ImeKeyboardMode.Floating) return '悬浮模式';
  if (mode === ImeKeyboardMode.Thumb) return '拇指模式';
  return '普通模式';
}

/**
 * 形态边距（对齐 ImeKeyboardForm.insets）：
 * 左/右单手各内缩 24% 宽、悬浮内缩 20% 宽（可在 gap 内按 floatingOffset 平移），
 * 普通/拇指分体不计形态边距（拇指分体缝由键网格自身处理）。
 */
export function keyboardFormInsets(form: ImeKeyboardForm, width: number, floatingOffset: number = 0.5): ImeKeyboardSideInsets {
  const safeWidth: number = width > 0 ? width : 0;
  let ratio: number = 0;
  if (form === ImeKeyboardForm.Left || form === ImeKeyboardForm.Right) {
    ratio = 0.24;
  } else if (form === ImeKeyboardForm.Floating) {
    ratio = 0.20;
  }
  const gap: number = Math.floor(safeWidth * ratio);
  let offset: number = floatingOffset;
  if (offset < 0) offset = 0;
  if (offset > 1) offset = 1;
  let left: number = 0;
  if (form === ImeKeyboardForm.Right) {
    left = gap;
  } else if (form === ImeKeyboardForm.Floating) {
    left = Math.floor(gap * offset);
  }
  return { left: left, right: gap - left };
}

// ---------------------------------------------------------------------------
// 输入方式模式配置（ImeKeyboardModeConfig 的纯映射部分）
// ---------------------------------------------------------------------------

/**
 * 输入方式到 actor 配置的纯映射。读写 preferences / JSON 由宿主服务负责；
 * 本类只保留可单测的派生规则（对齐 ImeKeyboardModeConfig.activate / require）。
 */
export class ImeKeyboardModeConfig {
  static readonly PREF_KEYBOARD_CHOICE: string = 'ime_keyboard_choice';
  static readonly PREF_KEYBOARD_FORM: string = 'ime_keyboard_form';
  static readonly PREF_ACTOR_CONFIG: string = 'ime_actor_pro';
  static readonly PREF_ACTOR_ENABLED: string = 'ime_actor_enabled';

  /** 是否为六种输入方式之一。 */
  static isChoice(id: string): boolean {
    for (let i = 0; i < IME_KEYBOARD_CHOICES.length; i++) {
      if (IME_KEYBOARD_CHOICES[i].id === id) return true;
    }
    return false;
  }

  /** 可直接激活：english 或六种里非 stroke（笔画不经 actor 激活）。 */
  static isActivatable(choice: string): boolean {
    return choice === IME_KEYBOARD_CHOICE_ENGLISH || (choice !== IME_KEYBOARD_CHOICE_STROKE && ImeKeyboardModeConfig.isChoice(choice));
  }

  /** 存储归一化：旧值 pinyin14 → pinyin26，其余原样保存。 */
  static normalizeStoredChoice(choice: string): string {
    return choice === 'pinyin14' ? IME_KEYBOARD_CHOICE_PINYIN26 : choice;
  }

  /** actor 编码方案：wubi → wubi86，double → flypy，其余 full。 */
  static schemeFor(choice: string): string {
    if (choice === IME_KEYBOARD_CHOICE_WUBI) return 'wubi86';
    if (choice === IME_KEYBOARD_CHOICE_DOUBLE) return 'flypy';
    return 'full';
  }

  /** actor 九键开关：仅 pinyin9 为 true。 */
  static nineKeyFor(choice: string): boolean {
    return choice === IME_KEYBOARD_CHOICE_PINYIN9;
  }

  /** 输入方式展示文案；english 回退为 'EN'，未知 id 原样返回。 */
  static labelFor(id: string): string {
    if (id === IME_KEYBOARD_CHOICE_ENGLISH) return 'EN';
    for (let i = 0; i < IME_KEYBOARD_CHOICES.length; i++) {
      if (IME_KEYBOARD_CHOICES[i].id === id) return IME_KEYBOARD_CHOICES[i].label;
    }
    return id;
  }
}

// ---------------------------------------------------------------------------
// 编辑器字段适配（ImeEditorFieldPolicy）
// ---------------------------------------------------------------------------

/**
 * 编辑器字段策略：数字/电话/日期类字段临时切数字页，不覆盖用户偏好。
 * 入参为鸿蒙 `EditorAttribute.inputPattern`（数值对齐 SDK
 * `@ohos.inputMethodEngine.d.ts`，与本文件保持零依赖，故以命名常量列出）。
 */
export class ImeEditorFieldPolicy {
  /** PATTERN_NUMBER：数字输入框。 */
  static readonly PATTERN_NUMBER: number = 2;
  /** PATTERN_PHONE：电话号码输入框。 */
  static readonly PATTERN_PHONE: number = 3;
  /** PATTERN_DATETIME：日期输入框。 */
  static readonly PATTERN_DATETIME: number = 4;
  /** PATTERN_PASSWORD_NUMBER：数字密码输入框。 */
  static readonly PATTERN_PASSWORD_NUMBER: number = 9;
  /** PATTERN_NUMBER_DECIMAL：带小数点的数字输入框（API 20+）。 */
  static readonly PATTERN_NUMBER_DECIMAL: number = 12;
  /** PATTERN_ONE_TIME_CODE_NUMBER：纯数字验证码输入框（API 26.0.1+）。 */
  static readonly PATTERN_ONE_TIME_CODE_NUMBER: number = 15;

  /** 该 inputPattern 是否应临时使用数字键盘。 */
  static prefersNumeric(inputPattern: number): boolean {
    return inputPattern === ImeEditorFieldPolicy.PATTERN_NUMBER
      || inputPattern === ImeEditorFieldPolicy.PATTERN_PHONE
      || inputPattern === ImeEditorFieldPolicy.PATTERN_DATETIME
      || inputPattern === ImeEditorFieldPolicy.PATTERN_PASSWORD_NUMBER
      || inputPattern === ImeEditorFieldPolicy.PATTERN_NUMBER_DECIMAL
      || inputPattern === ImeEditorFieldPolicy.PATTERN_ONE_TIME_CODE_NUMBER;
  }
}

// ---------------------------------------------------------------------------
// 布局数据（对齐 ImeKeyboardLayouts 私有常量）
// ---------------------------------------------------------------------------

const LETTER_ROW_1: string[] = ['q', 'w', 'e', 'r', 't', 'y', 'u', 'i', 'o', 'p'];
const LETTER_ROW_1_SECONDARY: string[] = ['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'];
const LETTER_ROW_2: string[] = ['a', 's', 'd', 'f', 'g', 'h', 'j', 'k', 'l'];
const LETTER_ROW_2_SECONDARY: string[] = ['~', '@', '#', '!', '%', '&', '*', '(', ')'];
const LETTER_ROW_3: string[] = ['z', 'x', 'c', 'v', 'b', 'n', 'm'];
const LETTER_ROW_3_SECONDARY: string[] = ["'", '/', '-', '_', ':', ';', '?'];

/** numberActionKeys 的默认值（安卓保留参数；符号第三行实际传入 SYMBOL_ROW_3）。 */
const NUMBER_ROW_3: string[] = ['。', '，', '、', '?', '!', '.'];
const SYMBOL_ROW_1: string[] = ['_', '—', ';', '|', '%', '+', '-', '×', '÷', '='];
const SYMBOL_ROW_2: string[] = ['【', '】', '{', '}', '《', '》', '#', '$', '&', '·'];
const SYMBOL_ROW_3: string[] = ['「', '」', '<', '>', '^', '*'];

/** “英”分类符号页（与安卓 listOf 逐项一致）。 */
const SYMBOL_PAGE_EN: string[] = [
  ',', '.', '/', ';', ':', '?', '!', "'", '"', '`', '~', '@', '#', '$', '%',
  '&', '*', '_', '-', '\\', '|', '(', ')', '[', ']', '{'
];

// ---------------------------------------------------------------------------
// 布局工厂（私有辅助，纯函数）
// ---------------------------------------------------------------------------

function makeLetterKey(id: string, key: string, upper: boolean, secondary: string | null): ImeKeySpec {
  const value: string = upper ? key.toUpperCase() : key;
  return new ImeKeySpec(id, value, ImeKeyAction.text(value), IME_KEY_WEIGHT_DEFAULT, secondary);
}

/** 退格键：⌫ / Backspace / 权重 1.5 / auxiliary。 */
function makeBackspaceKey(): ImeKeySpec {
  return new ImeKeySpec('backspace', '⌫', ImeKeyAction.BACKSPACE, IME_BACKSPACE_WEIGHT, null, true);
}

/**
 * 数字层数字键：字面数字动作（literalDecimal=true），字符串 "1".."9"、"0"。
 * 消费者必须始终把它当数字提交，绝不进入九宫格汉字组合。
 */
function makeNumericDigit(value: string): ImeKeySpec {
  return new ImeKeySpec('number_' + value, value, ImeKeyAction.text(value, true));
}

/** 数字层符号键：auxiliary；"." 标记 literalDecimal（小数点点号按字面数字处理）。 */
function makeNumericSymbol(value: string): ImeKeySpec {
  return new ImeKeySpec('numeric_symbol_' + value, value, ImeKeyAction.text(value, value === '.'), IME_KEY_WEIGHT_DEFAULT, null, true);
}

function lettersRows(letterCase: ImeLetterCase, language: ImeTypingLanguage, composing: boolean): ImeKeySpec[][] {
  const upper: boolean = language === ImeTypingLanguage.PINYIN || letterCase !== ImeLetterCase.LOWER;
  const row1: ImeKeySpec[] = LETTER_ROW_1.map((key: string, index: number) =>
    makeLetterKey('letters_r1_c' + (index + 1), key, upper, LETTER_ROW_1_SECONDARY[index]));
  const row2: ImeKeySpec[] = LETTER_ROW_2.map((key: string, index: number) =>
    makeLetterKey('letters_r2_c' + (index + 1), key, upper, LETTER_ROW_2_SECONDARY[index]));

  // 第三行：shift（拼音组合态变为「分词」提交 `'`）+ z..m + 退格
  const composingPinyin: boolean = language === ImeTypingLanguage.PINYIN && composing;
  const row3: ImeKeySpec[] = [];
  row3.push(new ImeKeySpec(
    composingPinyin ? 'syllable_separator' : 'shift',
    composingPinyin ? '分词' : (letterCase === ImeLetterCase.CAPS_LOCK ? '⇪' : '⇧'),
    composingPinyin ? ImeKeyAction.text("'") : ImeKeyAction.SHIFT,
    IME_SHIFT_WEIGHT,
    null,
    true,
    composingPinyin ? ImeLetterCase.LOWER : letterCase
  ));
  for (let i = 0; i < LETTER_ROW_3.length; i++) {
    row3.push(makeLetterKey('letters_r3_c' + (i + 1), LETTER_ROW_3[i], upper, LETTER_ROW_3_SECONDARY[i]));
  }
  row3.push(makeBackspaceKey());

  const rows: ImeKeySpec[][] = [row1, row2, row3];
  if (language !== ImeTypingLanguage.PINYIN) return rows;
  // 拼音模式：字母键展示大写标签，但提交值强制为小写文本。
  return rows.map((row: ImeKeySpec[]) => row.map((key: ImeKeySpec) =>
    key.id.startsWith('letters_') ? key.withAction(ImeKeyAction.text(key.label.toLowerCase())) : key));
}

/** 数字层（5 列，第 4 行只有 "/" 与第 5 行底行）。 */
function numbersRows(enterLabel: string): ImeKeySpec[][] {
  const row1: ImeKeySpec[] = [
    makeNumericSymbol('+'),
    makeNumericDigit('1'),
    makeNumericDigit('2'),
    makeNumericDigit('3'),
    makeBackspaceKey().withLabel('删除').withWeight(IME_KEY_WEIGHT_DEFAULT)
  ];
  const row2: ImeKeySpec[] = [
    makeNumericSymbol('-'),
    makeNumericDigit('4'),
    makeNumericDigit('5'),
    makeNumericDigit('6'),
    makeNumericSymbol('@')
  ];
  const row3: ImeKeySpec[] = [
    makeNumericSymbol('*'),
    makeNumericDigit('7'),
    makeNumericDigit('8'),
    makeNumericDigit('9'),
    makeNumericSymbol('.')
  ];
  const row4: ImeKeySpec[] = [makeNumericSymbol('/')];
  const row5: ImeKeySpec[] = [
    new ImeKeySpec('mode_symbols', '符号', ImeKeyAction.TOGGLE_SYMBOLS, IME_KEY_WEIGHT_DEFAULT, null, true),
    new ImeKeySpec('space', '空格', ImeKeyAction.SPACE),
    makeNumericDigit('0'),
    new ImeKeySpec('mode_numbers', '返回', ImeKeyAction.TOGGLE_NUMBERS, IME_KEY_WEIGHT_DEFAULT, null, true),
    new ImeKeySpec('enter', '回车', ImeKeyAction.ENTER)
  ];
  return [row1, row2, row3, row4, row5];
}

function numberActionKeys(values: string[] = NUMBER_ROW_3): ImeKeySpec[] {
  return values.map((value: string, index: number) =>
    new ImeKeySpec('punct_r3_c' + (index + 1), value, ImeKeyAction.text(value)));
}

/** 符号默认三行数据（不含分类行）。 */
function symbolsDataRows(): ImeKeySpec[][] {
  const row1: ImeKeySpec[] = SYMBOL_ROW_1.map((value: string, index: number) =>
    new ImeKeySpec('symbols_r1_c' + (index + 1), value, ImeKeyAction.text(value)));
  const row2: ImeKeySpec[] = SYMBOL_ROW_2.map((value: string, index: number) =>
    new ImeKeySpec('symbols_r2_c' + (index + 1), value, ImeKeyAction.text(value)));
  const row3: ImeKeySpec[] = [];
  row3.push(new ImeKeySpec('mode_numbers_row3', '123', ImeKeyAction.TOGGLE_SYMBOLS, IME_ROW_TOGGLE_WEIGHT, null, true));
  const punct: ImeKeySpec[] = numberActionKeys(SYMBOL_ROW_3);
  for (let i = 0; i < punct.length; i++) row3.push(punct[i]);
  row3.push(makeBackspaceKey());
  return [row1, row2, row3];
}

/** 符号分类取值（空格分隔字符串）；未知/常用返回 null 表示用默认页。 */
function symbolCategoryValues(category: string): string[] | null {
  if (category === '中') {
    return '， 。 、 ； ： ？ ！ … — · “ ” ‘ ’ （ ） 【 】 《 》 「 」 『 』 ﹏ ～'.split(' ');
  }
  if (category === '英') return SYMBOL_PAGE_EN;
  if (category === '括号') {
    return '（ ） 【 】 《 》 「 」 『 』 ﹙ ﹚ ﹛ ﹜ 〔 〕 〈 〉 〖 〗 [ ] { } < >'.split(' ');
  }
  if (category === '货币') {
    return '¥ $ € £ ¢ ₩ ₽ ₹ ₫ ฿ ₱ ₺ ₴ ₦ ₲ ₡ ₵ ₭ ₮ ₸ ¤ ￥ ＄ ￡ ￠ ₿'.split(' ');
  }
  if (category === '数学') {
    return '+ − × ÷ = ≠ ≈ ≤ ≥ ± ∞ √ ∑ ∏ ∫ ∂ ∆ π ° ‰ ½ ¼ ¾ ² ³ %'.split(' ');
  }
  if (category === '拼音') {
    return 'ā á ǎ à ē é ě è ī í ǐ ì ō ó ǒ ò ū ú ǔ ù ǖ ǘ ǚ ǜ ü ê'.split(' ');
  }
  if (category === '日文') {
    return 'あ い う え お か き く け こ さ し す せ そ た ち つ て と な に ぬ ね の ん'.split(' ');
  }
  return null;
}

/** 符号分类图标（分类行按钮标签，对齐安卓 when(title) 映射）。 */
function symbolCategoryIcon(title: string): string {
  switch (title) {
    case '常用':
      return '◷';
    case '括号':
      return '{}';
    case '货币':
      return '$¥';
    case '数学':
      return '+−';
    case '拼音':
      return 'ǎ';
    case '日文':
      return 'あ';
    default:
      return title;
  }
}

/** 符号页：最多 3 行数据（每行 ≤10 键，第三行带 123 切换 + 退格）+ 分类行（← + 8 分类）。 */
function symbolPageRows(category: string): ImeKeySpec[][] {
  const content: ImeKeySpec[][] = [];
  const values: string[] | null = symbolCategoryValues(category);
  if (values === null || values.length === 0) {
    const defaults: ImeKeySpec[][] = symbolsDataRows();
    for (let i = 0; i < defaults.length; i++) content.push(defaults[i]);
  } else {
    let rowIndex: number = 0;
    for (let start = 0; start < values.length && rowIndex < 3; start += 10) {
      const chunk: string[] = values.slice(start, Math.min(start + 10, values.length));
      const keys: ImeKeySpec[] = chunk.map((value: string, column: number) =>
        new ImeKeySpec('symbol_page_' + rowIndex + '_' + column, value, ImeKeyAction.text(value)));
      if (rowIndex === 2) {
        const row: ImeKeySpec[] = [];
        row.push(new ImeKeySpec('mode_numbers_row3', '123', ImeKeyAction.TOGGLE_SYMBOLS, IME_ROW_TOGGLE_WEIGHT, null, true));
        for (let i = 0; i < keys.length; i++) row.push(keys[i]);
        row.push(makeBackspaceKey());
        content.push(row);
      } else {
        content.push(keys);
      }
      rowIndex += 1;
    }
  }
  const categories: ImeKeySpec[] = [
    new ImeKeySpec('mode_numbers', '←', ImeKeyAction.TOGGLE_NUMBERS, IME_SYMBOL_CATEGORY_BACK_WEIGHT)
  ];
  for (let i = 0; i < IME_SYMBOL_CATEGORIES.length; i++) {
    const title: string = IME_SYMBOL_CATEGORIES[i];
    categories.push(new ImeKeySpec('symbol_category_' + i, symbolCategoryIcon(title), ImeKeyAction.TOGGLE_SYMBOLS));
  }
  content.push(categories);
  return content;
}

/**
 * 底行：字母层 符/中英(或 EN)/逗号/空格/句号/123/回车；
 * 非字母层 ←/☺/中英/空格/回车（数字与符号层自带底行，此分支留作通用兜底）。
 */
function bottomRow(layer: ImeKeyboardLayer, language: ImeTypingLanguage, enterLabel: string): ImeKeySpec[] {
  const row: ImeKeySpec[] = [];
  if (layer === ImeKeyboardLayer.LETTERS) {
    const comma: string = language === ImeTypingLanguage.PINYIN ? '，' : ',';
    const period: string = language === ImeTypingLanguage.PINYIN ? '。' : '.';
    row.push(new ImeKeySpec('mode_symbols', '符', ImeKeyAction.TOGGLE_SYMBOLS, IME_KEY_WEIGHT_DEFAULT, null, true));
    row.push(new ImeKeySpec('language', language === ImeTypingLanguage.PINYIN ? '中' : 'EN',
      ImeKeyAction.LANGUAGE, IME_LANGUAGE_WEIGHT, null, true));
    row.push(new ImeKeySpec('bottom_comma', comma, ImeKeyAction.text(comma), IME_KEY_WEIGHT_DEFAULT));
    row.push(new ImeKeySpec('space', 'Space', ImeKeyAction.SPACE, IME_SPACE_WEIGHT));
    row.push(new ImeKeySpec('bottom_period', period, ImeKeyAction.text(period), IME_KEY_WEIGHT_DEFAULT));
    row.push(new ImeKeySpec('mode_numbers', '123', ImeKeyAction.TOGGLE_NUMBERS, IME_BOTTOM_TOGGLE_WEIGHT, null, true));
    row.push(new ImeKeySpec('enter', enterLabel, ImeKeyAction.ENTER, IME_ENTER_WEIGHT));
    return row;
  }
  row.push(new ImeKeySpec('mode_numbers', '←', ImeKeyAction.TOGGLE_NUMBERS, IME_BOTTOM_RETURN_WEIGHT, null, true));
  // UI-only 面板导航键：由键网格拦截，绝不作为文本提交。
  row.push(new ImeKeySpec('numeric_emoji', '☺', ImeKeyAction.TOGGLE_SYMBOLS, IME_KEY_WEIGHT_DEFAULT, null, true));
  row.push(new ImeKeySpec('language', language === ImeTypingLanguage.PINYIN ? '中' : 'EN', ImeKeyAction.LANGUAGE));
  row.push(new ImeKeySpec('space', 'Space', ImeKeyAction.SPACE, IME_SPACE_WEIGHT));
  row.push(new ImeKeySpec('enter', enterLabel, ImeKeyAction.ENTER, IME_ENTER_WEIGHT));
  return row;
}

// ---------------------------------------------------------------------------
// ImeKeyboardLayouts 公共入口
// ---------------------------------------------------------------------------

/**
 * 键盘布局工厂。纯函数：同样输入永远产出同样布局（不做缓存，无副作用）。
 * 使用方按 `weight` 做 `layoutWeight` 列宽分配。
 */
export class ImeKeyboardLayouts {
  /** 符号页 8 个分类（顺序即分类行顺序）。 */
  static readonly symbolCategories: string[] = IME_SYMBOL_CATEGORIES;

  /**
   * 按层生成键位行：
   * - LETTERS：三行字母（10/9/7，第三行含 shift+退格）+ 底行；
   * - NUMBERS：5 列数字层（含字面数字键 literalDecimal 与小数点标记）；
   * - SYMBOLS：等价于 symbolPage('常用')（三层切换保留）。
   * `enterLabel` 随编辑器 enter action 变化；`composing` 仅拼音组合态生效。
   */
  static rows(
    layer: ImeKeyboardLayer,
    language: ImeTypingLanguage,
    letterCase: ImeLetterCase,
    enterLabel: string,
    composing: boolean = false
  ): ImeKeySpec[][] {
    if (layer === ImeKeyboardLayer.SYMBOLS) return symbolPageRows('常用');
    if (layer === ImeKeyboardLayer.NUMBERS) return numbersRows(enterLabel);
    const rows: ImeKeySpec[][] = lettersRows(letterCase, language, composing);
    rows.push(bottomRow(layer, language, enterLabel));
    return rows;
  }

  /**
   * 符号分类页：按分类取符号（≤3 行，每行 ≤10 键，第三行带 123 切换 + 退格），
   * 末尾追加分类行（← 返回 + 8 个分类图标键）。未知分类回退“常用”默认页。
   */
  static symbolPage(category: string): ImeKeySpec[][] {
    return symbolPageRows(category);
  }
}

/**
 * IME tool catalogue (Android ImeToolbarConfig / ImeToolbarEditor parity).
 *
 * Pure data: the live tool page, the pinned header slots and the toolbar
 * editor all read the same list, so a tool can never be offered in one place
 * and silently hardcoded in another. `panel` names the panel a tool opens,
 * `action` marks the tools that change a preference instead of a panel.
 */
export class ImeToolSpec {
  readonly id: string;
  readonly label: string;
  readonly panel: string;
  readonly action: string;

  constructor(id: string, label: string, panel: string, action: string) {
    this.id = id;
    this.label = label;
    this.panel = panel;
    this.action = action;
  }
}

/** Every tool the keyboard can show. Order here is the default tool-page order. */
export const IME_TOOLS: ImeToolSpec[] = [
  new ImeToolSpec('modes', '键盘选择', '键盘', ''),
  new ImeToolSpec('kaomoji', '表情', '表情', ''),
  new ImeToolSpec('clipboard', '剪贴板', '剪贴板', ''),
  new ImeToolSpec('voice', '语音', '语音', ''),
  new ImeToolSpec('handwriting', '手写找字', '', 'handwriting'),
  new ImeToolSpec('polish', '润色', '润色', ''),
  new ImeToolSpec('translation', '翻译', '翻译', ''),
  new ImeToolSpec('computer', '输入到电脑', '输入到电脑', ''),
  new ImeToolSpec('photo', '拍照输入', '拍照输入', ''),
  new ImeToolSpec('symbols', '常用符号', '符号', ''),
  new ImeToolSpec('numbers', '数字键盘', '数字', ''),
  new ImeToolSpec('numberRow', '数字行', '', 'numberRow'),
  new ImeToolSpec('selectall', '全选', '', 'selectall'),
  new ImeToolSpec('copy', '复制', '', 'copy'),
  new ImeToolSpec('paste', '粘贴', '', 'paste'),
  new ImeToolSpec('sound', '按键音', '', 'sound'),
  new ImeToolSpec('settings', '键盘设置', '', 'settings'),
  new ImeToolSpec('resize', '键盘大小', '键盘大小', ''),
  new ImeToolSpec('customize', '定制工具栏', '定制工具栏', ''),
];

/** Canvas order of the tool page before the user edits it. */
export const IME_TOOL_ORDER: string[] = IME_TOOLS.map((tool: ImeToolSpec) => tool.id);

/**
 * Actions that may sit in the four pinned slots next to the OpenLess button.
 * Android ImeToolbarConfig.labels restricts the same four slots.
 */
export const IME_TOOLBAR_ACTIONS: ImeToolSpec[] = [
  new ImeToolSpec('customize', '工具栏', '定制工具栏', ''),
  new ImeToolSpec('polish', '润色', '润色', ''),
  new ImeToolSpec('translation', '翻译', '翻译', ''),
  new ImeToolSpec('computer', '输入到电脑', '输入到电脑', ''),
  new ImeToolSpec('photo', '拍照输入', '拍照输入', ''),
  new ImeToolSpec('kaomoji', '表情', '表情', ''),
  new ImeToolSpec('clipboard', '剪贴板', '剪贴板', ''),
  new ImeToolSpec('voice', '语音', '语音', ''),
  new ImeToolSpec('symbols', '常用符号', '符号', ''),
  new ImeToolSpec('numbers', '数字键盘', '数字', ''),
  new ImeToolSpec('layout', '键盘选择', '键盘', ''),
  new ImeToolSpec('inputMethods', '切换输入法', '键盘', ''),
  new ImeToolSpec('language', '中 / 英', '', 'language'),
  new ImeToolSpec('resize', '键盘大小', '键盘大小', ''),
  new ImeToolSpec('settings', '键盘设置', '', 'settings'),
];

export const IME_TOOLBAR_SLOTS: number = 4;

// The four visible header entries beside the OpenLess icon: translation, polish,
// connect-to-computer and photo input, matching Android's toolbar intent. The
// expanded tool page still offers every other tool, and 定制工具栏 edits both.
export const IME_TOOLBAR_DEFAULT: string[] = ['polish', 'translation', 'computer', 'photo'];

export function imeTool(id: string): ImeToolSpec {
  for (const tool of IME_TOOLS) {
    if (tool.id === id) return tool;
  }
  for (const tool of IME_TOOLBAR_ACTIONS) {
    if (tool.id === id) return tool;
  }
  return new ImeToolSpec(id, id, '', '');
}

export function imeToolLabel(id: string): string {
  return imeTool(id).label;
}

export function imeToolKnown(id: string): boolean {
  return IME_TOOLS.some((tool: ImeToolSpec) => tool.id === id);
}

export function imeToolbarActionKnown(id: string): boolean {
  return IME_TOOLBAR_ACTIONS.some((tool: ImeToolSpec) => tool.id === id);
}

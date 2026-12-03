import { invokeOrMock } from './shared';

/** Promotes the current chat-panel window to key window so it receives keyboard input. */
export function chatPanelFocusKeyboard(): Promise<void> {
  return invokeOrMock('chat_panel_focus_keyboard', undefined, () => undefined);
}

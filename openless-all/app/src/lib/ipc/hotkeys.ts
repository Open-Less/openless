import type {
  ComboBinding,
  HotkeyCapability,
  HotkeyStatus,
  ShortcutBinding,
  StylePackHotkey,
  WindowsImeStatus,
} from '../types';
import {
  invokeOrMock,
  androidHotkeyStatus,
  androidHotkeyCapability,
  androidWindowsImeStatus,
} from './shared';
import { mockSettings, mockSetSettings } from './mock-data';

export async function getHotkeyStatus(): Promise<HotkeyStatus> {
  return androidHotkeyStatus;
}

export async function getHotkeyCapability(): Promise<HotkeyCapability> {
  return androidHotkeyCapability;
}

export async function getWindowsImeStatus(): Promise<WindowsImeStatus> {
  return androidWindowsImeStatus;
}

export function validateComboHotkey(binding: ComboBinding): Promise<void> {
  return invokeOrMock('validate_combo_hotkey', { binding }, () => undefined);
}

export function setComboHotkey(binding: ComboBinding): Promise<void> {
  return invokeOrMock('set_combo_hotkey', { binding }, () => undefined);
}

export function validateShortcutBinding(binding: ShortcutBinding): Promise<void> {
  return invokeOrMock('validate_shortcut_binding', { binding }, () => undefined);
}

export function setDictationHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_dictation_hotkey', { binding }, () => {
    mockSetSettings({
      ...mockSettings,
      dictationHotkey: binding ?? { primary: '', modifiers: [] },
    });
  });
}

export function setSelectionPolishHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_selection_polish_hotkey', { binding }, () => {
    mockSetSettings({ ...mockSettings, selectionPolishHotkey: binding });
    return undefined;
  });
}

export function setTranslationHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_translation_hotkey', { binding }, () => {
    mockSetSettings({
      ...mockSettings,
      translationHotkey: binding ?? { primary: '', modifiers: [] },
    });
  });
}

export function setSkipAutoStyleHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_skip_auto_style_hotkey', { binding }, () => {
    mockSetSettings({
      ...mockSettings,
      skipAutoStyleHotkey: binding ?? { primary: '', modifiers: [] },
    });
  });
}

export function setSwitchStyleHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_switch_style_hotkey', { binding }, () => undefined);
}

export function setOpenAppHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_open_app_hotkey', { binding }, () => undefined);
}

export function setQuickNoteHotkey(binding: ShortcutBinding | null): Promise<void> {
  return invokeOrMock('set_quick_note_hotkey', { binding }, () => {
    mockSetSettings({ ...mockSettings, quickNoteHotkey: binding });
    return undefined;
  });
}

export function setStylePackHotkeys(hotkeys: StylePackHotkey[]): Promise<void> {
  return invokeOrMock('set_style_pack_hotkeys', { hotkeys }, () => {
    mockSetSettings({ ...mockSettings, stylePackHotkeys: hotkeys });
    return undefined;
  });
}

export function setShortcutRecordingActive(active: boolean, owner?: string): Promise<void> {
  return invokeOrMock(
    'set_shortcut_recording_active',
    owner ? { active, owner } : { active },
    () => undefined,
  );
}

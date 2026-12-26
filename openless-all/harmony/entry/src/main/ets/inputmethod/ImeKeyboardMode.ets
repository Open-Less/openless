import { imeStorage, inputSession as session } from './InputSession'
import { inputMethod } from '@kit.IMEKit'

/** Keyboard modes in the self-drawn mode float (tap on the 键盘 key, long press on 中/英). */
export const IME_MODES: string[] = ['拼音二十六键', '拼音九键', '手写', '五笔键盘', '笔画键盘'];
export const IME_MODE_LABELS: string[] = ['26 键', '9 键', '手写', '五笔', '笔画'];
export const IME_MODE_FULL_LABELS: string[] = ['中文 26 键', '中文九键', '中文手写', '中文五笔', '笔画键盘'];

/** Panel forms in the float's dim bottom strip, mapped to PanelLayout modes. */
export const IME_FORM_IDS: string[] = ['standard', 'split', 'onehand', 'floating'];
export const IME_FORM_LABELS: string[] = ['普通', '拇指', '单手', '悬浮窗'];

/** Persisted default keyboard surfaces (spec G1 #1.7, key `keyboard_surface`). */
export const KEYBOARD_SURFACE_IDS: string[] = ['pinyin26', 'pinyin9', 'stroke'];
export const KEYBOARD_SURFACE_LABELS: string[] = ['中文 26 键', '中文九键', '笔画键盘'];

export function normalizeKeyboardSurface(value: string): string {
  return value === 'pinyin9' || value === 'stroke' ? value : 'pinyin26';
}

/** Panel `keyboard` value for a persisted surface id. */
export function keyboardFromSurface(surface: string): string {
  if (surface === 'pinyin9') return '九键';
  if (surface === 'stroke') return '笔画键盘';
  return '全键';
}

/** Persisted surface id for a mode-switch choice name; '' = not a default surface (手写/五笔/双拼). */
export function surfaceFromModeName(name: string): string {
  if (name === '拼音二十六键') return 'pinyin26';
  if (name === '拼音九键') return 'pinyin9';
  if (name === '笔画键盘') return 'stroke';
  return '';
}

/** Map the live keyboard surface back to its mode id for the ✓ marker. */
export function currentKeyboardModeId(keyboard: string): string {
  if (keyboard === '九键') return '拼音九键';
  if (keyboard === '手写') return '手写';
  if (keyboard === '笔画键盘') return '笔画键盘';
  if (keyboard === '五笔键盘') return '五笔键盘';
  return '拼音二十六键';
}

export interface SystemImeEntry {
  id: string;
  label: string;
  current: boolean;
  property: inputMethod.InputMethodProperty;
}

/** Enabled system input methods for the float's middle section (self-listed, no picker sheet). */
export async function loadSystemImes(): Promise<SystemImeEntry[]> {
  try {
    const setting = inputMethod.getSetting();
    const list = await setting.getInputMethods(true);
    let currentId = '';
    try { currentId = inputMethod.getCurrentInputMethod().id; } catch (_) {}
    const entries: SystemImeEntry[] = [];
    for (const property of list) {
      const label = property.label && property.label.length > 0 ? property.label : property.name;
      if (label.length === 0) continue;
      entries.push({ id: property.id, label: label, current: property.id === currentId, property: property });
    }
    return entries;
  } catch (_) {
    return [];
  }
}

/** Switch to another enabled system IME; the caller must be the current IME (API contract). */
export function switchToSystemIme(entry: SystemImeEntry): Promise<boolean> {
  return inputMethod.switchInputMethod(entry.property);
}

export interface KeyboardModeOutcome {
  keyboard: string;
  notice: string;
}

/**
 * One authority for switching the key surface. The tool page and the language
 * cap's long-press menu both call this.
 *
 * HM-Fix-5: the experimental "事务输入" grey switch must never block ordinary
 * typing. 五笔/双拼/手写/笔画/九键 all switch freely in a normal text field;
 * the live-actor scheme sync (selectActorScheme / selectNinePinyin /
 * selectFullPinyin) only runs when the live engine is actually running, and
 * even then a refused scheme save no longer blocks the surface switch — the
 * keyboard the user picked is shown regardless (the actor config simply
 * keeps its previous value until the next successful save). An empty
 * `keyboard` is no longer produced by this guard; it stays in the outcome
 * shape only for source compatibility with existing callers.
 */
export function switchKeyboardMode(name: string, live: boolean, actorEnabled: boolean, zh: boolean): KeyboardModeOutcome {
  const scheme = name === '五笔键盘' || name === '双拼键盘';
  const nine = name === '拼音九键';
  if (live && (scheme || nine || name === '拼音二十六键')) {
    // Live-engine scheme sync only; a refusal (unsaved draft / pending
    // settings write) must not strand the user on the old surface.
    if (scheme) session.selectActorScheme(name === '五笔键盘');
    else if (nine) session.selectNinePinyin();
    else session.selectFullPinyin();
  }
  if (!zh) session.toggleLanguage();
  const keyboard = nine ? '九键' : name === '五笔键盘' ? '五笔键盘' :
    name === '手写' || name === '笔画键盘' ? name : '全键';
  // An explicit in-keyboard surface choice becomes the persisted default, so
  // the next editor focus restores it (spec G1 #1.7). 手写/五笔 are transient
  // transaction surfaces and never overwrite the default.
  const surface = surfaceFromModeName(name);
  if (surface) session.setKeyboardSurface(surface);
  return { keyboard: keyboard, notice: '' };
}

/** Route a failed switch to the keyboard panel, which owns the notice line. */
export function reportModeNotice(notice: string): void {
  imeStorage.setOrCreate('keyboardNotice', notice);
}

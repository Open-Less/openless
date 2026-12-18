import { imeStorage, inputSession as session } from './InputSession'

/** Keyboard modes offered by the long-press menu on the 中 / 英 cap. */
export const IME_MODES: string[] = ['拼音二十六键', '拼音九键', '手写', '五笔键盘', '笔画键盘'];
export const IME_MODE_LABELS: string[] = ['26 键', '9 键', '手写', '五笔', '笔画'];

export interface KeyboardModeOutcome {
  keyboard: string;
  notice: string;
}

/**
 * One authority for switching the key surface. The tool page and the language
 * cap's long-press menu both call this, so the transaction-input requirement for
 * 五笔/双拼 and the "confirm the draft first" guard cannot diverge between the
 * two entry points. An empty `keyboard` means nothing was switched: the caller
 * shows `notice` instead of pretending the mode changed.
 */
export function switchKeyboardMode(name: string, live: boolean, actorEnabled: boolean, zh: boolean): KeyboardModeOutcome {
  const scheme = name === '五笔键盘' || name === '双拼键盘';
  if (scheme && !live) {
    return { keyboard: '', notice: '五笔和双拼需在设置中启用事务输入，并在普通文本框使用' };
  }
  const nine = name === '拼音九键';
  if (scheme || (actorEnabled && (nine || name === '拼音二十六键'))) {
    const accepted = scheme ? session.selectActorScheme(name === '五笔键盘') :
      nine ? session.selectNinePinyin() : session.selectFullPinyin();
    if (!accepted) return { keyboard: '', notice: imeStorage.get<string>('status') || '请先确认草稿，再切换键盘' };
  }
  if (!zh) session.toggleLanguage();
  const keyboard = nine ? '九键' : name === '手写' || name === '笔画键盘' ? name : '全键';
  return { keyboard: keyboard, notice: '' };
}

/** Route a failed switch to the keyboard panel, which owns the notice line. */
export function reportModeNotice(notice: string): void {
  imeStorage.setOrCreate('keyboardNotice', notice);
}

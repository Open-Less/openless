import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';
import { KeyCode } from '@kit.InputKit';
import { Store } from './Store';

export interface ShortcutPreferences {
  dictation: number;
  capsule: number;
  tabs: number;
}

/** Device-local bindings. The fixed alternatives are disjoint and avoid typing keys. */
export class PcShortcuts {
  static readonly DICTATION_LABELS: string[] = ['F8', 'F9', '关闭'];
  static readonly CAPSULE_LABELS: string[] = ['F6', 'F7', '关闭'];
  static readonly TAB_LABELS: string[] = ['Ctrl/Meta', 'Ctrl', 'Meta', '关闭'];
  private static readonly DICTATION_KEYS: number[] = [KeyCode.KEYCODE_F8, KeyCode.KEYCODE_F9];
  private static readonly CAPSULE_KEYS: number[] = [KeyCode.KEYCODE_F6, KeyCode.KEYCODE_F7];
  private static readonly TAB_KEYS: number[] = [KeyCode.KEYCODE_1, KeyCode.KEYCODE_2, KeyCode.KEYCODE_3,
    KeyCode.KEYCODE_4, KeyCode.KEYCODE_5];
  private static readonly STORE_NAME: string = 'main_app_shortcuts';
  private static readonly KEY: string = 'bindings';

  static defaults(): ShortcutPreferences {
    return { dictation: 0, capsule: 0, tabs: 0 };
  }

  static current(): ShortcutPreferences {
    return AppStorage.get<ShortcutPreferences>('pcShortcutSettings') ?? PcShortcuts.defaults();
  }

  private static validIndex(index: number, length: number): number {
    return Number.isInteger(index) && index >= 0 && index < length ? index : 0;
  }

  static async load(context: common.UIAbilityContext): Promise<void> {
    const store: preferences.Preferences = await preferences.getPreferences(context, { name: PcShortcuts.STORE_NAME });
    const raw = await store.get(PcShortcuts.KEY, '');
    if (typeof raw !== 'string' || raw.length === 0) return;
    const saved: ShortcutPreferences = JSON.parse(raw) as ShortcutPreferences;
    if (saved === null || typeof saved !== 'object') return;
    const next: ShortcutPreferences = {
      dictation: PcShortcuts.validIndex(saved.dictation, PcShortcuts.DICTATION_LABELS.length),
      capsule: PcShortcuts.validIndex(saved.capsule, PcShortcuts.CAPSULE_LABELS.length),
      tabs: PcShortcuts.validIndex(saved.tabs, PcShortcuts.TAB_LABELS.length)
    };
    Store.put<ShortcutPreferences>('pcShortcutSettings', next);
  }

  static async save(context: common.UIAbilityContext, value: ShortcutPreferences): Promise<void> {
    const store: preferences.Preferences = await preferences.getPreferences(context, { name: PcShortcuts.STORE_NAME });
    await store.put(PcShortcuts.KEY, JSON.stringify(value));
    await store.flush();
    Store.put<ShortcutPreferences>('pcShortcutSettings', value);
  }

  /** -1 = unhandled, 0..4 = primary tab, 5 = dictation, 6 = capsule. */
  static match(event: KeyEvent, bindings: ShortcutPreferences): number {
    let ctrl: boolean = false;
    try {
      // Do not steal Alt/Shift variants (or AltGr) from text inputs.
      if (event.getModifierKeyState !== undefined) {
        if (event.getModifierKeyState(['Alt']) || event.getModifierKeyState(['Shift'])) return -1;
        ctrl = event.getModifierKeyState(['Ctrl']);
      }
    } catch (error) {
      return -1;
    }
    const meta: boolean = event.metaKey === 1;
    if ((!ctrl && !meta) || (ctrl && meta)) return -1;
    if (event.keyCode === PcShortcuts.DICTATION_KEYS[bindings.dictation]) return 5;
    if (event.keyCode === PcShortcuts.CAPSULE_KEYS[bindings.capsule]) return 6;
    if (bindings.tabs === 0 || (bindings.tabs === 1 && ctrl) || (bindings.tabs === 2 && meta)) {
      return PcShortcuts.TAB_KEYS.indexOf(event.keyCode);
    }
    return -1;
  }
}

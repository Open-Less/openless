import type { TFunction } from 'i18next';
import type { UserPreferences } from '../../api/contracts';
import {
  defaultSelectionPolishShortcut,
  formatComboLabel,
  getHotkeyUsageHint,
} from '../../lib/hotkey';
import type { TutorialLabels } from './tutorialManifest';

type TutorialPrefs = Pick<
  UserPreferences,
  'dictationHotkey' | 'hotkey' | 'selectionPolishHotkey'
>;

/** Tutorials describe the user's real bindings; Fn is the fallback before preferences load. */
export function buildTutorialLabels(prefs: TutorialPrefs | null | undefined, t: TFunction): TutorialLabels {
  return {
    dictationKey: prefs?.dictationHotkey?.primary ? formatComboLabel(prefs.dictationHotkey) : 'Fn',
    usageHint: prefs ? getHotkeyUsageHint(prefs.hotkey, undefined, prefs.dictationHotkey) : '',
    selectionKey: !prefs
      ? formatComboLabel(defaultSelectionPolishShortcut())
      : prefs.selectionPolishHotkey
        ? formatComboLabel(prefs.selectionPolishHotkey)
        : null,
    stylePath: `${t('nav.group.style')} → ${t('appStyles.title')}`,
  };
}

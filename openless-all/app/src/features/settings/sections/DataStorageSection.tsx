import { TextField } from '../../../ui/controls/TextField';
// Retention, cleanup, and storage settings for history and context data.

import { useTranslation } from 'react-i18next';
import { useHotkeySettings } from '../../../data/preferences';
import { Card } from '../../../ui/layout/Card';
import { SettingsRowsSkeleton } from '../../../ui/feedback/LoadingSkeleton';
import { SettingRow } from '../../../ui/controls/SettingRow';
import { SectionTitle } from '../../../ui/layout/SectionTitle';

// Range limits: retention 0-365 days, context window 0-60 minutes (larger values are meaningless
// for real conversation scenarios and just burn tokens).
const clamp = (n: number, min: number, max: number) => Math.max(min, Math.min(max, n));

export function DataStorageSection() {
  const { t } = useTranslation();
  const { prefs, updatePrefs: savePrefs } = useHotkeySettings();

  if (!prefs) {
    return (
      <Card>
        <SettingsRowsSkeleton rows={3} label={t('common.loading')} />
      </Card>
    );
  }

  // Empty string rolls back to the default.
  const onHistoryRetentionChange = (raw: string) => {
    const parsed = raw === '' ? 0 : Number.parseInt(raw, 10);
    if (Number.isNaN(parsed)) return;
    void savePrefs({ ...prefs, historyRetentionDays: clamp(parsed, 0, 365) });
  };
  const onPolishContextWindowChange = (raw: string) => {
    const parsed = raw === '' ? 0 : Number.parseInt(raw, 10);
    if (Number.isNaN(parsed)) return;
    void savePrefs({ ...prefs, polishContextWindowMinutes: clamp(parsed, 0, 60) });
  };
  // History cap 200 is the current HISTORY_CAP (persistence.rs:32); the lower bound of 5 keeps a
  // user-entered 0 from wiping everything as soon as one entry is written; empty string means
  // unlimited, falling back to null → the backend applies its 200 default.
  const onHistoryMaxEntriesChange = (raw: string) => {
    const trimmed = raw.trim();
    if (trimmed === '') {
      void savePrefs({ ...prefs, historyMaxEntries: null });
      return;
    }
    const parsed = Number.parseInt(trimmed, 10);
    if (Number.isNaN(parsed)) return;
    void savePrefs({ ...prefs, historyMaxEntries: clamp(parsed, 5, 200) });
  };

  return (
    <Card>
      <SectionTitle>{t('settings.dataStorage.title')}</SectionTitle>
      <SettingRow label={t('settings.recording.historyRetentionLabel')}>
        <TextField
          type="number"
          min={0}
          max={365}
          value={prefs.historyRetentionDays}
          onChange={(e) => onHistoryRetentionChange(e.target.value)}
          style={{ width: 80, textAlign: 'right' }}
        />
      </SettingRow>
      <SettingRow label={t('settings.recording.historyMaxEntriesLabel')}>
        <TextField
          type="number"
          min={5}
          max={200}
          placeholder="200"
          value={prefs.historyMaxEntries ?? ''}
          onChange={(e) => onHistoryMaxEntriesChange(e.target.value)}
          style={{ width: 80, textAlign: 'right' }}
        />
      </SettingRow>
      <SettingRow label={t('settings.recording.polishContextWindowLabel')}>
        <TextField
          type="number"
          min={0}
          max={60}
          value={prefs.polishContextWindowMinutes}
          onChange={(e) => onPolishContextWindowChange(e.target.value)}
          style={{ width: 80, textAlign: 'right' }}
        />
      </SettingRow>
    </Card>
  );
}

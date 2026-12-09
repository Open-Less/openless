import { TextField } from '../../../ui/controls/TextField';

import { useTranslation } from 'react-i18next';
import { useHotkeySettings } from '../../../data/preferences';
import { Card } from '../../../ui/layout/Card';
import { SettingsRowsSkeleton } from '../../../ui/feedback/LoadingSkeleton';
import { SettingRow, Toggle } from '../../../ui/controls/SettingRow';
import { Button } from '../../../ui/controls/Button';
import { SectionTitle } from '../../../ui/layout/SectionTitle';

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

  const onHistoryRetentionChange = (raw: string) => {
    const parsed = raw === '' ? 0 : Number.parseInt(raw, 10);
    if (Number.isNaN(parsed)) return;
    void savePrefs({ ...prefs, historyRetentionDays: clamp(parsed, 0, 365) });
  };
  const onPolishContextWindowChange = (raw: string) => {
    const parsed = raw === '' ? 0 : Number.parseInt(raw, 10);
    if (Number.isNaN(parsed)) return;
    void savePrefs({ ...prefs, polishContextWindowMinutes: clamp(parsed, 0, 180) });
  };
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
      <SettingRow
        label={t('settings.recording.polishContextWindowLabel')}
        desc={t('settings.recording.polishContextWindowDesc')}
      >
        <TextField
          type="number"
          min={0}
          max={180}
          value={prefs.polishContextWindowMinutes}
          onChange={(e) => onPolishContextWindowChange(e.target.value)}
          style={{ width: 80, textAlign: 'right' }}
        />
      </SettingRow>
      <SettingRow
        label={t('settings.recording.polishContextMaxTurnsLabel')}
        desc={t('settings.recording.polishContextMaxTurnsDesc')}
      >
        <TextField
          aria-label={t('settings.recording.polishContextMaxTurnsLabel')}
          type="number"
          min={0}
          max={100}
          step={1}
          value={prefs.polishContextMaxTurns ?? 2}
          onChange={(e) => {
            const input = e.target.value;
            const value = Number(input);
            if (input !== '' && Number.isInteger(value)) {
              void savePrefs({ ...prefs, polishContextMaxTurns: clamp(value, 0, 100) });
            }
          }}
          style={{ width: 80, textAlign: 'right' }}
        />
        {[2, 10, 20, 30, 40].map((value) => (
          <Button
            size="sm"
            key={value}
            variant={(prefs.polishContextMaxTurns ?? 2) === value ? 'blue' : 'ghost'}
            onClick={() => void savePrefs({ ...prefs, polishContextMaxTurns: value })}
          >
            {value}
          </Button>
        ))}
      </SettingRow>
      <SettingRow
        label={t('settings.recording.multimodalHistoryLabel')}
        desc={t('settings.recording.multimodalHistoryDesc')}
      >
        <Toggle
          on={prefs.multimodalHistoryEnabled ?? false}
          onToggle={(value) => void savePrefs({ ...prefs, multimodalHistoryEnabled: value })}
        />
      </SettingRow>
    </Card>
  );
}

import type { PlatformCapabilities } from '../../api/contracts';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { openVoiceEditWindow } from '../../api/voice-edit';
import { getPlatformCapabilities } from '../../runtime/platform';
import { useHotkeySettings } from '../../data/preferences';
import { Card } from '../../ui/layout/Card';
import { SectionTitle } from '../../ui/layout/SectionTitle';
import { SettingRow, Toggle } from '../../ui/controls/SettingRow';
import { Button } from '../../ui/controls/Button';

export function SelectionWorkspaceSection() {
  const { t } = useTranslation();
  const { prefs, updatePrefs } = useHotkeySettings();
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilities | null>(null);

  const [openPanelBusy, setOpenPanelBusy] = useState(false);
  const [openPanelError, setOpenPanelError] = useState('');

  const openPanel = async () => {
    if (openPanelBusy) return;
    setOpenPanelBusy(true);
    setOpenPanelError('');
    try {
      await openVoiceEditWindow();
    } catch (error) {
      setOpenPanelError(error instanceof Error ? error.message : String(error));
    } finally {
      setOpenPanelBusy(false);
    }
  };

  useEffect(() => {
    void getPlatformCapabilities().then((caps) => {
      setPlatformCaps(caps);
    });
  }, []);

  if (!prefs || !platformCaps?.supportsVoiceEdit) return null;

  return (
    <div>
      <Card>
        <SectionTitle hint={t('settings.selectionWorkspace.hint')}>
          {t('settings.selectionWorkspace.title')}
        </SectionTitle>

        <SettingRow label={t('voiceEdit.title')} desc={t('voiceEdit.description')}>
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>
            <Toggle
              on={prefs.voiceEditEnabled}
              disabled={openPanelBusy}
              onToggle={(next) =>
                void updatePrefs((current) => ({ ...current, voiceEditEnabled: next }))
              }
            />
            <Button
              variant="secondary"
              size="sm"
              disabled={!prefs.voiceEditEnabled || openPanelBusy}
              aria-busy={openPanelBusy}
              onClick={() => void openPanel()}
            >
              {openPanelBusy ? t('common.loading') : t('voiceEdit.openPanel')}
            </Button>
            {openPanelError ? (
              <div role="alert" style={{ flexBasis: '100%', fontSize: 11, color: 'var(--ol-err)' }}>
                {t('common.operationFailed')}: {openPanelError}
              </div>
            ) : null}
          </div>
        </SettingRow>
      </Card>
    </div>
  );
}

// General → Selection Assistant: merges selection polish and selection voice editing so users don't confuse the two jobs.

import type { PlatformCapabilities } from '../../api/contracts';
import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { ShortcutRecorder } from '../../components/ShortcutRecorder';
import { defaultSelectionPolishShortcut, getHotkeyStartStopLabel } from '../../lib/hotkey';
import { openVoiceEditWindow } from '../../api/voice-edit';
import { getLinuxTextAccessStatus } from '../../api/permissions';
import { setSelectionPolishHotkey } from '../../api/hotkeys';
import { listenHostEvent } from '../../lib/hostEventBus';
import { getPlatformCapabilities } from '../../runtime/platform';
import { useHotkeySettings } from '../../data/preferences';
import { Card } from '../../ui/layout/Card';
import { SectionTitle } from '../../ui/layout/SectionTitle';
import { SettingRow, Toggle } from '../../ui/controls/SettingRow';
import { SelectionWorkspaceExtraControlsDialog } from './SelectionWorkspaceExtraControlsDialog';

export function SelectionWorkspaceSection({ showShortcut = true }: { showShortcut?: boolean }) {
  const { t } = useTranslation();
  const { prefs, capability, refresh, updatePrefs } = useHotkeySettings();
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilities | null>(null);
  const [extraControlsOpen, setExtraControlsOpen] = useState(false);
  const [voiceEditNotice, setVoiceEditNotice] = useState('');
  const [fullField, setFullField] = useState(false);
  const [openPanelBusy, setOpenPanelBusy] = useState(false);
  const [openPanelError, setOpenPanelError] = useState('');

  const openPanel = async () => {
    if (openPanelBusy) return;
    setOpenPanelBusy(true);
    setOpenPanelError('');
    try {
      const access = platformCaps?.linuxHost ? await getLinuxTextAccessStatus() : null;
      if (access) setFullField(access.enabled);
      await openVoiceEditWindow();
      setVoiceEditNotice(platformCaps?.linuxHost && !access?.enabled ? t('voiceEditLinuxHint') : '');
    } catch (error) {
      setOpenPanelError(error instanceof Error ? error.message : String(error));
    } finally {
      setOpenPanelBusy(false);
    }
  };

  useEffect(() => {
    void getPlatformCapabilities().then((caps) => {
      setPlatformCaps(caps);
      if (caps.linuxHost) void getLinuxTextAccessStatus().then((status) => setFullField(status.enabled)).catch(() => {});
    });
  }, []);

  useEffect(() => {
    if (!platformCaps?.linuxHost) return;
    const show = listenHostEvent('voice-edit:show', () => setVoiceEditNotice(''));
    const error = listenHostEvent('voice-edit:error', (message) => setOpenPanelError(String(message)));
    return () => { show(); error(); };
  }, [platformCaps?.linuxHost]);

  if (
    !prefs ||
    !capability ||
    (!platformCaps?.supportsDesktopHotkey && !platformCaps?.supportsVoiceEdit)
  )
    return null;

  const recordingLabel = getHotkeyStartStopLabel(
    prefs.hotkey,
    prefs.customComboHotkey,
    prefs.dictationHotkey,
  );
  const autoIntent = prefs.selectionVoiceIntentMode === 'auto';
  const keywordsText = prefs.selectionVoiceEditKeywords.join('\n');
  const showDesktop = platformCaps.supportsDesktopHotkey;
  const showVoice = platformCaps.supportsVoiceEdit;
  const voiceEnabled = prefs.selectionVoiceEnabled;
  const editPlanFormat = prefs.selectionVoiceEditPlanFormat ?? 'xml';
  const editSystemPrompt = prefs.selectionVoiceEditSystemPrompt ?? '';
  return (
    <Card>
      <SectionTitle hint={t('settings.selectionWorkspace.hint')}>
        {t('settings.selectionWorkspace.title')}
      </SectionTitle>

      {showVoice && (
        <SettingRow label={t('voiceEdit.title')} desc={t('voiceEdit.description')}>
          <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>
            <Toggle
              on={prefs.voiceEditEnabled}
              onToggle={(next) =>
                void updatePrefs((current) => ({ ...current, voiceEditEnabled: next }))
              }
            />
            <button
              type="button"
              disabled={!prefs.voiceEditEnabled || openPanelBusy || (platformCaps.linuxHost && !fullField && !prefs.selectionPolishHotkey)}
              aria-busy={openPanelBusy}
              onClick={() => void openPanel()}
              style={{
                background: 'transparent',
                border: '0.5px solid var(--ol-line)',
                color: 'var(--ol-ink-3)',
                borderRadius: 'var(--ol-r-sm)',
                padding: '6px 10px',
                fontFamily: 'inherit',
                fontSize: 12,
                cursor: prefs.voiceEditEnabled ? 'pointer' : 'not-allowed',
                opacity: prefs.voiceEditEnabled ? 1 : 0.5,
              }}
            >
              {openPanelBusy ? t('common.loading') : platformCaps.linuxHost && !fullField ? t('voiceEditLinuxArm') : t('voiceEdit.openPanel')}
            </button>
            {voiceEditNotice && <span role="status">{voiceEditNotice}</span>}
            {openPanelError ? (
              <div role="alert" style={{ flexBasis: '100%', fontSize: 11, color: 'var(--ol-err)' }}>
                {t('common.operationFailed')}: {openPanelError}
              </div>
            ) : null}
          </div>
        </SettingRow>
      )}
      {showDesktop && showShortcut && (
        <SettingRow
          label={t('settings.selectionWorkspace.polishHotkey')}
          desc={t('settings.selectionWorkspace.polishHotkeyDesc')}
        >
          <ShortcutRecorder
            value={prefs.selectionPolishHotkey}
            onSave={async (binding) => {
              await setSelectionPolishHotkey(binding);
              await refresh();
            }}
            onDisable={async () => {
              await setSelectionPolishHotkey(null);
              await refresh();
            }}
            onReset={async () => {
              await setSelectionPolishHotkey(defaultSelectionPolishShortcut());
              await refresh();
            }}
          />
        </SettingRow>
      )}
      {showVoice && (
        <>
          <SettingRow
            label={t('settings.selectionWorkspace.voiceEnable')}
            desc={t('settings.selectionWorkspace.voiceEnableDesc', { recordingLabel })}
          >
            <Toggle
              on={voiceEnabled}
              onToggle={(next) =>
                void updatePrefs((current) => ({ ...current, selectionVoiceEnabled: next }))
              }
            />
          </SettingRow>
          {voiceEnabled && (
            <>
              <SettingRow
                label={t('settings.selectionWorkspace.extraControls')}
                desc={t('settings.selectionWorkspace.extraControlsDesc')}
              >
                <button
                  type="button"
                  onClick={() => setExtraControlsOpen(true)}
                  aria-haspopup="dialog"
                  style={{
                    border: '0.5px solid var(--ol-line-strong)',
                    borderRadius: 'var(--ol-control-radius)',
                    background: 'var(--ol-control-solid)',
                    color: 'var(--ol-ink-2)',
                    padding: '7px 12px',
                    fontSize: 12,
                    fontFamily: 'inherit',
                    cursor: 'pointer',
                  }}
                >
                  {t('settings.selectionWorkspace.openExtraControls')}
                </button>
              </SettingRow>
            </>
          )}
        </>
      )}
      <SelectionWorkspaceExtraControlsDialog
        open={extraControlsOpen}
        autoIntent={autoIntent}
        keywordsText={keywordsText}
        editPlanFormat={editPlanFormat}
        editSystemPrompt={editSystemPrompt}
        updatePrefs={updatePrefs}
        onClose={() => setExtraControlsOpen(false)}
      />
    </Card>
  );
}

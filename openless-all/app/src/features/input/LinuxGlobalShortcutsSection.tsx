import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  getLinuxGlobalShortcutsStatus,
  enableLinuxGlobalShortcuts,
  disableLinuxGlobalShortcuts,
  type LinuxGlobalShortcutsStatus,
} from '../../api/permissions';
import { Icon } from '../../components/Icon';
import { Button } from '../../ui/controls/Button';
import { Pill } from '../../ui/controls/Pill';
import { SettingRow } from '../../ui/controls/SettingRow';
import { useInteraction } from '../../ui/overlays/InteractionProvider';

export function LinuxGlobalShortcutsSection() {
  const { i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const { notify } = useInteraction('linux-global-shortcuts');
  const [status, setStatus] = useState<LinuxGlobalShortcutsStatus | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    void getLinuxGlobalShortcutsStatus()
      .then((value) => {
        if (active) setStatus(value);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const enabled = Boolean(status?.enabled);
  const desc = status?.error
    ? status.error
    : zh
      ? 'Wayland 桌面全局快捷键授权；已授权动作自动接管，不会与 Fcitx5 重复触发'
      : 'Wayland desktop global shortcut authorization; replaces Fcitx5 for authorized actions without double-triggering';

  return (
    <SettingRow label={zh ? '桌面全局快捷键' : 'Desktop global shortcuts'} desc={desc}>
      <div style={{ display: 'flex', alignItems: 'center', justifyContent: 'flex-end', gap: 8, flexWrap: 'wrap' }}>
        <Pill tone={enabled ? 'ok' : 'outline'}>
          {enabled && <Icon name="check" size={11} />}
          {enabled
            ? zh
              ? `已授权 (${status?.shortcuts.length ?? 0})`
              : `Authorized (${status?.shortcuts.length ?? 0})`
            : zh
              ? '未启用'
              : 'Not enabled'}
        </Pill>
        {enabled ? (
          <Button
            variant="ghost"
            size="sm"
            disabled={!status || busy}
            onClick={() => {
              setBusy(true);
              void disableLinuxGlobalShortcuts()
                .then(setStatus)
                .catch((error) => notify({ state: 'failed', message: String(error) }))
                .finally(() => setBusy(false));
            }}
          >
            {zh ? '停用' : 'Disable'}
          </Button>
        ) : (
          <Button
            variant="ghost"
            size="sm"
            disabled={!status || busy}
            onClick={() => {
              setBusy(true);
              void enableLinuxGlobalShortcuts()
                .then(setStatus)
                .catch((error) => notify({ state: 'failed', message: String(error) }))
                .finally(() => setBusy(false));
            }}
          >
            {zh ? '授权' : 'Authorize'}
          </Button>
        )}
      </div>
    </SettingRow>
  );
}

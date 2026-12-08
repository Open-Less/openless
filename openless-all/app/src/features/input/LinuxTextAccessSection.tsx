import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  getLinuxTextAccessStatus,
  enableLinuxTextAccess,
  disableLinuxTextAccess,
  type LinuxTextAccessStatus,
} from '../../api/permissions';
import { Icon } from '../../components/Icon';
import { LinuxPortalInputSection } from './LinuxPortalInputSection';
import { Button } from '../../ui/controls/Button';
import { Pill } from '../../ui/controls/Pill';
import { SettingRow } from '../../ui/controls/SettingRow';
import { useInteraction } from '../../ui/overlays/InteractionProvider';

export function LinuxTextAccessSection() {
  const { i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const { notify } = useInteraction('linux-text-access');
  const [status, setStatus] = useState<LinuxTextAccessStatus | null>(null);
  const [busy, setBusy] = useState(false);

  useEffect(() => {
    let active = true;
    void getLinuxTextAccessStatus()
      .then((value) => {
        if (active) setStatus(value);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);

  const enabled = Boolean(status?.enabled);

  return (
    <>
      <SettingRow
        label={zh ? '辅助功能文本目标' : 'Accessibility text targets'}
        desc={
          zh
            ? '非 Fcitx5 文本框的插入与全字段语音编辑（启动时自动接入，排除密码框）'
            : 'Fallback insertion and full-field voice editing outside Fcitx5 (auto-enabled on startup; password fields excluded)'
        }
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'flex-end',
            gap: 8,
            flexWrap: 'wrap',
          }}
        >
          <Pill tone={enabled ? 'ok' : 'outline'}>
            {enabled && <Icon name="check" size={11} />}
            {enabled ? (zh ? '已启用' : 'Enabled') : zh ? '未启用' : 'Not enabled'}
          </Pill>
          <Button
            variant="ghost"
            size="sm"
            disabled={busy || !status}
            onClick={() => {
              setBusy(true);
              void (enabled ? disableLinuxTextAccess() : enableLinuxTextAccess())
                .then(setStatus)
                .catch((error) => notify({ state: 'failed', message: String(error) }))
                .finally(() => setBusy(false));
            }}
          >
            {enabled ? (zh ? '停用' : 'Disable') : zh ? '启用' : 'Enable'}
          </Button>
        </div>
      </SettingRow>
      <LinuxPortalInputSection />
    </>
  );
}

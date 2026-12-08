import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  getLinuxIBusStatus,
  enableLinuxIBus,
  disableLinuxIBus,
  getLinuxRemoteDesktopStatus,
  enableLinuxRemoteDesktop,
  disableLinuxRemoteDesktop,
  type LinuxIBusStatus,
  type LinuxRemoteDesktopStatus,
} from '../../api/permissions';
import { Button } from '../../ui/controls/Button';
import { Pill } from '../../ui/controls/Pill';
import { SettingRow } from '../../ui/controls/SettingRow';
import { useInteraction } from '../../ui/overlays/InteractionProvider';

/** Mount reads cached status only. Consent/registration requires a button press. */
export function LinuxPortalInputSection() {
  const { i18n } = useTranslation();
  const zh = i18n.language.startsWith('zh');
  const { notify } = useInteraction('linux-compat-input');
  const [ibus, setIBus] = useState<LinuxIBusStatus | null>(null);
  const [remote, setRemote] = useState<LinuxRemoteDesktopStatus | null>(null);
  const [busy, setBusy] = useState(false);
  useEffect(() => {
    let active = true;
    void getLinuxIBusStatus()
      .then((value) => {
        if (active) setIBus(value);
      })
      .catch(() => {});
    void getLinuxRemoteDesktopStatus()
      .then((value) => {
        if (active) setRemote(value);
      })
      .catch(() => {});
    return () => {
      active = false;
    };
  }, []);
  async function run(action: () => Promise<unknown>) {
    setBusy(true);
    try {
      await action();
    } catch (error) {
      notify({ state: 'failed', message: String(error) });
    } finally {
      await Promise.all([
        getLinuxIBusStatus()
          .then(setIBus)
          .catch(() => {}),
        getLinuxRemoteDesktopStatus()
          .then(setRemote)
          .catch(() => {}),
      ]);
      setBusy(false);
    }
  }
  return (
    <>
      <SettingRow
        label={zh ? 'IBus 输入引擎' : 'IBus input engine'}
        desc={
          zh
            ? '显式注册后需手动选择 OpenLess；不会切换默认输入法。只提交到本引擎验证的非敏感输入框。'
            : 'Register, then select OpenLess manually in IBus. Never switches the default IME; commits require a verified non-sensitive context owned by this engine.'
        }
      >
        <Pill tone={ibus?.selected ? 'ok' : 'outline'}>
          {ibus?.selected
            ? zh
              ? '目标已验证'
              : 'Verified target'
            : ibus?.registered
              ? zh
                ? '已注册，等待目标'
                : 'Registered; awaiting target'
              : zh
                ? '未注册'
                : 'Not registered'}
        </Pill>
        <Button
          variant="ghost"
          size="sm"
          disabled={busy || !ibus}
          onClick={() => void run(ibus?.registered ? disableLinuxIBus : enableLinuxIBus)}
        >
          {ibus?.registered ? (zh ? '停用' : 'Disable') : zh ? '注册引擎' : 'Register engine'}
        </Button>
      </SettingRow>
      <SettingRow
        label={zh ? 'Portal 键盘授权' : 'Portal keyboard access'}
        desc={
          zh
            ? '仅手动授权，不循环弹窗；仍需可验证的 AT-SPI 文本目标。恢复令牌只保存到安全凭据库，请先解锁凭据库。'
            : 'Explicit consent only; still requires a verified AT-SPI text target. Restore tokens use secure credential storage only. Unlock the vault first to persist a grant.'
        }
      >
        <Pill tone={remote?.enabled ? 'ok' : 'outline'}>
          {remote?.enabled
            ? zh
              ? '会话已授权'
              : 'Session authorized'
            : zh
              ? '未授权'
              : 'Not authorized'}
        </Pill>
        {remote?.enabled && !remote.restoreTokenStored && (
          <Pill tone="outline">{zh ? '令牌未持久保存' : 'Grant not persisted'}</Pill>
        )}
        <Button
          variant="ghost"
          size="sm"
          disabled={busy || !remote || remote.enabled}
          onClick={() => void run(enableLinuxRemoteDesktop)}
        >
          {zh ? '授权键盘' : 'Authorize keyboard'}
        </Button>
        <Button
          variant="ghost"
          size="sm"
          disabled={busy || !remote}
          onClick={() => void run(disableLinuxRemoteDesktop)}
        >
          {zh ? '停用并忘记授权' : 'Disable and forget grant'}
        </Button>
      </SettingRow>
    </>
  );
}

import { useEffect, useRef, useState, type CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { AndroidPermissionsPanel } from '@android/components/AndroidPermissionsPanel';
import { Icon } from '../../components/Icon';
import {
  checkAccessibilityPermission,
  checkMicrophonePermission,
  openSystemSettings,
  requestAccessibilityPermission,
  requestMicrophonePermission,
  resetAccessibilityPermissionAndRestartApp,
} from '../../api/permissions';
import { checkNetwork } from '../../api/input';
import type { NetworkCheckResult } from '../../api/input';
import { emitSaved } from '../../lib/savedEvent';
import { getPlatformCapabilities } from '../../runtime/platform';
import { useLayoutStack, useConservativeLayout } from '../../lib/useMobileLayout';
import {
  checkAndroidMicrophoneAccess,
  requestAndroidMicrophoneAccess,
} from '@android/lib/androidMicrophonePermission';
import type { PermissionStatus, PlatformCapabilities } from '../../api/contracts';
import { useHotkeySettings } from '../../data/preferences';
import { Button as Btn } from '../../ui/controls/Button';
import { Card } from '../../ui/layout/Card';
import { HeadingText } from '../../ui/layout/HeadingText';
import { Pill } from '../../ui/controls/Pill';
import { SettingRow } from '../../ui/controls/SettingRow';

const ANDROID_SETUP_WIZARD_COMPLETE_KEY = 'openless.androidSetupWizardComplete';

export function PermissionsSection() {
  const { t } = useTranslation();
  const active = useRef(false);
  const pendingPermissions = useRef<Promise<void> | null>(null);
  const recheckOnReturn = useRef(false);
  const [accessibility, setAccessibility] = useState<PermissionStatus | 'loading'>('loading');
  const [microphone, setMicrophone] = useState<PermissionStatus | 'loading'>('loading');
  const [network, setNetwork] = useState<NetworkCheckResult | null>(null);
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilities | null>(null);
  const { capability } = useHotkeySettings();
  const baseLayoutStack = useLayoutStack();
  const conservative = useConservativeLayout();
  const stackLayout = baseLayoutStack || conservative;
  const permissionActionsStyle: CSSProperties = {
    display: 'flex',
    flexDirection: conservative ? 'column' : 'row',
    alignItems: conservative ? 'flex-start' : 'center',
    justifyContent: stackLayout ? 'flex-start' : 'flex-end',
    width: '100%',
    flexWrap: conservative ? 'nowrap' : 'wrap',
    minWidth: 0,
    gap: 8,
  };

  useEffect(() => {
    void getPlatformCapabilities().then(setPlatformCaps);
  }, []);

  const refreshPermissions = () => {
    if (!platformCaps) return Promise.resolve();
    if (pendingPermissions.current) return pendingPermissions.current;
    const request = Promise.all([
      checkAccessibilityPermission(),
      platformCaps.platform === 'android'
        ? checkAndroidMicrophoneAccess()
        : checkMicrophonePermission(),
    ])
      .then(([a, m]) => {
        if (!active.current) return;
        setAccessibility(a);
        setMicrophone(m);
      })
      .finally(() => {
        pendingPermissions.current = null;
      });
    pendingPermissions.current = request;
    return request;
  };

  const refreshNetwork = async () => {
    try {
      setNetwork(await checkNetwork());
    } catch {
      setNetwork({ online: false, latencyMs: null });
    }
  };

  useEffect(() => {
    if (!platformCaps) return;
    active.current = true;
    void refreshPermissions();
    refreshNetwork();
    const networkId = window.setInterval(() => {
      if (!document.hidden) refreshNetwork();
    }, 30000);
    const onFocus = () => {
      if (recheckOnReturn.current) {
        recheckOnReturn.current = false;
        void refreshPermissions();
      }
      void refreshNetwork();
    };
    const onVisibility = () => {
      if (document.visibilityState === 'visible') onFocus();
    };
    window.addEventListener('focus', onFocus);
    document.addEventListener('visibilitychange', onVisibility);
    return () => {
      active.current = false;
      window.clearInterval(networkId);
      window.removeEventListener('focus', onFocus);
      document.removeEventListener('visibilitychange', onVisibility);
    };
  }, [platformCaps?.platform]);

  const reRequestAccessibility = async () => {
    const result = await requestAccessibilityPermission();
    if (result !== 'granted') {
      recheckOnReturn.current = true;
      await openSystemSettings('accessibility');
      return;
    }
    void refreshPermissions();
  };

  const reRequestMicrophone = async () => {
    const isAndroid = platformCaps?.platform === 'android';
    if (isAndroid && (microphone === 'denied' || microphone === 'restricted')) {
      recheckOnReturn.current = true;
      await openSystemSettings('microphone');
      return;
    }
    const status = isAndroid
      ? await requestAndroidMicrophoneAccess()
      : await requestMicrophonePermission();
    setMicrophone(status);
    if (!isAndroid && (status === 'denied' || status === 'restricted')) {
      recheckOnReturn.current = true;
      await openSystemSettings('microphone');
      return;
    }
    await refreshPermissions();
  };

  return (
    <Card>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 10,
          marginBottom: 6,
        }}
      >
        <div className="ol-card-title" style={{ fontSize: 13, fontWeight: 'var(--ol-font-weight-semibold)' }}>
          <HeadingText>{t('settings.permissions.title')}</HeadingText>
        </div>
        {platformCaps?.platform === 'android' && (
          <Btn
            variant="ghost"
            size="sm"
            onClick={() => {
              localStorage.removeItem(ANDROID_SETUP_WIZARD_COMPLETE_KEY);
              window.location.reload();
            }}
          >
            {t('settings.permissions.rerunAndroidSetup')}
          </Btn>
        )}
      </div>
      <SettingRow label={t('settings.permissions.micLabel')}>
        <div style={permissionActionsStyle}>
          <PermissionPill status={microphone} />
          {microphone === 'noDevice' ? (
            <Btn variant="ghost" size="sm" onClick={refreshPermissions}>
              {t('common.retry')}
            </Btn>
          ) : (
            microphone !== 'granted' &&
            microphone !== 'notApplicable' &&
            microphone !== 'loading' && (
              <Btn variant="ghost" size="sm" onClick={reRequestMicrophone}>
                {microphone === 'denied' || microphone === 'restricted'
                  ? t('settings.permissions.openSystem')
                  : t('settings.permissions.grant')}
              </Btn>
            )
          )}
        </div>
      </SettingRow>
      {capability?.requiresAccessibilityPermission && platformCaps?.platform !== 'android' && (
        <SettingRow label={t('settings.permissions.accLabel')}>
          <div style={permissionActionsStyle}>
            <PermissionPill status={accessibility} />
            {accessibility !== 'granted' &&
              accessibility !== 'notApplicable' &&
              accessibility !== 'loading' && (
                <Btn variant="ghost" size="sm" onClick={reRequestAccessibility}>
                  {accessibility === 'denied'
                    ? t('settings.permissions.openSystem')
                    : t('settings.permissions.grant')}
                </Btn>
              )}
            {accessibility === 'denied' && (
              <Btn
                variant="ghost"
                size="sm"
                onClick={() => {
                  resetAccessibilityPermissionAndRestartApp().catch((error) => {
                    console.error('[settings] reset accessibility permission failed', error);
                    emitSaved('failed', t('common.operationFailed'));
                  });
                }}
              >
                {t('settings.permissions.restart')}
              </Btn>
            )}
          </div>
        </SettingRow>
      )}
      {platformCaps?.supportsOverlay && platformCaps.platform === 'android' && (
        <AndroidPermissionsPanel mode="permissionsOnly" />
      )}
      <SettingRow label={t('settings.permissions.networkLabel')}>
        <div style={permissionActionsStyle}>
          {network && network.latencyMs != null && (
            <span className="ol-text-numeric" style={{ fontSize: 11, color: 'var(--ol-ink-4)' }}>
              {network.latencyMs}
              {'\u00A0'}ms
            </span>
          )}
          <NetworkStatusPill status={network} />
          {network && !network.online && (
            <Btn variant="ghost" size="sm" onClick={refreshNetwork}>
              {t('common.retry') ?? '重试'}
            </Btn>
          )}
        </div>
      </SettingRow>
    </Card>
  );
}

function PermissionPill({ status }: { status: PermissionStatus | 'loading' }) {
  const { t } = useTranslation();
  if (status === 'loading') {
    return <Pill tone="default">{t('settings.permissions.checking')}</Pill>;
  }
  if (status === 'granted') {
    return (
      <Pill tone="ok">
        <Icon name="check" size={11} />
        {t('settings.permissions.granted')}
      </Pill>
    );
  }
  if (status === 'notApplicable') {
    return <Pill tone="default">{t('settings.permissions.notApplicable')}</Pill>;
  }
  if (status === 'noDevice') {
    return <Pill tone="outline">{t('settings.permissions.micNoDevice')}</Pill>;
  }
  if (status === 'denied' || status === 'restricted') {
    return <Pill tone="outline">{t('settings.permissions.denied')}</Pill>;
  }
  return <Pill tone="outline">{t('settings.permissions.indeterminate')}</Pill>;
}

function NetworkStatusPill({ status }: { status: NetworkCheckResult | null }) {
  const { t } = useTranslation();
  if (!status) {
    return <Pill tone="default">{t('settings.permissions.checking')}</Pill>;
  }
  if (status.online) {
    return (
      <Pill tone="ok">
        <Icon name="check" size={11} />
        {t('settings.permissions.networkOk')}
      </Pill>
    );
  }
  return <Pill tone="outline">{t('settings.permissions.networkOffline') ?? '不可用'}</Pill>;
}

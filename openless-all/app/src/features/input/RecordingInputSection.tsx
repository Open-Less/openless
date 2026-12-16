import { useCallback, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { playRecordStartCue } from '../../lib/audioCue';
import { listMicrophoneDevices, listenMicrophoneDeviceChanges } from '../../api/input';
import type { MicrophoneDevice } from '../../api/contracts';
import { useHotkeySettings } from '../../data/preferences';

import { Card } from '../../ui/layout/Card';
import { SettingsRowsSkeleton } from '../../ui/feedback/LoadingSkeleton';
import { Button as Btn } from '../../ui/controls/Button';
import { SectionTitle } from '../../ui/layout/SectionTitle';
import { SettingRow, Toggle } from '../../ui/controls/SettingRow';
import { MicrophoneSelect } from './MicrophoneSelect';
import { useMicrophoneAccess } from './useMicrophoneAccess';
export function RecordingInputSection() {
  const { t } = useTranslation();
  const { prefs, updatePrefs: savePrefs } = useHotkeySettings();
  const [microphoneDevices, setMicrophoneDevices] = useState<MicrophoneDevice[]>([]);
  const [microphoneDevicesLoaded, setMicrophoneDevicesLoaded] = useState(false);
  const [microphoneDevicesError, setMicrophoneDevicesError] = useState<string | null>(null);
  const deviceReadRevision = useRef(0);
  const microphoneAccess = useMicrophoneAccess(true);
  const microphoneAvailable =
    microphoneAccess.status === 'granted' || microphoneAccess.status === 'notApplicable';

  const loadMicrophoneDevices = useCallback(
    async (signal?: { cancelled: boolean }, options: { showLoading?: boolean } = {}) => {
      const request = ++deviceReadRevision.current;
      if (options.showLoading ?? true) {
        setMicrophoneDevicesLoaded(false);
      }
      setMicrophoneDevicesError(null);
      try {
        const devices = await listMicrophoneDevices();
        if (signal?.cancelled || deviceReadRevision.current !== request) return;
        setMicrophoneDevices(devices);
        setMicrophoneDevicesLoaded(true);
      } catch (err) {
        console.error('[settings] list microphone devices failed', err);
        if (signal?.cancelled || deviceReadRevision.current !== request) return;
        setMicrophoneDevices([]);
        setMicrophoneDevicesError(err instanceof Error ? err.message : String(err));
        setMicrophoneDevicesLoaded(true);
      }
    },
    [],
  );

  useEffect(() => {
    if (!microphoneAvailable) return;
    const signal = { cancelled: false };
    let unlisten: (() => void) | undefined;
    void (async () => {
      try {
        const stop = await listenMicrophoneDeviceChanges(() => {
          if (!signal.cancelled) {
            void loadMicrophoneDevices(signal, { showLoading: false });
          }
        });
        if (signal.cancelled) stop();
        else unlisten = stop;
      } catch (error) {
        console.warn('[settings] microphone device subscription failed', error);
      }
      if (!signal.cancelled) {
        await loadMicrophoneDevices(signal);
      }
    })();
    return () => {
      signal.cancelled = true;
      unlisten?.();
    };
  }, [loadMicrophoneDevices, microphoneAvailable]);

  if (!prefs) {
    return (
      <Card>
        <SettingsRowsSkeleton rows={4} label={t('common.loading')} />
      </Card>
    );
  }

  const onMuteDuringRecordingChange = (muteDuringRecording: boolean) =>
    savePrefs({ ...prefs, muteDuringRecording });
  const onAudioCueChange = (audioCueOnRecord: boolean) => savePrefs({ ...prefs, audioCueOnRecord });
  const onMicrophoneDeviceChange = (microphoneDeviceName: string) =>
    savePrefs({ ...prefs, microphoneDeviceName });
  const preferredMicrophoneAvailable = Boolean(
    prefs.microphoneDeviceName &&
    microphoneDevices.some((device) => device.name === prefs.microphoneDeviceName),
  );
  const effectiveMicrophoneDeviceName =
    prefs.microphoneDeviceName && (!microphoneDevicesLoaded || preferredMicrophoneAvailable)
      ? prefs.microphoneDeviceName
      : '';

  return (
    <>
      <Card>
        <SectionTitle hint={t('settings.recording.desc')}>
          {t('settings.recording.captureGroupTitle')}
        </SectionTitle>
        <SettingRow
          label={t('settings.recording.microphoneLabel')}
          desc={t('settings.recording.microphoneDesc')}
        >
          <div
            style={{
              display: 'flex',
              flexDirection: 'column',
              gap: 6,
              width: microphoneAvailable ? 200 : 'min(100%, 360px)',
              maxWidth: '100%',
            }}
          >
            {microphoneAvailable ? (
              <MicrophoneSelect
                devices={microphoneDevices}
                selectedName={effectiveMicrophoneDeviceName}
                onSelect={onMicrophoneDeviceChange}
                onOpen={() => {
                  void loadMicrophoneDevices(undefined, { showLoading: false });
                }}
              />
            ) : (
              <EmptyState
                size="row"
                kind={microphoneAccess.error ? 'failed' : 'no-access'}
                title={
                  microphoneAccess.error
                    ? toUserFacingError(microphoneAccess.error, 'generic').title
                    : microphoneAccess.status === 'noDevice'
                      ? t('emptyStates.noAccess.micMissingTitle')
                      : t('emptyStates.noAccess.micDeniedTitle')
                }
                details={microphoneAccess.error || null}
                primaryAction={{
                  label:
                    microphoneAccess.error || microphoneAccess.status === 'noDevice'
                      ? t('emptyStates.tryAgain')
                      : microphoneAccess.status === 'loading'
                        ? t('settings.permissions.checking')
                        : microphoneAccess.status === 'denied' ||
                            microphoneAccess.status === 'restricted'
                          ? t('emptyStates.noAccess.openSystemSettings')
                          : t('emptyStates.noAccess.grantPermission'),
                  disabled: microphoneAccess.status === 'loading' && !microphoneAccess.error,
                  loading: microphoneAccess.status === 'loading' && !microphoneAccess.error,
                  retry: Boolean(microphoneAccess.error || microphoneAccess.status === 'noDevice'),
                  onClick:
                    microphoneAccess.error || microphoneAccess.status === 'noDevice'
                      ? microphoneAccess.refresh
                      : microphoneAccess.request,
                }}
              />
            )}
            {microphoneAvailable &&
              microphoneDevicesError &&
              (() => {
                const friendly = toUserFacingError(microphoneDevicesError, 'generic');
                return (
                  <EmptyState
                    size="row"
                    kind="failed"
                    title={friendly.title}
                    details={friendly.details}
                    primaryAction={{
                      label: t('emptyStates.tryAgain'),
                      onClick: () => void loadMicrophoneDevices(),
                      retry: true,
                    }}
                  />
                );
              })()}
          </div>
        </SettingRow>
      </Card>

      <Card>
        <SectionTitle>{t('settings.recording.recognitionGroupTitle')}</SectionTitle>
        <SettingRow
          label={t('settings.recording.stableTranscriptionLabel')}
          desc={t('settings.recording.stableTranscriptionDesc')}
        >
          <Toggle
            on={prefs.stableTranscriptionEnabled}
            onToggle={(next) => savePrefs({ ...prefs, stableTranscriptionEnabled: next })}
          />
        </SettingRow>
        <SettingRow
          label={t('settings.recording.muteDuringRecordingLabel')}
          desc={t('settings.recording.muteDuringRecordingDesc')}
        >
          <Toggle on={prefs.muteDuringRecording} onToggle={onMuteDuringRecordingChange} />
        </SettingRow>
        <SettingRow
          label={t('settings.recording.audioCueLabel')}
          desc={t('settings.recording.audioCueDesc')}
        >
          <div style={{ display: 'flex', alignItems: 'center', gap: 10 }}>
            <Toggle on={prefs.audioCueOnRecord} onToggle={onAudioCueChange} />
            <Btn variant="secondary" size="sm" onClick={() => playRecordStartCue()}>
              {t('settings.recording.audioCuePreview')}
            </Btn>
          </div>
        </SettingRow>
      </Card>
    </>
  );
}

// Model settings page (2.0): download and management dashboard for local ASR models.
// Covers three local engines: Qwen3 (macOS) / Foundry Local + sherpa-onnx (Windows).
//
// Local ASR no longer has an "enable toggle" — activation is decided by the ASR speech
// transcription provider under Services → AI Providers: picking a local model provider uses the
// local engine (same idea as Apple Speech). This page is the model catalog and management
// (download / delete / clean leftovers / test / mirror source); switching the model in use
// happens in the channel editor's LocalModelPicker.

import { useEffect, useState } from 'react';
import type { PlatformCapabilities } from '../../../api/contracts';
import { useTranslation } from 'react-i18next';
import { LocalAsr } from '..';
import { getRuntimeOS } from '../../../runtime/environment';
import { getPlatformCapabilities } from '../../../runtime/platform';
import { Card } from '../../../ui/layout/Card';
import { EmptyState } from '../../../ui/feedback/EmptyState';
import { ExperimentalSectionTitle } from '../../../ui/layout/ExperimentalSectionTitle';
import { SettingRow, Toggle } from '../../../ui/controls/SettingRow';
import { useHotkeySettings } from '../../../data/preferences';
import { LocalModelPicker } from './LocalModelPicker';

export function LocalModelsSection() {
  const { t } = useTranslation();
  const { prefs, updatePrefs: savePrefs } = useHotkeySettings();
  const os = getRuntimeOS();
  const isWin = os === 'win';
  const [platformCaps, setPlatformCaps] = useState<PlatformCapabilities | null>(null);

  useEffect(() => {
    void getPlatformCapabilities().then(setPlatformCaps);
  }, []);

  const platformSupported = platformCaps?.supportsLocalAsr === true;

  return (
    <Card>
      {/* Title + inline warning text in the top-right corner (experimental badge kept).
          Windows: the title area is grayed out — local ASR on Windows goes through the
          separate Foundry / sherpa paths. */}
      <div
        style={{
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'space-between',
          gap: 12,
          marginBottom: 14,
        }}
      >
        <div style={{ minWidth: 0, opacity: isWin ? 0.45 : 1 }}>
          <ExperimentalSectionTitle badge={t('common.experimental')} style={{ marginBottom: 0 }}>
            {t('settings.advanced.localAsrTitle')}
          </ExperimentalSectionTitle>
        </div>
        <div
          style={{
            fontSize: 11,
            color: '#A04500',
            fontWeight: 'var(--ol-font-weight-medium)',
            lineHeight: 1.4,
            textAlign: 'right',
            flexShrink: 0,
            maxWidth: '52%',
            paddingTop: 2,
            opacity: isWin ? 0.45 : 1,
          }}
        >
          ⚠️ {t('settings.advanced.localAsrWarningShort')}
        </div>
      </div>

      {platformCaps === null ? (
        <div
          role="status"
          aria-busy="true"
          aria-label={t('common.loading')}
          style={{ display: 'flex', flexDirection: 'column', gap: 10, padding: '6px 0' }}
        >
          <div className="ol-skeleton" aria-hidden="true" style={{ height: 44, borderRadius: 'var(--ol-control-radius)' }} />
          <div className="ol-skeleton" aria-hidden="true" style={{ height: 92, borderRadius: 'var(--ol-r-md)' }} />
        </div>
      ) : !platformSupported ? (
        <EmptyState
          size="card"
          kind="no-access"
          icon="cpu"
          iconTone="neutral"
          title={t('emptyStates.noAccess.localModelsUnsupportedTitle')}
        />
      ) : (
        /* Model catalog / management dashboard (model selection · download · cleanup · delete · test · mirror source).
           Usage entry: pick a local provider under "AI Providers → ASR speech transcription",
           then switch the model in use via the LocalModelPicker in the channel editor. */
        <>
          {/* Cloud ASR keeps the job; the local model only steps in when a cloud
              call fails (weak or no network, exhausted quota). */}
          {prefs && (
            <SettingRow
              label={t('settings.advanced.localAsrFallbackLabel')}
              desc={t('settings.advanced.localAsrFallbackDesc')}
            >
              <Toggle
                on={prefs.localAsrFallbackEnabled}
                onToggle={(next) => savePrefs({ ...prefs, localAsrFallbackEnabled: next })}
              />
            </SettingRow>
          )}
          {/* Android has no per-engine cards: the sherpa model used by the
              fallback and by a turned-off cloud channel is picked here, without
              having to create a local channel first. */}
          {os === 'android' && <LocalModelPicker providerType="sherpa-onnx-local" />}
          <div style={{ marginTop: 16, borderTop: '0.5px solid var(--ol-line)', paddingTop: 16 }}>
            <LocalAsr embedded />
          </div>
        </>
      )}
    </Card>
  );
}

import { useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { RestoreMode, RestorePreview, SyncConflictChoice } from '../../api/cloud-sync';
import { Button as Btn } from '../../ui/controls/Button';
import { HeadingText } from '../../ui/layout/HeadingText';

const categoryKeys = [
  'preferences',
  'ui_preferences',
  'channels',
  'provider_credentials',
  'dictionary',
  'vocabulary_presets',
  'corrections',
  'style_packs',
  'history',
  'activity',
  'device_profile',
] as const;
function categoryKey(kind: string): string {
  return categoryKeys.some((key) => key === kind) ? kind : 'other';
}
function formatSyncTime(raw: string | null | undefined, locale: string): string | null {
  if (!raw) return null;
  const parsed = new Date(raw);
  if (!Number.isFinite(parsed.getTime())) return null;
  return parsed.toLocaleString(locale);
}
function formatPlatformLabel(os: string | null | undefined): string | null {
  if (!os) return null;
  switch (os.toLowerCase()) {
    case 'macos':
      return 'macOS';
    case 'windows':
      return 'Windows';
    case 'android':
      return 'Android';
    case 'ios':
      return 'iOS';
    default:
      return os[0] ? `${os[0].toUpperCase()}${os.slice(1)}` : os;
  }
}
export function RestoreReview({
  preview,
  busy,
  stale,
  onApply,
}: {
  preview: RestorePreview;
  busy: boolean;
  stale: boolean;
  onApply: (mode: RestoreMode, choices: SyncConflictChoice[]) => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage ?? i18n.language;
  const [mode, setMode] = useState<RestoreMode>(preview.recommendedMode ?? 'merge');
  const [reviewed, setReviewed] = useState(false);
  const [choices, setChoices] = useState<Record<string, 'local' | 'cloud'>>({});
  const [page, setPage] = useState(0);
  const pageSize = 20;
  const selected = preview.conflicts.filter(
    (conflict) => choices[conflict.id] !== undefined,
  ).length;
  const complete = mode !== 'merge' || selected === preview.conflicts.length;
  const localTime = formatSyncTime(preview.localUpdatedAt, locale);
  const remoteTime = formatSyncTime(preview.remoteUpdatedAt, locale);
  const localOs = formatPlatformLabel(preview.localDeviceOs);
  const remoteOs = formatPlatformLabel(preview.remoteDeviceOs);
  const crossPlatform = Boolean(
    preview.localDeviceOs &&
      preview.remoteDeviceOs &&
      preview.localDeviceOs !== preview.remoteDeviceOs,
  );
  const localMeta = [localOs, localTime].filter(Boolean).join(' · ');
  const remoteMeta = [remoteOs, remoteTime].filter(Boolean).join(' · ');
  return (
    <div style={{ display: 'grid', gap: 16 }}>
      <p>{t('cloudSyncE2ee.restoreDescription')}</p>
      {preview.unconfirmedOperationId && (
        <p role="note">{t('cloudSyncE2ee.errors.outcomeUnknown')}</p>
      )}
      <ul style={{ margin: 0, paddingLeft: 20, lineHeight: 1.75 }}>
        {Object.entries(preview.counts)
          .filter(([, count]) => count > 0)
          .map(([kind, count]) => (
            <li key={kind} className="ol-text-numeric">
              {t(`cloudSyncE2ee.categories.${categoryKey(kind)}`)}: {count}
            </li>
          ))}
      </ul>
      {crossPlatform ? (
        <p role="note">{t('cloudSyncE2ee.platformKeysPreserved')}</p>
      ) : preview.deviceSettingsToReview.length > 0 ? (
        <p>{t('cloudSyncE2ee.deviceReview', { count: preview.deviceSettingsToReview.length })}</p>
      ) : null}
      <fieldset
        style={{ border: 0, padding: 0, margin: 0, display: 'grid', gap: 9 }}
        disabled={busy}
      >
        <legend className="ol-card-title">
          <HeadingText>{t('cloudSyncE2ee.restoreMode')}</HeadingText>
        </legend>
        <label>
          <input
            type="radio"
            name="e2ee-restore-mode"
            checked={mode === 'keep_local'}
            onChange={() => {
              setMode('keep_local');
              setReviewed(false);
            }}
          />{' '}
          {t('cloudSyncE2ee.keepLocal')}
          {preview.recommendedMode === 'keep_local' && ` (${t('cloudSyncE2ee.latestTag')})`}
          {localMeta ? ` · ${localMeta}` : ''}
        </label>
        <label>
          <input
            type="radio"
            name="e2ee-restore-mode"
            checked={mode === 'replace'}
            onChange={() => {
              setMode('replace');
              setReviewed(false);
            }}
          />{' '}
          {t('cloudSyncE2ee.replace')}
          {preview.recommendedMode === 'replace' && ` (${t('cloudSyncE2ee.latestTag')})`}
          {remoteMeta ? ` · ${remoteMeta}` : ''}
        </label>
        <label>
          <input
            type="radio"
            name="e2ee-restore-mode"
            checked={mode === 'merge'}
            onChange={() => {
              setMode('merge');
              setReviewed(false);
            }}
          />{' '}
          {t('cloudSyncE2ee.merge')}
        </label>
      </fieldset>
      {mode === 'keep_local' ? (
        <p>{t('cloudSyncE2ee.keepLocalHint')}</p>
      ) : mode === 'replace' ? (
        <p style={{ color: 'var(--ol-err)' }}>{t('cloudSyncE2ee.replaceWarning')}</p>
      ) : (
        preview.conflicts.length > 0 && (
          <>
            <p>{t('cloudSyncE2ee.mergeOverwriteDirection')}</p>
            <p className="ol-text-numeric">
              {t('cloudSyncE2ee.conflictProgress', { selected, total: preview.conflicts.length })}
            </p>
            {preview.conflicts
              .slice(page * pageSize, (page + 1) * pageSize)
              .map((conflict, index) => (
                <fieldset
                  key={conflict.id}
                  disabled={busy}
                  style={{
                    border: '1px solid var(--ol-line)',
                    borderRadius: 'var(--ol-r-md)',
                    padding: 12,
                  }}
                >
                  <legend className="ol-card-title">
                    <HeadingText>
                      {t('cloudSyncE2ee.conflictItem', {
                        index: page * pageSize + index + 1,
                        category: t(`cloudSyncE2ee.categories.${categoryKey(conflict.kind)}`),
                      })}
                    </HeadingText>
                  </legend>
                  {(conflict.localLabel || conflict.cloudLabel) && (
                    <p style={{ overflowWrap: 'anywhere', fontWeight: 600 }}>
                      {conflict.localLabel || conflict.cloudLabel}
                    </p>
                  )}
                  <p>
                    {t(
                      `cloudSyncE2ee.conflictReasons.${['both_modified', 'delete_modify', 'no_common_baseline'].includes(conflict.reason) ? conflict.reason : 'other'}`,
                    )}
                  </p>
                  <div style={{ display: 'flex', flexWrap: 'wrap', gap: 16, marginTop: 8 }}>
                    {(['local', 'cloud'] as const).map((side) => (
                      <label key={side}>
                        <input
                          type="radio"
                          name={`e2ee-conflict-${page * pageSize + index}`}
                          checked={choices[conflict.id] === side}
                          onChange={() => {
                            setChoices((current) => ({ ...current, [conflict.id]: side }));
                            setReviewed(false);
                          }}
                        />{' '}
                        {t(`cloudSyncE2ee.conflict${side === 'local' ? 'Local' : 'Cloud'}`)}
                        {(side === 'local' ? conflict.localLabel : conflict.cloudLabel) && (
                          <span style={{ marginLeft: 6, overflowWrap: 'anywhere' }}>
                            · {side === 'local' ? conflict.localLabel : conflict.cloudLabel}
                          </span>
                        )}
                      </label>
                    ))}
                  </div>
                </fieldset>
              ))}
            {preview.conflicts.length > pageSize && (
              <div className="ol-cloud-sync-actions">
                <Btn disabled={page === 0 || busy} onClick={() => setPage((value) => value - 1)}>
                  {t('cloudSyncE2ee.previous')}
                </Btn>
                <span className="ol-text-numeric">
                  {page + 1} / {Math.ceil(preview.conflicts.length / pageSize)}
                </span>
                <Btn
                  disabled={(page + 1) * pageSize >= preview.conflicts.length || busy}
                  onClick={() => setPage((value) => value + 1)}
                >
                  {t('cloudSyncE2ee.next')}
                </Btn>
              </div>
            )}
          </>
        )
      )}
      <label style={{ display: 'flex', alignItems: 'flex-start', gap: 8 }}>
        <input
          type="checkbox"
          checked={reviewed}
          disabled={busy || stale}
          onChange={(event) => setReviewed(event.currentTarget.checked)}
        />
        {t('cloudSyncE2ee.restoreCheck')}
      </label>
      {stale && (
        <p role="alert" style={{ color: 'var(--ol-err)' }}>
          {t('cloudSyncE2ee.errors.changed')}
        </p>
      )}
      <Btn
        variant="primary"
        size="sm"
        style={{ justifySelf: 'end' }}
        disabled={busy || stale || !reviewed || !complete}
        onClick={() =>
          onApply(
            mode,
            mode !== 'merge'
              ? []
              : preview.conflicts.map((conflict) => ({
                  id: conflict.id,
                  side: choices[conflict.id],
                })),
          )
        }
      >
        {t('cloudSyncE2ee.applyRestore')}
      </Btn>
    </div>
  );
}

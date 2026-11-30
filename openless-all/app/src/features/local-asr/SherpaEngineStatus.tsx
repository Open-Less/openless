import { useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { openExternal } from '../../api/files';
import { Collapse } from '../../components/ui/Disclosure';
import { sherpaEngine } from '../../api/local-asr';
import {
  observeSherpaEngine,
  SHERPA_REPOSITORY,
  type SherpaEngineStatus as Status,
} from '../../lib/sherpaEngine';
import { Button } from '../../ui/controls/Button';

const phaseLabels = {
  idle: 'localAsr.sherpaEnginePreparing',
  checking: 'localAsr.sherpaEnginePreparing',
  downloading: 'localAsr.downloading',
  verifying: 'localAsr.sherpaEngineVerifying',
  extracting: 'localAsr.sherpaEngineExtracting',
  loading: 'common.loading',
  ready: 'localAsr.sherpaEngineReady',
  removed: 'localAsr.sherpaEnginePreparing',
  cancelled: 'common.cancelled',
  error: 'localAsr.failed',
} as const;

export function SherpaEngineStatus() {
  const { t, i18n } = useTranslation();
  const [status, setStatus] = useState<Status>();
  const [error, setError] = useState<string | null>(null);
  const [attempt, setAttempt] = useState(0);
  useEffect(() => {
    setError(null);
    return observeSherpaEngine(
      sherpaEngine,
      attempt > 0,
      (next) => {
        setError(null);
        setStatus(next);
      },
      setError,
    );
  }, [attempt]);
  const phase = status?.phase ?? 'idle';
  const retry = !!error || phase === 'cancelled' || phase === 'error';
  const active = !retry && phase !== 'ready' && phase !== 'removed';
  const showBytes = !!status?.totalBytes && !['idle', 'checking', 'ready', 'removed'].includes(phase);
  const format = Intl.NumberFormat(i18n.resolvedLanguage, { maximumFractionDigits: 1 });
  const percent = Intl.NumberFormat(i18n.resolvedLanguage, {
    style: 'percent',
    maximumFractionDigits: 0,
  });
  const repo = status?.repositoryUrl ?? SHERPA_REPOSITORY;
  return (
    <Collapse
      open={
        !!error || (status !== undefined && status.phase !== 'ready' && status.phase !== 'removed')
      }
    >
      <section
        aria-label={t('localAsr.sherpaEngineTitle')}
        style={{
          display: 'grid',
          gap: 8,
          minWidth: 0,
          marginBlock: 12,
          padding: '12px 14px',
          borderRadius: 'var(--ol-r-md)',
          background: 'var(--ol-surface-2)',
          border: '1px solid var(--ol-line-soft)',
        }}
      >
        <div
          style={{
            display: 'flex',
            alignItems: 'baseline',
            justifyContent: 'space-between',
            flexWrap: 'wrap',
            gap: '4px 12px',
          }}
        >
          <div style={{ display: 'flex', alignItems: 'baseline', flexWrap: 'wrap', gap: '4px 10px' }}>
            <strong style={{ fontSize: 13, color: 'var(--ol-ink)' }}>
              {t('localAsr.sherpaEngineTitle')}
            </strong>
            <span role="status" style={{ fontSize: 12.5, color: 'var(--ol-ink-3)' }}>
              {t(phaseLabels[error ? 'error' : phase])}
            </span>
          </div>
          <a
            href={repo}
            style={{ fontSize: 12, color: 'var(--ol-blue)', textDecoration: 'none' }}
            onClick={(event) => {
              event.preventDefault();
              void openExternal(repo).catch((e) => setError(String(e)));
            }}
          >
            GitHub · sherpa-onnx
          </a>
        </div>
        {active && (
          <progress
            aria-label={t('localAsr.sherpaEngineTitle')}
            max={100}
            value={showBytes ? status?.percent : undefined}
            style={{ width: '100%', height: 6, accentColor: 'var(--ol-blue)' }}
          />
        )}
        <div style={{ display: 'flex', flexWrap: 'wrap', alignItems: 'center', gap: 8 }}>
          {showBytes && status && (
            <span
              style={{
                fontSize: 12,
                color: 'var(--ol-ink-3)',
                fontVariantNumeric: 'tabular-nums',
              }}
            >
              {percent.format(status.percent / 100)} · {format.format(status.downloadedBytes / 1e6)}{' '}
              / {format.format(status.totalBytes / 1e6)} MB
            </span>
          )}
          {active && phase !== 'idle' && phase !== 'loading' && (
            <Button
              size="sm"
              variant="ghost"
              onClick={() => void sherpaEngine.cancel().catch((e) => setError(String(e)))}
            >
              {t('common.cancel')}
            </Button>
          )}
          {retry && (
            <Button size="sm" variant="blue" onClick={() => setAttempt((n) => n + 1)}>
              {t('common.retry')}
            </Button>
          )}
        </div>
        {(error || status?.error) && (
          <div role="alert" style={{ color: 'var(--ol-warn)', overflowWrap: 'anywhere' }}>
            {error || status?.error}
          </div>
        )}
      </section>
    </Collapse>
  );
}

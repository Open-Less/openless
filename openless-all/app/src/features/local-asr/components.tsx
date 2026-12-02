import { SelectLite } from '../../ui/controls/SelectLite';
import { HeadingText } from '../../ui/layout/HeadingText';
// Presentational sub-components for the Local ASR page, extracted from
// LocalAsr/index.tsx. Native state/actions stay in the parent; the catalog owns
// only its engine filter, narrow-layout navigation and keyboard focus.

import { useEffect, useId, useMemo, useRef, useState } from 'react';
import { Modal } from '../../ui/overlays/Modal';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { useTranslation } from 'react-i18next';
import {
  type FoundryPrepareProgress,
  type HfModelCard,
  type LocalAsrDownloadProgress,
  type LocalAsrModelStatus,
  type LocalAsrTestResult,
} from '../../api/local-asr';
import { Button as Btn } from '../../ui/controls/Button';
import { BackButton } from '../../ui/controls/BackButton';
import { Segmented } from '../../ui/controls/Segmented';
import { Card } from '../../ui/layout/Card';
import { Pill } from '../../ui/controls/Pill';
import { Icon } from '../../components/Icon';
import { formatBytes } from './helpers';
import type { RemoteSize } from './types';
import { useLayoutStack } from '../../lib/useMobileLayout';
import './local-asr.css';

export function FoundryPrepareProgressBlock({
  progress,
  modelCached,
  cancelRequested,
}: {
  progress: FoundryPrepareProgress | null;
  modelCached: boolean;
  cancelRequested: boolean;
}) {
  const { t } = useTranslation();
  const stages = [
    { phase: 'runtime', label: t('localAsr.foundryPrepareRuntime') },
    { phase: 'model', label: t('localAsr.foundryPrepareModel') },
    { phase: 'load', label: t('localAsr.foundryPrepareLoad') },
  ] as const;
  const currentIndex = progress ? stages.findIndex((stage) => stage.phase === progress.phase) : -1;

  return (
    <div
      style={{
        padding: '10px 12px',
        borderRadius: 'var(--ol-control-radius)',
        background: 'rgba(0,0,0,0.035)',
        display: 'flex',
        flexDirection: 'column',
        gap: 9,
      }}
    >
      {stages.map((stage, index) => {
        const finished = progress?.phase === 'finished' || currentIndex > index;
        const skippedCachedModel =
          stage.phase === 'model' &&
          modelCached &&
          (progress?.phase === 'load' || progress?.phase === 'finished');
        const active = progress?.phase === stage.phase;
        const failed = progress?.phase === 'failed';
        const percent =
          finished || skippedCachedModel
            ? 100
            : active
              ? Math.max(0, Math.min(100, progress?.percent ?? 0))
              : 0;
        const detail = skippedCachedModel
          ? t('localAsr.foundryPrepareModelSkipped')
          : active
            ? progress?.label
            : finished
              ? t('localAsr.foundryPrepareDone')
              : t('localAsr.foundryPrepareWaiting');
        return (
          <div key={stage.phase}>
            <div
              style={{
                display: 'flex',
                justifyContent: 'space-between',
                gap: 12,
                marginBottom: 5,
              }}
            >
              <span
                style={{
                  fontSize: 12,
                  color: 'var(--ol-ink-2)',
                  fontWeight: 'var(--ol-font-weight-semibold)',
                }}
              >
                {stage.label}
              </span>
              <span
                style={{
                  fontSize: 11,
                  color: 'var(--ol-ink-4)',
                }}
              >
                {failed ? t('localAsr.failed') : `${Math.round(percent)}%`}
              </span>
            </div>
            <div
              style={{
                height: 6,
                borderRadius: 'var(--ol-radius)',
                overflow: 'hidden',
                background: 'rgba(0,0,0,0.08)',
              }}
            >
              <div
                style={{
                  height: '100%',
                  width: `${percent}%`,
                  background: failed ? '#d04545' : 'var(--ol-accent-blue, #2c5cff)',
                  transition: 'width 120ms linear',
                }}
              />
            </div>
            <div
              style={{
                fontSize: 11,
                color: 'var(--ol-ink-4)',
                marginTop: 4,
              }}
            >
              {detail}
            </div>
          </div>
        );
      })}
      {cancelRequested && (
        <div
          style={{
            fontSize: 11.5,
            color: '#8a5a00',
            lineHeight: 1.5,
          }}
        >
          {t('localAsr.foundryCancelBestEffort')}
        </div>
      )}
      {progress?.phase === 'failed' && progress.error && (
        <div
          style={{
            fontSize: 11.5,
            color: 'var(--ol-err)',
            lineHeight: 1.5,
          }}
        >
          {progress.error}
        </div>
      )}
    </div>
  );
}

export function DownloadProgressBlock({
  progress,
  remoteSize,
  cancelRequested,
}: {
  progress?: LocalAsrDownloadProgress;
  remoteSize?: RemoteSize;
  cancelRequested: boolean;
}) {
  const { t } = useTranslation();
  const downloadedBytes = progress?.bytesDownloaded ?? 0;
  const totalBytes = progress?.bytesTotal ?? remoteSize?.totalBytes ?? 0;
  const percent =
    totalBytes > 0 ? Math.max(0, Math.min(100, (downloadedBytes / totalBytes) * 100)) : undefined;
  const failed = progress?.phase === 'failed';
  return (
    <div className="ol-model-download-progress">
      <header>
        <span>{t('localAsr.downloading')}</span>
        <span className={failed ? 'is-error' : undefined}>
          {failed
            ? t('localAsr.failed')
            : percent == null
              ? t('common.loading')
              : `${Math.round(percent)}%`}
        </span>
      </header>
      <progress
        className="ol-model-progress"
        max={100}
        value={percent}
        aria-label={t('localAsr.downloading')}
      />
      <span>
        {formatBytes(downloadedBytes)} /{' '}
        {totalBytes > 0 ? formatBytes(totalBytes) : t('localAsr.sizeUnknown')}
      </span>
      {progress?.file && <small>{progress.file}</small>}
      {failed && progress?.error && (
        <span className="is-error" role="alert">
          {progress.error}
        </span>
      )}
      {cancelRequested && <span role="status">{t('localAsr.foundryCancelRequested')}</span>}
    </div>
  );
}

export interface ModelRowProps {
  model: LocalAsrModelStatus;
  modelDir: string;
  remoteSize?: RemoteSize;
  progress?: LocalAsrDownloadProgress;
  isActive: boolean;
  engineAvailable: boolean;
  disabled: boolean;
  testing: boolean;
  testResult?: LocalAsrTestResult | { error: string };
  onDownload: () => void;
  onCancel: () => void;
  onDelete: () => void;
  onReveal: () => void;
  onSetActive: () => void;
  onTest: () => void;
}

export function ModelRow({
  model,
  modelDir,
  remoteSize,
  progress,
  isActive,
  engineAvailable,
  disabled,
  testing,
  testResult,
  onDownload,
  onCancel,
  onDelete,
  onReveal,
  onSetActive,
  onTest,
}: ModelRowProps) {
  const { t } = useTranslation();
  const isDownloading = useMemo(
    () => progress?.phase === 'started' || progress?.phase === 'progress',
    [progress?.phase],
  );
  const downloadedBytes = progress?.bytesDownloaded ?? model.downloadedBytes;
  const totalBytes = progress?.bytesTotal ?? remoteSize?.totalBytes ?? 0;
  const ratio = totalBytes > 0 ? Math.min(1, downloadedBytes / totalBytes) : 0;
  // Keep the progress bar: as long as partial bytes remain (downloadedBytes>0 but incomplete) it stays visible,
  // so the user sees where the last download got to and resuming continues from there.
  const hasPartial = !model.isDownloaded && model.downloadedBytes > 0;
  const showProgress = isDownloading || progress?.phase === 'failed' || hasPartial;

  const sizeLabel = remoteSize?.loading
    ? t('localAsr.sizeLoading')
    : remoteSize?.error
      ? t('localAsr.sizeUnknown')
      : remoteSize && remoteSize.totalBytes > 0
        ? `${formatBytes(remoteSize.totalBytes)} · ${remoteSize.fileCount} ${t('localAsr.files')}`
        : t('localAsr.sizeUnknown');

  return (
    <Card>
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 16,
        }}
      >
        <div style={{ minWidth: 0 }}>
          <div
            style={{
              display: 'flex',
              alignItems: 'center',
              gap: 8,
              marginBottom: 4,
            }}
          >
            <div
              style={{
                fontSize: 14,
                fontWeight: 'var(--ol-font-weight-semibold)',
                color: 'var(--ol-ink)',
              }}
            >
              {model.id}
            </div>
            {isActive && (
              <Pill tone="blue" size="sm">
                {t('localAsr.activeBadge')}
              </Pill>
            )}
            {model.isDownloaded && (
              <Pill tone="ok" size="sm">
                {t('localAsr.downloadedBadge')}
              </Pill>
            )}
          </div>
          <div style={{ fontSize: 12, color: 'var(--ol-ink-3)' }}>
            {model.hfRepo} · {sizeLabel}
          </div>
          <div
            style={{
              fontSize: 11,
              color: 'var(--ol-ink-4)',
              marginTop: 4,
              overflowWrap: 'anywhere',
            }}
          >
            {t('localAsr.modelDir')}: <code>{modelDir || '—'}</code>
          </div>
          {showProgress && (
            <div style={{ marginTop: 10, maxWidth: 420 }}>
              <div
                style={{
                  height: 6,
                  borderRadius: 'var(--ol-radius)',
                  background: 'rgba(0,0,0,0.06)',
                  overflow: 'hidden',
                }}
              >
                <div
                  style={{
                    width: `${ratio * 100}%`,
                    height: '100%',
                    background:
                      progress?.phase === 'failed' ? '#d04545' : 'var(--ol-accent-blue, #2c5cff)',
                    transition: 'width 120ms linear',
                  }}
                />
              </div>
              <div
                style={{
                  fontSize: 11,
                  color: 'var(--ol-ink-4)',
                  marginTop: 6,
                }}
              >
                {progress?.phase === 'failed'
                  ? `${t('localAsr.failed')}: ${progress.error ?? ''}`
                  : `${formatBytes(downloadedBytes)} / ${formatBytes(totalBytes)}` +
                    (progress?.file ? ` · ${progress.file}` : '')}
              </div>
            </div>
          )}
        </div>
        <div
          style={{
            display: 'flex',
            gap: 8,
            flexShrink: 0,
            flexWrap: 'wrap',
            justifyContent: 'flex-end',
            maxWidth: 360,
          }}
        >
          {model.isDownloaded ? (
            <>
              {!isActive && (
                <Btn
                  variant="blue"
                  size="sm"
                  disabled={disabled || !engineAvailable}
                  onClick={onSetActive}
                >
                  {t('localAsr.setActive')}
                </Btn>
              )}
              <Btn
                variant="primary"
                size="sm"
                disabled={disabled || testing || !engineAvailable}
                onClick={onTest}
              >
                {testing ? t('localAsr.testRunning') : t('localAsr.test')}
              </Btn>
              <Btn variant="ghost" size="sm" disabled={disabled || testing} onClick={onDelete}>
                {t('localAsr.delete')}
              </Btn>
              <Btn variant="ghost" size="sm" disabled={disabled} onClick={onReveal}>
                {t('localAsr.revealDir')}
              </Btn>
            </>
          ) : isDownloading ? (
            <Btn variant="ghost" size="sm" onClick={onCancel}>
              {t('localAsr.cancel')}
            </Btn>
          ) : (
            <>
              <Btn
                variant="primary"
                size="sm"
                disabled={disabled || !engineAvailable}
                onClick={onDownload}
              >
                {hasPartial ? t('localAsr.resume') : t('localAsr.download')}
              </Btn>
              {hasPartial && (
                <Btn variant="ghost" size="sm" disabled={disabled} onClick={onDelete}>
                  {t('localAsr.delete')}
                </Btn>
              )}
              <Btn variant="ghost" size="sm" disabled={disabled} onClick={onReveal}>
                {t('localAsr.revealDir')}
              </Btn>
            </>
          )}
        </div>
      </div>
      {testResult && <TestResultBlock result={testResult} />}
    </Card>
  );
}

export function TestResultBlock({ result }: { result: LocalAsrTestResult | { error: string } }) {
  const { t } = useTranslation();
  const hasError = 'error' in result;
  return (
    <div
      style={{
        marginTop: 12,
        padding: '10px 12px',
        background: 'var(--ol-surface-2)',
        borderRadius: 'var(--ol-control-radius)',
        fontSize: 12.5,
        color: hasError ? 'var(--ol-err)' : 'var(--ol-ink-2)',
        lineHeight: 1.6,
      }}
    >
      {hasError ? (
        <div>
          <strong>{t('localAsr.testFailed')}: </strong>
          {result.error}
        </div>
      ) : (
        <div style={{ display: 'flex', flexDirection: 'column', gap: 4 }}>
          <div
            style={{
              fontSize: 11,
              color: 'var(--ol-ink-4)',
              letterSpacing: '.04em',
              textTransform: 'uppercase',
            }}
          >
            {t('localAsr.testHeading')}
          </div>
          <div>
            <span style={{ color: 'var(--ol-ink-4)' }}>{t('localAsr.testExpected')}: </span>
            {result.expectedText}
          </div>
          <div>
            <span style={{ color: 'var(--ol-ink-4)' }}>{t('localAsr.testActual')}: </span>
            <strong>{result.transcribedText || '(空)'}</strong>
          </div>
          <div style={{ fontSize: 11, color: 'var(--ol-ink-4)' }}>
            {t('localAsr.testStats', {
              audio: (result.audioMs / 1000).toFixed(1),
              load: (result.loadMs / 1000).toFixed(1),
              transcribe: (result.transcribeMs / 1000).toFixed(1),
              backend: result.backend,
            })}
          </div>
        </div>
      )}
    </div>
  );
}

// ─────────────────────────────────────────────────────────────────────
// The two-pane model browser and download dialog share these view primitives.
// Presentational components only; data and actions are assembled by LocalAsr/index.tsx.
// ─────────────────────────────────────────────────────────────────────

/** Unified sidebar entry: local engines (Qwen3 / Whisper / sherpa-onnx / foundry) normalized. */
export interface SidebarModelEntry {
  id: string;
  /** Display name (e.g. qwen3-asr-0.6b / whisper-small). */
  name: string;
  /** Official display name from the catalog snapshot (Core descriptor); falls back to name. */
  displayName?: string;
  /** Supported language short codes from the catalog snapshot (zh / en / ja…). */
  languages?: string[];
  /** Full remote size from the catalog snapshot; displayable without hitting HuggingFace live. */
  sizeBytes?: number;
  /** Downloaded bytes but not installed = interrupted leftovers; the staging directory can be cleaned with one click. */
  partialBytes?: number;
  /** HF repo identifier (Qwen3 has one; sherpa/foundry may be empty). */
  repo?: string;
  /** Downloaded byte count (real size fetched from HF). */
  remoteBytes?: number;
  /** Downloaded (green check). */
  isDownloaded: boolean;
  /** Downloading (progress bar / cancel entry). */
  isDownloading: boolean;
  /** Live download percent (0-100; set only while isDownloading). */
  percent?: number | null;
  /** Currently active (the local model set as default). */
  isActive: boolean;
  /** Engine tag; decides which action buttons dispatch on the right. */
  engine: 'qwen3' | 'whisper' | 'sherpa' | 'foundry';
  runtimeLabel?: string;
  downloadError?: string | null;
}

const ENGINE_LABELS: Record<SidebarModelEntry['engine'], string> = {
  qwen3: 'Qwen3-ASR',
  whisper: 'Whisper',
  sherpa: 'sherpa-onnx',
  foundry: 'Foundry Local',
};

function ModelStatus({ entry }: { entry: SidebarModelEntry }) {
  const { t } = useTranslation();
  const label = entry.isDownloading
    ? t('localAsr.downloading')
    : entry.downloadError
      ? t('localAsr.failed')
      : entry.isActive
        ? t('localAsr.activePill')
        : entry.isDownloaded
          ? t('localAsr.downloadedBadge')
          : t('localAsr.notDownloadedBadge');
  return (
    <span
      className={`ol-model-status${entry.isActive ? ' is-active' : ''}${entry.downloadError ? ' is-error' : ''}`}
    >
      {entry.isDownloaded && !entry.isDownloading && <Icon name="check" size={13} />}
      {label}
    </span>
  );
}

/** Names get their own line; engine, size and state remain readable in every language. */
function ModelChoice({
  entry,
  selected,
  onSelect,
}: {
  entry: SidebarModelEntry;
  selected: boolean;
  onSelect: () => void;
}) {
  const { t } = useTranslation();
  return (
    <button type="button" className="ol-model-choice" aria-pressed={selected} onClick={onSelect}>
      <span className="ol-model-choice-name">{entry.displayName || entry.name}</span>
      <span className="ol-model-choice-meta">
        <span>{entry.runtimeLabel ?? ENGINE_LABELS[entry.engine]}</span>
        {entry.languages?.length ? <span>{entry.languages.join(' / ')}</span> : null}
        <span>
          {entry.remoteBytes || entry.sizeBytes
            ? formatBytes(entry.remoteBytes ?? entry.sizeBytes!)
            : t('localAsr.sizeUnknown')}
        </span>
      </span>
      <span className="ol-model-choice-state">
        <ModelStatus entry={entry} />
        {entry.isDownloading && entry.percent != null && (
          <span>{Math.round(Math.max(0, Math.min(100, entry.percent)))}%</span>
        )}
      </span>
      {entry.isDownloading && (
        <progress
          className="ol-model-progress"
          max={100}
          value={entry.percent == null ? undefined : Math.max(0, Math.min(100, entry.percent))}
          aria-label={t('localAsr.downloading')}
        />
      )}
    </button>
  );
}

export function ModelSidebar({
  entries,
  selectedId,
  onSelect,
}: {
  entries: SidebarModelEntry[];
  selectedId: string | null;
  onSelect: (id: string) => void;
}) {
  const { t } = useTranslation();
  return (
    <div className="ol-model-library">
      <div className="ol-model-list-heading">
        <span>{t('localAsr.sidebarTitle')}</span>
        <span>{entries.length}</span>
      </div>
      <div className="ol-model-list" aria-label={t('localAsr.sidebarTitle')}>
        {entries.map((entry) => (
          <ModelChoice
            key={entry.id}
            entry={entry}
            selected={entry.id === selectedId}
            onSelect={() => onSelect(entry.id)}
          />
        ))}
      </div>
    </div>
  );
}

function ModelFacts({
  entry,
  fileCount,
  mirrorLabel,
}: {
  entry: SidebarModelEntry;
  fileCount: number | null;
  mirrorLabel?: string;
}) {
  const { t } = useTranslation();
  return (
    <dl className="ol-model-facts">
      <div>
        <dt>{t('localAsr.engineLabel')}</dt>
        <dd>{entry.runtimeLabel ?? ENGINE_LABELS[entry.engine]}</dd>
      </div>
      <div>
        <dt>{t('localAsr.sizeLabel')}</dt>
        <dd>
          {entry.remoteBytes || entry.sizeBytes
            ? formatBytes(entry.remoteBytes ?? entry.sizeBytes!)
            : t('localAsr.sizeUnknown')}
        </dd>
      </div>
      {entry.languages?.length ? (
        <div>
          <dt>{t('localAsr.languagesLabel')}</dt>
          <dd>{entry.languages.join(' / ')}</dd>
        </div>
      ) : null}
      {entry.partialBytes ? (
        <div>
          <dt>{t('localAsr.partialBytesLabel')}</dt>
          <dd>{formatBytes(entry.partialBytes)}</dd>
        </div>
      ) : null}
      {fileCount != null && fileCount > 0 && (
        <div>
          <dt>{t('localAsr.files')}</dt>
          <dd>{fileCount}</dd>
        </div>
      )}
      {mirrorLabel && (
        <div>
          <dt>{t('localAsr.mirrorLabel')}</dt>
          <dd>{mirrorLabel}</dd>
        </div>
      )}
      {entry.repo && (
        <div className="ol-model-fact-wide">
          <dt>{t('localAsr.detailRepo')}</dt>
          <dd>{entry.repo}</dd>
        </div>
      )}
    </dl>
  );
}

/** Installed details never infer download activity from a terminal progress event. */
export function ModelDetailPanel({
  entry,
  fileCount,
  mirrorLabel,
  progress,
  busy,
  onDownload,
  onCancel,
  onDelete,
  onReveal,
  showReveal = true,
  onTest,
  onCleanup,
  showTest,
  testResult,
  testing,
}: {
  entry: SidebarModelEntry | null;
  fileCount: number | null;
  mirrorLabel?: string;
  progress?: LocalAsrDownloadProgress;
  busy: boolean;
  onDownload: () => void;
  onCancel: () => void;
  onDelete: () => void;
  onReveal: () => void;
  showReveal?: boolean;
  onTest: () => void;
  /** Clean up the staging directory of an interrupted download (shown only when leftovers exist and no download is running). */
  onCleanup?: () => void;
  showTest: boolean;
  testResult: LocalAsrTestResult | { error: string } | null;
  testing: boolean;
}) {
  const { t } = useTranslation();
  if (!entry) {
    return (
      <EmptyState
        size="page"
        kind="first-use"
        icon="hard-drive"
        iconTone="neutral"
        title={t('emptyStates.firstUse.localModelsDetailTitle')}
      />
    );
  }
  return (
    <div className="ol-model-detail">
      <div className="ol-model-detail-heading">
        <span className="ol-model-eyebrow">{t('localAsr.detailsTitle')}</span>
        <h3><HeadingText>{entry.displayName || entry.name}</HeadingText></h3>
        <ModelStatus entry={entry} />
      </div>
      <ModelFacts entry={entry} fileCount={fileCount} mirrorLabel={mirrorLabel} />
      {entry.isDownloading && <DownloadProgressBlock progress={progress} cancelRequested={false} />}
      {entry.downloadError && (
        <div className="ol-model-error" role="alert">
          {entry.downloadError}
        </div>
      )}
      {entry.isDownloaded && showTest && (
        <p className="ol-model-muted">{t('localAsr.testActivateHint')}</p>
      )}
      {testResult && <TestResultBlock result={testResult} />}
      <div className="ol-model-actions">
        {!entry.isDownloaded && !entry.isDownloading && (
          <Btn variant="blue" disabled={busy} onClick={onDownload}>
            {entry.downloadError ? t('common.retry') : t('localAsr.download')}
          </Btn>
        )}
        {!entry.isDownloaded && !entry.isDownloading && entry.partialBytes && onCleanup && (
          <Btn variant="ghost" disabled={busy} onClick={onCleanup}>
            {t('localAsr.cleanupIncomplete')}
          </Btn>
        )}
        {entry.isDownloading && (
          <Btn variant="ghost" onClick={onCancel}>
            {t('localAsr.cancel')}
          </Btn>
        )}
        {entry.isDownloaded && showTest && (
          <Btn variant="blue" disabled={busy || testing} onClick={onTest}>
            {testing ? t('localAsr.testRunning') : t('localAsr.test')}
          </Btn>
        )}
        {entry.isDownloaded && (
          <>
            {showReveal && (
              <Btn
                variant="ghost"
                disabled={busy || testing || entry.isDownloading}
                onClick={onReveal}
              >
                {t('localAsr.revealDir')}
              </Btn>
            )}
            <Btn
              variant="ghost"
              disabled={busy || testing || entry.isDownloading}
              onClick={onDelete}
              style={{ color: 'var(--ol-err)' }}
            >
              {t('localAsr.delete')}
            </Btn>
          </>
        )}
      </div>
    </div>
  );
}

/** Portal escapes the transformed window shell. The catalog and details scroll independently. */
export function DownloadDialog({
  entries,
  selectedId,
  onSelect,
  sizeOf,
  fileCountOf,
  hfCardOf,
  busy,
  loading,
  error,
  onRetryCard,
  onRetryCatalog,
  onStart,
  onClose,
  mirror,
}: {
  entries: SidebarModelEntry[];
  selectedId: string | null;
  onSelect: (id: string) => void;
  sizeOf: (id: string) => number | null;
  fileCountOf: (id: string) => number | null;
  hfCardOf: (
    id: string,
  ) =>
    | { status: 'loading' }
    | { status: 'error'; message: string }
    | { status: 'ok'; card: HfModelCard }
    | null;
  busy: boolean;
  loading: boolean;
  error: string | null;
  onRetryCatalog: () => void;
  onRetryCard: (id: string) => void;
  onStart: () => void;
  onClose: () => void;
  /** Download source picker shown in the header, so the source is chosen where the download starts. */
  mirror?: {
    label: string;
    value: string;
    options: { value: string; label: string }[];
    onChange: (value: string) => void;
  };
}) {
  const { t } = useTranslation();
  const stackLayout = useLayoutStack(760);
  const [showDetails, setShowDetails] = useState(false);
  const [engine, setEngine] = useState<SidebarModelEntry['engine'] | 'all'>('all');
  const titleId = useId();
  const descriptionId = useId();
  const dialogRef = useRef<HTMLDivElement>(null);
  const detailRef = useRef<HTMLHeadingElement>(null);
  const lastChoiceRef = useRef<string | null>(null);
  const engines = [...new Set(entries.map((entry) => entry.engine))];
  const visibleEntries =
    engine === 'all' ? entries : entries.filter((entry) => entry.engine === engine);
  const selected =
    visibleEntries.find((entry) => entry.id === selectedId) ??
    visibleEntries.find((entry) => !entry.isDownloaded) ??
    visibleEntries[0] ??
    null;
  const hfCard = selected ? hfCardOf(selected.id) : null;

  useEffect(() => {
    if (stackLayout && showDetails) detailRef.current?.focus({ preventScroll: true });
  }, [stackLayout, showDetails]);

  const selectModel = (id: string) => {
    lastChoiceRef.current = id;
    onSelect(id);
    setShowDetails(true);
  };

  const showCatalog = () => {
    setShowDetails(false);
    window.requestAnimationFrame(() => {
      const buttons = dialogRef.current?.querySelectorAll<HTMLButtonElement>('.ol-model-choice');
      const index = visibleEntries.findIndex((entry) => entry.id === lastChoiceRef.current);
      buttons?.[Math.max(0, index)]?.focus({ preventScroll: true });
    });
  };

  return (
    <Modal
      zIndex={1000}
      overlayClassName="ol-model-dialog-overlay"
      width="min(1000px, 100%)"
      style={{ height: 'min(720px, 100%)', padding: 0, overflow: 'hidden' }}
      labelledBy={titleId}
      describedBy={descriptionId}
      onClose={() => {
        if (!busy) onClose();
      }}
    >
      <div ref={dialogRef} className={`ol-model-dialog${stackLayout ? ' is-stacked' : ''}`}>
        <header className="ol-model-dialog-header">
          <div>
            <h2 id={titleId}><HeadingText>{t('localAsr.downloadDialogTitle')}</HeadingText></h2>
            <p id={descriptionId}>{t('localAsr.downloadDialogDesc')}</p>
            {mirror && (
              <label className="ol-model-dialog-mirror">
                <span>{mirror.label}</span>
                <SelectLite
                  ariaLabel={mirror.label}
                  value={mirror.value}
                  disabled={busy}
                  onChange={mirror.onChange}
                  options={mirror.options}
                />
              </label>
            )}
          </div>
          <Btn
            variant="tertiary"
            size="sm"
            iconOnly
            className="ol-model-close"
            aria-label={t('common.close')}
            onClick={onClose}
          >
            <Icon name="close" size={18} />
          </Btn>
        </header>
        <div className={`ol-model-dialog-body${entries.length === 0 ? ' is-empty' : ''}`}>
          {(!stackLayout || !showDetails || !selected) && (
            <div className="ol-model-catalog">
              <div className="ol-model-catalog-toolbar">
                <div className="ol-model-list-heading">
                  <span>{t('localAsr.catalogTitle')}</span>
                  <span>{visibleEntries.length}</span>
                </div>
                {engines.length > 1 && (
                  <Segmented
                    className="ol-model-filters"
                    label={t('localAsr.engineLabel')}
                    value={engine}
                    options={(['all', ...engines] as const).map((value) => ({
                      value,
                      label: value === 'all' ? t('localAsr.allEngines') : ENGINE_LABELS[value],
                    }))}
                    onChange={(value) => {
                      setEngine(value);
                      const nextEntries =
                        value === 'all'
                          ? entries
                          : entries.filter((entry) => entry.engine === value);
                      if (!nextEntries.some((entry) => entry.id === selectedId)) {
                        const next = nextEntries.find((entry) => !entry.isDownloaded) ?? nextEntries[0];
                        if (next) onSelect(next.id);
                      }
                    }}
                  />
                )}
              </div>
              <div className="ol-model-list ol-model-catalog-list">
                {visibleEntries.map((entry) => (
                  <ModelChoice
                    key={entry.id}
                    entry={entry}
                    selected={entry.id === selected?.id}
                    onSelect={() => selectModel(entry.id)}
                  />
                ))}
                {visibleEntries.length === 0 && (
                  loading ? (
                    <div
                      role="status"
                      aria-busy="true"
                      aria-label={t('common.loading')}
                      style={{ display: 'flex', flexDirection: 'column', gap: 8, padding: 12 }}
                    >
                      <div className="ol-skeleton" aria-hidden="true" style={{ height: 52, borderRadius: 'var(--ol-r-md)' }} />
                      <div className="ol-skeleton" aria-hidden="true" style={{ height: 52, borderRadius: 'var(--ol-r-md)' }} />
                    </div>
                  ) : error ? (
                    (() => {
                      const friendly = toUserFacingError(error, 'models');
                      return (
                        <EmptyState
                          size="page"
                          kind="failed"
                          icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                          title={friendly.title}
                          description={friendly.description}
                          details={friendly.details}
                          primaryAction={{
                            label: t('emptyStates.tryAgain'),
                            onClick: onRetryCatalog,
                            retry: true,
                            loading,
                          }}
                        />
                      );
                    })()
                  ) : (
                    <EmptyState
                      size="page"
                      kind="first-use"
                      wireframe="local-models"
                      title={t('emptyStates.firstUse.localModelsTitle')}
                      description={t('emptyStates.firstUse.localModelsDesc')}
                      primaryAction={{
                        label: t('emptyStates.firstUse.localModelsReload'),
                        onClick: onRetryCatalog,
                        retry: true,
                        loading,
                        variant: 'secondary',
                      }}
                    />
                  )
                )}
              </div>
            </div>
          )}
          {selected && (!stackLayout || showDetails) && (
            <section className="ol-model-catalog-detail">
              <div className="ol-model-catalog-content">
                {stackLayout && (
                  <BackButton
                    className="ol-model-back"
                    onClick={showCatalog}
                    label={t('localAsr.backToCatalog')}
                    showLabel
                  />
                )}
                {selected ? (
                  <>
                    <div className="ol-model-detail-heading">
                      <span className="ol-model-eyebrow">{ENGINE_LABELS[selected.engine]}</span>
                      <h3 ref={detailRef} tabIndex={-1}>
                        <HeadingText>{selected.name}</HeadingText>
                      </h3>
                      <ModelStatus entry={selected} />
                    </div>
                    <ModelFacts
                      entry={{ ...selected, remoteBytes: sizeOf(selected.id) ?? undefined }}
                      fileCount={fileCountOf(selected.id)}
                    />
                    {selected.downloadError && (
                      <div className="ol-model-error" role="alert">
                        {selected.downloadError}
                      </div>
                    )}
                    {hfCard?.status === 'loading' && (
                      <p className="ol-model-muted" role="status">
                        {t('common.loading')}
                      </p>
                    )}
                    {hfCard?.status === 'error' && (() => {
                      const friendly = toUserFacingError(hfCard.message, 'models');
                      return (
                        <EmptyState
                          size="card"
                          kind="failed"
                          icon={friendly.isOffline ? 'wifi-off' : 'circle-alert'}
                          title={t('localAsr.hfCardFailed')}
                          details={friendly.details}
                          primaryAction={{
                            label: t('emptyStates.tryAgain'),
                            onClick: () => onRetryCard(selected.id),
                            retry: true,
                          }}
                        />
                      );
                    })()}
                    {hfCard?.status === 'ok' && (
                      <div className="ol-model-description">
                        <h4>{t('localAsr.hfDescription')}</h4>
                        <p>{hfCard.card.description || t('localAsr.hfNoDescription')}</p>
                        <dl className="ol-model-facts">
                          <div>
                            <dt>{t('localAsr.hfDownloads')}</dt>
                            <dd>{hfCard.card.downloads.toLocaleString()}</dd>
                          </div>
                          <div>
                            <dt>{t('localAsr.hfLikes')}</dt>
                            <dd>{hfCard.card.likes.toLocaleString()}</dd>
                          </div>
                        </dl>
                      </div>
                    )}
                    {selected.isDownloaded && (
                      <p className="ol-model-muted">{t('localAsr.downloadDialogAlreadyHave')}</p>
                    )}
                  </>
                ) : (
                  <p className="ol-model-muted">{t('localAsr.detailEmpty')}</p>
                )}
              </div>
              <footer className="ol-model-dialog-footer">
                <span className="ol-model-muted">
                  {selected?.isDownloading
                    ? t('localAsr.downloading')
                    : t('localAsr.downloadProgressHint')}
                </span>
                <div className="ol-model-actions">
                  <Btn variant="ghost" onClick={onClose}>
                    {t('common.close')}
                  </Btn>
                  <Btn
                    variant="blue"
                    disabled={busy || !selected || selected.isDownloaded || selected.isDownloading}
                    onClick={onStart}
                  >
                    {selected?.isDownloaded
                      ? t('localAsr.downloadedBadge')
                      : selected?.downloadError
                        ? t('common.retry')
                        : t('localAsr.startDownload')}
                  </Btn>
                </div>
              </footer>
            </section>
          )}
        </div>
      </div>
    </Modal>
  );
}

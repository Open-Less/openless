import { memo, useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession, PolishMode } from '../../api/contracts';
import { copyTextToClipboard } from '../../api/files';
import { formatHistoryTime, formatLocaleDecimal } from '../../lib/localeFormat';
import { useInitialListRows } from '../../lib/useInitialListRows';
import { Button } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { Pill } from '../../ui/controls/Pill';
import { Card } from '../../ui/layout/Card';
import { HeadingText } from '../../ui/layout/HeadingText';

export function RecentHistory({
  history,
  historyError,
  onOpenHistory,
  onOpenShortcuts,
  onRetry,
  loading,
  retrying = false,
}: {
  history: DictationSession[];
  historyError: boolean;
  loading: boolean;
  retrying?: boolean;
  onOpenHistory?: () => void;
  onOpenShortcuts?: () => void;
  onRetry: () => void;
}) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage || i18n.language;
  const rows = useInitialListRows(history);
  const modeLabel: Record<PolishMode, string> = {
    raw: t('style.modes.raw.name'),
    light: t('style.modes.light.name'),
    structured: t('style.modes.structured.name'),
    formal: t('style.modes.formal.name'),
  };
  return (
    <Card
      padding={0}
      className="ol-overview-recent-card ol-col-7"
      style={{
        display: 'flex',
        flexDirection: 'column',
        minWidth: 0,
        // Keep the inner list's full wheel hit area in WebKit.
        overflow: 'visible',
      }}
    >
      <div
        style={{
          padding: '12px var(--ol-grid-gutter)',
          borderBottom: '0.5px solid var(--ol-line)',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          flexShrink: 0,
        }}
      >
        <span
          className="ol-text-heading"
          style={{
            fontSize: 13,
            fontWeight: 'var(--ol-font-weight-semibold)',
            color: 'var(--ol-ink-2)',
          }}
        >
          <HeadingText>{t('overview.recentTitle')}</HeadingText>
        </span>
        <Button size="sm" variant="ghost" disabled={!onOpenHistory} onClick={onOpenHistory}>
          {t('overview.recentAll')}
        </Button>
      </div>
      <div
        className="ol-thinscroll ol-overview-recent"
        tabIndex={0}
        style={{ flex: 1, minHeight: 0, overflowY: 'auto' }}
      >
        {historyError ? (
          <div style={{ padding: 14 }}>
            <EmptyState
              size="card"
              kind="failed"
              icon="circle-alert"
              title={t('emptyStates.failed.overviewRecentTitle')}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                onClick: onRetry,
                retry: true,
                loading: retrying,
              }}
              style={{ border: 'none', background: 'transparent', padding: '6px 4px' }}
            />
          </div>
        ) : (
          <>
            {loading && (
              <div
                role="status"
                aria-busy="true"
                aria-label={t('common.loading')}
                style={{ display: 'flex', flexDirection: 'column', gap: 8, padding: 14 }}
              >
                <div className="ol-skeleton" aria-hidden="true" style={{ height: 42, borderRadius: 'var(--ol-control-radius)' }} />
                <div className="ol-skeleton" aria-hidden="true" style={{ height: 42, borderRadius: 'var(--ol-control-radius)' }} />
                <div className="ol-skeleton" aria-hidden="true" style={{ height: 42, borderRadius: 'var(--ol-control-radius)' }} />
              </div>
            )}
            {!loading && history.length === 0 && (
              <div style={{ padding: 14 }}>
                <EmptyState
                  size="card"
                  kind="first-use"
                  icon="mic"
                  title={t('emptyStates.firstUse.recentTitle')}
                  primaryAction={
                    onOpenShortcuts
                      ? {
                          label: t('emptyStates.firstUse.viewShortcuts'),
                          onClick: onOpenShortcuts,
                        }
                      : undefined
                  }
                  style={{ border: 'none', background: 'transparent', padding: '6px 4px' }}
                />
              </div>
            )}
            {rows.map((s) => (
              <RecentRow key={s.id} session={s} modeLabel={modeLabel[s.mode]} t={t} locale={locale} />
            ))}
          </>
        )}
      </div>
    </Card>
  );
}

const RecentRow = memo(function RecentRow({
  session,
  modeLabel,
  t,
  locale,
}: {
  session: DictationSession;
  modeLabel: string;
  t: ReturnType<typeof useTranslation>['t'];
  locale: string;
}) {
  const [copied, setCopied] = useState(false);
  const timer = useRef<number>();
  const mounted = useRef(false);
  useEffect(() => {
    mounted.current = true;
    return () => {
      mounted.current = false;
      window.clearTimeout(timer.current);
    };
  }, []);

  const onCopy = async () => {
    try {
      // Same as History: when polish failed / produced nothing, finalText is empty and the copy falls back to
      // the raw transcript, avoiding copying an empty string.
      await copyTextToClipboard(
        session.finalText.trim() ? session.finalText : session.rawTranscript,
      );
      if (!mounted.current) return;
      setCopied(true);
      window.clearTimeout(timer.current);
      timer.current = window.setTimeout(() => setCopied(false), 1500);
    } catch (error) {
      console.error('[overview] failed to copy recent entry', error);
    }
  };

  return (
    <div
      data-overview-record={session.id}
      style={{
        padding: '12px 16px',
        borderBottom: '0.5px solid var(--ol-line-soft)',
        display: 'flex',
        gap: 12,
        alignItems: 'flex-start',
      }}
    >
      <div
        style={{
          display: 'flex',
          flexDirection: 'column',
          alignItems: 'flex-start',
          gap: 4,
          minWidth: 60,
        }}
      >
        <span
          style={{
            fontSize: 12.5,
            fontFamily: 'var(--ol-font-mono)',
            color: 'var(--ol-ink-3)',
          }}
        >
          {formatHistoryTime(session.createdAt, locale)}
        </span>
        <Pill size="sm" tone="default">
          {modeLabel}
        </Pill>
      </div>
      <div
        style={{
          flex: 1,
          fontSize: 14,
          color: 'var(--ol-ink-2)',
          whiteSpace: 'pre-line',
          lineHeight: 1.55,
          overflow: 'hidden',
          textOverflow: 'ellipsis',
          display: '-webkit-box',
          WebkitLineClamp: 2,
          WebkitBoxOrient: 'vertical',
        }}
      >
        {session.finalText.split('\n')[0]}
      </div>
      <div style={{ display: 'flex', flexDirection: 'column', alignItems: 'flex-end', gap: 6 }}>
        <span style={{ fontSize: 12, color: 'var(--ol-ink-4)', fontFamily: 'var(--ol-font-mono)' }}>
          {formatDuration(session.durationMs ?? 0, t, locale)}
        </span>
        <Button
          size="sm"
          variant="ghost"
          icon={copied ? 'check' : 'copy'}
          onClick={() => void onCopy()}
          style={{ padding: '4px 8px' }}
        >
          {copied ? t('common.copied') : t('common.copy')}
        </Button>
      </div>
    </div>
  );
});

function formatDuration(
  ms: number,
  t: ReturnType<typeof useTranslation>['t'],
  locale: string,
): string {
  if (ms <= 0) return '—';
  const sec = ms / 1000;
  if (sec < 60) return t('common.durationSeconds', { value: formatLocaleDecimal(sec, locale) });
  return `${Math.floor(sec / 60)}:${String(Math.floor(sec % 60)).padStart(2, '0')}`;
}

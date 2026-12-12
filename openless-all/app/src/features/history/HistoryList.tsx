import { TextField } from '../../ui/controls/TextField';
import { memo, useId, useMemo, useRef, type RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession } from '../../api/contracts';
import { formatHistoryTime } from '../../lib/localeFormat';
import { useProgressiveListRows } from '../../lib/useInitialListRows';
import { Button as Btn } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { Card } from '../../ui/layout/Card';
import { Pill } from '../../ui/controls/Pill';
import { formatDuration, historyTitle, TRUNCATED_PILL_STYLE } from './presentation';
import type { useHistoryOriginalSelection } from './useHistoryOriginalSelection';
import './history.css';

interface Props {
  searchInputRef: RefObject<HTMLInputElement>;
  searchShortcut: string;
  query: string;
  debouncedQuery: string;
  onQuery: (query: string) => void;
  filtered: DictationSession[];
  selectedId?: string;
  onSelect: (id: string) => void;
  trigger: string;
  loading: boolean;
  loadError: string | null;
  quickNotesOnly?: boolean;
  refresh: (notify: boolean) => Promise<void>;
  styleLabel: (session: DictationSession) => string;
  originals: ReturnType<typeof useHistoryOriginalSelection>;
}

export function HistoryList({
  searchInputRef,
  searchShortcut,
  query,
  debouncedQuery,
  onQuery,
  filtered,
  selectedId,
  onSelect,
  trigger,
  loading,
  loadError,
  quickNotesOnly = false,
  refresh,
  styleLabel,
  originals,
}: Props) {
  const { t, i18n } = useTranslation();
  const locale = i18n.resolvedLanguage || i18n.language;
  const scrollRef = useRef<HTMLDivElement>(null);
  const selectedIndex = useMemo(
    () => (selectedId ? filtered.findIndex((session) => session.id === selectedId) : -1),
    [filtered, selectedId],
  );
  const {
    visibleRows: rows,
    hasMore,
    sentinelRef,
  } = useProgressiveListRows(filtered, {
    initialCount: 60,
    batchSize: 60,
    resetKey: `${quickNotesOnly ? 'qn' : 'all'}\0${debouncedQuery}`,
    ensureIncludedIndex: selectedIndex,
    scrollRootRef: scrollRef,
  });
  return (
    <Card padding={0} className="ol-history-list ol-col-4">
      <TextField
        ref={searchInputRef}
        className="ol-history-search"
        type="search"
        value={query}
        onChange={(e) => onQuery(e.target.value)}
        placeholder={t('history.searchPlaceholder', { shortcut: searchShortcut })}
        aria-label={t('history.searchPlaceholder', { shortcut: searchShortcut })}
      />
      {(originals.active || originals.availableIds.size > 0) && (
        <div
          className="ol-history-original-actions"
          role="group"
          aria-label={t('history.selectOriginals')}
        >
          <Btn size="sm" disabled={originals.copying} onClick={originals.toggleMode}>
            {originals.active ? t('common.cancel') : t('history.selectOriginals')}
          </Btn>
          {originals.active && (
            <>
              <Btn
                size="sm"
                disabled={
                  originals.copying || originals.selectedIds.size === originals.availableIds.size
                }
                onClick={originals.selectAll}
              >
                {t('history.selectAllOriginals')}
              </Btn>
              <Btn
                icon="copy"
                size="sm"
                variant="soft"
                disabled={originals.copying || !originals.selectedIds.size}
                onClick={() => void originals.copy()}
              >
                {t('history.copyOriginals')}
              </Btn>
            </>
          )}
        </div>
      )}
      <div ref={scrollRef} className="ol-thinscroll ol-history-list-scroll">
        <div className="ol-history-list-records">
          {loading && (
            <div
              role="status"
              aria-busy="true"
              aria-label={t('common.loading')}
              style={{ display: 'flex', flexDirection: 'column', gap: 8, padding: '6px 4px' }}
            >
              {Array.from({ length: 5 }, (_, index) => (
                <div
                  key={index}
                  className="ol-skeleton"
                  aria-hidden="true"
                  style={{ height: 58, borderRadius: 'var(--ol-r-md)' }}
                />
              ))}
            </div>
          )}
          {!loading && loadError && (() => {
            const friendly = toUserFacingError(loadError, 'history');
            return (
              <EmptyState
                size="page"
                kind="failed"
                icon="circle-alert"
                title={friendly.title}
                description={friendly.description}
                details={friendly.details}
                primaryAction={{
                  label: t('emptyStates.tryAgain'),
                  onClick: () => void refresh(true),
                  retry: true,
                }}
              />
            );
          })()}
          {!loading && !loadError && filtered.length === 0 && (
            debouncedQuery.trim() ? (
              <EmptyState
                size="page"
                kind="no-results"
                wireframe="no-results"
                title={t('emptyStates.noResults.historyTitle', { query: debouncedQuery.trim() })}
                description={t('emptyStates.noResults.historyDesc')}
                primaryAction={{
                  label: t('emptyStates.clearSearch'),
                  onClick: () => {
                    onQuery('');
                    searchInputRef.current?.focus();
                  },
                }}
              />
            ) : (
              <EmptyState
                size="page"
                kind="first-use"
                wireframe="history-list"
                title={t(quickNotesOnly ? 'emptyStates.firstUse.quickNotesTitle' : 'emptyStates.firstUse.historyTitle')}
                description={
                  quickNotesOnly
                    ? t('emptyStates.firstUse.quickNotesDesc')
                    : t('emptyStates.firstUse.historyDesc', { trigger })
                }
              />
            )
          )}
          {rows.map((session) => (
            <HistoryRow
              key={session.id}
              session={session}
              selected={selectedId === session.id}
              onSelect={onSelect}
              styleLabel={styleLabel(session)}
              t={t}
              locale={locale}
              toggleOriginal={
                originals.active && originals.availableIds.has(session.id)
                  ? originals.toggleEntry
                  : undefined
              }
              originalSelected={originals.selectedIds.has(session.id)}
              copyingOriginals={originals.copying}
            />
          ))}
          {hasMore && <div ref={sentinelRef} aria-hidden="true" style={{ height: 1, flexShrink: 0 }} />}
        </div>
      </div>
    </Card>
  );
}

const HistoryRow = memo(function HistoryRow({
  session,
  selected,
  onSelect,
  styleLabel,
  t,
  locale,
  toggleOriginal,
  originalSelected,
  copyingOriginals,
}: {
  session: DictationSession;
  selected: boolean;
  onSelect: Props['onSelect'];
  styleLabel: string;
  t: ReturnType<typeof useTranslation>['t'];
  locale: string;
  toggleOriginal?: (id: string) => void;
  originalSelected: boolean;
  copyingOriginals: boolean;
}) {
  const recordId = useId();
  const row = (
    <button
      type="button"
      id={recordId}
      data-history-record={session.id}
      aria-current={selected ? 'true' : undefined}
      onClick={() => onSelect(session.id)}
      className="ol-history-list-record"
      style={{
        width: '100%',
        minWidth: 0,
        padding: '10px 12px',
        textAlign: 'left',
        display: 'flex',
        flexDirection: 'column',
        gap: 4,
        border: '0.5px solid',
        borderColor: selected ? 'var(--ol-line)' : 'transparent',
        background: selected ? 'var(--ol-surface-2)' : 'transparent',
        cursor: 'default',
        fontFamily: 'inherit',
        transition:
          'background 0.16s var(--ol-motion-quick), border-color 0.16s var(--ol-motion-quick)',
      }}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 8,
        }}
      >
        <span
          style={{
            fontSize: 11,
            fontFamily: 'var(--ol-font-numeric)',
            fontVariantNumeric: 'tabular-nums',
            color: 'var(--ol-ink-3)',
          }}
        >
          {formatHistoryTime(session.createdAt, locale)}
        </span>
        <span
          style={{
            fontSize: 10,
            color: 'var(--ol-ink-4)',
            fontFamily: 'var(--ol-font-numeric)',
            fontVariantNumeric: 'tabular-nums',
          }}
        >
          {formatDuration(session.durationMs, t, locale)}
        </span>
      </div>
      <div
        className="ol-text-description"
        style={{
          fontSize: 12,
          color: 'var(--ol-ink-2)',
          lineHeight: 1.45,
          display: '-webkit-box',
          WebkitLineClamp: 2,
          WebkitBoxOrient: 'vertical',
          overflow: 'hidden',
        }}
      >
        {historyTitle(session, t, locale)}
      </div>
      {/* Keep the base-mode color and use the style pack's name as the label. */}
      <div style={{ display: 'flex', minWidth: 0 }}>
        <Pill
          size="sm"
          tone={session.mode === 'raw' ? 'outline' : 'default'}
          style={TRUNCATED_PILL_STYLE}
        >
          {styleLabel}
        </Pill>
      </div>
    </button>
  );
  if (!toggleOriginal) return row;
  return (
    <div className="ol-history-selectable-record">
      <label className="ol-history-original-check">
        <input
          type="checkbox"
          aria-labelledby={recordId}
          checked={originalSelected}
          disabled={copyingOriginals}
          onChange={() => toggleOriginal(session.id)}
        />
      </label>
      {row}
    </div>
  );
});

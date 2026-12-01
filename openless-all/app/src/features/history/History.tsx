import { useCallback, useEffect, useLayoutEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { DictationSession, StylePack } from '../../api/contracts';
import { clearHistory } from '../../api/history';
import { formatComboLabel } from '../../api/hotkeys';
import { listStylePacks } from '../../api/style-packs';
import { readCachedStylePacks } from '../../data/style-packs';
import { historyStore, useHistoryRecords } from '../../data/history';
import { useHotkeySettings } from '../../data/preferences';
import { getRuntimeEnvironment, getShortcutPlatform } from '../../runtime/environment';
import { Button as Btn } from '../../ui/controls/Button';
import { BackButton } from '../../ui/controls/BackButton';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { toUserFacingError } from '../../lib/userFacingError';
import { Card } from '../../ui/layout/Card';
import { PageHeader } from '../../ui/layout/PageHeader';
import { useModalActive } from '../../ui/layout/AppViewport';
import { useInteraction } from '../../ui/overlays/InteractionProvider';
import { HistoryDetail } from './HistoryDetail';
import { HistoryList } from './HistoryList';
import { matchesHistoryQuery } from './copiedMaterials';
import { errorMessage, styleLabelFor, useModeLabel } from './presentation';
import { useHistoryOriginalSelection } from './useHistoryOriginalSelection';

const emptyHistory: DictationSession[] = [];

export function History({ quickNotesOnly = false }: { quickNotesOnly?: boolean } = {}) {
  const { t } = useTranslation();
  const { confirm, notify, openDialog } = useInteraction(quickNotesOnly ? 'quick-note' : 'history');
  const modalActive = useModalActive();
  const { prefs } = useHotkeySettings();
  const modeLabel = useModeLabel();
  const snapshot = useHistoryRecords();
  const shortKeys = getShortcutPlatform();
  const mobileHost = getRuntimeEnvironment().isMobile;

  const items = useMemo(
    () =>
      quickNotesOnly
        ? (snapshot.data?.filter((entry) => entry.source === 'quick_note') ?? emptyHistory)
        : (snapshot.data ?? emptyHistory),
    [quickNotesOnly, snapshot.data],
  );
  const loading = snapshot.data === null && snapshot.loading;
  const loadError = snapshot.error === null ? null : errorMessage(snapshot.error);
  const [clearing, setClearing] = useState(false);
  const [query, setQuery] = useState('');
  const [debouncedQuery, setDebouncedQuery] = useState('');
  const [selectedId, setSelectedId] = useState<string | null>(null);
  const searchInputRef = useRef<HTMLInputElement>(null);
  const grid = useRef<HTMLDivElement>(null);
  const [mobile, setMobile] = useState(mobileHost);
  const [mobileDetailOpen, setMobileDetailOpen] = useState(!mobileHost);
  const selectRecord = useCallback((id: string) => {
    setSelectedId(id);
    setMobileDetailOpen(true);
  }, []);
  const refreshedByUser = useRef(false);
  const clearRequest = useRef(false);

  useLayoutEffect(() => {
    const panel = grid.current;
    if (!panel) return;
    const fit = (width: number) => {
      const next = mobileHost || width < 690;
      setMobile(next);
      if (!next) setMobileDetailOpen(true);
    };
    fit(panel.clientWidth);
    if (typeof ResizeObserver !== 'function') return;
    const observer = new ResizeObserver(([entry]) => fit(entry.contentRect.width));
    observer.observe(panel);
    return () => observer.disconnect();
  }, [mobileHost]);

  const [allPacks, setAllPacks] = useState<StylePack[] | null>(() => readCachedStylePacks());
  const [packsError, setPacksError] = useState<string | null>(null);
  useEffect(() => {
    let cancelled = false;
    void listStylePacks().then(
      (packs) => {
        if (!cancelled) setAllPacks(packs);
      },
      (error: unknown) => {
        if (!cancelled) setPacksError(errorMessage(error));
      },
    );
    return () => {
      cancelled = true;
    };
  }, []);

  const refresh = useCallback(
    async (withNotice: boolean) => {
      if (withNotice && refreshedByUser.current) return;
      if (withNotice) refreshedByUser.current = true;
      try {
        const result = await historyStore.refreshRecords();
        if (withNotice) {
          notify(
            result.error === null
              ? { message: t('common.refreshed'), state: 'saved' }
              : { message: t('common.operationFailed'), state: 'failed', durationMs: 3500 },
          );
        }
      } finally {
        if (withNotice) refreshedByUser.current = false;
      }
    },
    [notify, t],
  );

  useEffect(() => {
    const timer = window.setTimeout(() => setDebouncedQuery(query), 300);
    return () => window.clearTimeout(timer);
  }, [query]);

  useEffect(() => {
    if (modalActive) return;
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.defaultPrevented || event.repeat || event.altKey || event.shiftKey) return;
      if (!(shortKeys.isMac ? event.metaKey : event.ctrlKey)) return;
      if (event.key.toLowerCase() === 'k' && searchInputRef.current) {
        event.preventDefault();
        searchInputRef.current.focus();
      } else if (quickNotesOnly && event.key.toLowerCase() === 'r') {
        event.preventDefault();
        void refresh(true);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    return () => window.removeEventListener('keydown', onKeyDown);
  }, [modalActive, quickNotesOnly, refresh, shortKeys.isMac]);

  const filtered = useMemo(() => {
    const term = debouncedQuery.trim().toLowerCase();
    if (!term) return items;
    return items.filter((entry) => matchesHistoryQuery(entry, term));
  }, [items, debouncedQuery]);
  const originalSelection = useHistoryOriginalSelection(
    quickNotesOnly ? emptyHistory : filtered,
    notify,
  );
  const item = filtered.find((entry) => entry.id === selectedId) ?? filtered[0];
  const styleLabel = (entry: DictationSession) => styleLabelFor(entry, allPacks, modeLabel, t);
  const clearableCount = items.filter((entry) => entry.source !== 'quick_note').length;
  const binding = quickNotesOnly ? prefs?.quickNoteHotkey : prefs?.dictationHotkey;

  const onClear = async () => {
    if (!clearableCount || clearRequest.current) return;
    clearRequest.current = true;
    try {
      await confirm({
        title: t('common.clear'),
        description: t('history.confirmClearLocal'),
        confirmLabel: t('common.clear'),
        icon: 'trash',
        tone: 'danger',
        errorMessage: t('history.clearFailed', { err: t('common.operationFailed') }),
        onConfirm: async () => {
          setClearing(true);
          try {
            await clearHistory();
            await historyStore.refreshRecords();
            notify({
              message: t('history.cleared'),
              state: 'deleted',
            });
          } finally {
            setClearing(false);
          }
        },
      });
    } finally {
      clearRequest.current = false;
    }
  };

  return (
    <div style={{ display: 'flex', flexDirection: 'column', height: '100%', minHeight: 0 }}>
      <PageHeader
        kicker={quickNotesOnly ? t('quickNote.kicker', 'Quick notes') : t('history.kicker')}
        title={quickNotesOnly ? t('quickNote.title', 'Quick notes') : t('history.title')}
        desc={quickNotesOnly ? t('quickNote.desc', 'Permanent audio notes.') : t('history.desc')}
        right={
          !quickNotesOnly && (
            <Btn
              icon="trash"
              variant="ghost"
              size="sm"
              onClick={() => void onClear()}
              disabled={clearing || clearableCount === 0}
            >
              {t('common.clear')}
            </Btn>
          )
        }
      />
      <div ref={grid} className="ol-grid-12 ol-grid-fill" data-columns={mobile ? '1' : undefined}>
        {(!mobile || !mobileDetailOpen) && (
          <HistoryList
            searchInputRef={searchInputRef}
            searchShortcut={shortKeys.isMac ? '⌘K' : 'Ctrl+K'}
            query={query}
            debouncedQuery={debouncedQuery}
            onQuery={setQuery}
            filtered={filtered}
            selectedId={item?.id}
            onSelect={selectRecord}
            trigger={binding ? formatComboLabel(binding) : ''}
            loading={loading}
            loadError={loadError}
            quickNotesOnly={quickNotesOnly}
            refresh={refresh}
            styleLabel={styleLabel}
            originals={originalSelection}
          />
        )}
        {(!mobile || mobileDetailOpen) &&
          (item ? (
            <HistoryDetail
              key={item.id}
              item={item}
              mobile={mobile}
              onBack={() => setMobileDetailOpen(false)}
              quickNotesOnly={quickNotesOnly}
              styleLabel={styleLabel}
              allPacks={allPacks}
              packsError={packsError}
              confirm={confirm}
              notify={notify}
              openDialog={openDialog}
            />
          ) : (
            <Card padding={20} className="ol-thinscroll ol-col-8" style={{ overflow: 'auto' }}>
              {mobile && (
                <BackButton
                  onClick={() => setMobileDetailOpen(false)}
                  label={t('history.backToList')}
                  showLabel
                />
              )}
              {loading ? (
                <div
                  role="status"
                  aria-busy="true"
                  aria-label={t('common.loading')}
                  style={{ display: 'flex', flexDirection: 'column', gap: 12, padding: 8 }}
                >
                  <div className="ol-skeleton" aria-hidden="true" style={{ width: '36%', height: 20 }} />
                  <div className="ol-skeleton" aria-hidden="true" style={{ height: 92 }} />
                  <div className="ol-skeleton" aria-hidden="true" style={{ height: 64 }} />
                </div>
              ) : loadError ? (
                (() => {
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
                })()
              ) : (
                <EmptyState
                  size="page"
                  kind="first-use"
                  wireframe="history-detail"
                  title={t('emptyStates.firstUse.historyDetailTitle')}
                  description={t('emptyStates.firstUse.historyDetailDesc')}
                />
              )}
            </Card>
          ))}
      </div>
    </div>
  );
}

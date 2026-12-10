import { useRef } from 'react';
import { TextField } from '../../ui/controls/TextField';
import { useTranslation } from 'react-i18next';
import { ExpandingSearch } from '../../components/ExpandingSearch';
import { Icon } from '../../components/Icon';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { Button as Btn } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { Segmented } from '../../ui/controls/Segmented';
import { useProgressiveListRows } from '../../lib/useInitialListRows';
import { toUserFacingError } from '../../lib/userFacingError';
import { PageHeader } from '../../ui/layout/PageHeader';
import { getRuntimeEnvironment } from '../../runtime/environment';
import { VocabularyDialog as ModalShell } from './VocabularyDialog';
import { useAddVocabularyWordDialog } from './VocabularyAddWordDialog';
import { VocabularyGroups } from './VocabularyGroups';
import { useVocabularyWorkspace } from './useVocabularyWorkspace';
import {
  VocabularyMoreMenu,
  VocabularySelectionFooter,
  VocabularySelectionToggle,
} from './VocabularySelectionControls';
import { VocabularyWordCard } from './VocabularyWordCard';
import './vocabulary.css';

export function Vocab() {
  const { t } = useTranslation();
  const desktop = !getRuntimeEnvironment().isMobile;
  const renderPageHeader = (right?: React.ReactNode) => (
    <PageHeader
      kicker={t('vocab.kicker')}
      title={t('vocab.title')}
      desc={t('vocab.desc')}
      right={right}
    />
  );
  return (
    <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
      {desktop ? (
        <VocabularyGroups
          renderPageHeader={renderPageHeader}
          renderDefault={({ groupStrip, onOpenImport }) => (
            <DefaultVocabulary
              officialPresetsOnly
              renderPageHeader={renderPageHeader}
              groupStrip={groupStrip}
              onOpenImport={onOpenImport}
            />
          )}
        />
      ) : (
        <DefaultVocabulary renderPageHeader={renderPageHeader} />
      )}
    </div>
  );
}

function DefaultVocabulary({
  officialPresetsOnly = false,
  renderPageHeader,
  groupStrip,
  onOpenImport,
}: {
  officialPresetsOnly?: boolean;
  renderPageHeader: (right?: React.ReactNode) => React.ReactNode;
  groupStrip?: React.ReactNode;
  onOpenImport?: () => void;
}) {
  const {
    t,
    loading,
    error,
    refresh,
    totalCount,
    presets,
    filter,
    setFilter,
    query,
    setQuery,
    setEditingEntry,
    editDraft,
    setEditDraft,
    editError,
    setEditError,
    editMount,
    cardRefs,
    removingIds,
    selectedIds,
    selecting,
    batchBusy,
    removeEntries,
    toggleSelection,
    toggleSelectionMode,
    selectAllVisible,
    onToggle,
    openEdit,
    saveEdit,
    addNewWord,
    applyNewWordTemplates,
    sourceOf,
    learnedEntries,
    onRemoveAllLearnedEntries,
    needle,
    visibleEntries,
  } = useVocabularyWorkspace(officialPresetsOnly);
  const openAddWordDialog = useAddVocabularyWordDialog();
  const openAddModal = (initialPresetId?: string) => {
    void openAddWordDialog({
      presets,
      initialSelectedPresetIds: initialPresetId ? [initialPresetId] : [],
      initialOpenPresets: Boolean(initialPresetId),
      onAddWord: addNewWord,
      onApplyPresets: applyNewWordTemplates,
    });
  };
  const selectedCount = selectedIds.size;
  const canSelectMore = visibleEntries.some((entry) => !selectedIds.has(entry.id));
  const scrollRef = useRef<HTMLDivElement>(null);
  const {
    visibleRows: renderedEntries,
    hasMore,
    sentinelRef,
  } = useProgressiveListRows(visibleEntries, {
    initialCount: 80,
    batchSize: 80,
    resetKey: `${filter}\0${needle}`,
    scrollRootRef: scrollRef,
  });
  return (
    <>
      {renderPageHeader(
        onOpenImport ? (
          <VocabularyMoreMenu
            selecting={selecting}
            disabled={batchBusy}
            onToggleSelect={toggleSelectionMode}
            onSelectAll={selectAllVisible}
            onImport={onOpenImport}
          />
        ) : undefined,
      )}
      <div className="ol-vocab-toolbar">
        <div className="ol-vocab-search-actions">
          <ExpandingSearch
            value={query}
            onChange={setQuery}
            placeholder={t('vocab.searchPlaceholder')}
            label={t('vocab.searchPlaceholder')}
            expandTo="right"
          />
          <Btn
            variant="blue"
            size="sm"
            data-ol-round=""
            iconOnly
            className="ol-vocab-add"
            ariaLabel={t('vocab.newWord')}
            title={t('vocab.newWord')}
            onClick={() => openAddModal()}
          >
            <KubaiLineIcon name="plus" size={16} />
          </Btn>
        </div>
        {groupStrip}
        <div className="ol-vocab-filter-actions">
          <Segmented
            className="ol-vocab-filters"
            label={t('vocab.title')}
            value={filter}
            onChange={setFilter}
            compact
            options={[
              { value: 'all', label: t('vocab.filter.all') },
              {
                value: 'auto',
                label: t('vocab.filter.auto'),
                icon: <Icon name="sparkle" size={13} />,
              },
              {
                value: 'manual',
                label: t('vocab.filter.manual'),
                icon: <Icon name="feather" size={13} />,
              },
            ]}
          />
          {!onOpenImport && (
            <VocabularySelectionToggle
              selecting={selecting}
              disabled={batchBusy}
              onToggle={toggleSelectionMode}
              onSelectAll={selectAllVisible}
            />
          )}
        </div>
      </div>

      {error && totalCount > 0 && (() => {
        const friendly = toUserFacingError(error, 'vocab');
        return (
          <div style={{ marginBottom: 12 }}>
            <EmptyState
              size="row"
              kind="failed"
              title={friendly.title}
              details={friendly.details}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                variant: 'blue',
                onClick: () => void refresh(),
                retry: true,
                loading,
              }}
            />
          </div>
        );
      })()}

      {/* Under the auto-added filter, give "delete all" a stable outlet (the trust
          prerequisite; see the comment above). */}
      {filter === 'auto' && learnedEntries.length > 0 && (
        <div style={{ display: 'flex', alignItems: 'center', gap: 10, marginBottom: 10 }}>
          <span style={{ fontSize: 12, color: 'var(--ol-ink-3)' }}>
            {t('vocab.learnedSection', { count: learnedEntries.length })}
          </span>
          <Btn size="sm" disabled={batchBusy} onClick={() => void onRemoveAllLearnedEntries()}>
            {t('vocab.removeAllLearned')}
          </Btn>
        </div>
      )}

      {/* Independent scroll region: with many entries only this cell scrolls, while the
          bottom panel stays pinned to the viewport bottom edge with an opaque background
          that naturally covers content scrolling beneath; this also eliminates at the root
          the previous glitch where the grid, as a page-root flex item, got squashed and its
          content overflowed behind the section below. */}
      <div
        ref={scrollRef}
        className="ol-thinscroll ol-vocab-scroll"
        style={{ flex: 1, minHeight: 0, overflowY: 'auto' }}
      >
        <div className="ol-grid-12 ol-vocab-grid">
          {loading && (
            <div
              role="status"
              aria-busy="true"
              aria-label={t('common.loading')}
              style={{
                gridColumn: '1 / -1',
                display: 'grid',
                gridTemplateColumns: 'repeat(auto-fill, minmax(180px, 1fr))',
                gap: 10,
              }}
            >
              {Array.from({ length: 6 }, (_, index) => (
                <div
                  key={index}
                  className="ol-skeleton"
                  aria-hidden="true"
                  style={{ height: 52, borderRadius: 'var(--ol-r-md)' }}
                />
              ))}
            </div>
          )}
          {!loading && error && totalCount === 0 && (() => {
            const friendly = toUserFacingError(error, 'vocab');
            return (
              <div style={{ gridColumn: '1 / -1' }}>
                <EmptyState
                  size="page"
                  kind="failed"
                  icon="circle-alert"
                  title={friendly.title}
                  description={friendly.description}
                  details={friendly.details}
                  primaryAction={{
                    label: t('emptyStates.tryAgain'),
                    variant: 'blue',
                    onClick: () => void refresh(),
                    retry: true,
                    loading,
                  }}
                />
              </div>
            );
          })()}
          {!loading && !error && visibleEntries.length === 0 && (
            <div style={{ gridColumn: '1 / -1' }}>
              {needle || filter !== 'all' ? (
                <EmptyState
                  size="page"
                  kind="no-results"
                  wireframe="no-results"
                  title={
                    needle
                      ? t('emptyStates.noResults.vocabSearchTitle', { query: query.trim() })
                      : t('emptyStates.noResults.vocabFilterTitle')
                  }
                  description={t('emptyStates.noResults.vocabDesc')}
                  primaryAction={{
                    label: needle ? t('emptyStates.clearSearch') : t('emptyStates.clearFilters'),
                    variant: 'blue',
                    onClick: () => {
                      setQuery('');
                      setFilter('all');
                    },
                  }}
                  secondaryAction={
                    filter !== 'all' && needle
                      ? {
                          label: t('emptyStates.showAll'),
                          onClick: () => setFilter('all'),
                        }
                      : undefined
                  }
                />
              ) : (
                <EmptyState
                  size="page"
                  kind="first-use"
                  wireframe="vocab-grid"
                  title={t('emptyStates.firstUse.vocabTitle')}
                  description={t('emptyStates.firstUse.vocabDesc')}
                  primaryAction={{
                    label: t('emptyStates.firstUse.vocabAdd'),
                    variant: 'blue',
                    icon: 'plus',
                    onClick: () => openAddModal(),
                  }}
                  secondaryAction={
                    presets.length > 0
                      ? {
                          label: t('emptyStates.firstUse.vocabPreset'),
                          onClick: () => openAddModal(presets[0].id),
                        }
                      : undefined
                  }
                />
              )}
            </div>
          )}
          {renderedEntries.map((entry) => (
            <VocabularyWordCard
              key={entry.id}
              entry={entry}
              auto={sourceOf(entry) === 'auto'}
              removing={removingIds.has(entry.id) || batchBusy}
              selected={selectedIds.has(entry.id)}
              selecting={selecting}
              onSelect={(extend) => toggleSelection(entry.id, extend)}
              cardRef={(element) => {
                if (element) cardRefs.current.set(entry.id, element);
                else cardRefs.current.delete(entry.id);
              }}
              onToggle={() => void onToggle(entry)}
              onEdit={() => openEdit(entry)}
              onRemove={() => void removeEntries([entry.id], entry)}
            />
          ))}
          {hasMore && (
            <div
              ref={sentinelRef}
              aria-hidden="true"
              style={{ gridColumn: '1 / -1', height: 1 }}
            />
          )}
        </div>
      </div>

      <VocabularySelectionFooter
        selecting={selecting}
        batchBusy={batchBusy}
        canSelectMore={canSelectMore}
        selectedCount={selectedCount}
        onSelectAll={selectAllVisible}
        onRemove={() => void removeEntries([...selectedIds])}
      />

      {/* Edit-entry modal */}
      {editMount.mounted && (
        <ModalShell
          title={t('vocab.editTitle')}
          closing={editMount.closing}
          onClose={() => setEditingEntry(null)}
        >
          <TextField
            autoFocus
            value={editDraft}
            onChange={(e) => {
              setEditDraft(e.target.value);
              setEditError(null);
            }}
            onKeyDown={(e) => {
              if (e.key === 'Enter') {
                e.preventDefault();
                void saveEdit();
              }
            }}
            style={{ height: 40 }}
          />
          {editError && (
            <div style={{ marginTop: 8, fontSize: 12, color: 'var(--ol-err)' }}>
              {editError}
            </div>
          )}
          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}>
            <Btn variant="ghost" onClick={() => setEditingEntry(null)}>
              {t('common.cancel')}
            </Btn>
            <Btn variant="blue" onClick={() => void saveEdit()}>
              {t('vocab.editSave')}
            </Btn>
          </div>
        </ModalShell>
      )}
    </>
  );
}

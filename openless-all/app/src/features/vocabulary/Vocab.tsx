import { TextField } from '../../ui/controls/TextField';
import { useId } from 'react';
import { useTranslation } from 'react-i18next';
import { ExpandingSearch } from '../../components/ExpandingSearch';
import { Icon } from '../../components/Icon';
import { Button as Btn } from '../../ui/controls/Button';
import { Segmented } from '../../ui/controls/Segmented';
import { PageHeader } from '../../ui/layout/PageHeader';
import { Modal } from '../../ui/overlays/Modal';
import { useVocabularyWorkspace } from './useVocabularyWorkspace';
import {
  VocabularySelectionFooter,
  VocabularySelectionToggle,
} from './VocabularySelectionControls';
import { VocabularyWordCard } from './VocabularyWordCard';
import './vocabulary.css';

export function Vocab() {
  const {
    t,
    loading,
    error,
    presets,
    filter,
    setFilter,
    query,
    setQuery,
    wordAdded,
    setEditingEntry,
    editDraft,
    setEditDraft,
    editError,
    setEditError,
    setNewWordOpen,
    newWordDraft,
    setNewWordDraft,
    newWordTemplateIds,
    setNewWordTemplateIds,
    editMount,
    newWordMount,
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
  } = useVocabularyWorkspace();
  const selectedCount = selectedIds.size;
  const canSelectMore = visibleEntries.some((entry) => !selectedIds.has(entry.id));
  return (
    <div style={{ display: 'flex', flexDirection: 'column', flex: 1, minHeight: 0 }}>
      <PageHeader kicker={t('vocab.kicker')} title={t('vocab.title')} desc={t('vocab.desc')} />

      <div className="ol-vocab-toolbar">
        <div className="ol-vocab-search-actions">
          <ExpandingSearch
            value={query}
            onChange={setQuery}
            placeholder={t('vocab.searchPlaceholder')}
            label={t('vocab.searchPlaceholder')}
            expandTo="right"
          />
          <button
            type="button"
            className="ol-field ol-field-icon-action ol-pressable ol-vocab-add"
            aria-label={t('vocab.newWord')}
            title={t('vocab.newWord')}
            onClick={() => {
              setNewWordOpen(true);
              setNewWordDraft('');
              setNewWordTemplateIds([]);
            }}
          >
            <svg
              className="ol-vocab-add-icon"
              width={15}
              height={15}
              viewBox="0 0 24 24"
              fill="currentColor"
              aria-hidden="true"
              focusable="false"
            >
              <path d="M11 5h2v6h6v2h-6v6h-2v-6H5v-2h6z" />
            </svg>
          </button>
        </div>
        <div className="ol-vocab-filter-actions">
          <Segmented
            className="ol-vocab-filters"
            label={t('vocab.title')}
            value={filter}
            onChange={setFilter}
            compact
            options={[
              { value: 'all', label: t('vocab.filter.all') },
              { value: 'auto', label: t('vocab.filter.auto'), icon: <Icon name="sparkle" size={13} /> },
              { value: 'manual', label: t('vocab.filter.manual'), icon: <Icon name="feather" size={13} /> },
            ]}
          />
          <VocabularySelectionToggle
            selecting={selecting}
            disabled={batchBusy}
            onToggle={toggleSelectionMode}
            onSelectAll={selectAllVisible}
          />
        </div>
      </div>

      {error && (
        <div
          role="alert"
          style={{
            display: 'flex',
            alignItems: 'center',
            justifyContent: 'space-between',
            gap: 10,
            padding: '8px 12px',
            marginBottom: 12,
            borderRadius: 'var(--ol-r-md)',
            border: '0.5px solid rgba(239,68,68,0.22)',
            background: 'rgba(239,68,68,0.07)',
            color: 'var(--ol-red, #ef4444)',
            fontSize: 12,
            lineHeight: 1.5,
          }}
        >
          <span>{error}</span>
        </div>
      )}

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
          {!loading && !error && visibleEntries.length === 0 && (
            <div style={{ fontSize: 12, color: 'var(--ol-ink-4)', gridColumn: '1 / -1' }}>
              {needle ? t('vocab.searchEmpty') : t('vocab.empty')}
            </div>
          )}
          {visibleEntries.map((entry) => (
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
            <div style={{ marginTop: 8, fontSize: 12, color: 'var(--ol-red, #ef4444)' }}>
              {editError}
            </div>
          )}
          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}>
            <Btn variant="ghost" onClick={() => setEditingEntry(null)}>
              {t('common.cancel')}
            </Btn>
            <Btn variant="primary" onClick={() => void saveEdit()}>
              {t('vocab.editSave')}
            </Btn>
          </div>
        </ModalShell>
      )}

      {/* New-word modal: direct input + preset template multi-select */}
      {newWordMount.mounted && (
        <ModalShell
          title={t('vocab.newWordTitle')}
          desc={t('vocab.newWordDesc')}
          closing={newWordMount.closing}
          onClose={() => setNewWordOpen(false)}
        >
          <div style={{ display: 'flex', gap: 8 }}>
            <TextField
              autoFocus
              value={newWordDraft}
              onChange={(e) => setNewWordDraft(e.target.value)}
              onKeyDown={(e) => {
                if (e.key === 'Enter') {
                  e.preventDefault();
                  void addNewWord();
                }
              }}
              placeholder={t('vocab.newWordInputPlaceholder')}
              style={{ height: 38, flex: 1 }}
            />
            <Btn
              variant="primary"
              icon={wordAdded ? 'check' : 'plus'}
              onClick={() => void addNewWord()}
              style={{
                borderRadius: 8,
                height: 38,
                minWidth: 92,
                justifyContent: 'center',
              }}
            >
              {wordAdded ? t('common.saved') : t('common.add')}
            </Btn>
          </div>
          <div
            style={{
              marginTop: 16,
              fontSize: 12.5,
              fontWeight: 'var(--ol-font-weight-semibold)',
              color: 'var(--ol-ink-2)',
            }}
          >
            {t('vocab.newWordTemplates')}
          </div>
          <div style={{ marginTop: 8, display: 'grid', gap: 8 }}>
            {presets.map((p) => {
              const checked = newWordTemplateIds.includes(p.id);
              return (
                <button
                  key={p.id}
                  type="button"
                  className="ol-pressable"
                  aria-pressed={checked}
                  onClick={() =>
                    setNewWordTemplateIds((prev) =>
                      prev.includes(p.id) ? prev.filter((x) => x !== p.id) : [...prev, p.id],
                    )
                  }
                  style={{
                    display: 'flex',
                    alignItems: 'center',
                    gap: 10,
                    textAlign: 'left',
                    padding: '10px 12px',
                    borderRadius: 'var(--ol-r-md)',
                    fontFamily: 'inherit',
                    border: checked
                      ? '1px solid var(--ol-blue)'
                      : '0.5px solid var(--ol-line-strong)',
                    background: checked ? 'var(--ol-blue-soft)' : 'var(--ol-surface)',
                    cursor: 'default',
                    transition:
                      'background var(--duration-hover) var(--ease-out), border-color var(--duration-hover) var(--ease-out), transform var(--duration-hover) var(--ease-out)',
                  }}
                >
                  <span style={{ minWidth: 0, flex: 1 }}>
                    <span
                      style={{
                        display: 'block',
                        fontSize: 13,
                        fontWeight: 'var(--ol-font-weight-semibold)',
                        color: 'var(--ol-ink)',
                      }}
                    >
                      {p.name}
                    </span>
                    <span
                      style={{
                        display: 'block',
                        marginTop: 2,
                        fontSize: 11.5,
                        color: 'var(--ol-ink-4)',
                        overflow: 'hidden',
                        textOverflow: 'ellipsis',
                        whiteSpace: 'nowrap',
                      }}
                    >
                      {p.phrases.join(' · ')}
                    </span>
                  </span>
                  <span style={{ flexShrink: 0, fontSize: 11.5, color: 'var(--ol-ink-4)' }}>
                    {t('vocab.newWordTemplateCount', { count: p.phrases.length })}
                  </span>
                  {checked && <Icon name="check" size={14} />}
                </button>
              );
            })}
          </div>
          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}>
            <Btn variant="ghost" onClick={() => setNewWordOpen(false)}>
              {t('common.close')}
            </Btn>
            <Btn
              variant="primary"
              onClick={() => void applyNewWordTemplates()}
              disabled={newWordTemplateIds.length === 0}
            >
              {t('vocab.newWordAddSelected')}
            </Btn>
          </div>
        </ModalShell>
      )}
    </div>
  );
}

interface ModalShellProps {
  title: string;
  desc?: string;
  /** Keeps the closing card mounted until its exit finishes. */
  closing?: boolean;
  onClose: () => void;
  children: React.ReactNode;
}

function ModalShell({ title, desc, closing = false, onClose, children }: ModalShellProps) {
  const { t } = useTranslation();
  const titleId = useId();
  const descId = useId();
  return (
    <Modal
      onClose={onClose}
      closing={closing}
      width="min(440px, 100%)"
      style={{ padding: 20 }}
      motionVariant="pop"
      backdrop="blur-only"
      cardClassName="ol-vocab-dialog"
      labelledBy={titleId}
      describedBy={desc ? descId : undefined}
    >
      <div
        style={{
          display: 'flex',
          alignItems: 'flex-start',
          justifyContent: 'space-between',
          gap: 12,
          marginBottom: desc ? 4 : 14,
        }}
      >
        <div style={{ minWidth: 0 }}>
          <div
            id={titleId}
            style={{
              fontSize: 15,
              fontWeight: 'var(--ol-font-weight-demibold)',
              color: 'var(--ol-ink)',
            }}
          >
            {title}
          </div>
          {desc && (
            <div
              id={descId}
              style={{ marginTop: 4, fontSize: 12.5, color: 'var(--ol-ink-3)', lineHeight: 1.5 }}
            >
              {desc}
            </div>
          )}
        </div>
        <Btn
          variant="ghost"
          size="sm"
          iconOnly
          aria-label={t('common.close')}
          onClick={onClose}
        >
          <Icon name="close" size={14} />
        </Btn>
      </div>
      <div style={{ marginTop: 12 }}>{children}</div>
    </Modal>
  );
}

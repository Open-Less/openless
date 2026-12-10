import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type ReactNode,
} from 'react';
import { useTranslation } from 'react-i18next';
import type { DictionaryEntry, VocabPreset } from '../../api/contracts';
import {
  appendVocabPhrases,
  deleteVocabGroup,
  listVocab,
  listVocabGroups,
  setActiveVocabGroup,
  writeVocabGroup,
} from '../../api/vocabulary';
import { listenVocabularyChanges } from '../../api/vocabulary-events';
import { ExpandingSearch } from '../../components/ExpandingSearch';
import { Icon } from '../../components/Icon';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { toUserFacingError } from '../../lib/userFacingError';
import { useProgressiveListRows } from '../../lib/useInitialListRows';
import { Button } from '../../ui/controls/Button';
import { Segmented } from '../../ui/controls/Segmented';
import { FieldFrame, TextField } from '../../ui/controls/TextField';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { useInteraction } from '../../ui/overlays/InteractionProvider';
import { VocabularyBatchImport } from './VocabularyBatchImport';
import { VocabularyDialog } from './VocabularyDialog';
import {
  useAddVocabularyWordDialog,
  useOfficialVocabPresets,
} from './VocabularyAddWordDialog';
import { VocabularyMoreMenu, VocabularySelectionFooter } from './VocabularySelectionControls';
import { VocabularyWordCard } from './VocabularyWordCard';

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'object' && error !== null && 'message' in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === 'string') return message;
  }
  return String(error);
}

type GroupDialog =
  | { kind: 'edit'; group: VocabPreset | null }
  | { kind: 'import'; group: VocabPreset | null; existing: string[] };

function newGroupId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return `user-${Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')}`;
}

export function VocabularyGroups({
  renderPageHeader,
  renderDefault,
}: {
  renderPageHeader: (right?: ReactNode) => ReactNode;
  renderDefault: (controls: {
    groupStrip: ReactNode;
    onOpenImport: () => void;
  }) => ReactNode;
}) {
  const { t } = useTranslation();
  const { confirm, notify } = useInteraction('vocabulary');
  const presets = useOfficialVocabPresets(true);
  const openAddWordDialog = useAddVocabularyWordDialog();
  const [state, setState] = useState<Awaited<ReturnType<typeof listVocabGroups>> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [pendingKey, setPendingKey] = useState<string | null>(null);
  const [dialog, setDialog] = useState<GroupDialog | null>(null);
  const generation = useRef(0);
  const [activeId, groups] = state ?? [null, []];
  const active = groups.find((group) => group.id === activeId) ?? null;
  const defaultName = t('vocabGroups.default');
  const activeKey = active ? `group:${active.id}` : 'default';

  const refresh = useCallback(async () => {
    const request = ++generation.current;
    try {
      const next = await listVocabGroups();
      if (request === generation.current) {
        setState(next);
        setError(null);
      }
    } catch (error) {
      if (request === generation.current) setError(formatError(error));
    }
  }, []);

  useEffect(() => {
    let disposed = false;
    let stop: (() => void) | undefined;
    void listenVocabularyChanges(() => {
      if (!disposed) void refresh();
    })
      .then((unlisten) => {
        if (disposed) unlisten();
        else stop = unlisten;
      })
      .catch((error) => console.warn('[vocabulary] could not subscribe to group changes', error))
      .finally(() => {
        if (!disposed) void refresh();
      });
    return () => {
      disposed = true;
      generation.current++;
      stop?.();
    };
  }, [refresh]);

  const choose = async (value: string) => {
    if (value === 'new') {
      setDialog({ kind: 'edit', group: null });
      return;
    }
    if (value === activeKey) return;
    setPendingKey(value);
    setBusy(true);
    setError(null);
    try {
      await setActiveVocabGroup(value === 'default' ? null : value.slice('group:'.length));
      await refresh();
    } catch (error) {
      setError(formatError(error));
    } finally {
      setPendingKey(null);
      setBusy(false);
    }
  };

  const removeGroup = async (group: VocabPreset) => {
    const ok = await confirm({
      title: t('vocabGroups.delete'),
      description: t('vocabGroups.deleteConfirm', { name: group.name }),
      confirmLabel: t('common.delete'),
      cancelLabel: t('common.cancel'),
      tone: 'danger',
    });
    if (!ok) return;
    setBusy(true);
    setError(null);
    try {
      await deleteVocabGroup(group.id);
      setDialog(null);
      notify({ state: 'deleted', message: t('vocab.deleted') });
      await refresh();
    } catch (error) {
      setError(formatError(error));
    } finally {
      setBusy(false);
    }
  };

  const openImport = async () => {
    setBusy(true);
    setError(null);
    try {
      const existing = active?.phrases ?? (await listVocab()).map((entry) => entry.phrase);
      setDialog({ kind: 'import', group: active, existing });
    } catch (error) {
      setError(formatError(error));
    } finally {
      setBusy(false);
    }
  };

  const finish = async (message: string) => {
    await refresh();
    setDialog(null);
    notify({ state: 'saved', message });
  };

  const stripOptions = [
    {
      value: 'new',
      label: '',
      icon: <KubaiLineIcon name="plus" size={14} />,
      title: t('vocabGroups.create'),
      ariaLabel: t('vocabGroups.create'),
    },
    ...[...groups]
      .filter(({ id }) => id)
      .reverse()
      .map(({ id, name }) => ({ value: `group:${id}`, label: name, title: name })),
    { value: 'default', label: defaultName, title: defaultName },
  ];
  const stripValue = dialog?.kind === 'edit' && dialog.group === null ? 'new' : (pendingKey ?? activeKey);

  const groupStrip = (
    <div className="ol-vocab-group-bar">
      <Segmented
        compact
        scrollable
        persistKey="vocab-group-strip"
        label={t('vocabGroups.active')}
        value={stripValue}
        disabled={busy || !state}
        options={stripOptions}
        className="ol-vocab-group-strip"
        optionClassName="ol-vocab-group-strip-option"
        onChange={(value) => void choose(value)}
      />
    </div>
  );

  return (
    <>
      {!state && !error && (
        <>
          {renderPageHeader()}
          <div
            role="status"
            aria-busy="true"
            aria-label={t('common.loading')}
            className="ol-vocab-group-skeleton"
          >
            <div className="ol-vocab-group-skeleton-bar">
              <div className="ol-skeleton" style={{ width: 84, height: 34, borderRadius: 999 }} />
              <div className="ol-skeleton" style={{ width: 220, height: 34, borderRadius: 999 }} />
              <div className="ol-skeleton" style={{ width: 96, height: 34, borderRadius: 999 }} />
            </div>
            <div className="ol-grid-12 ol-vocab-grid">
              {Array.from({ length: 6 }, (_, index) => (
                <div
                  key={index}
                  className="ol-skeleton"
                  aria-hidden="true"
                  style={{ height: 42, borderRadius: 'var(--ol-r-lg)' }}
                />
              ))}
            </div>
          </div>
        </>
      )}
      {error && !state && (() => {
        const friendly = toUserFacingError(error, 'vocab');
        return (
          <>
            {renderPageHeader()}
            <EmptyState
              size="page"
              kind="failed"
              icon="circle-alert"
              title={friendly.title}
              description={friendly.description}
              details={friendly.details}
              primaryAction={{
                label: t('emptyStates.tryAgain'),
                variant: 'secondary',
                retry: true,
                loading: busy,
                onClick: () => void refresh(),
              }}
            />
          </>
        );
      })()}
      {state &&
        !active &&
        renderDefault({
          groupStrip,
          onOpenImport: () => void openImport(),
        })}
      {active && (
        <CustomGroupVocabulary
          key={active.id}
          group={active}
          presets={presets}
          busy={busy}
          error={error}
          renderPageHeader={renderPageHeader}
          groupStrip={groupStrip}
          onRetry={() => void refresh()}
          onOpenAddWord={(initialPresetId) => {
            const targetGroup = active;
            void openAddWordDialog({
              targetName: targetGroup.name,
              presets,
              initialSelectedPresetIds: initialPresetId ? [initialPresetId] : [],
              initialOpenPresets: Boolean(initialPresetId),
              onAddWord: async (phrase) => {
                const added = await appendVocabPhrases(targetGroup.id, [phrase]);
                await refresh();
                notify({
                  state: 'saved',
                  message: t('vocabGroups.importSummary', { added, skipped: 1 - added }),
                });
              },
              onApplyPresets: async (selected) => {
                const phrases = selected.flatMap((preset) => preset.phrases);
                const added = await appendVocabPhrases(targetGroup.id, phrases);
                await refresh();
                notify({
                  state: 'saved',
                  message: t('vocabGroups.importSummary', {
                    added,
                    skipped: phrases.length - added,
                  }),
                });
              },
            });
          }}
          onOpenImport={() => void openImport()}
          onOpenEditGroup={() => setDialog({ kind: 'edit', group: active })}
          onDeleteGroup={() => void removeGroup(active)}
          onUpdateGroup={async (nextGroup, message) => {
            await writeVocabGroup(active, nextGroup);
            if (message) notify({ state: 'saved', message });
            await refresh();
          }}
        />
      )}
      {dialog?.kind === 'import' && (
        <VocabularyBatchImport
          targetName={dialog.group?.name ?? defaultName}
          existing={dialog.existing}
          onClose={() => setDialog(null)}
          onImport={async (phrases, skipped) => {
            const added = await appendVocabPhrases(dialog.group?.id ?? null, phrases);
            await finish(
              t('vocabGroups.importSummary', { added, skipped: skipped + phrases.length - added }),
            );
          }}
        />
      )}
      {dialog?.kind === 'edit' && (
        <GroupEditor
          group={dialog.group}
          onClose={() => setDialog(null)}
          onDelete={dialog.group ? () => void removeGroup(dialog.group!) : undefined}
          onSave={async (draft) => {
            const created = dialog.group === null;
            const saved = await writeVocabGroup(dialog.group, draft);
            if (created) {
              await setActiveVocabGroup(saved.id);
            }
            await finish(t('common.saved'));
          }}
        />
      )}
    </>
  );
}

function CustomGroupVocabulary({
  group,
  presets,
  busy,
  error,
  renderPageHeader,
  groupStrip,
  onRetry,
  onOpenAddWord,
  onOpenImport,
  onOpenEditGroup,
  onDeleteGroup,
  onUpdateGroup,
}: {
  group: VocabPreset;
  presets: VocabPreset[];
  busy: boolean;
  error: string | null;
  renderPageHeader: (right?: ReactNode) => ReactNode;
  groupStrip: ReactNode;
  onRetry: () => void;
  onOpenAddWord: (initialPresetId?: string) => void;
  onOpenImport: () => void;
  onOpenEditGroup: () => void;
  onDeleteGroup: () => void;
  onUpdateGroup: (next: VocabPreset, message?: string) => Promise<void>;
}) {
  const { t } = useTranslation();
  const { confirm } = useInteraction('vocabulary');
  const [query, setQuery] = useState('');
  const [filter, setFilter] = useState<'all' | 'auto' | 'manual'>('all');
  const [selecting, setSelecting] = useState(false);
  const [selectedIds, setSelectedIds] = useState<Set<string>>(() => new Set());
  const [mutating, setMutating] = useState(false);
  const [editingPhrase, setEditingPhrase] = useState<string | null>(null);
  const [editDraft, setEditDraft] = useState('');
  const [editError, setEditError] = useState<string | null>(null);
  const selectionAnchor = useRef<string | null>(null);

  const entries = useMemo<DictionaryEntry[]>(
    () =>
      group.phrases.map((phrase, index) => ({
        id: `${group.id}:${index}:${phrase}`,
        phrase,
        note: null,
        enabled: true,
        hits: 0,
        createdAt: '',
      })),
    [group.id, group.phrases],
  );

  useEffect(() => {
    const valid = new Set(entries.map((entry) => entry.id));
    setSelectedIds((current) => {
      const filtered = [...current].filter((id) => valid.has(id));
      return filtered.length === current.size ? current : new Set(filtered);
    });
  }, [entries]);

  const needle = query.trim().toLowerCase();
  const visibleEntries = useMemo(
    () =>
      filter === 'auto'
        ? []
        : entries.filter((entry) => !needle || entry.phrase.toLowerCase().includes(needle)),
    [entries, filter, needle],
  );

  const toggleSelectionMode = () => {
    setSelecting((current) => {
      if (current) {
        setSelectedIds(new Set());
        selectionAnchor.current = null;
      }
      return !current;
    });
  };

  const toggleSelection = (id: string, extend: boolean) => {
    setSelectedIds((current) => {
      const next = new Set(current);
      if (extend && selectionAnchor.current) {
        const from = visibleEntries.findIndex((entry) => entry.id === selectionAnchor.current);
        const to = visibleEntries.findIndex((entry) => entry.id === id);
        if (from >= 0 && to >= 0) {
          const [start, end] = from < to ? [from, to] : [to, from];
          for (let i = start; i <= end; i++) next.add(visibleEntries[i].id);
          return next;
        }
      }
      if (next.has(id)) next.delete(id);
      else next.add(id);
      selectionAnchor.current = id;
      return next;
    });
  };

  const selectAllVisible = () => {
    setSelectedIds((current) => {
      const next = new Set(current);
      visibleEntries.forEach((entry) => next.add(entry.id));
      return next;
    });
  };

  const removeEntries = async (ids: string[], single?: DictionaryEntry) => {
    const idSet = new Set(ids);
    const toRemove = entries.filter((entry) => idSet.has(entry.id));
    if (toRemove.length === 0) return;
    const ok = await confirm({
      title: single
        ? t('vocab.deleteWord', { phrase: single.phrase })
        : t('vocab.deleteSelected', { count: toRemove.length }),
      description: t('vocab.deleteScope'),
      confirmLabel: t('common.delete'),
      cancelLabel: t('common.cancel'),
      tone: 'danger',
    });
    if (!ok) return;
    setMutating(true);
    try {
      const remaining = entries
        .filter((entry) => !idSet.has(entry.id))
        .map((entry) => entry.phrase);
      await onUpdateGroup({ ...group, phrases: remaining }, t('vocab.deleted'));
      setSelectedIds(new Set());
      if (!single) setSelecting(false);
    } finally {
      setMutating(false);
    }
  };

  const saveEdit = async () => {
    if (!editingPhrase) return;
    const trimmed = editDraft.trim();
    if (!trimmed) {
      setEditError(t('vocab.editEmpty'));
      return;
    }
    if (trimmed === editingPhrase) {
      setEditingPhrase(null);
      return;
    }
    setMutating(true);
    setEditError(null);
    try {
      const nextPhrases = group.phrases.map((phrase) =>
        phrase === editingPhrase ? trimmed : phrase,
      );
      await onUpdateGroup({ ...group, phrases: nextPhrases }, t('common.saved'));
      setEditingPhrase(null);
    } catch (err) {
      setEditError(formatError(err));
    } finally {
      setMutating(false);
    }
  };

  const isBusy = busy || mutating;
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
    resetKey: `${group.id}\0${filter}\0${needle}`,
    scrollRootRef: scrollRef,
  });

  return (
    <>
      {renderPageHeader(
        <VocabularyMoreMenu
          selecting={selecting}
          disabled={isBusy}
          onToggleSelect={toggleSelectionMode}
          onSelectAll={selectAllVisible}
          onImport={onOpenImport}
          onEditGroup={onOpenEditGroup}
          onDeleteGroup={onDeleteGroup}
        />,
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
          <Button
            variant="blue"
            size="sm"
            data-ol-round=""
            iconOnly
            className="ol-vocab-add"
            ariaLabel={t('vocab.newWord')}
            title={t('vocab.newWord')}
            disabled={isBusy}
            onClick={() => onOpenAddWord()}
          >
            <KubaiLineIcon name="plus" size={16} />
          </Button>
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
        </div>
      </div>

      {error && (() => {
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
                retry: true,
                loading: isBusy,
                onClick: onRetry,
              }}
            />
          </div>
        );
      })()}

      <div ref={scrollRef} className="ol-thinscroll ol-scroll-fade ol-vocab-scroll" style={{ flex: 1, minHeight: 0 }}>
        {group.phrases.length === 0 ? (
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
              onClick: () => onOpenAddWord(),
            }}
            secondaryAction={
              presets.length > 0
                ? {
                    label: t('emptyStates.firstUse.vocabPreset'),
                    onClick: () => onOpenAddWord(presets[0].id),
                  }
                : undefined
            }
          />
        ) : visibleEntries.length === 0 ? (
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
              label: needle ? t('emptyStates.clearSearch') : t('vocab.filter.all'),
              variant: 'secondary',
              onClick: () => {
                if (needle) setQuery('');
                else setFilter('all');
              },
            }}
          />
        ) : (
          <div className="ol-grid-12 ol-vocab-grid">
            {renderedEntries.map((entry) => (
              <VocabularyWordCard
                key={entry.id}
                entry={entry}
                auto={false}
                removing={isBusy}
                selected={selectedIds.has(entry.id)}
                selecting={selecting}
                cardRef={() => {}}
                onSelect={(extend) => toggleSelection(entry.id, extend)}
                onToggle={() => {}}
                onEdit={() => {
                  setEditingPhrase(entry.phrase);
                  setEditDraft(entry.phrase);
                  setEditError(null);
                }}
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
        )}
      </div>

      <VocabularySelectionFooter
        selecting={selecting}
        batchBusy={isBusy}
        canSelectMore={canSelectMore}
        selectedCount={selectedCount}
        onSelectAll={selectAllVisible}
        onRemove={() => void removeEntries([...selectedIds])}
      />

      {editingPhrase !== null && (
        <VocabularyDialog
          title={t('vocab.editTitle')}
          onClose={() => {
            if (!mutating) setEditingPhrase(null);
          }}
        >
          <TextField
            autoFocus
            value={editDraft}
            disabled={mutating}
            onChange={(event) => {
              setEditDraft(event.target.value);
              setEditError(null);
            }}
            onKeyDown={(event) => {
              if (event.key === 'Enter') {
                event.preventDefault();
                void saveEdit();
              }
            }}
            style={{ height: 40 }}
          />
          {editError && (
            <div style={{ marginTop: 8, fontSize: 12, color: 'var(--ol-err)' }}>{editError}</div>
          )}
          <div style={{ display: 'flex', justifyContent: 'flex-end', gap: 8, marginTop: 18 }}>
            <Button variant="ghost" disabled={mutating} onClick={() => setEditingPhrase(null)}>
              {t('common.cancel')}
            </Button>
            <Button variant="blue" disabled={mutating} onClick={() => void saveEdit()}>
              {t('vocab.editSave')}
            </Button>
          </div>
        </VocabularyDialog>
      )}
    </>
  );
}

function GroupEditor({
  group,
  onClose,
  onDelete,
  onSave,
}: {
  group: VocabPreset | null;
  onClose: () => void;
  onDelete?: () => void;
  onSave: (draft: VocabPreset) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(group?.name ?? '');
  const [id] = useState(() => group?.id ?? newGroupId());
  const [draft, setDraft] = useState(group?.phrases.join('\n') ?? '');
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const canSave = !busy && !!name.trim();
  const title = t(group ? 'vocabGroups.edit' : 'vocabGroups.create');

  return (
    <VocabularyDialog
      title={title}
      onClose={() => {
        if (!busy) onClose();
      }}
    >
      <form
        className="ol-vocab-group-form"
        onSubmit={async (event) => {
          event.preventDefault();
          if (!canSave) return;
          setBusy(true);
          setError(null);
          try {
            const original = group?.phrases ?? [];
            const phrases =
              draft === original.join('\n') ? original : draft.split(/\r\n|\n|\r/);
            await onSave({ id, name, phrases });
          } catch (error) {
            setError(formatError(error));
            setBusy(false);
          }
        }}
      >
        <label>
          {t('vocabGroups.name')}
          <TextField
            autoFocus
            value={name}
            disabled={busy}
            onChange={(event) => setName(event.target.value)}
          />
        </label>
        <label>
          {t('vocabGroups.lines')}
          <FieldFrame className="ol-vocab-textarea-frame">
            <textarea
              className="ol-field-control ol-vocab-textarea"
              rows={8}
              value={draft}
              disabled={busy}
              onChange={(event) => setDraft(event.target.value)}
            />
          </FieldFrame>
        </label>
        {error && (
          <p className="ol-vocab-group-error" role="alert">
            {error}
          </p>
        )}
        <div className={onDelete ? 'ol-vocab-group-footer ol-vocab-group-footer-split' : 'ol-vocab-group-footer'}>
          {onDelete && (
            <Button
              variant="ghost"
              tone="danger"
              disabled={busy}
              onClick={onDelete}
            >
              <KubaiLineIcon name="trash" size={14} />
              <span>{t('vocabGroups.delete')}</span>
            </Button>
          )}
          <div className="ol-vocab-group-footer-actions">
            <Button variant="ghost" disabled={busy} onClick={onClose}>
              {t('common.cancel')}
            </Button>
            <Button type="submit" variant="blue" disabled={!canSave}>
              {t('vocab.editSave')}
            </Button>
          </div>
        </div>
      </form>
    </VocabularyDialog>
  );
}

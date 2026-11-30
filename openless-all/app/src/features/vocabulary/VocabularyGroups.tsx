import { useCallback, useEffect, useRef, useState, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import type { VocabPreset } from '../../api/contracts';
import {
  appendVocabPhrases,
  listVocab,
  listVocabGroups,
  setActiveVocabGroup,
  writeVocabGroup,
} from '../../api/vocabulary';
import { listenVocabularyChanges } from '../../api/vocabulary-events';
import { Button } from '../../ui/controls/Button';
import { Select } from '../../ui/controls/Select';
import { TextField } from '../../ui/controls/TextField';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { useInteraction } from '../../ui/overlays/InteractionProvider';
import { VocabularyBatchImport } from './VocabularyBatchImport';
import { VocabularyDialog } from './VocabularyDialog';

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'object' && error !== null && 'message' in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === 'string') return message;
  }
  return String(error);
}

type GroupDialog =
  | { kind: 'edit' | 'word'; group: VocabPreset | null }
  | { kind: 'import'; group: VocabPreset | null; existing: string[] };

function newGroupId() {
  const bytes = crypto.getRandomValues(new Uint8Array(16));
  return `user-${Array.from(bytes, (byte) => byte.toString(16).padStart(2, '0')).join('')}`;
}

export function VocabularyGroups({
  renderHeader,
  renderDefault,
}: {
  renderHeader: (actions: ReactNode) => ReactNode;
  renderDefault: () => ReactNode;
}) {
  const { t } = useTranslation();
  const { notify } = useInteraction('vocabulary');
  const [state, setState] = useState<Awaited<ReturnType<typeof listVocabGroups>> | null>(null);
  const [error, setError] = useState<string | null>(null);
  const [busy, setBusy] = useState(false);
  const [dialog, setDialog] = useState<GroupDialog | null>(null);
  const generation = useRef(0);
  const [activeId, groups] = state ?? [null, []];
  const active = groups.find((group) => group.id === activeId) ?? null;
  const defaultName = t('vocabGroups.default');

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
    setBusy(true);
    setError(null);
    try {
      await setActiveVocabGroup(value === 'default' ? null : value.slice('group:'.length));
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
    setDialog(null);
    notify({ state: 'saved', message });
    await refresh();
  };

  return (
    <>
      {renderHeader(
        <div className="ol-vocab-group-actions">
          <Button
            size="sm"
            variant="secondary"
            disabled={busy || !state}
            onClick={() => void openImport()}
          >
            {t('vocabGroups.import')}
          </Button>
          <Select
            ariaLabel={t('vocabGroups.active')}
            value={active ? `group:${active.id}` : 'default'}
            disabled={busy || !state}
            onChange={(value) => void choose(value)}
            options={[
              { value: 'default', label: defaultName },
              ...groups
                .filter(({ id }) => id)
                .map(({ id, name }) => ({ value: `group:${id}`, label: name })),
              { value: 'new', label: t('vocabGroups.create') },
            ]}
          />
        </div>,
      )}
      {error && (
        <div className="ol-vocab-group-actions">
          <p role="alert" className="ol-vocab-group-error">
            {error}
          </p>
          <Button size="sm" variant="secondary" onClick={() => void refresh()}>
            {t('vocabGroups.reload')}
          </Button>
        </div>
      )}
      {!state && !error && (
        <p className="ol-vocab-group-status" role="status">
          {t('common.loading')}
        </p>
      )}
      {state && !active && renderDefault()}
      {active && (
        <>
          <div className="ol-vocab-group-actions">
            <Button
              size="sm"
              variant="blue"
              onClick={() => setDialog({ kind: 'word', group: active })}
            >
              {t('vocab.newWord')}
            </Button>
            <Button
              size="sm"
              variant="secondary"
              onClick={() => setDialog({ kind: 'edit', group: active })}
            >
              {t('vocabGroups.edit')}
            </Button>
          </div>
          <div className="ol-thinscroll ol-vocab-group-scroll">
            {active.phrases.length === 0 ? (
              <EmptyState
                size="page"
                kind="first-use"
                wireframe="vocab-grid"
                title={t('emptyStates.firstUse.vocabTitle')}
                description={t('emptyStates.firstUse.vocabDesc')}
              />
            ) : (
              <ul className="ol-vocab-group-words">
                {active.phrases.map((phrase, index) => (
                  <li key={index}>{phrase}</li>
                ))}
              </ul>
            )}
          </div>
        </>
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
      {dialog && dialog.kind !== 'import' && (
        <GroupEditor
          group={dialog.group}
          single={dialog.kind === 'word'}
          onClose={() => setDialog(null)}
          onSave={async (draft) => {
            if (dialog.kind === 'word' && dialog.group) {
              const added = await appendVocabPhrases(dialog.group.id, draft.phrases);
              await finish(t('vocabGroups.importSummary', { added, skipped: 1 - added }));
              return;
            }
            await writeVocabGroup(dialog.group, draft);
            await finish(t('common.saved'));
          }}
        />
      )}
    </>
  );
}

function GroupEditor({
  group,
  single,
  onClose,
  onSave,
}: {
  group: VocabPreset | null;
  single: boolean;
  onClose: () => void;
  onSave: (draft: VocabPreset) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [name, setName] = useState(group?.name ?? '');
  const [id] = useState(() => group?.id ?? newGroupId());
  const [draft, setDraft] = useState(single ? '' : (group?.phrases.join('\n') ?? ''));
  const [busy, setBusy] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const canSave = !busy && (single ? !!draft.trim() : !!name.trim());
  const title = single ? t('vocab.newWord') : t(group ? 'vocabGroups.edit' : 'vocabGroups.create');

  return (
    <VocabularyDialog
      title={title}
      desc={single ? group?.name : undefined}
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
            const phrases = single
              ? [draft]
              : draft === original.join('\n')
                ? original
                : draft.split(/\r\n|\n|\r/);
            await onSave({ id, name, phrases });
          } catch (error) {
            setError(formatError(error));
            setBusy(false);
          }
        }}
      >
        {single ? (
          <TextField
            autoFocus
            aria-label={t('vocab.newWord')}
            value={draft}
            disabled={busy}
            onChange={(event) => setDraft(event.target.value)}
          />
        ) : (
          <>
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
              <textarea
                className="ol-field"
                rows={8}
                value={draft}
                disabled={busy}
                onChange={(event) => setDraft(event.target.value)}
              />
            </label>
          </>
        )}
        {error && (
          <p className="ol-vocab-group-error" role="alert">
            {error}
          </p>
        )}
        <div className="ol-vocab-group-footer">
          <Button variant="ghost" disabled={busy} onClick={onClose}>
            {t('common.cancel')}
          </Button>
          <Button type="submit" variant="blue" disabled={!canSave}>
            {t(single ? 'common.add' : 'vocab.editSave')}
          </Button>
        </div>
      </form>
    </VocabularyDialog>
  );
}

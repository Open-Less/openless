import { useCallback, useEffect, useState } from 'react';
import { Popover } from '@base-ui/react/popover';
import { useTranslation } from 'react-i18next';
import type { VocabPreset } from '../../api/contracts';
import type { DialogActions } from '../../api/interaction';
import { Icon } from '../../components/Icon';
import { DEFAULT_VOCAB_PRESETS, loadVocabPresets } from '../../lib/vocabPresets';
import { Button } from '../../ui/controls/Button';
import { TextField } from '../../ui/controls/TextField';
import { usePopupViewport } from '../../ui/layout/AppViewport';
import { useInteraction } from '../../ui/overlays/InteractionProvider';

function formatError(error: unknown): string {
  if (error instanceof Error) return error.message;
  if (typeof error === 'object' && error !== null && 'message' in error) {
    const message = (error as { message: unknown }).message;
    if (typeof message === 'string') return message;
  }
  return String(error);
}

/** Shared official presets list for both the default dictionary and custom groups. */
export function useOfficialVocabPresets(officialOnly = true): VocabPreset[] {
  const [presets, setPresets] = useState<VocabPreset[]>(DEFAULT_VOCAB_PRESETS);
  useEffect(() => {
    let cancelled = false;
    void loadVocabPresets()
      .then((value) => {
        if (!cancelled) {
          setPresets(
            officialOnly
              ? value.filter((preset) => DEFAULT_VOCAB_PRESETS.some(({ id }) => id === preset.id))
              : value,
          );
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, [officialOnly]);
  return presets;
}

export interface AddWordDialogOptions {
  targetName?: string;
  presets: VocabPreset[];
  initialSelectedPresetIds?: string[];
  initialOpenPresets?: boolean;
  onAddWord: (phrase: string) => Promise<void>;
  onApplyPresets: (selected: VocabPreset[]) => Promise<void>;
}

/** Programmatic API for the unified add-word + scrollable preset submenu dialog. */
export function useAddVocabularyWordDialog() {
  const { t } = useTranslation();
  const { openDialog } = useInteraction('vocabulary');

  return useCallback(
    (options: AddWordDialogOptions) =>
      openDialog<boolean>({
        title: t('vocab.newWordTitle'),
        description: options.targetName,
        width: 'min(420px, 100%)',
        render: (actions) => <AddWordDialogBody options={options} actions={actions} />,
      }),
    [openDialog, t],
  );
}

function AddWordDialogBody({
  options,
  actions,
}: {
  options: AddWordDialogOptions;
  actions: DialogActions<boolean>;
}) {
  const { t } = useTranslation();
  const { boundary, container } = usePopupViewport();
  const [draft, setDraft] = useState('');
  const [adding, setAdding] = useState(false);
  const [addedFlash, setAddedFlash] = useState(false);
  const [applying, setApplying] = useState(false);
  const [error, setError] = useState<string | null>(null);
  const [selectedIds, setSelectedIds] = useState<string[]>(
    () => options.initialSelectedPresetIds ?? [],
  );
  const [menuOpen, setMenuOpen] = useState(() => Boolean(options.initialOpenPresets));

  const submitWord = async () => {
    const phrase = draft.trim();
    if (!phrase || adding || applying) return;
    setAdding(true);
    setError(null);
    try {
      await options.onAddWord(phrase);
      setDraft('');
      setAddedFlash(true);
      window.setTimeout(() => setAddedFlash(false), 700);
    } catch (err) {
      setError(formatError(err));
    } finally {
      setAdding(false);
    }
  };

  const applyTemplates = async () => {
    const selected = options.presets.filter((preset) => selectedIds.includes(preset.id));
    if (selected.length === 0 || adding || applying) return;
    setApplying(true);
    setError(null);
    try {
      await options.onApplyPresets(selected);
      actions.resolve(true);
    } catch (err) {
      setError(formatError(err));
      setApplying(false);
    }
  };

  const togglePreset = (id: string) => {
    setSelectedIds((prev) =>
      prev.includes(id) ? prev.filter((item) => item !== id) : [...prev, id],
    );
  };

  const selectedPresets = options.presets.filter((preset) => selectedIds.includes(preset.id));
  const triggerSummary =
    selectedPresets.length > 0
      ? selectedPresets.map((preset) => preset.name).join(' · ')
      : t('vocab.newWordTemplates');

  return (
    <div className="ol-vocab-add-dialog">
      <div className="ol-vocab-add-input-row">
        <TextField
          autoFocus={!options.initialOpenPresets}
          value={draft}
          disabled={adding || applying}
          onChange={(event) => {
            setDraft(event.target.value);
            if (error) setError(null);
          }}
          onKeyDown={(event) => {
            if (event.key === 'Enter') {
              event.preventDefault();
              void submitWord();
            }
          }}
          placeholder={t('vocab.newWordInputPlaceholder')}
          aria-label={t('vocab.newWord')}
        />
        <Button
          variant="blue"
          size="sm"
          icon={addedFlash ? 'check' : 'plus'}
          disabled={adding || applying || !draft.trim()}
          onClick={() => void submitWord()}
          className="ol-vocab-add-submit"
        >
          {addedFlash ? t('common.saved') : t('common.add')}
        </Button>
      </div>

      {options.presets.length > 0 && (
        <Popover.Root open={menuOpen} onOpenChange={setMenuOpen}>
          <Popover.Trigger
            type="button"
            className="ol-select-trigger ol-vocab-preset-trigger"
            disabled={applying}
            aria-label={t('vocab.newWordTemplates')}
          >
            <span
              className="ol-select-value"
              data-placeholder={selectedPresets.length === 0 ? '' : undefined}
            >
              {triggerSummary}
            </span>
            {selectedPresets.length > 0 && (
              <span className="ol-vocab-preset-badge">{selectedPresets.length}</span>
            )}
            <Icon
              name="chevDown"
              size={11}
              className={menuOpen ? 'ol-vocab-preset-chev is-open' : 'ol-vocab-preset-chev'}
            />
          </Popover.Trigger>
          <Popover.Portal container={container} className="ol-popup-portal">
            <Popover.Positioner
              className="ol-select-positioner"
              positionMethod="fixed"
              collisionBoundary={boundary}
              side="bottom"
              align="start"
              sideOffset={6}
              collisionPadding={8}
              collisionAvoidance={{ side: 'flip', align: 'shift', fallbackAxisSide: 'none' }}
            >
              <Popover.Popup
                className="ol-select-popup ol-vocab-preset-popup"
                aria-label={t('vocab.newWordTemplates')}
              >
                <div className="ol-thinscroll ol-vocab-preset-list">
                  {options.presets.map((preset) => {
                    const checked = selectedIds.includes(preset.id);
                    return (
                      <button
                        key={preset.id}
                        type="button"
                        className="ol-vocab-preset-item"
                        aria-pressed={checked}
                        data-selected={checked ? 'true' : undefined}
                        onClick={() => togglePreset(preset.id)}
                      >
                        <span className="ol-vocab-preset-item-body">
                          <span className="ol-vocab-preset-item-head">
                            <span className="ol-vocab-preset-item-name">{preset.name}</span>
                            <span className="ol-vocab-preset-item-count">
                              {t('vocab.newWordTemplateCount', { count: preset.phrases.length })}
                            </span>
                          </span>
                          <span className="ol-vocab-preset-item-preview">
                            {preset.phrases.join(' · ')}
                          </span>
                        </span>
                        <span className="ol-vocab-preset-item-check" aria-hidden="true">
                          {checked && <Icon name="check" size={13} />}
                        </span>
                      </button>
                    );
                  })}
                </div>
              </Popover.Popup>
            </Popover.Positioner>
          </Popover.Portal>
        </Popover.Root>
      )}

      {error && (
        <p className="ol-vocab-group-error" role="alert">
          {error}
        </p>
      )}

      <div className="ol-vocab-add-footer">
        <Button variant="ghost" size="sm" disabled={applying} onClick={actions.cancel}>
          {t('common.close')}
        </Button>
        <Button
          variant="blue"
          size="sm"
          disabled={selectedIds.length === 0 || adding || applying}
          onClick={() => void applyTemplates()}
        >
          {t('vocab.newWordAddSelected')}
        </Button>
      </div>
    </div>
  );
}

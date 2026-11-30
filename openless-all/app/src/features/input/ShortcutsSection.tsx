import { TextField } from '../../ui/controls/TextField';
import { HeadingText } from '../../ui/layout/HeadingText';
import { Segmented } from '../../ui/controls/Segmented';
import { Fragment, useDeferredValue, useEffect, useState } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { ShortcutRecorder } from '../../components/ShortcutRecorder';
import { Kbd } from '../../components/Kbd';
import { SelectLite } from '../../components/ui/SelectLite';
import { PageSkeleton } from '../../components/ui/PageSkeleton';
import { Toggle } from '../../ui/controls/SettingRow';
import { getRuntimeOS } from '../../runtime/environment';
import {
  defaultDictationHotkey,
  defaultOpenAppShortcut,
  defaultSelectionPolishShortcut,
  defaultSwitchStyleShortcut,
  formatComboLabel,
  hotkeyModeSuffix,
} from '../../lib/hotkey';
import { listStylePacks } from '../../api/style-packs';
import {
  setDictationHotkey,
  setOpenAppHotkey,
  setQuickNoteHotkey,
  setSelectionPolishHotkey,
  setSkipAutoStyleHotkey,
  setStylePackHotkeys,
  setSwitchStyleHotkey,
  setTranslationHotkey,
} from '../../api/hotkeys';
import { getStylePackPresentation } from '../../lib/stylePackPresentation';
import type {
  PlatformCapabilities,
  ShortcutBinding,
  StylePack,
  StylePackHotkey,
} from '../../api/contracts';
import { useHotkeySettings } from '../../data/preferences';
import { supportsSkipAutoStyleHotkey } from './skipAutoStyleSettings';
import { Button } from '../../ui/controls/Button';
import { EmptyState } from '../../ui/feedback/EmptyState';
import { useInteraction } from '../../ui/overlays';
import type { DialogActions } from '../../api/interaction';

type PackOption = { value: string; label: string; disabled?: boolean };

function StylePackShortcutDialog({
  options,
  actions,
  onSave,
}: {
  options: PackOption[];
  actions: DialogActions<boolean>;
  onSave: (packId: string, binding: ShortcutBinding) => Promise<void>;
}) {
  const { t } = useTranslation();
  const [packId, setPackId] = useState('');
  return (
    <div className="ol-shortcut-pack-dialog">
      <SelectLite
        value={packId}
        options={options}
        onChange={setPackId}
        placeholder={t('settings.shortcuts.stylePackSelect')}
        ariaLabel={t('settings.shortcuts.stylePackSelect')}
      />
      <div className="ol-shortcut-pack-dialog-recorder">
        <ShortcutRecorder
          value={null}
          disabled={!packId}
          onSave={async (binding) => {
            await onSave(packId, binding);
            actions.resolve(true);
          }}
        />
      </div>
      <div className="ol-shortcut-pack-dialog-footer">
        <Button variant="ghost" size="md" onClick={actions.cancel}>
          {t('common.cancel')}
        </Button>
      </div>
    </div>
  );
}

export function ShortcutsSection({ platform }: { platform: PlatformCapabilities }) {
  const { t } = useTranslation();
  const os = getRuntimeOS();
  const { prefs, hotkey, capability, refresh, updatePrefs } = useHotkeySettings();
  const [packs, setPacks] = useState<StylePack[]>([]);
  const [query, setQuery] = useState('');
  const search = useDeferredValue(query.trim().toLocaleLowerCase());
  const [category, setCategory] = useState('all');
  const [status, setStatus] = useState('all');
  const { openDialog } = useInteraction('shortcuts-style-pack');
  const [error, setError] = useState('');
  const tr = (key: string) => t(`uiRefinement.${key}`);
  const stylePickerLabel = t('settings.shortcuts.skipAutoStylePicker');
  useEffect(() => {
    let cancelled = false;
    void listStylePacks()
      .then((items) => {
        if (!cancelled) setPacks(items);
      })
      .catch(() => {});
    return () => {
      cancelled = true;
    };
  }, []);
  if (!prefs || !hotkey) return <PageSkeleton rows={6} />;

  type Command = {
    id: string;
    label: string;
    desc?: string;
    searchLabel?: string;
    group: string;
    binding: ShortcutBinding | null;
    unavailable?: boolean;
    save: (binding: ShortcutBinding) => Promise<void>;
    disable?: () => Promise<void>;
    reset?: () => Promise<void>;
  };
  const commands: Command[] = [
    {
      id: 'dictation',
      label: t('settings.shortcuts.startStop'),
      desc: hotkeyModeSuffix(hotkey.mode),
      group: 'recording',
      binding: prefs.dictationHotkey,
      save: async (binding) => {
        await setDictationHotkey(binding);
        await refresh();
      },
      disable: async () => {
        await setDictationHotkey(null);
        await refresh();
      },
      reset: async () => {
        await setDictationHotkey(defaultDictationHotkey());
        await refresh();
      },
    },
    {
      id: 'translation',
      label: t('translation.title'),
      group: 'recording',
      binding: prefs.translationHotkey,
      save: async (binding) => {
        await setTranslationHotkey(binding);
        await updatePrefs((current) => ({ ...current, translationHotkey: binding }));
      },
      disable: async () => {
        await setTranslationHotkey(null);
        await refresh();
      },
    },
    ...(supportsSkipAutoStyleHotkey(platform, capability?.adapter)
      ? [
          {
            id: 'skipAutoStyle',
            label: t('settings.shortcuts.skipAutoStyle'),
            searchLabel: stylePickerLabel,
            group: 'recording',
            binding: prefs.skipAutoStyleHotkey ?? null,
            save: async (binding: ShortcutBinding) => {
              if (capability?.adapter === 'windowsLowLevel' && binding.modifiers.length === 0) {
                throw new Error(t('settings.shortcuts.skipAutoStyleComboRequired'));
              }
              await setSkipAutoStyleHotkey(binding);
              await refresh();
            },
            disable: async () => {
              await setSkipAutoStyleHotkey(null);
              await refresh();
            },
          },
        ]
      : []),
    {
      id: 'note',
      label: t('settings.shortcuts.quickNote'),
      group: 'recording',
      binding: prefs.quickNoteHotkey,
      save: async (binding) => {
        await setQuickNoteHotkey(binding);
        await updatePrefs((current) => ({ ...current, quickNoteHotkey: binding }));
      },
      disable: async () => {
        await setQuickNoteHotkey(null);
        await updatePrefs((current) => ({ ...current, quickNoteHotkey: null }));
      },
    },
    {
      id: 'selection',
      label: t('settings.selectionWorkspace.polishHotkey'),
      group: 'recording',
      binding: prefs.selectionPolishHotkey,
      save: async (binding) => {
        await setSelectionPolishHotkey(binding);
        await refresh();
      },
      disable: async () => {
        await setSelectionPolishHotkey(null);
        await refresh();
      },
      reset: async () => {
        await setSelectionPolishHotkey(defaultSelectionPolishShortcut());
        await refresh();
      },
    },
    {
      id: 'style',
      label: t('settings.shortcuts.switchStyle'),
      group: 'styles',
      binding: prefs.switchStyleHotkey,
      save: async (binding) => {
        await setSwitchStyleHotkey(binding);
        await updatePrefs((current) => ({ ...current, switchStyleHotkey: binding }));
      },
      disable: async () => {
        await setSwitchStyleHotkey(null);
        await updatePrefs((current) => ({ ...current, switchStyleHotkey: null }));
      },
      reset: async () => {
        const binding = defaultSwitchStyleShortcut();
        await setSwitchStyleHotkey(binding);
        await updatePrefs((current) => ({ ...current, switchStyleHotkey: binding }));
      },
    },
    {
      id: 'open',
      label: t('settings.shortcuts.openApp'),
      group: 'system',
      binding: prefs.openAppHotkey,
      save: async (binding) => {
        await setOpenAppHotkey(binding);
        await updatePrefs((current) => ({ ...current, openAppHotkey: binding }));
      },
      disable: async () => {
        await setOpenAppHotkey(null);
        await updatePrefs((current) => ({ ...current, openAppHotkey: null }));
      },
      reset: async () => {
        const binding = defaultOpenAppShortcut();
        await setOpenAppHotkey(binding);
        await updatePrefs((current) => ({ ...current, openAppHotkey: binding }));
      },
    },
  ];
  const matches = (label: string, binding: ShortcutBinding | null) =>
    (!search ||
      `${label} ${binding?.primary.trim() ? `${formatComboLabel(binding)} ${binding.modifiers.join(' ')} ${binding.primary}` : tr('unassigned')}`
        .toLocaleLowerCase()
        .includes(search)) &&
    (status === 'all' || (status === 'assigned') === Boolean(binding?.primary.trim()));
  const visible = commands.filter(
    (command) =>
      (category === 'all' || category === command.group) &&
      matches([command.label, command.searchLabel].filter(Boolean).join(' '), command.binding),
  );
  const packHotkeys = prefs.stylePackHotkeys ?? [];
  const savePacks = async (next: StylePackHotkey[]) => {
    setError('');
    try {
      await setStylePackHotkeys(next);
      await updatePrefs((current) => ({ ...current, stylePackHotkeys: next }));
    } catch (reason) {
      setError(String(reason));
      throw reason;
    }
  };
  const packName = (id: string) => {
    const pack = packs.find((item) => item.id === id);
    return pack ? getStylePackPresentation(pack, t).name : id;
  };
  const packOptions = (id: string) =>
    packs.map((pack) => ({
      value: pack.id,
      label: getStylePackPresentation(pack, t).name,
      disabled: pack.id !== id && packHotkeys.some((item) => item.packId === pack.id),
    }));
  const showPacks = category === 'all' || category === 'styles';
  const visiblePacks = showPacks
    ? packHotkeys.filter((entry) => matches(packName(entry.packId), entry.binding))
    : [];
  const readonly = [
    { label: t('settings.shortcuts.cancel'), key: 'Esc' },
    ...(os === 'mac'
      ? [{ label: t('settings.shortcuts.confirm'), key: t('settings.shortcuts.confirmHint') }]
      : []),
  ].filter(
    (row) =>
      (category === 'all' || category === 'system') &&
      status !== 'unassigned' &&
      (!search || `${row.label} ${row.key}`.toLocaleLowerCase().includes(search)),
  );
  const count = visible.length + visiblePacks.length + readonly.length;

  return (
    <section className="ol-shortcuts" aria-label={t('settings.shortcuts.title')}>
      <div className="ol-shortcuts-toolbar">
        <TextField
          type="search"
          className="ol-settings-search-field"
          value={query}
          onChange={(event) => setQuery(event.target.value)}
          aria-label={tr('shortcutsSearch')}
          placeholder={tr('shortcutsSearch')}
        />
        <span aria-live="polite" className="ol-shortcuts-count">
          {count} / {commands.length + packHotkeys.length + (os === 'mac' ? 2 : 1)}
        </span>
      </div>
      <div className="ol-shortcuts-layout">
        <aside className="ol-shortcuts-filters">
          <nav aria-label={tr('category')}>
            <h3><HeadingText>{tr('category')}</HeadingText></h3>
            <Segmented
              className="ol-shortcut-filter-options"
              label={tr('category')}
              value={category}
              onChange={setCategory}
              options={['all', 'recording', 'styles', 'system'].map((value) => ({
                value,
                label: tr(value),
              }))}
            />
          </nav>
          <nav aria-label={tr('status')}>
            <h3><HeadingText>{tr('status')}</HeadingText></h3>
            <Segmented
              className="ol-shortcut-filter-options"
              label={tr('status')}
              value={status}
              onChange={setStatus}
              options={['all', 'assigned', 'unassigned'].map((value) => ({
                value,
                label: tr(value),
              }))}
            />
          </nav>
        </aside>
        <div className="ol-shortcut-results">
          <p className="ol-section-note">{tr('shortcutHint')}</p>
          {visible.map((command) => (
            <Fragment key={command.id}>
              <div
                className="ol-shortcut-row"
                role="group"
                aria-label={command.label}
                aria-disabled={command.unavailable}
              >
                <div>
                  <span>{command.label}</span>
                  {command.desc && <small>{command.desc}</small>}
                </div>
                <ShortcutRecorder
                  value={command.binding}
                  disabled={command.unavailable}
                  onSave={command.save}
                  onDisable={command.disable}
                  onReset={command.reset}
                  comboOnly={
                    command.id === 'skipAutoStyle' && capability?.adapter === 'windowsLowLevel'
                  }
                  sideSpecificModifiers={command.id === 'dictation'}
                />
              </div>
              {command.id === 'skipAutoStyle' && (
                <div className="ol-shortcut-row">
                  <span>{stylePickerLabel}</span>
                  <Toggle
                    label={stylePickerLabel}
                    on={prefs.skipAutoStylePickerEnabled ?? false}
                    onToggle={(skipAutoStylePickerEnabled) => {
                      // The shared preference store handles rollback and error feedback.
                      void updatePrefs((current) => ({
                        ...current,
                        skipAutoStylePickerEnabled,
                      })).catch(() => {});
                    }}
                  />
                </div>
              )}
            </Fragment>
          ))}
          {readonly.map((row) => (
            <div className="ol-shortcut-row" key={row.label}>
              <span>{row.label}</span>
              <Kbd>{row.key}</Kbd>
            </div>
          ))}
          {visiblePacks.map((entry) => (
            <div className="ol-shortcut-row ol-shortcut-pack" key={entry.packId}>
              <SelectLite
                value={entry.packId}
                options={packOptions(entry.packId)}
                ariaLabel={t('settings.shortcuts.stylePackSelect')}
                onChange={(packId) =>
                  void savePacks(
                    packHotkeys.map((item) =>
                      item.packId === entry.packId ? { ...item, packId } : item,
                    ),
                  ).catch(() => {})
                }
              />
              <ShortcutRecorder
                value={entry.binding}
                onDisable={() =>
                  savePacks(packHotkeys.filter((item) => item.packId !== entry.packId))
                }
                onSave={(binding) =>
                  savePacks(
                    packHotkeys.map((item) =>
                      item.packId === entry.packId ? { ...item, binding } : item,
                    ),
                  )
                }
              />
              <Button
                variant="ghost"
                size="sm"
                iconOnly
                className="ol-shortcut-remove"
                aria-label={t('settings.shortcuts.stylePackRemove')}
                onClick={() =>
                  void savePacks(packHotkeys.filter((item) => item.packId !== entry.packId)).catch(
                    () => {},
                  )
                }
              >
                <Icon name="close" size={16} />
              </Button>
            </div>
          ))}
          {!count && (
            <EmptyState
              size="page"
              kind="no-results"
              wireframe="no-results"
              title={t('emptyStates.noResults.shortcutsTitle')}
              description={t('emptyStates.noResults.shortcutsDesc')}
              primaryAction={{
                label: t('emptyStates.clearFilters'),
                onClick: () => {
                  setQuery('');
                  setCategory('all');
                  setStatus('all');
                },
              }}
            />
          )}
          {showPacks && !search && (
            <div className="ol-shortcut-pack-add">
              <Button
                variant="ghost"
                size="sm"
                className="ol-text-action"
                onClick={() =>
                  void openDialog<boolean>({
                    title: t('settings.shortcuts.stylePackAdd'),
                    width: 'min(440px, 100%)',
                    render: (actions) => (
                      <StylePackShortcutDialog
                        options={packOptions('')}
                        actions={actions}
                        onSave={(packId, binding) =>
                          savePacks([...packHotkeys, { packId, binding }])
                        }
                      />
                    ),
                  })
                }
              >
                + {t('settings.shortcuts.stylePackAdd')}
              </Button>
            </div>
          )}
          {error && <p role="alert">{error}</p>}
        </div>
      </div>
    </section>
  );
}

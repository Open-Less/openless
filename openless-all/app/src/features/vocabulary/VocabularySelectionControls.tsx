import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { ActionMenu, type ActionMenuItem } from '../../ui/controls/ActionMenu';
import { Button } from '../../ui/controls/Button';
import { useVocabularyLongPress } from './useVocabularyLongPress';

export function VocabularyMoreMenu({
  selecting = false,
  disabled = false,
  onToggleSelect,
  onSelectAll,
  onImport,
  onEditGroup,
  onDeleteGroup,
}: {
  selecting?: boolean;
  disabled?: boolean;
  onToggleSelect?: () => void;
  onSelectAll?: () => void;
  onImport?: () => void;
  onEditGroup?: () => void;
  onDeleteGroup?: () => void;
}) {
  const { t } = useTranslation();
  const { handlers: hold } = useVocabularyLongPress(
    !selecting || disabled || !onSelectAll,
    onSelectAll ?? (() => {}),
  );

  if (selecting && onToggleSelect) {
    return (
      <div
        {...hold}
        className="ol-vocab-more-hold"
        onContextMenu={(event) => event.preventDefault()}
      >
        <Button
          variant="tertiary"
          size="sm"
          data-ol-round
          iconOnly
          className="ol-action-menu-trigger ol-vocab-more-trigger"
          ariaLabel={t('vocab.doneSelecting')}
          title={t('vocab.doneSelecting')}
          disabled={disabled}
          onClick={onToggleSelect}
        >
          <KubaiLineIcon name="x" size={16} />
        </Button>
      </div>
    );
  }

  const items: ActionMenuItem[] = [];
  if (onImport) {
    items.push({
      id: 'import',
      label: t('vocabGroups.import'),
      icon: <KubaiLineIcon name="import" size={15} />,
      onSelect: onImport,
    });
  }
  if (onToggleSelect) {
    items.push({
      id: 'select',
      label: t('vocab.selecting'),
      icon: <KubaiLineIcon name="list-checks" size={15} />,
      onSelect: onToggleSelect,
    });
  }
  if (onEditGroup) {
    items.push({
      id: 'edit-group',
      label: t('vocabGroups.edit'),
      icon: <KubaiLineIcon name="pencil" size={15} />,
      onSelect: onEditGroup,
    });
  }
  if (onDeleteGroup) {
    items.push({
      id: 'delete-group',
      label: t('vocabGroups.delete'),
      icon: <KubaiLineIcon name="trash" size={15} />,
      danger: true,
      dividerBefore: items.length > 0,
      afterClose: true,
      onSelect: onDeleteGroup,
    });
  }

  return (
    <ActionMenu
      ariaLabel={t('common.more', '更多')}
      triggerClassName="ol-vocab-more-trigger"
      disabled={disabled}
      trigger={<KubaiLineIcon name="more-horizontal" size={16} />}
      items={items}
    />
  );
}

export function VocabularySelectionToggle({
  selecting,
  disabled,
  onToggle,
  onSelectAll,
}: {
  selecting: boolean;
  disabled: boolean;
  onToggle: () => void;
  onSelectAll: () => void;
}) {
  const { t } = useTranslation();
  const { handlers: hold } = useVocabularyLongPress(!selecting || disabled, onSelectAll);
  return (
    <div
      {...hold}
      className="ol-vocab-select-slot"
      data-selecting={selecting ? '' : undefined}
      onContextMenu={(event) => {
        if (selecting) event.preventDefault();
      }}
    >
      <span className="ol-vocab-select-width" aria-hidden="true">
        {t('vocab.selecting')}
      </span>
      <Button
        size="sm"
        data-ol-round={selecting || undefined}
        className="ol-vocab-select-mode"
        ariaLabel={selecting ? t('vocab.doneSelecting') : t('vocab.selecting')}
        style={{ padding: 0, transition: 'var(--ol-vocab-select-transition)' }}
        disabled={disabled}
        onClick={onToggle}
      >
        <span className="ol-vocab-select-caption" aria-hidden="true">
          {t('vocab.selecting')}
        </span>
        <span className="ol-vocab-select-close" aria-hidden="true">
          <Icon name="x" size={16} />
        </span>
      </Button>
    </div>
  );
}

export function VocabularySelectionFooter({
  selecting,
  batchBusy,
  canSelectMore,
  selectedCount,
  onSelectAll,
  onRemove,
}: {
  selecting: boolean;
  batchBusy: boolean;
  canSelectMore: boolean;
  selectedCount: number;
  onSelectAll: () => void;
  onRemove: () => void;
}) {
  const { t } = useTranslation();
  const removeLabel = t('vocab.deleteSelected', { count: selectedCount });
  return (
    <div className="ol-vocab-selection-footer" data-selecting={selecting ? '' : undefined}>
      <Button
        size="sm"
        className="ol-vocab-batch-all"
        icon="check"
        disabled={!selecting || batchBusy || !canSelectMore}
        onClick={onSelectAll}
      >
        {t('vocab.selectAllVisible')}
      </Button>
      <Button
        size="sm"
        iconOnly
        data-ol-round
        className="ol-vocab-batch-remove"
        ariaLabel={removeLabel}
        title={removeLabel}
        disabled={!selecting || batchBusy || selectedCount === 0}
        onClick={onRemove}
      >
        <KubaiLineIcon name="trash" size={16} />
      </Button>
    </div>
  );
}

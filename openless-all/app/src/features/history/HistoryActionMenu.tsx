import './history.css';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { ActionMenu, type ActionMenuItem } from '../../ui/controls/ActionMenu';

interface HistoryActionMenuProps {
  hasAudioRecording: boolean;
  audioLoading: boolean;
  showShare: boolean;
  canRetranscribe: boolean;
  retranscribing: boolean;
  canRepolish: boolean;
  showSaveDirectory: boolean;
  exportDirectory: string;
  onPlay: () => void;
  onExport: () => void;
  onShare: () => void;
  onRetranscribe: () => void;
  onDelete: () => void | Promise<void>;
  onRepolish: () => void;
  onLearn?: () => void;
  onChooseSaveDirectory: () => void;
  onResetSaveDirectory: () => void;
}

export function HistoryActionMenu({
  hasAudioRecording,
  audioLoading,
  showShare,
  canRetranscribe,
  retranscribing,
  canRepolish,
  showSaveDirectory,
  exportDirectory,
  onPlay,
  onExport,
  onShare,
  onRetranscribe,
  onDelete,
  onRepolish,
  onLearn,
  onChooseSaveDirectory,
  onResetSaveDirectory,
}: HistoryActionMenuProps) {
  const { t } = useTranslation();
  const items: ActionMenuItem[] = [];
  if (hasAudioRecording) {
    items.push(
      {
        id: 'play',
        icon: <Icon name="play" size={14} />,
        label: audioLoading ? t('history.audioLoading') : t('history.playRecording'),
        disabled: audioLoading,
        onSelect: onPlay,
      },
      {
        id: 'export',
        icon: <Icon name="download" size={14} />,
        label: t('history.exportRecording'),
        onSelect: onExport,
      },
    );
    if (showShare) {
      items.push({
        id: 'share',
        icon: <Icon name="upload" size={14} />,
        label: t('quickNote.shareRecording', '分享录音'),
        onSelect: onShare,
      });
    }
  }
  const hasAudioGroup = items.length > 0;
  let needDividerAfterAudio = hasAudioGroup;
  if (canRetranscribe) {
    items.push({
      id: 'retranscribe',
      icon: <Icon name="refresh" size={14} />,
      label: retranscribing ? t('history.retranscribing') : t('history.retranscribe'),
      disabled: retranscribing,
      dividerBefore: needDividerAfterAudio,
      onSelect: onRetranscribe,
    });
    needDividerAfterAudio = false;
  }
  items.push({
    id: 'repolish',
    icon: <Icon name="sparkle" size={14} />,
    label: t('history.repolish.title'),
    disabled: !canRepolish,
    dividerBefore: needDividerAfterAudio,
    onSelect: onRepolish,
  });
  if (onLearn) {
    items.push({
      id: 'learn',
      icon: <KubaiLineIcon name="pencil" size={14} />,
      label: t('historyLearning.title'),
      onSelect: onLearn,
    });
  }
  items.push({
    id: 'delete',
    icon: <KubaiLineIcon name="trash" size={14} />,
    label: t('common.delete'),
    danger: true,
    afterClose: true,
    onSelect: onDelete,
  });
  if (showSaveDirectory) {
    items.push({
      id: 'saveDir',
      icon: <Icon name="archive" size={14} />,
      label: exportDirectory
        ? t('history.changeSaveDirectory', '更改转写文件保存位置')
        : t('history.saveDirectory', '设置转写文件保存位置'),
      detail: exportDirectory || t('history.defaultSaveDirectory', '每次导出时选择'),
      dividerBefore: true,
      onSelect: onChooseSaveDirectory,
    });
    if (exportDirectory) {
      items.push({
        id: 'resetSaveDir',
        icon: <KubaiLineIcon name="x" size={14} />,
        label: t('history.resetSaveDirectory', '恢复默认保存位置'),
        onSelect: onResetSaveDirectory,
      });
    }
  }

  return (
    <ActionMenu
      ariaLabel={t('history.actionMenu', 'Recording actions')}
      triggerClassName="ol-history-menu-trigger"
      trigger={<KubaiLineIcon name="more-horizontal" size={16} />}
      items={items}
    />
  );
}

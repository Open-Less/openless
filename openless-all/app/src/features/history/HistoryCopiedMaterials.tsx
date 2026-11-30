import { useEffect, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import type { HistoryReference } from '../../api/contracts';
import type { Interaction } from '../../api/interaction';
import { copyTextToClipboard } from '../../api/files';
import { deleteHistoryReferenceImage, readHistoryReferenceImage } from '../../api/history';
import { Icon } from '../../components/Icon';
import { historyStore } from '../../data/history';
import { Button as Btn } from '../../ui/controls/Button';
import { formatHistoryImageLabel, resolveImageIndex } from './copiedMaterials';

interface Props {
  sessionId: string;
  references: readonly HistoryReference[];
  locale: string;
  confirm: Interaction['confirm'];
  notify: Interaction['notify'];
  openDialog: Interaction['openDialog'];
}

export function HistoryCopiedMaterials({
  sessionId,
  references,
  locale,
  confirm,
  notify,
  openDialog,
}: Props) {
  const { t } = useTranslation();
  const [copiedSequence, setCopiedSequence] = useState<number | null>(null);
  const copyTimer = useRef<number | undefined>(undefined);

  useEffect(() => {
    return () => {
      window.clearTimeout(copyTimer.current);
    };
  }, []);

  if (references.length === 0) return null;

  const textItems = references.filter(
    (ref) => (ref.kind === 'text' || ref.kind === 'link') && Boolean(ref.text || ref.url),
  );
  const imageItems = references.filter((ref) => ref.kind === 'image');
  const fileItems = references.filter((ref) => ref.kind === 'file' || ref.kind === 'directory');

  if (textItems.length === 0 && imageItems.length === 0 && fileItems.length === 0) {
    return null;
  }

  const onCopyText = async (sequence: number, value: string) => {
    try {
      await copyTextToClipboard(value);
      setCopiedSequence(sequence);
      window.clearTimeout(copyTimer.current);
      copyTimer.current = window.setTimeout(() => {
        setCopiedSequence((current) => (current === sequence ? null : current));
      }, 1500);
    } catch {
      notify({ message: t('common.operationFailed'), state: 'failed' });
    }
  };

  return (
    <section className="ol-history-materials" aria-label={t('history.copiedContent')}>
      <div className="ol-history-materials-header">
        <span className="ol-history-materials-title">
          <Icon name="paperclip" size={13} />
          {t('history.copiedContent')}
        </span>
      </div>

      {textItems.length > 0 && (
        <div className="ol-history-material-texts">
          {textItems.map((ref) => {
            const value = ref.text || ref.url || '';
            const copied = copiedSequence === ref.sequence;
            return (
              <div key={ref.sequence} className="ol-history-material-text-card">
                <div className="ol-history-material-text-body">
                  {ref.kind === 'link' && <Icon name="link" size={13} />}
                  <p className="ol-history-material-text-value">{value}</p>
                </div>
                <Btn
                  variant="ghost"
                  size="sm"
                  icon={copied ? 'check' : 'copy'}
                  aria-label={copied ? t('common.copied') : t('common.copy')}
                  onClick={() => void onCopyText(ref.sequence, value)}
                >
                  {copied ? t('common.copied') : t('common.copy')}
                </Btn>
              </div>
            );
          })}
        </div>
      )}

      {imageItems.length > 0 && (
        <div className="ol-history-material-images">
          {imageItems.map((ref) => {
            const imageIndex = resolveImageIndex(ref, references);
            const label = formatHistoryImageLabel(imageIndex, locale, t);
            return (
              <HistoryImageItem
                key={ref.sequence}
                sessionId={sessionId}
                reference={ref}
                label={label}
                confirm={confirm}
                notify={notify}
                openDialog={openDialog}
              />
            );
          })}
        </div>
      )}

      {fileItems.length > 0 && (
        <div className="ol-history-material-files">
          {fileItems.map((ref) => (
            <span key={ref.sequence} className="ol-history-material-chip">
              <Icon name="doc" size={13} />
              <span>{ref.name || ref.renderedToken}</span>
            </span>
          ))}
        </div>
      )}
    </section>
  );
}

function HistoryImageItem({
  sessionId,
  reference,
  label,
  confirm,
  notify,
  openDialog,
}: {
  sessionId: string;
  reference: HistoryReference;
  label: string;
  confirm: Interaction['confirm'];
  notify: Interaction['notify'];
  openDialog: Interaction['openDialog'];
}) {
  const { t } = useTranslation();
  const [dataUrl, setDataUrl] = useState<string | null>(null);
  const [missing, setMissing] = useState(!reference.storedFile);
  const [deleting, setDeleting] = useState(false);

  useEffect(() => {
    const fileName = reference.storedFile;
    if (!fileName) {
      setDataUrl(null);
      setMissing(true);
      return;
    }
    let cancelled = false;
    setMissing(false);
    void readHistoryReferenceImage(sessionId, fileName)
      .then((result) => {
        if (cancelled) return;
        if (result) {
          setDataUrl(result);
          setMissing(false);
        } else {
          setDataUrl(null);
          setMissing(true);
        }
      })
      .catch(() => {
        if (cancelled) return;
        setDataUrl(null);
        setMissing(true);
      });
    return () => {
      cancelled = true;
    };
  }, [sessionId, reference.storedFile]);

  if (missing || !reference.storedFile) {
    return (
      <span className="ol-history-image-placeholder" data-image-deleted="true">
        <Icon name="image" size={13} />
        <span>{label}</span>
      </span>
    );
  }

  const onPreview = () => {
    if (!dataUrl) return;
    void openDialog({
      title: label,
      width: 'min(760px, 100%)',
      render: ({ cancel }) => (
        <div className="ol-history-image-lightbox">
          <img src={dataUrl} alt={label} className="ol-history-image-lightbox-img" />
          <div className="ol-history-image-lightbox-actions">
            <Btn size="sm" variant="ghost" onClick={cancel}>
              {t('common.close')}
            </Btn>
          </div>
        </div>
      ),
    });
  };

  const onDeleteImage = async () => {
    if (deleting) return;
    setDeleting(true);
    try {
      await confirm({
        title: t('history.deleteCopiedImage'),
        description: t('history.confirmDeleteCopiedImage', { label }),
        confirmLabel: t('common.delete'),
        icon: 'trash',
        tone: 'danger',
        errorMessage: t('common.operationFailed'),
        onConfirm: async () => {
          await deleteHistoryReferenceImage(sessionId, reference.sequence);
          setDataUrl(null);
          setMissing(true);
          await historyStore.refreshRecords();
          notify({ message: t('history.deleted'), state: 'deleted' });
        },
      });
    } finally {
      setDeleting(false);
    }
  };

  return (
    <div className="ol-history-image-card">
      <button
        type="button"
        className="ol-history-image-thumb-btn"
        aria-label={t('history.previewCopiedImage', { label })}
        disabled={!dataUrl}
        onClick={onPreview}
      >
        {dataUrl ? (
          <img
            src={dataUrl}
            alt={label}
            className="ol-history-image-thumb"
            onError={() => {
              setDataUrl(null);
              setMissing(true);
            }}
          />
        ) : (
          <span className="ol-history-image-loading" aria-busy="true" />
        )}
      </button>
      <div className="ol-history-image-meta">
        <span className="ol-history-image-label">{label}</span>
        <button
          type="button"
          className="ol-history-image-delete-btn"
          aria-label={t('history.deleteCopiedImage')}
          title={t('history.deleteCopiedImage')}
          disabled={deleting}
          onClick={() => void onDeleteImage()}
        >
          <Icon name="trash" size={12} />
        </button>
      </div>
    </div>
  );
}

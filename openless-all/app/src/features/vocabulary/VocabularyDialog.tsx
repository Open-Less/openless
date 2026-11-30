import { useId, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { Button as Btn } from '../../ui/controls/Button';
import { Modal } from '../../ui/overlays/Modal';

interface VocabularyDialogProps {
  title: string;
  desc?: string;
  /** Keeps the closing card mounted until its exit finishes. */
  closing?: boolean;
  onClose: () => void;
  children: ReactNode;
}

export function VocabularyDialog({ title, desc, closing = false, onClose, children }: VocabularyDialogProps) {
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

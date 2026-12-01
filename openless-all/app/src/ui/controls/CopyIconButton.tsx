import type { CSSProperties } from 'react';
import { useTranslation } from 'react-i18next';
import { KubaiLineIcon } from '../../components/KubaiLineIcon';
import { Button } from './Button';

/**
 * Icon-only copy button using Kubai linear icons:
 * shows `copy` at rest and switches to `clipboard-check` (with success tint) after copying.
 */
export function CopyIconButton({
  copied,
  disabled = false,
  label,
  copiedLabel,
  size = 15,
  className,
  style,
  onClick,
}: {
  copied: boolean;
  disabled?: boolean;
  label?: string;
  copiedLabel?: string;
  size?: number;
  className?: string;
  style?: CSSProperties;
  onClick: () => void;
}) {
  const { t } = useTranslation();
  const activeLabel = copied ? (copiedLabel ?? t('common.copied')) : (label ?? t('common.copy'));
  return (
    <Button
      variant="ghost"
      size="sm"
      iconOnly
      disabled={disabled}
      ariaLabel={activeLabel}
      title={activeLabel}
      className={className}
      data-copied={copied ? 'true' : undefined}
      style={{
        flexShrink: 0,
        color: copied ? 'var(--ol-ok)' : 'var(--ol-ink-3)',
        ...style,
      }}
      onClick={onClick}
    >
      <KubaiLineIcon name={copied ? 'clipboard-check' : 'copy'} size={size} />
    </Button>
  );
}

import type { CSSProperties, ReactNode } from 'react';
import { Icon } from '../../components/Icon';
import './button.css';

export type ButtonVariant = 'primary' | 'secondary' | 'tertiary' | 'ghost' | 'text' | 'blue' | 'soft';
export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps {
  children?: ReactNode;
  variant?: ButtonVariant;
  size?: ButtonSize;
  icon?: string;
  ariaLabel?: string;
  className?: string;
  ariaExpanded?: boolean;
  title?: string;
  style?: CSSProperties;
  onClick?: () => void;
  disabled?: boolean;
}

export function Button({
  children,
  variant = 'ghost',
  size = 'md',
  icon,
  ariaLabel,
  className,
  ariaExpanded,
  title,
  style,
  onClick,
  disabled = false,
}: ButtonProps) {
  // Keep callers of the original API on the equivalent material tiers.
  const material = variant === 'blue' ? 'primary' : variant === 'soft' ? 'tertiary' : variant;
  return (
    <button
      type="button"
      className={['ol-button', 'ol-action-button', className].filter(Boolean).join(' ')}
      data-button-variant={material}
      data-button-size={size}
      onClick={disabled ? undefined : onClick}
      disabled={disabled}
      aria-label={ariaLabel}
      aria-expanded={ariaExpanded}
      title={title}
      style={style}
    >
      {icon && <Icon name={icon} className="ol-button-icon" />}
      {typeof children === 'string' || material === 'text' ? (
        <span className="ol-text-ellipsis ol-button-label">{children}</span>
      ) : children}
      {material === 'text' && <Icon name="arrowRight" className="ol-button-icon ol-button-arrow" />}
    </button>
  );
}

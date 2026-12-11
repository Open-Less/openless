import { forwardRef, type ButtonHTMLAttributes, type ReactNode } from 'react';
import { Icon } from '../../components/Icon';
import './button.css';

export type ButtonVariant = 'primary' | 'secondary' | 'tertiary' | 'ghost' | 'text' | 'blue' | 'soft';
export type ButtonSize = 'sm' | 'md' | 'lg';

export interface ButtonProps extends ButtonHTMLAttributes<HTMLButtonElement> {
  variant?: ButtonVariant;
  size?: ButtonSize;
  iconOnly?: boolean;
  tone?: 'danger';
  icon?: string;
  trailingIcon?: ReactNode;
  ariaLabel?: string;
  ariaExpanded?: boolean;
}

export const Button = forwardRef<HTMLButtonElement, ButtonProps>(function Button({
  children,
  variant = 'ghost',
  size = 'md',
  iconOnly,
  tone,
  icon,
  trailingIcon,
  ariaLabel: label,
  'aria-label': ariaLabel = label,
  className,
  ariaExpanded: expanded,
  'aria-expanded': ariaExpanded = expanded,
  type = 'button',
  ...props
}, ref) {
  const material = variant === 'blue' ? 'primary' : variant === 'soft' ? 'tertiary' : variant;
  return (
    <button
      {...props}
      ref={ref}
      type={type}
      className={['ol-button', 'ol-action-button', className].filter(Boolean).join(' ')}
      data-button-variant={material}
      data-button-accent={variant === 'blue' ? 'blue' : undefined}
      data-button-size={size}
      data-button-icon-only={iconOnly || undefined}
      data-button-tone={tone}
      aria-label={ariaLabel}
      aria-expanded={ariaExpanded}
    >
      {icon && <Icon name={icon} className="ol-button-icon" />}
      {typeof children === 'string' || material === 'text' ? (
        <span className="ol-button-label">{children}</span>
      ) : children}
      {trailingIcon !== undefined ? trailingIcon : material === 'text' && (
        <Icon name="arrowRight" className="ol-button-icon ol-button-arrow" />
      )}
    </button>
  );
});

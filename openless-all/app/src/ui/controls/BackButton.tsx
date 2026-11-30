import { forwardRef } from 'react';
import { Icon } from '../../components/Icon';
import { Button, type ButtonProps } from './Button';
import './back-button.css';

export interface BackButtonProps
  extends Omit<ButtonProps, 'children' | 'icon' | 'iconOnly' | 'variant'> {
  /** Accessible label (also used as tooltip title in icon-only circular mode, or visible text when showLabel is true). */
  label: string;
  /** Render a pill-shaped back button with visible text beside the chevron. Defaults to false (circular icon-only). */
  showLabel?: boolean;
  /** Override button surface variant. Defaults to 'tertiary' for circular icon-only and 'ghost' when showing a label. */
  variant?: ButtonProps['variant'];
  /** Chevron icon pixel size. Defaults to 19 in circular mode and 16 with label. */
  iconSize?: number;
}

/** Unified back navigation button with a circular base and iOS-style left chevron. */
export const BackButton = forwardRef<HTMLButtonElement, BackButtonProps>(function BackButton(
  {
    label,
    showLabel = false,
    variant,
    size = 'sm',
    iconSize,
    className,
    title,
    'aria-label': ariaLabel,
    ...props
  },
  ref,
) {
  const resolvedVariant = variant ?? (showLabel ? 'ghost' : 'tertiary');
  const resolvedIconSize = iconSize ?? (showLabel ? 16 : 19);
  const shape = showLabel ? 'pill' : 'circle';

  return (
    <Button
      {...props}
      ref={ref}
      variant={resolvedVariant}
      size={size}
      iconOnly={!showLabel}
      aria-label={ariaLabel ?? label}
      title={title ?? (showLabel ? undefined : label)}
      data-back-shape={shape}
      className={['ol-back-button', className].filter(Boolean).join(' ')}
    >
      <Icon name="chevLeft" size={resolvedIconSize} className="ol-back-button-icon" />
      {showLabel ? <span className="ol-button-label">{label}</span> : null}
    </Button>
  );
});

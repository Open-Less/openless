import { useEffect, useRef, type ReactNode, type WheelEvent } from 'react';
import { useReducedMotion, useSelectionMotion } from '../../lib/motion';

export interface SegmentedOption<T extends string> {
  value: T;
  label: string;
  title?: string;
  ariaLabel?: string;
  icon?: ReactNode;
  description?: string;
}

/** The selected chip moves under the stable button labels. */
export function Segmented<T extends string>({
  options,
  value,
  onChange,
  label,
  disabled = false,
  compact = false,
  scrollable = false,
  persistKey,
  optionClassName,
  className,
  indicatorClassName,
}: {
  options: readonly SegmentedOption<T>[];
  value: T | null;
  onChange: (value: T) => void;
  label: string;
  disabled?: boolean;
  compact?: boolean;
  scrollable?: boolean;
  /** Keep the chip sliding across remounts of this control (same key = same control). */
  persistKey?: string;
  optionClassName?: string;
  className?: string;
  /** Extra hook for callers whose tests address the sliding chip directly. */
  indicatorClassName?: string;
}) {
  const reduced = useReducedMotion();
  const trackRef = useRef<HTMLDivElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  const layoutKey = options.map((option) => `${option.value}:${option.label}`).join('|');
  useSelectionMotion(trackRef, indicatorRef, value, false, layoutKey, persistKey);

  useEffect(() => {
    if (!scrollable) return;
    const activeButton = trackRef.current?.querySelector<HTMLElement>(':scope > button[aria-pressed="true"]');
    activeButton?.scrollIntoView({
      behavior: reduced ? 'auto' : 'smooth',
      inline: 'nearest',
      block: 'nearest',
    });
  }, [scrollable, value, layoutKey, reduced]);

  const handleWheel = scrollable
    ? (event: WheelEvent<HTMLDivElement>) => {
        const el = trackRef.current;
        if (!el || el.scrollWidth <= el.clientWidth + 1) return;
        if (Math.abs(event.deltaY) > Math.abs(event.deltaX) && event.deltaY !== 0) {
          event.preventDefault();
          el.scrollLeft += event.deltaY;
        }
      }
    : undefined;

  return (
    <div
      ref={trackRef}
      role="group"
      aria-label={label}
      className={['ol-segmented', className].filter(Boolean).join(' ')}
      data-compact={compact || undefined}
      data-scrollable={scrollable || undefined}
      onWheel={handleWheel}
    >
      <span
        ref={indicatorRef}
        aria-hidden
        className={['ol-segmented-indicator', indicatorClassName].filter(Boolean).join(' ')}
      />
      {options.map((option) => (
        <button
          key={option.value}
          type="button"
          className={['ol-segmented-option', optionClassName].filter(Boolean).join(' ')}
          aria-pressed={option.value === value}
          aria-label={option.ariaLabel}
          disabled={disabled}
          title={option.title}
          onClick={() => {
            if (option.value !== value) onChange(option.value);
          }}
        >
          {option.icon && <span className="ol-segmented-icon" aria-hidden>{option.icon}</span>}
          {option.label && <span className="ol-segmented-label">{option.label}</span>}
          {option.description && (
            <span className="ol-segmented-description">{option.description}</span>
          )}
        </button>
      ))}
    </div>
  );
}

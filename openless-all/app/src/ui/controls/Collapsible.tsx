import { useState, type ReactNode } from 'react';
import { Icon } from '../../components/Icon';
import { useReducedMotion } from '../../lib/motion';
import { HeadingText } from '../layout/HeadingText';

interface CollapsibleProps {
  title: ReactNode;
  desc?: ReactNode;
  defaultOpen?: boolean;
  /// Set true when nested in a Card padding=0 container: removes top/bottom margins, relying only on the Card's borderBottom to separate.
  embedded?: boolean;
  children: ReactNode;
}

/// Expandable section using CSS grid-template-rows 0fr/1fr transition.
export function Collapsible({
  title,
  desc,
  defaultOpen = false,
  embedded = false,
  children,
}: CollapsibleProps) {
  const [open, setOpen] = useState(defaultOpen);
  const reduced = useReducedMotion();
  const rowDuration = open
    ? 'var(--ol-m-accordion-duration, 300ms)'
    : 'var(--ol-m-accordion-collapse, 200ms)';
  return (
    <div
      data-ol-toggle-group=""
      style={{
        borderBottom: embedded ? '0.5px solid var(--ol-line)' : undefined,
        border: embedded ? undefined : '0.5px solid var(--ol-line)',
        borderRadius: embedded ? 0 : 'var(--ol-card-radius)',
        background: embedded ? 'transparent' : 'var(--ol-surface)',
        boxShadow: embedded ? 'none' : 'var(--ol-shadow-sm)',
        overflow: 'hidden',
        flexShrink: 0,
      }}
    >
      <button
        type="button"
        onClick={() => setOpen((o) => !o)}
        aria-expanded={open}
        style={{
          width: '100%',
          padding: '16px',
          background: 'transparent',
          border: 0,
          textAlign: 'left',
          fontFamily: 'inherit',
          color: 'inherit',
          display: 'flex',
          alignItems: 'center',
          justifyContent: 'space-between',
          gap: 12,
          cursor: 'pointer',
        }}
      >
        <div style={{ minWidth: 0, flex: 1 }}>
          <div className="ol-text-heading" style={{ fontSize: 13, fontWeight: 'var(--ol-font-weight-semibold)' }}>
            <HeadingText>{title}</HeadingText>
          </div>
          {desc && (
            <div
              className="ol-text-description"
              style={{ fontSize: 11.5, color: 'var(--ol-ink-4)', marginTop: 3, lineHeight: 1.5 }}
            >
              {desc}
            </div>
          )}
        </div>
        <span
          aria-hidden="true"
          style={{
            display: 'inline-flex',
            alignItems: 'center',
            justifyContent: 'center',
            width: 18,
            height: 18,
            color: 'var(--ol-ink-4)',
            transform: open ? 'rotate(90deg)' : 'rotate(0deg)',
            transition: reduced ? 'none' : `transform var(--duration-sm) var(--ease-out-strong)`,
          }}
        >
          <Icon name="chevRight" size={14} />
        </span>
      </button>
      <div
        style={{
          display: 'grid',
          gridTemplateRows: open ? '1fr' : '0fr',
          transition: reduced ? 'none' : `grid-template-rows ${rowDuration} var(--ease-in-out)`,
        }}
        {...(!open ? { inert: '' } : {})}
        aria-hidden={!open}
      >
        {/* minHeight: 0 is required: a grid item won't shrink below its content's intrinsic height by default;
            without this trick nothing animates and the row-height animation fails too. */}
        <div style={{ overflow: 'hidden', minHeight: 0 }}>
          <div
            className="ol-collapse-content"
            style={{
              padding: '0 18px 18px',
              opacity: open ? 1 : 0,
              transform: reduced || open ? 'none' : 'translate3d(0, calc(var(--ol-m-accordion-offset, 6px) * -1), 0)',
              transition: reduced
                ? `opacity var(--duration-reduced) var(--ease-out)`
                : open
                  ? 'opacity var(--ol-m-accordion-collapse, 200ms) var(--ease-out) var(--ol-m-accordion-content-delay, 40ms), transform var(--ol-m-accordion-duration, 300ms) var(--ease-out) var(--ol-m-accordion-content-delay, 40ms)'
                  : 'opacity 140ms var(--ease-in), transform 140ms var(--ease-in)',
            }}
          >
            {children}
          </div>
        </div>
      </div>
    </div>
  );
}

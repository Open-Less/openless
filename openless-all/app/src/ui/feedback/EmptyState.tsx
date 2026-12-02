import { useState, type CSSProperties, type ReactNode } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { HeadingText } from '../layout/HeadingText';
import { Button, type ButtonVariant } from '../controls/Button';
import {
  DuotoneIcon,
  EmptyWireframe,
  type DuotoneTone,
  type EmptyDuotoneIconName,
  type EmptyWireframeName,
} from './EmptyStateArt';
import './empty-state.css';

export type EmptyStateSize = 'page' | 'card' | 'row' | 'menu';
export type EmptyStateKind = 'first-use' | 'no-results' | 'all-done' | 'failed' | 'no-access';

export interface EmptyStateAction {
  label: string;
  onClick: () => void;
  variant?: ButtonVariant;
  icon?: string;
  disabled?: boolean;
  loading?: boolean;
  retry?: boolean;
  autoFocus?: boolean;
}

export interface EmptyStateProps {
  size: EmptyStateSize;
  kind: EmptyStateKind;
  title: ReactNode;
  description?: ReactNode;
  icon?: EmptyDuotoneIconName;
  iconTone?: DuotoneTone;
  wireframe?: EmptyWireframeName;
  picture?: ReactNode;
  primaryAction?: EmptyStateAction;
  secondaryAction?: EmptyStateAction;
  /** Optional raw technical details shown behind a collapsible toggle on failed states. */
  details?: string | null;
  /** Announce changes politely to screen readers (defaults to true for `no-results`). */
  live?: boolean;
  className?: string;
  style?: CSSProperties;
}

function defaultToneForKind(kind: EmptyStateKind): DuotoneTone {
  if (kind === 'failed') return 'error';
  if (kind === 'all-done' || kind === 'no-access') return 'neutral';
  return 'accent';
}

function renderActionButton(action: EmptyStateAction, fallbackVariant: ButtonVariant, size: 'sm' | 'md') {
  const isRetry = action.retry === true;
  const isBusy = Boolean(action.loading);
  const iconNode = isRetry ? (
    <Icon name="refresh" size={14} className={isBusy ? 'ol-empty-spin' : undefined} />
  ) : action.icon ? (
    <Icon name={action.icon} size={14} />
  ) : null;

  return (
    <Button
      variant={action.variant ?? fallbackVariant}
      size={size}
      disabled={action.disabled || isBusy}
      onClick={action.onClick}
      autoFocus={action.autoFocus}
    >
      {iconNode}
      <span>{action.label}</span>
    </Button>
  );
}

export function EmptyState({
  size,
  kind,
  title,
  description,
  icon,
  iconTone,
  wireframe,
  picture,
  primaryAction,
  secondaryAction,
  details,
  live,
  className,
  style,
}: EmptyStateProps) {
  const { t } = useTranslation();
  const [detailsOpen, setDetailsOpen] = useState(false);

  const shouldLive = live ?? kind === 'no-results';
  const liveRole = kind === 'failed' ? 'alert' : shouldLive ? 'status' : undefined;
  const liveAttr = shouldLive ? 'polite' : undefined;
  const resolvedTone = iconTone ?? defaultToneForKind(kind);

  if (size === 'menu') {
    return (
      <div
        className={['ol-empty', 'ol-empty--menu', className].filter(Boolean).join(' ')}
        data-kind={kind}
        role={liveRole}
        aria-live={liveAttr}
        style={style}
      >
        {title}
      </div>
    );
  }

  const trimmedDetails = kind === 'failed' && details?.trim() ? details.trim() : null;

  if (size === 'row') {
    return (
      <div
        className={['ol-empty', 'ol-empty--row', className].filter(Boolean).join(' ')}
        data-kind={kind}
        role={liveRole}
        aria-live={liveAttr}
        style={style}
      >
        <div className="ol-empty-body">
          <p className="ol-empty-title">{title}</p>
        </div>
        {(primaryAction || secondaryAction) && (
          <div className="ol-empty-actions">
            {primaryAction && renderActionButton(primaryAction, 'ghost', 'sm')}
            {secondaryAction && renderActionButton(secondaryAction, 'ghost', 'sm')}
          </div>
        )}
        {trimmedDetails && (
          <div className="ol-empty-details">
            <button
              type="button"
              className="ol-empty-details-toggle"
              aria-expanded={detailsOpen}
              onClick={() => setDetailsOpen((prev) => !prev)}
            >
              <span>{detailsOpen ? t('emptyStates.hideDetails') : t('emptyStates.showDetails')}</span>
            </button>
            {detailsOpen && <pre className="ol-empty-details-code">{trimmedDetails}</pre>}
          </div>
        )}
      </div>
    );
  }

  if (size === 'card') {
    const cardPicture =
      picture ?? (icon ? <DuotoneIcon name={icon} size={22} tone={resolvedTone} /> : null);
    return (
      <div
        className={['ol-empty', 'ol-empty--card', className].filter(Boolean).join(' ')}
        data-kind={kind}
        role={liveRole}
        aria-live={liveAttr}
        style={style}
      >
        {cardPicture && (
          <div className="ol-empty-tile" aria-hidden="true">
            {cardPicture}
          </div>
        )}
        <div className="ol-empty-body">
          <p className="ol-empty-title">{title}</p>
        </div>
        {(primaryAction || secondaryAction) && (
          <div className="ol-empty-actions">
            {primaryAction && renderActionButton(primaryAction, 'ghost', 'sm')}
            {secondaryAction && renderActionButton(secondaryAction, 'ghost', 'sm')}
          </div>
        )}
        {trimmedDetails && (
          <div className="ol-empty-details">
            <button
              type="button"
              className="ol-empty-details-toggle"
              aria-expanded={detailsOpen}
              onClick={() => setDetailsOpen((prev) => !prev)}
            >
              <span>{detailsOpen ? t('emptyStates.hideDetails') : t('emptyStates.showDetails')}</span>
            </button>
            {detailsOpen && <pre className="ol-empty-details-code">{trimmedDetails}</pre>}
          </div>
        )}
      </div>
    );
  }

  // Page size
  const pagePicture =
    picture ??
    (wireframe ? (
      <EmptyWireframe name={wireframe} />
    ) : icon ? (
      <DuotoneIcon name={icon} size={48} tone={resolvedTone} />
    ) : null);

  const primaryFallback: ButtonVariant =
    kind === 'first-use' || kind === 'no-access' ? 'primary' : 'secondary';

  return (
    <div
      className={['ol-empty', 'ol-empty--page', className].filter(Boolean).join(' ')}
      data-kind={kind}
      role={liveRole}
      aria-live={liveAttr}
      style={style}
    >
      {pagePicture && (
        <div className="ol-empty-picture" aria-hidden="true">
          {pagePicture}
        </div>
      )}
      <h3 className="ol-empty-title">
        <HeadingText>{title}</HeadingText>
      </h3>
      {description && (
        <p className="ol-empty-desc" data-slot="empty-description">
          {description}
        </p>
      )}
      {(primaryAction || secondaryAction) && (
        <div className="ol-empty-actions">
          {primaryAction && renderActionButton(primaryAction, primaryFallback, 'sm')}
          {secondaryAction && renderActionButton(secondaryAction, 'ghost', 'sm')}
        </div>
      )}
      {trimmedDetails && (
        <div className="ol-empty-details">
          <button
            type="button"
            className="ol-empty-details-toggle"
            aria-expanded={detailsOpen}
            onClick={() => setDetailsOpen((prev) => !prev)}
          >
            <span>{detailsOpen ? t('emptyStates.hideDetails') : t('emptyStates.showDetails')}</span>
          </button>
          {detailsOpen && <pre className="ol-empty-details-code">{trimmedDetails}</pre>}
        </div>
      )}
    </div>
  );
}

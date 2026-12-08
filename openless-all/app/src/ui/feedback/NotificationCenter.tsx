import {
  AnimatePresence,
  MotionConfig,
  motion,
  useIsPresent,
  usePresence,
} from 'framer-motion';
import { forwardRef, useSyncExternalStore, type ComponentProps } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { useReducedMotion } from '../../lib/motion';
import { springToFramerTransition } from '../../lib/motionSpring';
import { motionCurve, motionDuration } from '../../lib/motionTiming';
import { effectiveSpeed, useMotionTokens } from '../../lib/motionTokens';
import { StatusNotice } from './StatusNotice';
import { DownloadStatusText } from './DownloadStatusText';
import { ToastIcon, ToastPanel } from './ToastPanel';
import { toastVariant } from './toast';
import { ViewportPortal, useAppViewport } from '../layout/AppViewport';
import type { InteractionController, NotificationItem } from '../overlays/interactionController';
import { Button } from '../controls/Button';

const MotionButton = motion.create(Button);

function NotificationAction({ disabled, onClick, ...props }: ComponentProps<typeof MotionButton>) {
  const present = useIsPresent();
  const reduced = useReducedMotion();
  return (
    <MotionButton
      {...props}
      disabled={!present || disabled}
      data-action-disabled={disabled || undefined}
      aria-hidden={!present || undefined}
      exit={{ opacity: 0, x: reduced ? 0 : 4 }}
      transition={{ duration: (reduced ? motionDuration.reduced : motionDuration.exitSm) / 1000, ease: motionCurve.in }}
      onClick={present ? onClick : undefined}
    />
  );
}

const NotificationCard = forwardRef<
  HTMLDivElement,
  { item: NotificationItem; dismiss: () => void }
>(function NotificationCard({ item, dismiss }, ref) {
  const { t } = useTranslation();
  const [present, remove] = usePresence();
  const reduced = useReducedMotion();
  const motionTokens = useMotionTokens();
  const stackSpring = springToFramerTransition(
    { stiffness: motionTokens.toast.stiffness, damping: motionTokens.toast.damping, mass: 1 },
    effectiveSpeed('toast', motionTokens),
  );
  const { modalStack } = useAppViewport();
  const top = useSyncExternalStore(modalStack.subscribe, modalStack.getTopOverlay);
  const variant = toastVariant(item);
  const state =
    item.state ?? (variant === 'loading' ? 'saving' : variant === 'error' ? 'failed' : 'info');
  const percent = item.progressValue;
  const value =
    percent != null && Number.isFinite(percent) ? Math.min(100, Math.max(0, percent)) : undefined;
  const actionAllowed = (overlay: HTMLElement | null) => {
    const anchor = item.actionOwner?.();
    return !overlay || Boolean(anchor && overlay.contains(anchor));
  };
  const usesIcon = item.actionStyle === 'cancel-icon';
  const action = item.actionLabel && item.onAction && (
    <NotificationAction
      key="action"
      variant="secondary"
      size="sm"
      iconOnly={usesIcon}
      data-slot="toast-action"
      className="ol-notification-action"
      data-action-style={item.actionStyle}
      aria-label={item.actionLabel}
      title={item.actionTitle ?? item.actionLabel}
      disabled={!present || item.actionDisabled || !actionAllowed(top)}
      tabIndex={top ? -1 : undefined}
      onPointerDown={(event) => {
        if (top) event.preventDefault();
      }}
      onClick={() => {
        if (!present || !actionAllowed(modalStack.getTopOverlay())) return;
        if (variant !== 'loading' && !item.progress) dismiss();
        item.onAction?.();
      }}
    >
      {usesIcon ? <Icon name="close" size={16} /> : item.actionLabel}
    </NotificationAction>
  );

  return (
    <motion.div
      ref={ref}
      layout={reduced ? false : 'position'}
      transition={{ layout: stackSpring }}
      className="ol-notification-slot"
      data-exiting={!present || undefined}
    >
      <StatusNotice
        state={state}
        variant={variant}
        notificationKey={present ? item.key : undefined}
        centered={item.align === 'center' || item.progress}
        progress={item.progress}
        severity={item.severity}
        present={present}
        onExit={remove ?? undefined}
      >
        <ToastPanel>
          <div className="ol-toast-row" data-download-status={item.downloadStatus ? '' : undefined}>
            {variant !== 'default' && <ToastIcon type={variant} />}
            <div className="ol-notification-body">
              <div role={variant === 'error' || variant === 'warning' ? 'alert' : 'status'}>
                {item.downloadStatus ? (
                  <>
                    <span className="ol-notification-message" data-slot="toast-title">
                      <DownloadStatusText status={item.downloadStatus} />
                    </span>
                    {item.description && (
                      <span className="ol-notification-description" data-slot="toast-description">
                        {item.description}
                      </span>
                    )}
                  </>
                ) : (
                  <AnimatePresence initial={false} mode="wait">
                    <motion.div
                      key={JSON.stringify([item.message, item.description])}
                      initial={{ opacity: 0, filter: reduced ? 'none' : 'blur(4px)' }}
                      animate={{ opacity: 1, filter: 'none', transition: { duration: (reduced ? motionDuration.reduced : motionDuration.sm) / 1000, ease: motionCurve.strong } }}
                      exit={{ opacity: 0, filter: reduced ? 'none' : 'blur(4px)', transition: { duration: (reduced ? motionDuration.reduced : motionDuration.exitSm) / 1000, ease: motionCurve.in } }}
                    >
                      <span className="ol-notification-message" data-slot="toast-title">
                        {item.message}
                      </span>
                      {item.description && (
                        <span className="ol-notification-description" data-slot="toast-description">
                          {item.description}
                        </span>
                      )}
                    </motion.div>
                  </AnimatePresence>
                )}
              </div>
              {item.progress && (
                <span
                  className="ol-notification-progress"
                  role="progressbar"
                  aria-label={item.message}
                  aria-valuemin={0}
                  aria-valuemax={100}
                  aria-valuenow={value}
                >
                  <span
                    className="ol-notification-progress-value"
                    data-determinate={value !== undefined}
                    style={value === undefined ? undefined : { width: `${value}%` }}
                  />
                </span>
              )}
            </div>
            <AnimatePresence initial={false}>{action}</AnimatePresence>
          </div>
        </ToastPanel>
        {variant !== 'loading' && !item.progress && (
          <Button
            variant="secondary"
            size="sm"
            iconOnly
            className="ol-notification-close"
            data-slot="toast-close"
            aria-label={t('common.close')}
            title={t('common.close')}
            disabled={!present}
            tabIndex={top ? -1 : undefined}
            onPointerDown={(event) => {
              if (top) event.preventDefault();
            }}
            onClick={dismiss}
          >
            <Icon name="close" size={10} />
          </Button>
        )}
      </StatusNotice>
    </motion.div>
  );
});

export function NotificationCenter({ controller }: { controller: InteractionController }) {
  const items = useSyncExternalStore(
    controller.subscribe,
    controller.getNotifications,
    controller.getNotifications,
  );
  const styleNonce = document.head.querySelector<HTMLStyleElement>('style[nonce]')?.nonce;
  return (
    <ViewportPortal>
      <div className="ol-notification-center">
        <div className="ol-notification-stack">
          <MotionConfig nonce={styleNonce}>
            <AnimatePresence initial={false} mode="popLayout">
              {items.map((item) => (
                <NotificationCard
                  key={item.id}
                  item={item}
                  dismiss={() => controller.dismiss(item.id)}
                />
              ))}
            </AnimatePresence>
          </MotionConfig>
        </div>
      </div>
    </ViewportPortal>
  );
}

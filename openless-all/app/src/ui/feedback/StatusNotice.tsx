import { useLayoutEffect, useRef, type ReactNode } from 'react';
import type { ToastVariant } from '../../api/interaction';
import { useReducedMotion } from '../../lib/motion';
import { sampleSpring, supportsCssLinearEasing } from '../../lib/motionSpring';
import { motionDuration, motionEasing } from '../../lib/motionTiming';
import { getMotionTokens, scaledDuration } from '../../lib/motionTokens';
import { useAppViewport } from '../layout/AppViewport';
import './toast.css';

interface StatusNoticeProps {
  children: ReactNode;
  state: string;
  centered?: boolean;
  progress?: boolean;
  notificationKey?: string;
  variant: ToastVariant;
  severity?: 'warning' | 'error';
  present?: boolean;
  onExit?: () => void;
}

type NoticeFrame = { transform: string; opacity: string };
const visible: NoticeFrame = { transform: 'none', opacity: '1' };

function paintedFrame(card: HTMLElement): NoticeFrame {
  const { transform, opacity } = getComputedStyle(card);
  return { transform, opacity };
}

/** A non-modal status surface; the viewport owns clipping and the animation owns removal. */
export function StatusNotice({
  children,
  state,
  centered,
  progress,
  severity,
  variant,
  notificationKey,
  present = true,
  onExit,
}: StatusNoticeProps) {
  const ref = useRef<HTMLDivElement>(null);
  const { boundary } = useAppViewport();
  const reduced = useReducedMotion();
  const exit = useRef(onExit);
  exit.current = onExit;
  const interrupted = useRef<NoticeFrame | null>(null);

  useLayoutEffect(() => {
    if (ref.current) ref.current.inert = !present;
  }, [present]);

  useLayoutEffect(() => {
    const card = ref.current;
    if (!card) return;
    if (typeof card.animate !== 'function') {
      interrupted.current = null;
      if (present) return;
      let cancelled = false;
      // Let the presence owner register the exit before completing without animation.
      queueMicrotask(() => {
        if (!cancelled) exit.current?.();
      });
      return () => {
        cancelled = true;
      };
    }
    let animation: Animation | undefined;
    let opacityAnimation: Animation | undefined;
    let cancelled = false;
    let previousSize = '';
    const previousWillChange = card.style.willChange;
    const stop = () => {
      if (opacityAnimation) {
        opacityAnimation.cancel();
        opacityAnimation = undefined;
      }
      if (!animation) return;
      animation.onfinish = null;
      animation.cancel();
      animation = undefined;
      card.style.willChange = previousWillChange;
    };
    const run = (initial: boolean) => {
      const from = animation ? paintedFrame(card) : interrupted.current;
      interrupted.current = null;
      stop();
      const tokens = getMotionTokens();
      const box = card.getBoundingClientRect();
      // 2i: Enter from top edge 12px out and scale(0.96) on spring (stiffness 600, damping 30).
      const hidden: NoticeFrame = {
        transform: reduced
          ? 'none'
          : `translate3d(0, ${-tokens.toast.offset}px, 0) scale(${tokens.toast.startScale})`,
        opacity: '0',
      };
      previousSize = `${box.width}:${box.height}:${boundary?.clientHeight}`;
      const startFrame = from && reduced ? { ...from, transform: 'none' } : from ?? (initial && present ? hidden : visible);
      const endFrame = present ? visible : hidden;
      const sampled = sampleSpring({
        stiffness: tokens.toast.stiffness,
        damping: tokens.toast.damping,
        mass: 1,
      });
      const duration = reduced
        ? motionDuration.reduced
        : present
          ? scaledDuration(sampled.durationMs, 'toast', tokens)
          : scaledDuration(tokens.toast.exitMs, 'toast', tokens);
      const easing = reduced
        ? motionEasing(present ? 'out' : 'in')
        : present
          ? supportsCssLinearEasing()
            ? sampled.linear
            : motionEasing('strong')
          : motionEasing('in');

      card.style.willChange = reduced ? 'opacity' : 'transform, opacity';
      if (present && !reduced) {
        animation = card.animate(
          [{ transform: startFrame.transform }, { transform: endFrame.transform }],
          { duration, easing, fill: 'both' },
        );
        opacityAnimation = card.animate(
          [{ opacity: startFrame.opacity }, { opacity: endFrame.opacity }],
          {
            duration: scaledDuration(Math.min(120, Math.round(sampled.durationMs * 0.4)), 'toast', tokens),
            easing: 'ease-out',
            fill: 'both',
          },
        );
        opacityAnimation.id = 'ol-notice-enter-opacity';
      } else {
        animation = card.animate([startFrame, endFrame], {
          duration,
          easing,
          fill: 'both',
        });
      }
      animation.id = present ? 'ol-notice-enter' : 'ol-notice-exit';
      const current = animation;
      // A retargeted or unmounted card must not keep a pending finished callback.
      current.onfinish = () => {
        current.onfinish = null;
        if (cancelled || animation !== current || !card.isConnected) return;
        if (present) stop();
        else {
          observer.disconnect();
          card.style.willChange = previousWillChange;
          exit.current?.();
        }
      };
    };
    const observer = new ResizeObserver(() => {
      if (cancelled) return;
      const box = card.getBoundingClientRect();
      if (`${box.width}:${box.height}:${boundary?.clientHeight}` !== previousSize && animation)
        run(false);
    });
    run(true);
    observer.observe(card);
    if (boundary) observer.observe(boundary);
    return () => {
      cancelled = true;
      interrupted.current = animation && card.isConnected ? paintedFrame(card) : null;
      observer.disconnect();
      stop();
    };
  }, [present, reduced, boundary]);

  return (
    <div
      ref={ref}
      className={`ol-notification-card${progress ? ' ol-notification-card--progress' : ''}`}
      data-state={state}
      data-centered={centered || undefined}
      data-type={variant}
      data-notification-key={notificationKey}
      data-variant={variant === 'error' || variant === 'warning' ? 'alert' : 'default'}
      data-severity={severity ?? (state === 'failed' ? 'error' : undefined)}
      aria-hidden={!present || undefined}
    >
      {children}
    </div>
  );
}

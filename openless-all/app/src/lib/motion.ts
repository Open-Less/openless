import { useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from 'react';

import { keyboardInteraction } from './interactionMode';
import { motionDuration, motionEasing } from './motionTiming';

// Presence leaves room for the browser to paint the last frame before removal.
export const OVERLAY_EXIT_MS = motionDuration.exitLg + 36;
export const SETTINGS_EXIT_MS = motionDuration.settingsExit + 36;
const REDUCED_MOTION_QUERY = '(prefers-reduced-motion: reduce)';
let media: MediaQueryList | undefined;

function motionPreference() {
  if (typeof window === 'undefined' || !window.matchMedia) return undefined;
  return (media ??= window.matchMedia(REDUCED_MOTION_QUERY));
}

function subscribeMotionPreference(listener: () => void) {
  const query = motionPreference();
  query?.addEventListener('change', listener);
  return () => query?.removeEventListener('change', listener);
}

export function useReducedMotion() {
  return useSyncExternalStore(
    subscribeMotionPreference,
    () => motionPreference()?.matches ?? false,
    () => false,
  );
}

type Frame = { opacity: string | number; transform: string; filter?: string };
const VISIBLE: Frame = { opacity: 1, transform: 'none', filter: 'none' };
const FADED: Frame = { opacity: 0, transform: 'none', filter: 'none' };
const SETTINGS_HIDDEN: Frame = { opacity: 0, transform: 'none', filter: 'blur(10px)' };
const POP_HIDDEN: Frame = { opacity: 0, transform: 'translate3d(0, 6px, 0) scale(0.94)' };

function currentFrame(element: HTMLElement): Frame {
  const style = getComputedStyle(element);
  return { opacity: style.opacity, transform: style.transform, filter: style.filter };
}

function animate(
  element: HTMLElement,
  from: Frame,
  to: Frame,
  duration: number,
  exiting: boolean,
  easing = motionEasing(exiting ? 'in' : 'out'),
) {
  const previousWillChange = element.style.willChange;
  const usesTransform = from.transform !== 'none' || to.transform !== 'none';
  const usesFilter =
    (from.filter !== undefined && from.filter !== 'none') ||
    (to.filter !== undefined && to.filter !== 'none');
  // A flat fade must not create a transform containing block; only declare properties actually animated.
  element.style.willChange = [
    'opacity',
    usesTransform ? 'transform' : '',
    usesFilter ? 'filter' : '',
  ]
    .filter(Boolean)
    .join(', ');
  const keyframe = (frame: Frame): Keyframe =>
    usesFilter
      ? {
          opacity: frame.opacity,
          transform: frame.transform,
          filter: !frame.filter || frame.filter === 'none' ? 'blur(0px)' : frame.filter,
        }
      : { opacity: frame.opacity, transform: frame.transform };
  const animation = element.animate([keyframe(from), keyframe(to)], { duration, easing, fill: 'both' });
  animation.id = exiting ? 'ol-surface-exit' : 'ol-surface-enter';
  let released = false;
  const releaseLayer = () => {
    if (released) return;
    released = true;
    element.style.willChange = previousWillChange;
  };
  return {
    animation,
    releaseLayer,
    cancel: () => {
      animation.cancel();
      releaseLayer();
    },
  };
}

/** Interrupted overlays resume from their painted pose; no reversed-keyframe restart. */
export function useOverlayMotion(
  ref: RefObject<HTMLElement>,
  closing: boolean,
  variant: 'card' | 'backdrop' | 'sheet' | 'drawer' | 'side-panel' | 'pop' = 'card',
  enabled = true,
  entrance: 'default' | 'settings' = 'default',
) {
  const reduced = useReducedMotion();
  const interrupted = useRef<{ element: HTMLElement; frame: Frame } | null>(null);
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !enabled || typeof element.animate !== 'function') {
      interrupted.current = null;
      return;
    }
    const settingsEntrance = entrance === 'settings';
    const hidden =
      reduced ? FADED : variant === 'pop'
        ? POP_HIDDEN
        : variant === 'backdrop'
          ? settingsEntrance
            ? SETTINGS_HIDDEN
            : FADED
          : {
              opacity: 0,
              transform:
                variant === 'side-panel'
                  ? 'translate3d(calc(100% + 16px), 0, 0)'
                  : variant === 'drawer'
                  ? 'translate3d(12px, 0, 0)'
                  : variant === 'sheet'
                    ? 'translate3d(0, 16px, 0)'
                    : settingsEntrance
                      ? 'none'
                      : 'translate3d(0, 10px, 0) scale(0.95)',
              ...(settingsEntrance ? { filter: 'blur(10px)' } : undefined),
            };
    const painted =
      interrupted.current?.element === element
        ? interrupted.current.frame
        : closing
          ? currentFrame(element)
          : hidden;
    interrupted.current = null;
    const motion = animate(
      element,
      reduced ? { ...painted, transform: 'none', filter: 'none' } : painted,
      closing ? hidden : VISIBLE,
      reduced ? motionDuration.reduced
        : settingsEntrance
          ? closing ? motionDuration.settingsExit : motionDuration.settingsEnter
          : variant === 'sheet'
            ? closing ? motionDuration.exitLg : motionDuration.lg
            : variant === 'pop' || variant === 'backdrop'
              ? closing ? motionDuration.exitSm : motionDuration.sm
              : closing ? motionDuration.exitMd : motionDuration.md,
      closing,
      motionEasing(closing ? 'in' : 'strong'),
    );
    let cancelled = false;
    void motion.animation.finished
      .then(() => {
        if (cancelled) return;
        motion.releaseLayer();
        if (!closing) motion.animation.cancel();
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      interrupted.current =
        motion.animation.playState === 'running' || motion.animation.playState === 'paused'
          ? { element, frame: currentFrame(element) }
          : null;
      motion.cancel();
    };
  }, [ref, closing, variant, enabled, entrance, reduced]);
}

/** Reveal replaced content once; a dialog's first content shares its parent's entrance. */
export function useContentMotion(ref: RefObject<HTMLElement>, key: string) {
  const reduced = useReducedMotion();
  const previous = useRef(key);
  const interrupted = useRef<{ element: HTMLElement; frame: Frame } | null>(null);
  useLayoutEffect(() => {
    const changed = previous.current !== key;
    previous.current = key;
    const element = ref.current;
    if (!element || keyboardInteraction() || typeof element.animate !== 'function') {
      interrupted.current = null;
      return;
    }
    if (!changed) return;
    const from =
      interrupted.current?.element === element
        ? interrupted.current.frame
        : { opacity: 0, transform: 'translate3d(0, 6px, 0)' };
    interrupted.current = null;
    const motion = animate(element, reduced ? { ...from, transform: 'none' } : from,
      VISIBLE, reduced ? motionDuration.reduced : motionDuration.pageEnter, false);
    void motion.animation.finished.then(motion.cancel).catch(() => {});
    return () => {
      interrupted.current =
        motion.animation.playState === 'running' || motion.animation.playState === 'paused'
          ? { element, frame: currentFrame(element) }
          : null;
      motion.cancel();
    };
  }, [ref, key, reduced]);
}

/** A shared highlight moves between selected controls without animating their layout. */
const SELECTION_MEMORY_TTL_MS = 1500;
const selectionMemory = new Map<
  string,
  { selection: string | null; at: number; geometry: { x: number; y: number; width: number } }
>();

/**
 * `persistKey` lets a control that is remounted by a parent (for example a page that swaps
 * its whole subtree when the selection changes) keep sliding from the previously painted chip
 * position instead of snapping to the new one.
 */
export function useSelectionMotion(
  groupRef: RefObject<HTMLElement>,
  indicatorRef: RefObject<HTMLElement>,
  selection: string | null,
  underline = false,
  layoutKey?: string,
  persistKey?: string,
) {
  const reduced = useReducedMotion();
  const previous = useRef<string | null>(null);
  const interrupted = useRef<{ x: number; y: number; width: number } | null>(null);
  // True while a move is running; an effect re-run (layout change, StrictMode) resumes it.
  const inFlight = useRef(false);
  useLayoutEffect(() => {
    const group = groupRef.current;
    const indicator = indicatorRef.current;
    if (!group || !indicator) return;
    let motion: ReturnType<typeof animate> | undefined;
    let lastTarget = '';
    const paintedIndicator = () => {
      const style = getComputedStyle(indicator);
      const matrix = new DOMMatrixReadOnly(style.transform === 'none' ? undefined : style.transform);
      return { x: matrix.e, y: matrix.f, width: parseFloat(style.width) * matrix.a };
    };
    const position = (moving: boolean) => {
      const button = group.querySelector<HTMLElement>(':scope > button[aria-pressed="true"]');
      if (!button) {
        indicator.style.visibility = 'hidden';
        return;
      }
      // Preserve fractional layout coordinates under CSS zoom and dialog transforms.
      // offsetTop/offsetWidth round half-pixel padding and visibly uncenter the chip.
      const outer = group.getBoundingClientRect();
      const inner = button.getBoundingClientRect();
      const style = getComputedStyle(group);
      const borderX = parseFloat(style.borderLeftWidth) || 0;
      const borderY = parseFloat(style.borderTopWidth) || 0;
      const boxWidth =
        parseFloat(style.width) +
        (style.boxSizing === 'border-box'
          ? 0
          : (parseFloat(style.paddingLeft) || 0) +
            (parseFloat(style.paddingRight) || 0) +
            borderX +
            (parseFloat(style.borderRightWidth) || 0));
      const boxHeight =
        parseFloat(style.height) +
        (style.boxSizing === 'border-box'
          ? 0
          : (parseFloat(style.paddingTop) || 0) +
            (parseFloat(style.paddingBottom) || 0) +
            borderY +
            (parseFloat(style.borderBottomWidth) || 0));
      const scaleX = outer.width / boxWidth || 1;
      const scaleY = outer.height / boxHeight || 1;
      const x = (inner.left - outer.left) / scaleX + group.scrollLeft - borderX;
      const y = underline
        ? boxHeight - borderY - (parseFloat(style.borderBottomWidth) || 0) - 2
        : (inner.top - outer.top) / scaleY + group.scrollTop - borderY;
      const height = underline ? 2 : inner.height / scaleY;
      const target = `translate3d(${x}px, ${y}px, 0)`;
      const width = `${inner.width / scaleX}px`;
      const targetKey = `${target}:${width}:${height}`;
      if (targetKey === lastTarget) return;
      const from = interrupted.current ?? paintedIndicator();
      interrupted.current = null;
      motion?.cancel();
      indicator.style.transform = target;
      indicator.style.transformOrigin = 'left center';
      indicator.style.width = width;
      indicator.style.height = `${height}px`;
      indicator.style.visibility = 'visible';
      lastTarget = targetKey;
      inFlight.current = false;
      if (moving && !reduced && !keyboardInteraction() && typeof indicator.animate === 'function') {
        motion = animate(
          indicator,
          { opacity: 1, transform: `translate3d(${from.x}px, ${from.y}px, 0) scaleX(${from.width / (inner.width / scaleX || 1)})` },
          { opacity: 1, transform: `${target} scaleX(1)` },
          motionDuration.sm,
          false,
          motionEasing('move'),
        );
        motion.animation.id = 'ol-selection-move';
        inFlight.current = true;
        void motion.animation.finished
          .then(() => {
            inFlight.current = false;
            motion?.cancel();
          })
          .catch(() => {});
      }
    };
    let continuing = false;
    if (persistKey && previous.current === null) {
      const remembered = selectionMemory.get(persistKey);
      selectionMemory.delete(persistKey);
      if (
        remembered &&
        selection !== null &&
        performance.now() - remembered.at < SELECTION_MEMORY_TTL_MS
      ) {
        interrupted.current = remembered.geometry;
        continuing = true;
      }
    }
    position(
      continuing ||
        inFlight.current ||
        (selection !== null && previous.current !== null && previous.current !== selection),
    );
    previous.current = selection;
    let resizeFrame = 0;
    const observer = new ResizeObserver(() => {
      if (resizeFrame) return;
      resizeFrame = requestAnimationFrame(() => {
        resizeFrame = 0;
        position(false);
      });
    });
    observer.observe(group);
    const activeButton = group.querySelector<HTMLElement>(':scope > button[aria-pressed="true"]');
    if (activeButton) observer.observe(activeButton);
    return () => {
      const painted = paintedIndicator();
      interrupted.current = painted;
      if (persistKey) selectionMemory.set(persistKey, { selection, at: performance.now(), geometry: painted });
      observer.disconnect();
      cancelAnimationFrame(resizeFrame);
      motion?.cancel();
    };
  }, [groupRef, indicatorRef, selection, underline, reduced, layoutKey, persistKey]);
}

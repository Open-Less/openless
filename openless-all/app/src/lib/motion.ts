import { useLayoutEffect, useRef, useSyncExternalStore, type RefObject } from 'react';

import { keyboardInteraction } from './interactionMode';
import { motionDuration, motionEasing } from './motionTiming';
import {
  getMotionTokens,
  scaledDuration,
  shouldSkipDelayedEntrance,
} from './motionTokens';

// Presence leaves room for the browser to paint the last frame before removal.
export const OVERLAY_EXIT_MS = motionDuration.exitLg + 36;
export const SETTINGS_EXIT_MS = motionDuration.settingsExit + 36;
export type OverlayMotionVariant = 'card' | 'backdrop' | 'sheet' | 'drawer' | 'side-panel' | 'pop' | 'preview';
export type MotionPoint = { x: number; y: number };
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
  options?: { composite?: CompositeOperation; opacityDuration?: number; opacityEasing?: string },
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

  const splitOpacity =
    !exiting &&
    options?.opacityDuration !== undefined &&
    options.opacityDuration > 0 &&
    options.opacityDuration < duration &&
    usesTransform &&
    !usesFilter;

  const keyframe = (frame: Frame): Keyframe => {
    if (splitOpacity) {
      return { transform: frame.transform };
    }
    return usesFilter
      ? {
          opacity: frame.opacity,
          transform: frame.transform,
          filter: !frame.filter || frame.filter === 'none' ? 'blur(0px)' : frame.filter,
        }
      : { opacity: frame.opacity, transform: frame.transform };
  };

  const animation = element.animate([keyframe(from), keyframe(to)], {
    duration,
    easing,
    fill: 'both',
    ...(options?.composite ? { composite: options.composite } : undefined),
  });
  animation.id = exiting ? 'ol-surface-exit' : 'ol-surface-enter';

  let opacityAnim: Animation | null = null;
  if (splitOpacity) {
    opacityAnim = element.animate([{ opacity: from.opacity }, { opacity: to.opacity }], {
      duration: options.opacityDuration,
      easing: options.opacityEasing ?? motionEasing('out'),
      fill: 'both',
    });
    opacityAnim.id = 'ol-surface-enter-opacity';
  }

  let released = false;
  const releaseLayer = () => {
    if (released) return;
    released = true;
    element.style.willChange = previousWillChange;
  };
  return {
    animation,
    opacityAnim,
    releaseLayer,
    cancel: () => {
      animation.cancel();
      opacityAnim?.cancel();
      releaseLayer();
    },
  };
}

function clampOriginToElement(element: HTMLElement, origin: MotionPoint): string {
  const rect = element.getBoundingClientRect();
  if (rect.width <= 0 || rect.height <= 0) return 'center center';
  const x = Math.max(0, Math.min(rect.width, origin.x - rect.left));
  const y = Math.max(0, Math.min(rect.height, origin.y - rect.top));
  return `${Math.round(x)}px ${Math.round(y)}px`;
}

/** Interrupted overlays resume from their painted pose; no reversed-keyframe restart. */
export function useOverlayMotion(
  ref: RefObject<HTMLElement>,
  closing: boolean,
  variant: OverlayMotionVariant = 'card',
  enabled = true,
  entrance: 'default' | 'settings' = 'default',
  origin?: MotionPoint | null,
) {
  const reduced = useReducedMotion();
  const interrupted = useRef<{ element: HTMLElement; frame: Frame } | null>(null);
  const originX = origin?.x;
  const originY = origin?.y;
  useLayoutEffect(() => {
    const element = ref.current;
    if (!element || !enabled || typeof element.animate !== 'function') {
      interrupted.current = null;
      return;
    }
    const tokens = getMotionTokens();
    const settingsEntrance = entrance === 'settings';
    const isCentredPanel = !settingsEntrance && (variant === 'pop' || variant === 'card');
    const isPreview = !settingsEntrance && variant === 'preview';

    // Section 2c: if a centred panel opens >280ms after its shortcut trigger, show immediately.
    if (!closing && isCentredPanel && !interrupted.current && shouldSkipDelayedEntrance(performance.now(), tokens)) {
      element.style.opacity = '';
      element.style.transform = '';
      return;
    }

    const previousOrigin = element.style.transformOrigin;
    if (!reduced) {
      if (isPreview && originX !== undefined && originY !== undefined) {
        element.style.transformOrigin = clampOriginToElement(element, { x: originX, y: originY });
      } else if (isCentredPanel) {
        element.style.transformOrigin = 'center center';
      }
    }

    const hidden: Frame = reduced
      ? FADED
      : isPreview
        ? { opacity: 0, transform: `scale(${tokens.preview.startScale})` }
        : isCentredPanel
          ? {
              opacity: 0,
              transform: `translate3d(0, ${tokens.panel.offsetY}px, 0) scale(${tokens.panel.startScale})`,
            }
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
                      ? `translate3d(${tokens.page.offset}px, 0, 0)`
                      : variant === 'sheet'
                        ? 'translate3d(0, 24px, 0)'
                        : settingsEntrance
                          ? 'none'
                          : `translate3d(0, ${tokens.panel.offsetY}px, 0) scale(${tokens.panel.startScale})`,
                ...(settingsEntrance ? { filter: 'blur(10px)' } : undefined),
              };

    const wasInterrupted = interrupted.current?.element === element;
    const painted = wasInterrupted
      ? interrupted.current!.frame
      : closing
        ? currentFrame(element)
        : hidden;
    interrupted.current = null;

    let duration: number;
    let easing: string;
    let opacityDuration: number | undefined;
    let opacityEasing: string | undefined;

    if (reduced) {
      duration = motionDuration.reduced;
      easing = motionEasing(closing ? 'in' : 'out');
    } else if (closing) {
      duration = settingsEntrance
        ? scaledDuration(motionDuration.settingsExit, 'page', tokens)
        : isPreview
          ? scaledDuration(tokens.preview.exitMs, 'preview', tokens)
          : isCentredPanel
            ? scaledDuration(tokens.panel.exitMs, 'panel', tokens)
            : variant === 'backdrop'
              ? scaledDuration(tokens.panel.exitMs, 'panel', tokens)
              : variant === 'sheet'
                ? scaledDuration(motionDuration.exitLg, 'panel', tokens)
                : scaledDuration(motionDuration.exitMd, 'panel', tokens);
      easing = motionEasing('in');
    } else if (isPreview) {
      duration = scaledDuration(motionDuration.md, 'preview', tokens);
      easing = motionEasing('out');
      opacityDuration = scaledDuration(tokens.preview.opacityMs, 'preview', tokens);
      opacityEasing = motionEasing('out');
    } else if (isCentredPanel) {
      duration = scaledDuration(tokens.panel.durationMs, 'panel', tokens);
      easing = motionEasing('out');
      opacityDuration = scaledDuration(tokens.panel.opacityMs, 'panel', tokens);
      opacityEasing = motionEasing('out');
    } else if (variant === 'backdrop') {
      duration = settingsEntrance
        ? scaledDuration(motionDuration.settingsEnter, 'panel', tokens)
        : scaledDuration(tokens.panel.durationMs, 'panel', tokens);
      easing = motionEasing('out');
    } else if (variant === 'sheet') {
      duration = scaledDuration(motionDuration.lg, 'panel', tokens);
      easing = motionEasing('out');
      opacityDuration = scaledDuration(Math.round(motionDuration.lg * 0.6), 'panel', tokens);
      opacityEasing = motionEasing('out');
    } else {
      // Drawer, side-panel slide from edge on ease-out.
      duration = scaledDuration(motionDuration.md, 'panel', tokens);
      easing = motionEasing('out');
      opacityDuration = scaledDuration(Math.round(motionDuration.md * 0.6), 'panel', tokens);
      opacityEasing = motionEasing('out');
    }

    // Rule 3: if element already carries a positioning transform (e.g. translate(-50%)), compose additively.
    const existingTransform = !closing && !reduced ? getComputedStyle(element).transform : 'none';
    const useCompositeAdd =
      !closing &&
      !reduced &&
      existingTransform !== 'none' &&
      !wasInterrupted &&
      !settingsEntrance &&
      variant !== 'backdrop';

    const motion = animate(
      element,
      reduced ? { ...painted, transform: 'none', filter: 'none' } : painted,
      closing ? hidden : VISIBLE,
      duration,
      closing,
      easing,
      {
        composite: useCompositeAdd ? 'add' : undefined,
        opacityDuration,
        opacityEasing,
      },
    );

    // 2d: Preview window's own action buttons follow 100ms later on strong ease-out.
    const buttonAnims: Animation[] = [];
    if (isPreview && !closing && !reduced) {
      const delay = scaledDuration(tokens.preview.buttonDelayMs, 'preview', tokens);
      const btnDuration = scaledDuration(motionDuration.sm, 'preview', tokens);
      const buttons = element.querySelectorAll<HTMLElement>(
        '.ol-dialog-footer button, .ol-preview-actions button, header button',
      );
      buttons.forEach((btn) => {
        if (typeof btn.animate !== 'function') return;
        const anim = btn.animate(
          [
            { opacity: 0, transform: `scale(${tokens.preview.buttonStartScale})` },
            { opacity: 1, transform: 'none' },
          ],
          {
            delay,
            duration: btnDuration,
            easing: motionEasing('strong'),
            fill: 'backwards',
          },
        );
        buttonAnims.push(anim);
      });
    }

    let cancelled = false;
    void motion.animation.finished
      .then(() => {
        if (cancelled) return;
        motion.releaseLayer();
        if (!closing) {
          motion.animation.cancel();
          motion.opacityAnim?.cancel();
          element.style.transformOrigin = previousOrigin;
        }
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      interrupted.current =
        motion.animation.playState === 'running' || motion.animation.playState === 'paused'
          ? { element, frame: currentFrame(element) }
          : null;
      motion.cancel();
      for (const anim of buttonAnims) anim.cancel();
      element.style.transformOrigin = previousOrigin;
    };
  }, [ref, closing, variant, enabled, entrance, originX, originY, reduced]);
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
    const tokens = getMotionTokens();
    const from =
      interrupted.current?.element === element
        ? interrupted.current.frame
        : { opacity: 0, transform: `translate3d(0, ${tokens.page.offset}px, 0)` };
    interrupted.current = null;
    const duration = reduced
      ? motionDuration.reduced
      : scaledDuration(motionDuration.sm, 'page', tokens);
    const motion = animate(
      element,
      reduced ? { ...from, transform: 'none' } : from,
      VISIBLE,
      duration,
      false,
      motionEasing('strong'),
      reduced
        ? undefined
        : {
            opacityDuration: scaledDuration(motionDuration.exitSm, 'page', tokens),
            opacityEasing: motionEasing('out'),
          },
    );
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

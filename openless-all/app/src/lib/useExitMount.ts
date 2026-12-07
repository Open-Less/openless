// Keep overlays mounted until their exit animation completes.

import { useLayoutEffect, useState } from 'react';
import { OVERLAY_EXIT_MS, useReducedMotion } from './motion';
import { motionDuration } from './motionTiming';
import { useMotionTokens } from './motionTokens';

export function resolveExitMountDelayMs(exitMs: number, reduced: boolean, playbackRate: number): number {
  if (reduced) return Math.min(exitMs, motionDuration.reduced + 36);
  return Math.max(1, Math.round(exitMs / Math.max(0.05, playbackRate)));
}

export function useExitMount(open: boolean, exitMs = OVERLAY_EXIT_MS) {
  const [mounted, setMounted] = useState(open);
  const reduced = useReducedMotion();
  const { playbackRate } = useMotionTokens();
  useLayoutEffect(() => {
    if (open) {
      setMounted(true);
      return;
    }
    if (!mounted) return;
    const timer = window.setTimeout(() => {
      setMounted(false);
    }, resolveExitMountDelayMs(exitMs, reduced, playbackRate));
    return () => window.clearTimeout(timer);
  }, [open, mounted, exitMs, reduced, playbackRate]);
  return { mounted: open || mounted, closing: !open };
}

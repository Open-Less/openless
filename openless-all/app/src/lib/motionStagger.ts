/**
 * Stagger timing helper: items follow `stepMs` apart up to `maxItems` (default 8),
 * then the remaining items enter together at the capped delay.
 */
export function staggerDelayMs(
  index: number,
  stepMs = 30,
  maxItems = 8,
  speed = 1,
  reduced = false,
): number {
  if (reduced || index <= 0 || stepMs <= 0) return 0;
  const clamped = Math.min(Math.max(0, Math.floor(index)), Math.max(0, maxItems));
  return Math.round((clamped * stepMs) / Math.max(0.1, speed));
}

export function staggerDelaySec(
  index: number,
  stepMs = 30,
  maxItems = 8,
  speed = 1,
  reduced = false,
): number {
  return staggerDelayMs(index, stepMs, maxItems, speed, reduced) / 1000;
}

import { startTransition, useEffect, useRef, useState, type RefObject } from 'react';

const INITIAL_LIST_ROWS = 24;
const DEFAULT_WINDOW_INITIAL = 60;
const DEFAULT_WINDOW_BATCH = 60;

export interface ProgressiveListOptions {
  initialCount?: number;
  batchSize?: number;
  resetKey?: string | number;
  ensureIncludedIndex?: number;
  scrollRootRef?: RefObject<Element | null>;
}

/**
 * Progressively mounts large lists as the user scrolls near the tail sentinel,
 * avoiding 10,000+ DOM node bursts on initial paint or filter changes while
 * preserving native scrolling and keyboard selection visibility.
 */
export function useProgressiveListRows<T>(
  rows: readonly T[],
  options: ProgressiveListOptions = {},
): {
  visibleRows: readonly T[];
  hasMore: boolean;
  sentinelRef: RefObject<HTMLDivElement>;
} {
  const initialCount = options.initialCount ?? DEFAULT_WINDOW_INITIAL;
  const batchSize = options.batchSize ?? DEFAULT_WINDOW_BATCH;
  const resetKey = options.resetKey;
  const ensureIncludedIndex = options.ensureIncludedIndex ?? -1;
  const scrollRootRef = options.scrollRootRef;

  const [limit, setLimit] = useState(initialCount);
  const sentinelRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    setLimit(initialCount);
  }, [initialCount, resetKey]);

  const effectiveLimit =
    ensureIncludedIndex >= 0
      ? Math.max(limit, ensureIncludedIndex + batchSize)
      : limit;
  const hasMore = rows.length > effectiveLimit;

  useEffect(() => {
    if (!hasMore) return;
    const target = sentinelRef.current;
    if (!target || typeof IntersectionObserver !== 'function') return;
    const observer = new IntersectionObserver(
      (entries) => {
        if (entries.some((entry) => entry.isIntersecting)) {
          startTransition(() => {
            setLimit((current) => Math.min(rows.length, Math.max(current, effectiveLimit) + batchSize));
          });
        }
      },
      {
        root: scrollRootRef?.current ?? null,
        rootMargin: '320px 0px',
      },
    );
    observer.observe(target);
    return () => observer.disconnect();
  }, [batchSize, effectiveLimit, hasMore, rows.length, scrollRootRef]);

  const visibleRows = hasMore ? rows.slice(0, effectiveLimit) : rows;
  return { visibleRows, hasMore, sentinelRef };
}

export function useInitialListRows<T>(rows: T[]): T[] {
  const [complete, setComplete] = useState(false);
  const renderRemainder = !complete && rows.length > INITIAL_LIST_ROWS;
  useEffect(() => {
    if (!renderRemainder) return;
    let next = 0;
    const first = requestAnimationFrame(() => {
      next = requestAnimationFrame(() => {
        startTransition(() => setComplete(true));
      });
    });
    return () => {
      cancelAnimationFrame(first);
      cancelAnimationFrame(next);
    };
  }, [renderRemainder]);
  return renderRemainder ? rows.slice(0, INITIAL_LIST_ROWS) : rows;
}

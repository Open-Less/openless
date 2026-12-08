import { useEffect, useRef, useState } from 'react';

/** Throttle value updates to at most once per animation frame, always flushing the trailing value. */
export function useRafThrottle<T>(value: T): T {
  const [throttled, setThrottled] = useState<T>(value);
  const latest = useRef<T>(value);
  const frame = useRef<number | null>(null);
  latest.current = value;

  useEffect(() => {
    if (frame.current != null) return;
    frame.current = requestAnimationFrame(() => {
      frame.current = null;
      setThrottled(latest.current);
    });
  }, [value]);

  useEffect(
    () => () => {
      if (frame.current != null) cancelAnimationFrame(frame.current);
      frame.current = null;
    },
    [],
  );

  return throttled;
}

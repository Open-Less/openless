import { useRef } from 'react';
import { AnimatePresence, motion } from 'framer-motion';
import { useReducedMotion, useSelectionMotion } from '../../lib/motion';
import { motionCurve, motionDuration } from '../../lib/motionTiming';

export type HistoryContentView = 'repolish' | 'polished' | 'raw' | 'retranscribe';

export interface HistoryViewTabOption {
  value: HistoryContentView;
  label: string;
  title?: string;
}

const SQUEEZE_EASE = motionCurve.move;

export function HistoryViewTabs({
  options,
  value,
  onChange,
  label,
}: {
  options: readonly HistoryViewTabOption[];
  value: HistoryContentView;
  onChange: (value: HistoryContentView) => void;
  label: string;
}) {
  const reduced = useReducedMotion();
  const trackRef = useRef<HTMLDivElement>(null);
  const indicatorRef = useRef<HTMLSpanElement>(null);
  const layoutKey = options.map((option) => `${option.value}:${option.label}`).join('|');
  useSelectionMotion(trackRef, indicatorRef, value, false, layoutKey);

  const transition = reduced
    ? { duration: motionDuration.reduced / 1000, ease: motionCurve.out }
    : {
        duration: motionDuration.sm / 1000,
        ease: motionCurve.out,
        layout: { duration: motionDuration.sm / 1000, ease: SQUEEZE_EASE },
      };

  return (
    <div
      ref={trackRef}
      role="group"
      aria-label={label}
      className="ol-segmented ol-history-view-segmented"
      data-compact=""
    >
      <span ref={indicatorRef} aria-hidden className="ol-segmented-indicator" />
      <AnimatePresence initial={false}>
        {options.map((option) => {
          const active = option.value === value;
          return (
            <motion.button
              key={option.value}
              type="button"
              layout={reduced ? false : 'position'}
              initial={
                reduced
                  ? { opacity: 0 }
                  : {
                      opacity: 0,
                      maxWidth: 0,
                      paddingLeft: 0,
                      paddingRight: 0,
                      scale: 0.92,
                    }
              }
              animate={
                reduced
                  ? { opacity: 1 }
                  : {
                      opacity: 1,
                      maxWidth: 320,
                      paddingLeft: 10,
                      paddingRight: 10,
                      scale: 1,
                    }
              }
              exit={
                reduced
                  ? { opacity: 0, transition: { duration: motionDuration.reduced / 1000, ease: motionCurve.in } }
                  : {
                      opacity: 0,
                      maxWidth: 0,
                      paddingLeft: 0,
                      paddingRight: 0,
                      scale: 0.92,
                      transition: { duration: motionDuration.exitSm / 1000, ease: motionCurve.in },
                    }
              }
              transition={transition}
              className="ol-segmented-option ol-history-view-option"
              aria-pressed={active}
              title={option.title ?? option.label}
              onClick={() => {
                if (!active) onChange(option.value);
              }}
            >
              <span className="ol-segmented-label">{option.label}</span>
            </motion.button>
          );
        })}
      </AnimatePresence>
    </div>
  );
}

import { motion } from 'framer-motion';
import { memo, useCallback, useEffect, useLayoutEffect, useRef, useState, type RefObject } from 'react';
import { useTranslation } from 'react-i18next';
import { Icon } from '../../components/Icon';
import { VoiceOrbStage } from './VoiceOrbStage';
import { useReducedMotion } from '../../lib/motion';
import { motionCurve, motionDuration, motionEasing } from '../../lib/motionTiming';
import { getMotionTokens, scaledDuration, useMotionTokens } from '../../lib/motionTokens';
import type { OS } from '../../components/WindowChrome';
import type { CapsuleState, CapsuleStyle } from '../../lib/types';
import {
  INITIAL_PROCESSING_WAVE_STATE,
  PROCESSING_WAVE_DURATION_MS,
  WAVE_COMPLETE_FADE_DELAY_MS,
  WAVE_COMPLETE_FADE_MS,
  WAVE_COMPLETE_SURGE_MS,
  WAVE_COMPLETE_TARGET_TRANSFORM,
  lensCharDelayMs,
  nextProcessingWaveState,
} from './processingWaveState';
import './CapsuleStyles.css';
import './OpenLessCapsule.css';

// Measured from the 60 fps reference: 232×64 physical pixels at 2×.
const ENVELOPE = [0.22, 0.34, 0.48, 0.65, 0.82, 1, 0.82, 0.65, 0.48, 0.34, 0.22];
export const DEFAULT_CAPSULE_EXIT_MS = motionDuration.exitSm;

const WAVE_BUBBLES = [
  { left: '18%', top: '58%', size: 3.5, delay: '0s', duration: '2.8s' },
  { left: '42%', top: '34%', size: 2.5, delay: '0.6s', duration: '3.1s' },
  { left: '64%', top: '62%', size: 3, delay: '1.1s', duration: '2.6s' },
  { left: '82%', top: '44%', size: 2.5, delay: '0.3s', duration: '2.9s' },
] as const;

const CapsuleWaterWave = memo(function CapsuleWaterWave({
  completing,
  onCompleteFinished,
}: {
  completing: boolean;
  onCompleteFinished: () => void;
}) {
  const layerRef = useRef<HTMLDivElement>(null);
  const progressRef = useRef<HTMLDivElement>(null);

  useLayoutEffect(() => {
    if (!completing) return;
    const layer = layerRef.current;
    const progress = progressRef.current;
    if (!layer || !progress) {
      onCompleteFinished();
      return;
    }
    const computed = getComputedStyle(progress).transform;
    const fromTransform =
      computed && computed !== 'none' ? computed : 'translate3d(-7%, 0, 0)';
    // Hand off from the CSS deceleration keyframe at the exact rendered pixel to
    // a fast ease-out surge to 100%, then dissolve cleanly once full.
    progress.style.animation = 'none';
    progress.style.transform = fromTransform;

    if (typeof progress.animate !== 'function' || typeof layer.animate !== 'function') {
      progress.style.transform = WAVE_COMPLETE_TARGET_TRANSFORM;
      const timer = window.setTimeout(
        onCompleteFinished,
        WAVE_COMPLETE_FADE_DELAY_MS + WAVE_COMPLETE_FADE_MS,
      );
      return () => window.clearTimeout(timer);
    }

    let cancelled = false;
    const surge = progress.animate(
      [{ transform: fromTransform }, { transform: WAVE_COMPLETE_TARGET_TRANSFORM }],
      {
        duration: WAVE_COMPLETE_SURGE_MS,
        easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
        fill: 'forwards',
      },
    );
    const fade = layer.animate([{ opacity: 1 }, { opacity: 0 }], {
      delay: WAVE_COMPLETE_FADE_DELAY_MS,
      duration: WAVE_COMPLETE_FADE_MS,
      easing: 'ease-out',
      fill: 'forwards',
    });
    void fade.finished
      .then(() => {
        if (!cancelled) onCompleteFinished();
      })
      .catch(() => {});

    return () => {
      cancelled = true;
      surge.cancel();
      fade.cancel();
      progress.style.animation = '';
      progress.style.transform = '';
    };
  }, [completing, onCompleteFinished]);

  // Single unified path for body + gentle sinusoidal right crest: guarantees uniform
  // translucency with zero alpha-overlap seam, looping seamlessly over a 32px period.
  const waveCurve =
    'M 124 0 C 127.5 5.3, 127.5 10.7, 124 16 C 120.5 21.3, 120.5 26.7, 124 32 C 127.5 37.3, 127.5 42.7, 124 48 C 120.5 53.3, 120.5 58.7, 124 64';
  const fillPath = `M 0 0 L 124 0 C 127.5 5.3, 127.5 10.7, 124 16 C 120.5 21.3, 120.5 26.7, 124 32 C 127.5 37.3, 127.5 42.7, 124 48 C 120.5 53.3, 120.5 58.7, 124 64 L 0 64 Z`;
  return (
    <div
      ref={layerRef}
      className="ol-capsule-wave-layer"
      data-completing={completing}
      aria-hidden="true"
    >
      <div ref={progressRef} className="ol-capsule-wave-progress">
        <svg
          className="ol-capsule-wave-svg"
          viewBox="0 0 132 64"
          preserveAspectRatio="none"
        >
          <path d={fillPath} fill="var(--ol-pill-wave-fill)" />
          <path
            d={waveCurve}
            fill="none"
            stroke="var(--ol-pill-wave-edge)"
            strokeWidth="1.15"
            strokeLinecap="round"
          />
        </svg>
        <div className="ol-capsule-wave-bubbles">
          {WAVE_BUBBLES.map((b, i) => (
            <span
              key={i}
              className="ol-capsule-wave-bubble"
              style={{
                left: b.left,
                top: b.top,
                width: b.size,
                height: b.size,
                animationDelay: b.delay,
                animationDuration: b.duration,
              }}
            />
          ))}
        </div>
      </div>
    </div>
  );
});

const CapsuleProcessingLens = memo(function CapsuleProcessingLens({
  label,
}: {
  label: string;
}) {
  const chars = Array.from(label);
  return (
    <span className="ol-lens-word" role="status" aria-label={label} title={label}>
      {chars.map((char, index) => {
        const delayMs = lensCharDelayMs(index, chars.length);
        return (
          <span
            key={`${index}-${char}`}
            className="ol-lens-char"
            aria-hidden="true"
            style={{ animationDelay: `${delayMs}ms` }}
          >
            {char === ' ' ? '\u00A0' : char}
          </span>
        );
      })}
    </span>
  );
});

function useCapsulePresence(ref: RefObject<HTMLDivElement>, leaving: boolean, preview: boolean) {
  const reduced = useReducedMotion();
  const interrupted = useRef<Keyframe | null>(null);
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    const tokens = getMotionTokens();
    // 2e: Floating toolbar over content — no overshoot; surface fades in 140ms + settles from
    // translateY(-3px) scale(0.96) over 160ms ease; inner controls slide 30ms behind.
    const visible = { opacity: 1, transform: 'none' };
    const hidden = {
      opacity: 0,
      transform: reduced ? 'none' : 'translate3d(0, -3px, 0) scale(0.96)',
    };
    const target = leaving ? hidden : visible;
    const apply = () => {
      Object.assign(node.style, target, { willChange: '' });
    };
    if (preview || typeof node.animate !== 'function') {
      interrupted.current = null;
      apply();
      return;
    }
    const painted = interrupted.current ?? (leaving ? visible : hidden);
    const from = reduced ? { ...painted, transform: 'none' } : painted;
    interrupted.current = null;
    node.style.willChange = reduced ? 'opacity' : 'opacity, transform';
    const transformDuration = reduced
      ? motionDuration.reduced
      : leaving
        ? scaledDuration(tokens.toolbar.exitMs, 'toolbar', tokens)
        : scaledDuration(tokens.toolbar.surfaceTransformMs, 'toolbar', tokens);
    const animation = node.animate(
      leaving || reduced
        ? [from, target]
        : [{ transform: from.transform }, { transform: target.transform }],
      {
        duration: transformDuration,
        easing: leaving ? motionEasing('in') : 'cubic-bezier(0.2, 1.24, 0.36, 1)',
        fill: 'both',
      },
    );
    let opacityAnimation: Animation | null = null;
    if (!leaving && !reduced) {
      opacityAnimation = node.animate(
        [{ opacity: from.opacity }, { opacity: target.opacity }],
        {
          duration: scaledDuration(tokens.toolbar.surfaceOpacityMs, 'toolbar', tokens),
          easing: motionEasing('out'),
          fill: 'both',
        },
      );
    }
    // 2e: Buttons trail by lagMs (30ms), sliding from 6-10px left & opacity 0.72 over 280ms.
    const buttonAnims: Animation[] = [];
    if (!leaving && !reduced) {
      const delay = scaledDuration(tokens.toolbar.lagMs, 'toolbar', tokens);
      const btnDuration = scaledDuration(tokens.toolbar.buttonDurationMs, 'toolbar', tokens);
      const slide = tokens.toolbar.slidePx;
      node.querySelectorAll<HTMLElement>('.ol-default-action').forEach((btn) => {
        if (typeof btn.animate !== 'function') return;
        buttonAnims.push(
          btn.animate(
            [
              { opacity: tokens.toolbar.buttonOpacityFrom, transform: `translate3d(${-slide}px, 0, 0)` },
              { opacity: 1, transform: 'none' },
            ],
            {
              delay,
              duration: btnDuration,
              easing: motionEasing('strong'),
              fill: 'backwards',
            },
          ),
        );
      });
    }
    animation.id = 'ol-capsule-presence';
    let cancelled = false;
    void animation.finished
      .then(() => {
        if (cancelled) return;
        apply();
        animation.cancel();
        opacityAnimation?.cancel();
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      const paintedNow = getComputedStyle(node);
      interrupted.current = {
        opacity: paintedNow.opacity,
        transform: paintedNow.transform,
      };
      Object.assign(node.style, interrupted.current, { willChange: '' });
      animation.cancel();
      opacityAnimation?.cancel();
      for (const anim of buttonAnims) anim.cancel();
    };
  }, [ref, leaving, preview, reduced]);
}

export function CapsuleWaveform({ level, active = true }: { level: number; active?: boolean }) {
  const root = useRef<HTMLSpanElement>(null);
  const input = useRef(level);
  input.current = level;
  const reduced = useReducedMotion();
  useEffect(() => {
    const bars = root.current?.children;
    if (!bars) return;
    let frame = 0;
    let previous = 0;
    let smoothed = 0;
    const draw = (now: number) => {
      const dt = previous ? Math.min(now - previous, 50) : 16;
      previous = now;
      const voice = active ? Math.min(1, Math.max(0, (input.current - 0.008) / 0.32)) : 0;
      smoothed += (voice - smoothed) * (1 - Math.exp(-dt / (voice > smoothed ? 35 : 90)));
      ENVELOPE.forEach((envelope, index) => {
        // GPU transform scaleY avoids 60fps per-bar layout reflow on macOS and Windows.
        const ripple = reduced ? 1 : 0.86 + 0.14 * Math.sin(now / 85 + index * 0.8);
        const heightPx = 1.5 + 14.5 * Math.pow(smoothed, 0.6) * envelope * ripple;
        (bars[index] as HTMLElement).style.transform = `scaleY(${(heightPx / 16).toFixed(3)})`;
      });
      if (active && !reduced) frame = requestAnimationFrame(draw);
    };
    draw(performance.now());
    return () => cancelAnimationFrame(frame);
  }, [active, reduced, reduced ? level : undefined]);
  return (
    <span ref={root} className="ol-default-waveform" aria-hidden="true">
      {ENVELOPE.map((_, index) => (
        <span key={index} />
      ))}
    </span>
  );
}

interface OpenLessPillProps {
  sessionId?: string;
  os?: OS;
  state: CapsuleState;
  level: number;
  insertedChars?: number;
  message?: string;
  operating?: boolean;
  translation?: boolean;
  warming?: boolean;
  leaving?: boolean;
  onCancel?: () => void;
  onConfirm?: () => void;
  preview?: boolean;
}

/** A persistent shell clips the outgoing controls as it contracts. Content never scales. */
export function OpenLessPill({
  sessionId = '',
  state,
  level,
  insertedChars = 0,
  message,
  operating = false,
  translation = false,
  warming = false,
  leaving = false,
  onCancel,
  onConfirm,
  preview = false,
}: OpenLessPillProps) {
  const { t } = useTranslation();
  const reduced = useReducedMotion();
  const motionTokens = useMotionTokens();
  const root = useRef<HTMLDivElement>(null);
  const morphTransition = reduced
    ? { duration: 0 }
    : {
        duration: scaledDuration(motionTokens.toolbar.materialMs, 'toolbar', motionTokens) / 1000,
        ease: motionCurve.strong,
      };
  useCapsulePresence(root, leaving, preview);
  const recording = state === 'recording';
  const processing = state === 'transcribing' || state === 'polishing';
  const [waveState, setWaveState] = useState(INITIAL_PROCESSING_WAVE_STATE);
  const nextWaveState = nextProcessingWaveState(waveState, {
    state,
    sessionId,
    leaving,
    preview,
    reduced,
  });
  if (nextWaveState !== waveState) {
    setWaveState(nextWaveState);
  }
  const clearCompletingWave = useCallback(() => {
    setWaveState((current) =>
      current.completingSessionId !== null ? { ...current, completingSessionId: null } : current,
    );
  }, []);
  const waveCompleting = nextWaveState.completingSessionId === sessionId && !preview && !reduced;
  const showWave = (processing && !preview) || waveCompleting;
  const [slowSession, setSlowSession] = useState<string | null>(null);
  const slowConnection = processing && slowSession === sessionId;
  useEffect(() => {
    if (!processing || preview) {
      setSlowSession(null);
      return;
    }
    setSlowSession(null);
    const timer = window.setTimeout(() => {
      setSlowSession(sessionId);
    }, PROCESSING_WAVE_DURATION_MS);
    return () => window.clearTimeout(timer);
  }, [processing, preview, sessionId]);

  const slowLabel = t('capsule.slowConnection');
  const label = processing
    ? slowConnection
      ? slowLabel
      : translation
        ? t('capsule.translating')
        : message || t(operating ? 'capsule.using' : 'capsule.thinking')
    : state === 'done'
      ? message || t('capsule.inserted', { count: insertedChars })
      : state === 'cancelled'
        ? t('capsule.cancelled')
        : message || t('capsule.error');
  const labelRef = useRef<HTMLSpanElement>(null);
  const [statusWidth, setStatusWidth] = useState(116);
  useLayoutEffect(() => {
    // Only error states expand beyond 116px; skip ResizeObserver during 60Hz recording/processing.
    if (state !== 'error') return;
    const element = labelRef.current;
    if (!element) return;
    const measure = () =>
      setStatusWidth(
        Math.min(
          label === t('capsule.emptyTranscript') ? 444 : 300,
          Math.max(116, element.scrollWidth + 28),
        ),
      );
    measure();
    const observer = new ResizeObserver(measure);
    observer.observe(element);
    return () => observer.disconnect();
  }, [label, state, t]);
  // Keep capsule width constant at 116px during recording, processing, done, and cancelled;
  // processing copy is clipped inside the capsule instead of expanding it.
  const targetWidth =
    leaving || warming ? 68 : state === 'error' ? statusWidth : 116;
  return (
    <motion.div
      ref={root}
      className="ol-capsule-pill ol-default-capsule"
      data-recording={recording}
      data-warming={warming}
      data-processing={processing}
      data-slow-connection={processing && slowConnection}
      data-translation={translation && (recording || warming)}
      data-error={state === 'error'}
      data-leaving={leaving}
      initial={preview || reduced ? false : { width: 68 }}
      animate={{
        width: targetWidth,
      }}
      transition={morphTransition}
    >
      {showWave && (
        <CapsuleWaterWave
          key={sessionId}
          completing={waveCompleting}
          onCompleteFinished={clearCompletingWave}
        />
      )}
      <div className="ol-default-recording" aria-hidden={!recording && !warming}>
        <button
          className="ol-default-action ol-default-cancel"
          aria-label={t('common.cancel')}
          aria-hidden={!recording}
          disabled={!recording || preview}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onCancel}
        >
          <Icon name="close" size={15} strokeWidth={1.8} />
        </button>
        <CapsuleWaveform level={level} active={recording && !leaving} />
        <button
          className="ol-default-action ol-default-confirm"
          aria-label={t('settings.shortcuts.confirm')}
          aria-hidden={!recording}
          disabled={!recording || preview}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onConfirm}
        >
          <Icon name="check" size={17} strokeWidth={2} />
        </button>
      </div>
      <div className="ol-default-status" aria-hidden={recording || warming}>
        {processing && slowConnection && reduced ? (
          <span className="ol-capsule-slow-static" role="status" title={slowLabel}>
            {t(operating ? 'capsule.using' : 'capsule.thinking')}
          </span>
        ) : processing && slowConnection ? (
          <div className="ol-capsule-marquee" role="status" title={slowLabel}>
            <div className="ol-capsule-marquee-track">
              <span className="ol-capsule-marquee-item">{slowLabel}</span>
              <span className="ol-capsule-marquee-item" aria-hidden="true">
                {slowLabel}
              </span>
            </div>
          </div>
        ) : processing && !preview ? (
          <CapsuleProcessingLens key={sessionId} label={label} />
        ) : (
          <span ref={labelRef} role="status" title={label}>
            {label}
          </span>
        )}
      </div>
      {processing && (
        <button
          className="ol-default-processing-cancel"
          aria-label={`${label} · ${t('common.cancel')}`}
          disabled={preview}
          onMouseDown={(event) => event.preventDefault()}
          onClick={onCancel}
        />
      )}
    </motion.div>
  );
}

export function CapsuleStylePreview({ style }: { style: CapsuleStyle }) {
  return (
    <div className="ol-capsule-style-preview" data-style={style} aria-hidden="true">
      {style === 'siri' ? (
        <div className="ol-siri-capsule-preview">
          <VoiceOrbStage os="mac" state="recording" level={0.2} />
        </div>
      ) : (
        <OpenLessPill state="recording" level={0.2} preview />
      )}
    </div>
  );
}

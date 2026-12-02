import { measureTabularDigit } from '../../lib/tabularTextMetrics';
import { motionCurve } from '../../lib/motionTiming';
import { animate, motion, useMotionValue, useReducedMotion, useTransform } from 'framer-motion';
import { useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import './CapsuleStyles.css';
import {
  INSERT_TEXT_MOTION,
  appendedBirthAdvance,
  clampInsertContentWidth,
  diffInsertWindowUnits,
  firstBornIndex,
  planCapsuleInsertMotion,
  INSERT_TEXT_RENDER_WINDOW,
  planCharDelays,
  prefixWidths,
  rightAnchoredPositions,
  selectInsertRenderWindow,
  type InsertUnit,
} from '../../lib/insertTextAnimation';
import { Icon } from '../../components/Icon';
import {
  applyTranscriptEvent,
  applyTranscriptSessionId,
  applyTranscriptSnapshot,
  beginTranscriptGeneration,
  clearTranscriptText,
  createTranscriptViewState,
  shouldRetryTranscriptSnapshot,
  type TranscriptViewState,
} from '../../lib/backendEvent';
import { useMainCaptionTrace } from './useMainCaptionTrace';
import { capsuleTranscriptFontSize, visibleCapsuleTranscript } from '../../lib/capsuleTranscript';
import { getCapsuleTranscriptRailHeight, parseCapsuleStyle } from '../../lib/capsuleLayout';
import { getSettings } from '../../api/preferences';
import { createCapsuleSubscriptions, getCapsuleSnapshot } from '../../api/dictation';
import { isTauriHost } from '../../runtime/environment';
import type { CapsuleSnapshot, CapsuleState, CapsuleStyle } from '../../api/contracts';

export type LiveTranscriptTone = 'frost' | 'dark';

export { CapsuleTranslationBadge } from './CapsuleTranslationBadge';

export interface LiveTranscriptPillProps {
  text: string;
  tone?: LiveTranscriptTone;
  stageWidth: number;
  maxWidth: number;
  minWidth?: number;
  height?: number;
  onCancel?: () => void;
  onConfirm?: () => void;
  cancelEnabled?: boolean;
  confirmEnabled?: boolean;
  cancelLabel?: string;
  confirmLabel?: string;
  controlSize?: number;
  fontSize?: number;
}

const FONT_SIZE = 16;
const DEFAULT_PILL_HEIGHT = 40;

let measureCanvas: HTMLCanvasElement | null = null;

function getSansFont(): string {
  if (typeof window === 'undefined') return 'system-ui, sans-serif';
  const token = getComputedStyle(document.documentElement)
    .getPropertyValue('--ol-font-sans')
    .trim();
  return token || 'system-ui, sans-serif';
}

function measureGlyphWidth(glyph: string, fontSize: number): number {
  if (typeof document === 'undefined') {
    return Math.max(fontSize * 0.92, glyph.length * fontSize);
  }
  if (!measureCanvas) measureCanvas = document.createElement('canvas');
  const ctx = measureCanvas.getContext('2d');
  if (!ctx) return fontSize;
  const weight =
    getComputedStyle(document.documentElement).getPropertyValue('--ol-font-weight-medium').trim() ||
    '500';
  ctx.font = `${weight} ${fontSize}px ${getSansFont()}`;
  const raw =
    measureTabularDigit(glyph, ctx.font) ?? ctx.measureText(glyph === ' ' ? '\u00a0' : glyph).width;
  return Math.max(1, raw) + INSERT_TEXT_MOTION.glyphGapPx;
}

export interface CapsuleTranscriptRailProps {
  text: string;
  tone?: LiveTranscriptTone;
  stageWidth: number;
  maxWidth: number;
  height?: number;
  fontSize?: number;
}

/** Transcript is deliberately a sibling rail: the capsule body remains responsible for audio feedback and controls. */
export function CapsuleTranscriptRail({
  text,
  tone = 'frost',
  stageWidth,
  maxWidth,
  height = DEFAULT_PILL_HEIGHT,
  fontSize = FONT_SIZE,
}: CapsuleTranscriptRailProps) {
  const liveText = text.trim();
  if (!liveText) return null;
  return (
    <div className="ol-capsule-transcript-rail" data-tone={tone} data-transcript-rail="true">
      <LiveTranscriptPill
        text={liveText}
        tone={tone}
        stageWidth={stageWidth}
        maxWidth={maxWidth}
        height={height}
        fontSize={fontSize}
      />
    </div>
  );
}

/**
 * Windows renders the transcript in a separate, permanently click-through HWND.
 * The capsule HWND can therefore keep a small, reliable native hit region for
 * its controls while this rail never participates in cross-process hit testing.
 */
export function CapsuleTranscriptOverlay() {
  const { t } = useTranslation();
  const [state, setState] = useState<CapsuleState>('idle');
  const [style, setStyle] = useState<CapsuleStyle>('classic');
  const [text, setText] = useState('');
  const [enabled, setEnabled] = useState(true);
  const [fontSize, setFontSize] = useState(14);
  const [selectionPolish, setSelectionPolish] = useState(false);
  const [translation, setTranslation] = useState(false);
  const transcriptRef = useRef<TranscriptViewState>(createTranscriptViewState());
  const stateRef = useRef<CapsuleState>('idle');
  const liveText = visibleCapsuleTranscript(text, enabled, state, selectionPolish);
  const observeCaptionTrace = useMainCaptionTrace(transcriptRef, liveText);
  const snapshotRetryDelays = [0, 16, 32, 64, 128, 256] as const;

  useEffect(() => {
    if (!isTauriHost()) return;
    const events = createCapsuleSubscriptions();
    let cancelled = false;
    let preferenceRevision = 0;
    let stylePreference: CapsuleStyle | undefined;
    void (async () => {
      const replayActiveSessionTranscript = async (sessionId: string) => {
        const snapshot = await getCapsuleSnapshot();
        if (cancelled || !snapshot || snapshot.sessionId !== sessionId) return;
        const current = transcriptRef.current;
        if (shouldRetryTranscriptSnapshot(current, snapshot)) return;
        const next = applyTranscriptSnapshot(current, snapshot);
        if (next === current) return;
        transcriptRef.current = next;
        setText(next.text);
      };
      if (
        !(await events.state((payload) => {
          const previousState = stateRef.current;
          const previousTranscript = transcriptRef.current;
          const sessionTranscript = applyTranscriptSessionId(previousTranscript, payload.sessionId);
          const sessionChanged = sessionTranscript !== previousTranscript;
          transcriptRef.current = sessionTranscript;
          stateRef.current = payload.state;
          setState(payload.state);
          if (!stylePreference && payload.capsuleStyle)
            setStyle(parseCapsuleStyle(payload.capsuleStyle) ?? 'classic');
          setSelectionPolish(payload.selectionPolish === true);
          setTranslation(payload.translation === true);
          const sessionId = payload.sessionId;
          const reactivatedSession =
            payload.state === 'recording' &&
            previousState !== 'recording' &&
            !sessionChanged &&
            !previousTranscript.sessionStartObserved &&
            sessionId != null &&
            sessionTranscript.sessionId === sessionId;
          if (reactivatedSession) {
            void replayActiveSessionTranscript(sessionId);
          } else if (
            payload.state === 'recording' &&
            previousState !== 'recording' &&
            !sessionChanged
          ) {
            transcriptRef.current = beginTranscriptGeneration(transcriptRef.current);
            setText(transcriptRef.current.text);
          } else if (sessionChanged) {
            setText(sessionTranscript.text);
          }
          if (['idle', 'done', 'cancelled', 'error'].includes(payload.state)) {
            transcriptRef.current = clearTranscriptText(transcriptRef.current);
            setText('');
          }
        }))
      )
        return;
      if (
        !(await events.transcript((payload) => {
          const previous = transcriptRef.current;
          const next = applyTranscriptEvent(previous, payload);
          observeCaptionTrace(payload, previous, next);
          transcriptRef.current = next;
          setText(next.text);
        }))
      )
        return;
      if (
        !(await events.preferences((preferences) => {
          preferenceRevision += 1;
          setEnabled(preferences.capsuleTranscriptEnabled ?? true);
          setFontSize(capsuleTranscriptFontSize(preferences.capsuleTranscriptFontSize));
          const nextStyle = parseCapsuleStyle(preferences.capsuleStyle);
          if (nextStyle) {
            stylePreference = nextStyle;
            setStyle(nextStyle);
          }
        }))
      )
        return;
      const applySnapshot = (
        snapshot: CapsuleSnapshot,
        fallbackStyle: CapsuleStyle,
      ): 'retry' | 'done' => {
        const previousTranscript = transcriptRef.current;
        if (shouldRetryTranscriptSnapshot(previousTranscript, snapshot)) return 'retry';
        const nextTranscript = applyTranscriptSnapshot(previousTranscript, snapshot);
        if (nextTranscript === previousTranscript) return 'done';
        const sessionChanged =
          snapshot.sessionId !== null && snapshot.sessionId !== previousTranscript.sessionId;
        transcriptRef.current = nextTranscript;
        setText(nextTranscript.text);

        const previousState = stateRef.current;
        stateRef.current = snapshot.state;
        setState(snapshot.state);
        setStyle(
          stylePreference ?? parseCapsuleStyle(snapshot.capsuleStyle ?? fallbackStyle) ?? 'classic',
        );
        setSelectionPolish(snapshot.selectionPolish === true);
        setTranslation(snapshot.translation === true);
        if (snapshot.state === 'recording' && previousState !== 'recording' && !sessionChanged) {
          transcriptRef.current = beginTranscriptGeneration(transcriptRef.current);
          setText(transcriptRef.current.text);
        }
        if (['idle', 'done', 'cancelled', 'error'].includes(snapshot.state)) {
          transcriptRef.current = clearTranscriptText(transcriptRef.current);
          setText('');
        }
        return 'done';
      };
      const replaySnapshot = async (fallbackStyle: CapsuleStyle) => {
        for (const delayMs of snapshotRetryDelays) {
          if (cancelled) return;
          if (delayMs > 0) {
            await new Promise<void>((resolve) => window.setTimeout(resolve, delayMs));
          }
          if (cancelled) return;
          const snapshot = await getCapsuleSnapshot();
          if (cancelled) return;
          if (!snapshot) continue;
          if (applySnapshot(snapshot, fallbackStyle) === 'done') return;
        }
      };
      const observedPreferences = preferenceRevision;
      const preferences = await getSettings();
      if (cancelled) return;
      if (preferenceRevision === observedPreferences) {
        setEnabled(preferences.capsuleTranscriptEnabled ?? true);
        setFontSize(capsuleTranscriptFontSize(preferences.capsuleTranscriptFontSize));
        stylePreference = parseCapsuleStyle(preferences.capsuleStyle);
        setStyle(stylePreference ?? 'classic');
      }
      await replaySnapshot(preferences.capsuleStyle);
    })().catch((error) => {
      if (!cancelled) console.warn('[capsule-rail] subscription failed', error);
    });
    return () => {
      cancelled = true;
      events.dispose();
    };
  }, []);

  const typeless = style === 'typeless';
  const railHeight = getCapsuleTranscriptRailHeight(style);
  return (
    <div
      className={`ol-capsule-transcript-overlay${typeless ? ' ol-typeless-capsule-wrap ol-capsule-transcript-overlay--typeless' : ''}`}
      data-style={style}
      data-transcript-visible={liveText ? 'true' : 'false'}
    >
      <CapsuleTranscriptRail
        text={liveText}
        fontSize={typeless ? fontSize / 0.447 : fontSize}
        tone={typeless ? 'dark' : 'frost'}
        stageWidth={460}
        maxWidth={440}
        height={railHeight}
      />
      {translation && !selectionPolish && typeless && (
        <div className="ol-typeless-translation-row">
          <span className="ol-typeless-translation">{t('capsule.translating')}</span>
        </div>
      )}
    </div>
  );
}

export function LiveTranscriptPill({
  text,
  tone = 'frost',
  stageWidth,
  maxWidth,
  minWidth = INSERT_TEXT_MOTION.minWidth,
  height = DEFAULT_PILL_HEIGHT,
  onCancel,
  onConfirm,
  cancelEnabled = true,
  confirmEnabled = true,
  cancelLabel,
  confirmLabel,
  controlSize = 28,
  fontSize = FONT_SIZE,
}: LiveTranscriptPillProps) {
  const reduceMotion = useReducedMotion();
  const hasControls = Boolean(onCancel || onConfirm);
  const padX = INSERT_TEXT_MOTION.padX + (hasControls ? controlSize + 6 : 0);
  const pillMinWidth = hasControls ? Math.max(minWidth, controlSize * 2 + 72) : minWidth;
  const [units, setUnits] = useState<InsertUnit[]>(() => diffInsertWindowUnits([], text));
  const [seenText, setSeenText] = useState(text);
  if (text !== seenText) {
    setSeenText(text);
    setUnits((prev) => diffInsertWindowUnits(prev, text));
  }

  const renderWindow = useMemo(
    () =>
      selectInsertRenderWindow(
        units,
        (glyph) => measureGlyphWidth(glyph, fontSize),
        maxWidth,
        padX,
        INSERT_TEXT_RENDER_WINDOW,
      ),
    [units, fontSize, maxWidth, padX],
  );
  const renderUnits = renderWindow.units;
  const widths = renderWindow.widths;
  const contentWidth = useMemo(
    () =>
      clampInsertContentWidth(
        widths.reduce((sum, width) => sum + width, 0),
        maxWidth,
        padX,
      ),
    [widths, maxWidth, padX],
  );
  const positions = useMemo(() => rightAnchoredPositions(widths), [widths]);
  // Start appended glyphs beyond the old tail, so they never appear on top of
  // retained text while the displacement spring is still gathering speed.
  const birthAdvance = appendedBirthAdvance(renderUnits, widths);
  const originIndex = firstBornIndex(renderUnits);
  const starts = useMemo(() => prefixWidths(widths), [widths]);
  const originX = (starts[originIndex] ?? 0) + (widths[originIndex] ?? 0) / 2;
  const insertedCount = renderUnits.filter((unit) => unit.born).length;
  const delays = useMemo(
    () => planCharDelays(widths, originIndex, insertedCount),
    [widths, originIndex, insertedCount],
  );
  const plan = useMemo(
    () =>
      planCapsuleInsertMotion({
        stageWidth,
        contentWidth,
        originX,
        minWidth: pillMinWidth,
        maxWidth,
        padX,
      }),
    [stageWidth, contentWidth, originX, pillMinWidth, maxWidth, padX],
  );

  const widthMv = useMotionValue(pillMinWidth);
  const rightEdgeMv = useMotionValue(stageWidth / 2 + pillMinWidth / 2);
  // Delayed recentering may otherwise push a large batch beyond the native
  // WebView's left edge. Constrain the rendered frame, not spring momentum.
  const visibleRightMv = useTransform([rightEdgeMv, widthMv], ([right, width]) =>
    Math.max(Number(width), Math.min(stageWidth, Number(right))),
  );
  const leftMv = useTransform(
    [visibleRightMv, widthMv],
    ([right, width]) => Number(right) - Number(width),
  );
  const trackRightMv = useTransform(visibleRightMv, (right) => stageWidth - Number(right) + padX);

  const trackWidthMv = useTransform(widthMv, (width) => Math.max(1, width - padX * 2));

  useEffect(() => {
    if (reduceMotion) {
      widthMv.set(plan.width);
      rightEdgeMv.set(plan.rightEdge);
      return undefined;
    }
    const widthAnim = animate(widthMv, plan.width, {
      type: 'spring',
      ...INSERT_TEXT_MOTION.widthSpring,
      delay: plan.widthDelayMs / 1000,
    });
    const rightAnim = animate(rightEdgeMv, plan.rightEdge, {
      type: 'spring',
      ...INSERT_TEXT_MOTION.recenterSpring,
      delay: plan.recenterDelayMs / 1000,
    });
    return () => {
      widthAnim.stop();
      rightAnim.stop();
    };
  }, [
    plan.width,
    plan.rightEdge,
    plan.widthDelayMs,
    plan.recenterDelayMs,
    reduceMotion,
    rightEdgeMv,
    widthMv,
  ]);

  const overflowing = contentWidth + padX * 2 >= maxWidth - 0.5;

  return (
    <div
      className="ol-live-transcript-stage"
      data-tone={tone}
      data-controls={hasControls ? 'true' : 'false'}
      style={{ width: '100%', height, maxWidth: stageWidth }}
    >
      <motion.div
        className="ol-live-transcript-pill"
        data-tone={tone}
        style={{
          left: leftMv,
          width: widthMv,
          height,
          pointerEvents: hasControls ? 'auto' : 'none',
        }}
      >
        {onCancel && (
          <button
            type="button"
            className="ol-live-transcript-control"
            style={{ width: controlSize, height: controlSize }}
            aria-label={cancelLabel}
            disabled={!cancelEnabled}
            onMouseDown={(event) => event.preventDefault()}
            onClick={onCancel}
          >
            <Icon name="close" size={Math.round(controlSize * 0.42)} strokeWidth={2.1} />
          </button>
        )}
        {onConfirm && (
          <button
            type="button"
            className="ol-live-transcript-control ol-live-transcript-confirm"
            style={{ width: controlSize, height: controlSize, marginLeft: 'auto' }}
            aria-label={confirmLabel}
            disabled={!confirmEnabled}
            onMouseDown={(event) => event.preventDefault()}
            onClick={onConfirm}
          >
            <Icon name="check" size={Math.round(controlSize * 0.44)} strokeWidth={2.1} />
          </button>
        )}
      </motion.div>
      <motion.div
        className="ol-live-transcript-track"
        data-overflow={overflowing ? 'true' : 'false'}
        style={{
          right: trackRightMv,
          width: trackWidthMv,
          fontSize,
          height,
        }}
      >
        {renderUnits.map((unit, index) => (
          <motion.span
            key={unit.key}
            className="ol-live-transcript-position"
            aria-hidden="true"
            initial={{ x: positions[index] + (unit.born ? birthAdvance : 0) }}
            animate={{ x: positions[index] }}
            transition={
              reduceMotion
                ? { duration: 0 }
                : {
                    type: 'spring',
                    ...INSERT_TEXT_MOTION.shiftSpring,
                    delay: (delays[index] ?? 0) / 1000,
                  }
            }
            style={{ width: widths[index] }}
          >
            <TranscriptGlyph
              text={unit.text}
              delay={delays[index] ?? 0}
              reduceMotion={Boolean(reduceMotion)}
            />
          </motion.span>
        ))}
      </motion.div>
      <span className="ol-live-transcript-sr" role="status" aria-live="polite">
        {text}
      </span>
    </div>
  );
}

/** Birth timing belongs to this keyed glyph, not to later recognition revisions. */
function TranscriptGlyph({
  text,
  delay,
  reduceMotion,
}: {
  text: string;
  delay: number;
  reduceMotion: boolean;
}) {
  const [birthDelay] = useState(delay);
  return (
    <motion.span
      className="ol-live-transcript-char"
      initial={
        reduceMotion
          ? false
          : {
              opacity: 0,
              y: INSERT_TEXT_MOTION.bornY,
              filter: `blur(${INSERT_TEXT_MOTION.bornBlurPx}px)`,
            }
      }
      animate={{ opacity: 1, y: 0, filter: 'blur(0px)', transitionEnd: { filter: 'none' } }}
      transition={
        reduceMotion
          ? { duration: 0 }
          : {
              opacity: {
                duration: INSERT_TEXT_MOTION.bornFadeMs / 1000,
                ease: motionCurve.strong,
                delay: birthDelay / 1000,
              },
              y: { type: 'spring', ...INSERT_TEXT_MOTION.charSpring, delay: birthDelay / 1000 },
              filter: {
                duration: INSERT_TEXT_MOTION.bornFadeMs / 1000,
                ease: motionCurve.strong,
                delay: birthDelay / 1000,
              },
            }
      }
    >
      {text === ' ' ? '\u00a0' : text}
    </motion.span>
  );
}

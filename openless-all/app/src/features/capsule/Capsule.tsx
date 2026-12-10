import { motion } from 'framer-motion';
import { collectCapsuleInputRegions } from '../../lib/capsuleInputRegions';
import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import { useTranslation } from 'react-i18next';
import {
  getRuntimeEnvironment,
  isDesktopOS,
  isNativeDesktopHost,
  supportsCapsuleInputRegions,
  type OS,
} from '../../runtime/environment';
import { createCapsuleRegionPublisher } from '../../runtime/windows/capsuleInput';
import { warmUpSiriShaders } from './SiriGL';
import { useReducedMotion } from '../../lib/motion';
import { VoiceOrbStage } from './VoiceOrbStage';
import { DEFAULT_CAPSULE_EXIT_MS, OpenLessPill } from './OpenLessCapsule';
import { motionCurve, motionDuration } from '../../lib/motionTiming';
import { CapsuleTranscriptRail, CapsuleTranslationBadge } from './LiveTranscriptPill';
import { CapsulePickerMenu } from './capsulePickerMenu';
import { CapsuleStyleBadge } from './CapsuleStyleBadge';
import { CapsuleReferenceBadge } from './CapsuleReferenceBadge';
import {
  REFERENCE_NOTICE_MS,
  referenceBadgeView,
  updateReferenceBadge,
  type ReferenceBadgeState,
} from './referenceBadgeView';
import {
  projectCapsuleOutputStyle,
  sameCapsuleOutputStyle,
  type CapsuleOutputStyle,
} from './capsuleOutputStyle';
import { useMainCaptionTrace } from './useMainCaptionTrace';
import { capsuleTranscriptFontSize, visibleCapsuleTranscript } from '../../lib/capsuleTranscript';
import { getSettings } from '../../api/preferences';
import { cancelDictation, setCapsuleTranscriptVisible, stopDictation } from '../../api/dictation';
import {
  getCapsuleHostMetrics,
  getCapsulePillMetrics,
  getClassicCapsuleGeometry,
  getCapsuleTranscriptRailHeight,
  parseCapsuleStyle,
} from '../../lib/capsuleLayout';
import {
  createCapsuleSubscriptions,
  getCapsuleAuxiliarySnapshot,
  getCapsuleSnapshot,
} from '../../api/dictation';
import type {
  CapsulePayload,
  CapsuleState,
  CapsuleStyle,
  InsertFallbackCardPayload,
  PendingCorrection,
} from '../../api/contracts';
import { VocabSuggestionCard } from '../vocabulary-learning/VocabSuggestionCard';
import { InsertFallbackCard } from './InsertFallbackCard';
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

const CAPSULE_KEYFRAMES = `
  @keyframes capsule-in {
    from { opacity: 0; transform: translate3d(0, -3px, 0) scale(0.96); }
    to   { opacity: 1; transform: none; }
  }
  @keyframes capsule-out {
    from { opacity: 1; transform: none; }
    to   { opacity: 0; transform: translate3d(0, -3px, 0) scale(0.96); }
  }
  /* Thinking dots (fluid dots) entrance: pure fade-in that catches the light orb —
     the dots' own "spread from center" motion is driven by the shader's uGather,
     so no scale punch here. */
  @keyframes siri-orb-in {
    from { opacity: 0; }
    to   { opacity: 1; }
  }
  @keyframes selection-polish-spinner {
    to { transform: rotate(360deg); }
  }

`;

if (typeof document !== 'undefined' && !document.getElementById('capsule-keyframes')) {
  const tag = document.createElement('style');
  tag.id = 'capsule-keyframes';
  tag.textContent = CAPSULE_KEYFRAMES;
  document.head.appendChild(tag);
}

interface SelectionPolishNoticeProps {
  state: CapsuleState;
  message?: string;
}

/** Non-interactive one-line selection polish notice inside the capsule window. */
function SelectionPolishNotice({ state, message }: SelectionPolishNoticeProps) {
  const { t } = useTranslation();
  const processing = state === 'polishing';
  const failed = state === 'error';
  const completed = state === 'done';
  const cancelled = state === 'cancelled';
  const label =
    message ??
    (processing
      ? t('capsule.selectionPolish.polishing')
      : completed
        ? t('capsule.selectionPolish.replaced')
        : cancelled
          ? t('capsule.selectionPolish.noSelection')
          : t('capsule.selectionPolish.failed'));
  const color = failed
    ? '#ff8278'
    : completed
      ? '#63d596'
      : cancelled
        ? 'var(--ol-capsule-center-ink)'
        : '#8fc0ff';
  const symbol = completed ? '✓' : failed ? '!' : cancelled ? '·' : null;

  return (
    <div
      role={failed ? 'alert' : 'status'}
      aria-live="polite"
      style={{
        display: 'inline-flex',
        alignItems: 'center',
        gap: 8,
        maxWidth: 360,
        padding: '8px 14px',
        borderRadius: 999,
        border: failed
          ? '1px solid rgba(255, 112, 102, 0.42)'
          : '1px solid var(--ol-capsule-pill-border)',
        background: 'var(--ol-capsule-pill-bg)',
        boxShadow: 'var(--ol-capsule-pill-shadow)',
        color,
        fontFamily: 'var(--ol-font-sans)',
        fontSize: 13,
        fontWeight: 'var(--ol-font-weight-semibold)',
        lineHeight: 1.25,
        letterSpacing: '0.01em',
        pointerEvents: 'none',
      }}
    >
      {processing ? (
        <span
          aria-hidden="true"
          style={{
            width: 12,
            height: 12,
            flex: '0 0 auto',
            border: '2px solid rgba(143, 192, 255, 0.32)',
            borderTopColor: color,
            borderRadius: '50%',
            animation: 'selection-polish-spinner .75s linear infinite',
          }}
        />
      ) : (
        <span
          aria-hidden="true"
          style={{
            display: 'inline-flex',
            width: 13,
            justifyContent: 'center',
            flex: '0 0 auto',
            color,
            fontSize: completed ? 15 : 16,
            fontWeight: 'calc(800 + var(--ol-font-weight-offset))',
            lineHeight: 1,
          }}
        >
          {symbol}
        </span>
      )}
      <span
        style={{
          overflow: 'hidden',
          textOverflow: 'ellipsis',
          whiteSpace: 'nowrap',
        }}
      >
        {label}
      </span>
    </div>
  );
}

interface ClassicCapsuleProps {
  sessionId?: string;
  os: OS;
  state: CapsuleState;
  level: number;
  insertedChars: number;
  message?: string;
  transcript?: string;
  transcriptFontSize?: number;
  operating: boolean;
  translation: boolean;
  leaving: boolean;
  warming: boolean;
}

function ClassicCapsule({
  sessionId,
  os,
  state,
  level,
  insertedChars,
  message,
  transcript,
  transcriptFontSize = 14,
  operating,
  translation,
  leaving,
  warming,
}: ClassicCapsuleProps) {
  const hostMetrics = getCapsuleHostMetrics(os, translation, 'classic');
  const onCancel = useCallback(() => {
    void cancelDictation(sessionId);
  }, [sessionId]);
  const onConfirm = useCallback(() => {
    void stopDictation(sessionId);
  }, [sessionId]);
  const liveText = transcript?.trim() ?? '';

  return (
    <div className="ol-classic-capsule-stack">
      {liveText && (
        <CapsuleTranscriptRail
          text={liveText}
          fontSize={transcriptFontSize}
          tone="frost"
          stageWidth={hostMetrics.width}
          maxWidth={hostMetrics.width - 16}
          height={getCapsuleTranscriptRailHeight('classic')}
        />
      )}
      <OpenLessPill
        sessionId={sessionId}
        os={os}
        state={state}
        level={level}
        insertedChars={insertedChars}
        message={message}
        operating={operating}
        translation={translation}
        leaving={leaving}
        warming={warming}
        onCancel={onCancel}
        onConfirm={onConfirm}
      />
    </div>
  );
}

const EXIT_ANIM_MS_SIRI = motionDuration.exitMd;
const EXIT_ANIM_MS_CLASSIC = DEFAULT_CAPSULE_EXIT_MS;

// Moving-average warm→ready duration (ms) persisted in localStorage.
const WARMUP_MS_KEY = 'ol-capsule-warmup-ms';
const WARMUP_MS_DEFAULT = 150;
function readWarmupMs(): number {
  if (typeof localStorage === 'undefined') return WARMUP_MS_DEFAULT;
  const raw = Number(localStorage.getItem(WARMUP_MS_KEY));
  return Number.isFinite(raw) && raw > 0 ? Math.min(600, Math.max(60, raw)) : WARMUP_MS_DEFAULT;
}
let capsuleStateFirstLogged = false;

const CAPSULE_PREVIEW_STATES: CapsuleState[] = [
  'idle',
  'recording',
  'transcribing',
  'polishing',
  'done',
  'cancelled',
  'error',
];

const INSERT_DEMO_CHUNKS = [
  '帮我',
  '帮我查找一',
  '帮我查找一下',
  '帮我查找一下10',
  '帮我查找一下10六号',
];
const INSERT_DEMO_GAPS_MS = [420, 560, 640, 540, 280];

function getPreviewCapsulePayload() {
  if (isNativeDesktopHost() || typeof window === 'undefined') {
    return {
      state: 'idle' as CapsuleState,
      level: 0,
      message: undefined,
      translation: false,
      warming: false,
      selectionPolish: false,
      style: 'classic' as CapsuleStyle,
      insertDemo: false,
    };
  }

  const params = new URLSearchParams(window.location.search);
  const stateParam = params.get('state');
  const previewState = CAPSULE_PREVIEW_STATES.includes(stateParam as CapsuleState)
    ? (stateParam as CapsuleState)
    : 'recording';
  const previewLevel = Number(params.get('level') ?? 0.6);
  const insertDemo = params.get('insertDemo') === '1';
  return {
    state: insertDemo ? ('recording' as CapsuleState) : previewState,
    level: Number.isFinite(previewLevel) ? Math.min(1, Math.max(0, previewLevel)) : 0.6,
    message: params.get('message') ?? undefined,
    translation: params.get('translation') === '1',
    warming: params.get('warming') === '1',
    selectionPolish: params.get('selectionPolish') === '1',
    style: parseCapsuleStyle(params.get('style')) ?? 'classic',
    insertDemo,
  };
}

interface CapsuleProps {
  os?: OS | null;
}

export function Capsule({ os: forcedOs }: CapsuleProps = {}) {
  const { t } = useTranslation();
  const environment = getRuntimeEnvironment();
  const os = forcedOs ?? environment.os;
  const canShowReferences = !environment.isMobile && isDesktopOS(os);
  const isTauri = isNativeDesktopHost();
  const publishNativeInputRegions = isTauri && supportsCapsuleInputRegions(os);
  const [publishInputRegions] = useState(createCapsuleRegionPublisher);
  const [pickerController] = useState(() => new CapsulePickerMenu());
  const preview = useMemo(() => getPreviewCapsulePayload(), []);
  const reducedMotion = useReducedMotion();
  const metrics = getCapsulePillMetrics(os);
  const [state, setState] = useState<CapsuleState>(preview.state);
  const [displayedSession, setDisplayedSession] = useState<string>();
  const [referenceBadge, setReferenceBadge] = useState<ReferenceBadgeState | null>(null);
  const [, setReferenceNoticeExpiry] = useState(0);
  const [level, setLevel] = useState<number>(preview.level);
  const pendingLevelRef = useRef<number>(preview.level);
  const levelRafRef = useRef<number | null>(null);
  const [message, setMessage] = useState<string | undefined>(preview.message);
  const [localAsrText, setLocalAsrText] = useState(() =>
    isTauri ? '' : (new URLSearchParams(window.location.search).get('text') ?? ''),
  );
  const [transcriptEnabled, setTranscriptEnabled] = useState(
    () => isTauri || new URLSearchParams(window.location.search).get('transcript') !== '0',
  );
  const [transcriptFontSize, setTranscriptFontSize] = useState(() =>
    capsuleTranscriptFontSize(
      isTauri
        ? undefined
        : Number(new URLSearchParams(window.location.search).get('fontSize') || 14),
    ),
  );
  const transcriptViewRef = useRef<TranscriptViewState>(createTranscriptViewState());
  const capsuleStateRef = useRef<CapsuleState>(preview.state);
  const [translation, setTranslation] = useState<boolean>(preview.translation);
  const [outputStyle, setOutputStyle] = useState<CapsuleOutputStyle | null>(null);
  const [stylePickerEnabled, setStylePickerEnabled] = useState(false);
  const [selectionPolish, setSelectionPolish] = useState<boolean>(preview.selectionPolish);
  const [capsuleStyle, setCapsuleStyle] = useState<CapsuleStyle>(preview.style);
  const [processingJobs, setProcessingJobs] = useState<
    { sessionId: string; translationActive?: boolean }[]
  >(() =>
    isTauri
      ? []
      : Array.from(
          {
            length: Math.min(
              20,
              Math.max(0, Number(new URLSearchParams(window.location.search).get('jobs')) || 0),
            ),
          },
          (_, index) => ({ sessionId: `preview-${index}` }),
        ),
  );
  const stylePreferenceReadyRef = useRef(false);
  const isClassic = capsuleStyle === 'classic';
  const splitTranscriptRail = isTauri && os === 'win';
  const [warming, setWarming] = useState<boolean>(preview.warming);
  const [warmupMs, setWarmupMs] = useState<number>(() => readWarmupMs());
  const warmStartRef = useRef<number | null>(null);
  const insertedCharsRef = useRef(0);
  const operatingRef = useRef(false);
  // Holds lastVisibleState during the exit animation before unmounting.
  const [leaving, setLeaving] = useState<boolean>(false);
  const [lastVisibleState, setLastVisibleState] = useState<CapsuleState>(preview.state);
  const [lastVisibleSelectionPolish, setLastVisibleSelectionPolish] = useState<boolean>(
    preview.selectionPolish,
  );
  const [lastVisibleMessage, setLastVisibleMessage] = useState<string | undefined>(preview.message);
  const exitMsRef = useRef(capsuleStyle === 'siri' ? EXIT_ANIM_MS_SIRI : EXIT_ANIM_MS_CLASSIC);
  exitMsRef.current = capsuleStyle === 'siri' ? EXIT_ANIM_MS_SIRI : EXIT_ANIM_MS_CLASSIC;
  const exitMs = exitMsRef.current;
  const [suggestions, setSuggestions] = useState<PendingCorrection[]>([]);
  const [insertFallback, setInsertFallback] = useState<InsertFallbackCardPayload | null>(null);
  const hostMetrics = getCapsuleHostMetrics(os, translation, capsuleStyle);
  const badgeBottom = Math.round(metrics.height * 0.73);

  useEffect(() => {
    if (capsuleStyle !== 'siri') return;
    const timer = setTimeout(() => warmUpSiriShaders(), 1200);
    return () => clearTimeout(timer);
  }, [capsuleStyle]);

  useEffect(() => {
    if (!isTauri) return;
    const events = createCapsuleSubscriptions();
    let cancelled = false;
    let stateRevision = 0;
    let suggestionsRevision = 0;
    let fallbackRevision = 0;
    let jobsRevision = 0;
    void (async () => {
      if (
        !(await events.jobs((jobs) => {
          jobsRevision += 1;
          setProcessingJobs(jobs);
        }))
      )
        return;
      const replayActiveSessionTranscript = async (sessionId: string) => {
        const snapshot = await getCapsuleSnapshot().catch((error) => {
          if (!cancelled) console.warn('[capsule] active session snapshot replay failed', error);
          return undefined;
        });
        if (cancelled || !snapshot || snapshot.sessionId !== sessionId) return;
        const current = transcriptViewRef.current;
        if (shouldRetryTranscriptSnapshot(current, snapshot)) return;
        const next = applyTranscriptSnapshot(current, snapshot);
        if (next === current) return;
        transcriptViewRef.current = next;
        setLocalAsrText(next.text);
      };
      const applyPayload = (p: CapsulePayload) => {
        if (!capsuleStateFirstLogged) {
          capsuleStateFirstLogged = true;
          console.info('[capsule] first capsule:state received in webview, state=', p.state);
        }
        setState(p.state);
        setDisplayedSession(p.sessionId ?? undefined);
        if ((p.referenceCount !== undefined || p.referenceNotice !== undefined) && canShowReferences) {
          const now = performance.now();
          setReferenceBadge((current) => updateReferenceBadge(current, p, now));
        }
        const nextLevel = p.level ?? 0;
        if (p.state === 'recording') {
          pendingLevelRef.current = nextLevel;
          if (levelRafRef.current === null) {
            levelRafRef.current = window.requestAnimationFrame(() => {
              levelRafRef.current = null;
              setLevel(pendingLevelRef.current);
            });
          }
        } else {
          if (levelRafRef.current !== null) {
            window.cancelAnimationFrame(levelRafRef.current);
            levelRafRef.current = null;
          }
          pendingLevelRef.current = nextLevel;
          setLevel(nextLevel);
        }
        setMessage(p.message ?? undefined);
        const previous = capsuleStateRef.current;
        capsuleStateRef.current = p.state;
        const previousTranscript = transcriptViewRef.current;
        let nextTranscript = applyTranscriptSessionId(previousTranscript, p.sessionId);
        const sessionChanged = nextTranscript !== previousTranscript;
        const sessionId = p.sessionId;
        const reactivatedSession =
          p.state === 'recording' &&
          previous !== 'recording' &&
          !sessionChanged &&
          !previousTranscript.sessionStartObserved &&
          sessionId != null &&
          nextTranscript.sessionId === sessionId;
        if (reactivatedSession) {
          void replayActiveSessionTranscript(sessionId);
        } else if (p.state === 'recording' && previous !== 'recording' && !sessionChanged) {
          nextTranscript = beginTranscriptGeneration(nextTranscript);
        }
        if (
          p.state === 'idle' ||
          p.state === 'done' ||
          p.state === 'cancelled' ||
          p.state === 'error'
        ) {
          nextTranscript = clearTranscriptText(nextTranscript);
        }
        transcriptViewRef.current = nextTranscript;
        if (nextTranscript !== previousTranscript) setLocalAsrText(nextTranscript.text);
        setTranslation(p.translation === true);
        const nextOutputStyle = projectCapsuleOutputStyle(p);
        setOutputStyle((current) =>
          sameCapsuleOutputStyle(current, nextOutputStyle) ? current : nextOutputStyle,
        );
        setWarming(p.warming === true);
        setSelectionPolish(p.selectionPolish === true);
        const style = parseCapsuleStyle(p.capsuleStyle);
        if (style && !stylePreferenceReadyRef.current) setCapsuleStyle(style);
        if (p.insertedChars != null) insertedCharsRef.current = p.insertedChars;
        operatingRef.current = p.operating === true;
      };
      if (
        !(await events.state((payload) => {
          stateRevision += 1;
          applyPayload(payload);
        }))
      )
        return;
      if (
        !(await events.transcript((payload) => {
          const previous = transcriptViewRef.current;
          const next = applyTranscriptEvent(previous, payload);
          observeCaptionTrace(payload, previous, next);
          transcriptViewRef.current = next;
          setLocalAsrText(next.text);
        }))
      )
        return;
      if (
        !(await events.suggestions((payload) => {
          suggestionsRevision += 1;
          setSuggestions(payload ?? []);
        }))
      )
        return;
      if (
        !(await events.fallback((payload) => {
          fallbackRevision += 1;
          setInsertFallback(payload ?? null);
        }))
      )
        return;

      const suggestionsAtRead = suggestionsRevision;
      const fallbackAtRead = fallbackRevision;
      const jobsAtRead = jobsRevision;
      try {
        const snapshot = await getCapsuleAuxiliarySnapshot();
        if (cancelled) return;
        if (suggestionsRevision === suggestionsAtRead) setSuggestions(snapshot.suggestions);
        if (fallbackRevision === fallbackAtRead) setInsertFallback(snapshot.fallback);
        if (jobsRevision === jobsAtRead) setProcessingJobs(snapshot.processing ?? []);
      } catch {
        // Mobile hosts do not expose desktop card snapshots.
      }

      for (const delayMs of [0, 16, 32, 64, 128, 256]) {
        if (cancelled) return;
        if (delayMs > 0) {
          await new Promise<void>((resolve) => window.setTimeout(resolve, delayMs));
        }
        if (cancelled) return;
        const revisionAtRead = stateRevision;
        const snapshot = await getCapsuleSnapshot().catch((error) => {
          if (!cancelled) console.warn('[capsule] snapshot replay failed', error);
          return undefined;
        });
        if (cancelled || snapshot === undefined) return;
        if (!snapshot || stateRevision !== revisionAtRead) continue;
        const previousTranscript = transcriptViewRef.current;
        if (shouldRetryTranscriptSnapshot(previousTranscript, snapshot)) continue;
        const nextTranscript = applyTranscriptSnapshot(previousTranscript, snapshot);
        if (nextTranscript === previousTranscript) return;
        transcriptViewRef.current = nextTranscript;
        setLocalAsrText(nextTranscript.text);
        applyPayload(snapshot);
        return;
      }
    })().catch((error) => {
      events.dispose();
      if (!cancelled) console.warn('[capsule] subscription failed', error);
    });
    return () => {
      cancelled = true;
      if (levelRafRef.current !== null) {
        window.cancelAnimationFrame(levelRafRef.current);
        levelRafRef.current = null;
      }
      events.dispose();
    };
  }, [canShowReferences]);

  useEffect(() => {
    if (!isTauri) return;
    const events = createCapsuleSubscriptions();
    let cancelled = false;
    let preferenceRevision = 0;
    void (async () => {
      if (
        !(await events.preferences((preferences) => {
          preferenceRevision += 1;
          setStylePickerEnabled(
            preferences.showCapsule && preferences.skipAutoStylePickerEnabled === true,
          );
          setTranscriptEnabled(preferences.capsuleTranscriptEnabled ?? true);
          setTranscriptFontSize(capsuleTranscriptFontSize(preferences.capsuleTranscriptFontSize));
          const next = parseCapsuleStyle(preferences.capsuleStyle);
          if (next) {
            stylePreferenceReadyRef.current = true;
            setCapsuleStyle(next);
          }
        }))
      )
        return;
      const revisionAtRead = preferenceRevision;
      const preferences = await getSettings();
      const next = parseCapsuleStyle(preferences.capsuleStyle);
      if (!cancelled && revisionAtRead === preferenceRevision) {
        setStylePickerEnabled(
          preferences.showCapsule && preferences.skipAutoStylePickerEnabled === true,
        );
        setTranscriptEnabled(preferences.capsuleTranscriptEnabled ?? true);
        setTranscriptFontSize(capsuleTranscriptFontSize(preferences.capsuleTranscriptFontSize));
        if (next) {
          stylePreferenceReadyRef.current = true;
          setCapsuleStyle(next);
        }
      }
    })().catch((error) => console.warn('[capsule] preferences subscription failed', error));
    return () => {
      cancelled = true;
      events.dispose();
    };
  }, []);

  useEffect(() => {
    if (state !== 'idle') {
      if (leaving) setLeaving(false);
      setLastVisibleState(state);
      return undefined;
    }
    if (lastVisibleState === 'idle') return undefined;
    setLeaving(true);
    const timer = setTimeout(() => {
      setLeaving(false);
      setLastVisibleState('idle');
    }, exitMsRef.current);
    return () => clearTimeout(timer);
    // Deliberately depends only on state — lastVisibleState / leaving are internal
    // derived values; adding them to deps would rebuild the timer repeatedly.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [state]);

  useEffect(() => {
    if (state === 'idle') return;
    setLastVisibleSelectionPolish(selectionPolish);
    setLastVisibleMessage(message);
  }, [state, selectionPolish, message]);

  useEffect(() => {
    if (warming) {
      warmStartRef.current = performance.now();
      return;
    }
    if (warmStartRef.current == null) return;
    const loadMs = performance.now() - warmStartRef.current;
    warmStartRef.current = null;
    if (loadMs < 20 || loadMs > 3000) return;
    setWarmupMs((prev) => {
      const next = Math.min(600, Math.max(60, prev * 0.7 + loadMs * 0.3));
      try {
        localStorage.setItem(WARMUP_MS_KEY, String(Math.round(next)));
      } catch {
        /* ignore */
      }
      return next;
    });
  }, [warming]);

  useEffect(() => {
    if (!preview.insertDemo) return undefined;
    let cancelled = false;
    let elapsed = 0;
    const timers: number[] = [];
    INSERT_DEMO_CHUNKS.forEach((chunk, index) => {
      elapsed += INSERT_DEMO_GAPS_MS[index] ?? 480;
      timers.push(
        window.setTimeout(() => {
          if (!cancelled) setLocalAsrText(chunk);
        }, elapsed),
      );
    });
    return () => {
      cancelled = true;
      for (const timer of timers) window.clearTimeout(timer);
    };
  }, [preview.insertDemo]);

  const renderedState: CapsuleState = state === 'idle' ? lastVisibleState : state;
  const renderedSelectionPolish = state === 'idle' ? lastVisibleSelectionPolish : selectionPolish;
  const renderedMessage =
    state === 'idle'
      ? lastVisibleMessage
      : state === 'transcribing' && localAsrText
        ? localAsrText
        : message === 'empty_transcript' ||
            message === '未识别到语音，录音已保留，可在历史中重新转录'
          ? t('capsule.emptyTranscript')
          : message;
  const liveTranscript = visibleCapsuleTranscript(
    localAsrText,
    transcriptEnabled,
    renderedState,
    renderedSelectionPolish,
  );
  const showLiveTranscript = state !== 'idle' && liveTranscript.length > 0;
  const transcriptVisible =
    showLiveTranscript && (state === 'recording' || (!insertFallback && suggestions.length === 0));
  const translating =
    !leaving &&
    translation &&
    (!isClassic || ['recording', 'transcribing', 'polishing'].includes(renderedState));
  const referenceNoticeUntil = referenceBadge?.notice
    ? referenceBadge.noticeSince + REFERENCE_NOTICE_MS
    : undefined;
  useEffect(() => {
    if (referenceNoticeUntil === undefined) return;
    const remaining = referenceNoticeUntil - performance.now();
    const timer = window.setTimeout(
      () => setReferenceNoticeExpiry(referenceNoticeUntil),
      Math.max(0, Math.ceil(remaining)),
    );
    return () => window.clearTimeout(timer);
  }, [referenceNoticeUntil]);
  const referenceView =
    !leaving &&
    (state === 'recording' || state === 'transcribing' || state === 'polishing') &&
    canShowReferences &&
    referenceBadge?.sessionId === displayedSession
      ? referenceBadgeView(referenceBadge, performance.now())
      : null;
  const badgeOffset = isClassic
    ? getClassicCapsuleGeometry(
        os,
        transcriptVisible || (!splitTranscriptRail && showLiveTranscript),
        translating || Boolean(outputStyle) || referenceView !== null,
        !splitTranscriptRail,
      ).badgeBottomOffset
    : badgeBottom;
  const observeCaptionTrace = useMainCaptionTrace(
    transcriptViewRef,
    transcriptVisible && !splitTranscriptRail ? liveTranscript : '',
  );

  useEffect(() => {
    if (!isTauri) return;
    void setCapsuleTranscriptVisible(transcriptVisible).catch((error) =>
      console.warn('[capsule] transcript visibility sync failed', error),
    );
  }, [transcriptVisible]);

  useEffect(() => {
    if (!publishNativeInputRegions) return;
    let stopped = false;
    let frame = 0;
    let last = '';
    const sync = async () => {
      if (stopped) return;
      const interactive =
        !!insertFallback || suggestions.length > 0 || (state !== 'idle' && !leaving);
      const rects = interactive ? collectCapsuleInputRegions(document) : [];
      const serialized = JSON.stringify(rects);
      if (serialized !== last) {
        last = serialized;
        if (!stopped)
          await publishInputRegions(rects).catch((error) => {
            if (!stopped && last === serialized) last = '';
            console.warn('[capsule] input region sync failed', error);
          });
      }
    };
    const schedule = () => {
      if (frame) return;
      frame = requestAnimationFrame(() => {
        frame = 0;
        void sync();
      });
    };
    const observer = new MutationObserver(schedule);
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: [
        'style',
        'class',
        'hidden',
        'disabled',
        'aria-hidden',
        'aria-disabled',
        'aria-expanded',
        'inert',
        'data-state',
        'data-open',
        'data-closed',
        'data-starting-style',
        'data-ending-style',
      ],
    });
    window.addEventListener('resize', schedule);
    const onSatelliteAnimationEnd = (event: AnimationEvent) => {
      if (event.target instanceof Element && event.target.matches('.ol-processing-satellite'))
        schedule();
    };
    document.addEventListener('animationend', onSatelliteAnimationEnd, true);
    schedule();
    return () => {
      stopped = true;
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.removeEventListener('resize', schedule);
      document.removeEventListener('animationend', onSatelliteAnimationEnd, true);
    };
  }, [
    publishNativeInputRegions,
    state,
    leaving,
    insertFallback,
    suggestions.length,
    publishInputRegions,
  ]);

  useEffect(() => {
    if (!publishNativeInputRegions) return;
    return () => {
      void publishInputRegions([]).catch((error) =>
        console.warn('[capsule] input region cleanup failed', error),
      );
    };
  }, [publishNativeInputRegions, publishInputRegions]);

  useEffect(() => {
    if (!isTauri) return;
    return () => {
      void setCapsuleTranscriptVisible(false).catch((error) =>
        console.warn('[capsule] transcript visibility cleanup failed', error),
      );
    };
  }, []);

  const [displayedSatellite, setDisplayedSatellite] = useState<{
    sessionId: string;
    translationActive: boolean;
    count: number;
    leaving: boolean;
  } | null>(null);
  const backgroundJobs = processingJobs.filter((job) => job.sessionId !== displayedSession);
  const showSatellite =
    (renderedState === 'recording' ||
      renderedState === 'transcribing' ||
      renderedState === 'polishing') &&
    backgroundJobs.length > 0;
  const activeSatelliteId = backgroundJobs[0]?.sessionId;
  const activeSatelliteTranslation = Boolean(backgroundJobs[0]?.translationActive);
  const activeSatelliteCount = backgroundJobs.length;
  useEffect(() => {
    if (showSatellite && activeSatelliteId) {
      setDisplayedSatellite({
        sessionId: activeSatelliteId,
        translationActive: activeSatelliteTranslation,
        count: activeSatelliteCount,
        leaving: false,
      });
      return undefined;
    }
    setDisplayedSatellite((prev) => (prev ? { ...prev, leaving: true } : null));
    const timer = window.setTimeout(() => {
      setDisplayedSatellite((prev) => (prev?.leaving ? null : prev));
    }, 220);
    return () => window.clearTimeout(timer);
  }, [showSatellite, activeSatelliteId, activeSatelliteTranslation, activeSatelliteCount]);

  if (insertFallback && state !== 'recording') {
    return <InsertFallbackCard key={insertFallback.presentationId} payload={insertFallback} />;
  }

  if (suggestions.length > 0 && state !== 'recording') {
    return <VocabSuggestionCard suggestions={suggestions} />;
  }

  if (state === 'idle' && lastVisibleState === 'idle' && !leaving) {
    return <div style={{ width: 0, height: 0 }} />;
  }

  return (
    <div
      style={{
        width: '100%',
        height: '100%',
        position: 'relative',
        display: 'flex',
        flexDirection: 'column',
        alignItems: 'center',
        justifyContent: 'flex-end',
        paddingLeft: hostMetrics.horizontalInset,
        paddingRight: hostMetrics.horizontalInset,
        paddingBottom: hostMetrics.bottomInset,
        boxSizing: hostMetrics.boxSizing,
        background: preview.insertDemo
          ? 'radial-gradient(ellipse at 50% 35%, #4d9a4a 0%, #1a4a22 42%, #0e2414 100%)'
          : 'transparent',
        animation: isClassic
            ? 'none'
            : reducedMotion
              ? leaving
                ? 'ol-opacity-out var(--duration-reduced) var(--ease-in) forwards'
                : 'ol-opacity-in var(--duration-reduced) var(--ease-out) both'
            : leaving
              ? `capsule-out var(--ol-m-toolbar-exit, ${exitMs}ms) var(--ease-in) forwards`
              : 'capsule-in var(--ol-m-toolbar-transform, 220ms) var(--ease-spring-soft) both',
        transformOrigin: 'center',
        willChange: isClassic ? 'auto' : 'transform, opacity',
      }}
    >
      {displayedSatellite && (() => {
        const satelliteLabel = displayedSatellite.translationActive
          ? t('capsule.translating')
          : t('capsule.transcribing');
        return (
          <button
            className="ol-processing-satellite"
            style={{ bottom: hostMetrics.bottomInset + 28 }}
            data-session-id={displayedSatellite.sessionId}
            data-translation={displayedSatellite.translationActive}
            data-leaving={displayedSatellite.leaving}
            data-capsule-interactive
            disabled={displayedSatellite.leaving}
            aria-label={`${satelliteLabel} · ${displayedSatellite.count} · ${t('common.cancel')}`}
            onMouseDown={(event) => event.preventDefault()}
            onClick={() => void cancelDictation(displayedSatellite.sessionId)}
          >
            <span className="ol-processing-satellite-label" aria-hidden="true">
              {satelliteLabel}
              {displayedSatellite.count > 1 ? ` · ${displayedSatellite.count}` : ''}
            </span>
          </button>
        );
      })()}
      {!renderedSelectionPolish && (
        <motion.div
          className="ol-capsule-status-lane"
          data-with-style={Boolean(outputStyle)}
          data-with-references={referenceView !== null}
          data-translating={translating}
          initial={false}
          animate={{ bottom: badgeOffset }}
          transition={{ duration: reducedMotion || !isClassic ? 0 : motionDuration.sm / 1000, ease: motionCurve.move }}
        >
          {isClassic ? (
            <CapsuleTranslationBadge
              pickerController={pickerController}
              visible={translating}
              processing={state !== 'recording'}
            />
          ) : (
            <div className="ol-siri-translation-badge" aria-hidden={!translating}>
              <span />
              {t('capsule.translating')}
            </div>
          )}
          <CapsuleStyleBadge
            style={outputStyle}
            pickerController={pickerController}
            pickerEnabled={stylePickerEnabled && !leaving}
            captureSessionId={state === 'recording' ? displayedSession : undefined}
          />
          {canShowReferences && referenceBadge && (
            <CapsuleReferenceBadge view={referenceView} reducedMotion={reducedMotion} />
          )}
        </motion.div>
      )}
      {!renderedSelectionPolish &&
        (isClassic ? (
          <ClassicCapsule
            sessionId={displayedSession}
            os={os}
            state={renderedState}
            level={leaving ? 0 : level}
            insertedChars={insertedCharsRef.current}
            message={renderedState === 'transcribing' ? undefined : renderedMessage}
            transcript={splitTranscriptRail ? '' : liveTranscript}
            transcriptFontSize={transcriptFontSize}
            operating={operatingRef.current}
            translation={translation}
            leaving={leaving}
            warming={warming}
          />
        ) : (
          <div className="ol-siri-capsule-stack">
            {showLiveTranscript && !splitTranscriptRail && (
              <CapsuleTranscriptRail
                text={liveTranscript}
                fontSize={transcriptFontSize}
                tone="frost"
                stageWidth={hostMetrics.width}
                maxWidth={hostMetrics.width - 24}
                height={getCapsuleTranscriptRailHeight('siri')}
              />
            )}
            <div
              style={{
                opacity: 1,
                transition: 'opacity .28s var(--ol-motion-soft)',
              }}
            >
              <VoiceOrbStage
                os={os}
                state={renderedState}
                level={leaving ? 0 : level}
                warming={!leaving && warming}
                warmupMs={warmupMs}
                message={renderedMessage}
              />
            </div>
          </div>
        ))}
      {renderedSelectionPolish && (
        <SelectionPolishNotice state={renderedState} message={renderedMessage} />
      )}
    </div>
  );
}

import {
  Suspense,
  useEffect,
  useLayoutEffect,
  useRef,
  useState,
  type CSSProperties,
  type ReactNode,
  type RefObject,
} from 'react';
import { useReducedMotion } from '../../lib/motion';
import { motionDuration, motionEasing } from '../../lib/motionTiming';
import { getMotionTokens, scaledDuration } from '../../lib/motionTokens';
import { useSmoothWheelScroll } from '../../lib/useSmoothWheelScroll';
import { PageSkeleton } from '../../components/ui/PageSkeleton';
import './viewport.css';

const PAGE_READY_WAIT_MS = 16;
const settled = { opacity: 1, transform: 'none', filter: 'none' };
const hidden = { ...settled, opacity: 0 };

interface Props {
  contentKey: string;
  children: ReactNode;
  header?: ReactNode;
  className?: string;
  style?: CSSProperties;
  scrollRef?: RefObject<HTMLDivElement>;
  page?: string;
  mode?: 'crossfade' | 'page';
  onEntered?: () => void;
}
type Surface = Pick<Props, 'children' | 'header' | 'className' | 'style' | 'page'> & {
  key: string;
};
type Phase = 'settled' | 'retained' | 'waiting' | 'enter' | 'exit' | 'restore';
type Handoff = { requestId: number; stage: 'exit' | 'enter' };

/** Both surfaces share one fixed viewport. A pending destination may show its own
 * loading surface after a brief wait; only the latest request can take over. */
export function TransitionViewport({
  contentKey,
  children,
  header,
  className,
  style,
  scrollRef,
  page,
  mode = 'crossfade',
  onEntered,
}: Props) {
  const reduced = useReducedMotion();
  const request: Surface = { key: contentKey, children, header, className, style, page };
  const [committed, setCommitted] = useState<Surface>(request);
  const retained = useRef(committed);
  // A generation distinguishes A → B → A requests from late callbacks for the first A.
  const [target, setTarget] = useState({ key: contentKey, id: 0 });
  if (target.key !== contentKey) setTarget({ key: contentKey, id: target.id + 1 });
  const latest = useRef({ request, id: target.id });
  const entered = useRef(onEntered);
  entered.current = onEntered;
  const lastRequested = useRef(contentKey);
  const pendingEntry = useRef(false);
  const [handoff, setHandoff] = useState<Handoff | null>(null);
  const switching = committed.key !== contentKey;
  const revealing = switching && handoff?.requestId === target.id;
  const entering = revealing;
  const restoring = handoff !== null && handoff.requestId !== target.id;

  useLayoutEffect(() => {
    latest.current = { request, id: target.id };
    if (!switching) retained.current = request;
  });
  useLayoutEffect(() => {
    if (lastRequested.current !== contentKey) {
      lastRequested.current = contentKey;
      pendingEntry.current = true;
    }
    if (!switching && !restoring && pendingEntry.current) {
      // Child layout effects have cleared inert by the time focus can be restored.
      pendingEntry.current = false;
      entered.current?.();
    }
  }, [contentKey, switching, restoring]);
  // An animation can queue a commit just as navigation returns to the retained page.
  // Only reuse the cached children when their key still belongs to the outgoing state.
  const outgoing = retained.current.key === committed.key ? retained.current : committed;
  const surfaces = switching ? [outgoing, request] : [request];

  return (
    <div
      className="ol-transition-viewport"
      data-ol-transition={mode}
      aria-busy={(switching && !entering) || undefined}
    >
      {surfaces.map((surface) => {
        const incoming = switching && surface.key === contentKey;
        const leaving = revealing && !incoming;
        const phase = incoming
          ? entering
            ? 'enter'
            : 'waiting'
          : leaving
            ? 'exit'
            : restoring
              ? 'restore'
              : switching && mode === 'page'
                ? 'retained'
                : 'settled';
        return (
          <TransitionSurface
            key={surface.key}
            surfaceKey={surface.key}
            phase={phase}
            reduced={reduced}
            mode={mode}
            className={surface.className}
            style={surface.style}
            header={surface.header}
            scrollRef={surface.key === contentKey ? scrollRef : undefined}
            page={surface.page}
            onReady={() => {
              // ReadyFrame checks synchronously in useLayoutEffect before the parent
              // layout effect advances latest.current.id, so <= accepts the current
              // commit while still rejecting any stale callback from an older request.
              if (latest.current.id <= target.id) {
                setHandoff({ requestId: target.id, stage: 'exit' });
              }
            }}
            onEntered={() => {
              if (latest.current.id !== target.id) return;
              if (incoming) {
                setCommitted(latest.current.request);
                setHandoff(null);
              } else {
                // A queued exit can advance the retired request to its enter stage
                // during this restore. Retire the whole request, not one stage object.
                setHandoff((current) =>
                  current && current.requestId < target.id ? null : current,
                );
              }
            }}
            onExited={() => {}}
          >
            {surface.children}
          </TransitionSurface>
        );
      })}
    </div>
  );
}

function TransitionSurface({
  surfaceKey,
  phase,
  reduced,
  mode,
  children,
  header,
  className,
  style,
  scrollRef,
  page,
  onReady,
  onEntered,
  onExited,
}: {
  surfaceKey: string;
  phase: Phase;
  reduced: boolean;
  mode: 'crossfade' | 'page';
  children: ReactNode;
  header?: ReactNode;
  className?: string;
  style?: CSSProperties;
  scrollRef?: RefObject<HTMLDivElement>;
  page?: string;
  onReady: () => void;
  onEntered: () => void;
  onExited: () => void;
}) {
  const ref = useRef<HTMLDivElement>(null);
  const scrollerRef = useRef<HTMLDivElement>(null);
  const completed = useRef(onEntered);
  completed.current = onEntered;
  const exited = useRef(onExited);
  exited.current = onExited;
  const interruptedPose = useRef<{ opacity: string; transform: string; filter: string } | null>(
    null,
  );
  const initialPose = useRef(phase === 'waiting' ? hidden : settled);
  const interactive = phase === 'settled' || phase === 'enter' || phase === 'restore';
  useLayoutEffect(() => {
    const node = ref.current;
    if (!node) return;
    let cancelled = false;
    let settleTimer = 0;
    let animation: Animation | null = null;
    const tokens = getMotionTokens();
    const offset = reduced ? 0 : tokens.page.offset;
    const target = phase === 'exit' || phase === 'waiting' ? hidden : settled;
    const apply = () => {
      node.style.opacity = String(target.opacity);
      node.style.transform = target.transform;
      node.style.filter = target.filter;
      node.style.willChange = '';
    };
    if (
      phase === 'waiting' ||
      phase === 'settled' ||
      phase === 'retained' ||
      typeof node.animate !== 'function'
    ) {
      interruptedPose.current = null;
      apply();
      if (phase === 'waiting' && !reduced) {
        node.style.transform = `translate3d(0, ${offset}px, 0)`;
        node.style.willChange = 'opacity, transform';
      }
      if (phase === 'enter' || phase === 'restore' || phase === 'exit') {
        // The parent records the accepted request in its own layout effect.
        queueMicrotask(() => {
          if (!cancelled) {
            if (phase === 'exit') exited.current();
            else completed.current();
          }
        });
        return () => {
          cancelled = true;
        };
      }
      return;
    }
    const leaving = phase === 'exit';
    // High-frequency navigation:
    // - Outgoing surface blurs out rapidly (~35ms) on an accelerating curve.
    // - Different pages (mode === 'page') snap in sharp (no blur) over ~35ms with subtle Q-spring curve.
    // - Same-page crossfades (mode === 'crossfade') resolve from a light blur into focus (~50ms).
    const crossfadeBlurEnter = !reduced && mode === 'crossfade';
    let from: { opacity: string; transform: string; filter: string };
    const freshEnter = phase === 'enter' && !interruptedPose.current && node.style.opacity === '0';
    if (interruptedPose.current) {
      from = {
        ...interruptedPose.current,
        transform: reduced ? 'none' : interruptedPose.current.transform,
        filter: crossfadeBlurEnter ? interruptedPose.current.filter : 'none',
      };
      interruptedPose.current = null;
    } else if (freshEnter) {
      from = {
        opacity: '0',
        transform: reduced ? 'none' : `translate3d(0, ${offset}px, 0) scale(0.992)`,
        filter: crossfadeBlurEnter ? 'blur(4px)' : 'none',
      };
    } else if (leaving && node.style.opacity === '1') {
      from = { opacity: '1', transform: 'none', filter: 'none' };
    } else {
      const current = getComputedStyle(node);
      from = {
        opacity: current.opacity,
        transform: reduced ? 'none' : current.transform,
        filter: reduced ? 'none' : current.filter === 'none' ? 'none' : current.filter,
      };
    }
    const to = leaving
      ? {
          opacity: '0',
          transform: reduced ? 'none' : `translate3d(0, ${-offset}px, 0) scale(0.992)`,
          filter: reduced ? 'none' : mode === 'page' ? 'blur(6px)' : 'blur(5px)',
        }
      : { opacity: '1', transform: 'none', filter: 'none' };
    node.style.willChange = reduced
      ? 'opacity'
      : leaving || crossfadeBlurEnter
        ? 'opacity, transform, filter'
        : 'opacity, transform';
    let done = false;
    const enterBaseMs = mode === 'crossfade' ? Math.max(tokens.page.durationMs, 50) : tokens.page.durationMs;
    const duration = reduced
      ? motionDuration.reduced
      : leaving
        ? scaledDuration(tokens.page.exitMs, 'page', tokens)
        : scaledDuration(enterBaseMs, 'page', tokens);
    const enterCurve = 'cubic-bezier(0.2, 1.32, 0.36, 1)';
    const exitCurve = 'cubic-bezier(0.32, 0, 0.67, 0)';
    const anim = node.animate(
      reduced
        ? [{ opacity: from.opacity }, { opacity: to.opacity }]
        : [
            { opacity: from.opacity, transform: from.transform, filter: from.filter },
            { opacity: to.opacity, transform: to.transform, filter: to.filter },
          ],
      {
        duration,
        easing: reduced ? motionEasing(leaving ? 'in' : 'out') : leaving ? exitCurve : enterCurve,
        fill: 'both',
      },
    );
    animation = anim;
    anim.id = `ol-page-${phase}`;
    void anim.finished
      .then(() => {
        if (cancelled) return;
        done = true;
        apply();
        anim.cancel();
        if (phase === 'enter' || phase === 'restore') {
          settleTimer = window.setTimeout(() => {
            if (!cancelled) completed.current();
          }, 0);
        }
        if (phase === 'exit') exited.current();
      })
      .catch(() => {});
    return () => {
      cancelled = true;
      if (settleTimer) window.clearTimeout(settleTimer);
      if (done) return;
      const painted = getComputedStyle(node);
      const pose = {
        opacity: painted.opacity,
        transform: painted.transform,
        filter: painted.filter,
      };
      interruptedPose.current = pose;
      Object.assign(node.style, pose);
      animation?.cancel();
      node.style.willChange = '';
    };
  }, [phase, reduced, mode]);
  const contentRef = header ? scrollerRef : ref;
  const readyCallback = useRef(onReady);
  readyCallback.current = onReady;
  useLayoutEffect(() => {
    if (phase !== 'waiting') return;
    const node = contentRef.current;
    if (!node) return;
    const loading =
      mode === 'page'
        ? '.ol-page-skeleton'
        : '[aria-busy="true"], .ol-page-skeleton, .ol-loading-spinner';
    if (node.childElementCount > 0 && !node.querySelector(loading)) {
      readyCallback.current();
      return;
    }
    let frame = 0;
    let finished = false;
    const finish = () => {
      if (finished) return;
      finished = true;
      observer.disconnect();
      cancelAnimationFrame(frame);
      window.clearTimeout(deadline);
      readyCallback.current();
    };
    const check = () => {
      frame = 0;
      if (node.childElementCount > 0 && !node.querySelector(loading)) finish();
    };
    const scheduleCheck = () => {
      if (!frame) frame = requestAnimationFrame(check);
    };
    const observer = new MutationObserver(scheduleCheck);
    observer.observe(node, {
      childList: true,
      subtree: true,
      attributes: true,
      attributeFilter: ['aria-busy', 'class'],
    });
    // A slow module or local request can show its loading state on the new page.
    const deadline = window.setTimeout(finish, PAGE_READY_WAIT_MS);
    return () => {
      finished = true;
      observer.disconnect();
      clearTimeout(deadline);
      cancelAnimationFrame(frame);
    };
  }, [phase, contentRef, mode]);
  useSmoothWheelScroll(contentRef, surfaceKey);
  useEffect(() => {
    const node = contentRef.current;
    if (!node || typeof ResizeObserver === 'undefined') return;
    const observer = new ResizeObserver(() => {
      const active = document.activeElement;
      if (!(active instanceof HTMLElement) || !node.contains(active)) return;
      const viewport = node.getBoundingClientRect();
      const target = active.getBoundingClientRect();
      if (target.top < viewport.top || target.bottom > viewport.bottom) {
        active.scrollIntoView({ block: 'nearest', inline: 'nearest', behavior: 'auto' });
      }
    });
    observer.observe(node);
    return () => observer.disconnect();
  }, [surfaceKey, contentRef]);
  useLayoutEffect(() => {
    const node = ref.current;
    if (node) node.inert = !interactive;
    const scroller = contentRef.current;
    if (scrollRef) (scrollRef as { current: HTMLDivElement | null }).current = scroller;
    return () => {
      if (scrollRef?.current === scroller) {
        (scrollRef as { current: HTMLDivElement | null }).current = null;
      }
    };
  }, [interactive, scrollRef, contentRef]);
  const content = (
    <Suspense fallback={interactive || mode === 'page' ? <PageSkeleton /> : null}>
      {children}
    </Suspense>
  );
  return (
    <div
      ref={ref}
      className={header ? 'ol-transition-page-with-header' : className}
      data-ol-page={page}
      data-transition-phase={phase}
      aria-hidden={!interactive || undefined}
      style={{
        ...(header ? undefined : style),
        ...initialPose.current,
        position: 'absolute',
        // Keep sticky/z-index descendants inside their own retained page even
        // after the incoming opacity animation releases its stacking context.
        isolation: 'isolate',
        inset: 0,
        width: '100%',
        height: '100%',
        boxSizing: 'border-box',
        pointerEvents: !interactive ? 'none' : undefined,
      }}
    >
      {header}
      {header ? (
        <div
          ref={scrollerRef}
          className={className}
          data-transition-phase={phase}
          style={{ ...style, flex: 1, minHeight: 0, boxSizing: 'border-box' }}
        >
          {content}
        </div>
      ) : (
        content
      )}
    </div>
  );
}

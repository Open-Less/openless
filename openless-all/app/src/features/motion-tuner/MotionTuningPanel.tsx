import { useCallback, useEffect, useMemo, useRef, useState } from 'react';
import {
  sampleCubicBezier,
  sampleSpring,
  sampleSpringByDampingRatio,
} from '../../lib/motionSpring';
import {
  DEFAULT_MOTION_TOKENS,
  effectiveSpeed,
  formatMotionTokensForCopy,
  isMotionPresetModified,
  resetMotionPreset,
  scaledDuration,
  setMotionPlaybackRate,
  syncMotionCssVars,
  updateMotionPreset,
  useMotionTokens,
  type MotionPresetKind,
  type MotionTokenConfig,
} from '../../lib/motionTokens';
import { Button } from '../../ui/controls/Button';
import { Segmented, type SegmentedOption } from '../../ui/controls/Segmented';
import { Slider } from '../../ui/controls/Slider';
import { ViewportPortal } from '../../ui/layout/AppViewport';
import './motion-tuner.css';

const TABS: readonly SegmentedOption<MotionPresetKind>[] = [
  { value: 'menu', label: 'Menu' },
  { value: 'submenu', label: 'Submenu' },
  { value: 'panel', label: 'Panel' },
  { value: 'preview', label: 'Preview' },
  { value: 'toolbar', label: 'Toolbar' },
  { value: 'tooltip', label: 'Tooltip' },
  { value: 'accordion', label: 'Accordion' },
  { value: 'list', label: 'List' },
  { value: 'toast', label: 'Toast' },
  { value: 'page', label: 'Page' },
];

const SPEED_OPTIONS: readonly SegmentedOption<'1' | '0.25'>[] = [
  { value: '1', label: '1x' },
  { value: '0.25', label: '0.25x' },
];

interface SliderRowDef {
  key: string;
  label: string;
  value: number;
  defaultValue: number;
  min: number;
  max: number;
  step: number;
  formatValue: (v: number) => string;
  onChange: (v: number) => void;
}

function replayVisibleTarget(kind: MotionPresetKind, tokens: MotionTokenConfig): boolean {
  const selectors: Record<MotionPresetKind, string> = {
    menu: '.ol-select-popup:not([data-side="left"]):not([data-side="right"])',
    submenu: '.ol-select-popup[data-side="left"], .ol-select-popup[data-side="right"]',
    panel: '.ol-dialog-card[data-motion-variant="pop"], .ol-dialog-card[data-motion-variant="card"]',
    preview: '.ol-dialog-card[data-motion-variant="preview"]',
    toolbar: '.ol-capsule-pill, .ol-search-open',
    tooltip: '.ol-tooltip-bubble',
    accordion: '.ol-collapse[data-open="true"]',
    list: '.ol-marketplace-card, [data-ol-style-pack]',
    toast: '.ol-notification-card',
    page: '[data-transition-phase="settled"], [data-transition-phase="enter"]',
  };

  const el = document.querySelector<HTMLElement>(selectors[kind]);
  if (!el || typeof el.animate !== 'function') return false;

  if (kind === 'menu') {
    const dur = scaledDuration(tokens.menu.durationMs, 'menu', tokens);
    el.animate(
      [
        {
          opacity: 0,
          transform: `translate3d(0, ${-tokens.menu.offset}px, 0) scale(${tokens.menu.crossScale}, ${tokens.menu.squash})`,
        },
        { opacity: 1, transform: 'none' },
      ],
      { duration: dur, easing: `cubic-bezier(0.2, ${tokens.menu.bounceY1}, 0.35, 1)` },
    );
    return true;
  }
  if (kind === 'submenu') {
    const dur = scaledDuration(tokens.submenu.durationMs, 'submenu', tokens);
    el.animate(
      [
        {
          opacity: 0,
          transform: `translate3d(${-tokens.submenu.offset}px, 0, 0) scale(${tokens.submenu.squash}, ${tokens.submenu.crossScale})`,
        },
        { opacity: 1, transform: 'none' },
      ],
      { duration: dur, easing: `cubic-bezier(0.2, ${tokens.submenu.bounceY1}, 0.35, 1)` },
    );
    return true;
  }
  if (kind === 'panel') {
    const spring = sampleSpringByDampingRatio(tokens.panel.dampingRatio, tokens.panel.durationMs, 20);
    el.animate(
      [
        { opacity: 0, transform: `translate3d(0, ${tokens.panel.offsetY}px, 0) scale(${tokens.panel.startScale})` },
        { opacity: 1, transform: 'none' },
      ],
      { duration: scaledDuration(spring.durationMs, 'panel', tokens), easing: spring.linear },
    );
    return true;
  }
  if (kind === 'preview') {
    const spring = sampleSpring({ stiffness: tokens.preview.stiffness, damping: tokens.preview.damping, mass: 1 });
    el.animate(
      [
        { opacity: 0, transform: `scale(${tokens.preview.startScale})` },
        { opacity: 1, transform: 'none' },
      ],
      { duration: scaledDuration(spring.durationMs, 'preview', tokens), easing: spring.linear },
    );
    return true;
  }
  if (kind === 'toast') {
    const spring = sampleSpring({ stiffness: tokens.toast.stiffness, damping: tokens.toast.damping, mass: 1 });
    el.animate(
      [
        { opacity: 0, transform: `translate3d(0, ${-tokens.toast.offset}px, 0) scale(${tokens.toast.startScale})` },
        { opacity: 1, transform: 'none' },
      ],
      { duration: scaledDuration(spring.durationMs, 'toast', tokens), easing: spring.linear },
    );
    return true;
  }
  if (kind === 'tooltip') {
    el.animate(
      [
        { opacity: 0, transform: `translate3d(0, ${tokens.tooltip.offset}px, 0) scale(${tokens.tooltip.startScale})` },
        { opacity: 1, transform: 'none' },
      ],
      { duration: scaledDuration(tokens.tooltip.durationMs, 'tooltip', tokens), easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
    );
    return true;
  }
  if (kind === 'list') {
    const nodes = Array.from(document.querySelectorAll<HTMLElement>(selectors.list)).slice(0, 12);
    const dur = scaledDuration(tokens.list.durationMs, 'list', tokens);
    const step = tokens.list.staggerMs / effectiveSpeed('list', tokens);
    nodes.forEach((node, idx) => {
      node.animate(
        [
          { opacity: 0, transform: `translate3d(0, ${tokens.list.offset}px, 0)` },
          { opacity: 1, transform: 'none' },
        ],
        {
          delay: Math.round(Math.min(idx, tokens.list.staggerCap) * step),
          duration: dur,
          easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
          fill: 'backwards',
        },
      );
    });
    return nodes.length > 0;
  }
  const offset = kind === 'accordion' ? tokens.accordion.offset : tokens.page.offset;
  const dur =
    kind === 'accordion'
      ? scaledDuration(tokens.accordion.durationMs, 'accordion', tokens)
      : kind === 'toolbar'
        ? scaledDuration(tokens.toolbar.materialMs, 'toolbar', tokens)
        : scaledDuration(tokens.page.durationMs, 'page', tokens);
  el.animate(
    [
      { opacity: 0, transform: `translate3d(0, ${offset}px, 0)` },
      { opacity: 1, transform: 'none' },
    ],
    { duration: dur, easing: 'cubic-bezier(0.22, 1, 0.36, 1)' },
  );
  return true;
}

function CurveGraph({ kind, tokens }: { kind: MotionPresetKind; tokens: MotionTokenConfig }) {
  const curve = useMemo(() => {
    if (kind === 'menu') {
      const dur = scaledDuration(tokens.menu.durationMs, 'menu', tokens);
      return { ...sampleCubicBezier([0.2, tokens.menu.bounceY1, 0.35, 1], dur), durationMs: dur };
    }
    if (kind === 'submenu') {
      const dur = scaledDuration(tokens.submenu.durationMs, 'submenu', tokens);
      return { ...sampleCubicBezier([0.2, tokens.submenu.bounceY1, 0.35, 1], dur), durationMs: dur };
    }
    if (kind === 'panel') {
      const sampled = sampleSpringByDampingRatio(tokens.panel.dampingRatio, tokens.panel.durationMs, 36);
      const dur = scaledDuration(sampled.durationMs, 'panel', tokens);
      const scale = dur / sampled.durationMs;
      return {
        points: sampled.points.map((p) => ({ tMs: Math.round(p.tMs * scale), value: p.value })),
        overshootPct: sampled.overshootPct,
        peakTimeMs: Math.round(sampled.peakTimeMs * scale),
        durationMs: dur,
      };
    }
    if (kind === 'preview') {
      const sampled = sampleSpring(
        { stiffness: tokens.preview.stiffness, damping: tokens.preview.damping, mass: 1 },
        { samples: 40 },
      );
      const dur = scaledDuration(sampled.durationMs, 'preview', tokens);
      const scale = dur / sampled.durationMs;
      return {
        points: sampled.points.map((p) => ({ tMs: Math.round(p.tMs * scale), value: p.value })),
        overshootPct: sampled.overshootPct * (1 - tokens.preview.startScale),
        peakTimeMs: Math.round(sampled.peakTimeMs * scale),
        durationMs: dur,
      };
    }
    if (kind === 'toast') {
      const sampled = sampleSpring(
        { stiffness: tokens.toast.stiffness, damping: tokens.toast.damping, mass: 1 },
        { samples: 40 },
      );
      const dur = scaledDuration(sampled.durationMs, 'toast', tokens);
      const scale = dur / sampled.durationMs;
      return {
        points: sampled.points.map((p) => ({ tMs: Math.round(p.tMs * scale), value: p.value })),
        overshootPct: sampled.overshootPct,
        peakTimeMs: Math.round(sampled.peakTimeMs * scale),
        durationMs: dur,
      };
    }
    const baseMs =
      kind === 'toolbar'
        ? tokens.toolbar.buttonDurationMs
        : kind === 'tooltip'
          ? tokens.tooltip.durationMs
          : kind === 'accordion'
            ? tokens.accordion.durationMs
            : kind === 'list'
              ? tokens.list.durationMs
              : tokens.page.durationMs;
    const dur = scaledDuration(baseMs, kind, tokens);
    return { ...sampleCubicBezier([0.22, 1, 0.36, 1], dur), durationMs: dur };
  }, [kind, tokens]);

  const width = 272;
  const height = 84;
  const padX = 10;
  const padTop = 18;
  const padBottom = 14;
  const plotW = width - padX * 2;
  const plotH = height - padTop - padBottom;
  const maxVal = Math.max(1.18, ...curve.points.map((p) => p.value));
  const mapX = (tMs: number) => padX + (tMs / Math.max(1, curve.durationMs)) * plotW;
  const mapY = (val: number) => padTop + (1 - val / maxVal) * plotH;
  const restY = mapY(1);
  const path = curve.points
    .map((p, i) => `${i === 0 ? 'M' : 'L'}${mapX(p.tMs).toFixed(1)},${mapY(p.value).toFixed(1)}`)
    .join(' ');
  const peakPoint = curve.points.reduce((best, p) => (p.value > best.value ? p : best), curve.points[0]);
  const hasOvershoot = curve.overshootPct >= 0.2;

  return (
    <div className="ol-motion-curve-box">
      <svg viewBox={`0 0 ${width} ${height}`} className="ol-motion-curve-svg" aria-hidden="true">
        <line x1={padX} y1={restY} x2={width - padX} y2={restY} className="ol-motion-curve-rest" />
        <path d={path} className="ol-motion-curve-path" />
        {hasOvershoot && (
          <circle
            cx={mapX(peakPoint.tMs)}
            cy={mapY(peakPoint.value)}
            r={3.2}
            className="ol-motion-curve-peak"
          />
        )}
      </svg>
      <div className="ol-motion-curve-meta">
        <span>{curve.durationMs}ms</span>
        <span>
          {hasOvershoot
            ? `+${curve.overshootPct.toFixed(1)}% @ ${curve.peakTimeMs}ms`
            : '0% overshoot'}
        </span>
      </div>
    </div>
  );
}

export function DevMotionTuningPanel() {
  const tokens = useMotionTokens();
  const [open, setOpen] = useState(() => {
    if (typeof window === 'undefined') return false;
    return new URLSearchParams(window.location.search).has('motionTuner');
  });
  const [kind, setKind] = useState<MotionPresetKind>('menu');
  const [copied, setCopied] = useState(false);
  const previewCardRef = useRef<HTMLDivElement>(null);

  useEffect(() => {
    syncMotionCssVars(tokens);
  }, [tokens]);

  useEffect(() => {
    const onKeyDown = (event: KeyboardEvent) => {
      if (event.altKey && event.shiftKey && event.code === 'KeyM') {
        event.preventDefault();
        setOpen((prev) => !prev);
      }
    };
    window.addEventListener('keydown', onKeyDown);
    const win = window as Window & { __openlessMotionTuner?: { toggle: () => void; open: () => void; close: () => void } };
    win.__openlessMotionTuner = {
      toggle: () => setOpen((prev) => !prev),
      open: () => setOpen(true),
      close: () => setOpen(false),
    };
    return () => {
      window.removeEventListener('keydown', onKeyDown);
      delete win.__openlessMotionTuner;
    };
  }, []);

  const replay = useCallback(() => {
    const liveReplayed = replayVisibleTarget(kind, tokens);
    const stage = previewCardRef.current;
    if (!stage || typeof stage.animate !== 'function') return;
    if (liveReplayed && stage.dataset.alwaysStage !== 'true') {
      // Still animate the inline preview chip subtly so the user always sees immediate feedback.
    }
    if (kind === 'menu' || kind === 'submenu') {
      const isSub = kind === 'submenu';
      const cfg = isSub ? tokens.submenu : tokens.menu;
      stage.animate(
        [
          {
            opacity: 0,
            transform: isSub
              ? `translate3d(${-cfg.offset}px, 0, 0) scale(${cfg.squash}, ${cfg.crossScale})`
              : `translate3d(0, ${-cfg.offset}px, 0) scale(${cfg.crossScale}, ${cfg.squash})`,
          },
          { opacity: 1, transform: 'none' },
        ],
        {
          duration: scaledDuration(cfg.durationMs, kind, tokens),
          easing: `cubic-bezier(0.2, ${cfg.bounceY1}, 0.35, 1)`,
        },
      );
    } else if (kind === 'panel') {
      const spring = sampleSpringByDampingRatio(tokens.panel.dampingRatio, tokens.panel.durationMs, 20);
      stage.animate(
        [
          { opacity: 0, transform: `translate3d(0, ${tokens.panel.offsetY}px, 0) scale(${tokens.panel.startScale})` },
          { opacity: 1, transform: 'none' },
        ],
        { duration: scaledDuration(spring.durationMs, 'panel', tokens), easing: spring.linear },
      );
    } else if (kind === 'preview') {
      const spring = sampleSpring({ stiffness: tokens.preview.stiffness, damping: tokens.preview.damping, mass: 1 });
      stage.animate(
        [
          { opacity: 0, transform: `scale(${tokens.preview.startScale})` },
          { opacity: 1, transform: 'none' },
        ],
        { duration: scaledDuration(spring.durationMs, 'preview', tokens), easing: spring.linear },
      );
    } else if (kind === 'toast') {
      const spring = sampleSpring({ stiffness: tokens.toast.stiffness, damping: tokens.toast.damping, mass: 1 });
      stage.animate(
        [
          { opacity: 0, transform: `translate3d(0, ${-tokens.toast.offset}px, 0) scale(${tokens.toast.startScale})` },
          { opacity: 1, transform: 'none' },
        ],
        { duration: scaledDuration(spring.durationMs, 'toast', tokens), easing: spring.linear },
      );
    } else if (kind === 'toolbar') {
      stage.animate(
        [
          { opacity: 0.72, transform: `translate3d(${-tokens.toolbar.slidePx}px, -3px, 0) scale(0.96)` },
          { opacity: 1, transform: 'none' },
        ],
        {
          delay: scaledDuration(tokens.toolbar.lagMs, 'toolbar', tokens),
          duration: scaledDuration(tokens.toolbar.buttonDurationMs, 'toolbar', tokens),
          easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
          fill: 'backwards',
        },
      );
    } else {
      const offset =
        kind === 'tooltip'
          ? tokens.tooltip.offset
          : kind === 'accordion'
            ? tokens.accordion.offset
            : kind === 'list'
              ? tokens.list.offset
              : tokens.page.offset;
      const baseMs =
        kind === 'tooltip'
          ? tokens.tooltip.durationMs
          : kind === 'accordion'
            ? tokens.accordion.durationMs
            : kind === 'list'
              ? tokens.list.durationMs
              : tokens.page.durationMs;
      stage.animate(
        [
          { opacity: 0, transform: `translate3d(0, ${offset}px, 0)` },
          { opacity: 1, transform: 'none' },
        ],
        {
          duration: scaledDuration(baseMs, kind, tokens),
          easing: 'cubic-bezier(0.22, 1, 0.36, 1)',
        },
      );
    }
  }, [kind, tokens]);

  const rows: SliderRowDef[] = useMemo(() => {
    const speedRow: SliderRowDef = {
      key: 'speed',
      label: 'Speed',
      value: tokens[kind].speed,
      defaultValue: DEFAULT_MOTION_TOKENS[kind].speed,
      min: 0.5,
      max: 2,
      step: 0.05,
      formatValue: (v) => `${v.toFixed(2)}×`,
      onChange: (v) => updateMotionPreset(kind, { speed: v } as never),
    };

    if (kind === 'menu' || kind === 'submenu') {
      const cfg = tokens[kind];
      const def = DEFAULT_MOTION_TOKENS[kind];
      return [
        {
          key: 'squash',
          label: 'Squash',
          value: cfg.squash,
          defaultValue: def.squash,
          min: 0.5,
          max: 1,
          step: 0.01,
          formatValue: (v) => v.toFixed(2),
          onChange: (v) => updateMotionPreset(kind, { squash: v }),
        },
        {
          key: 'offset',
          label: 'Offset',
          value: cfg.offset,
          defaultValue: def.offset,
          min: 0,
          max: 24,
          step: 1,
          formatValue: (v) => `${Math.round(v)}px`,
          onChange: (v) => updateMotionPreset(kind, { offset: v }),
        },
        {
          key: 'bounceY1',
          label: 'Bounce',
          value: cfg.bounceY1,
          defaultValue: def.bounceY1,
          min: 1,
          max: 2.2,
          step: 0.05,
          formatValue: (v) => `+${sampleCubicBezier([0.2, v, 0.35, 1], cfg.durationMs).overshootPct.toFixed(1)}%`,
          onChange: (v) => updateMotionPreset(kind, { bounceY1: v }),
        },
        speedRow,
      ];
    }

    if (kind === 'panel') {
      return [
        {
          key: 'startScale',
          label: 'Start scale',
          value: tokens.panel.startScale,
          defaultValue: DEFAULT_MOTION_TOKENS.panel.startScale,
          min: 0.6,
          max: 1,
          step: 0.01,
          formatValue: (v) => v.toFixed(2),
          onChange: (v) => updateMotionPreset('panel', { startScale: v }),
        },
        {
          key: 'dampingRatio',
          label: 'Damping ratio',
          value: tokens.panel.dampingRatio,
          defaultValue: DEFAULT_MOTION_TOKENS.panel.dampingRatio,
          min: 0.35,
          max: 1,
          step: 0.01,
          formatValue: (v) => v.toFixed(2),
          onChange: (v) => updateMotionPreset('panel', { dampingRatio: v }),
        },
        speedRow,
      ];
    }

    if (kind === 'preview') {
      return [
        {
          key: 'startScale',
          label: 'Start scale',
          value: tokens.preview.startScale,
          defaultValue: DEFAULT_MOTION_TOKENS.preview.startScale,
          min: 0.5,
          max: 1,
          step: 0.01,
          formatValue: (v) => v.toFixed(2),
          onChange: (v) => updateMotionPreset('preview', { startScale: v }),
        },
        {
          key: 'damping',
          label: 'Damping (k=600)',
          value: tokens.preview.damping,
          defaultValue: DEFAULT_MOTION_TOKENS.preview.damping,
          min: 16,
          max: 50,
          step: 1,
          formatValue: (v) => `${Math.round(v)}`,
          onChange: (v) => updateMotionPreset('preview', { damping: v }),
        },
        speedRow,
      ];
    }

    if (kind === 'toolbar') {
      return [
        {
          key: 'lagMs',
          label: 'Lag',
          value: tokens.toolbar.lagMs,
          defaultValue: DEFAULT_MOTION_TOKENS.toolbar.lagMs,
          min: 0,
          max: 120,
          step: 5,
          formatValue: (v) => `${Math.round(v)}ms`,
          onChange: (v) => updateMotionPreset('toolbar', { lagMs: v }),
        },
        {
          key: 'slidePx',
          label: 'Slide',
          value: tokens.toolbar.slidePx,
          defaultValue: DEFAULT_MOTION_TOKENS.toolbar.slidePx,
          min: 0,
          max: 40,
          step: 1,
          formatValue: (v) => `${Math.round(v)}px`,
          onChange: (v) => updateMotionPreset('toolbar', { slidePx: v }),
        },
        speedRow,
      ];
    }

    const baseRows: SliderRowDef[] = [
      {
        key: 'durationMs',
        label: 'Duration',
        value: tokens[kind].durationMs,
        defaultValue: DEFAULT_MOTION_TOKENS[kind].durationMs,
        min: 80,
        max: 600,
        step: 10,
        formatValue: (v) => `${Math.round(v)}ms`,
        onChange: (v) => updateMotionPreset(kind, { durationMs: v } as never),
      },
      {
        key: 'offset',
        label: 'Offset',
        value: tokens[kind].offset,
        defaultValue: DEFAULT_MOTION_TOKENS[kind].offset,
        min: 0,
        max: 24,
        step: 1,
        formatValue: (v) => `${Math.round(v)}px`,
        onChange: (v) => updateMotionPreset(kind, { offset: v } as never),
      },
    ];

    if (kind === 'list') {
      baseRows.push({
        key: 'staggerMs',
        label: 'Stagger',
        value: tokens.list.staggerMs,
        defaultValue: DEFAULT_MOTION_TOKENS.list.staggerMs,
        min: 0,
        max: 80,
        step: 5,
        formatValue: (v) => `${Math.round(v)}ms`,
        onChange: (v) => updateMotionPreset('list', { staggerMs: v }),
      });
    }

    baseRows.push(speedRow);
    return baseRows;
  }, [kind, tokens]);

  if (!open) return null;

  const modified = isMotionPresetModified(kind, tokens);
  const copyTokens = async () => {
    const text = formatMotionTokensForCopy(tokens);
    try {
      await navigator.clipboard?.writeText(text);
    } catch {
      // Fallback ignored in restricted contexts
    }
    setCopied(true);
    window.setTimeout(() => setCopied(false), 1400);
  };

  return (
    <ViewportPortal>
      <aside className="ol-motion-tuner" aria-label="Motion Tuner">
        <header className="ol-motion-tuner-header">
          <span className="ol-motion-tuner-title">Motion</span>
          <div className="ol-motion-tuner-controls">
            <Segmented
              compact
              label="Playback speed"
              options={SPEED_OPTIONS}
              value={String(tokens.playbackRate) as '1' | '0.25'}
              onChange={(next) => setMotionPlaybackRate(next === '0.25' ? 0.25 : 1)}
            />
            <Button variant="secondary" size="sm" onClick={replay}>
              Replay
            </Button>
            {modified && (
              <Button variant="ghost" size="sm" onClick={() => resetMotionPreset(kind)}>
                Reset
              </Button>
            )}
            <Button variant="ghost" size="sm" onClick={() => void copyTokens()}>
              {copied ? 'Copied' : 'Copy'}
            </Button>
            <Button variant="ghost" size="sm" onClick={() => setOpen(false)} aria-label="Close">
              ×
            </Button>
          </div>
        </header>

        <Segmented
          compact
          scrollable
          label="Motion preset"
          className="ol-motion-tuner-tabs"
          options={TABS}
          value={kind}
          onChange={setKind}
        />

        <div className="ol-motion-tuner-rows">
          {rows.map((row) => (
            <div key={row.key} className="ol-motion-tuner-row">
              <span className="ol-motion-tuner-label">{row.label}</span>
              <Slider
                variant="tiny"
                aria-label={row.label}
                min={row.min}
                max={row.max}
                step={row.step}
                value={row.value}
                ticks
                marks={[{ value: row.defaultValue }]}
                onValueChange={(next) => row.onChange(Number(next))}
                onValueCommitted={replay}
              />
              <span className="ol-motion-tuner-value" data-numeric="">
                {row.formatValue(row.value)}
              </span>
            </div>
          ))}
        </div>

        <div className="ol-motion-tuner-footer">
          <CurveGraph kind={kind} tokens={tokens} />
          <div className="ol-motion-tuner-stage" aria-hidden="true">
            <div ref={previewCardRef} className="ol-motion-tuner-sample" />
          </div>
        </div>
      </aside>
    </ViewportPortal>
  );
}

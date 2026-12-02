import { useSyncExternalStore } from 'react';
import {
  PANEL_DEFAULT_LINEAR,
  sampleSpring,
  sampleSpringByDampingRatio,
  supportsCssLinearEasing,
} from './motionSpring';

export type MotionPresetKind =
  | 'menu'
  | 'submenu'
  | 'panel'
  | 'preview'
  | 'toolbar'
  | 'tooltip'
  | 'accordion'
  | 'list'
  | 'toast'
  | 'page';

export interface MotionTokenConfig {
  menu: {
    squash: number;
    crossScale: number;
    offset: number;
    bounceY1: number;
    durationMs: number;
    opacityMs: number;
    exitMs: number;
    speed: number;
  };
  submenu: {
    squash: number;
    crossScale: number;
    offset: number;
    bounceY1: number;
    durationMs: number;
    opacityMs: number;
    exitMs: number;
    speed: number;
  };
  panel: {
    startScale: number;
    offsetY: number;
    dampingRatio: number;
    durationMs: number;
    opacityMs: number;
    exitMs: number;
    skipAfterMs: number;
    speed: number;
  };
  preview: {
    startScale: number;
    stiffness: number;
    damping: number;
    opacityMs: number;
    buttonDelayMs: number;
    buttonStartScale: number;
    buttonStiffness: number;
    buttonDamping: number;
    exitMs: number;
    speed: number;
  };
  toolbar: {
    surfaceOpacityMs: number;
    surfaceTransformMs: number;
    materialMs: number;
    lagMs: number;
    slidePx: number;
    buttonOpacityFrom: number;
    buttonDurationMs: number;
    exitMs: number;
    speed: number;
  };
  tooltip: {
    durationMs: number;
    opacityMs: number;
    offset: number;
    startScale: number;
    exitMs: number;
    speed: number;
  };
  accordion: {
    durationMs: number;
    collapseMs: number;
    offset: number;
    contentDelayMs: number;
    speed: number;
  };
  list: {
    durationMs: number;
    offset: number;
    staggerMs: number;
    staggerCap: number;
    exitMs: number;
    collapseMs: number;
    speed: number;
  };
  toast: {
    durationMs: number;
    offset: number;
    startScale: number;
    stiffness: number;
    damping: number;
    exitMs: number;
    speed: number;
  };
  page: {
    durationMs: number;
    opacityMs: number;
    exitMs: number;
    offset: number;
    speed: number;
  };
  backdrop: {
    scale: number;
    blurPx: number;
    durationMs: number;
  };
  playbackRate: 1 | 0.25;
}

export const DEFAULT_MOTION_TOKENS: MotionTokenConfig = {
  menu: {
    squash: 0.86,
    crossScale: 0.96,
    offset: 6,
    bounceY1: 1.45,
    durationMs: 360,
    opacityMs: 170,
    exitMs: 150,
    speed: 1,
  },
  submenu: {
    squash: 0.88,
    crossScale: 0.98,
    offset: 8,
    bounceY1: 1.45,
    durationMs: 360,
    opacityMs: 170,
    exitMs: 150,
    speed: 1,
  },
  panel: {
    startScale: 0.94,
    offsetY: 8,
    dampingRatio: 0.68,
    durationMs: 180,
    opacityMs: 80,
    exitMs: 150,
    skipAfterMs: 280,
    speed: 1,
  },
  preview: {
    startScale: 0.78,
    stiffness: 600,
    damping: 26,
    opacityMs: 110,
    buttonDelayMs: 60,
    buttonStartScale: 0.7,
    buttonStiffness: 640,
    buttonDamping: 38,
    exitMs: 150,
    speed: 1,
  },
  toolbar: {
    surfaceOpacityMs: 140,
    surfaceTransformMs: 160,
    materialMs: 240,
    lagMs: 30,
    slidePx: 10,
    buttonOpacityFrom: 0.72,
    buttonDurationMs: 280,
    exitMs: 140,
    speed: 1,
  },
  tooltip: {
    durationMs: 140,
    opacityMs: 100,
    offset: 4,
    startScale: 0.97,
    exitMs: 100,
    speed: 1,
  },
  accordion: {
    durationMs: 280,
    collapseMs: 200,
    offset: 6,
    contentDelayMs: 40,
    speed: 1,
  },
  list: {
    durationMs: 240,
    offset: 8,
    staggerMs: 30,
    staggerCap: 8,
    exitMs: 140,
    collapseMs: 220,
    speed: 1,
  },
  toast: {
    durationMs: 360,
    offset: 12,
    startScale: 0.96,
    stiffness: 600,
    damping: 30,
    exitMs: 150,
    speed: 1,
  },
  page: {
    durationMs: 240,
    opacityMs: 160,
    exitMs: 120,
    offset: 8,
    speed: 1,
  },
  backdrop: {
    scale: 0.95,
    blurPx: 4,
    durationMs: 360,
  },
  playbackRate: 1,
};

function cloneDefaults(): MotionTokenConfig {
  return {
    menu: { ...DEFAULT_MOTION_TOKENS.menu },
    submenu: { ...DEFAULT_MOTION_TOKENS.submenu },
    panel: { ...DEFAULT_MOTION_TOKENS.panel },
    preview: { ...DEFAULT_MOTION_TOKENS.preview },
    toolbar: { ...DEFAULT_MOTION_TOKENS.toolbar },
    tooltip: { ...DEFAULT_MOTION_TOKENS.tooltip },
    accordion: { ...DEFAULT_MOTION_TOKENS.accordion },
    list: { ...DEFAULT_MOTION_TOKENS.list },
    toast: { ...DEFAULT_MOTION_TOKENS.toast },
    page: { ...DEFAULT_MOTION_TOKENS.page },
    backdrop: { ...DEFAULT_MOTION_TOKENS.backdrop },
    playbackRate: DEFAULT_MOTION_TOKENS.playbackRate,
  };
}

let currentTokens: MotionTokenConfig = cloneDefaults();
const listeners = new Set<() => void>();

function notify() {
  syncMotionCssVars(currentTokens);
  for (const listener of listeners) listener();
}

export function getMotionTokens(): MotionTokenConfig {
  return currentTokens;
}

export function subscribeMotionTokens(listener: () => void): () => void {
  listeners.add(listener);
  return () => listeners.delete(listener);
}

export function useMotionTokens(): MotionTokenConfig {
  return useSyncExternalStore(subscribeMotionTokens, getMotionTokens, getMotionTokens);
}

export function updateMotionPreset<K extends MotionPresetKind>(
  kind: K,
  patch: Partial<MotionTokenConfig[K]>,
) {
  currentTokens = {
    ...currentTokens,
    [kind]: { ...currentTokens[kind], ...patch },
  };
  notify();
}

export function setMotionPlaybackRate(rate: 1 | 0.25) {
  if (currentTokens.playbackRate === rate) return;
  currentTokens = { ...currentTokens, playbackRate: rate };
  notify();
}

export function resetMotionPreset(kind: MotionPresetKind) {
  currentTokens = {
    ...currentTokens,
    [kind]: { ...DEFAULT_MOTION_TOKENS[kind] },
  };
  notify();
}

export function resetAllMotionTokens() {
  currentTokens = cloneDefaults();
  notify();
}

export function isMotionPresetModified(kind: MotionPresetKind, tokens = currentTokens): boolean {
  const cur = tokens[kind] as Record<string, number>;
  const def = DEFAULT_MOTION_TOKENS[kind] as Record<string, number>;
  return Object.keys(def).some((key) => Math.abs((cur[key] ?? 0) - def[key]) > 1e-6);
}

/** Combined speed factor for a preset: per-kind speed × global playbackRate (1x or 0.25x). */
export function effectiveSpeed(kind: MotionPresetKind, tokens = currentTokens): number {
  return Math.max(0.05, tokens[kind].speed * tokens.playbackRate);
}

export function scaledDuration(ms: number, kind: MotionPresetKind, tokens = currentTokens): number {
  return Math.max(1, Math.round(ms / effectiveSpeed(kind, tokens)));
}

export function resolvePanelEasing(tokens = currentTokens): {
  easing: string;
  durationMs: number;
} {
  const { dampingRatio, durationMs } = tokens.panel;
  if (supportsCssLinearEasing()) {
    const sampled = sampleSpringByDampingRatio(dampingRatio, durationMs, 20);
    return {
      easing: sampled.linear,
      durationMs: scaledDuration(sampled.durationMs, 'panel', tokens),
    };
  }
  const fallbackMs = Math.round(durationMs * (150 / 180));
  return {
    easing: 'cubic-bezier(0.18, 1.32, 0.32, 1)',
    durationMs: scaledDuration(fallbackMs, 'panel', tokens),
  };
}

export function resolvePreviewEasing(tokens = currentTokens): {
  easing: string;
  durationMs: number;
  buttonEasing: string;
  buttonDurationMs: number;
} {
  const main = sampleSpring({
    stiffness: tokens.preview.stiffness,
    damping: tokens.preview.damping,
    mass: 1,
  });
  const btn = sampleSpring({
    stiffness: tokens.preview.buttonStiffness,
    damping: tokens.preview.buttonDamping,
    mass: 1,
  });
  const useLinear = supportsCssLinearEasing();
  return {
    easing: useLinear ? main.linear : 'cubic-bezier(0.2, 1.18, 0.32, 1)',
    durationMs: scaledDuration(main.durationMs, 'preview', tokens),
    buttonEasing: useLinear ? btn.linear : 'cubic-bezier(0.22, 1, 0.36, 1)',
    buttonDurationMs: scaledDuration(btn.durationMs, 'preview', tokens),
  };
}

/** Write live CSS custom properties so CSS-driven and WAAPI-driven elements read one source. */
export function syncMotionCssVars(tokens = currentTokens) {
  if (typeof document === 'undefined') return;
  const root = document.documentElement.style;
  const s = (ms: number, kind: MotionPresetKind) => `${scaledDuration(ms, kind, tokens)}ms`;
  const panelSpring = sampleSpringByDampingRatio(tokens.panel.dampingRatio, tokens.panel.durationMs, 20);
  const toastSpring = sampleSpring({ stiffness: tokens.toast.stiffness, damping: tokens.toast.damping, mass: 1 });
  const contentLag = Math.round((tokens.toolbar.lagMs * 2) / 3);

  const vars: Record<string, string> = {
    '--ol-m-playback-rate': String(tokens.playbackRate),
    // 2a Menu / dropdown / popover
    '--ol-m-menu-squash': String(tokens.menu.squash),
    '--ol-m-menu-cross': String(tokens.menu.crossScale),
    '--ol-m-menu-offset': `${tokens.menu.offset}px`,
    '--ol-m-menu-duration': s(tokens.menu.durationMs, 'menu'),
    '--ol-m-menu-opacity': s(tokens.menu.opacityMs, 'menu'),
    '--ol-m-menu-exit': s(tokens.menu.exitMs, 'menu'),
    '--ol-m-menu-curve': `cubic-bezier(0.2, ${tokens.menu.bounceY1}, 0.35, 1)`,
    // 2b Submenu
    '--ol-m-submenu-squash': String(tokens.submenu.squash),
    '--ol-m-submenu-cross': String(tokens.submenu.crossScale),
    '--ol-m-submenu-offset': `${tokens.submenu.offset}px`,
    '--ol-m-submenu-duration': s(tokens.submenu.durationMs, 'submenu'),
    '--ol-m-submenu-opacity': s(tokens.submenu.opacityMs, 'submenu'),
    '--ol-m-submenu-exit': s(tokens.submenu.exitMs, 'submenu'),
    '--ol-m-submenu-curve': `cubic-bezier(0.2, ${tokens.submenu.bounceY1}, 0.35, 1)`,
    // 2c Centred panel
    '--ol-m-panel-scale': String(tokens.panel.startScale),
    '--ol-m-panel-offset': `${tokens.panel.offsetY}px`,
    '--ol-m-panel-duration': s(tokens.panel.durationMs, 'panel'),
    '--ol-m-panel-opacity': s(tokens.panel.opacityMs, 'panel'),
    '--ol-m-panel-exit': s(tokens.panel.exitMs, 'panel'),
    '--ol-m-panel-spring': supportsCssLinearEasing()
      ? panelSpring.linear
      : 'cubic-bezier(0.18, 1.32, 0.32, 1)',
    // 2e Toolbar
    '--ol-m-toolbar-opacity': s(tokens.toolbar.surfaceOpacityMs, 'toolbar'),
    '--ol-m-toolbar-transform': s(tokens.toolbar.surfaceTransformMs, 'toolbar'),
    '--ol-m-toolbar-material': s(tokens.toolbar.materialMs, 'toolbar'),
    '--ol-m-toolbar-content-delay': s(contentLag, 'toolbar'),
    '--ol-m-toolbar-content-duration': s(tokens.toolbar.materialMs + contentLag, 'toolbar'),
    '--ol-m-toolbar-button-delay': s(tokens.toolbar.lagMs, 'toolbar'),
    '--ol-m-toolbar-button-duration': s(tokens.toolbar.buttonDurationMs, 'toolbar'),
    '--ol-m-toolbar-slide': `${tokens.toolbar.slidePx}px`,
    '--ol-m-toolbar-exit': s(tokens.toolbar.exitMs, 'toolbar'),
    // 2f Tooltip
    '--ol-m-tooltip-duration': s(tokens.tooltip.durationMs, 'tooltip'),
    '--ol-m-tooltip-opacity': s(tokens.tooltip.opacityMs, 'tooltip'),
    '--ol-m-tooltip-offset': `${tokens.tooltip.offset}px`,
    '--ol-m-tooltip-scale': String(tokens.tooltip.startScale),
    '--ol-m-tooltip-exit': s(tokens.tooltip.exitMs, 'tooltip'),
    // 2g Accordion
    '--ol-m-accordion-duration': s(tokens.accordion.durationMs, 'accordion'),
    '--ol-m-accordion-collapse': s(tokens.accordion.collapseMs, 'accordion'),
    '--ol-m-accordion-offset': `${tokens.accordion.offset}px`,
    '--ol-m-accordion-content-delay': s(tokens.accordion.contentDelayMs, 'accordion'),
    // 2h List / Grid
    '--ol-m-list-duration': s(tokens.list.durationMs, 'list'),
    '--ol-m-list-offset': `${tokens.list.offset}px`,
    '--ol-m-list-stagger': s(tokens.list.staggerMs, 'list'),
    // 2i Toast
    '--ol-m-toast-offset': `${tokens.toast.offset}px`,
    '--ol-m-toast-scale': String(tokens.toast.startScale),
    '--ol-m-toast-duration': s(toastSpring.durationMs, 'toast'),
    '--ol-m-toast-exit': s(tokens.toast.exitMs, 'toast'),
    '--ol-m-toast-spring': supportsCssLinearEasing() ? toastSpring.linear : 'cubic-bezier(0.22, 1, 0.36, 1)',
    // 2j Page / Tab / Sheet / Drawer
    '--ol-m-page-duration': s(tokens.page.durationMs, 'page'),
    '--ol-m-page-opacity': s(tokens.page.opacityMs, 'page'),
    '--ol-m-page-exit': s(tokens.page.exitMs, 'page'),
    '--ol-m-page-offset': `${tokens.page.offset}px`,
    // 1d Backdrop recession
    '--ol-m-backdrop-scale': String(tokens.backdrop.scale),
    '--ol-m-backdrop-blur': `${tokens.backdrop.blurPx}px`,
    '--ol-m-backdrop-duration': `${Math.round(tokens.backdrop.durationMs / tokens.playbackRate)}ms`,
    // 1e Container-first content lag
    '--ol-m-content-lag': `${Math.round(25 / tokens.playbackRate)}ms`,
  };

  for (const [key, value] of Object.entries(vars)) {
    root.setProperty(key, value);
  }
}

/** Format tuned values as ready-to-paste CSS tokens matching `src/styles/motion.css`. */
export function formatMotionTokensForCopy(tokens = currentTokens): string {
  const panelSpring = sampleSpringByDampingRatio(tokens.panel.dampingRatio, tokens.panel.durationMs, 20);
  const previewSpring = sampleSpring({
    stiffness: tokens.preview.stiffness,
    damping: tokens.preview.damping,
    mass: 1,
  });
  const toastSpring = sampleSpring({
    stiffness: tokens.toast.stiffness,
    damping: tokens.toast.damping,
    mass: 1,
  });
  const contentLag = Math.round((tokens.toolbar.lagMs * 2) / 3);
  return [
    '/* OpenLess Motion Tokens (src/styles/motion.css) */',
    ':root {',
    `  --ol-m-menu-squash: ${tokens.menu.squash};`,
    `  --ol-m-menu-cross: ${tokens.menu.crossScale};`,
    `  --ol-m-menu-offset: ${tokens.menu.offset}px;`,
    `  --ol-m-menu-duration: ${Math.round(tokens.menu.durationMs / tokens.menu.speed)}ms;`,
    `  --ol-m-menu-opacity: ${Math.round(tokens.menu.opacityMs / tokens.menu.speed)}ms;`,
    `  --ol-m-menu-curve: cubic-bezier(0.2, ${tokens.menu.bounceY1}, 0.35, 1);`,
    `  --ol-m-submenu-squash: ${tokens.submenu.squash};`,
    `  --ol-m-submenu-offset: ${tokens.submenu.offset}px;`,
    `  --ol-m-submenu-curve: cubic-bezier(0.2, ${tokens.submenu.bounceY1}, 0.35, 1);`,
    `  --ol-m-panel-scale: ${tokens.panel.startScale};`,
    `  --ol-m-panel-duration: ${Math.round(tokens.panel.durationMs / tokens.panel.speed)}ms;`,
    `  --ol-m-panel-opacity: ${Math.round(tokens.panel.opacityMs / tokens.panel.speed)}ms;`,
    `  --ol-m-panel-spring: ${panelSpring.linear || PANEL_DEFAULT_LINEAR};`,
    `  --ol-m-preview-scale: ${tokens.preview.startScale}; /* stiffness ${tokens.preview.stiffness}, damping ${tokens.preview.damping} (${previewSpring.durationMs}ms) */`,
    `  --ol-m-toolbar-button-delay: ${Math.round(tokens.toolbar.lagMs / tokens.toolbar.speed)}ms;`,
    `  --ol-m-toolbar-content-delay: ${Math.round(contentLag / tokens.toolbar.speed)}ms;`,
    `  --ol-m-toolbar-slide: ${tokens.toolbar.slidePx}px;`,
    `  --ol-m-tooltip-duration: ${Math.round(tokens.tooltip.durationMs / tokens.tooltip.speed)}ms;`,
    `  --ol-m-tooltip-offset: ${tokens.tooltip.offset}px;`,
    `  --ol-m-accordion-duration: ${Math.round(tokens.accordion.durationMs / tokens.accordion.speed)}ms;`,
    `  --ol-m-accordion-offset: ${tokens.accordion.offset}px;`,
    `  --ol-m-list-duration: ${Math.round(tokens.list.durationMs / tokens.list.speed)}ms;`,
    `  --ol-m-list-offset: ${tokens.list.offset}px;`,
    `  --ol-m-list-stagger: ${Math.round(tokens.list.staggerMs / tokens.list.speed)}ms;`,
    `  --ol-m-toast-offset: ${tokens.toast.offset}px; /* stiffness ${tokens.toast.stiffness}, damping ${tokens.toast.damping} (${toastSpring.durationMs}ms) */`,
    `  --ol-m-page-duration: ${Math.round(tokens.page.durationMs / tokens.page.speed)}ms;`,
    `  --ol-m-page-offset: ${tokens.page.offset}px;`,
    '}',
  ].join('\n');
}

/** Track last keyboard shortcut timestamp so delayed panels (>280ms) appear immediately without entrance. */
let lastShortcutAt = 0;
export function markShortcutTrigger(now = performance.now()) {
  lastShortcutAt = now;
}

export function shouldSkipDelayedEntrance(now = performance.now(), tokens = currentTokens): boolean {
  if (!lastShortcutAt) return false;
  const elapsed = now - lastShortcutAt;
  // Reset once consumed so unrelated later pointer opens are unaffected.
  lastShortcutAt = 0;
  return elapsed > tokens.panel.skipAfterMs && elapsed < 4000;
}

/** Track last click origin for 2d click-on-content preview dialogs. */
let lastClickOrigin: { x: number; y: number; at: number } | null = null;
export function recordClickOrigin(x: number, y: number, now = performance.now()) {
  lastClickOrigin = { x, y, at: now };
}

export function consumeRecentClickOrigin(
  maxAgeMs = 600,
  now = performance.now(),
): { x: number; y: number } | null {
  if (!lastClickOrigin || now - lastClickOrigin.at > maxAgeMs) return null;
  const point = { x: lastClickOrigin.x, y: lastClickOrigin.y };
  lastClickOrigin = null;
  return point;
}

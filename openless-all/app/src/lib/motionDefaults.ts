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
    dampingRatio: 0.64,
    durationMs: 260,
    opacityMs: 110,
    exitMs: 160,
    skipAfterMs: 280,
    speed: 1,
  },
  preview: {
    startScale: 0.78,
    stiffness: 560,
    damping: 24,
    opacityMs: 120,
    buttonDelayMs: 60,
    buttonStartScale: 0.7,
    buttonStiffness: 620,
    buttonDamping: 32,
    exitMs: 160,
    speed: 1,
  },
  toolbar: {
    surfaceOpacityMs: 150,
    surfaceTransformMs: 220,
    materialMs: 260,
    lagMs: 30,
    slidePx: 10,
    buttonOpacityFrom: 0.72,
    buttonDurationMs: 280,
    exitMs: 150,
    speed: 1,
  },
  tooltip: {
    durationMs: 180,
    opacityMs: 110,
    offset: 4,
    startScale: 0.97,
    exitMs: 110,
    speed: 1,
  },
  accordion: {
    durationMs: 300,
    collapseMs: 210,
    offset: 6,
    contentDelayMs: 40,
    speed: 1,
  },
  list: {
    durationMs: 260,
    offset: 8,
    staggerMs: 28,
    staggerCap: 8,
    exitMs: 150,
    collapseMs: 220,
    speed: 1,
  },
  toast: {
    durationMs: 360,
    offset: 12,
    startScale: 0.96,
    stiffness: 580,
    damping: 26,
    exitMs: 160,
    speed: 1,
  },
  page: {
    durationMs: 35,
    opacityMs: 35,
    exitMs: 35,
    offset: 5,
    speed: 1,
  },
  backdrop: {
    scale: 0.95,
    blurPx: 4,
    durationMs: 360,
  },
  playbackRate: 1,
};

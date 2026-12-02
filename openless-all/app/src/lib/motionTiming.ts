// WAAPI does not resolve CSS variables in easing strings. The CSS timing
// functions below are also accepted by Framer Motion when supplied as tuples.
// Values stay aligned with `src/styles/motion.css` and `src/lib/motionTokens.ts`.
export const motionCurve = {
  out: [0.22, 1, 0.36, 1],
  strong: [0.22, 1, 0.36, 1],
  in: [0.42, 0, 1, 1],
  move: [0.22, 1, 0.36, 1],
  overshoot: [0.2, 1.45, 0.35, 1],
  backdrop: [0.2, 0.9, 0.1, 1],
} satisfies Record<string, [number, number, number, number]>;

export const motionDuration = {
  sm: 180,
  md: 240,
  lg: 360,
  hover: 120,
  exitSm: 140,
  exitMd: 150,
  exitLg: 160,
  pageEnter: 240,
  pageExit: 120,
  settingsEnter: 240,
  settingsExit: 150,
  reduced: 120,
} as const;

export function motionEasing(role: keyof typeof motionCurve) {
  return `cubic-bezier(${motionCurve[role].join(', ')})`;
}

export const reducedSwap = {
  enter: { opacity: 0 },
  center: { opacity: 1, transition: { duration: motionDuration.reduced / 1000, ease: motionCurve.out } },
  exit: { opacity: 0, transition: { duration: motionDuration.reduced / 1000, ease: motionCurve.in } },
};

/** Sample the CSS timing curve for motion that cannot use a DOM animation. */
export function motionProgress(role: keyof typeof motionCurve, progress: number) {
  if (progress <= 0 || progress >= 1) return Math.min(1, Math.max(0, progress));
  const [x1, y1, x2, y2] = motionCurve[role];
  const bezier = (t: number, a: number, b: number) =>
    3 * (1 - t) ** 2 * t * a + 3 * (1 - t) * t ** 2 * b + t ** 3;
  let lo = 0;
  let hi = 1;
  for (let i = 0; i < 12; i++) {
    const mid = (lo + hi) / 2;
    if (bezier(mid, x1, x2) < progress) lo = mid;
    else hi = mid;
  }
  return bezier((lo + hi) / 2, y1, y2);
}

// WAAPI does not resolve CSS variables in easing strings. The CSS timing
// functions below are also accepted by Framer Motion when supplied as tuples.
export const motionCurve = {
  out: [0, 0, 0.58, 1],
  strong: [0.16, 1, 0.3, 1],
  in: [0.42, 0, 1, 1],
  move: [0.42, 0, 0.58, 1],
  overshoot: [0.34, 1.56, 0.64, 1],
} satisfies Record<string, [number, number, number, number]>;

export const motionDuration = {
  sm: 170,
  md: 240,
  lg: 320,
  hover: 120,
  exitSm: 130,
  exitMd: 180,
  exitLg: 240,
  pageEnter: 150,
  pageExit: 100,
  settingsEnter: 190,
  settingsExit: 140,
  reduced: 100,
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

// WAAPI does not resolve CSS variables in easing strings. The CSS timing
// functions below are also accepted by Framer Motion when supplied as tuples.
export const motionCurve = {
  out: [0, 0, 0.58, 1],
  strong: [0.22, 1, 0.36, 1],
  in: [0.42, 0, 1, 1],
  move: [0.42, 0, 0.58, 1],
  overshoot: [0.34, 1.56, 0.64, 1],
} satisfies Record<string, [number, number, number, number]>;

export const motionDuration = {
  sm: 200,
  md: 300,
  lg: 400,
  hover: 125,
  exitSm: 150,
  exitMd: 250,
  exitLg: 350,
  reduced: 150,
} as const;

export function motionEasing(role: keyof typeof motionCurve) {
  return `cubic-bezier(${motionCurve[role].join(', ')})`;
}

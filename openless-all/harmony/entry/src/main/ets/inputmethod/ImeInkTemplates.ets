import type { LivePoint } from '../imeactor/ImeLiveController';

// Built-in template handwriting fallback (HM-Fix-1): when the MindSpore
// graph and the native `ink_candidates` geometry engine both yield
// nothing (model absent, host build without the op, unrecognised ductus),
// match the normalised strokes against a small built-in Han template set
// — the same shapes the Rust GeometryEngine uses — so a drawn character
// always produces a real candidate instead of an empty/space commit.
// Returns [] only for degenerate ink (a tap/dot with no extent), which
// callers treat as "no character drawn" and never write to the editor.
const INK_TEMPLATES: Array<[string, number[][]]> = [
  ['一', [[0.1, 0.5], [0.9, 0.5]]],
  ['丨', [[0.5, 0.1], [0.5, 0.9]]],
  ['人', [[0.55, 0.1], [0.4, 0.6], [0.1, 0.9], [-1], [0.5, 0.4], [0.7, 0.7], [0.9, 0.9]]],
  ['八', [[0.35, 0.2], [0.25, 0.7], [0.1, 0.9], [-1], [0.65, 0.2], [0.75, 0.7], [0.9, 0.9]]],
  ['十', [[0.1, 0.4], [0.9, 0.4], [-1], [0.5, 0.1], [0.5, 0.9]]],
  ['大', [[0.1, 0.35], [0.9, 0.35], [-1], [0.55, 0.1], [0.45, 0.6], [0.1, 0.9], [-1], [0.5, 0.5], [0.7, 0.75], [0.9, 0.9]]],
  ['木', [[0.1, 0.35], [0.9, 0.35], [-1], [0.5, 0.1], [0.5, 0.9], [-1], [0.5, 0.4], [0.1, 0.85], [-1], [0.5, 0.4], [0.9, 0.85]]],
  ['口', [[0.2, 0.2], [0.2, 0.8], [-1], [0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [-1], [0.2, 0.8], [0.8, 0.8]]],
  ['日', [[0.2, 0.1], [0.2, 0.9], [-1], [0.2, 0.1], [0.8, 0.1], [0.8, 0.9], [-1], [0.2, 0.5], [0.8, 0.5], [-1], [0.2, 0.9], [0.8, 0.9]]],
  ['工', [[0.2, 0.1], [0.8, 0.1], [-1], [0.5, 0.1], [0.5, 0.9], [-1], [0.1, 0.9], [0.9, 0.9]]],
  ['土', [[0.2, 0.4], [0.8, 0.4], [-1], [0.5, 0.1], [0.5, 0.8], [-1], [0.1, 0.8], [0.9, 0.8]]],
  ['川', [[0.2, 0.1], [0.2, 0.7], [0.1, 0.9], [-1], [0.5, 0.1], [0.5, 0.85], [-1], [0.8, 0.1], [0.8, 0.9]]],
  ['二', [[0.2, 0.3], [0.8, 0.3], [-1], [0.1, 0.7], [0.9, 0.7]]],
  ['三', [[0.2, 0.2], [0.8, 0.2], [-1], [0.25, 0.5], [0.75, 0.5], [-1], [0.1, 0.8], [0.9, 0.8]]]
];

function resampleStroke(pts: Array<[number, number]>, count: number): Array<[number, number]> {
  if (pts.length === 0) return [];
  if (pts.length === 1) {
    const same: Array<[number, number]> = [];
    for (let i = 0; i < count; i++) same.push([pts[0][0], pts[0][1]]);
    return same;
  }
  const lens: number[] = [0];
  for (let i = 1; i < pts.length; i++) {
    lens.push(lens[i - 1] + Math.hypot(pts[i][0] - pts[i - 1][0], pts[i][1] - pts[i - 1][1]));
  }
  const total = lens[lens.length - 1];
  const out: Array<[number, number]> = [];
  let edge = 1;
  for (let i = 0; i < count; i++) {
    const dist = total * i / (count - 1);
    while (edge < pts.length && lens[edge] < dist) edge++;
    if (total < 1e-6) out.push([pts[0][0], pts[0][1]]);
    else if (edge >= pts.length) out.push([pts[pts.length - 1][0], pts[pts.length - 1][1]]);
    else {
      const span = lens[edge] - lens[edge - 1];
      const t = span < 1e-6 ? 0 : (dist - lens[edge - 1]) / span;
      out.push([pts[edge - 1][0] + (pts[edge][0] - pts[edge - 1][0]) * t,
        pts[edge - 1][1] + (pts[edge][1] - pts[edge - 1][1]) * t]);
    }
  }
  return out;
}

/** Normalise drawn strokes to the unit square (16 samples/stroke, same
 * protocol as the native engine) and score them against INK_TEMPLATES.
 * Stroke count must match; mean point distance < 0.32 accepts. Degenerate
 * ink (no extent) returns [] so callers show nothing instead of a space. */
export function templateInkCandidates(strokes: LivePoint[][]): string[] {
  if (!strokes || strokes.length === 0 || strokes.length > 32) return [];
  let minX = Infinity, minY = Infinity, maxX = -Infinity, maxY = -Infinity;
  let total = 0;
  for (const stroke of strokes) {
    if (!stroke || stroke.length === 0 || stroke.length > 256) return [];
    total += stroke.length;
    for (const p of stroke) {
      if (!isFinite(p.x) || !isFinite(p.y)) return [];
      if (p.x < minX) minX = p.x;
      if (p.y < minY) minY = p.y;
      if (p.x > maxX) maxX = p.x;
      if (p.y > maxY) maxY = p.y;
    }
  }
  if (total === 0 || total > 4096) return [];
  const scale = Math.max(maxX - minX, maxY - minY);
  if (scale < 0.015) return [];
  const norm = (x: number, y: number): [number, number] =>
    [(x - minX) / scale + (1 - (maxX - minX) / scale) / 2, (y - minY) / scale + (1 - (maxY - minY) / scale) / 2];
  const drawn: Array<Array<[number, number]>> = strokes.map((stroke: LivePoint[]): Array<[number, number]> =>
    resampleStroke(stroke.map((p: LivePoint): [number, number] => norm(p.x, p.y)), 16));
  const scored: Array<[string, number]> = [];
  for (const entry of INK_TEMPLATES) {
    const text: string = entry[0];
    const flat: number[][] = entry[1];
    const tpl: Array<Array<[number, number]>> = [];
    let cur: Array<[number, number]> = [];
    for (const cell of flat) {
      if (cell.length === 1) { if (cur.length) tpl.push(cur); cur = []; } // [-1] stroke separator
      else cur.push([cell[0], cell[1]]);
    }
    if (cur.length) tpl.push(cur);
    if (tpl.length !== drawn.length) continue;
    let cost = 0;
    for (let s = 0; s < tpl.length; s++) {
      const rs = resampleStroke(tpl[s], 16);
      for (let i = 0; i < 16; i++) cost += Math.hypot(drawn[s][i][0] - rs[i][0], drawn[s][i][1] - rs[i][1]);
    }
    cost /= tpl.length * 16;
    if (cost < 0.32) scored.push([text, cost]);
  }
  scored.sort((a: [string, number], b: [string, number]): number => a[1] - b[1]);
  return scored.map((row: [string, number]): string => row[0]);
}

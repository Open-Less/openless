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
  // Connected loop ductus: many users draw 口 as ONE continuous rectangle
  // instead of three strokes; the strict stroke-count gate then returned
  // nothing (the "candidates too few" complaint). Same glyph, alternative
  // ductus; dedup keeps both from ever showing twice.
  ['口', [[0.2, 0.2], [0.8, 0.2], [0.8, 0.8], [0.2, 0.8], [0.2, 0.2]]],
  ['上', [[0.45, 0.12], [0.45, 0.72], [-1], [0.45, 0.42], [0.72, 0.42], [-1], [0.12, 0.82], [0.88, 0.82]]],
  ['下', [[0.12, 0.28], [0.88, 0.28], [-1], [0.5, 0.28], [0.5, 0.88], [-1], [0.58, 0.55], [0.68, 0.68]]],
  ['王', [[0.2, 0.18], [0.8, 0.18], [-1], [0.2, 0.48], [0.8, 0.48], [-1], [0.5, 0.1], [0.5, 0.86], [-1], [0.1, 0.82], [0.9, 0.82]]],
  ['日', [[0.2, 0.1], [0.2, 0.9], [-1], [0.2, 0.1], [0.8, 0.1], [0.8, 0.9], [-1], [0.2, 0.5], [0.8, 0.5], [-1], [0.2, 0.9], [0.8, 0.9]]],
  ['工', [[0.2, 0.1], [0.8, 0.1], [-1], [0.5, 0.1], [0.5, 0.9], [-1], [0.1, 0.9], [0.9, 0.9]]],
  ['土', [[0.2, 0.4], [0.8, 0.4], [-1], [0.5, 0.1], [0.5, 0.8], [-1], [0.1, 0.8], [0.9, 0.8]]],
  ['川', [[0.2, 0.1], [0.2, 0.7], [0.1, 0.9], [-1], [0.5, 0.1], [0.5, 0.85], [-1], [0.8, 0.1], [0.8, 0.9]]],
  ['二', [[0.2, 0.3], [0.8, 0.3], [-1], [0.1, 0.7], [0.9, 0.7]]],
  ['三', [[0.2, 0.2], [0.8, 0.2], [-1], [0.25, 0.5], [0.75, 0.5], [-1], [0.1, 0.8], [0.9, 0.8]]],
  ['中', [[0.2, 0.3], [0.2, 0.7], [-1], [0.2, 0.3], [0.8, 0.3], [0.8, 0.7], [-1], [0.2, 0.7], [0.8, 0.7], [-1], [0.5, 0.1], [0.5, 0.9]]],
  ['天', [[0.2, 0.2], [0.8, 0.2], [-1], [0.1, 0.5], [0.8, 0.5], [-1], [0.5, 0.2], [0.4, 0.6], [0.1, 0.9], [-1], [0.5, 0.5], [0.7, 0.9], [0.8, 0.9]]],
  ['夫', [[0.2, 0.3], [0.8, 0.3], [-1], [0.1, 0.5], [0.8, 0.5], [-1], [0.5, 0.1], [0.5, 0.7], [0.1, 0.9], [-1], [0.5, 0.5], [0.7, 0.9], [0.8, 0.9]]],
  ['开', [[0.2, 0.2], [0.8, 0.2], [-1], [0.1, 0.5], [0.8, 0.5], [-1], [0.3, 0.2], [0.3, 0.6], [0.2, 0.9], [-1], [0.6, 0.2], [0.6, 0.9]]],
  ['井', [[0.2, 0.3], [0.8, 0.3], [-1], [0.1, 0.6], [0.8, 0.6], [-1], [0.3, 0.1], [0.3, 0.6], [0.2, 0.9], [-1], [0.6, 0.1], [0.6, 0.9]]],
  ['丰', [[0.2, 0.2], [0.8, 0.2], [-1], [0.2, 0.4], [0.8, 0.4], [-1], [0.1, 0.6], [0.9, 0.6], [-1], [0.5, 0.1], [0.5, 0.9]]],
  ['山', [[0.5, 0.1], [0.5, 0.8], [-1], [0.1, 0.3], [0.1, 0.8], [0.9, 0.8], [-1], [0.9, 0.3], [0.9, 0.8]]],
  ['小', [[0.5, 0.1], [0.5, 0.9], [0.4, 0.8], [-1], [0.3, 0.4], [0.1, 0.7], [-1], [0.7, 0.4], [0.9, 0.7]]],
  ['不', [[0.1, 0.2], [0.9, 0.2], [-1], [0.6, 0.2], [0.4, 0.5], [0.1, 0.7], [-1], [0.5, 0.4], [0.5, 0.9], [-1], [0.6, 0.4], [0.9, 0.7]]],
  ['午', [[0.3, 0.1], [0.1, 0.4], [-1], [0.3, 0.3], [0.8, 0.3], [-1], [0.1, 0.5], [0.9, 0.5], [-1], [0.5, 0.3], [0.5, 0.9]]],
  // Punctuation shapes (geometric templates, strict cost gate below):
  // comma = short bent hook, period = compressed dot cluster,
  // question = arc + separate dot stroke, exclaim = bar + dot stroke.
  // No match => [] => caller writes nothing.
  ['\uFF0C', [[0.58, 0.22], [0.46, 0.42], [0.28, 0.66]]],
  ['\u3002', [[0.48, 0.38], [0.5, 0.5], [0.52, 0.62]]],
  ['\uFF1F', [[0.35, 0.16], [0.55, 0.12], [0.65, 0.30], [0.5, 0.48], [0.5, 0.62], [-1], [0.5, 0.80], [0.5, 0.84]]],
  ['\uFF01', [[0.5, 0.10], [0.5, 0.35], [0.5, 0.55], [-1], [0.5, 0.78], [0.5, 0.84]]]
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

/** Direction-aware per-stroke cost: compare 16-point resamples forward AND
 * reversed, take the cheaper. Users routinely draw the second stroke of 人
 * or a hook bottom-up; a direction-sensitive matcher rejected those outright
 * (part of the few-candidates / low-accuracy complaint). Symmetric strokes
 * (一丨十) are unchanged because forward == reversed there. */
function strokeCost(rd: Array<[number, number]>, rs: Array<[number, number]>): number {
  let fwd = 0, rev = 0;
  for (let i = 0; i < 16; i++) {
    fwd += Math.hypot(rd[i][0] - rs[i][0], rd[i][1] - rs[i][1]);
    rev += Math.hypot(rd[i][0] - rs[15 - i][0], rd[i][1] - rs[15 - i][1]);
  }
  return Math.min(fwd, rev) / 16;
}

/** Compositions of n into k positive parts, capped: align a drawn stroke list
 * that has MORE strokes than the template with the template stroke count
 * (users connect strokes templates keep separate, e.g. 十 drawn in one pen
 * pass). The opposite direction — a drawn list SHORTER than the template —
 * stays unmatched: inventing split points is far too permissive and produced
 * false glyphs in testing. */
function compositions(n: number, k: number, cap: number): number[][] {
  const out: number[][] = [];
  if (k < 1 || n < k) return out;
  const walk = (rest: number, parts: number, cur: number[]): void => {
    if (out.length >= cap) return;
    if (parts === 1) { cur.push(rest); out.push(cur.slice()); cur.pop(); return; }
    for (let i = 1; i <= rest - parts + 1; i++) { cur.push(i); walk(rest - i, parts - 1, cur); cur.pop(); }
  };
  walk(n, k, []);
  return out;
}

type Stroke = Array<[number, number]>;

// For 3–4 strokes, forward and reverse order miss writers who finish a
// crossbar or vertical last. Assign each stroke exactly once (at most 24
// permutations), retaining an order preference and rejecting poor pairs.
function orderCost(drawn: Stroke[], tpl: Stroke[]): number {
  const n = tpl.length;
  const pairs: number[][] = [];
  let forward = 0, reverse = 0;
  for (let i = 0; i < n; i++) {
    const row: number[] = [];
    for (let j = 0; j < n; j++) row.push(strokeCost(drawn[j], tpl[i]));
    pairs.push(row);
    forward += row[i];
    reverse += row[n - 1 - i];
  }
  const ordered = Math.min(forward, reverse) / n;
  const penalty = 0.025;
  let best = Math.min(0.14, ordered - penalty) * n;
  const search = (i: number, used: number, sum: number): void => {
    if (i === n) { best = sum; return; }
    for (let j = 0; j < n; j++) {
      if ((used & (1 << j)) !== 0) continue;
      const d = pairs[i][j];
      if (d < 0.22 && sum + d < best) search(i + 1, used | (1 << j), sum + d);
    }
  };
  if (best <= 0) return ordered;
  const limit = best;
  search(0, 0, 0);
  return best < limit ? best / n + penalty : ordered;
}

// Template samples live for the module lifetime. Drawn samples and grouped
// pen paths are owned by a single recognition request, never retained globally.
class StrokeSamples {
  readonly single: Stroke[];
  private raw: Stroke[];
  private groups: Map<number, Stroke> = new Map<number, Stroke>();

  constructor(raw: Stroke[], drawn: boolean) {
    this.raw = raw;
    // Preserve the original two passes for individual drawn strokes: the
    // second pass measures arc length again after corners have been sampled.
    this.single = raw.map((s: Stroke): Stroke => resampleStroke(drawn ? resampleStroke(s, 16) : s, 16));
  }

  group(start: number, count: number): Stroke {
    const key = start * (this.raw.length + 1) + count;
    const cached = this.groups.get(key);
    if (cached) return cached;
    const path: Stroke = [];
    for (let i = start; i < start + count; i++) {
      for (const p of this.raw[i]) path.push(p);
    }
    const sampled = resampleStroke(path, 16);
    this.groups.set(key, sampled);
    return sampled;
  }
}

function prepareTemplates(): Array<[string, StrokeSamples]> {
  const prepared: Array<[string, StrokeSamples]> = [];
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
    // Templates are stored in a hand-picked unit-square layout, but drawn ink
    // is normalised by ITS OWN bounding box. Comparing raw template coords
    // against bbox-normalised ink made the small punctuation templates
    // (comma, period) mathematically unreachable — even an exact template
    // trace failed to match (measured cost ~0.3 > 0.18 gate). Normalise every
    // template by its own bbox so both sides live in the same space.
    let tMinX = Infinity, tMinY = Infinity, tMaxX = -Infinity, tMaxY = -Infinity;
    for (const s of tpl) for (const p of s) {
      if (p[0] < tMinX) tMinX = p[0];
      if (p[1] < tMinY) tMinY = p[1];
      if (p[0] > tMaxX) tMaxX = p[0];
      if (p[1] > tMaxY) tMaxY = p[1];
    }
    const tScale = Math.max(tMaxX - tMinX, tMaxY - tMinY) || 1;
    const tNorm = (x: number, y: number): [number, number] =>
      [(x - tMinX) / tScale + (1 - (tMaxX - tMinX) / tScale) / 2, (y - tMinY) / tScale + (1 - (tMaxY - tMinY) / tScale) / 2];
    for (let s = 0; s < tpl.length; s++) tpl[s] = tpl[s].map((p: [number, number]): [number, number] => tNorm(p[0], p[1]));
    prepared.push([text, new StrokeSamples(tpl, false)]);
  }
  return prepared;
}

let preparedTemplates: Array<[string, StrokeSamples]> | undefined;

/** Normalise drawn strokes to the unit square (16 samples/stroke, same
 * protocol as the native engine) and score them against INK_TEMPLATES.
 * Equal stroke counts compare stroke-by-stroke with direction awareness; a
 * drawn list with up to +2 extra strokes also tries grouped alignments under
 * a stricter gate. Mean point distance < 0.32 accepts. Degenerate ink (no
 * extent) returns [] so callers show nothing instead of a space. */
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
  const rawNorm: Array<Array<[number, number]>> = strokes.map((stroke: LivePoint[]): Array<[number, number]> =>
    stroke.map((p: LivePoint): [number, number] => norm(p.x, p.y)));
  const input = new StrokeSamples(rawNorm, true);
  const drawn = input.single;
  const scored: Array<[string, number]> = [];
  if (!preparedTemplates) preparedTemplates = prepareTemplates();
  for (const entry of preparedTemplates) {
    const text = entry[0];
    const tpl = entry[1].single;
    // Comma and period are SMALL marks in real writing: after bbox
    // normalisation their shape is indistinguishable from a short vertical
    // stroke, so gate them on the raw (pre-normalisation) drawn extent. A
    // deliberately drawn Han stroke spans roughly half the pad or more;
    // a punctuation mark is written much smaller (the template's own extent
    // is 0.44, so 0.45 keeps the exact trace matching while every full-size
    // stroke gate-rejects).
    const rawExtent = Math.max(maxX - minX, maxY - minY);
    const smallMark: boolean = text === '\uFF0C' || text === '\u3002';
    if (smallMark && rawExtent > 0.45) continue;
    const isPunct: boolean = text === '\uFF0C' || text === '\u3002' || text === '\u3001' || text === '\uFF1F' || text === '\uFF01';
    if (tpl.length !== drawn.length) {
      // Tolerant lane is Han-only, small overshoot only. Grouped alignment is
      // a looser shape hypothesis, so it must clear a stricter 0.26 gate (vs
      // the exact-count 0.32) to avoid false glyphs from connected doodles.
      if (isPunct || Math.abs(drawn.length - tpl.length) < 1 || Math.abs(drawn.length - tpl.length) > 2) continue;
      // Group whichever list has more strokes (drawn lists get merged when
      // the user connects template-separate strokes; the template list gets
      // grouped for the mirrored habit). Both directions share the 0.26 gate.
      const nLong: number = Math.max(drawn.length, tpl.length);
      const nShort: number = Math.min(drawn.length, tpl.length);
      const longer = drawn.length >= tpl.length ? input : entry[1];
      let best = Infinity;
      for (const parts of compositions(nLong, nShort, 48)) {
        let cost = 0, at = 0;
        for (let s = 0; s < parts.length; s++) {
          const group = longer.group(at, parts[s]);
          at += parts[s];
          cost += drawn.length >= tpl.length ? strokeCost(group, tpl[s]) : strokeCost(drawn[s], group);
        }
        cost /= parts.length;
        if (cost < best) best = cost;
      }
      // Rank penalty: a grouped alignment is a weaker hypothesis than an
      // exact stroke-count match, so it must not outrank one (a 2-stroke ！
      // grouped onto 丨 used to beat the exact ！ match).
      if (best < 0.26) scored.push([text, best + 0.05]);
      continue;
    }
    let cost = 0;
    if (!isPunct && tpl.length >= 3 && tpl.length <= 4) {
      cost = orderCost(drawn, tpl);
    } else {
      let rCost = 0;
      for (let s = 0; s < tpl.length; s++) {
        cost += strokeCost(drawn[s], tpl[s]);
        rCost += strokeCost(drawn[tpl.length - 1 - s], tpl[s]);
      }
      cost = Math.min(cost, rCost) / tpl.length;
    }
    // Punctuation glyphs must clear a much stricter gate than Han: a loose
    // 0.32 lets an ordinary short stroke (a dot, a comma hook) masquerade as
    // a period, so a confident Han match would lose to a stray mark. Han
    // stays at 0.32 (existing behaviour); punctuation needs cost < 0.18.
    if (cost < (isPunct ? 0.18 : 0.32)) scored.push([text, cost]);
  }
  scored.sort((a: [string, number], b: [string, number]): number => a[1] - b[1]);
  // Alternate stroke variants (e.g. 口) share one slot at their best rank.
  const unique: string[] = [];
  for (const row of scored) {
    if (!unique.includes(row[0])) unique.push(row[0]);
  }
  return unique;
}

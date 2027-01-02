/**
 * IME side of the local inference hub.
 *
 * The input method extension keeps its own process, so it attaches the same hub singleton to its
 * own sandbox and asks for three things only:
 *
 *   predict()    next-word candidates for the composition context  (falls back to Rime)
 *   rerank()     reorders an existing candidate list by the local LM prior (order only)
 *   handwriting() glyph candidates for the ink canvas              (falls back to native actor)
 *
 * Every method here is fallback-first: an empty array from the hub means "no local model", and the
 * caller keeps its previous path. Nothing in this file may throw into the key/editor path, and no
 * call blocks the editor thread because the hub owns a Worker thread.
 */
import { common } from '@kit.AbilityKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { util } from '@kit.ArkTS';
import { HarmonyNativeInferenceHub, localInferenceHub, StrokePoint } from '../common/NativeLocalInference';
import { InferenceLane } from '../inference/InferenceProtocol';
import { HandwritingAdapter, TextPredictionAdapter } from '../inference/ReferenceAdapters';
import type { LivePoint } from './ImeLiveController';

/**
 * How long the editor waits for a local result before using the existing decoder. The worker keeps
 * running (so the next keystroke hits a warm session), but the IME queue is never parked on it:
 * a first graph build can legitimately take seconds and must not delay typing.
 */
const PATIENCE_MS: number = 1200;

const STROKE_TABLE_RAW: string = 'stroke/han.tsv';

interface InkStrokeGuess {
  primary: string;
  alternatives: string[];
}

/** Resample a finite ink stroke to `segments + 1` arc-length points. */
function resampleInkStroke(stroke: LivePoint[], segments: number): LivePoint[] {
  const points: LivePoint[] = [];
  for (const p of stroke) {
    if (Number.isFinite(p.x) && Number.isFinite(p.y)) points.push(p);
  }
  if (points.length === 0) return [];
  const out: LivePoint[] = [];
  if (points.length === 1) {
    for (let i = 0; i <= segments; i++) out.push({ x: points[0].x, y: points[0].y });
    return out;
  }
  const lengths: number[] = [0];
  for (let i = 1; i < points.length; i++) {
    lengths.push(lengths[i - 1] + Math.hypot(points[i].x - points[i - 1].x, points[i].y - points[i - 1].y));
  }
  const total: number = lengths[lengths.length - 1];
  let edge: number = 1;
  for (let i = 0; i <= segments; i++) {
    if (total < 1e-6) {
      out.push({ x: points[points.length - 1].x, y: points[points.length - 1].y });
      continue;
    }
    const dist: number = total * i / segments;
    while (edge < points.length && lengths[edge] < dist) edge++;
    if (edge >= points.length) {
      out.push({ x: points[points.length - 1].x, y: points[points.length - 1].y });
      continue;
    }
    const a: LivePoint = points[edge - 1];
    const b: LivePoint = points[edge];
    const span: number = lengths[edge] - lengths[edge - 1];
    const t: number = span < 1e-6 ? 0 : (dist - lengths[edge - 1]) / span;
    out.push({ x: a.x + (b.x - a.x) * t, y: a.y + (b.y - a.y) * t });
  }
  return out;
}

/** Classify one drawn stroke into the five basic stroke codes used by `stroke/han.tsv`.
 * Codes: h 横, s 竖, p 撇, n 捺/点, z 折 (turn or hook). */
function classifyInkStroke(stroke: LivePoint[]): InkStrokeGuess {
  const samples: LivePoint[] = resampleInkStroke(stroke, 8);
  if (samples.length === 0) return { primary: 'z', alternatives: [] };
  let minX: number = Infinity;
  let minY: number = Infinity;
  let maxX: number = -Infinity;
  let maxY: number = -Infinity;
  let length: number = 0;
  for (let i = 0; i < samples.length; i++) {
    const p: LivePoint = samples[i];
    if (p.x < minX) minX = p.x;
    if (p.y < minY) minY = p.y;
    if (p.x > maxX) maxX = p.x;
    if (p.y > maxY) maxY = p.y;
    if (i > 0) length += Math.hypot(p.x - samples[i - 1].x, p.y - samples[i - 1].y);
  }
  const first: LivePoint = samples[0];
  const last: LivePoint = samples[8];
  const dx: number = last.x - first.x;
  const dy: number = last.y - first.y;
  const adx: number = Math.abs(dx);
  const ady: number = Math.abs(dy);
  const span: number = Math.max(maxX - minX, maxY - minY);
  if (span < 0.025 || length < 0.03) return { primary: 'n', alternatives: ['p', 'z'] };
  if (span < 0.12) return { primary: 'n', alternatives: ['p', 'z', 'h'] };
  let turn: boolean = false;
  for (let k = 2; k <= 6; k++) {
    const ax: number = samples[k].x - samples[0].x;
    const ay: number = samples[k].y - samples[0].y;
    const bx: number = samples[8].x - samples[k].x;
    const by: number = samples[8].y - samples[k].y;
    const la: number = Math.hypot(ax, ay);
    const lb: number = Math.hypot(bx, by);
    if (la < length * 0.12 || lb < length * 0.12) continue;
    if ((ax * bx + ay * by) / (la * lb) < 0.35) { turn = true; break; }
  }
  if (turn) {
    // A turn whose net displacement runs diagonally down-left is a pie stroke
    // in most ductus tables: the 7-stroke probe stroke0 lands dx<0, dy>0 and
    // bones classified it z. Prefer p for it; keep z/h/s as alternatives so
    // beam search can still recover the bent/vertical readings.
    if (dx < 0 && dy > 0) return { primary: 'p', alternatives: ['z', 'h', 's'] };
    if (adx > ady * 1.4) return { primary: 'z', alternatives: ['h', 'p'] };
    if (ady > adx * 1.4) return { primary: 'z', alternatives: ['s', 'p'] };
    return { primary: 'z', alternatives: ['h', 's', 'p'] };
  }
  // A bent stroke whose sampled middle never turns enough to trip `turn`
  // (a straight skeletonisation of it is the common case for an endpoints-
  // only probe) still nets a diagonal displacement. A diagonal spanning
  // both axes like a pie is classed p before the h/z fall-through so the
  // 7-stroke table row for \u4f60 (pspzspn) stays reachable by beam.
  if (dx < 0 && dy > 0 && ady >= adx * 0.55 && adx >= 0.06) {
    return { primary: 'p', alternatives: ['z', 'h', 's'] };
  }
  if (adx >= ady * 1.25) {
    if (dx >= 0) return { primary: 'h', alternatives: ['z'] };
    return { primary: 'z', alternatives: ['h'] };
  }
  if (ady >= adx * 3.0) {
    if (dy >= 0) return { primary: 's', alternatives: adx > ady * 0.22 ? [dx < 0 ? 'p' : 'n', 'z'] : ['z'] };
    return { primary: 'z', alternatives: ['s'] };
  }
  if (dy >= 0) return { primary: dx <= 0 ? 'p' : 'n', alternatives: ['s', 'z'] };
  return { primary: dx > 0 ? 'h' : 'z', alternatives: dx > 0 ? ['s'] : ['h'] };
}

/** Resolves with `fallback` when `work` is slower than `ms` or rejects; never throws. */
async function patient<T>(work: Promise<T>, fallback: T, ms: number): Promise<T> {
  let timer: number = 0;
  const deadline: Promise<T> = new Promise<T>((resolve: (value: T) => void) => {
    timer = setTimeout(() => {
      resolve(fallback);
    }, ms);
  });
  try {
    return await Promise.race<T>([work, deadline]);
  } catch (_) {
    return fallback;
  } finally {
    clearTimeout(timer);
  }
}

export class HarmonyImeLocalInference {
  private context: common.Context;
  private hub: HarmonyNativeInferenceHub | undefined = undefined;
  private attached: boolean = false;
  private inkTable: Map<string, string[]> | undefined = undefined;
  private inkTableLoading: Promise<void> | undefined = undefined;

  constructor(context: common.Context) {
    this.context = context;
  }

  /** Lazily attaches so an IME with no `.ms` payload never starts a worker thread. */
  private lane(): HarmonyNativeInferenceHub | undefined {
    if (!this.attached) {
      this.attached = true;
      try {
        this.hub = localInferenceHub(this.context);
      } catch (_) {
        this.hub = undefined;
      }
    }
    return this.hub;
  }

  /** Cheap filesystem pre-flight: model plus its sidecar must exist before we spin up a graph. */
  private usable(lane: InferenceLane): boolean {
    const hub = this.hub;
    if (hub === undefined) return false;
    const dir: string = hub.directory();
    if (dir.length === 0) return false;
    try {
      if (!fs.accessSync(dir + '/' + lane + '.ms')) return false;
      if (lane === 'text' && !fs.accessSync(dir + '/' + TextPredictionAdapter.VOCAB_FILE)) return false;
      if (lane === 'handwriting' &&
        !fs.accessSync(dir + '/' + HandwritingAdapter.LABEL_FILE)) return false;
      return true;
    } catch (_) {
      return false;
    }
  }

  /**
   * Next-word suggestions. Returns the fallback result (usually Rime's `predict`) whenever the
   * local lane is absent, empty or slower than the caller's patience.
   */
  async predict(before: string, fallback: (prefix: string) => Promise<string[]>): Promise<string[]> {
    if (before.length === 0) return [];
    this.lane();
    if (this.usable('text')) {
      const hub = this.hub;
      if (hub !== undefined) {
        const rows: string[] = await patient<string[]>(hub.predictNext(before, 8), [], PATIENCE_MS);
        if (rows.length > 0) return rows;
      }
    }
    return fallback(before);
  }

  /** Order-only rerank; identical input is returned when no local model is available. */
  async rerank(before: string, candidates: string[]): Promise<string[]> {
    if (candidates.length < 2) return candidates;
    this.lane();
    if (!this.usable('text')) return candidates;
    const hub = this.hub;
    if (hub === undefined) return candidates;
    const ordered: string[] = await patient<string[]>(hub.rerank(before, candidates), candidates,
      PATIENCE_MS);
    return ordered.length === candidates.length ? ordered : candidates;
  }

  /** Load the bundled five-stroke dictionary once for the geometry fallback. */
  private async loadInkTable(): Promise<Map<string, string[]> | undefined> {
    if (this.inkTable) return this.inkTable;
    const pending: Promise<void> | undefined = this.inkTableLoading;
    if (pending) { await pending; return this.inkTable; }
    let done: () => void = (): void => {};
    const gate: Promise<void> = new Promise<void>((resolve) => { done = (): void => { resolve(); }; });
    this.inkTableLoading = gate;
    try {
      const bytes: Uint8Array = await this.context.resourceManager.getRawFileContent(STROKE_TABLE_RAW);
      const text: string = util.TextDecoder.create('utf-8').decodeToString(bytes);
      const table: Map<string, string[]> = new Map<string, string[]>();
      for (const row of text.split('\n')) {
        const tab: number = row.indexOf('\t');
        if (tab <= 0) continue;
        const code: string = row.slice(0, tab).trim();
        const word: string = row.slice(tab + 1).trim();
        if (code.length === 0 || word.length === 0 || !/^[hspnz]+$/.test(code)) continue;
        const rows: string[] | undefined = table.get(code);
        if (rows === undefined) table.set(code, [word]);
        else if (!rows.includes(word)) rows.push(word);
      }
      if (table.size > 0) this.inkTable = table;
    } catch (_) {
      this.inkTable = undefined;
    } finally {
      this.inkTableLoading = undefined;
      done();
    }
    return this.inkTable;
  }

  /** Five-stroke dictionary fallback for handwriting when no `.ms` weights are installed. */
  private async strokeCodeHandwriting(strokes: LivePoint[][], limit: number = 8): Promise<string[]> {
    try {
      const table: Map<string, string[]> | undefined = await this.loadInkTable();
      if (!table || strokes.length === 0 || strokes.length > 32) return [];
      const guesses: InkStrokeGuess[] = [];
      for (const stroke of strokes) {
        if (!stroke || stroke.length === 0 || stroke.length > 256) return [];
        guesses.push(classifyInkStroke(stroke));
      }
      let exact: string = '';
      for (const guess of guesses) exact += guess.primary;
      // Beam over alternatives: single-position substitution (the old search)
      // misses 7-stroke characters whose classifier puts 2+ strokes on the
      // wrong primary (probe measured Hamming 4), so the exact dictionary row
      // was unreachable and only a rarer look-alike survived. Enumerate the
      // small alternative product, rank by substitution distance from the
      // exact guess, then by dictionary frequency order (first occurrence in
      // the bundled table), and de-duplicate. Bounded: at most 5 options per
      // stroke and 32 strokes worst-case is throttled by the combination cap.
      const options: string[][] = [];
      for (const guess of guesses) {
        const opts: string[] = [guess.primary];
        for (const alt of guess.alternatives) { if (!opts.includes(alt)) opts.push(alt); }
        options.push(opts.slice(0, 5));
      }
      const combos: Array<Array<string>> = [];
      const walk = (pos: number, cur: string[]): void => {
        if (combos.length >= 4096) return;
        if (pos === options.length) { combos.push(cur.slice()); return; }
        for (const code of options[pos]) { cur.push(code); walk(pos + 1, cur); cur.pop(); }
      };
      walk(0, []);
      const hits: Array<Array<string>> = [];
      const dists: number[] = [];
      for (const combo of combos) {
        const code: string = combo.join('');
        if (code.length !== guesses.length) continue;
        const rows: string[] | undefined = table.get(code);
        if (!rows || rows.length === 0) continue;
        let d: number = 0;
        for (let k = 0; k < code.length; k++) { if (code[k] !== exact[k]) d++; }
        hits.push(rows);
        dists.push(d);
      }
      const order: number[] = [];
      for (let k = 0; k < hits.length; k++) order.push(k);
      order.sort((a: number, b: number): number => dists[a] - dists[b]);
      const out: string[] = [];
      const seen: Set<string> = new Set<string>();
      for (const hitIdx of order) {
        for (const word of hits[hitIdx]) {
          if (out.length >= limit) return out;
          if (word.length === 0 || word.length > 8 || seen.has(word) || !/^[\u3400-\u9fff]+$/.test(word)) continue;
          seen.add(word);
          out.push(word);
        }
        if (out.length >= limit) break;
      }
      return out;
    } catch (_) {
      return [];
    }
  }

  /** Ink candidates; empty array means the native actor keeps ownership of the commit. */
  async handwriting(strokes: LivePoint[][], limit: number = 8): Promise<string[]> {
    if (strokes.length === 0) return [];
    this.lane();
    if (this.usable('handwriting')) {
      const hub = this.hub;
      if (hub !== undefined) {
        const points: StrokePoint[][] = [];
        for (let s = 0; s < strokes.length; s++) {
          const stroke: StrokePoint[] = [];
          for (let p = 0; p < strokes[s].length; p++) stroke.push({ x: strokes[s][p].x, y: strokes[s][p].y });
          points.push(stroke);
        }
        const modelRows: string[] = await patient<string[]>(hub.handwriting(points, limit), [], PATIENCE_MS);
        if (modelRows.length > 0) return modelRows;
      }
    }
    // No neural weights (or the model produced nothing): map the drawn strokes onto the
    // bundled five-stroke dictionary so ordinary handwriting still yields Han candidates.
    return this.strokeCodeHandwriting(strokes, limit);
  }

  /** Readiness line for the IME settings surface; filesystem only, never builds a graph. */
  status(): string {
    const hub = this.lane();
    if (hub === undefined) return '本地推理不可用';
    const caps = hub.capabilities();
    return (caps.mindSpore ? 'MindSpore Lite 可用' : 'MindSpore Lite 不可用') +
      '（' + (hub.offThread() ? 'Worker' : '主线程回退') + '）' +
      '\nNNRt：' + (caps.nnrtDevices.join('、') || '未检测到设备') +
      '\n手写：' + (this.usable('handwriting') ? 'handwriting.ms/.labels 已就位' : '缺少 handwriting.ms/.labels') +
      '\n预测：' + (this.usable('text') ? 'text.ms/.vocab 已就位' : '缺少 text.ms/.vocab');
  }
}

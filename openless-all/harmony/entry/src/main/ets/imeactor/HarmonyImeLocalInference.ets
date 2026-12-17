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

  /** Ink candidates; empty array means the native actor keeps ownership of the commit. */
  async handwriting(strokes: LivePoint[][]): Promise<string[]> {
    if (strokes.length === 0) return [];
    this.lane();
    if (!this.usable('handwriting')) return [];
    const hub = this.hub;
    if (hub === undefined) return [];
    const points: StrokePoint[][] = [];
    for (let s = 0; s < strokes.length; s++) {
      const stroke: StrokePoint[] = [];
      for (let p = 0; p < strokes[s].length; p++) stroke.push({ x: strokes[s][p].x, y: strokes[s][p].y });
      points.push(stroke);
    }
    return patient<string[]>(hub.handwriting(points, 8), [], PATIENCE_MS);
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

/**
 * Reference lane adapters.
 *
 * The adapter is the only model-specific part of the hub: it turns a caller payload into input
 * tensor bytes and turns output tensors back into text. Everything else (Context, NNRt probing,
 * session cache, threading) is model agnostic and lives in the hub / worker.
 *
 * The two adapters below are *reference contracts*. They are small, documented and sidecar driven
 * so that shipping real weights becomes a data change rather than a code change:
 *
 *   text.ms        input  : float32 [1, L] or int32 [1, L] token ids, right padded with 0
 *                  output : float32 [...]  next-token logits over the same vocabulary
 *                  sidecar: text.vocab         one token per line, index = vocab id
 *
 *   handwriting.ms input  : float32 [1, N, 3]  normalised stroke points (x, y, pen-down)
 *                  output : float32 [1, C]     per-glyph class scores
 *                  sidecar: handwriting.labels one candidate glyph/word per line, index = class
 *
 * If a sidecar or a compatible tensor shape is missing the adapter throws and the hub reports a
 * normal failure state, so callers keep their existing fallback (Rime / native actor / system ASR).
 */
import { fileIo as fs } from '@kit.CoreFileKit';
import { LaneAdapter, TensorSpec, TensorPayload, DTYPE_INT8, DTYPE_INT32, DTYPE_FLOAT32,
  elementCount } from './InferenceProtocol';

interface Stroke { x: number; y: number; }

export interface StrokePayload { strokes: Stroke[][]; }
export interface TextPayload { text: string; }

/** Longest context the text lane will tokenise, clamped again by the graph input length. */
const MAX_CONTEXT: number = 64;

/** Splits a sidecar file into rows, dropping \r and keeping the line index stable. */
function readLines(path: string): string[] {
  const out: string[] = [];
  try {
    if (!fs.accessSync(path)) return out;
    const text: string = fs.readTextSync(path);
    const rows: string[] = text.split('\n');
    for (let i = 0; i < rows.length; i++) out.push(rows[i].replace('\r', ''));
  } catch (_) {
    // Unreadable sidecar degrades to "no vocabulary", which the hub reports as unavailable.
    return [];
  }
  return out;
}

/** Reads one output tensor as numbers, following its declared dtype (never guesses). */
function readNumbers(payload: TensorPayload): number[] {
  const out: number[] = [];
  if (payload.spec.dtype === DTYPE_INT32) {
    const view = new Int32Array(payload.buffer);
    for (let i = 0; i < view.length; i++) out.push(view[i]);
    return out;
  }
  if (payload.spec.dtype === DTYPE_INT8) {
    const view = new Int8Array(payload.buffer);
    for (let i = 0; i < view.length; i++) out.push(view[i]);
    return out;
  }
  const view = new Float32Array(payload.buffer);
  for (let i = 0; i < view.length; i++) out.push(view[i]);
  return out;
}

/** Fills a float32 input tensor from a feature vector, zero padding the tail. */
function fillFloat32(values: number[], spec: TensorSpec): ArrayBuffer {
  if (spec.dtype !== DTYPE_FLOAT32) throw new Error('unsupported_input_dtype');
  const total: number = elementCount(spec.shape);
  if (total < values.length) throw new Error('input_capacity_exceeded');
  const buffer: ArrayBuffer = new ArrayBuffer(spec.dataSize);
  const view = new Float32Array(buffer);
  for (let i = 0; i < view.length; i++) view[i] = i < values.length ? values[i] : 0;
  return buffer;
}

/** Index order by descending score; ties keep vocabulary order so results are stable. */
function topIndices(scores: number[], limit: number): number[] {
  const order: number[] = [];
  for (let i = 0; i < scores.length; i++) order.push(i);
  order.sort((a: number, b: number): number => {
    const delta: number = scores[b] - scores[a];
    return delta !== 0 ? delta : a - b;
  });
  return order.slice(0, Math.max(1, Math.min(limit, order.length)));
}

function collectTail(tokens: string[], ids: number[], limit: number): string[] {
  const results: string[] = [];
  for (let i = 0; i < ids.length && results.length < limit; i++) {
    const token: string = tokens[ids[i]];
    if (token !== undefined && token.length > 0 && !results.includes(token)) results.push(token);
  }
  return results;
}

/**
 * Char/word level next-token lane. One forward pass per query and no sampling loop: the IME only
 * needs a ranked list, so the softmax head is consumed as a probability table.
 */
export class TextPredictionAdapter implements LaneAdapter {
  static readonly VOCAB_FILE: string = 'text.vocab';
  private vocabPath: string;
  private vocab: Map<string, number> = new Map<string, number>();
  private tokens: string[] = [];
  private loaded: boolean = false;
  private failure: string = '';

  constructor(vocabPath: string) {
    this.vocabPath = vocabPath;
  }

  private load(): void {
    if (this.loaded) return;
    this.loaded = true;
    this.tokens = readLines(this.vocabPath);
    for (let i = 0; i < this.tokens.length; i++) {
      const token: string = this.tokens[i];
      if (token.length > 0 && !this.vocab.has(token)) this.vocab.set(token, i);
    }
    if (this.tokens.length === 0) this.failure = 'text_vocab_missing';
  }

  /** Cheap pre-flight so callers can skip the worker round trip when no sidecar exists. */
  available(): boolean {
    this.load();
    return this.tokens.length > 0;
  }

  /** Vocab ids for the trailing context; unknown characters map to id 0 (pad/unk). */
  tokenise(text: string): number[] {
    this.load();
    const chars: string[] = Array.from(text);
    const ids: number[] = [];
    const start: number = Math.max(0, chars.length - MAX_CONTEXT);
    for (let i = start; i < chars.length; i++) {
      const id = this.vocab.get(chars[i]);
      ids.push(id === undefined ? 0 : id);
    }
    return ids;
  }

  encode(input: Object, specs: TensorSpec[]): ArrayBuffer[] {
    if (this.failure.length > 0) throw new Error(this.failure);
    const payload = input as TextPayload;
    const spec: TensorSpec = specs[0];
    if (spec === undefined) throw new Error('text_input_missing');
    const ids: number[] = this.tokenise(payload.text);
    if (spec.dtype === DTYPE_FLOAT32) return [fillFloat32(ids, spec)];
    const buffer: ArrayBuffer = new ArrayBuffer(spec.dataSize);
    const view = new Int32Array(buffer);
    const total: number = elementCount(spec.shape);
    if (total < ids.length) throw new Error('input_capacity_exceeded');
    for (let i = 0; i < view.length; i++) view[i] = i < ids.length ? ids[i] : 0;
    return [buffer];
  }

  /** Ranks the vocabulary head and keeps at most `limit` distinct, non-empty tokens. */
  ranked(outputs: TensorPayload[], limit: number): string[] {
    if (outputs.length === 0) return [];
    this.load();
    if (this.tokens.length === 0) return [];
    const scores: number[] = readNumbers(outputs[0]);
    return collectTail(this.tokens, topIndices(scores, Math.max(limit * 4, limit)), limit);
  }

  decode(outputs: TensorPayload[]): string {
    const ranked: string[] = this.ranked(outputs, 1);
    return ranked.length > 0 ? ranked[0] : '';
  }
}

/** Stroke classification lane: normalise points into the graph, return ranked glyph labels. */
export class HandwritingAdapter implements LaneAdapter {
  static readonly LABEL_FILE: string = 'handwriting.labels';
  private labelPath: string;
  private labels: string[] = [];
  private loaded: boolean = false;
  private failure: string = '';

  constructor(labelPath: string) {
    this.labelPath = labelPath;
  }

  private load(): void {
    if (this.loaded) return;
    this.loaded = true;
    this.labels = readLines(this.labelPath);
    if (this.labels.length === 0) this.failure = 'handwriting_labels_missing';
  }

  available(): boolean {
    this.load();
    return this.labels.length > 0;
  }

  encode(input: Object, specs: TensorSpec[]): ArrayBuffer[] {
    if (this.failure.length > 0) throw new Error(this.failure);
    const payload = input as StrokePayload;
    const spec: TensorSpec = specs[0];
    if (spec === undefined) throw new Error('handwriting_input_missing');
    const values: number[] = [];
    let minX: number = Number.MAX_VALUE;
    let minY: number = Number.MAX_VALUE;
    let maxX: number = -Number.MAX_VALUE;
    let maxY: number = -Number.MAX_VALUE;
    for (let s = 0; s < payload.strokes.length; s++) {
      const stroke: Stroke[] = payload.strokes[s];
      for (let p = 0; p < stroke.length; p++) {
        if (stroke[p].x < minX) minX = stroke[p].x;
        if (stroke[p].x > maxX) maxX = stroke[p].x;
        if (stroke[p].y < minY) minY = stroke[p].y;
        if (stroke[p].y > maxY) maxY = stroke[p].y;
      }
    }
    const width: number = maxX - minX;
    const height: number = maxY - minY;
    const scale: number = width > height ? width : height;
    const divisor: number = scale > 0 ? scale : 1;
    for (let s = 0; s < payload.strokes.length; s++) {
      const stroke: Stroke[] = payload.strokes[s];
      for (let p = 0; p < stroke.length; p++) {
        values.push((stroke[p].x - minX) / divisor);
        values.push((stroke[p].y - minY) / divisor);
        values.push(1);
      }
    }
    return [fillFloat32(values, spec)];
  }

  ranked(outputs: TensorPayload[], limit: number): string[] {
    if (outputs.length === 0) return [];
    this.load();
    if (this.labels.length === 0) return [];
    const scores: number[] = readNumbers(outputs[0]);
    return collectTail(this.labels, topIndices(scores, Math.max(limit * 2, limit)), limit);
  }

  decode(outputs: TensorPayload[]): string {
    const ranked: string[] = this.ranked(outputs, 1);
    return ranked.length > 0 ? ranked[0] : '';
  }
}

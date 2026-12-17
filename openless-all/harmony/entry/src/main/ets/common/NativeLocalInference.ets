/**
 * HarmonyOS local inference hub.
 *
 * One entry point for every on-device model in the app: the IME handwriting recogniser, IME
 * next-word prediction / candidate rerank, and the main app voice / text / multimodal lanes all
 * route through `HarmonyNativeInferenceHub`.
 *
 * Layers:
 *   1. Context policy  - prefer an NNRt (NPU) target, fall back to multi-threaded CPU per graph.
 *   2. Session cache   - one resident `ms.Model` per artifact, LRU bounded, never reload per call.
 *   3. Scheduling      - a dedicated ThreadWorker owns every MindSpore handle so `predict()` never
 *                        runs on the UI or IME thread. When the worker cannot start (or a native
 *                        call hangs), the hub degrades to in-thread execution and finally to a
 *                        plain "unavailable" result, which callers translate into their existing
 *                        non-model path. Nothing here throws at the caller.
 *   4. Adapters        - the only model-specific code (tensor layout + text decode), see
 *                        `inference/ReferenceAdapters.ets`.
 *
 * Threading note: TaskPool is intentionally not used to hold sessions. `ms.Model` wraps a native
 * graph handle that cannot be serialised or transferred, and TaskPool gives no thread affinity, so
 * a pool-backed cache would rebuild the same graph on several threads instead of warming it.
 */
import { mindSporeLite as ms } from '@kit.MindSporeLiteKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { ErrorEvent, MessageEvents, worker } from '@kit.ArkTS';
import { common } from '@kit.AbilityKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { prepareSharedOfflineModel } from './BundledOfflineModel';
import { SystemSpeech } from './SystemSpeech';
import { InferenceLane, InferenceStateName, LaneAdapter, TensorPayload, TensorSpec, WorkerCall,
  WorkerOp, WorkerReply, makeReply } from '../inference/InferenceProtocol';
import { HandwritingAdapter, StrokePayload, TextPayload, TextPredictionAdapter } from '../inference/ReferenceAdapters';

export type LocalState = InferenceStateName;

export interface LocalResult {
  state: LocalState;
  backend: string;
  text?: string;
}

export interface LocalCapabilities {
  mindSpore: boolean;
  nnrtDevices: string[];
  accelerator?: bigint;
  speech: boolean;
}

export interface AudioPrompt {
  pcm16: ArrayBuffer;
  sampleRate: number;
  prompt: string;
}

export interface VoiceInput {
  pcm16: ArrayBuffer;
  sampleRate: number;
}

export interface StrokePoint { x: number; y: number; }

/** Per-lane readiness snapshot shown by the settings/model surfaces. */
export interface LaneStatus {
  lane: InferenceLane;
  state: LocalState;
  backend: string;
  path: string;
  cached: boolean;
}

export interface HubReport {
  mindSpore: boolean;
  devices: string[];
  backend: string;
  offThread: boolean;
  degradeReason: string;
  /** Sessions held by the in-thread fallback cache; the worker owns its own LRU. */
  inlineResident: number;
  lanes: LaneStatus[];
}

/** Generic adapter contract for callers that prefer typed parameters over Object. */
export interface ModelAdapter<T> {
  encode(input: T, specs: TensorSpec[]): ArrayBuffer[];
  decode(outputs: TensorPayload[]): string;
}

/** Single pass graph helper: encode -> predict -> decode, used by reference and custom lanes. */
export abstract class SinglePassAdapter<T> implements ModelAdapter<T> {
  abstract encode(input: T, specs: TensorSpec[]): ArrayBuffer[];
  abstract decode(outputs: TensorPayload[]): string;
}

/** Bridges a typed adapter into the hub's lane-agnostic adapter slot. */
export class LaneBinding<T> implements LaneAdapter {
  private adapter: ModelAdapter<T>;
  private read: (input: Object) => T;

  constructor(adapter: ModelAdapter<T>, read: (input: Object) => T) {
    this.adapter = adapter;
    this.read = read;
  }

  encode(input: Object, specs: TensorSpec[]): ArrayBuffer[] {
    return this.adapter.encode(this.read(input), specs);
  }

  decode(outputs: TensorPayload[]): string {
    return this.adapter.decode(outputs);
  }
}

/** Optional ONNX lane, kept for parity with the previous implementation. Owns its own session. */
export interface OnnxAdapter {
  run(fd: number, input?: Object): Promise<LocalResult>;
}

interface PendingJob {
  id: string;
  resolve: (reply: WorkerReply) => void;
  timer: number;
}

interface LoadOutcome {
  ok: boolean;
  state: LocalState;
  backend: string;
  inputs: TensorSpec[];
  cached: boolean;
}

interface InlineSession {
  model: ms.Model;
  inputs: TensorSpec[];
  backend: string;
  used: number;
}

type ThreadState = 'cold' | 'live' | 'dead';

const WORKER_SCRIPT: string = 'entry/ets/workers/HarmonyInferenceWorker.ets';
const MAX_INLINE_SESSIONS: number = 2;
/** Handshake / probe budget. A trivial op, so anything slower means the worker is unusable. */
const PROBE_TIMEOUT: number = 5000;
const CPU_THREADS: number = 4;

function outcome(ok: boolean, state: LocalState, backend: string, inputs: TensorSpec[],
  cached: boolean): LoadOutcome {
  const result: LoadOutcome = { ok: ok, state: state, backend: backend, inputs: inputs, cached: cached };
  return result;
}

function failureText(error: Object): string {
  const message: string = (error as BusinessError).message;
  return message !== undefined && message.length > 0 ? message : 'hub_error';
}

function yielder(): Promise<void> {
  return new Promise<void>((resolve: () => void) => {
    setTimeout(resolve, 0);
  });
}

/** One process-wide hub. Both the app process and the IME extension process get their own. */
export class HarmonyNativeInferenceHub {
  private static instance: HarmonyNativeInferenceHub | undefined = undefined;

  static shared(): HarmonyNativeInferenceHub {
    if (HarmonyNativeInferenceHub.instance === undefined) {
      HarmonyNativeInferenceHub.instance = new HarmonyNativeInferenceHub();
    }
    return HarmonyNativeInferenceHub.instance;
  }

  private modelDir: string = '';
  private thread: worker.ThreadWorker | undefined = undefined;
  private threadState: ThreadState = 'cold';
  private degradeReason: string = '';
  private pending: Map<string, PendingJob> = new Map<string, PendingJob>();
  private sequence: number = 0;
  private adapters: Map<InferenceLane, LaneAdapter> = new Map<InferenceLane, LaneAdapter>();
  private lanes: Map<InferenceLane, LaneStatus> = new Map<InferenceLane, LaneStatus>();
  private inline: Map<string, InlineSession> = new Map<string, InlineSession>();
  private inlineClock: number = 0;
  private devices: string[] = [];
  private accelerator: bigint | undefined = undefined;
  private probeDone: boolean = false;
  private lastBackend: string = 'uninitialized';
  /** False until the worker answers once; cheap ops get a short handshake budget until then. */
  private handshakeDone: boolean = false;
  private runTimeoutMs: number = 15000;
  private loadTimeoutMs: number = 20000;

  /** Binds the hub to a sandbox. Safe to call repeatedly; only a new directory resets state. */
  attach(context: common.Context): void {
    const dir: string = context.filesDir + '/openless/models';
    if (dir === this.modelDir) return;
    this.modelDir = dir;
    this.lanes.clear();
    this.inline.clear();
    this.installReferenceAdapters();
  }

  /** Directory holding `<lane>.ms`; empty until `attach` ran. */
  directory(): string { return this.modelDir; }

  modelPath(lane: InferenceLane): string {
    return this.modelDir.length > 0 ? this.modelDir + '/' + lane + '.ms' : '';
  }

  /** Overrides the reference adapter for a lane (for example a real ASR front end). */
  registerAdapter(lane: InferenceLane, adapter: LaneAdapter): void {
    this.adapters.set(lane, adapter);
  }

  adapterFor(lane: InferenceLane): LaneAdapter | undefined {
    return this.adapters.get(lane);
  }

  private installReferenceAdapters(): void {
    if (this.modelDir.length === 0) return;
    if (!this.adapters.has('text')) {
      this.adapters.set('text', new TextPredictionAdapter(this.modelDir + '/' + TextPredictionAdapter.VOCAB_FILE));
    }
    if (!this.adapters.has('handwriting')) {
      this.adapters.set('handwriting',
        new HandwritingAdapter(this.modelDir + '/' + HandwritingAdapter.LABEL_FILE));
    }
  }

  /** Probes SysCap and the NNRt device table once per process. */
  capabilities(): LocalCapabilities {
    if (!this.probeDone) {
      this.probeDone = true;
      try {
        if (canIUse('SystemCapability.AI.MindSporeLite')) {
          const descriptions: ms.NNRTDeviceDescription[] = ms.getAllNNRTDeviceDescriptions();
          for (let i = 0; i < descriptions.length; i++) {
            const device: ms.NNRTDeviceDescription = descriptions[i];
            this.devices.push(device.deviceName());
            if (device.deviceType() === ms.NNRTDeviceType.NNRTDEVICE_ACCELERATOR &&
              this.accelerator === undefined) {
              this.accelerator = device.deviceID();
            }
          }
        }
      } catch (_) {
        // CPU-only devices do not expose the enumeration API.
      }
    }
    let mindSpore: boolean = false;
    try {
      mindSpore = canIUse('SystemCapability.AI.MindSporeLite');
    } catch (_) {
      mindSpore = false;
    }
    const caps: LocalCapabilities = {
      mindSpore: mindSpore, nnrtDevices: this.devices.slice(), speech: SystemSpeech.available()
    };
    if (this.accelerator !== undefined) caps.accelerator = this.accelerator;
    return caps;
  }

  /** True while predictions are served off the UI/IME thread. */
  offThread(): boolean {
    return this.threadState === 'live';
  }

  report(): HubReport {
    const caps: LocalCapabilities = this.capabilities();
    const lanes: LaneStatus[] = [];
    this.lanes.forEach((status: LaneStatus) => lanes.push(status));
    const snapshot: HubReport = {
      mindSpore: caps.mindSpore,
      devices: caps.nnrtDevices,
      backend: this.lastBackend,
      offThread: this.offThread(),
      degradeReason: this.degradeReason,
      inlineResident: this.inline.size,
      lanes: lanes
    };
    return snapshot;
  }

  // ---------------------------------------------------------------- worker lifecycle

  private ensureThread(): boolean {
    if (this.threadState === 'live' && this.thread !== undefined) return true;
    if (this.threadState === 'dead') return false;
    try {
      const created: worker.ThreadWorker =
        new worker.ThreadWorker(WORKER_SCRIPT, { name: 'openless-inference' });
      created.onmessage = (event: MessageEvents): void => {
        this.accept(event.data as WorkerReply);
      };
      created.onerror = (_error: ErrorEvent): void => {
        this.failThread('worker_error');
      };
      created.onexit = (_code: number): void => {
        this.failThread('worker_exit');
      };
      this.thread = created;
      this.threadState = 'live';
      this.degradeReason = '';
      // Verifies the worker really runs (script resolution, NAPI load, NNRt enumeration) without
      // building a graph. A dead worker is retired here, so a queued load degrades immediately.
      this.handshake();
      return true;
    } catch (error) {
      this.thread = undefined;
      this.threadState = 'dead';
      this.degradeReason = failureText(error);
      return false;
    }
  }

  private handshake(): void {
    this.dispatch('probe', '', [], PROBE_TIMEOUT).then((reply: WorkerReply): void => {
      if (reply.state === 'ready' && reply.devices.length > 0 && this.devices.length === 0) {
        this.devices = reply.devices.slice();
      }
    });
  }

  /** Resolves every waiting caller, then retires the thread. A stuck native call is not cancellable. */
  private failThread(reason: string): void {
    this.threadState = 'dead';
    this.degradeReason = reason;
    const waiting: PendingJob[] = [];
    this.pending.forEach((job: PendingJob) => waiting.push(job));
    this.pending.clear();
    for (let i = 0; i < waiting.length; i++) {
      clearTimeout(waiting[i].timer);
      const reply: WorkerReply = makeReply(waiting[i].id, 'run');
      reply.state = 'worker_failed';
      reply.backend = this.lastBackend;
      waiting[i].resolve(reply);
    }
    const thread = this.thread;
    this.thread = undefined;
    if (thread !== undefined) {
      try {
        thread.terminate();
      } catch (_) {
        // Already gone.
      }
    }
  }

  private accept(reply: WorkerReply): void {
    const job = this.pending.get(reply.id);
    if (job === undefined) return;
    this.pending.delete(reply.id);
    clearTimeout(job.timer);
    this.handshakeDone = true;
    if (reply.backend.length > 0) this.lastBackend = reply.backend;
    job.resolve(reply);
  }

  /** Posts one frame and waits for the matching id, or synthesises a terminal failure reply. */
  private dispatch(op: WorkerOp, path: string, buffers: ArrayBuffer[], timeoutMs: number): Promise<WorkerReply> {
    return new Promise<WorkerReply>((resolve: (reply: WorkerReply) => void) => {
      if (!this.ensureThread()) {
        const failed: WorkerReply = makeReply('', op);
        failed.state = 'worker_failed';
        failed.backend = this.lastBackend;
        failed.reason = this.degradeReason;
        resolve(failed);
        return;
      }
      const thread = this.thread;
      if (thread === undefined) {
        const failed: WorkerReply = makeReply('', op);
        failed.state = 'worker_failed';
        failed.backend = this.lastBackend;
        resolve(failed);
        return;
      }
      const id: string = String(++this.sequence);
      const call: WorkerCall = { id: id, op: op, path: path, buffers: buffers };
      // A worker that cannot even load its script never replies. Until it has answered once, only
      // cheap ops get a short budget: a first-time graph build may legitimately take seconds.
      const budget: number = (this.handshakeDone || op === 'load') ? timeoutMs : PROBE_TIMEOUT;
      const timer: number = setTimeout(() => {
        const stale = this.pending.get(id);
        this.pending.delete(id);
        if (stale !== undefined) {
          const expired: WorkerReply = makeReply(id, op);
          expired.state = 'timeout';
          expired.backend = this.lastBackend;
          stale.resolve(expired);
        }
        // The native call cannot be cancelled: retire the thread instead of accumulating stalls.
        this.failThread(this.handshakeDone ? 'worker_timeout' : 'worker_unresponsive');
      }, budget);
      const job: PendingJob = { id: id, resolve: resolve, timer: timer };
      this.pending.set(id, job);
      try {
        if (buffers.length > 0) thread.postMessage(call, buffers);
        else thread.postMessage(call);
      } catch (error) {
        clearTimeout(timer);
        this.pending.delete(id);
        const failed: WorkerReply = makeReply(id, op);
        failed.state = 'worker_failed';
        failed.backend = this.lastBackend;
        failed.reason = failureText(error);
        resolve(failed);
      }
    });
  }

  // ---------------------------------------------------------------- loading and running

  private fileState(path: string): LocalState {
    if (path.length === 0) return 'io_error';
    try {
      if (!fs.accessSync(path)) return 'missing_model';
      const stat = fs.statSync(path);
      if (!stat.isFile() || stat.size === 0) return 'invalid_model';
      return 'ready';
    } catch (error) {
      return (error as BusinessError).code === 13900002 ? 'missing_model' : 'io_error';
    }
  }

  /** Ensures the worker (or the inline fallback) holds a session for `path`. */
  async load(path: string): Promise<LoadOutcome> {
    const caps: LocalCapabilities = this.capabilities();
    if (!caps.mindSpore) return outcome(false, 'unsupported_backend', 'unknown', [], false);
    const state: LocalState = this.fileState(path);
    if (state !== 'ready') return outcome(false, state, 'unknown', [], false);
    if (path.endsWith('.onnx')) {
      return outcome(false, 'unsupported_backend', 'ONNX', [], false);
    }
    if (!path.endsWith('.ms')) return outcome(false, 'unsupported_backend', 'unknown', [], false);
    if (this.threadState !== 'dead') {
      const reply: WorkerReply = await this.dispatch('load', path, [], this.loadTimeoutMs);
      if (reply.state === 'ready' || reply.state === 'adapter_required') {
        this.lastBackend = reply.backend;
        return outcome(true, 'ready', reply.backend, reply.inputs, reply.cached);
      }
      if (reply.state !== 'worker_failed') {
        this.lastBackend = reply.backend;
        return outcome(false, reply.state, reply.backend, [], false);
      }
      // Worker unavailable: fall through to the in-thread session cache.
    }
    return this.loadInline(path);
  }

  private async loadInline(path: string): Promise<LoadOutcome> {
    const cached = this.inline.get(path);
    if (cached !== undefined) {
      cached.used = ++this.inlineClock;
      this.lastBackend = cached.backend;
      return outcome(true, 'ready', cached.backend, cached.inputs, true);
    }
    const caps: LocalCapabilities = this.capabilities();
    const threads: number = CPU_THREADS;
    const cpu: ms.CpuDevice = {
      threadNum: threads, threadAffinityMode: ms.ThreadAffinityMode.BIG_CORES_FIRST
    };
    const cpuContext: ms.Context = { target: ['cpu'], cpu: cpu };
    let backend: string = 'MindSpore Lite / CPU';
    let model: ms.Model | undefined = undefined;
    if (caps.accelerator !== undefined) {
      try {
        const nnrt: ms.NNRTDevice = {
          deviceID: caps.accelerator, performanceMode: ms.PerformanceMode.PERFORMANCE_HIGH
        };
        const nnrtContext: ms.Context = { target: ['nnrt'], nnrt: nnrt };
        model = await ms.loadModelFromFile(path, nnrtContext);
        backend = 'MindSpore Lite / NNRT';
      } catch (_) {
        model = undefined;
      }
    }
    if (model === undefined) {
      try {
        model = await ms.loadModelFromFile(path, cpuContext);
        backend = 'MindSpore Lite / CPU';
      } catch (_) {
        return outcome(false, 'load_failed', backend, [], false);
      }
    }
    const tensors: ms.MSTensor[] = model.getInputs();
    if (tensors.length === 0) return outcome(false, 'invalid_model', backend, [], false);
    const specs: TensorSpec[] = [];
    for (let i = 0; i < tensors.length; i++) {
      const spec: TensorSpec = {
        name: tensors[i].name, shape: tensors[i].shape.slice(),
        dtype: tensors[i].dtype as number, dataSize: tensors[i].dataSize
      };
      specs.push(spec);
    }
    if (this.inline.size >= MAX_INLINE_SESSIONS) {
      let oldestKey: string = '';
      let oldestUsed: number = Number.MAX_SAFE_INTEGER;
      this.inline.forEach((session: InlineSession, key: string) => {
        if (session.used < oldestUsed) {
          oldestUsed = session.used;
          oldestKey = key;
        }
      });
      if (oldestKey.length > 0) this.inline.delete(oldestKey);
    }
    const session: InlineSession = {
      model: model, inputs: specs, backend: backend, used: ++this.inlineClock
    };
    this.inline.set(path, session);
    this.lastBackend = backend;
    return outcome(true, 'ready', backend, specs, false);
  }

  private payloads(reply: WorkerReply): TensorPayload[] {
    const out: TensorPayload[] = [];
    for (let i = 0; i < reply.outputs.length; i++) {
      const payload: TensorPayload = { spec: reply.outputs[i], buffer: reply.buffers[i] };
      out.push(payload);
    }
    return out;
  }

  private async predictInline(path: string, buffers: ArrayBuffer[]): Promise<WorkerReply> {
    const reply: WorkerReply = makeReply('inline', 'run');
    const cached = this.inline.get(path);
    if (cached === undefined) {
      const loaded: LoadOutcome = await this.loadInline(path);
      if (!loaded.ok) {
        reply.state = loaded.state;
        reply.backend = loaded.backend;
        return reply;
      }
    }
    const session = this.inline.get(path);
    if (session === undefined) {
      reply.state = 'load_failed';
      reply.backend = this.lastBackend;
      return reply;
    }
    const tensors: ms.MSTensor[] = session.model.getInputs();
    if (tensors.length !== buffers.length) {
      reply.state = 'inference_failed';
      reply.backend = session.backend;
      reply.reason = 'input_count_mismatch';
      return reply;
    }
    try {
      for (let i = 0; i < tensors.length; i++) {
        if (buffers[i].byteLength !== tensors[i].dataSize) {
          reply.state = 'inference_failed';
          reply.backend = session.backend;
          reply.reason = 'input_size_mismatch';
          return reply;
        }
        tensors[i].setData(buffers[i]);
      }
      await yielder();
      const outputs: ms.MSTensor[] = await session.model.predict(tensors);
      for (let i = 0; i < outputs.length; i++) {
        const spec: TensorSpec = {
          name: outputs[i].name, shape: outputs[i].shape.slice(),
          dtype: outputs[i].dtype as number, dataSize: outputs[i].dataSize
        };
        reply.outputs.push(spec);
        reply.buffers.push(outputs[i].getData());
      }
      reply.state = 'ready';
      reply.ok = true;
      reply.backend = session.backend;
      reply.cached = true;
    } catch (error) {
      reply.state = 'inference_failed';
      reply.backend = session.backend;
      reply.reason = failureText(error);
    }
    return reply;
  }

  /** Runs one lane payload through `path`. Never rejects; unavailability is a normal state. */
  async runPath(lane: InferenceLane, path: string, adapter: LaneAdapter | undefined,
    input: Object | undefined): Promise<LocalResult> {
    const caps: LocalCapabilities = this.capabilities();
    if (!caps.mindSpore) return { state: 'unsupported_backend', backend: 'unknown' };
    if (path.endsWith('.onnx')) return { state: 'unsupported_backend', backend: 'ONNX' };
    const loaded: LoadOutcome = await this.load(path);
    if (!loaded.ok) return { state: loaded.state, backend: loaded.backend };
    if (input === undefined) {
      return { state: adapter === undefined ? 'adapter_required' : 'ready', backend: loaded.backend };
    }
    if (adapter === undefined) return { state: 'adapter_required', backend: loaded.backend };
    let buffers: ArrayBuffer[] = [];
    try {
      buffers = adapter.encode(input, loaded.inputs);
    } catch (_) {
      return { state: 'adapter_required', backend: loaded.backend };
    }
    if (buffers.length !== loaded.inputs.length) {
      return { state: 'adapter_required', backend: loaded.backend };
    }
    let reply: WorkerReply;
    if (this.threadState === 'live') {
      reply = await this.dispatch('run', path, buffers, this.runTimeoutMs);
      if (reply.state === 'worker_failed') reply = await this.predictInline(path, buffers);
    } else {
      reply = await this.predictInline(path, buffers);
    }
    if (reply.state !== 'ready') return { state: reply.state, backend: reply.backend };
    let text: string = '';
    try {
      text = adapter.decode(this.payloads(reply));
    } catch (_) {
      return { state: 'inference_failed', backend: reply.backend };
    }
    if (text.length === 0) return { state: 'inference_failed', backend: reply.backend };
    return { state: 'ready', backend: reply.backend, text: text };
  }

  /** Lane entry point used by the app: resolves the artifact then runs it. */
  async run(lane: InferenceLane, input: Object | undefined): Promise<LocalResult> {
    return this.runPath(lane, this.modelPath(lane), this.adapters.get(lane), input);
  }

  // ---------------------------------------------------------------- lane helpers

  /**
   * Next-word candidates for the IME. Empty array means "no local model", which is exactly the
   * signal the caller needs to keep using Rime.
   */
  async predictNext(prefix: string, limit: number = 6): Promise<string[]> {
    const adapter = this.adapters.get('text');
    if (adapter === undefined) return [];
    const text: TextPredictionAdapter = adapter as TextPredictionAdapter;
    if (!(text instanceof TextPredictionAdapter) || !text.available()) return [];
    const path: string = this.modelPath('text');
    const loaded: LoadOutcome = await this.load(path);
    if (!loaded.ok) return [];
    let buffers: ArrayBuffer[] = [];
    const payload: TextPayload = { text: prefix };
    try {
      buffers = text.encode(payload, loaded.inputs);
    } catch (_) {
      return [];
    }
    let reply: WorkerReply;
    if (this.threadState === 'live') {
      reply = await this.dispatch('run', path, buffers, this.runTimeoutMs);
      if (reply.state === 'worker_failed') reply = await this.predictInline(path, buffers);
    } else {
      reply = await this.predictInline(path, buffers);
    }
    if (reply.state !== 'ready') return [];
    try {
      return text.ranked(this.payloads(reply), limit);
    } catch (_) {
      return [];
    }
  }

  /**
   * Re-ranks an existing candidate list with the local language model's next-token prior.
   * Order only: no candidate is added or dropped, so index/token authority stays with the caller.
   */
  async rerank(prefix: string, candidates: string[]): Promise<string[]> {
    if (candidates.length < 2) return candidates.slice();
    const ranked: string[] = await this.predictNext(prefix, candidates.length + 2);
    if (ranked.length === 0) return candidates.slice();
    const ordered: string[] = [];
    for (let i = 0; i < ranked.length; i++) {
      const token: string = ranked[i];
      for (let c = 0; c < candidates.length; c++) {
        const candidate: string = candidates[c];
        if (ordered.includes(candidate)) continue;
        if (candidate === token || candidate.startsWith(token) || token.startsWith(candidate)) {
          ordered.push(candidate);
        }
      }
    }
    for (let c = 0; c < candidates.length; c++) {
      if (!ordered.includes(candidates[c])) ordered.push(candidates[c]);
    }
    return ordered;
  }

  /** Handwriting candidates from the local graph; empty array means "keep the native path". */
  async handwriting(strokes: StrokePoint[][], limit: number = 6): Promise<string[]> {
    const adapter = this.adapters.get('handwriting');
    if (adapter === undefined) return [];
    const ink: HandwritingAdapter = adapter as HandwritingAdapter;
    if (!(ink instanceof HandwritingAdapter) || !ink.available()) return [];
    if (strokes.length === 0 || strokes.length > 32) return [];
    let points: number = 0;
    for (let i = 0; i < strokes.length; i++) points += strokes[i].length;
    if (points === 0 || points > 4096) return [];
    const path: string = this.modelPath('handwriting');
    const loaded: LoadOutcome = await this.load(path);
    if (!loaded.ok) return [];
    const payload: StrokePayload = { strokes: strokes };
    let buffers: ArrayBuffer[] = [];
    try {
      buffers = ink.encode(payload, loaded.inputs);
    } catch (_) {
      return [];
    }
    let reply: WorkerReply;
    if (this.threadState === 'live') {
      reply = await this.dispatch('run', path, buffers, this.runTimeoutMs);
      if (reply.state === 'worker_failed') reply = await this.predictInline(path, buffers);
    } else {
      reply = await this.predictInline(path, buffers);
    }
    if (reply.state !== 'ready') return [];
    try {
      return ink.ranked(this.payloads(reply), limit);
    } catch (_) {
      return [];
    }
  }

  // ---------------------------------------------------------------- checks and lifecycle

  async checkLane(lane: InferenceLane): Promise<LaneStatus> {
    const path: string = this.modelPath(lane);
    const status: LaneStatus = {
      lane: lane, state: 'missing_model', backend: 'unknown', path: path, cached: false
    };
    if (!this.capabilities().mindSpore) {
      status.state = 'unsupported_backend';
      this.lanes.set(lane, status);
      return status;
    }
    const fileState: LocalState = this.fileState(path);
    if (fileState !== 'ready') {
      status.state = fileState;
      this.lanes.set(lane, status);
      return status;
    }
    const loaded: LoadOutcome = await this.load(path);
    status.state = loaded.ok ? (this.adapters.get(lane) === undefined ? 'adapter_required' : 'ready') :
      loaded.state;
    status.backend = loaded.backend;
    status.cached = loaded.cached;
    this.lanes.set(lane, status);
    return status;
  }

  async checkAll(): Promise<LaneStatus[]> {
    const lanes: InferenceLane[] = ['voice', 'text', 'handwriting', 'multimodal'];
    const results: LaneStatus[] = [];
    for (let i = 0; i < lanes.length; i++) results.push(await this.checkLane(lanes[i]));
    return results;
  }

  /** Drops one resident session (worker and inline caches). */
  release(lane: InferenceLane): void {
    const path: string = this.modelPath(lane);
    if (path.length === 0) return;
    this.inline.delete(path);
    if (this.threadState === 'live') this.dispatch('release', path, [], 2000);
  }

  releaseAll(): void {
    this.inline.clear();
    if (this.threadState === 'live') this.dispatch('release', '', [], 2000);
  }

  /** Stops the worker thread. Call from the ability's onDestroy. */
  shutdown(): void {
    this.inline.clear();
    if (this.threadState === 'live') this.dispatch('release', '', [], 1000);
    this.failThread('shutdown');
  }
}

/** Legacy typed wrappers, now backed by the hub instead of owning sessions. */
export class VoiceLocalModel {
  private path: string;
  private adapter: LaneAdapter | undefined;

  constructor(path: string, adapter?: LaneAdapter) {
    this.path = path;
    this.adapter = adapter;
  }

  capabilities(): LocalCapabilities { return HarmonyNativeInferenceHub.shared().capabilities(); }

  checkReady(): Promise<LocalResult> {
    return HarmonyNativeInferenceHub.shared().runPath('voice', this.path, this.adapter, undefined);
  }

  infer(input: VoiceInput): Promise<LocalResult> {
    return HarmonyNativeInferenceHub.shared().runPath('voice', this.path, this.adapter, input);
  }
}

export class TextLocalModel {
  private path: string;
  private adapter: LaneAdapter | undefined;

  constructor(path: string, adapter?: LaneAdapter) {
    this.path = path;
    this.adapter = adapter;
  }

  capabilities(): LocalCapabilities { return HarmonyNativeInferenceHub.shared().capabilities(); }

  checkReady(): Promise<LocalResult> {
    return HarmonyNativeInferenceHub.shared().runPath('text', this.path, this.adapter, undefined);
  }

  infer(input: string): Promise<LocalResult> {
    const payload: TextPayload = { text: input };
    return HarmonyNativeInferenceHub.shared().runPath('text', this.path, this.adapter, payload);
  }
}

export class MultimodalLocalModel {
  private path: string;
  private adapter: LaneAdapter | undefined;

  constructor(path: string, adapter?: LaneAdapter) {
    this.path = path;
    this.adapter = adapter;
  }

  capabilities(): LocalCapabilities { return HarmonyNativeInferenceHub.shared().capabilities(); }

  checkReady(): Promise<LocalResult> {
    return HarmonyNativeInferenceHub.shared().runPath('multimodal', this.path, this.adapter, undefined);
  }

  infer(input: AudioPrompt): Promise<LocalResult> {
    return HarmonyNativeInferenceHub.shared().runPath('multimodal', this.path, this.adapter, input);
  }
}

/** Binds the hub to `context` and returns the process singleton. */
export function localInferenceHub(context: common.Context): HarmonyNativeInferenceHub {
  const hub: HarmonyNativeInferenceHub = HarmonyNativeInferenceHub.shared();
  hub.attach(context);
  return hub;
}

/** App-side voice invocation, routed through the hub (adapter registered by the caller). */
export function runLocalVoice(context: common.Context, input: VoiceInput): Promise<LocalResult> {
  const hub: HarmonyNativeInferenceHub = localInferenceHub(context);
  return hub.runPath('voice', hub.modelPath('voice'), hub.adapterFor('voice'), input);
}

/** App-side text invocation (polish / next-word), routed through the hub. */
export function runLocalText(context: common.Context, input: string): Promise<LocalResult> {
  const hub: HarmonyNativeInferenceHub = localInferenceHub(context);
  const payload: TextPayload = { text: input };
  return hub.runPath('text', hub.modelPath('text'), hub.adapterFor('text'), payload);
}

/** App-side multimodal invocation, routed through the hub. */
export function runLocalMultimodal(context: common.Context, input: AudioPrompt): Promise<LocalResult> {
  const hub: HarmonyNativeInferenceHub = localInferenceHub(context);
  return hub.runPath('multimodal', hub.modelPath('multimodal'), hub.adapterFor('multimodal'), input);
}

export function describeLocalState(state: LocalState): string {
  switch (state) {
    case 'ready': return '模型已加载';
    case 'missing_model': return '缺少模型，需下载';
    case 'invalid_model': return '模型无效';
    case 'unsupported_backend': return '引擎不可用';
    case 'io_error': return '文件读取失败';
    case 'adapter_required': return '缺少适配器';
    case 'timeout': return '推理超时';
    case 'worker_failed': return '推理线程不可用';
    default: return '加载失败';
  }
}

/** Settings / models surface: one line per lane plus the accelerator actually in use. */
export async function checkLocalVoice(context: common.Context): Promise<string> {
  const hub: HarmonyNativeInferenceHub = localInferenceHub(context);
  const caps: LocalCapabilities = hub.capabilities();
  const lanes: LaneStatus[] = await hub.checkAll();
  let bundle: string = '检查失败';
  try {
    const state = await prepareSharedOfflineModel(context);
    bundle = state === 'ready' ? '文件已校验' : (state === 'missing' ? '缺少模型' : '资源异常：' + state);
  } catch (_) {
    // The bundled model is optional; the hub report above already covers the .ms lanes.
  }
  const report: HubReport = hub.report();
  const speech: boolean = caps.speech && await SystemSpeech.checkReady();
  const names: string[] = ['voice', 'text', 'handwriting', 'multimodal'];
  let text: string = '推理枢纽：' + (caps.mindSpore ? 'MindSpore Lite 可用' : 'MindSpore Lite 不可用') +
    '（' + (report.offThread ? 'Worker 线程' : '主线程回退' +
      (report.degradeReason.length > 0 ? '：' + report.degradeReason : '')) + '）' +
    '\nNNRt：' + (caps.nnrtDevices.join('、') || '未检测到设备') +
    '\n实际后端：' + (report.backend === 'uninitialized' ? '尚未加载' : report.backend);
  for (let i = 0; i < lanes.length; i++) {
    const lane: LaneStatus = lanes[i];
    text += '\n' + names[i] + '.ms：' + describeLocalState(lane.state) +
      (lane.backend !== 'unknown' ? '（' + lane.backend + (lane.cached ? '，已缓存' : '') + '）' : '');
  }
  text += '\nSherpa ONNX：' + bundle + '，未接入运行时';
  text += '\n系统离线语音：' + (speech ? '已就绪' : '不可用');
  return text;
}

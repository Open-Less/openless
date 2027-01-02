/**
 * Dedicated inference worker.
 *
 * Why a Worker thread and not TaskPool: mindSporeLite.Model wraps a native graph handle that
 * cannot be cloned, transferred or serialised, so a session cache only stays warm if it lives on
 * one long-lived thread. TaskPool reuses pooled threads with no per-task thread affinity, so the
 * same model would be rebuilt on several threads and the cache would multiply memory instead of
 * saving it. A ThreadWorker gives exactly one owner thread, one MindSpore Context, one LRU of
 * loaded graphs, and keeps meson-free predit cost off the UI/IME thread.
 *
 * Every frame is JSON-free: descriptors are plain objects, tensor bytes travel as transferred
 * ArrayBuffers, and the host replies with the same id it sent.
 */
import { worker, MessageEvents, ThreadWorkerGlobalScope } from '@kit.ArkTS';
import { mindSporeLite as ms } from '@kit.MindSporeLiteKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { WorkerCall, WorkerReply, WorkerOp, TensorSpec, InferenceStateName, makeReply } from '../inference/InferenceProtocol';

const port: ThreadWorkerGlobalScope = worker.workerPort;

/** Graphs kept resident at once. Small models, so four lanes fit in a phone budget. */
const MAX_SESSIONS: number = 4;
/** CPU intra-op threads when NNRt is unavailable: half the big cores, clamped. */
const CPU_THREADS: number = 4;

interface BackendPlan {
  /** Device targets handed to ms.Context.target. */
  target: string[];
  /** Selected NNRT accelerator id, undefined for the CPU plan. */
  accelerator?: bigint;
  /** Label written into every reply so the UI can show what actually ran. */
  label: string;
}

interface Session {
  key: string;
  model: ms.Model;
  inputs: TensorSpec[];
  backend: string;
  used: number;
}

const sessions: Map<string, Session> = new Map<string, Session>();
let clock: number = 0;
let devices: string[] = [];
let probed: boolean = false;
let accelerator: bigint | undefined = undefined;

/** BusinessError.message is declared string but native bridges can leave it empty. */
function failureText(error: Object): string {
  const message: string = (error as BusinessError).message;
  return message !== undefined && message.length > 0 ? message : 'worker_exception';
}

function describeTensor(tensor: ms.MSTensor): TensorSpec {
  const spec: TensorSpec = {
    name: tensor.name, shape: tensor.shape.slice(), dtype: tensor.dtype as number, dataSize: tensor.dataSize
  };
  return spec;
}

/** Enumerates NNRT devices once. A device being listed does not promise it supports a graph. */
function probeDevices(): void {
  if (probed) return;
  probed = true;
  try {
    const descriptions: ms.NNRTDeviceDescription[] = ms.getAllNNRTDeviceDescriptions();
    for (let i = 0; i < descriptions.length; i++) {
      const device: ms.NNRTDeviceDescription = descriptions[i];
      devices.push(device.deviceName());
      if (device.deviceType() === ms.NNRTDeviceType.NNRTDEVICE_ACCELERATOR && accelerator === undefined) {
        accelerator = device.deviceID();
      }
    }
  } catch (_) {
    // CPU-only images do not expose the enumeration API at all.
    devices = [];
  }
}

function cpuPlan(): BackendPlan {
  const plan: BackendPlan = { target: ['cpu'], label: 'MindSpore Lite / CPU', accelerator: undefined };
  return plan;
}

function nnrtPlan(): BackendPlan | undefined {
  probeDevices();
  if (accelerator === undefined) return undefined;
  const plan: BackendPlan = { target: ['nnrt'], label: 'MindSpore Lite / NNRT', accelerator: accelerator };
  return plan;
}

function contextFor(plan: BackendPlan): ms.Context {
  if (plan.accelerator !== undefined) {
    const nnrt: ms.NNRTDevice = { deviceID: plan.accelerator, performanceMode: ms.PerformanceMode.PERFORMANCE_HIGH };
    const context: ms.Context = { target: plan.target, nnrt: nnrt };
    return context;
  }
  const cpu: ms.CpuDevice = {
    threadNum: CPU_THREADS,
    threadAffinityMode: ms.ThreadAffinityMode.BIG_CORES_FIRST
  };
  const context: ms.Context = { target: plan.target, cpu: cpu };
  return context;
}

/** Evicts the least recently used session. MindSpore has no explicit unload, so drop the ref. */
function evictIfNeeded(): void {
  if (sessions.size < MAX_SESSIONS) return;
  let oldestKey: string = '';
  let oldestUsed: number = Number.MAX_SAFE_INTEGER;
  sessions.forEach((session: Session, key: string) => {
    if (session.used < oldestUsed) {
      oldestUsed = session.used;
      oldestKey = key;
    }
  });
  if (oldestKey.length > 0) sessions.delete(oldestKey);
}

function fileUsable(path: string): InferenceStateName {
  try {
    if (!fs.accessSync(path)) return 'missing_model';
    const stat = fs.statSync(path);
    if (!stat.isFile() || stat.size === 0) return 'invalid_model';
    if (!path.endsWith('.ms')) return 'unsupported_backend';
    return 'ready';
  } catch (error) {
    return (error as BusinessError).code === 13900002 ? 'missing_model' : 'io_error';
  }
}

/**
 * Loads a graph, preferring NNRt and degrading to multi-threaded CPU. A listed accelerator can
 * still reject a specific graph (op coverage, dtype, dynamic shape), so the fallback is normal
 * operation rather than an error.
 */
async function openSession(path: string, reply: WorkerReply): Promise<Session | undefined> {
  const cached = sessions.get(path);
  if (cached !== undefined) {
    cached.used = ++clock;
    reply.cached = true;
    reply.backend = cached.backend;
    reply.inputs = cached.inputs;
    return cached;
  }
  const plans: BackendPlan[] = [];
  const nnrt: BackendPlan | undefined = nnrtPlan();
  if (nnrt !== undefined) plans.push(nnrt);
  plans.push(cpuPlan());
  let lastLabel: string = plans[plans.length - 1].label;
  for (let i = 0; i < plans.length; i++) {
    const plan: BackendPlan = plans[i];
    lastLabel = plan.label;
    try {
      const model: ms.Model = await ms.loadModelFromFile(path, contextFor(plan));
      const tensors: ms.MSTensor[] = model.getInputs();
      if (tensors.length === 0) {
        reply.state = 'invalid_model';
        return undefined;
      }
      const specs: TensorSpec[] = [];
      for (let t = 0; t < tensors.length; t++) specs.push(describeTensor(tensors[t]));
      evictIfNeeded();
      const session: Session = { key: path, model: model, inputs: specs, backend: plan.label, used: ++clock };
      sessions.set(path, session);
      reply.backend = plan.label;
      reply.inputs = specs;
      return session;
    } catch (_) {
      // Try the next plan; the reason is summarised after the loop.
    }
  }
  reply.backend = lastLabel;
  reply.state = 'load_failed';
  return undefined;
}

async function runInference(call: WorkerCall, reply: WorkerReply): Promise<void> {
  const session: Session | undefined = await openSession(call.path, reply);
  if (session === undefined) return;
  const tensors: ms.MSTensor[] = session.model.getInputs();
  if (call.buffers.length !== tensors.length) {
    reply.state = 'inference_failed';
    reply.reason = 'input_count_mismatch';
    return;
  }
  for (let i = 0; i < tensors.length; i++) {
    if (call.buffers[i].byteLength !== tensors[i].dataSize) {
      reply.state = 'inference_failed';
      reply.reason = 'input_size_mismatch';
      return;
    }
    tensors[i].setData(call.buffers[i]);
  }
  const outputs: ms.MSTensor[] = await session.model.predict(tensors);
  reply.outputs = [];
  reply.buffers = [];
  for (let i = 0; i < outputs.length; i++) {
    reply.outputs.push(describeTensor(outputs[i]));
    reply.buffers.push(outputs[i].getData());
  }
  reply.state = 'ready';
  reply.ok = true;
}

function release(path: string): void {
  if (path.length === 0) {
    sessions.clear();
    return;
  }
  sessions.delete(path);
}

async function handle(call: WorkerCall): Promise<WorkerReply> {
  const reply: WorkerReply = makeReply(call.id, call.op);
  try {
    probeDevices();
    reply.devices = devices.slice();
    if (call.op === 'probe') {
      reply.ok = true;
      reply.state = 'ready';
      reply.backend = accelerator === undefined ? cpuPlan().label : 'MindSpore Lite / NNRT';
      return reply;
    }
    if (call.op === 'release') {
      release(call.path);
      reply.ok = true;
      reply.state = 'ready';
      reply.backend = accelerator === undefined ? cpuPlan().label : 'MindSpore Lite / NNRT';
      return reply;
    }
    const usability: InferenceStateName = fileUsable(call.path);
    if (usability !== 'ready') {
      reply.state = usability;
      reply.backend = 'unknown';
      return reply;
    }
    if (call.op === 'load') {
      const session: Session | undefined = await openSession(call.path, reply);
      reply.ok = session !== undefined;
      if (session !== undefined) reply.state = 'ready';
      return reply;
    }
    await runInference(call, reply);
    return reply;
  } catch (error) {
    reply.ok = false;
    reply.state = 'inference_failed';
    reply.reason = failureText(error);
    return reply;
  }
}

port.onmessage = (event: MessageEvents): void => {
  // The runtime types MessageEvents.data as any; this cast is the single boundary where the
  // untyped transport becomes a typed protocol frame.
  const call = event.data as WorkerCall;
  handle(call).then((reply: WorkerReply): void => {
    // Transferred buffers leave the worker heap, so the reply never copies tensor bytes.
    if (reply.buffers.length > 0) port.postMessage(reply, reply.buffers);
    else port.postMessage(reply);
  }).catch((error: BusinessError): void => {
    const failure: WorkerReply = makeReply(call.id, call.op);
    failure.reason = failureText(error);
    port.postMessage(failure);
  });
};

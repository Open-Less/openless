/**
 * Wire protocol shared by the UI/IME thread and the inference Worker thread.
 *
 * The protocol deliberately contains no import of @kit.MindSporeLiteKit: the worker owns every
 * MindSpore Lite object (Context, Model, MSTensor) and only tensor *metadata* plus raw
 * ArrayBuffers cross the thread boundary. MindSpore handles are native pointers and cannot be
 * cloned or transferred, which is why the session cache must live inside the worker.
 */

/** Model-agnostic adapter contract: the only model-specific part of a lane. */
export interface LaneAdapter {
  encode(input: Object, specs: TensorSpec[]): ArrayBuffer[];
  decode(outputs: TensorPayload[]): string;
}

/** Model lanes exposed by the unified hub. One lane owns exactly one `.ms` artifact. */
export type InferenceLane = 'voice' | 'text' | 'handwriting' | 'multimodal';

/** Terminal outcome of one protocol call. Mirrors LocalState in NativeLocalInference.ets. */
export type InferenceStateName = 'ready' | 'missing_model' | 'invalid_model' | 'io_error' |
  'unsupported_backend' | 'load_failed' | 'adapter_required' | 'inference_failed' | 'timeout' |
  'worker_failed';

/** Operations understood by the worker. */
export type WorkerOp = 'probe' | 'load' | 'run' | 'release';

/** Tensor descriptor. `dtype` is the numeric value of mindSporeLite.DataType. */
export interface TensorSpec {
  name: string;
  shape: number[];
  dtype: number;
  dataSize: number;
}

/** One decoded output tensor: the descriptor plus its raw bytes. */
export interface TensorPayload {
  spec: TensorSpec;
  buffer: ArrayBuffer;
}

/** Host thread -> worker thread. `buffers` is also the postMessage transfer list. */
export interface WorkerCall {
  id: string;
  op: WorkerOp;
  path: string;
  buffers: ArrayBuffer[];
}

/** Worker thread -> host thread. `buffers` is also the postMessage transfer list. */
export interface WorkerReply {
  id: string;
  op: WorkerOp;
  ok: boolean;
  state: InferenceStateName;
  /** Human readable accelerator label, for example 'MindSpore Lite / NNRT'. */
  backend: string;
  /** NNRT device names seen by the worker, empty on CPU-only devices. */
  devices: string[];
  /** Input descriptors of the session, valid for 'load' and 'run'. */
  inputs: TensorSpec[];
  /** Output descriptors of the last prediction, positional with `buffers`. */
  outputs: TensorSpec[];
  buffers: ArrayBuffer[];
  /** True when the call was served by an already resident session. */
  cached: boolean;
  reason: string;
}

/** Builds a fully populated reply so neither side has to invent defaults. */
export function makeReply(id: string, op: WorkerOp): WorkerReply {
  const reply: WorkerReply = {
    id: id, op: op, ok: false, state: 'inference_failed', backend: 'unknown', devices: [],
    inputs: [], outputs: [], buffers: [], cached: false, reason: ''
  };
  return reply;
}

/** Copies tensor metadata out of any descriptor-shaped object without sharing a reference. */
export function copySpec(spec: TensorSpec): TensorSpec {
  const copy: TensorSpec = {
    name: spec.name, shape: spec.shape.slice(), dtype: spec.dtype, dataSize: spec.dataSize
  };
  return copy;
}

/** Number of elements implied by a shape, used by adapters that flatten features. */
export function elementCount(shape: number[]): number {
  let total = 1;
  for (let i = 0; i < shape.length; i++) total *= shape[i] > 0 ? shape[i] : 1;
  return total;
}

/**
 * Byte width of a MindSpore Lite data type; 0 means "not one of the fixed-width types".
 * Values mirror mindSporeLite.DataType exactly (INT8=32 ... FLOAT64=44) so the protocol file
 * stays importable from the worker without pulling the kit into the transport layer.
 */
export function dtypeBytes(dtype: number): number {
  switch (dtype) {
    case 32: return 1; // NUMBER_TYPE_INT8
    case 33: return 2; // NUMBER_TYPE_INT16
    case 34: return 4; // NUMBER_TYPE_INT32
    case 35: return 8; // NUMBER_TYPE_INT64
    case 37: return 1; // NUMBER_TYPE_UINT8
    case 38: return 2; // NUMBER_TYPE_UINT16
    case 39: return 4; // NUMBER_TYPE_UINT32
    case 40: return 8; // NUMBER_TYPE_UINT64
    case 42: return 2; // NUMBER_TYPE_FLOAT16
    case 43: return 4; // NUMBER_TYPE_FLOAT32
    case 44: return 8; // NUMBER_TYPE_FLOAT64
    default: return 0;
  }
}

/* Numeric mindSporeLite.DataType values used by the reference adapters. */
export const DTYPE_INT8: number = 32;
export const DTYPE_INT32: number = 34;
export const DTYPE_FLOAT32: number = 43;

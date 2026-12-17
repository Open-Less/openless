import { mindSporeLite as ms } from '@kit.MindSporeLiteKit';
import { fileIo as fs } from '@kit.CoreFileKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { common } from '@kit.AbilityKit';
import { prepareSharedOfflineModel } from './BundledOfflineModel';
import { SystemSpeech } from './SystemSpeech';

export type LocalState = 'ready' | 'missing_model' | 'invalid_model' | 'io_error' | 'unsupported_backend' |
  'load_failed' | 'adapter_required' | 'inference_failed';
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

// Tokenization, feature extraction and generation loops belong to the model, not the runtime.
export interface ModelAdapter<T> {
  run(model: ms.Model, input: T): Promise<string>;
}

// Single-pass graphs with fixed-size inputs. Generative models can implement run directly.
export abstract class SinglePassAdapter<T> implements ModelAdapter<T> {
  abstract encode(input: T, tensors: ms.MSTensor[]): ArrayBuffer[];
  abstract decode(outputs: ms.MSTensor[]): string;

  async run(model: ms.Model, input: T): Promise<string> {
    const tensors = model.getInputs();
    const buffers = this.encode(input, tensors);
    if (buffers.length !== tensors.length) throw new Error('Unexpected tensor count');
    for (let i = 0; i < tensors.length; i++) {
      if (buffers[i].byteLength !== tensors[i].dataSize) throw new Error('Unexpected tensor size');
      tensors[i].setData(buffers[i]);
    }
    return this.decode(await model.predict(tensors));
  }
}

// Optional ONNX implementation owns its session. The borrowed descriptor is valid only during run.
export interface OnnxAdapter<T> {
  run(fd: number, input?: T): Promise<LocalResult>;
}

function probe(): LocalCapabilities {
  const caps: LocalCapabilities = { mindSpore: false, nnrtDevices: [], speech: SystemSpeech.available() };
  try {
    caps.mindSpore = canIUse('SystemCapability.AI.MindSporeLite');
    if (caps.mindSpore) {
      for (const device of ms.getAllNNRTDeviceDescriptions()) {
        caps.nnrtDevices.push(device.deviceName());
        if (device.deviceType() === ms.NNRTDeviceType.NNRTDEVICE_ACCELERATOR) {
          caps.accelerator = device.deviceID();
        }
      }
    }
  } catch (_) {
    // Some CPU-only systems do not expose the enumeration API.
  }
  return caps;
}

class LocalModel<T> {
  private path: string;
  private adapter?: ModelAdapter<T>;
  private onnx?: OnnxAdapter<T>;

  constructor(path: string, adapter?: ModelAdapter<T>, onnx?: OnnxAdapter<T>) {
    this.path = path;
    this.adapter = adapter;
    this.onnx = onnx;
  }

  capabilities(): LocalCapabilities {
    return probe();
  }

  // Readiness concerns graph loading, not availability of a task-specific decoder.
  checkReady(): Promise<LocalResult> {
    return this.execute();
  }

  infer(input: T): Promise<LocalResult> {
    return this.execute(input);
  }

  private async execute(input?: T): Promise<LocalResult> {
    const isOnnx = this.path.endsWith('.onnx');
    let backend = isOnnx ? 'ONNX' : 'MindSpore Lite';
    if (!isOnnx && !this.path.endsWith('.ms')) return { state: 'unsupported_backend', backend: 'unknown' };
    let file: fs.File | undefined = undefined;
    let failure: LocalState = 'io_error';
    try {
      const info = await fs.stat(this.path);
      if (!info.isFile() || info.size === 0) return { state: 'invalid_model', backend };
      if (isOnnx) {
        file = await fs.open(this.path, fs.OpenMode.READ_ONLY);
        if (!this.onnx) return { state: 'unsupported_backend', backend };
        failure = input === undefined ? 'load_failed' : 'inference_failed';
        return await this.onnx.run(file.fd, input);
      }
      const caps = this.capabilities();
      if (!caps.mindSpore) return { state: 'unsupported_backend', backend };
      failure = 'load_failed';
      let model: ms.Model | undefined = undefined;
      if (caps.accelerator !== undefined) {
        try {
          model = await ms.loadModelFromFile(this.path, { target: ['nnrt'], nnrt: { deviceID: caps.accelerator } });
          backend = 'MindSpore Lite / NNRT 请求';
        } catch (_) {
          // A device being listed does not imply that it supports this graph.
        }
      }
      if (!model) {
        backend = 'MindSpore Lite / CPU';
        model = await ms.loadModelFromFile(this.path, { target: ['cpu'] });
      }
      if (model.getInputs().length === 0) return { state: 'invalid_model', backend };
      if (input === undefined) return { state: 'ready', backend };
      if (!this.adapter) return { state: 'adapter_required', backend };
      failure = 'inference_failed';
      return { state: 'ready', backend, text: await this.adapter.run(model, input) };
    } catch (error) {
      if (failure === 'io_error' && (error as BusinessError).code === 13900002) {
        return { state: 'missing_model', backend };
      }
      return { state: failure, backend };
    } finally {
      if (file) {
        try { await fs.close(file); } catch (_) {}
      }
    }
  }
}

export class VoiceLocalModel extends LocalModel<VoiceInput> {}
export class TextLocalModel extends LocalModel<string> {}
export class MultimodalLocalModel extends LocalModel<AudioPrompt> {}

function describe(state: LocalState): string {
  switch (state) {
    case 'ready': return '模型已加载';
    case 'missing_model': return '缺少模型，需下载';
    case 'invalid_model': return '模型无效';
    case 'unsupported_backend': return '引擎不可用';
    case 'io_error': return '文件读取失败';
    default: return '加载失败';
  }
}

export async function checkLocalVoice(context: common.Context): Promise<string> {
  const voice = new VoiceLocalModel(context.filesDir + '/openless/models/voice.ms');
  const caps = voice.capabilities();
  const graph = await voice.checkReady();
  const speech = caps.speech && await SystemSpeech.checkReady();
  let bundle = '检查失败';
  try {
    const state = await prepareSharedOfflineModel(context);
    bundle = state === 'ready' ? '文件已校验' : (state === 'missing' ? '缺少模型' : '资源异常：' + state);
  } catch (_) {}
  return graph.backend + (caps.mindSpore ? '（系统支持）' : '（系统不支持）') +
    '\nNNRt：' + (caps.nnrtDevices.join('、') || '未检测到设备') +
    '\nvoice.ms：' + describe(graph.state) + '\nSherpa ONNX：' + bundle + '，未接入运行时' +
    '\n系统离线语音：' + (speech ? '已就绪' : '不可用');
}

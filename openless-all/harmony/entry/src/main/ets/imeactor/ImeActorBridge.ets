import nativeHost from 'libopenless_harmony.so';
import { ImeActorController, ImeActorTransport } from './ImeActorController';

interface CreateReply { ok: boolean; handle?: string; error?: string; }
class NativeImeActorTransport implements ImeActorTransport {
  async create(config: string): Promise<string> {
    const text: string = await nativeHost.imeActorCreate(config);
    const response = JSON.parse(text) as CreateReply;
    if (!response.ok || !response.handle) throw new Error('ime_actor_create_rejected');
    return response.handle;
  }
  dispatch(handle: string, frame: string): Promise<string> {
    return nativeHost.imeActorDispatchJson(handle, frame);
  }
  async destroy(handle: string): Promise<string> {
    const text: string = await nativeHost.imeActorDestroy(handle);
    const response = JSON.parse(text) as CreateReply;
    if (!response.ok && response.error !== 'destroyed') throw new Error('ime_actor_destroy_rejected');
    return text;
  }
}

// Opt-in factory only. No imports/calls from OpenLessInputMethod, PanelLayout or gestures.
export class ImeActorBridge {
  static create(enabled: boolean = false): ImeActorController {
    return new ImeActorController(() => new NativeImeActorTransport(), enabled);
  }
}

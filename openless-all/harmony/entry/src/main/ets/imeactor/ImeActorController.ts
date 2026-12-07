// Pure, injectable lifecycle queue shared by the ArkTS facade and deterministic host tests.
// Text and responses are opaque JSON. Never log frames, replies, handle or configuration.
export interface ImeActorTransport {
  create(config: string): Promise<string>; // parsed canonical handle
  dispatch(handle: string, frame: string): Promise<string>;
  destroy(handle: string): Promise<string>;
}

function bytes(text: string): number {
  let count = 0;
  for (let i = 0; i < text.length; i++) {
    const c = text.charCodeAt(i);
    if (c < 0x80) count++;
    else if (c < 0x800) count += 2;
    else if (c >= 0xd800 && c <= 0xdbff && i + 1 < text.length &&
      text.charCodeAt(i + 1) >= 0xdc00 && text.charCodeAt(i + 1) <= 0xdfff) { count += 4; i++; }
    else count += 3;
  }
  return count;
}

export class ImeActorController {
  private state: string = 'new';
  private handle: string = '';
  private native: ImeActorTransport | undefined = undefined;
  private tail: Promise<void> = Promise.resolve();
  private pending: number = 0;
  private closing: Promise<string> | undefined = undefined;
  constructor(private factory: () => ImeActorTransport, private enabled: boolean = false) {}

  create(config: string): Promise<string> {
    if (!this.enabled) return Promise.reject(new Error('ime_actor_disabled'));
    if (this.state !== 'new') return Promise.reject(new Error('ime_actor_lifecycle'));
    if (bytes(config) > 256 || config.indexOf('\0') >= 0) return Promise.reject(new Error('ime_actor_config_limit'));
    this.state = 'opening';
    return this.enqueue(async () => {
      try {
        this.native = this.factory();
        const handle = await this.native.create(config);
        if (!/^[1-9][0-9]{0,19}$/.test(handle)) throw new Error('ime_actor_invalid_handle');
        this.handle = handle;
        if (this.state === 'opening') this.state = 'open';
        return handle;
      } catch (error) {
        if (this.state === 'opening') this.state = 'failed';
        throw error;
      }
    });
  }

  dispatchJson(frame: string): Promise<string> {
    if (!this.enabled) return Promise.reject(new Error('ime_actor_disabled'));
    if (this.state !== 'open' && this.state !== 'opening') return Promise.reject(new Error('ime_actor_lifecycle'));
    if (bytes(frame) > 16 * 1024 * 1024 || frame.indexOf('\0') >= 0) return Promise.reject(new Error('ime_actor_frame_limit'));
    return this.enqueue(async () => {
      if (!this.native || !this.handle) throw new Error('ime_actor_create_failed');
      return this.native.dispatch(this.handle, frame);
    });
  }

  // Terminal operation bypasses normal budget exactly once: always room to clean up.
  destroy(): Promise<string> {
    if (this.closing) return this.closing;
    if (!this.enabled) return Promise.reject(new Error('ime_actor_disabled'));
    this.state = 'closing';
    this.closing = this.tail.then(async () => {
      try {
        const response = (!this.native || !this.handle) ? '{"ok":true}' : await this.native.destroy(this.handle);
        this.handle = ''; this.native = undefined; this.state = 'closed';
        return response;
      } catch (error) {
        // Keep handle ownership, prohibit dispatch, allow explicit cleanup retry.
        this.state = 'failed'; this.closing = undefined;
        throw error;
      }
    });
    this.tail = this.closing.then(() => {}, () => {});
    return this.closing;
  }

  private enqueue(action: () => Promise<string>): Promise<string> {
    if (this.pending >= 32) return Promise.reject(new Error('ime_actor_busy'));
    this.pending++;
    const task = this.tail.then(action);
    const settled = task.then((value: string) => { this.pending--; return value; },
      (error: Error) => { this.pending--; throw error; });
    this.tail = settled.then(() => {}, () => {});
    return settled;
  }
}

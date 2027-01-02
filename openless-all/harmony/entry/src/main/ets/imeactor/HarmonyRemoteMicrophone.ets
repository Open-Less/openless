import { audio } from '@kit.AudioKit';
import { common, abilityAccessCtrl } from '@kit.AbilityKit';
import { util } from '@kit.ArkTS';
import nativeHost from 'libopenless_harmony.so';

export interface RemotePairing { endpoint: string; pair_code: string; cert_sha256?: string; endpoints?: string[]; }
interface Request { action: string; epoch?: number; endpoint?: string; pair_code?: string; cert_sha256?: string; pcm?: string; }
interface State { state?: string; epoch?: number; recording?: boolean; }
interface Reply { ok: boolean; value: State; error?: string; }

/** Foreground native sender only. No VoiceClient, ASR, AI, or local editor path. */
export class HarmonyRemoteMicrophone {
  private epoch: number = 0;
  private generation: number = 0;
  private capturer?: audio.AudioCapturer;
  private pending: number = 0;
  private frames: Promise<void> = Promise.resolve();
  private timer: number = -1;
  private checking: boolean = false;
  private pairing?: Promise<State>;
  private phase: string = 'UNBOUND';
  private context: common.UIAbilityContext;
  private publish: (state: string) => void;
  constructor(context: common.UIAbilityContext, publish: (state: string) => void) { this.context = context; this.publish = publish; }
  current(): string { return this.phase; }
  private move(phase: string, detail: string = ''): void {
    this.phase = phase;
    this.publish(phase + (detail ? ' · ' + detail : ''));
  }
  private async call(args: Request): Promise<State> {
    const reply: Reply = JSON.parse(await nativeHost.invokeAsync('remote_microphone', JSON.stringify(args)));
    if (!reply.ok) throw new Error('remote_microphone_failed');
    return reply.value;
  }
  async pair(pairing: RemotePairing): Promise<void> {
    if (this.phase !== 'UNBOUND') return;
    const generation = ++this.generation;
    this.move('PAIRING');
    try {
      this.pairing = this.call({ action: 'pair', endpoint: pairing.endpoint, pair_code: pairing.pair_code, cert_sha256: pairing.cert_sha256 });
      await this.pairing;
      if (generation !== this.generation) return;
      this.pairing = undefined;
      this.move('BOUND');
      const connected = await this.call({ action: 'connect' });
      if (generation !== this.generation) return;
      this.epoch = connected.epoch || 0;
      const timer: number = setInterval(() => { if (timer === this.timer) this.heartbeat(); }, 5000);
      this.timer = timer;
      this.move('CONNECTED');
    } catch (_) {
      if (generation === this.generation) await this.revoke('认证失败，不发送音频');
    }
  }
  private async heartbeat(): Promise<void> {
    if (this.checking || (this.phase !== 'CONNECTED' && this.phase !== 'DISCONNECTED')) return;
    const generation = this.generation;
    this.checking = true;
    try {
      const state = await this.call({ action: 'status' });
      if (generation !== this.generation) return;
      this.epoch = state.epoch || 0;
      if (state.recording) {
        // A local enqueue failure may have left a server recording alive.
        await this.revoke('发送失败，已取消未完成的录音');
        return;
      }
      if (state.state === 'DISCONNECTED') {
        const connected = await this.call({ action: 'connect' });
        if (generation !== this.generation) return;
        this.epoch = connected.epoch || 0;
        this.move('CONNECTED', '已重连，请重新点击开始');
      } else {
        await this.call({ action: 'heartbeat', epoch: this.epoch });
        if (generation === this.generation && this.phase === 'DISCONNECTED') this.move('CONNECTED');
      }
    } catch (_) {
      if (generation === this.generation) this.move('DISCONNECTED', '已停止采音，重连不恢复录音');
    } finally { if (generation === this.generation) this.checking = false; }
  }
  async start(): Promise<void> {
    if (this.phase !== 'CONNECTED' || this.checking) return;
    const generation = ++this.generation;
    this.move('STARTING');
    try {
      const permission = await abilityAccessCtrl.createAtManager().requestPermissionsFromUser(this.context, ['ohos.permission.MICROPHONE']);
      if (generation !== this.generation) return;
      if (permission.authResults[0] !== abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) throw new Error('permission_denied');
      await this.call({ action: 'start', epoch: this.epoch });
      if (generation !== this.generation) return;
      const capturer = await audio.createAudioCapturer({
        streamInfo:{samplingRate:audio.AudioSamplingRate.SAMPLE_RATE_16000,channels:audio.AudioChannel.CHANNEL_1,sampleFormat:audio.AudioSampleFormat.SAMPLE_FORMAT_S16LE,encodingType:audio.AudioEncodingType.ENCODING_TYPE_RAW},
        capturerInfo:{source:audio.SourceType.SOURCE_TYPE_MIC, capturerFlags:0}
      });
      if (generation !== this.generation) { await capturer.release(); return; }
      this.capturer = capturer;
      capturer.on('readData', (buffer: ArrayBuffer) => { this.enqueue(buffer, generation); });
      await capturer.start();
      if (generation === this.generation) this.move('RECORDING', '正在向电脑发送16kHz PCM，手机不识别、不润色');
    } catch (_) {
      if (generation === this.generation) await this.revoke('麦克风或连接不可用，请重新配对');
    }
  }
  private enqueue(buffer: ArrayBuffer, generation: number): void {
    if (generation !== this.generation || (this.phase !== 'RECORDING' && this.phase !== 'STARTING')) return;
    const epoch = this.epoch;
    try {
      if (this.pending >= 24 || buffer.byteLength < 2 || buffer.byteLength > 65536 || buffer.byteLength % 2 !== 0) {
        throw new Error('invalid_pcm');
      }
      const pcm = new util.Base64Helper().encodeToStringSync(new Uint8Array(buffer));
      this.pending++;
      this.frames = this.frames.then(async () => {
        // STOPPING closes admission, not delivery. Only revocation invalidates accepted frames.
        if (generation === this.generation) await this.call({ action: 'pcm', epoch: epoch, pcm: pcm });
      }).catch(async () => {
        if (generation !== this.generation) return;
        const closed = ++this.generation;
        this.pending = 0;
        this.move('STOPPING');
        await this.releaseCapture();
        if (closed === this.generation) this.move('DISCONNECTED', '网络中断，已停止采音');
      }).finally(() => { if (generation === this.generation) this.pending--; });
    } catch (_) { this.revoke('发送队列或PCM异常，已取消采音'); }
  }
  private async releaseCapture(): Promise<void> {
    const capturer = this.capturer;
    this.capturer = undefined;
    if (!capturer) return;
    try { capturer.off('readData'); } catch (_) {}
    try { await capturer.stop(); } catch (_) {}
    try { await capturer.release(); } catch (_) {}
  }
  private async revoke(message: string): Promise<void> {
    if (this.phase === 'REVOKING' || this.phase === 'UNBOUND') return;
    this.generation++;
    this.move('REVOKING');
    if (this.timer >= 0) clearInterval(this.timer);
    this.timer = -1;
    this.checking = false;
    this.pending = 0;
    this.frames = Promise.resolve();
    const pairing = this.pairing;
    this.pairing = undefined;
    const release = this.releaseCapture();
    // Interrupt native I/O immediately; never wait on a queued frame or ASR.
    try {
      const revoked = await this.call({ action: 'unbind' });
      // Worker scheduling can deliver an already submitted pair *after* unbind.
      // Keep pairing closed until it settles and revoke only a newer binding.
      if (pairing) {
        const late = await pairing.catch((): State => ({ epoch: 0 }));
        if ((late.epoch || 0) > (revoked.epoch || 0)) await this.call({ action: 'unbind' });
      }
      await release;
      this.move('UNBOUND', message);
    } catch (_) {
      await release;
      this.move('REVOKE_FAILED', '解绑失败，请重试');
    }
  }
  async stop(unbind: boolean): Promise<void> {
    if (unbind) { await this.revoke('录音、连接和内存凭据已撤销'); return; }
    if (this.phase !== 'RECORDING') return;
    const generation = this.generation;
    this.move('STOPPING');
    await this.releaseCapture();
    if (generation !== this.generation) return;
    await this.frames;
    if (generation !== this.generation) return;
    try {
      await this.call({ action: 'stop', epoch: this.epoch });
      if (generation === this.generation) this.move('CONNECTED', '电脑正在识别并上屏');
    } catch (_) {
      if (generation === this.generation) await this.revoke('结束失败，请检查电脑');
    }
  }
}

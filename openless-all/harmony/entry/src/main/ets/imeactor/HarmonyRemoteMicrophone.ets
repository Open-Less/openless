import { audio } from '@kit.AudioKit';
import { common, abilityAccessCtrl } from '@kit.AbilityKit';
import { util } from '@kit.ArkTS';
import nativeHost from 'libopenless_harmony.so';

export interface RemotePairing { endpoint: string; pair_code: string; cert_sha256?: string; }
interface Request { action: string; epoch?: number; endpoint?: string; pair_code?: string; cert_sha256?: string; pcm?: string; }
interface State { state?: string; epoch?: number; recording?: boolean; }
interface Reply { ok: boolean; value: State; error?: string; }

/** Foreground native sender only. No VoiceClient, ASR, AI, or local editor path. */
export class HarmonyRemoteMicrophone {
  private epoch: number = 0;
  private generation: number = 0;
  private capturer?: audio.AudioCapturer;
  private recording: boolean = false;
  private pending: number = 0;
  private frames: Promise<void> = Promise.resolve();
  private timer: number = -1;
  private busy: boolean = false;
  private bound: boolean = false;
  private context: common.UIAbilityContext;
  private publish: (state: string) => void;
  constructor(context: common.UIAbilityContext, publish: (state: string) => void) { this.context = context; this.publish = publish; }
  private async call(args: Request): Promise<State> {
    const reply: Reply = JSON.parse(await nativeHost.invokeAsync('remote_microphone', JSON.stringify(args)));
    if (!reply.ok) throw new Error('remote_microphone_failed');
    return reply.value;
  }
  async pair(pairing: RemotePairing): Promise<void> {
    const generation = ++this.generation;
    const value = await this.call({action:'pair', endpoint:pairing.endpoint, pair_code:pairing.pair_code, cert_sha256:pairing.cert_sha256});
    if (generation !== this.generation) { await this.call({action:'unbind'}); return; }
    this.epoch = value.epoch || 0;
    this.bound = true;
    this.publish('BOUND');
    await this.call({action:'connect'});
    this.publish('CONNECTED');
    if (this.timer < 0) this.timer = setInterval(() => { this.heartbeat(); }, 5000);
  }
  private async heartbeat(): Promise<void> {
    if (!this.bound || this.busy || this.recording) return;
    this.busy = true;
    try {
      const state = await this.call({action:'status'});
      this.epoch = state.epoch || 0;
      if (state.state === 'DISCONNECTED') {
        await this.call({action:'connect'});
        this.publish('CONNECTED · 已重连，请重新点击开始');
      } else { await this.call({action:'heartbeat',epoch:this.epoch}); }
    } catch (_) { this.publish('DISCONNECTED · 已停止采音，重连不恢复录音'); }
    finally { this.busy = false; }
  }
  async start(): Promise<void> {
    if (!this.bound || this.recording || this.busy) return;
    this.busy = true;
    const generation = ++this.generation;
    try {
      const permission = await abilityAccessCtrl.createAtManager().requestPermissionsFromUser(this.context, ['ohos.permission.MICROPHONE']);
      if (permission.authResults[0] !== abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) throw new Error('permission_denied');
      if (generation !== this.generation || !this.bound) return;
      await this.call({action:'start',epoch:this.epoch});
      if (generation !== this.generation || !this.bound) return;
      const capturer = await audio.createAudioCapturer({
        streamInfo:{samplingRate:audio.AudioSamplingRate.SAMPLE_RATE_16000,channels:audio.AudioChannel.CHANNEL_1,sampleFormat:audio.AudioSampleFormat.SAMPLE_FORMAT_S16LE,encodingType:audio.AudioEncodingType.ENCODING_TYPE_RAW},
        capturerInfo:{source:audio.SourceType.SOURCE_TYPE_MIC, capturerFlags:0}
      });
      if (generation !== this.generation || !this.bound) { await capturer.release(); return; }
      this.capturer = capturer;
      this.recording = true;
      const epoch = this.epoch;
      capturer.on('readData', (buffer: ArrayBuffer) => {
        if (!this.recording || generation !== this.generation) return;
        if (this.pending >= 24 || buffer.byteLength < 2 || buffer.byteLength > 65536 || buffer.byteLength % 2 !== 0) {
          this.stop(true).catch(() => {}); this.publish('UNBOUND · 发送队列或PCM异常，已取消采音'); return;
        }
        this.pending++;
        const pcm = new util.Base64Helper().encodeToStringSync(new Uint8Array(buffer));
        this.frames = this.frames.then(async () => {
          if (this.recording && generation === this.generation) await this.call({action:'pcm',epoch:epoch,pcm:pcm});
        }).catch(() => { this.stop(false).catch(() => {}); this.publish('DISCONNECTED · 网络中断，已停止采音'); }).finally(() => { this.pending--; });
      });
      await capturer.start();
      this.publish('CONNECTED · 正在向电脑发送16kHz PCM，手机不识别、不润色');
    } catch (_) {
      await this.releaseCapture();
      // Fail closed: even a platform capture-creation failure cancels the server session.
      await this.call({action:'unbind'}).catch(() => {});
      this.bound = false; this.publish('UNBOUND · 麦克风或连接不可用，请重新配对');
    } finally { this.busy = false; }
  }
  private async releaseCapture(): Promise<void> {
    this.recording = false; this.generation++;
    const capturer = this.capturer; this.capturer = undefined;
    if (capturer) {
      try { capturer.off('readData'); await capturer.stop(); } catch (_) {}
      await capturer.release();
    }
  }
  async stop(unbind: boolean): Promise<void> {
    if (unbind) { this.bound = false; if (this.timer >= 0) clearInterval(this.timer); this.timer = -1; }
    const release = this.releaseCapture();
    // Revoke the native channel concurrently with in-flight frame/finalization
    // calls; never queue unbind behind their network response.
    if (unbind) await this.call({action:'unbind'});
    await release;
    await this.frames;
    if (!unbind) await this.call({action:'stop',epoch:this.epoch});
    this.publish(unbind?'UNBOUND · 录音、连接和内存凭据已撤销':'CONNECTED · 电脑正在识别并上屏');
  }
}

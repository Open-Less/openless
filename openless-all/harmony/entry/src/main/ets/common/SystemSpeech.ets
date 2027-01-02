import { abilityAccessCtrl, common } from '@kit.AbilityKit';
import { speechRecognizer } from '@kit.CoreSpeechKit';
import { Store } from './Store';

export interface SystemSpeechSnapshot {
  supported: boolean;
  phase: string;
  text: string;
  error: string;
}

/** Native offline recognizer shared by dictation and the independent trial.
 * This is an OS service, not a downloadable Rust ASR model.
 * Official contract (online: 1 means offline; recognitionMode: 0 captures audio):
 * https://developer.huawei.com/consumer/cn/doc/doccenter-references/api/hms-ai-speechrecognizer
 * No transcript is logged or uploaded here; the caller owns final-text delivery.
 */
export class SystemSpeech {
  private static createEngine(): Promise<speechRecognizer.SpeechRecognitionEngine> {
    const params: speechRecognizer.CreateEngineParams = {
      language: 'zh-CN', online: 1, extraParams: { locate: 'CN', recognizerMode: 'short' }
    };
    return speechRecognizer.createEngine(params);
  }

  // Probe the same engine without starting capture or requesting permission.
  static async checkReady(): Promise<boolean> {
    try {
      const engine = await SystemSpeech.createEngine();
      engine.shutdown();
      return true;
    } catch (_) {
      return false;
    }
  }

  private engine: speechRecognizer.SpeechRecognitionEngine | undefined = undefined;
  private generation: number = 0;
  private sessionId: string = '';
  private deadline: number = -1;
  private disposed: boolean = false;
  private ownsMicrophone: boolean = false;
  private phase: string = 'idle';
  private text: string = '';
  private error: string = '';
  private supported: boolean = SystemSpeech.available();
  private onChange: (snapshot: SystemSpeechSnapshot) => void;
  private completion: string | undefined = undefined;
  private dictation: boolean = false;
  private keyboard: boolean = false;
  private externalPcm: boolean = false;
  // The offline short recognizer ends an utterance on silence. One keyboard
  // take can span many utterances without releasing the AudioCapturer.
  private prefix: string = '';
  private segment: number = 0;
  private transition: string = ''; // draining, between, restarting
  private pending: Uint8Array[] = [];
  private takeTimer: number = -1;

  constructor(onChange: (snapshot: SystemSpeechSnapshot) => void, dictation: boolean = false, keyboard: boolean = false) {
    this.onChange = onChange;
    this.dictation = dictation;
    this.keyboard = keyboard;
  }

  static available(): boolean {
    try {
      return canIUse('SystemCapability.AI.SpeechRecognizer');
    } catch (error) {
      return false;
    }
  }

  snapshot(): SystemSpeechSnapshot {
    return { supported: this.supported, phase: this.phase, text: this.text, error: this.error };
  }

  /** Destructive read: natural completion and manual stop share one result. */
  takeCompletion(): string | undefined {
    const text = this.completion;
    this.completion = undefined;
    return text;
  }

  private publish(): void {
    if (!this.disposed) this.onChange(this.snapshot());
  }

  private current(generation: number, sessionId: string): boolean {
    return !this.disposed && !!sessionId && generation === this.generation && sessionId === this.sessionId;
  }

  private mainBusy(): boolean {
    const phase: string = AppStorage.get<string>('dictPhase') ?? 'idle';
    return AppStorage.get<boolean>('microphoneMonitorBusy') === true ||
      (!this.dictation && (phase === 'starting' || phase === 'recording' || phase === 'processing' || phase === 'cancelling'));
  }

  private foreground(): boolean {
    return this.keyboard || AppStorage.get<boolean>('appForeground') !== false;
  }

  private clearDeadline(): void {
    if (this.deadline >= 0) {
      clearTimeout(this.deadline);
      this.deadline = -1;
    }
  }

  private audioLimitMs(): number {
    return this.externalPcm ? 60000 : 20000;
  }

  private arm(generation: number, sessionId: string, delay: number, message: string): void {
    this.clearDeadline();
    this.deadline = setTimeout(() => {
      if (this.current(generation, sessionId)) this.fail(message);
    }, delay);
  }

  /** Invalidate callbacks before cancel/shutdown, which may synchronously call listeners. */
  private release(cancel: boolean): void {
    this.generation++;
    if (this.takeTimer >= 0) clearTimeout(this.takeTimer);
    this.takeTimer = -1;
    this.prefix = '';
    this.segment = 0;
    this.transition = '';
    this.pending = [];
    const sessionId: string = this.sessionId;
    this.sessionId = '';
    this.clearDeadline();
    const engine: speechRecognizer.SpeechRecognitionEngine | undefined = this.engine;
    this.engine = undefined;
    if (engine !== undefined) {
      if (cancel && sessionId.length > 0) {
        try { engine.cancel(sessionId); } catch (error) { /* shutdown still runs */ }
      }
      try { engine.shutdown(); } catch (error) { /* no sensitive diagnostic logging */ }
    }
    if (this.ownsMicrophone) {
      this.ownsMicrophone = false;
      Store.put<boolean>('systemSpeechBusy', false);
    }
  }

  private fail(message: string): void {
    this.release(true);
    this.phase = 'error';
    this.text = '';
    this.error = message;
    this.publish();
  }

  private errorText(code: number): string {
    if (code === 1002200012 || code === 201) return '未获得麦克风权限，请在系统设置允许后重试。';
    if (code === 1002200006) return '系统语音服务正忙，请结束其他录音后重试。';
    if (code === 1002200001) return '无法准备离线中文识别，设备可能缺少系统语音资源。';
    return '系统离线识别暂时不可用，请稍后重试（' + code.toString() + '）。';
  }

  private listen(engine: speechRecognizer.SpeechRecognitionEngine, sessionId: string): void {
    const startParams: speechRecognizer.StartParams = {
      sessionId: sessionId,
      audioInfo: { audioType: 'pcm', sampleRate: 16000, soundChannel: 1, sampleBit: 16 },
      extraParams: { recognitionMode: this.externalPcm ? 1 : 0, maxAudioDuration: this.audioLimitMs() }
    };
    engine.startListening(startParams);
  }

  private nextSegment(): void {
    if (!this.engine || this.transition !== 'between' || !this.pending.length) return;
    this.transition = 'restarting';
    this.segment++;
    this.sessionId = 'offline_' + Date.now().toString() + '_' + this.generation.toString() + '_' + this.segment.toString();
    this.arm(this.generation, this.sessionId, 10000, '继续离线识别超时，请重新录音。');
    try { this.listen(this.engine, this.sessionId); }
    catch (_) { this.fail('继续离线识别失败，请重新录音。'); }
  }

  private complete(): void {
    this.release(false);
    this.completion = this.text;
    this.phase = 'done';
    this.error = this.text.length > 0 ? '' : '没有识别到文字，请重新录音。';
    this.publish();
  }

  private listener(generation: number): speechRecognizer.RecognitionListener {
    const listener: speechRecognizer.RecognitionListener = {
      onStart: (id: string, message: string): void => {
        if (!this.current(generation, id)) return;
        if (this.transition === 'restarting') {
          this.clearDeadline();
          this.transition = '';
          while (this.pending.length && this.current(generation, id) && !this.transition) {
            const frame = this.pending.shift();
            if (frame) this.writeFrame(frame);
          }
          if (this.current(generation, id) && !this.transition && this.phase === 'finishing') this.finishSegment();
          return;
        }
        if (this.phase !== 'starting') return;
        this.phase = 'listening';
        if (this.externalPcm) {
          // End capture normally so a long take can still receive its final result.
          this.clearDeadline();
          // SpeechPcm caps the entire take at 3000 frames, not each utterance.
          this.takeTimer = setTimeout(() => {
            if (generation === this.generation && this.phase === 'listening') this.finish();
          }, this.audioLimitMs());
        } else {
          this.arm(generation, id, this.audioLimitMs() + 5000, '本次识别已超时，麦克风已释放，请重新开始。');
        }
        this.publish();
      },
      onEvent: (id: string, code: number, message: string): void => {
        if (!this.current(generation, id)) return;
        if (code === 3 && this.phase === 'listening' && !this.transition) {
          if (this.externalPcm) {
            this.transition = 'draining';
            this.arm(generation, id, 10000, '等待离线识别结果超时，请重新开始。');
            return;
          }
          this.phase = 'finishing';
          this.arm(generation, id, 10000, '等待离线识别结果超时，请重新开始。');
          this.publish();
        }
      },
      onResult: (id: string, result: speechRecognizer.SpeechRecognitionResult): void => {
        if (!this.current(generation, id)) return;
        this.text = this.prefix + result.result;
        this.publish();
      },
      onComplete: (id: string, message: string): void => {
        if (!this.current(generation, id)) return;
        if (this.externalPcm && (this.phase === 'listening' || this.pending.length > 0)) {
          this.clearDeadline();
          this.prefix = this.text;
          this.transition = 'between';
          this.sessionId = ''; // reject late results from the completed utterance
          this.nextSegment();
          return;
        }
        this.complete();
      },
      onError: (id: string, code: number, message: string): void => {
        if (this.current(generation, id)) this.fail(this.errorText(code));
      }
    };
    return listener;
  }

  // Bind once after onStart. A delayed audio callback must never feed a later take.
  pcmWriter(): ((frame: Uint8Array) => boolean) | undefined {
    if (!this.externalPcm || this.phase !== 'listening' || !this.engine) return undefined;
    const generation = this.generation;
    const engine = this.engine;
    return (frame: Uint8Array): boolean => {
      if (generation !== this.generation || this.phase !== 'listening' || this.engine !== engine) return false;
      if (frame.byteLength !== 640 && frame.byteLength !== 1280) {
        this.fail('音频帧长度不正确，请重新录音。');
        return false;
      }
      if (this.transition) {
        // At most ~2 s of 20 ms frames; never silently drop a resumed word.
        if (this.pending.length >= 100) {
          this.fail('系统听写响应过慢，请重新录音。');
          return false;
        }
        this.pending.push(frame.slice());
        this.nextSegment();
      } else {
        this.writeFrame(frame);
      }
      return this.generation === generation && this.phase === 'listening';
    };
  }

  private writeFrame(frame: Uint8Array): void {
    if (!this.engine) return;
    const id = this.sessionId;
    try { this.engine.writeAudio(id, frame); }
    catch (_) { if (id === this.sessionId) this.fail('系统听写未能接收音频，请重新录音。'); }
  }

  /** The only permission entry point: invoked explicitly by the trial start button. */
  async start(context: common.Context, externalPcm: boolean = false): Promise<void> {
    if (this.disposed || this.ownsMicrophone) return;
    if (!this.supported) {
      this.fail('这台设备未提供系统离线中文识别能力，不会切换到云端。');
      return;
    }
    if (!this.foreground() || this.mainBusy() || AppStorage.get<boolean>('systemSpeechBusy') === true) {
      this.fail('请先结束其他听写，并在前台打开本页后重试。');
      return;
    }
    this.completion = undefined;
    this.externalPcm = this.keyboard && externalPcm;
    const generation: number = ++this.generation;
    const sessionId: string = 'offline_' + Date.now().toString() + '_' + generation.toString();
    this.sessionId = sessionId;
    this.phase = 'starting';
    this.text = '';
    this.error = '';
    this.ownsMicrophone = true;
    Store.put<boolean>('systemSpeechBusy', true);
    this.arm(generation, sessionId, 30000, '准备语音超时，请确认麦克风权限后重试。');
    this.publish();
    try {
      const manager: abilityAccessCtrl.AtManager = abilityAccessCtrl.createAtManager();
      const token: number = context.applicationInfo.accessTokenId;
      let granted: boolean = manager.checkAccessTokenSync(token, 'ohos.permission.MICROPHONE') ===
        abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
      if (!granted && !this.keyboard) {
        const response = await manager.requestPermissionsFromUser(context as common.UIAbilityContext, ['ohos.permission.MICROPHONE']);
        granted = response.authResults.length > 0 &&
          response.authResults[0] === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
      }
      if (!this.current(generation, sessionId)) return;
      if (!granted) {
        this.fail('未获得麦克风权限，请在系统设置允许后重试。');
        return;
      }
      if (!this.foreground() || this.mainBusy()) {
        this.fail('其他听写已启动或页面不在前台，本次试用已取消。');
        return;
      }
      this.arm(generation, sessionId, 10000, '准备离线识别超时，设备可能缺少系统语音资源。');
      const engine: speechRecognizer.SpeechRecognitionEngine = await SystemSpeech.createEngine();
      if (!this.current(generation, sessionId)) {
        try { engine.shutdown(); } catch (error) { /* late creation must not acquire audio */ }
        return;
      }
      this.engine = engine;
      if (!this.foreground() || this.mainBusy()) {
        this.fail('其他听写已启动或页面不在前台，本次试用已取消。');
        return;
      }
      engine.setListener(this.listener(generation));
      this.listen(engine, sessionId);
    } catch (error) {
      if (this.current(generation, sessionId)) {
        this.fail('鸿蒙系统语音不可用，请检查设备支持情况、语音资源及权限，或切换到自定义语音 API。');
      }
    }
  }

  finish(): void {
    // startListening returns before onStart. Do not lose a keyboard release in that gap.
    if (this.keyboard && this.phase === 'starting') {
      this.fail('麦克风尚未就绪，请按住至开始录音');
      return;
    }
    if (this.phase !== 'listening' || this.engine === undefined) return;
    this.phase = 'finishing';
    this.publish();
    if (this.transition === 'between') { this.complete(); return; }
    // A draining utterance already has a deadline. Replay any captured tail
    // before asking the final utterance to finish.
    if (!this.transition) this.finishSegment();
  }

  private finishSegment(): void {
    if (!this.engine) return;
    this.arm(this.generation, this.sessionId, 10000, '等待离线识别结果超时，麦克风已释放。');
    try { this.engine.finish(this.sessionId); } catch (error) { this.fail('结束识别失败，请重新试用。'); }
  }

  cancel(): void {
    this.completion = undefined;
    this.release(true);
    this.phase = 'idle';
    this.text = '';
    this.error = '';
    this.publish();
  }

  dispose(): void {
    this.completion = undefined;
    this.disposed = true;
    this.release(true);
    this.onChange = (snapshot: SystemSpeechSnapshot): void => {};
  }
}

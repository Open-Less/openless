import { abilityAccessCtrl, common } from '@kit.AbilityKit';
import { audio } from '@kit.AudioKit';
import { inputMethodEngine } from '@kit.IMEKit';
import nativeHost from 'libopenless_harmony.so';
import { restoreHarmonyCredentials } from '../CredentialVault';
import { restoreVoiceConfiguration } from '../VoiceConfiguration';
import { ImeSpeechDraft, SpeechFrame, SpeechWord } from '../imeactor/ImeSpeechDraft';
import { SystemSpeech, SystemSpeechSnapshot } from '../common/SystemSpeech';
import { usesSystemDictation } from '../common/DictationRoute';

interface NativeReply { ok: boolean; error?: string; }
export interface RecordingStyle { id: string; name: string; }
interface StyleReply extends NativeReply { value: RecordingStyle[]; }
interface StartReply extends NativeReply { value: string; }
export interface VoiceResult { rawText: string; polishedText: string; wordAlternatives?:SpeechWord[]; }
interface StopReply extends NativeReply { value: VoiceResult; }
interface VoiceSettings { microphoneDeviceName: string; harmonySystemSpeechEnabled?: boolean; }
interface SettingsReply extends NativeReply { value: VoiceSettings; }
interface CredentialStatus { pipelineMode: string; asrConfigured: boolean; omniConfigured: boolean; }
interface CredentialReply extends NativeReply { value: CredentialStatus; }

class VoiceRun {
  session: string = '';
  allowed: () => boolean = ():boolean => true;
  capturer?: audio.AudioCapturer;
  cancelled: boolean = false;
  accepting: boolean = false;
  pendingBytes: number = 0;
  delivery: Promise<void> = Promise.resolve();
  startup: Promise<void> = Promise.resolve();
  failure: string = '';
  stage: string = 'permission';
  speech: ImeSpeechDraft | undefined = undefined;
  systemSpeech?: SystemSpeech;
  systemResult: Promise<VoiceResult> = Promise.resolve<VoiceResult>({ rawText: '', polishedText: '' });
  resolveSystem?: (result: VoiceResult) => void;
  rejectSystem?: (error: Error) => void;
}

function requireSuccess(wire: string): void {
  const reply: NativeReply = JSON.parse(wire);
  if (!reply.ok) throw new Error(reply.error || '语音后端调用失败');
}

export class VoiceClient {
  private readonly fromKeyboard: boolean;
  constructor(fromKeyboard: boolean = false) { this.fromKeyboard = fromKeyboard; }
  private run?: VoiceRun;
  private cleanup: Promise<void> = Promise.resolve();
  private retainedSpeech: ImeSpeechDraft | undefined = undefined;
  chooseWord(revision:string,word:number,alternative:number):void{const speech=this.run?.speech||this.retainedSpeech;speech?.chooseWord(revision,word,alternative).catch(()=>{});}
  revokeDraft(): void { this.run?.speech?.revoke();this.retainedSpeech?.revoke(); }

  async setPolishMode(context: common.Context, mode: string): Promise<void> {
    requireSuccess(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless'));
    if (this.fromKeyboard) await restoreVoiceConfiguration();
    requireSuccess(await nativeHost.invokeAsync('set_default_polish_mode', JSON.stringify({ mode: mode })));
  }

  async start(context: common.Context, level: (value: number) => void,
    failed: (message: string) => void, preview?: (frame: SpeechFrame) => void,
    generation: number = 1, allowed: () => boolean = ():boolean => true): Promise<void> {
    if (this.run) throw new Error('录音尚未结束');
    this.retainedSpeech?.close();this.retainedSpeech=undefined;
    const run = new VoiceRun();
    run.allowed=allowed;
    this.admit(run);
    if (preview) run.speech = new ImeSpeechDraft(
      (op: string, handle: string, payload: string): Promise<string> => nativeHost.imeActorLiveCall(op,handle,payload),
      (op: string, payload: string): Promise<string> => {this.admit(run);return nativeHost.invokeAsync(op,payload);},
      (frame:SpeechFrame):void => {if(run.allowed())preview(frame);});
    this.run = run;
    run.startup = this.begin(run, context, level, failed, generation);
    try { await run.startup; } catch (error) {
      console.warn('[OpenLess Voice] startup failed stage=' + run.stage);
      if (this.run === run) this.run = undefined;
      try { await this.dispose(run, true); } finally { throw new Error((error as Error).message); }
    }
  }

  private admit(run:VoiceRun):void {
    if(!run.allowed())throw new Error('当前字段不允许语音');
    if(this.fromKeyboard){
      try{if(inputMethodEngine.getInputMethodAbility().getSecurityMode()!==inputMethodEngine.SecurityMode.FULL)throw new Error('私密模式');}
      catch(_){throw new Error('当前安全模式不允许语音');}
    }
  }
  private check(run: VoiceRun): void {
    this.admit(run);
    if (run.cancelled || this.run !== run) throw new Error('录音已取消');
  }

  private async begin(run: VoiceRun, context: common.Context,
    level: (value: number) => void, failed: (message: string) => void, generation: number): Promise<void> {
    await this.cleanup;
    this.check(run);
    const token = context.applicationInfo.accessTokenId;
    if (token === undefined || abilityAccessCtrl.createAtManager().checkAccessTokenSync(token,
      'ohos.permission.MICROPHONE') !== abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) {
      throw new Error('请打开 OpenLess 设置，在权限与数据中授权麦克风');
    }
    run.stage = 'backend_init';
    requireSuccess(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless'));
    console.info('[OpenLess Voice] backend dataDir=' + context.filesDir + '/openless');
    run.stage = 'configuration_restore';
    if (this.fromKeyboard) await restoreVoiceConfiguration();
    this.check(run);
    run.stage = 'backend_reload';
    requireSuccess(await nativeHost.invokeAsync('__reload_voice_backend', '{}'));
    this.check(run);
    run.stage = 'credential_restore';
    const restored = await restoreHarmonyCredentials();
    this.check(run);
    run.stage = 'credential_status';
    const status: CredentialReply = JSON.parse(await nativeHost.invokeAsync('get_credentials', '{}'));
    if (status.ok) {
      console.info('[OpenLess Voice] restored=' + restored + ' mode=' + status.value.pipelineMode +
        ' asrConfigured=' + status.value.asrConfigured + ' omniConfigured=' + status.value.omniConfigured);
    } else { console.warn('[OpenLess Voice] credential status unavailable'); }
    run.stage = 'settings';
    const settings: SettingsReply = JSON.parse(await nativeHost.invokeAsync('get_settings', '{}'));
    if (!settings.ok) throw new Error(settings.error || '麦克风设置读取失败');
    if (!status.ok) throw new Error('无法读取听写路由');
    if (usesSystemDictation(settings.value.harmonySystemSpeechEnabled, status.value.pipelineMode)) {
      // The system recognizer owns audio. Never start a Core/cloud ASR session.
      run.speech?.close(); run.speech = undefined;
      run.systemResult = new Promise<VoiceResult>((resolve, reject) => { run.resolveSystem = resolve; run.rejectSystem = reject; });
      run.systemResult.catch(() => {});
      run.systemSpeech = new SystemSpeech((snapshot: SystemSpeechSnapshot) => {
        try { this.check(run); } catch (_) { run.systemSpeech?.dispose(); run.rejectSystem?.(new Error('录音已取消')); return; }
        if (snapshot.phase === 'done') {
          const text = run.systemSpeech?.takeCompletion();
          if (text !== undefined) this.completeSystem(run, text);
        }
        if (snapshot.phase === 'error') {
          run.failure = snapshot.error; run.rejectSystem?.(new Error(snapshot.error)); failed(snapshot.error);
        }
      }, true, this.fromKeyboard);
      await run.systemSpeech.start(context);
      this.check(run);
      if (run.failure) throw new Error(run.failure);
      return;
    }
    // Harmony AudioCapturer follows the system default route. Ignore legacy
    // per-app device names: a disconnected saved device must not block recording.
    this.check(run);
    run.stage = 'session_start';
    if (run.speech) await run.speech.start(generation);
    this.check(run);
    const reply: StartReply = JSON.parse(await nativeHost.invokeAsync('start_dictation', JSON.stringify({streaming: run.speech !== undefined})));
    if (!reply.ok) throw new Error(reply.error || '请在设置中配置可用的语音识别渠道');
    run.session = reply.value;
    if (run.speech) await run.speech.bind(run.session);
    this.check(run);
    run.stage = 'capturer_create';
    const capturer = await audio.createAudioCapturer({
      streamInfo: { samplingRate: audio.AudioSamplingRate.SAMPLE_RATE_16000,
        channels: audio.AudioChannel.CHANNEL_1, sampleFormat: audio.AudioSampleFormat.SAMPLE_FORMAT_S16LE,
        encodingType: audio.AudioEncodingType.ENCODING_TYPE_RAW },
      capturerInfo: { source: audio.SourceType.SOURCE_TYPE_MIC, capturerFlags: 0 }
    });
    run.capturer = capturer;
    this.check(run);
    run.accepting = true;
    capturer.on('readData', (buffer: ArrayBuffer) => {
      if (!run.accepting || run.cancelled) return;
      try{this.check(run);}catch(_){this.cancel().catch(()=>{});return;}
      if (buffer.byteLength % 2 !== 0 || run.pendingBytes + buffer.byteLength > 65536) {
        run.failure = '音频传输未能及时完成，请重新录音';
        run.accepting = false;
        failed(run.failure);
        this.cancel().catch(() => {});
        return;
      }
      const samples = new Int16Array(buffer);
      let sum = 0;
      for (let i = 0; i < samples.length; i++) sum += samples[i] * samples[i];
      level(samples.length ? Math.min(1, Math.sqrt(sum / samples.length) / 8192) : 0);
      for (let offset = 0; offset < buffer.byteLength; offset += 32768) {
        const frame = buffer.slice(offset, Math.min(offset + 32768, buffer.byteLength));
        run.pendingBytes += frame.byteLength;
        run.delivery = run.delivery.then(async (): Promise<void> => {
          if (!run.cancelled && !run.failure) {this.check(run);requireSuccess(await nativeHost.feedPcm(run.session, frame));}
        }).catch(() => {
          if (!run.cancelled && !run.failure) {
            run.failure = '音频传输失败，请重新录音';
            failed(run.failure);
            this.cancel().catch(() => {});
          }
        }).then(() => { run.pendingBytes -= frame.byteLength; });
      }
    });
    run.stage = 'capturer_start';
    await capturer.start();
    this.check(run);
    run.stage = 'recording';
    console.info('[OpenLess Voice] recording started');
  }

  private async completeSystem(run: VoiceRun, text: string): Promise<void> {
    try {
      this.check(run);
      const reply: StopReply = JSON.parse(await nativeHost.invokeAsync('complete_external_transcription', JSON.stringify({ text: text })));
      this.check(run);
      if (!reply.ok) throw new Error(reply.error || '系统听写后处理失败');
      run.resolveSystem?.(reply.value);
    } catch (error) {
      run.failure = (error as Error).message;
      run.rejectSystem?.(new Error(run.failure));
    }
  }

  private async release(run: VoiceRun): Promise<void> {
    const capturer = run.capturer;
    run.capturer = undefined;
    if (capturer) {
      try { if (capturer.state === audio.AudioState.STATE_RUNNING) await capturer.stop(); } finally {
        run.accepting = false;
        try { capturer.off('readData'); } finally { await capturer.release(); }
      }
    }
    run.accepting = false;
  }

  private async dispose(run: VoiceRun, cancel: boolean, keepSpeech: boolean = false): Promise<void> {
    if (run.systemSpeech !== undefined && cancel) {
      run.systemSpeech.dispose(); run.rejectSystem?.(new Error('录音已取消'));
    }
    try { await this.release(run); } finally {
      await run.delivery;
      if (cancel && !keepSpeech) run.speech?.close();
      if (cancel && run.session) {
        requireSuccess(await nativeHost.invokeAsync('cancel_dictation', JSON.stringify({session: run.session})));
      }
    }
  }

  async recordingStyles(): Promise<RecordingStyle[]> {
    const run = this.run;
    if (!run?.session) return [];
    const result: StyleReply = JSON.parse(await nativeHost.invokeAsync('ime_recording_styles', JSON.stringify({ session: run.session })));
    return this.run === run && result.ok ? result.value : [];
  }

  async stop(intent: string = '', choice: string = ''): Promise<VoiceResult> {
    const run = this.run;
    if (!run) throw new Error('录音已结束');
    try {
      await run.startup;
      this.check(run);
      if (run.systemSpeech !== undefined) {
        run.systemSpeech.finish();
        const result = await run.systemResult;
        this.check(run);
        run.systemSpeech.dispose();
        // complete_external_transcription already applied the configured Core polisher.
        if (intent === 'translate' || choice) throw new Error('系统听写不支持指定翻译或风格，请切换语音渠道');
        return result;
      }
      await this.dispose(run, false);
      this.check(run);
      if (run.failure) throw new Error(run.failure);
      // Stop capturing before any picker IPC, but apply the selection before Core finalizes.
      if (choice) {
        requireSuccess(await nativeHost.invokeAsync('ime_recording_choice', JSON.stringify({ session: run.session,
          language: intent === 'translate' ? choice : undefined, style: intent === 'polish' ? choice : undefined })));
        this.check(run);
      }
      const reply: StopReply = JSON.parse(await nativeHost.invokeAsync('stop_dictation', JSON.stringify({session: run.session, streaming: run.speech !== undefined,
        translate: intent ? intent === 'translate' : undefined})));
      this.check(run);
      if (!reply.ok) throw new Error(reply.error || '识别失败，请检查渠道设置');
      if (intent) {
        run.speech?.close();
        if (!reply.value.polishedText && intent !== 'default') throw new Error('未获得处理结果，请检查润色或翻译设置');
        return reply.value;
      }
      if (run.speech) {
        if (reply.value.rawText.length > 4096) {
          run.speech.close();
          return { rawText: reply.value.rawText, polishedText: '' };
        }
        const frame = await run.speech.finalText(reply.value.rawText,reply.value.wordAlternatives||[]);
        this.check(run);
        this.retainedSpeech = run.speech;
        return { rawText: reply.value.rawText, polishedText: frame.target };
      }
      return reply.value;
    } catch (error) {
      if (!intent && run.speech && !run.cancelled && this.run === run) {
        try {
          await this.dispose(run, true, true);
          this.check(run);
          const frame = await run.speech.finalText(''); // Preserve last valid partial on ASR failure.
          this.check(run);
          this.retainedSpeech = run.speech;
          return { rawText: '', polishedText: frame.target };
        } catch (_) { /* Cancel/cleanup errors never permit an editor write. */ }
      }
      try { if (!run.cancelled) await this.dispose(run, true); }
      finally { throw new Error((error as Error).message); }
    } finally { if (this.run === run) this.run = undefined; }
  }

  async cancel(): Promise<void> {
    this.retainedSpeech?.close();this.retainedSpeech=undefined;
    const run = this.run;
    if (!run) return;
    run.cancelled = true;
    run.accepting = false;
    this.run = undefined;
    const cleanup = run.startup.catch(() => {}).then(async (): Promise<void> => { await this.dispose(run, true); });
    this.cleanup = cleanup.catch(() => {});
    await cleanup;
  }
}

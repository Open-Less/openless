import { abilityAccessCtrl, common } from '@kit.AbilityKit';
import { audio } from '@kit.AudioKit';
import { inputMethodEngine } from '@kit.IMEKit';
import nativeHost from 'libopenless_harmony.so';
import { restoreHarmonyCredentials } from '../CredentialVault';
import { restoreVoiceConfiguration } from '../VoiceConfiguration';
import { ImeSpeechDraft, SpeechFrame, SpeechWord } from '../imeactor/ImeSpeechDraft';
import { SystemSpeech, SystemSpeechSnapshot } from '../common/SystemSpeech';
import { SpeechPcm } from '../common/SpeechPcm';
import { usesSystemDictation } from '../common/DictationRoute';

interface NativeReply { ok: boolean; error?: string; }
export interface RecordingStyle { id: string; name: string; revision?: string; }
interface TakeCatalog { packs: RecordingStyle[]; truncated: boolean; }
interface TakeCatalogReply extends NativeReply { value: TakeCatalog; }
interface StyleReply extends NativeReply { value: RecordingStyle[]; }
interface StartReply extends NativeReply { value: string; }
interface TextChoiceReply extends NativeReply { value: string; }
export interface VoiceResult { rawText: string; polishedText: string; choiceFailed?: boolean; reviewRaw?: boolean; tooLong?: boolean; wordAlternatives?:SpeechWord[]; }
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
  preview?: ImeSpeechDraft;
  previewClosed: boolean = false;
  systemSpeech?: SystemSpeech;
  buffered: ArrayBuffer[] = [];
  consume?: (buffer: ArrayBuffer) => void;
  ended: boolean = false;
  releasing?: Promise<void>;
  ready?: () => void;
  firstFrameTimer: number = -1;
  closing?: Promise<void>;
  inputClosed: boolean = false;
  localFrameSent: boolean = false;
  coreFrameSent: boolean = false;
  pcm?: SpeechPcm;
  sendLocal?: (frame: Uint8Array, level: number) => void;
  systemResult: Promise<string> = Promise.resolve('');
  systemPost?: Promise<VoiceResult>;
  resolveSystem?: (text: string) => void;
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
  revokeDraft(): void {
    if (this.run) this.closePreview(this.run);
    this.run?.speech?.revoke();this.retainedSpeech?.revoke();
  }

  private closePreview(run: VoiceRun): void {
    run.previewClosed = true;
    run.preview?.close();
    run.preview = undefined;
  }

  // Only bind and poll. Core applies TranscriptDelta offsets for this session;
  // never put this observer in run.speech (which changes start/stop policy).
  private async observe(run: VoiceRun, generation: number, partial: (text: string) => void): Promise<void> {
    let last = '';
    const current = (): boolean => {
      if (run.previewClosed) return false;
      try { this.check(run); return true; } catch (_) { this.closePreview(run); return false; }
    };
    try {
      const observer = new ImeSpeechDraft(
        (op: string, handle: string, payload: string): Promise<string> => nativeHost.imeActorLiveCall(op, handle, payload),
        (op: string, payload: string): Promise<string> => {
          if (!current()) throw new Error('preview closed');
          return nativeHost.invokeAsync(op, payload);
        },
        (frame: SpeechFrame): void => {
          if (!current()) return;
          if (frame.revoked) { this.closePreview(run); return; }
          if (frame.text !== last) { last = frame.text; partial(last); }
        });
      run.preview = observer;
      await observer.start(generation);
      if (current()) await observer.bind(run.session);
    } catch (_) { this.closePreview(run); }
  }

  async setPolishMode(context: common.Context, mode: string): Promise<void> {
    requireSuccess(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless'));
    if (this.fromKeyboard) await restoreVoiceConfiguration();
    requireSuccess(await nativeHost.invokeAsync('set_default_polish_mode', JSON.stringify({ mode: mode })));
  }

  async start(context: common.Context, level: (value: number) => void,
    failed: (message: string) => void, preview?: (frame: SpeechFrame) => void,
    generation: number = 1, allowed: () => boolean = ():boolean => true,
    systemPreview?: (text: string, ended: boolean) => void, partial?: (text: string) => void): Promise<void> {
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
    run.startup = this.begin(run, context, level, failed, generation, systemPreview, partial);
    try { await run.startup; } catch (error) {
      console.warn('[OpenLess Voice] startup failed stage=' + run.stage);
      // cancel() already owns cleanup after startup settles.
      if (run.cancelled) throw new Error((error as Error).message);
      if (this.run === run) this.run = undefined;
      try { await this.dispose(run, true); } finally { throw new Error((error as Error).message); }
    }
  }

  private abortCapture(run: VoiceRun, failed: (message: string) => void, message: string): void {
    // Late frames from an old take must not dismiss a newer recording.
    if (this.run !== run || run.cancelled || run.failure) return;
    run.failure = message;
    this.cancel().catch(() => {});
    failed(message);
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

  private checkBeforeRoute(run: VoiceRun): void {
    this.check(run);
    // Before bindInput, even a partial PCM frame is still in buffered.
    if (this.fromKeyboard && run.ended && run.buffered.length === 0) {
      throw new Error('尚未收到音频，请按住至开始录音');
    }
  }

  private async begin(run: VoiceRun, context: common.Context,
    level: (value: number) => void, failed: (message: string) => void, generation: number,
    systemPreview?: (text: string, ended: boolean) => void, partial?: (text: string) => void): Promise<void> {
    await this.cleanup;
    this.checkBeforeRoute(run);
    const token = context.applicationInfo.accessTokenId;
    if (token === undefined || abilityAccessCtrl.createAtManager().checkAccessTokenSync(token,
      'ohos.permission.MICROPHONE') !== abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED) {
      throw new Error('请打开 OpenLess 设置，在权限与数据中授权麦克风');
    }
    // Begin only after field, FULL mode and microphone grants. Route is not known yet.
    if (this.fromKeyboard) await this.capture(run, level, failed);
    this.checkBeforeRoute(run);
    run.stage = 'backend_init';
    requireSuccess(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless'));
    console.info('[OpenLess Voice] backend dataDir=' + context.filesDir + '/openless');
    run.stage = 'configuration_restore';
    if (this.fromKeyboard) await restoreVoiceConfiguration();
    this.checkBeforeRoute(run);
    run.stage = 'backend_reload';
    requireSuccess(await nativeHost.invokeAsync('__reload_voice_backend', '{}'));
    this.checkBeforeRoute(run);
    run.stage = 'credential_restore';
    const restored = await restoreHarmonyCredentials();
    this.checkBeforeRoute(run);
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
    this.checkBeforeRoute(run);
    if (usesSystemDictation(settings.value.harmonySystemSpeechEnabled, status.value.pipelineMode)) {
      // Keyboard feeds one local mic into offline ASR. Never start a cloud ASR session.
      run.speech?.close(); run.speech = undefined;
      run.systemResult = new Promise<string>((resolve, reject) => { run.resolveSystem = resolve; run.rejectSystem = reject; });
      run.systemResult.catch(() => {});
      const listening = new Promise<void>((resolve) => { run.ready = resolve; });
      run.systemSpeech = new SystemSpeech((snapshot: SystemSpeechSnapshot) => {
        try { this.check(run); } catch (_) {
          this.abortCapture(run, failed, '输入状态或权限已变化，录音已停止');
          return;
        }
        const ended = snapshot.phase === 'finishing' || snapshot.phase === 'done';
        if (this.fromKeyboard) {
          if (snapshot.phase === 'listening' && !run.consume && !run.inputClosed) {
            try { this.bindLocal(run, failed); } catch (_) {
              this.abortCapture(run, failed, '系统听写无法接收音频');
              return;
            }
            run.ready?.();
          } else if (ended || snapshot.phase === 'error') {
            run.ready?.();
            this.closeLocal(run, false).catch(() => {});
          }
        }
        if (ended || snapshot.phase === 'starting' || snapshot.phase === 'listening') systemPreview?.(snapshot.text, ended);
        if (snapshot.phase === 'done') {
          const text = run.systemSpeech?.takeCompletion();
          if (text !== undefined) run.resolveSystem?.(text);
        }
        if (snapshot.phase === 'error') {
          run.failure = snapshot.error; run.rejectSystem?.(new Error(snapshot.error)); failed(snapshot.error);
        }
      }, true, this.fromKeyboard);
      await run.systemSpeech.start(context, this.fromKeyboard);
      if (this.fromKeyboard && !run.cancelled && !run.failure) await listening;
      this.check(run);
      if (run.failure) throw new Error(run.failure);
      return;
    }
    // Harmony AudioCapturer follows the system default route. Ignore legacy
    // per-app device names: a disconnected saved device must not block recording.
    this.check(run);
    run.stage = 'session_start';
    if (run.speech) await run.speech.start(generation);
    this.checkBeforeRoute(run);
    const reply: StartReply = JSON.parse(await nativeHost.invokeAsync('start_dictation', JSON.stringify({streaming: run.speech !== undefined})));
    if (!reply.ok) throw new Error(reply.error || '请在设置中配置可用的语音识别渠道');
    run.session = reply.value;
    if (run.speech) await run.speech.bind(run.session);
    this.check(run);
    this.bindInput(run, (buffer: ArrayBuffer): void => {
      for (let offset = 0; offset < buffer.byteLength; offset += 32768) {
        const frame = buffer.slice(offset, Math.min(offset + 32768, buffer.byteLength));
        run.pendingBytes += frame.byteLength;
        run.delivery = run.delivery.then(async (): Promise<void> => {
          if (!run.cancelled && !run.failure) {
            this.check(run);
            requireSuccess(await nativeHost.feedPcm(run.session, frame));
            run.coreFrameSent = true;
          }
        }).catch(() => {
          this.abortCapture(run, failed, '音频传输失败，请重新录音');
        }).then(() => { run.pendingBytes -= frame.byteLength; });
      }
    });
    if (!this.fromKeyboard) await this.capture(run, level, failed);
    this.check(run);
    run.stage = 'recording';
    if (this.fromKeyboard && status.value.pipelineMode === 'traditional' && partial && !run.speech && !run.previewClosed) {
      this.observe(run, generation, partial).catch(() => {});
    }
    console.info('[OpenLess Voice] recording started');
  }

  private bindInput(run: VoiceRun, consume: (buffer: ArrayBuffer) => void): void {
    this.check(run);
    run.consume = consume;
    const buffered = run.buffered;
    run.buffered = [];
    run.pendingBytes = 0;
    for (const buffer of buffered) { this.check(run); consume(buffer); }
  }

  private async capture(run: VoiceRun, level: (value: number) => void, failed: (message: string) => void): Promise<void> {
    if (run.ended) throw new Error('尚未收到音频，请重新录音');
    run.stage = 'capturer_create';
    const capturer = await this.createMic();
    if (run.ended || run.cancelled || this.run !== run) {
      await capturer.release();
      throw new Error('录音已结束');
    }
    run.capturer = capturer;
    this.check(run);
    // Meter live PCM once, never on replay. Preserve 20 ms peaks even when
    // AudioKit splits a frame or coalesces several into one callback.
    let energy = 0;
    let count = 0;
    run.accepting = true;
    capturer.on('readData', (buffer: ArrayBuffer) => {
      if (!run.accepting || run.cancelled) return;
      try { this.check(run); } catch (_) {
        this.abortCapture(run, failed, '输入状态或权限已变化，录音已停止');
        return;
      }
      if (buffer.byteLength % 2 !== 0 || run.pendingBytes + buffer.byteLength > 65536) {
        this.abortCapture(run, failed, '音频传输未能及时完成，请重新录音');
        return;
      }
      const samples = new Int16Array(buffer);
      for (let i = 0; i < samples.length; i++) {
        energy += samples[i] * samples[i];
        count++;
        if (this.fromKeyboard && count === 320) {
          level(Math.min(1, Math.sqrt(energy / count) / 8192));
          count = 0;
          energy = 0;
        }
      }
      if (!this.fromKeyboard) {
        level(count ? Math.min(1, Math.sqrt(energy / count) / 8192) : 0);
        count = 0;
        energy = 0;
      }
      if (run.consume) {
        try { run.consume(buffer); } catch (_) { this.abortCapture(run, failed, '音频传输失败，请重新录音'); }
      } else if (buffer.byteLength > 0) {
        // AudioKit reuses callback memory. Keep the prefix, never overwrite first words.
        run.buffered.push(buffer.slice(0));
        run.pendingBytes += buffer.byteLength;
      }
    });
    run.stage = 'capturer_start';
    await capturer.start();
    this.check(run);
  }

  private async completeSystem(run: VoiceRun, text: string): Promise<VoiceResult> {
    this.check(run);
    if (!text.trim()) throw new Error('未识别到文字，请重新录音');
    if (this.exceedsExternalLimit(text)) return { rawText: text, polishedText: '', tooLong: true };
    let timer: number = -1;
    try {
      const request = nativeHost.invokeAsync('complete_external_transcription', JSON.stringify({ text: text, translationRequested: this.fromKeyboard ? false : undefined }));
      const deadline = new Promise<string | undefined>((resolve) => {
        timer = setTimeout(() => resolve(undefined), 15000);
      });
      const wire = await Promise.race([request, deadline]);
      this.check(run);
      if (wire === undefined) return { rawText: text, polishedText: '', reviewRaw: true };
      const reply: StopReply = JSON.parse(wire);
      if (!reply.ok) throw new Error(reply.error || '系统听写后处理失败');
      return reply.value;
    } finally { clearTimeout(timer); }
  }

  // Core checks UTF-8 bytes, not ArkTS UTF-16 code units. Stop counting at the cap.
  private exceedsExternalLimit(text: string): boolean {
    if (text.length <= 21845) return false;
    let bytes = 0;
    for (let i = 0; i < text.length; i++) {
      const cp = text.codePointAt(i) ?? 0;
      bytes += cp < 128 ? 1 : cp < 2048 ? 2 : cp < 65536 ? 3 : 4;
      if (bytes > 65536) return true;
      if (cp >= 65536) i++;
    }
    return false;
  }

  private createMic(): Promise<audio.AudioCapturer> {
    return audio.createAudioCapturer({
      streamInfo: { samplingRate: audio.AudioSamplingRate.SAMPLE_RATE_16000,
        channels: audio.AudioChannel.CHANNEL_1, sampleFormat: audio.AudioSampleFormat.SAMPLE_FORMAT_S16LE,
        encodingType: audio.AudioEncodingType.ENCODING_TYPE_RAW },
      capturerInfo: { source: audio.SourceType.SOURCE_TYPE_MIC, capturerFlags: 0 }
    });
  }

  private bindLocal(run: VoiceRun, failed: (message: string) => void): void {
    this.check(run);
    const writer = run.systemSpeech?.pcmWriter();
    if (!writer) throw new Error('系统听写尚未就绪');
    run.firstFrameTimer = setTimeout(() => {
      if (!run.inputClosed && !run.localFrameSent) {
        this.abortCapture(run, failed, '麦克风未返回音频，请重新录音');
      }
    }, 5000);
    const pcm = new SpeechPcm();
    run.pcm = pcm;
    const send = (frame: Uint8Array): void => {
      this.check(run);
      if (writer(frame)) {
        if (!run.localFrameSent && run.firstFrameTimer >= 0) {
          clearTimeout(run.firstFrameTimer);
          run.firstFrameTimer = -1;
        }
        run.localFrameSent = true;
      }
    };
    run.sendLocal = send;
    this.bindInput(run, (buffer: ArrayBuffer): void => { pcm.push(buffer, send); });
  }

  // Freeze the take on finger-up even when backend initialization is still pending.
  endInput(): void {
    const run = this.run;
    if (!run || run.ended) return;
    run.ended = true;
    this.closePreview(run);
    run.accepting = false;
    run.releasing = this.release(run).catch(() => { run.failure = '麦克风释放失败'; });
  }

  private closeLocal(run: VoiceRun, flush: boolean): Promise<void> {
    if (run.closing) return run.closing;
    run.inputClosed = true;
    run.accepting = false;
    if (run.firstFrameTimer >= 0) clearTimeout(run.firstFrameTimer);
    // Do not wait for create/start: neither is guaranteed to settle after cancellation.
    run.closing = Promise.resolve().then(async (): Promise<void> => {
      try {
        if (flush && !run.cancelled && run.sendLocal) run.pcm?.finish(run.sendLocal);
      } finally {
        run.pcm?.cancel(); run.sendLocal = undefined;
        await this.release(run);
      }
    });
    return run.closing;
  }

  private async release(run: VoiceRun): Promise<void> {
    if (run.releasing) return run.releasing;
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
    run.accepting = false;
    run.buffered = [];
    run.consume = undefined;
    if (run.systemSpeech !== undefined && cancel) {
      run.systemSpeech.dispose(); run.rejectSystem?.(new Error('录音已取消'));
    }
    try { if (run.systemSpeech) await this.closeLocal(run, false); else await this.release(run); } finally {
      await run.delivery;
      if (cancel && !keepSpeech) run.speech?.close();
      if (cancel && run.session) {
        requireSuccess(await nativeHost.invokeAsync('cancel_dictation', JSON.stringify({session: run.session})));
      }
    }
  }

  async recordingStyles(): Promise<RecordingStyle[]> {
    const run = this.run;
    if (!run) return [];
    if (this.fromKeyboard) {
      this.check(run);
      // Reloading the voice backend replaces its in-memory catalog. Import only the menu.
      await restoreVoiceConfiguration(true);
      this.check(run);
      const catalog: TakeCatalogReply = JSON.parse(await nativeHost.invokeAsync('ime_list_style_packs', '{}'));
      this.check(run);
      if (!catalog.ok || !Array.isArray(catalog.value?.packs)) throw new Error('风格读取失败');
      return catalog.value.packs.filter((row: RecordingStyle) => row.id !== 'builtin.raw' && !!row.revision);
    }
    if (!run.session) return [];
    const result: StyleReply = JSON.parse(await nativeHost.invokeAsync('ime_recording_styles', JSON.stringify({ session: run.session })));
    return this.run === run && result.ok ? result.value : [];
  }

  // DictationResult.polishedText can be a raw fallback, not proof of translation.
  static validTranslation(source: string, target: string, output: string): boolean {
    if (typeof output !== 'string' || !output.trim() || output.trim() === source.trim()) return false;
    if (target !== 'en') return true;
    // Allow embedded names (e.g. “Meet at 北京站”), not a Chinese sentence with a Latin label.
    const latin = output.replace(/[^A-Za-z]/g, '').length;
    const cjk = output.replace(/[^㐀-鿿ぁ-ヺ가-힣]/g, '');
    const original = source.replace(/[^㐀-鿿ぁ-ヺ가-힣]/g, '');
    return latin > 0 && (!cjk || (latin > cjk.length && cjk !== original));
  }

  private async selectedSystem(run: VoiceRun, text: string, intent: string, choice: string,
    translate?: (source: string, target: string) => Promise<string>, revision: string = ''): Promise<VoiceResult> {
    if (!text.trim()) throw new Error('未识别到文字，请重新录音');
    this.check(run);
    if (text.length > 16384) return { rawText: text, polishedText: '', tooLong: true };
    let timer: number = -1;
    try {
      let expired = false;
      const process = async (): Promise<string> => {
        if (intent === 'translate' && translate) return translate(text, choice);
        if (intent !== 'polish') return '';
        if (this.fromKeyboard) {
          if (!revision || choice === 'builtin.raw') return '';
          await restoreVoiceConfiguration(true);
          this.check(run);
          if (expired) return '';
          const selected: TextChoiceReply = JSON.parse(await nativeHost.invokeAsync('ime_repolish',
            JSON.stringify({ rawText: text, stylePackId: choice, styleRevision: revision })));
          return selected.ok && typeof selected.value === 'string' ? selected.value : '';
        }
        const wire = await nativeHost.invokeAsync('repolish', JSON.stringify({ rawText: text, stylePackId: choice }));
        const reply: TextChoiceReply = JSON.parse(wire);
        return reply.ok && typeof reply.value === 'string' ? reply.value : '';
      };
      const timeout = new Promise<string>((resolve) => {
        timer = setTimeout(() => { expired = true; resolve(''); }, 15000);
      });
      const output = await Promise.race([process().catch(() => ''), timeout]);
      this.check(run);
      const valid = intent === 'translate' ? VoiceClient.validTranslation(text, choice, output) :
        typeof output === 'string' && output.trim().length > 0;
      return { rawText: text, polishedText: valid ? output : '', choiceFailed: !valid };
    } finally { clearTimeout(timer); }
  }
  private async translatePolished(run: VoiceRun, result: VoiceResult, language: string,
    translate?: (source: string, target: string) => Promise<string>): Promise<VoiceResult> {
    this.check(run);
    const text = result.polishedText;
    if (result.tooLong) return result;
    if (!translate || result.choiceFailed || result.reviewRaw || !text?.trim() || text.length > 16384) {
      return { rawText: result.rawText, polishedText: '', choiceFailed: true };
    }
    const translated = await this.selectedSystem(run, text, 'translate', language, translate);
    this.check(run);
    translated.rawText = result.rawText;
    return translated;
  }

  async stop(intent: string = '', choice: string = '',
    translate?: (source: string, target: string) => Promise<string>, language: string = '', revision: string = ''): Promise<VoiceResult> {
    const run = this.run;
    if (!run) throw new Error('录音已结束');
    this.closePreview(run);
    try {
      await run.startup;
      this.check(run);
      if (this.fromKeyboard && intent === 'translate' && !choice.trim()) throw new Error('请先选择目标语言');
      if (run.systemSpeech !== undefined) {
        if (this.fromKeyboard) await this.closeLocal(run, true);
        this.check(run);
        // closeLocal flushes a partial final frame before this check.
        if (this.fromKeyboard && !run.localFrameSent) throw new Error('尚未收到音频，请按住至开始录音');
        run.systemSpeech.finish();
        const text = await run.systemResult;
        this.check(run);
        run.systemSpeech.dispose();
        if (choice) {
          const selected = await this.selectedSystem(run, text, intent, choice, translate, revision);
          if (intent === 'polish' && language) return await this.translatePolished(run, selected, language, translate);
          return selected;
        }
        if (intent === 'translate') throw new Error('请先选择目标语言');
        if (!run.systemPost) run.systemPost = this.completeSystem(run, text);
        return await run.systemPost;
      }
      await this.dispose(run, false);
      this.check(run);
      if (run.failure) throw new Error(run.failure);
      // dispose drains queued PCM, including a partial frame captured just before release.
      if (this.fromKeyboard && !run.coreFrameSent) throw new Error('尚未收到音频，请按住至开始录音');
      // Stop capturing before any picker IPC, but apply the selection before Core finalizes.
      const packSelected = this.fromKeyboard && intent === 'polish' && !!choice;
      const translating = this.fromKeyboard && intent === 'translate';
      let targetDenied = false;
      if (choice && !packSelected) {
        try {
          requireSuccess(await nativeHost.invokeAsync('ime_recording_choice', JSON.stringify({ session: run.session,
            language: intent === 'translate' ? choice : undefined, style: intent === 'polish' ? choice : undefined })));
        } catch (error) {
          if (!translating) throw new Error((error as Error).message);
          // Finalize ASR without translating to a previously configured target.
          targetDenied = true;
        }
        this.check(run);
      }
      const reply: StopReply = JSON.parse(await nativeHost.invokeAsync('stop_dictation', JSON.stringify({session: run.session, streaming: run.speech !== undefined,
        rawRequested: targetDenied || packSelected || (this.fromKeyboard && !intent && run.speech !== undefined) ? true : undefined,
        translate: this.fromKeyboard ? translating && !targetDenied : (intent ? intent === 'translate' : undefined)})));
      this.check(run);
      if (!reply.ok) throw new Error(reply.error || '识别失败，请检查渠道设置');
      if (intent) {
        run.speech?.close();
        if (translating) {
          const result = reply.value;
          if (!targetDenied && VoiceClient.validTranslation(result.rawText, choice, result.polishedText)) return result;
          return await this.selectedSystem(run, result.rawText, 'translate', choice, translate);
        }
        if (packSelected) {
          const selected = await this.selectedSystem(run, reply.value.rawText, 'polish', choice, translate, revision);
          return language ? await this.translatePolished(run, selected, language, translate) : selected;
        }
        if (intent === 'polish' && choice && language) {
          return await this.translatePolished(run, reply.value, language, translate);
        }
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
      if ((!this.fromKeyboard || run.coreFrameSent) && !intent && run.speech && !run.cancelled && this.run === run) {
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
    this.endInput();
    run.ready?.();
    run.buffered = [];
    run.cancelled = true;
    run.accepting = false;
    this.run = undefined;
    const cleanup = run.startup.catch(() => {}).then(async (): Promise<void> => { await this.dispose(run, true); });
    this.cleanup = cleanup.catch(() => {});
    await cleanup;
  }
}

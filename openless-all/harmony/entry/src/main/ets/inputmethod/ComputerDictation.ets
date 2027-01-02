import { InputMethodExtensionContext } from '@kit.IMEKit';
import { RecordingStyle, VoiceClient } from './VoiceClient';

interface ComputerTake {
  allowed: () => boolean;
  report: (phase: string, text: string) => void;
  stopping: boolean;
}

// No local editor, speech draft or partial transcript. The caller owns destination confirmation.
export class ComputerDictation {
  private voice: VoiceClient = new VoiceClient(true);
  private take?: ComputerTake;

  start(context: InputMethodExtensionContext, allowed: () => boolean,
    report: (phase: string, text: string) => void, meter?: (wave: number[]) => void,
    systemState?: (ended: boolean) => void): void {
    if (this.take) return;
    const take: ComputerTake = { allowed, report, stopping: false };
    this.take = take;
    if (!this.current(take)) return;
    // Keyboard capture starts before the recognition service is ready.
    let recording = false;
    const capture = (): void => {
      if (recording || take.stopping || !this.current(take)) return;
      recording = true;
      report('recording', '');
    };
    let nextFrame = 0;
    let peak = 0;
    let wave: number[] = [0, 0, 0];
    this.voice.start(context, (value: number): void => {
      if (!meter || this.take !== take || take.stopping || !Number.isFinite(value)) return;
      peak = Math.max(peak, Math.min(1, value));
      const now = Date.now();
      if (now < nextFrame || !this.current(take)) return;
      nextFrame = now + 75;
      capture();
      if (this.take !== take || take.stopping) return;
      wave = [peak, wave[0], wave[1]];
      peak = 0;
      meter(wave);
    }, (message: string) => this.fail(take, message),
      undefined, 1, (): boolean => this.take === take && take.allowed(),
      (_text: string, ended: boolean) => {
        if (take.stopping || !this.current(take)) return;
        // A held or pinned keyboard take waits for explicit release/finish, even after endpointing.
        if (systemState) systemState(ended);
        else if (ended) this.stop();
      }).then(capture).catch((error: Error) => this.fail(take, error.message));
    if (!recording && this.current(take) && !take.stopping) report('starting', '');
  }

  async recordingStyles(): Promise<RecordingStyle[]> {
    const take = this.take;
    if (!take || take.stopping || !this.current(take)) return [];
    const styles = await this.voice.recordingStyles();
    return !take.stopping && this.current(take) ? styles : [];
  }

  stop(style: string = '', language: string = '', revision: string = '',
    translate?: (source: string, target: string) => Promise<string>): void {
    const take = this.take;
    if (!take || take.stopping || !this.current(take)) return;
    take.stopping = true;
    this.voice.endInput();
    take.report('processing', '');
    if (!this.current(take)) return;
    // VoiceClient.stop waits for startup; never restart capture on a late ready event.
    const intent = style ? 'polish' : language ? 'translate' : '';
    this.voice.stop(intent, style || language, translate, style ? language : '', revision).then((result) => {
      if (!this.current(take)) return;
      const raw = result.tooLong || result.choiceFailed || result.reviewRaw;
      // No raw fallback to a remote destination when the user requested a transformation.
      if (intent && (raw || !result.polishedText?.trim() ||
        (language && !VoiceClient.validTranslation(result.rawText, language, result.polishedText)))) {
        this.fail(take, language ? '翻译失败，未发送' : '资源包处理失败，未发送'); return;
      }
      const text = !raw && result.polishedText?.trim() ? result.polishedText : result.rawText;
      if (!text?.trim()) { this.fail(take, '未识别到文字，请重新录音'); return; }
      this.take = undefined;
      take.report('done', text);
    }).catch((error: Error) => this.fail(take, error.message));
  }

  cancel(): void {
    if (!this.take) return;
    this.take = undefined;
    this.voice.cancel().catch(() => {});
  }

  private current(take: ComputerTake): boolean {
    if (this.take !== take) return false;
    if (take.allowed()) return true;
    this.cancel();
    return false;
  }

  private fail(take: ComputerTake, message: string): void {
    if (!this.current(take)) return;
    this.cancel();
    take.report('error', message || '语音识别失败，请检查权限和听写设置');
  }
}

import { Api } from '../data/Api';

/** Dictation is owned by the main application and native IME, never a subwindow. */
export class PcActions {
  static async toggleDictation(): Promise<void> {
    const phase: string = AppStorage.get<string>('dictPhase') ?? 'idle';
    if (phase === 'recording') await Api.stopDictation();
    else if (phase === 'idle') await Api.startDictation();
  }
}

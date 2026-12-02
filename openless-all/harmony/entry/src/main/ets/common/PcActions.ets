import { Api } from '../data/Api';
import { SettingsSnapshot } from '../data/Types';
import { FloatingCapsule } from './FloatingCapsule';

/** App-window actions shared by the shortcut dispatcher and the capsule. */
export class PcActions {
  private static capsuleSaving: boolean = false;

  static async toggleDictation(): Promise<void> {
    const phase: string = AppStorage.get<string>('dictPhase') ?? 'idle';
    if (phase === 'recording') await Api.stopDictation();
    else if (phase === 'idle') await Api.startDictation();
  }

  static async toggleCapsule(): Promise<void> {
    await PcActions.setCapsuleVisible(!(AppStorage.get<boolean>('showCapsule') ?? false));
  }

  static async setCapsuleVisible(visible: boolean): Promise<void> {
    await PcActions.writeCapsule('/showCapsule', visible ? 'true' : 'false');
  }

  static async writeCapsule(pointer: string, jsonValue: string): Promise<void> {
    if (PcActions.capsuleSaving) throw new Error('正在保存悬浮窗设置');
    PcActions.capsuleSaving = true;
    try {
      const snapshot: SettingsSnapshot = await Api.writeSetting(pointer, jsonValue);
      FloatingCapsule.publishPreferences(snapshot.preferences);
    } finally {
      PcActions.capsuleSaving = false;
    }
  }
}

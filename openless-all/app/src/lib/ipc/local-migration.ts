import { invokeOrMock } from './shared';

export function openAndroidLocalMigration(): Promise<void> {
  return invokeOrMock('open_android_local_migration', undefined, () => undefined);
}

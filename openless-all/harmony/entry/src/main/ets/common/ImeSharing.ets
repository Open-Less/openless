import { common } from '@kit.AbilityKit';
import { preferences } from '@kit.ArkData';

// Matches OpenLessInputMethod.dataGroupIds and the signed bundle entitlement.
const GROUP_ID: string = 'group.1516753898738609157';

export async function imeGroupDir(context: common.Context): Promise<string> {
  try {
    const dir = await context.getGroupDir(GROUP_ID);
    if (dir && dir.length > 0) return dir;
  } catch (_) {
    // Older profiles and locked EL2 storage can lack a group directory.
  }
  return context.filesDir;
}

// Single-flight resolution of the shared vocabulary directory. The IME
// extension calls this once on attach (and lazily on first use, since
// attach-time IO competes with keyboard startup); the main app resolves it
// in MemorySections.aboutToAppear. Both processes must read/write the vocab
// JSON in this shared dir — using each process's own filesDir was the root
// cause of auto-learned words never appearing in the app.
let vocabGroupDirPromise: Promise<string> | undefined = undefined;

export function imeVocabularyDir(context: common.Context): Promise<string> {
  if (!vocabGroupDirPromise) {
    vocabGroupDirPromise = imeGroupDir(context);
  }
  return vocabGroupDirPromise;
}

/** Reopen at editor/settings boundaries so the other process's flush is visible. */
export async function openImePreferences(context: common.Context, name: string): Promise<preferences.Preferences> {
  const shared = (await imeGroupDir(context)) !== context.filesDir;
  const options: preferences.Options = shared ? { name: name, dataGroupId: GROUP_ID } : { name: name };
  let store: preferences.Preferences;
  try {
    await preferences.removePreferencesFromCache(context, options);
    store = await preferences.getPreferences(context, options);
  } catch (error) {
    if (!shared) throw new Error((error as Error).message || '无法打开输入法设置');
    // Some older systems expose the directory before supporting grouped Preferences.
    await preferences.removePreferencesFromCache(context, name);
    return preferences.getPreferences(context, { name: name });
  }
  if (!shared || await store.has('groupImportedV1')) return store;

  // Import existing installations once. Preserve keys already written by the other process.
  const local = await preferences.getPreferences(context, { name: name });
  const values = await local.getAll() as Record<string, preferences.ValueType>;
  const keys = Object.keys(values);
  // The extension can run first with a completely empty private sandbox.
  if (keys.length === 0) return store;
  for (const key of keys) {
    if (!store.hasSync(key)) store.putSync(key, values[key]);
  }
  store.putSync('groupImportedV1', true);
  await store.flush();
  return store;
}

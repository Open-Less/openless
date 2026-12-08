import { HARMONY_CHANGE_EVENT, listenTauriEvent, requireBackendReady } from '../runtime/transport';
import { getRuntimeEnvironment, isHarmonyRuntime } from '../runtime/environment';

export async function listenVocabularyChanges(onChange: () => void): Promise<() => void> {
  if (!isHarmonyRuntime()) {
    if (getRuntimeEnvironment().host === 'preview') {
      globalThis.window?.addEventListener('vocab:updated', onChange);
      return () => globalThis.window?.removeEventListener('vocab:updated', onChange);
    }
    const stopVocabulary = await listenTauriEvent('vocab:updated', onChange);
    try {
      const stopRestore = await listenTauriEvent('cloud-sync-e2ee:restored', onChange);
      return () => {
        stopVocabulary();
        stopRestore();
      };
    } catch (error) {
      stopVocabulary();
      throw error;
    }
  }
  await requireBackendReady();
  window.addEventListener(HARMONY_CHANGE_EVENT, onChange);
  return () => window.removeEventListener(HARMONY_CHANGE_EVENT, onChange);
}

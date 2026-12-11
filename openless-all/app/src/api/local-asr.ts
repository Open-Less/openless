import type { LocalAsrEngineStatus } from '../lib/localAsr';
import { invokeOrPreview, listenTauriEvent } from '../runtime/transport';
import { SHERPA_REPOSITORY, type SherpaEngineStatus } from '../lib/sherpaEngine';

let previewSherpaState: SherpaEngineStatus | null = null;
const previewSherpaListeners = new Set<(status: SherpaEngineStatus) => void>();

async function ensurePreviewSherpa(): Promise<SherpaEngineStatus> {
  if (!previewSherpaState) {
    previewSherpaState = { ...(await import('../lib/ipc/mock-data')).mockSherpaEngine };
  }
  return previewSherpaState;
}

function updatePreviewSherpa(next: SherpaEngineStatus): SherpaEngineStatus {
  previewSherpaState = next;
  for (const listener of previewSherpaListeners) listener(next);
  return next;
}

export const sherpaEngine = {
  status: () =>
    invokeOrPreview<SherpaEngineStatus>('sherpa_engine_status', undefined, ensurePreviewSherpa),
  prepare: () =>
    invokeOrPreview<SherpaEngineStatus>('sherpa_engine_prepare', undefined, async () => {
      const current = await ensurePreviewSherpa();
      return updatePreviewSherpa({
        ...current,
        revision: current.revision + 1,
        phase: 'ready',
        percent: 100,
        error: null,
      });
    }),
  cancel: () => invokeOrPreview<void>('sherpa_engine_cancel', undefined, () => undefined),
  remove: () =>
    invokeOrPreview<SherpaEngineStatus>('sherpa_engine_delete', undefined, async () => {
      const current = await ensurePreviewSherpa();
      return updatePreviewSherpa({
        revision: current.revision + 1,
        phase: 'removed',
        downloadedBytes: 0,
        totalBytes: current.totalBytes,
        percent: 0,
        repositoryUrl: current.repositoryUrl || SHERPA_REPOSITORY,
        error: null,
      });
    }),
  listen: async (receive: (status: SherpaEngineStatus) => void) => {
    const stopTauri = await listenTauriEvent('sherpa-engine-progress', receive);
    previewSherpaListeners.add(receive);
    return () => {
      previewSherpaListeners.delete(receive);
      stopTauri();
    };
  },
};

export * from '../lib/localAsr';

export function listenLocalAsrEngineStatus(
  onChange: (status: LocalAsrEngineStatus) => void,
): Promise<() => void> {
  return listenTauriEvent('local-asr:engine-changed', onChange);
}

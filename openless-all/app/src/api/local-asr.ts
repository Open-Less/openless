import type { LocalAsrEngineStatus } from '../lib/localAsr';
import { invokeOrPreview, listenTauriEvent } from '../runtime/transport';
import type { SherpaEngineStatus } from '../lib/sherpaEngine';

const previewEngine = async () => (await import('../lib/ipc/mock-data')).mockSherpaEngine;
export const sherpaEngine = {
  status: () =>
    invokeOrPreview<SherpaEngineStatus>('sherpa_engine_status', undefined, previewEngine),
  prepare: () =>
    invokeOrPreview<SherpaEngineStatus>('sherpa_engine_prepare', undefined, previewEngine),
  cancel: () => invokeOrPreview<void>('sherpa_engine_cancel', undefined, () => undefined),
  listen: (receive: (status: SherpaEngineStatus) => void) =>
    listenTauriEvent('sherpa-engine-progress', receive),
};

export * from '../lib/localAsr';

export function listenLocalAsrEngineStatus(
  onChange: (status: LocalAsrEngineStatus) => void,
): Promise<() => void> {
  return listenTauriEvent('local-asr:engine-changed', onChange);
}

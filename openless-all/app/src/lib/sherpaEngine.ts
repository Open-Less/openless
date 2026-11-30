export const SHERPA_REPOSITORY = 'https://github.com/k2-fsa/sherpa-onnx';

export type SherpaEnginePhase =
  | 'idle'
  | 'checking'
  | 'downloading'
  | 'verifying'
  | 'extracting'
  | 'loading'
  | 'ready'
  | 'removed'
  | 'cancelled'
  | 'error';
export interface SherpaEngineStatus {
  revision: number;
  phase: SherpaEnginePhase;
  downloadedBytes: number;
  totalBytes: number;
  percent: number;
  repositoryUrl: string;
  error: string | null;
}
interface EngineApi {
  status(): Promise<SherpaEngineStatus>;
  prepare(): Promise<SherpaEngineStatus>;
  listen(receive: (status: SherpaEngineStatus) => void): Promise<() => void>;
}

/** Subscribe before taking the snapshot. Other windows and model activation share the job. */
export function observeSherpaEngine(
  api: EngineApi,
  retry: boolean,
  receive: (s: SherpaEngineStatus) => void,
  fail: (message: string) => void,
) {
  let closed = false;
  let latest: SherpaEngineStatus | undefined;
  let unlisten: (() => void) | undefined;
  const accept = (s: SherpaEngineStatus) => {
    if (closed || (latest && s.revision < latest.revision)) return;
    latest = s;
    receive(s);
  };
  void (async () => {
    unlisten = await api.listen(accept);
    if (closed) {
      unlisten();
      return;
    }
    accept(await api.status());
    if (closed || !latest) return;
    if (latest.phase === 'idle' || (retry && ['cancelled', 'error'].includes(latest.phase))) {
      try {
        accept(await api.prepare());
      } catch (error) {
        // The terminal event and IPC rejection can arrive in either order.
        accept(await api.status());
        if (!latest || !['cancelled', 'error', 'ready'].includes(latest.phase)) throw error;
      }
    }
  })().catch((error) => {
    if (!closed) fail(String(error));
  });
  return () => {
    closed = true;
    unlisten?.();
  };
}

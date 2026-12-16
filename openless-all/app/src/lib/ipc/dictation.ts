import { previewHistory } from '../../preview/history';
import { invokeOrMock } from './shared';

export function startDictation(): Promise<void> {
  return invokeOrMock('start_dictation', undefined, () => {
    previewHistory.startRecording();
  });
}

export function stopDictation(sessionId?: string): Promise<void> {
  return invokeOrMock('stop_dictation', sessionId ? { sessionId } : undefined, () =>
    previewHistory.stopRecording(),
  );
}

export function cancelDictation(sessionId?: string): Promise<void> {
  return invokeOrMock('cancel_dictation', sessionId ? { sessionId } : undefined, () =>
    previewHistory.cancelRecording(),
  );
}

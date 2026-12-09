import type { ActivityDay, DictationSession } from '../types';
import { invokeOrMock } from './shared';
import { previewHistory } from '../../preview/history';

export function listHistory(): Promise<DictationSession[]> {
  return invokeOrMock('list_history', undefined, () => previewHistory.list());
}

/** Daily dictation activity counts (ascending by date), the overview page's yearly heatmap
    data source. Decoupled from the history retention policy. */
export function getActivityStats(): Promise<ActivityDay[]> {
  return invokeOrMock('get_activity_stats', undefined, () => previewHistory.getActivityDays());
}

export function getActivityApps(year: number): Promise<[string, number][]> {
  return invokeOrMock('get_activity_apps', { year }, () => previewHistory.getActivityApps(year));
}

export function getActivityAppIcons(year: number): Promise<Record<string, string>> {
  return invokeOrMock('get_activity_app_icons', { year }, () => ({}));
}

export function deleteHistoryEntry(id: string): Promise<void> {
  return invokeOrMock('delete_history_entry', { id }, () => previewHistory.delete(id));
}

export function clearHistory(): Promise<void> {
  return invokeOrMock('clear_history', undefined, () => previewHistory.clear());
}

/** Returns a session's archived WAV as a `data:audio/wav;base64,...` URL. */
export function readAudioRecording(sessionId: string): Promise<string> {
  return invokeOrMock('read_audio_recording', { sessionId }, () =>
    previewHistory.readRecording(sessionId),
  );
}

export function readHistoryReferenceImage(
  sessionId: string,
  fileName: string,
): Promise<string | null> {
  return invokeOrMock('read_history_reference_image', { sessionId, fileName }, () =>
    previewHistory.readReferenceImage(sessionId, fileName),
  );
}

/** Deletes an archived image from a history entry while keeping its numbered placeholder. */
export function deleteHistoryReferenceImage(
  sessionId: string,
  sequence: number,
): Promise<DictationSession | null> {
  return invokeOrMock('delete_history_reference_image', { sessionId, sequence }, () =>
    previewHistory.deleteReferenceImage(sessionId, sequence),
  );
}

export interface HistoryRetranscriptionResult {
  text: string;
  updatedEntry: DictationSession | null;
}

/** Re-transcribes an archived session recording using the active ASR provider. */
export function retranscribeRecording(sessionId: string): Promise<HistoryRetranscriptionResult> {
  return invokeOrMock('retranscribe_recording', { sessionId }, () =>
    previewHistory.retranscribe(sessionId),
  );
}

export function applyQuickNoteRepolish(
  sessionId: string,
  text: string,
  stylePackId?: string,
): Promise<DictationSession> {
  return invokeOrMock(
    'apply_quick_note_repolish',
    { sessionId, text, stylePackId: stylePackId ?? null },
    () => previewHistory.repolishQuickNote(sessionId, text, stylePackId),
  );
}

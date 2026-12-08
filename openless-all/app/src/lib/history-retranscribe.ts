import type { DictationSession } from './types';

/** Returns true when a history entry has an archived WAV eligible for re-transcription. */
export function canRetranscribeHistoryEntry(
  session: Pick<DictationSession, 'hasAudioRecording' | 'pipelineMode' | 'source'>,
): boolean {
  return session.hasAudioRecording === true;
}

const retranscriptionReasons = new Set([
  'NoSpeech',
  'CaptureFiltered',
  'Missing',
  'InvalidAudio',
  'Permission',
  'Active',
  'Busy',
  'Unsupported',
  'Configuration',
  'Storage',
  'Provider',
  'InvalidId',
]);

export function retranscriptionErrorKey(message: string): string {
  const reason = message.replace(/^historyRetranscribe/, '');
  if (message.startsWith('historyRetranscribe') && retranscriptionReasons.has(reason)) {
    return `history.retranscribeErrors.${reason}`;
  }
  if (message === '重新转录仍未识别到语音') return 'history.retranscribeErrors.NoSpeech';
  if (message === 'recording not found') return 'history.retranscribeErrors.Missing';
  return 'history.retranscribeErrors.Provider';
}

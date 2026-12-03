export * from '../lib/ipc/voice-edit-session';

import { listenTauriEvent, invokeOrPreview } from '../runtime/transport';
import type { VoiceEditSnapshot } from '../lib/ipc/voice-edit-session';

/** Explicit Linux full-field read, without starting the microphone. */
export const captureVoiceEditField = () => invokeOrPreview<VoiceEditSnapshot>('capture_voice_edit_field', undefined, () => { throw new Error('Full-field accessibility target unavailable'); });

export function listenEmbeddedVoiceEditShown(onShown: () => void): Promise<() => void> {
  return listenTauriEvent('voice-edit:show', onShown);
}

export function listenEmbeddedVoiceEditDismissed(onDismissed: () => void): Promise<() => void> {
  return listenTauriEvent('voice-edit:dismiss', onDismissed);
}

import { invokeOrPreview } from '../runtime/transport';
import { ASK_ANYTHING_AVAILABLE } from '../lib/appVersion';

export function openAskWindow(): Promise<void> {
  if (!ASK_ANYTHING_AVAILABLE) return Promise.reject(new Error('Ask is temporarily unavailable.'));
  return invokeOrPreview('ask_window_open', undefined, () => undefined);
}

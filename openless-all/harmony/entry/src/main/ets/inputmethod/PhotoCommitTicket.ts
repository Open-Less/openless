/**
 * Pure decision core for the Harmony photo-OCR commit ticket (task 282).
 *
 * Harmony EditorAttribute exposes bundleName+windowId+inputPattern only —
 * no field id — so two fields in one window share an attribute identity.
 * The ticket therefore ALSO pins the whole observed field text at launch:
 * only an identical fingerprint on return may receive the held OCR text.
 * A camera round-trip always re-attaches (new generation/client), which
 * the old same-object gate rejected outright ("上屏无效"); the ticket
 * survives detach/attach and the fingerprint re-authorizes it.
 */
export interface PhotoEditorFingerprint {
  bundle: string;
  window: number;      // -1 unknown
  pattern: number;     // -1 unknown
  text: string | undefined; // undefined = unknown / >4096 observation cap
  selBegin: number;
  selEnd: number;
}

export type PhotoTicketDecision = 'wait' | 'commit' | 'clipboard';

/**
 * @param ticket   fingerprint captured at launch (null = no ticket)
 * @param live     fingerprint of the currently attached editor
 *                 (text undefined until observeText reports)
 * @param hasClient false while inputStop has detached the session
 * @param verified false while EditorAttribute has not landed yet
 * @param sensitive true for password / compatibility editors
 * @param passwordPattern true when the live pattern is a password kind
 * @param dispatched true once insertText was sent for this ticket
 */
export function photoTicketDecide(
  ticket: PhotoEditorFingerprint | null,
  live: PhotoEditorFingerprint | null,
  hasClient: boolean,
  verified: boolean,
  sensitive: boolean,
  passwordPattern: boolean,
  dispatched: boolean,
): PhotoTicketDecision {
  if (dispatched) return 'clipboard';
  if (!ticket) return 'clipboard';
  if (!hasClient) return 'wait';
  if (!verified) return 'wait';
  if (!live) return 'wait';
  if (sensitive || passwordPattern) return 'clipboard';
  if (ticket.pattern >= 0 && live.pattern >= 0 && ticket.pattern !== live.pattern) return 'clipboard';
  if (ticket.bundle && live.bundle && ticket.bundle !== live.bundle) return 'clipboard';
  if (ticket.window >= 0 && live.window >= 0 && ticket.window !== live.window) return 'clipboard';
  if (ticket.text === undefined) return 'clipboard';
  if (live.text === undefined) return 'wait';
  if (live.text !== ticket.text) return 'clipboard';
  return 'commit';
}

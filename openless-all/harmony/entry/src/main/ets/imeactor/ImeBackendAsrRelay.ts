import { BackendScope, ImeBackendSignals } from './ImeBackendExecutor';
// Trusted Core-only full-audio grant. No frontend export or raw document write API.
export interface BackendAsrTicket { scope: BackendScope; recording: string; attempt: string; backend: string; sampleRate: number; }
export interface BackendAsrPort {
  enqueue(ticket: BackendAsrTicket, pcm: Int16Array, stillAuthorized: () => boolean, complete: (text: string | null) => void): void;
  result(ticket: BackendAsrTicket, text: string | null): void; // queues Core result, not inputSession
  cancel(ticket: BackendAsrTicket): void; // nonblocking signal; worker owns/relinquishes PCM
}
function key(t: BackendAsrTicket): string {
  return `${t.scope.session}/${t.scope.generation}/${t.scope.revision}/${t.recording}/${t.attempt}/${t.backend}/${t.sampleRate}`;
}
export class ImeBackendAsrRelay {
  private active: BackendAsrTicket | undefined = undefined;
  private seen: Set<string> = new Set<string>();
  constructor(private signals: ImeBackendSignals, private port: BackendAsrPort) {}
  dispatch(grant: BackendAsrTicket, completePcm: Int16Array): boolean {
    const ticket = { scope: { ...grant.scope }, recording: grant.recording, attempt: grant.attempt, backend: grant.backend, sampleRate: grant.sampleRate };
    if ((ticket.backend !== 'cloud' && ticket.backend !== 'local') || !Number.isInteger(ticket.sampleRate) || ticket.sampleRate < 8000 || ticket.sampleRate > 48000 || completePcm.length === 0 || completePcm.length > ticket.sampleRate * 60) return false;
    const operation = `${ticket.backend}_asr`;
    if (!this.signals.authorize(ticket.scope, operation)) return false;
    if (this.active || this.seen.has(key(ticket)) || this.seen.size >= 4096) return false;
    this.seen.add(key(ticket)); this.active = ticket;
    try {
      this.port.enqueue(ticket, completePcm, () => this.current(ticket, operation), (text) => this.finish(ticket, operation, text));
    } catch (_) { this.active = undefined; this.port.cancel(ticket); return false; }
    return true;
  }
  cancel(): void {
    if (this.active) { const ticket = this.active; this.active = undefined; this.port.cancel(ticket); }
  }
  private current(ticket: BackendAsrTicket, operation: string): boolean {
    return this.active !== undefined && key(this.active) === key(ticket) && this.signals.authorize(ticket.scope, operation);
  }
  private finish(ticket: BackendAsrTicket, operation: string, text: string | null): void {
    if (!this.current(ticket, operation)) {
      if (this.active && key(this.active) === key(ticket)) { this.active = undefined; this.port.cancel(ticket); }
      return;
    }
    this.active = undefined;
    if (text !== null && Array.from(text).length > 4096) { this.port.cancel(ticket); return; }
    this.port.result(ticket, text); // Core alone decides cloud failure -> local attempt 2.
  }
}

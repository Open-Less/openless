/** Editor/session-level barrier. It outlives renderers, keyboard hides and retired actors. */
export class ImeWriterOwner {
  private closing: number = 0;
  private unknown: boolean = false;
  get blocked(): boolean { return this.closing > 0 || this.unknown; }
  quarantine(): void { this.unknown = true; }
  // Only a new editor attachment may reset Unknown, never keyboardShow or actor toggles.
  newEditor(): void { if (this.closing === 0) this.unknown = false; }
  async retire(drain: () => Promise<void>, blocked: () => boolean): Promise<void> {
    this.closing++;
    try { await drain(); } catch (_) { this.quarantine(); }
    finally {
      if (blocked()) this.quarantine();
      this.closing--;
    }
  }
}

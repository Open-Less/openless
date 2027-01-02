// CoreSpeechKit writeAudio: 16 kHz, mono, signed little-endian PCM16.
// One instance per take. No audio queue: the caller owns capture cadence.
export class SpeechPcm {
  private frame: Uint8Array = new Uint8Array(640);
  private used: number = 0;
  private closed: boolean = false;
  private count: number = 0;

  push(buffer: ArrayBuffer, send: (frame: Uint8Array, level: number) => void): void {
    if (this.closed) return;
    const bytes = new Uint8Array(buffer);
    let offset = 0;
    while (!this.closed && offset < bytes.length) {
      const n = Math.min(bytes.length - offset, this.frame.length - this.used);
      this.frame.set(bytes.subarray(offset, offset + n), this.used);
      this.used += n;
      offset += n;
      if (this.used === this.frame.length) this.emit(send);
    }
  }

  private emit(send: (frame: Uint8Array, level: number) => void): void {
    const data = this.frame;
    const view = new DataView(data.buffer);
    let energy = 0;
    for (let i = 0; i < data.length; i += 2) {
      const sample = view.getInt16(i, true);
      energy += sample * sample;
    }
    // Do not reuse storage passed to the native engine.
    this.frame = new Uint8Array(640);
    this.used = 0;
    this.count++;
    if (this.count >= 3000) this.closed = true; // SDK maximum: 60 seconds.
    try { send(data, Math.min(1, Math.sqrt(energy / 320) / 8192)); }
    catch (error) { this.cancel(); throw error; }
  }

  finish(send: (frame: Uint8Array, level: number) => void): void {
    if (this.closed) return;
    this.closed = true;
    // Only pad a deliberate stop, never invent half a signed sample.
    if (this.used % 2 !== 0) this.frame[--this.used] = 0;
    if (this.used > 0) this.emit(send);
  }

  cancel(): void {
    this.closed = true;
    this.frame.fill(0);
    this.used = 0;
  }
}

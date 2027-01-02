import { media } from '@kit.MediaKit';
import { audio } from '@kit.AudioKit';
import { InputMethodExtensionContext } from '@kit.IMEKit';

export class KeySound {
  private pool?: media.SoundPool;
  private sound: number = -1;
  private loading?: Promise<void>;
  // Bumped by dispose(): every async continuation compares it, so a sound that
  // was revoked (FULL -> BASIC, or input detached) can neither play nor keep a
  // SoundPool alive. A newer run gets a new epoch and is unaffected by the old.
  private epoch: number = 0;
  // Pools already released (a dispose and a late load continuation may both
  // observe the same pool; it must be released exactly once).
  private releasedPools: Set<media.SoundPool> = new Set();

  private ready: boolean = false;
  // Numeric, process-local only: requested / dispatched / cold-or-stale / failed.
  private counts: number[] = [0, 0, 0, 0];
  diagnostics(): string { return this.counts.join('/'); }

  /** Preload without playing: editor attachment must never make a sound. */
  prewarm(context: InputMethodExtensionContext, allowed: () => boolean): void {
    if (!allowed()) return;
    const epoch = this.epoch;
    if (!this.loading) {
      this.loading = this.load(context, epoch).catch(() => {
        if (epoch === this.epoch) {
          this.counts[3]++;
          this.ready = false;
          this.discardPool();
          this.loading = undefined;
        }
      });
    }
  }

  play(context: InputMethodExtensionContext, allowed: () => boolean, volume: number = 0.18): void {
    if (!allowed()) return;
    this.counts[0]++;
    this.prewarm(context, allowed);
    // Never queue clicks behind a cold load: a burst of delayed clicks is worse
    // than visual-only feedback for the first key. No input waits on audio.
    if (!this.ready || !this.pool || this.sound < 0) { this.counts[2]++; return; }
    const gain = Math.max(0, Math.min(0.3, Number.isFinite(volume) ? volume : 0.18));
    this.counts[1]++;
    this.pool.play(this.sound, { leftVolume: gain, rightVolume: gain }).catch(() => { this.counts[3]++; });
  }

  /** Revocation/detach: release the pool now and make any in-flight load a no-op. */
  async dispose(): Promise<void> {
    this.epoch++;
    this.ready = false;
    this.loading = undefined;
    const pool = this.pool;
    this.pool = undefined;
    this.sound = -1;
    if (pool) await this.releasePool(pool);
  }

  private discardPool(): void {
    const pool = this.pool;
    this.pool = undefined;
    this.sound = -1;
    if (pool) this.releasePool(pool).catch(() => {});
  }

  private async load(context: InputMethodExtensionContext, epoch: number): Promise<void> {
    const pool = await media.createSoundPool(2, { usage: audio.StreamUsage.STREAM_USAGE_MUSIC, rendererFlags: 0 });
    if (epoch !== this.epoch) {
      // dispose() ran while the pool was being created: release it unplayed.
      await this.releasePool(pool);
      return;
    }
    this.pool = pool;
    let timer: number = -1;
    let timedOut: boolean = false;
    let finishReady: () => void = () => {};
    const ready = new Promise<void>((resolve) => { finishReady = resolve; });
    try {
      pool.on('loadComplete', () => { clearTimeout(timer); finishReady(); });
      timer = setTimeout(() => {
        timedOut = true;
        finishReady();
      }, 1500);
      const fd = await context.resourceManager.getRawFd('ime_click.wav');
      try {
        if (epoch !== this.epoch) { await this.releasePool(pool); return; }
        const loaded = await pool.load(fd.fd, fd.offset, fd.length);
        if (epoch !== this.epoch) {
          // dispose() ran while the sample was loading: never play this pool.
          await this.releasePool(pool);
          return;
        }
        this.sound = loaded;
        await ready;
        if (epoch === this.epoch && !timedOut) this.ready = true;
        if (timedOut) throw new Error('sound preload timeout');
      } finally {
        await context.resourceManager.closeRawFd('ime_click.wav');
      }
    } finally {
      clearTimeout(timer);
    }
    if (epoch !== this.epoch) await this.releasePool(pool);
  }

  private async releasePool(pool: media.SoundPool): Promise<void> {
    if (this.releasedPools.has(pool)) return;
    this.releasedPools.add(pool);
    if (this.pool === pool) {
      this.pool = undefined;
      this.sound = -1;
    }
    try { await pool.release(); } catch (_) {}
  }
}

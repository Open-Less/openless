import { media } from '@kit.MediaKit';
import { audio } from '@kit.AudioKit';
import { InputMethodExtensionContext } from '@kit.IMEKit';

// One small local sound, shared across key presses. No recording or network.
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

  play(context: InputMethodExtensionContext, allowed: () => boolean): void {
    if (!allowed()) return;
    const epoch = this.epoch;
    if (!this.loading) {
      this.loading = this.load(context, epoch).catch(() => {
        if (epoch === this.epoch) {
          this.discardPool();
          this.loading = undefined;
        }
      });
    }
    const ready = this.loading;
    if (!ready) return;
    ready.then(() => {
      if (epoch !== this.epoch || !allowed()) return;
      const pool = this.pool;
      const sound = this.sound;
      if (pool && sound >= 0) pool.play(sound, { leftVolume: 0.18, rightVolume: 0.18 }).catch(() => {});
    }).catch(() => {});
  }

  /** Revocation/detach: release the pool now and make any in-flight load a no-op. */
  async dispose(): Promise<void> {
    this.epoch++;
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
    if (pool) pool.release().catch(() => {});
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
    let finishReady: () => void = () => {};
    const ready = new Promise<void>((resolve) => { finishReady = resolve; });
    try {
      pool.on('loadComplete', () => { clearTimeout(timer); finishReady(); });
      timer = setTimeout(() => {
        if (epoch === this.epoch) this.sound = -1;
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

import { media } from '@kit.MediaKit';
import { fileIo as fs } from '@kit.CoreFileKit';

class PlaybackResource {
  player?: media.AVPlayer;
  cancelInitialization?: () => void;
  readonly file: fs.File;
  constructor(file: fs.File) { this.file = file; }
}

/** Plays the private archive directly: no second copy of a deleted recording. */
export class AudioPlayback {
  private current?: PlaybackResource;
  private opening: Promise<void> = Promise.resolve();
  private generation: number = 0;

  async play(path: string, size: number, onState: (playing: boolean) => void): Promise<void> {
    const stopped = this.stop();
    const generation = this.generation;
    const opening = stopped.then(async () => {
      if (generation !== this.generation) return;
      const resource = new PlaybackResource(await fs.open(path, fs.OpenMode.READ_ONLY));
      this.current = resource;
      if (generation === this.generation) resource.player = await media.createAVPlayer();
    });
    this.opening = opening.catch(() => {});
    try {
      await opening;
      const resource = this.current;
      const player = resource?.player;
      if (!resource || !player || generation !== this.generation) return;
      const finish = (): void => {
        if (generation !== this.generation) return;
        this.stop();
        onState(false);
      };
      let initialized: () => void = () => {};
      const ready = new Promise<boolean>((resolve: (value: boolean) => void) => {
        initialized = () => resolve(true);
        resource.cancelInitialization = () => resolve(false);
      });
      player.on('stateChange', (state: string) => {
        if (state === 'initialized') initialized();
        else if (state === 'completed' || state === 'error') finish();
      });
      player.on('error', finish);
      player.fdSrc = { fd: resource.file.fd, offset: 0, length: size };
      if (player.state === 'initialized') initialized();
      if (!(await ready) || generation !== this.generation) return;
      resource.cancelInitialization = undefined;
      await player.prepare();
      if (generation !== this.generation) return;
      await player.play();
      if (generation === this.generation) onState(true);
    } catch (error) {
      if (generation !== this.generation) return;
      await this.stop();
      throw new Error((error as Error).message);
    }
  }

  stop(): Promise<void> {
    this.generation++;
    this.opening = this.opening.then(async () => {
      const resource = this.current;
      this.current = undefined;
      if (!resource) return;
      resource.cancelInitialization?.();
      try {
        await resource.player?.release();
      } catch (_) {
        console.warn('[OpenLess] archived player release failed');
      } finally {
        try { await fs.close(resource.file); } catch (_) {
          console.warn('[OpenLess] archived recording descriptor close failed');
        }
      }
    });
    return this.opening;
  }
}

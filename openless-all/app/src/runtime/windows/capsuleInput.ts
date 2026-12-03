import type { CapsuleInputRect } from '../../lib/capsuleInputRegions';
import { getRuntimeEnvironment } from '../environment';
import { invokeOrPreview } from '../transport';

export function setCapsuleInteractiveRegions(rects: CapsuleInputRect[]): Promise<void> {
  const { host, os } = getRuntimeEnvironment();
  if (host !== 'tauri' || os !== 'mac') return Promise.resolve();
  return invokeOrPreview('set_capsule_interactive_regions', { rects }, () => undefined);
}

export function createCapsuleRegionPublisher(write = setCapsuleInteractiveRegions) {
  let version = 0;
  let tail = Promise.resolve();
  return (rects: CapsuleInputRect[]) => {
    const next = ++version;
    const result = tail
      .catch(() => undefined)
      .then(async () => {
        if (next === version) await write(rects);
      });
    tail = result;
    return result;
  };
}

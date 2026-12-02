import type { StylePack } from '../api/contracts';
import { listStylePacks } from '../api/style-packs';

let cachedStylePacks: StylePack[] | null = null;
let inflight: Promise<StylePack[] | null> | null = null;

export function readCachedStylePacks(): StylePack[] | null {
  return cachedStylePacks;
}

export function writeCachedStylePacks(packs: StylePack[]): void {
  cachedStylePacks = packs;
}

export function preloadStylePacks(): Promise<StylePack[] | null> {
  if (cachedStylePacks !== null) return Promise.resolve(cachedStylePacks);
  inflight ??= listStylePacks()
    .then((listed) => {
      cachedStylePacks = listed;
      return listed;
    })
    .catch(() => null)
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

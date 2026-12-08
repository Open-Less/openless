import type { DictationSession, StylePack } from './types';

/** Returns session.stylePackId if still present in allPacks (including disabled), else undefined. */
export function resolveRepolishRetryPackId(
  session: Pick<DictationSession, 'stylePackId'>,
  allPacks: StylePack[] | null,
): string | undefined {
  if (!session.stylePackId || !allPacks) return undefined;
  return allPacks.some((pack) => pack.id === session.stylePackId) ? session.stylePackId : undefined;
}

export { stylePackDisplayName as packDisplayName } from './stylePackPresentation';

export function defaultPackId(packs: StylePack[]): string {
  return packs.find((pack) => pack.active)?.id || packs[0]?.id || '';
}

/** Resolves session.stylePackId, falling back to the active or first enabled pack. */
export function resolveRepolishRetryPackIdWithFallback(
  session: Pick<DictationSession, 'stylePackId'>,
  allPacks: StylePack[] | null,
  enabledPacks: StylePack[],
): string | undefined {
  return (
    (resolveRepolishRetryPackId(session, allPacks) ?? defaultPackId(enabledPacks)) || undefined
  );
}

// Thin ETS wrapper over ImeIdiomThuoclCore.ts (review294 rename of .ts core; canonical core).
// This file contains NO scoring / sorting / caching logic of its own: it
// only loads rawfile shards via ResourceManager (the same getRawFileContent
// pattern as RimeClient.ets prepareNativeLexicon, lines 282-309) and
// delegates recall+merge to the core. Wiring point in InputSession.ets:
// localWords() currently appends optionalPackHit to vocabulary matches;
// after resources are ready, append idiomWords(encoding) the same way.
import { resourceManager } from '@kit.LocalizationKit';
import { util } from '@kit.ArkTS';
import {
  IdiomShardCache, IdiomHit, IdiomOpts, IdiomQueryToken, IdiomAsyncResult, ExistingCandidate,
  mergeCandidates,
} from './ImeIdiomThuoclCore';

export const IDIOM_RAWFILE_DIR: string = 'ime-idiom-thuocl';

let sharedCache: IdiomShardCache | undefined = undefined;
let rawfileLoaderInstalled: boolean = false;

// The shared cache must never stay on the inert empty loader: InputSession
// calls idiomWordsSync() before any explicit init, and the old default
// loader returned '' forever, so cold sync misses never warmed. The real
// rawfile loader is installed by initIdiomCache() once InputSession holds
// a context (first vocabularyDir()/attach path). The empty default remains
// only as a fail-closed placeholder until then.
export function idiomCache(loader?: (key: string) => Promise<string>): IdiomShardCache {
  if (!sharedCache) {
    sharedCache = new IdiomShardCache(loader ?? (async (key: string): Promise<string> => ''));
  } else if (loader) {
    sharedCache.setLoader(loader);
  }
  return sharedCache;
}

export function idiomFocusChanged(focusId: string): void {
  idiomCache().setFocus(focusId);
}

export function captureIdiomToken(input: string): IdiomQueryToken {
  return idiomCache().captureToken(input);
}

export function idiomTokenCurrent(token: IdiomQueryToken): boolean {
  return idiomCache().isTokenCurrent(token);
}

// ResourceManager loader factory: reads one shard from
// rawfile/ime-idiom-thuocl/shards/. Mirrors RimeClient getRawFileContent usage.
// No other rawfile is read at startup: only shards/ is packaged.
export function makeRawfileLoader(resources: resourceManager.ResourceManager): (key: string) => Promise<string> {
  const decoder = util.TextDecoder.create('utf-8');
  return async (key: string): Promise<string> => {
    const bytes = await resources.getRawFileContent(IDIOM_RAWFILE_DIR + '/shards/' + key + '.tsv');
    return decoder.decodeToString(bytes);
  };
}

// Install the real rawfile loader exactly once per process. This only
// swaps the loader closure (no file is read here), so repeated calls are
// no-ops and cannot re-trigger a failed startup load. Actual shard reads
// happen lazily in the core cache on a >=2-char query, are single-flight
// per shard, and are cached on success.
export function initIdiomCache(resources: resourceManager.ResourceManager): void {
  if (rawfileLoaderInstalled) return;
  rawfileLoaderInstalled = true;
  idiomCache(makeRawfileLoader(resources));
}

// Synchronous hot path: cached shards only, never blocks.
export function idiomWordsSync(query: string, opts?: IdiomOpts, prefixes?: Set<string>): string[] {
  // review294 minimal-fix F2: production localWords() concatenates these
  // words verbatim (mergeCandidates/mergeCandidatesArkTs are not used on
  // that path). queryEntries returns every prefix hit (measured: 'an'->42).
  // Bound the exported words to the core's published top-N (IDIOM_TOPN=8);
  // hits arrive score-sorted from queryEntries, so slice keeps the best.
  // Callers needing scores/full hits keep idiomHitsSync() below.
  return idiomCache().querySync(query, opts).slice(0, 8).map((h: IdiomHit): string => {
    if (prefixes && h.kind === 'prefix') prefixes.add(h.word);
    return h.word;
  });
}

export function idiomHitsSync(query: string, opts?: IdiomOpts): IdiomHit[] {
  return idiomCache().querySync(query, opts);
}

export function idiomShardCachedForQuery(query: string): boolean {
  return idiomCache().isShardCachedForQuery(query);
}

// Async recall for the cold path (e.g. prefetch after a keystroke).
export async function idiomWordsAsync(query: string, opts?: IdiomOpts): Promise<IdiomHit[]> {
  const r = await idiomCache().queryAsync(query, opts);
  return r.stale ? [] : r.hits;
}

// Cold-first-input recall: loads the (possibly uncached) shard and returns
// hits only if the captured token (version+input+focus) is still current
// when the shard lands. This is the callback InputSession re-validates
// again (generation/client/focus/encoding) before presenting.
export async function idiomWordsAsyncValidated(
  query: string, token: IdiomQueryToken, opts?: IdiomOpts,
): Promise<IdiomAsyncResult> {
  return idiomCache().queryAsyncValidated(query, token, opts);
}

// ETS-side merge entry delegating to the canonical core.
export function mergeCandidatesArkTs(
  existing: ExistingCandidate[], idiomHits: IdiomHit[], opts?: IdiomOpts,
): string[] {
  return mergeCandidates(existing, idiomHits, opts);
}

// Thin ETS wrapper over ImeMedicalThuoclCore.ts. Source: THUOCL medical
// vocabulary, MIT, commit a30ce79d895d01ab5132a5c74c29703ff7efb4cc, 18749
// entries (rawfile/ime-medical-thuocl/). Loads shards via ResourceManager
// (same getRawFileContent pattern as ImeIdiomThuocl.ets) and delegates all
// recall/scoring to the core. Default recall is on: no switch gates it.
import { resourceManager } from '@kit.LocalizationKit';
import { util } from '@kit.ArkTS';
import {
  MedicalShardCache, MedicalHit, MedicalOpts, MedicalQueryToken, MedicalAsyncResult,
  ExistingCandidate, mergeCandidates, firstPlaceWord, reorderCandidatesMedicalPriority,
} from './ImeMedicalThuoclCore';

export const MEDICAL_RAWFILE_DIR: string = 'ime-medical-thuocl';

let sharedCache: MedicalShardCache | undefined = undefined;
let rawfileLoaderInstalled: boolean = false;

export function medicalCache(loader?: (key: string) => Promise<string>): MedicalShardCache {
  if (!sharedCache) {
    sharedCache = new MedicalShardCache(loader ?? (async (key: string): Promise<string> => ''));
  } else if (loader) {
    sharedCache.setLoader(loader);
  }
  return sharedCache;
}

export function medicalFocusChanged(focusId: string): void {
  medicalCache().setFocus(focusId);
}

export function captureMedicalToken(input: string): MedicalQueryToken {
  return medicalCache().captureToken(input);
}

export function medicalTokenCurrent(token: MedicalQueryToken): boolean {
  return medicalCache().isTokenCurrent(token);
}

export function makeMedicalRawfileLoader(resources: resourceManager.ResourceManager): (key: string) => Promise<string> {
  const decoder = util.TextDecoder.create('utf-8');
  return async (key: string): Promise<string> => {
    const bytes = await resources.getRawFileContent(MEDICAL_RAWFILE_DIR + '/shards/' + key + '.tsv');
    return decoder.decodeToString(bytes);
  };
}

// Install the real rawfile loader exactly once per process. No file is
// read here; shard reads stay lazy/single-flight in the core cache.
export function initMedicalCache(resources: resourceManager.ResourceManager): void {
  if (rawfileLoaderInstalled) return;
  rawfileLoaderInstalled = true;
  medicalCache(makeMedicalRawfileLoader(resources));
}

// Synchronous hot path: cached shards only, never blocks. Mirrors the
// idiom wrapper bound (top-8) so localWords() stays bounded.
export function medicalWordsSync(query: string, opts?: MedicalOpts): string[] {
  return medicalCache().querySync(query, opts).slice(0, 8).map((h: MedicalHit): string => h.word);
}

export function medicalHitsSync(query: string, opts?: MedicalOpts): MedicalHit[] {
  return medicalCache().querySync(query, opts);
}

// The word (if any) promoted to first place for this exact query.
export function medicalFirstWordSync(query: string, opts?: MedicalOpts): string {
  return firstPlaceWord(medicalCache().querySync(query, opts));
}

export function medicalShardCachedForQuery(query: string): boolean {
  return medicalCache().isShardCachedForQuery(query);
}

export async function medicalWordsAsyncValidated(
  query: string, token: MedicalQueryToken, opts?: MedicalOpts,
): Promise<MedicalAsyncResult> {
  return medicalCache().queryAsyncValidated(query, token, opts);
}

export function mergeMedicalCandidatesArkTs(
  existing: ExistingCandidate[], medicalHits: MedicalHit[], opts?: MedicalOpts,
): string[] {
  return mergeCandidates(existing, medicalHits, opts);
}

// Display reorder behind the leader (see core reorderCandidatesMedicalPriority).
// `isMedicalText` is injectable so InputSession can judge membership with the
// same medicalWordsSync() recall it already uses; default: THUOCL hits.
export function reorderCandidatesMedicalPriorityArkTs<T>(rows: T[], text: (row: T) => string,
  encoding: string, enabled: boolean,
  isMedicalText?: (word: string) => boolean): T[] {
  // NB: parenthesize the fallback arrow — an unparenthesized `?? arrow`
  // is rejected by the TS transpiler used by the recall tests (and is
  // fragile in ArkTS). ArkTS also does not allow a generic call
  // expression, so the core type param is inferred here.
  const medical = isMedicalText ?? ((word: string): boolean => medicalWordsSync(encoding).includes(word));
  return reorderCandidatesMedicalPriority(rows, text, medical, enabled);
}

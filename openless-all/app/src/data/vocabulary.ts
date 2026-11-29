import type { DictionaryEntry } from '../api/contracts';
import { listVocab } from '../api/vocabulary';

let cachedVocabEntries: DictionaryEntry[] | null = null;
let inflight: Promise<DictionaryEntry[] | null> | null = null;

export function readCachedVocabEntries(): DictionaryEntry[] | null {
  return cachedVocabEntries;
}

export function writeCachedVocabEntries(entries: DictionaryEntry[]): void {
  cachedVocabEntries = entries;
}

export function preloadVocabEntries(): Promise<DictionaryEntry[] | null> {
  if (cachedVocabEntries !== null) return Promise.resolve(cachedVocabEntries);
  inflight ??= listVocab()
    .then((entries) => {
      cachedVocabEntries = entries;
      return entries;
    })
    .catch(() => null)
    .finally(() => {
      inflight = null;
    });
  return inflight;
}

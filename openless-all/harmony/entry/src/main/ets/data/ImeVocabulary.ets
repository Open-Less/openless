import fs from '@ohos.file.fs';
import { i18n } from '@kit.LocalizationKit';
import { knownOptionalPack, OPTIONAL_PACKS, OptionalPackInfo, OptionalPackRow, optionalPackKey, optionalPackName, parseOptionalPack } from './ImeOptionalPacks';
import { pinyinComplete } from '../inputmethod/PinyinSyllables';

export interface LocalWord {
  text: string;
  code: string;
  enabled: boolean;
  selections?: number;
  alternateCodes?: string[];
}

function learnedCount(word: LocalWord): number {
  const count = word.selections ?? 1;
  return Number.isSafeInteger(count) && count > 0 ? Math.min(count, 65535) : 1;
}

export interface LocalPack {
  id: string;
  name: string;
  enabled: boolean;
  words: LocalWord[];
}

export function optionalPackList(dir: string): OptionalPackInfo[] {
  let data = new LocalVocabulary();
  try { data = ImeVocabulary.read(dir); } catch (_) { data = new LocalVocabulary(); }
  const result: OptionalPackInfo[] = [];
  for (const known of OPTIONAL_PACKS) {
    const found = data.packs.find((pack: LocalPack): boolean => pack.id === optionalPackKey(known.id));
    result.push({ id: known.id, name: known.name, count: found ? found.words.length : 0, enabled: found ? found.enabled : false });
  }
  return result;
}

export async function installOptionalPack(dir: string, id: string, bytes: Uint8Array): Promise<number> {
  const packId = optionalPackKey(id);
  const rows = parseOptionalPack(bytes, id);
  let count = 0;
  ImeVocabulary.update(dir, (data: LocalVocabulary): boolean => {
    const previous = data.packs.find((pack: LocalPack): boolean => pack.id === packId);
    const replacement: LocalPack = { id: packId, name: optionalPackName(id), enabled: true,
      words: rows.map((row: OptionalPackRow): LocalWord => ({ text: row.text, code: row.code, enabled: true })) };
    if (previous) data.packs.splice(data.packs.indexOf(previous), 1, replacement);
    else data.packs.push(replacement);
    count = rows.length;
    return true;
  });
  return count;
}

export async function enableOptionalPack(dir: string, id: string, enabled: boolean): Promise<boolean> {
  const packId = optionalPackKey(id);
  if (!knownOptionalPack(packId)) return false;
  let applied = false;
  try {
    ImeVocabulary.update(dir, (data: LocalVocabulary): boolean => {
      const pack = data.packs.find((item: LocalPack): boolean => item.id === packId);
      if (!pack) return false;
      if (pack.enabled === enabled) { applied = true; return true; }
      pack.enabled = enabled;
      applied = true;
      return true;
    });
    return applied;
  } catch (_) { return false; }
}

export function optionalPackHit(dir: string, raw: string): string {
  const query = raw.toLowerCase().replace(/'/g, '');
  if (!query) return '';
  try {
    const data = ImeVocabulary.read(dir);
    const full: Map<string, Set<string>> = new Map<string, Set<string>>();
    const initials: Map<string, Set<string>> = new Map<string, Set<string>>();
    const firstFull: Map<string, Set<string>> = new Map<string, Set<string>>();
    for (const pack of data.packs) {
      if (!pack.enabled || !knownOptionalPack(pack.id)) continue;
      for (const word of pack.words) {
        if (!word.enabled) continue;
        const syllables = word.code.split(' ');
        if (syllables.length < 2 || syllables.length > 12) continue;
        let valid = true;
        for (const syllable of syllables) {
          if (!/^[a-z]+$/.test(syllable) || (!pinyinComplete(syllable) && syllable !== 'lue')) { valid = false; break; }
        }
        if (!valid || Array.from(word.text).length !== syllables.length) continue;
        const joined = syllables.join('');
        addCandidate(full, joined, word.text);
        if (syllables.length >= 3) {
          let shortCode = '';
          for (const syllable of syllables) shortCode += syllable[0];
          addCandidate(initials, shortCode, word.text);
          let mixed = syllables[0];
          for (let index = 1; index < syllables.length; index++) mixed += syllables[index][0];
          addCandidate(firstFull, mixed, word.text);
        }
      }
    }
    return uniqueHit(full, query) || uniqueHit(initials, query) || uniqueHit(firstFull, query);
  } catch (_) { return ''; }
}

function addCandidate(index: Map<string, Set<string>>, code: string, word: string): void {
  let values = index.get(code);
  if (!values) { values = new Set<string>(); index.set(code, values); }
  values.add(word);
}

function uniqueHit(index: Map<string, Set<string>>, code: string): string {
  const values = index.get(code);
  if (!values || values.size !== 1) return '';
  for (const value of values) return value;
  return '';
}

export class LocalVocabulary {
  // Automatic learning is always on; the flag is kept only so old files parse.
  learning: boolean = true;
  learned: LocalWord[] = [];
  packs: LocalPack[] = [];
}

// Separate from cloud-synced presets and Rime's opaque user database.
export class ImeVocabulary {
  static readonly learnedLimit: number = 2000;
  private chainText: string = '';
  private chainCode: string = '';
  private chainNext: string = '';

  clearChain(): void {
    this.chainText = '';
    this.chainCode = '';
    this.chainNext = '';
  }

  // Only confirmed segments of one still-open composition may form a new word.
  confirmedSegment(dir: string, text: string, consumed: string, before: string, after: string): void {
    const linked = before !== '' && this.chainNext === before;
    const joined = (linked ? this.chainText : '') + text;
    const code = (linked ? this.chainCode : '') + consumed;
    this.clearChain();
    if (!dir || !text || !consumed || !/^[a-z']{1,64}$/.test(code) || !/^\p{Unified_Ideograph}{1,16}$/u.test(joined)) return;
    if (after) {
      this.chainText = joined;
      this.chainCode = code;
      this.chainNext = after;
    } else if (linked) {
      this.remember(dir, joined, code, false, true);
    }
  }
  private static path(dir: string): string { return dir + '/ime-local-words-v1.json'; }

  // One-time rescue for installs written before the vocabulary lived in the
  // shared data group: each process used to write to its own filesDir, so
  // the IME extension's learned words were invisible to the main app (and
  // vice versa). When the shared file does not exist yet, copy this
  // process's legacy file over verbatim. Never overwrites shared data.
  static migrateLegacy(primaryDir: string, legacyDir: string): void {
    if (!primaryDir || !legacyDir || primaryDir === legacyDir) return;
    try {
      const target = ImeVocabulary.path(primaryDir);
      if (fs.accessSync(target)) return;
      const legacy = ImeVocabulary.path(legacyDir);
      if (!fs.accessSync(legacy)) return;
      const text = fs.readTextSync(legacy);
      if (!text || text.length === 0) return;
      // Validate before publishing so a corrupt legacy file cannot poison
      // the shared store.
      const parsed = JSON.parse(text) as LocalVocabulary;
      if (!Array.isArray(parsed.learned) && !Array.isArray(parsed.packs)) return;
      const tmp = target + '.tmp';
      const file = fs.openSync(tmp, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
      try {
        fs.writeSync(file.fd, text);
      } finally { fs.closeSync(file); }
      fs.renameSync(tmp, target);
    } catch (_) { /* Migration is best-effort; reads fall back to empty. */ }
  }

  static read(dir: string): LocalVocabulary {
    const path = ImeVocabulary.path(dir);
    if (!fs.accessSync(path)) return new LocalVocabulary();
    const data = JSON.parse(fs.readTextSync(path)) as LocalVocabulary;
    // Migrate old files: learning is on regardless of any stored switch.
    data.learning = true;
    if (!Array.isArray(data.learned)) data.learned = [];
    if (!Array.isArray(data.packs)) data.packs = [];
    return data;
  }

  // The extension and the page can be in separate processes. Read under the
  // writer lock and atomically publish so a stale page cannot undo new commits.
  static update(dir: string, change: (data: LocalVocabulary) => boolean): LocalVocabulary {
    const path = ImeVocabulary.path(dir);
    const lock = fs.openSync(path + '.lock', fs.OpenMode.CREATE | fs.OpenMode.READ_WRITE);
    try {
      lock.tryLock(true);
      const data = ImeVocabulary.read(dir);
      data.learning = true;
      if (!change(data)) return data;
      data.learning = true;
      const tmp = path + '.tmp';
      const file = fs.openSync(tmp, fs.OpenMode.CREATE | fs.OpenMode.WRITE_ONLY | fs.OpenMode.TRUNC);
      try {
        fs.writeSync(file.fd, JSON.stringify(data));
      } finally { fs.closeSync(file); }
      fs.renameSync(tmp, path);
      return data;
    } finally { fs.closeSync(lock); }
  }

  static word(text: string): LocalWord {
    let code = text;
    try {
      code = i18n.Transliterator.getInstance('Han-Latin').transform(text).normalize('NFD');
    } catch (_) { /* Latin abbreviations also work without transliteration. */ }
    return { text, code: code.toLowerCase().replace(/[^a-z0-9]/g, ''), enabled: true };
  }

  private snapshot: LocalVocabulary = new LocalVocabulary();
  private stamp: string = '';
  private refresh(dir: string): LocalVocabulary {
    const path = ImeVocabulary.path(dir);
    const stat = fs.accessSync(path) ? fs.statSync(path) : undefined;
    const stamp = stat ? stat.ino.toString() + '/' + (stat.mtimeNs?.toString() ?? stat.mtime.toString()) : '';
    if (stamp !== this.stamp) {
      this.snapshot = ImeVocabulary.read(dir);
      this.stamp = stamp;
    }
    return this.snapshot;
  }

  matches(dir: string, input: string): string[] {
    const code = input.toLowerCase().replace(/'/g, '');
    if (code.length < 2) return [];
    const result: string[] = [];
    try {
      const data = this.refresh(dir);
      const collect = (exact: boolean): void => {
        for (const word of data.learned) {
          if (result.length >= 5) return;
          if (!word.enabled) continue;
          const primary = exact ? word.code === code : word.code.startsWith(code);
          if ((primary || word.alternateCodes?.some((alt: string): boolean => exact ? alt === code : alt.startsWith(code))) &&
            !result.includes(word.text)) result.push(word.text);
        }
      };
      // Reserve the first learned slots for this code before prefix predictions.
      collect(true);
      if (result.length < 5) collect(false);
      // Optional OPENLESS1 packs store spaced codes ('li he qi'); the
      // generic prefix match above would surface them on a partial
      // first syllable (e.g. 'li') and bypass optionalPackHit's
      // exact/unique gate at commit time. Exclude only spaced-code
      // words of known optional packs so a legacy preset pack that
      // happens to share the 'medical' id keeps its joined codes.
      for (const pack of data.packs) {
        if (!pack.enabled || result.length >= 5) continue;
        const optional = knownOptionalPack(pack.id);
        for (const word of pack.words) {
          if (result.length >= 5) break;
          if (optional && word.code.includes(' ')) continue;
          if (word.enabled && word.code.startsWith(code) && !result.includes(word.text)) result.push(word.text);
        }
      }
    } catch (_) { return []; }
    return result;
  }

  remember(dir: string, text: string, input: string, existingOnly: boolean = false, joined: boolean = false): void {
    if (!/^\p{Unified_Ideograph}{2,16}$/u.test(text) || !/^[a-z']{2,64}$/.test(input)) return;
    try {
      ImeVocabulary.update(dir, (data: LocalVocabulary): boolean => {
        const index = data.learned.findIndex((w: LocalWord) => w.text === text);
        const code = input.replace(/'/g, '');
        if (code.length < 2) return false;
        let word: LocalWord = { text, code, enabled: true, selections: 1 };
        if (index >= 0) {
          word = data.learned[index];
          if (!word.enabled) return false;
          const alternate = word.alternateCodes ?? [];
          const newCode = word.code !== code && !alternate.includes(code);
          // Only a confirmed multi-segment selection can teach a second spelling.
          // Prefix recalls must not create aliases. Keep one toggle per word.
          if (newCode) {
            if (!joined || existingOnly || alternate.length >= 3) return false;
            word.alternateCodes = alternate.concat([code]);
          }
          const count = learnedCount(word);
          if (!newCode && index === 0 && count === 65535) return false;
          word.selections = Math.min(count + 1, 65535);
          data.learned.splice(index, 1);
        } else if (existingOnly || data.learned.length >= ImeVocabulary.learnedLimit) return false;
        // Sort once at confirmation, not on every keystroke. Stable ties
        // preserve the most recent confirmation and legacy list order.
        data.learned.unshift(word);
        data.learned.sort((a: LocalWord, b: LocalWord): number => learnedCount(b) - learnedCount(a));
        return true;
      });
    } catch (_) { /* Learning must never interrupt commit acknowledgement. */ }
  }
}

import fs from '@ohos.file.fs';
import { i18n } from '@kit.LocalizationKit';

export interface LocalWord {
  text: string;
  code: string;
  enabled: boolean;
}

export interface LocalPack {
  id: string;
  name: string;
  enabled: boolean;
  words: LocalWord[];
}

export class LocalVocabulary {
  // Automatic learning is always on; the flag is kept only so old files parse.
  learning: boolean = true;
  learned: LocalWord[] = [];
  packs: LocalPack[] = [];
}

// Separate from cloud-synced presets and Rime's opaque user database.
export class ImeVocabulary {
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
      const collect = (words: LocalWord[]): void => {
        for (const word of words) {
          if (result.length >= 5) return;
          if (word.enabled && word.code.startsWith(code) && !result.includes(word.text)) result.push(word.text);
        }
      };
      collect(data.learned);
      for (const pack of data.packs) if (pack.enabled) collect(pack.words);
    } catch (_) { return []; }
    return result;
  }

  remember(dir: string, text: string, input: string): void {
    if (!/^[\u3400-\u9fff]{2,16}$/.test(text) || !/^[a-z']{2,64}$/.test(input)) return;
    try {
      ImeVocabulary.update(dir, (data: LocalVocabulary): boolean => {
        if (data.learned.some((w: LocalWord) => w.text === text)) return false;
        if (data.learned.length >= 500) return false;
        data.learned.unshift({ text, code: input.replace(/'/g, ''), enabled: true });
        return true;
      });
    } catch (_) { /* Learning must never interrupt commit acknowledgement. */ }
  }
}

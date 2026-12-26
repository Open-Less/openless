import { pinyinComplete } from '../inputmethod/PinyinSyllables';

export interface OptionalPackInfo {
  id: string;
  name: string;
  /**
   * Two different counts share this field on purpose-free ground:
   * - In OPTIONAL_PACKS (the built-in catalog): the number of entries
   *   available to import for this category (see join117 verification:
   *   16 packs / 1417 entries parsed from the shipped TSV sources).
   * - In the list returned by optionalPackList() (ImeVocabulary): the
   *   number of entries actually installed on this device (0 when the
   *   namespaced pack is absent). Never read one as the other; the UI
   *   shows catalogCount (available) beside the installed count.
   */
  count: number;
  enabled: boolean;
  /** Built-in available entry count; mirrors count in the catalog. */
  catalogCount?: number;
  /** Top-level display category: 行业专业 / 生活出行 / 文化兴趣. */
  category?: string;
  /** True only when the namespaced pack exists in local storage. */
  installed?: boolean;
}

export interface OptionalPackRow {
  code: string;
  text: string;
}

// Built-in catalog counts are the verified entry counts of the 16
// OPENLESS1 sources (join117.log: 1417 entries in total). They describe
// what can be imported, not what is installed; installed state is read
// from local storage by optionalPackList() / the page, never inferred
// from these numbers. Categories partition the 16 packs disjointly:
// 行业专业 9 packs / 779 entries, 生活出行 4 packs / 320 entries,
// 文化兴趣 3 packs / 318 entries (779 + 320 + 318 = 1417).
export const OPTIONAL_PACK_GROUPS: string[] = ['行业专业', '生活出行', '文化兴趣'];

export const OPTIONAL_PACKS: OptionalPackInfo[] = [
  { id: 'software', name: '软件', count: 116, enabled: false, catalogCount: 116, category: '行业专业' },
  { id: 'medical', name: '医学扩展', count: 104, enabled: false, catalogCount: 104, category: '行业专业' },
  { id: 'machinery', name: '机械', count: 100, enabled: false, catalogCount: 100, category: '行业专业' },
  { id: 'education', name: '教育', count: 82, enabled: false, catalogCount: 82, category: '行业专业' },
  { id: 'accounting', name: '财会', count: 76, enabled: false, catalogCount: 76, category: '行业专业' },
  { id: 'law', name: '法律', count: 76, enabled: false, catalogCount: 76, category: '行业专业' },
  { id: 'office', name: '办公', count: 75, enabled: false, catalogCount: 75, category: '行业专业' },
  { id: 'electrical', name: '电气', count: 75, enabled: false, catalogCount: 75, category: '行业专业' },
  { id: 'construction', name: '建筑', count: 75, enabled: false, catalogCount: 75, category: '行业专业' },
  { id: 'automotive', name: '汽车', count: 75, enabled: false, catalogCount: 75, category: '生活出行' },
  { id: 'digital', name: '数码', count: 75, enabled: false, catalogCount: 75, category: '生活出行' },
  { id: 'cooking', name: '烹饪', count: 85, enabled: false, catalogCount: 85, category: '生活出行' },
  { id: 'travel', name: '旅行', count: 85, enabled: false, catalogCount: 85, category: '生活出行' },
  { id: 'photography', name: '摄影', count: 148, enabled: false, catalogCount: 148, category: '文化兴趣' },
  { id: 'music', name: '音乐', count: 85, enabled: false, catalogCount: 85, category: '文化兴趣' },
  { id: 'sports', name: '运动', count: 85, enabled: false, catalogCount: 85, category: '文化兴趣' }
];

/** Built-in available entries for id, or -1 when the id is not catalogued (unknown is never reported as 0). */
export function optionalPackCatalogCount(id: string): number {
  const raw = id.startsWith(OPTIONAL_NAMESPACE) ? optionalPackId(id) : id;
  for (const pack of OPTIONAL_PACKS) {
    if (pack.id === raw) return pack.catalogCount ?? pack.count;
  }
  return -1;
}

/** Total built-in available entries across the catalog (1417). */
export function optionalPackCatalogTotal(): number {
  let total = 0;
  for (const pack of OPTIONAL_PACKS) total += pack.catalogCount ?? pack.count;
  return total;
}

/** Display category for id, or '' when the id is not catalogued. */
export function optionalPackCategory(id: string): string {
  const raw = id.startsWith(OPTIONAL_NAMESPACE) ? optionalPackId(id) : id;
  for (const pack of OPTIONAL_PACKS) {
    if (pack.id === raw) return pack.category ?? '';
  }
  return '';
}

/** Catalog entries belonging to one display category, in catalog order. */
export function optionalPacksInCategory(category: string): OptionalPackInfo[] {
  return OPTIONAL_PACKS.filter((pack: OptionalPackInfo): boolean => (pack.category ?? '') === category);
}

const PACK_IDS: Set<string> = new Set<string>(OPTIONAL_PACKS.map((pack: OptionalPackInfo): string => pack.id));
const EXTRA_SYLLABLES: Set<string> = new Set<string>(['lue']);

export const OPTIONAL_NAMESPACE = 'openless1:';

export function optionalPackKey(id: string): string {
  return id.startsWith(OPTIONAL_NAMESPACE) ? id : OPTIONAL_NAMESPACE + id;
}

export function optionalPackId(id: string): string {
  return id.startsWith(OPTIONAL_NAMESPACE) ? id.slice(OPTIONAL_NAMESPACE.length) : '';
}

export function isNamespacedOptionalPack(id: string): boolean {
  return id.startsWith(OPTIONAL_NAMESPACE) && PACK_IDS.has(optionalPackId(id));
}

export function knownOptionalPack(id: string): boolean {
  return isNamespacedOptionalPack(id);
}

function decodeUtf8Strict(bytes: Uint8Array): string {
  let out = '';
  let i = 0;
  while (i < bytes.length) {
    const a = bytes[i];
    let cp = 0;
    let length = 0;
    if (a <= 0x7f) { cp = a; length = 1; }
    else if (a >= 0xc2 && a <= 0xdf) { cp = a & 0x1f; length = 2; }
    else if (a >= 0xe0 && a <= 0xef) { cp = a & 0x0f; length = 3; }
    else if (a >= 0xf0 && a <= 0xf4) { cp = a & 0x07; length = 4; }
    else { throw new Error('Invalid UTF-8'); }
    if (i + length > bytes.length) throw new Error('Invalid UTF-8');
    for (let j = 1; j < length; j++) {
      const b = bytes[i + j];
      if ((b & 0xc0) !== 0x80) throw new Error('Invalid UTF-8');
      cp = (cp << 6) | (b & 0x3f);
    }
    if ((length === 2 && cp < 0x80) || (length === 3 && cp < 0x800) ||
        (length === 4 && cp < 0x10000) || cp > 0x10ffff || (cp >= 0xd800 && cp <= 0xdfff)) {
      throw new Error('Invalid UTF-8');
    }
    if (length === 3 && a === 0xe0 && bytes[i + 1] < 0xa0) throw new Error('Invalid UTF-8');
    if (length === 3 && a === 0xed && bytes[i + 1] >= 0xa0) throw new Error('Invalid UTF-8');
    if (length === 4 && a === 0xf0 && bytes[i + 1] < 0x90) throw new Error('Invalid UTF-8');
    if (length === 4 && a === 0xf4 && bytes[i + 1] >= 0x90) throw new Error('Invalid UTF-8');
    if (cp <= 0xffff) out += String.fromCharCode(cp);
    else {
      const value = cp - 0x10000;
      out += String.fromCharCode(0xd800 + (value >> 10), 0xdc00 + (value & 0x3ff));
    }
    i += length;
  }
  return out;
}

function isHan(codePoint: number): boolean {
  return (codePoint >= 0x3400 && codePoint <= 0x4dbf) ||
    (codePoint >= 0x4e00 && codePoint <= 0x9fff) ||
    (codePoint >= 0x20000 && codePoint <= 0x2a6df) ||
    (codePoint >= 0x2a700 && codePoint <= 0x2b73f) ||
    (codePoint >= 0x2b740 && codePoint <= 0x2b81f) ||
    (codePoint >= 0x2b820 && codePoint <= 0x2ceaf) ||
    (codePoint >= 0x2ceb0 && codePoint <= 0x2ebef) ||
    (codePoint >= 0x30000 && codePoint <= 0x3134f) ||
    (codePoint >= 0x31350 && codePoint <= 0x323af) ||
    (codePoint >= 0xf900 && codePoint <= 0xfaff) ||
    (codePoint >= 0x2f800 && codePoint <= 0x2fa1f);
}

export function parseOptionalPack(bytes: Uint8Array, requestedId: string): OptionalPackRow[] {
  if (bytes.length > 65536) throw new Error('Pack too large');
  if (!knownOptionalPack(optionalPackKey(requestedId))) throw new Error('Unknown pack');
  const text = decodeUtf8Strict(bytes);
  const lines = text.split('\n');
  if (text.endsWith('\n')) lines.pop();
  const normalized: string[] = [];
  for (const line of lines) normalized.push(line.endsWith('\r') ? line.slice(0, -1) : line);
  if (normalized.length < 2) throw new Error('Invalid pack');
  const header = normalized[0].split('\t');
  if (header.length !== 2 || header[0] !== 'OPENLESS1' || header[1] !== requestedId) throw new Error('Invalid header');
  const bodyCount = normalized.length - 1;
  if (bodyCount < 1 || bodyCount > 500) throw new Error('Invalid row count');
  const seen: Set<string> = new Set<string>();
  const rows: OptionalPackRow[] = [];
  for (let i = 1; i < normalized.length; i++) {
    const fields = normalized[i].split('\t');
    if (fields.length !== 2) throw new Error('Invalid row');
    const syllables = fields[0].split(' ');
    const word = fields[1];
    if (syllables.length < 2 || syllables.length > 12) throw new Error('Invalid syllable count');
    for (const syllable of syllables) {
      if (!/^[a-z]+$/.test(syllable) || (!EXTRA_SYLLABLES.has(syllable) && !pinyinComplete(syllable))) {
        throw new Error('Invalid syllable');
      }
    }
    const chars = Array.from(word);
    if (chars.length < 2 || chars.length > 12 || chars.length !== syllables.length) throw new Error('Invalid word');
    for (const ch of chars) {
      const cp = ch.codePointAt(0);
      if (cp === undefined || !isHan(cp)) throw new Error('Invalid word');
    }
    const code = syllables.join('');
    if (seen.has(code)) throw new Error('Duplicate code');
    seen.add(code);
    rows.push({ code: fields[0], text: word });
  }
  return rows;
}

export function optionalPackName(id: string): string {
  const raw = id.startsWith(OPTIONAL_NAMESPACE) ? optionalPackId(id) : id;
  for (const pack of OPTIONAL_PACKS) if (pack.id === raw) return pack.name;
  return raw;
}

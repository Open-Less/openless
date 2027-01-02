// THUOCL medical recall core. Source: THUOCL medical vocabulary, MIT,
// commit a30ce79d895d01ab5132a5c74c29703ff7efb4cc, 18749 entries. See
// rawfile/ime-medical-thuocl/SOURCE-NOTICE.txt and LICENSE-THUOCL.txt.
// Default-on recall: `manual` (when present) is a ranking weight only,
// never a recall gate — hits are returned whether or not it is set.
// Promotion rule (first place only):
//  - exact unique initial code of length >=5, or
//  - the explicit special case exact unique 'amxl' -> 阿莫西林.
// Short codes (<5, except that exact amxl) never promote a medical word
// to first place. Merge never truncates ordinary candidates.
export const MEDICAL_TOPN: number = 8;
export const MEDICAL_MANUAL_BOOST: number = 100;
export const MEDICAL_MIN_FIRST_INITIALS: number = 5;
export const MEDICAL_SPECIAL_CODE: string = 'amxl';
export const MEDICAL_SPECIAL_WORD: string = '阿莫西林';
// Android-consistency gate: codes shorter than 4 initials never load a
// shard, never recall, and never promote (amxl is the only len-4 special
// case, via isFirstPlaceQuery below). Short prefixes must not pollute
// candidates with prefix hits.
export const MEDICAL_MIN_QUERY_INITIALS: number = 4;
// Persisted switch key ('medicalPriority', default false) in the shared
// ime_cloud_candidates Preferences. It never gates recall: medical hits
// are recalled whether it is on or off; it only reorders non-leading
// medical rows behind the leader when true (see reorderCandidatesMedicalPriority).
export const MEDICAL_PRIORITY_KEY: string = 'medicalPriority';
export const MEDICAL_PRIORITY_DEFAULT: boolean = false;

export interface MedicalEntry { initialCode: string; fullPinyin: string; word: string; }
export interface MedicalHit { word: string; score: number; source: string; initialCode: string; fullPinyin: string; kind: string; first?: boolean; }
export interface MedicalOpts { manual?: boolean; manualBoost?: number; topN?: number; }
export interface ExistingCandidate { text: string; score?: number; exactFullPinyin?: boolean; }
export interface MedicalQueryToken { version: number; input: string; focus: string; }
export interface MedicalAsyncResult { generation: number; hits: MedicalHit[]; stale: boolean; token?: MedicalQueryToken; }

export function normalizeQuery(raw: string): string {
  return String(raw || '').toLowerCase().split("'").join('').replace(/[^a-z]/g, '');
}

function shardKeyForQuery(query: string): string {
  if (!query) return '';
  const ch = query.charAt(0);
  return ch >= 'a' && ch <= 'z' ? ch : '';
}

export function parseShardTsv(text: string): MedicalEntry[] {
  const out: MedicalEntry[] = [];
  for (const rawLine of String(text || '').split('\n')) {
    const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;
    if (!line) continue;
    const f = line.split('\t');
    if (f.length < 3) continue;
    const initialCode = f[0].trim().toLowerCase();
    const fullPinyin = f[1].trim().toLowerCase();
    const word = f[2].trim();
    if (!initialCode || !fullPinyin || !word) continue;
    out.push({ initialCode, fullPinyin, word });
  }
  return out;
}

export function countInitialCode(entries: MedicalEntry[], queryRaw: string): number {
  const q = normalizeQuery(queryRaw);
  let n = 0;
  for (const e of entries) if (e.initialCode === q) n += 1;
  return n;
}

// Whether this exact query earns first place: an exact unique initial
// code of length >=5, or the single special case exact unique 'amxl'.
// Prefix/fuzzy hits and short codes never qualify.
export function isFirstPlaceQuery(entries: MedicalEntry[], queryRaw: string): boolean {
  const q = normalizeQuery(queryRaw);
  if (q.length < 4) return false;
  if (countInitialCode(entries, q) !== 1) return false;
  if (q.length >= MEDICAL_MIN_FIRST_INITIALS) return true;
  return q === MEDICAL_SPECIAL_CODE;
}

export function scoreEntry(entry: MedicalEntry, query: string, exactUnique: boolean, opts?: MedicalOpts): number {
  const o: MedicalOpts = opts || {};
  let score = 0;
  if (entry.fullPinyin === query) score += 40;
  else if (entry.fullPinyin.startsWith(query)) score += 10;
  if (entry.initialCode === query) score += 20;
  else if (query.length >= 2 && entry.initialCode.startsWith(query)) score += 5;
  // First-place eligibility dominates prefixes inside the medical group.
  if (exactUnique && entry.initialCode === query) score += 1000;
  if (o.manual === true) score += (o.manualBoost === undefined ? MEDICAL_MANUAL_BOOST : o.manualBoost);
  return score;
}

export function queryEntries(entries: MedicalEntry[], queryRaw: string, opts?: MedicalOpts): MedicalHit[] {
  const query = normalizeQuery(queryRaw);
  if (query.length < MEDICAL_MIN_QUERY_INITIALS) return [];
  const first = isFirstPlaceQuery(entries, query);
  const exactUnique = countInitialCode(entries, query) === 1;
  const hits: MedicalHit[] = [];
  for (const entry of entries) {
    const isFull = entry.fullPinyin === query || entry.fullPinyin.startsWith(query);
    const isInitial = entry.initialCode === query ||
      (query.length >= 2 && entry.initialCode.startsWith(query));
    if (!isFull && !isInitial) continue;
    const isFirst = first && entry.initialCode === query;
    const kind = entry.fullPinyin === query ? 'exactFull'
      : entry.initialCode === query ? 'exactInitial' : 'prefix';
    hits.push({
      word: entry.word,
      score: scoreEntry(entry, query, exactUnique, opts),
      source: 'ime-medical-thuocl',
      initialCode: entry.initialCode,
      fullPinyin: entry.fullPinyin,
      kind,
      first: isFirst,
    });
  }
  hits.sort((a, b) => {
    if (a.first !== b.first) return a.first ? -1 : 1;
    if (b.score !== a.score) return b.score - a.score;
    if (a.word < b.word) return -1;
    if (a.word > b.word) return 1;
    return 0;
  });
  return hits;
}

export class MedicalShardCache {
  private cap: number;
  private loader: (key: string) => Promise<string>;
  private entries: Map<string, MedicalEntry[]> = new Map<string, MedicalEntry[]>();
  private inFlight: Map<string, Promise<MedicalEntry[]> | undefined> = new Map<string, Promise<MedicalEntry[]> | undefined>();
  private generation: number = 0;
  private focusId: string = '';
  private lastInput: string = '';

  constructor(loader: (key: string) => Promise<string>, opts?: { cap?: number }) {
    this.loader = loader;
    this.cap = opts && opts.cap !== undefined ? opts.cap : 4;
  }

  setLoader(loader: (key: string) => Promise<string>): void { this.loader = loader; }
  setFocus(focusId: string): number {
    const next = String(focusId || '');
    if (next !== this.focusId) { this.focusId = next; this.bumpGeneration(); }
    return this.generation;
  }
  currentFocus(): string { return this.focusId; }
  currentGeneration(): number { return this.generation; }
  captureToken(inputRaw: string): MedicalQueryToken {
    return { version: this.generation, input: normalizeQuery(inputRaw), focus: this.focusId };
  }
  isTokenCurrent(token: MedicalQueryToken): boolean {
    return !!token && token.version === this.generation && token.focus === this.focusId &&
      token.input === this.lastInput;
  }
  bumpGeneration(): number { this.generation += 1; return this.generation; }
  isCached(key: string): boolean { return this.entries.has(key); }
  isShardCachedForQuery(queryRaw: string): boolean {
    const key = shardKeyForQuery(normalizeQuery(queryRaw));
    return !!key && this.entries.has(key);
  }
  cachedKeys(): string[] { return Array.from(this.entries.keys()); }

  private touch(key: string, value: MedicalEntry[]): void {
    if (this.entries.has(key)) this.entries.delete(key);
    this.entries.set(key, value);
    while (this.entries.size > this.cap) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.entries.delete(oldest);
    }
  }

  loadShardAsync(keyRaw: string, loadGeneration?: number): Promise<MedicalEntry[]> {
    const key = String(keyRaw || '').toLowerCase();
    const gen = loadGeneration === undefined ? this.generation : loadGeneration;
    const cached = this.entries.get(key);
    if (cached) { this.touch(key, cached); return Promise.resolve(cached); }
    const pending = this.inFlight.get(key);
    if (pending) return pending;
    const p: Promise<MedicalEntry[]> = Promise.resolve()
      .then(() => this.loader(key))
      .then((text: string) => {
        if (gen >= 0 && gen !== this.generation) return null;
        if (!text || !String(text).trim()) return [];
        const parsed = parseShardTsv(text);
        if (parsed.length === 0) return [];
        this.touch(key, parsed);
        return parsed;
      })
      .finally(() => { this.inFlight.delete(key); });
    this.inFlight.set(key, p as Promise<MedicalEntry[]>);
    return p as Promise<MedicalEntry[]>;
  }

  querySync(queryRaw: string, opts?: MedicalOpts): MedicalHit[] {
    const query = normalizeQuery(queryRaw);
    this.lastInput = query;
    if (query.length < MEDICAL_MIN_QUERY_INITIALS) return [];
    const key = shardKeyForQuery(query);
    if (!key) return [];
    const cached = this.entries.get(key);
    if (!cached) {
      this.loadShardAsync(key, -1).catch(() => undefined);
      return [];
    }
    this.touch(key, cached);
    return queryEntries(cached, query, opts);
  }

  async queryAsyncValidated(queryRaw: string, token: MedicalQueryToken, opts?: MedicalOpts): Promise<MedicalAsyncResult> {
    const query = normalizeQuery(queryRaw);
    this.lastInput = query;
    const stale = (): MedicalAsyncResult => ({ generation: token ? token.version : -1, hits: [], stale: true, token });
    if (query.length < MEDICAL_MIN_QUERY_INITIALS || !token || token.input !== query) return stale();
    const key = shardKeyForQuery(query);
    if (!key) return stale();
    let entries = await this.loadShardAsync(key, -1);
    if (!entries && this.isTokenCurrent(token)) entries = await this.loadShardAsync(key, -1);
    if (!entries || !this.isTokenCurrent(token)) return stale();
    return { generation: token.version, hits: queryEntries(entries, query, opts), stale: false, token };
  }
}

// Merge ordinary candidates with medical hits without truncation:
// 1) a qualifying `first` hit goes first (before ordinary rows);
// 2) every ordinary row follows in its original order, never dropped
//    (topN bounds only extra medical filler, as in the idiom core);
// 3) remaining medical hits fill leftover room up to topN.
export function mergeCandidates(existing: ExistingCandidate[], medicalHits: MedicalHit[], opts?: MedicalOpts): string[] {
  const o: MedicalOpts = opts || {};
  const topN = o.topN === undefined ? MEDICAL_TOPN : o.topN;
  const out: string[] = [];
  const seen: Set<string> = new Set<string>();
  const push = (text: string): boolean => {
    if (!text || seen.has(text)) return false;
    seen.add(text); out.push(text); return true;
  };
  const ex: string[] = [];
  for (const c of existing) {
    if (c && c.text && !ex.includes(c.text)) ex.push(c.text);
  }
  const sorted = medicalHits.slice().sort((a, b) => {
    if (a.first !== b.first) return a.first ? -1 : 1;
    return b.score - a.score;
  });
  // 1) Qualifying first-place medical word (at most the unique exact hit;
  // already in `existing` keeps existing position via dedup in step 2 order
  // handled by pushing first only when not ordinary).
  for (const h of sorted) {
    if (!h || h.first !== true) continue;
    if (!ex.includes(h.word)) push(h.word);
    break;
  }
  // 2) All ordinary rows, original order, never truncated.
  for (const t of ex) push(t);
  // If the first-place word was already ordinary, promotion still applies:
  // move it to the front without dropping any row.
  const firstHit = sorted.find((h) => h && h.first === true);
  if (firstHit && ex.includes(firstHit.word)) {
    const rest = out.filter((w) => w !== firstHit.word);
    out.length = 0;
    out.push(firstHit.word);
    for (const w of rest) out.push(w);
  }
  // 3) Remaining medical hits fill leftover room only.
  for (const h of sorted) {
    if (!h || h.first === true) continue;
    if (out.length >= topN) break;
    if (ex.includes(h.word)) continue;
    push(h.word);
  }
  return out;
}

// The single word that may be promoted to overall first place, if any.
export function firstPlaceWord(hits: MedicalHit[]): string {
  for (const h of hits) if (h && h.first === true) return h.word;
  return '';
}

// Medical-priority display reorder (switch default off):
// - disabled: return a copy in the exact original order (byte-identical
//   sequence; recall and leader/lock/token logic are untouched);
// - enabled: keep row 0 (the ordinary leader/preferred candidate) first,
//   move every non-leading medical row (in its original relative order)
//   immediately behind it, keep all other rows in original relative order;
// - if the leader itself is medical, return the original order unchanged.
// Never drops, duplicates or invents rows; <2 rows are returned as-is.
// Handles are moved as whole objects, so token/selection-index mapping
// (selectCandidateHandle) stays correct for every row.
export function reorderCandidatesMedicalPriority<T>(rows: T[], text: (row: T) => string,
  isMedical: (word: string) => boolean, enabled: boolean): T[] {
  const out: T[] = rows ? rows.slice() : [];
  if (enabled !== true || out.length < 2) return out;
  if (isMedical(text(out[0]))) return out;
  const boosted: T[] = [];
  const rest: T[] = [];
  for (let i = 1; i < out.length; i++) {
    const row = out[i];
    if (isMedical(text(row))) boosted.push(row);
    else rest.push(row);
  }
  if (boosted.length === 0) return out;
  return [out[0]].concat(boosted).concat(rest);
}

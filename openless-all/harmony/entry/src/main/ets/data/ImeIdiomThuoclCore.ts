// Independent THUOCL idiom recall core (idx291). Single canonical logic:
// the ETS wrapper (ImeIdiomThuocl.ets) delegates here and adds no scoring.
// Default mode recalls changed idioms; manualBoost only adds a score weight
// and never changes the recalled set. The synchronous hot path uses only
// cached shards and never awaits a load.
export const IDIOM_CACHE_CAP: number = 4;
export const IDIOM_TOPN: number = 8;
export const IDIOM_MAX_IDIOM_IN_TOPN: number = 3;
export const IDIOM_MANUAL_BOOST: number = 100;
export const IDIOM_PRIORITY_BOOST: number = 50;
export const IDIOM_EXACT_FULL_BOOST: number = 40;
export const IDIOM_EXACT_INITIAL_BOOST: number = 20;
export const IDIOM_MIN_PRIORITY_INITIALS: number = 4;

export interface IdiomEntry { initialCode: string; fullPinyin: string; word: string; }
export interface IdiomHit { word: string; score: number; source: string; initialCode: string; fullPinyin: string; kind: string; priority?: boolean; }
export interface IdiomOpts { manual?: boolean; manualBoost?: number; topN?: number; maxIdiomInTopN?: number; }
export interface ExistingCandidate { text: string; score?: number; exactFullPinyin?: boolean; }
// Snapshot of everything an async idiom callback must re-validate before
// its hits may be presented: cache version (generation), the exact query
// input it was issued for, and the editor-focus identity it belongs to.
export interface IdiomQueryToken { version: number; input: string; focus: string; }
export interface IdiomAsyncResult { generation: number; hits: IdiomHit[]; stale: boolean; token?: IdiomQueryToken; }

export function normalizeQuery(raw: string): string {
  return String(raw || '').toLowerCase().split("'").join('').replace(/[^a-z]/g, '');
}

function shardKeyForQuery(query: string): string {
  if (!query) return '';
  const ch = query.charAt(0);
  return ch >= 'a' && ch <= 'z' ? ch : '';
}

// Shard index: entries are filed under the first letter of initial_code.
// Full-pinyin queries start with the first syllable's initial too (zh->z,
// ch->c, sh->s per initial_code building), so one key serves both.
// Queries such as "zha..." therefore look in shard "z" (zhongs are z).
export function parseShardTsv(text: string): IdiomEntry[] {
  const out: IdiomEntry[] = [];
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

// priority.tsv: initial_code \t fullpinyin(normalised \t word \t 1.
// Only len(initial)>=4 && unique initial_code rows are in this file.
export function parsePriorityTsv(text: string): Set<string> {
  const out: Set<string> = new Set<string>();
  for (const rawLine of String(text || '').split('\n')) {
    const line = rawLine.endsWith('\r') ? rawLine.slice(0, -1) : rawLine;
    if (!line) continue;
    const f = line.split('\t');
    if (f.length < 3) continue;
    const initialCode = f[0].trim().toLowerCase();
    if (initialCode.length >= IDIOM_MIN_PRIORITY_INITIALS) out.add(initialCode);
  }
  return out;
}

export function scoreEntry(entry: IdiomEntry, query: string, priorityInitials: Set<string>, opts?: IdiomOpts): number {
  const o: IdiomOpts = opts || {};
  let score = 0;
  if (entry.fullPinyin === query) score += IDIOM_EXACT_FULL_BOOST;
  else if (entry.fullPinyin.startsWith(query)) score += 10;
  if (entry.initialCode === query) score += IDIOM_EXACT_INITIAL_BOOST;
  else if (query.length >= 2 && entry.initialCode.startsWith(query)) score += 5;
  if (query.length >= IDIOM_MIN_PRIORITY_INITIALS && entry.initialCode === query && priorityInitials.has(query)) {
    score += IDIOM_PRIORITY_BOOST;
  }
  if (o.manual === true) score += (o.manualBoost === undefined ? IDIOM_MANUAL_BOOST : o.manualBoost);
  return score;
}

export function queryEntries(entries: IdiomEntry[], queryRaw: string, priorityInitials: Set<string>, opts?: IdiomOpts): IdiomHit[] {
  const query = normalizeQuery(queryRaw);
  if (query.length < 2) return [];
  const hits: IdiomHit[] = [];
  for (const entry of entries) {
    const isFull = entry.fullPinyin === query || entry.fullPinyin.startsWith(query);
    const isInitial = entry.initialCode === query ||
      (query.length >= 2 && entry.initialCode.startsWith(query));
    if (!isFull && !isInitial) continue;
    const kind = entry.fullPinyin === query ? 'exactFull'
      : entry.initialCode === query ? 'exactInitial' : 'prefix';
    hits.push({
      word: entry.word,
      score: scoreEntry(entry, query, priorityInitials, opts),
      source: 'ime-idiom-thuocl',
      initialCode: entry.initialCode,
      fullPinyin: entry.fullPinyin,
      kind,
      priority: query.length >= IDIOM_MIN_PRIORITY_INITIALS && entry.initialCode === query && priorityInitials.has(query),
    });
  }
  hits.sort((a, b) => {
    if (b.score !== a.score) return b.score - a.score;
    if (a.word < b.word) return -1;
    if (a.word > b.word) return 1;
    return 0;
  });
  return hits;
}

export class IdiomShardCache {
  private cap: number;
  private loader: (key: string) => Promise<string>;
  private entries: Map<string, IdiomEntry[]> = new Map<string, IdiomEntry[]>();
  private priorityInitials: Set<string>;
  private inFlight: Map<string, Promise<IdiomEntry[]> | undefined> = new Map<string, Promise<IdiomEntry[]> | undefined>();
  private generation: number = 0;
  private focusId: string = '';
  private lastInput: string = '';
  loadCalls: string[] = [];

  constructor(loader: (key: string) => Promise<string>, opts?: { cap?: number; priorityInitials?: Set<string> }) {
    this.loader = loader;
    this.cap = opts && opts.cap !== undefined ? opts.cap : IDIOM_CACHE_CAP;
    this.priorityInitials = opts && opts.priorityInitials ? opts.priorityInitials : new Set<string>();
  }

  setPriorityInitials(s: Set<string>): void { this.priorityInitials = s; }
  setLoader(loader: (key: string) => Promise<string>): void { this.loader = loader; }
  // Editor-focus identity. Changing focus bumps the generation so any
  // in-flight validated query captured for the old focus is stale.
  setFocus(focusId: string): number {
    const next = String(focusId || '');
    if (next !== this.focusId) { this.focusId = next; this.bumpGeneration(); }
    return this.generation;
  }
  currentFocus(): string { return this.focusId; }
  currentGeneration(): number { return this.generation; }
  captureToken(inputRaw: string): IdiomQueryToken {
    return { version: this.generation, input: normalizeQuery(inputRaw), focus: this.focusId };
  }
  // A token is current only when version, input and focus all still match
  // the cache's latest state. Any mismatch => the callback is stale and
  // its hits must be discarded without polluting the candidate list.
  isTokenCurrent(token: IdiomQueryToken): boolean {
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

  private touch(key: string, value: IdiomEntry[]): void {
    if (this.entries.has(key)) this.entries.delete(key);
    this.entries.set(key, value);
    while (this.entries.size > this.cap) {
      const oldest = this.entries.keys().next().value;
      if (oldest === undefined) break;
      this.entries.delete(oldest);
    }
  }

  // Async load, generation-gated: a load started under an old generation
  // whose result arrives after bumpGeneration() is discarded (not cached,
  // not returned into the newer query). In-flight loads are shared.
  loadShardAsync(keyRaw: string, loadGeneration?: number): Promise<IdiomEntry[]> {
    const key = String(keyRaw || '').toLowerCase();
    const gen = loadGeneration === undefined ? this.generation : loadGeneration;
    const cached = this.entries.get(key);
    if (cached) { this.touch(key, cached); return Promise.resolve(cached); }
    const pending = this.inFlight.get(key);
    if (pending) return pending;
    this.loadCalls.push(key);
    const p: Promise<IdiomEntry[]> = Promise.resolve()
      .then(() => this.loader(key))
      .then((text: string) => {
        if (gen >= 0 && gen !== this.generation) return null;
        // review294 minimal-fix F1: an empty/whitespace-only text is the inert default-loader
        // placeholder (ImeIdiomThuocl.ets idiomCache()), not a real empty shard.
        // Caching parse('')=[] poisoned isShardCachedForQuery() forever and
        // blocked every later cold refresh. Treat empty as a load miss:
        // return [] to callers but do NOT touch() it into entries.
        if (!text || !String(text).trim()) return [];
        const parsed = parseShardTsv(text);
        // A successfully loaded but empty shard is not cached either:
        // caching [] would poison isShardCachedForQuery() and block
        // every later cold refresh / retry (failure-cache poisoning).
        if (parsed.length === 0) return [];
        this.touch(key, parsed);
        return parsed;
      })
      .finally(() => { this.inFlight.delete(key); });
    this.inFlight.set(key, p as Promise<IdiomEntry[]>);
    return p as Promise<IdiomEntry[]>;
  }

  // Synchronous hot path: only already-cached shard is read. A miss kicks
  // off async loading and returns [] immediately; it never blocks.
  // Deliberately does NOT bump generation: presentCandidates may defer its
  // localWords() call to a later frame, and bumping here would invalidate
  // a validated token captured for the very same input before its shard
  // lands. Staleness for validated callbacks comes from lastInput (a new
  // input supersedes), focus changes (setFocus bumps), and explicit
  // bumpGeneration()/queryAsync() version bumps.
  querySync(queryRaw: string, opts?: IdiomOpts): IdiomHit[] {
    const query = normalizeQuery(queryRaw);
    this.lastInput = query;
    if (query.length < 2) return [];
    const key = shardKeyForQuery(query);
    if (!key) return [];
    const cached = this.entries.get(key);
    if (!cached) {
      // Prefetch does NOT bump the load generation: warming the cache for the
      // next keystroke is not a query result, so its completion must not be
      // discarded as stale. Use -1 sentinel = ungated warm-up load.
      this.loadShardAsync(key, -1).catch(() => undefined);
      return [];
    }
    this.touch(key, cached);
    return queryEntries(cached, query, this.priorityInitials, opts);
  }

  // Cold-first-input path: issue an async query bound to a captured token
  // (version+input+focus). The shard load itself is an ungated warm-up
  // (sentinel -1) so its data may enter the cache, but the HITS are only
  // returned when the token is still current at completion: a later
  // keystroke (new lastInput / bumped generation), a focus change, or a
  // mismatched input discards them as stale instead of polluting the
  // candidates for the newer input. This is what lets the very first
  // keystroke that misses the cold cache still present its idiom once the
  // shard lands, without needing a second press.
  async queryAsyncValidated(queryRaw: string, token: IdiomQueryToken, opts?: IdiomOpts): Promise<IdiomAsyncResult> {
    const query = normalizeQuery(queryRaw);
    this.lastInput = query;
    const stale = (): IdiomAsyncResult => ({ generation: token ? token.version : -1, hits: [], stale: true, token });
    if (query.length < 2 || !token || token.input !== query) return stale();
    const key = shardKeyForQuery(query);
    if (!key) return stale();
    let entries = await this.loadShardAsync(key, -1);
    if (!entries && this.isTokenCurrent(token)) entries = await this.loadShardAsync(key, -1);
    if (!entries || !this.isTokenCurrent(token)) return stale();
    return { generation: token.version, hits: queryEntries(entries, query, this.priorityInitials, opts), stale: false, token };
  }

  // Async query: same generation gate. Waits for this shard only.
  async queryAsync(queryRaw: string, opts?: IdiomOpts): Promise<IdiomAsyncResult> {
    const gen = this.bumpGeneration();
    const query = normalizeQuery(queryRaw);
    this.lastInput = query;
    if (query.length < 2) return { generation: gen, hits: [], stale: false };
    const key = shardKeyForQuery(query);
    if (!key) return { generation: gen, hits: [], stale: false };
    const entries = await this.loadShardAsync(key, gen);
    if (gen !== this.generation) return { generation: gen, hits: [], stale: true };
    if (!entries) return { generation: gen, hits: [], stale: true };
    return { generation: gen, hits: queryEntries(entries, query, this.priorityInitials, opts), stale: false };
  }
}

// Merge existing engine candidates with idiom hits.
// Rules implemented here (single canonical place):
//  - exact-full-pinyin ordinary short words keep their position and slots:
//    they are seeded first and never displaced by idiom hits.
//  - idiom hits fill remaining slots, priority-boosted first, but at most
//    maxIdiomInTopN of topN may be idioms.
//  - manualBoost already folded into hit scores by the caller; it only
//    reorders within the idiom group and never evicts exact short words,
//    because exact shorts are seeded before the idiom cap is applied.
//  - duplicates by text are dropped (existing wins; idioms never duplicate).
export function mergeCandidates(existing: ExistingCandidate[], idiomHits: IdiomHit[], opts?: IdiomOpts): string[] {
  const o: IdiomOpts = opts || {};
  const topN = o.topN === undefined ? IDIOM_TOPN : o.topN;
  const cap = o.maxIdiomInTopN === undefined ? IDIOM_MAX_IDIOM_IN_TOPN : o.maxIdiomInTopN;
  const out: string[] = [];
  const seen: Set<string> = new Set<string>();
  const push = (text: string): boolean => {
    if (!text || seen.has(text)) return false;
    seen.add(text); out.push(text); return true;
  };
  // Existing in given order, deduplicated.
  const ex: string[] = [];
  let lastExact = -1;
  for (let i = 0; i < existing.length; i++) {
    const c = existing[i];
    if (c && c.text) {
      if (!ex.includes(c.text)) ex.push(c.text);
      if (c.exactFullPinyin === true) lastExact = ex.length - 1;
    }
  }
  // 1) Existing prefix up to and including the last exact-full short word:
  //    those rows keep their relative position; nothing is inserted before
  //    them, so an exact short word can never be displaced by an idiom.
  const insertAfter = lastExact >= 0 ? lastExact + 1 : 0;
  for (let i = 0; i < insertAfter && i < ex.length; i++) push(ex[i]);
  // 2) Priority idioms (long-unique-initial, score-sorted; manual boost is
  //    already folded into score and only reorders within this idiom group),
  //    at most cap of topN.
  const sorted = idiomHits.slice().sort((a, b) => b.score - a.score);
  const priorityHits = sorted.filter((h) => h && h.priority === true);
  const otherHits = sorted.filter((h) => h && h.priority !== true);
  let idiomCount = 0;
  for (const h of priorityHits) {
    if (idiomCount >= cap || out.length >= topN) break;
    const before = out.length;
    if (ex.includes(h.word)) continue;
    if (push(h.word)) { if (out.length > before) idiomCount += 1; }
  }
  // 3) Remaining existing rows in order.
  for (let i = insertAfter; i < ex.length; i++) push(ex[i]);
  // 4) Remaining idioms fill leftover room, still under the cap.
  // topN bounds idiom injection only: when existing candidates already
  // fill/overfill topN, no idiom may displace one (ordinary preserved).
  // Ordinary rows pushed in steps 1 and 3 are never sliced off here.
  for (const h of otherHits) {
    if (idiomCount >= cap) break;
    if (out.length >= topN) break;
    const before = out.length;
    if (ex.includes(h.word)) continue;
    if (push(h.word)) { if (out.length > before) idiomCount += 1; }
  }
  return out;
}

// Does query hit a priority-unique initial code? (len>=4 + in priority set)
export function isPriorityUnique(queryRaw: string, priorityInitials: Set<string>): boolean {
  const q = normalizeQuery(queryRaw);
  return q.length >= IDIOM_MIN_PRIORITY_INITIALS && priorityInitials.has(q);
}

// Mirrors the editor FIFO's state contract without running the Rime decoder.
export interface SelectionRow { text: string; consume_end: number; lockedTail?: string; fuzzyProbe?: string; }

// Count Han scalars, not UTF-16 units. Consumption offsets still refer to ASCII spelling.
export function hanCount(word: string): number {
  return /^[\u3400-\u9fff\u{20000}-\u{2fa1f}\u{30000}-\u{323af}]+$/u.test(word) ? Array.from(word).length : 0;
}
interface NativeRow extends SelectionRow { id: string; }
interface Reply { status: string | null; generation: string; revision: string; candidates: NativeRow[]; }
interface Event { event: string; reply?: Reply; }
interface Response { events: Event[]; request: string; }
interface Envelope { ok: boolean; response: string; }
export interface PinyinState {
  ok: boolean; session: string; revision: number; input: string; preedit: string;
  candidates: string[]; commit: string; page: number; hasNext: boolean;
  error?: string; comments?: string[]; candidateOffset?: number; candidateHasNext?: boolean;
}
function decimal(value: string): boolean {
  return typeof value === 'string' && /^(0|[1-9][0-9]*)$/.test(value);
}
// Display only. A manual apostrophe is a hard boundary. Match the longest
// complete prefix, preferring fewer syllables; leave unfinished tails intact.
function displayRun(run: string, complete: (part: string) => boolean): string {
  const end = new Array<number>(run.length + 1).fill(run.length);
  const count = new Array<number>(run.length + 1).fill(0);
  const next = new Array<number>(run.length + 1).fill(run.length);
  for (let i = run.length - 1; i >= 0; i--) {
    end[i] = i;
    for (let j = Math.min(run.length, i + 6); j > i; j--) {
      if (!complete(run.slice(i, j))) continue;
      if (end[j] > end[i] || (end[j] === end[i] && 1 + count[j] < count[i])) {
        end[i] = end[j];
        count[i] = 1 + count[j];
        next[i] = j;
      }
    }
  }
  const parts: string[] = [];
  for (let i = 0; i < run.length; i = next[i]) parts.push(run.slice(i, next[i]));
  return parts.join(' ');
}
// Single consonants have no exact syllable entry in the shipped prior index.
// Use the common initial readings after a successful native lookup.
const INITIAL_WORDS: string[] = (
  'a啊 a阿 ai爱 an安 an按 ao奥 bu不 ba吧 ba把 bei被 bi比 ben本 cai才 cong从 ci次 chu出 cheng成 ci此 ' +
  'de的 dao到 dou都 dui对 da大 duo多 e饿 e额 e恶 er儿 er二 er而 fa发 fen分 fei非 fang放 fan反 fang方 ' +
  'ge个 gei给 guo过 geng更 gao高 gang刚 hao好 he和 hai还 hui会 hen很 hou后 jiu就 jia家 jian见 jin进 jiang将 jin今 ' +
  'kan看 ke可 kou口 kai开 kuai快 kong空 le了 lai来 li里 liang两 lao老 la啦 ma吗 mei没 men们 me么 mai买 mei每 ' +
  'ni你 na那 neng能 ne呢 nian年 na哪 o哦 o噢 ou欧 ou偶 ou呕 ou藕 pao跑 pa怕 ping平 pai拍 peng朋 pian片 ' +
  'qu去 qing请 qi起 qian前 qi其 qian钱 ren人 rang让 ru如 ri日 ran然 re热 shi是 shuo说 shang上 shi时 shei谁 suo所 ' +
  'ta他 ta她 tian天 tai太 ting听 tong同 wo我 wei为 wen问 wu无 wan完 wai外 xia下 xiang想 xian现 xin新 xian先 xiao小 ' +
  'you有 yi一 ye也 yao要 yong用 yi以 zai在 zhe这 zhong中 zhi只 zai再 zhen真'
).split(' ');
export function initialWords(raw: string): string[] {
  if (!/^[a-z]$/.test(raw)) return [];
  return INITIAL_WORDS.filter((entry: string): boolean => entry.startsWith(raw))
    .map((entry: string): string => entry.slice(-1));
}

// Generated from the same pinned Rime resources as the shipped dictionaries.
// A ':' key is a two-initial reading, never an alternative full syllable.
const priors = new Map<string, string[]>();
// Whole-spelling groups (multi-char words keyed by their full pinyin) are
// kept apart from per-syllable priors so a two-char entry under a syllable
// key can never leak into the exact-syllable correction above.
const wordPriors = new Map<string, string[]>();
export function loadPinyinPriors(index: string[][]): void {
  priors.clear();
  wordPriors.clear();
  for (const group of index) {
    if (!Array.isArray(group) || !group.length || !/^(?:[a-z]{1,24}|:[bpmfdtnlgkhjqxrzcsyw]{2})$/.test(group[0])) continue;
    const initials = group[0].startsWith(':');
    const readings: string[] = [];
    const whole: string[] = [];
    for (const word of group.slice(1, 9)) {
      if (typeof word !== 'string' || word.length > 16) continue;
      const size = hanCount(word);
      if (size === (initials ? 2 : 1)) readings.push(word);
      else if (!initials && size >= 2 && size <= 8) whole.push(word);
    }
    priors.set(group[0], readings);
    if (whole.length) wordPriors.set(group[0], whole);
  }
}

// Only this pre-publication layer can add a missing exact dictionary row.
// Reuse every native row (including partial selections) with its own boundary.
export function selectionRows(raw: string, rows: SelectionRow[], complete: (part: string) => boolean): SelectionRow[] {
  const expanded = rows.slice();
  if (raw.length === 1 || complete(raw)) {
    for (const word of priors.get(raw) || initialWords(raw)) {
      // A same-name native row, even with partial consumption, is evidence
      // that this spelling must not be synthesized with a guessed boundary.
      if (!rows.some((row: SelectionRow): boolean => row.text === word)) {
        expanded.push({ text: word, consume_end: raw.length });
      }
    }
  }
  // When the native actor publishes the same label at multiple boundaries,
  // show it once and keep the full-spelling boundary when one exists. Partial
  // rows without a complete counterpart remain selectable with their tail.
  const unique: SelectionRow[] = [];
  const positions = new Map<string, number>();
  for (const row of expanded) {
    const position = positions.get(row.text);
    if (position === undefined) {
      positions.set(row.text, unique.length);
      unique.push(row);
    } else if (row.consume_end > unique[position].consume_end && row.consume_end <= raw.length) {
      unique[position] = row;
    }
  }
  const ordered = spellingRows(raw, unique, (row: SelectionRow): string => row.text, complete,
    (row: SelectionRow): number => row.consume_end);
  if (!ordered.some((row: SelectionRow): boolean => hanCount(row.text) > 0)) return ordered;
  const visible = ordered.filter((row: SelectionRow): boolean => {
    if (row.consume_end !== raw.length) return true;
    const suffix = row.text.match(/[a-z]{2,}$/);
    return !suffix || !raw.endsWith(suffix[0]) || hanCount(row.text.slice(0, -suffix[0].length)) === 0;
  });
  // Do not synthesize a partial commit: reuse the exact native boundary.
  const first = visible[0];
  if (first && raw.endsWith('n') && !raw.endsWith("'n") && first.consume_end === raw.length &&
    /[嗯唔]$/.test(first.text) && hanCount(first.text) >= 3) {
    const prefix = first.text.slice(0, -1);
    const index = visible.findIndex((row: SelectionRow): boolean =>
      row.consume_end === raw.length - 1 && row.text === prefix);
    if (index > 0) visible.unshift(visible.splice(index, 1)[0]);
  }
  return visible;
}

// Keep the original objects: a display index is neither an actor id nor a
// consumption boundary. Explicit splits and mixed/initial spellings stay intact.
export function spellingRows<T>(raw: string, rows: T[], text: (row: T) => string,
  complete: (part: string) => boolean, consume?: (row: T) => number): T[] {
  if (!/^[a-z]+$/.test(raw)) return rows;
  const single = raw.length === 1;
  const syllable = single || complete(raw) || /^(zh|ch|sh)$/.test(raw);
  const parts = syllable ? [raw] : displayRun(raw, complete).split(' ');
  // A trailing initial after complete syllables occupies one pending slot,
  // not one slot per key in the whole input (ni+h, xian+zh).
  const pending = parts.length > 1 && /^(?:[bpmfdtnlgkhjqxrzcsyw]|zh|ch|sh)$/.test(parts[parts.length - 1]);
  const expected = syllable ? 1 : (pending || parts.every(complete)) ? parts.length : raw.length;
  // The displayed final syllable may also represent two readings (xi + an).
  const last = parts[parts.length - 1];
  let splitTail = false;
  if (consume && parts.length >= 3 && !pending && parts.every(complete)) {
    for (let i = 1; i < last.length; i++) {
      if (complete(last.slice(0, i)) && complete(last.slice(i))) {
        splitTail = true;
        break;
      }
    }
  }
  const alternate: T[] = [];
  const primary: T[] = [];
  const secondary: T[] = [];
  for (const row of rows) {
    const size = Array.from(text(row)).length;
    if (single && size !== 1) continue;
    // Even a pure initials query cannot justify more Han characters than keys.
    if (size > raw.length && hanCount(text(row)) > 0) continue;
    if (splitTail && size === expected + 1 && consume && consume(row) === raw.length &&
      hanCount(text(row)) > 0) {
      primary.push(row);
      alternate.push(row);
    } else if (size > expected) secondary.push(row);
    else primary.push(row);
  }
  const ranked = primary.concat(secondary);
  const exact = complete(raw);
  const prior = single ? (priors.get(raw) || initialWords(raw)) : priors.get(exact ? raw : ':' + raw);
  if (!ranked.length) return ranked;
  if (single) {
    if (!prior || !prior.length) return ranked;
    // Preserve native order among common choices and retain every uncommon row.
    const common: T[] = [];
    const rest: T[] = [];
    for (const row of ranked) {
      if (prior.includes(text(row))) common.push(row);
      else rest.push(row);
    }
    return common.concat(rest);
  }
  // Restore the original exact-syllable correction: full-consumption
  // priors lead in prior order. Keep the native leader first only when it
  // has explicit full consumption and is itself in the prior; partial
  // consumption or missing consume evidence earns no protection.
  // Abbreviations keep the first-page guard: only a prior hidden beyond
  // the first page (pos >= 6) is rescued.
  let lead: T | undefined = undefined;
  if (prior && prior.length) {
    lead = exact && ranked.length && prior.includes(text(ranked[0])) &&
      consume && consume(ranked[0]) === raw.length ? ranked.shift() : undefined;
    for (let i = exact ? prior.length - 1 : 0; i >= 0; i--) {
      const pos = ranked.findIndex((row: T): boolean => text(row) === prior[i] && (!consume || consume(row) === raw.length));
      if (exact) {
        if (pos >= 0) ranked.unshift(ranked.splice(pos, 1)[0]);
      } else if (pos >= 6) ranked.unshift(ranked.splice(pos, 1)[0]);
    }
    if (lead !== undefined) {
      ranked.unshift(lead);
      return ranked;
    }
  }
  // Whole-word homophones have no single-syllable prior,
  // so the exact correction above never reorders them and the native
  // leader wins by accident. Rank only the rows that span the whole
  // spelling: a staged whole-spelling prior when present, otherwise a
  // compositional score from the per-syllable priors of the display
  // split (common syllable readings lead, unknown readings sink). The
  // native leader stays first without explicit full-consumption evidence;
  // every other row keeps its slot, so partial-boundary and oversized
  // rows are never displaced and user learning (already reflected in the
  // native order) is preserved.
  if (exact || single) return ranked;
  const counts = displayRun(raw, complete).split(' ').filter((part: string): boolean => !!(part));
  if (counts.length < 2) return ranked;
  // Only compare readings that can be scored against the displayed split.
  const spans = ranked.filter((row: T): boolean => !alternate.includes(row) && (!consume || consume(row) === raw.length) &&
    Array.from(text(row)).length >= 2);
  if (spans.length < 2) return ranked;
  const whole = wordPriors.get(raw);
  if (!whole || !whole.length) {
    const syllablePriors = counts.map((part: string): string[] | undefined => priors.get(part));
    if (syllablePriors.some((entry: string[] | undefined): boolean => !entry || !entry.length)) return ranked;
  }
  const score = (row: T): number => {
    const word = text(row);
    const chars = Array.from(word);
    if (whole && whole.length) {
      const at = whole.indexOf(word);
      return at >= 0 ? at : whole.length + 1;
    }
    const syllablePriors = counts.map((part: string): string[] | undefined => priors.get(part));
    if (chars.length !== counts.length) return Number.MAX_SAFE_INTEGER;
    let total = 0;
    for (let i = 0; i < counts.length; i++) {
      const list = syllablePriors[i] as string[];
      const at = list.indexOf(chars[i]);
      total += at >= 0 ? at : list.length;
    }
    return total;
  };
  // Independent character frequencies are weak evidence for a phrase:
  // 上 and 还 being common must not push 上还 ahead of 上海 in the top three.
  const protectedCount = whole && whole.length ? 1 : 3;
  if (spans.length <= protectedCount + 1) return ranked;
  const rest = spans.slice(protectedCount).map((row: T, index: number): { row: T; index: number; score: number } =>
    ({ row, index, score: score(row) }));
  rest.sort((a, b): number => a.score - b.score || a.index - b.index);
  const ordered = spans.slice(0, protectedCount).concat(rest.map((entry: { row: T }): T => entry.row));
  let at = 0;
  return ranked.map((row: T): T => spans.includes(row) ? ordered[at++] : row);
}

// ACK may add apostrophes to keep the next locked syllables separate. Match
// the remaining letters rather than charging those separators to the prefix.
export function confirmedPinyinPrefix(source: string, remaining: string): string {
  if (!remaining) return source.replace(/'+$/, '');
  const tail = remaining.replace(/'/g, '');
  if (!tail || !/^[a-z']+$/.test(source) || !source.replace(/'/g, '').endsWith(tail)) return '';
  let end = source.length;
  let letters = tail.length;
  while (end > 0 && letters > 0) {
    end--;
    if (source[end] !== "'") letters--;
  }
  return source.slice(0, end).replace(/'+$/, '');
}

export class NativePinyin {
  private sequence: number = 1; // enter_editor owns request 1
  private revision: number = 0;
  private raw: string = '';
  private choices: SelectionRow[] = [];
  private filtered: boolean = false;
  private pending?: SelectionRow;
  private context: string = '';
  private dispatch: (frame: string) => Promise<string>;
  private session: string;
  private learning: boolean;
  private variants: (raw: string) => string[];
  private complete: (part: string) => boolean;
  constructor(session: string, dispatch: (frame: string) => Promise<string>, learning: boolean,
    complete: (part: string) => boolean, variants: (raw: string) => string[] = (): string[] => []) {
    this.variants = variants;
    this.complete = complete;
    this.session = session;
    this.dispatch = dispatch;
    this.learning = learning;
  }
  private snapshot(): PinyinState {
    const display = this.raw.split("'").map((run: string): string => displayRun(run, this.complete)).join("'");
    return { ok: true, session: this.session, revision: this.revision, input: this.raw, preedit: display,
      candidates: this.pending ? [] : this.choices.map((r: SelectionRow): string => r.text),
      commit: this.pending?.text || '', page: 0, hasNext: false };
  }
  private async query(raw: string, request: string): Promise<Reply> {
    const frame = JSON.stringify({ version: 1, request: request,
      command: { command: 'text_candidates', request: { raw: raw, context: this.context, scheme: 'full' } } });
    const outer: Envelope = JSON.parse(await this.dispatch(frame)) as Envelope;
    if (!outer.ok || !outer.response) throw new Error('原生拼音不可用');
    const result: Response = JSON.parse(outer.response) as Response;
    const event = result.events.find((e: Event): boolean => e.event === 'text_candidates');
    const reply = event?.reply;
    if (result.request !== request || !reply || reply.status !== null || !decimal(reply.generation) ||
      !decimal(reply.revision) || !Array.isArray(reply.candidates)) throw new Error('原生拼音回复无效');
    const seen = new Set<string>();
    for (const row of reply.candidates) {
      if (!decimal(row.id) || seen.has(row.id) || typeof row.text !== 'string' || !row.text ||
        !Number.isInteger(row.consume_end) || row.consume_end <= 0 || row.consume_end > raw.length) {
        throw new Error('原生候选无效');
      }
      seen.add(row.id);
    }
    return reply;
  }
  private editSerial: number = 0;
  private replacing: boolean = false;
  private async replace(raw: string, source: string = raw, boundary: number = 0, lockedTail?: string): Promise<PinyinState> {
    if (raw.length > 128) throw new Error('请分段输入');
    const edit = ++this.editSerial;
    this.replacing = true;
    try {
      return await this.resolveEdit(raw, source, boundary, lockedTail);
    } finally {
      if (edit === this.editSerial) this.replacing = false;
    }
  }
  private async resolveEdit(raw: string, source: string, boundary: number, lockedTail?: string): Promise<PinyinState> {
    const request = String(++this.sequence);
    const reply = raw ? await this.query(raw, request) : undefined;
    if (String(this.sequence) !== request) throw new Error('原生候选已过期');
    let choices: SelectionRow[] = reply ? selectionRows(raw, reply.candidates, this.complete) : [];
    if (!choices.length) {
      choices = initialWords(raw).map((text: string): SelectionRow => ({ text: text, consume_end: 1 }));
    }
    if (reply && !boundary && source === raw) {
      const probes = this.variants(raw);
      const extra: SelectionRow[] = [];
      for (const probe of probes) {
        const id = String(++this.sequence);
        let result: Reply | undefined = undefined;
        try { result = await this.query(probe, id); } catch (_) { /* Keep ordinary choices. */ }
        if (String(this.sequence) !== id) throw new Error('原生候选已过期');
        if (this.variants(raw).join(',') !== probes.join(',')) { extra.length = 0; break; }
        if (!result || result.generation !== reply.generation || result.revision !== reply.revision) continue;
        for (const row of result.candidates) {
          if (row.consume_end !== probe.length || hanCount(row.text) !== 1 ||
            choices.some((r: SelectionRow): boolean => r.text === row.text) ||
            extra.some((r: SelectionRow): boolean => r.text === row.text)) continue;
          extra.push({ text: row.text, consume_end: raw.length, fuzzyProbe: probe });
          break;
        }
      }
      // Without an exact row, space previously committed the literal draft.
      // Keep that default and require an explicit tap for a fuzzy alternative.
      if (!choices.length && extra.length) choices.push({ text: raw, consume_end: raw.length });
      choices.splice(Math.min(3, choices.length), 0, ...extra);
    }
    if (boundary > 0) {
      const units = raw.split("'");
      const count = units.length;
      choices = choices.filter((row: SelectionRow): boolean => row.consume_end === raw.length &&
        hanCount(row.text) === count)
        .map((row: SelectionRow): SelectionRow => ({ text: row.text, consume_end: boundary, lockedTail }));
      if (!choices.length && count > 1) {
        // Probe only the first unit. Keep the original draft untouched until ACK,
        // including when this second lookup fails or is superseded by another edit.
        const rest = source.slice(boundary).replace(/^'+/, '');
        const pending = units.slice(1).join("'") + (rest ? "'" + rest : '');
        if (pending.length <= 128) return this.replace(units[0], source, units[0].length, pending);
      }
    }
    this.raw = source;
    this.filtered = boundary > 0;
    this.choices = choices;
    this.revision++;
    return this.snapshot();
  }
  async request(operation: string, argument: string = ''): Promise<PinyinState> {
    if (operation === 'state' || operation === 'candidates') return this.snapshot();
    if (operation === 'clear') { this.pending = undefined; return this.replace(''); }
    if (operation === 'ack') {
      if (!this.pending) throw new Error('没有待写入候选');
      const row = this.pending;
      this.pending = undefined;
      if (this.learning) this.context = Array.from(this.context + row.text).slice(-16).join('');
      // Drop the confirmed prefix before any further I/O: a failed second query
      // must never cause the editor to insert the same text again.
      this.raw = row.lockedTail ?? this.raw.slice(row.consume_end).replace(/^'+/, '');
      this.choices = [];
      this.revision++;
      try { return await this.replace(this.raw); } catch (_) { return this.snapshot(); }
    }
    if (this.pending) throw new Error('请先确认上屏结果');
    if (operation === 'filter_spelling') {
      const parts = argument.split('@');
      if (parts.length !== 2 || parts[0] !== String(this.revision) || !this.raw) throw new Error('候选已更新');
      const path = parts[1];
      if (!path) return this.replace(this.raw);
      if (!/^[a-z]+('[a-z]+)*$/.test(path)) throw new Error('无效音节');
      let end = 0;
      for (const unit of path.split("'")) {
        if (!this.raw.startsWith(unit, end) || (unit.length > 1 && !this.complete(unit) && !/^(zh|ch|sh)$/.test(unit)))
          throw new Error('音节边界已变化');
        end += unit.length;
        if (this.raw[end] === "'") end++;
      }
      return this.replace(path, this.raw, end);
    }
    if (operation === 'key') {
      const code = Number(argument);
      if (code === 65288) return this.replace(this.raw.slice(0, -1));
      if (code === 65365 || code === 65366) return this.snapshot();
      if (code === 32 || code === 65293) operation = 'confirm';
      else if ((code >= 97 && code <= 122) || code === 39) return this.replace(this.raw + String.fromCharCode(code));
    }
    // The visible revision still belongs to the previous draft during lookup.
    if (this.replacing) throw new Error('候选正在更新');
    if (operation === 'select_absolute') {
      const parts = argument.split('@');
      if (parts.length !== 2 || !decimal(parts[0]) || parts[1] !== String(this.revision)) throw new Error('候选已更新');
      const row = this.choices[Number(parts[0])];
      if (!row) throw new Error('候选不存在');
      // Group toggles do not advance the draft revision. Recheck before arming ACK.
      if (row.fuzzyProbe && !this.variants(this.raw).includes(row.fuzzyProbe)) throw new Error('候选已更新');
      this.pending = row;
    } else if (operation === 'external') {
      const prefix = String(this.revision) + '@';
      if (!argument.startsWith(prefix) || argument.length <= prefix.length) throw new Error('外部候选已更新');
      this.pending = { text: argument.slice(prefix.length), consume_end: this.raw.length };
    } else if (operation === 'confirm') {
      if (!this.raw || (this.filtered && !this.choices.length)) return this.snapshot();
      this.pending = this.choices[0] || { text: this.raw, consume_end: this.raw.length };
    } else throw new Error('不支持的原生输入命令');
    return this.snapshot();
  }
}

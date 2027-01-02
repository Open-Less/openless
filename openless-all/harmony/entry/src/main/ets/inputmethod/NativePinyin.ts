// Mirrors the editor FIFO's state contract without running the Rime decoder.
export interface SelectionRow { text: string; consume_end: number; lockedTail?: string; fuzzyProbe?: string; }

// Count Han scalars, not UTF-16 units. Consumption offsets still refer to ASCII spelling.
export function hanCount(word: string): number {
  if (word.length === 1) {
    const code = word.charCodeAt(0);
    return code >= 0x3400 && code <= 0x9fff ? 1 : 0;
  }
  return /^[\u3400-\u9fff\u{20000}-\u{2fa1f}\u{30000}-\u{323af}]+$/u.test(word) ? Array.from(word).length : 0;
}
// Keep the decoder leader and the exact row objects used for partial commits.
export function mixPrefixChoices(rows: SelectionRow[], length: number): SelectionRow[] {
  if (rows.length < 3 || length < 4) return rows;
  const mixed = rows.slice();
  for (const slot of [2, 4, 6]) {
    if (slot >= mixed.length) break;
    const index = mixed.findIndex((row: SelectionRow, i: number): boolean =>
      i >= slot && row.consume_end < length && hanCount(row.text) > 0 && hanCount(row.text) <= 2);
    if (index < 0) break;
    if (index > slot && Array.from(mixed[slot].text).length >= 3) {
      mixed.splice(slot, 0, mixed.splice(index, 1)[0]);
    }
  }
  return mixed;
}
// Only use boundaries confirmed by the current decoder or an earlier full hit in this draft.
export function sentencePrefixes(rows: SelectionRow[], raw: string, complete: (part: string) => boolean, prior?: Map<string, string>, split?: string): SelectionRow[] {
  if ((rows.length < 3 && !prior?.size) || rows.length < 2 || rows[0].consume_end !== raw.length || !/^[a-z]{4,32}$/.test(raw)) return [];
  const units = hanCount(rows[0].text);
  if (units < 4 || rows[1].consume_end !== raw.length || hanCount(rows[1].text) !== units) return [];
  const parts = (split ?? displayRun(raw, complete)).split(' ');
  if (parts.length !== units || !parts.every(complete)) return [];
  const selected: SelectionRow[] = [];
  let end = 0;
  // Keep at least two syllables for the tail instead of peeling off a final character.
  for (let i = 0; i < Math.min(4, units - 2); i++) {
    end += parts[i].length;
    if (i === 0) continue;
    const prefix = rows.find((row: SelectionRow): boolean => row.consume_end === end &&
      rows[0].text.startsWith(row.text) && hanCount(row.text) === i + 1);
    if (prefix) {
      selected.unshift(prefix);
    } else {
      const word = prior?.get(raw.slice(0, end));
      if (word && hanCount(word) === i + 1 && rows[0].text.startsWith(word) &&
        !rows.some((row: SelectionRow): boolean => row.text === word)) {
        selected.unshift({ text: word, consume_end: end });
      }
    }
  }
  return selected.slice(0, 2);
}
function preferSentencePrefixes(rows: SelectionRow[], raw: string, complete: (part: string) => boolean, prior: Map<string, string>, split?: string): SelectionRow[] {
  const front = sentencePrefixes(rows, raw, complete, prior, split);
  const ranked = front.length ? [rows[0]].concat(front, rows.slice(1).filter((row: SelectionRow): boolean => !front.includes(row))) : rows;
  const leader = ranked[0];
  if (!leader || hanCount(leader.text) < 2 || complete(raw)) return ranked;
  const parts = split ? split.split(' ') : raw.split("'");
  if (parts.length < 2 || !complete(parts[0])) return ranked;
  // Each supplement has an independent dictionary hit for the exact leading
  // spelling. Never slice the sentence text or replace an existing native end.
  const seen = new Set<string>(ranked.map((row: SelectionRow): string => row.text));
  const extra: SelectionRow[] = [];
  const first = parts[0];
  const pair = first + parts[1];
  if (parts.length >= 3 && complete(parts[1])) {
    const end = split ? pair.length : pair.length + 1;
    for (const word of (wordPriors.get(pair) || []).slice(0, 8)) {
      if (hanCount(word) !== 2 || seen.has(word)) continue;
      seen.add(word);
      extra.push({ text: word, consume_end: end });
    }
  }
  for (const text of (exactCharacters.get(first) || []).slice(0, 32)) {
    if (seen.has(text)) continue;
    seen.add(text);
    extra.push({ text, consume_end: first.length });
  }
  const all = ranked.concat(extra);
  // Keep the attested initial first within its own tier.
  const singles = all.filter((row: SelectionRow): boolean => hanCount(row.text) === 1);
  // Earlier native alternatives may already fill an entire page of homophones.
  // Prefer the attested first character without changing its consumption.
  if (singles.length && hanCount(leader.text) >= 4 && leader.consume_end === raw.length) {
    const head = Array.from(leader.text)[0];
    const at = singles.findIndex((row: SelectionRow): boolean => row.consume_end === first.length && row.text === head);
    if (at > 0 && exactCharacters.get(first)?.includes(head)) singles.unshift(singles.splice(at, 1)[0]);
  }
  if (hanCount(leader.text) < 4) {
    if (hanCount(leader.text) === 2 || all.length <= 32) return all;
    const missing = all.slice(24).filter((row: SelectionRow): boolean => hanCount(row.text) === 1).slice(0, 8);
    return all.slice(0, 24).concat(missing, all.slice(24).filter((row: SelectionRow): boolean => !missing.includes(row)));
  }
  const headSingle = singles[0];
  const firstSingle = all.findIndex((row: SelectionRow): boolean => hanCount(row.text) === 1);
  if (headSingle && firstSingle >= 0 && all[firstSingle] !== headSingle) {
    all.splice(all.indexOf(headSingle), 1);
    all.splice(firstSingle, 0, headSingle);
  }
  return all;
}
// Keep the leader, non-Han slots and row identities; group before paging.
export function sentenceGroups<T>(rows: T[], label: (row: T) => string, continuation: boolean = false,
  length?: number, consume?: (row: T) => number | undefined): T[] {
  if (rows.length < 3) return rows;
  const leader = hanCount(label(rows[0]));
  if (leader < (continuation ? 3 : 4)) return rows;
  const sizes: number[] = [0];
  let previous = Number.MAX_SAFE_INTEGER;
  let mixed = false;
  for (let i = 1; i < rows.length; i++) {
    const count = hanCount(label(rows[i]));
    if (!count) { sizes.push(0); continue; }
    // For three-character leaders keep longer completions in decoder order.
    const size = leader === 3 && count >= 3 ? 3 : Math.max(2, count);
    if (size > previous) mixed = true;
    previous = size;
    sizes.push(size);
  }
  if (!mixed) return rows;
  // A longer resegmentation must not displace a full-span runner-up
  // already ranked beside the leader. Never infer a span from its label.
  const pair = !continuation && leader >= 5 && sizes[1] === leader && length !== undefined && length > 0 &&
    consume !== undefined && consume(rows[0]) === length && consume(rows[1]) === length;
  if (pair) sizes[1] = 0;
  const order: number[] = [];
  for (let i = 1; i < sizes.length; i++) if (sizes[i]) order.push(i);
  order.sort((a: number, b: number): number => sizes[b] - sizes[a]);
  const result = rows.slice();
  let at = 0;
  for (let i = 1; i < sizes.length; i++) if (sizes[i]) result[i] = rows[order[at++]];
  return result;
}
// Only for the six-choice actor pager, never a continuous menu. Restore
// native prefix grants displaced by partial resegmentations, not full readings.
export function sentencePage<T>(native: T[], grouped: T[], label: (row: T) => string,
  length: number, consume: (row: T) => number | undefined): T[] {
  if (grouped.length <= 6 || grouped[0] !== native[0] || consume(grouped[0]) !== length) return grouped;
  const lead = label(grouped[0]);
  const size = hanCount(lead);
  if (size < 5) return grouped;
  const first = grouped.slice(0, 6);
  const partial = (row: T): boolean => {
    const end = consume(row);
    return end !== undefined && end > 0 && end < length;
  };
  // A partial mixed sixth slot stays fixed. It must not suppress native
  // corrections in the four preceding unfinished Han slots.
  const fixedLast = !hanCount(label(first[5])) && partial(first[5]) && first[5] === native[5];
  const stop = fixedLast ? 5 : 6;
  if (first.slice(0, stop).some((row: T): boolean => !hanCount(label(row)) ||
      (consume(row) !== length && !partial(row)))) return grouped;
  // Keep same-length complete readings in order ahead of the native
  // predicate. Only unfinished Han slots can be exchanged for short rows.
  const alternatives = first.slice(1, stop);
  const overlong = alternatives.every((row: T): boolean => partial(row) ?
    hanCount(label(row)) > size && !lead.startsWith(label(row)) : hanCount(label(row)) === size);
  // A two-character head needs a full native correction group at the
  // same byte boundary, with no complete alternative on this page.
  const shortGroup = native.length >= 6 && overlong && alternatives.every(partial) &&
    native.slice(1, 5).every((row: T): boolean => hanCount(label(row)) === 2 &&
      consume(row) === consume(native[1]));
  if (native.length >= 6 && partial(native[1]) && lead.startsWith(label(native[1])) &&
      (shortGroup || hanCount(label(native[1])) >= 3) && hanCount(label(native[1])) <= size - 2 &&
      (overlong || alternatives.every((row: T): boolean => partial(row) ? hanCount(label(row)) >= size :
        fixedLast && hanCount(label(row)) === size))) {
    const result = grouped.slice();
    let slot = 1;
    for (let i = 1; i < stop; i++) {
      if (partial(first[i])) continue;
      result[i] = result[slot];
      result[slot++] = first[i];
    }
    let last = size;
    for (let i = 1; i < native.length && slot < stop; i++) {
      const row = native[i];
      const width = hanCount(label(row));
      if (!partial(row) || !width || width > last || (width > 2 && !lead.startsWith(label(row)))) continue;
      const at = result.indexOf(row);
      if (at < 6) continue;
      result[at] = result[slot];
      result[slot++] = row;
      last = width;
    }
    if (slot === stop && result.slice(1, stop).includes(native[1])) return result;
  }
  if (fixedLast) return grouped;
  // Two full readings can share a predicate but have different opening words.
  // Restore the native short grants only across unfinished long rows.
  if (native.length >= 6 && first[1] === native[1] && consume(first[1]) === length &&
      first.slice(2).every((row: T): boolean => partial(row) && hanCount(label(row)) >= size)) {
    const a = label(native[2]);
    const b = label(native[3]);
    const other = label(first[1]);
    if (a !== b && hanCount(a) === 2 && hanCount(b) === 2 && partial(native[2]) &&
        consume(native[2]) === consume(native[3]) && lead.startsWith(a) && other.startsWith(b) &&
        lead.slice(a.length) === other.slice(b.length)) {
      const result = grouped.slice();
      let slot = 2;
      for (let i = 2; i < native.length && slot < 6; i++) {
        const row = native[i];
        if (!partial(row) || hanCount(label(row)) !== 2) continue;
        const at = result.indexOf(row);
        if (at < 6) continue;
        result[at] = result[slot];
        result[slot++] = row;
      }
      return result;
    }
  }
  // Preserve existing short corrections, even when they disagree with the leader.
  if (first.slice(1, 5).some((row: T): boolean => partial(row) &&
      hanCount(label(row)) < size && !lead.startsWith(label(row)))) return grouped;
  const page = first.filter((row: T): boolean => !partial(row) ||
    hanCount(label(row)) > size || lead.startsWith(label(row)));
  if (page.length === 6) return grouped;
  const kept = page.length;
  for (let i = 1; i < Math.min(5, native.length) && page.length < 6; i++) {
    const row = native[i];
    const word = label(row);
    const count = hanCount(word);
    if (partial(row) && count >= 2 && count <= size - 2 && lead.startsWith(word) &&
        !first.includes(row)) page.push(row);
  }
  if (page.length === kept) return grouped;
  for (let i = 6; i < grouped.length && page.length < 6; i++) {
    const row = grouped[i];
    if (partial(row) && hanCount(label(row)) === 2 && !page.includes(row)) page.push(row);
  }
  if (page.length !== 6) return grouped;
  const tail = page.slice(1).sort((a: T, b: T): number => hanCount(label(b)) - hanCount(label(a)));
  // Do not undo an earlier full-span reservation or demote a complete reading.
  if (first.some((row: T, i: number): boolean => i > 0 && !partial(row) && tail.indexOf(row) >= i)) return grouped;
  const rest = grouped.slice(1).filter((row: T): boolean => !page.includes(row) && hanCount(label(row)) > 0);
  const ordered = tail.concat(rest);
  let at = 0;
  return grouped.map((row: T, i: number): T => i > 0 && hanCount(label(row)) > 0 ? ordered[at++] : row);
}
interface NativeRow extends SelectionRow { id: string; }
interface Reply { t9_batch?: boolean; status: string | null; generation: string; revision: string; candidates: NativeRow[]; }
interface T9Batch { lanes: string[]; events: Event[]; }
interface T9Reading { length: number; letters: number; rows: NativeRow[]; }
interface Event { event: string; reply?: Reply; raw?: string; generation?: string; revision?: string; words?: string[]; }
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
function verifiedInitial(initial: string, char: string, complete: (part: string) => boolean): boolean {
  let found = false;
  exactCharacters.forEach((readings: string[], key: string) => {
    if (!found && key.startsWith(initial) && readings.includes(char) && complete(key)) found = true;
  });
  return found;
}

// An initial stops displayRun. Only expose subsequent boundaries when a full-span
// sentence proves every reading. Normally require two fully spelled syllables.
function initialLeadSplit(raw: string, chars: string[], complete: (part: string) => boolean): string {
  if (chars.length > 16 || raw.length < chars.length + 2 || !exactCharacters.size) return '';
  const units: string[] = [];
  let offset = 0;
  let spelled = 0;
  let initials = 0;
  for (let i = 0; i < chars.length; i++) {
    const limit = Math.min(offset + 6, raw.length - (chars.length - i - 1));
    let unit = '';
    for (let end = limit; end > offset; end--) {
      const part = raw.slice(offset, end);
      if (exactCharacters.get(part)?.includes(chars[i]) && complete(part)) { unit = part; break; }
    }
    if (unit) spelled++;
    else {
      unit = raw.slice(offset, offset + 1);
      if (!/^[bpmfdtnlgkhjqxrzcsyw]$/.test(unit) || !verifiedInitial(unit, chars[i], complete)) return '';
      initials++;
    }
    units.push(unit);
    offset += unit.length;
  }
  // Two verified initials plus one long final reading (x z jian) also fixes both boundaries.
  const shortPhrase = units.length === 3 && initials === 2 && units[2].length >= 3;
  return offset === raw.length && initials > 0 && (spelled >= 2 || shortPhrase) ? units.join(' ') : '';
}
// A native full-span leader may use z + hui where displayRun chose zhui.
// Require every character to agree with the alternative, including the initial.
function mixedLeader(parts: string[], label: string, complete: (part: string) => boolean): string {
  if (parts.length < 3 || parts.length > 16 || hanCount(label) !== parts.length + 1) return "";
  const chars = Array.from(label);
  for (let i = 1; i < parts.length; i++) {
    const part = parts[i];
    if (!/^[zcs]h/.test(part) || !complete(part.slice(1))) continue;
    const units = parts.slice();
    units.splice(i, 1, part[0], part.slice(1));
    if (!units.every((unit: string, at: number): boolean => at === i ||
      (complete(unit) && !!exactCharacters.get(unit)?.includes(chars[at])))) continue;
    if (verifiedInitial(part[0], chars[i], complete)) return units.join(" ");
  }
  return "";
}

// A longest-first display split can swallow the beginning of the second
// syllable. Correct it only when the entire leader verifies the new split.
function alignedLeadSplit(raw: string, split: string, leader: SelectionRow, complete: (part: string) => boolean): string {
  if (leader.consume_end !== raw.length || leader.fuzzyProbe || raw.length > 48 || hanCount(leader.text) < 3) return split;
  const parts = split.split(' ');
  const first = parts[0];
  const mixed = mixedLeader(parts, leader.text, complete);
  if (mixed) return mixed;
  const chars = Array.from(leader.text);
  if (!complete(parts[parts.length - 1])) {
    const verified = initialLeadSplit(raw, chars, complete);
    if (verified) return verified;
    // Prefer an already proven z + h... path. Otherwise verify the whole digraph
    // and every subsequent full syllable before exposing a new boundary.
    if (chars.length <= 16 && /^[zcs]h[bpmfdtnlgkhjqxrzcsyw]/.test(raw)) {
      const initial = raw.slice(0, 2);
      const tail = displayRun(raw.slice(2), complete).split(' ');
      if (tail.length === chars.length - 1 && tail.every((unit: string, i: number): boolean =>
        complete(unit) && !!exactCharacters.get(unit)?.includes(chars[i + 1])) && verifiedInitial(initial, chars[0], complete)) {
        return initial + ' ' + tail.join(' ');
      }
    }
  }
  if (exactCharacters.get(first)?.includes(chars[0])) return split;
  for (let end = Math.min(6, raw.length - 1); end >= 1; end--) {
    const unit = raw.slice(0, end);
    if (unit === first || !exactCharacters.get(unit)?.includes(chars[0]) || !complete(unit)) continue;
    const rest = displayRun(raw.slice(end), complete).split(' ');
    if (rest.length === chars.length - 1 && rest.every((part: string, i: number): boolean =>
      complete(part) && !!exactCharacters.get(part)?.includes(chars[i + 1]))) {
      return unit + ' ' + rest.join(' ');
    }
  }
  return split;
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
const exactCharacters = new Map<string, string[]>();
// Whole-spelling groups (multi-char words keyed by their full pinyin) are
// kept apart from per-syllable priors so a two-char entry under a syllable
// key can never leak into the exact-syllable correction above.
const wordPriors = new Map<string, string[]>();
const t9Weights = new Map<string, number>();

// Only reorder two-syllable alternatives. Never replace a decoder path or
// move a completion ahead of a shorter spelling. Equal scores keep plan order.
export function rankT9Queries(queries: string[]): string[] {
  const ranked = queries.slice();
  const slots: number[] = [];
  for (let i = 0; i < queries.length; i++) {
    if (/^[a-z]{1,6}'[a-z]{1,6}$/.test(queries[i])) slots.push(i);
  }
  const order = slots.slice().sort((a: number, b: number): number =>
    (t9Weights.get(queries[b]) || 0) - (t9Weights.get(queries[a]) || 0) || a - b);
  for (let i = 0; i < slots.length; i++) ranked[slots[i]] = queries[order[i]];
  return ranked;
}

export function loadPinyinPriors(index: string[][]): void {
  priors.clear();
  exactCharacters.clear();
  wordPriors.clear();
  t9Weights.clear();
  for (const group of index) {
    if (!Array.isArray(group) || !group.length) continue;
    if (/^#[a-z]{1,6}'[a-z]{1,6}$/.test(group[0]) && group.length === 2 &&
      typeof group[1] === 'string' && /^[1-9][0-9]{0,14}$/.test(group[1])) {
      t9Weights.set(group[0].slice(1), Number(group[1]));
      continue;
    }
    if (/^=[a-z]{2,12}$/.test(group[0])) {
      wordPriors.set(group[0].slice(1), group.slice(1).filter((word: string): boolean =>
        typeof word === 'string' && hanCount(word) === 2));
      continue;
    }
    if (/^\+[a-z]{1,6}$/.test(group[0])) {
      const key = group[0].slice(1);
      const characters = exactCharacters.get(key) || [];
      for (let i = 1; i < group.length; i++) {
        const word = group[i];
        if (typeof word === 'string' && (word === '〇' || hanCount(word) === 1)) characters.push(word);
      }
      exactCharacters.set(key, characters);
      continue;
    }
    if (!/^(?:[a-z]{1,24}|:[bpmfdtnlgkhjqxrzcsyw]{2})$/.test(group[0])) continue;
    const initials = group[0].startsWith(':');
    // Keep the ranking priors bounded; only an exact syllable can use the tail.
    const characters: string[] = [];
    const readings: string[] = [];
    const whole: string[] = [];
    const limit = initials ? Math.min(9, group.length) : group.length;
    for (let i = 1; i < limit; i++) {
      const word = group[i];
      if (typeof word !== 'string' || word.length > 16) continue;
      const size = hanCount(word);
      if (!initials && size === 1) characters.push(word);
      if (i > 8) continue;
      if (size === (initials ? 2 : 1)) readings.push(word);
      else if (!initials && size >= 2 && size <= 8) whole.push(word);
    }
    if (!initials) exactCharacters.set(group[0], characters);
    priors.set(group[0], readings);
    if (whole.length) wordPriors.set(group[0], whole);
  }
}

// Display-only classification: never derive a commit or consumption boundary from text.
function expressionKind(label: string): number {
  if (/^[\u{1F000}-\u{1FAFF}\u2600-\u27BF][\u{1F000}-\u{1FAFF}\u2600-\u27BF\u200D\uFE0F\u{E0020}-\u{E007F}]*$/u.test(label) ||
      /^[0-9#*]\uFE0F?\u20E3$/u.test(label)) return 1;
  if (/^[^()（）]*[(（][^()（）]*[▽∇∀‿◡ᵕ⌒≧≦＾^ω꒳•◕⊙ಥ╥￣눈Дロ益皿﹏][^()（）]*[)）][^()（）]*$/u.test(label) ||
      /^ʕ.+ʔ$|^[(（]?[TtQqOo^][-_.ωw][TtQqOo^];?[)）]?$/u.test(label)) return 2;
  return 0;
}

// The live decoder takes the first 16 full spans. Rescue at most one of each
// kind at the tail of that window; keep the leader and all original grants.
function retainExpressions(rows: SelectionRow[], length: number): void {
  if (rows.length <= 16) return;
  const full = rows.filter((row: SelectionRow): boolean => row.consume_end === length);
  if (full.length <= 16) return;
  const protectedRows: SelectionRow[] = [];
  for (const row of full) {
    const kind = expressionKind(row.text);
    if (!kind || protectedRows.some((old: SelectionRow): boolean => expressionKind(old.text) === kind)) continue;
    protectedRows.push(row);
    if (protectedRows.length === 2) break;
  }
  const missing = protectedRows.filter((row: SelectionRow): boolean => full.indexOf(row) >= 16);
  if (!missing.length) return;
  // Remove only unprotected tail slots, then refill in source order.
  const page = full.slice(0, 16);
  for (const row of missing) {
    let slot = page.length - 1;
    while (protectedRows.includes(page[slot])) slot--;
    page.splice(slot, 1);
    page.push(row);
  }
  const ordered = page.concat(full.filter((row: SelectionRow): boolean => !page.includes(row)));
  let at = 0;
  for (let i = 0; i < rows.length; i++) {
    if (rows[i].consume_end === length) rows[i] = ordered[at++];
  }
}

// Only this pre-publication layer can add a missing exact dictionary row.
// Reuse every native row (including partial selections) with its own boundary.
export function selectionRows(raw: string, rows: SelectionRow[], complete: (part: string) => boolean, split?: string): SelectionRow[] {
  // Deduplicate native labels first; reuse the same index for missing priors.
  // Prefer the longest valid native boundary for duplicate labels.
  const unique: SelectionRow[] = [];
  const positions = new Map<string, number>();
  for (const row of rows) {
    const position = positions.get(row.text);
    if (position === undefined) {
      positions.set(row.text, unique.length);
      unique.push(row);
    } else if (row.consume_end > unique[position].consume_end && row.consume_end <= raw.length) {
      unique[position] = row;
    }
  }
  if (raw.length === 1 || complete(raw)) {
    for (const word of priors.get(raw) || initialWords(raw)) {
      // A partial native row must retain its original consumption boundary.
      if (positions.has(word)) continue;
      positions.set(word, unique.length);
      unique.push({ text: word, consume_end: raw.length });
    }
  }
  const ordered = spellingRows(raw, unique, (row: SelectionRow): string => row.text, complete,
    (row: SelectionRow): number => row.consume_end, split);
  retainExpressions(ordered, raw.length);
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
  // A display split is not unique (fang+an / fan+gan). Require both a
  // native boundary and a matching dictionary character for each reading.
  if (raw.length >= 3 && exactCharacters.size > 0 && /^[a-z]+$/.test(raw) && !complete(raw)) {
    const ends: number[] = [];
    for (const row of visible) {
      const end = row.consume_end;
      if (end < 2 || end > 6 || end >= raw.length || ends.includes(end) || hanCount(row.text) !== 1) continue;
      const unit = raw.slice(0, end);
      if (complete(unit) && exactCharacters.get(unit)?.includes(row.text)) ends.push(end);
    }
    if (ends.length) {
      ends.sort((a: number, b: number): number => b - a);
      const seen = new Set<string>(rows.map((row: SelectionRow): string => row.text));
      // Share the existing 32-row budget so a common reading cannot crowd out another.
      const limit = visible.length + 32;
      for (const end of ends) {
        const stop = Math.min(limit, visible.length + Math.ceil(32 / ends.length));
        for (const character of exactCharacters.get(raw.slice(0, end)) || []) {
          if (seen.has(character)) continue;
          seen.add(character);
          visible.push({ text: character, consume_end: end });
          if (visible.length >= stop) break;
        }
      }
    }
  }
  return visible;
}

// Keep the original objects: a display index is neither an actor id nor a
// consumption boundary. Explicit splits and mixed/initial spellings stay intact.
export function spellingRows<T>(raw: string, rows: T[], text: (row: T) => string,
  complete: (part: string) => boolean, consume?: (row: T) => number, split?: string): T[] {
  if (!/^[a-z]+$/.test(raw)) {
    if (!/^[a-z']+$/.test(raw)) return rows;
    // Explicit separators contribute to ACK offsets, not to the Han budget.
    const letters = raw.replace(/'/g, '').length;
    return rows.filter((row: T): boolean => hanCount(text(row)) <= letters);
  }
  const single = raw.length === 1;
  const syllable = single || complete(raw) || /^(zh|ch|sh)$/.test(raw);
  const parts = syllable ? [raw] : (split ?? displayRun(raw, complete)).split(' ');
  // displayRun leaves an unfinished suffix together. Count its initials,
  // not all keys in the completed prefix (ni+h+m, ni+zh).
  const tail = parts[parts.length - 1];
  const pending = parts.length > 1 && /^[bpmfdtnlgkhjqxrzcsyw]+$/.test(tail);
  const expected = pending ? parts.length - 1 + tail.replace(/[zcs]h/g, 'h').length :
    (syllable || parts.every(complete)) ? parts.length : raw.length;
  // A displayed syllable anywhere in a sentence may encode two readings.
  const splitReading = consume && parts.length >= 3 && !pending && parts.every(complete) &&
    parts.some((part: string): boolean => {
      for (let i = 1; i < part.length; i++) {
        if (complete(part.slice(0, i)) && complete(part.slice(i))) return true;
      }
      return false;
    });
  const alternate: T[] = [];
  const primary: T[] = [];
  const secondary: T[] = [];
  for (const row of rows) {
    const label = text(row);
    const size = label.length === 1 ? 1 : Array.from(label).length;
    if (size > 1 && (!consume || consume(row) === raw.length) && expressionKind(label)) {
      primary.push(row);
      continue;
    }
    if (single && size !== 1) continue;
    // Even a pure initials query cannot justify more Han characters than keys.
    if (size > raw.length && hanCount(label) > 0) continue;
    if (size === expected + 1 && consume && consume(row) === raw.length &&
      hanCount(label) > 0 && (splitReading || (row === rows[0] && !!mixedLeader(parts, label, complete)))) {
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
  // Reuse this pass's split. Only zh/ch/sh can reach here with a synthetic
  // single unit; preserve their original dictionary-based scoring split.
  const counts = syllable ? (split ?? displayRun(raw, complete)).split(' ') : parts;
  if (counts.length < 2) return ranked;
  // Only compare readings that can be scored against the displayed split.
  const spans = ranked.filter((row: T): boolean => !alternate.includes(row) && (!consume || consume(row) === raw.length) &&
    Array.from(text(row)).length >= 2);
  if (spans.length < 2) return ranked;
  const whole = wordPriors.get(raw);
  let syllablePriors: (string[] | undefined)[] = [];
  if (!whole || !whole.length) {
    syllablePriors = counts.map((part: string): string[] | undefined => priors.get(part));
    if (syllablePriors.some((entry: string[] | undefined): boolean => !entry || !entry.length)) return ranked;
  }
  const score = (row: T): number => {
    const word = text(row);
    if (whole && whole.length) {
      const at = whole.indexOf(word);
      return at >= 0 ? at : whole.length + 1;
    }
    const chars = Array.from(word);
    if (chars.length !== counts.length) return Number.MAX_SAFE_INTEGER;
    let total = 0;
    for (let i = 0; i < counts.length; i++) {
      const list = syllablePriors[i] as string[];
      const at = list.indexOf(chars[i]);
      total += at >= 0 ? at : list.length;
    }
    return total;
  };
  // Nothing can move if at most one row follows the protected prefix.
  const staged = !!whole && whole.length > 0;
  const protectedCount = staged || counts.length === 2 ? 1 : 3;
  if (spans.length <= protectedCount + 1) return ranked;
  const leader = staged ? 0 : score(spans[0]);
  const rest: { row: T; index: number; score: number }[] = [];
  for (let i = 1; i < spans.length; i++) {
    const value = score(spans[i]);
    // A better compositional score contradicts the decoder. Keep its entire order,
    // even when the conflicting word is inside the protected top three.
    if (!staged && value < leader) return ranked;
    if (i >= protectedCount) rest.push({ row: spans[i], index: i, score: value });
  }
  rest.sort((a, b): number => a.score - b.score || a.index - b.index);
  // spans is a subsequence of the private ranked array, in original order.
  // Walk both once and overwrite only eligible slots, never partial rows.
  let at = 0;
  for (let i = 0; i < ranked.length && at < spans.length; i++) {
    if (ranked[i] !== spans[at]) continue;
    if (at >= protectedCount) ranked[i] = rest[at - protectedCount].row;
    at++;
  }
  return ranked;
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
  private prefixLeaders: Map<string, string> = new Map<string, string>();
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
  // Keep only the current draft's display. Candidate rows and revision checks stay live.
  private preedit: string = '';
  private hasRetainedPrefix: boolean = false;
  private shortSpelling: string = '';
  private railContinuation?: string;
  private setDraft(raw: string, split?: string): void {
    if (this.raw === raw) return;
    this.hasRetainedPrefix = false;
    this.raw = raw;
    this.preedit = split ?? raw.split("'").map((run: string): string => displayRun(run, this.complete)).join("'");
  }
  private snapshot(offset: number = 0): PinyinState {
    const end = offset + 32;
    const more = !this.pending && end < this.choices.length;
    return { ok: true, session: this.session, revision: this.revision, input: this.raw, preedit: this.preedit,
      candidates: this.pending ? [] : this.choices.slice(offset, end).map((r: SelectionRow): string => r.text),
      commit: this.pending?.text || '', page: 0, hasNext: more, candidateOffset: offset, candidateHasNext: more };
  }
  // Capability belongs to this native session. No candidate survives across requests.
  private t9BatchSupported: boolean = false;
  private validReply(raw: string, reply: Reply): boolean {
    if (reply.status !== null || !decimal(reply.generation) || !decimal(reply.revision) ||
      !Array.isArray(reply.candidates)) return false;
    const seen = new Set<string>();
    for (const row of reply.candidates) {
      if (!row || !decimal(row.id) || seen.has(row.id) || typeof row.text !== 'string' || !row.text ||
        !Number.isInteger(row.consume_end) || row.consume_end <= 0 || row.consume_end > raw.length) {
        return false;
      }
      seen.add(row.id);
    }
    return true;
  }
  private async query(raw: string, request: string, phrases?: string[], batch?: T9Batch): Promise<Reply> {
    const frame = JSON.stringify({ version: 1, request: request,
      command: { command: batch ? 't9_text_candidates' : 'text_candidates',
        request: { raw: raw, context: this.context, scheme: 'full' }, alternatives: batch?.lanes } });
    const outer: Envelope = JSON.parse(await this.dispatch(frame)) as Envelope;
    if (!outer.ok || !outer.response) throw new Error('原生拼音不可用');
    const result: Response = JSON.parse(outer.response) as Response;
    const main = result.events.filter((e: Event): boolean => e?.event === 'text_candidates');
    const reply = main.length === 1 ? main[0].reply : undefined;
    if (result.request !== request || !reply || !this.validReply(raw, reply)) throw new Error('原生拼音回复无效');
    if (batch) {
      batch.events = result.events.filter((e: Event): boolean => e?.event === 't9_alternative');
    } else if (reply.t9_batch === true && String(this.sequence) === request) {
      this.t9BatchSupported = true;
    }
    if (phrases) {
      const supplements = result.events.filter((e: Event): boolean => e?.event === 'exact_text_phrases');
      const extra = supplements[0];
      const letters = raw.replace(/'/g, '').length;
      if (supplements.length === 1 && extra.raw === raw && extra.generation === reply.generation &&
        extra.revision === reply.revision && Array.isArray(extra.words) && extra.words.length <= 64 &&
        extra.words.every((text: string): boolean => typeof text === 'string' && text.length <= letters * 2 &&
          hanCount(text) >= 2 && hanCount(text) <= letters)) {
        for (const text of extra.words) phrases.push(text);
      }
    }
    return reply;
  }
  private editSerial: number = 0;
  private replacing: boolean = false;
  // Carry only text from a verified leader through this ACK, never a candidate handle.
  private confirmedRemainder(row: SelectionRow): string {
    const leader = this.choices[0];
    if (!leader || this.filtered || row.fuzzyProbe || leader.fuzzyProbe || row.lockedTail || leader.lockedTail ||
      leader.consume_end !== this.raw.length || row.consume_end >= this.raw.length || !leader.text.startsWith(row.text) ||
      !/^[a-z]+$/.test(this.raw) || this.preedit.replace(/ /g, '') !== this.raw) return '';
    const units = this.preedit.split(' ');
    const count = hanCount(row.text);
    if (!count || units.length > 16 || units.length - count < 3 || hanCount(leader.text) !== units.length ||
      units.slice(0, count).join('').length !== row.consume_end) return '';
    const chars = Array.from(leader.text);
    let spelled = 0;
    for (let i = 0; i < units.length; i++) {
      const part = units[i];
      if (this.complete(part) && exactCharacters.get(part)?.includes(chars[i])) spelled++;
      else if (!/^([zcs]h|[bpmfdtnlgkhjqxrzcsyw])$/.test(part) || !verifiedInitial(part, chars[i], this.complete)) return '';
    }
    if (spelled < 2) return '';
    return chars.slice(count).join('');
  }
  private async replace(raw: string, source: string = raw, boundary: number = 0, lockedTail?: string, retained?: string, continuation?: string): Promise<PinyinState> {
    if (raw.length > 128) throw new Error('请分段输入');
    const edit = ++this.editSerial;
    this.replacing = true;
    try {
      return await this.resolveEdit(raw, source, boundary, lockedTail, undefined, retained, continuation);
    } finally {
      if (edit === this.editSerial) this.replacing = false;
    }
  }
  // Secondary spellings share the digit draft, not its character offsets. Only a
  // whole reading can consume the entire displayed spelling; never borrow a prefix.
  private async t9Alternatives(lanes: string[], primary: Reply, batch?: T9Batch): Promise<T9Reading[]> {
    const readings: T9Reading[] = [];
    for (let i = 0; i < lanes.length; i++) {
      const lane = lanes[i];
      let result: Reply | undefined = undefined;
      if (batch) {
        // A missing or invalid lane never triggers another dispatch. Permit gaps,
        // but reject duplicated or reordered readings instead of rebinding a row.
        const matches = batch.events.filter((e: Event): boolean => e.raw === lane);
        if (matches.length !== 1) continue;
        const event = matches[0];
        const at = batch.events.indexOf(event);
        if (batch.events.some((e: Event, j: number): boolean => {
          const expected = lanes.indexOf(e.raw || '');
          return expected >= 0 && ((j < at && expected >= i) || (j > at && expected <= i));
        })) continue;
        result = event.reply;
        if (!result || !this.validReply(lane, result)) continue;
      } else {
        const id = String(++this.sequence);
        try { result = await this.query(lane, id); } catch (_) { /* Keep the primary menu. */ }
        if (String(this.sequence) !== id) throw new Error('原生候选已过期');
      }
      if (!result || result.generation !== primary.generation || result.revision !== primary.revision) continue;
      readings.push({ length: lane.length, letters: lane.replace(/'/g, '').length, rows: result.candidates });
    }
    return readings;
  }
  // Charge the two slots only after the primary menu (including partial rows,
  // fuzzy readings and supplements) is known. Never replace its consumption.
  private freshReadings(readings: T9Reading[], primary: SelectionRow[], length: number): SelectionRow[] {
    const seen = new Set<string>(primary.map((row: SelectionRow): string => row.text));
    const extra: SelectionRow[] = [];
    for (const reading of readings) {
      let accepted = 0;
      for (const row of reading.rows) {
        if (row.consume_end !== reading.length || seen.has(row.text)) continue;
        const size = hanCount(row.text);
        if (!size || size > reading.letters) continue;
        seen.add(row.text);
        extra.push({ text: row.text, consume_end: length });
        if (++accepted === 2) break;
      }
    }
    return extra;
  }
  // A single insertion inside an initials draft can leave a nasal final
  // unfinished. Confirm a previous whole reading against a completed syllable
  // with the unchanged suffix; never replay stale rows or replace the leader.
  private async middleReading(raw: string, primary: Reply): Promise<SelectionRow[]> {
    if (this.filtered || !primary.candidates.length || raw.length !== this.raw.length + 1 || raw.length > 32 ||
      !/^[a-z]+$/.test(raw) || raw.startsWith(this.raw)) return [];
    let at = 0;
    while (raw[at] === this.raw[at]) at++;
    if (at < 2 || raw.slice(at + 1) !== this.raw.slice(at) || !/[aeiouvn]/.test(raw[at])) return [];
    const left = raw.slice(0, at + 1);
    const unit = left.match(/(?:[zcs]h|[bpmfdtnlgkhjqxrzcsyw])[aeiouv]+n?$/);
    if (!unit || !/[bpmfdtnlgkhjqxrzcsyw]{2}/.test(raw)) return [];
    const endings = raw[at] === 'n' ? ['g'] : raw[at] === 'i' ? ['an', 'ng', 'n'] : ['ng', 'n'];
    const prior = this.choices.slice(0, 12).filter((r: SelectionRow): boolean =>
      r.consume_end === this.raw.length && hanCount(r.text) >= 3 && !r.lockedTail && !r.fuzzyProbe &&
      !primary.candidates.some((c: NativeRow): boolean => c.text === r.text));
    if (!prior.length) return [];
    for (const ending of endings) {
      if (!this.complete(unit[0] + ending)) continue;
      const probe = left + ending + raw.slice(at + 1);
      const id = String(++this.sequence);
      let result: Reply | undefined = undefined;
      try { result = await this.query(probe, id); } catch (_) { /* Preserve ordinary candidates. */ }
      if (String(this.sequence) !== id) throw new Error('原生候选已过期');
      if (!result || result.generation !== primary.generation || result.revision !== primary.revision) continue;
      for (const row of result.candidates.slice(0, 3)) {
        if (row.consume_end === probe.length && prior.some((r: SelectionRow): boolean => r.text === row.text)) {
          return [{ text: row.text, consume_end: raw.length }];
        }
      }
    }
    return [];
  }
  private async resolveEdit(raw: string, source: string, boundary: number, lockedTail?: string, t9Lanes?: string[], retained?: string, continuation?: string): Promise<PinyinState> {
    // Keep the editable spelling intact. Empty interior syllables are not decoder units.
    if (!boundary && !t9Lanes && raw.includes("''")) {
      raw = raw.replace(/([a-z])'{2,}(?=[a-z])/g, "$1'");
    }
    const request = String(++this.sequence);
    const phrases: string[] = [];
    const batch: T9Batch | undefined = t9Lanes && this.t9BatchSupported ? { lanes: t9Lanes, events: [] } : undefined;
    const reply = raw ? await this.query(raw, request, phrases, batch) : undefined;
    if (String(this.sequence) !== request) throw new Error('原生候选已过期');
    const edit = this.editSerial;
    const readings = reply && t9Lanes ? await this.t9Alternatives(t9Lanes, reply, batch) : undefined;
    const alternatives: SelectionRow[] = !readings && reply && !boundary && raw === source &&
      raw.length === this.raw.length + 1 && !raw.startsWith(this.raw) ? await this.middleReading(raw, reply) : [];
    if (edit !== this.editSerial) throw new Error('原生候选已过期');
    // Only share a plain, unchanged spelling. Locked readings and explicit
    // separators can have different decoder and editor boundaries.
    let split = !boundary && raw === source && /^[a-z]+$/.test(raw)
      ? (retained ?? (raw === this.raw ? this.preedit : displayRun(raw, this.complete))) : undefined;
    let choices: SelectionRow[] = reply ? selectionRows(raw, reply.candidates, this.complete, split) : [];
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
    if (reply && (phrases.length || exactCharacters.has(raw))) {
      const seen = new Set<string>(choices.map((row: SelectionRow): string => row.text));
      for (const row of reply.candidates) seen.add(row.text);
      for (const text of phrases.concat(exactCharacters.get(raw) || [])) {
        if (seen.has(text)) continue;
        seen.add(text);
        choices.push({ text, consume_end: raw.length });
      }
    }
    if (boundary > 0) {
      const units = raw.split("'");
      const count = units.length;
      choices = choices.filter((row: SelectionRow): boolean => row.consume_end === raw.length &&
        (hanCount(row.text) === count || (count === 1 && row.text === '〇')))
        .map((row: SelectionRow): SelectionRow => ({ text: row.text, consume_end: boundary, lockedTail }));
      if (!choices.length && count > 1) {
        // Probe only the first unit. Keep the original draft untouched until ACK,
        // including when this second lookup fails or is superseded by another edit.
        const rest = source.slice(boundary).replace(/^'+/, '');
        const pending = units.slice(1).join("'") + (rest ? "'" + rest : '');
        const firstEnd = source.startsWith(units[0]) ? units[0].length : (/^(zh|ch|sh)/.test(source) ? 2 : 1);
        if (pending.length <= 128) return this.replace(units[0], source, firstEnd, pending);
      }
    }
    // Reuse only full, independently decoded leaders from this uninterrupted draft.
    // Keep no actor handles, and never query the decoder a second time.
    if (boundary || this.filtered || !this.raw || !raw.startsWith(this.raw) || raw.length !== this.raw.length + 1 ||
      raw.length > 32 || !/^[a-z]+$/.test(raw)) this.prefixLeaders.clear();
    const top = reply?.candidates[0];
    if (!boundary && top && top.consume_end === raw.length && raw.length <= 32 &&
      /^[a-z]+$/.test(raw) && hanCount(top.text) >= 2 && hanCount(top.text) <= 4) {
      this.prefixLeaders.set(raw, top.text);
    }
    if (split && !retained && !t9Lanes && choices.length) {
      split = alignedLeadSplit(raw, split, choices[0], this.complete);
    }
    // Keep a verified short spelling only while deleting/retyping its exact tail.
    // Never infer boundaries for another spelling or override a fresh decoder split.
    if (boundary || t9Lanes || this.filtered || raw !== source || raw.length < 2) {
      this.shortSpelling = '';
    } else {
      if (!this.shortSpelling.replace(/ /g, '').startsWith(raw)) this.shortSpelling = '';
      if (!this.shortSpelling && raw.length < this.raw.length && this.raw.startsWith(raw) &&
        this.preedit.replace(/ /g, '') === this.raw &&
        (/^[bpmfdtnlgkhjqxrzcsyw] [bpmfdtnlgkhjqxrzcsyw] [a-z]{3,6}$/.test(this.preedit) ||
          /^[zcs]h( [a-z]{1,6}){2,15}$/.test(this.preedit))) {
        this.shortSpelling = this.preedit;
      }
      if (split === raw && this.shortSpelling) {
        let end = 0;
        for (let keys = 0; keys < raw.length; end++) {
          if (this.shortSpelling[end] !== ' ') keys++;
        }
        split = this.shortSpelling.slice(0, end);
      }
    }
    const refreshPrefix = this.hasRetainedPrefix && source === this.raw && raw === source && !boundary && !t9Lanes;
    const prefixSplit = retained ?? (refreshPrefix ? this.preedit : undefined);
    const previous = prefixSplit ? this.choices[0] : undefined;
    this.hasRetainedPrefix = false;
    const previousLength = this.raw.length;
    this.setDraft(source, split);
    this.filtered = boundary > 0;
    this.choices = boundary > 0 ? choices : preferSentencePrefixes(mixPrefixChoices(choices, raw.length), raw, this.complete, this.prefixLeaders, split);
    if (readings && readings.length) {
      const fresh = this.freshReadings(readings, this.choices, raw.length);
      this.choices.splice(Math.min(2, this.choices.length), 0, ...fresh);
    } else if (alternatives.length) {
      const seen = new Set<string>(this.choices.map((row: SelectionRow): string => row.text));
      const fresh = alternatives.filter((row: SelectionRow): boolean => !seen.has(row.text));
      // Retain the primary leader and every original row with its own consumption.
      this.choices.splice(Math.min(2, this.choices.length), 0, ...fresh);
    }
    // Single-Han view filters the first 32 rows locally. Keep the phrase leader,
    // and only fill a missing initial for an unambiguous abbreviated first unit.
    if (!boundary && !t9Lanes && this.choices.length && !this.complete(raw) &&
        !this.choices.slice(0, 32).some((row: SelectionRow): boolean => hanCount(row.text) === 1)) {
      const head = /^(zh|ch|sh|[bpmfdtnlgkhjqxryw]|[zcs](?!h))(?='+[a-z]|[bpmfdtnlgkhjqxrzcsyw])/.exec(raw);
      if (head) {
        const seen = new Set<string>(this.choices.map((row: SelectionRow): string => row.text));
        const extra: SelectionRow[] = [];
        for (const entry of INITIAL_WORDS) {
          const text = entry.slice(-1);
          if (entry.startsWith(head[0]) && !seen.has(text)) extra.push({ text, consume_end: head[0].length });
        }
        this.choices.splice(Math.min(32 - extra.length, this.choices.length), 0, ...extra);
      }
    }
    // Reuse the displayed split on refresh as well as on the shortening edit.
    if (split && !t9Lanes && split.includes(' ') && this.complete(raw)) {
      const units = split.split(' ');
      const match = this.choices.findIndex((row: SelectionRow): boolean => {
        if (row.fuzzyProbe || row.consume_end !== raw.length || hanCount(row.text) !== units.length) return false;
        const chars = Array.from(row.text);
        return units.every((unit: string, i: number): boolean => !!exactCharacters.get(unit)?.includes(chars[i]));
      });
      if (match > 0) this.choices.unshift(this.choices.splice(match, 1)[0]);
    }
    if (prefixSplit && previous && !previous.fuzzyProbe && previous.consume_end === previousLength) {
      const units = prefixSplit.split(/[ ']/);
      const head = Array.from(previous.text).slice(0, units.length);
      if (units.length >= 2 && units.every((unit: string, i: number): boolean =>
        this.complete(unit) && !!exactCharacters.get(unit)?.includes(head[i]))) {
        const prefix = head.join('');
        const at = this.choices.findIndex((row: SelectionRow): boolean =>
          !row.fuzzyProbe && row.consume_end === raw.length && row.text === prefix);
        this.hasRetainedPrefix = at >= 0;
        if (at > 0) this.choices.unshift(this.choices.splice(at, 1)[0]);
      }
    }
    // Drop only a redundant spelling echo behind a Chinese sentence. Preserve
    // literal defaults, normal English suggestions and fuzzy-only confirmation.
    if (!boundary && this.choices.length && hanCount(this.choices[0].text) >= 2 &&
      this.preedit.split(/[ ']/).every(this.complete)) {
      this.choices = this.choices.filter((row: SelectionRow): boolean => row.text !== raw || row.consume_end !== raw.length);
    }
    // A validated empty reply is a vocabulary miss, not a failed lookup.
    // Do not bypass filtering if the decoder supplied rows that were all discarded.
    if (continuation && reply && (this.choices.length > 0 || reply.candidates.length === 0) && raw === source && !boundary) {
      const at = this.choices.findIndex((item: SelectionRow): boolean => item.text === continuation);
      if (at < 0) this.choices.unshift({ text: continuation, consume_end: raw.length });
      else if (at > 0 && this.choices[at].consume_end === raw.length && !this.choices[at].fuzzyProbe) {
        this.choices.unshift(this.choices.splice(at, 1)[0]);
      }
    }
    if (!boundary) this.choices = sentenceGroups(this.choices, (row: SelectionRow): string => row.text, continuation !== undefined);
    // Reserve first-page space for real partial choices. Keep the two
    // leading sentences and carry displaced rows into the next page.
    if (!boundary && !t9Lanes && !continuation && this.choices.length > 32 &&
        hanCount(this.choices[0].text) >= 4 && this.choices[0].consume_end === raw.length) {
      const short = this.choices.slice(2).filter((row: SelectionRow): boolean =>
        row.consume_end > 0 && row.consume_end < raw.length && !row.fuzzyProbe &&
        (hanCount(row.text) === 1 || hanCount(row.text) === 2));
      const start = Math.max(2, 32 - short.length);
      if (short.length && this.choices.indexOf(short[0]) > start) {
        const selected = short.slice(0, 32 - start);
        const moved = new Set<SelectionRow>(selected);
        this.choices = this.choices.slice(0, start).concat(selected,
          this.choices.slice(start).filter((row: SelectionRow): boolean => !moved.has(row)));
      }
    }
    // Group after all supplements, before slicing pages. Move the original
    // rows so absolute selection retains its consumption and ACK metadata.
    if (!boundary && !t9Lanes && this.choices.length && hanCount(this.choices[0].text) === 2) {
      const singles: SelectionRow[] = [];
      let write = 0;
      for (let i = 0; i < this.choices.length; i++) {
        const row = this.choices[i];
        const size = hanCount(row.text);
        if (size === 1) singles.push(row);
        else if (size === 2) this.choices[write++] = row;
        else {
          for (const single of singles) this.choices[write++] = single;
          singles.length = 0;
          write = i + 1;
        }
      }
      for (const single of singles) this.choices[write++] = single;
    }
    if (!boundary && raw !== source) {
      // Convert decoder prefix ends back to the original draft before ACK slices it.
      const ends: number[] = [0];
      for (let i = 0; i < source.length; i++) {
        if (source[i] === raw[ends.length - 1]) ends.push(i + 1);
      }
      for (const row of this.choices) row.consume_end = ends[row.consume_end];
    }
    // A rail probe changes the candidate list, not the confirmed draft.
    // Retain only a verified full-tail leader, never a filtered candidate row.
    if (!boundary) {
      const first = this.choices[0];
      this.railContinuation = continuation && first?.text === continuation && first.consume_end === raw.length &&
        !first.fuzzyProbe ? continuation : undefined;
    }
    this.revision++;
    return this.snapshot();
  }
  async request(operation: string, argument: string = ''): Promise<PinyinState> {
    if (operation === 'state') return this.snapshot();
    if (operation === 'candidates') {
      const parts = argument.split('@');
      if (this.pending || this.replacing || parts.length !== 2 || parts[1] !== String(this.revision) ||
        !decimal(parts[0]) || Number(parts[0]) > this.choices.length) throw new Error('候选已更新');
      return this.snapshot(Number(parts[0]));
    }
    if (operation === 'clear') { this.prefixLeaders.clear(); this.pending = undefined; return this.replace(''); }
    if (operation === 'ack') {
      if (!this.pending) throw new Error('没有待写入候选');
      const row = this.pending;
      const continuation = this.confirmedRemainder(row);
      this.railContinuation = undefined;
      this.prefixLeaders.clear();
      this.pending = undefined;
      if (this.learning) this.context = Array.from(this.context + row.text).slice(-16).join('');
      // Drop the confirmed prefix before any further I/O: a failed second query
      // must never cause the editor to insert the same text again.
      const tailSplit = continuation ? this.preedit.split(' ').slice(hanCount(row.text)).join(' ') : undefined;
      this.shortSpelling = '';
      this.setDraft(row.lockedTail ?? this.raw.slice(row.consume_end).replace(/^'+/, ''), tailSplit);
      this.choices = [];
      this.revision++;
      try { return await this.replace(this.raw, this.raw, 0, undefined, undefined, continuation); } catch (_) { return this.snapshot(); }
    }
    if (this.pending) throw new Error('请先确认上屏结果');
    if (operation === 't9_encoding') {
      const lanes = argument.split('|');
      if (this.replacing || lanes.length > 4 ||
        lanes.some((lane: string): boolean => !/^[a-z']{0,128}$/.test(lane) || (!lane && lanes.length > 1))) {
        throw new Error('无效九键编码');
      }
      if (lanes.length === 1) return this.replace(argument);
      const edit = ++this.editSerial;
      this.replacing = true;
      try {
        return await this.resolveEdit(lanes[0], lanes[0], 0, undefined, lanes.slice(1));
      } finally {
        if (edit === this.editSerial) this.replacing = false;
      }
    }
    if (operation === 'replace_encoding') {
      const parts = argument.split('@');
      if (this.replacing || !this.raw || parts.length !== 2 || parts[0] !== String(this.revision) ||
        !/^[a-z']{0,128}$/.test(parts[1])) throw new Error('拼音编码已更新');
      // Preserve complete syllables when shortening a verified draft.
      let retained: string | undefined = undefined;
      if (parts[1] && this.raw.startsWith(parts[1]) && this.raw.length > parts[1].length &&
        !this.filtered && this.preedit.replace(/ /g, '') === this.raw) {
        let prefix = '';
        for (const unit of this.preedit.split(' ')) {
          // Only preserve initials already separated in this draft. Never infer
          // new boundaries from a raw tail or across a manual apostrophe.
          if (!/^([zcs]h|[bpmfdtnlgkhjqxrzcsyw])$/.test(unit) && !unit.split("'").every(this.complete)) break;
          prefix += (prefix ? ' ' : '') + unit;
          if (prefix.replace(/ /g, '') === parts[1]) { retained = prefix; break; }
        }
      }
      return this.replace(parts[1], parts[1], 0, undefined, retained);
    }
    if (operation === 'filter_spelling') {
      const parts = argument.split('@');
      if (parts.length !== 2 || parts[0] !== String(this.revision) || !this.raw) throw new Error('候选已更新');
      const path = parts[1];
      if (!path) return this.replace(this.raw, this.raw, 0, undefined, undefined, this.railContinuation);
      if (!/^[a-z]+('[a-z]+)*$/.test(path)) throw new Error('无效音节');
      let end = 0;
      if (path.length > 128) throw new Error('无效音节');
      for (const unit of path.split("'")) {
        if (this.raw.startsWith(unit, end)) {
          if (unit.length > 1 && !this.complete(unit) && !exactCharacters.has(unit) && !/^(zh|ch|sh)$/.test(unit)) throw new Error('音节边界已变化');
          end += unit.length;
        } else {
          const initial = /^(zh|ch|sh|[bpmfdtnlgkhjqxryw]|[zcs](?!h))(?=$|['bpmfdtnlgkhjqxrzcsyw])/.exec(this.raw.slice(end));
          let key = initial ? initial[0] : '';
          // A verified display boundary can separate z + hui even though raw starts with zh.
          if (!key && /^[zcs]h/.test(this.raw.slice(end)) && this.preedit.replace(/ /g, '') === this.raw) {
            let offset = 0;
            for (const shown of this.preedit.split(' ')) {
              if (offset === end && shown.length === 1) key = shown;
              offset += shown.length;
            }
          }
          if (!key || !unit.startsWith(key) || !this.complete(unit)) throw new Error('音节边界已变化');
          end += key.length;
        }
        while (this.raw[end] === "'") end++;
      }
      return this.replace(path, this.raw, end);
    }
    if (operation === 'key') {
      const code = Number(argument);
      if (code === 65288) return this.replace(this.raw.slice(0, -1));
      if (code === 65365 || code === 65366) return this.snapshot();
      if (code === 32 || code === 65293) operation = 'confirm';
      else if ((code >= 97 && code <= 122) || code === 39) {
        let prefix = this.raw;
        if (!this.filtered && this.complete(prefix) && this.preedit.includes(' ') &&
          this.preedit.replace(/ /g, '') === prefix && this.choices.length) {
          const units = this.preedit.split(' ');
          const lead = this.choices[0];
          const chars = Array.from(lead.text);
          if (!lead.fuzzyProbe && lead.consume_end === prefix.length && chars.length === units.length &&
            units.every((unit: string, i: number): boolean => !!exactCharacters.get(unit)?.includes(chars[i]))) {
            prefix = units.join("'");
          }
        }
        return this.replace(prefix + String.fromCharCode(code));
      }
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

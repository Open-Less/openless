// Mirrors the editor FIFO's state contract without running the Rime decoder.
export interface SelectionRow { text: string; consume_end: number; }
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
export function loadPinyinPriors(index: string[][]): void {
  priors.clear();
  for (const group of index) {
    if (!Array.isArray(group) || !group.length || !/^(?:[a-z]{1,6}|:[bpmfdtnlgkhjqxrzcsyw]{2})$/.test(group[0])) continue;
    const size = group[0].startsWith(':') ? 2 : 1;
    priors.set(group[0], group.slice(1, 9).filter((word: string): boolean =>
      typeof word === 'string' && word.length === size && /^[\u3400-\u9fff]+$/.test(word)));
  }
}

// Only this pre-publication layer can add a missing exact dictionary row.
// Reuse every native row (including partial selections) with its own boundary.
export function selectionRows(raw: string, rows: SelectionRow[], complete: (part: string) => boolean): SelectionRow[] {
  const expanded = rows.slice();
  if (raw.length === 1 || complete(raw)) {
    for (const word of priors.get(raw) || initialWords(raw)) {
      if (!rows.some((row: SelectionRow): boolean => row.text === word)) {
        expanded.push({ text: word, consume_end: raw.length });
      }
    }
  }
  return spellingRows(raw, expanded, (row: SelectionRow): string => row.text, complete,
    (row: SelectionRow): number => row.consume_end);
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
  const primary: T[] = [];
  const secondary: T[] = [];
  for (const row of rows) {
    const size = Array.from(text(row)).length;
    if (single && size !== 1) continue;
    // Even a pure initials query cannot justify more Han characters than keys.
    if (size > raw.length && /^[\u3400-\u9fff]+$/.test(text(row))) continue;
    if (size > expected) secondary.push(row);
    else primary.push(row);
  }
  const ranked = primary.concat(secondary);
  const exact = complete(raw);
  const prior = single ? (priors.get(raw) || initialWords(raw)) : priors.get(exact ? raw : ':' + raw);
  if (!prior || !prior.length || !ranked.length) return ranked;
  if (single) {
    // Preserve native order among common choices and retain every uncommon row.
    const common: T[] = [];
    const rest: T[] = [];
    for (const row of ranked) {
      if (prior.includes(text(row))) common.push(row);
      else rest.push(row);
    }
    return common.concat(rest);
  }
  // Only rescue a dictionary-leading abbreviation hidden beyond the first
  // page. A very frequent native default keeps its position.
  if (!exact && prior.includes(text(ranked[0]))) return ranked;
  for (let i = exact ? prior.length - 1 : 0; i >= 0; i--) {
    const pos = ranked.findIndex((row: T): boolean => text(row) === prior[i] && (!consume || consume(row) === raw.length));
    if (pos > 0 && (exact || pos >= 6)) ranked.unshift(ranked.splice(pos, 1)[0]);
  }
  return ranked;
}

export class NativePinyin {
  private sequence: number = 1; // enter_editor owns request 1
  private revision: number = 0;
  private raw: string = '';
  private choices: SelectionRow[] = [];
  private pending?: SelectionRow;
  private context: string = '';
  private dispatch: (frame: string) => Promise<string>;
  private session: string;
  private learning: boolean;
  private complete: (part: string) => boolean;
  constructor(session: string, dispatch: (frame: string) => Promise<string>, learning: boolean,
    complete: (part: string) => boolean) {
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
  private async replace(raw: string): Promise<PinyinState> {
    if (raw.length > 128) throw new Error('请分段输入');
    const request = String(++this.sequence);
    let reply: Reply | undefined = undefined;
    if (raw) {
      const frame = JSON.stringify({ version: 1, request: request,
        command: { command: 'text_candidates', request: { raw: raw, context: this.context, scheme: 'full' } } });
      const outer: Envelope = JSON.parse(await this.dispatch(frame)) as Envelope;
      if (!outer.ok || !outer.response) throw new Error('原生拼音不可用');
      const result: Response = JSON.parse(outer.response) as Response;
      const event = result.events.find((e: Event): boolean => e.event === 'text_candidates');
      reply = event?.reply;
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
    }
    if (String(this.sequence) !== request) throw new Error('原生候选已过期');
    this.raw = raw;
    this.choices = reply ? selectionRows(raw, reply.candidates, this.complete) : [];
    if (!this.choices.length) {
      this.choices = initialWords(raw).map((text: string): SelectionRow => ({ text: text, consume_end: 1 }));
    }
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
      this.raw = this.raw.slice(row.consume_end).replace(/^'+/, '');
      this.choices = [];
      this.revision++;
      try { return await this.replace(this.raw); } catch (_) { return this.snapshot(); }
    }
    if (this.pending) throw new Error('请先确认上屏结果');
    if (operation === 'key') {
      const code = Number(argument);
      if (code === 65288) return this.replace(this.raw.slice(0, -1));
      if (code === 65365 || code === 65366) return this.snapshot();
      if (code === 32 || code === 65293) operation = 'confirm';
      else if ((code >= 97 && code <= 122) || code === 39) return this.replace(this.raw + String.fromCharCode(code));
    }
    if (operation === 'select_absolute') {
      const parts = argument.split('@');
      if (parts.length !== 2 || !decimal(parts[0]) || parts[1] !== String(this.revision)) throw new Error('候选已更新');
      this.pending = this.choices[Number(parts[0])];
      if (!this.pending) throw new Error('候选不存在');
    } else if (operation === 'external') {
      const prefix = String(this.revision) + '@';
      if (!argument.startsWith(prefix) || argument.length <= prefix.length) throw new Error('外部候选已更新');
      this.pending = { text: argument.slice(prefix.length), consume_end: this.raw.length };
    } else if (operation === 'confirm') {
      if (!this.raw) return this.snapshot();
      this.pending = this.choices[0] || { text: this.raw, consume_end: this.raw.length };
    } else throw new Error('不支持的原生输入命令');
    return this.snapshot();
  }
}

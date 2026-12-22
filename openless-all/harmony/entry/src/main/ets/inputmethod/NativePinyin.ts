// Mirrors the editor FIFO's state contract without running the Rime decoder.
interface NativeRow { id: string; text: string; consume_end: number; }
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
export class NativePinyin {
  private sequence: number = 1; // enter_editor owns request 1
  private revision: number = 0;
  private raw: string = '';
  private reply?: Reply;
  private pending?: NativeRow;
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
    const rows = this.reply?.candidates || [];
    const display = this.raw.split("'").map((run: string): string => displayRun(run, this.complete)).join("'");
    return { ok: true, session: this.session, revision: this.revision, input: this.raw, preedit: display,
      candidates: this.pending ? [] : rows.map((r: NativeRow): string => r.text),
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
    this.reply = reply;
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
      this.reply = undefined;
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
      this.pending = this.reply?.candidates[Number(parts[0])];
      if (!this.pending) throw new Error('候选不存在');
    } else if (operation === 'external') {
      const prefix = String(this.revision) + '@';
      if (!argument.startsWith(prefix) || argument.length <= prefix.length) throw new Error('外部候选已更新');
      this.pending = { id: '0', text: argument.slice(prefix.length), consume_end: this.raw.length };
    } else if (operation === 'confirm') {
      if (!this.raw) return this.snapshot();
      this.pending = this.reply?.candidates[0] || { id: '0', text: this.raw, consume_end: this.raw.length };
    } else throw new Error('不支持的原生输入命令');
    return this.snapshot();
  }
}

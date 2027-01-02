import { InputMethodExtensionContext } from '@kit.IMEKit';
import nativeHost from 'libopenless_harmony.so';
import { enterCandidateEditor, initializeRime, rimeRequest, rimeSessionGeneration, RimeState } from '../inputmethod/RimeClient';
import { HarmonyContactNames } from './HarmonyContactNames';
import { contactCompletions } from './ImeLocalContacts';
import { hanCount, initialWords, selectionRows, SelectionRow } from '../inputmethod/NativePinyin';
import { pinyinComplete } from '../inputmethod/PinyinSyllables';

interface PredictionKey { ok: boolean; key?: string; }
interface DecodeJob { raw: string; segments?: Map<string, string>; resolve: (rows: string[]) => void; }
interface QueryBody { raw: string; context: string; scheme: string; }
interface QueryCommand { command: string; request: QueryBody; }
interface CandidateOuter { ok: boolean; error?: string; handle?: string; response?: string; }
interface NativeTextCandidate { id: string; text: string; consume_end: number; }
interface NativeTextCandidateReply {
  status: 'native_unavailable' | 'native_unsupported' | null;
  generation: string;
  revision: string;
  candidates: NativeTextCandidate[];
}
interface NativeCandidateEvent { event: string; reply?: NativeTextCandidateReply; }
interface NativeCandidateResponse { events?: NativeCandidateEvent[]; }

function decimalId(value: string): boolean { return /^(0|[1-9][0-9]*)$/.test(value); }

export class HarmonyImeLiveDecoder {
  private pending?: DecodeJob;
  private running: boolean = false;
  private closed: boolean = false;
  private rimeSession: string = '';
  private rimeGeneration: number = -1;
  private candidateHandle: string = '';
  private candidateCreate?: Promise<string>;
  private candidateRequest: number = 1;
  private context: InputMethodExtensionContext;
  private nativeAssetDir: string;
  private pinyin: boolean;
  private hints: Map<string, string> = new Map<string, string>();
  private scheme: string;
  private isWubi: boolean;

  label(raw: string, text: string): string {
    const code = this.hints.get(raw + '|' + text);
    return this.isWubi && code ? text + ' ' + code : text;
  }

  constructor(context: InputMethodExtensionContext, pinyin: boolean = true, scheme: string = 'full', nativeAssetDir: string = '') {
    this.context = context;
    this.nativeAssetDir = nativeAssetDir;
    this.pinyin = pinyin;
    this.scheme = scheme;
    this.isWubi = scheme === 'wubi86' || scheme === 'wubi98';
  }

  decode(raw: string, segments?: Map<string, string>): Promise<string[]> {
    if (!this.pinyin || this.closed || !/^[a-z'][a-z']{0,127}$/.test(raw) ||
      (this.isWubi && !/^[a-z]{1,4}$/.test(raw))) return Promise.resolve([]);
    return new Promise<string[]>((resolve: (rows: string[]) => void): void => {
      this.pending?.resolve([]);
      this.pending = { raw: raw, resolve: resolve, segments: segments };
      this.run();
    });
  }

  async predict(before: string): Promise<string[]> {
    if (this.closed || !before) return [];
    try {
      await initializeRime(this.context.filesDir, this.context.resourceManager, 'rime-user', this.context.cacheDir);
      if (this.closed) return [];
      let key = Array.from(before).slice(-8).join('');
      if (/[\u3400-\u9fff]/.test(key)) {
        try {
          const reply = JSON.parse(await nativeHost.imeActorLiveCall('prediction_key', '', key)) as PredictionKey;
          if (reply.ok === true && typeof reply.key === 'string' && reply.key.length > 0 &&
            Array.from(reply.key).length <= 8) key = reply.key;
        } catch (_) { /* Older cores only accept the original key. */ }
        if (this.closed) return [];
      }
      const result = await rimeRequest('predict', '', key);
      // Keep the native page intact until the controller validates and caps distinct rows.
      return this.closed ? [] : result.candidates.slice(0, 32);
    } catch (_) { return []; }
  }

  private async createCandidateActor(): Promise<string> {
    if (this.closed || !this.nativeAssetDir) return '';
    const config = JSON.stringify({ dataset: '11', replica: '92', native_asset_dir: this.nativeAssetDir });
    const outer: CandidateOuter = JSON.parse(await nativeHost.imeCandidateCreate(config)) as CandidateOuter;
    if (!outer.ok || !outer.handle) return '';
    if (this.closed) {
      await nativeHost.imeCandidateDestroy(outer.handle).catch((): string => '');
      return '';
    }
    try { await enterCandidateEditor(outer.handle, false); }
    catch (_) {
      await nativeHost.imeCandidateDestroy(outer.handle).catch((): string => '');
      return '';
    }
    this.candidateHandle = outer.handle;
    return outer.handle;
  }

  private async ensureCandidateActor(): Promise<string> {
    if (this.closed) return '';
    if (this.candidateHandle) return this.candidateHandle;
    if (!this.candidateCreate) {
      this.candidateCreate = this.createCandidateActor().finally((): void => { this.candidateCreate = undefined; });
    }
    return this.candidateCreate;
  }

  // Validated native text candidates for one spelling, in display order.
  // Full-consumption rows feed publish_pro strings; partial rows are exposed
  // only through decodeSegmentRows below and never masquerade as whole rows.
  private async decodeNativeRows(raw: string): Promise<SelectionRow[]> {
    try {
      const handle = await this.ensureCandidateActor();
      if (!handle || this.closed || this.candidateRequest >= Number.MAX_SAFE_INTEGER) return [];
      const query: QueryCommand = { command: 'text_candidates', request: { raw: raw, context: '', scheme: 'full' } };
      const frame = JSON.stringify({
        version: 1,
        request: String(++this.candidateRequest),
        command: query
      });
      const outer: CandidateOuter = JSON.parse(await nativeHost.imeCandidateDispatchJson(handle, frame)) as CandidateOuter;
      if (!outer.ok || !outer.response || this.closed) return [];
      const response: NativeCandidateResponse = JSON.parse(outer.response) as NativeCandidateResponse;
      const event = (response.events || []).find((row: NativeCandidateEvent): boolean => row.event === 'text_candidates');
      const reply = event?.reply;
      if (!reply || reply.status !== null || !decimalId(reply.generation) || !decimalId(reply.revision) ||
        !Array.isArray(reply.candidates)) return [];
      const valid: NativeTextCandidate[] = [];
      const seen = new Set<string>();
      for (const row of reply.candidates) {
        if (!row || !decimalId(row.id) || seen.has(row.id) || typeof row.text !== 'string' || !row.text ||
          !Number.isInteger(row.consume_end) || row.consume_end <= 0 || row.consume_end > raw.length) return [];
        seen.add(row.id);
        valid.push(row);
      }
      return selectionRows(raw, valid, pinyinComplete);
    } catch (_) {
      // A native error is terminal for this query. There is no Rime fallback.
      return [];
    }
  }

  // Segment rows include full-consumption suffix choices. After a Han prefix
  // is adopted, one of these rows may be the only way to finish the draft.
  async decodeSegmentRows(raw: string): Promise<Map<string, string>> {
    const choices: Map<string, string> = new Map<string, string>();
    if (!this.pinyin || this.closed || this.isWubi || !/^[a-z'][a-z']{0,127}$/.test(raw)) return choices;
    this.collectSegments(raw, await this.decodeNativeRows(raw), choices);
    return choices;
  }

  private collectSegments(raw: string, rows: SelectionRow[], choices: Map<string, string>): void {
    for (const row of rows) {
      if (!hanCount(row.text) || choices.has(row.text)) continue;
      choices.set(row.text, raw.slice(row.consume_end));
    }
  }

  private async decodeNative(raw: string, segments?: Map<string, string>): Promise<string[]> {
    try {
      const rows = await this.decodeNativeRows(raw);
      if (segments) this.collectSegments(raw, rows, segments);
      const ordered = rows.filter((row: SelectionRow): boolean =>
        row.consume_end === raw.length);
      const candidates: string[] = [];
      // publish_pro accepts only full-draft strings, not partial-consumption handles.
      for (const candidate of ordered.slice(0, 16)) {
        if (candidate && typeof candidate.text === 'string' && candidate.text.length > 0 && !candidates.includes(candidate.text)) {
          candidates.push(candidate.text);
        }
      }
      if (raw.length === 1) return candidates.length ? candidates : initialWords(raw);
      return contactCompletions(raw, candidates, HarmonyContactNames.names(this.context));
    } catch (_) {
      // A native error is terminal for this query. There is no Rime fallback.
      return [];
    }
  }

  private async decodeWubi(raw: string): Promise<string[]> {
    try {
      await initializeRime(this.context.filesDir, this.context.resourceManager, 'rime-user', this.context.cacheDir);
      const generation = rimeSessionGeneration();
      if (this.rimeSession && this.rimeGeneration !== generation) {
        const stale = this.rimeSession;
        this.rimeSession = '';
        this.rimeGeneration = -1;
        await rimeRequest('destroy', stale).catch((): undefined => undefined);
      }
      if (!this.rimeSession) {
        this.rimeSession = (await rimeRequest('create_wubi', '', this.scheme)).session;
        this.rimeGeneration = rimeSessionGeneration();
      }
      const initial = await this.replay(raw);
      const valid: string[] = [];
      const codes: Map<string, string> = new Map<string, string>();
      if (initial) for (let i = 0; i < Math.min(initial.candidates.length, 16); i++) {
        const fresh = await this.replay(raw);
        if (!fresh) break;
        const label = initial.candidates[i];
        if (fresh.candidates[i] !== label) continue;
        let chosen = await rimeRequest('select_absolute', this.rimeSession, String(i) + '@' + String(fresh.revision));
        const segmented = chosen.commit.length === 0 && chosen.input.length > 0;
        if (segmented) chosen = await rimeRequest('confirm', this.rimeSession, '');
        const committed = chosen.commit;
        if (committed.length > 0 && chosen.input.length === 0 && (!segmented || /^[\u3400-\u9fff]+$/.test(committed))) {
          if (!valid.includes(committed)) valid.push(committed);
          codes.set(raw + '|' + committed, initial.comments?.[i] || '〔' + raw + '〕');
        }
      }
      this.hints = codes;
      return contactCompletions(raw, valid, HarmonyContactNames.names(this.context));
    } catch (_) {
      const session = this.rimeSession;
      this.rimeSession = '';
      this.rimeGeneration = -1;
      if (session) await rimeRequest('destroy', session).catch((): undefined => undefined);
      return [];
    }
  }

  private async run(): Promise<void> {
    if (this.running) return;
    this.running = true;
    try {
      while (this.pending && !this.closed) {
        const job = this.pending;
        this.pending = undefined;
        const rows = this.isWubi ? await this.decodeWubi(job.raw) : await this.decodeNative(job.raw, job.segments);
        job.resolve(this.closed ? [] : rows);
      }
    } finally {
      this.running = false;
      if (this.closed) await this.closeNativeResources();
      if (this.pending && !this.closed) this.run();
    }
  }

  private async replay(raw: string): Promise<RimeState | undefined> {
    await rimeRequest('clear', this.rimeSession);
    for (let i = 0; i < raw.length; i++) {
      if (this.closed || this.pending) return undefined;
      if ((await rimeRequest('key', this.rimeSession, String(raw.charCodeAt(i)))).commit) return undefined;
    }
    return rimeRequest('candidates', this.rimeSession);
  }

  private async closeNativeResources(): Promise<void> {
    const handle = this.candidateHandle;
    this.candidateHandle = '';
    if (handle) await nativeHost.imeCandidateDestroy(handle).catch((): string => '');
    if (this.rimeSession) {
      const session = this.rimeSession;
      this.rimeSession = '';
      this.rimeGeneration = -1;
      await rimeRequest('destroy', session).catch((): undefined => undefined);
    }
  }

  close(): void {
    this.closed = true;
    this.pending?.resolve([]);
    this.pending = undefined;
    if (!this.running) this.closeNativeResources().catch((): void => {});
  }
}

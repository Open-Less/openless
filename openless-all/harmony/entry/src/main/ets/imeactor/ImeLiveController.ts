// Platform-independent live integration coordinator. Native grants stay between this model and
// editor port, never in candidate UI events. All calls/decoder work are async, finite FIFO.
import { draftBoundary, draftStep } from '../inputmethod/FrontendPolicy';
import { hanCount, sentenceGroups, sentencePage, spellingRows, sentencePrefixes, SelectionRow } from '../inputmethod/NativePinyin';

function draftHanPrefix(raw: string): string {
  return raw.match(/^[\u3400-\u9fff\u{20000}-\u{2fa1f}\u{30000}-\u{323af}]+/u)?.[0] || '';
}
export interface LiveScope { session: string; generation: string; revision: string; }
export interface LiveToken { session: string; transaction: string; attempt: string; }
export interface LiveSpan { start: number; end: number; }
export interface LiveState { editor: string; document_revision: string; selection: LiveSpan; field: string; verified: boolean; composing_region: boolean; document: string; }
export interface LiveSnapshot { state: LiveState; before: string; after: string; }
export interface LiveGrant { token: LiveToken; scope: LiveScope; kind: string; expected: LiveState; replace: LiveSpan; text: string; consume_end: number; expected_inserted?: string; selection_after?: LiveSpan; }
export interface LiveReceipt { outcome: string; snapshot?: LiveSnapshot; replaced: string; }
export interface LiveSnippet { trigger: string; template: string; category?: string; pinned?: boolean; }
export interface LiveProConfig { ai_panel?:boolean; clipboard_auto?:boolean; translation?:boolean; translation_cloud?:boolean; handwriting?:boolean; t9?:boolean; traditional?:boolean; clipboard?:boolean; scheme?: string; fuzzy?: number; penalty?: number; emoji?: boolean; templates?: boolean; snippet_prefix?: boolean; snippets?: LiveSnippet[]; }
export interface LiveHistory { text:string; age_ms:number; pinned:boolean; }
export interface LiveStudio { aiSource?:string; aiPreview?:string; aiStatus?:string; aiSelection?:boolean; aiBusy?:boolean; raw:string; source:string; target:string; preview:string; status:string; ink:LivePoint[][]; }
interface TranslationReply { ok:boolean; text?:string; value?:string; }
export interface LiveRow {
  id: string; text: string; revision: string;
  // UI identity is not commit authority; actor id/revision still authorize.
  source?: string; contentKey?: string; presentationId?: string;
  consumeStart?: number; consumeEnd?: number;
}
export interface LivePort {
  capture(): Promise<LiveSnapshot | undefined>;
  execute(grant: LiveGrant, claim: (snapshot: LiveSnapshot) => Promise<boolean>): Promise<LiveReceipt>;
  backspace(): Promise<void>;
}
interface Candidate { id: string; text: string; consume_end?: number; }
interface RenderSnapshot { revision: string; raw: Candidate; candidates: Candidate[]; preferred: string; }
interface WireEvent { source?:string; selection?:boolean; event: string; ok?:boolean; scope?: LiveScope; phase?: string; snapshot?: RenderSnapshot;
  delay_ms?:number; symbols?:string[]; syllables?:string[]; rows?:LiveClip[]; queries?: string[]; preferred?: string; pages?: number; offer?: string; suggestions?: SuggestionLabel[]; ticket?: string; ranked?: Candidate[]; candidates?: Candidate[]; result?: GlideResult; }
interface SuggestionLabel { label: string; }
interface GlideResult { candidates: GlideWord[]; }
interface GlideWord { word: string; }
interface LiveClip { id:number; text:string; pinned:boolean; }
interface WireResponse { events: WireEvent[]; }
interface Outer { ok: boolean; error?: string; handle?: string; response?: string; write?: LiveGrant; }
export interface LivePoint { x: number; y: number; }
export class ImeLiveController {
  pinyinComplete: (part: string) => boolean = () => false;
  private externalPackTerm: (raw: string) => string = () => '';
  setExternalPackTerm(resolve: (raw: string) => string): void { this.externalPackTerm = resolve; }
  private packSelections: Map<string, { raw: string; text: string; revision: string }> = new Map<string, { raw: string; text: string; revision: string }>();
  // Optional partial-consumption source (label -> unconsumed tail). Wired by
  // InputSession to the live decoder; absent in other constructions, where
  // no segment rows are ever offered.
  segmentDecoder?: (raw: string) => Promise<Map<string, string>>;
  // Local segment choices are edits, not host-write grants. Each row is bound
  // to its exact source spelling and revision so a stale tap cannot adopt a
  // different tail; adoption below never calls port.execute directly.
  private segments: Map<LiveRow, { source: string; tail: string }> = new Map<LiveRow, { source: string; tail: string }>();
  private segmentSource: string = '';
  private segmentRevision: string = '';
  private railSequence: number = -1;
  filterSpelling(source: string, path: string | null, remainder: (raw: string, prefix: string) => string | null): boolean {
    if (this.closed || this.blocked || !this.fullSpelling() || !this.segmentDecoder || !source || source !== this.raw) return false;
    if (path === null && this.railSequence !== this.sequence) return false;
    const tail = path === null ? '' : remainder(source, path);
    if (tail === null) return false;
    const sequence = ++this.sequence;
    this.railSequence = path === null ? -1 : sequence;
    const decode = this.segmentDecoder;
    this.enqueue(async () => {
      if (sequence !== this.sequence || source !== this.raw || this.closed || this.blocked) return;
      this.retireSegments();
      this.rows = [];
      this.render(source, [], '');
      if (path === null) { await this.query(sequence, false); return; }
      const revision = this.revision;
      const parts = path.split("'");
      const count = parts.length;
      // Decode independently of the whole-draft menu. Only complete matches
      // for the selected path may replace it, never a guessed partial label.
      decode(path).then(async (choices: Map<string, string>) => {
        if (this.closed || this.blocked || sequence !== this.sequence || source !== this.raw || revision !== this.revision) return;
        let fallback = count > 1;
        for (const [text, rest] of choices) {
          if (!rest && hanCount(text) === count) { fallback = false; break; }
        }
        // After choosing one character the rail resets. Keep the remaining
        // explicit boundaries in the local spelling, not in the host editor.
        const selected = fallback ? await decode(parts[0]) : choices;
        const pending = fallback ? parts.slice(1).join("'") + (tail ? "'" + tail : '') : tail;
        this.enqueue(async () => {
          if (this.closed || this.blocked || sequence !== this.sequence || source !== this.raw || revision !== this.revision) return;
          const rows: LiveRow[] = [];
          for (const [text, rest] of selected) {
            if (rest || hanCount(text) !== (fallback ? 1 : count)) continue;
            if (fallback && pending.length > 128) continue;
            const kind = fallback ? 'first' : 'full';
            const row: LiveRow = { id: `segment:rail:${kind}:${sequence}:${rows.length}`, text, revision };
            this.segments.set(row, { source, tail: pending });
            rows.push(row);
          }
          this.segmentSource = source;
          this.segmentRevision = revision;
          this.rows = rows;
          this.render(source, rows, rows.length ? '分音节候选' : '暂无匹配，请调整音节');
        });
      }).catch(() => {});
    });
    return true;
  }
  private retirePackSelections(): void { this.packSelections = new Map<string, { raw: string; text: string; revision: string }>(); }
  private retireSegments(): void { this.segments = new Map<LiveRow, { source: string; tail: string }>(); this.segmentSource = ''; this.segmentRevision = ''; this.retirePackSelections(); }
  private spellingSnapshot?: RenderSnapshot;
  private fullSpelling(): boolean {
    return !this.english && !this.literalDraft && !this.proConfig.t9 && (this.proConfig.scheme || 'full') === 'full';
  }
  // The actor merges expanded queries and reranks them. Page the same ordered
  // snapshot for touch and space; never renumber candidates after sorting.
  private snapshotPage(s: RenderSnapshot, page: number, continuous: boolean = false): LiveRow[] {
    const batch = continuous ? s.candidates : s.candidates.slice(page * 6, page * 6 + 6);
    const rows: LiveRow[] = batch
      .map(c => ({ id: c.id, text: c.text, revision: s.revision }));
    if (!s.raw.text && !rows.length) return [];
    const original: LiveRow = { id: '0', text: s.raw.text, revision: s.revision };
    if (s.preferred === '0') rows.unshift(original); else rows.push(original);
    return continuous ? rows : this.pageRows(rows, page, Math.ceil(s.candidates.length / 6));
  }
  private tail: Promise<void> = Promise.resolve();
  private pending: number = 0;
  private releasePrediction?: () => void;
  private closed: boolean = false;
  private handle: string = '';
  private sequence: number = 0;
  private focus: number = 0;
  draftCursor: number = -1;
  doubleSpaceEnabled: boolean = false;
  autoSpaceLetters: boolean = false;
  autoSpaceDigits: boolean = false;
  configureUx(doubleSpace:boolean,letters:boolean,digits:boolean):void {
    this.doubleSpaceEnabled=doubleSpace;this.autoSpaceLetters=letters;this.autoSpaceDigits=digits;
    this.enqueue(async()=>{await this.command({command:'configure_ux',auto_space_letters:letters,auto_space_digits:digits},false,false);});
  }
  localCardSource(done:(text:string)=>void):void {
    if(this.blocked)return;const focused=this.focus;
    this.enqueue(async()=>{const snapshot=await this.capture();if(focused!==this.focus)return;
      if(snapshot.state.field!=='normal'||!snapshot.state.verified||(this.raw&&this.knownDocumentRevision!==snapshot.state.document_revision))return;
      const selected=Array.from(snapshot.state.document).slice(snapshot.state.selection.start,snapshot.state.selection.end).join('');
      if(this.raw&&selected)return;const text=selected||this.raw;
      if(text.trim()&&Array.from(text).length<=1024)done(text);
    });
  }
  private lastSpaceAt: number = 0;
  // Shared cluster stepping runs inside the serial queue, never on a stale UI cursor.
  setDraftCursor(position:number):void {
    if(this.blocked)return;this.lastSpaceAt=0;const sequence=++this.sequence;
    this.enqueue(async()=>{this.lastSpaceAt=0;const snapshot=await this.capture();if(this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];this.draftCursor=-1;await this.refresh(snapshot);}else this.draftCursor=draftBoundary(this.raw,position);this.render(this.raw,this.rows,'草稿光标已移动');await this.query(sequence,false);});
  }
  private async editDraft(snapshot:LiveSnapshot,text:string,remove:boolean=false):Promise<void>{
    const count=Array.from(this.raw).length;const pos=draftBoundary(this.raw,this.draftCursor);const deleted=remove&&pos>0?pos-draftStep(this.raw,pos,-1):0;
    this.retireSegments();
    await this.refresh(snapshot);this.draftCursor=pos===count?-1:pos-deleted+Array.from(text).length;
    await this.command({command:'edit_composition',position:pos,delete_before:deleted,text});
  }
  private formulaDraft(value:string):boolean{return /[0-9]/.test(value)&&/^[0-9.+*/()=\-]+$/.test(value);}
  // Pure-digit drafts that exactly match a configured snippet trigger must
  // reach the normal pro query/publish path (the actor resolves snippets
  // there); the formula early-return in query() would otherwise swallow
  // them. Unconfigured digits and non-digit formulas keep the formula
  // path, and T9 pure digits already skip that return.
  private configuredDigitSnippet(value:string):boolean{return /^[0-9]+$/.test(value)&&(this.proConfig.snippets||[]).some((s:LiveSnippet)=>s.trigger===value);}
  insertLiteral(text:string):void{if(this.blocked||!text||Array.from(text).length>4096)return;const focused=this.focus;this.sequence++;this.enqueue(async()=>{this.lastSpaceAt=0;if(focused!==this.focus)return;if(this.raw){this.render(this.raw,this.rows,'请先确认草稿');return;}this.literalDraft=true;this.raw=text;this.draftCursor=-1;await this.refresh(await this.capture());await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null},true);await this.drain(focused);});}
  private request: number = 0;
  private raw: string = '';
  private revision: string = '0';
  private prefixLeaders = new Map<string, string>();
  private prefixSource: string = '';
  private prefixSequence: number = -1;
  private resetPrefixes(): void {
    this.prefixLeaders.clear(); this.prefixSource = ''; this.prefixSequence = -1;
  }
  private scope: LiveScope = {session:'0',generation:'0',revision:'0'};
  private literalDraft: boolean = false;
  private committedLiteral: boolean = false;
  private undoArmed: boolean = false;
  private clearFieldWriting:boolean=false;
  private clearFieldRestoring:boolean=false;
  private clearDraftCursor:number=-1;
  private clearDraftLiteral:boolean=false;
  clearField(restore:boolean=false, expectedDraft?:string, keepUndo:boolean=true):void {
    if(this.blocked)return;const sequence=++this.sequence;this.enqueue(async()=>{
      this.lastSpaceAt=0;
      if(!restore)await this.refresh(await this.capture());
      else await this.call('state',JSON.stringify((await this.capture()).state));
      if (expectedDraft !== undefined && (!this.raw || this.raw !== expectedDraft)) return;
      const hadDraft=this.raw.length>0;
      if(hadDraft&&!restore){this.clearDraftCursor=this.draftCursor;this.clearDraftLiteral=this.literalDraft;}
      const result=await this.command({command:restore?'restore_clear_field':'clear_field'},true,false);
      if(result.events.some(e=>e.event==='rejected')){this.render(this.raw,[],'清空/恢复凭据不可用');return;}
      if(restore&&this.raw){this.draftCursor=this.clearDraftCursor;this.literalDraft=this.clearDraftLiteral;await this.query(sequence,false);this.paintStudio();return;}
      if(hadDraft&&!restore){this.raw='';this.ink=[];this.samples=[];this.literalDraft=false;this.draftCursor=-1;this.rows=keepUndo?[{id:'clear_recall',text:'撤销清空草稿（15秒）',revision:this.revision}]:[];this.render(this.raw,this.rows,keepUndo?'已清除拼音草稿，未修改宿主':'已清除拼音与候选');this.paintStudio();return;}
      this.clearFieldWriting=true;this.clearFieldRestoring=restore;
      try{await this.drain(this.focus);}finally{this.clearFieldWriting=false;this.clearFieldRestoring=false;}
    });
  }
  private deleteGestureActive: boolean = false;
  private deleteGestureWriting: boolean = false;
  private deleteGestureEnded: boolean = false;
  deleteGesture(steps:number,finished:boolean=false,recall:boolean=false):void {
    if(this.blocked)return;this.sequence++;
    this.enqueue(async()=>{
      if(this.raw){this.render(this.raw,this.rows,'请先确认草稿再选删');return;}
      if(recall&&!this.deleteGestureActive){this.render(this.raw,[],'恢复凭据已失效');return;}
      if(!this.deleteGestureActive||(this.deleteGestureEnded&&!recall)){await this.refresh(await this.capture());this.deleteGestureActive=true;this.deleteGestureEnded=false;}
      else await this.call('state',JSON.stringify((await this.capture()).state));
      const result=await this.command({command:'delete_gesture',steps:recall?0:Math.max(0,Math.min(128,Math.trunc(steps))),words:true},true,false);
      if(result.events.some(e=>e.event==='rejected')){this.deleteGestureActive=false;this.render(this.raw,[],'选删锚点已失效');return;}
      this.deleteGestureWriting=true;try{await this.drain(this.focus);}finally{this.deleteGestureWriting=false;}
      this.deleteGestureEnded=finished;
      if(!this.blocked&&this.deleteGestureActive){this.rows=[{id:'delete_recall',text:'恢复选删',revision:this.revision}];this.render(this.raw,this.rows,finished?'选删已完成；新输入后恢复失效':'左滑扩大 · 右拉恢复 · 下滑全恢复');}
    });
  }
  private knownDocumentRevision: string = '';
  private rows: LiveRow[] = [];
  private samples: LiveSample[] = [];
  private isolated: boolean = false;
  get blocked(): boolean { return this.isolated; }
  set blocked(value: boolean) { this.isolated=value;if(value)this.isolateOwner(); }
  constructor(private native: (operation: string, handle: string, payload: string) => Promise<string>,
    private port: LivePort, private decoder: (raw: string, segments?: Map<string, string>) => Promise<string[]>,
    private render: (raw: string, rows: LiveRow[], hint: string) => void,
    private exited: () => void, private learning: boolean = false, private calibration: boolean = false, private english: boolean = false, private proConfig:LiveProConfig = {}, private studio:(state:LiveStudio)=>void = ()=>{}, private cloudTranslate?: (handle:string,frame:string)=>Promise<string>, private predictor: (before:string)=>Promise<string[]> = async()=>[], private cloudAi?: (handle:string,frame:string)=>Promise<string>, private clipboardHistory:()=>LiveHistory[]=()=>[], private isolateOwner:()=>void=()=>{}, private inkReader:(strokes:LivePoint[][])=>Promise<string[]>=async()=>[]) {}
  start(config: string): void { this.enqueue(async () => {
    const created=await this.call('create',config); this.handle=created.handle || '';
    const snapshot=await this.capture(); await this.call('state',JSON.stringify(snapshot.state));
    await this.command({command:'enter_editor',editor:snapshot.state.editor,field:'normal',allow_learning:this.learning,target:'verified'});
    await this.refresh(snapshot);await this.command({command:'configure_pro',config:this.proConfig});await this.command({command:'configure_ux',auto_space_letters:this.autoSpaceLetters,auto_space_digits:this.autoSpaceDigits});await this.predict();
  }); }
  input(value: string, decimal: boolean = false): void { if(this.blocked||!value)return;
    const sequence=++this.sequence;
    this.enqueue(async()=>{const snapshot=await this.capture();if(this.knownDocumentRevision&&this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];this.retireSegments();}
      const dual=!this.english&&!this.literalDraft&&/^[a-z;]+$/.test(this.raw)&&(this.proConfig.scheme==='microsoft'||this.proConfig.scheme==='sogou'||this.proConfig.scheme==='ziguang')&&this.raw.length%2===1&&(value===';'||value==='；');const text=dual?';':this.formulaDraft(this.raw)?value.replace(/。/g,'.').replace(/（/g,'(').replace(/）/g,')').replace(/×/g,'*').replace(/÷/g,'/').replace(/—/g,'-'):value;
      if (decimal && text === '.') {
        // Commit pending digits and the separator in one actor transaction.
        if (this.raw && !/^[0-9]+$/.test(this.raw)) { this.render(this.raw,this.rows,'请先确认草稿'); return; }
        this.lastSpaceAt = 0;
        this.literalDraft = true;
        this.raw += '.';
        this.draftCursor = -1;
        await this.refresh(snapshot);
        await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null},true);
        await this.drain(this.focus);
        return;
      }
      if(!this.proConfig.translation&&!dual&&!this.formulaDraft(this.raw+text)&&Array.from(text).length===1&&',.。，:;?!？！：；()[]{}（）【】\"\''.includes(text)){await this.punctuationNow(text);return;}
      if(!this.raw)this.literalDraft=false;const last=this.raw||snapshot.before;const literal=!this.english&&text==='。'&&/[0-9]$/.test(last)?'.':text;this.ink=[];this.lastSpaceAt=0;await this.editDraft(snapshot,literal);await this.query(sequence);});
  }
  private repeatDeletePending: boolean = false;
  backspace(valid?: () => boolean, allowUndo: boolean = true): void {
    if(this.blocked || (valid && this.repeatDeletePending))return;
    if (valid) this.repeatDeletePending = true;
    if (this.closed || this.pending >= 32) {
      if (!this.closed) this.render(this.raw,this.rows,'输入队列繁忙，本次事件未接收，请稍后重试');
      this.repeatDeletePending = false; return;
    }
    // Repeats can expire during capture. Keep the current candidates valid until then.
    this.lastSpaceAt = 0;
    let sequence = valid ? this.sequence : ++this.sequence;
    this.enqueue(async()=>{ try {
      if (valid && !valid()) return;
      this.lastSpaceAt=0;
      if (this.raw) {
        const snapshot = await this.capture();
        if (valid && !valid()) return;
        if (valid && sequence === this.sequence) sequence = ++this.sequence;
        this.ink = []; this.samples = []; this.retireSegments();
        if (this.knownDocumentRevision !== snapshot.state.document_revision) {
          this.raw = ''; this.draftCursor = -1; await this.refresh(snapshot);
        } else await this.editDraft(snapshot, '', true);
        await this.query(sequence);
      }
      else if(allowUndo && this.undoArmed){const snapshot=await this.capture();if(valid&&!valid())return;await this.call('state',JSON.stringify(snapshot.state));const response=await this.command({command:'smart_backspace'},true);if(response.events.some(e=>e.event==='rejected')){this.undoArmed=false;await this.deleteNow(snapshot);return;}await this.drain(this.focus);this.undoArmed=false;if(!this.blocked)await this.query(sequence);}
      else{const snapshot=await this.capture();if(valid&&!valid())return;await this.deleteNow(snapshot);}
    } finally { if (valid) this.repeatDeletePending = false; } });
  }
  // Mirror of Android ImeLiveSession.adoptSegment: a segment row only edits
  // the local draft (converted prefix kept, tail preserved), then either
  // re-queries the remaining spelling or commits the converted draft through
  // the actor's full lock_and_commit -> claim -> execute -> ack grant path.
  // A partial row is never submitted as a whole candidate and never writes
  // the host editor with a non-empty tail. Stale source/revision/owner/focus
  // fails closed with no external write.
  private async adoptSegment(row: LiveRow, current: LiveSnapshot, focus: number, queuedSequence: number): Promise<boolean> {
    if (!row.id.startsWith('segment:')) return false;
    const segment = this.segments.get(row);
    if (!segment) return true;
    if (segment.source !== this.raw || this.segmentSource !== this.raw || row.revision !== this.revision ||
      row.revision !== this.segmentRevision || !this.rows.includes(row) || this.closed || focus !== this.focus ||
      this.knownDocumentRevision !== current.state.document_revision) return true;
    const leader = this.rows[0].id === '0' && draftHanPrefix(this.raw) ? this.rows[1] : this.rows[0];
    const preferredTail = leader && leader.id !== '0' && leader.text.startsWith(row.text) && !this.segments.get(leader)?.tail ?
      leader.text.slice(row.text.length) : '';
    this.railSequence = -1;
    this.resetPrefixes();
    this.retireSegments();
    this.samples = []; this.draftCursor = -1;
    const hanPrefix = draftHanPrefix(this.raw);
    this.raw = hanPrefix + row.text + segment.tail;
    this.rows = [];
    await this.refresh(current);
    if (segment.tail) {
      this.render(this.raw, [], '');
      // Consecutive selections share one edit sequence. Only a later edit supersedes the tail.
      if (queuedSequence === this.sequence) await this.query(queuedSequence, true, preferredTail);
    } else {
      const result = await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null},true);
      if (result.events.some(e => e.event === 'rejected')) { await this.refresh(current); return true; }
      await this.drain(focus);
    }
    return true;
  }
  private withdrawnPack(row: LiveRow): boolean {
    const packSelection = this.packSelections.get(row.revision + '|' + row.id + '|' + row.text);
    if (packSelection && (packSelection.raw !== this.raw || packSelection.revision !== this.revision ||
      packSelection.text !== this.externalPackTerm(packSelection.raw))) {
      // Keep the guard until the next publication: queued taps may still reference this row.
      const remaining = this.rows.filter((candidate: LiveRow) => candidate !== row && candidate.text !== row.text);
      this.rows = remaining;
      this.render(this.raw, remaining, '词包候选已停用或过期，请重新输入');
      return true;
    }
    return false;
  }
  choose(row: LiveRow): void {if(this.blocked)return;this.lastSpaceAt=0;const focus=this.focus;const queuedSequence=this.sequence;this.enqueue(async()=>{
    this.lastSpaceAt=0;
    if(row.revision!==this.revision){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}
    const snapshot = await this.capture();
    if (this.withdrawnPack(row)) return;
    if (await this.adoptSegment(row, snapshot, focus, queuedSequence)) return;
    await this.call('state',JSON.stringify(snapshot.state));
    if(row.id==='0'&&this.learning&&this.calibration&&!this.ink.length){for(const s of this.samples){await this.command({command:'calibrate_touch',scope:this.scope,intended_key:s.key,point:s.point},true);}this.samples=[];}
    if(this.closed||focus!==this.focus)return;
    if(row.id==='0'&&this.learning&&!this.ink.length)await this.command({command:'capture_rejection',revision:row.revision,chosen:'0'},true);
    const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:this.learning?{kind:'frequent_word'}:null},true);if(result.events.some(e=>e.event==='rejected')){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}await this.drain(focus);
  });}
  space(): void {if(this.proConfig.translation){this.input(' ');return;}if(this.blocked)return;const now=Date.now();const queuedSequence=this.sequence;this.enqueue(async()=>{const before=await this.capture();if(this.doubleSpaceEnabled&&!this.raw&&this.lastSpaceAt>0&&now-this.lastSpaceAt>=0&&now-this.lastSpaceAt<=400&&this.knownDocumentRevision===before.state.document_revision){this.lastSpaceAt=0;await this.refresh(before);const result=await this.command({command:'double_space',language:this.english?'english':'chinese'},true);if(!result.events.some(e=>e.event==='rejected')){await this.drain(this.focus);return;}}
    if (this.railSequence === this.sequence) {
      const selected = this.rows[0];
      if (selected && selected.id.startsWith('segment:rail:')) await this.adoptSegment(selected, before, this.focus, queuedSequence);
      return;
    }
    // For a converted prefix the raw row is an escape hatch, not the space default.
    // Use the same checked local selection as a tap, never lock mixed text like 你hao.
    const prefix = draftHanPrefix(this.raw);
    if (!this.english && !this.literalDraft && prefix && /^[a-z']+$/.test(this.raw.slice(prefix.length)) && this.fullSpelling()) {
      const segment = this.rows.find((candidate: LiveRow): boolean => candidate.id.startsWith('segment:'));
      if (segment) await this.adoptSegment(segment, before, this.focus, queuedSequence);
      return;
    }
    let row=this.rows[0];if(row&&row.id.startsWith('segment:'))return;if(this.english){const snapshot=await this.capture();if(this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];}this.raw+=' ';await this.refresh(snapshot);row=this.rows.find(r=>r.id==='0')||this.rows[0];}else if(!this.raw){this.raw=' ';await this.refresh(await this.capture());row=this.rows[0];}if(!row)return;
    await this.call('state',JSON.stringify((await this.capture()).state));
    if (this.withdrawnPack(row)) return;
    const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:null},true);if(result.events.some(e=>e.event==='rejected')){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}await this.drain(this.focus);if(!this.blocked&&!this.raw)this.lastSpaceAt=now;
  });}
  adopt(row: LiveRow, prediction: boolean = false): void {if(this.blocked)return;const focus=this.focus;this.enqueue(async()=>{
    if(row.revision!==this.revision||(prediction&&this.raw))return;const snapshot=await this.capture();if(this.knownDocumentRevision&&this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];await this.refresh(snapshot);await this.predict();return;}this.samples=[];this.literalDraft=true;this.raw=row.text;await this.refresh(snapshot);await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null});await this.drain(focus);
  });}
  showPage(page:number):void{if(this.blocked)return;const revision=this.revision;this.enqueue(async()=>{
    if (revision !== this.revision || !Number.isInteger(page) || page < 0) return;
    const snapshot = this.spellingSnapshot;
    if (snapshot) {
      if (snapshot.revision !== revision || snapshot.raw.text !== this.raw || page * 6 >= snapshot.candidates.length) return;
      this.rows = this.snapshotPage(snapshot, page);
    } else {
      const response=await this.command({command:'candidate_page',revision:this.revision,page},false,false);
      const event=response.events.find(e=>e.event==='candidate_page');if(!event)return;
      this.retirePackSelections();
      const rows: LiveRow[] = (event.candidates || []).map(c => ({id:c.id,text:c.text,revision:this.revision}));
      const original:LiveRow={id:'0',text:this.raw,revision:this.revision};
      if(event.preferred==='0')rows.unshift(original);else rows.push(original);
      this.rows=this.pageRows(rows,page,event.pages||1);
    }
    this.render(this.raw,this.rows,`候选第 ${page+1} 页`);
  });}
  private pageRows(rows:LiveRow[],page:number,pages:number):LiveRow[]{if(page>0)rows.push({id:`page:${page-1}`,text:'‹ 上一页',revision:this.revision});if(page+1<pages)rows.push({id:`page:${page+1}`,text:'下一页 ›',revision:this.revision});return rows;}
  canActOnCandidate(row: LiveRow): boolean {
    // The view owns a presentation copy, not the controller's row object.
    return this.learning && !this.blocked && /^[1-9][0-9]*$/.test(row.id) && row.revision === this.revision &&
      this.rows.some((r: LiveRow) => r.id === row.id && r.text === row.text && r.revision === row.revision);
  }
  candidateAction(row: LiveRow, action: string): void {
    if (!['pin', 'unpin', 'lower', 'block'].includes(action) || !this.canActOnCandidate(row)) return;
    const sequence = ++this.sequence;
    this.enqueue(async () => {
      if (sequence !== this.sequence || !this.canActOnCandidate(row)) return;
      const snapshot = await this.capture();
      if (sequence !== this.sequence || !this.canActOnCandidate(row)) return;
      await this.call('state', JSON.stringify(snapshot.state));
      if (sequence !== this.sequence || !this.canActOnCandidate(row)) return;
      await this.command({command:'candidate_action',revision:row.revision,candidate:row.id,action},true);
    });
  }
  offerSuggestions(text:string):void{if(this.blocked||text.length>4096)return;this.enqueue(async()=>{
    if(this.raw)return;await this.refresh(await this.capture());const response=await this.command({command:'offer_suggestions',text});const event=response.events.find(e=>e.event==='suggestions');if(!event)return;
    this.rows=(event.suggestions||[]).map((s:SuggestionLabel,index:number)=>({id:`suggestion:${event.offer}:${index}`,text:s.label,revision:this.revision}));this.render(this.raw,this.rows,'一次性建议（仅本次输入）');
  });}
  chooseSuggestion(row:LiveRow):void{if(this.blocked)return;this.enqueue(async()=>{if(row.revision!==this.revision)return;const parts=row.id.split(':');if(parts.length!==3)return;this.rows=[];this.render(this.raw,[],'建议已消费');await this.call('state',JSON.stringify((await this.capture()).state));await this.command({command:'consume_suggestion',offer:parts[1],index:Number(parts[2])},true);await this.drain(this.focus);});}
  moveCursor(delta:number):void {
    if(this.blocked||!delta)return;this.lastSpaceAt=0;const sequence=++this.sequence;
    this.enqueue(async()=>{
      this.lastSpaceAt=0;const snapshot=await this.capture();
      if(this.raw){
        if(this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.draftCursor=-1;this.samples=[];await this.refresh(snapshot);}
        else{const steps=Math.max(-16,Math.min(16,Math.trunc(delta)));this.draftCursor=draftStep(this.raw,this.draftCursor,steps);}
        this.render(this.raw,this.rows,'草稿光标已移动');await this.query(sequence,false);return;
      }
      await this.refresh(snapshot);await this.command({command:'move_cursor',delta:Math.max(-16,Math.min(16,Math.trunc(delta)))});await this.drain(this.focus);
    });
  }
  symbolLayout(channel:string,done:(symbols:string[])=>void):void{this.enqueue(async()=>{await this.call('state',JSON.stringify((await this.capture()).state));const result=await this.command({command:'symbol_layout',channel},true,false);const layout=result.events.find(e=>e.event==='symbol_layout');if(layout?.symbols)done(layout.symbols);});}
  symbolInput(channel:string,symbol:string):void{if(this.blocked)return;this.sequence++;this.enqueue(async()=>{await this.punctuationNow(symbol,channel);});}
  private async punctuationNow(symbol:string,channel?:string):Promise<void>{
    this.lastSpaceAt=0;
    if(this.raw){const row=this.rows[0];if(!row)return;await this.call('state',JSON.stringify((await this.capture()).state));const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:null},true);if(result.events.some(e=>e.event==='rejected'))return;await this.drain(this.focus);if(this.blocked||this.raw)return;}
    await this.refresh(await this.capture());if(channel)await this.command({command:'symbol_input',channel,symbol,language:this.english?'english':'chinese'});else await this.command({command:'punctuation',symbol,language:this.english?'english':'chinese'});await this.drain(this.focus);
  }
  observe(): void {if(this.blocked)return;this.sequence++;this.focus++;this.resetPrefixes();
    if(this.handle)this.native('revoke',this.handle,'').catch(()=>{});
    this.enqueue(async()=>{this.raw='';this.draftCursor=-1;this.lastSpaceAt=0;this.ink=[];this.literalDraft=false;this.samples=[];this.retireSegments();await this.refresh(await this.capture());this.paintStudio();});
  }
  touch(key: string,point: LivePoint): void {if(this.blocked||!/^[a-z]$/.test(key))return;this.enqueue(async()=>{
    if(!this.raw)return;if(this.samples.length<256)this.samples.push({key,point});
    const priors: LivePrior[]=[];for(let i=0;i<26;i++)priors.push({key:String.fromCharCode(97+i),probability:1/26});
    await this.command({command:'spatial_decode',scope:this.scope,point,priors,limit:6},true);
  });}
  glide(points: LivePoint[]): void {if(this.blocked||points.length<2||points.length>256)return;this.enqueue(async()=>{
    const response=await this.command({command:'native_glide_decode',scope:this.scope,points,english:this.english,limit:6});
    const event=response.events.find(e=>e.event==='glide_decoded');
    const rows:LiveRow[]=[];
    for (const c of event?.result?.candidates || []) {
      const decoded = this.english ? [c.word] : await this.decoder(c.word);
      const visible = decoded.filter((text: string): boolean =>
        this.english || /[\u3400-\u9fff\u{20000}-\u{2fa1f}\u{30000}-\u{323af}]/u.test(text));
      for (const text of visible.slice(0, 3)) {
        if (!rows.some(r => r.text === text)) rows.push({id:'glide', text, revision:this.revision});
      }
    }
    this.rows=rows.slice(0,16);this.render(this.raw,this.rows,'滑行建议（选择上屏）');
  });}
  clearPersonal(): void {this.enqueue(async()=>{
    // Fail closed: a rejected command, a rank32 persistence failure, an
    // event reporting ok:false, or an outer ok:false (thrown by call())
    // must never be shown as a successful clear. The commands stay the
    // existing four, in the existing order; no flush/personal_dir call is
    // added (Harmony has no personal_dir and old hosts need not support
    // flush_personal). On failure keep the touch samples and prompt a
    // retry; the normal path below is unchanged.
    const clears: object[] = [{command:'clear_touch_calibration'},{command:'clear_rejections'},{command:'delete_all_learning'},{command:'reset_symbol_frequency'}];
    for (const body of clears) {
      let failed = false;
      try {
        const result = await this.command(body, true);
        failed = this.blocked || result.events.some(e => e.event === 'rejected' || e.event === 'rank32_persistence_failure' || e.ok === false);
      } catch (_) { failed = true; }
      if (failed) { this.render(this.raw, this.rows, '清除本地学习失败，请重试'); return; }
    }
    this.samples=[];this.render(this.raw,this.rows,'已清除本地实验会话学习与校准');
  });}
  confirm(): void {const row=this.rows[0];if(row)this.choose(row);}

  // Candidate 0 is the revision-bound raw draft, not the preferred conversion.
  async commitRawForLanguageSwitch(): Promise<boolean> {
    if (this.closed || this.blocked) return false;
    const focus = this.focus;
    this.enqueue(async () => {
      if (!this.raw || focus !== this.focus || this.blocked) return;
      const snapshot = await this.capture();
      if (this.knownDocumentRevision !== snapshot.state.document_revision) return;
      const result = await this.command({ command: 'lock_and_commit', revision: this.revision,
        candidate: '0', learning: null }, true);
      if (!result.events.some(event => event.event === 'rejected')) await this.drain(focus);
    });
    await this.tail;
    return focus === this.focus && this.canHandoff();
  }
  hasDraft(): boolean {return this.raw.length>0;}
  canHandoff(): boolean {return !this.closed&&!this.blocked&&!this.raw&&this.pending===0;}
  async handoff(): Promise<boolean> {if(!this.canHandoff())return false;this.closed=true;try{await this.destroyNative();return true;}catch(_){this.blocked=true;this.render(this.raw,[],'原生清理未确认，请重启输入法');return false;}}
  close(): void {if(this.closed)return;this.resetAi();this.closed=true;this.focus++;this.sequence++;this.raw='';this.ink=[];this.committedInk=[];this.translationPreview='';this.rows=[];this.samples=[];this.retireSegments();this.resetPrefixes();
    this.releasePrediction?.();
    if(this.handle)this.native('revoke',this.handle,'').catch(()=>{});
    this.tail=this.tail.then(()=>this.destroyNative()).then(()=>{this.raw='';this.rows=[];this.samples=[];},()=>{this.blocked=true;this.raw='';this.rows=[];this.samples=[];this.render('',[],'原生清理未确认，请重新启动输入法');});
  }
  closeAndWait(): Promise<void> { this.close(); return this.tail; }
  private async capture(): Promise<LiveSnapshot> {const snapshot=await this.port.capture();if(!snapshot)throw Error('editor_unverifiable');return snapshot;}
  private async refresh(snapshot:LiveSnapshot):Promise<void>{this.resetAi();this.translationGeneration++;clearTimeout(this.translationTimer);this.translationPreview='';this.translationTicket='';this.undoArmed=false;this.deleteGestureActive=false;this.knownDocumentRevision=snapshot.state.document_revision;await this.call('state',JSON.stringify(snapshot.state));await this.command({command:'refresh_context',document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,composition:this.raw,before:snapshot.before,after:snapshot.after});}
  toggleScript():void{if(this.blocked)return;const sequence=++this.sequence;this.enqueue(async()=>{await this.call('state',JSON.stringify((await this.capture()).state));this.proConfig.traditional=!this.proConfig.traditional;await this.command({command:'set_script',traditional:this.proConfig.traditional},false,false);await this.refresh(await this.capture());await this.query(sequence);});}
  selectT9(row: LiveRow): void {
    if (this.blocked) return;
    const sequence = ++this.sequence;
    const focus = this.focus;
    const source = this.raw;
    const active = (): boolean => !this.closed && !this.blocked && sequence === this.sequence &&
      focus === this.focus && row.revision === this.revision && source === this.raw && source === this.t9Source;
    this.enqueue(async () => {
      if (!active()) return;
      const snapshot = await this.capture();
      if (!active()) return;
      await this.call('state', JSON.stringify(snapshot.state));
      if (!active()) return;
      await this.command({command:'select_t9',scope:this.scope,input:source,prefix:row.id.slice(3)},false,false,false,active);
      if (sequence === this.sequence && focus === this.focus && !this.closed && !this.blocked) await this.query(sequence);
    });
  }
  showClipboard(text?:string,sensitive:boolean=true):void{if(this.blocked||!this.proConfig.clipboard)return;this.enqueue(async()=>{if(this.raw)return;await this.refresh(await this.capture());const response=await this.command(text===undefined?{command:'clipboard_list'}:{command:'clipboard_add',text,sensitive},false,false);this.paintClipboard(response);});}
  private paintClipboard(response:WireResponse):void{const values=response.events.find(e=>e.event==='clipboard_history')?.rows;if(!values)return;const rows:LiveRow[]=[];for(const c of values){rows.push({id:'clip:'+String(c.id),text:(c.pinned?'★ ':'')+c.text,revision:this.revision});rows.push({id:'clip_pin:'+String(c.id)+':'+String(!c.pinned),text:c.pinned?'取消置顶':'置顶',revision:this.revision});rows.push({id:'clip_delete:'+String(c.id),text:'删除',revision:this.revision});}rows.push({id:'clip_clear',text:'清空全部历史',revision:this.revision});this.rows=rows;this.render(this.raw,rows,'本会话剪贴板：20条，非置顶1小时过期');}
  clipboardAction(row:LiveRow):void{if(this.blocked)return;this.enqueue(async()=>{if(row.revision!==this.revision||this.raw)return;await this.call('state',JSON.stringify((await this.capture()).state));const parts=row.id.split(':');let response:WireResponse;
    if(parts[0]==='clip')response=await this.command({command:'clipboard_paste',id:parts[1]},true,false);
    else if(parts[0]==='clip_pin')response=await this.command({command:'clipboard_pin',id:parts[1],pinned:parts[2]==='true'},true,false);
    else if(parts[0]==='clip_delete')response=await this.command({command:'clipboard_delete',id:parts[1]},true,false);
    else response=await this.command({command:'clipboard_clear'},true,false);
    if(parts[0]==='clip')await this.drain(this.focus);else this.paintClipboard(response);
  });}
  private translationTimer:number=-1;
  private translationGeneration:number=0;
  private translating:boolean=false;
  private translationTicket:string='';
  private translationPreview:string='';
  private translationStatus:string='';
  private sourceLanguage:string='zh';private targetLanguage:string='en';
  private ink:LivePoint[][]=[];private committedInk:LivePoint[][]=[];
  private aiGeneration:number=0;
  private aiExpiry:number=-1;
  private aiTicket:string='';private aiSource:string='';private aiPreview:string='';private aiStatus:string='';private aiSelection:boolean=false;private aiBusy:boolean=false;
  private resetAi():void{clearTimeout(this.aiExpiry);this.aiExpiry=-1;this.aiGeneration++;this.aiTicket='';this.aiSource='';this.aiPreview='';this.aiStatus='';this.aiSelection=false;this.aiBusy=false;}
  private sendEpoch:number=0;
  private sendGuard():()=>boolean {
    const epoch=++this.sendEpoch, sequence=this.sequence, focus=this.focus;
    return ()=>!this.closed&&!this.blocked&&epoch===this.sendEpoch&&sequence===this.sequence&&focus===this.focus;
  }
  cancelAi():void{this.sendEpoch++;this.enqueue(async()=>{this.resetAi();await this.command({command:'cancel_ai'},false,false);this.paintStudio();});}
  generateAi(operation:string,send:boolean=false):void{if(this.blocked||this.aiBusy||!this.proConfig.ai_panel||!['ask','polish','expand','outline'].includes(operation))return;const active=send===true?this.sendGuard():undefined;this.enqueue(async()=>{
    if(this.aiBusy||(active&&!active()))return;await this.refresh(await this.capture());const generation=this.aiGeneration;const focus=this.focus;
    const planned=await this.command({command:'plan_ai',scope:this.scope,operation},true,false);const queued=planned.events.find(e=>e.event==='ai_queued');
    if(!queued?.ticket){this.aiStatus='请选择文字或先输入草稿（最多1024字）';this.paintStudio();return;}
    const ticket=queued.ticket;const expires=Date.now()+60000;this.aiExpiry=setTimeout(()=>{this.enqueue(async()=>{if(generation===this.aiGeneration){this.resetAi();this.aiStatus='预览已过期；原文保留';await this.command({command:'cancel_ai'},true,false);this.paintStudio();}});},60000);this.aiSource=queued.source||'';this.aiSelection=queued.selection===true;this.aiBusy=true;this.aiStatus=active?'生成后上屏':'生成中；不会自动写入';this.paintStudio();
    const frame=JSON.stringify({version:1,request:String(++this.request),command:{command:'claim_ai',ticket}});
    Promise.resolve().then(async()=>{if(!this.cloudAi)return '';const reply=JSON.parse(await this.cloudAi(this.handle,frame)) as TranslationReply;return reply.ok?reply.value||'':'';}).catch(()=> '').then((value:string)=>{this.enqueue(async()=>{
      if(generation!==this.aiGeneration||focus!==this.focus)return;this.aiBusy=false;await this.call('state',JSON.stringify((await this.capture()).state));
      const response=await this.command({command:'publish_ai',ticket,text:value||null},true,false);
      if(value&&response.events.some(e=>e.event==='ai_preview')){
        if(active){
          clearTimeout(this.aiExpiry);this.aiExpiry=-1;
          await this.writeAi(ticket,this.aiSelection,()=>active()&&generation===this.aiGeneration&&Date.now()<expires);return;
        }
        this.aiTicket=ticket;this.aiPreview=value;this.aiStatus='仅预览（含生成60秒有效）；插入保留选区原文，替换覆盖选区';}else{clearTimeout(this.aiExpiry);this.aiExpiry=-1;this.aiTicket='';this.aiPreview='';this.aiStatus='生成失败或已过期；原文保留';}this.paintStudio();
    });});
  });}
  applyAi(replace:boolean):void{if(this.blocked||!this.proConfig.ai_panel)return;this.enqueue(async()=>{
    if(!this.aiTicket||!this.aiPreview||(replace&&!this.aiSelection))return;const ticket=this.aiTicket;clearTimeout(this.aiExpiry);this.aiExpiry=-1;this.aiTicket='';this.aiPreview='';
    await this.writeAi(ticket,replace);
  });}
  private async writeAi(ticket:string,replace:boolean,active?:()=>boolean):Promise<void>{
    const focus=this.focus;
    await this.call('state',JSON.stringify((await this.capture()).state));
    if(active&&!active()){this.aiStatus='已取消或过期，未写入';this.paintStudio();return;}
    const response=await this.command({command:'apply_ai',ticket,action:replace?'replace':'insert'},true,false);this.aiStatus=response.events.some(e=>e.event==='rejected')?'结果已过期，未写入':'已请求一次事务写入';this.paintStudio();await this.drain(focus,undefined,active);
  }
  private async recommendClipboard():Promise<void>{
    if(this.blocked||this.raw)return;await this.call('state',JSON.stringify((await this.capture()).state));
    const response=await this.command({command:'recommend_clipboard',persistent:this.clipboardHistory()},true,false);const event=response.events.find(e=>e.event==='suggestions');if(!event?.offer)return;
    this.rows=(event.suggestions||[]).map((r:SuggestionLabel,index:number):LiveRow=>({id:'suggestion:'+event.offer+':'+index,text:r.label,revision:this.revision}));this.render(this.raw,this.rows,'本机历史建议（本会话不重复推荐同一内容）');
  }
  private paintStudio():void{this.studio({aiSource:this.aiSource,aiPreview:this.aiPreview,aiStatus:this.aiStatus,aiSelection:this.aiSelection,aiBusy:this.aiBusy,raw:this.raw,source:this.sourceLanguage,target:this.targetLanguage,preview:this.translationPreview,status:this.translationStatus,ink:this.ink});}
  cycleTranslationLanguage(source:boolean):void{if(this.blocked)return;this.sendEpoch++;this.enqueue(async()=>{const languages:string[]=['zh','en','ja','ko'];if(source)this.sourceLanguage=languages[(languages.indexOf(this.sourceLanguage)+1)%4];else this.targetLanguage=languages[(languages.indexOf(this.targetLanguage)+1)%4];await this.queueTranslation();});}
  adoptTranslationSource(send:boolean=false):void{if(this.blocked)return;const sequence=++this.sequence;const active=send===true?this.sendGuard():undefined;this.enqueue(async()=>{const row=this.rows.find(r=>!r.id.includes(':')&&r.id!=='prediction'&&r.id!=='glide');if((active&&!active())||!row||row.revision!==this.revision)return;this.raw=row.text;this.literalDraft=true;await this.refresh(await this.capture());await this.query(sequence,true,'',active);});}
  setTranslationLanguage(code:string):void {
    if(this.blocked||!['zh','en','ja','ko'].includes(code))return;
    this.sendEpoch++;
    this.enqueue(async()=>{
      this.targetLanguage=code;
      await this.queueTranslation();
    });
  }
  cancelTranslation():void{this.sendEpoch++;const hadWork=this.translating||this.translationTimer>=0||!!this.translationTicket||!!this.translationPreview||this.translationStatus==='等待翻译（350ms防抖）'||this.translationStatus==='翻译中';this.waitingTranslation=undefined;this.translationGeneration++;clearTimeout(this.translationTimer);this.translationTimer=-1;this.translationPreview='';this.translationTicket='';this.translationStatus=hadWork?'已取消，原文保留':'';this.paintStudio();this.enqueue(async()=>{await this.command({command:'cancel_translation'},false,false);});}
  commitTranslation():void{if(this.blocked)return;this.enqueue(async()=>{if(!this.translationPreview)return;await this.writeTranslation(this.translationTicket);});}
  private async writeTranslation(ticket:string,active?:()=>boolean):Promise<void>{
    const focus=this.focus;
    await this.call('state',JSON.stringify((await this.capture()).state));
    if(active&&!active())return;
    const result=await this.command({command:'commit_translation',ticket},true);if(!result.events.some(e=>e.event==='rejected'))await this.drain(focus,undefined,active);
  }
  private inkRevision = '';
  private inkChoices: string[] = [];

  /**
   * Local MindSpore Lite recogniser first, native geometry engine second. The core publishes
   * external candidates through a ticket (`recognize_handwriting external:true` ->
   * `publish_handwriting`), so both branches answer with the same `state` event and the commit
   * path below stays identical. With no local model the reader returns [] and this is exactly the
   * previous native call.
   */
  private async recognize(strokes:LivePoint[][], active:()=>boolean):Promise<WireResponse>{
    let local:string[]=[];
    try{local=await this.inkReader(strokes);}catch(_){local=[];}
    if(local.length&&active()){
      const planned=await this.command({command:'recognize_handwriting',scope:this.scope,ink:{strokes},external:true},true,false);
      const ticket=planned.events.find(e=>e.event==='handwriting_planned')?.ticket;
      if(ticket&&!planned.events.some(e=>e.event==='rejected')){
        const candidates=local.slice(0,8).map((text:string,index:number)=>({text:text,confidence:Math.max(0.05,1-index*0.1)}));
        const published=await this.command({command:'publish_handwriting',ticket:ticket,candidates:candidates},true,false);
        if(!published.events.some(e=>e.event==='rejected')&&published.events.some(e=>e.event==='state'&&e.snapshot))return published;
        // A stale ticket is terminal for the local attempt; drop the pending ink and use native.
        await this.command({command:'clear_handwriting'},true,false);
      }
    }
    return this.command({command:'recognize_handwriting',scope:this.scope,ink:{strokes},external:false},true,false);
  }

  commitInk(strokes:LivePoint[][], active:()=>boolean, show:(choices:string[])=>void):void {
    if(this.blocked || !this.proConfig.handwriting || !strokes.length) return;
    const focus = this.focus;
    this.sequence++;
    this.enqueue(async()=>{
      if(this.raw || !active() || focus!==this.focus) return;
      const snapshot = await this.capture();
      if(snapshot.state.selection.start!==snapshot.state.selection.end) return;
      await this.refresh(snapshot);
      if(!active()) return;
      const response = await this.recognize(strokes, active);
      const state = response.events.find(e=>e.event==='state' && e.snapshot)?.snapshot;
      if(!state || response.events.some(e=>e.event==='rejected')) return;
      // HM-Fix-1: never commit an empty/whitespace candidate. With no
      // recognisable Han candidate the native side publishes an empty
      // composition whose row 0 is the raw draft (' '), so committing it
      // writes a stray space — the reported "handwriting becomes a
      // space". Filter whitespace-only rows and bail (clearing the
      // pending ink) when nothing real remains.
      const choices = state.candidates.map(c=>c.text).filter((text:string)=>!!text&&text.trim().length>0);
      if(choices.length!==state.candidates.length){
        await this.command({command:'clear_handwriting'},true);
        return;
      }
      if(!choices.length || !active()) {
        await this.command({command:'clear_handwriting'},true);
        return;
      }
      this.ink=[];
      const result = await this.command({command:'lock_and_commit',revision:state.revision,candidate:state.candidates[0].id,learning:null},true);
      if(result.events.some(e=>e.event==='rejected')) return;
      await this.drain(focus, (grant, after)=>{
        if(grant.kind!=='commit' || !active()) return;
        this.inkRevision=after.state.document_revision;
        this.inkChoices=choices;
        show(choices.slice());
      });
    });
  }

  replaceInk(text:string,confirmed?:()=>void):void {
    if(this.blocked || !this.inkChoices.includes(text)) return;
    const choices=this.inkChoices;
    const focus=this.focus;
    this.enqueue(async()=>{
      if(!this.undoArmed || this.raw || choices!==this.inkChoices || focus!==this.focus) return;
      const snapshot=await this.capture();
      if(snapshot.state.document_revision!==this.inkRevision) return;
      await this.call('state',JSON.stringify(snapshot.state));
      // Only undo our verified commit. Never fall back to a blind backspace.
      const result=await this.command({command:'smart_backspace'},true);
      if(result.events.some(e=>e.event==='rejected')) return;
      let undone:LiveSnapshot|undefined;
      await this.drain(focus,(grant,after)=>{if(grant.kind==='undo') undone=after;});
      if(!undone || this.closed || this.blocked || focus!==this.focus) return;
      this.raw=text;
      this.literalDraft=true;
      await this.refresh(undone);
      await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null});
      await this.drain(focus,(grant,after)=>{
        if(grant.kind!=='commit' || focus!==this.focus || choices!==this.inkChoices) return;
        this.inkRevision=after.state.document_revision;
        confirmed?.();
      });
    });
  }

  recognizeInk(value:LivePoint[][], active:()=>boolean = () => true):void {
    if(this.blocked || !this.proConfig.handwriting || value.length>32 || value.some(s=>s.length>256) ||
      value.reduce((n,s)=>n+s.length,0)>4096 || !active()) return;
    const copied:LivePoint[][]=value.map(s=>s.map((p:LivePoint):LivePoint=>({x:p.x,y:p.y})));
    this.sequence++;
    this.enqueue(async()=>{
      if(!active()) return;
      const snapshot=await this.capture();
      if(!active()) return;
      if(this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.ink=[];}
      await this.refresh(snapshot);
      if(!active()) return;
      const result=await this.command(copied.length ? {command:'recognize_handwriting',scope:this.scope,
        ink:{strokes:copied},external:false} : {command:'clear_handwriting'},true,true,false,active);
      if(!active()) return;
      if(!result.events.some(e=>e.event==='rejected')) this.ink=copied;
      this.paintStudio();
    });
  }
  private waitingTranslation?:()=>void;
  private async queueTranslation(active?:()=>boolean):Promise<void>{
    if(this.proConfig.translation)await this.command({command:'cancel_translation'},true,false);
    this.waitingTranslation=undefined;clearTimeout(this.translationTimer);const generation=++this.translationGeneration;this.translationPreview='';this.translationTicket='';
    // Only infer from an adopted literal, never from unconverted pinyin.
    if(this.literalDraft){
      if(/[ぁ-ゖァ-ヺｦ-ﾝ]/.test(this.raw))this.sourceLanguage='ja';
      else if(/[가-힣ㄱ-ㅣ]/.test(this.raw))this.sourceLanguage='ko';
      else if(/[㐀-鿿]/.test(this.raw))this.sourceLanguage='zh';
      else if(/[a-zA-Z]/.test(this.raw))this.sourceLanguage='en';
    }
    if(!this.proConfig.translation||!this.raw||Array.from(this.raw).length>1024||this.sourceLanguage===this.targetLanguage){
      this.translationStatus=!this.raw?'':this.sourceLanguage===this.targetLanguage?'请选择不同语言':Array.from(this.raw).length>1024?'翻译原文不能超过1024个字符':'';
      this.paintStudio();return;
    }
    const result=await this.command({command:'plan_translation',scope:this.scope,source:this.sourceLanguage,target:this.targetLanguage},true,false);const queued=result.events.find(e=>e.event==='translation_queued');if(!queued?.ticket)return;
    const ticket=queued.ticket;const source=this.raw;const focus=this.focus;this.translationStatus='等待翻译（350ms防抖）';this.paintStudio();
    const start=():void=>{this.enqueue(async()=>{
      if(generation!==this.translationGeneration||source!==this.raw||focus!==this.focus||(active&&!active()))return;
      // Resume only the latest plan; a stale reply must never re-plan it as a preview.
      if(this.translating){this.waitingTranslation=start;return;}
      await this.call('state',JSON.stringify((await this.capture()).state));const frame=JSON.stringify({version:1,request:String(++this.request),command:{command:'claim_translation',ticket}});this.translating=true;this.translationStatus='翻译中';this.paintStudio();
      const work=this.proConfig.translation_cloud?(this.cloudTranslate?this.cloudTranslate(this.handle,frame):Promise.reject(Error('provider_unavailable'))):this.native('translate_local',this.handle,frame);
      work.then((wire:string)=>{const r:TranslationReply=JSON.parse(wire) as TranslationReply;return r.ok?(this.proConfig.translation_cloud?r.value:r.text):undefined;}).catch(()=>undefined).then((value:string|undefined)=>{this.translating=false;this.waitingTranslation?.();this.waitingTranslation=undefined;this.enqueue(async()=>{if(generation!==this.translationGeneration||source!==this.raw||focus!==this.focus){return;}
        await this.call('state',JSON.stringify((await this.capture()).state));const published=await this.command({command:'publish_translation',ticket,text:value||null},true,false);
        if(published.events.some(e=>e.event==='translation_preview')){
          if(active&&value){
            this.translationStatus='';
            await this.writeTranslation(ticket,()=>active()&&generation===this.translationGeneration&&source===this.raw);return;
          }
          this.translationTicket=ticket;this.translationPreview=value||'';this.translationStatus=value?'译文仅预览，点击上屏':'翻译不可用，原文保留';}else this.translationStatus='译文已过期，原文保留';this.paintStudio();
      });});
    });};
    this.translationTimer=setTimeout(start,(queued.delay_ms||350)+30);
  }
  private t9Source:string='';
  private async query(sequence:number,translate:boolean=true,preferredTail:string='',activeSend?:()=>boolean):Promise<void>{
    // Advance only on consecutive, single-letter extensions of this draft.
    if (!this.fullSpelling() || !/^[a-z]{1,32}$/.test(this.raw)) this.resetPrefixes();
    else {
      if (sequence !== this.prefixSequence + 1 || this.raw.length !== this.prefixSource.length + 1 ||
        !this.raw.startsWith(this.prefixSource)) this.prefixLeaders.clear();
      this.prefixSequence = sequence; this.prefixSource = this.raw;
    }
    if(this.formulaDraft(this.raw)&&(!this.proConfig.t9||/[^0-9]/.test(this.raw))&&!this.configuredDigitSnippet(this.raw)){if(this.raw.endsWith('='))await this.command({command:'calculate'},true);return;}
    if(!this.raw)this.draftCursor=-1;
    if(translate)await this.queueTranslation(activeSend);if(!this.raw){await this.predict();return;}const source=this.raw;
    // Keep every queued edit, but skip planning an already superseded spelling.
    if (this.closed || sequence !== this.sequence) return;
    // Mixed Han + pinyin drafts (produced by an earlier segment adoption)
    // cannot enter the actor plan: decode the trailing spelling locally and
    // offer segment rows only. Candidate 0 stays the raw draft.
    const hanPrefix = draftHanPrefix(source);
    const suffix = source.slice(hanPrefix.length);
    if (hanPrefix && this.fullSpelling() && /^[a-z'][a-z']*$/.test(suffix) && this.segmentDecoder) {
      let choices: Map<string, string> = new Map<string, string>();
      try { choices = await this.segmentDecoder(suffix); } catch (_) { choices = new Map<string, string>(); }
      if (this.closed || sequence !== this.sequence || source !== this.raw) return;
      this.retireSegments();
      const rows: LiveRow[] = [{id:'0', text:source, revision:this.revision}];
      let index = 0;
      for (const [label, tail] of choices) {
        if (!hanCount(label) || !suffix.endsWith(tail) || tail.length >= suffix.length) continue;
        const row: LiveRow = {id:`segment:${index++}`, text:label, revision:this.revision};
        this.segments.set(row, {source:source, tail:tail});
        if (preferredTail && label === preferredTail && !tail) rows.splice(1, 0, row);
        else rows.push(row);
      }
      this.segmentSource = source; this.segmentRevision = this.revision;
      const grouped = sentenceGroups(rows.slice(1), (row: LiveRow): string => row.text, true);
      this.rows = [rows[0], ...grouped]; this.render(source, this.rows, '事务候选');
      return;
    }
    const response=await this.command({command:'plan_pro',scope:this.scope,input:source,english:this.english||this.literalDraft},false,false);const plan=response.events.find(e=>e.event==='pro_planned');if(!plan?.ticket)return;const ticket=plan.ticket;this.t9Source=source;const syllables=plan.syllables||[];
    const decode=async():Promise<void>=>{
      const results:string[][]=[];
      let choices = new Map<string, string>();
      const segment = this.fullSpelling() && /^[a-z']+$/.test(source) ? this.segmentDecoder : undefined;
      // Share only this plan’s exact query. Never reuse a tail from a shorter spelling.
      for (const query of plan.queries || []) {
        if (this.closed || sequence !== this.sequence) return;
        try {
          const sink = segment && query === source ? choices : undefined;
          results.push((await this.decoder(query, sink)).slice(0, 16));
        } catch (_) { results.push([]); }
      }
      if (this.closed || sequence !== this.sequence) return;
      if (segment && !choices.size) {
        try { choices = await segment(source); } catch (_) { choices = new Map<string, string>(); }
      }
      if (this.closed || sequence !== this.sequence) return;
      const packTerm = this.externalPackTerm(source);
      const packAdded = !!packTerm && !this.english && !this.literalDraft &&
        !results.some((row: string[]) => row.includes(packTerm)) && results.length > 0 && results[0].length < 16;
      if (packAdded) results[0].push(packTerm);
      if(this.closed||sequence!==this.sequence)return;
      this.enqueue(async()=>{if(sequence!==this.sequence||source!==this.raw)return;
        await this.call('state',JSON.stringify((await this.capture()).state));const now=new Date();
        await this.command({command:'publish_pro',ticket,results,clock:{year:now.getFullYear(),month:now.getMonth()+1,day:now.getDate(),hour:now.getHours(),minute:now.getMinutes()}},true);
        this.retireSegments();
        if (packAdded) {
          const packRow = this.rows.find((candidate: LiveRow) => candidate.text === packTerm && candidate.id !== '0');
          if (packRow) this.packSelections.set(packRow.revision + '|' + packRow.id + '|' + packRow.text,
            { raw: source, text: packTerm, revision: packRow.revision });
        }
        if(this.raw===source){this.rows=this.rows.concat(syllables.length?[{id:'t9:',text:'全部',revision:this.revision}].concat(syllables.map((s:string):LiveRow=>({id:'t9:'+s,text:s,revision:this.revision}))):[]);this.render(this.raw,this.rows,'事务候选 · 音节筛选');}
        // Keep actor order and the preferred row. Only validated local prefixes
        // may move after the leader; their object identity is the selection key.
        if(this.raw===source && choices.size){
          const leader = this.rows[0]?.text;
          if (this.prefixSource === source && this.prefixSequence === sequence && sequence === this.sequence &&
            leader && choices.get(leader) === '' && hanCount(leader) >= 2 && hanCount(leader) <= 4) {
            this.prefixLeaders.set(source, leader);
          }
          const published = new Set<string>(this.rows.filter((r:LiveRow)=>!r.id.startsWith('segment:')).map((r:LiveRow)=>r.text));
          const local: LiveRow[] = []; let index = 0;
          for (const [label, tail] of choices) {
            if (!hanCount(label) || !source.endsWith(tail) || tail.length >= source.length || published.has(label)) continue;
            const row: LiveRow = {id:`segment:${index++}`, text:label, revision:this.revision};
            this.segments.set(row, {source:source, tail:tail});
            local.push(row);
          }
          if (local.length || this.prefixLeaders.size) {
            const front: LiveRow[] = [];
            if (this.rows.length >= 2 && hanCount(this.rows[0].text) >= 4 &&
              choices.get(this.rows[0].text) === '' && choices.get(this.rows[1].text) === '') {
              const spans: SelectionRow[] = this.rows.slice(0, 2).map((r: LiveRow): SelectionRow =>
                ({ text: r.text, consume_end: source.length }));
              for (const r of local) {
                const segment = this.segments.get(r);
                if (segment) spans.push({ text: r.text, consume_end: source.length - segment.tail.length });
              }
              for (const prefix of sentencePrefixes(spans, source, this.pinyinComplete, this.prefixLeaders)) {
                let row = local.find((r: LiveRow): boolean => r.text === prefix.text);
                if (!row && !published.has(prefix.text) && !choices.has(prefix.text)) {
                  // Only the text and verified boundary survive. Bind a fresh local row.
                  row = {id:`segment:${index++}`, text:prefix.text, revision:this.revision};
                  this.segments.set(row, {source:source, tail:source.slice(prefix.consume_end)});
                }
                if (row) front.push(row);
              }
            }
            if (!front.length && !local.length) return;
            this.segmentSource = source; this.segmentRevision = this.revision;
            this.rows = front.length ? this.rows.slice(0, 1).concat(front, this.rows.slice(1),
              local.filter((r: LiveRow): boolean => !front.includes(r))) : this.rows.concat(local);
            this.rows = sentenceGroups(this.rows, (row: LiveRow): string => row.id.startsWith('t9:') ? '' : row.text);
            this.render(this.raw, this.rows, '事务候选');
          }
        }
      });
    };decode().catch(()=>{});
  }
  private async drain(focus:number, applied?:(grant:LiveGrant,after:LiveSnapshot)=>void,active?:()=>boolean):Promise<void>{
    const grant=(await this.call('take','')).write;if(!grant)return;
    let receipt:LiveReceipt;
    try{receipt=await this.port.execute(grant,async snapshot=>{
      if(this.closed||focus!==this.focus||(active&&!active()))return false;
      const reply:Outer=JSON.parse(await this.native('claim',this.handle,JSON.stringify({token:grant.token,state:snapshot.state,grant}))) as Outer;
      return !this.closed&&focus===this.focus&&reply.ok&&(!active||active());
    });}catch(_){receipt={outcome:'outcome_unknown',replaced:''};}
    // Persist Unknown before *any* native state/ack call or renderer can fail.
    if(receipt.outcome==='outcome_unknown')this.blocked=true;
    try {
      if(receipt.snapshot){this.knownDocumentRevision=receipt.snapshot.state.document_revision;await this.call('state',JSON.stringify(receipt.snapshot.state));}
      await this.command({command:'ack_host_write',token:grant.token,outcome:receipt.outcome},true,true,this.closed||focus!==this.focus);
    }catch(_){this.blocked=true;throw Error('receipt_ack_unconfirmed');}
    if(receipt.outcome==='outcome_unknown'){this.blocked=true;this.render(this.raw,[],'无法确认是否已写入，请检查文本后重新聚焦；不会重试');return;}
    if(receipt.outcome!=='applied'||focus!==this.focus||!receipt.snapshot){if(this.deleteGestureWriting)this.deleteGestureActive=false;return;}
    const snapshot=receipt.snapshot;
    if(applied) applied(grant,snapshot);
    if(this.clearFieldWriting){
      if(this.clearFieldRestoring){await this.refresh(snapshot);this.render(this.raw,[],'已精确恢复文本与选区');return;}
      const armed=await this.command({command:'arm_clear_field'},true,false);
      if(!armed.events.some(e=>e.event==='rejected')){this.rows=[{id:'clear_recall',text:'撤销清空（15秒）',revision:this.revision}];this.render(this.raw,this.rows,'已清空；新输入/切框后恢复失效');}return;
    }
    if(this.deleteGestureWriting){const armed=await this.command({command:'arm_delete_gesture'},true,false);if(armed.events.some(e=>e.event==='rejected')){this.deleteGestureActive=false;this.render(this.raw,[],'恢复凭据校验失败');}return;}
    if(grant.kind==='commit'){this.committedInk=this.ink;this.ink=[];}else if(grant.kind==='undo')this.ink=this.committedInk;this.translationPreview='';this.translationTicket='';
    if(grant.kind==='punctuation'||grant.kind==='cursor'||grant.kind==='suggestion'){this.raw='';this.rows=[];await this.refresh(snapshot);await this.predict();}
    else if(grant.kind==='delete'){this.raw='';await this.refresh(snapshot);await this.predict();}
    else if(grant.kind==='undo'){this.literalDraft=this.committedLiteral;await this.command({command:'restore_undo_editing',document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,before:snapshot.before,after:snapshot.after});}
    else{this.committedLiteral=this.literalDraft||this.english;this.raw=Array.from(this.raw).slice(grant.consume_end).join('');if(!this.raw)this.samples=[];
      const armed=await this.command({command:'arm_undo_commit',token:grant.token,document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,replaced_text:receipt.replaced},true);
      this.undoArmed=armed.events.some(e=>e.event==='undo_armed');this.rows=[];this.render(this.raw,[],'已上屏；紧接退格可恢复编辑');if(!this.raw&&this.undoArmed)await this.predict();
    }
    this.paintStudio();
  }
  private async deleteNow(snapshot:LiveSnapshot):Promise<void>{this.raw='';this.samples=[];await this.refresh(snapshot);await this.command({command:'delete_backward'});await this.drain(this.focus);}
  private async predict():Promise<void>{
    this.paintStudio();
    if(this.proConfig.clipboard_auto&&this.proConfig.clipboard){await this.recommendClipboard();return;}
    const sequence=this.sequence, focus=this.focus, revision=this.revision;
    const current=():boolean=>!this.closed&&!this.blocked&&!this.raw&&sequence===this.sequence&&focus===this.focus&&revision===this.revision;
    const snapshot=await this.capture();
    if(!current())return;
    let values:string[]=[];
    if(snapshot.before&&this.pending<=1){
      // Only the optional lookup may yield; native actor commands stay serialized.
      const interrupted=new Promise<string[]>((resolve)=>{this.releasePrediction=()=>resolve([]);});
      try{values=await Promise.race([this.predictor(snapshot.before),interrupted]);}
      catch(_){values=[];}
      finally{this.releasePrediction=undefined;}
      if(!current())return;
    }
    // One invalid entry rejects the entire core dictionary. An empty list uses the core lexicon.
    const dictionary:LiveNext[]=[];
    const seen=new Set<string>();
    for(const text of values){
      if(text.length>256||!text.trim()||seen.has(text)||Array.from(text).length>128)continue;
      seen.add(text);
      dictionary.push({left:snapshot.before,next:text,weight:1000-dictionary.length});
      if(dictionary.length===16)break;
    }
    const response=await this.command({command:'predict_next',scope:this.scope,dictionary,limit:6},true,false,false,current);
    if(!current())return;
    this.rows=(response.events.find(e=>e.event==='predicted')?.candidates||[]).map(c=>({id:'prediction',text:c.text,revision:this.revision}));this.render(this.raw,this.rows,this.rows.length?'下一词建议':'事务输入就绪');
  }
  private async command(body:object,tolerate:boolean=false,paint:boolean=true,revoked:boolean=false,acceptState?:()=>boolean):Promise<WireResponse>{
    if(this.closed&&!revoked)throw Error('closed');
    if(this.request>=Number.MAX_SAFE_INTEGER)throw Error('counter_exhausted');
    const outer=await this.call(revoked?'dispatch_revoked':'dispatch',JSON.stringify({version:1,request:String(++this.request),command:body}));
    const response:WireResponse=JSON.parse(outer.response||'{}') as WireResponse;
    // A stale prediction cannot restore an old draft, but uncertainty still blocks writes.
    if(acceptState&&!acceptState()){
      if(response.events.some(e=>e.event==='state'&&e.phase==='outcome_unknown'))this.blocked=true;
      return response;
    }
    for(const event of response.events){if(event.event==='state'){
      if(event.scope)this.scope=event.scope;if(event.phase==='outcome_unknown')this.blocked=true;
      if(event.snapshot){const s=event.snapshot;this.revision=s.revision;this.raw=s.raw.text;if(!this.raw){this.draftCursor=-1;this.resetPrefixes();}
        if (paint) {
          this.spellingSnapshot = undefined;
          if (this.fullSpelling() && /^[a-z]+$/.test(this.raw)) {
            const label = (c: Candidate): string => c.text;
            const end = (c: Candidate): number | undefined => c.consume_end;
            const nativeRows = spellingRows(this.raw, s.candidates, label, this.pinyinComplete);
            const grouped = sentenceGroups(nativeRows, label, false, this.raw.length, end);
            const ordered = s.preferred === '0' || (!!this.segmentDecoder && s.candidates.length <= 16) ? grouped :
              sentencePage(nativeRows, grouped, label, this.raw.length, end);
            if (ordered.length !== s.candidates.length || ordered.some((c, i) => c !== s.candidates[i])) {
              this.spellingSnapshot = { raw: s.raw, preferred: s.preferred, revision: s.revision, candidates: ordered };
            }
          }
          this.retireSegments();
          // Segment rows are appended to this same scrollable menu. Showing
          // only six actor rows would duplicate later labels as local segments
          // and switching pages would discard the segment handles.
          const continuous = !!this.segmentDecoder && this.fullSpelling() && /^[a-z']+$/.test(this.raw) &&
            s.candidates.length <= 16;
          this.rows = this.snapshotPage(this.spellingSnapshot || s, 0, continuous);
          if(!this.blocked)this.render(this.raw,this.rows,'事务候选');
        }
      }
    }}
    if(!tolerate&&response.events.some(e=>e.event==='rejected'))throw Error('core_rejected');return response;
  }
  private async call(op:string,payload:string):Promise<Outer>{const reply:Outer=JSON.parse(await this.native(op,this.handle,payload)) as Outer;if(!reply.ok)throw Error('native_rejected');return reply;}
  private async destroyNative():Promise<void>{
    this.resetAi();clearTimeout(this.translationTimer);this.translationGeneration++;
    if(!this.handle)return;
    for(let attempt=0;attempt<3;attempt++){
      try{const response:Outer=JSON.parse(await this.native('destroy',this.handle,'')) as Outer;if(response.ok||response.error==='destroyed'){this.handle='';return;}}catch(_){}
    }
    throw Error('cleanup_unconfirmed');
  }
  private enqueue(action:()=>Promise<void>):void{if(this.closed)return;if(this.pending>=32){this.render(this.raw,this.rows,'输入队列繁忙，本次事件未接收，请稍后重试');return;}this.pending++;
    this.releasePrediction?.();
    this.tail=this.tail.then(async()=>{if(!this.closed)await action();}).catch(()=>{this.render(this.raw,[],this.blocked?'结果未知，请重新聚焦':'实验输入暂不可用，请关闭实验模式或重新聚焦');}).then(()=>{this.pending--;});
  }
}
interface LiveSample { key:string; point:LivePoint; }
interface LivePrior { key:string; probability:number; }
interface LiveRankCandidate { id:string; text:string; origin:string; lexicon_hit:boolean; }
interface LiveNext { left:string; next:string; weight:number; }

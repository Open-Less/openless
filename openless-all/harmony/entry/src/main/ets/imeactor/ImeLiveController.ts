// Platform-independent live integration coordinator. Native grants stay between this model and
// editor port, never in candidate UI events. All calls/decoder work are async, finite FIFO.
export interface LiveScope { session: string; generation: string; revision: string; }
export interface LiveToken { session: string; transaction: string; attempt: string; }
export interface LiveSpan { start: number; end: number; }
export interface LiveState { editor: string; document_revision: string; selection: LiveSpan; field: string; verified: boolean; composing_region: boolean; document: string; }
export interface LiveSnapshot { state: LiveState; before: string; after: string; }
export interface LiveGrant { token: LiveToken; scope: LiveScope; kind: string; expected: LiveState; replace: LiveSpan; text: string; consume_end: number; expected_inserted?: string; selection_after?: LiveSpan; }
export interface LiveReceipt { outcome: string; snapshot?: LiveSnapshot; replaced: string; }
export interface LiveRow { id: string; text: string; revision: string; }
export interface LivePort {
  capture(): Promise<LiveSnapshot | undefined>;
  execute(grant: LiveGrant, claim: (snapshot: LiveSnapshot) => Promise<boolean>): Promise<LiveReceipt>;
  backspace(): Promise<void>;
}
interface Candidate { id: string; text: string; consume_end?: number; }
interface RenderSnapshot { revision: string; raw: Candidate; candidates: Candidate[]; preferred: string; }
interface WireEvent { event: string; scope?: LiveScope; phase?: string; snapshot?: RenderSnapshot;
  preferred?: string; pages?: number; offer?: string; suggestions?: SuggestionLabel[]; ticket?: string; ranked?: Candidate[]; candidates?: Candidate[]; result?: GlideResult; }
interface SuggestionLabel { label: string; }
interface GlideResult { candidates: GlideWord[]; }
interface GlideWord { word: string; }
interface WireResponse { events: WireEvent[]; }
interface Outer { ok: boolean; error?: string; handle?: string; response?: string; write?: LiveGrant; }
export interface LivePoint { x: number; y: number; }
export class ImeLiveController {
  private tail: Promise<void> = Promise.resolve();
  private pending: number = 0;
  private closed: boolean = false;
  private handle: string = '';
  private sequence: number = 0;
  private focus: number = 0;
  private request: number = 0;
  private raw: string = '';
  private revision: string = '0';
  private scope: LiveScope = {session:'0',generation:'0',revision:'0'};
  private literalDraft: boolean = false;
  private committedLiteral: boolean = false;
  private undoArmed: boolean = false;
  private knownDocumentRevision: string = '';
  private rows: LiveRow[] = [];
  private samples: LiveSample[] = [];
  blocked: boolean = false;
  constructor(private native: (operation: string, handle: string, payload: string) => Promise<string>,
    private port: LivePort, private decoder: (raw: string) => Promise<string[]>,
    private render: (raw: string, rows: LiveRow[], hint: string) => void,
    private exited: () => void, private learning: boolean = false, private calibration: boolean = false, private english: boolean = false) {}
  start(config: string): void { this.enqueue(async () => {
    const created=await this.call('create',config); this.handle=created.handle || '';
    const snapshot=await this.capture(); await this.call('state',JSON.stringify(snapshot.state));
    await this.command({command:'enter_editor',editor:snapshot.state.editor,field:'normal',allow_learning:this.learning,target:'verified'});
    await this.refresh(snapshot);await this.predict();
  }); }
  input(text: string): void { if(this.blocked||!text)return;
    if(Array.from(text).length===1&&',.。，:;?!？！：；()[]{}（）【】\"\''.includes(text)){this.punctuation(text);return;}
    const sequence=++this.sequence;
    this.enqueue(async()=>{const snapshot=await this.capture();if(this.knownDocumentRevision&&this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];}if(!this.raw)this.literalDraft=false;const last=this.raw||snapshot.before;const literal=!this.english&&text==='。'&&/[0-9]$/.test(last)?'.':text;this.raw+=literal;if(Array.from(this.raw).length>4096)throw Error('input_limit');await this.refresh(snapshot);await this.query(sequence);});
  }
  backspace(): void { if(this.blocked)return;const sequence=++this.sequence;
    this.enqueue(async()=>{
      if(this.raw){this.samples=[];const snapshot=await this.capture();this.raw=this.knownDocumentRevision!==snapshot.state.document_revision?'':Array.from(this.raw).slice(0,-1).join('');await this.refresh(snapshot);await this.query(sequence);}
      else if(this.undoArmed){const snapshot=await this.capture();await this.call('state',JSON.stringify(snapshot.state));const response=await this.command({command:'smart_backspace'},true);if(response.events.some(e=>e.event==='rejected')){this.undoArmed=false;await this.deleteNow(snapshot);return;}await this.drain(this.focus);this.undoArmed=false;if(!this.blocked)await this.query(sequence);}
      else{await this.deleteNow(await this.capture());}
    });
  }
  choose(row: LiveRow): void {if(this.blocked)return;const focus=this.focus;this.enqueue(async()=>{
    if(row.revision!==this.revision){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}
    await this.call('state',JSON.stringify((await this.capture()).state));
    if(row.id==='0'&&this.learning&&this.calibration){for(const s of this.samples){await this.command({command:'calibrate_touch',scope:this.scope,intended_key:s.key,point:s.point},true);}this.samples=[];}
    if(this.closed||focus!==this.focus)return;
    if(row.id==='0'&&this.learning)await this.command({command:'capture_rejection',revision:row.revision,chosen:'0'},true);
    const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:this.learning?{kind:'frequent_word'}:null},true);if(result.events.some(e=>e.event==='rejected')){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}await this.drain(focus);
  });}
  space(): void {if(this.blocked)return;const displayed=this.rows[0];this.enqueue(async()=>{let row=displayed;if(this.english){const snapshot=await this.capture();if(this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];}this.raw+=' ';await this.refresh(snapshot);row=this.rows.find(r=>r.id==='0')||this.rows[0];}else if(!this.raw){this.raw=' ';await this.refresh(await this.capture());row=this.rows[0];}if(!row)return;
    await this.call('state',JSON.stringify((await this.capture()).state));const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:null},true);if(result.events.some(e=>e.event==='rejected')){this.render(this.raw,this.rows,'候选已更新，请重新选择');return;}await this.drain(this.focus);
  });}
  adopt(row: LiveRow, prediction: boolean = false): void {if(this.blocked)return;const focus=this.focus;this.enqueue(async()=>{
    if(row.revision!==this.revision||(prediction&&this.raw))return;const snapshot=await this.capture();if(this.knownDocumentRevision&&this.knownDocumentRevision!==snapshot.state.document_revision){this.raw='';this.samples=[];await this.refresh(snapshot);await this.predict();return;}this.samples=[];this.literalDraft=true;this.raw=row.text;await this.refresh(snapshot);await this.command({command:'lock_and_commit',revision:this.revision,candidate:'0',learning:null});await this.drain(focus);
  });}
  showPage(page:number):void{if(this.blocked)return;this.enqueue(async()=>{const response=await this.command({command:'candidate_page',revision:this.revision,page},false,false);const event=response.events.find(e=>e.event==='candidate_page');if(!event)return;const rows:LiveRow[]=(event.candidates||[]).map(c=>({id:c.id,text:c.text,revision:this.revision}));if(event.preferred==='0')rows.unshift({id:'0',text:this.raw,revision:this.revision});else rows.push({id:'0',text:this.raw,revision:this.revision});this.rows=this.pageRows(rows,page,event.pages||1);this.render(this.raw,this.rows,`候选第 ${page+1} 页`);});}
  private pageRows(rows:LiveRow[],page:number,pages:number):LiveRow[]{if(page>0)rows.push({id:`page:${page-1}`,text:'‹ 上一页',revision:this.revision});if(page+1<pages)rows.push({id:`page:${page+1}`,text:'下一页 ›',revision:this.revision});return rows;}
  candidateAction(row:LiveRow,action:string):void{if(this.blocked||row.id==='0'||row.id.includes(':'))return;this.sequence++;this.enqueue(async()=>{if(row.revision!==this.revision)return;await this.call('state',JSON.stringify((await this.capture()).state));await this.command({command:'candidate_action',revision:row.revision,candidate:row.id,action},true);});}
  offerSuggestions(text:string):void{if(this.blocked||text.length>4096)return;this.enqueue(async()=>{
    if(this.raw)return;await this.refresh(await this.capture());const response=await this.command({command:'offer_suggestions',text});const event=response.events.find(e=>e.event==='suggestions');if(!event)return;
    this.rows=(event.suggestions||[]).map((s:SuggestionLabel,index:number)=>({id:`suggestion:${event.offer}:${index}`,text:s.label,revision:this.revision}));this.render(this.raw,this.rows,'一次性建议（仅本次输入）');
  });}
  chooseSuggestion(row:LiveRow):void{if(this.blocked)return;this.enqueue(async()=>{if(row.revision!==this.revision)return;const parts=row.id.split(':');if(parts.length!==3)return;this.rows=[];this.render(this.raw,[],'建议已消费');await this.call('state',JSON.stringify((await this.capture()).state));await this.command({command:'consume_suggestion',offer:parts[1],index:Number(parts[2])},true);await this.drain(this.focus);});}
  moveCursor(delta:number):void{if(this.blocked||!delta)return;this.sequence++;this.enqueue(async()=>{if(this.raw){this.render(this.raw,this.rows,'请先确认草稿再移动光标');return;}await this.refresh(await this.capture());await this.command({command:'move_cursor',delta:Math.max(-16,Math.min(16,Math.trunc(delta)))});await this.drain(this.focus);});}
  private punctuation(symbol:string):void{if(this.blocked)return;this.sequence++;this.enqueue(async()=>{
    if(this.raw){const row=this.rows[0];if(!row)return;await this.call('state',JSON.stringify((await this.capture()).state));const result=await this.command({command:'lock_and_commit',revision:row.revision,candidate:row.id,learning:null},true);if(result.events.some(e=>e.event==='rejected'))return;await this.drain(this.focus);if(this.blocked||this.raw)return;}
    await this.refresh(await this.capture());await this.command({command:'punctuation',symbol,language:this.english?'english':'chinese'});await this.drain(this.focus);
  });}
  observe(): void {if(this.blocked)return;this.sequence++;this.focus++;
    if(this.handle)this.native('revoke',this.handle,'').catch(()=>{});
    this.enqueue(async()=>{this.raw='';this.literalDraft=false;this.samples=[];await this.refresh(await this.capture());});
  }
  touch(key: string,point: LivePoint): void {if(this.blocked||!/^[a-z]$/.test(key))return;this.enqueue(async()=>{
    if(!this.raw)return;if(this.samples.length<256)this.samples.push({key,point});
    const priors: LivePrior[]=[];for(let i=0;i<26;i++)priors.push({key:String.fromCharCode(97+i),probability:1/26});
    await this.command({command:'spatial_decode',scope:this.scope,point,priors,limit:6},true);
  });}
  glide(points: LivePoint[]): void {if(this.blocked||points.length<2||points.length>256)return;this.enqueue(async()=>{
    const dictionary: LiveWord[]=['hello','help','world','docker','nihao','zhongguo'].map((word:string)=>({word,probability:1/6}));
    const response=await this.command({command:'glide_decode',scope:this.scope,points,dictionary,limit:6});
    const event=response.events.find(e=>e.event==='glide_decoded');
    const rows:LiveRow[]=(event?.result?.candidates||[]).map(c=>({id:'glide',text:c.word,revision:this.revision}));this.render(this.raw,rows,'滑行建议（选择上屏）');
  });}
  clearPersonal(): void {this.enqueue(async()=>{await this.command({command:'clear_touch_calibration'});await this.command({command:'clear_rejections'});await this.command({command:'delete_all_learning'});this.samples=[];this.render(this.raw,this.rows,'已清除本地实验会话学习与校准');});}
  confirm(): void {const row=this.rows[0];if(row)this.choose(row);}
  hasDraft(): boolean {return this.raw.length>0;}
  canHandoff(): boolean {return !this.closed&&!this.blocked&&!this.raw&&this.pending===0;}
  async handoff(): Promise<boolean> {if(!this.canHandoff())return false;this.closed=true;try{await this.destroyNative();return true;}catch(_){this.blocked=true;this.render(this.raw,[],'原生清理未确认，请重启输入法');return false;}}
  close(): void {if(this.closed)return;this.closed=true;this.focus++;this.sequence++;this.raw='';this.rows=[];this.samples=[];
    if(this.handle)this.native('revoke',this.handle,'').catch(()=>{});
    this.tail=this.tail.then(()=>this.destroyNative()).then(()=>{this.raw='';this.rows=[];this.samples=[];},()=>{this.raw='';this.rows=[];this.samples=[];this.render('',[],'原生清理未确认，请重新启动输入法');});
  }
  closeAndWait(): Promise<void> { this.close(); return this.tail; }
  private async capture(): Promise<LiveSnapshot> {const snapshot=await this.port.capture();if(!snapshot)throw Error('editor_unverifiable');return snapshot;}
  private async refresh(snapshot:LiveSnapshot):Promise<void>{this.undoArmed=false;this.knownDocumentRevision=snapshot.state.document_revision;await this.call('state',JSON.stringify(snapshot.state));await this.command({command:'refresh_context',document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,composition:this.raw,before:snapshot.before,after:snapshot.after});}
  private async query(sequence:number):Promise<void>{
    if(!this.raw){await this.predict();return;}const source=this.raw;
    const reserved=await this.command({command:'reserve_candidates',source:'local'},false,false);const ticket=reserved.events.find(e=>e.event==='ticket')?.ticket;if(!ticket)return;
    (this.literalDraft?Promise.resolve([] as string[]):this.decoder(source)).then(rows=>{
      if(this.closed||sequence!==this.sequence)return;
      this.enqueue(async()=>{if(sequence!==this.sequence||source!==this.raw)return;
        const candidates:Candidate[]=Array.from(new Set(rows)).filter(s=>s.length>0).slice(0,16).map((text,i)=>({id:String(i+1),text,consume_end:Array.from(source).length}));
        await this.command({command:'publish_candidates',ticket,candidates,raw_preferred:false},false,false);
        const metadata:LiveRankCandidate[]=[{id:'0',text:source,origin:'raw',lexicon_hit:false}];candidates.forEach(c=>metadata.push({id:c.id,text:c.text,origin:'local',lexicon_hit:true}));
        const r=await this.command({command:'reserve_rerank',input:source,candidates:metadata},false,false);const rt=r.events.find(e=>e.event==='rerank_queued')?.ticket;if(!rt)return;
        const result=await this.command({command:'rerank_scores',ticket:rt,scores:null},false,false);const ranked=result.events.find(e=>e.event==='rerank_ready')?.ranked;if(!ranked||!ranked.length||sequence!==this.sequence)return;
        const p=await this.command({command:'reserve_candidates',source:'local'},false,false);const pt=p.events.find(e=>e.event==='ticket')?.ticket;if(!pt)return;
        await this.command({command:'publish_candidates',ticket:pt,candidates:ranked.filter(c=>c.id!=='0').map(c=>({id:c.id,text:c.text,consume_end:Array.from(source).length})),raw_preferred:ranked[0].id==='0'});
      });
    }).catch(()=>{});
  }
  private async drain(focus:number):Promise<void>{
    const grant=(await this.call('take','')).write;if(!grant)return;
    let receipt:LiveReceipt;
    try{receipt=await this.port.execute(grant,async snapshot=>{
      if(this.closed||focus!==this.focus)return false;
      const reply:Outer=JSON.parse(await this.native('claim',this.handle,JSON.stringify({token:grant.token,state:snapshot.state,grant}))) as Outer;
      return !this.closed&&focus===this.focus&&reply.ok;
    });}catch(_){receipt={outcome:'outcome_unknown',replaced:''};}
    if(receipt.snapshot){this.knownDocumentRevision=receipt.snapshot.state.document_revision;await this.call('state',JSON.stringify(receipt.snapshot.state));}
    await this.command({command:'ack_host_write',token:grant.token,outcome:receipt.outcome},true,true,this.closed||focus!==this.focus);
    if(receipt.outcome==='outcome_unknown'){this.blocked=true;this.render(this.raw,[],'无法确认是否已写入，请检查文本后重新聚焦；不会重试');return;}
    if(receipt.outcome!=='applied'||focus!==this.focus||!receipt.snapshot)return;
    const snapshot=receipt.snapshot;
    if(grant.kind==='punctuation'||grant.kind==='cursor'||grant.kind==='suggestion'){this.raw='';this.rows=[];await this.refresh(snapshot);await this.predict();}
    else if(grant.kind==='delete'){this.raw='';await this.refresh(snapshot);await this.predict();}
    else if(grant.kind==='undo'){this.literalDraft=this.committedLiteral;await this.command({command:'restore_undo_editing',document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,before:snapshot.before,after:snapshot.after});}
    else{this.committedLiteral=this.literalDraft||this.english;this.raw=Array.from(this.raw).slice(grant.consume_end).join('');if(!this.raw)this.samples=[];
      const armed=await this.command({command:'arm_undo_commit',token:grant.token,document_revision:snapshot.state.document_revision,selection:snapshot.state.selection,replaced_text:receipt.replaced},true);
      this.undoArmed=armed.events.some(e=>e.event==='undo_armed');this.rows=[];this.render(this.raw,[],'已上屏；紧接退格可恢复编辑');if(!this.raw&&this.undoArmed)await this.predict();
    }
  }
  private async deleteNow(snapshot:LiveSnapshot):Promise<void>{this.raw='';this.samples=[];await this.refresh(snapshot);await this.command({command:'delete_backward'});await this.drain(this.focus);}
  private async predict():Promise<void>{
    const dictionary:LiveNext[]=[['你好','世界'],['用','Docker'],['用 Docker','部署'],['谢谢','你'],['hello ','world']].map(pair=>({left:pair[0],next:pair[1],weight:20}));
    const response=await this.command({command:'predict_next',scope:this.scope,dictionary,limit:6},true);
    this.rows=(response.events.find(e=>e.event==='predicted')?.candidates||[]).map(c=>({id:'prediction',text:c.text,revision:this.revision}));this.render(this.raw,this.rows,this.rows.length?'下一词建议':'事务输入就绪');
  }
  private async command(body:object,tolerate:boolean=false,paint:boolean=true,revoked:boolean=false):Promise<WireResponse>{
    if(this.closed&&!revoked)throw Error('closed');
    if(this.request>=Number.MAX_SAFE_INTEGER)throw Error('counter_exhausted');
    const outer=await this.call(revoked?'dispatch_revoked':'dispatch',JSON.stringify({version:1,request:String(++this.request),command:body}));
    const response:WireResponse=JSON.parse(outer.response||'{}') as WireResponse;
    for(const event of response.events){if(event.event==='state'){
      if(event.scope)this.scope=event.scope;if(event.phase==='outcome_unknown')this.blocked=true;
      if(event.snapshot){const s=event.snapshot;this.revision=s.revision;this.raw=s.raw.text;
        const original:LiveRow={id:'0',text:this.raw,revision:this.revision};const rows=s.candidates.map(c=>({id:c.id,text:c.text,revision:this.revision}));
        if(s.preferred==='0')rows.unshift(original);else rows.push(original);if(paint){this.rows=(!this.raw&&s.candidates.length===0)?[]:s.candidates.length>6?this.pageRows(s.preferred==='0'?[original].concat(rows.filter(r=>r.id!=='0').slice(0,6)):rows.filter(r=>r.id!=='0').slice(0,6).concat([original]),0,Math.ceil(s.candidates.length/6)):rows;if(!this.blocked)this.render(this.raw,this.rows,'事务候选');}
      }
    }}
    if(!tolerate&&response.events.some(e=>e.event==='rejected'))throw Error('core_rejected');return response;
  }
  private async call(op:string,payload:string):Promise<Outer>{const reply:Outer=JSON.parse(await this.native(op,this.handle,payload)) as Outer;if(!reply.ok)throw Error('native_rejected');return reply;}
  private async destroyNative():Promise<void>{
    if(!this.handle)return;
    for(let attempt=0;attempt<3;attempt++){
      try{const response:Outer=JSON.parse(await this.native('destroy',this.handle,'')) as Outer;if(response.ok||response.error==='destroyed'){this.handle='';return;}}catch(_){}
    }
    throw Error('cleanup_unconfirmed');
  }
  private enqueue(action:()=>Promise<void>):void{if(this.closed)return;if(this.pending>=32){this.render(this.raw,this.rows,'输入队列繁忙，本次事件未接收，请稍后重试');return;}this.pending++;
    this.tail=this.tail.then(async()=>{if(!this.closed)await action();}).catch(()=>{this.render(this.raw,[],this.blocked?'结果未知，请重新聚焦':'实验输入暂不可用，请关闭实验模式或重新聚焦');}).then(()=>{this.pending--;});
  }
}
interface LiveSample { key:string; point:LivePoint; }
interface LivePrior { key:string; probability:number; }
interface LiveWord { word:string; probability:number; }
interface LiveRankCandidate { id:string; text:string; origin:string; lexicon_hit:boolean; }
interface LiveNext { left:string; next:string; weight:number; }

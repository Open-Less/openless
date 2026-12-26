import { inputMethodEngine } from '@kit.IMEKit';
import { systemDateTime } from '@kit.BasicServicesKit';
import { HarmonySpeechPreedit, SpeechPreviewEvidence } from './HarmonySpeechPreedit';
import { LivePort, LiveGrant, LiveSnapshot, LiveReceipt, LiveState } from './ImeLiveController';
import { ImeBackendExecutor, InputSessionPort, BackendState, BackendToken, BackendResult, BackendScope, BackendWrite, englishDoubleSpaceContextOk, isEnglishDoubleSpaceShape } from './ImeBackendExecutor';

export interface LiveObservation { begin: number; end: number; text?: string; }
// Must come from an editor-native semantic snapshot, never from string readback.
// API 23 InputClient has no such API: production deliberately supplies no provider.
export interface EditorSemanticEvidence {
  editor: string; document: string; begin: number; end: number;
  plainText: boolean; composingRegion: boolean; revision: string;
}
// API-23-compatible sync client primitives execute only the bounded editor operation. Network,
// Rime/model work stays asynchronous elsewhere. Never uses AttributeModifier animations.
export class HarmonyImeLivePort implements LivePort, InputSessionPort {
  private version: number = 1;
  private fingerprint: string = '';
  last: LiveSnapshot | undefined = undefined;
  writing: boolean = false;
  private claim: ((snapshot: LiveSnapshot) => Promise<boolean>) | undefined = undefined;
  private replaced: string = '';
  private expectedCaret: number = -1;
  private expectedSelectionEnd:number=-1;
  private selectionReceipt:((begin:number,end:number)=>void)|undefined=undefined;
  private waitSelection(start:number,end:number):Promise<boolean>{
    return new Promise<boolean>((resolve)=>{
      const timer=setTimeout(()=>{this.selectionReceipt=undefined;resolve(false);},300);
      this.selectionReceipt=(begin:number,finish:number)=>{if(begin===start&&finish===end){clearTimeout(timer);this.selectionReceipt=undefined;resolve(true);}};
      try{this.client.selectByRangeSync({start,end});}catch(_){clearTimeout(timer);this.selectionReceipt=undefined;resolve(false);}
    });
  }
  private settled: LiveSnapshot | undefined = undefined;
  private executor: ImeBackendExecutor;
  private client: inputMethodEngine.InputClient;
  private editor: string;
  private alive: () => boolean;
  private normal: () => boolean;
  private observation: () => LiveObservation;
  private bundle: string;
  private window: number | undefined;
  private semanticEvidence: (() => EditorSemanticEvidence | undefined) | undefined;
  constructor(client: inputMethodEngine.InputClient, editor: string,
    alive: () => boolean, normal: () => boolean, observation: () => LiveObservation,
    semanticEvidence: (() => EditorSemanticEvidence | undefined) | undefined = undefined) {
    this.semanticEvidence=semanticEvidence;
    this.client=client;this.editor=editor;this.alive=alive;this.normal=normal;this.observation=observation;
    const attribute=client.getEditorAttributeSync();this.bundle=attribute.bundleName||'';this.window=attribute.windowId;
    this.executor = new ImeBackendExecutor(this, true);
  }
  readNow(): LiveSnapshot | undefined {
    if (!this.semanticEvidence || !this.alive() || !this.normal()) return undefined;
    const attribute = this.client.getEditorAttributeSync();
    if(!this.bundle||this.window===undefined||attribute.bundleName!==this.bundle||attribute.windowId!==this.window)return undefined;
    if ([inputMethodEngine.PATTERN_PASSWORD,inputMethodEngine.PATTERN_PASSWORD_NUMBER,inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK,inputMethodEngine.PATTERN_NEW_PASSWORD].includes(attribute.inputPattern)) return undefined;
    const cursor = this.client.getTextIndexAtCursorSync();
    if(cursor<0||cursor>4096)return undefined;
    const before = this.client.getForwardSync(4097);
    if(before.length!==cursor||before.length>4096)return undefined;
    const after = this.client.getBackwardSync(4097-before.length);
    if (cursor < 0 || before.length !== cursor || before.length + after.length > 4096) return undefined;
    const document = before + after; const hint = this.observation();
    let begin = hint.begin; let end = hint.end;
    const own = hint.begin === hint.end && this.settled !== undefined && this.settled.state.document === document &&
      Array.from(document.slice(0,cursor)).length === this.settled.state.selection.start;
    if (!own) this.settled = undefined;
    if (own) { begin=cursor; end=cursor; }
    if (this.writing && this.expectedCaret >= 0) { if (cursor !== this.expectedCaret && cursor !== this.expectedSelectionEnd) return undefined; begin=this.expectedCaret;end=this.expectedSelectionEnd>=0?this.expectedSelectionEnd:this.expectedCaret; }
    if (begin < 0 || end < begin || end > document.length || (cursor !== begin && cursor !== end)) return undefined;
    if (!this.writing && !own && hint.text !== undefined && hint.text !== document) return undefined;
    if (begin !== end && hint.text === undefined) return undefined;
    if ((begin > 0 && begin < document.length && this.low(document.charCodeAt(begin))) || (end > 0 && end < document.length && this.low(document.charCodeAt(end)))) return undefined;
    const evidence=this.semanticEvidence?.();
    if(!evidence || evidence.editor!==this.editor || evidence.document!==document ||
      evidence.begin!==begin || evidence.end!==end || !evidence.plainText ||
      evidence.composingRegion || !evidence.revision)return undefined;
    const stamp=evidence.revision+':'+String(begin)+':'+String(end)+':'+document;
    if(this.fingerprint && this.fingerprint!==stamp)this.version++;
    this.fingerprint=stamp;
    const snapshot:LiveSnapshot={state:{editor:this.editor,document_revision:String(this.version),selection:{start:Array.from(document.slice(0,begin)).length,end:Array.from(document.slice(0,end)).length},field:'normal',verified:evidence.plainText,composing_region:evidence.composingRegion,document},before:Array.from(document.slice(0,begin)).slice(-128).join(''),after:Array.from(document.slice(end)).slice(0,128).join('')};
    this.last=snapshot; return snapshot;
  }
  observeMetadata(begin:number,end:number,text?:string):boolean {
    if(this.writing&&this.selectionReceipt)this.selectionReceipt(begin,end);
    if(this.writing||!this.alive()||!this.normal()||!this.last)return false;
    const doc=this.last.state.document;
    const a=Array.from(doc).slice(0,this.last.state.selection.start).join('').length;
    const b=Array.from(doc).slice(0,this.last.state.selection.end).join('').length;
    if(text!==undefined ? text!==doc : (begin!==a||end!==b)){this.version++;this.settled=undefined;return true;}
    return false;
  }
  // Dedicated experimental recording owner, not the legacy transaction executor. Generic
  // API-23 hosts cannot supply preview ownership readback: leave enabled=false in that case.
  createSpeechPreedit(generation: number, session: number,
    evidence: () => SpeechPreviewEvidence | undefined, enabled: boolean = false): HarmonySpeechPreedit {
    return new HarmonySpeechPreedit(this.client, generation, session, evidence, this.alive, enabled);
  }
  async capture(): Promise<LiveSnapshot | undefined> { return this.readNow(); }
  async execute(grant: LiveGrant, claim: (snapshot: LiveSnapshot) => Promise<boolean>): Promise<LiveReceipt> {
    this.claim=claim;this.replaced='';this.expectedCaret=-1;this.expectedSelectionEnd=-1;this.writing=true;
    const scope:BackendScope={session:grant.scope.session,generation:grant.scope.generation,revision:grant.scope.revision};this.executor.bindScope(scope);
    const token:BackendToken={session:grant.token.session,transaction:grant.token.transaction,attempt:grant.token.attempt};const undo=grant.kind!=='commit';
    const deadline=systemDateTime.getUptime(systemDateTime.TimeType.STARTUP)+800;
    try {
      const result=await this.executor.execute({scope,token,expected:this.backendState(grant.expected),text:grant.text,consumeEnd:grant.consume_end,kind:grant.kind,replaceStart:undo?grant.replace.start:undefined,replaceEnd:undo?grant.replace.end:undefined,expectedInserted:undo?grant.expected_inserted:undefined,selectionAfter:grant.selection_after?.start,selectionEndAfter:grant.selection_after?.end},()=>systemDateTime.getUptime(systemDateTime.TimeType.STARTUP)>deadline);
      const evidence=this.readNow();
      // Drain callbacks queued by our own synchronous select/insert before dropping ownership.
      // An edit/focus/deadline change across this boundary is Unknown, never a repair write.
      await new Promise<void>((resolve)=>{setTimeout(resolve,0);});
      const snapshot=this.readNow();
      const verified=result==='applied'&&evidence!==undefined&&snapshot!==undefined&&JSON.stringify(evidence.state)===JSON.stringify(snapshot.state)&&systemDateTime.getUptime(systemDateTime.TimeType.STARTUP)<=deadline;
      return {outcome:verified?'applied':result==='not_applied'?'not_applied':'outcome_unknown',snapshot,replaced:this.replaced};
    } finally {this.claim=undefined;this.expectedCaret=-1;this.expectedSelectionEnd=-1;this.selectionReceipt=undefined;this.writing=false;}
  }
  onEditorThread(): boolean { return true; } // this owner is only called by the extension JS/editor domain
  async inspect(): Promise<BackendState> {const state=this.readNow();return state?this.backendState(state.state):{editor:'0',documentRevision:'0',start:0,end:0,field:'unknown',composing:false,verified:false};}
  async beginBatchEdit(): Promise<boolean> {return true;} // logical group; inputSession has no rollback batch API
  async endBatchEdit(): Promise<boolean> {return true;}
  async setComposingText(_text: string): Promise<boolean> {return false;}
  async deleteSurroundingText(_before: number,_after: number): Promise<boolean> {return false;}
  async recoveryReady(_token: BackendToken): Promise<boolean> {return false;}
  async commitText(expected: BackendState,text: string,guard:()=>boolean):Promise<BackendResult>{return this.mutate(expected,expected.start,expected.end,text,undefined,guard);}
  async undoCommit(expected:BackendState,start:number,end:number,text:string,inserted:string,guard:()=>boolean):Promise<BackendResult>{return this.mutate(expected,start,end,text,inserted,guard);}
  async dailyEdit(write:BackendWrite,guard:()=>boolean):Promise<BackendResult>{return this.mutate(write.expected,write.replaceStart!==undefined?write.replaceStart:write.expected.start,write.replaceEnd!==undefined?write.replaceEnd:write.expected.end,write.text,write.expectedInserted,guard,write.selectionAfter,write.kind==='cursor',write.selectionEndAfter,isEnglishDoubleSpaceShape(write));}
  private async mutate(expected:BackendState,start:number,end:number,text:string,inserted:string|undefined,guard:()=>boolean,selectionAfter?:number,cursorOnly:boolean=false,selectionEndAfter?:number,englishDoubleSpace:boolean=false):Promise<BackendResult>{
    const before=this.readNow();if(!before||!guard()||!this.same(this.backendState(before.state),expected))return 'not_applied';
    const chars=Array.from(before.state.document);const selected=chars.slice(start,end).join('');
    this.replaced=selected;if(inserted!==undefined&&selected!==inserted)return 'not_applied';
    // English double-space: re-validate the live document on code-point offsets before writing.
    // caret==end (collapsed expected selection), replaced span is exactly the one preceding space.
    if(englishDoubleSpace&&!englishDoubleSpaceContextOk(before.state.document,end))return 'not_applied';
    if(chars.slice(0,start).join('').length+text.length+chars.slice(end).join('').length>4096)return 'not_applied';
    if(!this.claim||!await this.claim(before))return 'not_applied';
    const latest=this.readNow();if(!latest||!this.alive()||!guard()||JSON.stringify(latest.state)!==JSON.stringify(before.state))return 'not_applied';
    const a=chars.slice(0,start).join('').length;const b=chars.slice(0,end).join('').length;
    if(cursorOnly){
      if(selectionAfter===undefined||selectionAfter<0||selectionAfter>chars.length)return 'not_applied';
      const offset=chars.slice(0,selectionAfter).join('').length;this.expectedCaret=offset;
      this.client.selectByRangeSync({start:offset,end:offset});const after=this.readNow();
      const applied=after!==undefined&&after.state.document===before.state.document&&after.state.selection.start===selectionAfter&&after.state.selection.end===selectionAfter;
      if(applied)this.settled=after;return applied?'applied':'outcome_unknown';
    }
    if(inserted!==undefined)this.client.selectByRangeSync({start:a,end:b});
    if(!this.alive()||!guard())return 'outcome_unknown';
    this.expectedCaret=a+text.length;
    this.client.insertTextSync(text);
    const expectedText=chars.slice(0,start).join('')+text+chars.slice(end).join('');
    const caret=selectionAfter===undefined?start+Array.from(text).length:selectionAfter;
    const selectionEnd=selectionEndAfter===undefined?caret:selectionEndAfter;
    if(selectionAfter!==undefined){
      if(caret<0||selectionEnd<caret||selectionEnd>Array.from(expectedText).length||!this.alive()||!guard())return 'outcome_unknown';
      const offset=Array.from(expectedText).slice(0,caret).join('').length;this.expectedCaret=offset;
      const endOffset=Array.from(expectedText).slice(0,selectionEnd).join('').length;
      if(selectionEnd!==caret){if(!await this.waitSelection(offset,endOffset)||!guard()||!this.alive())return 'outcome_unknown';this.expectedSelectionEnd=endOffset;}
      else this.client.selectByRangeSync({start:offset,end:offset});
    }
    const after=this.readNow();
    const applied=after!==undefined&&after.state.document===expectedText&&after.state.selection.start===caret&&after.state.selection.end===selectionEnd;
    if(applied)this.settled=after;
    return applied?'applied':'outcome_unknown';
  }
  async backspace():Promise<void>{if(!this.readNow())return;const hint=this.observation();if(hint.begin!==hint.end)this.client.insertTextSync('');else this.client.deleteForwardSync(1);}
  private backendState(state:LiveState):BackendState{return {editor:state.editor,documentRevision:state.document_revision,start:state.selection.start,end:state.selection.end,field:state.field,composing:state.composing_region,verified:state.verified};}
  private same(a:BackendState,b:BackendState):boolean{return JSON.stringify(a)===JSON.stringify(b);}
  private low(c:number):boolean{return c>=0xdc00&&c<=0xdfff;}
}

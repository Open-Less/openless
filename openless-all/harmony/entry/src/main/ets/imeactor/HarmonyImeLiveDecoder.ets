import { InputMethodExtensionContext } from '@kit.IMEKit';
import { initializeRime, rimeRequest } from '../inputmethod/RimeClient';
import { HarmonyContactNames } from './HarmonyContactNames';
import { NativeRowEvidence } from './ImeLiveController';
import { contactCompletions } from './ImeLocalContacts';
class DecodeJob {
  raw: string;
  resolve: (rows: string[]) => void;
  incremental:boolean;
  evidence:(NativeRowEvidence|null)[];
  constructor(raw: string, resolve: (rows: string[]) => void, incremental:boolean, evidence:(NativeRowEvidence|null)[]) {this.raw=raw;this.resolve=resolve;this.incremental=incremental;this.evidence=evidence;}
}
export class HarmonyImeLiveDecoder {
  private pending?: DecodeJob;
  private running: boolean = false;
  private closed: boolean = false;
  private session: string = '';
  private previous: string = '';
  private optional?: HarmonyImeLiveDecoder;
  private context: InputMethodExtensionContext;
  private pinyin: boolean;
  private hints: Map<string,string> = new Map<string,string>();
  label(raw:string,text:string):string { const code=this.hints.get(raw+'|'+text);return this.isWubi&&code?text+' '+code:text; }
  private scheme: string;
  private isWubi: boolean;
  constructor(context: InputMethodExtensionContext, pinyin: boolean = true, scheme: string = 'full') {this.context=context;this.pinyin=pinyin;this.scheme=scheme;this.isWubi=scheme==='wubi86'||scheme==='wubi98';}
  decode(raw: string, incremental:boolean=false, evidence:(NativeRowEvidence|null)[]=[]): Promise<string[]> {
    if(!this.pinyin||this.closed||!/^[a-z'][a-z']{0,127}$/.test(raw)||(this.isWubi&&!/^[a-z]{1,4}$/.test(raw)))return Promise.resolve([]);
    if(!incremental){
      if(!this.optional)this.optional=new HarmonyImeLiveDecoder(this.context,this.pinyin,this.scheme);
      return this.optional.submit(raw,false,evidence);
    }
    return this.submit(raw,incremental,evidence);
  }
  private submit(raw:string,incremental:boolean,evidence:(NativeRowEvidence|null)[]):Promise<string[]>{
    return new Promise<string[]>((resolve:(rows:string[])=>void)=>{
      this.pending?.resolve([]);this.pending=new DecodeJob(raw,resolve,incremental,evidence);this.run();
    });
  }
  async predict(before:string):Promise<string[]>{
    if(this.closed||!before)return [];
    try{await initializeRime(this.context.filesDir,this.context.resourceManager,'rime-user',this.context.cacheDir);if(this.closed)return [];const result=await rimeRequest('predict','',Array.from(before).slice(-8).join(''));return result.candidates.filter((text:string)=>text.length>0).slice(0,16);}catch(_){return [];}
  }
  private async run():Promise<void>{
    if(this.running)return;this.running=true;
    try{while(this.pending&&!this.closed){const job=this.pending;this.pending=undefined;
      try{
        await initializeRime(this.context.filesDir,this.context.resourceManager,'rime-user',this.context.cacheDir);
        if(!this.session)this.session=(await rimeRequest(this.isWubi?'create_wubi':'create_exact','',this.isWubi?this.scheme:'')).session;
        const append=job.incremental&&this.previous.length>0&&job.raw.length>this.previous.length&&job.raw.startsWith(this.previous);
        const initial=this.closed||this.pending?undefined:await rimeRequest(append?'decode_append':'decode_batch',this.session,append?this.previous+'\n'+job.raw:job.raw);
        this.previous='';
        const valid:string[]=[];
        const codes:Map<string,string>=new Map<string,string>();
        const facts:Map<string,NativeRowEvidence>=new Map<string,NativeRowEvidence>();
        if(initial&&!this.closed&&!this.pending&&initial.session===this.session&&initial.input===job.raw&&!initial.commit){
          const rows=initial.structuredCandidates||[];
          for(let index=0;index<Math.min(rows.length,16);index++){
          const row=rows[index];
          // Identity includes rank: same text at a different span can never borrow coverage.
          if(row.index===index&&row.identity===this.session+':'+initial.revision+':'+index&&row.source&&row.revision===initial.revision&&row.fullConsumption&&row.consumeStart===0&&row.consumeEnd===job.raw.length&&row.text){
            valid.push(row.text);if(!facts.has(row.text))facts.set(row.text,{rank:index,consume_start:0,consume_end:job.raw.length});if(this.isWubi)codes.set(job.raw+'|'+row.text,row.comment||'〔'+job.raw+'〕');
          }
        }
        }
        this.hints=codes;
        if(job.incremental&&initial&&initial.input===job.raw&&!initial.commit)this.previous=job.raw;
        const completed=contactCompletions(job.raw,valid,HarmonyContactNames.names(this.context));
        completed.forEach((text:string)=>job.evidence.push(facts.get(text)||null));job.resolve(completed);
      }catch(_){this.previous='';const session=this.session;this.session='';if(session)await rimeRequest('destroy',session).catch(()=>{});job.resolve([]);}
    }}finally{this.running=false;if(this.closed&&this.session){const session=this.session;this.session='';rimeRequest('destroy',session).catch(()=>{});}if(this.pending&&!this.closed)this.run();}
  }
  close():void{this.closed=true;this.optional?.close();this.pending?.resolve([]);this.pending=undefined;if(!this.running&&this.session){const session=this.session;this.session='';rimeRequest('destroy',session).catch(()=>{});}}
}

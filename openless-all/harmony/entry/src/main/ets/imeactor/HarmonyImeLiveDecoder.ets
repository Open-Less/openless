import { InputMethodExtensionContext } from '@kit.IMEKit';
import { initializeRime, rimeRequest, rimeSessionGeneration, RimeState } from '../inputmethod/RimeClient';
import { HarmonyContactNames } from './HarmonyContactNames';
import { contactCompletions } from './ImeLocalContacts';
class DecodeJob {
  raw: string;
  resolve: (rows: string[]) => void;
  constructor(raw: string, resolve: (rows: string[]) => void) {this.raw=raw;this.resolve=resolve;}
}
export class HarmonyImeLiveDecoder {
  private pending?: DecodeJob;
  private running: boolean = false;
  private closed: boolean = false;
  private session: string = '';
  private sessionGeneration: number = -1;
  private context: InputMethodExtensionContext;
  private pinyin: boolean;
  private hints: Map<string,string> = new Map<string,string>();
  label(raw:string,text:string):string { const code=this.hints.get(raw+'|'+text);return this.isWubi&&code?text+' '+code:text; }
  private scheme: string;
  private isWubi: boolean;
  constructor(context: InputMethodExtensionContext, pinyin: boolean = true, scheme: string = 'full') {this.context=context;this.pinyin=pinyin;this.scheme=scheme;this.isWubi=scheme==='wubi86'||scheme==='wubi98';}
  decode(raw: string): Promise<string[]> {
    if(!this.pinyin||this.closed||!/^[a-z'][a-z']{0,127}$/.test(raw)||(this.isWubi&&!/^[a-z]{1,4}$/.test(raw)))return Promise.resolve([]);
    return new Promise<string[]>((resolve:(rows:string[])=>void)=>{
      this.pending?.resolve([]);this.pending=new DecodeJob(raw,resolve);this.run();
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
        const generation=rimeSessionGeneration();
        if(this.session&&this.sessionGeneration!==generation){
          const stale=this.session;this.session='';this.sessionGeneration=-1;
          await rimeRequest('destroy',stale).catch(()=>{});
        }
        if(!this.session){
          this.session=(await rimeRequest(this.isWubi?'create_wubi':'create_exact','',this.isWubi?this.scheme:'')).session;
          this.sessionGeneration=rimeSessionGeneration();
        }
        const initial=await this.replay(job.raw);
        const valid:string[]=[];
        const codes:Map<string,string>=new Map<string,string>();
        if(initial)for(let i=0;i<Math.min(initial.candidates.length,16);i++){
          const fresh=await this.replay(job.raw);if(!fresh)break;
          const label=initial.candidates[i];if(fresh.candidates[i]!==label)continue;
          let chosen=await rimeRequest('select_absolute',this.session,String(i)+'@'+String(fresh.revision));
          const segmented=chosen.commit.length===0&&chosen.input.length>0;
          if(segmented)chosen=await rimeRequest('confirm',this.session,'');
          const committed=chosen.commit;
          if(committed.length>0&&chosen.input.length===0&&(!segmented||/^[\u3400-\u9fff]+$/.test(committed))){
            if(!valid.includes(committed))valid.push(committed);
            if(this.isWubi)codes.set(job.raw+'|'+committed,initial.comments?.[i]||'〔'+job.raw+'〕');
          }
        }
        this.hints=codes;job.resolve(contactCompletions(job.raw,valid,HarmonyContactNames.names(this.context)));
      }catch(_){const session=this.session;this.session='';this.sessionGeneration=-1;if(session)await rimeRequest('destroy',session).catch(()=>{});job.resolve([]);}
    }}finally{this.running=false;if(this.closed&&this.session){const session=this.session;this.session='';this.sessionGeneration=-1;rimeRequest('destroy',session).catch(()=>{});}if(this.pending&&!this.closed)this.run();}
  }
  private async replay(raw:string):Promise<RimeState|undefined>{
    await rimeRequest('clear',this.session);
    for(let i=0;i<raw.length;i++){if(this.closed||this.pending)return undefined;if((await rimeRequest('key',this.session,String(raw.charCodeAt(i)))).commit)return undefined;}
    return rimeRequest('candidates',this.session);
  }
  close():void{this.closed=true;this.pending?.resolve([]);this.pending=undefined;if(!this.running&&this.session){const session=this.session;this.session='';this.sessionGeneration=-1;rimeRequest('destroy',session).catch(()=>{});}}
}

// Native-only mobile speech coordinator. Renderer receives text, never editor grants.
export interface SpeechWord { start:number; end:number; original:string; alternatives:string[]; }
export interface SpeechFrame { timed_out?:boolean; words?:SpeechWord[]; ok:boolean; frame?:string; revision:string; text:string; target:string; settled:boolean; revoked:boolean; suggestion?:string; handle?:string; }
interface SpeechOuter { ok:boolean; value:SpeechFrame; }
export class ImeSpeechDraft {
  private handle:string='';
  private timer:number=-1;
  private closed:boolean=false;
  private polling:boolean=false;
  private bound:boolean=false;
  private rendered:number=0;
  private finalStarted:boolean=false;
  private settled:((frame:SpeechFrame)=>void)|undefined=undefined;
  private native:(op:string,handle:string,payload:string)=>Promise<string>;
  private invoke:(op:string,payload:string)=>Promise<string>;
  private render:(frame:SpeechFrame)=>void;
  constructor(native:(op:string,handle:string,payload:string)=>Promise<string>,
    invoke:(op:string,payload:string)=>Promise<string>,render:(frame:SpeechFrame)=>void) {
    this.native=native;this.invoke=invoke;this.render=render;
  }
  private async outer(op:string,payload:string):Promise<SpeechFrame> {
    const reply:SpeechOuter=JSON.parse(await this.invoke(op,payload));
    if(!reply.ok||!reply.value.ok)throw Error('speech native failed');
    return reply.value;
  }
  private async call(op:string,payload:string='{}'):Promise<SpeechFrame> {
    const reply:SpeechFrame=JSON.parse(await this.native(op,this.handle,payload));
    if(!reply.ok)throw Error('speech owner failed');return reply;
  }
  private paint(frame:SpeechFrame):void {
    if(this.closed)return;
    const sequence=Number(frame.frame||'0');
    if(sequence<=this.rendered)return;
    this.rendered=sequence;
    if(frame.settled)clearInterval(this.timer); // Late provider completion paints directly.
    this.render(frame);
    if(frame.settled&&this.settled){const done=this.settled;this.settled=undefined;done(frame);}
  }
  async start(generation:number):Promise<void> {
    const reply=await this.outer('ime_speech_create',JSON.stringify({generation}));
    this.handle=reply.handle||'';
    if(this.closed){await this.call('speech_destroy');return;}
    if(!this.handle)throw Error('speech owner unavailable');
    this.timer=setInterval(()=>{this.poll();},40);
  }
  async stopCapture():Promise<void> { if(!this.closed&&this.handle)await this.call('speech_stop'); }
  async bind(session:string):Promise<void> {
    await this.call('speech_bind',JSON.stringify({session}));
    if(this.closed)return;
    this.bound=true;
  }
  private async poll():Promise<void> {
    if(this.closed||this.polling)return;
    this.polling=true;
    try{this.paint(this.bound ? await this.outer('ime_speech_poll',JSON.stringify({handle:this.handle})) : await this.call('speech_poll'));}
    catch(_){ /* Keep last keyboard preview; native stop/final still recovers nonstreaming ASR. */ }
    finally{this.polling=false;}
  }
  async chooseWord(revision:string,word:number,alternative:number):Promise<void>{if(this.closed)return;this.paint(await this.call('speech_nbest_choose',JSON.stringify({revision,word,alternative,preview_only:true})));}
  async finalText(text:string,words:SpeechWord[]=[]):Promise<SpeechFrame> {
    if(this.closed||this.finalStarted)throw Error('speech already finalized');
    this.finalStarted=true;
    const frame=await this.call('speech_final',JSON.stringify({text:text.length<=4096?text:'',words}));
    if(this.closed)throw Error('speech closed during final ASR');
    this.paint(frame);
    if(frame.settled)return frame;
    const result=new Promise<SpeechFrame>((resolve)=>{this.settled=resolve;});
    // Do not await provider on the owner queue. Core's monotonic timeout continues polling;
    // late output is only a suggestion and can never trigger editor insertion.
    this.outer('ime_speech_polish',JSON.stringify({handle:this.handle}))
      .then((value:SpeechFrame)=>{this.paint(value);}).catch(()=>{});
    return result;
  }
  revoke():void {if(!this.closed&&this.handle)this.call('speech_revoke').then((v:SpeechFrame)=>{this.paint(v);}).catch(()=>{});}
  close():void {
    if(this.closed)return;this.closed=true;clearInterval(this.timer);
    if(this.settled){const done=this.settled;this.settled=undefined;done({ok:true,revision:'0',text:'',target:'',settled:true,revoked:true});}
    if(this.handle)this.call('speech_destroy').catch(()=>{});
  }
}

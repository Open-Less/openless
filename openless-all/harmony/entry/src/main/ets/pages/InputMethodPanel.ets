import { inputMethod } from '@kit.IMEKit';
import { systemDateTime } from '@kit.BasicServicesKit';
import { CandidateToken } from '../inputmethod/CandidateLease';
import { imeStorage, inputSession } from '../inputmethod/InputSession';
import { panelLayout } from '../inputmethod/PanelLayout';
import { LiveLetter, LiveRow, LivePoint, LiveProConfig, LiveStudio, LiveSnippet } from '../imeactor/ImeLiveController';
import { SpeechWord } from '../imeactor/ImeSpeechDraft';
import { ImePhraseCatalog } from '../imeactor/ImePhraseCatalog';
import { KAOMOJI, KaomojiCategory, kaomojiValues } from '../inputmethod/Kaomoji';
import { SymbolGesture, letterSymbol, digitSymbol, symbolRows, localizedSymbol, liveSymbolHint } from '../inputmethod/SymbolGesture';
import { LetterGestureMode } from '../inputmethod/LetterGestureMode';
import { ClipboardEntry } from '../inputmethod/ClipboardHistory';

interface InkDisplay { x:number; y:number; time:number; tick:number; width:number; }

const BACKGROUND: Resource = $r('app.color.ime_panel_background');
const KEY: Resource = $r('app.color.ime_key_background');
const FUNCTION_KEY: Resource = $r('app.color.ime_function_background');
const INK: Resource = $r('app.color.ime_foreground');
const MUTED: Resource = $r('app.color.ime_secondary');
const ACCENT: Resource = $r('app.color.ime_accent');
const KEY_SHADOW: Resource = $r('app.color.ime_key_shadow');

@Entry(imeStorage)
@Component
struct InputMethodPanel {
  @LocalStorageLink('actorActive') @Watch('resetActorTouch') actorActive: boolean = false;
  @LocalStorageLink('actorBlocked') actorBlocked: boolean = false;
  @LocalStorageLink('privacyRestricted') privacyRestricted:boolean=true;
  private confirmAi(operation:string):void{if(this.privacyRestricted||!this.actorActive||this.actorBlocked)return;AlertDialog.show({title:'发送至已配置 AI provider？',message:'仅发送当前选区或键盘草稿（最多1024字），不发送字段全文。生成只预览，须另行插入或替换。',primaryButton:{value:'取消',action:()=>{}},secondaryButton:{value:'生成预览',action:()=>{inputSession.actorAiGenerate(operation);}}});}
  @LocalStorageLink('actorEnabled') actorEnabled: boolean = false;
  @LocalStorageLink('actorLearning') actorLearning: boolean = false;
  @LocalStorageLink('actorCalibration') actorCalibration: boolean = false;
  @LocalStorageLink('actorGlide') actorGlide: boolean = false;
  @LocalStorageLink('letterGestureMode') @Watch('cancelLetterPointer') letterMode:string=LetterGestureMode.NormalTap;
  private letterConsumed:boolean=false;
  private letterStartX:number=0;
  private letterStartY:number=0;
  private letterCursor:number=0;
  private cancelLetterPointer():void{this.cancelSymbol(this.actorTouchId);this.resetActorTouch();this.letterConsumed=true;if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();}this.inkDrawing=false;this.drawInk();}
  @State private actorLeftHand:boolean=false;
  @State private actorFont:string='HarmonyOS Sans';
  private localFonts():string[]{try{const installed=this.getUIContext().getFont().getSystemFontList();return ['HarmonyOS Sans'].concat(installed.filter((name:string)=>name!=='HarmonyOS Sans'&&/sans|serif|mono/i.test(name)&&!/emoji|symbol|music|math/i.test(name)).slice(0,3));}catch(_){return ['HarmonyOS Sans'];}}
  private presentationChanged():void{this.cancelLetterPointer();this.cancelSymbol(this.actorTouchId);this.glidePoints=[];this.glideOverflow=false;this.popupId='';this.popupText='';}
  @State private phraseQuery:string='';
  @State private phrasePrevious:string='';
  @State private phraseTrigger:string='';
  @State private phraseCategory:string='';
  @State private phraseBody:string='';
  @State private phrasePinned:boolean=false;
  private phraseRows():LiveSnippet[]{return ImePhraseCatalog.filter(this.proConfig().snippets||[],this.phraseQuery);}
  private resetPhrase():void{this.phrasePrevious='';this.phraseTrigger='';this.phraseCategory='';this.phraseBody='';this.phrasePinned=false;}
  private editPhrase(row:LiveSnippet):void{this.phrasePrevious=row.trigger;this.phraseTrigger=row.trigger;this.phraseCategory=row.category||'';this.phraseBody=row.template;this.phrasePinned=row.pinned===true;}
  private savePhrase():void{if(inputSession.saveActorSnippet(this.phrasePrevious,{trigger:this.phraseTrigger,template:this.phraseBody,category:this.phraseCategory,pinned:this.phrasePinned}))this.resetPhrase();}
  @LocalStorageLink('actorPro') actorPro: string = '{}';
  private proConfig():LiveProConfig{try{return JSON.parse(this.actorPro) as LiveProConfig;}catch(_){return {};}}
  private proScheme():string{const values:string[]=['full','flypy','natural','microsoft','sogou','wubi86','wubi98','abc','pyjj','ziguang'];const names:string[]=['全拼','小鹤双拼','自然码','微软双拼（ing=;）','搜狗双拼（ing=;）','五笔86（四码后显式选择）','五笔98（四码后显式选择）','智能 ABC 双拼','拼音加加双拼','紫光双拼（ing=;）'];return names[Math.max(0,values.indexOf(this.proConfig().scheme||'full'))];}
  @LocalStorageLink('actorRows') actorRows: LiveRow[] = [];
  @LocalStorageLink('actorStudio') @Watch('studioChanged') actorStudio:LiveStudio={raw:'',source:'zh',target:'en',preview:'',status:'',ink:[]};
  private inkContext:CanvasRenderingContext2D=new CanvasRenderingContext2D(new RenderingContextSettings(true));
  private inkWidth:number=1;private inkHeight:number=1;private inkDrawing:boolean=false;private inkStrokes:LivePoint[][]=[];
  private inkNow():number{return systemDateTime.getUptime(systemDateTime.TimeType.STARTUP);}
  private inkDisplay:InkDisplay[][]=[];
  private inkFadeTimer:number=-1;
  private inkVisible:boolean=true;
  private inkHardwarePressure:boolean=false;
  aboutToAppear():void{this.inkVisible=true;}
  @LocalStorageLink('inkWidth') inkThickness:number=3;
  @LocalStorageLink('inkColor') inkColor:number=0;
  @LocalStorageLink('inkFade') inkFade:boolean=true;
  private studioChanged():void{if(!this.inkDrawing&&JSON.stringify(this.inkStrokes)!==JSON.stringify(this.actorStudio.ink)){this.inkStrokes=this.actorStudio.ink.map((s:LivePoint[])=>s.map((p:LivePoint):LivePoint=>({x:p.x,y:p.y})));const now=this.inkNow();this.inkDisplay=this.inkStrokes.map((s:LivePoint[])=>s.map((p:LivePoint):InkDisplay=>({x:p.x,y:p.y,time:now,tick:0,width:this.inkThickness})));this.drawInk();}}
  private drawInk():void{
    clearTimeout(this.inkFadeTimer);if(!this.inkVisible)return;const c=this.inkContext;c.globalAlpha=1;c.clearRect(0,0,this.inkWidth,this.inkHeight);if(this.utility!==0||this.letterMode!==LetterGestureMode.OverlayHandwriting){c.strokeStyle='#bbbbbb';c.lineWidth=1;c.beginPath();c.moveTo(this.inkWidth/2,0);c.lineTo(this.inkWidth/2,this.inkHeight);c.moveTo(0,this.inkHeight/2);c.lineTo(this.inkWidth,this.inkHeight/2);c.stroke();}c.strokeStyle=['#2865ba','#252525','#a33b36'][Math.max(0,Math.min(2,this.inkColor))];c.lineCap='round';c.lineJoin='round';let animate=false;const now=this.inkNow();
    for(let index=0;index<this.inkDisplay.length;index++){const s=this.inkDisplay[index];if(!s.length)continue;const age=now-s[s.length-1].time;const active=this.inkDrawing&&index===this.inkDisplay.length-1;c.globalAlpha=this.inkFade&&!active?Math.max(0.33,1-Math.max(0,age-700)/900):1;if(this.inkFade&&!active&&age<1300)animate=true;
      if(s.length===1){c.beginPath();c.lineWidth=s[0].width;c.moveTo(s[0].x*this.inkWidth,s[0].y*this.inkHeight);c.lineTo(s[0].x*this.inkWidth+0.1,s[0].y*this.inkHeight+0.1);c.stroke();}
      for(let i=1;i<s.length;i++){c.beginPath();c.lineWidth=(s[i-1].width+s[i].width)/2;c.moveTo(s[i-1].x*this.inkWidth,s[i-1].y*this.inkHeight);c.lineTo(s[i].x*this.inkWidth,s[i].y*this.inkHeight);c.stroke();}
    }c.globalAlpha=1;if(animate)this.inkFadeTimer=setTimeout(()=>{this.drawInk();},32);
  }
  aboutToDisappear():void{this.inkVisible=false;clearTimeout(this.inkFadeTimer);this.cancelSymbol(this.actorTouchId);this.actorTouch=undefined;this.actorTouchId='';this.glidePoints=[];this.letterConsumed=true;if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();}this.inkDrawing=false;}
  private inkTouch(event:TouchEvent):void{
    if(this.actorBlocked||!this.actorActive||this.password||!this.editorVerified)return;
    if(event.touches.length>1){if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();this.inkDrawing=false;this.drawInk();}return;}
    const point=event.touches[0]||event.changedTouches[0];
    if(point&&(!Number.isFinite(point.x)||!Number.isFinite(point.y))){if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();this.inkDrawing=false;this.drawInk();}return;}
    if(event.type===TouchType.Down){if(this.inkStrokes.length>=32||this.inkStrokes.reduce((n:number,s:LivePoint[])=>n+s.length,0)>=4096)return;this.inkHardwarePressure=false;this.inkDrawing=true;this.inkStrokes.push([]);this.inkDisplay.push([]);}
    if(this.inkDrawing&&point&&(event.type===TouchType.Down||event.type===TouchType.Move||event.type===TouchType.Up)){const s=this.inkStrokes[this.inkStrokes.length-1];if(s.length<256&&this.inkStrokes.reduce((n:number,s:LivePoint[])=>n+s.length,0)<4096){const x=Math.max(0,Math.min(1,point.x/this.inkWidth));const y=Math.max(0,Math.min(1,point.y/this.inkHeight));const d=this.inkDisplay[this.inkDisplay.length-1];const last=d.length?d[d.length-1]:undefined;const now=this.inkNow();const dt=last&&event.timestamp>last.tick&&last.tick>0?(event.timestamp-last.tick)/1000000:last?now-last.time:0;const speed=last&&dt>0?Math.sqrt(Math.pow((x-last.x)*this.inkWidth,2)+Math.pow((y-last.y)*this.inkHeight,2))/dt:0;const pressure=event.pressure;const hardware=event.sourceTool===SourceTool.Pen&&Number.isFinite(pressure)&&pressure>0&&pressure<=1;if(hardware&&pressure<1)this.inkHardwarePressure=true;const factor=hardware&&this.inkHardwarePressure?0.45+pressure*1.1:Math.max(0.45,Math.min(1.2,1.2/(1+speed*0.55)));const target=this.inkThickness*factor;s.push({x,y});d.push({x,y,time:now,tick:event.timestamp,width:last?last.width*0.65+target*0.35:target});}this.drawInk();}
    if(event.type===TouchType.Up&&this.inkDrawing){this.inkDrawing=false;inputSession.actorHandwriting(this.inkStrokes);this.drawInk();}
    if(event.type===TouchType.Cancel&&this.inkDrawing){this.inkDrawing=false;this.inkStrokes.pop();this.inkDisplay.pop();this.drawInk();}
  }
  private actorCursorSteps: number = 0;
  private actorCandidateActions(row:LiveRow):void{
    if(!/^[1-9][0-9]*$/.test(row.id)||this.actorBlocked)return;
    ActionSheet.show({title:row.text,message:'仅当前实验会话；个性化关闭时不可用',sheets:[
      {title:'屏蔽此候选',action:()=>{inputSession.actorCandidateAction(row,'block');}},
      {title:'临时降权',action:()=>{inputSession.actorCandidateAction(row,'lower');}},
      {title:'本会话置顶',action:()=>{inputSession.actorCandidateAction(row,'pin');}},
      {title:'取消置顶',action:()=>{inputSession.actorCandidateAction(row,'unpin');}}
    ]});
  }
  private actorTouch?: LivePoint;
  private keyAreas:Map<string,Area>=new Map<string,Area>();
  private letterBounds:LiveLetter[]=[];
  private measuredLetters():LiveLetter[]{
    if(this.letterBounds.length||this.keyAreas.size!==26)return this.letterBounds;
    let x0=Infinity,y0=Infinity,x1=-Infinity,y1=-Infinity;
    this.keyAreas.forEach((a:Area)=>{
      const x=Number(a.globalPosition.x),y=Number(a.globalPosition.y);
      x0=Math.min(x0,x);y0=Math.min(y0,y);x1=Math.max(x1,x+Number(a.width));y1=Math.max(y1,y+Number(a.height));
    });
    if(!(x1>x0&&y1>y0))return [];
    const sx=10/(x1-x0),sy=3/(y1-y0);
    this.keyAreas.forEach((a:Area,k:string)=>{
      const x=(Number(a.globalPosition.x)-x0)*sx,y=(Number(a.globalPosition.y)-y0)*sy;
      const w=Number(a.width)*sx,h=Number(a.height)*sy;
      this.letterBounds.push({letter:k.charCodeAt(0),min:[x,y],max:[x+w,y+h],center:[x+w/2,y+h/2],cluster:0});
    });
    return this.letterBounds;
  }
  private actorTouchId: string = '';
  private glidePoints: LivePoint[] = [];
  private glideOverflow: boolean = false;
  @LocalStorageLink('connected') connected: boolean = false;
  @LocalStorageLink('status') status: string = '等待输入框';
  @LocalStorageLink('enterLabel') enterLabel: string = '换行';
  @LocalStorageLink('chinese') chinese: boolean = true;
  @LocalStorageLink('preedit') @Watch('resetCandidateScroll') preedit: string = '';
  @LocalStorageLink('candidates') candidates: CandidateToken[] = [];
  @LocalStorageLink('candidatesLoading') candidatesLoading: boolean = false;
  @LocalStorageLink('toolbarActions') toolbarActions: string[] = ['layout', 'emoji', 'voice', 'settings'];
  @LocalStorageLink('keyFontSize') keyFontSize: number = 22;
  @LocalStorageLink('swipeSymbols') swipeSymbols: boolean = true;
  @LocalStorageLink('keySound') keySound: boolean = false;
  @LocalStorageLink('keyPopup') keyPopup: boolean = true;
  @LocalStorageLink('doubleSpace') doubleSpace: boolean = false;
  @LocalStorageLink('shiftLock') shiftLock: boolean = false;
  @LocalStorageLink('autoSpaceLetters') autoSpaceLetters: boolean = false;
  @LocalStorageLink('autoSpaceDigits') autoSpaceDigits: boolean = false;
  @LocalStorageLink('preeditCandidates') preeditCandidates: boolean = false;
  @LocalStorageLink('candidateSize') candidateSize: number = 1;
  @LocalStorageLink('draftCursor') draftCursor: number = -1;
  @LocalStorageLink('kaomojiRecent') kaomojiRecent: string[] = [];
  @State kaomojiCategory: string = '开心';
  @State popupId: string = '';
  @State popupText: string = '';
  @LocalStorageLink('clipboardItems') clipboardItems: ClipboardEntry[] = [];
  @LocalStorageLink('clipboardStatus') clipboardStatus: string = '';
  @LocalStorageLink('clipboardAutoRead') clipboardAutoRead: boolean = false;
  @LocalStorageLink('cloudEnabled') cloudEnabled: boolean = false;
  @LocalStorageLink('symbolFeedback') symbolFeedback: string = '';
  @LocalStorageLink('dictionaryStatus') dictionaryStatus: string = '公共词库：自动更新';
  @LocalStorageLink('dictionaryAuto') dictionaryAuto: boolean = true;
  @LocalStorageLink('rimeReady') rimeReady: boolean = false;
  @LocalStorageLink('page') page: number = 0;
  @LocalStorageLink('hasNext') hasNext: boolean = false;
  @LocalStorageLink('password') password: boolean = false;
  @LocalStorageLink('editorVerified') editorVerified: boolean = false;
  @LocalStorageLink('mainInputMode') @Watch('cancelLetterPointer') mainInputMode:string='text';
  @LocalStorageLink('voicePhase') voicePhase: string = 'idle';
  @LocalStorageLink('voiceHolding') voiceHolding: boolean = false;
  @LocalStorageLink('voiceText') voiceText: string = '';
  @LocalStorageLink('speechSuggestion') speechSuggestion: string = '';
  @LocalStorageLink('speechWords') speechWords:SpeechWord[]=[];
  @LocalStorageLink('speechWordRevision') speechWordRevision:string='';
  @LocalStorageLink('speechDraftEnabled') speechDraftEnabled: boolean = false;
  @LocalStorageLink('voiceLevel') voiceLevel: number = 0;
  @LocalStorageLink('pendingCommit') pendingCommit: boolean = false;
  @LocalStorageLink('writeInFlight') writeInFlight: boolean = false;
  @LocalStorageLink('commitNeedsConfirmation') commitNeedsConfirmation: boolean = false;
  @LocalStorageLink('keyboardLayout') @Watch('presentationChanged') keyboardLayout: string = 'standard';
  @LocalStorageLink('keyHeight') keyHeight: number = 52;
  @LocalStorageLink('keyWidth') keyWidth: number = 52;
  @LocalStorageLink('keyboardWidth') @Watch('presentationChanged') keyboardWidth: number = 574;
  @LocalStorageLink('showNumberRow') showNumberRow: boolean = true;
  @LocalStorageLink('numberRowEnabled') numberRowEnabled:boolean=true;
  @LocalStorageLink('secondaryPreview') secondaryPreview:boolean=true;
  @LocalStorageLink('holdDelay') holdDelay:number=350;
  @LocalStorageLink('swipeDistance') swipeTravel:number=26;
  private deleteX: number = 0;
  private deleteY: number = 0;
  private deleteSliding: boolean = false;
  private deleteRepeated: boolean = false;
  private deleteSteps: number = -1;
  private deleteRecall: boolean = false;
  private deleteClearing:boolean=false;
  private deleteTouch(event: TouchEvent): void {
    if(!this.actorEnabled)return;
    if(event.type===TouchType.Down&&event.touches.length===1){this.deleteX=event.touches[0].x;this.deleteY=event.touches[0].y;this.deleteSliding=false;this.deleteRepeated=false;this.deleteSteps=-1;this.deleteRecall=false;this.deleteClearing=false;}
    if(event.type===TouchType.Move&&event.touches.length===1&&!this.deleteRepeated){
      const dx=event.touches[0].x-this.deleteX;const dy=event.touches[0].y-this.deleteY;
      if(!this.deleteSliding&&-dy>48&&Math.abs(dy)>Math.abs(dx)*1.3)this.deleteClearing=true;
      if(!this.deleteClearing&&!this.deleteSliding&&-dx>38&&Math.abs(dx)>Math.abs(dy)*1.3)this.deleteSliding=true;
      if(this.deleteSliding){const steps=dy>48?0:Math.max(0,Math.min(128,Math.trunc((-dx-24)/20)));this.deleteRecall=dy>48;if(steps!==this.deleteSteps){this.deleteSteps=steps;inputSession.actorDeleteGesture(steps,false,this.deleteRecall);}}
    }
    if(event.type===TouchType.Up&&!this.deleteSliding&&!this.deleteRepeated){const point=event.changedTouches[0]||event.touches[0];if(point&&this.deleteY-point.y>48&&this.deleteY-point.y>Math.abs(point.x-this.deleteX)*1.3){this.deleteClearing=true;inputSession.actorClearField();}}
    if(event.type===TouchType.Cancel)this.deleteClearing=false;
    if((event.type===TouchType.Up||event.type===TouchType.Cancel)&&this.deleteSliding)inputSession.actorDeleteGesture(Math.max(0,this.deleteSteps),true,this.deleteRecall);
  }
  private deleteClick(repeat: boolean = false): void {
    if(this.actorEnabled&&(this.deleteSliding||this.deleteClearing))return;
    if(repeat)this.deleteRepeated=true;
    inputSession.backspace();
  }
  @State uppercase: boolean = false;
  @State capsLock: boolean = false;
  @State @Watch('refreshSymbolLayouts') layer: number = 0;
  @LocalStorageLink('symbolResetRevision') @Watch('refreshSymbolLayouts') symbolResetRevision:number=0;
  @State sidebarSymbols:string[]=['，','。','？','！','、','；','：','…'];
  @State pageSymbols:string[]=['，','。','？','！','、','；','：','…'];
  private symbolHolding:boolean=false;
  private pendingSidebar:string[]=[];
  private pendingPage:string[]=[];
  private acceptSymbols(channel:string,symbols:string[]):void{if(this.symbolHolding){if(channel==='sidebar')this.pendingSidebar=symbols;else this.pendingPage=symbols;return;}if(channel==='sidebar')this.sidebarSymbols=symbols;else this.pageSymbols=symbols;}
  private symbolTouch(event:TouchEvent):void{if(event.type===TouchType.Down)this.symbolHolding=true;else if(event.type===TouchType.Up||event.type===TouchType.Cancel){this.symbolHolding=false;if(this.pendingSidebar.length){this.sidebarSymbols=this.pendingSidebar;this.pendingSidebar=[];}if(this.pendingPage.length){this.pageSymbols=this.pendingPage;this.pendingPage=[];}}}
  private refreshSymbolLayouts():void{if(this.actorActive){inputSession.actorSymbolLayout('sidebar',(symbols:string[])=>{this.acceptSymbols('sidebar',symbols);});inputSession.actorSymbolLayout('page',(symbols:string[])=>{this.acceptSymbols('page',symbols);});}}
  @State utility: number = 0;
  @State toolTab: number = 0;
  @State toolPosition: number = 0;
  @State shortcutSlot: number = 0;
  @State expanded: boolean = false;
  @State symbolPage: number = 0;
  @State previewId: string = '';
  @State previewSymbol: string = '';
  @State previewArmed: boolean = false;
  private symbolGesture: SymbolGesture = new SymbolGesture();
  private toolSwiper: SwiperController = new SwiperController();
  private candidateScroller: Scroller = new Scroller();
  private expandedScroller: Scroller = new Scroller();

  private resetActorTouch():void{this.refreshSymbolLayouts();this.popupId='';this.popupText='';this.actorTouch=undefined;this.actorTouchId='';this.glidePoints=[];this.glideOverflow=false;if(!this.actorActive){this.sidebarSymbols=['，','。','？','！','、','；','：','…'];this.pageSymbols=this.sidebarSymbols.slice();this.pendingSidebar=[];this.pendingPage=[];this.symbolHolding=false;this.inkDrawing=false;this.inkStrokes=[];this.inkDisplay=[];this.drawInk();if(this.utility===11||this.utility===12||this.utility===13||this.utility===14)this.utility=0;}}
  private resetCandidateScroll(): void {
    this.candidateScroller.scrollTo({ xOffset: 0, yOffset: 0 });
    this.expandedScroller.scrollTo({ xOffset: 0, yOffset: 0 });
  }

  @Styles
  keySurface() {
    .borderRadius(10)
    .shadow({ radius: 1.25, color: KEY_SHADOW, offsetX: 0, offsetY: 2 })
  }

  @Styles
  pressMotion() {
    .stateStyles({
      normal: { .scale({ x: 1, y: 1 }).opacity(1) },
      pressed: { .scale({ x: 0.94, y: 0.94 }).opacity(0.78) }
    })
    .animation({ duration: 90, curve: Curve.EaseOut })
  }

  private row(index: number): string[] {
    if (this.layer === 2) {
      return symbolRows(this.symbolPage, this.chinese)[index];
    }
    const letters: string[] = this.keyboardLayout === 'split' ?
      ['qwertyuiop', 'asdfgghjkl', 'zxcvvbnm'] : ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'];
    return (!this.chinese && this.uppercase ? letters[index].toUpperCase() : letters[index]).split('');
  }

  private hint(index: number, position: number): string {
    if (this.layer !== 0) return '';
    return letterSymbol(index, position, this.keyboardLayout === 'split', this.chinese);
  }

  private keyContext(): string {
    return inputSession.bindingVersion().toString() + ':' + this.chinese + ':' + this.layer + ':' + this.symbolPage + ':' + this.keyboardLayout + ':' + this.utility + ':' + this.letterMode + ':' + this.liveSwipeEnabled();
  }

  private liveSwipeEnabled(): boolean { return imeStorage.get<boolean>('swipeSymbols') !== false && (!this.actorActive || this.letterMode===LetterGestureMode.NormalTap); }

  private clearPreview(id: string): void {
    if(this.popupId===id){this.popupId='';this.popupText='';}
    if (this.previewId === id) { this.previewId = ''; this.previewSymbol = ''; this.previewArmed = false; }
  }

  private armSymbol(id: string, symbol: string, mode: string): void {
    const current = liveSymbolHint(id, symbol, this.chinese);
    if (this.symbolGesture.arm(id, current, this.keyContext(), mode, this.liveSwipeEnabled())) {
      this.previewId = id; this.previewSymbol = current; this.previewArmed = true;
    }
  }

  private moveSymbol(id: string, event: GestureEvent): void {
    const armed = this.symbolGesture.move(id, event.offsetX, event.offsetY, this.swipeDistance());
    if (this.previewId === id) this.previewArmed = armed;
  }

  private swipeDistance(): number { return Math.max(16, Math.min(64, this.swipeTravel)); }

  private keyGap(): number { return this.keyboardLayout === 'standard' ? 7 : 5; }

  private finishSymbol(id: string, mode: string): void {
    const symbol = this.symbolGesture.finish(id, this.keyContext(), mode, this.liveSwipeEnabled());
    this.clearPreview(id);
    if (symbol) this.insertSymbol(symbol);
  }

  private cancelSymbol(id: string, mode: string = ''): void {
    if (this.symbolGesture.cancel(id, mode)) this.clearPreview(id);
  }

  private insertSymbol(symbol: string): void {
    if(this.actorActive&&this.layer===2)inputSession.actorSymbolInput('page',localizedSymbol(symbol,this.chinese),(symbols:string[])=>{this.acceptSymbols('page',symbols);});
    else inputSession.insertSymbol(localizedSymbol(symbol, this.chinese));
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private tapKey(id: string, key: string, letter: boolean): void {
    if (letter&&this.letterConsumed)return;
    if (!this.symbolGesture.tap(id, this.keyContext())) return;
    this.clearPreview(id);
    if (letter) {
      this.insert(key);
      if (this.actorActive && this.actorTouchId === id && this.actorTouch) inputSession.reportActorTouch(key,{x:this.letterStartX/this.keyWidth,y:this.letterStartY/this.keyHeight},this.measuredLetters());
      this.actorTouch=undefined;this.actorTouchId='';
    } else this.insertSymbol(key);
  }

  @Builder
  characterKey(key: string, hint: string, id: string, weight: number, letter: boolean) {
    Stack({ alignContent: Alignment.Top }) {
      Button({ type: ButtonType.Normal }) {
        Stack({ alignContent: Alignment.Center }) {
          Text(letter ? (this.chinese ? key.toUpperCase() : key) : localizedSymbol(key, this.chinese)).fontSize(letter ? this.keyFontSize : this.keyFontSize + 2).fontFamily(this.actorActive?this.actorFont:undefined)
            .fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : INK)
          if (hint && this.secondaryPreview) {
            Column() {
              Text(liveSymbolHint(id, hint, this.chinese)).fontSize(10).fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : MUTED)
                .height(13).width('100%').textAlign(TextAlign.End)
            }.width('100%').height('100%').padding({ top: 3, right: 6 })
              .hitTestBehavior(HitTestMode.None)
          }
        }.width('100%').height('100%')
      }.width('100%').height('100%').keySurface().padding(0)
        .backgroundColor(this.previewId === id && this.previewArmed ? ACCENT : KEY)
        .enabled(this.connected && !this.pendingCommit && !this.actorBlocked && (!this.chinese || this.rimeReady || this.actorActive)).pressMotion().focusable(false)
        .accessibilityText(hint ? localizedSymbol(key, this.chinese) + (this.swipeSymbols ? '，长按或上滑输入' : '，长按输入') + liveSymbolHint(id, hint, this.chinese) : localizedSymbol(key, this.chinese))
        .onTouch((event: TouchEvent) => {
          if(letter&&this.actorActive&&(event.touches.length>1||event.type===TouchType.Cancel)){
            inputSession.cancelActorTouch();this.actorTouch=undefined;this.actorTouchId='';
            if(event.touches.length>1)return;
          }
          if (event.type === TouchType.Down && event.touches.length) {
            this.letterConsumed=false;this.letterCursor=0;this.letterStartX=event.touches[0].x;this.letterStartY=event.touches[0].y;this.glidePoints=[];this.glideOverflow=false;
            this.symbolGesture.begin(id, this.keyContext(), event.touches[0].x, event.touches[0].y);
            if(this.keyPopup){this.popupId=id;this.popupText=letter?key:localizedSymbol(key,this.chinese);}
            if(this.actorActive && !this.actorBlocked && this.editorVerified && !this.password && letter && this.keyboardLayout==='standard'){
              const rows:string[]=['qwertyuiop','asdfghjkl','zxcvbnm'];const lower=key.toLowerCase();const row=rows.findIndex((text:string)=>text.includes(lower));
              if(row>=0 && lower.length===1){const column=rows[row].indexOf(lower);this.actorTouchId=id;this.actorTouch={x:Math.max(0,Math.min(1,[0.05,0.10,0.20][row]+column*0.1+(event.touches[0].x/this.keyWidth-0.5)*0.1)),y:Math.max(0,Math.min(1,[0.17,0.5,0.83][row]+(event.touches[0].y/this.keyHeight-0.5)*0.33))};}
            }
          }
          else if (event.type === TouchType.Move && event.touches.length) {
            if(letter&&this.actorActive&&!this.actorBlocked){
              const dx=event.touches[0].x-this.letterStartX;const dy=event.touches[0].y-this.letterStartY;
              if(this.letterMode===LetterGestureMode.SwipeCursor&&Math.abs(dx)>18&&Math.abs(dx)>Math.abs(dy)*1.3){this.letterConsumed=true;this.cancelSymbol(id);const step=Math.trunc(dx/14);const delta=Math.max(-16,Math.min(16,step-this.letterCursor));if(delta){inputSession.actorMoveCursor(delta);this.letterCursor+=delta;}}
              if(this.letterMode===LetterGestureMode.Glide&&this.actorTouch){if(this.glidePoints.length<256)this.glidePoints.push({x:Math.max(0,Math.min(1,this.actorTouch.x+dx/this.keyboardWidth)),y:Math.max(0,Math.min(1,this.actorTouch.y+dy/(this.keyHeight*3)))});else this.glideOverflow=true;if(Math.abs(dx)+Math.abs(dy)>24){this.letterConsumed=true;this.cancelSymbol(id);}}
            }
            if (this.symbolGesture.moveTouch(id, event.touches[0].x, event.touches[0].y)) this.clearPreview(id);
          }
          else if (event.type === TouchType.Cancel) { this.letterConsumed=true;this.popupId='';this.cancelSymbol(id); }
          else if (event.type === TouchType.Up) {this.popupId='';if(letter&&this.actorActive&&this.letterMode===LetterGestureMode.Glide&&this.letterConsumed&&!this.glideOverflow&&this.actorTouch)inputSession.submitActorGlide([this.actorTouch].concat(this.glidePoints));}
        })
        .gesture(GestureGroup(GestureMode.Exclusive,
          PanGesture({ direction: PanDirection.Up, distance: this.swipeDistance() })
            .onActionStart((event: GestureEvent) => { this.armSymbol(id, hint, 'swipe'); this.moveSymbol(id, event); })
            .onActionUpdate((event: GestureEvent) => { this.moveSymbol(id, event); })
            .onActionEnd((event: GestureEvent) => { this.moveSymbol(id, event); this.finishSymbol(id, 'swipe'); })
            .onActionCancel(() => { this.cancelSymbol(id, 'swipe'); }),
          LongPressGesture({ duration: Math.max(200,Math.min(1000,this.holdDelay)), repeat: false })
            .onAction(() => { this.armSymbol(id, hint || key, 'hold'); })
            .onActionEnd(() => { this.finishSymbol(id, 'hold'); })
            .onActionCancel(() => { this.cancelSymbol(id, 'hold'); }),
          TapGesture().onAction(() => { this.tapKey(id, key, letter); })
        ))
      if(this.keyPopup && this.popupId===id && this.previewId!==id){
        Text(this.popupText).fontSize(30).fontColor(ACCENT).height(50).constraintSize({minWidth:60})
          .textAlign(TextAlign.Center).backgroundColor(KEY).borderRadius(9).translate({y:-50}).hitTestBehavior(HitTestMode.None)
      }
      if (this.keyPopup && this.previewId === id && this.previewSymbol) {
        Column({ space: 1 }) {
          Text(this.previewSymbol).fontSize(27).fontColor(this.previewArmed ? ACCENT : MUTED)
          Text(this.previewArmed ? '松开输入' : '松开取消').fontSize(10).fontColor(MUTED)
        }.height(50).constraintSize({ minWidth: 60 }).padding({ left: 8, right: 8 })
          .justifyContent(FlexAlign.Center).backgroundColor(KEY).borderRadius(9)
          .shadow({ radius: 8, color: '#33000000', offsetY: 2 }).translate({ y: -50 })
          .hitTestBehavior(HitTestMode.None)
      }
    }.height(this.keyHeight).width(this.keyWidth * weight).zIndex(this.previewId === id || this.popupId===id ? 10 : 0)
      .onAreaChange((_old:Area,area:Area)=>{
        if(letter&&/^[A-Za-z]$/.test(key)){this.keyAreas.set(key.toLowerCase(),area);this.letterBounds=[];}
      })
  }

  private insert(text: string): void {
    inputSession.insert(text);
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private language(): void {
    inputSession.toggleLanguage();
    this.uppercase = false;
    this.capsLock = false;
  }

  private shift(): void {
    if (this.layer === 2) { this.symbolPage = this.symbolPage === 0 ? 1 : 0; return; }
    if (this.chinese) inputSession.toggleLanguage();
    this.uppercase = !this.uppercase;
    this.capsLock = this.uppercase && this.shiftLock;
  }

  private inputMethods(): void {
    inputMethod.getSetting().showOptionalInputMethods().catch(() => {
      this.status = '请在系统输入法菜单切换';
    });
  }

  private voice(): void {
    this.utility = 0;
    this.expanded = false;
    inputSession.setMainInputMode('voice');
  }

  private openTools(tab: number): void {
    if (this.utility === 1 && this.toolTab === tab) this.utility = 0;
    else { this.toolTab = tab; this.toolPosition = tab; this.utility = 1; this.expanded = false; }
  }

  private inputMode(chinese: boolean): void {
    if (this.chinese !== chinese) this.language();
    inputSession.setMainInputMode('text');this.layer = 0; this.utility = 0; this.expanded = false;
  }

  @Builder
  toolbarButton(icon: Resource, description: string, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Image(icon).width(25).height(25).objectFit(ImageFit.Contain)
    }.height(34).layoutWeight(1)
      .backgroundColor(Color.Transparent).borderRadius(12).padding(0).pressMotion().focusable(false)
      .accessibilityText(description).onClick(() => { action(); })
  }

  @Builder
  keyboardToolbar() {
    Row({ space: 6 }) {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_tools')).width(25).height(25)
      }.width(38).height(34).padding(0).borderRadius(999)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .accessibilityText('输入法工具').onClick(() => { this.openTools(0); })
      ForEach([0, 1, 2, 3], (slot: number) => {
        Button({ type: ButtonType.Normal }) {
          Image(this.shortcutIcon(this.toolbarActions[slot])).width(25).height(25).objectFit(ImageFit.Contain)
        }.height(34).layoutWeight(1).borderRadius(999).padding(0).backgroundColor(Color.Transparent)
          .visibility(this.toolbarActions[slot]==='hidden'?Visibility.None:Visibility.Visible)
          .pressMotion().focusable(false).accessibilityText(this.shortcutLabel(this.toolbarActions[slot]) + '，长按编辑')
          .enabled(this.toolbarActions[slot] !== 'voice' ||
            (this.connected && this.editorVerified && !this.password && !this.pendingCommit && this.voicePhase === 'idle'))
          .gesture(GestureGroup(GestureMode.Exclusive,
            LongPressGesture({ duration: 450 }).onAction(() => { this.shortcutSlot = slot; this.utility = 3; }),
            TapGesture().onAction(() => { this.runShortcut(this.toolbarActions[slot]); })))
      }, (slot: number) => slot.toString())
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(25).height(25)
      }.width(38).height(34).padding(0).borderRadius(999).backgroundColor(Color.Transparent)
        .pressMotion().focusable(false).accessibilityText('收起键盘').onClick(() => { inputSession.hide(); })
    }.width('100%').height(34)
  }

  private shortcutIcon(action: string): Resource {
    switch (action) {
      case 'emoji': return $r('app.media.ime_emoji');
      case 'voice': return $r('app.media.ime_microphone');
      case 'settings': return $r('app.media.ime_settings');
      case 'symbols': return $r('app.media.ime_symbols');
      case 'numbers': return $r('app.media.ime_number');
      case 'language': return $r('app.media.ime_language');
      case 'inputMethods': return $r('app.media.ime_switch');
      default: return $r('app.media.ime_keyboard');
    }
  }

  private shortcutLabel(action: string): string {
    switch (action) {
      case 'hidden': return '隐藏此入口';
      case 'emoji': return '表情';
      case 'voice': return '语音输入';
      case 'settings': return '应用设置';
      case 'symbols': return '符号键盘';
      case 'numbers': return '数字键盘';
      case 'language': return '中英切换';
      case 'inputMethods': return '切换输入法';
      default: return '键盘模式';
    }
  }

  private runShortcut(action: string): void {
    switch (action) {
      case 'emoji': this.utility = 2; break;
      case 'voice': this.voice(); break;
      case 'settings': inputSession.settings(); break;
      case 'symbols': this.layer = 2; this.symbolPage = 0; this.utility = 0; break;
      case 'numbers': this.layer = 1; this.utility = 0; break;
      case 'language': this.language(); break;
      case 'inputMethods': this.inputMethods(); break;
      default: this.openTools(2); break;
    }
  }

  @Builder
  shortcutEditor() {
    Column({ space: 12 }) {
      Row({ space: 8 }) {
        ForEach([0, 1, 2, 3], (slot: number) => {
          Button({ type: ButtonType.Normal }) {
            Column({ space: 4 }) {
              Image(this.shortcutIcon(this.toolbarActions[slot])).width(25).height(25)
              Text('位置 ' + (slot + 1).toString()).fontSize(12).fontColor(INK)
            }
          }.layoutWeight(1).height(64).borderRadius(12).backgroundColor(this.shortcutSlot === slot ? FUNCTION_KEY : KEY)
            .pressMotion().focusable(false).onClick(() => { this.shortcutSlot = slot; })
        }, (slot: number) => slot.toString())
      }.width('100%')
      Row(){Button('向左移动').enabled(this.shortcutSlot>0).onClick(()=>{inputSession.moveToolbarAction(this.shortcutSlot,-1);this.shortcutSlot--;});Button('向右移动').enabled(this.shortcutSlot<3).onClick(()=>{inputSession.moveToolbarAction(this.shortcutSlot,1);this.shortcutSlot++;})}
      Text('选择要放到第 ' + (this.shortcutSlot + 1).toString() + ' 个位置的功能').fontSize(13).fontColor(MUTED)
      Scroll() {
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach(['hidden','layout', 'emoji', 'voice', 'settings', 'symbols', 'numbers', 'language', 'inputMethods'], (action: string) => {
            this.menuTile(this.shortcutIcon(action), this.shortcutLabel(action), () => {
              inputSession.setToolbarAction(this.shortcutSlot, action); this.utility = 0;
            })
          }, (action: string) => action)
        }.width('100%')
      }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
    }.width('100%').layoutWeight(1)
  }

  @Builder
  shortcutEditorHeader() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22).rotate({ angle: 90 })
      }.width(38).height(34).padding(0).borderRadius(999).backgroundColor(KEY).pressMotion().focusable(false)
        .accessibilityText('返回键盘').onClick(() => { this.utility = 0; })
      Text(this.utilityTitle()).layoutWeight(1).textAlign(TextAlign.Center).fontSize(14).fontColor(INK)
      Blank().width(38)
    }.width('100%').height(34)
  }

  private utilityTitle(): string {
    switch (this.utility) {
      case 4: return '词库与云候选';
      case 5: return '剪贴板';
      case 6: return '润色模式';
      case 7: return '字体大小';
      case 9: return '滑行输入（实验小词表）';
      case 8: return '常用语';
      case 13: return '颜文字';
      case 14: return '统一 AI 面板';
      default: return '编辑快捷入口';
    }
  }

  @Builder
  keyboardSettings() {
    Scroll() {
      Column({ space: 10 }) {
        Button(this.doubleSpace?'双击空格句号：开':'双击空格句号：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('doubleSpace');})
        Button(this.shiftLock?'Shift 单击锁定：开':'Shift 单击锁定：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('shiftLock');})
        Button(this.numberRowEnabled?'顶部数字行：开':'顶部数字行：关').width('100%').height(40).onClick(()=>{inputSession.toggleUx('numberRowEnabled');})
        Button(this.secondaryPreview?'副字符预览：开':'副字符预览：关').width('100%').height(40).onClick(()=>{inputSession.toggleUx('secondaryPreview');})
        Button('长按触发延迟：'+this.holdDelay+'ms').width('100%').height(40).onClick(()=>{inputSession.toggleUx('holdDelay');})
        Button('上滑触发位移：'+this.swipeTravel+'vp').width('100%').height(40).onClick(()=>{inputSession.toggleUx('swipeDistance');})
        Button(this.swipeSymbols?'上滑数字/符号：开':'上滑数字/符号：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleKeyOption('swipeSymbols');})
        Button(this.autoSpaceLetters?'中英自动空格：开':'中英自动空格：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('autoSpaceLetters');})
        Button(this.autoSpaceDigits?'中数自动空格：开':'中数自动空格：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('autoSpaceDigits');})
        Button(this.keyPopup?'按键气泡：开':'按键气泡：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('keyPopup');})
        Button(this.keySound?'按键提示音：开':'按键提示音：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleKeyOption('keySound');})
        Button('候选字大小：'+['小','中','大'][this.candidateSize]).width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('candidateSize');})
        Button(this.preeditCandidates?'拼音位置：候选栏':'拼音位置：输入框').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('preeditCandidates');})
        Button('颜文字独立面板').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{this.utility=13;})
        Button('打开应用设置').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { inputSession.settings(); })
        Button(this.cloudEnabled ? '云候选：开（Google）' : '云候选：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { inputSession.toggleCloudCandidates(); })
        Text('开启后将当前拼音发送给 Google，密码框不查询').fontSize(12).fontColor(MUTED)
        Button(this.dictionaryAuto ? '公共词库自动更新：开' : '公共词库自动更新：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { inputSession.togglePublicDictionaryUpdates(); })
        Button(this.dictionaryStatus).width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { inputSession.checkPublicDictionary(); })
        Text('公共词库每周检查；学习词仅保存在本机。按键音跟随媒体音量。').fontSize(12).fontColor(MUTED)
        Text('事务输入实验（默认关闭）：空格/候选/回车确认草稿；空草稿回车执行编辑器动作。仅可验证普通字段启用。').fontSize(12).fontColor(MUTED)
        Text('为核验写入，实验模式临时读回普通短字段有界全文，不上传/记录；不支持的编辑器保持旧路径。').fontSize(12).fontColor(MUTED)
        Button(this.speechDraftEnabled?'语音实时草稿：开（确认写入）':'语音实时草稿：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorOption('speechDraftEnabled');})
        Button(this.actorEnabled?'事务输入：开':'事务输入：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorOption('actorEnabled');})
        Button(this.actorLearning?'本地实验会话学习：开':'本地实验会话学习：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorOption('actorLearning');})
        Button(this.actorCalibration?'原文确认触控校准：开':'原文确认触控校准：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorOption('actorCalibration');})
        Button('字母区主手势：'+this.letterMode).width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.cycleLetterGestureMode();})
        Text('中文专业功能：仅实验路径；改动要求草稿为空，所有新增开关默认关闭。').fontSize(12).fontColor(MUTED)
        Button('联系人本地词库：授权导入 / 整组删除').width('100%').height(40).enabled(!this.password&&!this.privacyRestricted).onClick(()=>{inputSession.manageSystemData();})
        Button('系统短信验证码：能力 / 权限检查').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked&&!this.privacyRestricted).onClick(()=>{inputSession.actorSystemCode();})
        Button(this.proConfig().ai_panel?'统一 AI 面板：开':'统一 AI 面板：关（默认）').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('ai_panel');})
        Button('打开 AI 面板（Ask / 润色 / 扩写 / 要点）').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked&&!this.privacyRestricted&&this.proConfig().ai_panel===true).onClick(()=>{this.utility=14;})
        Text('系统基础/私密模式禁止 AI 与自动历史推荐；生成和写入分别授权。无选区时先在键盘输入草稿。').fontSize(12).fontColor(MUTED)
        Button(this.proConfig().clipboard_auto?'本机历史自动推荐：开':'本机历史自动推荐：关（默认）').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('clipboard_auto');})
        Text('须同时开启实验剪贴板；自动推荐只读取已保存本机历史，不自动读取系统剪贴板。').fontSize(12).fontColor(MUTED)
        Button(this.proConfig().translation?'翻译输入：开':'翻译输入：关').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('translation');})
        Button(this.proConfig().translation_cloud?'翻译使用已配置LLM：开':'翻译使用已配置LLM：关').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('translation_cloud');})
        Text('离线仅有限短语；开启LLM会发送源文，不发送宿主上下文。失败保留原文。').fontSize(12).fontColor(MUTED)
        Button('打开翻译输入栏').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked&&this.proConfig().translation===true).onClick(()=>{this.utility=11;})
        Button(this.proConfig().handwriting?'原生手写：开':'原生手写：关').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('handwriting');})
        Button('打开手写画板（有限字形兜底）').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked&&this.proConfig().handwriting===true).onClick(()=>{this.utility=12;})
        Button(this.proConfig().t9?'九宫格 T9：开':'九宫格 T9：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleActorProFlag('t9');})
        Button(this.proConfig().traditional?'默认繁体输出':'默认简体输出').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleActorProFlag('traditional');})
        Button(this.proConfig().clipboard?'实验剪贴板历史：开':'实验剪贴板历史：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleActorProFlag('clipboard');})
        Text('历史仅在当前实验会话内存保留，最多20条；非置顶1小时过期。请勿导入敏感内容。').fontSize(12).fontColor(MUTED)
        Button('查看实验剪贴板历史').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked).onClick(()=>{inputSession.actorClipboardList();this.utility=10;})
        PasteButton({icon:PasteIconStyle.LINES,text:PasteDescription.PASTE}).width(180).height(40)
          .enabled(this.actorActive&&this.editorVerified&&!this.password&&!this.actorBlocked&&this.proConfig().clipboard===true)
          .onClick((_event:ClickEvent,result:PasteButtonOnClickResult)=>{if(result===PasteButtonOnClickResult.SUCCESS){inputSession.importActorClipboard();this.utility=10;}})
        Button('拼音方案：'+this.proScheme()).width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.cycleActorScheme();})
        ForEach(['z/zh','c/ch','s/sh','l/n','f/h','an/ang','en/eng','in/ing','ian/iang','uan/uang'],(name:string,bit:number)=>{
          Button('模糊 '+name+(((this.proConfig().fuzzy||0)&(1<<bit))!==0?'：开':'：关')).width('100%').height(36).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
            .onClick(()=>{inputSession.toggleActorFuzzy(bit);})
        },(name:string)=>name)
        Button('模糊惩罚：'+String(this.proConfig().penalty||800)+'（点按切换；越高越保守）').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.cycleActorPenalty();})
        Button(this.proConfig().emoji?'Emoji 联想：开':'Emoji 联想：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorProFlag('emoji');})
        Button(this.proConfig().templates?'rq 日期 / sj 时间：开':'rq 日期 / sj 时间：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorProFlag('templates');})
        if(this.editorVerified&&!this.password){this.phraseManager()}
        Text('整份导入：每行 缩写=正文，或 JSON 数组（trigger/template/category/pinned）。本机保存；保留旧短语格式。').fontSize(12).fontColor(MUTED)
        PasteButton({icon:PasteIconStyle.LINES,text:PasteDescription.PASTE}).width(180).height(40)
          .enabled(this.connected&&this.editorVerified&&!this.password&&!this.actorBlocked)
          .onClick((_event:ClickEvent,result:PasteButtonOnClickResult)=>{if(result===PasteButtonOnClickResult.SUCCESS)inputSession.importActorSnippets();})
        Button('清空自定义实验短语').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.clearActorSnippets();})
        Button('即时简 / 繁（保留当前草稿）').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked).onClick(()=>{inputSession.toggleActorScript();})
        Button('清除学习/拒绝/校准/两套符号频率').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.clearActorPersonal();})
        Button('打开滑行轨迹板（小词表实验）').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .enabled(this.actorActive&&this.actorGlide&&!this.actorBlocked).onClick(()=>{this.utility=9;})
        Button('切换系统输入法').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { this.inputMethods(); })
      }.width('100%').padding({ top: 6, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  phraseManager(){
    Column({space:4}){
      Text('本机常用语：最多64条；编辑不写入宿主，支持 {date}、{time}。').fontSize(12).fontColor(MUTED)
      Button(this.proConfig().snippet_prefix?'正文前缀召回：开':'正文前缀召回：关（默认）').width('100%').height(40)
        .onClick(()=>{inputSession.toggleActorProFlag('snippet_prefix');})
      TextInput({text:this.phraseQuery,placeholder:'搜索缩写、分类或正文'}).onChange((value:string)=>{this.phraseQuery=value;})
      ForEach(this.phraseRows(),(row:LiveSnippet)=>{
        Column({space:2}){
          Text((row.pinned?'★ ':'')+'['+(row.category||'未分类')+'] '+row.trigger+' = '+row.template).fontSize(13).fontColor(INK).maxLines(3).width('100%')
          Row({space:3}){
            Button('编辑').layoutWeight(1).onClick(()=>{this.editPhrase(row);})
            Button(row.pinned?'取消置顶':'置顶').layoutWeight(1).onClick(()=>{if(inputSession.saveActorSnippet(row.trigger,{trigger:row.trigger,template:row.template,category:row.category||'',pinned:!row.pinned})&&this.phrasePrevious===row.trigger)this.phrasePinned=!row.pinned;})
            Button('删除').layoutWeight(1).onClick(()=>{if(inputSession.removeActorSnippet(row.trigger)&&this.phrasePrevious===row.trigger)this.resetPhrase();})
          }.height(36).width('100%')
        }.width('100%')
      },(row:LiveSnippet)=>row.trigger+String(row.pinned)+row.template+(row.category||''))
      TextInput({text:this.phraseTrigger,placeholder:'缩写：a-z/0-9/_，最多24位'}).onChange((value:string)=>{this.phraseTrigger=value;})
      TextInput({text:this.phraseCategory,placeholder:'分类（可空，最多32字）'}).onChange((value:string)=>{this.phraseCategory=value;})
      TextArea({text:this.phraseBody,placeholder:'正文（最多512字）'}).height(80).onChange((value:string)=>{this.phraseBody=value;})
      Button(this.phrasePinned?'新正文：置顶':'新正文：不置顶').height(36).onClick(()=>{this.phrasePinned=!this.phrasePinned;})
      Row({space:3}){
        Button('保存常用语').layoutWeight(1).onClick(()=>{this.savePhrase();})
        Button('取消编辑 / 新建').layoutWeight(1).onClick(()=>{this.resetPhrase();})
      }.height(36).width('100%')
    }.width('100%').enabled(this.editorVerified&&!this.password&&!this.actorBlocked)
  }

  @Builder
  aiPanel(){
    Column({space:4}){
      if(this.actorActive&&!this.actorBlocked&&!this.password&&!this.privacyRestricted&&this.proConfig().ai_panel===true){
        Row({space:3}){
          Button('Ask').layoutWeight(1).onClick(()=>{this.confirmAi('ask');})
          Button('轻润色').layoutWeight(1).onClick(()=>{this.confirmAi('polish');})
          Button('扩写').layoutWeight(1).onClick(()=>{this.confirmAi('expand');})
          Button('要点整理').layoutWeight(1).onClick(()=>{this.confirmAi('outline');})
        }.height(40).width('100%').enabled(this.actorStudio.aiBusy!==true)
        Scroll(){Column({space:6}){
          Text('源文：'+(this.actorStudio.aiSource||'请选择文字或先输入草稿')).fontSize(14).fontColor(INK).width('100%')
          Text('结果预览：'+(this.actorStudio.aiPreview||'—')).fontSize(14).fontColor(INK).width('100%')
          Text(this.actorStudio.aiStatus||'生成不会自动写入；插入保留选区原文，替换覆盖选区。无选区时插入会确认并消费原草稿。').fontSize(12).fontColor(MUTED).width('100%')
        }.width('100%')}.layoutWeight(1).width('100%')
        Row({space:3}){
          Button('采用首选词').layoutWeight(1).onClick(()=>{inputSession.actorTranslationSource();})
          Button('插入').layoutWeight(1).enabled(!!this.actorStudio.aiPreview&&this.actorStudio.aiBusy!==true).onClick(()=>{inputSession.actorAiApply(false);})
          Button('替换选区').layoutWeight(1).enabled(!!this.actorStudio.aiPreview&&this.actorStudio.aiSelection===true&&this.actorStudio.aiBusy!==true).onClick(()=>{inputSession.actorAiApply(true);})
          Button('取消').layoutWeight(1).onClick(()=>{inputSession.actorAiCancel();})
        }.height(40).width('100%')
      }else{Text('当前字段、私密模式或实验配置禁止使用 AI').fontSize(14).fontColor(MUTED)}
    }.width('100%').layoutWeight(1)
  }

  @Builder
  translationInput(){
    Column({space:3}){
      Row({space:3}){
        Button('源 '+this.actorStudio.source).layoutWeight(1).onClick(()=>{inputSession.actorTranslationLanguage(true);})
        Button('目标 '+this.actorStudio.target).layoutWeight(1).onClick(()=>{inputSession.actorTranslationLanguage(false);})
        Button('采用首选词').layoutWeight(1).onClick(()=>{inputSession.actorTranslationSource();})
        Button('取消').layoutWeight(1).onClick(()=>{inputSession.actorTranslationCancel();})
        Button('译文上屏').layoutWeight(1).enabled(this.actorStudio.preview.length>0).onClick(()=>{inputSession.actorTranslationCommit();})
      }.height(34).width('100%').enabled(!this.actorBlocked)
      Text('源文：'+this.actorStudio.raw.substring(0,100)).fontSize(12).fontColor(INK).maxLines(2).width('100%')
      Text('译文：'+(this.actorStudio.preview.substring(0,100)||'—')+'  '+this.actorStudio.status).fontSize(12).fontColor(ACCENT).maxLines(2).width('100%')
      Text('下方按键编辑源文；拼音先“采用首选词”。不会自动上屏译文。').fontSize(10).fontColor(MUTED)
      this.keyRow(0)
      this.keyRow(1)
      this.keyRow(2)
      this.bottomRow()
    }.width('100%').layoutWeight(1).justifyContent(FlexAlign.End)
  }
  @Builder
  handwritingInput(){
    Column({space:4}){
      Row({space:4}){
        Button('清空').onClick(()=>{this.inkDrawing=false;this.inkStrokes=[];this.inkDisplay=[];this.drawInk();inputSession.actorHandwriting([]);})
        Button('退笔 / 退格').onClick(()=>{if(this.inkStrokes.length){this.inkStrokes.pop();this.inkDisplay.pop();this.drawInk();inputSession.actorHandwriting(this.inkStrokes);}else inputSession.backspace();})
        Button('返回键盘').onClick(()=>{this.utility=0;})
      }.height(36).enabled(!this.actorBlocked&&this.editorVerified&&!this.password)
      Scroll(){Row({space:5}){ForEach(this.actorRows.filter((row:LiveRow)=>/^[0-9]+$/.test(row.id)),(row:LiveRow)=>{Button(inputSession.actorCandidateLabel(row)).height(36).enabled(!this.actorBlocked).onClick(()=>{inputSession.selectActorCandidate(row);})},(row:LiveRow)=>row.id)}}.scrollable(ScrollDirection.Horizontal).height(40).width('100%')
      Canvas(this.inkContext).backgroundColor('#fafafa').width('100%').layoutWeight(1).accessibilityText('多笔画手写画板')
        .onReady(()=>{this.drawInk();}).onAreaChange((_old:Area,area:Area)=>{this.inkWidth=Math.max(1,parseFloat(area.width.toString()));this.inkHeight=Math.max(1,parseFloat(area.height.toString()));this.drawInk();})
        .onTouch((event:TouchEvent)=>{this.inkTouch(event);})
      Row(){
        Button('笔宽 '+this.inkThickness).onClick(()=>{inputSession.toggleUx('inkWidth');})
        Button('笔色 '+['蓝','黑','红'][this.inkColor]).onClick(()=>{inputSession.toggleUx('inkColor');this.drawInk();})
        Button(this.inkFade?'淡化：开':'淡化：关').onClick(()=>{inputSession.toggleUx('inkFade');this.drawInk();})
      }.height(34)
      Text('按常用笔顺书写；轻量兜底仅识别有限字形，不联网。').fontSize(11).fontColor(MUTED)
    }.width('100%').layoutWeight(1)
  }
  @Builder
  actorHistory() {
    Column({space:4}) {
      Text('实验剪贴板 · 点击上屏 / 置顶 / 删除').fontSize(14).fontColor(INK)
      Scroll(){Column({space:4}){ForEach(this.actorRows.filter((row:LiveRow)=>row.id.startsWith('clip')),(row:LiveRow)=>{
        Button(row.text).width('100%').height(40).fontColor(INK).backgroundColor(KEY).focusable(false).enabled(!this.actorBlocked&&!this.password&&this.editorVerified)
          .onClick(()=>{inputSession.selectActorCandidate(row);})
      },(row:LiveRow)=>row.id)}}.layoutWeight(1).width('100%')
      Button('返回键盘').onClick(()=>{this.utility=0;})
    }.width('100%').layoutWeight(1)
  }
  private moreSidebarSymbols():void{ActionSheet.show({title:'九键侧栏符号',message:'仅确认上屏后更新本会话常用槽',sheets:['、','；','：','…','—','（','）','@','#','%','+','-','/','=','&','*'].map((symbol:string):SheetInfo=>({title:symbol,action:()=>{inputSession.actorSymbolInput('sidebar',symbol,(symbols:string[])=>{this.acceptSymbols('sidebar',symbols);});}}))});}
  @Builder
  actorT9() {
    Row({space:6}) {
      Column(){
        Scroll(){Column(){
          if(!this.actorRows.some((row:LiveRow)=>row.id.startsWith('t9:'))){Text('九键音节').fontSize(12).fontColor(MUTED).height(40)}
          ForEach(this.actorRows.filter((row:LiveRow)=>row.id.startsWith('t9:')),(row:LiveRow)=>{Button(row.text).width(64).height(38).backgroundColor(KEY).fontColor(INK).focusable(false).enabled(!this.actorBlocked).onClick(()=>{inputSession.selectActorCandidate(row);})},(row:LiveRow)=>row.id)
        }}.width(70).height(80)
        Scroll(){Column(){
          ForEach(this.sidebarSymbols,(symbol:string)=>{Button(symbol).width(64).height(38).enabled(!this.actorBlocked).onTouch((event:TouchEvent)=>{this.symbolTouch(event);}).onClick(()=>{inputSession.actorSymbolInput('sidebar',symbol,(symbols:string[])=>{this.acceptSymbols('sidebar',symbols);});})})
          Button('更多符号').width(64).height(38).enabled(!this.actorBlocked).onClick(()=>{this.moreSidebarSymbols();})
        }}.width(70).layoutWeight(1)
      }.width(70).height('100%')
      Column({space:6}) {
        ForEach([['1 ·','2 abc','3 def'],['4 ghi','5 jkl','6 mno'],['7 pqrs','8 tuv','9 wxyz']],(keys:string[])=>{
          Row({space:6}){ForEach(keys,(key:string)=>{Button(key).layoutWeight(1).height('100%').backgroundColor(KEY).fontColor(INK).focusable(false).enabled(!this.actorBlocked).onClick(()=>{inputSession.insert(key.startsWith('1')?'，':key.substring(0,1));})})}.width('100%').layoutWeight(1)
        })
        Row({space:6}){
          Button('简 / 繁').layoutWeight(1).onClick(()=>{inputSession.toggleActorScript();})
          Button('空格').layoutWeight(1).onClick(()=>{inputSession.space();})
          Button('⌫').layoutWeight(1).onTouch((event:TouchEvent)=>{this.deleteTouch(event);}).onClick(()=>{this.deleteClick();})
            .gesture(LongPressGesture({duration:this.holdDelay,repeat:true}).onAction(()=>{this.deleteClick(true);}))
        }.enabled(!this.actorBlocked)
      }.layoutWeight(1).height('100%')
    }.width('100%').layoutWeight(1)
  }
  @Builder
  clipboardPanel() {
    Column({ space: 6 }) {
      Row({ space: 10 }) {
        if (this.clipboardAutoRead) {
        Button('粘贴当前内容').height(32).fontSize(13).fontColor(INK).backgroundColor(KEY).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit).onClick(() => { inputSession.pasteClipboard(); })
        Button('刷新').height(32).fontSize(13).fontColor(INK).backgroundColor(KEY).pressMotion().focusable(false)
          .onClick(() => { inputSession.refreshClipboard(); })
        Button('剪贴板授权').height(32).fontSize(13).fontColor(INK).backgroundColor(KEY).pressMotion().focusable(false)
          .onClick(() => { inputSession.authorizeClipboard(); })
        } else {
          PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE }).width(140).height(40)
            .enabled(this.connected && !this.pendingCommit)
            .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
              if (result === PasteButtonOnClickResult.SUCCESS) inputSession.pasteClipboard();
            })
        }
        Text('本地记录 ' + this.clipboardItems.length.toString() + '/30').layoutWeight(1).fontSize(12).fontColor(MUTED)
        Button('清空').height(32).fontSize(13).fontColor(INK).backgroundColor(KEY).pressMotion().focusable(false)
          .enabled(this.clipboardItems.length > 0).accessibilityText('清空本地剪贴板记录')
          .onClick(() => { inputSession.clearClipboardHistory(); })
      }.width('100%')
      Text(this.clipboardStatus || '自动读取复制的文字，仅存本机；点击记录粘贴，私密输入不记录。').fontSize(11).fontColor(MUTED).width('100%')
      if (this.clipboardItems.length === 0) {
        Text(this.clipboardAutoRead ? '复制文字后自动显示在这里；首次使用请授权读取剪贴板' : '暂无本地记录，自动收录待权限开放')
          .fontSize(14).fontColor(MUTED).layoutWeight(1)
      } else {
        Scroll() {
          Column({ space: 8 }) {
            ForEach(this.clipboardItems, (item: ClipboardEntry) => {
              Row({ space: 6 }) {
                Button({ type: ButtonType.Normal }) {
                  Text(item.text).fontSize(15).fontColor(INK).maxLines(3).textAlign(TextAlign.Start)
                    .textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%')
                }.layoutWeight(1).height(76).padding(8).backgroundColor(Color.Transparent).pressMotion().focusable(false)
                  .enabled(this.connected && !this.pendingCommit).onClick(() => { inputSession.pasteClipboardItem(item.id); })
                this.clipboardAction($r('app.media.ime_pin'), item.pinned ? '取消固定' : '固定记录',
                  () => { inputSession.pinClipboardItem(item.id); }, item.pinned)
                this.clipboardAction($r('app.media.ime_clipboard'), '复制记录', () => { inputSession.copyClipboardItem(item.id); })
                this.clipboardAction($r('app.media.ime_trash'), '删除记录', () => { inputSession.deleteClipboardItem(item.id); })
              }.width('100%').backgroundColor(KEY).borderRadius(12).padding({ left: 4, right: 4 })
            }, (item: ClipboardEntry) => item.id + ':' + item.pinned + ':' + item.usedAt)
          }.width('100%').padding({ top: 2, bottom: 6 })
        }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
      }
    }.width('100%').layoutWeight(1).onAppear(() => { inputSession.refreshClipboard(); })
  }

  @Builder
  clipboardAction(icon: Resource, label: string, action: () => void, active: boolean = false) {
    Button({ type: ButtonType.Normal }) { Image(icon).width(20).height(20) }
      .width(32).height(32).padding(0).borderRadius(999).backgroundColor(active ? FUNCTION_KEY : Color.Transparent)
      .pressMotion().focusable(false).accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  polishPanel() {
    Column({ space: 6 }) {
      Text('选择语音输入使用的润色模式').fontSize(13).fontColor(MUTED)
      Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
        this.menuTile($r('app.media.ime_polish'), '保留原文', () => { inputSession.setPolishMode('raw'); this.utility = 0; })
        this.menuTile($r('app.media.ime_polish'), '轻度润色', () => { inputSession.setPolishMode('light'); this.utility = 0; })
        this.menuTile($r('app.media.ime_polish'), '结构整理', () => { inputSession.setPolishMode('structured'); this.utility = 0; })
        this.menuTile($r('app.media.ime_polish'), '正式表达', () => { inputSession.setPolishMode('formal'); this.utility = 0; })
      }.width('100%')
    }.width('100%').layoutWeight(1)
  }

  @Builder
  fontPanel() {
    Column({ space: 16 }) {
      Text('中英文 Aa').fontSize(this.keyFontSize).fontFamily(this.actorActive?this.actorFont:undefined).fontColor(INK)
      if(this.actorActive){
        Row(){ForEach(this.localFonts(),(family:string)=>{
          Button(family==='HarmonyOS Sans'?'系统默认':family).layoutWeight(1).height(42).fontFamily(family).onClick(()=>{this.presentationChanged();this.actorFont=family;})
        })}.width('100%')
      }
      Row() {
        ForEach([20, 22, 24, 26], (size: number, index: number) => {
          Button(['小', '标准', '大', '特大'][index]).layoutWeight(1).height(48)
            .fontColor(INK).backgroundColor(this.keyFontSize === size ? FUNCTION_KEY : KEY).pressMotion().focusable(false)
            .onClick(() => { inputSession.setKeyFontSize(size); })
        }, (size: number) => size.toString())
      }.width('100%')
    }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center).padding(10)
  }

  @Builder
  phrasePanel() {
    Scroll() {
      Column({ space: 8 }) {
        ForEach(['你好！', '谢谢！', '好的，收到。', '请稍等一下。', '稍后回复你。', '辛苦了！'], (phrase: string) => {
          Button(phrase).width('100%').height(42).fontColor(INK).backgroundColor(KEY).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit).onClick(() => { inputSession.insert(phrase); this.utility = 0; })
        }, (phrase: string) => phrase)
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  pendingBar() {
    Row({ space: 8 }) {
      Button('已写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(14)
        .fontColor(ACCENT).backgroundColor(KEY).padding(0).pressMotion().focusable(false)
        .accessibilityText('文字已出现在输入框，确认并继续输入，不重复写入')
        .onClick(() => { inputSession.acknowledgePendingCommit(); })
      Button('重试写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(14)
        .fontColor(INK).backgroundColor(KEY).padding(0).pressMotion().focusable(false)
        .enabled(!this.writeInFlight)
        .onClick(() => { inputSession.retryCommit(); })
      Button('取消待提交', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(14)
        .fontColor(INK).backgroundColor(KEY).padding(0).pressMotion().focusable(false)
        .onClick(() => { inputSession.cancelPendingCommit(); })
    }.height(34).width('100%')
  }

  @Builder
  candidateBar() {
    Row({ space: 4 }) {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_tools')).width(25).height(25)
      }.width(38).height(34).padding(0).borderRadius(999)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .accessibilityText('输入法工具').onClick(() => { this.openTools(0); })
      if(this.actorActive){
        Button('剪贴板建议',{type:ButtonType.Normal}).height(30).fontSize(12).backgroundColor(KEY).fontColor(ACCENT).focusable(false)
          .enabled(!this.actorBlocked&&!this.password).onClick(()=>{inputSession.requestActorSuggestions();})
      }
      Scroll(this.candidateScroller) {
        Row({ space: 2 }) {
          if(this.actorActive && this.preeditCandidates && this.preedit){ this.draftEditor() }
          if(this.actorActive){
            ForEach(this.actorRows,(row:LiveRow,index:number)=>{
              Button(inputSession.actorCandidateLabel(row),{type:ButtonType.Normal}).height(32).fontSize(this.candidateFont()).fontFamily(this.actorFont).fontColor(index===0?ACCENT:INK).backgroundColor(Color.Transparent)
                .padding({left:12,right:12}).pressMotion().focusable(false).enabled(this.connected&&!this.actorBlocked)
                .onClick(()=>{inputSession.selectActorCandidate(row);this.expanded=false;this.utility=0;})
                .gesture(LongPressGesture().onAction(()=>{this.actorCandidateActions(row);}))
            },(row:LiveRow)=>row.revision+':'+row.id+':'+row.text)
          } else {
          ForEach(this.candidates, (candidate: CandidateToken, index: number) => {
            Button(candidate.text, { type: ButtonType.Normal }).height(32).fontSize(this.candidateFont())
              .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(index === 0 ? ACCENT : INK).backgroundColor(Color.Transparent)
              .padding({ left: 12, right: 12 }).pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && (!this.chinese || this.rimeReady))
              .onClick(() => { inputSession.selectCandidate(candidate); this.expanded = false; this.utility = 0; })
          }, (row: CandidateToken) => `${row.generation}:${row.session}:${row.revision}:${row.index}:${row.text}`)
          }
        }.justifyContent(FlexAlign.Start)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1).height(34)
        .align(Alignment.Start).onReachEnd(() => { inputSession.loadMoreCandidates(); })
        .onScrollStop(() => { if (this.candidateScroller.isAtEnd()) inputSession.loadMoreCandidates(); })
      Button({ type: ButtonType.Normal }) {
        Image(this.expanded ? $r('app.media.ime_chevron_up') : $r('app.media.ime_chevron_down')).width(25).height(25)
      }.width(38).height(32).padding(0).borderRadius(12)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .accessibilityText(this.expanded ? '收起候选词' : '展开候选词')
        .onClick(() => {
          this.expanded = !this.expanded; this.utility = 0;
          if (this.expanded) inputSession.loadMoreCandidates();
        })
    }.width('100%').height(34)
  }

  @Builder
  keyRow(index: number) {
    Row({ space: this.keyGap() }) {
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        Button(this.layer === 2 ? (this.symbolPage === 0 ? '更多' : '常用') : this.capsLock ? '⇪' : '⇧', { type: ButtonType.Normal })
          .height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(this.layer > 0 ? 15 : 25).fontFamily(this.actorActive?this.actorFont:undefined)
          .fontColor(this.uppercase && this.layer === 0 ? ACCENT : INK)
          .backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false).enabled(this.connected)
          .accessibilityText(this.layer > 0 ? '切换符号页' : '切换大写')
          .onClick(() => { this.shift(); })
          .gesture(LongPressGesture().onAction(() => {
            if (this.layer === 0) {
              if (this.chinese) inputSession.toggleLanguage();
              this.uppercase = true; this.capsLock = true;
            }
          }))
      }
      ForEach(this.row(index), (key: string, position: number) => {
        if (this.keyboardLayout === 'split' && position === (index === 2 ? 4 : 5)) { Blank().layoutWeight(2) }
        this.characterKey(key, this.hint(index, position), 'letter:' + index + ':' + position + ':' + key, 1, this.layer === 0)
      }, (key: string, position: number) => position.toString() + ':' + key)
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(25)
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.actorActive)).accessibilityText('删除光标前的文字；左滑选删，上滑清空，右拉恢复')
          .onTouch((event:TouchEvent)=>{this.deleteTouch(event);})
          .onClick(() => { this.deleteClick(); })
          .gesture(LongPressGesture({ duration:this.actorActive?this.holdDelay:500, repeat: true }).onAction(() => { this.deleteClick(true); }))
      }
    }.width('100%').height(this.keyHeight).justifyContent(FlexAlign.Center)
  }

  @Builder
  bottomKey(label: string, weight: number, action: () => void) {
    Button(label, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(weight)
      .fontSize(15).fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
      .onClick(() => { action(); })
  }

  @Builder
  punctuation(comma: boolean) {
    this.characterKey(comma ? (this.chinese ? '，' : ',') : (this.chinese ? '。' : '.'),
      comma ? (this.chinese ? '！' : '!') : (this.chinese ? '？' : '?'),
      comma ? 'comma' : 'period', 0.85, false)
  }

  @Builder
  spaceKey(weight: number) {
    Button({ type: ButtonType.Normal }) {
      if (this.keyboardLayout === 'split') {
        Column({ space: 0 }) {
          Text(this.voiceHolding ? '松开输入' : '语音').fontSize(10).fontColor(MUTED)
          Text('⎵').fontSize(28).fontColor(INK)
        }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      } else {
        Column({ space: 1 }) {
          Text(this.chinese ? '空格' : 'space').fontSize(15).fontColor(MUTED)
          if (!this.password) { Text(this.voiceHolding ? '松开输入' : '长按语音').fontSize(9).fontColor(MUTED) }
        }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      }
    }.height(this.keyHeight).layoutWeight(weight).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
      .accessibilityText('空格，长按语音输入')
      .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))
      .onGestureJudgeBegin((info:GestureInfo,_event:BaseGestureEvent)=>{
        return info.type===GestureControl.GestureType.PAN_GESTURE&&(!this.actorActive||this.actorBlocked||this.password||this.voicePhase!=='idle')?GestureJudgeResult.REJECT:GestureJudgeResult.CONTINUE;
      })
      .gesture(GestureGroup(GestureMode.Exclusive,
        PanGesture({direction:PanDirection.Horizontal,distance:14})
          .onActionStart((event:GestureEvent)=>{this.actorCursorSteps=0;const steps=Math.trunc(event.offsetX/12);if(steps!==0){inputSession.actorMoveCursor(steps);this.actorCursorSteps=steps;}})
          .onActionUpdate((event:GestureEvent)=>{const steps=Math.trunc(event.offsetX/12);const delta=steps-this.actorCursorSteps;if(delta!==0){inputSession.actorMoveCursor(delta);this.actorCursorSteps=steps;}}),
        LongPressGesture({ duration: this.actorActive?this.holdDelay:450, repeat: false })
          .onAction(() => { if (!this.password && this.voicePhase === 'idle') inputSession.startVoice(true); })
          .onActionEnd(() => { inputSession.releaseVoiceHold(); })
          .onActionCancel(() => { inputSession.cancelVoiceHold(); }),
        TapGesture().onAction(() => { if (this.voicePhase === 'idle') inputSession.space(); })
      ))
  }

  @Builder
  bottomRow() {
    Row({ space: this.keyGap() }) {
      this.bottomKey(this.layer > 0 ? '返回' : '符号', this.keyboardLayout === 'split' ? 1.2 : 1.1,
        () => { this.layer = this.layer > 0 ? 0 : 2; this.symbolPage = 0; })
      Button(this.chinese ? '中/英' : '英/中', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(0.95)
        .fontSize(14).fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .enabled(this.connected && !this.password).onClick(() => { this.language(); })
        .gesture(LongPressGesture().onAction(() => { this.inputMethods(); }))
      if (this.keyboardLayout === 'split') { this.bottomKey('◎', 0.8, () => { this.inputMethods(); }) }
      else { this.bottomKey('123', 0.9, () => { this.layer = this.layer === 1 ? 0 : 1; }) }
      this.punctuation(true)
      if (this.keyboardLayout === 'split') {
        this.spaceKey(1.2)
        Blank().layoutWeight(2)
        this.spaceKey(1.2)
      } else { this.spaceKey(3) }
      this.punctuation(false)
      if (this.keyboardLayout === 'split') {
        this.bottomKey('☺', 0.8, () => { this.utility = this.utility === 2 ? 0 : 2; })
        this.bottomKey('123', 0.9, () => { this.layer = this.layer === 1 ? 0 : 1; })
      }
      Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1.25)
        .fontSize(16).fontColor(INK)
        .backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { inputSession.enter(); })
    }.width('100%').height(this.keyHeight)
  }

  @Builder
  digitRow() {
    Row({ space: this.keyGap() }) {
      ForEach(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'], (digit: string, index: number) => {
        if (this.keyboardLayout === 'split' && index === 5) { Blank().layoutWeight(2) }
        this.characterKey(digit, digitSymbol(digit, this.chinese), 'digit:' + digit, 1, false)
      }, (digit: string) => digit)
    }.height(this.keyHeight).width('100%')
  }

  @Builder
  layoutOptions() {
    Column({ space: 0 }) {
      Row() {
        ForEach([0, 1, 2, 3].slice(0, this.menuSplit(4)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString())
      }
      if (this.menuSplit(4) < 4) {
        Row() { ForEach([0, 1, 2, 3].slice(this.menuSplit(4)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString()) }
      }
    }.width('100%').padding({ top: 8, bottom: 8 })
  }

  @Builder
  layoutTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_split'), '拇指模式', () => { this.selectLayout('split'); }) }
    else if (index === 1) { this.menuTile($r('app.media.ime_standard'), '普通模式', () => { this.selectLayout('standard'); }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_floating'), '悬浮模式', () => { this.selectLayout('floating'); }) }
    else { this.menuTile($r('app.media.ime_onehand'), this.actorActive?'左/右单手':'单手模式', () => { this.selectOneHand(); }) }
  }

  private menuSplit(count: number): number {
    return count * (this.menuTileSize() + 24) <= this.keyboardWidth ? count : Math.ceil(count / 2);
  }

  private selectOneHand():void {
    if(!this.actorActive){this.selectLayout('onehand');return;}
    ActionSheet.show({title:'单手键盘',message:'只调整实验键盘的位置，不改变上屏文字。',sheets:[
      {title:'左单手',action:()=>{this.actorLeftHand=true;this.selectLayout('onehand');}},
      {title:'右单手',action:()=>{this.actorLeftHand=false;this.selectLayout('onehand');}}
    ]});
  }
  private selectLayout(mode: string): void {
    this.presentationChanged();this.layer = 0; this.expanded = false; this.utility = 0; panelLayout.select(mode);
  }

  private menuTileSize(): number {
    return Math.min(92, Math.max(64, (this.keyboardWidth - 72) / 4));
  }

  @Builder
  menuTile(icon: Resource, label: string, action: () => void, available: boolean = true, note: string = '') {
    Button({ type: ButtonType.Normal }) {
      Column({ space: note ? 4 : 9 }) {
        Image(icon).width(note ? 22 : 28).height(note ? 22 : 28).objectFit(ImageFit.Contain)
        Text(label).fontSize(label.length > 4 ? 11 : 13).fontColor(INK).maxLines(1)
        if (note) {
          Text(label === '上滑输入' ? (this.swipeSymbols ? '已开启' : '已关闭') :
            label === '按键音' ? (this.keySound ? '已开启' : '已关闭') : note).fontSize(10).fontColor(MUTED).maxLines(1)
        }
      }.width('100%').height('100%').justifyContent(FlexAlign.Center)
    }.width(this.menuTileSize()).height(this.menuTileSize()).margin({ left: 12, right: 12, top: 6, bottom: 6 }).padding(4)
      .backgroundColor(KEY).borderRadius(12).pressMotion().focusable(false).enabled(available)
      .shadow({ radius: 1.25, color: KEY_SHADOW, offsetX: 0, offsetY: 2 })
      .accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  commonTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_settings'), '设置', () => { inputSession.settings(); }) }
    else if (index === 1) { this.menuTile($r('app.media.ime_clipboard'), '剪贴板', () => { this.utility = 5; }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_polish'), '润色模式', () => { this.utility = 6; }) }
    else if (index === 3) { this.menuTile($r('app.media.ime_font'), '字体大小', () => { this.utility = 7; }) }
    else if (index === 4) { this.menuTile($r('app.media.ime_sound'), '按键音', () => { inputSession.toggleKeyOption('keySound'); }, true, '状态') }
    else if (index === 5) { this.menuTile($r('app.media.ime_tools'), '定制工具栏', () => { this.shortcutSlot = 0; this.utility = 3; }) }
    else if (index === 6) { this.menuTile($r('app.media.ime_phrase'), '常用语', () => { this.utility = 8; }) }
    else if (index === 7) { this.menuTile($r('app.media.ime_emoji'), '表情', () => { this.utility = 2; }) }
    else if (index === 8) {
      if(this.actorActive){this.menuTile($r('app.media.ime_camera'),'文字卡片',()=>{inputSession.actorTextCard();},!this.actorBlocked&&!this.privacyRestricted)}
      else {this.menuTile($r('app.media.ime_camera'), '拍照输入', () => {}, false, '待接入')}
    }
    else if (index === 9) { this.menuTile($r('app.media.ime_language'), '繁体输入', () => {}, false, '待接入') }
    else if (index === 10) { this.menuTile($r('app.media.ime_swipe'), '上滑输入', () => { inputSession.toggleKeyOption('swipeSymbols'); }, true, '状态') }
    else { this.menuTile($r('app.media.ime_language'), '英文联想', () => {}, false, '待接入') }
  }

  @Builder
  commonTools() {
    Scroll() {
      Column({ space: 0 }) {
        Row() { ForEach([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11].slice(0, this.menuSplit(12)), (index: number) => { this.commonTool(index) }, (index: number) => index.toString()) }
        if (this.menuSplit(12) < 12) {
          Row() { ForEach([0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11].slice(this.menuSplit(12)), (index: number) => { this.commonTool(index) }, (index: number) => index.toString()) }
        }
      }.width(Math.max(this.keyboardWidth, (this.menuTileSize() + 24) * this.menuSplit(12)))
    }.width('100%').height((this.menuTileSize() + 12) * (this.menuSplit(12) === 12 ? 1 : 2)).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
      .align(Alignment.TopStart)
  }

  @Builder
  inputTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_keyboard'), '26键', () => { this.inputMode(true); }, this.connected && !this.password && !this.pendingCommit) }
    else if (index === 1) { this.menuTile($r('app.media.ime_number'), '9键', () => {}, false, '待接入') }
    else { this.menuTile($r('app.media.ime_handwrite'), '手写输入法', () => {}, false, '待接入') }
  }

  @Builder
  floatingHandle() {
    Row({ space: 4 }) {
      Button('−').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(Color.Transparent).accessibilityText('缩小悬浮键盘')
        .onClick(() => { panelLayout.resize(-0.1); })
      Row() { Text('━━━━').fontSize(16).fontColor(MUTED) }
        .height(24).layoutWeight(5).justifyContent(FlexAlign.Center).accessibilityText('拖动悬浮键盘')
        .gesture(PanGesture().onActionStart(() => { panelLayout.beginMove(); })
          .onActionUpdate((event: GestureEvent) => { panelLayout.drag(event.offsetX, event.offsetY); })
          .onActionEnd(() => { panelLayout.endMove(); })
          .onActionCancel(() => { panelLayout.endMove(); }))
      Button('+').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(Color.Transparent).accessibilityText('放大悬浮键盘')
        .onClick(() => { panelLayout.resize(0.1); })
      Button('↙').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(Color.Transparent).accessibilityText('恢复固定键盘')
        .onClick(() => { panelLayout.select('standard'); })
    }.height(24).width('100%')
  }

  @Builder
  numberPad() {
    Row({ space: 6 }) {
      Column({ space: 6 }) {
        ForEach(['+', '-', '×', '÷'], (value: string) => {
          Button(value, { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(22)
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
        }, (value: string) => value)
      }.layoutWeight(1)
      Column({ space: 6 }) {
        ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[], index: number) => {
          Row({ space: 6 }) {
            ForEach(row, (value: string) => {
              Button(value, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(25)
                .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
                .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
            }, (value: string) => value)
          }.width('100%').height(this.keyHeight)
        }, (row: string[], index: number) => index.toString())
        Row({ space: 6 }) {
          Button('返回', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(14)
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .onClick(() => { this.layer = 0; })
          Button('0', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(25)
            .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('0'); })
          Button('00', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(22)
            .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('00'); })
        }.height(this.keyHeight).width('100%')
      }.layoutWeight(3.6)
      Column({ space: 6 }) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(25)
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.actorActive)).accessibilityText('删除光标前的文字；左滑选删，上滑清空，右拉恢复')
          .onTouch((event:TouchEvent)=>{this.deleteTouch(event);})
          .onClick(() => { this.deleteClick(); })
          .gesture(LongPressGesture({ duration:this.actorActive?this.holdDelay:500, repeat: true }).onAction(() => { this.deleteClick(true); }))
        Button('.', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(25)
          .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('.'); })
        Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight * 2 + 6).width('100%').fontSize(17)
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { inputSession.enter(); })
      }.layoutWeight(1.2)
    }.width('100%').layoutWeight(1).alignItems(VerticalAlign.Center)
  }

  @Builder
  expandedCandidates() {
    Column({ space: 8 }) {
      Grid(this.expandedScroller) {
        if(this.actorActive){
          ForEach(this.actorRows,(row:LiveRow,index:number)=>{
            GridItem(){Button(inputSession.actorCandidateLabel(row),{type:ButtonType.Normal}).height(54).width('100%').fontSize(this.candidateFont()).fontFamily(this.actorFont).fontColor(index===0?ACCENT:INK).backgroundColor(KEY).keySurface().pressMotion().focusable(false)
              .enabled(this.connected&&!this.actorBlocked).onClick(()=>{inputSession.selectActorCandidate(row);this.expanded=false;this.utility=0;})
              .gesture(LongPressGesture().onAction(()=>{this.actorCandidateActions(row);}))}
          },(row:LiveRow)=>row.revision+':'+row.id+':'+row.text)
        }else{
        ForEach(this.candidates, (candidate: CandidateToken, index: number) => {
          GridItem() {
            Button({ type: ButtonType.Normal }) {
              Text(candidate.text).fontSize(this.candidateFont()).fontColor(index === 0 ? ACCENT : INK).maxLines(2)
                .textOverflow({ overflow: TextOverflow.Ellipsis })
            }.height(54).width('100%').backgroundColor(KEY).keySurface()
              .padding({ left: 8, right: 8 }).pressMotion().focusable(false).accessibilityText(candidate.text)
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && (!this.chinese || this.rimeReady))
              .onClick(() => { inputSession.selectCandidate(candidate); this.expanded = false; this.utility = 0; })
          }
        }, (row: CandidateToken) => `${row.generation}:${row.session}:${row.revision}:${row.index}:${row.text}`)
        }
      }.columnsTemplate('1fr '.repeat(Math.max(2, Math.min(6, Math.floor(this.keyboardWidth / 152)))).trim())
        .columnsGap(6).rowsGap(6).width('100%').layoutWeight(1).scrollBar(BarState.Auto)
        .onReachEnd(() => { inputSession.loadMoreCandidates(); })
        .onScrollStop(() => { if (this.expandedScroller.isAtEnd()) inputSession.loadMoreCandidates(); })
      Text(this.candidatesLoading ? '正在加载候选…' : this.hasNext ? '向上滑动查看更多候选' : '全部候选已显示')
        .fontSize(12).fontColor(MUTED).height(18)
    }.width('100%').layoutWeight(1).padding({ top: 8 })
  }

  @Builder
  toolTabs() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22).rotate({ angle: 90 })
      }.width(38).height(34).borderRadius(999).padding(0)
        .backgroundColor(KEY).pressMotion().focusable(false).accessibilityText('返回键盘')
        .onClick(() => { this.utility = 0; })
      Blank().layoutWeight(1)
      Stack({ alignContent: Alignment.Start }) {
        Row() {
          Blank().width(this.toolTabWidth()).height(28).backgroundColor(KEY).borderRadius(999)
            .translate({ x: this.toolPosition * (this.toolTabWidth() + 6) })
        }.width('100%').height(34).padding({ left: 4, right: 4 })
        Row({ space: 6 }) {
          ForEach(['常用功能', '输入方式', '键盘模式'], (label: string, index: number) => {
            Button(label, { type: ButtonType.Normal }).height(34).width(this.toolTabWidth()).fontSize(14)
              .fontWeight(this.toolTab === index ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(this.toolTab === index ? INK : MUTED).backgroundColor(Color.Transparent)
              .borderRadius(999).padding(0).pressMotion().focusable(false)
              .accessibilityText(label).onClick(() => { this.toolSwiper.changeIndex(index, true); })
          }, (label: string) => label)
        }.padding({ left: 4, right: 4 })
      }.width(this.toolTabWidth() * 3 + 20).height(34).backgroundColor(FUNCTION_KEY).borderRadius(999)
        .shadow({ radius: 1.25, color: KEY_SHADOW, offsetX: 0, offsetY: 2 })
      Blank().layoutWeight(1)
      Blank().width(38)
    }.width('100%').height(34)
  }

  private toolTabWidth(): number {
    return Math.min(112, (this.keyboardWidth - 108) / 3);
  }

  @Builder
  toolPage(tab: number) {
    Column({ space: 8 }) {
      Scroll() {
        Column({ space: 10 }) {
          if (tab === 0) {
            this.commonTools()
          } else if (tab === 1) {
            Column({ space: 0 }) {
              Row() {
                ForEach([0, 1, 2].slice(0, this.menuSplit(3)), (index: number) => { this.inputTool(index) }, (index: number) => index.toString())
              }
              if (this.menuSplit(3) < 3) {
                Row() { ForEach([0, 1, 2].slice(this.menuSplit(3)), (index: number) => { this.inputTool(index) }, (index: number) => index.toString()) }
              }
              Button('词库与云候选').height(32).backgroundColor(Color.Transparent).fontColor(MUTED)
                .pressMotion().focusable(false).onClick(() => { this.utility = 4; })
            }.width('100%')
          } else {
            this.layoutOptions()
          }
        }.width('100%').padding({ top: 4, bottom: 8 })
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
    }.width('100%').layoutWeight(1)
  }

  @Builder
  tools() {
    Swiper(this.toolSwiper) {
      this.toolPage(0)
      this.toolPage(1)
      this.toolPage(2)
    }.width('100%').layoutWeight(1).index(this.toolTab).indicator(false).loop(false)
      .duration(220).curve(Curve.EaseOut).onChange((index: number) => { this.toolTab = index; })
      .onContentDidScroll((_selected: number, index: number, position: number, _length: number) => {
        this.toolPosition = Math.max(0, Math.min(2, index - position));
      })
      .onAnimationEnd((index: number) => { this.toolPosition = index; })
  }

  @Builder
  emoji() {
    Column({ space: 8 }) {
      Scroll() {
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach(['😀', '😄', '😊', '🥰', '😍', '😎', '🤔', '😂', '🥹', '😭', '😅', '😴', '👍', '👏', '🙏', '💪', '❤️', '🎉', '🌹', '✨', '✅', '💡', '☀️', '🎂'], (value: string) => {
            Button(value, { type: ButtonType.Normal }).width(52).height(50).fontSize(27)
              .backgroundColor(Color.Transparent).pressMotion().focusable(false).enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))
              .onClick(() => { inputSession.insert(value); })
          }, (value: string) => value)
        }.width('100%')
      }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
      Button('返回键盘').pressMotion().focusable(false).fontColor(ACCENT).backgroundColor(KEY)
        .onClick(() => { this.utility = 0; })
    }.width('100%').layoutWeight(1)
  }

  @Builder
  voiceMainKeyboard(){
    Column({space:12}){
      Text(this.voicePhase==='recording'?'正在听你说…':'语音主键盘').fontSize(24).fontColor(INK)
      Button(this.voicePhase==='recording'?'点击结束 / 松开发送':'🎙 点击或按住说话').width('85%').height(90).enabled(this.connected&&this.editorVerified&&!this.password&&(this.voicePhase==='idle'||this.voicePhase==='recording')).fontSize(22)
        .gesture(GestureGroup(GestureMode.Exclusive,
          LongPressGesture({duration:this.holdDelay}).onAction(()=>{if(this.voicePhase==='idle')inputSession.startVoice(true);}).onActionEnd(()=>{inputSession.releaseVoiceHold();}).onActionCancel(()=>{inputSession.cancelVoiceHold();}),
          TapGesture().onAction(()=>{if(this.voicePhase==='idle')inputSession.startVoice(false);else if(this.voicePhase==='recording')inputSession.stopVoice();})
        ))
      Progress({value:this.voiceLevel*100,total:100,type:ProgressType.Linear}).width('80%')
      Button('返回文字键盘').onClick(()=>{inputSession.setMainInputMode('text');})
      Text(this.password?'密码框不可使用语音':'识别后继续停留在语音键盘；文字草稿仍通过同一事务确认。').fontSize(12).fontColor(MUTED)
    }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
  }
  @Builder
  voicePanel() {
    Column({ space: 16 }) {
      if(this.actorEnabled&&this.voicePhase==='review'&&this.speechWords.length){
        Scroll(){Row(){ForEach(this.speechWords,(word:SpeechWord,index:number)=>{
          Button(word.original).onClick(()=>{const revision=this.speechWordRevision;ActionSheet.show({title:'词级替代（仅键盘草稿）',message:'仅修改本次 ASR 草稿，不替换宿主已提交文字。',sheets:[word.original].concat(word.alternatives).map((value:string,choice:number):SheetInfo=>({title:value,action:()=>{if(this.speechWordRevision===revision)inputSession.voiceWord(revision,index,choice);}}))});})
        })}}.height(40).scrollable(ScrollDirection.Horizontal)
      }
      if (this.speechSuggestion) {
        Text('迟到润色建议（未采用）：' + this.speechSuggestion).fontSize(14).fontColor(MUTED).maxLines(3)
      }
      if (this.voicePhase === 'review' || this.voicePhase === 'inserting') {
        Scroll() { Text(this.voiceText).fontSize(22).fontColor(INK).width('100%') }
          .width('100%').layoutWeight(1).padding(12)
        Row({ space: 12 }) {
          Button('重新输入').pressMotion().focusable(false).enabled(this.voicePhase === 'review')
            .fontColor(INK).backgroundColor(KEY).onClick(() => { inputSession.cancelVoice(); })
          Button(this.voicePhase === 'inserting' ? '正在写入' : '确认写入').pressMotion().focusable(false)
            .enabled(this.voicePhase === 'review').fontColor('#FFFFFF').backgroundColor(ACCENT)
            .onClick(() => { inputSession.confirmVoice(); })
        }
      } else {
        if (this.voiceText) {
          Scroll() { Text(this.voiceText).fontSize(22).fontColor(INK).width('100%') }
            .width('100%').layoutWeight(1).padding(12)
        }
        Text(this.voicePhase === 'recording' ? '正在听你说' : this.voicePhase === 'processing' ? '正在识别…' : '正在准备…')
          .fontSize(22).fontColor(INK)
        if (this.voicePhase === 'recording') {
          Progress({ value: this.voiceLevel * 100, total: 100, type: ProgressType.Linear })
            .width('64%').color(ACCENT).backgroundColor(FUNCTION_KEY)
          Button('说完了').pressMotion().focusable(false).fontColor('#FFFFFF').backgroundColor(ACCENT)
            .onClick(() => { inputSession.stopVoice(); })
        }
        Button('返回键盘').pressMotion().focusable(false).fontColor(MUTED).backgroundColor(Color.Transparent)
          .onClick(() => { inputSession.cancelVoice(); })
      }
    }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center).padding(12)
  }

  @Builder
  glideInput(){
    Column({space:8}){
      Text('在三行字母区域滑行；选择建议会替换当前草稿并写入').fontSize(12).fontColor(MUTED)
      Column(){
        ForEach(['qwertyuiop','asdfghjkl','zxcvbnm'],(row:string,index:number)=>{
          Row(){ForEach(row.split(''),(key:string)=>{Text(key).layoutWeight(1).fontSize(20).textAlign(TextAlign.Center).fontColor(INK)})}
            .width(index===0?'100%':index===1?'90%':'70%').height(40)
        })
      }.width(this.keyboardWidth).height(120).backgroundColor(KEY).borderRadius(10)
        .onTouch((event:TouchEvent)=>{
          if(!this.actorActive||this.actorBlocked)return;
          if(event.type===TouchType.Down){this.glidePoints=[];this.glideOverflow=false;}
          if((event.type===TouchType.Down||event.type===TouchType.Move)&&event.touches.length){
            if(this.glidePoints.length>=256)this.glideOverflow=true;
            else this.glidePoints.push({x:Math.max(0,Math.min(1,event.touches[0].x/this.keyboardWidth)),y:Math.max(0,Math.min(1,event.touches[0].y/120))});
          }
          if(event.type===TouchType.Up&&!this.glideOverflow)inputSession.submitActorGlide(this.glidePoints.slice());
          if(event.type===TouchType.Cancel)this.glidePoints=[];
        })
      this.candidateBar()
      Button('返回键盘').height(32).backgroundColor(KEY).fontColor(INK).pressMotion().onClick(()=>{this.utility=0;})
    }.width(this.keyboardWidth).layoutWeight(1)
  }
  private candidateFont():number { return [17,21,25][this.candidateSize]||21; }
  @Builder
  draftEditor() {
    Row({space:0}) {
      Button('‹').fontSize(16).height(26).width(30).focusable(false).onClick(()=>{inputSession.actorMoveCursor(-1);})
      Scroll() {
        Row({space:0}) {
          ForEach(Array.from(this.preedit),(letter:string,index:number)=>{
            Button((this.draftCursor===index?'│':'')+letter).height(26).padding({left:2,right:2}).fontSize(14).fontColor(ACCENT).backgroundColor(Color.Transparent).focusable(false)
              .onClick(()=>{inputSession.actorDraftCursor(index);})
          },(letter:string,index:number)=>index.toString()+letter)
          Button(this.draftCursor<0||this.draftCursor===Array.from(this.preedit).length?'│':'末尾').height(26).fontSize(14).focusable(false)
            .onClick(()=>{inputSession.actorDraftCursor(Array.from(this.preedit).length);})
        }
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).constraintSize({maxWidth:220})
      Button('›').fontSize(16).height(26).width(30).focusable(false).onClick(()=>{inputSession.actorMoveCursor(1);})
    }
  }
  @Builder
  kaomojiPanel() {
    Column({space:4}) {
      Scroll() {
        Row({space:4}) {
          ForEach(['最近'].concat(KAOMOJI.map((group:KaomojiCategory)=>group.name)),(category:string)=>{
            Button(category).height(32).fontSize(14).backgroundColor(this.kaomojiCategory===category?ACCENT:KEY).fontColor(this.kaomojiCategory===category?'#FFFFFF':INK).focusable(false).onClick(()=>{this.kaomojiCategory=category;})
          })
        }
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).width('100%')
      Scroll() {
        Column({space:4}) {
          if(kaomojiValues(this.kaomojiCategory,this.kaomojiRecent).length===0){Text('暂无最近使用').fontSize(14).fontColor(MUTED)}
          ForEach(kaomojiValues(this.kaomojiCategory,this.kaomojiRecent),(value:string)=>{
            Button(value).height(38).width('100%').fontSize(18).backgroundColor(KEY).fontColor(INK).focusable(false)
              .enabled(this.actorActive&&!this.actorBlocked&&!this.preedit).onClick(()=>{inputSession.insertKaomoji(value);})
          })
        }.width('100%')
      }.layoutWeight(1).width('100%')
      Button('返回键盘').height(32).focusable(false).onClick(()=>{this.utility=0;})
    }.width(this.keyboardWidth).layoutWeight(1)
  }
  private headerHint(): string {
    if (this.previewId) return (this.previewArmed ? '松开输入「' : '松开取消「') + this.previewSymbol + '」';
    if (this.symbolFeedback) return this.symbolFeedback;
    if (this.preedit) return this.preedit;
    if (this.connected && this.chinese && !this.rimeReady && this.status === '可输入') return '正在准备中文输入…';
    if (this.status === '可输入' || this.status === 'Rime 拼音') return this.swipeSymbols ? '长按或上滑按键，输入上方符号' : '长按按键，输入上方符号';
    return this.status;
  }

  build() {
    Column({ space: 6 }) {
      if (this.keyboardLayout === 'floating') { this.floatingHandle() }
      Column({ space: 6 }) {
      Column({ space: 0 }) {
        if (this.previewId || this.symbolFeedback || this.preedit || this.pendingCommit ||
          (this.connected && this.voicePhase === 'idle' && this.utility === 0 && this.layer === 0 && this.rimeReady) ||
          (this.status !== '可输入' && this.status !== 'Rime 拼音' && this.status !== '等待输入框') ||
          (this.connected && this.chinese && !this.rimeReady)) {
          if(this.actorActive && this.preedit && !this.preeditCandidates){ this.draftEditor() }
          else { Row() {
            Text(this.preeditCandidates && this.preedit ? '拼音可点击定位编辑' : this.headerHint())
              .fontSize(12).fontColor(MUTED).maxLines(1)
              .textOverflow({ overflow: TextOverflow.Ellipsis }).layoutWeight(1)
          }.height(14).width('100%').padding({ left: 8, right: 8 }) }
        }
        if (this.utility >= 3) { this.shortcutEditorHeader() }
        else if (this.utility === 1) { this.toolTabs() }
        else if (this.commitNeedsConfirmation) { this.pendingBar() }
        else if ((this.actorActive || this.candidates.length > 0 || this.actorRows.length > 0) && this.voicePhase === 'idle') { this.candidateBar() }
        else { this.keyboardToolbar() }
      }.height(this.actorActive && this.preedit && !this.preeditCandidates ? 64 : 48).width(this.keyboardWidth)
        .justifyContent(FlexAlign.End)
      if (this.voicePhase !== 'idle' && !this.voiceHolding) { this.voicePanel() }
      else if (this.mainInputMode==='voice' && this.utility===0) { this.voiceMainKeyboard() }
      else if (this.utility === 3) { this.shortcutEditor() }
      else if (this.utility === 4) { this.keyboardSettings() }
      else if (this.utility === 5) { this.clipboardPanel() }
      else if (this.utility === 6) { this.polishPanel() }
      else if (this.utility === 7) { this.fontPanel() }
      else if (this.utility === 8) { this.phrasePanel() }
      else if (this.utility === 9) { this.glideInput() }
      else if (this.utility === 10) { this.actorHistory() }
      else if (this.utility === 11) { this.translationInput() }
      else if (this.utility === 12) { this.handwritingInput() }
      else if (this.utility === 13) { this.kaomojiPanel() }
      else if (this.utility === 14) { this.aiPanel() }
      else if (this.utility === 1) { this.tools() }
      else if (this.utility === 2) { this.emoji() }
      else if (this.expanded && (this.candidates.length > 0 || this.actorRows.length > 0)) { this.expandedCandidates() }
      else if (this.actorActive && this.chinese && this.proConfig().t9 && !(this.proConfig().scheme||'full').startsWith('wubi') && this.layer === 0) { this.actorT9() }
      else if (this.layer === 1) { this.numberPad() }
      else {
        Column({ space: 7 }) {
          if(this.actorActive&&this.layer===2){Row(){ForEach(this.pageSymbols,(symbol:string)=>{Button(symbol).layoutWeight(1).height(34).enabled(!this.actorBlocked).onTouch((event:TouchEvent)=>{this.symbolTouch(event);}).onClick(()=>{inputSession.actorSymbolInput('page',symbol,(symbols:string[])=>{this.acceptSymbols('page',symbols);});})})}.width('100%')}
          if (this.showNumberRow && this.numberRowEnabled) { this.digitRow() }
          Stack(){
            Column({space:7}){this.keyRow(0);this.keyRow(1);this.keyRow(2)}
            if(this.actorActive&&this.layer===0&&this.letterMode===LetterGestureMode.OverlayHandwriting&&this.proConfig().handwriting){
              Canvas(this.inkContext).width('100%').height(this.keyHeight*3+14).backgroundColor(Color.Transparent)
                .responseRegion([{x:0,y:0,width:'100%',height:this.keyHeight*2+7},{x:this.keyWidth*1.5+this.keyGap(),y:2*(this.keyHeight+7),width:Math.max(1,this.keyboardWidth-2*(this.keyWidth*1.5+this.keyGap())),height:this.keyHeight}])
                .onReady(()=>{this.drawInk();}).onAreaChange((_old:Area,area:Area)=>{this.inkWidth=Math.max(1,parseFloat(area.width.toString()));this.inkHeight=Math.max(1,parseFloat(area.height.toString()));this.drawInk();})
                .onTouch((event:TouchEvent)=>{this.inkTouch(event);})
            }
          }
          this.bottomRow()
        }.width(this.keyboardWidth)
          .layoutWeight(1).justifyContent(FlexAlign.End)
      }
      }.width(this.keyboardWidth).layoutWeight(1)
    }.width('100%').height('100%').padding({ left: 6, right: 6, top: 4, bottom: 8 }).backgroundColor(BACKGROUND)
      .alignItems(this.keyboardLayout === 'onehand' ? (this.actorActive&&this.actorLeftHand?HorizontalAlign.Start:HorizontalAlign.End) : HorizontalAlign.Center)
      .borderRadius(this.keyboardLayout === 'floating' ? 12 : 0).clip(true)
  }
}

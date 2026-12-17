import { DEFAULT_HEIGHT, DIGIT_HEIGHT, DIGIT_PADDING_SAVING, ROW_GAP, KEY_GAP, HEADER_HEIGHT, PREEDIT_HEIGHT, CANDIDATE_HEIGHT, KEYBOARD_CHROME, SPACE_VOICE_DELAY } from '../inputmethod/KeyboardMetrics';
import { curves } from '@kit.ArkUI';
import { inputMethod } from '@kit.IMEKit';
import { FrameCallback } from '@kit.ArkUI';
import { displayPinyin, slideIntent } from '../inputmethod/PanelPresentation';
import { systemDateTime } from '@kit.BasicServicesKit';
import { util } from '@kit.ArkTS';
import { RecordingStyle } from '../inputmethod/VoiceClient';
import { imeStorage, inputSession } from '../inputmethod/InputSession';
import { panelLayout } from '../inputmethod/PanelLayout';
import { LiveRow, LivePoint, LiveProConfig, LiveStudio, LiveSnippet } from '../imeactor/ImeLiveController';
import { SpeechWord } from '../imeactor/ImeSpeechDraft';
import { ImePhraseCatalog } from '../imeactor/ImePhraseCatalog';
import { KAOMOJI, KaomojiCategory, kaomojiValues } from '../inputmethod/Kaomoji';
import { SymbolGesture, letterSymbol, digitSymbol, symbolRows, localizedSymbol, liveSymbolHint } from '../inputmethod/SymbolGesture';
import { KeyHoldGesture } from '../inputmethod/KeyHoldGesture';
import { LetterGestureMode } from '../inputmethod/LetterGestureMode';
import { ImeTheme } from '../inputmethod/ImeTheme';
import { CandidateHandle, FractionalDrag, GestureFeedback, viewportPage, ClipboardSuggestion, DraftRun, draftRuns, draftDisplayLabel } from '../inputmethod/FrontendPolicy';
import { ClipboardEntry } from '../inputmethod/ClipboardHistory';

const DURATION_PRESS_MS: number = 120;
class ImePresentationFrame extends FrameCallback {
  private apply: () => void;
  constructor(apply: () => void) { super(); this.apply = apply; }
  onFrame(_time: number): void { this.apply(); }
}

interface InkDisplay { x:number; y:number; time:number; tick:number; width:number; }

const BACKGROUND: Resource = ImeTheme.keyboard;
const KEY: Resource = ImeTheme.key;
const FUNCTION_KEY: Resource = ImeTheme.functionKey;
const INK: Resource = ImeTheme.label;
const MUTED: Resource = ImeTheme.secondary;
const ACCENT: Resource = ImeTheme.accent;
const KEY_SHADOW: Resource = ImeTheme.shadow;
const KEY_STROKE: Resource = ImeTheme.stroke;
const ACTION_KEY: Resource = ImeTheme.action;
const STATUS_READY: Resource = ImeTheme.ready;
const STATUS_LOCAL: Resource = ImeTheme.local;
const SEPARATOR: Resource = ImeTheme.separator;
const VOICE_SURFACE: Resource = ImeTheme.voice;
const VOICE_PRIMARY: Resource = ImeTheme.voicePrimary;
const VOICE_ON_PRIMARY: Resource = ImeTheme.voiceLabel;
const VOICE_RECORDING: Resource = ImeTheme.recording;
const VOICE_WAVE: Resource = ImeTheme.wave;
const VOICE_TEAL: Resource = ImeTheme.teal;
const VOICE_BLUE: Resource = ImeTheme.blue;
const PANEL_SURFACE: Resource = ImeTheme.panel;
const PANEL_ELEVATED: Resource = ImeTheme.elevated;
const PANEL_SELECTED: Resource = ImeTheme.selected;

// ---------------------------------------------------------------------------
// 头部固定分区与字形尺寸（纯函数，无 ArkUI 依赖；app/scripts/harmony-ime-header-layout.test.mjs
// 直接抽取本标记块在 Node 中执行，确保测试验证的是真实 policy 而非复制品）。
const HEADER_BODY_HEIGHT: number = HEADER_HEIGHT;
// @harmony-header-geometry begin
export function headerPartition(): number[] {
  return [HEADER_HEIGHT, CANDIDATE_HEIGHT, PREEDIT_HEIGHT];
}

export function modeControlWidth(keyboardWidth: number): number {
  // Brand/tools and dismiss remain visible. The optional voice-polish entry
  // uses 112vp (104vp capsule + 8vp gap); narrow windows keep it in Tools.
  const sideButtons = keyboardWidth >= 360 ? 200 : keyboardWidth >= 300 ? 88 : 68;
  return Math.max(0, Math.min(144, keyboardWidth - sideButtons));
}

export function rawPreeditWidth(keyboardWidth: number): number {
  // The encoding owns the top row; only its 42vp clear action shares its width.
  return Math.max(0, keyboardWidth - 42);
}

/** 主标签字号：下限 12，上限 min(用户字号(+符号 2), 行高*0.46)。 */
export function glyphPrimarySize(configuredFontSize: number, keyHeight: number, symbol: boolean): number {
  const requested = symbol ? configuredFontSize + 2 : configuredFontSize;
  return Math.max(12, Math.min(requested, keyHeight * 0.46, symbol ? 21 : 20));
}

/** Top-centred secondary label. */
export function glyphSecondarySize(keyHeight: number): number {
  return Math.max(8, Math.min(11, keyHeight * 0.25));
}

/** Shift/Del/Enter 等功能文字：按行高封顶，上限 25。 */
export function glyphFunctionSize(keyHeight: number): number {
  return Math.max(11, Math.min(25, keyHeight * 0.48));
}
// @harmony-header-geometry end

// Pure UI policy, extracted from this source by harmony-ime-voice-ui.test.mjs.
// @harmony-voice-ui begin
export function modeThumbWidth(controlWidth: number): number {
  return Number.isFinite(controlWidth) ? Math.max(0, controlWidth - 6) / 3 : 0;
}

export function modeThumbOffset(controlWidth: number, selected: number): number {
  const index = Number.isFinite(selected) ? Math.max(0, Math.min(2, Math.trunc(selected))) : 0;
  return index * modeThumbWidth(controlWidth);
}

export function voiceStartAllowed(fullAccess: boolean, connected: boolean, editorVerified: boolean,
  password: boolean, pendingCommit: boolean, preedit: string, phase: string,
  writeInFlight: boolean, commitNeedsConfirmation: boolean): boolean {
  return fullAccess && connected && editorVerified && !password && !pendingCommit && !preedit &&
    phase === 'idle' && !writeInFlight && !commitNeedsConfirmation;
}

export function voiceEditAllowed(connected: boolean, editorVerified: boolean, password: boolean,
  pendingCommit: boolean, phase: string, holding: boolean, chinese: boolean, rimeReady: boolean,
  writeInFlight: boolean, commitNeedsConfirmation: boolean): boolean {
  // Local editor actions stay available in BASIC; recording never edits the host.
  return connected && editorVerified && !password && !pendingCommit && phase === 'idle' && !holding &&
    (!chinese || rimeReady) && !writeInFlight && !commitNeedsConfirmation;
}

export function voiceAmplitude(level: number, phase: string): number {
  return phase === 'recording' && Number.isFinite(level) ? Math.max(0, Math.min(1, level)) : 0;
}

export function voiceSamples(previous: number[], level: number, phase: string): number[] {
  const next: number[] = [];
  // Always return seven fresh finite samples; leaving recording clears history.
  for (let index = 0; index < 6; index++) {
    next.push(voiceAmplitude(previous[index + 1], phase));
  }
  next.push(voiceAmplitude(level, phase));
  return next;
}

export function voiceBarHeight(level: number, phase: string, index: number, count: number, maxHeight: number): number {
  const ceiling = Number.isFinite(maxHeight) ? Math.max(0, maxHeight) : 0;
  const base = Math.min(3, ceiling);
  const center = (count - 1) / 2;
  const profile = Math.max(0, 1 - Math.abs(index - center) / (center + 3));
  return base + (ceiling - base) * voiceAmplitude(level, phase) * profile;
}

export function voiceWaveHeight(bodyHeight: number, holding: boolean): number {
  if (!Number.isFinite(bodyHeight)) return 0;
  return holding ? Math.max(0, Math.min(32, bodyHeight - 44)) : voiceControlHeight(bodyHeight, true);
}

export function voiceWaveScale(bodyHeight: number, holding: boolean): number {
  return holding ? 1 : Math.min(1, voiceWaveHeight(bodyHeight, false) / 59);
}

export function voiceBodyHeight(panelHeight: number, safeInset: number, floating: boolean): number {
  // Same fixed chrome as build(): 54 header + 6 gap + 4 top + 8 bottom.
  // Floating additionally owns a 24vp handle and 6vp gap. No native resize.
  if (!Number.isFinite(panelHeight) || !Number.isFinite(safeInset)) return 0;
  return Math.max(0, panelHeight - KEYBOARD_CHROME - Math.max(0, safeInset) - (floating ? 30 : 0));
}

export function voiceFooterHeight(bodyHeight: number): number {
  return Number.isFinite(bodyHeight) ? Math.max(0, Math.min(44, bodyHeight * 0.28)) : 0;
}

export function voiceControlHeight(bodyHeight: number, recording: boolean): number {
  if (!Number.isFinite(bodyHeight)) return 0;
  // Reserve the footer first, then an 18vp caption and 4vp gap when they fit.
  const main = Math.max(0, bodyHeight - voiceFooterHeight(bodyHeight));
  return Math.max(0, Math.min(recording ? 96 : 60, main - (main >= 44 ? 22 : 0)));
}
// @harmony-voice-ui end

// @harmony-panel-ui begin
export function panelTileSize(width: number): number {
  // Fit both common-tool rows on phones while keeping at least three columns in compact windows.
  if (!Number.isFinite(width)) return 0;
  const columns = Math.max(3, Math.min(5, Math.floor(width / 66)));
  return Math.max(0, Math.min(88, Math.floor(width / columns) - 8));
}

export function panelCellWidth(width: number, maximumColumns: number): number {
  if (!Number.isFinite(width) || !Number.isFinite(maximumColumns)) return 0;
  const inner = Math.max(0, width - 16);
  const columns = Math.max(1, Math.min(Math.trunc(maximumColumns), Math.floor(inner / 70)));
  return Math.max(0, inner / columns - 6);
}

export function panelTabWidth(width: number): number {
  return Number.isFinite(width) ? Math.max(0, Math.min(104, (width - 96) / 3)) : 0;
}

export function panelLocalEditAllowed(connected: boolean, pending: boolean, chinese: boolean, ready: boolean,
  phase: string, holding: boolean, writing: boolean, confirmation: boolean): boolean {
  // Same local typing gate as the keyboard, plus busy/recovery protection.
  // BASIC and unverified editors still support ordinary local backspace.
  return connected && !pending && (!chinese || ready) && phase === 'idle' && !holding && !writing && !confirmation;
}

export function capsuleControlHeight(panelHeight: number): number {
  return Number.isFinite(panelHeight) ? Math.max(0, Math.min(56, (panelHeight - 28) * 0.45)) : 0;
}

export function capsuleReviewHeight(panelHeight: number): number {
  return Math.min(32, capsuleControlHeight(panelHeight));
}

export function capsuleRowGap(panelHeight: number): number {
  return Math.min(8, capsuleControlHeight(panelHeight) * 0.15);
}
// @harmony-panel-ui end

@Extend(Button)
function railKey() {
  .width('100%').layoutWeight(1).padding(0).fontSize(14).fontColor(INK)
    .backgroundColor(FUNCTION_KEY).borderRadius(8).focusable(false)
}

@Entry(imeStorage)
@Component
struct InputMethodPanel {
  @LocalStorageLink('connected') @Watch('onKeyHoldContextChanged') connected: boolean = false;
  @LocalStorageLink('status') @Watch('onHeaderNoticeChanged') status: string = '等待输入框';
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
  @LocalStorageLink('actorLeftHand') private actorLeftHand:boolean=false;
  @State private actorFont:string='HarmonyOS Sans';
  private presentationChanged():void{this.cancelLetterPointer();this.cancelSymbol(this.actorTouchId);this.glidePoints=[];this.glideOverflow=false;this.popupId='';this.popupText='';}
  @State private phraseQuery:string='';
  @State private phraseRecent: string[] = [];
  private quickPhrases(): string[] {
    const defaults = ['你好！', '谢谢！', '好的，收到。', '请稍等一下。', '稍后回复你。', '辛苦了！'];
    return this.phraseRecent.concat(defaults.filter((text: string) => !this.phraseRecent.includes(text))).slice(0, 10);
  }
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
  @LocalStorageLink('actorRows') @Watch('collapseEmptyCandidates') actorRows: LiveRow[] = [];
  @LocalStorageLink('actorStudio') @Watch('studioChanged') actorStudio:LiveStudio={raw:'',source:'zh',target:'en',preview:'',status:'',ink:[]};
  private inkContext?: CanvasRenderingContext2D;
  private handwritingContext(): CanvasRenderingContext2D {
    if (!this.inkContext) this.inkContext = new CanvasRenderingContext2D(new RenderingContextSettings(true));
    this.inkVisible = true;
    return this.inkContext;
  }
  private inkWidth:number=1;private inkHeight:number=1;private inkDrawing:boolean=false;private inkStrokes:LivePoint[][]=[];
  private inkNow():number{return systemDateTime.getUptime(systemDateTime.TimeType.STARTUP);}
  private inkDisplay:InkDisplay[][]=[];
  private inkFadeTimer:number=-1;
  private inkVisible:boolean=true;
  private inkHardwarePressure:boolean=false;
  aboutToAppear(): void {
    this.inkVisible = true;
    const context = this.getUIContext();
    inputSession.bindPresentationFrame((apply: () => void): void => {
      context.postFrameCallback(new ImePresentationFrame(apply));
    });
  }
  @LocalStorageLink('inkWidth') inkThickness:number=3;
  @LocalStorageLink('inkColor') inkColor:number=0;
  @LocalStorageLink('inkFade') inkFade:boolean=true;
  @State private inkChoices: string[] = [];
  @State private wideInk: boolean = true;
  private inkTimer: number = -1;
  private inkRound: number = 0;

  private lockInk(): void {
    clearTimeout(this.inkTimer);
    this.inkRound++;
    this.inkChoices = [];
  }

  private finishStroke(): void {
    if (this.utility !== 12) {
      inputSession.actorHandwriting(this.inkStrokes);
      return;
    }
    if (this.inkDrawing || this.inkStrokes.length === 0) return;
    const round = this.inkRound;
    this.inkTimer = setTimeout(() => {
      if (this.inkDrawing || round !== this.inkRound || this.utility !== 12) return;
      const strokes = this.inkStrokes;
      this.inkStrokes = [];
      this.inkDisplay = [];
      this.drawInk();
      const epoch = this.frontendEpoch;
      inputSession.commitInk(strokes, () => epoch === this.frontendEpoch && this.utility === 12,
        (choices: string[]) => { if (round === this.inkRound) this.inkChoices = choices; });
    }, 450);
  }

  private studioChanged():void{if(this.utility===12)return;if(!this.inkDrawing&&JSON.stringify(this.inkStrokes)!==JSON.stringify(this.actorStudio.ink)){this.inkStrokes=this.actorStudio.ink.map((s:LivePoint[])=>s.map((p:LivePoint):LivePoint=>({x:p.x,y:p.y})));const now=this.inkNow();this.inkDisplay=this.inkStrokes.map((s:LivePoint[])=>s.map((p:LivePoint):InkDisplay=>({x:p.x,y:p.y,time:now,tick:0,width:this.inkThickness})));this.drawInk();}}
  private drawInk():void{
    clearTimeout(this.inkFadeTimer);if(!this.inkVisible||!this.inkContext)return;const c=this.inkContext;c.globalAlpha=1;c.clearRect(0,0,this.inkWidth,this.inkHeight);c.strokeStyle=['#2865ba','#252525','#a33b36'][Math.max(0,Math.min(2,this.inkColor))];c.lineCap='round';c.lineJoin='round';let animate=false;const now=this.inkNow();
    for(let index=0;index<this.inkDisplay.length;index++){const s=this.inkDisplay[index];if(!s.length)continue;const age=now-s[s.length-1].time;const active=this.inkDrawing&&index===this.inkDisplay.length-1;c.globalAlpha=this.inkFade&&!this.reducedMotion&&!active?Math.max(0.33,1-Math.max(0,age-700)/900):1;if(this.inkFade&&!this.reducedMotion&&!active&&age<1300)animate=true;
      if(s.length===1){c.beginPath();c.lineWidth=s[0].width;c.moveTo(s[0].x*this.inkWidth,s[0].y*this.inkHeight);c.lineTo(s[0].x*this.inkWidth+0.1,s[0].y*this.inkHeight+0.1);c.stroke();}
      for(let i=1;i<s.length;i++){c.beginPath();c.lineWidth=(s[i-1].width+s[i].width)/2;c.moveTo(s[i-1].x*this.inkWidth,s[i-1].y*this.inkHeight);c.lineTo(s[i].x*this.inkWidth,s[i].y*this.inkHeight);c.stroke();}
    }c.globalAlpha=1;if(animate)this.inkFadeTimer=setTimeout(()=>{this.drawInk();},32);
  }
  private stopInk():void{this.lockInk();this.inkVisible=false;clearTimeout(this.inkFadeTimer);this.cancelSymbol(this.actorTouchId);this.actorTouch=undefined;this.actorTouchId='';this.glidePoints=[];this.letterConsumed=true;if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();}this.inkDrawing=false;}
  private inkTouch(event:TouchEvent):void{
    if(this.actorBlocked||(!this.actorActive&&this.utility!==12)||this.password||!this.editorVerified)return;
    if(event.touches.length>1){if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();this.inkDrawing=false;this.drawInk();}return;}
    const point=event.touches[0]||event.changedTouches[0];
    if(point&&(!Number.isFinite(point.x)||!Number.isFinite(point.y))){if(this.inkDrawing){this.inkStrokes.pop();this.inkDisplay.pop();this.inkDrawing=false;this.drawInk();}return;}
    if(event.type===TouchType.Down){this.lockInk();if(this.inkStrokes.length>=32||this.inkStrokes.reduce((n:number,s:LivePoint[])=>n+s.length,0)>=4096)return;this.inkHardwarePressure=false;this.inkDrawing=true;this.inkStrokes.push([]);this.inkDisplay.push([]);}
    if(this.inkDrawing&&point&&(event.type===TouchType.Down||event.type===TouchType.Move||event.type===TouchType.Up)){const s=this.inkStrokes[this.inkStrokes.length-1];if(s.length<256&&this.inkStrokes.reduce((n:number,s:LivePoint[])=>n+s.length,0)<4096){const x=Math.max(0,Math.min(1,point.x/this.inkWidth));const y=Math.max(0,Math.min(1,point.y/this.inkHeight));const d=this.inkDisplay[this.inkDisplay.length-1];const last=d.length?d[d.length-1]:undefined;const now=this.inkNow();const dt=last&&event.timestamp>last.tick&&last.tick>0?(event.timestamp-last.tick)/1000000:last?now-last.time:0;const speed=last&&dt>0?Math.sqrt(Math.pow((x-last.x)*this.inkWidth,2)+Math.pow((y-last.y)*this.inkHeight,2))/dt:0;const pressure=event.pressure;const hardware=event.sourceTool===SourceTool.Pen&&Number.isFinite(pressure)&&pressure>0&&pressure<=1;if(hardware&&pressure<1)this.inkHardwarePressure=true;const factor=hardware&&this.inkHardwarePressure?0.45+pressure*1.1:Math.max(0.45,Math.min(1.2,1.2/(1+speed*0.55)));const target=this.inkThickness*factor;s.push({x,y});d.push({x,y,time:now,tick:event.timestamp,width:last?last.width*0.65+target*0.35:target});}this.drawInk();}
    if(event.type===TouchType.Up&&this.inkDrawing){this.inkDrawing=false;this.finishStroke();this.drawInk();}
    if(event.type===TouchType.Cancel&&this.inkDrawing){this.inkDrawing=false;this.inkStrokes.pop();this.inkDisplay.pop();this.drawInk();}
  }
  private actorCursorSteps: number = 0;
  private actorCandidateActions(current:LiveRow):void{
    const row = this.actorCandidatePress;
    if (!row) return;
    const epoch = this.frontendEpoch;
    if(this.actorCandidateCancelled||!/^[1-9][0-9]*$/.test(row.id)||this.actorBlocked)return;
    this.actorCandidateCancelled = true;
    ActionSheet.show({title:row.text,message:'仅当前实验会话；个性化关闭时不可用',sheets:[
      {title:'屏蔽此候选',action:()=>{if(epoch===this.frontendEpoch)inputSession.actorCandidateAction(row,'block');}},
      {title:'临时降权',action:()=>{if(epoch===this.frontendEpoch)inputSession.actorCandidateAction(row,'lower');}},
      {title:'本会话置顶',action:()=>{if(epoch===this.frontendEpoch)inputSession.actorCandidateAction(row,'pin');}},
      {title:'取消置顶',action:()=>{if(epoch===this.frontendEpoch)inputSession.actorCandidateAction(row,'unpin');}}
    ]});
  }
  private actorTouch?: LivePoint;
  private actorTouchId: string = '';
  private glidePoints: LivePoint[] = [];
  private glideOverflow: boolean = false;
  @LocalStorageLink('enterLabel') enterLabel: string = '换行';
  @LocalStorageLink('chinese') @Watch('onKeyHoldContextChanged') chinese: boolean = true;
  @LocalStorageLink('preedit') @Watch('resetCandidateScroll') preedit: string = '';
  @LocalStorageLink('candidates') @Watch('collapseEmptyCandidates') candidates: string[] = [];
  @LocalStorageLink('candidateHandles') candidateHandles: CandidateHandle[] = [];
  @LocalStorageLink('clipboardSuggestions') clipboardSuggestions: ClipboardSuggestion[] = [];
  @LocalStorageLink('imeReducedMotion') reducedMotion: boolean = false;
  @LocalStorageLink('imeHighContrast') highContrast: boolean = false;
  @LocalStorageLink('imeHaptic') haptic: boolean = false;
  @LocalStorageLink('feedbackProfile') feedbackProfile: number = 1;
  @State private candidatePage: number = 0;
  @State private singles: boolean = false;
  @State private editingDraft: boolean = false;
  @State private voiceZone: string = '';
  private voiceOrigin: number = 0;
  private panelLeft: number = 0;
  private encodingLabel(): string {
    return this.chinese && (!this.actorActive || (this.proConfig().scheme || 'full') === 'full') ? displayPinyin(this.preedit) : this.preedit;
  }
  private filteredHandles(): CandidateHandle[] {
    return this.singles ? this.candidateHandles.filter((row: CandidateHandle) => Array.from(row.text).length === 1) : this.candidateHandles;
  }
  private filteredActorRows(): LiveRow[] {
    const words = this.actorRows.filter((row: LiveRow) => !row.id.startsWith('t9:'));
    return this.singles ? words.filter((row: LiveRow) => Array.from(row.text).length === 1) : words;
  }
  private candidateCount(): number { return this.actorActive ? this.filteredActorRows().length : this.filteredHandles().length; }
  private candidatePageIndex(): number { return viewportPage(this.candidatePage, this.candidateCount()); }
  private visibleHandles(expanded: boolean): CandidateHandle[] {
    const start = expanded ? this.candidatePageIndex() * 24 : 0;
    return (expanded ? this.filteredHandles() : this.candidateHandles).slice(start, start + 24);
  }
  private visibleActorRows(expanded: boolean): LiveRow[] {
    const start = expanded ? this.candidatePageIndex() * 24 : 0;
    return (expanded ? this.filteredActorRows() : this.actorRows.filter((row: LiveRow) => !row.id.startsWith('t9:'))).slice(start, start + 24);
  }
  private moveCandidatePage(delta: number): void {
    this.cancelFrontendTouch();
    this.candidatePage = viewportPage(this.candidatePageIndex() + delta, this.candidateCount());
    this.expandedScroller.scrollTo({ xOffset: 0, yOffset: 0 });
  }
  private visibleDraftRuns(): DraftRun[] {
    const runs = draftRuns(this.preedit);
    const cursor = this.draftCursor < 0 ? Array.from(this.preedit).length : this.draftCursor;
    const index = runs.findIndex((run: DraftRun) => run.end >= cursor);
    const start = Math.max(0, Math.min(Math.max(0, runs.length - 32), index - 16));
    return runs.slice(start, start + 32);
  }
  @LocalStorageLink('touchEpoch') @Watch('cancelFrontendTouch') touchEpoch: number = 0;
  private candidatePress?: CandidateHandle;
  private actorCandidatePress?: LiveRow;
  private actorCandidateCancelled: boolean = false;
  private actorCandidateOwner: number = -1;
  private actorCandidateTouch(row: LiveRow, event: TouchEvent): void {
    if (event.type === TouchType.Down && event.touches.length === 1) {
      this.actorCandidateOwner = event.touches[0].id;
      this.actorCandidatePress = row; this.actorCandidateCancelled = false;
      this.candidateScroller.fling(0);
      this.candidateX = event.touches[0].x; this.candidateY = event.touches[0].y;
    } else if (event.type === TouchType.Cancel || event.touches.length > 1 ||
      ((event.type === TouchType.Move || event.type === TouchType.Up) &&
        !(event.type === TouchType.Up ? event.changedTouches : event.touches).some((touch: TouchObject) => touch.id === this.actorCandidateOwner)) ||
      (event.type === TouchType.Move && event.touches.length === 1 &&
        Math.abs(event.touches[0].x - this.candidateX) + Math.abs(event.touches[0].y - this.candidateY) > 10)) {
      this.actorCandidatePress = undefined; this.actorCandidateCancelled = true;
    }
  }
  private chooseActorCandidate(row: LiveRow): void {
    if (this.actorCandidateCancelled || !this.actorCandidatePress) return;
    inputSession.selectActorCandidate(this.actorCandidatePress);
    this.actorCandidatePress = undefined; this.actorCandidateCancelled = true;
    this.expanded = false; this.utility = 0;
  }
  private candidateCancelled: boolean = false;
  private candidateX: number = 0;
  private candidateY: number = 0;
  private spaceDrag: FractionalDrag = new FractionalDrag();
  private feedback: GestureFeedback = new GestureFeedback();
  private spaceX: number = 0;
  private spaceY: number = 0;
  private spaceSliding: boolean = false;
  private spaceOwner: number = -1;
  private frontendEpoch: number = 0;
  private cancelFrontendTouch(): void {
    this.invalidateKeyHold();
    this.cancelLetterPointer();
    this.frontendEpoch++;
    if (this.strokeCode) this.lookupStroke('');
    this.candidatePress = undefined;
    this.candidateCancelled = true;
    this.actorCandidatePress = undefined;
    this.actorCandidateCancelled = true;
    this.spaceOwner = -1;
    this.spaceSliding = false;
    this.spaceDrag.reset();
    this.feedback.reset();
    this.deleteCancelled = true;
    this.deleteSliding = false;
    this.deleteClearing = false;
    this.stopInk();
    if (this.utility !== 12) this.inkContext = undefined;
    else this.inkVisible = true;
    this.inkStrokes = [];
    this.inkDisplay = [];
    if (this.utility === 12) this.drawInk();
    this.pendingSidebar = [];
    this.pendingPage = [];
    this.symbolHolding = false;
    this.popupId = '';
    this.popupText = '';
  }
  private candidateOwner: number = -1;
  private candidateTouch(handle: CandidateHandle, event: TouchEvent): void {
    if (event.touches.length > 1 || event.type === TouchType.Cancel ||
      ((event.type === TouchType.Move || event.type === TouchType.Up) &&
        !(event.type === TouchType.Up ? event.changedTouches : event.touches).some((touch: TouchObject) => touch.id === this.candidateOwner))) {
      this.candidatePress = undefined; this.candidateCancelled = true; return;
    }
    if (event.type === TouchType.Down && event.touches.length === 1) {
      this.candidateOwner = event.touches[0].id;
      this.candidatePress = handle; this.candidateCancelled = false;
      this.candidateScroller.fling(0);
      this.candidateX = event.touches[0].x; this.candidateY = event.touches[0].y;
    }
    if (event.type === TouchType.Move && event.touches.length === 1 &&
      Math.abs(event.touches[0].x - this.candidateX) + Math.abs(event.touches[0].y - this.candidateY) > 10) {
      this.candidatePress = undefined; this.candidateCancelled = true;
    }
  }
  private chooseCandidate(handle: CandidateHandle): void {
    if (this.candidateCancelled || !this.candidatePress) return;
    const captured = this.candidatePress;
    this.candidatePress = undefined;
    this.candidateCancelled = true;
    inputSession.selectCandidateHandle(captured);
    this.expanded = false; this.utility = 0;
  }
  private actorCandidateAccessibility(row: LiveRow, action: AccessibilityAction): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK) return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    inputSession.selectActorCandidate(row);
    return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
  }
  private candidateAccessibility(handle: CandidateHandle, action: AccessibilityAction): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK) return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    inputSession.selectCandidateHandle(handle);
    return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
  }
  private spaceTouch(keyId: string, event: TouchEvent): void {
    if (event.type === TouchType.Cancel || event.touches.length > 1) { this.cancelFrontendTouch(); return; }
    const point = event.touches.find((touch: TouchObject) => touch.id === this.spaceOwner);
    if (event.type === TouchType.Down && event.touches.length === 1) {
      this.spaceOwner = event.touches[0].id;
      this.voiceOrigin = event.touches[0].windowY;
      this.voiceZone = '';
      this.spaceX = event.touches[0].x; this.spaceY = event.touches[0].y;
      this.spaceSliding = false; this.spaceDrag.reset(); this.feedback.reset();
    } else if (event.type === TouchType.Move && point && !this.voiceHolding) {
      const dx = point.x - this.spaceX;
      if (!this.spaceSliding && Math.abs(dx) > 18 && Math.abs(dx) > Math.abs(point.y - this.spaceY) * 1.3) {
        this.spaceSliding = true; this.invalidateKeyHold(); this.spaceX = point.x;
      } else if (this.spaceSliding) {
        const steps = this.spaceDrag.consume(dx, 14); this.spaceX = point.x;
        if (steps) {
          if (this.actorActive) inputSession.actorMoveCursor(steps);
          else for (let index = 0; index < Math.min(16, Math.abs(steps)); index++) inputSession.moveCursor(steps < 0 ? 3 : 4);
        }
      }
    }
    if (!this.spaceSliding) this.handleKeyTouch(keyId, event);
    if (event.type === TouchType.Up) { this.spaceOwner = -1; this.spaceDrag.reset(); }
  }
  @LocalStorageLink('candidatesLoading') candidatesLoading: boolean = false;
  @LocalStorageLink('toolbarActions') toolbarActions: string[] = ['layout', 'emoji', 'clipboard', 'settings'];
  @LocalStorageLink('keyFontSize') keyFontSize: number = 22;
  @LocalStorageLink('keyboardPanelHeight') keyboardPanelHeight: number = DEFAULT_HEIGHT;
  @LocalStorageLink('keyboardPanelDefaultHeight') keyboardPanelDefaultHeight: number = DEFAULT_HEIGHT;
  @LocalStorageLink('keyboardPanelActualHeight') keyboardPanelActualHeight: number = 300;
  @LocalStorageLink('keyboardBottomSafeInset') keyboardBottomSafeInset: number = 24;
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
  @State private clipboardTools: boolean = false;
  @State private editingPhrase: boolean = false;
  @State private voiceAction: string = '';
  @State private voiceChoice: string = '';
  @State private voiceCaption: string = '';
  private recordingRound: number = 0;
  @LocalStorageLink('clipboardHistoryReady') clipboardHistoryReady: boolean = false;
  @LocalStorageLink('settingsStatus') settingsStatus: string = '';
  @LocalStorageLink('clipboardPreviewLease') clipboardPreviewLease: number = 0;
  @LocalStorageLink('clipboardPreviewText') clipboardPreviewText: string = '';
  @LocalStorageLink('clipboardStatus') clipboardStatus: string = '';
  @LocalStorageLink('clipboardAutoRead') clipboardAutoRead: boolean = false;
  @LocalStorageLink('cloudEnabled') cloudEnabled: boolean = false;
  @LocalStorageLink('symbolFeedback') symbolFeedback: string = '';
  @LocalStorageLink('dictionaryStatus') dictionaryStatus: string = '公共词库：自动更新';
  @LocalStorageLink('dictionaryAuto') dictionaryAuto: boolean = true;
  @LocalStorageLink('rimeReady') rimeReady: boolean = false;
  @LocalStorageLink('rimeStarting') rimeStarting: boolean = false;
  @LocalStorageLink('page') page: number = 0;
  @LocalStorageLink('hasNext') hasNext: boolean = false;
  @LocalStorageLink('password') @Watch('onKeyHoldContextChanged') password: boolean = false;
  @LocalStorageLink('editorVerified') editorVerified: boolean = false;
  @LocalStorageLink('voicePhase') @Watch('onVoicePhaseChanged') voicePhase: string = 'idle';
  @LocalStorageLink('voiceHolding') voiceHolding: boolean = false;
  @LocalStorageLink('voiceText') voiceText: string = '';
  @LocalStorageLink('voiceLevel') @Watch('onVoiceLevelChanged') voiceLevel: number = 0;
  @LocalStorageLink('pendingCommit') pendingCommit: boolean = false;
  @LocalStorageLink('writeInFlight') writeInFlight: boolean = false;
  @LocalStorageLink('commitNeedsConfirmation') commitNeedsConfirmation: boolean = false;
  @LocalStorageLink('keyboardLayout') @Watch('onKeyHoldContextChanged') keyboardLayout: string = 'standard';
  @LocalStorageLink('keyHeight') @Watch('onKeyHoldContextChanged') baseKeyHeight: number = 44;
  private get digitsVisible(): boolean {
    return this.utility === 0 && this.layer === 0 && this.showNumberRow && this.numberRowEnabled &&
      this.mainInputMode !== 'voice' && (this.voicePhase === 'idle' || this.voiceHolding);
  }
  private get keyHeight(): number {
    return this.digitsVisible ? this.baseKeyHeight - (DIGIT_HEIGHT + ROW_GAP - DIGIT_PADDING_SAVING) / 4 : this.baseKeyHeight;
  }
  private numberRowChanged(): void {
    this.onKeyHoldContextChanged();
    panelLayout.refresh();
  }
  @LocalStorageLink('keyWidth') @Watch('onKeyHoldContextChanged') keyWidth: number = 52;
  @LocalStorageLink('keyboardWidth') @Watch('onKeyHoldContextChanged') keyboardWidth: number = 574;
  @LocalStorageLink('showNumberRow') @Watch('onKeyHoldContextChanged') showNumberRow: boolean = false;
  // IME Kit security mode is supplied by the extension; it never grants system permissions.
  @LocalStorageLink('securityMode') securityMode: number = -1;
  @LocalStorageLink('fullAccess') @Watch('onKeyHoldContextChanged') fullAccess: boolean = false;
  @LocalStorageLink('securityStatus') securityStatus: string = '安全模式确认中';
  @State voiceHistory: number[] = [0, 0, 0, 0, 0, 0, 0];
  @State dismissedHeaderNotice: string = '';
  @State uppercase: boolean = false;
  @State capsLock: boolean = false;
  @State @Watch('onKeyHoldContextChanged') layer: number = 0;
  @LocalStorageLink('mainInputMode') @Watch('cancelLetterPointer') mainInputMode:string='text';
  @LocalStorageLink('speechSuggestion') speechSuggestion: string = '';
  @LocalStorageLink('speechWords') speechWords:SpeechWord[]=[];
  @LocalStorageLink('speechWordRevision') speechWordRevision:string='';
  @LocalStorageLink('speechDraftEnabled') speechDraftEnabled: boolean = false;
  @LocalStorageLink('numberRowEnabled') @Watch('numberRowChanged') numberRowEnabled:boolean=true;
  @LocalStorageLink('secondaryPreview') secondaryPreview:boolean=true;
  @LocalStorageLink('holdDelay') holdDelay:number=350;
  @LocalStorageLink('swipeDistance') swipeTravel:number=26;
  private deleteOwner: number = -1;
  private deleteX: number = 0;
  private deleteY: number = 0;
  private deleteSliding: boolean = false;
  private deleteRepeated: boolean = false;
  private deleteSteps: number = -1;
  private deleteRecall: boolean = false;
  private deleteClearing:boolean=false;
  private deleteCancelled: boolean = false;
  private deleteTouch(event: TouchEvent): void {
    if (event.type === TouchType.Down && event.touches.length === 1) inputSession.beginDeletePress();
    else if (event.type !== TouchType.Move || event.touches.length !== 1) inputSession.endDeletePress();
    if (event.type === TouchType.Cancel || event.touches.length > 1) { this.deleteCancelled = true; this.deleteSliding = false; return; }
    if (event.type === TouchType.Down) this.deleteCancelled = false;
    if (this.deleteCancelled) return;
    if(event.type===TouchType.Down&&event.touches.length===1){this.deleteOwner=event.touches[0].id;this.deleteX=event.touches[0].x;this.deleteY=event.touches[0].y;this.deleteSliding=false;this.deleteRepeated=false;this.deleteSteps=-1;this.deleteRecall=false;this.deleteClearing=false;}
    if(event.type===TouchType.Move||event.type===TouchType.Up){
      const points=event.type===TouchType.Up?event.changedTouches:event.touches;
      const point=points.find((touch:TouchObject)=>touch.id===this.deleteOwner);
      // API 23 cannot prove a host range CAS/semantic lease. Consume dangerous
      // drag/clear intent (also after repeat); never fall back to a tap.
      if(!point||Math.abs(point.x-this.deleteX)+Math.abs(point.y-this.deleteY)>38){this.deleteCancelled=true;this.deleteSliding=false;inputSession.endDeletePress();}
    }
  }
  private deleteClick(repeat: boolean = false): void {
    if (this.deleteCancelled) return;
    if(this.actorEnabled&&(this.deleteSliding||this.deleteClearing))return;
    if(repeat)this.deleteRepeated=true;
    inputSession.backspace(repeat);
  }
  @LocalStorageLink('symbolResetRevision') @Watch('refreshSymbolLayouts') symbolResetRevision:number=0;
  @State sidebarSymbols:string[]=['，','。','？','！','、','；','：','…'];
  @State pageSymbols:string[]=['，','。','？','！','、','；','：','…'];
  private symbolHolding:boolean=false;
  private pendingSidebar:string[]=[];
  private pendingPage:string[]=[];
  private acceptSymbols(channel:string,symbols:string[]):void{if(this.symbolHolding||(channel==='page'&&this.layer===2)){if(channel==='sidebar')this.pendingSidebar=symbols;else this.pendingPage=symbols;return;}if(channel==='sidebar')this.sidebarSymbols=symbols;else this.pageSymbols=symbols;}
  private symbolTouch(event:TouchEvent):void{if(event.type===TouchType.Down)this.symbolHolding=true;else if(event.type===TouchType.Up||event.type===TouchType.Cancel){this.symbolHolding=false;if(this.pendingSidebar.length){this.sidebarSymbols=this.pendingSidebar;this.pendingSidebar=[];}if(this.pendingPage.length&&this.layer!==2){this.pageSymbols=this.pendingPage;this.pendingPage=[];}}}
  private refreshSymbolLayouts():void{if(this.actorActive){inputSession.actorSymbolLayout('sidebar',(symbols:string[])=>{this.acceptSymbols('sidebar',symbols);});inputSession.actorSymbolLayout('page',(symbols:string[])=>{this.acceptSymbols('page',symbols);});}}
  @State @Watch('cancelFrontendTouch') utility: number = 0;
  @State toolTab: number = 0;
  @State toolPosition: number = 0;
  @State shortcutSlot: number = 0;
  @State @Watch('cancelFrontendTouch') expanded: boolean = false;
  @State symbolPage: number = 0;
  @State previewId: string = '';
  @State previewSymbol: string = '';
  @State previewArmed: boolean = false;
  private symbolGesture: SymbolGesture = new SymbolGesture();
  // 空格语音/退格连删的按住边界；纯策略，无计时器。
  private keyHold: KeyHoldGesture = new KeyHoldGesture();
  private toolSwiper: SwiperController = new SwiperController();
  private candidateScroller: Scroller = new Scroller();
  private expandedScroller: Scroller = new Scroller();

  private resetActorTouch():void{this.collapseEmptyCandidates();this.refreshSymbolLayouts();this.popupId='';this.popupText='';this.actorTouch=undefined;this.actorTouchId='';this.glidePoints=[];this.glideOverflow=false;if(!this.actorActive){this.sidebarSymbols=['，','。','？','！','、','；','：','…'];this.pageSymbols=this.sidebarSymbols.slice();this.pendingSidebar=[];this.pendingPage=[];this.symbolHolding=false;this.inkDrawing=false;this.inkStrokes=[];this.inkDisplay=[];this.drawInk();if(this.utility===11||this.utility===13||this.utility===14)this.utility=0;}}
  private collapseEmptyCandidates(): void {
    if (!this.preedit || (this.actorActive ? this.actorRows.length : this.candidates.length) === 0) {
      this.expanded = false;
      this.singles = false;
      this.editingDraft = false;
      this.candidatePage = 0;
    }
  }
  private resetCandidateScroll(): void {
    this.collapseEmptyCandidates();
    this.candidatePage = 0;
    this.candidateScroller.scrollTo({ xOffset: 0, yOffset: 0 });
    this.expandedScroller.scrollTo({ xOffset: 0, yOffset: 0 });
  }

  @Styles
  keySurface() {
    // ArkUI border(BorderOptions) and shadow(ShadowOptions), API 7.
    .border({ width: this.highContrast ? 2 : 0.5, color: this.highContrast ? '#000000' : KEY_STROKE, radius: 9 })
    .shadow({ radius: 1, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
  }

  // Official SDK component/*.d.ts: Scroll/Flex/Grid/Swiper, margin and shadow
  // use API 7 forms; PasteButton remains its original API 10 security component.
  // accessibilitySelected is API 13; hitTestBehavior is API 9 (baseline API 23).
  // Shared utility surfaces use backgroundColor/borderRadius/padding/shadow
  // (API 7), never blur/material or post-23 attributes.
  @Styles
  panelCard() {
    .backgroundColor(PANEL_SURFACE).borderRadius(16).padding(8)
    .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
  }

  @Styles
  panelAction() {
    .backgroundColor(PANEL_ELEVATED).borderRadius(22).padding({ left: 8, right: 8 })
  }

  private localPanelEditing(): boolean {
    return panelLocalEditAllowed(this.connected, this.pendingCommit, this.chinese, this.rimeReady,
      this.voicePhase, this.voiceHolding, this.writeInFlight, this.commitNeedsConfirmation);
  }

  @Styles
  pressMotion() {
    .stateStyles({
      normal: { .scale({ x: 1, y: 1 }).opacity(1) },
      pressed: { .scale({ x: this.reducedMotion ? 1 : 0.94, y: this.reducedMotion ? 1 : 0.94 }).opacity(this.highContrast ? 1 : 0.78) }
    })
    .animation({ duration: this.reducedMotion ? 0 : DURATION_PRESS_MS, curve: curves.cubicBezierCurve(0, 0, 0.58, 1) })
  }

  private row(index: number): string[] {
    if (this.layer === 2) {
      return symbolRows(this.symbolPage, this.chinese)[index];
    }
    const letters: string[] = this.keyboardLayout === 'split' ?
      ['qwertyuiop', 'asdfgghjkl', 'zxcvvbnm'] : ['qwertyuiop', 'asdfghjkl', 'zxcvbnm'];
    return (this.uppercase ? letters[index].toUpperCase() : letters[index]).split('');
  }

  private hint(index: number, position: number): string {
    if (this.layer !== 0) return '';
    if (index === 0 && this.digitsVisible) return '';
    return letterSymbol(index, position, this.keyboardLayout === 'split', this.chinese);
  }

  private keyContext(): string {
    return this.frontendEpoch + ':' + inputSession.bindingVersion().toString() + ':' + this.chinese + ':' + this.layer + ':' + this.symbolPage + ':' + this.keyboardLayout + ':' + this.utility + ':' + this.letterMode + ':' + this.liveSwipeEnabled();
  }

  private liveSwipeEnabled(): boolean { return imeStorage.get<boolean>('swipeSymbols') !== false && (!this.actorActive || this.letterMode===LetterGestureMode.NormalTap); }

  private clearPreview(id: string): void {
    if(this.popupId===id){this.popupId='';this.popupText='';}
    if (this.previewId === id) { this.previewId = ''; this.previewSymbol = ''; this.previewArmed = false; }
  }

  private armSymbol(id: string, symbol: string, mode: string): void {
    if (!symbol) return;
    const current = this.layer === 2 ? symbol : liveSymbolHint(id, symbol, this.chinese);
    if (this.symbolGesture.arm(id, current, this.keyContext(), mode, this.liveSwipeEnabled())) {
      if (this.previewId !== id || !this.previewArmed) inputSession.feedback('lock');
      this.previewId = id; this.previewSymbol = current; this.previewArmed = true;
    }
  }

  private moveSymbol(id: string, event: GestureEvent): void {
    const armed = this.symbolGesture.move(id, event.offsetX, event.offsetY, this.swipeDistance());
    if (this.previewId === id) this.previewArmed = armed;
  }

  private swipeDistance(): number { return Math.max(16, Math.min(64, this.swipeTravel)); }

  private keyGap(): number { return KEY_GAP; }

  private keyHoldContext(): string {
    // keyContext() 含 inputSession.bindingVersion()/generation/layer/语言/layout/utility/symbolPage，
    // 可挡住 A→B 连接切换但 connected 仍为 true 时旧触摸的迟到动作。
    // 几何字段单独纳入：分屏/floating/悬浮/大字设置可能只改尺寸、layout 名不变，
    // 旧 press 复制旧 bounds 会造成迟到重复/错误释放。
    return this.keyContext() + ':' + this.connected + ':' + this.fullAccess + ':' + this.password +
      ':' + this.keyHeight + ':' + this.keyWidth + ':' + this.keyboardWidth + ':' +
      (this.showNumberRow ? '1' : '0');
  }

  private syncKeyHoldContext(): void {
    if (this.keyHold.setContext(this.keyHoldContext())) inputSession.cancelVoiceHold();
  }

  private invalidateKeyHold(): void {
    inputSession.endDeletePress();
    if (this.keyHold.invalidate()) inputSession.cancelVoiceHold();
  }

  private onKeyHoldContextChanged(): void {
    if (this.layer !== 2 && this.pendingPage.length > 0) { this.pageSymbols = this.pendingPage; this.pendingPage = []; }
    this.cancelFrontendTouch();
  }

  /** onAreaChange 的 Length 在 vp 上是 number；非数值/资源一律视为未知几何（fail-safe）。 */
  private areaSize(value: Length): number {
    if (typeof value === 'number') return value > 0 ? value : 0;
    if (typeof value === 'string') {
      const parsed = Number.parseFloat(value);
      return Number.isFinite(parsed) && parsed > 0 ? parsed : 0;
    }
    return 0;
  }

  private applyHoldResult(keyId: string, result: string): void {
    if (result === 'release') inputSession.releaseVoiceHold(this.voiceZone);
    else if (result === 'cancel') inputSession.cancelVoiceHold();
  }

  /**
   * 无障碍单击的显式分发路径（onAccessibilityActionIntercept，API20+；兼容基线 23）。
   * 由可信无障碍操作触发，不读取会拦截迟到旧回调的 keyHold 失效状态；按当前 enabled 条件
   * 分发一次并 INTERCEPT 默认行为，避免默认 click 再补一次；不重置全局状态去复活旧键。
   * 官方文档：https://developer.huawei.com/consumer/cn/doc/doccenter-references/api/ts-universal-accessibility-event
   */
  private handleKeyAccessibilityAction(keyId: string, action: AccessibilityAction): AccessibilityActionInterceptResult {
    if (action !== AccessibilityAction.ACCESSIBILITY_CLICK) {
      return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    }
    const editable = this.connected && !this.pendingCommit && !this.actorBlocked && (!this.chinese || this.rimeReady || this.rimeStarting || this.actorActive);
    if (!editable) return AccessibilityActionInterceptResult.ACTION_CONTINUE;
    if (keyId === 'backspace:letters' || keyId === 'backspace:numpad') {
      inputSession.backspace();
      return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
    }
    if (keyId === 'space:main' || keyId === 'space:left' || keyId === 'space:right' || keyId === 'space:t9' || keyId === 'space:numpad') {
      if (this.voicePhase === 'idle') {
        inputSession.space();
        return AccessibilityActionInterceptResult.ACTION_INTERCEPT;
      }
    }
    return AccessibilityActionInterceptResult.ACTION_CONTINUE;
  }

  /** 仅观察触摸流，不 stopPropagation / 不消费事件，保证原有 tap 与无障碍点击不变。 */
  private handleKeyTouch(keyId: string, event: TouchEvent): void {
    this.syncKeyHoldContext();
    if (keyId.startsWith('backspace:')) {
      if (event.type === TouchType.Down && event.touches.length === 1) inputSession.beginDeletePress();
      else if (event.type !== TouchType.Move || event.touches.length !== 1) inputSession.endDeletePress();
    }
    if (event.type === TouchType.Down) {
      // 任意第二指按下：统一 invalidate 全部键（split 右键新 Down 也必须取消左键 owned hold），
      // 并拒绝本事件的新 begin；两键的 late Up/tap 都由 keyHold 失效状态封住。
      if (event.touches.length > 1) {
        this.invalidateKeyHold();
        return;
      }
      if (event.changedTouches.length > 0) {
        const touch = event.changedTouches[0];
        this.keyHold.begin(keyId, touch.id, touch.x, touch.y);
      } else if (event.touches.length > 0) {
        const touch = event.touches[0];
        this.keyHold.begin(keyId, touch.id, touch.x, touch.y);
      }
      return;
    }
    const pointerId = this.keyHold.pointerId(keyId);
    if (pointerId < 0) return;
    if (event.type === TouchType.Move) {
      for (let index = 0; index < event.changedTouches.length; index++) {
        const touch = event.changedTouches[index];
        if (touch.id === pointerId) {
          if (this.voiceHolding && keyId.startsWith('space:')) {
            const rise = this.voiceOrigin - touch.windowY;
            this.voiceZone = slideIntent(touch.windowX - this.panelLeft, rise, this.keyboardWidth);
            if (rise > 0) return;
          }
          if (this.keyHold.move(keyId, touch.id, touch.x, touch.y)) {
            // 出界即取消（InputSession 同步清 voiceHolding，UI 不会继续显示“松开输入”）；
            // 之后 Up/GestureEnd 由 policy 幂等返回 none，无需额外视觉状态。
            if (keyId.startsWith('backspace:')) inputSession.endDeletePress();
            this.applyHoldResult(keyId, this.keyHold.cancelHeld(keyId));
          }
          return;
        }
      }
      return;
    }
    if (event.type === TouchType.Up || event.type === TouchType.Cancel) {
      const cancelled = event.type === TouchType.Cancel;
      for (let index = 0; index < event.changedTouches.length; index++) {
        const touch = event.changedTouches[index];
        if (touch.id === pointerId) {
          this.applyHoldResult(keyId, this.keyHold.finishTouch(keyId, touch.id, cancelled));
          return;
        }
      }
      // TouchCancel 可能不带本触点：按 fail-safe 取消本键 hold。
      if (cancelled) this.applyHoldResult(keyId, this.keyHold.finishTouch(keyId, pointerId, true));
    }
  }

  private finishSymbol(id: string, mode: string): void {
    const symbol = this.symbolGesture.finish(id, this.keyContext(), mode, this.liveSwipeEnabled());
    this.clearPreview(id);
    if (symbol && mode === 'hold' && /^[a-zA-Z]$/.test(symbol)) {
      inputSession.actorLiteral(symbol);
      if (!this.capsLock) this.uppercase = false;
    } else if (symbol) this.insertSymbol(symbol);
  }

  private cancelSymbol(id: string, mode: string = ''): void {
    if (this.symbolGesture.cancel(id, mode)) this.clearPreview(id);
  }

  private insertSymbol(symbol: string): void {
    if (this.actorActive && this.layer === 2) {
      inputSession.actorSymbolInput('page', symbol, (symbols: string[]) => { this.acceptSymbols('page', symbols); });
    } else inputSession.insertSymbol(this.layer === 2 ? symbol : localizedSymbol(symbol, this.chinese));
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private tapKey(id: string, key: string, letter: boolean): void {
    if (letter&&this.letterConsumed)return;
    if (!this.symbolGesture.tap(id, this.keyContext())) return;
    this.clearPreview(id);
    if (letter) {
      if (this.chinese && this.uppercase) inputSession.actorLiteral(key);
      else this.insert(key);
      if (!this.uppercase && this.actorActive && this.actorTouchId === id && this.actorTouch) inputSession.reportActorTouch(key,this.actorTouch);
      this.actorTouch=undefined;this.actorTouchId='';
    } else this.insertSymbol(key);
  }

  @Builder
  characterKey(key: string, hint: string, id: string, weight: number, letter: boolean, auxiliary: boolean = false) {
    Stack({ alignContent: Alignment.Top }) {
      Button({ type: ButtonType.Normal }) {
        Stack({ alignContent: Alignment.Center }) {
          Text(letter && this.chinese ? key.toUpperCase() : this.layer === 2 ? key : localizedSymbol(key, this.chinese))
            .fontSize(id.startsWith('digit:') ? 17 : glyphPrimarySize(this.keyFontSize, this.keyHeight, !letter))
            .fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : this.highContrast ? '#000000' : INK)
            .translate({ x: this.chinese && (id === 'comma' || id === 'period') ? this.keyFontSize * 0.22 : 0,
              y: this.chinese && (id === 'comma' || id === 'period') ? -this.keyFontSize * 0.17 :
                hint && !id.startsWith('digit:') && this.secondaryPreview && this.keyHeight >= 24 ? glyphSecondarySize(this.keyHeight) / 2 : 0 })
          if (hint && !id.startsWith('digit:') && this.secondaryPreview && this.keyHeight >= 24) {
            Column() {
              Text(liveSymbolHint(id, hint, this.chinese)).fontSize(glyphSecondarySize(this.keyHeight)).fontColor(this.previewId === id && this.previewArmed ? '#FFFFFF' : this.highContrast ? '#000000' : MUTED)
                .height(glyphSecondarySize(this.keyHeight) + 2).width('100%').textAlign(TextAlign.Center)
            }.width('100%').height('100%').padding({ top: 1 })
              .hitTestBehavior(HitTestMode.None)
          }
        }.width('100%').height('100%')
      }.width('100%').height('100%').keySurface().padding(0)
        .backgroundColor(this.highContrast ? (this.previewId === id && this.previewArmed ? '#000000' : '#FFFFFF') : this.previewId === id && this.previewArmed ? ACCENT : (auxiliary ? FUNCTION_KEY : KEY))
        .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.rimeStarting || this.actorActive) && !this.actorBlocked).pressMotion().focusable(false)
        .accessibilityText(letter ? key + '，长按切换大小写' + (hint && this.liveSwipeEnabled() ? '，上滑输入' + hint : '') :
          this.layer === 2 ? key : localizedSymbol(key, this.chinese) + (hint ? '，长按输入' + hint : ''))
        .onTouch((event: TouchEvent) => {
          if (event.type === TouchType.Down && event.touches.length) {
            this.letterConsumed=false;this.letterCursor=0;this.letterStartX=event.touches[0].x;this.letterStartY=event.touches[0].y;this.glidePoints=[];this.glideOverflow=false;
            this.symbolGesture.begin(id, this.keyContext(), event.touches[0].x, event.touches[0].y);
            if(this.keyPopup){this.popupId=id;this.popupText = letter && this.chinese ? key.toUpperCase() : this.layer === 2 ? key : localizedSymbol(key, this.chinese);}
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
            .onAction(() => { this.armSymbol(id, letter ? (this.uppercase ? key.toLowerCase() : key.toUpperCase()) : hint || key, 'hold'); })
            .onActionEnd(() => { this.finishSymbol(id, 'hold'); })
            .onActionCancel(() => { this.cancelSymbol(id, 'hold'); }),
          TapGesture().onAction(() => { this.tapKey(id, key, letter); })
        ))
      if(this.keyPopup && this.popupId===id && this.previewId!==id){
        Text(this.popupText).fontSize(30).fontColor(ACCENT).height(50).constraintSize({minWidth:60})
          .textAlign(TextAlign.Center).backgroundColor(KEY).borderRadius(14).translate({y:-50}).hitTestBehavior(HitTestMode.None)
      }
      if (this.keyPopup && this.previewId === id && this.previewSymbol) {
        Column({ space: 1 }) {
          Text(this.previewSymbol).fontSize(27).fontColor(this.previewArmed ? ACCENT : MUTED)
          Text(this.previewArmed ? (letter && hint ? '↑ ' + hint : '松开输入') : '松开取消').fontSize(10).fontColor(MUTED)
        }.height(50).constraintSize({ minWidth: 60 }).padding({ left: 8, right: 8 })
          .justifyContent(FlexAlign.Center).backgroundColor(KEY).borderRadius(14)
          .shadow({ radius: 8, color: '#33000000', offsetY: 2 }).translate({ y: -50 })
          .hitTestBehavior(HitTestMode.None)
      }
    }.height(id.startsWith('digit:') ? DIGIT_HEIGHT : this.keyHeight).width(this.keyWidth * weight).zIndex(this.previewId === id || this.popupId===id ? 10 : 0)
  }

  private insert(text: string): void {
    inputSession.insert(text);
    if (this.uppercase && !this.capsLock) this.uppercase = false;
  }

  private language(): void {
    this.invalidateKeyHold();
    inputSession.toggleLanguage();
    this.uppercase = false;
    this.capsLock = false;
  }

  private shift(): void {
    if (this.layer === 2) { this.layer = 1; return; }
    if (this.chinese && this.preedit && !this.capsLock) { this.insertSymbol("'"); return; }
    this.uppercase = !this.uppercase;
    this.capsLock = this.uppercase && (this.chinese || this.shiftLock);
  }

  private inputMethods(): void {
    inputMethod.getSetting().showOptionalInputMethods().catch(() => {
      this.status = '请在系统输入法菜单切换';
    });
  }

  private voice(): void {
    if (!this.voiceCanStart()) return;
    this.utility = 0;
    this.expanded = false;
    inputSession.startVoice();
  }

  private voiceCanStart(): boolean {
    return voiceStartAllowed(this.fullAccess, this.connected, this.editorVerified, this.password,
      this.pendingCommit, this.preedit, this.voicePhase, this.writeInFlight, this.commitNeedsConfirmation);
  }

  private voiceCanEdit(): boolean {
    return voiceEditAllowed(this.connected, this.editorVerified, this.password, this.pendingCommit,
      this.voicePhase, this.voiceHolding, this.chinese, this.rimeReady, this.writeInFlight, this.commitNeedsConfirmation);
  }

  private voiceBody(): number {
    return voiceBodyHeight(this.keyboardPanelActualHeight, this.keyboardBottomSafeInset, this.keyboardLayout === 'floating');
  }

  private onVoicePhaseChanged(): void {
    this.recordingRound++;
    this.voiceAction = '';
    this.voiceChoice = '';
    this.voiceCaption = '';
    // A new recording cannot reuse the previous session's samples.
    this.voiceHistory = voiceSamples([], 0, 'idle');
  }

  private onVoiceLevelChanged(): void {
    this.voiceHistory = voiceSamples(this.voiceHistory, this.voiceLevel, this.voicePhase);
  }

  // ArkUI API 7: fixed-size Row shapes, dimensions, radius and property animation.
  // HitTestMode.None / hitTestBehavior: API 9. Decoration never owns input.
  @Builder
  voiceWaveform(holding: boolean) {
    Row({ space: 4 * voiceWaveScale(this.voiceBody(), holding) }) {
      ForEach(holding ? [0, 1, 2, 3, 4, 5, 6, 7, 8, 9, 10, 11, 12, 13, 14, 15, 16, 17, 18] : [0, 1, 2, 3, 4, 5, 6], (index: number) => {
        Row() {}.width((holding ? 3 : 5) * voiceWaveScale(this.voiceBody(), holding))
          .height(voiceBarHeight(holding ? this.voiceLevel : this.voiceHistory[index], this.voicePhase,
            index, holding ? 19 : 7, Math.min(holding ? 29 : 49, voiceWaveHeight(this.voiceBody(), holding) * 0.52)))
          .borderRadius(2).backgroundColor(holding ? (index < 10 ? VOICE_TEAL : VOICE_BLUE) : VOICE_WAVE)
          .animation({ duration: this.reducedMotion ? 0 : holding ? 90 : 80, curve: Curve.EaseOut })
      }, (index: number) => index.toString())
    }.height(voiceWaveHeight(this.voiceBody(), holding)).justifyContent(FlexAlign.Center)
      .alignItems(VerticalAlign.Center).hitTestBehavior(HitTestMode.None)
  }

  @Builder
  voiceEditButtons() {
    Button('⌫', { type: ButtonType.Normal }).layoutWeight(1).width('100%')
      .padding(0).fontSize(23).fontColor(INK).backgroundColor(Color.Transparent)
      .focusable(false).enabled(this.voiceCanEdit()).accessibilityText('删除光标前的文字')
      .onClick(() => { if (this.voiceCanEdit()) inputSession.backspace(); })
    Button(this.enterLabel, { type: ButtonType.Normal }).layoutWeight(1).width('100%')
      .padding(0).fontSize(15).fontColor(INK).backgroundColor(Color.Transparent)
      .focusable(false).enabled(this.voiceCanEdit()).accessibilityText(this.enterLabel)
      .onClick(() => { if (this.voiceCanEdit()) inputSession.enter(); })
  }

  private selectVoicePage(): void {
    // Navigation alone must not start the microphone or clear typed composition.
    this.invalidateKeyHold();
    this.utility = 9;
    this.expanded = false;
  }

  private async pickRecording(action: string): Promise<void> {
    const round = this.recordingRound;
    const choices: RecordingStyle[] = action === 'translate' ? [
      { id: 'en', name: '英语' }, { id: 'ja', name: '日语' }, { id: 'ko', name: '韩语' },
      { id: 'fr', name: '法语' }, { id: 'de', name: '德语' }, { id: 'zh-Hans', name: '简体中文' }
    ] : await inputSession.recordingStyles().catch((): RecordingStyle[] => []);
    if (round !== this.recordingRound || this.voicePhase !== 'recording') return;
    choices.unshift({ id: '', name: action === 'translate' ? '默认目标语言' : '默认风格包' });
    const sheets = choices.map((item: RecordingStyle): SheetInfo => ({ title: item.name, action: () => {
      if (round !== this.recordingRound) return;
      this.voiceAction = action;
      this.voiceChoice = item.id;
      this.voiceCaption = item.name;
    }}));
    sheets.push({ title: '取消本次处理', action: () => {
      if (round === this.recordingRound) { this.voiceAction = ''; this.voiceChoice = ''; this.voiceCaption = ''; }
    }});
    ActionSheet.show({ title: action === 'translate' ? '翻译目标（记住选择）' : '风格包润色', message: '说完后处理，确认后写入', sheets: sheets });
  }

  @Builder
  voiceSide(icon: Resource, label: string, action: () => void, selected: boolean = false) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 3 }) {
        Image(icon).width(22).height(22).fillColor(selected ? ACCENT : INK)
        Text(label).fontColor(selected ? ACCENT : INK).fontSize(12).maxLines(1).textOverflow({ overflow: TextOverflow.Ellipsis })
      }
    }.width('100%').height(Math.min(54, this.voiceBody() / 2)).padding(0).backgroundColor(Color.Transparent).focusable(false)
      .accessibilityText(label).accessibilitySelected(selected).onClick(action)
  }

  private micSize(): number { return Math.min(this.keyboardWidth * 0.36, voiceControlHeight(this.voiceBody(), true)); }

  @Builder
  voiceStartPanel() {
    Row() {
      Column() {
        this.voiceSide($r('app.media.ime_phrase'), '常用语', () => { this.openAux(8); })
        this.voiceSide($r('app.media.ime_keyboard'), '返回键盘', () => {
          if (this.mainInputMode === 'voice') inputSession.setMainInputMode('text');
          this.utility = 0;
        })
      }.layoutWeight(1)
      Column({ space: 4 }) {
        if (this.voiceBody() - voiceFooterHeight(this.voiceBody()) >= 44) {
          Text(this.preedit ? '请先确认当前拼音编码，再开始录音' : '点击说话')
            .height(18).fontSize(12).fontColor(MUTED).maxLines(1)
        }
        Button({ type: ButtonType.Normal }) {
          Image($r('app.media.ime_microphone')).width('46%').height('46%').fillColor(VOICE_ON_PRIMARY)
        }.height(this.micSize()).width(this.micSize())
          .padding(0).backgroundColor(VOICE_PRIMARY).borderRadius(this.micSize() / 2)
          .focusable(false).enabled(this.voiceCanStart() || this.voiceHolding)
          .accessibilityText('开始录音').onTouch((event: TouchEvent) => { this.voiceTouch(event); })
          .gesture(GestureGroup(GestureMode.Exclusive,
            LongPressGesture({ duration: this.holdDelay }).onAction(() => { if (this.voiceCanStart()) inputSession.startVoice(true); })
              .onActionEnd(() => { inputSession.releaseVoiceHold(this.voiceZone); }).onActionCancel(() => { inputSession.cancelVoiceHold(); }),
            TapGesture().onAction(() => { this.voice(); })))
      }.width('42%').justifyContent(FlexAlign.Center)
      Column({ space: 6 }) {
        this.voiceEditButtons()
      }.layoutWeight(1).height(Math.min(108, this.voiceBody()))
    }.width('100%').layoutWeight(1)
  }

  private returnPanel: number = 0;
  private returnLayer: number = 0;

  private auxiliary(): boolean { return [5, 6, 8, 11].includes(this.utility); }

  private closeAux(): void {
    this.layer = this.returnLayer;
    this.utility = this.returnPanel;
  }

  private openAux(panel: number): void {
    if (this.utility === panel) { this.closeAux(); return; }
    if (!this.auxiliary() && this.utility !== 1) {
      this.returnPanel = [9, 12, 15, 16].includes(this.utility) ? this.utility : 0;
      this.returnLayer = this.layer;
    }
    this.expanded = false;
    this.layer = panel === 11 ? 0 : this.returnLayer;
    this.utility = panel;
  }

  private openTools(tab: number): void {
    if (this.utility !== 1 && !this.auxiliary()) {
      this.returnPanel = [9, 12, 15, 16].includes(this.utility) ? this.utility : 0;
      this.returnLayer = this.layer;
    }
    if (this.utility === 1 && this.toolTab === tab) this.closeAux();
    else {
      this.clearPreview(this.previewId);
      this.toolTab = tab;
      this.toolPosition = tab;
      this.expanded = false;
      this.getUIContext().animateTo({ duration: this.reducedMotion ? 0 : 180, curve: Curve.EaseOut }, () => {
        this.utility = 1;
      });
    }
  }

  private fullPinyin(): void {
    if (!inputSession.selectFullPinyin()) return;
    this.inputMode(true);
  }

  private inputMode(chinese: boolean): void {
    this.invalidateKeyHold();
    if (this.chinese !== chinese) this.language();
    inputSession.setMainInputMode('text');this.layer = 0; this.utility = 0; this.expanded = false;
  }

  @Builder
  headerAction(icon: Resource, label: string, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Image(icon).width(22).height(22).objectFit(ImageFit.Contain)
    }.height(HEADER_HEIGHT).layoutWeight(1).padding(0).borderRadius(12)
      .backgroundColor(Color.Transparent).pressMotion().focusable(false)
      .accessibilityText(label).onClick(action)
  }

  @Builder
  keyboardToolbar() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Column() {
          Image($r('app.media.openless_icon')).width(23).height(23).objectFit(ImageFit.Contain)
          if (!this.fullAccess) { Text('基础').fontSize(10).fontColor(MUTED) }
        }
      }.height(HEADER_HEIGHT).layoutWeight(1).padding(0).backgroundColor(Color.Transparent).focusable(false)
        .accessibilityText('OpenLess 工具与设置，' + (this.fullAccess ? '完整模式' : this.securityStatus + '，语音不可用'))
        .onClick(() => { this.openTools(0); })
      ForEach([0, 1, 2, 3], (slot: number) => {
        Button({ type: ButtonType.Normal }) {
          Image(this.shortcutIcon(this.toolbarActions[slot])).width(22).height(22).objectFit(ImageFit.Contain)
        }.height(HEADER_HEIGHT).layoutWeight(1).borderRadius(12).padding(0).backgroundColor(Color.Transparent)
          .pressMotion().focusable(false).accessibilityText(this.shortcutLabel(this.toolbarActions[slot]) + '，长按编辑')
          .enabled(this.toolbarActions[slot] !== 'settings' || this.fullAccess)
          .gesture(GestureGroup(GestureMode.Exclusive,
            LongPressGesture({ duration: 450 }).onAction(() => { this.shortcutSlot = slot; this.utility = 3; }),
            TapGesture().onAction(() => { this.runShortcut(this.toolbarActions[slot]); })))
      })
      this.headerAction($r('app.media.ime_polish'), '润色', () => { this.openAux(6); })
      this.headerAction($r('app.media.ime_language'), '翻译', () => { this.openAux(11); })
      this.headerAction($r('app.media.ime_chevron_down'), '收起键盘', () => { inputSession.hide(); })
    }.width('100%').height(HEADER_HEIGHT)
  }

  private shortcutIcon(action: string): Resource {
    switch (action) {
      case 'emoji': return $r('app.media.ime_emoji');
      case 'clipboard': return $r('app.media.ime_clipboard');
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
      case 'clipboard': return '剪贴板';
      case 'emoji': return '表情';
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
      case 'clipboard': this.openAux(5); break;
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
    Scroll() {
      Column({ space: 8 }) {
        Text('选择快捷位置').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach([0, 1, 2, 3], (slot: number) => {
            Button({ type: ButtonType.Normal }) {
              Column({ space: 4 }) {
                Image(this.shortcutIcon(this.toolbarActions[slot])).width(25).height(25)
                Text('位置 ' + (slot + 1).toString()).fontSize(12).fontColor(INK)
              }
            }.width(panelCellWidth(this.keyboardWidth, 4)).height(64).margin(3).panelAction()
              .backgroundColor(this.shortcutSlot === slot ? PANEL_SELECTED : PANEL_ELEVATED)
              .accessibilitySelected(this.shortcutSlot === slot)
              .pressMotion().focusable(false).onClick(() => { this.shortcutSlot = slot; })
          }, (slot: number) => slot.toString())
        }.width('100%').panelCard()
        Text('选择要放到第 ' + (this.shortcutSlot + 1).toString() + ' 个位置的功能').fontSize(12).fontColor(MUTED)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach(['clipboard','layout', 'emoji', 'settings', 'symbols', 'numbers', 'language', 'inputMethods'], (action: string) => {
            this.menuTile(this.shortcutIcon(action), this.shortcutLabel(action), () => {
              inputSession.setToolbarAction(this.shortcutSlot, action); this.utility = 0;
            })
          }, (action: string) => action)
        }.width('100%')
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  shortcutEditorHeader() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22)
      }.width(40).height(HEADER_BODY_HEIGHT).padding(0).borderRadius(20).backgroundColor(PANEL_ELEVATED).pressMotion().focusable(false)
        .accessibilityText('返回键盘').onClick(() => { this.utility = 0; })
      Text(this.utilityTitle()).layoutWeight(1).textAlign(TextAlign.Center).fontSize(14).fontWeight(FontWeight.Medium).fontColor(INK)
      Blank().width(40)
    }.width('100%').height(HEADER_BODY_HEIGHT)
  }

  private utilityTitle(): string {
    switch (this.utility) {
      case 2: return '表情';
      case 4: return '词库与云候选';
      case 5: return '剪贴板';
      case 6: return '润色模式';
      case 7: return '字号与高度';
      case 8: return '常用语';
      case 10: return this.actorActive ? '事务历史' : '编辑';
      case 11: return '翻译';
      case 12: return '手写';
      case 13: return '颜文字';
      case 14: return 'AI';
      case 15: return '滑行输入';
      default: return '编辑快捷入口';
    }
  }

  @Builder
  keyboardSettings() {
    Scroll() {
      Column({ space: 8 }) {
        Text(this.securityStatus).fontSize(12).fontColor(MUTED)
        if (!this.fullAccess) {
          Text('本地输入可用。语音、系统剪贴板、联网和按键音需在系统设置中选择完整体验模式；应用不会代你开启。')
            .fontSize(12).fontColor(MUTED)
        }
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
        Text(inputSession.frontendAvailability()).fontSize(13).fontColor(INK).width('100%')
        Button('匿名展示计数（不含输入内容）').height(40).width('100%').onClick(()=>{
          AlertDialog.show({title:'本次前端诊断',message:inputSession.frontendDiagnostics(),confirm:{value:'知道了',action:()=>{}}});
        })
        Button(this.reducedMotion?'本次减少动态效果：开':'本次减少动态效果：关').height(40).width('100%').onClick(()=>{inputSession.toggleAccessibility('imeReducedMotion');})
        Button(this.highContrast?'本次高对比阅读：开':'本次高对比阅读：关').height(40).width('100%').onClick(()=>{inputSession.toggleAccessibility('imeHighContrast');})
        Button(this.haptic?'本次分层触觉：开':'本次分层触觉：关（默认）').height(40).width('100%').onClick(()=>{inputSession.toggleAccessibility('imeHaptic');})
        Button('本次音触舒适度：' + ['轻柔','标准','清晰'][this.feedbackProfile]).height(40).width('100%')
          .accessibilityText('切换音触舒适度，当前' + ['轻柔','标准','清晰'][this.feedbackProfile] + '，不会自动开启音效或触觉')
          .onClick(()=>{inputSession.cycleFeedbackProfile();})
        Text('舒适度仅调整音量和触觉时长，不代表机型校准；遵循系统音量，安静环境请关闭音效。').fontSize(11).fontColor(MUTED).width('100%')
        Button('候选字大小：'+['小','中','大'][this.candidateSize]).width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('candidateSize');})
        Button(this.preeditCandidates?'拼音位置：候选栏':'拼音位置：输入框').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{inputSession.toggleUx('preeditCandidates');})
        Button('颜文字独立面板').width('100%').height(40).backgroundColor(KEY).fontColor(INK).focusable(false).onClick(()=>{this.utility=13;})
        Button('打开应用设置').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.settings(); })
        Button(this.cloudEnabled ? '云候选：开（Google）' : '云候选：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .backgroundColor(this.cloudEnabled ? PANEL_SELECTED : PANEL_ELEVATED).accessibilitySelected(this.cloudEnabled)
          .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.toggleCloudCandidates(); })
        Text('开启后将当前拼音发送给 Google，密码框不查询').fontSize(12).fontColor(MUTED)
        Button(this.dictionaryAuto ? '公共词库自动更新：开' : '公共词库自动更新：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .backgroundColor(this.dictionaryAuto ? PANEL_SELECTED : PANEL_ELEVATED).accessibilitySelected(this.dictionaryAuto)
          .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.togglePublicDictionaryUpdates(); })
        Button(this.dictionaryStatus).width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).enabled(this.fullAccess).onClick(() => { inputSession.checkPublicDictionary(); })
        Text('公共词库每周检查；学习词仅保存在本机。按键音跟随媒体音量。').fontSize(12).fontColor(MUTED)
        Text(this.actorActive ? '事务输入已生效' : '普通键盘支持九键拼音与自由手写。其他实验功能需要编辑器支持事务输入。').fontSize(12).fontColor(MUTED)
        Text('为核验写入，实验模式临时读回普通短字段有界全文，不上传/记录；不支持的编辑器保持旧路径。').fontSize(12).fontColor(MUTED)
        Button(this.speechDraftEnabled?'语音实时草稿：开（确认写入）':'语音实时草稿：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
          .onClick(()=>{inputSession.toggleActorOption('speechDraftEnabled');})
        Button(this.actorEnabled?'实验配置：已开启（不代表事务生效）':'实验配置：关').width('100%').height(40).backgroundColor(KEY).fontColor(INK).pressMotion().focusable(false)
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
        Button('打开翻译输入栏').width('100%').height(40).enabled(this.actorActive&&!this.actorBlocked&&this.proConfig().translation===true).onClick(()=>{this.openAux(11);})
        Button(this.proConfig().handwriting?'原生手写：开':'原生手写：关').width('100%').height(40).onClick(()=>{inputSession.toggleActorProFlag('handwriting');})
        Button('自由手写').width('100%').height(40).enabled(!this.actorBlocked && this.editorVerified && !this.password && !this.preedit)
          .onClick(() => { this.openInk(); })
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
          .enabled(this.actorActive&&this.actorGlide&&!this.actorBlocked).onClick(()=>{this.utility=15;})
        Button('切换系统输入法').width('100%').height(40).backgroundColor(KEY).fontColor(INK)
          .pressMotion().focusable(false).onClick(() => { this.inputMethods(); })
      }.width('100%').panelCard().padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  private clipboardEditorAllowed(): boolean {
    return this.connected && this.editorVerified && !this.password && !this.pendingCommit &&
      !this.commitNeedsConfirmation && !this.writeInFlight && this.voicePhase === 'idle' && !this.voiceHolding;
  }

  @Builder
  clipboardEditorShortcuts() {
    Row({ space: 4 }) {
      Button('全选', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.clipboardEditorAllowed())
        .onClick(() => { if (this.clipboardEditorAllowed()) inputSession.selectAll(); })
      Button('复制', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.fullAccess && this.clipboardEditorAllowed())
        .onClick(() => { if (this.fullAccess && this.clipboardEditorAllowed()) inputSession.copySelection(); })
      Button('剪切', { type: ButtonType.Normal }).height(36).layoutWeight(1).padding(0).fontSize(12).fontColor(INK)
        .backgroundColor(KEY).keySurface().pressMotion().focusable(false).enabled(this.fullAccess && this.clipboardEditorAllowed())
        .onClick(() => { if (this.fullAccess && this.clipboardEditorAllowed()) inputSession.cutSelection(); })
      Button('光标编辑', { type: ButtonType.Normal }).height(36).layoutWeight(1.6).padding(0).fontSize(11).fontColor(INK)
        .backgroundColor(FUNCTION_KEY).keySurface().pressMotion().focusable(false).enabled(this.clipboardEditorAllowed())
        .onClick(() => { if (this.clipboardEditorAllowed()) this.utility = 10; })
    }.width('100%').height(36)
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
  translationInput() {
    Column({ space: 4 }) {
      Row({ space: 4 }) {
        if (this.actorActive && this.proConfig().translation && !this.actorBlocked) {
          Button(this.actorStudio.target + ' ▾').fontSize(13).height(32).fontColor(INK).backgroundColor(KEY)
            .onClick(() => { inputSession.actorTranslationLanguage(false); })
          Column() {
            Text(this.actorStudio.raw || '输入源文').fontColor(MUTED).fontSize(11).maxLines(1)
            Text(this.actorStudio.preview || this.actorStudio.status || '等待翻译').fontColor(INK).fontSize(13).maxLines(1)
          }.layoutWeight(1).onClick(() => { inputSession.actorTranslationSource(); }).accessibilityText('采用首选词')
          Button('发送').fontSize(13).height(32).backgroundColor(ACCENT).enabled(this.actorStudio.preview.length > 0)
            .onClick(() => { inputSession.actorTranslationCommit(); })
        } else { Text('翻译输入').fontColor(INK).layoutWeight(1) }
        this.auxClose()
      }.height(36).width('100%')
      if (this.actorActive && this.proConfig().translation && !this.actorBlocked) {
        Scroll() {
          Column({ space: 4 }) { this.keyRow(0); this.keyRow(1); this.keyRow(2); this.bottomRow() }.width('100%')
        }.layoutWeight(1).width('100%').scrollBar(BarState.Off)
      } else {
        Text('请先在键盘设置中启用事务输入和翻译输入').fontSize(14).fontColor(MUTED).layoutWeight(1)
        Button('键盘设置').fontColor(INK).backgroundColor(KEY).onClick(() => { this.utility = 4; })
      }
    }.width('100%').layoutWeight(1).clip(true)
  }
  private strokeTable: string[] = [];
  @State private strokeCode: string = '';
  @State private strokeCandidates: string[] = [];
  @State private strokeStatus: string = '正在加载笔画…';

  private async loadStrokeTable(): Promise<void> {
    if (this.strokeTable.length) return;
    this.strokeStatus = '正在加载笔画…';
    try {
      const context = this.getUIContext().getHostContext();
      if (!context) return;
      const bytes = await context.resourceManager.getRawFileContent('stroke/han.tsv');
      this.strokeTable = util.TextDecoder.create('utf-8').decodeToString(bytes).split('\n');
      this.strokeStatus = '依次输入笔画，＊代替任意一笔';
      this.lookupStroke(this.strokeCode);
    } catch (_) { this.strokeStatus = '笔画码表不可用'; }
  }

  private lookupStroke(code: string): void {
    this.strokeCode = code.slice(0, 48);
    const matches: string[] = [];
    if (this.strokeCode) {
      const exact: string[] = [];
      const pattern = new RegExp('^' + this.strokeCode.replace(/\*/g, '[hspnz]'));
      for (const row of this.strokeTable) {
        if (!pattern.test(row)) continue;
        const text = row.slice(-1);
        const list = row.length === this.strokeCode.length + 2 ? exact : matches;
        if (list.length < 48 && !list.includes(text)) list.push(text);
      }
      this.strokeCandidates = exact.concat(matches.filter((text: string) => !exact.includes(text))).slice(0, 48);
    } else this.strokeCandidates = [];
  }

  private strokeKey(key: string): void {
    const index = '一丨丿丶乙＊'.indexOf(key);
    if (index >= 0) this.lookupStroke(this.strokeCode + 'hspnz*'.charAt(index));
    else if (key === '重输') this.lookupStroke('');
    else if (key === '⌫') {
      if (this.strokeCode) this.lookupStroke(this.strokeCode.slice(0, -1));
      else inputSession.backspace();
    } else if (key === '回车') inputSession.enter();
    else if (key === '空格' && !this.strokeCode) inputSession.space();
    else {
      const text = key === '空格' ? this.strokeCandidates[0] : key;
      if (text) { inputSession.actorLiteral(text); this.lookupStroke(''); }
    }
  }

  @Builder
  strokePanel() {
    Column({ space: 5 }) {
      Row() {
        Text(this.strokeCode ? this.strokeCode.split('').map((ch: string) => '一丨丿丶乙＊'.charAt('hspnz*'.indexOf(ch))).join('') : this.strokeStatus)
          .fontColor(MUTED).fontSize(13).maxLines(1).constraintSize({ maxWidth: this.strokeCode ? '28%' : '100%' })
        Scroll() {
          Row() {
            if (this.strokeCode && !this.strokeCandidates.length) {
              Text(this.strokeTable.length ? '无匹配字' : this.strokeStatus).fontSize(13).fontColor(MUTED)
            }
            ForEach(this.strokeCandidates, (text: string) => {
              Button(text).padding(0).width(40).height(36).fontSize(22).fontColor(INK).backgroundColor(Color.Transparent)
                .onClick(() => { inputSession.actorLiteral(text); this.lookupStroke(''); })
            }, (text: string) => text)
          }
        }.layoutWeight(1).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
      }.height(36).width('100%')
      Row({ space: 5 }) {
        Column() {
          ForEach(['，', '。', '？', '！'], (key: string) => {
            Button(key).layoutWeight(1).width('100%').padding(0).fontColor(INK).backgroundColor(Color.Transparent)
              .onClick(() => { this.strokeKey(key); })
          })
        }.width('14%').height('100%')
        Column({ space: 5 }) {
          ForEach([['一', '丨', '丿', '⌫'], ['丶', '乙', '＊', '重输'], ['符号', '空格', '中/英', '回车']], (keys: string[]) => {
            Row({ space: 5 }) {
              ForEach(keys, (key: string) => {
                Button(key, { type: ButtonType.Normal }).layoutWeight(1).height('100%').padding(0).borderRadius(8)
                  .backgroundColor(key === '回车' ? ACTION_KEY : KEY).fontColor(key === '回车' ? Color.White : INK)
                  .fontSize(key.length === 1 ? 22 : 14).focusable(false).onClick(() => {
                    if (key === '中/英') this.inputMode(false);
                    else if (key === '符号') this.runShortcut('symbols');
                    else this.strokeKey(key);
                  })
              })
            }.width('100%').layoutWeight(1)
          })
        }.layoutWeight(1).height('100%')
      }.layoutWeight(1).width('100%')
    }.layoutWeight(1).width('100%').enabled(this.connected && this.editorVerified && !this.password && !this.actorBlocked && !this.pendingCommit && !this.writeInFlight && !this.commitNeedsConfirmation)
  }

  private openInk(): void {
    if (this.actorActive && !this.proConfig().handwriting) inputSession.toggleActorProFlag('handwriting');
    this.utility = 12;
  }

  @Builder
  handwritingInput() {
    Column({ space: 5 }) {
      Row({ space: 5 }) {
        Stack({ alignContent: Alignment.TopStart }) {
          Canvas(this.handwritingContext()).width('100%').height('100%').accessibilityText('自由手写')
            .onReady(() => { this.drawInk(); })
            .onAreaChange((_old: Area, area: Area) => {
              this.inkWidth = Math.max(1, this.areaSize(area.width));
              this.inkHeight = Math.max(1, this.areaSize(area.height));
              this.drawInk();
            })
            .onTouch((event: TouchEvent) => this.inkTouch(event))
          Text('自由手写').fontSize(12).fontColor('#494C50').backgroundColor('#F8F8F8')
            .padding({ left: 9, right: 9, top: 3, bottom: 3 }).borderRadius(14).margin(8).hitTestBehavior(HitTestMode.None)
        }.layoutWeight(1).height('100%').backgroundColor('#DDDDDD').borderRadius(10).clip(true)
        Column() {
          ForEach(this.wideInk ? ['⌫', '，', '。', '？', '！'] : ['⌫', ',', '.', '?', '!'], (key: string) => {
            Button(key, { type: ButtonType.Normal }).width('100%').layoutWeight(1).padding(0)
              .backgroundColor(Color.Transparent).fontColor(INK).fontSize(22).focusable(false)
              .onClick(() => {
                this.lockInk();
                if (key === '⌫') {
                  if (this.inkStrokes.length) {
                    this.inkStrokes.pop(); this.inkDisplay.pop(); this.drawInk();
                    if (this.inkStrokes.length) this.finishStroke();
                  } else inputSession.backspace(false, true);
                } else inputSession.actorLiteral(key);
              })
          })
        }.width(48).height('100%')
      }.width('100%').layoutWeight(1)
      Row({ space: 4 }) {
        this.bottomKey('符号', 1, () => { this.runShortcut('symbols'); })
        this.bottomKey('中/英', 1, () => { this.inputMode(!this.chinese); })
        this.spaceKey(2, 'space:main')
        this.bottomKey(this.wideInk ? '半/全' : '全/半', 1, () => { this.wideInk = !this.wideInk; })
        this.bottomKey('123', 1, () => { this.runShortcut('numbers'); })
        Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1.25)
          .fontSize(15).fontColor(Color.White).backgroundColor(ACTION_KEY).keySurface().padding(0)
          .focusable(false).onClick(() => { this.lockInk(); inputSession.enter(); })
      }.width('100%').height(this.keyHeight)
    }.width('100%').layoutWeight(1).enabled(!this.actorBlocked && this.editorVerified && !this.password)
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
  @LocalStorageLink('t9Queries') t9Queries: string[] = [];

  @Builder
  actorT9() {
    Column({ space: 5 }) {
      if (this.t9Queries.length || this.actorRows.some((row: LiveRow) => row.id.startsWith('t9:'))) {
        Scroll() {
          Row({ space: 4 }) {
            if (this.actorActive) {
              ForEach(this.actorRows.filter((row: LiveRow) => row.id.startsWith('t9:')), (row: LiveRow) => {
                Button(row.text).height(27).fontSize(15).backgroundColor(KEY).fontColor(INK).focusable(false)
                  .enabled(!this.actorBlocked).onClick(() => { inputSession.selectActorCandidate(row); })
              }, (row: LiveRow) => row.presentationId || row.revision + ':' + row.id)
            } else {
              ForEach(this.t9Queries, (query: string) => {
                Button(query).height(27).fontSize(15).backgroundColor(KEY).fontColor(INK).focusable(false)
                  .onClick(() => { inputSession.t9Query(query); })
              })
            }
          }
        }.width('100%').height(27).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).align(Alignment.Start)
      }
      Row({ space: 5 }) {
        Column({ space: 5 }) {
          ForEach(this.sidebarSymbols.slice(0, 4), (symbol: string) => {
            Button(symbol, { type: ButtonType.Normal }).width('100%').layoutWeight(1).fontSize(19)
              .keySurface().backgroundColor(FUNCTION_KEY).fontColor(INK).padding(0).focusable(false)
              .onTouch((event: TouchEvent) => { this.symbolTouch(event); }).onClick(() => {
                if (this.actorActive) inputSession.actorSymbolInput('sidebar', symbol, (symbols: string[]) => { this.acceptSymbols('sidebar', symbols); });
                else inputSession.insert(symbol);
              })
          })
        }.layoutWeight(1).height('100%')
        Column({ space: 5 }) {
          ForEach([['1 ·', '2 ABC', '3 DEF'], ['4 GHI', '5 JKL', '6 MNO'], ['7 PQRS', '8 TUV', '9 WXYZ']], (keys: string[]) => {
            Row({ space: 5 }) {
              ForEach(keys, (key: string) => {
                Button(key, { type: ButtonType.Normal }).layoutWeight(1).height('100%').padding(0)
                  .fontSize(Math.min(18, this.keyboardWidth / 23)).keySurface().backgroundColor(KEY).fontColor(INK)
                  .pressMotion().focusable(false).gesture(GestureGroup(GestureMode.Exclusive,
                    LongPressGesture({ duration: this.holdDelay, repeat: false })
                      .onAction(() => { inputSession.actorLiteral(key.charAt(0)); }),
                    TapGesture().onAction(() => { inputSession.t9Key(key.charAt(0)); })))
              })
            }.width('100%').layoutWeight(1)
          })
        }.layoutWeight(4.5).height('100%')
        Column({ space: 5 }) {
          Button('⌫', { type: ButtonType.Normal }).keySurface().width('100%').layoutWeight(1).padding(0)
            .backgroundColor(FUNCTION_KEY).fontColor(INK).focusable(false).accessibilityText('退格')
            .onTouch((event: TouchEvent) => { this.deleteTouch(event); }).onClick(() => { this.deleteClick(); })
            .gesture(LongPressGesture({ duration: this.holdDelay, repeat: true }).onAction(() => { this.deleteClick(true); }))
          Button('清空', { type: ButtonType.Normal }).keySurface().width('100%').layoutWeight(1).padding(0)
            .backgroundColor(FUNCTION_KEY).fontColor(INK).fontSize(14).focusable(false).enabled(!!this.preedit)
            .onClick(() => { inputSession.clearPreedit(this.preedit); })
          Button(this.enterLabel, { type: ButtonType.Normal }).keySurface().width('100%').layoutWeight(1).padding(0)
            .backgroundColor(ACTION_KEY).fontColor('#FFFFFF').fontSize(14).focusable(false).onClick(() => { inputSession.enter(); })
        }.layoutWeight(1.15).height('100%')
      }.width('100%').layoutWeight(1).enabled(this.connected && !this.pendingCommit && !this.actorBlocked)
      Row({ space: 5 }) {
        this.bottomKey('符号', 1, () => { this.runShortcut('symbols'); })
        this.bottomKey('123', 1, () => { this.runShortcut('numbers'); })
        this.spaceKey(3, 'space:t9')
        this.bottomKey('中 / 英', 1.3, () => { this.language(); })
      }.height(this.keyHeight).width('100%')
    }.width('100%').layoutWeight(1)
  }

  private confirmClipboardRemoval(id: string = ''): void {
    if (!this.clipboardHistoryReady) return;
    const epoch = this.frontendEpoch;
    const historyEpoch = inputSession.clipboardHistoryEpoch();
    const ids = this.clipboardItems.map((row: ClipboardEntry) => row.id);
    AlertDialog.show({ title: id ? '删除此记录？' : '清空本地剪贴板记录？',
      message: id ? '仅删除本机保存的这一条记录。' : '删除本次确认的记录（包括固定项），不清除系统剪贴板。',
      primaryButton: { value: '取消', action: () => {} },
      secondaryButton: { value: id ? '删除' : '清空记录', action: () => {
        if (epoch !== this.frontendEpoch || historyEpoch !== inputSession.clipboardHistoryEpoch()) return;
        if (id) inputSession.deleteClipboardItem(id); else inputSession.clearClipboardHistory(ids);
      } } });
  }

  @Builder
  clipboardFullPreview(lease: number) {
    Column({ space: 8 }) {
      Text('全文预览 · 确认后才粘贴').fontSize(14).fontColor(INK)
      Scroll() {
        Text(this.clipboardPreviewText).fontSize(16).fontColor(INK).width('100%')
      }.height(160).width('100%').scrollBar(BarState.Auto)
      Row({ space: 12 }) {
        Button('取消').onClick(() => { inputSession.cancelClipboardPreview(lease); })
        Button('确认粘贴全文').onClick(() => { inputSession.confirmClipboardPreview(lease); })
      }
    }.width('100%').padding(12).backgroundColor(KEY)
      .onDisAppear(() => { inputSession.cancelClipboardPreview(lease); })
  }

  @Builder
  clipboardSwipe(item: ClipboardEntry) {
    Row({ space: 4 }) {
      this.clipboardAction($r('app.media.ime_pin'), item.pinned ? '取消固定' : '固定记录',
        () => { inputSession.pinClipboardItem(item.id); }, item.pinned, this.clipboardHistoryReady)
      this.clipboardAction($r('app.media.ime_clipboard'), '复制记录', () => { inputSession.copyClipboardItem(item.id); }, false, this.fullAccess)
      this.clipboardAction($r('app.media.ime_trash'), '删除记录', () => { this.confirmClipboardRemoval(item.id); }, false, this.clipboardHistoryReady)
    }.height(52)
  }

  @Builder
  auxClose() {
    Button('×').height(32).width(36).padding(0).fontSize(22).fontColor(INK).backgroundColor(Color.Transparent)
      .focusable(false).accessibilityText('返回键盘').onClick(() => { this.closeAux(); })
  }

  private clipTabWidth(): number { return Math.min(92, (this.keyboardWidth - 88) / 2); }

  @Builder
  clipTabs() {
    Row() {
      Image($r('app.media.openless_icon')).width(23).height(23).margin({ left: 7, right: 6 })
        .accessibilityText('OpenLess 工具').onClick(() => { this.openTools(0); })
      Stack({ alignContent: Alignment.Start }) {
        Row() {}.height(30).width(this.clipTabWidth()).borderRadius(16).backgroundColor('#15845D')
          .translate({ x: this.utility === 8 ? this.clipTabWidth() : 0 })
          .animation({ duration: this.reducedMotion ? 0 : 180, curve: Curve.EaseOut }).hitTestBehavior(HitTestMode.None)
        Row() {
          ForEach(['剪贴板', '常用语'], (label: string, index: number) => {
            Text(label).width(this.clipTabWidth()).height(30).fontSize(13).textAlign(TextAlign.Center)
              .fontColor(this.utility === 5 + index * 3 ? Color.White : INK).accessibilitySelected(this.utility === 5 + index * 3)
              .onClick(() => { this.utility = 5 + index * 3; })
          })
        }
      }.padding(3).borderRadius(20).backgroundColor(KEY)
      this.auxClose()
    }.width('100%').height(HEADER_BODY_HEIGHT).justifyContent(FlexAlign.SpaceBetween)
  }

  @Builder
  clipboardPanel() {
    // One scroller includes actions and empty state: no fixed toolbar can push
    // records outside the compact panel. The security component is unstyled.
    Scroll() {
      Column({ space: 5 }) {
        Column({ space: 4 }) {
          Button(this.clipboardTools ? '收起系统剪贴板' : '系统剪贴板 · 粘贴与授权').fontSize(14).fontColor(INK)
            .height(32).width('100%').backgroundColor(Color.Transparent).focusable(false)
            .onClick(() => { this.clipboardTools = !this.clipboardTools; })
          if (this.clipboardTools || !this.clipboardItems.length || this.clipboardPreviewText) {
          if (!this.fullAccess) {
            Text(this.securityStatus + '：系统剪贴板不可用').fontSize(12).fontColor(MUTED)
          } else if (this.clipboardAutoRead) {
            Button('粘贴当前内容').width('100%').height(44).fontSize(14).fontColor(INK).panelAction().pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick(() => {
                if (this.fullAccess && this.clipboardAutoRead && this.connected && !this.pendingCommit &&
                  !this.commitNeedsConfirmation && !this.writeInFlight) inputSession.pasteClipboard();
              })
            Row({ space: 6 }) {
              Button('刷新').layoutWeight(1).height(44).fontSize(13).fontColor(INK).panelAction().pressMotion().focusable(false)
                .onClick(() => { inputSession.refreshClipboard(); })
              Button('剪贴板授权').layoutWeight(1).height(44).fontSize(Math.min(13, (this.keyboardWidth - 60) / 10)).fontColor(INK).panelAction().pressMotion().focusable(false)
                .onClick(() => { inputSession.authorizeClipboard(); })
            }.width('100%')
          } else {
            PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE }).width(140).height(40)
              .enabled(this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
                if (result === PasteButtonOnClickResult.SUCCESS && this.fullAccess && !this.clipboardAutoRead &&
                  this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight) {
                  inputSession.pasteClipboard();
                }
              })
          }
          if (this.fullAccess && this.editorVerified && !this.password && !this.privacyRestricted) {
            Text('安全识别：点击下方系统粘贴授权，仅预览建议，不自动插入').fontSize(12).fontColor(MUTED)
            PasteButton({ icon: PasteIconStyle.LINES, text: PasteDescription.PASTE }).width(140).height(40)
              .enabled(this.connected && !this.pendingCommit && !this.writeInFlight && !this.commitNeedsConfirmation)
              .onClick((_event: ClickEvent, result: PasteButtonOnClickResult) => {
                if (result === PasteButtonOnClickResult.SUCCESS) inputSession.pasteClipboard(true);
              })
            ForEach(this.clipboardSuggestions, (suggestion: ClipboardSuggestion) => {
              Button(suggestion.label).height(40).width('100%').accessibilityText(suggestion.label+'，打开确认预览')
                .onClick(() => {
                  const id = suggestion.id;
                  AlertDialog.show({ title: suggestion.label,
                    message: suggestion.kind === 'otp' ? '验证码已隐藏，仅本次使用，不保存历史。' : suggestion.value,
                    primaryButton: { value: '取消', action: () => {} },
                    secondaryButton: { value: '确认粘贴', action: () => { inputSession.useClipboardSuggestion(id); } } });
                })
            }, (suggestion: ClipboardSuggestion) => suggestion.id + ':' + suggestion.expiresAt)
          }
          if (this.clipboardPreviewText) {
            this.clipboardFullPreview(this.clipboardPreviewLease)
          }
          Text(this.clipboardStatus || '系统粘贴需授权；本地历史最多30条，验证码不保存。')
            .fontSize(12).fontColor(MUTED).width('100%')
          }
        }.width('100%').panelCard()
        Row({ space: 6 }) {
          Text('本地记录 ' + this.clipboardItems.length.toString() + '/30 · 左滑管理').layoutWeight(1).fontSize(12).fontColor(MUTED)
          Button('清空').height(32).fontSize(13).fontColor(INK).panelAction().pressMotion().focusable(false)
            .enabled(this.clipboardHistoryReady && this.clipboardItems.length > 0).accessibilityText('清空本地剪贴板记录')
            .onClick(() => { this.confirmClipboardRemoval(); })
        }.width('100%')
        if (!this.fullAccess || !this.editorVerified || this.password || this.privacyRestricted) {
          Text('当前字段受限，不展示个人剪贴板记录').fontColor(INK).fontSize(14)
        } else if (!this.clipboardHistoryReady) {
          Text('本地记录尚未就绪').fontSize(14).fontColor(MUTED)
        } else if (this.clipboardItems.length === 0) {
          Column({ space: 8 }) {
            Text('暂无记录').fontSize(15).fontColor(INK)
            Text(this.clipboardAutoRead ? '复制文字后自动显示在这里；首次使用请授权读取剪贴板' : '暂无本地记录，自动收录待权限开放')
              .fontSize(12).fontColor(MUTED)
          }.width('100%').panelCard()
        } else {
          List({ space: 5 }) {
          ForEach(this.clipboardItems, (item: ClipboardEntry) => {
            ListItem() {
              Button({ type: ButtonType.Normal }) {
                Text((item.pinned ? '置顶 · ' : '') + item.text).fontSize(14).lineHeight(19).fontColor(INK).maxLines(2).textAlign(TextAlign.Start)
                  .textOverflow({ overflow: TextOverflow.Ellipsis }).width('100%')
              }.width('100%').height(52).padding(7).borderRadius(8).backgroundColor(KEY).pressMotion().focusable(false)
                .enabled(this.fullAccess && this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
                .onClick(() => {
                  if (this.fullAccess && this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight) {
                    inputSession.pasteClipboardItem(item.id);
                  }
                })
            }.swipeAction({ end: this.clipboardSwipe.bind(this, item), edgeEffect: SwipeEdgeEffect.None })
          }, (item: ClipboardEntry) => item.id + ':' + item.pinned + ':' + item.usedAt)
          }.width('100%').height(this.clipboardItems.length * 57).scrollBar(BarState.Off).enableScrollInteraction(false)
        }
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
      .onAppear(() => { inputSession.setClipboardPanelVisible(true); inputSession.refreshClipboard(); })
      .onDisAppear(() => inputSession.setClipboardPanelVisible(false))
  }

  @Builder
  clipboardAction(icon: Resource, label: string, action: () => void, active: boolean = false, available: boolean = true) {
    Button({ type: ButtonType.Normal }) { Image(icon).width(20).height(20) }
      .width(32).height(42).padding(0).borderRadius(12).backgroundColor(active ? PANEL_SELECTED : Color.Transparent)
      .accessibilitySelected(active).pressMotion().focusable(false).enabled(available).accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  polishPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Row() {
          Text('语音润色').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK).layoutWeight(1)
          this.auxClose()
        }.width('100%')
        Column({ space: 8 }) {
          this.polishOption('raw', '保留原文', '忠实保留说话内容')
          this.polishOption('light', '轻度润色', '改善标点与语句流畅度')
          this.polishOption('structured', '结构整理', '整理段落与表达层次')
          this.polishOption('formal', '正式表达', '适合工作与正式场合')
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  polishOption(mode: string, title: string, detail: string) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 4 }) {
        Text(title).fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text(detail).fontSize(12).fontColor(MUTED).maxLines(1)
      }.width('100%').justifyContent(FlexAlign.Center)
    }.width('100%').height(64).panelAction().pressMotion().focusable(false)
      .accessibilityText(title + '，' + detail)
      .onClick(() => { inputSession.setPolishMode(mode); this.closeAux(); })
  }

  @Builder
  editorPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Text('编辑当前输入框').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
        Text(this.fullAccess ? '光标、选区和剪贴板动作会发送给当前输入框。' : '基础模式可移动光标和选择文本；系统剪贴板动作需要完整体验模式。')
          .fontSize(12).fontColor(MUTED)
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          ForEach([
            ['↑', 1], ['↓', 2], ['←', 3], ['→', 4]
          ], (item: (string | number)[]) => {
            Button(item[0] as string).width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontSize(18).fontColor(INK)
              .pressMotion().focusable(false).enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .accessibilityText('向' + (item[0] as string) + '移动光标')
              .onClick(() => { inputSession.moveCursor(item[1] as number); })
          }, (item: (string | number)[]) => item[0] as string)
        }.width('100%').panelCard()
        Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
          Button('全选').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.selectAll(); })
          Button('复制').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.copySelection(); })
          Button('剪切').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.cutSelection(); })
          Button('粘贴').width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction().fontColor(INK).pressMotion().focusable(false)
            .enabled(this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight).onClick(() => { inputSession.pasteSelection(); })
        }.width('100%').panelCard()
        Text('扩展选区').fontSize(12).fontColor(MUTED)
        Row({ space: 6 }) {
          ForEach([
            ['扩展←', 3], ['扩展→', 4]
          ], (item: (string | number)[]) => {
            Button(item[0] as string).layoutWeight(1).height(44).panelAction().fontColor(INK)
              .pressMotion().focusable(false).enabled(this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
              .onClick(() => { inputSession.selectByMovement(item[1] as number); })
          }, (item: (string | number)[]) => item[0] as string)
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  fontPanel() {
    Scroll() {
      Column({ space: 8 }) {
        Column({ space: 8 }) {
          Text('字号预览').fontSize(12).fontColor(MUTED)
          Text('中英文 Aa').fontSize(this.keyFontSize).fontColor(INK)
          Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
            ForEach([20, 22, 24, 26], (size: number, index: number) => {
              Button(['小', '标准', '大', '特大'][index]).width(panelCellWidth(this.keyboardWidth, 4)).height(44).margin(3).panelAction()
                .fontColor(INK).backgroundColor(this.keyFontSize === size ? PANEL_SELECTED : PANEL_ELEVATED)
                .accessibilitySelected(this.keyFontSize === size).pressMotion().focusable(false)
                .onClick(() => { inputSession.setKeyFontSize(size); })
            }, (size: number) => size.toString())
          }.width('100%')
        }.width('100%').panelCard()
        Column({ space: 8 }) {
          Text('键盘高度 ' + this.keyboardPanelHeight.toString() + '（220–420）').fontSize(14).fontWeight(FontWeight.Medium).fontColor(INK)
          Row({ space: 6 }) {
            Button('−20').height(44).layoutWeight(1).fontColor(INK).panelAction()
              .focusable(false).pressMotion().enabled(this.keyboardPanelHeight > 220 && this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
              .onClick(() => { panelLayout.resizePanel(-20); })
            Button('+20').height(44).layoutWeight(1).fontColor(INK).panelAction()
              .focusable(false).pressMotion().enabled(this.keyboardPanelHeight < 420 && this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
              .onClick(() => { panelLayout.resizePanel(20); })
          }.width('100%')
          Button('恢复 ' + this.keyboardPanelDefaultHeight.toString()).height(44).width('100%').fontColor(INK).panelAction()
            .focusable(false).pressMotion().enabled(this.keyboardLayout !== 'floating' && this.keyboardLayout !== 'voice')
            .onClick(() => { panelLayout.resizePanel(this.keyboardPanelDefaultHeight - this.keyboardPanelHeight); })
          if (this.keyboardLayout === 'floating' || this.keyboardLayout === 'voice') {
            Text('固定键盘高度在普通、分离和单手布局中生效；悬浮布局保留独立尺寸。').fontSize(12).fontColor(MUTED)
          } else if (this.keyboardPanelActualHeight - this.keyboardBottomSafeInset < this.keyboardPanelHeight - 1) {
            Text('受当前屏幕空间限制，实际高度 ' + Math.round(this.keyboardPanelActualHeight - this.keyboardBottomSafeInset).toString()).fontSize(12).fontColor(MUTED)
          }
        }.width('100%').panelCard()
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
  }

  @Builder
  phraseSwipe(row: LiveSnippet) {
    Row({ space: 4 }) {
      this.clipboardAction($r('app.media.ime_pin'), row.pinned ? '取消置顶' : '置顶', () => {
        inputSession.saveActorSnippet(row.trigger, { trigger: row.trigger, template: row.template,
          category: row.category, pinned: !row.pinned });
      }, row.pinned === true)
      this.clipboardAction($r('app.media.ime_handwrite'), '编辑', () => { this.editPhrase(row); this.editingPhrase = true; })
      this.clipboardAction($r('app.media.ime_trash'), '删除', () => {
        AlertDialog.show({ title: '删除常用语？', message: row.template, primaryButton: { value: '取消', action: () => {} },
          secondaryButton: { value: '删除', action: () => {
            if (this.utility === 8 && !this.privacyRestricted && this.phraseRows().some((current: LiveSnippet) =>
              current.trigger === row.trigger && current.template === row.template)) inputSession.removeActorSnippet(row.trigger);
          } } });
      })
    }.height(52)
  }

  private phraseText(row: LiveSnippet): string {
    const now = new Date();
    const date = now.getFullYear() + '-' + String(now.getMonth() + 1).padStart(2, '0') + '-' + String(now.getDate()).padStart(2, '0');
    const time = String(now.getHours()).padStart(2, '0') + ':' + String(now.getMinutes()).padStart(2, '0');
    return row.template.replace(/\{date\}/g, date).replace(/\{time\}/g, time);
  }

  @Builder
  phrasePanel() {
    Scroll() {
      Column({ space: 8 }) {
        if (this.editorVerified && !this.password && !this.privacyRestricted) {
          if (this.editingPhrase) {
            TextInput({ text: this.phraseTrigger, placeholder: '缩写（小写字母、数字或下划线）' }).maxLength(24)
              .onChange((text: string) => { this.phraseTrigger = text; })
            TextArea({ text: this.phraseBody, placeholder: '常用语正文' }).height(68).maxLength(512)
              .onChange((text: string) => { this.phraseBody = text; })
            Row({ space: 6 }) {
              Button('取消').layoutWeight(1).fontColor(INK).backgroundColor(KEY).onClick(() => { this.resetPhrase(); this.editingPhrase = false; })
              Button('保存').layoutWeight(1).backgroundColor('#15845D').onClick(() => {
                this.savePhrase();
                if (!this.phraseBody && !this.phraseTrigger) this.editingPhrase = false;
              })
            }.width('100%')
          } else {
            Button('＋ 新增常用语').fontSize(14).fontColor(INK).height(32).backgroundColor(Color.Transparent)
              .onClick(() => { this.resetPhrase(); this.editingPhrase = true; })
            if (this.phraseRows().length) {
              List({ space: 5 }) {
                ForEach(this.phraseRows(), (row: LiveSnippet) => {
                  ListItem() {
                    Text((row.pinned ? '置顶 · ' : '') + row.template).fontColor(INK).fontSize(14).maxLines(2)
                      .padding(8).width('100%').height(52).backgroundColor(KEY).borderRadius(9)
                      .enabled(this.connected && !this.pendingCommit && !this.commitNeedsConfirmation && !this.writeInFlight)
                      .onClick(() => { inputSession.insert(this.phraseText(row)); this.closeAux(); })
                  }.swipeAction({ end: this.phraseSwipe.bind(this, row), edgeEffect: SwipeEdgeEffect.None })
                }, (row: LiveSnippet) => JSON.stringify(row))
              }.width('100%').height(this.phraseRows().length * 57).enableScrollInteraction(false).scrollBar(BarState.Off)
            }
          }
        }
        if (!this.editingPhrase) {
        Column({ space: 6 }) {
          ForEach(this.quickPhrases(), (phrase: string) => {
            Button(phrase, { type: ButtonType.Normal }).width('100%').height(48).fontColor(INK).fontSize(14)
              .backgroundColor(KEY).borderRadius(9).pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.password && !this.privacyRestricted)
              .accessibilityText('插入常用语：'+phrase).onClick(() => {
                inputSession.insert(phrase);
                this.phraseRecent = [phrase].concat(this.phraseRecent.filter((text: string) => text !== phrase)).slice(0, 6);
                this.closeAux();
              })
          }, (phrase: string) => phrase)
        }.width('100%')
        }
      }.width('100%').padding({ top: 4, bottom: 8 })
    }.width('100%').layoutWeight(1).scrollBar(BarState.Off)
      .onAppear(() => { this.phraseQuery = ''; })
      .onDisAppear(() => { this.editingPhrase = false; this.resetPhrase(); })
  }

  @Builder
  pendingBar() {
    Row({ space: 8 }) {
      Button('已写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 12))
        .fontColor(ACCENT).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .accessibilityText('文字已出现在输入框，确认并继续输入，不重复写入')
        .onClick(() => { inputSession.acknowledgePendingCommit(); })
      Button('重试写入', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 12))
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .enabled(!this.writeInFlight)
        .onClick(() => { inputSession.retryCommit(); })
      Button('取消待提交', { type: ButtonType.Normal }).height(32).layoutWeight(1).fontSize(Math.min(14, (this.keyboardWidth - 16) / 15))
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(20).padding(0).pressMotion().focusable(false)
        .onClick(() => { inputSession.cancelPendingCommit(); })
    }.height(HEADER_BODY_HEIGHT).width('100%')
  }

  private preeditActionsEnabled(): boolean {
    return this.connected && this.chinese && this.rimeReady && !this.password &&
      !!this.preedit && !this.pendingCommit && !this.commitNeedsConfirmation &&
      !this.writeInFlight && this.voicePhase === 'idle';
  }

  @Builder
  preeditBar() {
    Row() {
      if (this.actorActive) { this.draftEditor() }
      else {
        Text(this.encodingLabel()).fontSize(14).lineHeight(PREEDIT_HEIGHT).fontColor(INK).maxLines(1)
          .layoutWeight(1).padding({ left: 10 }).textAlign(TextAlign.Start)
          .enabled(this.preeditActionsEnabled()).accessibilityText('原样提交当前拼音编码：' + this.preedit)
          .onClick(() => { inputSession.commitRawPreedit(this.preedit); this.expanded = false; })
        Button('×', { type: ButtonType.Normal }).width(42).height(PREEDIT_HEIGHT).padding(0)
          .fontSize(15).fontColor(MUTED).backgroundColor(Color.Transparent).focusable(false)
          .enabled(this.preeditActionsEnabled()).accessibilityText('清除当前拼音编码')
          .onClick(() => { inputSession.clearPreedit(this.preedit); this.expanded = false; })
      }
    }.width('100%').height(PREEDIT_HEIGHT)
  }

  @Builder
  candidateBar() {
    Row({ space: 0 }) {
      if(this.actorActive && !this.preedit && this.clipboardSuggestions.length > 0){
        Button('剪贴板建议',{type:ButtonType.Normal}).height(30).fontSize(12).backgroundColor(KEY).fontColor(ACCENT).focusable(false)
          .enabled(!this.actorBlocked&&!this.password).onClick(()=>{this.utility=5;})
      }
      Scroll(this.candidateScroller) {
        Row({ space: 2 }) {
          if(this.actorActive){
            ForEach(this.visibleActorRows(false),(row:LiveRow,index:number)=>{
              Button(inputSession.actorCandidateLabel(row),{type:ButtonType.Normal}).height(CANDIDATE_HEIGHT).fontSize(this.candidateFont()).fontFamily(this.actorFont)
                .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular)
                .fontColor(this.highContrast ? '#000000' : index === 0 ? ACCENT : INK).backgroundColor(this.highContrast ? '#FFFFFF' : Color.Transparent)
                .labelStyle({ maxLines: 1, overflow: TextOverflow.None })
                .padding({ left: 12, right: 12, top: 0, bottom: 0 }).pressMotion().focusable(false).enabled(this.connected&&!this.actorBlocked)
                .onTouch((event: TouchEvent) => { this.actorCandidateTouch(row, event); })
                .onAccessibilityActionIntercept((action: AccessibilityAction) => this.actorCandidateAccessibility(row, action))
                .onClick(()=>{this.chooseActorCandidate(row);})
                .gesture(LongPressGesture().onAction(()=>{this.actorCandidateActions(row);}))
            },(row:LiveRow)=>row.presentationId||row.revision+':'+row.id+':'+row.text)
          } else {
          if (this.candidates.length === 0) {
            Text(this.fullAccess && !this.password ? '按住空格说话' : '本地输入')
              .fontSize(14).fontColor(MUTED).padding({ left: 12, right: 12 })
          }
          ForEach(this.visibleHandles(false), (handle: CandidateHandle, index: number) => {
            Button(handle.text, { type: ButtonType.Normal }).height(CANDIDATE_HEIGHT).fontSize(this.candidateFont()).fontFamily(this.actorFont)
              .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(this.highContrast ? '#000000' : index === 0 ? ACCENT : INK).backgroundColor(this.highContrast ? '#FFFFFF' : Color.Transparent)
              .labelStyle({ maxLines: 1, overflow: TextOverflow.None })
              .accessibilityText('候选'+(index+1)+'，'+handle.text+'，'+(handle.external?'云端':'本地'))
              .padding({ left: 12, right: 12, top: 0, bottom: 0 }).pressMotion().focusable(false)
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && this.voicePhase === 'idle' && !this.voiceHolding && (!this.chinese || this.rimeReady))
              .onTouch((event: TouchEvent) => { this.candidateTouch(handle, event); })
              .onAccessibilityActionIntercept((action: AccessibilityAction) => this.candidateAccessibility(handle, action))
              .onClick(() => { this.chooseCandidate(handle); })
          }, (handle: CandidateHandle) => handle.presentationId)
          }
        }.justifyContent(FlexAlign.Start).height(CANDIDATE_HEIGHT)
      }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1).height(CANDIDATE_HEIGHT)
        .align(Alignment.Start)
      Button({ type: ButtonType.Normal }) {
        Image(this.expanded ? $r('app.media.ime_chevron_up') : $r('app.media.ime_chevron_down')).width(25).height(25)
      }.width(44).height(CANDIDATE_HEIGHT).padding(0).borderRadius(12)
        .backgroundColor(Color.Transparent).pressMotion().focusable(false)
        .enabled((this.candidates.length > 0 || this.actorRows.length > 0) && this.voicePhase === 'idle' && !this.voiceHolding)
        .accessibilityText(this.expanded ? '收起候选词' : '展开候选词')
        .onClick(() => {
          this.expanded = !this.expanded; this.utility = 0;
          if (this.expanded) inputSession.loadMoreCandidates();
        })
    }.width('100%').height(CANDIDATE_HEIGHT)
  }

  @Builder
  keyRow(index: number) {
    Row({ space: this.keyGap() }) {
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        Button(this.layer === 2 ? '123' : this.chinese && this.preedit && !this.capsLock ? '分词' : this.capsLock ? '⇪' : this.uppercase ? '⬆' : '⇧', { type: ButtonType.Normal })
          .height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(Math.min(this.layer > 0 || this.preedit ? 15 : 25, glyphFunctionSize(this.keyHeight)))
          .fontColor(this.uppercase && this.layer === 0 ? ACCENT : INK)
          .backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false).enabled(this.connected)
          .accessibilityText(this.layer > 0 ? '数字键盘' : this.chinese && this.preedit && !this.capsLock ? '分词' : '切换大写')
          .onClick(() => { this.shift(); })
          .gesture(LongPressGesture().onAction(() => {
            if (this.layer === 0) {
              this.uppercase = true; this.capsLock = true;
            }
          }))
      }
      ForEach(this.row(index), (key: string, position: number) => {
        if (this.keyboardLayout === 'split' && position === (index === 2 ? 4 : 5)) { Blank().layoutWeight(2) }
        this.characterKey(key, this.hint(index, position), 'letter:' + index + ':' + position + ':' + key, 1, this.layer === 0)
      }, (key: string, position: number) => position.toString() + ':' + key + ':' + this.hint(index, position))
      if (index === 1 && this.layer === 0 && this.keyboardLayout !== 'split') { Blank().layoutWeight(0.5) }
      if (index === 2) {
        if (this.actorActive) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(25)
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.rimeStarting || this.actorActive)).accessibilityText('删除光标前的文字；左滑选删，上滑清空，右拉恢复')
          .onTouch((event:TouchEvent)=>{this.deleteTouch(event);})
          .onClick(() => { this.deleteClick(); })
          .gesture(LongPressGesture({ duration:this.actorActive?this.holdDelay:500, repeat: true }).onAction(() => { this.deleteClick(true); }))
        } else {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1 : 1.5).fontSize(glyphFunctionSize(this.keyHeight))
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.rimeStarting)).accessibilityText('删除光标前的文字')
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            this.keyHold.setBounds('backspace:letters', this.areaSize(newValue.width), this.areaSize(newValue.height));
          })
          .onTouch((event: TouchEvent) => { this.handleKeyTouch('backspace:letters', event); })
          .onAccessibilityActionIntercept((action: AccessibilityAction) =>
            this.handleKeyAccessibilityAction('backspace:letters', action))
          .onClick(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.tapAllowed('backspace:letters')) inputSession.backspace();
          })
          .gesture(LongPressGesture({ repeat: true }).onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.repeatAllowed('backspace:letters')) inputSession.backspace(true);
          }))
        }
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
      comma ? 'comma' : 'period', this.keyboardLayout === 'split' ? 0.85 : 0.9, false, true)
  }

  @Builder
  spaceKey(weight: number, keyId: string) {
    Button({ type: ButtonType.Normal }) {
      if (this.utility === 12) {
        Row({ space: 4 }) {
          Image($r('app.media.ime_microphone')).width(16).height(16)
          Text('空格').fontSize(14).fontColor(INK)
        }
      } else if (this.keyboardLayout === 'split') {
        Column({ space: 0 }) {
          Text(this.voiceHolding ? '松开输入' : (this.fullAccess ? '语音' : '空格')).fontSize(10).fontColor(MUTED)
          Text('⎵').fontSize(28).fontColor(INK)
        }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      } else {
        Text(this.voiceHolding ? '松开输入' : (this.chinese ? '空格' : 'space'))
          .fontSize(Math.min(16, glyphFunctionSize(this.keyHeight))).fontWeight(FontWeight.Medium).fontColor(INK)
          .width('100%').height('100%').textAlign(TextAlign.Center)
      }
    }.height(this.keyHeight).layoutWeight(weight).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
      .accessibilityText(this.fullAccess && !this.password ? '空格，长按语音输入' : '空格')
      .enabled(this.connected && !this.pendingCommit && !this.actorBlocked && (!this.chinese || this.rimeReady || this.rimeStarting || this.actorActive))
      .onAreaChange((_oldValue: Area, newValue: Area) => {
        this.keyHold.setBounds(keyId, this.areaSize(newValue.width), this.areaSize(newValue.height));
      })
      .onTouch((event: TouchEvent) => { this.spaceTouch(keyId, event); })
      .onAccessibilityActionIntercept((action: AccessibilityAction) =>
        this.handleKeyAccessibilityAction(keyId, action))
      .gesture(GestureGroup(GestureMode.Exclusive,
        LongPressGesture({ duration: SPACE_VOICE_DELAY, repeat: false })
          .onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.isCancelled(keyId)) return;
            // 只有真正认领到本键 hold owner 才允许启动；认领失败则仅标记长按以拦补发 tap。
            if (!this.keyHold.claimHoldVoice(keyId)) {
              this.keyHold.markLongPress(keyId);
              return;
            }
            if (this.fullAccess && !this.password && this.voicePhase === 'idle') inputSession.startVoice(true);
            else this.keyHold.cancelHeld(keyId); // BASIC/密码/非空闲：释放 claim，不启动语音
          })
          .onActionEnd(() => {
            this.syncKeyHoldContext();
            this.applyHoldResult(keyId, this.keyHold.finishGesture(keyId));
          })
          .onActionCancel(() => {
            this.syncKeyHoldContext();
            this.applyHoldResult(keyId, this.keyHold.cancelGesture(keyId));
          }),
        TapGesture().onAction(() => {
          this.syncKeyHoldContext();
          if (!this.spaceSliding && this.feedback.once('tap')) {
            if (this.keyHold.tapAllowed(keyId) && this.voicePhase === 'idle') {
              if (this.utility === 12) this.lockInk();
              inputSession.space();
            }
          }
        })
      ))
  }

  @Builder
  symbolCategories() {
    Row({ space: this.keyGap() }) {
      this.bottomKey('←', 1.35, () => { this.layer = 0; })
      ForEach(['◷', '中', '英', '{}', '$¥', '+−', 'ǎ', 'あ'], (label: string, index: number) => {
        Button(label, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).padding(0)
          .keySurface().backgroundColor(this.symbolPage === index ? KEY : FUNCTION_KEY).fontSize(16)
          .fontColor(this.symbolPage === index ? ACCENT : INK).focusable(false).pressMotion()
          .accessibilityText(['常用', '中文', '英文', '括号', '货币', '数学', '拼音', '日文'][index])
          .accessibilitySelected(this.symbolPage === index).onClick(() => { this.symbolPage = index; })
      })
    }.width('100%').height(this.keyHeight)
  }

  @Builder
  bottomRow() {
    Row({ space: this.keyGap() }) {
      this.bottomKey('符号', 1.2, () => { this.runShortcut('symbols'); })
      if (this.keyboardLayout !== 'split') { this.bottomKey('123', 1.1, () => { this.layer = 1; }) }
      Button(this.chinese ? '中' : 'EN', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 0.95 : 1.1)
        .fontSize(14).fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .accessibilityText(this.chinese ? '当前中文，点击切换英文，长按切换输入法' : '当前英文，点击切换中文，长按切换输入法')
        .enabled(this.connected && !this.password && !this.pendingCommit).onClick(() => { this.language(); })
        .gesture(LongPressGesture().onAction(() => { this.inputMethods(); }))
      if (this.keyboardLayout === 'split') { this.bottomKey('◎', 0.8, () => { this.inputMethods(); }) }
      this.punctuation(true)
      if (this.keyboardLayout === 'split') {
        this.spaceKey(1.2, 'space:left')
        Blank().layoutWeight(2)
        this.spaceKey(1.2, 'space:right')
      } else { this.spaceKey(3.2, 'space:main') }
      this.punctuation(false)
      if (this.keyboardLayout === 'split') {
        this.bottomKey('☺', 0.8, () => { this.utility = this.utility === 2 ? 0 : 2; })
        this.bottomKey('123', 0.9, () => { this.layer = this.layer === 1 ? 0 : 1; })
      }
      Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(this.keyboardLayout === 'split' ? 1.25 : 1.8)
        .fontSize(Math.min(16, glyphFunctionSize(this.keyHeight))).fontColor('#FFFFFF')
        .backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
        .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady || this.rimeStarting)).onClick(() => { inputSession.enter(); })
    }.width('100%').height(this.keyHeight)
  }

  @Builder
  digitRow() {
    Row({ space: this.keyGap() }) {
      ForEach(['1', '2', '3', '4', '5', '6', '7', '8', '9', '0'], (digit: string, index: number) => {
        if (this.keyboardLayout === 'split' && index === 5) { Blank().layoutWeight(2) }
        this.characterKey(digit, digitSymbol(digit, this.chinese), 'digit:' + digit, 1, false)
      }, (digit: string) => digit)
    }.height(DIGIT_HEIGHT).width('100%')
  }

  @Builder
  layoutOptions() {
    Column({ space: 0 }) {
      Row() {
        ForEach([0, 1, 2, 3, 4].slice(0, this.menuSplit(5)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString())
      }
      if (this.menuSplit(5) < 5) {
        Row() { ForEach([0, 1, 2, 3, 4].slice(this.menuSplit(5)), (index: number) => { this.layoutTool(index) }, (index: number) => index.toString()) }
      }
    }.width('100%').padding({ top: 4, bottom: 4 }).backgroundColor(PANEL_SURFACE).borderRadius(16)
  }

  @Builder
  layoutTool(index: number) {
    if (index === 0) { this.menuTile($r('app.media.ime_split'), '拇指模式', () => { this.selectLayout('split'); }) }
    else if (index === 1) { this.menuTile($r('app.media.ime_standard'), '自动适配', () => { this.selectLayout('standard'); }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_floating'), '悬浮模式', () => { this.selectLayout('floating'); }) }
    else if (index === 3) { this.menuTile($r('app.media.ime_onehand'), '左/右单手', () => { this.selectOneHand(); }) }
    else {
      // Keep the explicit FULL gate, and disable its surface for every unsafe start state.
      Column() {
        this.menuTile($r('app.media.ime_microphone'), '悬浮语音', () => { this.floatingVoice(); }, this.fullAccess)
      }.enabled(this.voiceCanStart())
    }
  }

  private menuSplit(count: number): number {
    return count * (this.menuTileSize() + 8) <= this.keyboardWidth ? count : Math.ceil(count / 2);
  }

  /** 悬浮语音键盘：缩成小窗并直接开麦，说完自动回关注入。 */
  private floatingVoice(): void {
    if (!this.voiceCanStart()) return;
    this.layer = 0;
    this.expanded = false;
    this.utility = 0;
    panelLayout.select('voice');
    inputSession.startVoice();
  }

  private selectOneHand():void {
    if(!this.actorActive){this.selectLayout('onehand');return;}
    ActionSheet.show({title:'单手键盘',message:'只调整实验键盘的位置，不改变上屏文字。',sheets:[
      {title:'左单手',action:()=>{this.actorLeftHand=true;this.selectLayout('onehand');}},
      {title:'右单手',action:()=>{this.actorLeftHand=false;this.selectLayout('onehand');}}
    ]});
  }
  private selectLayout(mode: string): void {
    this.presentationChanged();
    this.invalidateKeyHold();
    this.layer = 0; this.expanded = false; this.utility = 0; panelLayout.select(mode);
  }

  private menuTileSize(): number {
    return Math.min(72, panelTileSize(this.keyboardWidth));
  }

  private menuTileSelected(label: string): boolean {
    return (label === '拇指模式' && this.keyboardLayout === 'split') ||
      (label === '自动适配' && this.keyboardLayout === 'standard') ||
      ((label === '悬浮模式' || label === '悬浮键盘') && this.keyboardLayout === 'floating') ||
      (label === '单手模式' && this.keyboardLayout === 'onehand') ||
      (label === '悬浮语音' && this.keyboardLayout === 'voice') ||
      (label === '按键音' && this.keySound) || (label === '上滑输入' && this.swipeSymbols);
  }

  @Builder
  menuTile(icon: Resource, label: string, action: () => void, available: boolean = true, note: string = '') {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 2 }) {
        Image(icon).width(Math.min(25, this.menuTileSize() * 0.32)).height(Math.min(25, this.menuTileSize() * 0.32)).objectFit(ImageFit.Contain)
        Text(label).fontSize(Math.min(13, (this.menuTileSize() - 8) / label.length)).fontColor(INK).maxLines(1)
        if (note) {
          Text(label === '上滑输入' ? (this.swipeSymbols ? '已开启' : '已关闭') :
            label === '按键音' ? (this.keySound ? '已开启' : '已关闭') : note).fontSize(Math.min(10, this.menuTileSize() * 0.18)).fontColor(MUTED).maxLines(1)
        }
      }.width('100%').height('100%').justifyContent(FlexAlign.Center)
    }.width(this.menuTileSize()).height(this.menuTileSize()).margin(4).padding(4)
      .backgroundColor(this.menuTileSelected(label) ? PANEL_SELECTED : PANEL_ELEVATED).borderRadius(16)
      .pressMotion().focusable(false).enabled(available).accessibilitySelected(this.menuTileSelected(label))
      .shadow({ radius: 0.5, color: KEY_SHADOW, offsetX: 0, offsetY: 1 })
      .accessibilityText(label).onClick(() => { action(); })
  }

  @Builder
  commonTool(index: number) {
    if (index === 10) { this.menuTile($r('app.media.ime_keyboard'), '键盘选择', () => { this.toolSwiper.changeIndex(1, !this.reducedMotion); }) }
    else if (index === 11) { this.menuTile($r('app.media.ime_language'), '翻译', () => { this.openAux(11); }) }
    else if (index === 12) { this.menuTile($r('app.media.ime_floating'), '悬浮键盘', () => { this.selectLayout(this.keyboardLayout === 'floating' ? 'standard' : 'floating'); }) }
    else if (index === 13) { this.menuTile($r('app.media.ime_onehand'), '单手模式', () => { this.selectOneHand(); }) }
    else if (index === 0) { this.menuTile($r('app.media.ime_settings'), '设置', () => { inputSession.settings(); }, this.fullAccess) }
    else if (index === 1) { this.menuTile($r('app.media.ime_clipboard'), '剪贴板', () => { this.openAux(5); }) }
    else if (index === 2) { this.menuTile($r('app.media.ime_polish'), '润色', () => { this.openAux(6); }) }
    else if (index === 3) { this.menuTile($r('app.media.ime_font'), '大小与位置', () => { this.utility = 7; }) }
    else if (index === 4) { this.menuTile($r('app.media.ime_sound'), '按键音', () => { inputSession.toggleKeyOption('keySound'); }, this.fullAccess, '状态') }
    else if (index === 5) { this.menuTile($r('app.media.ime_tools'), '工具栏', () => { this.shortcutSlot = 0; this.utility = 3; }) }
    else if (index === 6) { this.menuTile($r('app.media.ime_switch'), '切换输入法', () => { this.inputMethods(); }) }
    else if (index === 7) { this.menuTile($r('app.media.ime_emoji'), '表情', () => { this.utility = this.actorActive ? 13 : 2; }) }
    else if (index === 8) { this.menuTile($r('app.media.ime_swipe'), '上滑输入', () => { inputSession.toggleKeyOption('swipeSymbols'); }, true, '状态') }
    else { this.menuTile($r('app.media.ime_tools'), '编辑', () => { this.utility = 10; }, this.connected && this.editorVerified && !this.password && !this.pendingCommit && !this.commitNeedsConfirmation) }
  }

  @Builder
  commonTools() {
    Column() {
      ForEach(this.toolRows(), (indices: number[]) => {
        Row() {
          ForEach(indices, (index: number) => { this.commonTool(index) }, (index: number) => index.toString())
        }.width('100%').height(this.menuTileSize() + 8).justifyContent(FlexAlign.Center)
      }, (indices: number[]) => indices.join(','))
    }.width('100%').backgroundColor(PANEL_SURFACE).borderRadius(16)
  }

  private toolRows(): number[][] {
    const count = Math.min(4, Math.max(1, Math.floor(this.keyboardWidth / (this.menuTileSize() + 8))));
    const rows: number[][] = [];
    // Android ImeToolbarConfig order, followed by Harmony-specific controls.
    const items = [7, 3, 10, 5, 1, 11, 2, 12, 13, 6, 0, 4, 8, 9];
    for (let i = 0; i < items.length; i += count) rows.push(items.slice(i, i + count));
    return rows;
  }

  @Builder
  keyboardChoice(label: string, glyph: string, action: () => void) {
    Button({ type: ButtonType.Normal }) {
      Column({ space: 5 }) {
        Text(glyph).fontSize(21).fontColor(ACCENT).height(26).maxLines(1)
        Text(label).fontColor(INK).fontSize(Math.min(14, this.keyboardWidth / 21)).height(20).maxLines(1)
      }.justifyContent(FlexAlign.Center).width('100%')
    }.layoutWeight(1).height(Math.max(62, Math.min(92, (this.voiceBody() - 24) / 2)))
      .padding(0).backgroundColor(KEY).borderRadius(12).focusable(false).accessibilityText(label)
      .enabled(this.connected && this.editorVerified && !this.password && !this.actorBlocked && !this.pendingCommit && !this.preedit)
      .onClick(action)
  }

  private selectScheme(wubi: boolean): void {
    if (!this.actorActive) {
      this.getUIContext().getPromptAction().showToast({ message: '五笔和双拼需要先在键盘设置启用事务输入' });
      return;
    }
    if (inputSession.selectActorScheme(wubi)) this.inputMode(true);
  }

  @Builder
  keyboardPicker() {
    Column({ space: 8 }) {
      Row({ space: 8 }) {
        this.keyboardChoice('拼音九键', '九', () => { if (inputSession.selectNinePinyin()) this.inputMode(true); })
        this.keyboardChoice('拼音二十六键', 'ABC', () => { this.fullPinyin(); })
        this.keyboardChoice('手写', '写', () => { this.openInk(); })
      }.width('100%')
      Row({ space: 8 }) {
        this.keyboardChoice('五笔键盘', '五', () => { this.selectScheme(true); })
        this.keyboardChoice('双拼键盘', '双', () => { this.selectScheme(false); })
        this.keyboardChoice('笔画键盘', '一丨丿', () => { this.utility = 16; this.loadStrokeTable(); })
      }.width('100%')
    }.padding({ left: 6, right: 6 }).width('100%')
  }

  @Builder
  floatingHandle() {
    Row({ space: 4 }) {
      Button('−').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('缩小悬浮键盘')
        .onClick(() => { panelLayout.resize(-0.1); })
      Row() { Text('━━━━').fontSize(16).fontColor(MUTED) }
        .height(24).layoutWeight(5).justifyContent(FlexAlign.Center).backgroundColor(PANEL_SURFACE).borderRadius(12).accessibilityText('拖动悬浮键盘')
        .gesture(PanGesture().onActionStart(() => { panelLayout.beginMove(); })
          .onActionUpdate((event: GestureEvent) => { panelLayout.drag(event.offsetX, event.offsetY); })
          .onActionEnd(() => { panelLayout.endMove(); })
          .onActionCancel(() => { panelLayout.endMove(); }))
      Button('+').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('放大悬浮键盘')
        .onClick(() => { panelLayout.resize(0.1); })
      Button('↙').height(24).layoutWeight(1).fontSize(18).padding(0).pressMotion().focusable(false)
        .fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(12).accessibilityText('恢复固定键盘')
        .onClick(() => { panelLayout.select('standard'); })
    }.height(24).width('100%').backgroundColor(PANEL_SURFACE).borderRadius(12)
  }

  @Builder
  numberPad() {
    Row({ space: 6 }) {
      Column({ space: 7 }) {
        ForEach(['+', '-', '×', '÷'], (value: string) => {
          Button(value, { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
        }, (value: string) => value)
      }.layoutWeight(1)
      Column({ space: 7 }) {
        ForEach([['1', '2', '3'], ['4', '5', '6'], ['7', '8', '9']], (row: string[], index: number) => {
          Row({ space: 6 }) {
            ForEach(row, (value: string) => {
              Button(value, { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
                .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
                .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert(value); })
            }, (value: string) => value)
          }.width('100%').height(this.keyHeight)
        }, (row: string[], index: number) => index.toString())
        Row({ space: 6 }) {
          Button('返回', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(14)
            .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
            .onClick(() => { this.layer = 0; })
          Button('0', { type: ButtonType.Normal }).height(this.keyHeight).layoutWeight(1).fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
            .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
            .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { this.insert('0'); })
          this.spaceKey(1, 'space:numpad')
        }.height(this.keyHeight).width('100%')
      }.layoutWeight(3.6)
      Column({ space: 7 }) {
        Button('⌫', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphFunctionSize(this.keyHeight))
          .fontColor(INK).backgroundColor(FUNCTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).accessibilityText('删除光标前的文字')
          .onAreaChange((_oldValue: Area, newValue: Area) => {
            this.keyHold.setBounds('backspace:numpad', this.areaSize(newValue.width), this.areaSize(newValue.height));
          })
          .onTouch((event: TouchEvent) => { this.handleKeyTouch('backspace:numpad', event); })
          .onAccessibilityActionIntercept((action: AccessibilityAction) =>
            this.handleKeyAccessibilityAction('backspace:numpad', action))
          .onClick(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.tapAllowed('backspace:numpad')) inputSession.backspace();
          })
          .gesture(LongPressGesture({ repeat: true }).onAction(() => {
            this.syncKeyHoldContext();
            if (this.keyHold.repeatAllowed('backspace:numpad')) inputSession.backspace(true);
          }))
        Button('.', { type: ButtonType.Normal }).height(this.keyHeight).width('100%').fontSize(glyphPrimarySize(this.keyFontSize, this.keyHeight, true))
          .fontColor(INK).backgroundColor(KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && !this.actorBlocked && (!this.chinese || this.rimeReady || this.actorActive))
          .accessibilityText('小数点').onClick(() => { inputSession.insertDecimal(); })
        Button(this.enterLabel, { type: ButtonType.Normal }).height(this.keyHeight * 2 + 7).width('100%').fontSize(Math.min(17, glyphFunctionSize(this.keyHeight)))
          .fontColor('#FFFFFF').backgroundColor(ACTION_KEY).keySurface().padding(0).pressMotion().focusable(false)
          .enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady)).onClick(() => { inputSession.enter(); })
      }.layoutWeight(1.2)
    }.width('100%').layoutWeight(1).alignItems(VerticalAlign.Center)
  }

  @Builder
  expandedCandidates() {
    Row({ space: 4 }) {
      Scroll() {
        Column({ space: 8 }) {
          ForEach(this.encodingLabel().split("'"), (part: string) => {
            Text(part).fontSize(15).fontColor(ACCENT).maxLines(2).textAlign(TextAlign.Center).width('100%')
          })
        }.width('100%').padding({ top: 10, bottom: 10 })
      }.width(Math.min(62, this.keyboardWidth * 0.16)).height('100%').align(Alignment.Top).scrollBar(BarState.Off)
      if (this.candidateCount() === 0) {
        Text('暂无单字').layoutWeight(1).fontColor(MUTED).textAlign(TextAlign.Center)
      } else {
      Scroll(this.expandedScroller) {
        Flex({ wrap: FlexWrap.Wrap }) {
        if(this.actorActive){
          ForEach(this.visibleActorRows(true),(row:LiveRow,index:number)=>{
            Button({ type: ButtonType.Normal }) {
              Text(inputSession.actorCandidateLabel(row)).fontSize(this.candidateFont()).fontFamily(this.actorFont).fontColor(this.highContrast ? '#000000' : INK)
                .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular).wordBreak(WordBreak.BREAK_ALL)
            }.constraintSize({ minHeight: 44, minWidth: 44, maxWidth: '100%' }).backgroundColor(Color.Transparent)
              .padding({ left: 10, right: 10, top: 6, bottom: 6 }).pressMotion().focusable(false)
              .accessibilityText(inputSession.actorCandidateLabel(row))
              .enabled(this.connected && !this.actorBlocked && !this.pendingCommit && !this.candidatesLoading && this.voicePhase === 'idle' && !this.voiceHolding).onClick(()=>{this.chooseActorCandidate(row);})
              .onTouch((event: TouchEvent) => { this.actorCandidateTouch(row, event); })
              .onAccessibilityActionIntercept((action: AccessibilityAction) => this.actorCandidateAccessibility(row, action))
              .gesture(LongPressGesture().onAction(()=>{this.actorCandidateActions(row);}))
          },(row:LiveRow)=>row.presentationId||row.revision+':'+row.id+':'+row.text)
        }else{
        ForEach(this.visibleHandles(true), (handle: CandidateHandle, index: number) => {
            Button({ type: ButtonType.Normal }) {
              Text(handle.text).fontSize(this.candidateFont()).fontFamily(this.actorFont).fontColor(this.highContrast ? '#000000' : INK)
                .fontWeight(index === 0 ? FontWeight.Medium : FontWeight.Regular).wordBreak(WordBreak.BREAK_ALL)
            }.constraintSize({ minHeight: 44, minWidth: 44, maxWidth: '100%' }).backgroundColor(Color.Transparent)
              .padding({ left: 10, right: 10, top: 6, bottom: 6 }).pressMotion().focusable(false)
              .accessibilityText('候选'+(this.candidatePageIndex()*24+index+1)+'，'+handle.text+'，'+(handle.external?'云端':'本地'))
              .enabled(this.connected && !this.pendingCommit && !this.candidatesLoading && this.voicePhase === 'idle' && !this.voiceHolding && (!this.chinese || this.rimeReady))
              .onTouch((event: TouchEvent) => { this.candidateTouch(handle, event); })
              .onAccessibilityActionIntercept((action: AccessibilityAction) => this.candidateAccessibility(handle, action))
              .onClick(() => { this.chooseCandidate(handle); })
        }, (handle: CandidateHandle) => handle.presentationId)
        }
        }.width('100%')
      }.height('100%').layoutWeight(1).scrollBar(BarState.Off).align(Alignment.Top)
      }
      Column({ space: 5 }) {
        Button('返回').railKey().onClick(() => { this.expanded = false; })
        Button('⌫').railKey().accessibilityText('删除').enabled(this.connected && !this.pendingCommit && !this.actorBlocked && !this.writeInFlight)
          .onClick(() => { inputSession.backspace(); })
        Button(this.singles ? '全字' : '单字').railKey().accessibilitySelected(this.singles)
          .onClick(() => { this.singles = !this.singles; this.moveCandidatePage(-this.candidatePage); })
        Button('上翻').railKey().enabled(this.candidatePageIndex() > 0).accessibilityText('上一屏候选')
          .onClick(() => { this.moveCandidatePage(-1); })
        Button(this.candidatesLoading ? '加载中' : '下翻').railKey()
          .enabled(!this.candidatesLoading && ((this.candidatePageIndex() + 1) * 24 < this.candidateCount() || (!this.actorActive && this.hasNext)))
          .accessibilityText('下一屏候选').onClick(() => {
            if ((this.candidatePageIndex() + 1) * 24 < this.candidateCount()) this.moveCandidatePage(1);
            else if (!this.actorActive && this.hasNext) inputSession.loadMoreCandidates();
          })
      }.width(Math.min(56, this.keyboardWidth * 0.18)).height('100%')
    }.width('100%').layoutWeight(1).backgroundColor(PANEL_SURFACE).borderRadius(8)
      .transition(TransitionEffect.OPACITY.animation({ duration: this.reducedMotion ? 0 : 120 }))
  }

  @Builder
  toolTabs() {
    Row() {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.ime_chevron_down')).width(22).height(22)
      }.width(40).height(HEADER_BODY_HEIGHT).borderRadius(20).padding(0)
        .backgroundColor(PANEL_ELEVATED).pressMotion().focusable(false).accessibilityText('返回键盘')
        .onClick(() => { this.closeAux(); })
      Stack({ alignContent: Alignment.Start }) {
        Row() {}.width(this.toolTabWidth()).height(34).backgroundColor(PANEL_SELECTED).borderRadius(20)
          .translate({ x: this.toolPosition * this.toolTabWidth() }).hitTestBehavior(HitTestMode.None)
        Row({ space: 0 }) {
          ForEach(this.keyboardWidth < 300 ? ['常用', '输入', '布局'] : ['常用功能', '输入方式', '键盘模式'], (label: string, index: number) => {
            Button(label, { type: ButtonType.Normal }).height(34).width(this.toolTabWidth())
              .fontSize(Math.min(14, this.toolTabWidth() / label.length))
              .fontWeight(this.toolTab === index ? FontWeight.Medium : FontWeight.Regular)
              .fontColor(this.toolTab === index ? INK : MUTED).backgroundColor(Color.Transparent)
              .borderRadius(20).padding(0).pressMotion().focusable(false).accessibilitySelected(this.toolTab === index)
              .accessibilityText(['常用功能', '输入方式', '键盘模式'][index]).onClick(() => {
                if (this.reducedMotion) this.toolPosition = index;
                this.toolSwiper.changeIndex(index, !this.reducedMotion);
              })
          }, (label: string) => label)
        }
      }.width(this.toolTabWidth() * 3 + 16).height(HEADER_BODY_HEIGHT).padding({ left: 8, right: 8 })
        .backgroundColor(PANEL_SURFACE).borderRadius(22)
      Row() {}.width(40)
    }.width(this.keyboardWidth).height(HEADER_BODY_HEIGHT).justifyContent(FlexAlign.SpaceBetween)
  }

  private toolTabWidth(): number {
    return panelTabWidth(this.keyboardWidth);
  }

  @Builder
  toolPage(tab: number) {
    Column({ space: 8 }) {
      Scroll() {
        Column({ space: 10 }) {
          if (tab === 0) {
            this.commonTools()
          } else if (tab === 1) {
            this.keyboardPicker()
            Column({ space: 4 }) {
              Row({ space: 5 }) {
                Button('英文').layoutWeight(1).fontColor(INK).panelAction().onClick(() => { this.inputMode(false); })
                Button('语音').layoutWeight(1).fontColor(INK).panelAction().enabled(this.fullAccess && this.voiceCanStart()).onClick(() => { this.selectVoicePage(); })
                Button('符号').layoutWeight(1).fontColor(INK).panelAction().onClick(() => { this.runShortcut('symbols'); })
                Button('数字').layoutWeight(1).fontColor(INK).panelAction().onClick(() => { this.runShortcut('numbers'); })
              }.width('100%')
              Button('词库与云候选').width('100%').height(44).panelAction().fontColor(INK)
                .pressMotion().focusable(false).onClick(() => { this.utility = 4; })
            }.width('100%')
          } else {
            this.layoutOptions()
          }
        }.width('100%').padding({ top: 4, bottom: 8 })
      }.width('100%').height('100%').scrollBar(BarState.Off)
        .backgroundColor(PANEL_SURFACE).borderRadius(16)
    }.width('100%').height('100%')
  }

  @Builder
  tools() {
    Swiper(this.toolSwiper) {
      this.toolPage(0)
      this.toolPage(1)
      this.toolPage(2)
    }.width(this.keyboardWidth).layoutWeight(1).backgroundColor(PANEL_SURFACE).borderRadius(16)
      .transition(TransitionEffect.translate({ y: 12 }).combine(TransitionEffect.OPACITY))
      .index(this.toolTab).indicator(false).loop(false)
      .duration(this.reducedMotion ? 0 : 220).curve(Curve.EaseOut).onChange((index: number) => {
        this.toolTab = index;
        if (this.reducedMotion) this.toolPosition = index;
      })
      .onContentDidScroll((_selected: number, index: number, position: number, _length: number) => {
        this.toolPosition = Math.max(0, Math.min(2, index - position));
      })
      .onAnimationEnd((index: number) => { this.toolPosition = index; })
  }

  @Builder
  emoji() {
    Column({ space: 0 }) {
      Scroll() {
        Column({ space: 8 }) {
          Text('表情').fontSize(15).fontWeight(FontWeight.Medium).fontColor(INK)
          Text('点击表情写入当前输入框').fontSize(12).fontColor(MUTED)
          Flex({ wrap: FlexWrap.Wrap, justifyContent: FlexAlign.Center }) {
            ForEach(['😀', '😄', '😊', '🥰', '😍', '😎', '🤔', '😂', '🥹', '😭', '😅', '😴', '👍', '👏', '🙏', '💪', '❤️', '🎉', '🌹', '✨', '✅', '💡', '☀️', '🎂'], (value: string) => {
              Button(value, { type: ButtonType.Normal }).width(panelCellWidth(this.keyboardWidth, 6)).height(48).margin(3).fontSize(27)
                .panelAction().pressMotion().focusable(false).enabled(this.connected && !this.pendingCommit && (!this.chinese || this.rimeReady))
                .onClick(() => { inputSession.insert(value); })
            }, (value: string) => value)
          }.width('100%').panelCard()
        }.width('100%').padding({ top: 4, bottom: 8 })
      }.width('100%').layoutWeight(1).scrollBar(BarState.Auto)
      Row({ space: 6 }) {
        Button('⌫').layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(18, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
          .focusable(false).enabled(this.localPanelEditing()).accessibilityText('删除光标前的文字')
          .onClick(() => { if (this.localPanelEditing()) inputSession.backspace(); })
        Button(this.enterLabel, { type: ButtonType.Normal }).layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(13, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor('#FFFFFF').backgroundColor(ACTION_KEY).borderRadius(22)
          .focusable(false).enabled(this.localPanelEditing()).accessibilityText(this.enterLabel)
          .onClick(() => { if (this.localPanelEditing()) inputSession.enter(); })
        Button('返回键盘').layoutWeight(1.6).height(voiceFooterHeight(this.voiceBody())).padding(0)
          .fontSize(Math.min(14, (this.keyboardWidth - 12) / 10, voiceFooterHeight(this.voiceBody()) * 0.6)).fontColor(INK).backgroundColor(PANEL_ELEVATED).borderRadius(22)
          .focusable(false).onClick(() => { this.utility = 0; })
      }.width('100%').height(voiceFooterHeight(this.voiceBody()))
    }.width('100%').layoutWeight(1)
  }

  private voiceTouch(event: TouchEvent): void {
    if (event.touches.length > 1 || event.type === TouchType.Cancel) { inputSession.cancelVoiceHold(); return; }
    const point = event.touches[0];
    if (!point) return;
    if (event.type === TouchType.Down) { this.voiceZone = ''; this.voiceOrigin = point.windowY; }
    if (event.type === TouchType.Move && this.voiceHolding) {
      this.voiceZone = slideIntent(point.windowX - this.panelLeft, this.voiceOrigin - point.windowY, this.keyboardWidth);
    }
  }

  @Builder
  voiceMainKeyboard() {
    this.voiceStartPanel()
  }
  @Builder
  voicePanel() {
    Column({ space: 0 }) {
      if(this.actorEnabled&&this.voicePhase==='review'&&this.speechWords.length){
        Scroll(){Row(){ForEach(this.speechWords,(word:SpeechWord,index:number)=>{
          Button(word.original).onClick(()=>{const revision=this.speechWordRevision;ActionSheet.show({title:'词级替代（仅键盘草稿）',message:'仅修改本次 ASR 草稿，不替换宿主已提交文字。',sheets:[word.original].concat(word.alternatives).map((value:string,choice:number):SheetInfo=>({title:value,action:()=>{if(this.speechWordRevision===revision)inputSession.voiceWord(revision,index,choice);}}))});})
        })}}.height(40).scrollable(ScrollDirection.Horizontal)
      }
      if (this.speechSuggestion) {
        Text('迟到润色建议（未采用）：' + this.speechSuggestion).fontSize(14).fontColor(MUTED).maxLines(3)
      }
      if (this.voicePhase === 'preview_only' || this.voicePhase === 'outcome_unknown') {
        Text(this.voicePhase === 'outcome_unknown' ? '写入结果未知，请先检查输入框，勿重复粘贴' : '仅预览，未写入').fontColor(INK)
        Text(this.status).fontSize(12).fontColor(MUTED).maxLines(2)
        Scroll() { Text(this.voiceText).fontSize(18).fontColor(INK).width('100%') }.layoutWeight(1)
        this.voiceRecovery()
      } else if (this.voicePhase === 'review' || this.voicePhase === 'inserting') {
        Scroll() { Text(this.voiceText).fontSize(22).fontColor(INK).width('100%') }
          .width('100%').layoutWeight(1)
        Row({ space: 6 }) {
          Button('重新输入').layoutWeight(1).height(voiceFooterHeight(this.voiceBody())).padding(0)
            .focusable(false).enabled(this.voicePhase === 'review').fontSize(Math.min(14, voiceFooterHeight(this.voiceBody()) * 0.6))
            .fontColor(INK).backgroundColor(VOICE_SURFACE).onClick(() => { inputSession.cancelVoice(); })
          // Preserve FULL/review, with additional editor/write guards on its parent.
          Column() {
            Button(this.voicePhase === 'inserting' ? '正在写入' : '确认写入').width('100%')
              .height(voiceFooterHeight(this.voiceBody())).padding(0).focusable(false)
              .fontSize(Math.min(14, voiceFooterHeight(this.voiceBody()) * 0.6))
              .enabled(this.fullAccess && this.voicePhase === 'review').fontColor('#FFFFFF').backgroundColor(ACCENT)
              .onClick(() => { if (this.voiceCanConfirm()) inputSession.confirmVoice(); })
          }.layoutWeight(1).enabled(this.voiceCanConfirm())
        }.width('100%').height(voiceFooterHeight(this.voiceBody()))
      } else {
        Column({ space: 4 }) {
          if (this.voiceBody() - voiceFooterHeight(this.voiceBody()) >= 44) {
            Text(this.voicePhase === 'recording' ? '正在听你说，再次点击结束' : this.voicePhase === 'processing' ? '正在识别…' : '正在准备…')
              .height(18).fontSize(12).fontColor(MUTED).maxLines(1)
          }
          if (this.voicePhase === 'recording') {
            Row() {
              Column() {
                this.voiceSide(this.voiceAction === 'polish' ? $r('app.media.ime_dictionary') : $r('app.media.ime_polish'),
                  this.voiceAction === 'polish' ? this.voiceCaption : '风格包润色', () => { this.pickRecording('polish'); }, this.voiceAction === 'polish')
              }.layoutWeight(1)
            Stack({ alignContent: Alignment.Center }) {
              // Keep the accessible stop action; decoration draws over its legend.
              Button('说完了').width(voiceControlHeight(this.voiceBody(), true)).height(voiceControlHeight(this.voiceBody(), true))
                .padding(0).focusable(false).fontColor(Color.Transparent).backgroundColor(VOICE_RECORDING).borderRadius(48)
                .accessibilityText('说完了，结束录音').onClick(() => { inputSession.stopVoice(this.voiceAction, this.voiceChoice); })
              this.voiceWaveform(false)
            }.width(voiceControlHeight(this.voiceBody(), true)).height(voiceControlHeight(this.voiceBody(), true))
              .transition(TransitionEffect.OPACITY.animation({ duration: this.reducedMotion ? 0 : 100 }))
              Column() {
                this.voiceSide(this.voiceAction === 'translate' ? $r('app.media.ime_switch') : $r('app.media.ime_language'),
                  this.voiceAction === 'translate' ? this.voiceCaption : '翻译', () => { this.pickRecording('translate'); }, this.voiceAction === 'translate')
              }.layoutWeight(1)
            }.width('100%')
          } else {
            Column() {
              Text(this.voicePhase === 'processing' ? '正在识别…' : '正在准备…')
                .fontSize(Math.min(13, voiceControlHeight(this.voiceBody(), false) * 0.5)).fontColor(VOICE_ON_PRIMARY).maxLines(1)
            }.width(Math.min(147, this.keyboardWidth)).height(voiceControlHeight(this.voiceBody(), false))
              .justifyContent(FlexAlign.Center).backgroundColor(VOICE_PRIMARY).borderRadius(30)
          }
        }.width('100%').layoutWeight(1).justifyContent(FlexAlign.Center)
      }
      Row({ space: 6 }) {
        Button('返回键盘').width('42%').height(voiceFooterHeight(this.voiceBody())).padding(0)
          .focusable(false).fontSize(Math.min(13, (this.keyboardWidth - 12) / 12, voiceFooterHeight(this.voiceBody()) * 0.6))
          .fontColor(INK).backgroundColor(VOICE_SURFACE).borderRadius(22)
          .onClick(() => { inputSession.cancelVoice(); this.utility = 0; })
      }.width('100%').height(voiceFooterHeight(this.voiceBody())).justifyContent(FlexAlign.Center)
    }.width('100%').layoutWeight(1)
  }

  @Builder
  voiceRecovery() {
    Row({ space: 6 }) {
      Button('丢弃草稿').layoutWeight(1).focusable(false).onClick(() => { inputSession.cancelVoice(); })
      Button('复制全文').layoutWeight(1).focusable(false).enabled(this.fullAccess && this.editorVerified && !this.password)
        .onClick(() => { inputSession.copyVoice(); })
    }.width('100%')
  }

  private voiceCanConfirm(): boolean {
    return this.fullAccess && this.connected && this.editorVerified && !this.password && !this.pendingCommit &&
      !this.writeInFlight && !this.commitNeedsConfirmation && !this.preedit && this.voicePhase === 'review';
  }

  @Builder
  spaceVoiceFeedback() {
    // The touch owner stays mounted under this non-interactive overlay.
    Column({ space: 4 }) {
      Row() {
        ForEach(['polish', 'cancel', 'translate'], (zone: string, index: number) => {
          Text(['润色', '取消', '翻译'][index]).layoutWeight(1).height(42).textAlign(TextAlign.Center)
            .fontSize(this.voiceZone === zone ? 19 : 16).fontWeight(FontWeight.Medium)
            .fontColor(this.voiceZone === zone ? (index === 1 ? VOICE_RECORDING : ACCENT) : MUTED)
        })
      }.width('100%')
      Blank().layoutWeight(1)
      if (this.voicePhase === 'recording' && this.voiceBody() >= 44) { this.voiceWaveform(true) }
      if (this.voiceBody() >= 40) {
        Text(this.voicePhase === 'recording' ? '正在听你说' : '正在准备麦克风…')
          .height(18).fontSize(15).fontColor(INK).maxLines(1)
      }
      Text(this.voiceZone === 'cancel' ? '松开取消' : this.voiceZone === 'polish' ? '松开润色' :
        this.voiceZone === 'translate' ? '松开翻译' : '松开输入 · 上滑选择').height(Math.min(18, this.voiceBody()))
        .fontSize(Math.min(13, this.voiceBody() * 0.6)).fontColor(MUTED).maxLines(1)
      Blank().layoutWeight(1)
    }.width('100%').height('100%').justifyContent(FlexAlign.Center)
      .backgroundColor(VOICE_SURFACE).hitTestBehavior(HitTestMode.None)
  }

  private onHeaderNoticeChanged(): void {
    this.dismissedHeaderNotice = '';
    if (this.status.startsWith('语音提示：')) {
      try {
        const promptAction = this.getUIContext().getPromptAction();
        promptAction.showToast({ message: this.status.slice(5), duration: 2000, bottom: '85%' });
        this.dismissedHeaderNotice = this.headerNoticeIdentity();
      } catch (_) { /* Keep the accessible notice when the system toast is unavailable. */ }
    }
  }

  private headerNoticeIdentity(): string {
    return inputSession.bindingVersion().toString() + ':' + this.settingsStatus + ':' + this.status + ':' + this.symbolFeedback +
      ':' + this.rimeReady + ':' + this.securityMode + ':' + this.preedit;
  }

  private headerHintVisible(): boolean {
    if (this.previewId !== '') return true;
    if (this.dismissedHeaderNotice === this.headerNoticeIdentity()) return false;
    return this.settingsStatus !== '' || this.symbolFeedback !== '' ||
      (this.voicePhase === 'idle' && this.status !== '可输入' && this.status !== 'Rime 拼音' && this.status !== '等待输入框' && this.status !== '正在准备中文输入…');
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
    Row() {
      if (!this.editingDraft) {
        Text(this.encodingLabel()).fontSize(14).fontColor(INK).maxLines(1).layoutWeight(1).padding({ left: 10 })
          .accessibilityText('编辑草稿：' + this.encodingLabel()).onClick(() => { this.editingDraft = true; })
      } else {
        Scroll() {
          Row() {
            ForEach(this.visibleDraftRuns(), (run: DraftRun) => {
              if (this.draftCursor === run.start) { Row() {}.width(1).height(15).backgroundColor(INK) }
              Text(draftDisplayLabel(run.text)).height(PREEDIT_HEIGHT).fontSize(14).fontColor(INK).padding({ left: 2, right: 2 })
                .onClick(() => { inputSession.actorDraftCursor(run.start); })
            }, (run: DraftRun) => run.start.toString() + run.text)
            if (this.draftCursor < 0 || this.draftCursor === Array.from(this.preedit).length) {
              Row() {}.width(1).height(15).backgroundColor(INK)
            }
            Text('  ').height(PREEDIT_HEIGHT).accessibilityText('移到末尾')
              .onClick(() => { inputSession.actorDraftCursor(Array.from(this.preedit).length); })
          }
        }.scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off).layoutWeight(1)
        Text('完成').fontSize(13).fontColor(INK).width(42).onClick(() => { this.editingDraft = false; })
      }
    }.height(PREEDIT_HEIGHT).width('100%')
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
    if (this.settingsStatus) return this.settingsStatus;
    if (this.symbolFeedback) return this.symbolFeedback;
    if (this.status !== '可输入' && this.status !== 'Rime 拼音' && this.status !== '等待输入框') return this.status;
    if (this.preedit) return this.preedit;
    // 安全模式提示只在正常状态出现：不覆盖 pinyin preedit/preview/符号反馈，也不掩盖错误 status。
    if (!this.fullAccess && (this.status === '可输入' || this.status === 'Rime 拼音' || this.status === '等待输入框')) {
      return this.securityStatus;
    }
    // Rime initialization is deliberately not a blocking overlay: the keyboard is usable immediately.
    // Idle chrome stays quiet; symbol hints are already shown on the keys.
    if (this.status === '可输入' || this.status === 'Rime 拼音') return '';
    return this.status;
  }

  @Builder
  headerNotice() {
    Row({ space: 4 }) {
      Button({ type: ButtonType.Normal }) {
        Image($r('app.media.openless_icon')).width(23).height(23)
      }.width(44).height(HEADER_BODY_HEIGHT).padding(0).backgroundColor(PANEL_ELEVATED).borderRadius(20)
        .pressMotion().focusable(false).accessibilityText('输入法工具')
        .onClick(() => { this.openTools(0); })
      Text(this.headerHint()).fontSize(12).fontColor(MUTED).maxLines(2)
        .textOverflow({ overflow: TextOverflow.Ellipsis }).layoutWeight(1)
      if (!this.previewId) {
        Button('×', { type: ButtonType.Normal }).width(40).height(HEADER_BODY_HEIGHT)
          .fontSize(22).fontColor(MUTED).padding(0).backgroundColor(PANEL_ELEVATED).borderRadius(20)
          .pressMotion().focusable(false).accessibilityText('关闭提示，返回键盘工具栏')
          .onClick(() => { this.dismissedHeaderNotice = this.headerNoticeIdentity(); })
      }
    }.height(HEADER_BODY_HEIGHT).width('100%')
  }

  /** Capsule shown in the floating voice layout: mic, level, live text, back to keyboard. */
  @Builder
  voiceCapsule() {
    Column({ space: capsuleRowGap(this.keyboardPanelActualHeight) }) {
      Row({ space: 6 }) {
        Stack({ alignContent: Alignment.Center }) {
          Button(this.voicePhase === 'recording' ? '结束' : '说话', { type: ButtonType.Normal })
            .width(capsuleControlHeight(this.keyboardPanelActualHeight)).height(capsuleControlHeight(this.keyboardPanelActualHeight))
            .padding(0).borderRadius(28).fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4))
            .fontColor(this.voicePhase === 'recording' ? Color.Transparent : VOICE_ON_PRIMARY)
            .backgroundColor(this.voicePhase === 'recording' ? VOICE_RECORDING : VOICE_PRIMARY)
            .focusable(false).enabled(this.fullAccess)
            .accessibilityText(this.voicePhase === 'recording' ? '结束录音' : '开始录音')
            .onClick(() => {
              if (!this.fullAccess) return;
              if (this.voicePhase === 'idle' && this.voiceCanStart()) inputSession.startVoice();
              else if (this.voicePhase === 'recording') inputSession.stopVoice();
            })
          if (this.voicePhase === 'recording') { this.capsuleWaveform() }
        }.width(capsuleControlHeight(this.keyboardPanelActualHeight)).height(capsuleControlHeight(this.keyboardPanelActualHeight))
        Column({ space: Math.min(4, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.1) }) {
          Text(this.voicePhase === 'recording' ? '正在听你说' :
            this.voicePhase === 'processing' ? '正在识别…' :
              this.voicePhase === 'preview_only' ? '仅预览，未写入' : this.voicePhase === 'outcome_unknown' ? '结果未知，请先检查输入框' :
              this.voicePhase === 'review' ? '确认写入' : this.voicePhase === 'starting' ? '正在准备…' : '点击说话')
            .height(capsuleControlHeight(this.keyboardPanelActualHeight) * 0.45)
            .fontSize(Math.min(14, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.35)).fontColor(INK).maxLines(1)
          Text(this.voiceText.length > 0 ? this.voiceText : (this.voicePhase === 'recording' ? '再次点击结束' : '悬浮语音'))
            .height(capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)
            .fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.28)).fontColor(MUTED).maxLines(1)
            .textOverflow({ overflow: TextOverflow.Ellipsis })
        }.height(capsuleControlHeight(this.keyboardPanelActualHeight)).justifyContent(FlexAlign.Center)
          .alignItems(HorizontalAlign.Start).layoutWeight(1)
        Button('键盘').focusable(false).width(48).height(Math.min(40, capsuleControlHeight(this.keyboardPanelActualHeight)))
          .fontSize(Math.min(12, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor(INK).panelAction()
          .onClick(() => { this.selectLayout('standard'); })
      }.width('100%')
      if (this.voicePhase === 'preview_only' || this.voicePhase === 'outcome_unknown') {
        this.voiceRecovery()
      } else if (this.voicePhase === 'review' || this.voicePhase === 'inserting') {
        Row({ space: 6 }) {
          Button('重新输入').focusable(false).layoutWeight(1).height(capsuleReviewHeight(this.keyboardPanelActualHeight))
            .fontSize(Math.min(13, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor(INK).panelAction().enabled(this.voicePhase === 'review')
            .onClick(() => { inputSession.cancelVoice(); })
          Column() {
            Button('写入').focusable(false).width('100%').height(capsuleReviewHeight(this.keyboardPanelActualHeight))
              .fontSize(Math.min(13, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.4)).fontColor('#FFFFFF').panelAction().backgroundColor(ACCENT)
              .enabled(this.fullAccess && this.voicePhase === 'review')
              .onClick(() => { if (this.voiceCanConfirm()) inputSession.confirmVoice(); })
          }.layoutWeight(1).enabled(this.voiceCanConfirm())
        }.width('100%')
      }
    }.width('100%').height('100%').justifyContent(FlexAlign.Center).padding(8)
      .backgroundColor(PANEL_SURFACE).borderRadius(16).clip(true)
  }

  @Builder
  capsuleWaveform() {
    Row({ space: 4 * Math.min(1, capsuleControlHeight(this.keyboardPanelActualHeight) / 59) }) {
      ForEach([0, 1, 2, 3, 4, 5, 6], (index: number) => {
        Row() {}.width(5 * Math.min(1, capsuleControlHeight(this.keyboardPanelActualHeight) / 59))
          .height(voiceBarHeight(this.voiceLevel, this.voicePhase, index, 7, capsuleControlHeight(this.keyboardPanelActualHeight) * 0.52))
          .backgroundColor(VOICE_WAVE).borderRadius(2).animation({ duration: this.reducedMotion ? 0 : 80, curve: Curve.EaseOut })
      }, (index: number) => index.toString())
    }.height(capsuleControlHeight(this.keyboardPanelActualHeight)).alignItems(VerticalAlign.Center)
      .hitTestBehavior(HitTestMode.None)
  }

  aboutToDisappear(): void {
    this.invalidateKeyHold();
    inputSession.unbindPresentationFrame();
    this.cancelFrontendTouch();
    this.stopInk();
  }

  build() {
    Column({ space: 6 }) {
      if (this.keyboardLayout === 'voice') {
        this.voiceCapsule()
      } else {
      if (this.keyboardLayout === 'floating') { this.floatingHandle() }
      Stack() {
      Column({ space: 6 }) {
      if (this.expanded && this.utility === 0 && !this.commitNeedsConfirmation && this.voicePhase === 'idle' &&
        (this.candidates.length > 0 || this.actorRows.length > 0)) { this.expandedCandidates() }
      else {
      Column({ space: 0 }) {
          if (this.commitNeedsConfirmation) { this.pendingBar() }
          else if (this.utility === 12 && this.inkChoices.length > 0) {
            Scroll() {
              Row() {
                ForEach(this.inkChoices, (text: string) => {
                  Button(text).fontSize(22).fontColor(INK).backgroundColor(Color.Transparent).focusable(false)
                    .onClick(() => { inputSession.replaceInk(text); })
                })
              }
            }.width('100%').height(HEADER_BODY_HEIGHT).scrollable(ScrollDirection.Horizontal).scrollBar(BarState.Off)
          }
          else if (this.utility === 5 || this.utility === 8) { this.clipTabs() }
          else if (this.utility === 12 || this.utility === 16 || this.utility === 6 || this.utility === 11) { this.keyboardToolbar() }
          else if (this.utility >= 2 && this.utility !== 9) { this.shortcutEditorHeader() }
          else if (this.utility === 1) { this.toolTabs() }
          else if (this.utility === 0 && this.voicePhase === 'idle' &&
            (this.preedit || this.candidates.length || this.actorRows.length)) {
            if (this.preedit) { this.preeditBar() }
            this.candidateBar()
          }
          else if (this.headerHintVisible() && !this.previewId) { this.headerNotice() }
          else { this.keyboardToolbar() }
      }.height(HEADER_HEIGHT).width(this.keyboardWidth).justifyContent(FlexAlign.Center)
      if (this.voicePhase !== 'idle' && !this.voiceHolding) { this.voicePanel() }
      else if (this.utility === 9) { this.voiceStartPanel() }
      else if (this.mainInputMode === 'voice' && this.utility === 0 && this.layer === 0) { this.voiceMainKeyboard() }
      else if (this.utility === 3) { this.shortcutEditor() }
      else if (this.utility === 4) { this.keyboardSettings() }
      else if (this.utility === 5) { this.clipboardPanel() }
      else if (this.utility === 6) { this.polishPanel() }
      else if (this.utility === 7) { this.fontPanel() }
      else if (this.utility === 8) { this.phrasePanel() }
      else if (this.utility === 10) { if (this.actorActive) { this.actorHistory() } else { this.editorPanel() } }
      else if (this.utility === 15) { this.glideInput() }
      else if (this.utility === 11) { this.translationInput() }
      else if (this.utility === 12) { this.handwritingInput() }
      else if (this.utility === 16) { this.strokePanel() }
      else if (this.utility === 13) { this.kaomojiPanel() }
      else if (this.utility === 14) { this.aiPanel() }
      else if (this.utility === 1) { this.tools() }
      else if (this.utility === 2) { this.emoji() }
      else if (!this.password && this.chinese && this.proConfig().t9 && !(this.proConfig().scheme||'full').startsWith('wubi') && this.layer === 0) { this.actorT9() }
      else if (this.layer === 1) { this.numberPad() }
      else {
        // Stable Stack (API 7): hold only adds a non-hit-test visual sibling.
        // Never replace/hide the key receiving Down/Move/Up/Cancel.
        Stack({ alignContent: Alignment.Center }) {
          Column({ space: ROW_GAP }) {
            if (this.digitsVisible) { this.digitRow() }
          Stack(){
            Column({space:ROW_GAP}){this.keyRow(0);this.keyRow(1);this.keyRow(2)}
            if(this.actorActive&&this.layer===0&&this.letterMode===LetterGestureMode.OverlayHandwriting&&this.proConfig().handwriting){
              Canvas(this.handwritingContext()).width('100%').height(this.keyHeight*3+14).backgroundColor(Color.Transparent)
                .responseRegion([{x:0,y:0,width:'100%',height:this.keyHeight*2+7},{x:this.keyWidth*1.5+this.keyGap(),y:2*(this.keyHeight+7),width:Math.max(1,this.keyboardWidth-2*(this.keyWidth*1.5+this.keyGap())),height:this.keyHeight}])
                .onReady(()=>{this.drawInk();}).onAreaChange((_old:Area,area:Area)=>{this.inkWidth=Math.max(1,parseFloat(area.width.toString()));this.inkHeight=Math.max(1,parseFloat(area.height.toString()));this.drawInk();})
                .onTouch((event:TouchEvent)=>{this.inkTouch(event);})
            }
          }
            if (this.layer === 2) { this.symbolCategories() } else { this.bottomRow() }
          }.width(this.keyboardWidth).height('100%').justifyContent(FlexAlign.End)
        }.width(this.keyboardWidth).layoutWeight(1)
      }
      }
      }.width(this.keyboardWidth).height('100%')
      if (this.voiceHolding) { this.spaceVoiceFeedback() }
      }.width(this.keyboardWidth).layoutWeight(1)
        .onAreaChange((_old: Area, area: Area) => { this.panelLeft = this.areaSize(area.globalPosition.x ?? 0); })
      }
    }.width('100%').height('100%').padding({ left: 6, right: 6, top: this.digitsVisible ? 2 : 4,
      bottom: 8 - (this.digitsVisible ? DIGIT_PADDING_SAVING - 2 : 0) + Math.max(0, this.keyboardBottomSafeInset) }).backgroundColor(BACKGROUND)
      .alignItems(this.keyboardLayout === 'onehand' ? (this.actorLeftHand ? HorizontalAlign.Start : HorizontalAlign.End) : HorizontalAlign.Center)
      .borderRadius(this.keyboardLayout === 'floating' ? 12 : 0).clip(true)
      .onBlur(() => { inputSession.cancelFrontend(); })
      .onTouch((event: TouchEvent) => {
        if (event.type === TouchType.Cancel || event.touches.length > 1) this.cancelFrontendTouch();
      })
  }
}

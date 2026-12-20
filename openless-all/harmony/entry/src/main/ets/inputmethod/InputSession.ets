import { abilityAccessCtrl } from '@kit.AbilityKit';
import { IME_CLIPBOARD_EPOCH_KEY, IME_CLIPBOARD_HISTORY_KEY, imeGroupDir, imeVocabularyDir, openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { CandidateHandle, sameStrings, PresentationBatch, candidateContentKey, candidateAuthorized, actorSlotKey, ClipboardSuggestion, containsOtp, extractOtpCode, structuredClipboard, tunedFeedbackDuration, feedbackGain, clipboardNeedsPreview } from './FrontendPolicy';
import { vibrator } from '@kit.SensorServiceKit';
import { initializeRime, prepareNativeLexicon, rimeRequest, RimeState, cloudCandidates, refreshPublicDictionary, PublicDictionaryInfo, scheduleApplyFuzzyPinyin } from './RimeClient';
import { FUZZY_GROUP_IDS, applyFuzzyGroup, fuzzyGroupsFromMask, normalizeFuzzyMask, parseFuzzyGroups, serializeFuzzyGroups } from './ImeFuzzyPinyin';
import { ImeVocabulary } from '../data/ImeVocabulary';
import { preferences } from '@kit.ArkData';
import { fileIo } from '@kit.CoreFileKit';
import { RecordingStyle, VoiceClient } from './VoiceClient';
import { englishPredictions } from './EnglishPredict';
import { SpeechFrame, SpeechWord } from '../imeactor/ImeSpeechDraft';
import { HarmonyVoicePreview, VoiceHostSnapshot } from '../imeactor/HarmonyVoicePreview';
import { KeySound } from './KeySound';
import { pasteboard } from '@kit.BasicServicesKit';
import { ClipboardEntry, ClipboardHistory } from './ClipboardHistory';
import { ImeSecurityPolicy, IME_SECURITY_UNKNOWN } from './ImeSecurityPolicy';
import { IME_TOOL_ORDER, IME_TOOLBAR_DEFAULT, IME_TOOLBAR_SLOTS, imeToolKnown, imeToolbarActionKnown } from './ImeTools';
import { ImeOcrBlock, imeOcrReadiness, recognizePhotoFile } from './ImePhotoOcr';
import { photoTicketDecide, PhotoEditorFingerprint } from './PhotoCommitTicket';
import { panelLayout } from './PanelLayout';
import { maybeSyncContactsVocabulary } from './ContactsVocabSync';
import { t9Queries } from './T9Expansion';

import nativeHost from 'libopenless_harmony.so';
import { ImeLiveController, LiveRow, LivePoint, LiveProConfig, LiveSnippet, LiveStudio, LiveHistory } from '../imeactor/ImeLiveController';
import { ImePhraseCatalog } from '../imeactor/ImePhraseCatalog';
import { HarmonyImeLivePort } from '../imeactor/HarmonyImeLivePort';
import { ImeWriterOwner } from '../imeactor/ImeWriterOwner';
import { HarmonyImeLiveDecoder } from '../imeactor/HarmonyImeLiveDecoder';
import { HarmonyContactNames } from '../imeactor/HarmonyContactNames';
import { HarmonyImeLocalInference } from '../imeactor/HarmonyImeLocalInference';
import { systemCodeStatus } from '../imeactor/HarmonySystemCode';
import { templateInkCandidates } from './ImeInkTemplates';
interface ClipboardLoadResult { wire: string; epoch: number; }
interface InkRequest { strokes: LivePoint[][]; }

interface InkAnchor { generation: number; end: number; text: string; choices: string[]; }

/** HM-W3: Chinese handwriting candidates are Han glyphs only (BMP + ext-A/B/F).
 * A stray Latin label from a model sidecar (e.g. "ga"/"ja") must never be
 * accepted as a handwriting result or published into the top inkCandidates. */
/** [jedit] 中文候选字数键：纯汉字串按码位计字数，非汉字记 0（沉底），
 * 对齐安卓 ImeChineseCandidateOrder.lengthOf（纯汉字才计长度）。不设 8 字
 * 上限——候选短语可长于手写候选，不同于 isHanInkCandidate 的用途。 */
function chineseCandidateLength(text: string): number {
  if (typeof text !== 'string') return 0;
  const chars = Array.from(text);
  if (chars.length === 0) return 0;
  for (const ch of chars) {
    const code = ch.codePointAt(0) || 0;
    if (!((code >= 0x3400 && code <= 0x9FFF) || (code >= 0xF900 && code <= 0xFAFF) ||
      (code >= 0x20000 && code <= 0x2FA1F))) return 0;
  }
  return chars.length;
}
function isHanInkCandidate(text: string): boolean {
  if (typeof text !== 'string') return false;
  const chars = Array.from(text.trim());
  if (chars.length === 0 || chars.length > 8) return false;
  for (const ch of chars) {
    const code = ch.codePointAt(0) || 0;
    if (!((code >= 0x3400 && code <= 0x9FFF) || (code >= 0xF900 && code <= 0xFAFF) ||
      (code >= 0x20000 && code <= 0x2FA1F))) return false;
  }
  return true;
}
interface LiveCapability { ok: boolean; protocol?: number; }
interface AssistantReply { ok: boolean; text?: string; value?: string; }
class AssistantFrameCommand { command: string = ''; ticket: string = ''; }
class AssistantFrame { version: number = 1; request: string = ''; command: AssistantFrameCommand = new AssistantFrameCommand(); }

interface PinyinPreviewSnapshot {
  document: string;
  cursor: number;
}

// Pinyin preedit mirrored into the target editor through setPreviewTextSync so
// the host draws its own composing text and native cursor (reducing the caret
// misalignment of the keyboard's self-drawn pinyin bar).
// API contract (SDK @ohos.inputMethodEngine.d.ts):
// - setPreviewTextSync(text, range): start==end inserts at the cursor; while a
//   preview exists the range must stay within the exact owned preview range;
//   never use {-1,-1} or widened bounds.
// - finishTextPreviewSync() COMMITS the preview text to the editor. It is not a
//   clear/cancel, so pinyin cancellation/commit clears with
//   setPreviewTextSync('', exactRange) and never calls finish (which would
//   double-write raw pinyin before insertText).
// - There is no preview readback/clear API; ownership is proven with plain
//   document readback (getForwardSync/getBackwardSync + cursor), keeping the
//   before/after shapes like HarmonyVoicePreview. Unsupported/lost hosts fail
//   closed and the keyboard keeps its local caret.
class PinyinHostPreview {
  private client: inputMethodEngine.InputClient;
  private alive: () => boolean;
  private touched: boolean = false;
  private supported: boolean | undefined = undefined;
  private lost: boolean = false;
  private ownedStart: number = -1;
  private afterEnd: number = -1;
  private beforeDoc: string = '';
  private afterDoc: string = '';
  private beforeCursor: number = -1;
  private afterCursor: number = -1;
  private text: string = '';
  // Recent preview echo shapes; host text/selectionChange can lag behind rapid
  // preview writes, so stale echoes must not be mistaken for external edits.
  private recentDocs: string[] = [];
  private recentCursors: number[] = [];

  constructor(client: inputMethodEngine.InputClient, alive: () => boolean) {
    this.client = client;
    this.alive = alive;
  }
  isTouched(): boolean { return this.touched; }
  isLost(): boolean { return this.lost; }
  anchor(): number { return this.ownedStart; }
  beforeText(): string { return this.beforeDoc; }

  private safe(text: string): boolean {
    for (const c of Array.from(text)) {
      const code = c.codePointAt(0);
      if (code === undefined || (code >= 0xD800 && code <= 0xDFFF) ||
        (code < 32 && code !== 9 && code !== 10) || (code >= 127 && code <= 159)) return false;
    }
    return true;
  }

  private lowAt(doc: string, index: number): boolean {
    return index > 0 && index < doc.length &&
      doc.charCodeAt(index) >= 0xDC00 && doc.charCodeAt(index) <= 0xDFFF;
  }

  private probe(): boolean {
    if (this.supported !== undefined) return this.supported;
    let ok = false;
    try { ok = this.client.getEditorAttributeSync().isTextPreviewSupported === true; } catch (_) { ok = false; }
    this.supported = ok;
    if (!ok) this.lost = true;
    return ok;
  }

  private snapshot(): PinyinPreviewSnapshot | undefined {
    if (!this.alive()) return undefined;
    try {
      const cursor = this.client.getTextIndexAtCursorSync();
      if (cursor < 0 || cursor > 4096) return undefined;
      const before = this.client.getForwardSync(Math.min(cursor, 4096));
      if (before === undefined || before.length !== cursor) return undefined;
      const after = this.client.getBackwardSync(Math.min(4096 - before.length, 4096));
      if (after === undefined) return undefined;
      const document = before + after;
      if (document.length > 4096) return undefined;
      return { document: document, cursor: cursor };
    } catch (_) { return undefined; }
  }

  private matchEnd(snap: PinyinPreviewSnapshot): number {
    if (snap.document === this.afterDoc && snap.cursor === this.afterCursor) return this.afterEnd;
    if (snap.document === this.beforeDoc && snap.cursor === this.beforeCursor) return this.ownedStart;
    return -1;
  }

  private rememberEcho(doc: string, cursor: number): void {
    if (doc && doc !== this.beforeDoc) {
      const at = this.recentDocs.indexOf(doc);
      if (at >= 0) this.recentDocs.splice(at, 1);
      this.recentDocs.push(doc);
      if (this.recentDocs.length > 12) this.recentDocs.shift();
    }
    if (cursor >= 0 && cursor !== this.beforeCursor) {
      const at = this.recentCursors.indexOf(cursor);
      if (at >= 0) this.recentCursors.splice(at, 1);
      this.recentCursors.push(cursor);
      if (this.recentCursors.length > 12) this.recentCursors.shift();
    }
  }

  hasOwnedShape(): boolean {
    const snap = this.snapshot();
    return snap !== undefined && this.matchEnd(snap) >= 0;
  }

  apply(text: string): boolean {
    if (!text || text.length > 4096 || !this.safe(text) || !this.alive() || this.lost) return false;
    if (this.touched && text === this.text) return true;
    if (!this.probe()) return false;
    const snap = this.snapshot();
    if (!snap) return false;
    let start = -1;
    let end = -1;
    let docEnd = -1;
    const baseDoc = snap.document;
    if (!this.touched) {
      if (snap.cursor > snap.document.length || this.lowAt(snap.document, snap.cursor)) return false;
      start = snap.cursor;
      end = snap.cursor;
      docEnd = snap.cursor;
    } else {
      const matched = this.matchEnd(snap);
      if (matched < 0) { this.clear(); return false; }
      start = this.ownedStart;
      end = this.afterEnd;
      docEnd = matched;
    }
    const target = baseDoc.slice(0, start) + text + baseDoc.slice(docEnd);
    if (target.length > 4096) return false;
    try {
      // Exact range only: first insert is collapsed at the caret; updates
      // replace exactly the preview region [ownedStart, oldAfterEnd).
      this.client.setPreviewTextSync(text, { start: start, end: end });
    } catch (_) {
      this.lost = true;
      return false;
    }
    if (this.touched) this.rememberEcho(this.afterDoc, this.afterCursor);
    else this.beforeDoc = baseDoc;
    this.ownedStart = start;
    this.afterEnd = start + text.length;
    this.afterDoc = target;
    this.afterCursor = start + text.length;
    this.beforeCursor = start;
    this.text = text;
    this.touched = true;
    return true;
  }

  clear(): boolean {
    if (!this.touched) return true;
    const oldAfterDoc = this.afterDoc;
    const oldAfterCursor = this.afterCursor;
    const oldEnd = this.afterEnd;
    const start = this.ownedStart;
    this.rememberEcho(oldAfterDoc, oldAfterCursor);
    const snap = this.snapshot();
    if (snap && snap.document !== this.afterDoc && snap.document !== this.beforeDoc) {
      this.touched = false;
      this.lost = true;
      return false;
    }
    if (!this.lost) {
      try {
        // Clear, never finishTextPreviewSync: finish would commit raw pinyin.
        this.client.setPreviewTextSync('', { start: start, end: oldEnd });
      } catch (_) {
        this.lost = true;
      }
    }
    this.touched = false;
    this.afterEnd = start;
    this.afterCursor = start;
    this.afterDoc = this.beforeDoc;
    this.text = '';
    return !this.lost;
  }

  echoText(text: string): string | undefined {
    if (this.touched && (text === this.afterDoc || text === this.beforeDoc)) return this.beforeDoc;
    return undefined;
  }

  isStaleText(text: string): boolean {
    if (this.touched && (text === this.afterDoc || text === this.beforeDoc)) return false;
    if (text === this.beforeDoc) return false;
    return this.recentDocs.indexOf(text) >= 0;
  }

  isStaleCursor(begin: number, end: number): boolean {
    if (begin !== end) return false;
    if (this.touched && (begin === this.afterCursor || begin === this.beforeCursor)) return false;
    if (begin === this.beforeCursor) return false;
    return this.recentCursors.indexOf(begin) >= 0;
  }

  echoSelection(begin: number, end: number): boolean {
    if (!this.touched) return false;
    if (begin > end) { const t = begin; begin = end; end = t; }
    return begin === end && (begin === this.afterCursor || begin === this.beforeCursor);
  }

  // External selection while a preview is shown: clear the preview when the
  // document still matches our expected shape, then map host indices
  // (which include the preview text) back to the plain document.
  externalSelection(begin: number, end: number): number[] | undefined {
    if (!this.touched) return [begin, end];
    if (this.hasOwnedShape()) return undefined; // lagging echo, preview still current
    const oldStart = this.ownedStart;
    const oldEnd = this.afterEnd;
    const len = oldEnd - oldStart;
    const snap = this.snapshot();
    if (snap && snap.document !== this.afterDoc && snap.document !== this.beforeDoc) {
      this.touched = false;
      this.lost = true;
    } else {
      this.clear();
    }
    const map = (p: number): number => p <= oldStart ? p : (p < oldEnd ? oldStart : p - len);
    return [map(begin), map(end)];
  }

  abandon(): void {
    this.touched = false;
    this.lost = true;
  }
}

class InputPanelState {
  actorEnabled: boolean = false;
  speechDraftEnabled: boolean = false;
  speechHostPreviewEnabled: boolean = false;
  speechSuggestion: string = '';
  speechWords:SpeechWord[]=[];
  speechWordRevision:string='';
  actorActive: boolean = false;
  actorBlocked: boolean = false;
  actorLearning: boolean = false;
  actorPro: string = '{}';
  actorCalibration: boolean = false;
  actorGlide: boolean = false;
  actorRows: LiveRow[] = [];
  actorStudio:LiveStudio={raw:'',source:'zh',target:'en',preview:'',status:'',ink:[]};
  securityMode: number = IME_SECURITY_UNKNOWN;
  fullAccess: boolean = false;
  securityStatus: string = ImeSecurityPolicy.status(IME_SECURITY_UNKNOWN);
  connected: boolean = false;
  status: string = '等待输入框';
  enterLabel: string = '换行';
  chinese: boolean = true;
  preedit: string = '';
  pinyinHostPreview: boolean = false;
  candidates: string[] = [];
  candidatesLoading: boolean = false;
  toolbarActions: string[] = IME_TOOLBAR_DEFAULT;
  imeTools: string[] = IME_TOOL_ORDER;
  keyboardNotice: string = '';
  keyFontSize: number = 22;
  swipeSymbols: boolean = true;
  keySound: boolean = false;
  keyPopup: boolean = true;
  doubleSpace: boolean = false;
  shiftLock: boolean = false;
  autoSpaceLetters: boolean = false;
  autoSpaceDigits: boolean = false;
  preeditCandidates: boolean = false;
  candidateSize: number = 1;
  draftCursor: number = -1;
  expandedSingleOnly: boolean = false;
  expandedFilterPrefix: string = '';
  expandedFilterCandidates: string[] = [];
  kaomojiRecent: string[] = [];
  clipboardItems: ClipboardEntry[] = [];
  clipboardStatus: string = '';
  clipboardPreviewText: string = '';
  clipboardPreviewLease: number = 0;
  clipboardSuggestions: ClipboardSuggestion[] = [];
  clipboardGranted: boolean = false;
  otpSuggestion: string = '';
  imeReducedMotion: boolean = false;
  imeHighContrast: boolean = false;
  imeHaptic: boolean = false;
  feedbackProfile: number = 1;
  keyHapticEnabled: boolean = true;
  keyHapticLevel: string = 'medium';
  clipboardAutoRead: boolean = false;
  rimeReady: boolean = false;
  page: number = 0;
  hasNext: boolean = false;
  password: boolean = false;
  editorVerified: boolean = false;
  voicePhase: string = 'idle';
  voiceHolding: boolean = false;
  englishWord: string = '';
  englishCandidates: string[] = [];
  predictionRows: string[] = [];
  voiceText: string = '';
  voiceLevel: number = 0;
  photoPhase: string = 'idle';
  photoPath: string = '';
  photoStatus: string = '';
  photoBlocks: string[] = [];
  photoSelected: number[] = [];
  photoPolished: string = '';
  photoBusy: boolean = false;
  pendingCommit: boolean = false;
  writeInFlight: boolean = false;
  commitNeedsConfirmation: boolean = false;
  cloudEnabled: boolean = false;
  symbolFeedback: string = '';
  keyboardSurface: string = 'pinyin26';
  onehandLeftInset: number = 0;
  onehandRightInset: number = 0;
  keyboardWidth: number = 574;
  keyWidth: number = 52;
  dictionaryStatus: string = '公共词库：自动更新';
  dictionaryAuto: boolean = true;
}

export const imeStorage: LocalStorage = new LocalStorage(new InputPanelState());

/**
 * Authority for one restricted (clipboard-sourced) edit. It pins the security
 * mode epoch, the input connection, the session generation and the edit queue
 * epoch captured when the user asked; every await and the final write must
 * still match it, otherwise the edit is dropped (never retried or undone).
 * Ordinary local typing carries no grant and keeps working in BASIC.
 */
interface RestrictedEditGrant {
  modeEpoch: number;
  generation: number;
  queueEpoch: number;
  client: inputMethodEngine.InputClient;
}

// Only the system-provided client may edit the target app. Never retain a
// queued operation across inputStop/inputStart or inspect another app's text.
class InputSession {
  private voiceStreaming: boolean = false;
  private voiceDetachedHold: boolean = false;
  // Android ImeVoiceSlide.Target.HOLD parity （保持）: a slide-up release on
  // the keep target locks recording — lifting the finger does NOT stop it;
  // the next tap (voice page mic, space/hold release) ends it like a plain
  // release. Cleared on every take start/stop/cancel.
  private voiceLockedHold: boolean = false;
  // Live slide-up target published by the panel root touch / voice page for
  // highlight only ('' = none/NORMAL): 'polish' | 'cancel' | 'translate' | 'hold'.
  private voiceSlideTarget: string = '';
  private englishWord: string = '';
  private englishCandidates: string[] = [];
  // Post-commit Chinese association (Android RimePrediction parity): only
  // the bounded Han tail of text actually committed through this keyboard
  // is kept, in memory only, and only while personalized association is
  // allowed (FULL security mode + verified non-password editor).
  private predictionContext: string = '';
  private predictionRows: string[] = [];
  private predictionEpoch: number = 0;
  private voiceWriteConsumed: boolean = false;
  private voiceGrant: RestrictedEditGrant | null = null;
  private voiceCaret: number = -1;
  // jpreview: 宿主编辑区实时预编辑所有者（开关默认关；未写入时 confirm/cancel 完全走原路径）。
  private voiceHostPreview: HarmonyVoicePreview | undefined = undefined;
  private voiceHostPreviewRevision: number = 0;
  // 拼音预编辑同步到目标输入框（setPreviewTextSync 精确区间；clear 用空串，
  // 绝不用 finishTextPreviewSync 提交）。失败/不支持时回退键盘自绘光标。
  private pinyinHostPreview: PinyinHostPreview | undefined = undefined;
  private pinyinHostPreviewClient: inputMethodEngine.InputClient | undefined = undefined;
  private plainBundle: string = '';
  private client?: inputMethodEngine.InputClient;
  private live?: ImeLiveController;
  private livePort?: HarmonyImeLivePort;
  private liveDecoder?: HarmonyImeLiveDecoder;
  private writerOwner: ImeWriterOwner = new ImeWriterOwner();
  private actorSuspended: boolean = false;
  private get liveQuarantined(): boolean { return this.writerOwner.blocked; }
  private set liveQuarantined(value: boolean) { if(value)this.writerOwner.quarantine();else this.writerOwner.newEditor(); }
  private liveCapable: boolean = false;
  private liveChecking: boolean = false;
  private stopLive(): void {
    const wasLive=this.live!==undefined;
    if (wasLive) this.cancelFrontend();
    if(this.live?.blocked === true)this.writerOwner.quarantine();
    const controller=this.live;const decoder=this.liveDecoder;
    this.live=undefined;this.livePort=undefined;this.liveDecoder=undefined;
    if(controller){
      this.writerOwner.retire(()=>controller.closeAndWait(),()=>controller.blocked).then(()=>{
        decoder?.close();imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);
        this.maybeStartLive();
      });
    }else decoder?.close();
    imeStorage.setOrCreate('actorActive',false);imeStorage.setOrCreate('actorRows',[] as LiveRow[]);imeStorage.setOrCreate('actorStudio',{raw:'',source:'zh',target:'en',preview:'',status:'',ink:[]} as LiveStudio);if(wasLive){imeStorage.setOrCreate('preedit','');imeStorage.setOrCreate('candidates',[] as string[]);this.syncPinyinHostPreview('');}
    imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);
  }
  suspendActor():void{
    // [hfix] 收键盘/宿主失焦（onHide）：先取消语音并按精确区间清宿主预览，
    // 再清候选前端，避免预览留字或旧所有者污染下个编辑器（detach 同口径）。
    this.cancelVoice();
    this.clearPinyinHostPreview();
    this.cancelFrontend();this.actorSuspended=true;if(this.live)this.stopLive();
    // Keyboard hidden / app backgrounded: stop clipboard polling and drop the
    // security-component temporary grant (the system revokes it on background).
    this.stopClipboardPoll();
    this.clipboardSessionGranted = false;
    this.clipboardReadQueuedManual = false;
    this.clipboardRead++;
    this.clipboardReadQueued = false;
  }
  resumeActor():void{
    this.actorSuspended=false;
    if(this.clipboardPanelVisible){this.watchClipboard();this.startClipboardPoll();}
    if(!this.live)this.presentCandidates(this.localCandidates.concat(this.cloudChoices));this.maybeStartLive();
  }
  privacyRestricted():boolean{try{return inputMethodEngine.getInputMethodAbility().getSecurityMode()!==inputMethodEngine.SecurityMode.FULL;}catch(_){return true;}}
  privacyChanged():void{imeStorage.setOrCreate('privacyRestricted',this.privacyRestricted());if(this.privacyRestricted()){this.clearPredictionAssociation();this.stopLive();this.cancelVoice();}else this.maybeStartLive();}
  private voiceAllowed():boolean{return !this.privacyRestricted()&&imeStorage.get<boolean>('editorVerified')===true&&!imeStorage.get<boolean>('password')&&!this.liveQuarantined;}
  actorAiGenerate(operation: string): void {
    if (this.liveQuarantined || this.privacyRestricted()) return;
    if (this.live) { this.live.generateAi(operation); return; }
    if (operation !== 'polish' && operation !== 'ask' && operation !== 'expand' && operation !== 'outline') return;
    if (this.assistantBusy) return;
    const source = this.assistantSourceText();
    if (!source) { this.publishStudio('', '请选择文字或先输入草稿（最多1024字）', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', ''); return; }
    this.assistantSource = source;
    this.assistantBusy = true;
    this.publishStudio('', '生成中；不会自动写入', true, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
    const polished = this.localPolishText(source);
    if (polished) {
      this.assistantBusy = false;
      this.publishStudio(polished, '仅预览；插入保留选区原文，替换覆盖选区（本地润色）', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
      return;
    }
    const context = this.context;
    if (!context) { this.assistantBusy = false; this.publishStudio('', '生成失败或已过期；原文保留', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', ''); return; }
    const cmd = new AssistantFrameCommand(); cmd.command = 'claim_ai'; cmd.ticket = operation; const fr = new AssistantFrame(); fr.request = String(Date.now()); fr.command = cmd; const frame = JSON.stringify(fr);
    nativeHost.invokeAsync('ime_ai', JSON.stringify({ handle: '', frame, dataDir: context.filesDir + '/openless', cacheDir: context.cacheDir + '/openless' })).then((wire: string) => {
      let text = '';
      try { const reply = JSON.parse(wire) as AssistantReply; text = reply.ok ? (reply.value || reply.text || '') : ''; } catch (_) {}
      this.assistantBusy = false;
      this.publishStudio(text, text ? '仅预览；插入保留选区原文，替换覆盖选区' : '生成失败或已过期；原文保留', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
    }).catch(() => {
      this.assistantBusy = false;
      this.publishStudio('', '生成失败或已过期；原文保留', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
    });
  }
  actorAiApply(replace: boolean): void {
    if (this.liveQuarantined || this.privacyRestricted()) return;
    if (this.live) { this.live.applyAi(replace); return; }
    const preview = imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || '';
    if (!preview) return;
    if (replace && !this.assistantSelection) return;
    this.applyAssistantText(preview, replace && this.assistantSelection);
    this.publishStudio('', '已请求一次事务写入', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
  }
  actorAiCancel(): void {
    if (this.live) { this.live.cancelAi(); return; }
    this.assistantBusy = false;
    this.publishStudio('', '', false, (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), '', '');
  }
  /** Deterministic local polish used when no LLM channel is configured. */
  private localPolishText(source: string): string {
    const trimmed = source.trim();
    if (!trimmed) return '';
    let out = trimmed.replace(/\s+/g, ' ');
    out = out.replace(/([。！？.!?])\s*/g, '$1 ');
    out = out.replace(/\s+([，。！？、;:：；,.!?])/g, '$1');
    out = out.replace(/，{2,}/g, '，').replace(/。{2,}/g, '。');
    out = out.replace(/^([a-z])/, (m: string) => m.toUpperCase());
    if (!/[。！？.!?]$/.test(out)) out += /[一-鿿]/.test(out) ? '。' : '.';
    return out === trimmed ? '' : out;
  }
  private maybeStartLive(): void {
    imeStorage.setOrCreate('privacyRestricted',this.privacyRestricted());
    if(!this.cloudSettings||this.actorSettingsPending||this.actorSuspended||this.privacyRestricted()||this.live||this.liveQuarantined||!this.client||!this.context||this.encoding||!imeStorage.get<boolean>('actorEnabled')||!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password')||this.compatibilityEditor||imeStorage.get<string>('voicePhase')!=='idle'||(imeStorage.get<boolean>('pendingCommit')||imeStorage.get<boolean>('writeInFlight')))return;
    if(!this.liveCapable){if(this.liveChecking)return;this.liveChecking=true;const generation=this.generation;
      try{nativeHost.imeActorLiveCall('capabilities','','').then((text:string)=>{const reply=JSON.parse(text) as LiveCapability;if(generation===this.generation){this.liveCapable=reply.ok&&reply.protocol===1;this.liveChecking=!this.liveCapable;if(this.liveCapable)this.maybeStartLive();}}).catch(()=>{if(generation===this.generation){this.liveChecking=true;imeStorage.setOrCreate('status','当前原生后端不可用，保持旧键盘路径');}});}catch(_){this.liveChecking=true;imeStorage.setOrCreate('status','当前原生后端未升级，保持旧键盘路径');}return;
    }
    const predecessor=this.queue;const generation=this.generation;const client=this.client;const context=this.context;
    predecessor.then(async ()=>{
      const assetDir = await prepareNativeLexicon(await imeGroupDir(context), context.resourceManager);
      if(this.actorSettingsPending||this.actorSuspended||this.liveQuarantined||this.privacyRestricted()||this.queue!==predecessor||generation!==this.generation||client!==this.client||this.live||this.encoding||!imeStorage.get<boolean>('actorEnabled')||imeStorage.get<string>('voicePhase')!=='idle')return;
      const contactsLease=HarmonyContactNames.lease(context);
      const port=new HarmonyImeLivePort(client,String(generation),()=>this.client===client&&this.generation===generation&&contactsLease.valid(),()=>imeStorage.get<boolean>('editorVerified')===true&&!imeStorage.get<boolean>('password')&&!this.privacyRestricted(),()=>({begin:this.selectionBegin,end:this.selectionEnd,text:this.observedText}));
      // API 23 strings cannot prove absence of entities/spans/composing. No semantic
      // evidence provider is installed; refuse transaction replacement, not fabricated proof.
      try{if(!port.readNow()){imeStorage.setOrCreate('status','编辑器未提供富文本/组合区证明，事务替换不可用');return;}}catch(_){return;}
      this.cloudEpoch++;clearTimeout(this.cloudTimer);this.cloudChoices=[];this.queueEpoch++;
      const decoder=new HarmonyImeLiveDecoder(context,imeStorage.get<boolean>('chinese')===true,this.actorProConfig().scheme||'full');
      const controller=new ImeLiveController((op:string,h:string,p:string)=>nativeHost.imeActorLiveCall(op,h,p),port,(raw:string)=>decoder.decode(raw),(digits:string):Promise<string[]>=>this.t9QueriesFor(digits),(digits:string,query:string)=>{if(this.live!==controller||generation!==this.generation)return;imeStorage.setOrCreate('t9HintFor',digits);imeStorage.setOrCreate('t9Hint',query);},
        (raw:string,rows:LiveRow[],hint:string)=>{
          if(this.live!==controller||generation!==this.generation)return;
          if(!contactsLease.valid()){this.liveQuarantined=true;this.stopLive();imeStorage.setOrCreate('status','联系人来源或授权已变更，请重新聚焦');return;}
          this.liveQuarantined=this.liveQuarantined||controller.blocked;
          imeStorage.setOrCreate('draftCursor',controller.draftCursor);
          // Revoke old click authority immediately; build presentation only once
          // for the latest payload at the next native frame.
          this.liveRows=[];
          this.actorPresentation.offer(() => {
            if (this.live !== controller || generation !== this.generation || this.actorSuspended) return;
            const stable = this.liveRaw === raw && rows.length > 0 && this.exposedLiveRows.length > 0 && rows[0].revision === this.exposedLiveRows[0].revision;
            const exposed: LiveRow[] = stable ? this.exposedLiveRows.slice() : [];
            const exposedIds = new Set<string>(exposed.map((old: LiveRow) => actorSlotKey(old.id, old.text)));
            const current = new Map<string, LiveRow>();
            const duplicates = new Set<string>();
            for (const row of rows) {
              const identity = actorSlotKey(row.id, row.text);
              if (current.has(identity)) duplicates.add(identity);
              current.set(identity, row);
              if (exposedIds.has(identity)) continue;
              exposedIds.add(identity);
              // Namespace is explicit, but native consumption evidence is not
              // available in this protocol. Never derive it from display text.
              const source = 'actor:' + (row.id.includes(':') ? row.id.split(':')[0] : 'candidate');
              const contentKey = candidateContentKey(source, row.id, row.text, -1, -1);
              exposed.push({ id: row.id, text: row.text, revision: row.revision, source, contentKey,
                presentationId: generation + ':' + row.revision + ':' + contentKey, consumeStart: -1, consumeEnd: -1 });
            }
            // Missing/changed handles leave inert slots until the next input/page
            // lease. They have no commit authority and cannot shift a neighbour.
            this.liveRows=exposed.filter((old: LiveRow) => {
              const identity = actorSlotKey(old.id, old.text);
              const next = current.get(identity);
              return !duplicates.has(identity) && next !== undefined && next.text === old.text && next.revision === old.revision;
            });
            this.exposedLiveRows=exposed;this.liveRaw=raw;
            imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);
            const visible = imeStorage.get<LiveRow[]>('actorRows') || [];
            if (visible.length !== exposed.length || visible.some((row: LiveRow, index: number) => row !== exposed[index])) imeStorage.setOrCreate('actorRows',exposed);
            if (imeStorage.get<string>('preedit') !== raw) imeStorage.setOrCreate('preedit',raw);
            // HM-T9PN: drop a stale nine-key hint the moment the digit draft
            // it was computed for no longer matches (backspace/commit/other
            // draft); the bar then falls back to the raw draft verbatim.
            if ((imeStorage.get<string>('t9HintFor') || '') !== raw.replace(/['’]/g, '')) { imeStorage.setOrCreate('t9HintFor',''); imeStorage.setOrCreate('t9Hint',''); }
            if ((imeStorage.get<string[]>('candidates') || []).length > 0) imeStorage.setOrCreate('candidates',[] as string[]);
            if (imeStorage.get<string>('status') !== hint) imeStorage.setOrCreate('status',hint);
          });
        },()=>{if(this.live===controller){this.stopLive();this.resetCandidates();}},imeStorage.get<boolean>('actorLearning')===true&&HarmonyContactNames.names(context).length===0,imeStorage.get<boolean>('actorCalibration')===true,imeStorage.get<boolean>('chinese')!==true,this.actorProConfig(),(state:LiveStudio)=>{if(this.live===controller)imeStorage.setOrCreate('actorStudio',state);},(handle:string,frame:string):Promise<string>=>{const context=this.context;if(!context)return Promise.reject(new Error('IME context unavailable'));return nativeHost.invokeAsync('ime_translate',JSON.stringify({handle,frame,dataDir:context.filesDir+'/openless',cacheDir:context.cacheDir+'/openless'}));},(before:string):Promise<string[]>=>{const local=this.localLane();return local?local.predict(before,(prefix:string)=>decoder.predict(prefix)):decoder.predict(before);},(handle:string,frame:string):Promise<string>=>nativeHost.invokeAsync('ime_ai',JSON.stringify({handle,frame,dataDir:context.filesDir+'/openless',cacheDir:context.cacheDir+'/openless'})),():LiveHistory[]=>{const now=Date.now();return (this.clipboard?.list()||[]).filter((r:ClipboardEntry)=>r.usedAt>0&&r.usedAt<=now).slice(0,20).map((r:ClipboardEntry):LiveHistory=>({text:r.text,age_ms:now-r.usedAt,pinned:r.pinned}));},()=>{this.writerOwner.quarantine();imeStorage.setOrCreate('actorBlocked',true);},(strokes:LivePoint[][]):Promise<string[]>=>this.inkReader(strokes));
      this.live=controller;this.livePort=port;this.liveDecoder=decoder;imeStorage.setOrCreate('actorActive',true);
      controller.doubleSpaceEnabled=imeStorage.get<boolean>('doubleSpace')===true;
      controller.autoSpaceLetters=imeStorage.get<boolean>('autoSpaceLetters')===true;
      controller.autoSpaceDigits=imeStorage.get<boolean>('autoSpaceDigits')===true;
      controller.start(JSON.stringify({dataset:'11',replica:'auto',asset_dir:assetDir}));
    }).catch(()=>{});
  }
  selectActorCandidate(row:LiveRow):void{if(this.liveQuarantined||!this.live||!this.liveRows.includes(row)||
    row.consumeStart!==-1||row.consumeEnd!==-1||!row.source||
    row.contentKey!==candidateContentKey(row.source,row.id,row.text,-1,-1))return;this.playKeySound('selection');if(row.id==='clear_recall'){this.live.clearField(true);return;}if(row.id==='delete_recall'){this.live.deleteGesture(0,true,true);return;}if(row.id.startsWith('t9:')){this.live.selectT9(row);return;}if(row.id.startsWith('clip')){this.live.clipboardAction(row);return;}if(row.id.startsWith('suggestion:')){this.live.chooseSuggestion(row);return;}if(row.id.startsWith('page:')){this.exposedLiveRows=[];this.liveRows=[];this.live.showPage(Number(row.id.split(':')[1]));return;}if(row.id==='t9fb')this.live.adopt(row);else if(row.id==='glide')this.live.adopt(row);else if(row.id==='prediction')this.live.adopt(row,true);else this.live.choose(row);}
  // ---- Assistant (polish / translation) fallback ----
  // The live controller only exists when the experimental actor engine started,
  // which needs actorEnabled + a semantic-evidence provider API 23 cannot give.
  // On ordinary fields it stays undefined and every tap used to die silently.
  // These helpers run the same native work (ime_ai / ime_translate, or the
  // local phrase table) over the editor selection / current draft directly,
  // and write only on an explicit Apply/Insert tap.
  private assistantBusy: boolean = false;
  private assistantSource: string = '';
  private assistantSelection: boolean = false;
  private assistantHadSelection: boolean = false;
  private assistantDraft: string = '';
  private assistantLanguageIdx: number = 0;
  private static readonly ASSISTANT_LANGS: string[] = ['zh', 'en', 'ja', 'ko'];
  private static readonly ASSISTANT_LOCAL: string[][] = [
    ['你好', 'hello', 'こんにちは', '안녕하세요'],
    ['谢谢', 'thank you', 'ありがとう', '감사합니다'],
    ['再见', 'goodbye', 'さようなら', '안녕히 가세요'],
    ['早上好', 'good morning', 'おはようございます', '좋은 아침입니다'],
    ['晚安', 'good night', 'おやすみなさい', '안녕히 주무세요'],
    ['对不起', 'sorry', 'ごめんなさい', '미안합니다'],
    ['是', 'yes', 'はい', '네'],
    ['不是', 'no', 'いいえ', '아니요'],
    ['我爱你', 'i love you', '愛しています', '사랑해요'],
    ['请稍等', 'please wait', '少々お待ちください', '잠시 기다려 주세요'],
    ['多少钱', 'how much', 'いくらですか', '얼마예요'],
    ['我不明白', "i don't understand", 'わかりません', '이해하지 못했습니다']
  ];
  private publishStudio(aiPreview: string, aiStatus: string, aiBusy: boolean, preview: string, status: string, source: string, target: string): void {
    const cur: LiveStudio = imeStorage.get<LiveStudio>('actorStudio') ??
      { raw: '', source: 'zh', target: 'en', preview: '', status: '', ink: [] } as LiveStudio;
    const next: LiveStudio = { aiSource: cur.aiSource, aiPreview: aiPreview, aiStatus: aiStatus, aiSelection: cur.aiSelection, aiBusy: aiBusy, raw: cur.raw, source: source !== '' ? source : cur.source, target: target !== '' ? target : cur.target, preview: preview, status: status, ink: cur.ink };
    imeStorage.setOrCreate('actorStudio', next);
    imeStorage.setOrCreate('status', next.aiStatus || next.status || '');
  }
  private assistantSourceText(): string {
    const client = this.client;
    if (!client) return '';
    try {
      const begin = this.selectionBegin; const end = this.selectionEnd;
      if (begin >= 0 && end > begin && this.observedText !== undefined) {
        const picked = this.observedText.slice(begin, end);
        if (picked) { this.assistantSelection = true; this.assistantHadSelection = true; this.assistantDraft = ''; return picked; }
      }
      this.assistantSelection = false;
      const cursor = client.getTextIndexAtCursorSync();
      if (cursor > 0) {
        const before = client.getForwardSync(Math.min(cursor, 4096));
        this.assistantDraft = before || '';
        return this.assistantDraft;
      }
    } catch (_) {}
    return '';
  }
  private localTranslateText(source: string, fromIdx: number, toIdx: number): string {
    const clean = source.trim().replace(/[。！!．?？]+$/, '').toLowerCase();
    for (const row of InputSession.ASSISTANT_LOCAL) {
      if (row[fromIdx].toLowerCase() === clean) return row[toIdx];
    }
    return '';
  }
  /**
   * One-tap enable used by the panel's 启用并重试 button: persist
   * actorEnabled + the feature flag, publish them, and kick the live engine.
   * Goes through writeSetting (not writeActorSetting) so it works even while
   * the actor is suspended/quarantined, and re-checks privacy like every write.
   */
  enableAssistantFeature(flag: string): void {
    if (this.privacyRestricted()) {
      imeStorage.setOrCreate('status', '请先开启完全访问后启用');
      return;
    }
    const apply = (): void => {
      const config = this.actorProConfig();
      if (flag === 'ai_panel') config.ai_panel = true; else if (flag === 'translation') config.translation = true;
      imeStorage.setOrCreate('actorPro', JSON.stringify(config));
      imeStorage.setOrCreate('actorEnabled', true);
      this.actorSuspended = false;
      imeStorage.setOrCreate('status', '已启用，正在启动输入引擎…');
      this.maybeStartLive();
    };
    const config = this.actorProConfig();
    if (flag === 'ai_panel') config.ai_panel = true; else if (flag === 'translation') config.translation = true;
    const value = JSON.stringify(config);
    const first = this.writeSetting('actorPro', value, () => imeStorage.setOrCreate('actorPro', value));
    if (!first) { apply(); return; }
    this.writeSetting('actorEnabled', true, apply);
  }
  actorTranslationLanguage(source: boolean): void {
    if (this.live) { this.live.cycleTranslationLanguage(source); return; }
    const langs = InputSession.ASSISTANT_LANGS;
    this.assistantLanguageIdx = (this.assistantLanguageIdx + 1) % langs.length;
    const from = langs[this.assistantLanguageIdx];
    const to = langs[(this.assistantLanguageIdx + 1) % langs.length];
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiBusy || false), (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), from, to);
  }
  /** HM-R3: 目标语言直选（选择框点选，不再顺序循环）。live 走控制器新增的
   * setTranslationLanguage；本地兜底按源语言顺延定目标并同步循环游标，
   * 保证 source!=target、游标与正式目标一致，后续循环/翻译不串位。 */
  setTranslationLanguage(code: string): void {
    if (this.live) { this.live.setTranslationLanguage(code); return; }
    const langs = InputSession.ASSISTANT_LANGS;
    if (!langs.includes(code)) return;
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    const from = studio?.source || 'zh';
    const fromIdx = Math.max(0, langs.indexOf(from));
    let targetIdx = langs.indexOf(code);
    if (targetIdx === fromIdx) targetIdx = (fromIdx + 1) % langs.length;
    const to = langs[targetIdx];
    this.assistantLanguageIdx = targetIdx === 0 ? langs.length - 1 : targetIdx - 1;
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiBusy || false), (imeStorage.get<LiveStudio>('actorStudio')?.preview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.status || ''), from, to);
  }
  actorTranslationSource(): void {
    if (this.live) { this.live.adoptTranslationSource(); return; }
    const source = this.assistantSourceText();
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    const from = studio?.source || 'zh';
    const to = studio?.target || 'en';
    if (!source) { this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiBusy || false), '', '请先选中文字，或输入内容后把光标放在词后', '', ''); return; }
    this.assistantSource = source;
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), true, '', '翻译中…', '', '');
    const langs = InputSession.ASSISTANT_LANGS;
    const fromIdx = Math.max(0, langs.indexOf(from));
    const toIdx = Math.max(fromIdx, langs.indexOf(to));
    const targetIdx = toIdx === fromIdx ? (fromIdx + 1) % langs.length : toIdx;
    const local = this.localTranslateText(source, fromIdx, targetIdx);
    if (local) { this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, local, '译文仅预览，点击上屏（本地词表）', '', ''); return; }
    const cloud = this.actorProConfig().translation_cloud === true;
    if (!cloud || !this.context) {
      this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, '', '本地词表无此词；开启「翻译使用已配置 LLM」后重试', '', '');
      return;
    }
    const context = this.context;
    const cmd = new AssistantFrameCommand(); cmd.command = 'claim_translation'; cmd.ticket = ''; const fr = new AssistantFrame(); fr.request = String(Date.now()); fr.command = cmd; const frame = JSON.stringify(fr);
    void frame;
    nativeHost.invokeAsync('ime_translate', JSON.stringify({ handle: '', frame, dataDir: context.filesDir + '/openless', cacheDir: context.cacheDir + '/openless' })).then((wire: string) => {
      let text = '';
      try { const reply = JSON.parse(wire) as AssistantReply; text = reply.ok ? (reply.value || reply.text || '') : ''; } catch (_) {}
      this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, text, text ? '译文仅预览，点击上屏' : '翻译不可用，原文保留', '', '');
    }).catch(() => this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, '', '翻译失败，原文保留', '', ''));
  }
  actorTranslationCancel(): void {
    if (this.live) { this.live.cancelTranslation(); return; }
    // HM-R3: 无输入未操作（无进行中翻译、无预览）时静默清理，绝不落
    // 「已取消，原文保留」——该文案只在真有翻译在飞/已生成预览时出现。
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    const hadWork = this.assistantBusy || !!(studio?.preview) || studio?.status === '翻译中' || studio?.status === '等待翻译（350ms防抖）';
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, '', hadWork ? '已取消，原文保留' : '', '', '');
  }
  actorTranslationCommit(): void {
    if (this.live) { this.live.commitTranslation(); return; }
    const preview = imeStorage.get<LiveStudio>('actorStudio')?.preview || '';
    if (!preview) return;
    this.applyAssistantText(preview, this.assistantSelection);
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiBusy || false), '', '已上屏', '', '');
  }
  private applyAssistantText(text: string, replaceSelection: boolean): void {
    const client = this.client;
    if (!client || !text) return;
    if (replaceSelection && this.selectionBegin >= 0 && this.selectionEnd > this.selectionBegin) {
      try { client.insertTextSync(text); } catch (_) {}
      return;
    }
    if (this.assistantDraft) {
      try {
        const cursor = client.getTextIndexAtCursorSync();
        const before = cursor > 0 ? client.getForwardSync(Math.min(cursor, 4096)) : '';
        if (before === this.assistantDraft) {
          for (let i = 0; i < Array.from(before).length; i++) client.deleteForwardSync(1);
        }
      } catch (_) {}
    }
    try { client.insertTextSync(text); } catch (_) {}
  }
  private inkAnchor?: InkAnchor;
  /** Live-actor handwriting reader (HM-Fix-1 / HM-W3): MindSpore graph first,
   * native `ink_candidates` second, built-in template matcher last. Every
   * stage is Han-filtered so whitespace and stray Latin labels ("ga"/"ja")
   * can never become an actor handwriting candidate. */
  private async inkReader(strokes: LivePoint[][]): Promise<string[]> {
    const request: InkRequest = { strokes: strokes };
    const local = this.localLane();
    let rows: string[] = [];
    if (local) {
      try { rows = (await local.handwriting(strokes)).filter(isHanInkCandidate); } catch (_) { rows = []; }
    }
    if (rows.length === 0) {
      try {
        const native: string[] = JSON.parse(await nativeHost.imeActorLiveCall('ink_candidates', '', JSON.stringify(request))) as string[];
        if (Array.isArray(native)) rows = native.filter(isHanInkCandidate);
      } catch (_) { rows = []; }
    }
    if (rows.length === 0) rows = templateInkCandidates(strokes).filter(isHanInkCandidate);
    return rows;
  }
  private canWriteInk(): boolean {
    return !!this.client && !this.liveQuarantined && !this.encoding && !this.actorSuspended &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password') &&
      !imeStorage.get<boolean>('pendingCommit') && !imeStorage.get<boolean>('commitNeedsConfirmation');
  }

  /** Lazily attaches the shared inference hub to this extension sandbox. */
  private localLane(): HarmonyImeLocalInference | undefined {
    const context = this.context;
    if (!context) return undefined;
    if (!this.localInference) this.localInference = new HarmonyImeLocalInference(context);
    return this.localInference;
  }

  // Local MindSpore Lite handwriting first, native actor second. Local candidates are then
  // re-ordered by the local language model's next-token prior; order only, never new text.
  private async inkCandidates(request: InkRequest): Promise<string[]> {
    const local = this.localLane();
    const generation = this.generation;
    let rows: string[] = [];
    if (local) {
      try { rows = (await local.handwriting(request.strokes)).filter(isHanInkCandidate); } catch (_) { rows = []; }
    }
    if (rows.length === 0) {
      // HM-Fix-1 / HM-W3: the native call can reject (host lib older than the
      // `ink_candidates` op) or answer with an error frame instead of a
      // JSON array — both used to escape as an exception (or empty rows)
      // and handwriting silently produced nothing / a stray space. Catch,
      // fall through to the built-in template recogniser, and accept only Han
      // glyphs: a non-Han sidecar label ("ga"/"ja") is dropped here instead
      // of being written into the top inkCandidates strip.
      try {
        const native: string[] = JSON.parse(await nativeHost.imeActorLiveCall('ink_candidates', '', JSON.stringify(request))) as string[];
        if (Array.isArray(native)) rows = native.filter(isHanInkCandidate);
      } catch (_) { rows = []; }
      if (rows.length === 0) rows = templateInkCandidates(request.strokes).filter(isHanInkCandidate);
      if (rows.length === 0 || generation !== this.generation) return rows;
    } else if (generation !== this.generation) {
      return [];
    }
    rows = rows.filter(isHanInkCandidate);
    if (!local || rows.length < 2) return rows;
    const before = Array.from(this.observedText || '').slice(-8).join('');
    if (before.length === 0) return rows;
    try { return (await local.rerank(before, rows)).filter(isHanInkCandidate); } catch (_) { return rows; }
  }

  /** HM-W3: drop every stale pinyin / T9 / English composition slot when the
   * Chinese handwriting surface opens, and cancel queued Rime/actor publishes
   * that could resurrect an old draft ("ga"/"ja") into preedit/candidates
   * after the canvas mounted. The live actor draft is cleared unconditionally
   * (not gated on liveRaw matching preedit), and the legacy Rime encoding is
   * reset even when the normal revision-bound clearPreedit gate would refuse. */
  enterHandwriting(): boolean {
    const preedit = imeStorage.get<string>('preedit') || '';
    const pendingCommit = imeStorage.get<boolean>('pendingCommit') === true ||
      imeStorage.get<boolean>('writeInFlight') === true;
    // Never discard a host write or its retry/confirmation state on mount.
    if (pendingCommit || imeStorage.get<boolean>('commitNeedsConfirmation') || this.liveQuarantined || this.actorSettingsPending) return false;
    const actor = this.live;
    const hadLiveDraft = actor !== undefined && (this.liveRaw !== '' || preedit !== '' ||
      (imeStorage.get<LiveRow[]>('actorRows') || []).length > 0);
    const hadRimeDraft = this.encoding !== '' || preedit !== '' || this.compositionDigits !== '';
    this.cancelFrontend();
    this.queueEpoch++;
    this.encoding = '';
    this.rimeCursorFor = -1;
    this.compositionDigits = '';
    this.t9Digits = '';
    this.localCandidates = [];
    this.candidatePageSize = 0;
    this.candidateBase = 0;
    this.candidatesAppended = false;
    this.prefetchedRevision = -1;
    this.prefetchedHasMore = false;
    this.liveRaw = '';
    this.clearEnglishWord();
    imeStorage.setOrCreate('preedit', '');
    this.syncPinyinHostPreview('');
    imeStorage.setOrCreate('candidates', [] as string[]);
    imeStorage.setOrCreate('draftCursor', -1);
    imeStorage.setOrCreate('expandedFilterPrefix', '');
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[]);
    imeStorage.setOrCreate('expandedSingleOnly', false);
    imeStorage.setOrCreate('englishCandidates', [] as string[]);
    imeStorage.setOrCreate('candidateHandles', [] as CandidateHandle[]);
    imeStorage.setOrCreate('candidatesLoading', false);
    imeStorage.setOrCreate('actorRows', [] as LiveRow[]);
    imeStorage.setOrCreate('inkCandidates', [] as string[]);
    imeStorage.setOrCreate('t9Queries', [] as string[]);
    if (actor && hadLiveDraft) {
      // expectedDraft undefined: clear whatever raw draft the actor owns.
      actor.clearField(false, undefined, false);
    } else if (!actor && hadRimeDraft && this.rimeSession && this.client) {
      this.rimeOperation('clear', '', false, undefined, undefined, undefined, (): boolean => true, (): void => {});
    }
    return true;
  }

  /** HM-W3: make sure the live actor's pro config enables handwriting. The
   * old toggleActorProFlag('handwriting') could be refused whenever a stale
   * pinyin draft made the live actor unable to hand off, leaving live
   * handwriting silently inert (no candidates and no top inkCandidates). */
  enableHandwriting(): void {
    const config = this.actorProConfig();
    if (config.handwriting) return;
    config.handwriting = true;
    const value = JSON.stringify(config);
    // Publish the in-memory config first so the next commit/actor start sees
    // the flag even if persistence is delayed or refused.
    imeStorage.setOrCreate('actorPro', value);
    const accepted = this.writeSetting('actorPro', value, () => imeStorage.setOrCreate('actorPro', value),
      (success: boolean) => {
        this.actorSettingsPending = false;
        this.maybeStartLive();
      });
    if (accepted) this.actorSettingsPending = true;
    // A running controller keeps the pro config snapshot it started with;
    // drop it so the next actor starts with handwriting enabled.
    if (this.live) this.stopLive();
    this.maybeStartLive();
  }

  commitInk(ink: LivePoint[][], active: () => boolean, show: (choices: string[]) => void): void {
    const actor = this.live;
    if (!this.canWriteInk()) return;
    if (actor) {
      actor.commitInk(ink, () => this.live === actor && !this.liveQuarantined && active(), show);
      return;
    }
    const request: InkRequest = { strokes: ink };
    const generation = this.generation;
    this.perform('handwriting', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      this.inkAnchor = undefined;
      const choices = await this.inkCandidates(request);
      if (!active() || !choices.length || !this.canWriteInk() || this.client !== client || generation !== this.generation) return false;
      const start = client.getTextIndexAtCursorSync();
      if (this.selectionBegin !== this.selectionEnd || start < 0) return false;
      if (!await this.writeText(client, choices[0])) return false;
      if (active() && generation === this.generation && client === this.client) {
        this.inkAnchor = { generation, end: start + choices[0].length, text: choices[0], choices };
        show(choices.slice());
      }
      return true;
    });
  }

  replaceInk(text: string): void {
    if (!this.canWriteInk()) return;
    if (this.live) { this.live.replaceInk(text); return; }
    const anchor = this.inkAnchor;
    if (!anchor || !anchor.choices.includes(text)) return;
    this.perform('handwriting choice', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (anchor !== this.inkAnchor || anchor.generation !== this.generation || !this.canWriteInk() ||
        this.selectionBegin !== this.selectionEnd || client.getTextIndexAtCursorSync() !== anchor.end ||
        client.getForwardSync(anchor.text.length) !== anchor.text) return false;
      if (anchor.text === text) return true;
      // Select only the confirmed glyph and replace it in a single insert, including surrogate pairs.
      const start = anchor.end - anchor.text.length;
      client.selectByRangeSync({ start, end: anchor.end });
      client.insertTextSync(text);
      anchor.end = start + text.length;
      anchor.text = text;
      return true;
    });
  }

  actorLiteral(text: string): void {
    if (this.liveQuarantined) return;
    if (!this.live) {
      if (imeStorage.get<boolean>('chinese') && /^[A-Za-z]$/.test(text) && this.rimeSession) {
        this.playKeySound();
        this.rimeOperation('literal', text);
      } else if (imeStorage.get<boolean>('chinese') && !this.rimeSession) {
        // Rime 尚未就绪时常用语也要能直接上屏，不能静默失败。
        this.playKeySound();
        if (text.length) this.perform('literal insert', (client: inputMethodEngine.InputClient) => this.writeText(client, text));
      } else this.insert(text);
      return;
    }
    this.playKeySound();
    if (this.live.hasDraft()) this.live.space();
    this.live.insertLiteral(text);
  }
  actorHandwriting(ink:LivePoint[][]):void{
    if(this.liveQuarantined)return;
    // HM-W3: overlay handwriting over the 26-key grid shares the actor with
    // pinyin. Drop any stale/live pinyin composition ("ga"/"ja") first: the
    // core refuses `recognize_handwriting` with Busy while an unrelated
    // composition exists, which left the draft visible instead of the glyph.
    if(!this.enterHandwriting())return;
    if(this.live){this.live.recognizeInk(ink);return;}
    // Without a live actor the old no-op lost the whole gesture; run the same
    // native/template commit chain so Han output still reaches the editor and
    // the shared top inkCandidates strip.
    this.commitInk(ink, ():boolean=>true, (choices:string[]):void=>{
      if(choices.length)imeStorage.setOrCreate('inkCandidates',choices.slice());
    });
  }
  toggleActorScript():void{if(!this.liveQuarantined)this.live?.toggleScript();}
  actorClipboardList():void{this.live?.showClipboard();}
  importActorClipboard():void{
    const actor=this.live;const generation=this.generation;
    if(!actor||actor.blocked||actor.hasDraft()||!this.actorProConfig().clipboard||!this.livePort?.readNow()||imeStorage.get<boolean>('password')||!imeStorage.get<boolean>('editorVerified'))return;
    pasteboard.getSystemPasteboard().getData().then((data:pasteboard.PasteData)=>{
      if(this.live!==actor||generation!==this.generation||actor.blocked||!this.livePort?.readNow())return;
      if(this.privacyRestricted()||/sensitive|private|secret|password|credential/i.test(data.getTag()))return;
      const text=data.getPrimaryText();
      if(containsOtp(text)){imeStorage.setOrCreate('status','验证码请使用安全识别入口，仅本次内存保留');return;}
      if(text)actor.showClipboard(text,false);
    }).catch(()=>{imeStorage.setOrCreate('status','剪贴板读取未授权或不可用');});
  }
  actorCandidateAction(row:LiveRow,action:string):void{if(this.liveRows.includes(row))this.live?.candidateAction(row,action);}
  actorDraftCursor(position:number):void{if(!this.liveQuarantined)this.live?.setDraftCursor(position);}
  /**
   * Move the pinyin caret without committing anything (Android
   * onPreeditCursor). Live drafts go through the actor's serial queue; the
   * legacy Rime path stores the caret in draftCursor and replays the new
   * encoding on the next edit, so a tap on the pinyin bar only repositions
   * the caret — it never writes the raw spelling to the host.
   */
  movePreeditCursor(position: number): void {
    if (this.liveQuarantined) return;
    const preedit = imeStorage.get<string>('preedit') || '';
    const count = Array.from(preedit).length;
    const clamped = Math.max(0, Math.min(count, Math.trunc(position)));
    if (this.live) { this.live.setDraftCursor(clamped); return; }
    // The legacy caret indexes the decoder encoding (no spaces), while the
    // published preedit keeps Rime's syllable spaces ("wo hen"). Mapping a
    // preedit index straight onto the encoding (and calling it valid only when
    // the strings are identical, which they almost never are) left the caret
    // stuck at the end, so inserts/backspaces always hit the tail. Convert
    // preedit -> encoding by stripping the spaces before the caret.
    const before = Array.from(preedit).slice(0, clamped).join('');
    const encodingCursor = Array.from(before.replace(/[ \t\r\n]/g, '')).length;
    this.rimeCursorFor = encodingCursor >= this.encoding.length ? -1 : encodingCursor;
    // HM-R1: draftCursor must carry the RAW preedit index (0..raw.length,
    // -1 = end) in BOTH paths — the old code stored the no-space encoding
    // index here, so the header's rawToDisplay[raw] lookup aimed at the
    // wrong display slot (and pinned to the tail whenever spaces existed).
    imeStorage.setOrCreate('draftCursor', clamped >= count ? -1 : clamped);
  }
  // Encoding index -> raw preedit index (Rime spaces count as raw chars but
  // not encoding chars). -1 (end) stays -1.
  private rawFromEncodingCursor(encodingCursor: number): number {
    if (encodingCursor < 0) return -1;
    const points = Array.from(imeStorage.get<string>('preedit') || '');
    let seen = 0;
    for (let i = 0; i < points.length; i++) {
      if (seen >= encodingCursor) return i;
      if (!/[ \t\r\n]/.test(points[i])) seen++;
    }
    return -1;
  }
  /** Current legacy-Rime caret, or -1 for end-of-encoding. */
  preeditCursor(): number {
    if (this.live) return imeStorage.get<number>('draftCursor') ?? -1;
    return this.rimeCursorFor;
  }
  /**
   * Insert [text] into the legacy Rime encoding at the pinyin caret, then
   * rebuild the composition by replaying the new encoding on a cleared
   * session. End-of-encoding inserts take the ordinary append path. Text is
   * only committed via a candidate pick, exactly like typed letters.
   */
  insertAtPreeditCursor(text: string): void {
    if (this.liveQuarantined || this.live || !text || !/^[a-z']$/i.test(text)) return;
    const cursor = this.preeditCursor();
    const source = this.encoding;
    if (cursor < 0 || cursor >= source.length || !source) {
      this.rimeOperation('key', text.toLowerCase().charCodeAt(0).toString());
      return;
    }
    this.rebuildEncoding(text.toLowerCase());
  }
  // A single letter inserts, an empty string deletes. Only expandedFilter
  // supplies a fixed replacement tied to the displayed preedit.
  private rebuildEncoding(text: string, fixedCursor?: number): void {
    if (!this.client || !this.rimeSession || !this.reserveEdit()) return;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const expected = fixedCursor === undefined ? '' : (imeStorage.get<string>('preedit') || '');
    this.queue = this.queue.then(async (): Promise<void> => {
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      let target: string;
      let cursor: number;
      if (fixedCursor !== undefined) {
        if ((imeStorage.get<string>('preedit') || '') !== expected) return;
        target = text;
        cursor = fixedCursor;
      } else {
        const source = this.encoding;
        const caret = this.rimeCursorFor;
        if (caret < 0 || caret >= source.length || (!text && caret === 0)) return;
        const start = text ? caret : caret - 1;
        target = source.slice(0, start) + text + source.slice(caret);
        cursor = start + text.length;
      }
      let state = await rimeRequest('clear', this.rimeSession as string);
      for (let i = 0; i < target.length; i++) {
        if (state.commit) break;
        state = await rimeRequest('key', this.rimeSession as string, String(target.charCodeAt(i)));
      }
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      if (state.commit) {
        imeStorage.setOrCreate('status', '编码已变化，请重新选择候选词');
        return;
      }
      this.rimeCursorFor = cursor >= target.length ? -1 : cursor;
      // draftCursor is the raw-preedit index; convert from the encoding
      // index against the freshly published preedit (HM-R1).
      imeStorage.setOrCreate('preedit', state.preedit || state.input);
      this.syncPinyinHostPreview(state.preedit || state.input);
      imeStorage.setOrCreate('draftCursor', this.rawFromEncodingCursor(this.rimeCursorFor));
      const rebuiltPrefetch: boolean = !!state.input && !state.commit;
      const rebuilt = rebuiltPrefetch ? await this.prefetchCandidates(state) : state.candidates;
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      this.finishPublish(state, rebuilt, 0, rebuiltPrefetch && this.prefetchedHasMore);
    }).catch(() => {
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('status', '拼音编辑失败，请重试');
    }).finally(() => { this.pendingEdits--; });
  }
  /**
   * Expanded-candidate left rail (Android ImeExpandedCandidates.filter):
   * lock a leading syllable boundary. Live drafts filter through the actor
   * decoder's exact-spelling probe; the legacy path inserts the delimiter
   * so Rime itself locks the segment, then re-filters by Han text length.
   */
  expandedFilter(source: string, prefix: string | null): void {
    if (prefix === null) {
      imeStorage.setOrCreate('expandedFilterPrefix', '');
      imeStorage.setOrCreate('expandedFilterCandidates', [] as string[]);
      imeStorage.setOrCreate('expandedSingleOnly', false);
      return;
    }
    imeStorage.setOrCreate('expandedFilterPrefix', prefix);
    if (this.live && !this.liveQuarantined) {
      const decoder = this.liveDecoder;
      if (!decoder || source !== this.liveRaw) return;
      decoder.decode(prefix).then((rows: string[]) => {
        if (this.liveQuarantined || source !== this.liveRaw || imeStorage.get<string>('expandedFilterPrefix') !== prefix) return;
        imeStorage.setOrCreate('expandedFilterCandidates', rows);
      }).catch(() => {});
      return;
    }
    if (!this.encoding || source !== this.encoding || prefix.indexOf("'") >= 0) return;
    const boundary = prefix.endsWith("'") ? prefix : prefix + "'";
    if (!source.startsWith(boundary) && boundary !== source) return;
    const cursor = this.preeditCursor();
    const target = source.startsWith(boundary) ? source : boundary + source;
    if (target !== source) this.rebuildEncoding(target, cursor < 0 ? target.length : cursor + boundary.length);
    imeStorage.setOrCreate('expandedFilterPrefix', target);
  }
  expandedToggleMode(): void {
    imeStorage.setOrCreate('expandedSingleOnly', !(imeStorage.get<boolean>('expandedSingleOnly') === true));
  }
  insertKaomoji(value:string):void {
    if(this.liveQuarantined){imeStorage.setOrCreate('status','请先启用事务输入并确认草稿');return;}
    if(this.live){if(this.live.hasDraft()){imeStorage.setOrCreate('status','请先启用事务输入并确认草稿');return;}this.live.insertLiteral(value);}
    else this.insert(value);
    // HM-Q7: newest pick pinned first, deduped, cap widened 24 -> 48 so the
    // recent grid stays full (panel tops up with defaults regardless).
    const recent=[value].concat(imeStorage.get<string[]>('kaomojiRecent')||[]).filter((s:string,index:number,rows:string[])=>rows.indexOf(s)===index).slice(0,48);
    this.writeSetting('kaomojiRecent', recent.join('\n'), () => imeStorage.setOrCreate('kaomojiRecent', recent));
  }
  toggleUx(option:string):void {
    if(!['inkWidth','inkColor','inkFade','numberRowEnabled','secondaryPreview','holdDelay','swipeDistance','keyPopup','doubleSpace','shiftLock','autoSpaceLetters','autoSpaceDigits','preeditCandidates','candidateSize'].includes(option))return;
    if(['inkWidth','inkColor','holdDelay','swipeDistance'].includes(option)) {
      const values:number[]=option==='inkWidth'?[1,3,5,8]:option==='inkColor'?[0,1,2]:option==='holdDelay'?[250,350,500,650,800]:[18,26,36,48,64];
      const current=imeStorage.get<number>(option)??(option==='inkWidth'?3:option==='inkColor'?0:option==='holdDelay'?350:26);
      const next=values[(values.indexOf(current)+1)%values.length];
      this.writeSetting(option, next, () => imeStorage.setOrCreate(option, next));
    } else if(option==='candidateSize') {
      const next=((imeStorage.get<number>('candidateSize') ?? 1)+1)%3;
      this.writeSetting(option, next, () => imeStorage.setOrCreate(option, next));
    } else {
      const next=imeStorage.get<boolean>(option)!==true;
      this.writeSetting(option, next, () => {
        imeStorage.setOrCreate(option, next);
        this.live?.configureUx(imeStorage.get<boolean>('doubleSpace')===true,imeStorage.get<boolean>('autoSpaceLetters')===true,imeStorage.get<boolean>('autoSpaceDigits')===true);
      });
    }
  }
  actorMoveCursor(delta:number):void{if(!this.liveQuarantined)this.live?.moveCursor(delta);}
  requestActorSuggestions():void{
    const actor=this.live;const generation=this.generation;
    if(!actor||actor.blocked||actor.hasDraft()||!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password')||!this.livePort?.readNow())return;
    pasteboard.getSystemPasteboard().getData().then((data:pasteboard.PasteData)=>{
      if(this.live!==actor||generation!==this.generation||actor.blocked||!this.livePort?.readNow())return;
      if(this.privacyRestricted()||/sensitive|private|secret|password|credential/i.test(data.getTag()))return;
      const text=data.getPrimaryText();
      if(containsOtp(text)){imeStorage.setOrCreate('status','验证码请使用安全识别入口，仅本次内存保留');return;}
      if(text)actor.offerSuggestions(text);
    }).catch(()=>{imeStorage.setOrCreate('status','剪贴板读取未授权或不可用');});
  }
  /**
   * Persist the default keyboard surface (spec G1 #1.7, key
   * `keyboard_surface`: pinyin26 / pinyin9 / stroke). Called by the in-
   * keyboard mode switcher on an explicit choice; published to imeStorage
   * on flush success so InputMethodPanel restores it on editor focus.
   * Before editor settings load (cloudSettings undefined) writeSetting
   * refuses and leaves the in-memory choice untouched, so a key tap before
   * load never writes a wrong default; the choice takes effect next focus.
   */
  setKeyboardSurface(surface: string): void {
    if (!['pinyin26', 'pinyin9', 'stroke'].includes(surface)) return;
    // HM-W3: publish the explicit surface immediately so a later layout/form
    // switch (floating) or panel reset can never restore the stale persisted
    // default over the keyboard mode the user just chose.
    imeStorage.setOrCreate('keyboardSurface', surface);
    this.writeSetting('keyboard_surface', surface, () => {
      imeStorage.setOrCreate('keyboardSurface', surface);
    });
  }
  /**
   * HM-Q4: flip/persist the single-hand edge (`actorLeftHand`,
   * ime_cloud_candidates — the key attach() and the settings switch read).
   * Published on flush success; PanelLayout re-applies the insets live so
   * the keyboard swaps edge without leaving one-hand mode.
   */
  setActorLeftHand(leftHand: boolean): void {
    const next: boolean = leftHand === true;
    this.writeSetting('actorLeftHand', next, () => {
      imeStorage.setOrCreate('actorLeftHand', next);
      panelLayout.setLeftHand(next);
    });
  }
  /** HM-Q4: leave single-hand mode for the standard form, persisted by
   * PanelLayout.save() inside select() (ime_panel_layout `mode`). */
  exitOneHand(): void {
    panelLayout.select('standard');
  }
  setMainInputMode(mode: string): void {
    if (!['text', 'voice'].includes(mode)) return;
    this.writeSetting('mainInputMode', mode, () => {
      this.cancelVoice();
      imeStorage.setOrCreate('mainInputMode', mode);
    });
  }
  cycleLetterGestureMode(): void {
    const modes: string[] = ['NormalTap', 'Glide', 'OverlayHandwriting', 'SwipeCursor'];
    const current = imeStorage.get<string>('letterGestureMode') || 'NormalTap';
    const next = modes[(modes.indexOf(current) + 1) % modes.length];
    const apply = (): void => {
      this.writeSetting('letterGestureMode', next, () => {
        imeStorage.setOrCreate('letterGestureMode', next);
        imeStorage.setOrCreate('actorGlide', next === 'Glide');
      });
    };
    const config = this.actorProConfig();
    if (next === 'OverlayHandwriting' && !config.handwriting) {
      config.handwriting = true;
      this.saveActorPro(config, apply);
    } else apply();
  }
  actorSymbolLayout(channel:string,done:(symbols:string[])=>void):void{const owner=this.live;if(!this.liveQuarantined&&owner)owner.symbolLayout(channel,(symbols:string[])=>{if(this.live===owner&&!this.liveQuarantined)done(symbols);});}
  actorSymbolInput(channel:string,symbol:string,done:(symbols:string[])=>void):void{const owner=this.live;if(!this.liveQuarantined&&owner){owner.symbolInput(channel,symbol);owner.symbolLayout(channel,(symbols:string[])=>{if(this.live===owner&&!this.liveQuarantined)done(symbols);});}}
  actorClearField():void{if(!this.liveQuarantined)this.live?.clearField();}
  actorDeleteGesture(steps:number,finished:boolean,recall:boolean):boolean{if(!this.live)return false;if(!this.liveQuarantined)this.live.deleteGesture(steps,finished,recall);return true;}
  reportActorTouch(key:string,point:LivePoint):void{this.live?.touch(key.toLowerCase(),point);}
  submitActorGlide(points:LivePoint[]):void{if(!this.liveQuarantined&&imeStorage.get<string>('letterGestureMode')==='Glide')this.live?.glide(points);}
  toggleActorOption(key:string):void{
    if(key==='actorGlide'){this.cycleLetterGestureMode();return;}
    if(!['actorEnabled','actorLearning','actorCalibration','speechDraftEnabled','speechHostPreviewEnabled'].includes(key))return;
    if(key==='actorEnabled'&&imeStorage.get<boolean>(key)===true&&this.liveQuarantined){
      this.writeSetting(key, false, () => {
        imeStorage.setOrCreate(key,false);
        imeStorage.setOrCreate('status','已为后续会话关闭实验输入；当前结果仍需检查并重新聚焦');
      });
      return;
    }
    const value=imeStorage.get<boolean>(key)!==true;
    this.writeActorSetting(key, value, () => imeStorage.setOrCreate(key, value));
  }
  actorCandidateLabel(row:LiveRow):string{return /^[0-9]+$/.test(row.id)?(this.liveDecoder?.label(imeStorage.get<string>('preedit')||'',row.text)||row.text):row.text;}
  manageSystemData():void{if(!this.live?.canHandoff()&&this.live)return;this.stopLive();this.context?.startAbility({bundleName:'openless.hm.com',abilityName:'ImeSystemDataAbility'}).catch(()=>{imeStorage.setOrCreate('status','原生系统资料管理界面不可用');});}
  voiceWord(revision:string,word:number,alternative:number):void{if(this.voiceStreaming&&!this.privacyRestricted()&&imeStorage.get<string>('voicePhase')==='review')this.voice.chooseWord(revision,word,alternative);}
  actorTextCard():void{const actor=this.live;const context=this.context;const generation=this.generation;if(!actor||!context||this.privacyRestricted())return;actor.localCardSource((text:string)=>{if(this.live!==actor||this.generation!==generation||this.privacyRestricted())return;context.startAbility({bundleName:'openless.hm.com',abilityName:'ImeTextCardAbility',parameters:{cardText:text}}).catch(()=>{imeStorage.setOrCreate('status','本地文字卡片界面不可用');});});}
  actorSystemCode():void{if(!this.live||this.privacyRestricted()||!this.context)return;imeStorage.setOrCreate('status',systemCodeStatus(this.context));}
  actorProConfig():LiveProConfig{
    let config: LiveProConfig = {};
    try{config=JSON.parse(imeStorage.get<string>('actorPro')||'{}') as LiveProConfig;}catch(_){return {};}
    // HM-W3: the active keyboard surface is the single authority for T9. A
    // stale actorPro.t9=true (e.g. from an older session saved while the live
    // actor was not running) must never relabel a 26-key surface into Chinese
    // nine-key when the live actor restarts on a floating-layout switch.
    const surface=imeStorage.get<string>('keyboardSurface');
    // HM-R2: nine-key needs pinyin queries; a stale wubi scheme under the
    // pinyin9 surface would make the live decoder (create_wubi, 1-4 letters)
    // reject every expanded query, leaving t9 true with a decoder that can
    // never produce a hanzi candidate. Adjudicate back to the pinyin decoder.
    if(surface==='pinyin9'){config.t9=true;if((config.scheme||'full').startsWith('wubi'))config.scheme='full';}
    else if(surface==='pinyin26'||surface==='stroke')config.t9=false;
    return config;
  }
  private writeActorSetting(key: string, value: preferences.ValueType, publish: () => void): boolean {
    if (this.actorSettingsPending || this.liveQuarantined || (this.live && !this.live.canHandoff())) {
      imeStorage.setOrCreate('status', '请等待设置保存或先确认草稿；结果未知时请重新聚焦');
      return false;
    }
    const accepted = this.writeSetting(key, value, publish, (success: boolean) => {
      this.actorSettingsPending = false;
      this.maybeStartLive();
    });
    if (accepted) {
      this.actorSettingsPending = true;
      this.stopLive();
    }
    return accepted;
  }
  selectActorScheme(wubi: boolean): boolean {
    const config = this.actorProConfig();
    const current = config.scheme || 'full';
    config.scheme = wubi ? (current === 'wubi98' ? current : 'wubi86') :
      (current === 'full' || current.startsWith('wubi') ? 'flypy' : current);
    config.t9 = false;
    return this.saveActorPro(config);
  }
  selectNinePinyin(): boolean {
    const config = this.actorProConfig();
    if (config.t9 && config.scheme === 'full') return true;
    config.t9 = true;
    config.scheme = 'full';
    return this.saveActorPro(config);
  }
  selectFullPinyin(): boolean {
    const config = this.actorProConfig();
    if (!config.t9 && (config.scheme || 'full') === 'full') return true;
    config.t9 = false;
    config.scheme = 'full';
    return this.saveActorPro(config);
  }
  private saveActorPro(config: LiveProConfig, confirmed?: () => void): boolean {
    const value = JSON.stringify(config);
    return this.writeActorSetting('actorPro', value, () => {
      imeStorage.setOrCreate('actorPro', value);
      confirmed?.();
    });
  }
  cycleActorScheme():void{const config=this.actorProConfig();const values:string[]=['full','flypy','natural','microsoft','sogou','wubi86','wubi98','abc','pyjj','ziguang'];config.scheme=values[(values.indexOf(config.scheme||'full')+1)%values.length];this.saveActorPro(config);}
  toggleActorFuzzy(bit:number):void{if(bit<0||bit>9)return;const config=this.actorProConfig();config.fuzzy=(config.fuzzy||0)^(1<<bit);this.saveActorPro(config);}
  /**
   * Toggle a fuzzy-pinyin group (spec G2 #2.2) from the in-keyboard
   * surface: persist `pinyin_fuzzy_groups` and the matching
   * `actorPro.fuzzy` bits together, then apply the patch onto the main
   * Rime path on the editor queue (next session picks it up; the live
   * editor keeps its current composition). Unknown group ids and calls
   * made before the settings snapshot loads are ignored.
   */
  toggleFuzzyGroup(groupId:string):void{
    if(!this.fuzzyGroupsLoaded||!FUZZY_GROUP_IDS.includes(groupId))return;
    const enabled=!this.activeFuzzyGroups.includes(groupId);
    const groups=enabled?this.activeFuzzyGroups.concat(groupId):this.activeFuzzyGroups.filter((id:string)=>id!==groupId);
    const config=this.actorProConfig();
    const mask=applyFuzzyGroup(normalizeFuzzyMask(config.fuzzy),groupId,enabled);
    config.fuzzy=mask;
    const serialized=serializeFuzzyGroups(groups);
    const saved=this.saveActorPro(config);
    if(!saved)return;
    this.writeSetting('pinyin_fuzzy_groups',serialized,()=>{
      this.activeFuzzyGroups=parseFuzzyGroups(serialized);
      this.fuzzyLegacyMask=mask;
      this.applyFuzzyOnQueue(this.generation,this.queueEpoch);
    });
  }
  private applyFuzzyOnQueue(generation:number,queueEpoch:number):void{
    if(!this.fuzzyGroupsLoaded||!this.context)return;
    const context=this.context;
    const groups=this.activeFuzzyGroups.slice();
    const revision=++this.fuzzyAppliedRevision;
    this.queue=this.queue.then(async():Promise<void>=>{
      if(generation!==this.generation||queueEpoch!==this.queueEpoch||revision!==this.fuzzyAppliedRevision)return;
      await initializeRime(context.filesDir,context.resourceManager,'rime-user',context.cacheDir);
      if(generation!==this.generation||queueEpoch!==this.queueEpoch||revision!==this.fuzzyAppliedRevision)return;
      scheduleApplyFuzzyPinyin(context.filesDir,groups);
    }).catch(()=>{});
  }
  cycleActorPenalty():void{const config=this.actorProConfig();const values:number[]=[100,800,2000,5000];config.penalty=values[(values.indexOf(config.penalty||800)+1)%values.length];this.saveActorPro(config);}
  toggleActorProFlag(flag:string):void{const config=this.actorProConfig();if(flag==='ai_panel')config.ai_panel=!config.ai_panel;else if(flag==='clipboard_auto')config.clipboard_auto=!config.clipboard_auto;else if(flag==='emoji')config.emoji=!config.emoji;else if(flag==='templates')config.templates=!config.templates;else if(flag==='snippet_prefix')config.snippet_prefix=!config.snippet_prefix;else if(flag==='t9')config.t9=!config.t9;else if(flag==='clipboard')config.clipboard=!config.clipboard;else if(flag==='traditional')config.traditional=!config.traditional;else if(flag==='translation')config.translation=!config.translation;else if(flag==='translation_cloud')config.translation_cloud=!config.translation_cloud;else if(flag==='handwriting')config.handwriting=!config.handwriting;else return;this.saveActorPro(config);}
  saveActorSnippet(previous:string,row:LiveSnippet):boolean{
    if(!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password'))return false;
    const config=this.actorProConfig();const rows=(config.snippets||[]).slice();const at=rows.findIndex((s:LiveSnippet)=>s.trigger===previous);
    if(previous&&at<0)return false;
    if(rows.some((s:LiveSnippet,index:number)=>index!==at&&s.trigger===row.trigger))return false;
    if(at>=0)rows[at]=row;else rows.push(row);
    if(!ImePhraseCatalog.validate(rows)){imeStorage.setOrCreate('status','短语格式无效、重复或超限');return false;}
    config.snippets=rows;return this.saveActorPro(config);
  }
  removeActorSnippet(trigger:string):boolean{
    if(!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password'))return false;
    const config=this.actorProConfig();config.snippets=(config.snippets||[]).filter((s:LiveSnippet)=>s.trigger!==trigger);return this.saveActorPro(config);
  }
  clearActorSnippets():void{const config=this.actorProConfig();config.snippets=[];this.saveActorPro(config);}
  importActorSnippets():void{
    const generation=this.generation;
    if(!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password')||this.liveQuarantined||(this.live&&!this.live.canHandoff()))return;
    pasteboard.getSystemPasteboard().getData().then((data:pasteboard.PasteData)=>{
      if(generation!==this.generation||!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password'))return;
      if(this.liveQuarantined||(this.live&&!this.live.canHandoff()))return;
      const source=data.getPrimaryText();if(!source||source.length>65536){imeStorage.setOrCreate('status','短语为空或超限');return;}
      if(source.trim().startsWith('[')){
        try{const rows=JSON.parse(source) as LiveSnippet[];if(!Array.isArray(rows)||!ImePhraseCatalog.validate(rows))throw new Error('invalid');
          const config=this.actorProConfig();config.snippets=rows.map((row:LiveSnippet):LiveSnippet=>({trigger:row.trigger,template:row.template,category:row.category||'',pinned:row.pinned===true}));
          this.saveActorPro(config, () => imeStorage.setOrCreate('status','已保存本机分类常用语'));
        }catch(_){imeStorage.setOrCreate('status','短语 JSON 无效；保留原配置');}return;
      }
      const snippets:LiveSnippet[]=[];const seen:string[]=[];
      for(const line of source.split(/\r?\n/)){if(!line.trim())continue;const at=line.indexOf('=');const trigger=line.slice(0,at);const template=line.slice(at+1).replace(/\\n/g,'\n');
        const control=template.split('').some((char:string)=>{const n=char.charCodeAt(0);return (n<32&&char!=='\n'&&char!=='\t')||(n>=127&&n<=159);});
        if(control||at<1||!/^[a-z0-9_]{1,24}$/.test(trigger)||seen.includes(trigger)||!template||Array.from(template).length>512||/[{}]/.test(template.replace(/\{date\}/g,'').replace(/\{time\}/g,''))||snippets.length>=64){imeStorage.setOrCreate('status','短语格式无效、重复或超限');return;}
        seen.push(trigger);snippets.push({trigger,template});
      }
      const config=this.actorProConfig();config.snippets=snippets;this.saveActorPro(config, () => imeStorage.setOrCreate('status','已保存实验短语；不写入当前编辑器'));
    }).catch(()=>{imeStorage.setOrCreate('status','剪贴板读取未授权或不可用');});
  }
  clearActorPersonal():void{this.live?.clearPersonal();imeStorage.setOrCreate('symbolResetRevision',(imeStorage.get<number>('symbolResetRevision')||0)+1);imeStorage.setOrCreate('status','清除仅作用于本地实验会话，不影响旧词库');}
  private keyboard?: inputMethodEngine.KeyboardController;
  private context?: InputMethodExtensionContext;
  // One lazily attached hub router per input session: it only starts a Worker thread once a
  // text/handwriting artifact actually exists in this sandbox.
  private localInference?: HarmonyImeLocalInference;
  private action: number = inputMethodEngine.ENTER_KEY_TYPE_UNSPECIFIED;
  private queue: Promise<void> = Promise.resolve();
  private pendingEdits: number = 0;
  private repeatPending: boolean = false;
  private deletePress: number = 0;
  private deleteHeld: boolean = false;
  beginDeletePress(): void { this.deletePress++; this.deleteHeld = true; }
  endDeletePress(): void { this.deletePress++; this.deleteHeld = false; }
  private reserveEdit(): boolean {
    if (this.pendingEdits >= 32) { imeStorage.setOrCreate('status', '输入队列已满，本次输入未接收，请稍后重试'); return false; }
    this.pendingEdits++; return true;
  }
  private clipboardPreviewLease: number = 0;
  private clipboardPreview?: RestrictedEditGrant;
  private clipboardPreviewId: string = '';
  private clipboardPreviewText: string = '';
  private generation: number = 0;
  // Security mode from IME Kit (BASIC=0 / FULL=1 / UNKNOWN=-1). Every
  // restricted capability reads this single fail-closed source.
  private securityMode: number = IME_SECURITY_UNKNOWN;
  // Bumped on every mode change; async results capture it so a result started
  // under one mode cannot land after a later switch (FULL -> BASIC -> FULL).
  private modeEpoch: number = 0;
  private rimeSession: string = '';
  private t9Digits: string = '';
  private resetT9(): void {
    this.t9Digits = '';
    imeStorage.setOrCreate('t9Queries', [] as string[]);
  }
  t9Key(digit: string): void {
    if (this.liveQuarantined) return;
    if (digit === '1') { this.insert('，'); return; }
    if (!/^[2-9]$/.test(digit)) return;
    if (this.live) { this.insert(digit); return; }
    this.playKeySound();
    this.rimeOperation('t9', digit);
  }
  t9Query(query: string): void {
    if (this.liveQuarantined) return;
    if (this.live) { this.insert(query); return; }
    if (this.t9Digits && query) this.rimeOperation('t9Query', query);
  }
  // HM-R1: pure-TS T9 expansion now lives in T9Expansion.ts (HM-R2) so the
  // transactional live path can share the exact same digit->pinyin map.
  // Used only when the native `t9_queries` op is unavailable (stale host
  // lib) or returns nothing usable, so a missing/broken native op can never
  // again make the whole nine-key surface output nothing.
  private localT9Queries(digits: string): string[] {
    return t9Queries(digits);
  }
  private async t9QueriesFor(digits: string): Promise<string[]> {
    if (!digits) return [];
    try {
      const wire: string = await nativeHost.imeActorLiveCall('t9_queries', '', digits);
      const queries: string[] = typeof wire === 'string' ? JSON.parse(wire) as string[] : [];
      if (Array.isArray(queries) && queries.length > 0 && queries.every((q: string): boolean => typeof q === 'string' && q.length > 0)) {
        return queries;
      }
    } catch (_) {}
    return this.localT9Queries(digits);
  }
  private encoding: string = '';
  // Legacy-Rime pinyin caret (code points); -1 means end-of-encoding. The
  // native Rime session has no cursor operation, so mid-encoding edits are
  // applied by rebuilding the encoding (see rebuildEncoding).
  private rimeCursorFor: number = -1;
  private candidateRevision: number = 0;
  // HM-R1: revision whose candidate list was already presented complete
  // (single prefetch), so the generic queue tail never re-presents page 0.
  private prefetchedRevision: number = -1;
  // True when the prefetch left further candidate batches on the native side
  // (the expanded reply's candidateHasNext). Must be carried into
  // finishPublish instead of hard-coding hasNext=false, otherwise scroll-to-end
  // paging dies after the first batch.
  private prefetchedHasMore: boolean = false;
  private presentation: PresentationBatch = new PresentationBatch();
  private actorPresentation: PresentationBatch = new PresentationBatch();
  private exposedCandidates: string[] = [];
  private exposedHandles: CandidateHandle[] = [];
  // [hfix] loadMoreCandidates 类内单飞：storage 的 candidatesLoading 是
  // 布尔镜像，reserveEdit 之后、queue then 守卫丢弃的请求仍会把标记
  // 置真后无法配平（finally 只在 generation/epoch 未变时清）。用同步
  // 标志在入口先行拦截重复分页，finally 与 cancelFrontend 必清。
  private loadMoreInFlight: boolean = false;
  private candidateLease: number = 0;
  private liveRows: LiveRow[] = [];
  private exposedLiveRows: LiveRow[] = [];
  private liveRaw: string = '';
  bindPresentationFrame(schedule: (apply: () => void) => void): void {
    this.presentation.setScheduler(schedule);
    this.actorPresentation.setScheduler(schedule);
    if (!this.live && !this.actorSuspended) this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
  }
  unbindPresentationFrame(): void {
    this.cancelFrontend();
    // Drop the UIContext closure as well as pending frame payloads.
    const schedule = (apply: () => void): void => { Promise.resolve().then(apply); };
    this.presentation.setScheduler(schedule);
    this.actorPresentation.setScheduler(schedule);
  }
  trimFrontendMemory(): void {
    // Current exposure order/commit identities are semantic state, not an
    // evictable cache. Do not shift visible slots or retire the editor on trim.
    // Retain the single pending actor snapshot: it owns the next valid handles.
    this.presentation.cancel();
    this.cloudChoices = [];
    this.cloudEpoch++;
    clearTimeout(this.cloudTimer);
    clearTimeout(this.candidateTimer);
    imeStorage.setOrCreate('touchEpoch', (imeStorage.get<number>('touchEpoch') || 0) + 1);
    if (!this.live && !this.actorSuspended) this.presentCandidates(this.localCandidates);
  }
  cancelFrontend(): void {
    this.endDeletePress();
    this.cancelClipboardPreview();
    this.clearClipboardSuggestions();
    this.candidateLease++;
    this.presentation.cancel();
    this.actorPresentation.cancel();
    this.liveRows = [];
    this.exposedLiveRows = [];
    this.exposedCandidates = [];
    // [hfix] exposedHandles 只增不删的生命周期泄漏点：旧实现仅在下一次
    // presentCandidates 且 exposedCandidates 为空时惰性清零，窗口销毁/
    // 切编辑器/收键盘后句柄一直驻留内存与 storage（candidateHandles），
    // 直到下一次候选才被覆盖。这里在每次前端取消时同步释放内存与
    // storage 两份句柄，并清 candidatesLoading 单飞标记，防止旧编辑器
    // 句柄在下次选词时被 candidateAuthorized 误判为当前授权。
    this.exposedHandles = [];
    this.loadMoreInFlight = false;
    if ((imeStorage.get<CandidateHandle[]>('candidateHandles') || []).length > 0) {
      imeStorage.setOrCreate('candidateHandles', [] as CandidateHandle[]);
    }
    if ((imeStorage.get<string[]>('candidates') || []).length > 0) {
      imeStorage.setOrCreate('candidates', [] as string[]);
    }
    imeStorage.setOrCreate('candidatesLoading', false);
    this.cloudChoices = [];
    this.cloudEpoch++;
    clearTimeout(this.cloudTimer);
    clearTimeout(this.candidateTimer);
    imeStorage.setOrCreate('touchEpoch', (imeStorage.get<number>('touchEpoch') || 0) + 1);
  }
  private vocabulary = new ImeVocabulary();

  // Shared data-group directory resolved once per process (single-flight in
  // ImeSharing). Learning/candidate reads are gated on the same password +
  // editor-verification checks as voice, but NOT on voiceAllowed()'s ASR
  // quarantine: auto-learned words belong to the local keyboard, and gating
  // them on speech health silently dropped every commit's learning (one of
  // the reasons the learned library appeared empty). The main app reads the
  // same shared file, so writes here are immediately visible there.
  private vocabularyDirCache: string = '';
  private vocabularyDirPending: boolean = false;

  private vocabularyDir(): string {
    if (!this.context || this.compatibilityEditor) return '';
    if (imeStorage.get<boolean>('password') || imeStorage.get<boolean>('editorVerified') !== true) return '';
    if (!this.vocabularyDirCache) {
      if (!this.vocabularyDirPending) {
        this.vocabularyDirPending = true;
        const context = this.context;
        imeVocabularyDir(context).then((dir: string) => {
          if (this.context === context) {
            this.vocabularyDirCache = dir;
            ImeVocabulary.migrateLegacy(dir, context.filesDir);
          }
        }).catch(() => { this.vocabularyDirPending = false; });
      }
      return '';
    }
    return this.vocabularyDirCache;
  }

  private localWords(): string[] {
    const dir = this.vocabularyDir();
    return dir && this.candidateBase === 0 ? this.vocabulary.matches(dir, this.encoding) : [];
  }

  private externalValid(handle: CandidateHandle): boolean {
    return handle.source === 'vocabulary' ? this.localWords().includes(handle.text) : this.cloudChoices.includes(handle.text);
  }

  private presentCandidates(rows: string[]): void {
    const lease = this.candidateLease;
    this.presentation.offer(() => {
      if (lease !== this.candidateLease) return;
      if (!this.exposedCandidates.length) this.exposedHandles = [];
      const words = this.localWords();
      const incoming: CandidateHandle[] = rows.concat(words.filter((word: string) => !rows.includes(word))).map((text: string, index: number): CandidateHandle => {
        const external = index >= this.localCandidates.length;
        const source = index >= rows.length ? 'vocabulary' : external ? 'cloud' : 'rime';
        const token = external ? text : String(this.candidateBase + index);
        const contentKey = candidateContentKey(source, token, text, -1, -1);
        return { session: this.rimeSession, generation: this.generation, lease, revision: this.candidateRevision,
          token, text, external, source, contentKey,
          presentationId: this.generation + ':' + lease + ':' + contentKey, consumeStart: -1, consumeEnd: -1 };
      });
      // [jedit] 不再按 rank 把默认首选/词库顶前：中文候选须严格按字数降序
      // （安卓 RimePinyinController:370 byLengthDesc 终排、跨页/云到达后
      // 整表重排同语义）。稳定排序只动显示序，token/source/text 随句柄同行，
      // selectCandidate 按 index+text 对位句柄，点击不会串词。
      // Never rebind an exposed cloud slot to a later same-text local token.
      // A withdrawn slot remains visible but the authority gate below revokes it.
      const exposedTokens = new Set<string>(this.exposedHandles.map((old: CandidateHandle) => JSON.stringify([old.source, old.token])));
      for (const handle of incoming) {
        const identity = JSON.stringify([handle.source, handle.token]);
        if (exposedTokens.has(identity)) continue;
        exposedTokens.add(identity);
        this.exposedHandles.push(handle);
      }
      // 终排：整表（含先前已暴露行与刚到达的云/词库行）按纯汉字字数严格
      // 降序；同长保序（Array.prototype.sort 稳定性），非汉字字数键 0 沉底。
      this.exposedHandles.sort((a: CandidateHandle, b: CandidateHandle): number =>
        chineseCandidateLength(b.text) - chineseCandidateLength(a.text));
      // [hfix] 暴露句柄硬封顶：localCandidates 已封顶 256，但云候选
      // (cloudCandidates 原样返回) 与词库行可使 exposedHandles 无界
      // 增长（每次 present 只增不删）。按展示序截断到 320（256 本地 +
      // 云/词库余量），保证内存与 storage 有界；截断只丢尾部句柄，
      // 头部选词/授权语义不变。
      if (this.exposedHandles.length > 320) this.exposedHandles.length = 320;
      const handles = this.exposedHandles.slice();
      const values = handles.map((handle: CandidateHandle) => handle.text);
      this.exposedCandidates = values;
      if (!sameStrings(imeStorage.get<string[]>('candidates') || [], values)) imeStorage.setOrCreate('candidates', values);
      const previous = imeStorage.get<CandidateHandle[]>('candidateHandles') || [];
      if (previous.length !== handles.length || handles.some((next: CandidateHandle, index: number) => {
        const old = previous[index];
        return old.session !== next.session || old.generation !== next.generation || old.lease !== next.lease ||
          old.revision !== next.revision || old.token !== next.token || old.text !== next.text || old.external !== next.external;
      })) imeStorage.setOrCreate('candidateHandles', handles);
    });
  }
  selectCandidateHandle(handle: CandidateHandle): void {
    if (handle.lease !== this.candidateLease || handle.session !== this.rimeSession || handle.generation !== this.generation ||
      handle.revision !== this.candidateRevision || this.actorSuspended || !this.client ||
      !candidateAuthorized(handle, imeStorage.get<CandidateHandle[]>('candidateHandles') || [])) return;
    if (imeStorage.get<boolean>('pendingCommit') ||
      imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<string>('voicePhase') !== 'idle') return;
    if (handle.external && !this.externalValid(handle)) return;
    if (!handle.external && this.localCandidates[Number(handle.token) - this.candidateBase] !== handle.text) return;
    this.playKeySound('selection');
    this.rimeOperation(handle.external ? 'external' : 'select_absolute',
      handle.external ? String(handle.revision) + '@' + handle.text : handle.token + '@' + String(handle.revision), false, undefined, undefined, handle);
  }
  private voice: VoiceClient = new VoiceClient(true);
  private voiceGeneration: number = 0;
  private voiceReleaseRequested: boolean = false;
  private voiceIntent: string = '';
  private voiceAutoConfirm: boolean = false;
  // Literal digits typed while a pinyin composition is active stay in the
  // preedit/candidate state instead of committing the first candidate + digit.
  private compositionDigits: string = '';
  private observedText?: string;
  private selectionBegin: number = -1;
  private selectionEnd: number = -1;
  private expectedText?: string;
  private confirmWrite?: () => void;
  private compatibilityEditor: boolean = false;
  private queueEpoch: number = 0;
  private writeId: number = 0;
  private cloudEpoch: number = 0;
  private cloudTimer: number = -1;
  private cloudInFlight: boolean = false;
  private feedbackTimer: number = -1;
  private localCandidates: string[] = [];
  private candidatePageSize: number = 0;
  private candidateBase: number = 0;
  private candidatesAppended: boolean = false;
  private candidateTimer: number = -1;
  private cloudChoices: string[] = [];
  private cloudSettings?: preferences.Preferences;
  // Fuzzy pinyin (spec G2 #2.2): the group selection resolved at attach
  // from `pinyin_fuzzy_groups`, falling back to the legacy 10-bit
  // `actorPro.fuzzy` mask. `fuzzyGroupsLoaded` stays false until the
  // settings snapshot lands, so prepareRime never applies a premature
  // empty patch over the persisted selection.
  private activeFuzzyGroups: string[] = [];
  private fuzzyGroupsLoaded: boolean = false;
  private fuzzyLegacyMask: number | undefined = undefined;
  private fuzzyAppliedRevision: number = -1;
  private settingsWrites: Promise<void> = Promise.resolve();
  private settingKeysInFlight: Set<string> = new Set();
  private actorSettingsPending: boolean = false;

  private writeSetting(key: string, value: preferences.ValueType, publish: () => void,
    settled?: (success: boolean) => void, eligible?: () => boolean): boolean {
    const initial: preferences.Preferences | undefined = this.cloudSettings;
    const generation = this.generation;
    if (!initial || !this.client) {
      imeStorage.setOrCreate('settingsStatus', '设置尚未就绪，请重新聚焦后重试');
      return false;
    }
    let settings: preferences.Preferences = initial;
    const ordinarySetting = key !== IME_CLIPBOARD_HISTORY_KEY;
    if (ordinarySetting && this.settingKeysInFlight.has(key)) return false;
    if (ordinarySetting) this.settingKeysInFlight.add(key);
    const current = (): boolean => this.generation === generation && this.cloudSettings === settings;
    this.settingsWrites = this.settingsWrites.then(async () => {
      let success = false;
      try {
        if (!current() || (eligible && !eligible())) return;
        if (!ordinarySetting && this.context) {
          // A preferences instance can outlive a clear in the settings process.
          // Check the on-disk tombstone inside the serialized write queue.
          const fresh = await openImePreferences(this.context, 'ime_cloud_candidates');
          const epochRaw = await fresh.get(IME_CLIPBOARD_EPOCH_KEY, 0);
          const epoch = typeof epochRaw === 'number' && Number.isFinite(epochRaw) && epochRaw >= 0 ? Math.floor(epochRaw) : 0;
          if (!current() || (eligible && !eligible())) return;
          if (epoch !== this.clipboardEpoch) {
            this.resetClipboardHistory();
            this.cloudSettings = fresh;
            settings = fresh;
            this.prepareClipboardHistory();
            return;
          }
          // openImePreferences removed the cached instance above; write through
          // the fresh instance and adopt it for subsequent reads/writes.
          this.cloudSettings = fresh;
          settings = fresh;
        }
        const existed = await settings.has(key);
        const previous = await settings.get(key, value);
        if (!current() || (eligible && !eligible())) return;
        try {
          await settings.put(key, value);
          await settings.flush();
          success = true;
        } catch (_) {
          // A failed flush can leave a dirty value in the Preferences instance.
          // Restore it before any subsequent flush can commit that value.
          try {
            if (existed) await settings.put(key, previous);
            else await settings.delete(key);
            await settings.flush();
          } catch (_) {
            if (current()) {
              this.cloudSettings = undefined;
              this.resetClipboardHistory();
            }
          }
          throw new Error('preference commit failed');
        }
        if (current() && (!eligible || eligible())) {
          imeStorage.setOrCreate('settingsStatus', '');
          publish();
        }
      } catch (_) {
        console.warn('[OpenLess IME] preference write failed');
        if (this.generation === generation) imeStorage.setOrCreate('settingsStatus',
          this.cloudSettings ? '设置保存失败，已保留上次确认值' : '设置状态待核对，请重新聚焦');
      } finally {
        if (this.generation === generation) {
          if (ordinarySetting) this.settingKeysInFlight.delete(key);
          settled?.(success);
        }
      }
    });
    return true;
  }
  private sound?: KeySound;
  private clipboard?: ClipboardHistory;
  // G6: 跨进程清理代次. -1 = 尚未与共享库对齐; 与库内 IME_CLIPBOARD_EPOCH_KEY 不一致 = 主应用已清除，旧内存缓存作废。
  private clipboardEpoch: number = -1;
  private clipboardLoaded: boolean = false;
  private clipboardLoading?: Promise<void>;
  private clipboardPanelVisible: boolean = false;
  private clipboardPollTimer: number = -1;
  // getData() 单飞状态：并发调用会撞 27787277（another copy/paste in progress），
  // 后发请求失败时还会把先到的有效结果按读取序号丢掉，列表因此永远为空。
  private clipboardReadInFlight: boolean = false;
  private clipboardReadQueued: boolean = false;
  private clipboardReadQueuedManual: boolean = false;
  // 会话级临时授权标记：PasteButton 成功回调后系统给本次前台会话的剪贴板
  // 临时读权限（退后台/灭屏/解绑即失效）。只影响是否发起读取尝试，真正的
  // 权限仍由系统在 getData 时校验（失效会返回 201）。
  private clipboardSessionGranted: boolean = false;
  // 记录上次读到的系统剪贴板文本：轮询去重，且删除/清空后同一份系统内容不会
  // 在 1.5s 轮询里立刻复活被删条目。
  private clipboardObservedChange: number = 0;
  private clipboardObservedText: string = '';
  private clipboardPendingText: string = '';
  private clipboardSuppressNextText: boolean = false;
  private clipboardHistoryLoadEpoch: number = 0;
  private clipboardHistoryRetry: number = 0;
  setClipboardPanelVisible(visible: boolean): void {
    this.clipboardPanelVisible = visible;
    if (visible) {
      this.prepareClipboardHistory();
      // Register the `update` listener + publish the grant state; a granted
      // session also gets an immediate read here.
      this.watchClipboard();
      this.startClipboardPoll();
    } else {
      this.stopClipboardPoll();
    }
  }
  private prepareClipboardHistory(): void { this.loadClipboardHistory().catch(() => {}); }
  private resetClipboardHistory(): void {
    this.clipboardRead++;
    this.clipboardHistoryLoadEpoch++;
    this.clipboardHistoryRetry = 0;
    this.clipboardReadInFlight = false;
    this.clipboardReadQueued = false;
    this.clipboardReadQueuedManual = false;
    this.clipboardSessionGranted = false;
    this.clipboardPendingText = '';
    this.clipboardSuppressNextText = false;
    this.clipboardHistoryRevision++;
    this.clipboardEpoch = -1;
    this.clipboard = new ClipboardHistory();
    this.clipboardLoaded = false;
    this.clipboardLoading = undefined;
    this.cancelClipboardPreview();
    imeStorage.setOrCreate('clipboardHistoryReady', false);
    imeStorage.setOrCreate('clipboardItems', [] as ClipboardEntry[]);
  }
  private canMutateClipboard(): boolean {
    return this.clipboardLoaded && this.cloudSettings !== undefined && this.restrictedGrant() !== null &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
  }
  /** 本地列表操作只需字段/模式门控，不依赖共享 Preferences 是否已装载完成。 */
  private mayManageLocalClipboard(): boolean {
    return this.fullAccess() && this.client !== undefined &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
  }
  private loadClipboardHistory(): Promise<void> {
    if (this.clipboardLoaded || !this.fullAccess() || !this.client || !this.context ||
      imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) return Promise.resolve();
    if (this.clipboardLoading) return this.clipboardLoading;
    const context = this.context;
    const client = this.client;
    const generation = this.generation;
    const modeEpoch = this.modeEpoch;
    const loadEpoch = this.clipboardHistoryLoadEpoch;
    // 只读历史装载不能被编辑队列的 queueEpoch 变化（live actor 启动、手写重置等）
    // 取消：旧实现把装载绑在 restrictedGrant().queueEpoch 上，任何一次队列
    // 重置都会让装载校验失败，clipboardLoaded 永远为 false，于是所有粘贴
    // 操作被 canMutateClipboard() 静默拦死。
    const valid = (): boolean => this.generation === generation && this.client === client &&
      this.context === context && this.fullAccess() && this.modeEpoch === modeEpoch &&
      loadEpoch === this.clipboardHistoryLoadEpoch &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
    const loading: Promise<void> = this.settingsWrites.then(async (): Promise<ClipboardLoadResult> => {
      if (!valid()) return { wire: '[]', epoch: this.clipboardEpoch };
      const cached = this.cloudSettings;
      const settings: preferences.Preferences = cached ? cached : await openImePreferences(context, 'ime_cloud_candidates');
      if (!valid()) return { wire: '[]', epoch: this.clipboardEpoch };
      // G6 epoch probe (same-process guarded by the checks above): a mismatch
      // vs a cache loaded before a main-app clear is detected on the next
      // loadClipboardHistory()/saveClipboard() call.
      const epochRaw = await settings.get(IME_CLIPBOARD_EPOCH_KEY, 0);
      const epoch = typeof epochRaw === 'number' && Number.isFinite(epochRaw) && epochRaw >= 0 ? Math.floor(epochRaw) : 0;
      if (!valid()) return { wire: '[]', epoch };
      const wire = await settings.get(IME_CLIPBOARD_HISTORY_KEY, '[]');
      return { wire: typeof wire === 'string' ? wire : '[]', epoch };
    }).then((loaded: ClipboardLoadResult) => {
      if (!valid()) {
        // 模式/编辑器代次在等待期间变化：有限重试，成功后清空 pending。
        if (this.clipboardHistoryRetry < 3 && !imeStorage.get<boolean>('password')) {
          this.clipboardHistoryRetry++;
          setTimeout(() => { if (!this.clipboardLoaded) this.prepareClipboardHistory(); }, 120);
        }
        return;
      }
      if (!this.clipboard) this.clipboard = new ClipboardHistory();
      this.clipboardHistoryRetry = 0;
      this.clipboardEpoch = loaded.epoch;
      this.clipboard.load(loaded.wire);
      this.clipboardLoaded = true;
      imeStorage.setOrCreate('clipboardHistoryReady', true);
      // 历史装载期间读到的系统剪贴板文本不能丢。
      const pending = this.clipboardPendingText;
      this.clipboardPendingText = '';
      if (pending) this.clipboard.add(pending);
      imeStorage.setOrCreate('clipboardItems', this.clipboard.list());
      // Drop legacy persisted OTP/short-code rows, not just their UI preview.
      if (loaded.wire !== this.clipboard.serialize()) this.saveClipboard();
    }).catch(() => {
      if (valid()) {
        imeStorage.setOrCreate('clipboardStatus', '本地记录读取失败，请重新打开剪贴板重试');
      }
    }).finally(() => { if (this.clipboardLoading === loading) this.clipboardLoading = undefined; });
    this.clipboardLoading = loading;
    return loading;
  }
  private clipboardBoard?: pasteboard.SystemPasteboard;
  private clipboardChanged: () => void = () => { this.refreshClipboard(); };
  private clipboardRead: number = 0;
  private clipboardHistoryRevision: number = 0;
  clipboardHistoryEpoch(): number { return this.clipboardHistoryRevision; }

  /** Single source of capability gating; OpenLessInputMethod calls this on create and change. */
  setSecurityMode(mode: number): void {
    const normalized = ImeSecurityPolicy.normalize(mode);
    const wasFullAccess = this.fullAccess();
    this.modeEpoch++;
    this.securityMode = normalized;
    imeStorage.setOrCreate('securityMode', normalized);
    imeStorage.setOrCreate('fullAccess', ImeSecurityPolicy.isFullAccess(normalized));
    imeStorage.setOrCreate('securityStatus', ImeSecurityPolicy.status(normalized));
    if (!this.fullAccess()) {
      imeStorage.setOrCreate('dictionaryStatus', '公共词库：基础模式不可用');
    } else if (imeStorage.get<boolean>('dictionaryAuto') === false) {
      imeStorage.setOrCreate('dictionaryStatus', '公共词库：已关闭');
    } else {
      imeStorage.setOrCreate('dictionaryStatus', '公共词库：自动更新');
    }
    if (wasFullAccess && !this.fullAccess()) this.applyRestrictedMode();
    else if (!wasFullAccess && this.fullAccess() && imeStorage.get<boolean>('editorVerified') && !imeStorage.get<boolean>('password')) {
      this.watchClipboard();
      if (this.clipboardPanelVisible) {
        this.prepareClipboardHistory();
        this.startClipboardPoll();
        this.refreshClipboard();
      }
    }
  }

  private fullAccess(): boolean {
    return ImeSecurityPolicy.isFullAccess(this.securityMode);
  }

  /** Captures the authority for a restricted edit; null in BASIC/unknown or without a connection. */
  private restrictedGrant(): RestrictedEditGrant | null {
    const client = this.client;
    if (!client || !this.fullAccess()) return null;
    return {
      modeEpoch: this.modeEpoch,
      generation: this.generation,
      queueEpoch: this.queueEpoch,
      client: client,
    };
  }

  /** The grant is still valid only on the same mode epoch, target, session and queue. */
  private grantValid(grant: RestrictedEditGrant): boolean {
    return this.fullAccess() && grant.modeEpoch === this.modeEpoch &&
      grant.generation === this.generation && grant.queueEpoch === this.queueEpoch &&
      grant.client === this.client;
  }

  /** User-triggered restricted action: returns false and explains why. */
  private requireFullAccess(subject: string): boolean {
    if (this.fullAccess()) return true;
    imeStorage.setOrCreate('status', subject + '：基础模式不可用');
    return false;
  }

  private releaseKeySound(): void {
    const sound = this.sound;
    this.sound = undefined;
    if (sound) sound.dispose().catch(() => {});
  }

  private stopClipboardWatch(): void {
    // HM-Fix-2: detaching the listener must NEVER wipe already-loaded
    // history. resetClipboardHistory() here made a single 201 (or a
    // routine detach) empty the whole list and mark it unusable.
    // History is only reset by explicit epoch/cloud invalidation paths.
    this.clearOtpChip();
    this.clearClipboardSuggestions();
    this.stopClipboardPoll();
    try { this.clipboardBoard?.off('update', this.clipboardChanged); } catch (_) {}
    this.clipboardBoard = undefined;
  }
  private stopClipboardPoll(): void {
    if (this.clipboardPollTimer >= 0) {
      clearInterval(this.clipboardPollTimer);
      this.clipboardPollTimer = -1;
    }
  }
  // Lightweight safety net while the clipboard panel is open (audit P0-3):
  // re-reads the system clipboard periodically so copies made in other apps
  // still land in history even if the `update` event is missed (no long-term
  // grant / temp grant exhausted). refreshClipboard() re-checks every gate,
  // so this is inert without FULL access / a granted read.
  private startClipboardPoll(): void {
    if (this.clipboardPollTimer >= 0) return;
    this.clipboardPollTimer = setInterval(() => {
      if (!this.clipboardPanelVisible || !this.fullAccess()) return;
      this.refreshClipboard();
    }, 1500);
  }

  /** FULL -> BASIC: stop every live restricted action without touching user prefs. */
  private applyRestrictedMode(): void {
    clearTimeout(this.cloudTimer);
    this.cloudEpoch++;
    this.cloudChoices = [];
    this.clearPredictionAssociation();
    if (!sameStrings(imeStorage.get<string[]>('candidates') || [], this.localCandidates)) imeStorage.setOrCreate('candidates', this.localCandidates);
    this.stopClipboardWatch();
    this.releaseKeySound();
    // Cancelling releases recorder/ASR resources; it must never start capture.
    this.cancelVoice();
    imeStorage.setOrCreate('clipboardStatus', '基础模式：系统剪贴板不可用');
  }

  attach(context: InputMethodExtensionContext, keyboard: inputMethodEngine.KeyboardController,
    client: inputMethodEngine.InputClient): void {
    if (this.client) this.detach();
    this.generation++;
    this.liveQuarantined=false;this.liveCapable=false;this.liveChecking=false;
    imeStorage.setOrCreate('actorBlocked',false);
    const generation = this.generation;
    this.context = context;
    const storedMode = imeStorage.get<number>('securityMode');
    this.securityMode = storedMode === undefined ? IME_SECURITY_UNKNOWN : ImeSecurityPolicy.normalize(storedMode);
    imeStorage.setOrCreate('securityMode', this.securityMode);
    imeStorage.setOrCreate('fullAccess', this.fullAccess());
    imeStorage.setOrCreate('securityStatus', ImeSecurityPolicy.status(this.securityMode));
    // New editor connection: never carry a previous session's typed tail.
    this.clearPredictionAssociation();
    this.keyboard = keyboard;
    this.client = client;
    this.cloudSettings = undefined;
    imeStorage.setOrCreate('settingsStatus', '');
    this.resetClipboardHistory();
    imeStorage.setOrCreate('clipboardGranted', false);
    imeStorage.setOrCreate('otpSuggestion', '');
    // Resource kill-switch must fail open: a missing/unreadable resource in the
    // extension process used to silently disable clipboard auto-read forever.
    let clipboardAutoRead = true;
    try { clipboardAutoRead = context.resourceManager.getBooleanByName('ime_clipboard_auto_read') !== false; } catch (_) { clipboardAutoRead = true; }
    imeStorage.setOrCreate('clipboardAutoRead', clipboardAutoRead);
    imeStorage.setOrCreate('clipboardStatus', clipboardAutoRead ? '' : '自动读取已关闭；可点击「粘贴」读取本次剪贴板内容');
    imeStorage.setOrCreate('cloudEnabled', false);
    this.fuzzyGroupsLoaded = false;
    this.activeFuzzyGroups = [];
    this.fuzzyAppliedRevision++;
    this.settingsWrites.then(async (): Promise<preferences.Preferences> => {
      // Main App and extension can live in different processes. Drain all old
      // writes before opening the authoritative on-disk settings for this editor.
      if (generation !== this.generation || this.client !== client) throw new Error('editor changed');
      return openImePreferences(context, 'ime_cloud_candidates');
    }).then(async (settings: preferences.Preferences) => {
      if (generation !== this.generation || this.client !== client || this.context !== context) return;
      const enabled = await settings.get('enabled', false);
      const publicUpdates = await settings.get('public_updates', true);
      const toolbar = await settings.get('toolbar_actions', IME_TOOLBAR_DEFAULT.join(','));
      const toolOrder = await settings.get('ime_toolbar_tools', '');
      const font = Number(await settings.get('key_font_size', 22));
      const swipe = await settings.get('swipe_symbols', true);
      const sound = await settings.get('key_sound', false);
      // G7: persistent haptic keys. Absent key_haptic_enabled defaults to on
      // (spec 7.7 / Android key_haptic_enabled default true); a legacy
      // key_haptic_amplitude without a level derives light/medium/strong.
      const hapticEnabled = await settings.get('key_haptic_enabled', true);
      const hapticLevelRaw = await settings.get('key_haptic_level', 'medium');
      const hapticAmplitude = Number(await settings.get('key_haptic_amplitude', 55));
      const hapticLevel = hapticLevelRaw === 'light' || hapticLevelRaw === 'strong' || hapticLevelRaw === 'medium'
        ? String(hapticLevelRaw)
        : (Number.isFinite(hapticAmplitude) && hapticAmplitude <= 40 ? 'light'
          : Number.isFinite(hapticAmplitude) && hapticAmplitude >= 90 ? 'strong' : 'medium');
      const leftHand = await settings.get('actorLeftHand', false);
      const keyboardSurfaceRaw = await settings.get('keyboard_surface', 'pinyin26');
      const mainInputMode = await settings.get('mainInputMode', 'text');
      const letterMode = await settings.get('letterGestureMode', '');
      const numbers = new Map<string, number>([['inkWidth', 3], ['inkColor', 0], ['holdDelay', 350], ['swipeDistance', 26]]);
      for (const key of numbers.keys()) {
        const fallback = numbers.get(key) ?? 0;
        const value = await settings.get(key, fallback);
        numbers.set(key, typeof value === 'number' ? value : fallback);
      }
      const flags = new Map<string, boolean>();
      for(const option of ['inkFade','numberRowEnabled','secondaryPreview','keyPopup','doubleSpace','shiftLock','autoSpaceLetters','autoSpaceDigits','preeditCandidates']) {
        const value=await settings.get(option,['inkFade','numberRowEnabled','secondaryPreview','keyPopup'].includes(option));
        flags.set(option, value === true);
      }
      const size=Number(await settings.get('candidateSize',1));
      const recent=String(await settings.get('kaomojiRecent',''));
      const actorEnabled = await settings.get('actorEnabled', false);
      const speechDraftEnabled = await settings.get('speechDraftEnabled', false);
      const speechHostPreviewEnabled = await settings.get('speechHostPreviewEnabled', false);
      const actorLearning = await settings.get('actorLearning', false);
      const actorPro = await settings.get('actorPro', '{}');
      const fuzzyGroupsRaw = await settings.get('pinyin_fuzzy_groups', '');
      const actorCalibration = await settings.get('actorCalibration', false);
      const actorGlide = await settings.get('actorGlide', false);
      // Personal history is intentionally absent from cold-start settings I/O.
      if (generation === this.generation && this.client === client && this.context === context && !this.cloudSettings) {
        this.cloudSettings = settings;
        imeStorage.setOrCreate('actorLeftHand', leftHand === true);
        imeStorage.setOrCreate('keyboardSurface', keyboardSurfaceRaw === 'pinyin9' || keyboardSurfaceRaw === 'stroke' ? keyboardSurfaceRaw as string : 'pinyin26');
        imeStorage.setOrCreate('mainInputMode', mainInputMode === 'voice' ? 'voice' : 'text');
        numbers.forEach((value: number, key: string) => imeStorage.setOrCreate(key, value));
        flags.forEach((value: boolean, key: string) => imeStorage.setOrCreate(key, value));
        imeStorage.setOrCreate('candidateSize', Number.isInteger(size) && size >= 0 && size <= 2 ? size : 1);
        imeStorage.setOrCreate('kaomojiRecent', recent.split('\n').filter((s: string) => s.length > 0 && s.length <= 128).slice(0, 48));
        if (this.clipboardPanelVisible) this.prepareClipboardHistory();
        this.refreshClipboard();
        imeStorage.setOrCreate('keyFontSize', [20, 22, 24, 26].includes(font) ? font : 22);
        imeStorage.setOrCreate('swipeSymbols', swipe !== false);
        imeStorage.setOrCreate('keySound', sound === true);
        imeStorage.setOrCreate('keyHapticEnabled', hapticEnabled === true);
        imeStorage.setOrCreate('keyHapticLevel', hapticLevel);
        imeStorage.setOrCreate('imeHaptic', hapticEnabled === true);
        this.prewarmKeySound();
        if (typeof toolbar === 'string') {
          // Migrate Android's legacy default selection (layout/emoji/clipboard/settings)
          // to the four header entries this build ships with, while keeping real
          // user edits and any unknown id intact.
          const legacy = toolbar.split(',').map((item: string) => item === 'emoji' ? 'kaomoji' :
            item === 'camera' ? 'photo' : item === 'layout' || item === 'inputMethods' ? 'modes' :
              item === 'voice' || item === 'hidden' ? 'clipboard' : item)
            // QA: modes/system 已下线为顶栏槽位（imeToolbarActionKnown 目录里仍留条目
            // 供工具页/旧引用，但不应再渲染为顶栏图标）。老存档里残留的这两项在加载时
            // 无条件过滤为空槽占位（保持槽位数与空槽渲染语义），防止残留图标。
            .map((item: string) => item === 'modes' || item === 'system' ? '' : item);
          // legacy[0] was already mapped layout -> modes above, so the dead
          // 'layout' check never fired and users who kept Android's default
          // four slots kept modes/kaomoji/clipboard/settings instead of the
          // Harmony default. Compare the mapped ids.
          const actions = legacy.length === IME_TOOLBAR_SLOTS && legacy[0] === 'modes' &&
            legacy[1] === 'kaomoji' && legacy[2] === 'clipboard' && legacy[3] === 'settings'
            ? IME_TOOLBAR_DEFAULT.slice() : legacy;
          if (actions.length === IME_TOOLBAR_SLOTS && actions.every((action: string) => this.toolbarActionAllowed(action))) {
            imeStorage.setOrCreate('toolbarActions', actions);
          } else if (actions.length > 0 && actions.length < IME_TOOLBAR_SLOTS &&
            actions.every((action: string) => action === '' || this.toolbarActionAllowed(action))) {
            // 编辑器删槽后 <4 项的合法状态（安卓空槽常驻）：保留原样（含空串
            // 占位），头部空槽由 slotAt='' 跳过渲染，与少于 4 的草稿一致。
            imeStorage.setOrCreate('toolbarActions', actions);
          } else {
            imeStorage.setOrCreate('toolbarActions', IME_TOOLBAR_DEFAULT.slice());
          }
        }
        if (typeof toolOrder === 'string' && toolOrder.length > 0) {
          // Keep only known tools; unknown ids from an older build are dropped
          // instead of being rendered as an empty tile.
          const stored = toolOrder.split(',').filter((id: string) => imeToolKnown(id));
          if (stored.length > 0) imeStorage.setOrCreate('imeTools', stored);
        }
        imeStorage.setOrCreate('actorEnabled',actorEnabled===true);
        imeStorage.setOrCreate('speechDraftEnabled',speechDraftEnabled===true);
        imeStorage.setOrCreate('speechHostPreviewEnabled',speechHostPreviewEnabled===true);
        imeStorage.setOrCreate('actorLearning',actorLearning===true);
        imeStorage.setOrCreate('actorPro',typeof actorPro==='string'?actorPro:'{}');
        // Fuzzy groups: the dedicated key wins; absent it, derive from
        // the legacy experimental mask so pre-existing per-bit choices
        // keep working on the main path. The legacy mask is remembered
        // for the prepareRime race below.
        {
          let legacyMask: number | undefined = undefined;
          try {
            const parsed: LiveProConfig = typeof actorPro === 'string' ? (JSON.parse(actorPro) as LiveProConfig) : ({ } as LiveProConfig);
            if (parsed && typeof parsed.fuzzy === 'number') legacyMask = normalizeFuzzyMask(parsed.fuzzy);
          } catch (_) {}
          this.fuzzyLegacyMask = legacyMask;
          const stored = typeof fuzzyGroupsRaw === 'string' ? parseFuzzyGroups(fuzzyGroupsRaw) : [];
          this.activeFuzzyGroups = typeof fuzzyGroupsRaw === 'string' && fuzzyGroupsRaw.length > 0
            ? stored : (legacyMask !== undefined ? fuzzyGroupsFromMask(legacyMask) : []);
          this.fuzzyGroupsLoaded = true;
          if (this.rimeSession) this.applyFuzzyOnQueue(generation, this.queueEpoch);
        }
        imeStorage.setOrCreate('actorCalibration',actorCalibration===true);
        const mode=typeof letterMode==='string'&&['NormalTap','Glide','OverlayHandwriting','SwipeCursor'].includes(letterMode)?letterMode:(actorGlide===true?'Glide':'NormalTap');
        imeStorage.setOrCreate('letterGestureMode',mode);imeStorage.setOrCreate('actorGlide',mode==='Glide');
        imeStorage.setOrCreate('cloudEnabled', enabled === true);
        this.maybeStartLive();
        imeStorage.setOrCreate('dictionaryAuto', publicUpdates === true);
        if (imeStorage.get<boolean>('rimeReady')) this.checkPublicDictionary(false);
      }
    }).catch(() => {
      if (generation === this.generation && this.client === client) {
        console.warn('[OpenLess IME] preference snapshot failed');
        imeStorage.setOrCreate('settingsStatus', '设置读取失败，请重新聚焦后重试');
      }
    });
    this.action = inputMethodEngine.ENTER_KEY_TYPE_UNSPECIFIED;
    this.resetObservation();
    this.compatibilityEditor = false;
    this.plainBundle = '';
    imeStorage.setOrCreate('connected', true);
    imeStorage.setOrCreate('status', '可输入');
    imeStorage.setOrCreate('enterLabel', '换行');
    imeStorage.setOrCreate('rimeReady', false);
    imeStorage.setOrCreate('rimeStarting', false);
    // Before editor classification only allow the password-safe direct path.
    imeStorage.setOrCreate('chinese', false);
    imeStorage.setOrCreate('password', true);
    imeStorage.setOrCreate('editorVerified', false);
    this.resetCandidates();
    this.readAttributes(client).then((attribute: inputMethodEngine.EditorAttribute) => {
      if (this.client !== client || generation !== this.generation) return;
      const password = [inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
        inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD].includes(attribute.inputPattern);
      imeStorage.setOrCreate('chinese', !password);
      imeStorage.setOrCreate('password', password);
      imeStorage.setOrCreate('editorVerified', true);
      if (!password) {
        this.watchClipboard();
        // Authorized-only silent contact-name sync into the shared vocab
        // pack. Never requests permission; never uploads (ContactsVocabSync).
        maybeSyncContactsVocabulary(context);
        if (this.clipboardPanelVisible) this.prepareClipboardHistory();
      }
      this.compatibilityEditor = !attribute.bundleName || attribute.bundleName === 'com.droi.tong';
      if (!this.compatibilityEditor && attribute.inputPattern === inputMethodEngine.PATTERN_TEXT) {
        this.plainBundle = attribute.bundleName || '';
      }
      console.info('[OpenLess IME] editor transport=async-observed' +
        ' bundle=' + (attribute.bundleName || 'unknown'));
      if (!password) this.prepareRime(context, generation, true);
      this.maybeStartLive();
      this.action = attribute.enterKeyType;
      let label = '换行';
      if (this.action === inputMethodEngine.ENTER_KEY_TYPE_SEND) label = '发送';
      else if (this.action === inputMethodEngine.ENTER_KEY_TYPE_SEARCH) label = '搜索';
      else if (this.action === inputMethodEngine.ENTER_KEY_TYPE_DONE) label = '完成';
      else if (this.action === inputMethodEngine.ENTER_KEY_TYPE_NEXT) label = '下一项';
      else if (this.action === inputMethodEngine.ENTER_KEY_TYPE_GO) label = '前往';
      imeStorage.setOrCreate('enterLabel', label);
    }).catch((error: BusinessError) => {
      if (this.client !== client || generation !== this.generation) return;
      console.warn('[OpenLess IME] editor attributes unavailable code=' + error.code);
      // 焦点未稳/属性首读超时(12800003 或 1200ms 竞速超时)只说明编辑器尚未
      // 就绪,不能据此永久放行到 editorVerified=false —— 那会让剪贴板、
      // 语音等已获焦会话的用户功能整程被静默拦截,表现为"读取失效"。
      // 保持 password=true 的安全默认(不读不写),短暂重试取属性;拿到后
      // 仍统一走上面的 verified 分支(密码框照样保持 password=true)。
      imeStorage.setOrCreate('password', true);
      imeStorage.setOrCreate('editorVerified', false);
      this.retryEditorAttributes(client, generation, 0);
      this.prepareRime(context, generation, false);
    });
  }

  /** 属性首读超时/未获焦后的有界重试:焦点落稳后把 editorVerified 补上。 */
  private retryEditorAttributes(client: inputMethodEngine.InputClient, generation: number, attempt: number): void {
    if (this.client !== client || generation !== this.generation) return;
    this.readAttributes(client).then((attribute: inputMethodEngine.EditorAttribute) => {
      if (this.client !== client || generation !== this.generation) return;
      const password = [inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
        inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD].includes(attribute.inputPattern);
      imeStorage.setOrCreate('chinese', !password);
      imeStorage.setOrCreate('password', password);
      imeStorage.setOrCreate('editorVerified', true);
      if (!password) {
        this.watchClipboard();
        if (this.clipboardPanelVisible) this.prepareClipboardHistory();
      }
      this.compatibilityEditor = !attribute.bundleName || attribute.bundleName === 'com.droi.tong';
      if (!this.compatibilityEditor && attribute.inputPattern === inputMethodEngine.PATTERN_TEXT) {
        this.plainBundle = attribute.bundleName || '';
      }
    }).catch(() => {
      if (this.client !== client || generation !== this.generation) return;
      // 同步版 getEditorAttributeSync(since 10, SDK @ohos.inputMethodEngine)
      // 可在聚焦后直接拿到,作为异步 IPC 超时后的最后一次兜底。
      if (attempt >= 2) {
        try {
          const attribute = client.getEditorAttributeSync();
          const password = [inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
            inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD].includes(attribute.inputPattern);
          imeStorage.setOrCreate('chinese', !password);
          imeStorage.setOrCreate('password', password);
          imeStorage.setOrCreate('editorVerified', true);
          if (!password) {
            this.watchClipboard();
            if (this.clipboardPanelVisible) this.prepareClipboardHistory();
          }
          return;
        } catch (_) { /* 保持未核实状态,等下次聚焦 attach */ }
        return;
      }
      setTimeout(() => this.retryEditorAttributes(client, generation, attempt + 1), 250);
    });
  }

  private async readAttributes(client: inputMethodEngine.InputClient): Promise<inputMethodEngine.EditorAttribute> {
    let timer: number = -1;
    const deadline = new Promise<inputMethodEngine.EditorAttribute>((_resolve, reject) => {
      timer = setTimeout(() => { reject(new Error('editor attributes timeout')); }, 1200);
    });
    try {
      return await Promise.race([Promise.resolve().then(() => client.getEditorAttribute()), deadline]);
    } finally { clearTimeout(timer); }
  }

  private prepareRime(context: InputMethodExtensionContext, generation: number, learning: boolean): void {
    // Ordinary keys use this same bounded FIFO, behind session creation.
    imeStorage.setOrCreate('rimeStarting', true);
    const epoch = this.queueEpoch;
    this.queue = this.queue.then(async (): Promise<void> => {
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      await initializeRime(context.filesDir, context.resourceManager, 'rime-user', context.cacheDir);
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      // Apply the persisted fuzzy patch before minting the session so
      // `select_schema` deploys it. A session created before the
      // settings snapshot landed applies the legacy-mask groups (or
      // skips when nothing is known) rather than clearing the patch.
      if (this.fuzzyGroupsLoaded) {
        scheduleApplyFuzzyPinyin(context.filesDir, this.activeFuzzyGroups.slice());
      } else if (this.fuzzyLegacyMask !== undefined) {
        scheduleApplyFuzzyPinyin(context.filesDir, fuzzyGroupsFromMask(this.fuzzyLegacyMask));
      }
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      const state = await rimeRequest('create', '', learning ? 'learning' : 'private');
      if (generation !== this.generation || epoch !== this.queueEpoch) { await rimeRequest('destroy', state.session); return; }
      this.rimeSession = state.session;
      imeStorage.setOrCreate('rimeReady', true);
      this.publish(state);
      console.info('[OpenLess IME] editor ready learning=' + learning);
      if (this.fullAccess()) this.checkPublicDictionary(false);
    }).catch(() => { if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('status', '中文引擎加载失败，可切换英文'); })
      .finally(() => {
        if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('rimeStarting', false);
      });
  }

  detach(): void {
    // jpreview: inputStop/切编辑器时先尝试清空本编辑器预览区再丢弃所有者（路径①）；
    // 此后新编辑器必然新建所有者，绝不复用旧区间（防跨编辑器误写）。
    if (this.voiceHostPreview?.isTouched()) this.voiceHostPreview.clearPreview();
    this.voiceHostPreview = undefined;
    this.clearPinyinHostPreview();
    // Drop only the legacy same-object pin. 282: the durable ticket
    // (fingerprint) deliberately SURVIVES detach — a camera round-trip
    // detaches/re-attaches the same editor, and the fingerprint is what
    // re-authorizes the held commit on return. A genuinely different
    // editor fails the fingerprint and falls back to clipboard.
    this.photoEditorGeneration = -1;
    this.photoEditorClient = undefined;
    this.photoEditorBundle = '';
    this.photoEditorWindow = -1;
    this.photoEditorPattern = -1;
    // [cfix] Invalidate any in-flight capture watch / refresh sequence and
    // clear the busy latch on detach. Without the bump, the old watcher and
    // an in-flight refresh keep running under the same sequence into the
    // NEXT editor (photoBusy stays latched, refreshPhotoResult then no-ops
    // forever via its photoBusy guard). The durable ticket above survives;
    // only the transient watcher/busy are dropped. Capturing phase is kept
    // so the camera return path can still ingest; busy must not.
    this.photoSequence++;
    imeStorage.setOrCreate('photoBusy', false);
    this.releaseKeySound();
    this.stopLive();
    this.stopClipboardWatch();
    this.clipboardSessionGranted = false;
    this.clipboardReadQueuedManual = false;
    this.clipboardRead++;
    this.clipboardReadInFlight = false;
    this.clipboardReadQueued = false;
    this.clipboardPendingText = '';
    this.clipboardSuppressNextText = false;
    this.cloudSettings = undefined;
    this.actorSettingsPending = false;
    this.settingKeysInFlight.clear();
    clearTimeout(this.feedbackTimer);
    imeStorage.setOrCreate('symbolFeedback', '');
    this.cancelVoice();
    this.resetObservation();
    this.generation++;
    this.client = undefined;
    this.keyboard = undefined;
    this.context = undefined;
    const session = this.rimeSession;
    this.rimeSession = '';
    this.queueEpoch++;
    this.writeId++;
    this.queue = Promise.resolve();
    imeStorage.setOrCreate('writeInFlight', false);
    if (session) rimeRequest('destroy', session).catch(() => {});
    this.resetCandidates();
    imeStorage.setOrCreate('connected', false);
    imeStorage.setOrCreate('editorVerified', false);
    imeStorage.setOrCreate('status', '等待输入框');
  }

  private perform(kind: string,
    operation: (client: inputMethodEngine.InputClient) => Promise<boolean>,
    grant?: RestrictedEditGrant): void {
    if(this.live||this.liveQuarantined){imeStorage.setOrCreate('status','请先完成事务输入');return;}
    const client = this.client;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    if (!client) return;
    if (grant && !this.grantValid(grant)) return;
    if (!this.reserveEdit()) return;
    const task = this.queue.then(async (): Promise<void> => {
      if (this.live || this.liveQuarantined || this.client !== client || this.generation !== generation || epoch !== this.queueEpoch) return;
      // A restricted edit must not run once its authority is gone.
      if (grant && !this.grantValid(grant)) return;
      try {
        const ok = await operation(client);
        console.info('[OpenLess IME] ' + kind + ' result=' + ok);
        if (this.client === client && this.generation === generation && epoch === this.queueEpoch &&
          (!grant || this.grantValid(grant))) {
          if (!ok && imeStorage.get<boolean>('pendingCommit')) imeStorage.setOrCreate('commitNeedsConfirmation', true);
          imeStorage.setOrCreate('status', ok ? '可输入' : '输入未成功，请重新选择输入框');
        }
      } catch (error) {
        if (this.client === client && this.generation === generation && epoch === this.queueEpoch &&
          (!grant || this.grantValid(grant))) {
          if (imeStorage.get<boolean>('pendingCommit')) imeStorage.setOrCreate('commitNeedsConfirmation', true);
          imeStorage.setOrCreate('status', '输入未成功，请重新选择输入框');
        }
        console.error('[OpenLess IME] ' + kind + ' failed code=' + (error as BusinessError).code);
      }
    });
    this.queue = task.catch(() => {}).finally(() => { this.pendingEdits--; });
  }

  private editorCommand(kind: string, operation: (client: inputMethodEngine.InputClient) => Promise<void>, requiresFull: boolean = false): void {
    if (!this.client || !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    if (imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation')) {
      imeStorage.setOrCreate('status', '请先确认待写入的候选词');
      return;
    }
    if (requiresFull && !this.requireFullAccess(kind)) return;
    this.perform(kind, async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      await operation(client);
      return true;
    });
  }

  moveCursor(direction: number): void {
    if (direction < 1 || direction > 4) return;
    this.editorCommand('移动光标', (client: inputMethodEngine.InputClient) => client.moveCursor(direction));
  }

  selectByMovement(direction: number): void {
    if (direction < 1 || direction > 4) return;
    this.editorCommand('扩展选区', (client: inputMethodEngine.InputClient) =>
      client.selectByMovement({ direction: direction }));
  }

  selectAll(): void {
    this.editorCommand('全选', (client: inputMethodEngine.InputClient) =>
      client.sendExtendAction(0 as inputMethodEngine.ExtendAction));
  }

  copySelection(): void {
    this.editorCommand('复制选区', (client: inputMethodEngine.InputClient) =>
      client.sendExtendAction(4 as inputMethodEngine.ExtendAction), true);
  }

  cutSelection(): void {
    this.editorCommand('剪切选区', (client: inputMethodEngine.InputClient) =>
      client.sendExtendAction(3 as inputMethodEngine.ExtendAction), true);
  }

  pasteSelection(): void {
    this.editorCommand('粘贴选区', (client: inputMethodEngine.InputClient) =>
      client.sendExtendAction(5 as inputMethodEngine.ExtendAction), true);
  }

  private resetObservation(): void {
    this.observedText = undefined;
    this.selectionBegin = -1;
    this.selectionEnd = -1;
    this.expectedText = undefined;
    this.confirmWrite = undefined;
  }

  observeSelection(begin: number, end: number): void {
    if (!this.client || (imeStorage.get<boolean>('editorVerified') && imeStorage.get<boolean>('password'))) return;
    // Position metadata may arrive before attributes; retain it but never read text or admit
    // a live actor until the Normal-field verification below has completed.
    let lo = Math.min(begin, end);
    let hi = Math.max(begin, end);
    const pinyinOwner = this.pinyinHostPreview;
    if (pinyinOwner !== undefined) {
      if (pinyinOwner.isTouched()) {
        if (pinyinOwner.echoSelection(lo, hi)) {
          // Host selection echo of the preview (cursor at preview end) is not a
          // user caret move: keep the logical session caret at the insert anchor.
          const anchor = pinyinOwner.anchor();
          if (this.selectionBegin !== anchor || this.selectionEnd !== anchor) {
            this.selectionBegin = anchor;
            this.selectionEnd = anchor;
          }
          return;
        }
        const mapped = pinyinOwner.externalSelection(lo, hi);
        if (mapped === undefined) return;
        lo = Math.min(mapped[0], mapped[1]);
        hi = Math.max(mapped[0], mapped[1]);
        this.setPinyinHostPreviewFlag(false);
      } else if (pinyinOwner.isStaleCursor(lo, hi)) {
        return;
      }
    }
    // jpreview: 宿主选区回声（与自维护光标一致）不触发语音目标失效。
    const hostEcho = this.voiceHostPreview?.isTouched() === true &&
      this.voiceHostPreview?.matchesCursor(lo, hi) === true;
    if (!hostEcho && (this.selectionBegin !== lo || this.selectionEnd !== hi)) this.invalidateVoiceTarget();
    this.selectionBegin = lo;
    this.selectionEnd = hi;
    if (!imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    if(this.livePort?.observeMetadata(this.selectionBegin,this.selectionEnd))this.live?.observe();
    this.observeLive();this.maybeStartLive();
    if (!imeStorage.get<boolean>('chinese') && !this.live) this.resyncEnglishWord();
  }

  observeText(text: string): void {
    if (!this.client || !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    if (this.expectedText !== undefined && text === this.expectedText) this.confirmWrite?.();
    const pinyinOwner = this.pinyinHostPreview;
    if (pinyinOwner !== undefined) {
      const expected = this.expectedText !== undefined && text === this.expectedText;
      // A late echo of the cleared preview shape must not overwrite the real
      // document (unless it is also the expected commit result).
      if (pinyinOwner.isStaleText(text) && !expected) return;
      const logical = pinyinOwner.echoText(text);
      if (logical !== undefined) {
        // Preview composing text is visible in host readback: keep our logical
        // document free of the raw pinyin so commit baselines/voice stay right.
        if (this.observedText !== logical) this.observedText = logical.length <= 4096 ? logical : undefined;
        return;
      }
      if (pinyinOwner.isTouched()) {
        // Host readback still matches the current preview -> a lagging echo
        // from an earlier preview shape, not an external edit.
        if (pinyinOwner.hasOwnedShape()) return;
        // External document edit while preview shown: drop ownership, keep text.
        pinyinOwner.abandon();
        this.setPinyinHostPreviewFlag(false);
      }
    }
    // jpreview: 文本回声（与自维护文档形态一致）不触发语音目标失效；
    // 真正的外部编辑仍走 invalidateVoiceTarget 的路径①清空/丢失标记。
    const hostEcho = this.voiceHostPreview?.isTouched() === true &&
      this.voiceHostPreview?.matchesDocument(text) === true;
    if (!hostEcho && this.observedText !== text) this.invalidateVoiceTarget();
    this.observedText = text.length <= 4096 ? text : undefined;
    if(this.livePort?.observeMetadata(this.selectionBegin,this.selectionEnd,this.observedText))this.live?.observe();
    this.observeLive();this.maybeStartLive();
    if (!imeStorage.get<boolean>('chinese') && !this.live) this.resyncEnglishWord();
  }
  private observeLive():void{const port=this.livePort;if(!port||port.writing)return;try{const old=JSON.stringify(port.last?.state);const next=JSON.stringify(port.readNow()?.state);if(old!==next)this.live?.observe();}catch(_){this.live?.observe();}}

  private async writeText(client: inputMethodEngine.InputClient, text: string,
    grant?: RestrictedEditGrant): Promise<boolean> {
    if (grant && !this.grantValid(grant)) return false;
    if(this.live||this.liveQuarantined)throw new Error('事务输入尚未移交，未重复写入');
    if (this.compatibilityEditor &&
      imeStorage.get<boolean>('editorVerified') && !imeStorage.get<boolean>('password')) {
      // Advancing Rime means the commit was dispatched, not that the host
      // acknowledged it. A missing bridge reply must not lock composition.
      // Dispatch once and never replay a late or failed operation.
      if (grant && !this.grantValid(grant)) return false;
      this.observeDispatched(client, client.insertText(text), 'write');
      console.info('[OpenLess IME] compatibility write dispatched without acknowledgement');
      return true;
    }
    const writeId = ++this.writeId;
    const baseline = this.observedText;
    const begin = this.selectionBegin;
    const end = this.selectionEnd;
    this.expectedText = baseline !== undefined && begin >= 0 && end <= baseline.length ?
      baseline.slice(0, begin) + text + baseline.slice(end) : undefined;
    if (this.expectedText === baseline) this.expectedText = undefined;
    console.info('[OpenLess IME] write observation available=' + (this.expectedText !== undefined));
    let timer: number = -1;
    const observed = new Promise<boolean>((resolve) => { this.confirmWrite = () => resolve(true); });
    const deadline = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), 800); });
    imeStorage.setOrCreate('writeInFlight', true);
    try {
      // Send once. The bridge may apply the edit without returning its IPC
      // acknowledgement. Exact text notifications can independently confirm it.
      const sent = Promise.resolve().then(() => {
        // Final microtask recheck: revocation between capture and dispatch must
        // prevent the clipboard payload from reaching the editor at all.
        if (grant && !this.grantValid(grant)) return null;
        return client.insertText(text);
      }).then((dispatch: boolean | null) => {
        if (dispatch === null) return false;
        if (dispatch) return true;
        return observed;
      }).catch(() => observed);
      const ok = await Promise.race([sent, observed, deadline]);
      console.info('[OpenLess IME] write transport=async-observed result=' + ok);
      if (!ok && writeId === this.writeId && imeStorage.get<boolean>('pendingCommit')) {
        imeStorage.setOrCreate('commitNeedsConfirmation', true);
      }
      return ok;
    } catch (error) {
      console.error('[OpenLess IME] write transport=async-observed' +
        ' failed code=' + (error as BusinessError).code);
      throw new Error('文字提交未确认；若已出现在输入框，请点“已写入”');
    } finally {
      clearTimeout(timer);
      if (writeId === this.writeId) {
        this.expectedText = undefined;
        this.confirmWrite = undefined;
        imeStorage.setOrCreate('writeInFlight', false);
      }
    }
  }

  private async deleteText(client: inputMethodEngine.InputClient, valid: () => boolean = (): boolean => true): Promise<boolean> {
    if(this.live||this.liveQuarantined||!valid())return false;
    if (this.compatibilityEditor && imeStorage.get<boolean>('editorVerified') &&
      !imeStorage.get<boolean>('password')) {
      this.observeDispatched(client, client.deleteForward(1), 'delete');
      return true;
    }
    let timer: number = -1;
    const deadline = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), 800); });
    try { return await Promise.race([Promise.resolve().then(() => valid() ? client.deleteForward(1) : false), deadline]); }
    finally { clearTimeout(timer); }
  }

  private observeDispatched(client: inputMethodEngine.InputClient, operation: Promise<boolean>, kind: string): void {
    const generation = this.generation;
    const epoch = this.queueEpoch;
    operation.then((ok: boolean) => {
      if (!ok && this.client === client && generation === this.generation && epoch === this.queueEpoch) {
        imeStorage.setOrCreate('status', '兼容编辑框未确认操作，请检查输入框');
      }
    }).catch((error: BusinessError) => {
      console.warn('[OpenLess IME] compatibility ' + kind + ' reply unavailable code=' + error.code);
      if (error.code !== 12800003 && this.client === client && generation === this.generation && epoch === this.queueEpoch) {
        imeStorage.setOrCreate('status', '兼容编辑框操作失败，请检查输入框');
      }
    });
  }

  private async sendAction(client: inputMethodEngine.InputClient, action: number): Promise<boolean> {
    if(this.live||this.liveQuarantined)return false;
    if (this.compatibilityEditor && imeStorage.get<boolean>('editorVerified') &&
      !imeStorage.get<boolean>('password')) {
      this.observeDispatched(client, client.sendKeyFunction(action), 'action');
      return true;
    }
    return client.sendKeyFunction(action);
  }

  /**
   * Clipboard payloads are opaque literal data, never pinyin keys. Chinese
   * input first settles its existing typed composition, while the clipboard
   * payload stays outside Rime and needs the original grant at dispatch.
   */
  private insertRestrictedClipboard(text: string, grant: RestrictedEditGrant): void {
    if (!text || !this.grantValid(grant)) return;
    if (this.liveQuarantined) { imeStorage.setOrCreate('status', '请先完成事务输入'); return; }
    if (this.live) {
      if (this.liveQuarantined || this.live.hasDraft()) { imeStorage.setOrCreate('status', '请先确认或取消当前草稿，再粘贴'); return; }
      // The active actor remains the sole writer; explicit literal insertion
      // neither feeds the decoder nor falls back to the legacy host writer.
      this.playKeySound('selection');
      this.live.insertLiteral(text);
      return;
    }
    this.playKeySound();
    if (imeStorage.get<boolean>('chinese') && this.rimeSession) {
      // Preserve the normal Chinese order: confirm the current typed
      // composition, write that commit, then insert the clipboard payload as a
      // literal. Single ASCII letters also stay literal (never a pinyin key).
      // The bridge confirm ignores its argument, so the payload never enters
      // the engine and cannot be revived by a later ordinary space.
      this.rimeOperation('literal', text, false, grant);
      return;
    }
    // Chinese engine not ready (or English mode): literal clipboard payloads
    // must still paste directly instead of dying with 「中文引擎未就绪」.
    this.perform('clipboard insert',
      (client: inputMethodEngine.InputClient) => this.writeText(client, text, grant), grant);
  }

  insertDecimal(): void {
    if (this.liveQuarantined) return;
    if (!this.live) { this.insert('.'); return; }
    this.playKeySound();
    this.live.input('.', true);
  }

  insert(text: string): void {
    this.playKeySound();
    if(this.liveQuarantined)return;
    if(this.live){this.live.input(text);return;}
    this.maybeStartLive();
    // HM-Fix-1: a lowercase letter must always enter the Rime `key` path in
    // Chinese mode — including the very first letter, when `this.encoding`
    // is still empty. The previous `&& this.encoding` guard sent that first
    // letter down to `rimeOperation('literal', …)` below, whose `confirm`
    // op on an empty composition commits the raw letter: Chinese mode
    // printed English verbatim and never showed candidates. Only the
    // apostrophe keeps the encoding gate: a leading ' has nothing to
    // separate yet and must not open a composition.
    if (imeStorage.get<boolean>('chinese') && /^[a-z']$/i.test(text) && (this.encoding || /^[a-z]$/i.test(text))) {
      const cursor = this.preeditCursor();
      if (cursor >= 0 && cursor < Array.from(this.encoding).length) {
        this.insertAtPreeditCursor(text);
        return;
      }
      if (text === "'") { this.rimeOperation('literal', text); return; }
      this.rimeOperation('key', text.toLowerCase().charCodeAt(0).toString());
      return;
    }
    if (imeStorage.get<boolean>('chinese')) {
      // HM-T3 (1): a digit pressed mid-composition stays in the current
      // pinyin/candidate state (shown verbatim in the preedit) and waits for
      // the user's candidate choice instead of confirming 首候选+数字 at once.
      if (/^[0-9]$/.test(text) && this.hasComposition()) { this.appendCompositionDigit(text); return; }
      // HM-T3 (2): with no active composition, punctuation/literals go straight
      // to the editor; never route them through Rime's `confirm` op (which
      // would open/retain a composition/candidate state).
      if (!this.hasComposition()) {
        if (text.length) this.perform('insert', (client: inputMethodEngine.InputClient) => this.writeText(client, text));
        return;
      }
      this.rimeOperation('literal', text);
      return;
    }
    if (text.length) {
      if (/^[a-zA-Z]$/.test(text) && !this.encoding) {
        // English letters commit immediately via writeText; track the typed
        // word synchronously so predictions stay in step with the editor.
        this.englishWord += text;
        const predicted = this.predictedEnglish(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      } else if (text === "'") {
        // An apostrophe joins the word (don't → dont's tail): keep it tracked
        // so candidates stay in sync instead of pointing at a stale prefix.
        this.englishWord += text;
        const predicted = this.predictedEnglish(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      } else {
        this.clearEnglishWord();
      }
      this.perform('insert', (client: inputMethodEngine.InputClient) => this.writeText(client, text));
    }
  }

  // Android RimePrediction/RimePinyinController parity: association is a
  // personalized-learning surface. It needs FULL security mode (BASIC has
  // no network/data capability, see SDK getSecurityMode @since 11), a
  // verified editor, and no password input pattern. Anything else fails
  // closed and wipes any tail captured earlier in this session.
  private associationAllowed(): boolean {
    return this.fullAccess() && imeStorage.get<boolean>('editorVerified') === true &&
      !imeStorage.get<boolean>('password') && !this.live && !this.liveQuarantined;
  }

  private clearPredictionAssociation(): void {
    this.predictionEpoch++;
    this.predictionContext = '';
    this.predictionRows = [];
    if ((imeStorage.get<string[]>('predictionRows') || []).length) imeStorage.setOrCreate('predictionRows', [] as string[]);
    if ((imeStorage.get<string[]>('candidates') || []).length && !this.encoding) imeStorage.setOrCreate('candidates', [] as string[]);
  }

  private recordCommittedAssociation(text: string): void {
    if (!this.associationAllowed()) { this.clearPredictionAssociation(); return; }
    const han = Array.from(text).filter((ch: string): boolean => {
      const code = ch.charCodeAt(0);
      return code >= 0x4e00 && code <= 0x9fff;
    });
    // Non-Han commits end the association chain like Android (last char
    // must be Han for next-word suggestions to fire).
    if (!han.length || han.length !== Array.from(text).length) { this.predictionContext = ''; return; }
    const merged = Array.from(this.predictionContext + text);
    this.predictionContext = merged.slice(Math.max(0, merged.length - 8)).join('');
  }

  // Query the native predict op (same op the live decoder uses) for the
  // bounded tail and present via the existing candidate storage only.
  // Never touches the candidate container component. Epoch + context are
  // rechecked after the await so a stale reply can never overwrite a
  // newer composition.
  private async refreshPredictionAssociation(): Promise<void> {
    if (!this.associationAllowed() || !this.predictionContext || this.encoding) return;
    const epoch = ++this.predictionEpoch;
    const context = this.predictionContext;
    const generation = this.generation;
    try {
      const state: RimeState = await rimeRequest('predict', '', context);
      if (epoch !== this.predictionEpoch || context !== this.predictionContext ||
        generation !== this.generation || this.encoding || !this.associationAllowed()) return;
      const rows: string[] = (state.candidates || []).filter((text: string): boolean =>
        text.length > 0 && Array.from(text).every((ch: string): boolean => {
          const code = ch.charCodeAt(0);
          return code >= 0x4e00 && code <= 0x9fff;
        })).slice(0, 6);
      this.predictionRows = rows;
      if (!sameStrings(imeStorage.get<string[]>('predictionRows') || [], rows)) imeStorage.setOrCreate('predictionRows', rows);
      if (rows.length && !this.encoding && !this.live) imeStorage.setOrCreate('candidates', rows);
    } catch (_) {
      if (epoch === this.predictionEpoch) { this.predictionRows = []; }
    }
  }

  private choosePredictionRow(text: string): boolean {
    if (!this.predictionRows.includes(text) || !this.associationAllowed() || this.encoding || this.live) return false;
    this.recordCommittedAssociation(text);
    this.predictionRows = [];
    if ((imeStorage.get<string[]>('predictionRows') || []).length) imeStorage.setOrCreate('predictionRows', [] as string[]);
    if (!sameStrings(imeStorage.get<string[]>('candidates') || [], [])) imeStorage.setOrCreate('candidates', [] as string[]);
    const client = this.client;
    if (!client) return false;
    this.perform('prediction insert', (c: inputMethodEngine.InputClient): Promise<boolean> => this.writeText(c, text));
    this.refreshPredictionAssociation();
    return true;
  }

  private englishSuggestionsAllowed(): boolean {
    // Android updateEnglishCandidates gates on personalizedLearningAllowed()
    // (non-password, learning allowed). Harmony editorVerified is the
    // Normal-field verification; password editors never get completions.
    return imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
  }

  private predictedEnglish(word: string): string[] {
    return this.englishSuggestionsAllowed() ? englishPredictions(word) : [];
  }

  private clearEnglishWord(): void {
    this.englishWord = '';
    if (this.englishCandidates.length) this.englishCandidates = [];
    const current = imeStorage.get<string[]>('englishCandidates') || [];
    if (current.length) imeStorage.setOrCreate('englishCandidates', [] as string[]);
  }

  private resyncEnglishWord(): void {
    if (imeStorage.get<boolean>('chinese') || this.live || this.compatibilityEditor ||
      imeStorage.get<boolean>('password') || !imeStorage.get<boolean>('editorVerified') ||
      this.pendingEdits > 0 || imeStorage.get<boolean>('writeInFlight')) return;
    if (this.englishWordSyncing) return;
    const client = this.client;
    if (!client || this.observedText === undefined) return;
    try {
      const caret = client.getTextIndexAtCursorSync();
      if (caret < 0 || caret > this.observedText.length) { if (this.englishWord) this.clearEnglishWord(); return; }
      const before = this.observedText.slice(0, caret);
      const match = /[A-Za-z]+$/.exec(before);
      const tail = match ? match[0] : '';
      if (tail === this.englishWord) return;
      // Adopt the editor tail so prediction follows the visible word even
      // when an observation arrived late or the caret was moved by the host.
      this.englishWord = tail;
      const predicted = tail ? this.predictedEnglish(tail) : [];
      this.englishCandidates = predicted;
      imeStorage.setOrCreate('englishCandidates', predicted);
    } catch (_) { if (this.englishWord) this.clearEnglishWord(); }
  }

  private englishWordSyncing: boolean = false;

  englishCandidate(index: number, expectedText: string = ''): void {
    const raw = expectedText || this.englishCandidates[index];
    if (!raw || !/^[a-z]+$/.test(raw)) return;
    // Predictions are lowercase; preserve the typed word's casing (at least
    // its first letter, e.g. a Shift capital) when replacing the prefix.
    const src = this.englishWord.replace(/[^a-zA-Z]/g, '');
    const typed = src.length < raw.length ? src : raw;
    const text = typed.length > 0 && typed.charAt(0) >= 'A' && typed.charAt(0) <= 'Z' ?
      raw.charAt(0).toUpperCase() + raw.slice(1) : raw;
    const client = this.client;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const word = this.englishWord;
    if (!client || !word || imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('password') ||
      imeStorage.get<boolean>('editorVerified') !== true) return;
    if (this.live || this.liveQuarantined) return;
    if (!this.reserveEdit()) return;
    this.queue = this.queue.then(async (): Promise<void> => {
      try {
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
        if (imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('password') ||
          imeStorage.get<boolean>('editorVerified') !== true || this.live || this.liveQuarantined) return;
        const caret = client.getTextIndexAtCursorSync();
        if (caret < word.length || this.selectionBegin !== caret - word.length || this.selectionEnd !== caret) return;
        this.englishWordSyncing = true;
        try {
          if (client.getForwardSync(word.length) !== word) return;
          client.selectByRangeSync({ start: caret - word.length, end: caret });
          client.insertTextSync(text);
        } finally { this.englishWordSyncing = false; }
        if (generation === this.generation && client === this.client) {
          this.englishWord = text;
          const predicted = this.predictedEnglish(text);
          this.englishCandidates = predicted;
          imeStorage.setOrCreate('englishCandidates', predicted);
          imeStorage.setOrCreate('status', '可输入');
          this.playKeySound('selection');
        }
      } catch (_) {
        // Fallback: delete the typed prefix then insert the whole word.
        try {
          if (generation !== this.generation || client !== this.client) return;
          const caret = client.getTextIndexAtCursorSync();
          if (caret < word.length || this.selectionBegin !== caret - word.length ||
            this.selectionEnd !== caret || client.getForwardSync(word.length) !== word) return;
          this.englishWordSyncing = true;
          try {
            for (let i = 0; i < word.length; i++) client.deleteForwardSync(1);
            client.insertTextSync(text);
          } finally { this.englishWordSyncing = false; }
          if (generation === this.generation && client === this.client) {
            this.englishWord = text;
            const predicted = this.predictedEnglish(text);
            this.englishCandidates = predicted;
            imeStorage.setOrCreate('englishCandidates', predicted);
            imeStorage.setOrCreate('status', '可输入');
            this.playKeySound('selection');
          }
        } catch (__) {}
      }
    }).catch(() => {}).finally(() => { this.pendingEdits--; });
  }

  bindingVersion(): number { return this.generation; }
  frontendAvailability(): string {
    const path = this.live ? '本地事务实验路径' : imeStorage.get<boolean>('rimeReady') ? '基础 Rime' : '引擎准备中';
    const restricted = !this.fullAccess() || !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password');
    return '当前路径：' + path + (restricted ? '；当前字段禁用智能剪贴板/个人历史' : '；智能剪贴板需系统粘贴授权') +
      '。未知消费范围保持未知；未协商的新引擎能力不自动启用。';
  }
  frontendDiagnostics(): string {
    return '匿名本机会话计数（请求/回调应用/合并/取消）：基础 ' + this.presentation.diagnostics().join('/') +
      '；实验 ' + this.actorPresentation.diagnostics().join('/') + '。回调应用不代表实际像素呈现；真机延迟尚未测量。' +
      ' 音效请求/派发/冷态跳过/失败：' + (this.sound?.diagnostics() || '0/0/0/0') +
      '；仅内存数字，不含文本、不持久化、不上传；派发不等于硬件发声。' +
      ' 首次排队至帧回调等待桶（≤4/8/16/32/100/>100ms）：基础 ' + this.presentation.timingDiagnostics().join('/') +
      '；实验 ' + this.actorPresentation.timingDiagnostics().join('/') + '。系统时钟回退样本丢弃，非触摸到像素延迟。';
  }

  private symbolMessage(message: string): void {
    clearTimeout(this.feedbackTimer);
    imeStorage.setOrCreate('symbolFeedback', message);
    this.feedbackTimer = setTimeout(() => { imeStorage.setOrCreate('symbolFeedback', ''); }, 1400);
  }

  private hasComposition(): boolean {
    return this.encoding.length > 0 || !!(imeStorage.get<string>('preedit') || '');
  }
  private appendCompositionDigit(digit: string): void {
    if (this.live || this.liveQuarantined || !this.encoding || !/^[0-9]$/.test(digit)) return;
    if (this.compositionDigits.length >= 32) { imeStorage.setOrCreate('status', '数字过长，请先选择候选'); return; }
    const old = this.compositionDigits;
    const current = imeStorage.get<string>('preedit') || this.encoding;
    const base = old && current.endsWith(old) ? current.slice(0, current.length - old.length) : current;
    this.compositionDigits = old + digit;
    imeStorage.setOrCreate('preedit', base + this.compositionDigits);
    this.syncPinyinHostPreview(base + this.compositionDigits);
    imeStorage.setOrCreate('draftCursor', -1);
    imeStorage.setOrCreate('status', '已保留数字「' + this.compositionDigits + '」，请选择候选');
  }
  insertSymbol(text: string): void {
    this.playKeySound();
    if(this.liveQuarantined)return;
    if(this.live){this.live.input(text);return;}
    if (!this.client) { this.symbolMessage('请先选择输入框'); return; }
    if (!imeStorage.get<boolean>('chinese') && !this.live) this.clearEnglishWord();
    this.symbolMessage('正在输入「' + text + '」');
    // HM-T3 (2): a standalone symbol with an empty pinyin bar is written
    // directly to the editor and never enters Rime's candidate/composition bar.
    if (imeStorage.get<boolean>('chinese') && this.hasComposition()) { this.rimeOperation('literal', text, true); return; }
    const generation = this.generation;
    this.perform('symbol', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      let ok = false;
      try { ok = await this.writeText(client, text); } catch (_) {}
      if (generation === this.generation && client === this.client) {
        this.symbolMessage(ok ? (this.compatibilityEditor ? '已发送「' : '已输入「') + text + '」' : '未能确认，请检查输入框');
      }
      return ok;
    });
  }

  backspace(repeat: boolean = false, handwriting: boolean = false): void {
    // Mid-encoding caret (legacy Rime): delete the letter before the caret by
    // rebuilding the encoding without it. Handles held-key repeats too — the
    // caret follows each deletion. Must run before the repeat guard, which
    // exists for the ordinary Rime backspace path below.
    if (this.liveQuarantined) return;
    if (!this.live && imeStorage.get<boolean>('chinese') && this.compositionDigits) {
      if (repeat && (!this.deleteHeld || this.repeatPending)) return;
      this.playKeySound('function');
      this.compositionDigits = this.compositionDigits.slice(0, -1);
      const shown = imeStorage.get<string>('preedit') || '';
      const nextShown = shown.length > 0 ? shown.slice(0, -1) : shown;
      imeStorage.setOrCreate('preedit', nextShown);
      this.syncPinyinHostPreview(nextShown);
      imeStorage.setOrCreate('draftCursor', -1);
      return;
    }
    if (!this.live && imeStorage.get<boolean>('chinese')) {
      const cursor = this.preeditCursor();
      if (cursor === 0 && this.encoding.length > 0) return;
      if (cursor > 0 && cursor < this.encoding.length) {
        if (repeat && (!this.deleteHeld || this.repeatPending)) return;
        this.playKeySound('function');
        this.rebuildEncoding('');
        return;
      }
    }
    if (!repeat && !imeStorage.get<boolean>('chinese') && !this.live) {
      // English word tracking follows the last letters behind the caret.
      if (this.englishWord.length <= 1) this.clearEnglishWord();
      else {
        this.englishWord = this.englishWord.slice(0, -1);
        const predicted = this.predictedEnglish(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      }
    }
    if (repeat && (!this.deleteHeld || this.repeatPending)) return;
    this.playKeySound('function');
    if(this.liveQuarantined)return;
    const press = this.deletePress;
    const valid = (): boolean => !repeat || (this.deleteHeld && press === this.deletePress);
    if(this.live){this.live.backspace(repeat ? valid : undefined, !handwriting);return;}
    if (repeat) this.repeatPending = true;
    this.rimeOperation('backspace', '', false, undefined, undefined, undefined, valid,
      (): void => { if (repeat) this.repeatPending = false; });
  }

  private resetCandidates(): void {
    this.cancelFrontend();
    this.exposedCandidates = [];
    imeStorage.setOrCreate('candidateHandles', [] as CandidateHandle[]);
    clearTimeout(this.candidateTimer);
    this.cloudEpoch++;
    clearTimeout(this.cloudTimer);
    this.cloudChoices = [];
    this.localCandidates = [];
    this.candidatePageSize = 0;
    this.candidateBase = 0;
    this.candidatesAppended = false;
    this.prefetchedRevision = -1;
    this.prefetchedHasMore = false;
    imeStorage.setOrCreate('candidatesLoading', false);
    this.encoding = '';
    this.compositionDigits = '';
    this.rimeCursorFor = -1;
    imeStorage.setOrCreate('draftCursor', -1);
    this.resetT9();
    imeStorage.setOrCreate('preedit', '');
    this.syncPinyinHostPreview('');
    imeStorage.setOrCreate('candidates', [] as string[]);
    imeStorage.setOrCreate('pendingCommit', false);
    imeStorage.setOrCreate('commitNeedsConfirmation', false);
    this.predictionEpoch++;
    this.predictionContext = '';
    this.predictionRows = [];
    if ((imeStorage.get<string[]>('predictionRows') || []).length) imeStorage.setOrCreate('predictionRows', [] as string[]);
    this.clearEnglishWord();
  }

  private publish(state: RimeState): void {
    this.finishPublish(state, state.candidates, state.page, state.hasNext);
  }
  // HM-R1: atomic publish. The old flow presented page-0 candidates, then
  // 60ms later loadMoreCandidates appended page-1 (and onReachEnd appended
  // page-2...), so the tail candidates visibly jumped/flickered in — worst
  // on wide/landscape screens where the extra page is on-screen at once.
  // Callers that hold the serial queue now prefetch every remaining page
  // BEFORE finishing, so presentCandidates runs exactly once per revision
  // with the full stable list. `present` stays the single render point.
  private finishPublish(state: RimeState, candidates: string[], page: number, hasNext: boolean): void {
    if(this.live||this.liveQuarantined)return;
    clearTimeout(this.candidateTimer);
    this.cloudEpoch++;
    clearTimeout(this.cloudTimer);
    this.cloudChoices = [];
    this.localCandidates = candidates;
    if (page === 0 && candidates.length > 0) this.candidatePageSize = candidates.length;
    const previousBase = this.candidateBase;
    this.candidateBase = state.candidateOffset ?? page * this.candidatePageSize;
    this.candidatesAppended = false;
    if (this.candidateRevision !== state.revision || this.encoding !== state.input || previousBase !== this.candidateBase) {
      this.candidateLease++;
      this.exposedCandidates = [];
    }
    this.candidateRevision = state.revision;
    if (this.encoding !== state.input && !state.input) this.rimeCursorFor = -1;
    this.encoding = state.input;
    // A live composition always wins over post-commit association rows.
    if (state.input && this.predictionRows.length) {
      this.predictionRows = [];
      if ((imeStorage.get<string[]>('predictionRows') || []).length) imeStorage.setOrCreate('predictionRows', [] as string[]);
    }
    if (!state.input) this.compositionDigits = '';
    if (!state.input && this.t9Digits) this.resetT9();
    const preeditBase = state.preedit || state.input || '';
    // Blink fix: guard every publish with equality (same pattern as the
    // live path at actorRows above). Unconditional setOrCreate re-fired
    // @Watch('compositionChanged') and re-rendered the candidate strip +
    // chevron on frames whose values had not changed at all.
    const nextPreedit = preeditBase + (state.input ? this.compositionDigits : '');
    if (imeStorage.get<string>('preedit') !== nextPreedit) imeStorage.setOrCreate('preedit', nextPreedit);
    this.syncPinyinHostPreview(nextPreedit);
    this.presentCandidates(candidates);
    this.prefetchedRevision = hasNext ? -1 : state.revision;
    if (imeStorage.get<number>('page') !== page) imeStorage.setOrCreate('page', page);
    if (imeStorage.get<boolean>('hasNext') !== hasNext) imeStorage.setOrCreate('hasNext', hasNext);
    if (imeStorage.get<boolean>('pendingCommit') !== !!state.commit) imeStorage.setOrCreate('pendingCommit', !!state.commit);
    if (imeStorage.get<boolean>('commitNeedsConfirmation') !== false) imeStorage.setOrCreate('commitNeedsConfirmation', false);
    if (imeStorage.get<string>('status') !== 'Rime 拼音') imeStorage.setOrCreate('status', 'Rime 拼音');
    this.scheduleCloud();
  }
  // Fetch the NEXT candidate batch (exactly one bounded expanded page, at
  // most 32 rows) for [state] before presenting it, so page 0 and the first
  // tail batch render together in one frame without the old 60 ms
  // loadMoreCandidates append flicker.
  //
  // P0 fix: only ONE batch may be requested. The native `candidates` op walks
  // Rime's lazily generated full candidate list (Menu::GetCandidateAt ->
  // Prepare(index + 1)), so the previous while-loop (driven by the page-level
  // `hasNext`, which stays true forever because it is page 0's is_last_page)
  // issued up to 16 sequential native calls per keystroke and forced Rime to
  // materialise ~512 candidates. Combined with presenting hundreds of chips
  // this stalled the serial edit queue and the UI thread, so both 26-key and
  // T9 appeared completely dead. The expanded reply's `candidateHasNext` is
  // the only valid "more rows exist" signal; `hasNext` must never drive the
  // prefetch loop. On failure / stale reply we keep page 0 and preserve the
  // page flag so loadMoreCandidates can still fetch the tail on scroll.
  private async prefetchCandidates(state: RimeState): Promise<string[]> {
    this.prefetchedHasMore = false;
    const rows: string[] = state.candidates.slice();
    if (!state.hasNext || !state.session || !state.input || state.commit || rows.length === 0) return rows;
    const offset = (state.candidateOffset ?? 0) + rows.length;
    // Never let the extra batch delay the first render: a stalled/slow
    // native reply past 150 ms falls back to page 0 (tail loads on scroll).
    let timer: number = -1;
    const deadline = new Promise<RimeState | undefined>((resolve: (value: RimeState | undefined) => void): void => {
      timer = setTimeout(() => { resolve(undefined); }, 150);
    });
    const pending: Promise<RimeState | undefined> = rimeRequest('candidates', state.session,
      offset.toString() + '@' + state.revision.toString()).catch((): RimeState | undefined => undefined);
    let next: RimeState | undefined = undefined;
    try {
      next = await Promise.race<RimeState | undefined>([pending, deadline]);
    } catch (_) {
      next = undefined;
    } finally {
      clearTimeout(timer);
    }
    if (!next || next.revision !== state.revision || next.input !== state.input || next.commit ||
      next.candidateOffset !== offset) {
      this.prefetchedHasMore = state.hasNext;
      return rows;
    }
    if (next.candidates.length === 0) return rows;
    this.prefetchedHasMore = next.candidateHasNext === undefined
      ? next.candidates.length >= 32 : next.candidateHasNext === true;
    return rows.concat(next.candidates);
  }

  private scheduleCloud(): void {
    clearTimeout(this.cloudTimer);
    const context = this.context;
    const generation = this.generation;
    const epoch = this.cloudEpoch;
    const input = this.encoding;
    if (context && this.fullAccess() && input.length >= 2 && this.candidateBase === 0 && !imeStorage.get<boolean>('pendingCommit') &&
      imeStorage.get<boolean>('chinese') &&
      imeStorage.get<boolean>('cloudEnabled') && imeStorage.get<boolean>('editorVerified') &&
      !imeStorage.get<boolean>('password') && /^[a-z']{2,64}$/.test(input)) {
      this.cloudTimer = setTimeout(() => {
        if (this.cloudInFlight || !this.fullAccess() || epoch !== this.cloudEpoch || generation !== this.generation || !imeStorage.get<boolean>('cloudEnabled')) return;
        this.cloudInFlight = true;
        cloudCandidates(context.filesDir, context.cacheDir, input).then((rows: string[]) => {
          console.info('[OpenLess IME] cloud response candidates=' + rows.length);
          if (!this.fullAccess() || epoch !== this.cloudEpoch || generation !== this.generation || !imeStorage.get<boolean>('cloudEnabled')) return;
          this.cloudChoices = rows.filter((text: string) => !this.localCandidates.includes(text));
          this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
        }).catch(() => {}).finally(() => {
          this.cloudInFlight = false;
          if (epoch !== this.cloudEpoch && this.fullAccess()) this.scheduleCloud();
        });
      }, 180);
    }
  }

  toggleCloudCandidates(): void {
    if (!this.requireFullAccess('云候选')) return;
    const enabled = !imeStorage.get<boolean>('cloudEnabled');
    this.writeSetting('enabled', enabled, () => {
      imeStorage.setOrCreate('cloudEnabled', enabled);
      this.cloudEpoch++;
      clearTimeout(this.cloudTimer);
      this.cloudChoices = [];
      this.candidateLease++;
      this.exposedCandidates = [];
      this.presentCandidates(this.localCandidates);
    });
  }

  checkPublicDictionary(force: boolean = true): void {
    if (!this.fullAccess()) { imeStorage.setOrCreate('dictionaryStatus', '公共词库：基础模式不可用'); return; }
    if (!force && (!this.cloudSettings || !imeStorage.get<boolean>('dictionaryAuto'))) return;
    const context = this.context;
    if (!context) return;
    const generation = this.generation;
    const modeEpoch = this.modeEpoch;
    imeStorage.setOrCreate('dictionaryStatus', '公共词库：正在检查');
    refreshPublicDictionary(context.filesDir, context.cacheDir, force).then((info: PublicDictionaryInfo | undefined) => {
      // A result started before a mode flip (or target change) must not claim
      // success afterwards; the fullAccess check alone would miss FULL->BASIC->FULL.
      if (!this.fullAccess() || this.modeEpoch !== modeEpoch || this.generation !== generation ||
        this.context !== context) return;
      imeStorage.setOrCreate('dictionaryStatus', !info ? '公共词库：离线可用，稍后重试' : info.pending ?
        '公共词库：已更新，下次启动生效' : '公共词库：已检查');
    }).catch(() => {
      if (!this.fullAccess() || this.modeEpoch !== modeEpoch || this.generation !== generation ||
        this.context !== context) return;
      imeStorage.setOrCreate('dictionaryStatus', '公共词库：离线可用，稍后重试');
    });
  }

  togglePublicDictionaryUpdates(): void {
    if (!this.requireFullAccess('公共词库更新')) return;
    const enabled = !imeStorage.get<boolean>('dictionaryAuto');
    this.writeSetting('public_updates', enabled, () => {
      imeStorage.setOrCreate('dictionaryAuto', enabled);
      if (enabled) this.checkPublicDictionary(false);
    });
  }

  private toolbarActionAllowed(action: string): boolean {
    return imeToolbarActionKnown(action);
  }

  /**
   * Tool page order/visibility (Android ImeToolbarConfig.order/visible). The page
   * is no longer a hardcoded array: the user's saved order is authoritative and
   * any tool missing from it is treated as removed.
   */
  /** Route a refused keyboard-mode switch to the keyboard panel's notice line. */
  setKeyboardNotice(notice: string): void {
    imeStorage.setOrCreate('keyboardNotice', notice);
  }

  imeToolOrder(): string[] {
    const stored = imeStorage.get<string[]>('imeTools');
    const list = stored && stored.length > 0 ? stored.filter((id: string) => imeToolKnown(id)) : [];
    const order = list.length > 0 ? list : IME_TOOL_ORDER.slice();
    // 定制工具栏 is the only editor entry: never let a persisted order hide it. A
    // saved pre-alignment order predates floating/onehand/system, so Android's
    // tail (append floating, onehand, system in that order) is restored once.
    if (!order.includes('customize')) order.push('customize');
    if (list.length > 0 && !list.includes('floating')) {
      for (const tail of ['floating', 'onehand', 'system']) {
        if (!order.includes(tail)) order.push(tail);
      }
    }
    return order;
  }

  saveImeTools(tools: string[]): void {
    const next = tools.filter((id: string) => imeToolKnown(id));
    if (next.length === 0) return;
    this.writeSetting('ime_toolbar_tools', next.join(','), () => imeStorage.setOrCreate('imeTools', next));
  }

  toggleImeTool(id: string): void {
    if (!imeToolKnown(id)) return;
    const tools = this.imeToolOrder();
    const index = tools.indexOf(id);
    if (index >= 0) {
      // Keep the page usable: never leave the editor itself unreachable.
      if (id === 'customize' || tools.length <= 1) return;
      tools.splice(index, 1);
    } else {
      tools.push(id);
    }
    this.saveImeTools(tools);
  }

  moveImeTool(id: string, delta: number): void {
    const tools = this.imeToolOrder();
    const from = tools.indexOf(id);
    const to = from + delta;
    if (from < 0 || to < 0 || to >= tools.length) return;
    const value = tools[from];
    tools[from] = tools[to];
    tools[to] = value;
    this.saveImeTools(tools);
  }

  resetImeTools(): void {
    // Android editor has no separate 复位: cancelling restores, 确认 persists.
    // Reset both lanes together (slots + tool page) so 恢复默认 is a real
    // factory state, not a silent half-apply.
    this.writeSetting('ime_toolbar_tools', '', () => imeStorage.setOrCreate('imeTools', IME_TOOL_ORDER.slice()));
    this.saveToolbarActions(IME_TOOLBAR_DEFAULT.slice());
  }

  /**
   * Android ImeToolbarEditor.confirm(): one draft, one write. The editor
   * edits a local copy; nothing reaches the header/tool page until 确认.
   * `tools` is the visible tool-page order (hidden tools already appended
   * as the saved tail); empty slots are trimmed then refilled to 4 by
   * header consumers via toolbarActions' defaults.
   */
  confirmToolbarEditor(slots: string[], tools: string[]): void {
    const cleanSlots: string[] = []
    for (const id of slots) {
      if (this.toolbarActionAllowed(id) && !cleanSlots.includes(id)) cleanSlots.push(id)
    }
    const cleanTools: string[] = tools.filter((id: string) => imeToolKnown(id))
    if (!cleanTools.includes('customize')) cleanTools.push('customize')
    if (cleanTools.length === 0) return
    this.saveImeTools(cleanTools)
    // 安卓可见集可为 0..4（空槽位常驻），故 <4 也要落盘；HeaderBar 对空槽
    // 渲染跳过（slotAt 为空不显示图标），加载侧则要求恰好 4 项否则回默认，
    // 因此重启后少于 4 的自定义会回退默认——这是既有加载契约，不在此批改。
    if (cleanSlots.length <= 4) this.saveToolbarActions(cleanSlots)
  }

  moveToolbarAction(slot: number, delta: number): void {
    const to = slot + delta;
    if (!Number.isInteger(slot) || slot < 0 || slot >= 4 || to < 0 || to >= 4) return;
    const actions = (imeStorage.get<string[]>('toolbarActions') || IME_TOOLBAR_DEFAULT.slice()).slice();
    const value = actions[slot];
    actions[slot] = actions[to];
    actions[to] = value;
    this.saveToolbarActions(actions);
  }
  setToolbarAction(slot: number, action: string): void {
    if (slot < 0 || slot > 3 || !Number.isInteger(slot) || !this.toolbarActionAllowed(action)) return;
    const actions = (imeStorage.get<string[]>('toolbarActions') || IME_TOOLBAR_DEFAULT.slice()).slice();
    actions[slot] = action;
    this.saveToolbarActions(actions);
  }
  private saveToolbarActions(actions: string[]): void {
    this.writeSetting('toolbar_actions', actions.join(','), () => imeStorage.setOrCreate('toolbarActions', actions));
  }

  setKeyFontSize(size: number): void {
    if (![20, 22, 24, 26].includes(size)) return;
    this.writeSetting('key_font_size', size, () => imeStorage.setOrCreate('keyFontSize', size));
  }

  toggleKeyOption(option: string): void {
    if (option !== 'swipeSymbols' && option !== 'keySound') return;
    if (option === 'keySound' && !imeStorage.get<boolean>('keySound') && !this.requireFullAccess('按键音')) return;
    const enabled = !imeStorage.get<boolean>(option);
    this.writeSetting(option === 'swipeSymbols' ? 'swipe_symbols' : 'key_sound', enabled, () => {
      imeStorage.setOrCreate(option, enabled);
      if (option === 'keySound' && enabled && this.fullAccess()) this.playKeySound();
    });
  }

  private prewarmKeySound(): void {
    if (!this.context || !this.client || !this.fullAccess() || !imeStorage.get<boolean>('keySound')) return;
    if (!this.sound) this.sound = new KeySound();
    const generation = this.generation;
    this.sound.prewarm(this.context, () => this.fullAccess() && this.generation === generation &&
      imeStorage.get<boolean>('keySound') === true && this.client !== undefined);
  }

  cycleFeedbackProfile(): void {
    if (!this.requireFullAccess('音触舒适度')) return;
    const current = imeStorage.get<number>('feedbackProfile') ?? 1;
    imeStorage.setOrCreate('feedbackProfile', (current + 1) % 3);
    // Changing comfort must not implicitly enable sound or vibration.
  }

  private lastFeedbackAt: number = 0;
  feedback(intent: string): void { this.playKeySound(intent); }
  private playKeySound(intent: string = 'tap'): void {
    if (!this.fullAccess() || !this.client) return;
    const now = Date.now();
    const profile = imeStorage.get<number>('feedbackProfile') ?? 1;
    const duration = tunedFeedbackDuration(intent, imeStorage.get<boolean>('imeReducedMotion') === true, profile);
    // G7 real consumption: persisted key_haptic_enabled gates the vibration;
    // before first load the legacy session imeHaptic is the fallback, and an
    // absent key defaults to on. Level scales the short burst (light/medium/
    // strong), reduced-motion still zeroes it via tunedFeedbackDuration.
    const persistedHaptic = imeStorage.get<boolean>('keyHapticEnabled');
    const hapticOn = persistedHaptic !== undefined ? persistedHaptic : imeStorage.get<boolean>('imeHaptic') === true;
    const hapticLevel = imeStorage.get<string>('keyHapticLevel') || 'medium';
    const hapticDuration = duration > 0
      ? Math.max(1, Math.round(duration * (hapticLevel === 'light' ? 0.6 : hapticLevel === 'strong' ? 1.5 : 1)))
      : 0;
    if (hapticOn && hapticDuration > 0 && now - this.lastFeedbackAt >= 45) {
      this.lastFeedbackAt = now;
      // Lightweight short vibration via @ohos.vibrator; missing permission
      // (ohos.permission.VIBRATE) or unsupported hardware stays visual-only.
      try { vibrator.startVibration({ type: 'time', duration: hapticDuration }, { usage: 'touch' }).catch(() => {}); } catch (_) {}
    }
    if (!imeStorage.get<boolean>('keySound') || !this.context) return;
    if (!this.sound) this.sound = new KeySound();
    const generation = this.generation;
    this.sound.play(this.context, () => this.fullAccess() && this.generation === generation &&
      imeStorage.get<boolean>('keySound') === true && this.client !== undefined,
      feedbackGain(intent, profile));
  }

  private clipboardSuggestions: ClipboardSuggestion[] = [];
  private suggestionTimer: number = -1;
  private suggestionSequence: number = 0;
  private suggestionGrant?: RestrictedEditGrant;
  private clearClipboardSuggestions(): void {
    clearTimeout(this.suggestionTimer);
    this.clipboardSuggestions = [];
    this.suggestionGrant = undefined;
    imeStorage.setOrCreate('clipboardSuggestions', [] as ClipboardSuggestion[]);
  }
  private offerClipboardSuggestions(text: string): void {
    this.clearClipboardSuggestions();
    this.suggestionGrant = this.restrictedGrant() || undefined;
    const sequence = ++this.suggestionSequence;
    this.clipboardSuggestions = structuredClipboard(text, Date.now()).map((row: ClipboardSuggestion): ClipboardSuggestion => ({
      id: sequence + ':' + row.id, kind: row.kind, label: row.label, value: row.value, expiresAt: row.expiresAt
    }));
    imeStorage.setOrCreate('clipboardSuggestions', this.clipboardSuggestions.slice());
    this.suggestionTimer = setTimeout(() => { this.clearClipboardSuggestions(); }, 120000);
  }
  // ---- 验证码一键输入 ----
  // Silent reads (watchClipboard -> refreshClipboard) and the explicit preview
  // path both funnel here. The code lives in memory only, for at most 120 s,
  // publishes as otpSuggestion for the header chip at the head of the
  // candidate strip, and is consumed on use, expiry, or watch teardown.
  private otpGrant?: RestrictedEditGrant;
  private otpTimer: number = -1;
  private otpInsertPending: boolean = false;
  private offerOtpChip(text: string): void {
    const code = extractOtpCode(text);
    if (!code) { this.clearOtpChip(); return; }
    clearTimeout(this.otpTimer);
    this.otpGrant = this.restrictedGrant() || undefined;
    imeStorage.setOrCreate('otpSuggestion', code);
    this.otpTimer = setTimeout(() => { this.clearOtpChip(); }, 120000);
  }
  private clearOtpChip(): void {
    clearTimeout(this.otpTimer);
    this.otpTimer = -1;
    this.otpGrant = undefined;
    if (imeStorage.get<string>('otpSuggestion')) imeStorage.setOrCreate('otpSuggestion', '');
  }
  /** Header chip tap: commit the code char-by-char (~50 ms apart). */
  useOtpSuggestion(): void {
    if (!this.requireFullAccess('验证码')) return;
    if (this.otpInsertPending) return;
    const grant = this.otpGrant;
    const code = (imeStorage.get<string>('otpSuggestion') || '').trim();
    if (!grant || !this.grantValid(grant) || !code || imeStorage.get<boolean>('password') ||
      !imeStorage.get<boolean>('editorVerified')) {
      this.clearOtpChip();
      return;
    }
    if (this.live && (this.liveQuarantined || this.live.hasDraft())) {
      imeStorage.setOrCreate('status', '请先确认或取消当前草稿，验证码保留至到期');
      return;
    }
    // Consume before writing: a failed char must never replay the code.
    this.clearOtpChip();
    this.otpInsertPending = true;
    this.insertOtpCode(code, grant, 0);
  }
  private insertOtpCode(text: string, grant: RestrictedEditGrant, index: number): void {
    if (!this.grantValid(grant) || imeStorage.get<boolean>('password') ||
      !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('pendingCommit')) {
      this.otpInsertPending = false;
      return;
    }
    if (index >= text.length) { this.otpInsertPending = false; return; }
    const ch = text.charAt(index);
    const step = (): void => { this.insertOtpCode(text, grant, index + 1); };
    if (this.live) {
      if (this.liveQuarantined || this.live.hasDraft()) { this.otpInsertPending = false; return; }
      this.live.insertLiteral(ch);
      setTimeout(step, 50);
      return;
    }
    if (imeStorage.get<boolean>('chinese')) {
      // Digits feed Rime as literal payload: one char per queued operation.
      this.rimeOperation('literal', ch, false, grant, undefined, undefined, (): boolean => true, step);
      return;
    }
    this.perform('otp insert', async (client: inputMethodEngine.InputClient): Promise<boolean> =>
      this.writeText(client, ch, grant), grant);
    setTimeout(step, 50);
  }

  useClipboardSuggestion(id: string): void {
    if (!this.requireFullAccess('剪贴板建议')) return;
    const grant = this.suggestionGrant;
    if (!grant || !this.grantValid(grant) || imeStorage.get<boolean>('password') || !imeStorage.get<boolean>('editorVerified')) {
      this.clearClipboardSuggestions(); return;
    }
    const row = this.clipboardSuggestions.find((item: ClipboardSuggestion) => item.id === id);
    if (!row) return;
    if (row.expiresAt <= Date.now()) { this.clearClipboardSuggestions(); return; }
    if (this.live && (this.liveQuarantined || this.live.hasDraft())) {
      imeStorage.setOrCreate('status', '请先确认或取消当前草稿，建议保留至到期'); return;
    }
    const text = row.value;
    this.clearClipboardSuggestions();
    this.insertRestrictedClipboard(text, grant);
  }

  toggleAccessibility(option: string): void {
    if (!['imeReducedMotion', 'imeHighContrast', 'imeHaptic'].includes(option)) return;
    if (option === 'imeHaptic' && !this.requireFullAccess('触觉反馈')) return;
    const enabled = imeStorage.get<boolean>(option) !== true;
    if (option === 'imeHaptic') {
      // G7: persist through the same key the settings page writes, so the
      // in-keyboard toggle and the settings switch can never diverge.
      const persisted = imeStorage.get<boolean>('keyHapticEnabled');
      const next = !(persisted !== undefined ? persisted : imeStorage.get<boolean>('imeHaptic') === true);
      this.writeSetting('key_haptic_enabled', next, () => {
        imeStorage.setOrCreate('keyHapticEnabled', next);
        imeStorage.setOrCreate('imeHaptic', next);
      });
      return;
    }
    // Other accessibility recipes stay session-scoped, not persistent.
    imeStorage.setOrCreate(option, enabled);
  }

  pasteClipboard(previewOnly: boolean = false): void {
    if (!this.requireFullAccess('剪贴板') || imeStorage.get<boolean>('password') ||
      (previewOnly && !imeStorage.get<boolean>('editorVerified'))) return;
    if (!this.client || imeStorage.get<boolean>('pendingCommit')) return;
    const grant = this.restrictedGrant();
    if (!grant) return;
    const lease = this.candidateLease;
    pasteboard.getSystemPasteboard().getData().then((data: pasteboard.PasteData) => {
      // The read itself is part of the restricted action: no queueing across a
      // mode change, field change, queue reset or frontend hide may revive it.
      if (lease !== this.candidateLease || !this.grantValid(grant)) return;
      if (typeof data.getTag === 'function' && /sensitive|private|secret|password|credential/i.test(data.getTag())) {
        this.clearClipboardSuggestions();
        imeStorage.setOrCreate('clipboardStatus', '敏感剪贴板内容不读取、不保存'); return;
      }
      const text = data.getPrimaryText();
      if (text) {
        if (previewOnly) {
          this.offerOtpChip(text);
          this.offerClipboardSuggestions(text);
          imeStorage.setOrCreate('clipboardStatus', '本次建议仅内存保留120秒；验证码不保存。链接/单号未联网核验。');
          return;
        }
        if (imeStorage.get<boolean>('editorVerified') && !imeStorage.get<boolean>('password') && !containsOtp(text)) {
          this.loadClipboardHistory().then(() => {
            if (lease === this.candidateLease && this.grantValid(grant) && this.canMutateClipboard()) { this.clipboard?.add(text); this.saveClipboard(); }
          }).catch(() => {});
        }
        this.insertRestrictedClipboard(text, grant);
      } else imeStorage.setOrCreate('clipboardStatus', '剪贴板中没有文字');
    }).catch(() => {
      // A late rejection must not rewrite status after revocation either.
      if (lease === this.candidateLease && this.grantValid(grant)) imeStorage.setOrCreate('clipboardStatus', '无法读取剪贴板，请检查剪贴板授权后重试');
    });
  }

  /** 长期 READ_PASTEBOARD 用户授权（不含 PasteButton 的临时授权）。 */
  private clipboardLongTermGranted(): boolean {
    if (!this.context) return false;
    try {
      const token: number = this.context.applicationInfo.accessTokenId;
      if (!token) return false;
      return abilityAccessCtrl.createAtManager().checkAccessTokenSync(token,
        'ohos.permission.READ_PASTEBOARD') === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
    } catch (_) { return false; }
  }

  private clipboardAutoReadEnabled(): boolean {
    return imeStorage.get<boolean>('clipboardAutoRead') !== false;
  }

  private ensureClipboardListener(): void {
    if (!this.fullAccess()) { this.stopClipboardWatch(); return; }
    if (this.clipboardBoard) return;
    try {
      this.clipboardBoard = pasteboard.getSystemPasteboard();
      this.clipboardBoard.on('update', this.clipboardChanged);
    } catch (_) { this.clipboardBoard = undefined; }
  }

  /**
   * PasteButton 回调入口。SUCCESS = 系统已给本次前台会话临时读取权限：立刻
   * 发起 getData（不依赖历史是否加载完，也不被自动读取开关拦截），失败只给
   * 中性提示，不弹「请先授权」打扰文案。
   */
  grantClipboardFromPasteButton(success: boolean, errorMessage: string = ''): void {
    if (!success) {
      console.warn('[OpenLess Clipboard] PasteButton failed ' + errorMessage);
      imeStorage.setOrCreate('clipboardStatus', errorMessage ? '剪贴板授权失败：' + errorMessage : '未读取系统剪贴板，可继续使用本地记录');
      return;
    }
    if (!this.fullAccess()) { imeStorage.setOrCreate('clipboardStatus', '基础模式：系统剪贴板不可用'); return; }
    if (!this.client || imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) {
      imeStorage.setOrCreate('clipboardStatus', '当前输入框不允许读取剪贴板');
      return;
    }
    this.clipboardSessionGranted = true;
    this.ensureClipboardListener();
    // 临时授权绝不冒充长期授权写进 UI 标记。
    imeStorage.setOrCreate('clipboardGranted', this.clipboardLongTermGranted());
    imeStorage.setOrCreate('clipboardStatus', '正在读取系统剪贴板…');
    this.readClipboard(true);
  }

  private watchClipboard(): void {
    if (!this.fullAccess()) { this.stopClipboardWatch(); return; }
    // Register the `update` listener even before a grant is known: listening
    // opens no permission, and every actual read is gated in refreshClipboard().
    this.ensureClipboardListener();
    imeStorage.setOrCreate('clipboardGranted', this.clipboardLongTermGranted());
    this.refreshClipboard();
  }

  private clipboardReadStale(generation: number, modeEpoch: number, read: number): boolean {
    return !this.fullAccess() || modeEpoch !== this.modeEpoch || generation !== this.generation ||
      !this.client || imeStorage.get<boolean>('editorVerified') !== true || !!imeStorage.get<boolean>('password') ||
      read !== this.clipboardRead;
  }

  private applyClipboardText(data: pasteboard.PasteData, change: number, manual: boolean): void {
    if (!data) return;
    let tag = '';
    try { tag = typeof data.getTag === 'function' ? (data.getTag() || '') : ''; } catch (_) { tag = ''; }
    if (/sensitive|private|secret|password|credential/i.test(tag)) {
      imeStorage.setOrCreate('clipboardStatus', '敏感剪贴板内容不读取、不保存');
      return;
    }
    let text = '';
    try {
      const raw = data.getPrimaryText();
      text = typeof raw === 'string' ? raw : '';
    } catch (_) { text = ''; }
    if (!text) {
      this.clipboardObservedText = '';
      this.clipboardSuppressNextText = false;
      imeStorage.setOrCreate('clipboardStatus', '系统剪贴板中没有文字');
      return;
    }
    imeStorage.setOrCreate('clipboardStatus', manual ? '已读取本次剪贴板内容，可点列表项粘贴' : '已读取系统剪贴板，复制新文字后自动更新');
    // 同一份系统剪贴板内容只入库一次：轮询去重，且不会把刚删除/清空的
    // 条目在 1.5s 后立刻复活，也不会每 1.5s 写盘/重置验证码计时。
    if (!manual && (change > 0 ? change === this.clipboardObservedChange : text === this.clipboardObservedText)) {
      this.clipboardSuppressNextText = false;
      return;
    }
    // API 18+: a fresh copy of identical text is a new event, unlike a poll.
    // Keep only the change number, never an extra copy of the OTP or history.
    this.clipboardObservedChange = change;
    this.clipboardObservedText = change > 0 || containsOtp(text) ? '' : text;
    if (!manual && this.clipboardSuppressNextText) {
      this.clipboardSuppressNextText = false;
      return;
    }
    // 验证码只进候选栏首位一键条（内存、最长120秒），绝不落历史。
    this.offerOtpChip(text);
    if (containsOtp(text) || text.length > 16384) return;
    let history = this.clipboard;
    if (!history) {
      history = new ClipboardHistory();
      this.clipboard = history;
    }
    history.add(text);
    // 内存投影立即发布：历史持久化仍在装载或暂时不可用时，读取到的条目也
    // 必须马上可见、可点击上屏，不能等 Preferences 装载成功才出现。
    imeStorage.setOrCreate('clipboardItems', history.list());
    if (this.canMutateClipboard()) {
      this.saveClipboard();
    } else {
      this.clipboardPendingText = text;
      this.prepareClipboardHistory();
    }
  }

  private handleClipboardReadFailure(error: BusinessError, generation: number, modeEpoch: number,
    read: number): void {
    if (this.clipboardReadStale(generation, modeEpoch, read)) return;
    const code = error && typeof error.code === 'number' ? error.code : 0;
    console.warn('[OpenLess Clipboard] getData failed code=' + code);
    if (code === 201) {
      // 201 = 系统拒绝本次读取：临时授权已随退后台/灭屏失效，或长期授权未给。
      this.clipboardSessionGranted = false;
      const longTerm = this.clipboardLongTermGranted();
      imeStorage.setOrCreate('clipboardGranted', longTerm);
      imeStorage.setOrCreate('clipboardStatus', longTerm ? '暂时无法读取系统剪贴板，请稍后重试' : '未取得剪贴板读取授权，请重新点击上方「粘贴」');
    } else if (code === 27787277 || code === 12900003 || code === 12900005) {
      // Another copy/paste operation is in progress (27787277/12900003),
      // or the pasteboard service reported excessive processing time
      // (12900005, SDK 同步 API 的过处理时错误):稍后重试一次。
      setTimeout(() => { if (!this.clipboardReadStale(generation, modeEpoch, read)) this.refreshClipboard(); }, 250);
    } else {
      imeStorage.setOrCreate('clipboardStatus', '暂时无法读取系统剪贴板（错误码 ' + code + '），请重试');
    }
  }

  private async refreshClipboardTask(generation: number, modeEpoch: number, read: number, manual: boolean): Promise<void> {
    const board = pasteboard.getSystemPasteboard();
    let change = 0;
    try { change = board.getChangeCount(); } catch (_) {}
    if (!manual && change > 0 && change === this.clipboardObservedChange) {
      this.clipboardSuppressNextText = false;
      return;
    }
    if (!manual) {
      let has = true;
      try { has = await this.clipboardWithTimeout(board.hasData(), 1200); } catch (_) { has = true; }
      if (this.clipboardReadStale(generation, modeEpoch, read)) return;
      if (!has) {
        this.clipboardObservedText = '';
        this.clipboardSuppressNextText = false;
        imeStorage.setOrCreate('clipboardStatus', '系统剪贴板中没有文字');
        return;
      }
    }
    let data: pasteboard.PasteData | undefined = undefined;
    try {
      // For a fresh PasteButton temp grant this call is issued synchronously
      // inside the click turn (no await before it). 超时竞速只是为了在服务
      // 无响应时松开单飞锁,避免后续读取永远排队;真实结果仍由系统校验,
      // 超时后丢弃这次结果并提示重试,不绕过任何权限。
      data = await this.clipboardWithTimeout(board.getData(), 2500);
    } catch (error) {
      this.handleClipboardReadFailure(error as BusinessError, generation, modeEpoch, read);
      return;
    }
    if (!data || this.clipboardReadStale(generation, modeEpoch, read)) return;
    this.applyClipboardText(data, change, manual);
  }

  /** 给 hasData/getData 加竞速超时:服务长时间无响应(跨设备/异常)时不再
   * 让 clipboardReadInFlight 永久占锁;超时抛 12900005 走既有重试分支。 */
  private clipboardWithTimeout<T>(pending: Promise<T>, ms: number): Promise<T> {
    return new Promise<T>((resolve, reject) => {
      const timer = setTimeout(() => {
        const error = { code: 12900005, message: 'pasteboard read timeout' } as BusinessError;
        reject(error);
      }, ms);
      pending.then((value: T) => { clearTimeout(timer); resolve(value); },
        (error: Object) => { clearTimeout(timer); reject(error); });
    });
  }

  refreshClipboard(): void { this.readClipboard(false); }

  private clipboardReadOwner: number = 0;
  private readClipboard(manual: boolean): void {
    if (!this.fullAccess()) {
      if (manual) imeStorage.setOrCreate('clipboardStatus', '基础模式：系统剪贴板不可用');
      return;
    }
    if (!manual && !this.clipboardAutoReadEnabled()) return;
    // 长期授权或 PasteButton 成功回调取得的本次前台会话临时授权。两者都
    // 没有时完全不发起 getData；真正的权限仍由系统在 getData 时校验。
    if (!manual && !this.clipboardLongTermGranted() && !this.clipboardSessionGranted) return;
    if (!this.client || !this.context) return;
    if (imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) {
      if (manual) imeStorage.setOrCreate('clipboardStatus', '当前输入框不允许读取剪贴板');
      return;
    }
    if (!this.clipboardLoaded) this.prepareClipboardHistory();
    // 单飞：并发 getData 会撞 27787277/12900003，且后发请求失败时会丢掉先到
    // 的有效结果。手动读取也入队串行（临时授权在整个前台会话有效）。
    if (this.clipboardReadInFlight) {
      this.clipboardReadQueued = true;
      this.clipboardReadQueuedManual = this.clipboardReadQueuedManual || manual;
      return;
    }
    this.clipboardReadInFlight = true;
    const generation = this.generation;
    const modeEpoch = this.modeEpoch;
    const read = ++this.clipboardRead;
    this.clipboardReadOwner = read;
    this.refreshClipboardTask(generation, modeEpoch, read, manual).catch(() => {}).finally(() => {
      if (this.clipboardReadOwner !== read) return;
      this.clipboardReadInFlight = false;
      if (this.clipboardReadQueued) {
        const manualNext = this.clipboardReadQueuedManual;
        this.clipboardReadQueued = false;
        this.clipboardReadQueuedManual = false;
        this.readClipboard(manualNext);
      }
    });
  }

  authorizeClipboard(): void {
    if (!this.requireFullAccess('剪贴板授权')) return;
    if (!this.clipboardAutoReadEnabled()) return;
    if (this.clipboardLongTermGranted()) { this.watchClipboard(); return; }
    // 旧路径：拉起主应用申请长期 READ_PASTEBOARD。保留但不再是唯一入口——
    // 面板内 PasteButton 的一次点击即可完成本次读取，无需先跳主应用。
    // 注意 status 同步置中性文案，避免旧「请先授权」残留盖过真实结果。
    imeStorage.setOrCreate('clipboardStatus', '正在请求剪贴板读取权限…');
    this.context?.startAbility({ bundleName: 'openless.hm.com', abilityName: 'EntryAbility',
      parameters: { requestClipboardPermission: true } }).catch(() => {
      imeStorage.setOrCreate('clipboardStatus', '无法打开授权页面，请打开 OpenLess 应用重试');
    });
  }

  private saveClipboard(): void {
    const history = this.clipboard;
    if (!history || !this.canMutateClipboard()) return;
    const rows = history.list();
    // 内存投影先立即发布：点击/置顶/删除必须即时可见，不能等 Preferences
    // 异步 flush；flush 失败也不能把整个列表清空。
    imeStorage.setOrCreate('clipboardItems', rows);
    if (this.clipboardEpoch < 0) {
      // G6: epoch -1 means this cache never probed the shared store epoch
      // (e.g. loaded before a main-app clear). Never write it back, but keep
      // the in-memory rows and let the load probe the real epoch.
      this.prepareClipboardHistory();
      return;
    }
    const savedEpoch = this.clipboardEpoch;
    const saved = history.serialize();
    const eligible = (): boolean => this.clipboard === history && this.clipboardEpoch === savedEpoch && this.canMutateClipboard();
    this.writeSetting(IME_CLIPBOARD_HISTORY_KEY, saved, () => imeStorage.setOrCreate('clipboardItems', history.list()), (success: boolean) => {
      // 保留内存与 UI；下一次变更会重试落盘。
      if (!success && this.clipboard === history) {
        imeStorage.setOrCreate('clipboardStatus', '剪贴板记录暂未写入本地，列表已保留');
      }
    }, eligible);
  }

  pasteClipboardItem(id: string): void {
    if (!this.requireFullAccess('剪贴板') || imeStorage.get<boolean>('password') || imeStorage.get<boolean>('editorVerified') !== true) return;
    const text = this.clipboard?.get(id);
    if (!text) { imeStorage.setOrCreate('clipboardStatus', '该剪贴板记录不可用，请重新读取'); return; }
    if (!this.client || imeStorage.get<boolean>('pendingCommit')) return;
    const grant = this.restrictedGrant();
    if (!grant) return;
    if (clipboardNeedsPreview(text)) {
      this.clipboardPreview = grant; this.clipboardPreviewId = id; this.clipboardPreviewText = text;
      imeStorage.setOrCreate('clipboardPreviewLease', ++this.clipboardPreviewLease);
      imeStorage.setOrCreate('clipboardPreviewText', text);
      return;
    }
    this.clipboard?.add(text);
    if (this.canMutateClipboard()) this.saveClipboard();
    else imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
    this.insertRestrictedClipboard(text, grant);
  }

  cancelClipboardPreview(expectedLease?: number): void {
    if (expectedLease !== undefined && expectedLease !== this.clipboardPreviewLease) return;
    this.clipboardPreviewLease++;
    this.clipboardPreview = undefined; this.clipboardPreviewId = ''; this.clipboardPreviewText = '';
    imeStorage.setOrCreate('clipboardPreviewText', '');
  }
  confirmClipboardPreview(expectedLease: number): void {
    if (expectedLease !== this.clipboardPreviewLease) return;
    const grant = this.clipboardPreview; const id = this.clipboardPreviewId; const text = this.clipboardPreviewText;
    this.cancelClipboardPreview();
    if (!grant || !this.grantValid(grant) || this.clipboard?.get(id) !== text ||
      imeStorage.get<boolean>('password') || imeStorage.get<boolean>('editorVerified') !== true ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<boolean>('writeInFlight')) return;
    this.clipboard?.add(text);
    if (this.canMutateClipboard()) this.saveClipboard();
    else imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
    this.insertRestrictedClipboard(text, grant);
  }

  copyClipboardItem(id: string): void {
    if (!this.requireFullAccess('剪贴板') || imeStorage.get<boolean>('password') || !imeStorage.get<boolean>('editorVerified')) return;
    const text = this.clipboard?.get(id);
    if (!text) return;
    const grant = this.restrictedGrant();
    if (!grant) return;
    pasteboard.getSystemPasteboard().setData(pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text)).then(() => {
      if (this.grantValid(grant)) imeStorage.setOrCreate('status', '已复制到系统剪贴板');
    }).catch(() => {
      if (this.grantValid(grant)) imeStorage.setOrCreate('status', '复制失败，请重试');
    });
  }

  pinClipboardItem(id: string): void {
    if (!this.mayManageLocalClipboard()) return;
    this.clipboard?.pin(id);
    imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
    if (this.canMutateClipboard()) this.saveClipboard();
  }
  deleteClipboardItem(id: string): void {
    if (!this.mayManageLocalClipboard()) return;
    const text = this.clipboard?.get(id) || '';
    // 删掉的若是当前系统剪贴板内容，记住它，1.5s 轮询不能把它又加回来。
    if (!this.clipboardObservedChange && !this.clipboardObservedText) this.clipboardObservedText = text;
    this.clipboardPendingText = '';
    this.clipboardRead++;
    this.clipboard?.remove(id);
    imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
    if (this.canMutateClipboard()) this.saveClipboard();
  }
  clearClipboardHistory(expectedIds?: string[]): void {
    if (!this.mayManageLocalClipboard()) return;
    this.clipboardPendingText = '';
    if (expectedIds) {
      for (const id of expectedIds) {
        const text = this.clipboard?.get(id) || '';
        if (!this.clipboardObservedChange && !this.clipboardObservedText) this.clipboardObservedText = text;
        this.clipboard?.remove(id);
      }
    } else {
      this.clipboard?.clear();
      const canRefresh = this.fullAccess() && this.clipboardAutoReadEnabled() && this.clipboardLongTermGranted() &&
        this.client !== undefined && imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
      // 清空后若还能读取，立刻静默读一次记住/丢弃当前系统剪贴板内容，
      // 避免 1.5s 轮询把刚清空的当前内容又填回来。
      this.clipboardSuppressNextText = canRefresh;
      if (canRefresh) {
        this.clipboardRead++;
        imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
        if (this.canMutateClipboard()) this.saveClipboard();
        this.refreshClipboard();
        return;
      }
    }
    this.clipboardRead++;
    imeStorage.setOrCreate('clipboardItems', this.clipboard?.list() || []);
    if (this.canMutateClipboard()) this.saveClipboard();
  }

  setPolishMode(mode: string): void {
    if (!this.context || !['raw', 'light', 'structured', 'formal'].includes(mode)) return;
    const generation = this.generation;
    this.voice.setPolishMode(this.context, mode).then(() => {
      if (generation === this.generation) imeStorage.setOrCreate('status', '已更新语音润色模式');
    }).catch((error: Error) => {
      if (generation === this.generation) imeStorage.setOrCreate('status', error.message);
    });
  }

  /**
   * Presents an issued-but-unwritten typed commit for explicit recovery.
   * The payload is never kept: only the user's original composition is shown,
   * and its ack/clear waits for a deliberate user action.
   */
  private preserveRevokedTypedCommit(state: RimeState, client: inputMethodEngine.InputClient,
    generation: number, epoch: number): void {
    if (this.client !== client || this.generation !== generation || epoch !== this.queueEpoch) return;
    this.publish(state);
    // The panel's recovery bar keys on commitNeedsConfirmation.
    imeStorage.setOrCreate('commitNeedsConfirmation', true);
    imeStorage.setOrCreate('status', '原输入待确认；剪贴板粘贴已取消');
  }

  /** These are local editor actions, available in BASIC as well as FULL. */
  clearPreedit(expectedPreedit: string): void {
    if (this.liveQuarantined) return;
    if (this.live) {
      // The pinyin-bar ✕ is an explicit reset to the empty state, so it asks
      // the controller to drop the draft AND its undo (clear_recall) row;
      // the host-text clear path (actorClearField) keeps that row.
      if (expectedPreedit && expectedPreedit === this.liveRaw) this.live.clearField(false, expectedPreedit, false);
      return;
    }
    const revision = this.preeditActionRevision(expectedPreedit);
    if (revision < 0) return;
    this.rimeOperation('clear', '', false, undefined, revision);
  }

  commitRawPreedit(expectedPreedit: string): void {
    const revision = this.preeditActionRevision(expectedPreedit);
    if (revision < 0) return;
    // Existing external operation atomically checks revision, clears composition,
    // and retains the exact raw input as pending until host write/ack succeeds.
    // Never assume a schema's Return key means raw input; never use confirm,
    // which commits the selected Chinese candidate rather than the raw encoding.
    if (this.encoding.length + this.compositionDigits.length > 512) {
      imeStorage.setOrCreate('status', '编码过长，请分段输入');
      return;
    }
    const raw = this.encoding + this.compositionDigits;
    this.compositionDigits = '';
    this.rimeOperation('external', revision.toString() + '@' + raw, false, undefined, revision);
  }

  private preeditActionRevision(expectedPreedit: string): number {
    if (!this.client || !this.rimeSession || !this.encoding || !expectedPreedit ||
      expectedPreedit !== imeStorage.get<string>('preedit') ||
      !imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('password') ||
      !imeStorage.get<boolean>('rimeReady') || imeStorage.get<boolean>('pendingCommit') ||
      imeStorage.get<boolean>('commitNeedsConfirmation') || imeStorage.get<boolean>('writeInFlight') ||
      imeStorage.get<string>('voicePhase') !== 'idle') return -1;
    return this.candidateRevision;
  }

  private rimeOperation(operation: string, argument: string, feedback: boolean = false,
    grant?: RestrictedEditGrant, expectedRevision?: number, expectedCandidate?: CandidateHandle,
    valid: () => boolean = (): boolean => true, finished: () => void = (): void => {}): void {
    if(this.live||this.liveQuarantined){finished();return;}
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const client = this.client;
    if (!client || (grant && !this.grantValid(grant)) || !this.reserveEdit()) { finished(); return; }
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!valid() || generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
      if (expectedCandidate && (expectedCandidate.lease !== this.candidateLease ||
        expectedCandidate.session !== this.rimeSession || expectedCandidate.revision !== this.candidateRevision || this.actorSuspended ||
        !candidateAuthorized(expectedCandidate, imeStorage.get<CandidateHandle[]>('candidateHandles') || []) ||
        (expectedCandidate.external && !this.externalValid(expectedCandidate)) ||
        (!expectedCandidate.external && this.localCandidates[Number(expectedCandidate.token) - this.candidateBase] !== expectedCandidate.text))) return;
      // Explicit preedit actions only affect the encoding the user saw. Earlier
      // queued keys/commits may already have replaced it; do not clear/replay them.
      if (expectedRevision !== undefined &&
        (expectedRevision !== this.candidateRevision ||
          this.preeditActionRevision(imeStorage.get<string>('preedit') || '') < 0)) return;
      // Resolve after preceding key events, not against a stale rendered preedit.
      const switching = operation === 'switchEnglish';
      if (switching) {
        if (!imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('pendingCommit') ||
          imeStorage.get<boolean>('commitNeedsConfirmation') || this.live || this.liveQuarantined) return;
        if (!this.encoding) { this.applyLanguage(false); return; }
        if (this.encoding.length > 512) { imeStorage.setOrCreate('status', '编码过长，请分段输入'); return; }
        operation = 'external';
        argument = this.candidateRevision.toString() + '@' + this.encoding;
      }
      // The grant only gates new writes; the queue itself is never cleared.
      if (grant && !this.grantValid(grant)) return;
      if (operation === 't9' || operation === 't9Query' || (operation === 'backspace' && this.t9Digits)) {
        const digits = operation === 'backspace' ? this.t9Digits.slice(0, -1) :
          operation === 't9' ? this.t9Digits + argument : this.t9Digits;
        if (!this.rimeSession || digits.length > 32 || imeStorage.get<boolean>('pendingCommit')) return;
        const queries: string[] = digits ? await this.t9QueriesFor(digits) : [];
        const query = operation === 't9Query' ? argument : queries[0] || '';
        if (digits && !query) {
          if (generation === this.generation && epoch === this.queueEpoch)
            imeStorage.setOrCreate('status', '该键序无对应拼音，请重新输入');
          return;
        }
        if (digits && !queries.includes(query)) {
          if (generation === this.generation && epoch === this.queueEpoch)
            imeStorage.setOrCreate('status', '九键解码失败，请重新输入');
          return;
        }
        const session = this.rimeSession;
        const current = (): boolean => generation === this.generation && epoch === this.queueEpoch &&
          session === this.rimeSession && client === this.client && !this.live && !this.liveQuarantined;
        if (!current()) return;
        let decoded = await rimeRequest('clear', session);
        for (let i = 0; i < query.length && current() && !decoded.commit; i++) {
          decoded = await rimeRequest('key', session, String(query.charCodeAt(i)));
        }
        if (!current()) return;
        this.t9Digits = digits;
        imeStorage.setOrCreate('t9Queries', queries);
        const t9Prefetch: boolean = !!decoded.input && !decoded.commit;
        const all = t9Prefetch ? await this.prefetchCandidates(decoded) : decoded.candidates;
        if (!current()) return;
        this.finishPublish(decoded, all, 0, t9Prefetch && this.prefetchedHasMore);
        return;
      }
      if (operation === 'backspace' && (!this.rimeSession || !this.encoding)) {
        const ok = await this.deleteText(client, valid);
        console.info('[OpenLess IME] backspace ' + (this.compatibilityEditor ? 'dispatched=' : 'result=') + ok);
        return;
      }
      if (operation === 'space' && !this.encoding) { await this.writeText(client, ' '); return; }
      if (!this.rimeSession) throw new Error('中文引擎未就绪');
      const delimiter = !grant && operation === 'literal' && argument === "'" && this.encoding.length > 0;
      const key = delimiter ? '39' : operation === 'backspace' ? '65288' : operation === 'space' ? '32' : argument;
      let state = await rimeRequest(operation === 'backspace' || operation === 'space' ? 'key' : delimiter ? 'key' : operation === 'literal' ? 'confirm' : operation, this.rimeSession, key);
      if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
      if (switching && !state.commit) {
        const swPrefetch: boolean = !!state.input && !state.commit;
        const swAll = swPrefetch ? await this.prefetchCandidates(state) : state.candidates;
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
        this.finishPublish(state, swAll, 0, swPrefetch && this.prefetchedHasMore);
        return;
      }
      if (state.commit) {
        const typedCode = this.encoding;
        const composedDigits = this.compositionDigits;
        this.compositionDigits = '';
        this.publish(state);
        // Clear the host pinyin preview before inserting the committed
        // candidate: preview must never be finished/committed as raw pinyin.
        this.syncPinyinHostPreview('');
        const wrote = await this.writeText(client, state.commit + composedDigits, grant);
        // A revoked grant only prevents a not-yet-dispatched write. Once the
        // host write was issued, its result is authoritative: a late true must
        // still settle the commit (ack is bookkeeping, not a new edit).
        if (!wrote) {
          if (grant && !this.grantValid(grant)) {
            this.preserveRevokedTypedCommit(state, client, generation, epoch);
            return;
          }
          throw new Error('文字写入未确认，请重试或取消待提交');
        }
        if (this.client !== client || this.generation !== generation || epoch !== this.queueEpoch) return;
        if (!grant && (operation === 'space' || operation === 'select_absolute')) {
          const dir = this.vocabularyDir();
          if (dir) this.vocabulary.remember(dir, state.commit, typedCode);
        }
        // Android parity: record the committed Han tail for next-word
        // association (associationAllowed gates FULL/verified/non-password;
        // restricted clipboard grants never seed it).
        if (!grant) this.recordCommittedAssociation(state.commit);
        state = await rimeRequest('ack', this.rimeSession);
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
        this.publish(state);
        if (!grant && !state.input) this.refreshPredictionAssociation();
        if (grant && !this.grantValid(grant)) return;
      }
      if (operation === 'literal' && !delimiter && argument) {
        const payloadWritten = await this.writeText(client, argument, grant);
        if (!payloadWritten) {
          // Revoked before the payload was dispatched: drop it silently and
          // never replay it later. Genuine failures keep the existing error.
          if (grant && !this.grantValid(grant)) return;
          throw new Error('标点写入失败，请重新选择输入框');
        }
      }
      if ((!grant || this.grantValid(grant)) && generation === this.generation && client === this.client &&
        epoch === this.queueEpoch) {
        // P0 fix: always present the state returned by this operation. The
        // old prefetchedRevision short-circuit trusted finishPublish's value
        // even when localCandidates was empty / encoding drifted, which could
        // drop the whole publish and leave both surfaces blank.
        if (state.input && !state.commit && state.hasNext) {
          const all = await this.prefetchCandidates(state);
          if (generation === this.generation && client === this.client && epoch === this.queueEpoch)
            this.finishPublish(state, all, 0, this.prefetchedHasMore);
        } else {
          this.publish(state);
        }
        if (switching && !state.input && !state.commit) this.applyLanguage(false);
        if (feedback) this.symbolMessage((delimiter ? '已加入拼音「' : this.compatibilityEditor ? '已发送「' : '已输入「') + argument + '」');
      }
    }).catch((error: Error) => {
      console.error('[OpenLess IME] operation=' + operation + ' failed code=' + (error as BusinessError).code);
      if (grant && !this.grantValid(grant)) {
        // Keep the original typed commit recoverable; never retry the payload.
        if (this.client === client && this.generation === generation && epoch === this.queueEpoch &&
          imeStorage.get<boolean>('pendingCommit')) {
          imeStorage.setOrCreate('commitNeedsConfirmation', true);
          imeStorage.setOrCreate('status', '原输入待确认；剪贴板粘贴已取消');
        }
        return;
      }
      if (generation === this.generation && epoch === this.queueEpoch) {
        if (imeStorage.get<boolean>('pendingCommit')) imeStorage.setOrCreate('commitNeedsConfirmation', true);
        imeStorage.setOrCreate('status', error.message);
        if (feedback) this.symbolMessage('未能确认，请检查输入框');
      }
    }).finally(() => { this.pendingEdits--; finished(); });
  }

  selectCandidate(index: number, expectedText: string = ''): void {
    if(this.live||this.liveQuarantined)return;
    // Post-commit association rows live in the same candidates storage;
    // adopt them as literals (never as Rime tokens) and re-query.
    const predictionRows = imeStorage.get<string[]>('predictionRows') || [];
    const predictionText = expectedText || predictionRows[index];
    if (!this.encoding && predictionText && predictionRows.includes(predictionText) && this.choosePredictionRow(predictionText)) return;
    // English predictions live outside Rime candidates; route them first so a
    // tap always replaces the typed word instead of hitting a stale handle.
    const english = imeStorage.get<string[]>('englishCandidates') || [];
    if ((expectedText && english.includes(expectedText)) || english[index] === expectedText) {
      this.englishCandidate(index, expectedText);
      return;
    }
    // Do not drop a visible tap while a background page load is in flight
    // (candidatesLoading). The handle gate below still authorizes the exact
    // displayed slot; the queued Rime op revalidates before dispatch.
    const displayed = imeStorage.get<string[]>('candidates') || [];
    const text = expectedText || displayed[index];
    if (text === undefined || !displayed.includes(text)) return;
    const handles = imeStorage.get<CandidateHandle[]>('candidateHandles') || [];
    let handle: CandidateHandle | undefined = handles[index];
    if (!handle || handle.text !== text) handle = handles.find((h: CandidateHandle) => h.text === text && !h.external);
    if (handle !== undefined) { this.selectCandidateHandle(handle); return; }
    // Drift fallback: indexes shifted under the finger (cloud/vocabulary
    // re-rank). Resolve by exact displayed text against the live Rime page.
    const at = this.localCandidates.indexOf(text);
    if (at < 0 || !this.rimeSession) return;
    const token = String(this.candidateBase + at);
    const fresh: CandidateHandle = {
      session: this.rimeSession, generation: this.generation, lease: this.candidateLease,
      revision: this.candidateRevision, token, text, external: false, source: 'rime',
      contentKey: candidateContentKey('rime', token, text, -1, -1),
      presentationId: this.generation + ':' + this.candidateLease + ':' + candidateContentKey('rime', token, text, -1, -1),
      consumeStart: -1, consumeEnd: -1
    };
    this.rimeOperation('select_absolute', token + '@' + String(this.candidateRevision), false, undefined, undefined, fresh);
  }

  // [jfreeze] Hard cap on locally materialised rows: each extra page walks
  // Rime's lazy candidate table (Menu::GetCandidateAt) and presentCandidates
  // is O(n^2) in rows, so unbounded appends stall the UI thread (expanded
  // grid freeze). 256 rows (~8 pages of 32) is far beyond a screenful;
  // hasNext stays true so the user can keep paging via the native pager.
  private static readonly MAX_LOCAL_CANDIDATES: number = 256;
  loadMoreCandidates(): void {
    if(this.live||this.liveQuarantined)return;
    if (this.loadMoreInFlight) return;
    if (this.localCandidates.length >= InputSession.MAX_LOCAL_CANDIDATES) return;
    // HM-R1: publish() now presents the complete candidate list atomically;
    // a scroll-to-end must not append a second page afterwards (tail flicker).
    if (this.prefetchedRevision === this.candidateRevision && this.candidateRevision >= 0 && this.localCandidates.length > 0) return;
    if (!this.client || !this.rimeSession || !this.encoding || !imeStorage.get<boolean>('hasNext') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('candidatesLoading')) return;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const revision = this.candidateRevision;
    const input = this.encoding;
    const session = this.rimeSession;
    if (!this.reserveEdit()) { return; }
    this.loadMoreInFlight = true;
    imeStorage.setOrCreate('candidatesLoading', true);
    this.queue = this.queue.then(async (): Promise<void> => {
      if (generation !== this.generation || epoch !== this.queueEpoch || revision !== this.candidateRevision) return;
      const offset = this.candidateBase + this.localCandidates.length;
      const state = await rimeRequest('candidates', session, offset.toString() + '@' + revision.toString());
      if (generation !== this.generation || epoch !== this.queueEpoch || session !== this.rimeSession) return;
      if (state.input !== input || state.commit) {
        this.publish(state);
        return;
      }
      if (state.revision !== revision || state.candidateOffset !== offset) throw new Error('候选版本已变化');
      this.localCandidates = this.localCandidates.concat(state.candidates).slice(0, InputSession.MAX_LOCAL_CANDIDATES);
      this.candidatesAppended = true;
      this.cloudChoices = this.cloudChoices.filter((text: string) => !this.localCandidates.includes(text));
      this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
      imeStorage.setOrCreate('hasNext', state.candidateHasNext === true && state.candidates.length > 0);
    }).catch(() => {
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('status', '候选加载失败，可再次滑动重试');
    }).finally(() => {
      this.pendingEdits--;
      this.loadMoreInFlight = false;
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('candidatesLoading', false);
    });
  }
  space(): void { this.playKeySound(); if(this.liveQuarantined)return;if(this.live){this.live.space();return;}if(!imeStorage.get<boolean>('chinese'))this.clearEnglishWord();this.rimeOperation('space', ''); }
  page(next: boolean): void { this.rimeOperation('key', next ? '65366' : '65365'); }
  toggleLanguage(): void {
    if(this.liveQuarantined)return;
    const chinese = !imeStorage.get<boolean>('chinese');
    if (!chinese && this.live && !this.live.canHandoff()) {
      const controller = this.live;
      const generation = this.generation;
      controller.commitRawForLanguageSwitch().then((ok: boolean) => {
        if (ok && generation === this.generation && this.live === controller && controller.canHandoff() &&
          !this.liveQuarantined) this.applyLanguage(false);
      }).catch(() => {});
      return;
    }
    if (!chinese && !this.live && (this.encoding || this.pendingEdits)) {
      this.rimeOperation('switchEnglish', '');
      return;
    }
    if(this.live&&!this.live.canHandoff()){imeStorage.setOrCreate('status','请先确认事务草稿');return;}
    this.applyLanguage(chinese);
  }

  private applyLanguage(chinese: boolean): void {
    this.clearEnglishWord();
    this.stopLive();
    this.cloudEpoch++;
    clearTimeout(this.cloudTimer);
    imeStorage.setOrCreate('chinese', chinese);
    if (this.rimeSession) this.rimeOperation('clear', '');
    this.maybeStartLive();
  }

  enter(): void {
    this.playKeySound('function');
    if(this.liveQuarantined)return;
    if(this.live){const controller=this.live;if(!controller.canHandoff()){if(controller.hasDraft())controller.confirm();else imeStorage.setOrCreate('status','事务输入准备中，请稍后');return;}controller.handoff().then((ok:boolean)=>{if(ok&&this.live===controller){this.stopLive();this.enter();}}).catch(()=>{});return;}
    const action = this.action;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    this.perform('enter', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (this.encoding && this.rimeSession) {
        const state = await rimeRequest('key', this.rimeSession, '65293');
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return false;
        const composedDigits = this.compositionDigits;
        if (state.commit) this.compositionDigits = '';
        this.publish(state);
        if (state.commit) {
          this.syncPinyinHostPreview('');
          if (!await this.writeText(client, state.commit + composedDigits)) return false;
          this.recordCommittedAssociation(state.commit);
          if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return false;
          const acknowledged = await rimeRequest('ack', this.rimeSession);
          if (generation === this.generation && client === this.client && epoch === this.queueEpoch) { this.publish(acknowledged); if (!acknowledged.input) this.refreshPredictionAssociation(); }
        }
        return true;
      }
      return action === inputMethodEngine.ENTER_KEY_TYPE_UNSPECIFIED || action === inputMethodEngine.ENTER_KEY_TYPE_NEWLINE ?
        await this.writeText(client, '\n') : await this.sendAction(client, action);
    });
  }

  retryCommit(): void { this.rimeOperation('state', ''); }
  cancelPendingCommit(): void { this.recoverPending('clear'); }
  acknowledgePendingCommit(): void { this.recoverPending('ack'); }

  private recoverPending(operation: string): void {
    if (!imeStorage.get<boolean>('pendingCommit') || !this.client || !this.rimeSession) return;
    const generation = this.generation;
    const session = this.rimeSession;
    const epoch = ++this.queueEpoch;
    this.writeId++;
    this.expectedText = undefined;
    this.confirmWrite = undefined;
    imeStorage.setOrCreate('writeInFlight', false);
    this.queue = rimeRequest(operation, session).then((state: RimeState): void => {
      if (generation === this.generation && session === this.rimeSession && epoch === this.queueEpoch) this.publish(state);
    }).catch(() => {
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('status', '恢复失败，请重新选择输入框');
    });
  }

  async startVoice(holdToTalk: boolean = false): Promise<void> {
    const context = this.context;
    const client = this.client;
    if (!context || !client || !this.voiceAllowed() || imeStorage.get<string>('voicePhase') !== 'idle') return;
    this.voiceWriteConsumed = false;
    this.voiceDetachedHold = false;
    this.voiceLockedHold = false;
    imeStorage.setOrCreate('voiceLockedHold', false);
    this.voiceSlideTarget = '';
    imeStorage.setOrCreate('voiceSlideTarget', '');
    this.voiceIntent = '';
    this.voiceAutoConfirm = false;
    if (!imeStorage.get<boolean>('editorVerified')) {
      imeStorage.setOrCreate('status', '当前输入框不支持语音，请在系统原生应用中使用');
      return;
    }
    if (imeStorage.get<boolean>('pendingCommit')) { imeStorage.setOrCreate('status', '请先重新确认待写入的候选词'); return; }
    if (this.encoding || imeStorage.get<string>('preedit')) {
      imeStorage.setOrCreate('status', '请先确认当前拼音编码，再开始语音');
      return;
    }
    if (!this.requireFullAccess('语音输入')) return;
    const generation = this.generation;
    const queueEpoch = this.queueEpoch;
    const voiceGeneration = ++this.voiceGeneration;
    this.voiceStreaming = imeStorage.get<boolean>('actorEnabled') === true && imeStorage.get<boolean>('speechDraftEnabled') === true;
    this.voiceReleaseRequested = false;
    imeStorage.setOrCreate('voiceHolding', holdToTalk);
    imeStorage.setOrCreate('voicePhase', 'starting');
    imeStorage.setOrCreate('voiceText', '');
    imeStorage.setOrCreate('speechSuggestion', '');
    imeStorage.setOrCreate('speechWords', []);
    imeStorage.setOrCreate('speechWordRevision', '');
    imeStorage.setOrCreate('status', '正在准备麦克风');
    try {
      if(this.live){const controller=this.live;if(!controller.canHandoff())throw new Error('请先确认事务草稿/检查未知结果');if(!await controller.handoff())throw new Error('事务输入未移交');if(this.live===controller)this.stopLive();}
      if(this.liveQuarantined)throw new Error('请检查文本后重新聚焦');
      await this.queue;
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
        client !== this.client || queueEpoch !== this.queueEpoch) return;
      const session = this.rimeSession;
      if (session) {
        const cleared = await rimeRequest('clear', session);
        // Validate before publishing: a late native clear must not erase a new
        // editor's preedit/status after detach, cancellation or mode revocation.
        if (generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
          client !== this.client || queueEpoch !== this.queueEpoch || session !== this.rimeSession) return;
        this.publish(cleared);
      }
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
        client !== this.client || queueEpoch !== this.queueEpoch || session !== this.rimeSession) return;
      if (!this.requireFullAccess('语音输入')) { this.cancelVoice(); return; }
      if (this.voiceReleaseRequested) {
        // Released before the microphone started: finish cleanly without
        // opening a recording or letting stopVoice run against a missing run.
        this.voiceAutoConfirm = false;
        imeStorage.setOrCreate('voicePhase', 'idle');
        imeStorage.setOrCreate('voiceHolding', false);
        imeStorage.setOrCreate('status', '语音已取消');
        return;
      }
      this.voiceGrant = this.restrictedGrant();
      this.voiceCaret = this.selectionBegin;
      // jpreview: 宿主预编辑所有者在这次录音开始时锚定（开关默认关）。
      // alive 四钉：同一 client + editor generation + voiceGeneration + grant 仍有效。
      {
        const gen = this.generation;
        const vGen = this.voiceGeneration;
        const grant = this.voiceGrant;
        const enabled = imeStorage.get<boolean>('speechHostPreviewEnabled') === true && this.voiceStreaming;
        this.voiceHostPreviewRevision = 0;
        this.voiceHostPreview = new HarmonyVoicePreview(client,
          (): VoiceHostSnapshot | undefined => this.voiceHostSnapshot(),
          (): boolean => this.client === client && this.generation === gen &&
            this.voiceGeneration === vGen && grant !== null && this.voiceGrant === grant && this.grantValid(grant) &&
            this.voiceAllowed(), enabled);
      }
      await this.voice.start(context, (level: number) => {
        if (generation === this.generation && voiceGeneration === this.voiceGeneration) imeStorage.setOrCreate('voiceLevel', level);
      }, (message: string) => {
        if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
          imeStorage.setOrCreate('voicePhase', 'idle');
          imeStorage.setOrCreate('voiceHolding', false);
          imeStorage.setOrCreate('status', '语音提示：' + message);
        }
      }, this.voiceStreaming ? (frame: SpeechFrame): void => {
        const phase = imeStorage.get<string>('voicePhase') || 'idle';
        if (generation !== this.generation || voiceGeneration !== this.voiceGeneration || frame.revoked ||
          !['starting', 'recording', 'processing', 'review'].includes(phase)) return;
        imeStorage.setOrCreate('voiceText',frame.text);
        // jpreview: 真实 partial 路径 —— 同步写入宿主编辑区预编辑（开关+支持门控由
        // 所有者内部fail-closed把关；不在此 await 网络，40ms轮询丢帧可容忍）。
        if (client === this.client && generation === this.generation && voiceGeneration === this.voiceGeneration) {
          this.applyVoiceHostPreview(frame.text);
        }
        if (phase === 'review' && !this.canInsertVoice(frame.text)) this.previewVoice();
        imeStorage.setOrCreate('speechSuggestion',frame.suggestion || '');
        imeStorage.setOrCreate('speechWords',frame.revoked?[]:(frame.words||[]));
        imeStorage.setOrCreate('speechWordRevision',frame.revision);
      } : undefined, generation, ():boolean => this.voiceAllowed()&&generation===this.generation&&voiceGeneration===this.voiceGeneration);
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration) return;
      // Released while the microphone was still starting: stop exactly once
      // now that the run exists (releaseVoiceHold deferred to this point).
      if (this.voiceReleaseRequested) {
        if (imeStorage.get<string>('voicePhase') === 'starting') await this.stopVoice(this.voiceIntent);
        return;
      }
      if (imeStorage.get<string>('voicePhase') !== 'starting') return;
      imeStorage.setOrCreate('voicePhase', 'recording');
      imeStorage.setOrCreate('status', holdToTalk ? '正在录音，松开空格识别并输入' : '正在录音，点结束识别并输入');
    } catch (error) {
      this.voiceAutoConfirm = false;
      if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
        const phase = imeStorage.get<string>('voicePhase');
        if (phase === 'starting' || phase === 'recording') {
          imeStorage.setOrCreate('voicePhase', 'idle');
          imeStorage.setOrCreate('voiceHolding', false);
          imeStorage.setOrCreate('status', '语音提示：' + (error as Error).message);
        }
      }
    }
  }

  /** Android Target.HOLD: keep recording after the finger lifts. */
  lockVoiceHold(): void {
    if (!imeStorage.get<boolean>('voiceHolding') && !this.voiceDetachedHold) return;
    this.voiceLockedHold = true;
    this.voiceDetachedHold = false;
    imeStorage.setOrCreate('voiceHolding', false);
    imeStorage.setOrCreate('voiceLockedHold', true);
    imeStorage.setOrCreate('status', '正在录音，保持录音中，点按结束');
  }

  /** True while a slide-up HOLD keeps this take alive after finger lift. */
  voiceHoldLocked(): boolean { return this.voiceLockedHold; }

  /** Publish the live slide-up target for highlight ('polish'|'cancel'|'translate'|'hold'|''). */
  setVoiceSlideTarget(target: string): void {
    if (this.voiceSlideTarget === target) return;
    this.voiceSlideTarget = target;
    imeStorage.setOrCreate('voiceSlideTarget', target);
  }

  /** Android releasePanelVoice/onVoiceRelease parity: apply a finished slide-up. holding=true keeps recording (stay/voice page), translate/polish/cancel end it by the same chain as a plain stop with that intent. */
  applyVoiceSlideTarget(target: string): void {
    const phase = imeStorage.get<string>('voicePhase') || 'idle';
    if (!['starting', 'recording'].includes(phase)) return;
    this.setVoiceSlideTarget('');
    if (target === 'hold') { this.lockVoiceHold(); return; }
    if (target === 'cancel') { this.cancelVoice(); return; }
    if (target === 'polish') { this.releaseVoiceHold('polish'); return; }
    if (target === 'translate') { this.releaseVoiceHold('translate'); return; }
  }

  releaseVoiceHold(intent: string = ''): void {
    // A locked （保持） take ignores stray releases: lifting the finger after
    // HOLD must not stop it. An explicit stop (mic tap / space tap) goes
    // through stopVoice directly, never here.
    if (this.voiceLockedHold) return;
    if (!imeStorage.get<boolean>('voiceHolding') && !this.voiceDetachedHold) return;
    if (intent === 'cancel') { this.cancelVoiceHold(); return; }
    // HM-T3 (3): releasing the hold with no explicit gesture ends recording
    // by default, runs the polish pass, and inserts the polished text directly
    // into the focused editor (no upward three-way swipe required).
    const defaultRelease = intent === '';
    this.voiceIntent = defaultRelease ? 'polish' : intent;
    this.voiceAutoConfirm = defaultRelease;
    imeStorage.setOrCreate('voiceHolding', false);
    this.voiceDetachedHold = false;
    this.voiceReleaseRequested = true;
    // Phase `starting` is owned by startVoice(): it observes the release flag
    // and calls stopVoice() once the run exists, so one release can never
    // double-stop the same VoiceClient run (or stop before it is created).
    if (imeStorage.get<string>('voicePhase') === 'recording') this.stopVoice(this.voiceIntent);
  }

  /** Panel unmount while holding: do not cancel recording the user is still holding. */
  detachVoiceHold(): void {
    if (imeStorage.get<boolean>('voiceHolding')) this.voiceDetachedHold = true;
  }

  cancelVoiceHold(): void {
    if (imeStorage.get<boolean>('voiceHolding') || this.voiceLockedHold) this.cancelVoice();
  }

  recordingStyles(): Promise<RecordingStyle[]> { return this.voice.recordingStyles(); }

  async stopVoice(intent: string = '', choice: string = ''): Promise<void> {
    if(!this.voiceAllowed()){this.cancelVoice();return;}
    const phaseNow = imeStorage.get<string>('voicePhase');
    if (phaseNow !== 'recording' && !(phaseNow === 'starting' && this.voiceReleaseRequested)) return;
    const generation = this.generation;
    const voiceGeneration = this.voiceGeneration;
    imeStorage.setOrCreate('voicePhase', 'processing');
    imeStorage.setOrCreate('voiceLevel', 0);
    imeStorage.setOrCreate('status', '正在识别');
    try {
      if (intent === 'polish' || intent === 'translate') this.voiceIntent = intent;
      const result = await this.voice.stop(this.voiceIntent, choice);
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration) return;
      if (!this.requireFullAccess('语音输入')) {
        imeStorage.setOrCreate('voicePhase', 'idle');
        imeStorage.setOrCreate('voiceText', '');
        return;
      }
      if(!this.voiceAllowed()){this.cancelVoice();return;}
      this.voiceLockedHold = false;
      imeStorage.setOrCreate('voiceLockedHold', false);
      this.setVoiceSlideTarget('');
      if (this.voiceIntent) {
        this.voice.revokeDraft();
        imeStorage.setOrCreate('speechWords', []);
        imeStorage.setOrCreate('speechWordRevision', '');
      }
      const text = result.polishedText || result.rawText;
      const autoConfirm = this.voiceAutoConfirm;
      this.voiceAutoConfirm = false;
      imeStorage.setOrCreate('voiceText', text);
      // jpreview: 最终文本到达时以精确区间刷新宿主预览（润色/翻译意图的最终文本同样
      // 以预览形态呈现，用户确认后 finish 一次；放弃则 cancel 路径①清空)。
      if (text) this.applyVoiceHostPreview(text);
      if (text && !this.canInsertVoice(text)) { this.previewVoice(); return; }
      imeStorage.setOrCreate('voicePhase', text ? 'review' : 'idle');
      imeStorage.setOrCreate('status', text ? '正在写入识别结果' : '语音提示：未识别到文字，请重新录音');
      // Ordinary dictation auto-inserts, streaming or not; a hold-release
      // default polish take also auto-inserts its polished result. Explicit
      // polish/translate gestures keep the manual review step.
      if (text && (!this.voiceIntent || autoConfirm)) this.confirmVoice();
      else if (text) imeStorage.setOrCreate('status','草稿已落定，请确认写入；迟到建议不自动替换');
    } catch (error) {
      this.voiceAutoConfirm = false;
      if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
        imeStorage.setOrCreate('voicePhase', 'idle');
        imeStorage.setOrCreate('status', '语音提示：' + (error as Error).message);
      }
    }
  }

  private invalidateVoiceTarget(): void {
    // jpreview: 外部选区/文本变化先撤销宿主预览所有权。未写入时无操作；
    // 已写入且文档仍匹配自维护形态时路径①清空预览区，文档已变则标记丢失、禁止盲删。
    if (this.voiceHostPreview?.isTouched() && !this.voiceHostPreview.observeExternal()) {
      imeStorage.setOrCreate('status', '编辑器已变化，语音预览已失效且未自动恢复');
    }
    this.voice.revokeDraft();
    this.voiceGrant = null;
    if (imeStorage.get<string>('voicePhase') === 'review') this.previewVoice();
  }

  // jpreview: 只读文档快照（普通文本读回）。读不到/光标异常返回 undefined，
  // 所有者据此 fail-closed 回退键盘预览，绝不猜测区间。
  private voiceHostSnapshot(): VoiceHostSnapshot | undefined {
    const client = this.client;
    if (!client) return undefined;
    try {
      const cursor = client.getTextIndexAtCursorSync();
      if (cursor < 0 || cursor > 8192) return undefined;
      const before = client.getForwardSync(Math.min(cursor, 4096));
      if (before === undefined || before.length !== cursor) return undefined;
      const after = client.getBackwardSync(Math.min(4096 - before.length, 4096));
      if (after === undefined) return undefined;
      const document = before + after;
      if (document.length > 4096) return undefined;
      return { document: document, cursor: cursor, begin: this.selectionBegin, end: this.selectionEnd };
    } catch (_) { return undefined; }
  }

  private setPinyinHostPreviewFlag(on: boolean): void {
    if (imeStorage.get<boolean>('pinyinHostPreview') !== on) imeStorage.setOrCreate('pinyinHostPreview', on);
  }

  private clearPinyinHostPreview(): void {
    const owner = this.pinyinHostPreview;
    if (owner?.isTouched()) owner.clear();
    this.pinyinHostPreview = undefined;
    this.pinyinHostPreviewClient = undefined;
    this.setPinyinHostPreviewFlag(false);
  }

  private pinyinPreviewAllowed(): boolean {
    if (!this.client || this.live || this.liveQuarantined) return false;
    if (imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) return false;
    if ((imeStorage.get<string>('voicePhase') || 'idle') !== 'idle') return false;
    if (this.voiceHostPreview?.isTouched()) return false;
    return true;
  }

  // Sync the current pinyin preedit into the target editor through the preview
  // API; empty preedit clears the exact owned preview range (never finish).
  private syncPinyinHostPreview(preedit: string): void {
    if (!this.pinyinPreviewAllowed()) {
      this.clearPinyinHostPreview();
      return;
    }
    const client = this.client as inputMethodEngine.InputClient;
    if (this.pinyinHostPreviewClient !== client) {
      if (this.pinyinHostPreview?.isTouched()) this.pinyinHostPreview.clear();
      this.pinyinHostPreviewClient = client;
      this.pinyinHostPreview = undefined;
      this.setPinyinHostPreviewFlag(false);
    }
    if (!preedit) {
      const owner = this.pinyinHostPreview;
      if (owner?.isTouched() && owner.clear()) {
        const before = owner.beforeText();
        this.observedText = before.length <= 4096 ? before : undefined;
      }
      this.setPinyinHostPreviewFlag(false);
      return;
    }
    let owner = this.pinyinHostPreview;
    if (owner === undefined) {
      owner = new PinyinHostPreview(client, (): boolean =>
        this.client === client && this.pinyinPreviewAllowed());
      this.pinyinHostPreview = owner;
    }
    if (owner.isLost()) {
      this.setPinyinHostPreviewFlag(false);
      return;
    }
    const first = !owner.isTouched();
    if (first && (this.selectionBegin < 0 || this.selectionBegin !== this.selectionEnd)) {
      this.setPinyinHostPreviewFlag(false);
      return;
    }
    if (!owner.apply(preedit)) {
      this.setPinyinHostPreviewFlag(false);
      return;
    }
    if (first) {
      const anchor = owner.anchor();
      this.selectionBegin = anchor;
      this.selectionEnd = anchor;
      const before = owner.beforeText();
      this.observedText = before.length <= 4096 ? before : undefined;
    }
    this.setPinyinHostPreviewFlag(true);
  }

  // jpreview: 录音中把最新 partial 同步写入宿主预览区（仅开关开且支持时）。
  // 失败一律只回退键盘内预览（voiceText 显示源不变），绝不改走 insertText。
  private applyVoiceHostPreview(text: string): void {
    const owner = this.voiceHostPreview;
    const generation = this.generation;
    const voiceGeneration = this.voiceGeneration;
    const client = this.client;
    const grant = this.voiceGrant;
    const phase = imeStorage.get<string>('voicePhase') || 'idle';
    if (!owner || !client || !grant || !this.voiceAllowed() ||
      !['starting', 'recording', 'processing', 'review'].includes(phase)) return;
    if (!this.grantValid(grant) || grant.client !== client || generation !== this.generation ||
      voiceGeneration !== this.voiceGeneration || !this.canInsertVoice(text)) {
      if (owner.isTouched()) owner.clearPreview();
      return;
    }
    const revision = ++this.voiceHostPreviewRevision;
    owner.apply(revision, text);
  }

  // Plain keyboard insertion only. Never grants selection replacement, undo or
  // semantic evidence to HarmonyImeLivePort. Ordinary editors (already
  // verified, non-password, no live composition) auto-insert: a collapsed
  // caret is preferred, but an unobserved caret (-1) or a host-reported
  // selection is not proof the field is special — insertText replaces the
  // current selection just like ordinary typing does.
  private canInsertVoice(text: string): boolean {
    const grant = this.voiceGrant;
    if (!grant || !this.grantValid(grant) || !this.voiceAllowed() || this.live || this.compatibilityEditor ||
      !text || text.length > 4096 || this.encoding || imeStorage.get<string>('preedit') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('writeInFlight')) return false;
    if (this.voiceCaret >= 0 && (this.selectionBegin !== this.selectionEnd)) return false;
    try {
      const attr = grant.client.getEditorAttributeSync();
      if (attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD ||
        attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD_NUMBER ||
        attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK ||
        attr.inputPattern === inputMethodEngine.PATTERN_NEW_PASSWORD) return false;
      if (attr.inputPattern !== inputMethodEngine.PATTERN_TEXT && this.plainBundle) return false;
    } catch (_) { return false; }
    return true;
  }

  private previewVoice(): void {
    imeStorage.setOrCreate('voicePhase', 'preview_only');
    imeStorage.setOrCreate('status', '仅预览：内容过长或无法确认普通输入位置，可复制全文');
  }

  async copyVoice(): Promise<void> {
    const phase = imeStorage.get<string>('voicePhase');
    const text = imeStorage.get<string>('voiceText') || '';
    if ((phase !== 'preview_only' && phase !== 'outcome_unknown') || !text || !this.fullAccess() ||
      this.privacyRestricted() || !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    const id = this.voiceGeneration;
    try {
      await pasteboard.getSystemPasteboard().setData(pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text));
      if (id === this.voiceGeneration) imeStorage.setOrCreate('status', '已复制全文');
    } catch (_) { if (id === this.voiceGeneration) imeStorage.setOrCreate('status', '复制失败，草稿已保留'); }
  }

  confirmVoice(): void {
    if (this.voiceWriteConsumed || imeStorage.get<string>('voicePhase') !== 'review') return;
    // jpreview: 若宿主预览已写入，本次确认由所有者 finish 一次上屏完成（在下方队列内
    // 与一切门控复检后分发），禁止 insertTextSync 双写；从未写入则完全走原路径。
    if (!this.voiceAllowed() || !this.fullAccess()) { this.cancelVoice(); return; }
    const text = imeStorage.get<string>('voiceText') || '';
    const grant = this.voiceGrant;
    if (!grant || !this.canInsertVoice(text) || !this.reserveEdit()) { this.previewVoice(); return; }
    const id = this.voiceGeneration;
    imeStorage.setOrCreate('voicePhase', 'inserting');
    this.voice.revokeDraft();
    this.queue = this.queue.then(async (): Promise<void> => {
      if (id !== this.voiceGeneration || imeStorage.get<string>('voicePhase') !== 'inserting') return;
      if (grant !== this.voiceGrant || !this.canInsertVoice(text)) { this.previewVoice(); return; }
      let ok = false;
      let hostUnknown = false;
      try {
        // Consume at dispatch. Synchronous dispatch on ordinary editors is
        // the same path the live port and ink anchor already use; the async
        // ack is only corroboration, never a second dispatch.
        this.voiceWriteConsumed = true;
        // jpreview: 已写入宿主预览时用 finish 上屏一次（最终文本先精确写入预览区）；
        // finish 失败/丢失为 outcome_unknown，绝不补 insertText（防双写）。
        const host = this.voiceHostPreview;
        const hostResult = host && grant.client === this.client && host.isTouched() ? host.finishWith(text) : 'not_started';
        if (hostResult === 'finished') {
          ok = true;
        } else if (hostResult === 'unknown') {
          hostUnknown = true;
          ok = false;
        } else {
          grant.client.insertTextSync(text); // jvoiceh: 同步成功即上屏一次，不再补发 insertText（防双写）
          ok = true;
        }
      } catch (_) {
        if (hostUnknown) {
          ok = false;
        } else {
          // 仅同步分发抛错时才走异步 insertText 一次；仍受 voiceWriteConsumed 门控。
          try { ok = await grant.client.insertText(text); } catch (__) { ok = false; }
        }
      }
      if (id !== this.voiceGeneration || grant.generation !== this.generation) {
        this.voiceHostPreview = undefined;
        return;
      }
      this.voiceHostPreview = undefined;
      if (ok === true) {
        imeStorage.setOrCreate('voiceText', '');
        imeStorage.setOrCreate('status', '可输入');
        imeStorage.setOrCreate('voicePhase', 'idle');
      } else {
        this.liveQuarantined = true;
        this.queueEpoch++;
        imeStorage.setOrCreate('actorBlocked', true);
        imeStorage.setOrCreate('status', '写入结果未知，请检查文本并重新聚焦，不会重试');
        imeStorage.setOrCreate('voicePhase', 'outcome_unknown');
      }
      this.voice.cancel().catch(() => {});
    }).catch(() => { if (id === this.voiceGeneration && !this.voiceWriteConsumed) this.previewVoice(); })
      .finally(() => { this.pendingEdits--; });
  }

  cancelVoice(): void {
    const phase = imeStorage.get<string>('voicePhase');
    // jpreview: 取消时先用路径①按精确区间清空宿主预览区（严禁用 finish 冒充清除），
    // 再清本地草稿；文档已变时 clearPreview 标记丢失、绝不盲删。
    if (this.voiceHostPreview?.isTouched()) this.voiceHostPreview.clearPreview();
    this.voiceHostPreview = undefined;
    this.voiceLockedHold = false;
    imeStorage.setOrCreate('voiceLockedHold', false);
    this.setVoiceSlideTarget('');
    this.voiceDetachedHold = false;
    this.voiceAutoConfirm = false;
    this.voiceGeneration++;
    this.voiceGrant = null;
    this.voiceReleaseRequested = false;
    this.voice.cancel().catch(() => {});
    imeStorage.setOrCreate('voicePhase', 'idle');
    imeStorage.setOrCreate('voiceHolding', false);
    imeStorage.setOrCreate('voiceText', '');
    imeStorage.setOrCreate('speechWords', []);
    imeStorage.setOrCreate('speechWordRevision', '');
    imeStorage.setOrCreate('voiceLevel', 0);
    if (phase !== 'idle') imeStorage.setOrCreate('status', '录音已取消');
  }

  /**
   * Photo input (Android ImeCameraOcrOverlay parity). The IME extension has
   * no UIAbility, so the system camera is launched from ImePhotoCaptureAbility
   * (main-app process); the JPEG lands in the shared data-group sandbox and
   * this session OCRs it with the system CoreVisionKit text recognition
   * service. Result blocks stay editable here; nothing reaches the host
   * editor until the user taps 直接上屏 / 润色后上屏.
   */
  private photoSequence: number = 0;
  private photoBlocksData: ImeOcrBlock[] = [];
  // Editor the capture was launched from (Android photoCaptureEditor parity:
  // packageName+fieldId). Harmony EditorAttribute offers bundleName+windowId,
  // and this.client identity + attach generation distinguish two fields in
  // the same window, which bundle/window alone cannot. Captured synchronously
  // in openPhotoCapture (attributes may still be resolving); refreshed to the
  // verified attributes once they land for the same generation. photoCommit
  // refuses unless the live editor still matches: a Commit must never land in
  // a different field than the one the photo was taken for.
  private photoEditorGeneration: number = -1;
  private photoEditorClient: inputMethodEngine.InputClient | undefined = undefined;
  private photoEditorBundle: string = '';
  private photoEditorWindow: number = -1;
  private photoEditorPattern: number = -1;
  private photoCommitInFlight: boolean = false;
  // 282 ticket: the launch fingerprint that survives detach/attach.
  // EditorAttribute has no field id (bundle+window+pattern cannot tell
  // two fields in one window apart), and a camera round-trip always
  // re-attaches with a NEW generation/client — the old same-object gate
  // therefore rejected every post-camera commit ("上屏无效"). The ticket
  // instead pins the launch editor by (bundle, window, pattern,
  // whole-text fingerprint, selection). Depth: observedText is capped
  // at 4096 chars in observeText, so longer fields fingerprint as
  // UNKNOWN and fall back to clipboard (fail closed, never guess).
  private photoTicketGeneration: number = -1;
  private photoTicketSequence: number = 0;
  private photoTicketBundle: string = '';
  private photoTicketWindow: number = -1;
  private photoTicketPattern: number = -1;
  private photoTicketText: string | undefined = undefined;
  private photoTicketSelBegin: number = -1;
  private photoTicketSelEnd: number = -1;
  private photoTicketDispatched: boolean = false;

  /** Verified editor identity for the current attach, or '' when unknown. */
  private currentEditorIdentity(): string {
    const attr = this.editorAttributeSync();
    if (!attr) return '';
    const bundle: string = attr.bundleName || '';
    const win: number = typeof attr.windowId === 'number' ? attr.windowId : -1;
    return bundle + '|' + win + '|' + attr.inputPattern;
  }

  private editorAttributeSync(): inputMethodEngine.EditorAttribute | undefined {
    const client = this.client;
    if (!client) return undefined;
    try { return client.getEditorAttributeSync(); } catch (_) { return undefined; }
  }

  private bindPhotoEditor(): void {
    const client = this.client;
    this.photoEditorGeneration = this.generation;
    this.photoEditorClient = client;
    const attr = this.editorAttributeSync();
    this.photoEditorBundle = attr ? (attr.bundleName || '') : '';
    this.photoEditorWindow = attr && typeof attr.windowId === 'number' ? attr.windowId : -1;
    this.photoEditorPattern = attr ? attr.inputPattern : -1;
    // 282: mint the durable ticket alongside the legacy pin. The ticket
    // fingerprint is the full observed field text at launch (undefined
    // when the field is longer than the 4096 observation cap or has not
    // been reported yet -> commit will fail closed to clipboard).
    this.photoTicketGeneration = this.generation;
    this.photoTicketSequence = ++this.photoSequence;
    this.photoTicketBundle = this.photoEditorBundle;
    this.photoTicketWindow = this.photoEditorWindow;
    this.photoTicketPattern = this.photoEditorPattern;
    this.photoTicketText = this.observedText;
    this.photoTicketSelBegin = this.selectionBegin;
    this.photoTicketSelEnd = this.selectionEnd;
    this.photoTicketDispatched = false;
  }

  /**
   * 282 decision: may a held OCR commit land in the live editor?
   * 'wait'  — session not re-established yet (no client / attributes not
   *           verified yet / observation not back): hold, never drop.
   * 'commit'— live editor provably the ticket editor: same bundle/
   *           window/pattern AND same whole-text fingerprint (which,
   *           unlike bundle+window, distinguishes fields within a
   *           window). A re-attach with new generation/client is the
   *           normal camera return and is allowed when the fingerprint
   *           matches; without a ticket fingerprint -> clipboard.
   * 'clipboard' — different editor, sensitive field, unknown
   *           fingerprint, or already dispatched once: never insert,
   *           never resend; caller copies the text.
   */
  private photoLiveFingerprint(): PhotoEditorFingerprint | null {
    const attr = this.editorAttributeSync();
    if (!attr) return null;
    return {
      bundle: attr.bundleName || '',
      window: typeof attr.windowId === 'number' ? attr.windowId : -1,
      pattern: attr.inputPattern,
      text: this.observedText,
      selBegin: this.selectionBegin,
      selEnd: this.selectionEnd,
    };
  }

  private photoTicketDecision(): string {
    if (this.photoTicketGeneration < 0) return 'clipboard';
    const ticket: PhotoEditorFingerprint = {
      bundle: this.photoTicketBundle,
      window: this.photoTicketWindow,
      pattern: this.photoTicketPattern,
      text: this.photoTicketText,
      selBegin: this.photoTicketSelBegin,
      selEnd: this.photoTicketSelEnd,
    };
    const live: PhotoEditorFingerprint | null = this.photoLiveFingerprint();
    let passwordPattern: boolean = false;
    if (live) {
      passwordPattern = [
        inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
        inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD,
      ].includes(live.pattern);
      if (this.plainBundle && live.pattern !== inputMethodEngine.PATTERN_TEXT) passwordPattern = true;
    }
    return photoTicketDecide(
      ticket, live, !!this.client,
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password'),
      this.compatibilityEditor, passwordPattern, this.photoTicketDispatched);
  }

  private clearPhotoTicket(): void {
    this.photoTicketGeneration = -1;
    this.photoTicketText = undefined;
    this.photoTicketSelBegin = -1;
    this.photoTicketSelEnd = -1;
    this.photoTicketDispatched = false;
  }

  /** 282 clipboard last-resort for a held OCR commit (mirrors Android). */
  private async copyOcrTextToClipboard(text: string): Promise<void> {
    try {
      await pasteboard.getSystemPasteboard().setData(
        pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text));
    } catch (_) {
      console.warn('[OpenLess Photo] clipboard fallback failed');
    }
  }

  /** @deprecated 282: kept for reference only; the ticket decision
   *  ([photoTicketDecision]) is the live gate. This same-object check is
   *  exactly what camera round-trips break (new generation+client). */
  private photoEditorStillCurrent(): boolean {
    if (!this.client || this.photoEditorGeneration !== this.generation) return false;
    if (this.photoEditorClient !== this.client) return false;
    if (!imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return false;
    if (this.compatibilityEditor) return false;
    const attr = this.editorAttributeSync();
    if (!attr) return false;
    const pattern: number = attr.inputPattern;
    if (pattern === inputMethodEngine.PATTERN_PASSWORD ||
      pattern === inputMethodEngine.PATTERN_PASSWORD_NUMBER ||
      pattern === inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK ||
      pattern === inputMethodEngine.PATTERN_NEW_PASSWORD) return false;
    if (this.plainBundle && pattern !== inputMethodEngine.PATTERN_TEXT) return false;
    if (this.photoEditorPattern >= 0 && this.photoEditorPattern !== pattern) return false;
    const bundle: string = attr.bundleName || '';
    if (this.photoEditorBundle && bundle && this.photoEditorBundle !== bundle) return false;
    const win: number = typeof attr.windowId === 'number' ? attr.windowId : -1;
    if (this.photoEditorWindow >= 0 && win >= 0 && this.photoEditorWindow !== win) return false;
    return true;
  }

  async openPhotoCapture(): Promise<void> {
    const context = this.context;
    if (!context) { imeStorage.setOrCreate('photoStatus', '输入法会话未就绪，请重新聚焦输入框'); return; }
    if (!this.requireFullAccess('拍照输入')) return;
    if (!this.voiceAllowed()) {
      imeStorage.setOrCreate('photoStatus', '当前输入框不可拍照上屏：请确认普通文本框并开启完全访问');
      return;
    }
    // Pin first (282): the launch fingerprint must be captured while this
    // generation is still live. The pre-launch gate is the ticket decision
    // on the just-minted ticket — a launch whose fingerprint cannot be
    // established (no attributes / >4096-char field) fails closed to the
    // clipboard path instead of opening a camera that can never commit.
    this.bindPhotoEditor();
    if (this.photoTicketDecision() !== 'commit') {
      imeStorage.setOrCreate('photoStatus', '当前输入框不可拍照上屏：请确认普通文本框并开启完全访问');
      return;
    }
    // HM-Q8: never launch a second camera while one is already pending.
    if (imeStorage.get<string>('photoPhase') === 'capturing') return;
    // 与语音互斥（安卓同）：先停录音/事务输入再拉系统相机。只取消不提交
    // （cancelVoice 不会把半截语音上屏；stopLive 与 detach 的既有用法一致），
    // 不恢复——拍完由用户自行决定是否再录音。live 占用麦克风且会与返回后
    // 的 OCR 上屏争抢编辑器，留在相机期必然冲突。
    this.cancelVoice();
    this.stopLive();
    // Ticket already minted above, before any await. Do NOT re-bind here:
    // re-binding after the async dir lookup would re-fingerprint whatever
    // editor happens to be live by then.
    const sequence: number = this.photoTicketSequence;
    imeStorage.setOrCreate('photoPhase', 'capturing');
    imeStorage.setOrCreate('photoBusy', true);
    imeStorage.setOrCreate('photoStatus', '正在打开系统相机…');
    let dir: string = '';
    try {
      dir = await imeGroupDir(context);
    } catch (error) {
      const detail: string = photoErrorDetail(error);
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '无法定位拍照共享目录：' + detail);
      return;
    }
    if (sequence !== this.photoSequence) return;
    // Clear the previous result and drop the capture marker BEFORE launching
    // the ability (HM-Q8): the ability deletes the marker as soon as its
    // pick resolves, so creating it after startAbility raced that deletion
    // and could make a completed capture look forever pending. Clearing
    // photoPath/photoBlocks here also stops refreshPhotoResult from
    // resurrecting the previous shot if this launch fails or is cancelled.
    imeStorage.setOrCreate('photoPath', '');
    imeStorage.setOrCreate('photoBlocks', [] as string[]);
    imeStorage.setOrCreate('photoSelected', [] as number[]);
    imeStorage.setOrCreate('photoPolished', '');
    this.photoBlocksData = [];
    const base: string = dir.endsWith('/') ? dir : dir + '/';
    const photo: string = base + 'ime-photo.jpg';
    const marker: string = photoMarkerPath(dir);
    const status: string = photoStatusPath(dir);
    // A failed launch must never let a later panel refresh ingest a stale
    // photograph or a previous failure message.
    try { fileIo.unlinkSync(photo); } catch (_) {}
    try { fileIo.unlinkSync(status); } catch (_) {}
    try { fileIo.unlinkSync(marker); } catch (_) {}
    try {
      fileIo.closeSync(fileIo.openSync(marker,
        fileIo.OpenMode.CREATE | fileIo.OpenMode.READ_WRITE | fileIo.OpenMode.TRUNC).fd);
    } catch (error) {
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '无法写入拍照标记：' + photoErrorDetail(error));
      return;
    }
    try {
      await context.startAbility({
        bundleName: 'openless.hm.com', moduleName: 'entry', abilityName: 'ImePhotoCaptureAbility',
        // Hand the exact shared handshake paths to the ability: both sides
        // then agree even when their data-group sandbox resolves differently.
        parameters: { photoDir: dir, photoPath: photo, markerPath: marker, photoStatusPath: status }
      });
    } catch (error) {
      if (sequence !== this.photoSequence) return;
      // HM-Q8: surface the real error code/reason on the panel instead of a
      // silent no-op, and drop the marker so no watcher / later panel-appear
      // can ingest a stale JPEG as if it were this capture.
      try { fileIo.unlinkSync(marker); } catch (_) {}
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '系统相机界面打开失败：' + photoErrorDetail(error));
      return;
    }
    if (sequence !== this.photoSequence) return;
    // The launch may have round-tripped through inputStop/inputStart (the
    // camera UIAbility took the foreground). 282: a re-attach to the SAME
    // editor (same fingerprint) is the normal return and must NOT abort
    // the capture — only a provably different/sensitive editor does.
    // 'wait' (attributes still resolving) keeps the watcher armed.
    const launchDecision: string = this.photoTicketDecision();
    if (launchDecision === 'clipboard') {
      try { fileIo.unlinkSync(marker); } catch (_) {}
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '输入位置已变化，未拍照：请切回原输入框后重试');
      return;
    }
    imeStorage.setOrCreate('photoBusy', false);
    imeStorage.setOrCreate('photoStatus', '拍照中…拍完返回输入框后将自动识别');
    this.watchPhotoCapture(dir);
  }

  /** Called when the photo panel (re)appears: ingest a fresh capture. */
  async refreshPhotoResult(): Promise<void> {
    const context = this.context;
    if (!context) return;
    if (imeStorage.get<boolean>('photoBusy') || !this.fullAccess()) return;
    const observed = this.photoSequence;
    let dir: string = '';
    try {
      dir = await imeGroupDir(context);
    } catch (error) {
      if (observed !== this.photoSequence) return;
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '无法定位拍照共享目录：' + photoErrorDetail(error));
      return;
    }
    if (observed !== this.photoSequence || context !== this.context || !this.fullAccess()) return;
    // A capture that returns after the user moved to another field must not
    // be OCR'd into the new field's panel as if it belonged there. The
    // marker is already gone by now (pick resolved); consume the photo here
    // so a later panel-appear cannot resurrect it against the wrong editor,
    // and keep any previous result in the (old) panel untouched.
    if (imeStorage.get<string>('photoPhase') === 'capturing' && this.photoTicketDecision() === 'clipboard') {
      const stalePhoto: string = (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.jpg';
      try { fileIo.unlinkSync(stalePhoto); } catch (_) {}
      try { fileIo.unlinkSync(photoStatusPath(dir)); } catch (_) {}
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '输入位置已变化，照片未识别：请切回原输入框后重拍');
      return;
    }
    // Panel appearance can race the launch or watcher. A pending marker also
    // protects the zero-byte placeholder, not just a partly written JPEG.
    try { fileIo.statSync(photoMarkerPath(dir)); return; } catch (_) {}
    const statusPath: string = photoStatusPath(dir);
    let sharedStatus: string = '';
    try { sharedStatus = (fileIo.readTextSync(statusPath) || '').trim(); } catch (_) { sharedStatus = ''; }
    try { fileIo.unlinkSync(statusPath); } catch (_) {}
    const path: string = (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.jpg';
    const sequence: number = ++this.photoSequence;
    let size: number = 0;
    try { size = fileIo.statSync(path).size; } catch (_) { size = 0; }
    const known: string = imeStorage.get<string>('photoPath') || '';
    if (size <= 0) {
      if (sharedStatus) {
        const cancelled: boolean = sharedStatus.indexOf('取消') >= 0;
        imeStorage.setOrCreate('photoPhase', cancelled ? 'idle' : 'blocked');
        imeStorage.setOrCreate('photoStatus', sharedStatus);
        return;
      }
      if (imeStorage.get<string>('photoPhase') === 'capturing') {
        imeStorage.setOrCreate('photoPhase', 'idle');
        imeStorage.setOrCreate('photoStatus', '尚未拍照：点击“拍照”打开系统相机');
      }
      return;
    }
    if (known === path && (imeStorage.get<string[]>('photoBlocks') || []).length > 0) return;
    imeStorage.setOrCreate('photoBusy', true);
    imeStorage.setOrCreate('photoPhase', 'recognizing');
    imeStorage.setOrCreate('photoStatus', '正在识别照片文字…');
    imeStorage.setOrCreate('photoPath', path);
    try {
      const readiness = await imeOcrReadiness();
      if (sequence !== this.photoSequence) return;
      if (!readiness.ready) {
        imeStorage.setOrCreate('photoPhase', 'blocked');
        imeStorage.setOrCreate('photoStatus', readiness.message);
        return;
      }
      const blocks: ImeOcrBlock[] = await recognizePhotoFile(path);
      if (sequence !== this.photoSequence) return;
      this.photoBlocksData = blocks;
      imeStorage.setOrCreate('photoBlocks', blocks.map((block: ImeOcrBlock) => block.text));
      imeStorage.setOrCreate('photoSelected', blocks.map((_block: ImeOcrBlock, index: number) => index));
      imeStorage.setOrCreate('photoPolished', '');
      imeStorage.setOrCreate('photoPhase', blocks.length > 0 ? 'result' : 'blocked');
      imeStorage.setOrCreate('photoStatus', blocks.length > 0 ?
        `识别到 ${blocks.length} 行文字，勾选要上屏的行` : '照片里没有识别到文字，可重拍或更换角度');
    } catch (error) {
      if (sequence !== this.photoSequence) return;
      const detail: string = error instanceof Error ? error.message : String(error);
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoStatus', '识别失败：' + detail);
    } finally {
      if (sequence === this.photoSequence) imeStorage.setOrCreate('photoBusy', false);
    }
  }

  /** Poll (bounded, ~3min) for the capture marker to clear, then ingest.
   *  The ability window auto-terminates on pick completion, which normally
   *  re-focuses the editor and re-appears the panel (→ refreshPhotoResult);
   *  this watcher covers the reused-instance case where that never fires.
   *  Marker still present after the bound = user is still in the camera
   *  app / cancelled there; stop quietly and let the next panel appear or
   *  拍照 tap re-check. */
  private watchPhotoCapture(dir: string): void {
    const marker: string = photoMarkerPath(dir);
    const sequence = this.photoSequence;
    let ticks: number = 0;
    const step = (): void => {
      if (sequence !== this.photoSequence) return;
      ticks++;
      let pending: boolean = false;
      try { fileIo.statSync(marker); pending = true; } catch (_) { pending = false; }
      if (!pending) { void this.refreshPhotoResult(); return; }
      if (ticks >= 180) {
        imeStorage.setOrCreate('photoPhase', 'idle');
        imeStorage.setOrCreate('photoStatus', '等待拍照超时，可重新拍照');
        return;
      }
      setTimeout(step, 1000);
    };
    setTimeout(step, 1000);
  }

  /** OCR text source: the in-memory blocks when present (bounds known), else
   * the published text rows (survives a session/panel rebuild). */
  private photoBlockTexts(): string[] {
    if (this.photoBlocksData.length > 0) return this.photoBlocksData.map((block: ImeOcrBlock) => block.text);
    return imeStorage.get<string[]>('photoBlocks') || [];
  }

  photoToggleBlock(index: number): void {
    if (index < 0 || index >= this.photoBlockTexts().length) return;
    const selected: number[] = (imeStorage.get<number[]>('photoSelected') || []).slice();
    const at: number = selected.indexOf(index);
    if (at >= 0) selected.splice(at, 1);
    else selected.push(index);
    selected.sort((a: number, b: number) => a - b);
    imeStorage.setOrCreate('photoSelected', selected);
    imeStorage.setOrCreate('photoPolished', '');
  }

  photoSelectAll(): void {
    const count: number = this.photoBlockTexts().length;
    const all: number[] = [];
    for (let i: number = 0; i < count; i++) all.push(i);
    const current: number[] = imeStorage.get<number[]>('photoSelected') || [];
    imeStorage.setOrCreate('photoSelected', current.length === count ? [] : all);
  }

  photoSelectedText(): string {
    const selected: Set<number> = new Set<number>(imeStorage.get<number[]>('photoSelected') || []);
    const texts: string[] = this.photoBlockTexts();
    const parts: string[] = [];
    for (let i: number = 0; i < texts.length; i++) {
      if (!selected.has(i)) continue;
      const line: string = (texts[i] || '').trim();
      if (line) parts.push(line);
    }
    return parts.join('\n').trim();
  }

  /** Polish the selected OCR text locally (same lane as the AI panel). */
  photoPolish(): void {
    const source: string = this.photoSelectedText();
    if (!source) { imeStorage.setOrCreate('photoStatus', '请先勾选要润色的行'); return; }
    const polished: string = this.localPolishText(source);
    imeStorage.setOrCreate('photoPolished', polished || source);
    imeStorage.setOrCreate('photoStatus', polished ? '已润色（本地），点“润色后上屏”写入' : '原文已规整，点“润色后上屏”写入');
  }

  photoCommit(polished: boolean): void {
    const text: string = polished ?
      (imeStorage.get<string>('photoPolished') || this.photoSelectedText()) : this.photoSelectedText();
    if (!text) { imeStorage.setOrCreate('photoStatus', '没有可上屏的文字，请先勾选行'); return; }
    if (this.photoCommitInFlight) return;
    // 282 ticket gate (see photoTicketDecision): the OCR text was selected
    // for the ticket editor. A camera round-trip re-attaches with a new
    // generation/client — that alone no longer refuses; the fingerprint
    // (bundle/window/pattern + whole-text) decides. 'wait' = attributes
    // not back yet: hold in-panel, tell the user to re-tap after focus
    // settles; 'clipboard' = different/sensitive/unknown-fingerprint:
    // copy so the text is recoverable, never cross-write.
    const ticketDecision: string = this.photoTicketDecision();
    if (!this.voiceAllowed() || !this.fullAccess() || ticketDecision !== 'commit' ||
      this.encoding || imeStorage.get<string>('preedit') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<boolean>('writeInFlight')) {
      if (ticketDecision === 'clipboard' && this.fullAccess() && !this.privacyRestricted()) {
        void this.copyOcrTextToClipboard(text);
        imeStorage.setOrCreate('photoStatus', '输入位置已变化，识别文字已复制到剪贴板');
      } else if (ticketDecision === 'wait') {
        imeStorage.setOrCreate('photoStatus', '正在恢复输入框焦点，请稍候再点上屏，识别文字仍保留在面板');
      } else {
        imeStorage.setOrCreate('photoStatus', '当前不可上屏：请确认普通文本框，识别文字仍保留在面板');
      }
      return;
    }
    if (!this.reserveEdit()) {
      imeStorage.setOrCreate('photoStatus', '输入位置已变化，未上屏：请切回原输入框，识别文字仍保留在面板');
      return;
    }
    const client = this.client;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    this.photoCommitInFlight = true;
    // Consume the ticket at actual dispatch below, NOT here: the queue
    // re-validates via photoTicketDecision(), whose first rule maps
    // dispatched=true to 'clipboard' — setting it before the queue would
    // self-block every commit (insertText never runs). Inside the queue,
    // once re-validation passes, sending insertText consumes the ticket
    // so its outcome cannot be resent.
    this.queue = this.queue.then(async (): Promise<void> => {
      let ok: boolean = false;
      let dispatched: boolean = false;
      try {
        // Re-validate on the queue: the editor may have changed between the
        // tap and dispatch (Android insertOcrText -> commitText parity).
        // 282: gate on the ticket decision, not generation/client identity
        // — a re-attach to the same fingerprinted editor between tap and
        // dispatch must still land, a different one must not.
        const gclient = client;
        if (gclient && this.client === gclient && this.photoTicketDecision() === 'commit') {
          // photoCommit must NOT go through applyAssistantText: it deletes
          // the assistant draft text before the cursor when they match,
          // which would swallow host text the user typed meanwhile.
          // Consume the ticket only now that re-validation passed and the
          // text is about to be sent (see note at photoCommitInFlight).
          this.photoTicketDispatched = true;
          dispatched = true;
          ok = await gclient.insertText(text);
        }
      } catch (error) {
        ok = false;
        console.warn('[OpenLess Photo] insertText failed: ' + photoErrorDetail(error as Object));
      }
      this.photoCommitInFlight = false;
      this.pendingEdits--;
      if (epoch !== this.queueEpoch) return;
      if (ok) {
        this.clearPhotoTicket();
        imeStorage.setOrCreate('photoStatus', '已上屏');
        imeStorage.setOrCreate('photoPhase', 'idle');
        // Hand the editor back to the keyboard now the text is in.
        imeStorage.setOrCreate('panel', '');
      } else if (dispatched) {
        // insertText was dispatched but unconfirmed (false / 12800003):
        // never resend (could duplicate); clipboard keeps it recoverable.
        void this.copyOcrTextToClipboard(text);
        imeStorage.setOrCreate('photoStatus', '上屏结果未确认，识别文字已复制到剪贴板，不会重复发送');
      } else {
        // Never dispatched (editor changed between tap and queue): ticket
        // stays valid for a later tap once the original editor refocuses.
        this.photoTicketDispatched = false;
        imeStorage.setOrCreate('photoStatus', '输入位置已变化，未上屏：请点原输入框恢复焦点后在面板重试，识别文字仍保留');
      }
    }).catch(() => {
      this.photoCommitInFlight = false;
    });
  }

  /** One-tap 润色后上屏: polish the current selection (if not polished yet)
   *  and commit in the same tap, so the button never needs a second tap
   *  just to reveal the polished text first. */
  photoPolishCommit(): void {
    if (!(imeStorage.get<string>('photoPolished') || '')) this.photoPolish();
    if (!imeStorage.get<string>('photoPolished')) return;
    this.photoCommit(true);
  }

  /** Copy the recognised selection without inserting (recovery path when
   *  the editor changed: text is never lost, just never mis-inserted). */
  async photoCopySelected(): Promise<void> {
    const text: string = this.photoSelectedText();
    if (!text) { imeStorage.setOrCreate('photoStatus', '没有可复制的文字，请先勾选行'); return; }
    if (!this.fullAccess() || this.privacyRestricted()) {
      imeStorage.setOrCreate('photoStatus', '当前不可复制：请确认完全访问');
      return;
    }
    try {
      await pasteboard.getSystemPasteboard().setData(pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text));
      imeStorage.setOrCreate('photoStatus', '已复制识别文字');
    } catch (_) {
      imeStorage.setOrCreate('photoStatus', '复制失败，识别文字仍保留在面板');
    }
  }

  hide(): void {
    this.clearPinyinHostPreview();
    this.cancelFrontend();
    this.cancelVoice();
    this.keyboard?.hide().catch(() => {});
  }

  settings(): void {
    this.cancelVoice();
    if (!this.requireFullAccess('应用设置')) return;
    this.context?.startAbility({ bundleName: 'openless.hm.com', abilityName: 'EntryAbility' })
      .catch(() => { imeStorage.setOrCreate('status', '无法打开设置'); });
  }
}

/** Capture-handshake marker next to ime-photo.jpg (see openPhotoCapture). */
function photoMarkerPath(dir: string): string {
  return (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.pending';
}

/** Shared failure/cancel status written by ImePhotoCaptureAbility. */
function photoStatusPath(dir: string): string {
  return (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.status';
}

/** HM-Q8: real BusinessError code/message for the photo panel (no silent catch). */
function photoErrorDetail(error: Object | null): string {
  if (error instanceof Error) {
    const code: number = (error as BusinessError).code || 0;
    return code > 0 ? ('错误码 ' + code + '：' + error.message) : error.message;
  }
  const text: string = error === null || error === undefined ? '未知错误' : String(error);
  return text.length > 0 ? text : '未知错误';
}

export const inputSession: InputSession = new InputSession();

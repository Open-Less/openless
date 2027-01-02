import { PredictionState, predictionRows, englishCompletion } from './candidates/PredictionPolicy';
import { togglePhotoHits, selectedPhotoText } from './photo/PhotoSelection';
import { abilityAccessCtrl } from '@kit.AbilityKit';
import { IME_CLIPBOARD_EPOCH_KEY, IME_CLIPBOARD_HISTORY_KEY, imeGroupDir, imeVocabularyDir, openImePreferences } from '../common/ImeSharing';
import { inputMethodEngine, InputMethodExtensionContext } from '@kit.IMEKit';
import { BusinessError } from '@kit.BasicServicesKit';
import { CandidateHandle, sameStrings, PresentationBatch, candidateContentKey, candidateAuthorized, actorSlotKey, ClipboardSuggestion, containsOtp, extractOtpCode, structuredClipboard, tunedFeedbackDuration, feedbackGain, clipboardNeedsPreview } from './FrontendPolicy';
import { vibrator } from '@kit.SensorServiceKit';
import { computerConnected, savedPairing, connectComputer, disconnectComputer, sendComputerText, sendComputerBackspace, validComputerDraft, validComputerText } from '../imeactor/RemoteComputerStore';
import { ComputerDictation } from './ComputerDictation';
import { initializeRime, expressionSuggestions, createNativePinyin, prepareNativeLexicon, rimeRequest, RimeState, cloudCandidates, refreshPublicDictionary, PublicDictionaryInfo, scheduleApplyFuzzyPinyin } from './RimeClient';
import { nativeFuzzySyllables, FUZZY_GROUP_IDS, applyFuzzyGroup, fuzzyGroupsFromMask, normalizeFuzzyMask, parseFuzzyGroups, serializeFuzzyGroups } from './ImeFuzzyPinyin';
import { ImeVocabulary, optionalPackHit } from '../data/ImeVocabulary';
import { idiomWordsSync, idiomHitsSync, idiomShardCachedForQuery, initIdiomCache, idiomWordsAsyncValidated, captureIdiomToken, idiomTokenCurrent, idiomFocusChanged } from '../data/ImeIdiomThuocl.ets'; // review294: explicit .ets wrapper (core is ImeIdiomThuoclCore.ts)
import { medicalWordsSync, medicalHitsSync, medicalFirstWordSync, medicalShardCachedForQuery, initMedicalCache, medicalWordsAsyncValidated, captureMedicalToken, medicalTokenCurrent, medicalFocusChanged, reorderCandidatesMedicalPriorityArkTs } from '../data/ImeMedicalThuocl.ets'; // THUOCL medical pack, default-on recall (core ImeMedicalThuoclCore.ts)
import { preferences } from '@kit.ArkData';
import { fileIo } from '@kit.CoreFileKit';
import { RecordingStyle, VoiceClient } from './VoiceClient';
import { restoreVoiceConfiguration } from '../VoiceConfiguration';
import { restoreHarmonyCredentials } from '../CredentialVault';
import { englishPredictions } from './EnglishPredict';
import { SpeechFrame, SpeechWord } from '../imeactor/ImeSpeechDraft';
import { KeySound } from './KeySound';
import { pasteboard } from '@kit.BasicServicesKit';
import { ClipboardEntry, ClipboardHistory } from './ClipboardHistory';
import { ImeSecurityPolicy, IME_SECURITY_UNKNOWN } from './ImeSecurityPolicy';
import { IME_TOOL_ORDER, IME_TOOLBAR_DEFAULT, IME_TOOLBAR_SLOTS, imeToolKnown, imeToolbarActionKnown } from './ImeTools';
import { ImeOcrBlock, imeOcrReadiness, recognizePhotoFileDetailed } from './ImePhotoOcr';
import { panelLayout } from './PanelLayout';
import { maybeSyncContactsVocabulary } from './ContactsVocabSync';
import { pinyinSyllables, pinyinComplete, pinyinRemainder } from './PinyinSyllables';
import { confirmedPinyinPrefix, rankT9Queries } from './NativePinyin';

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

/** A hand-drawn punctuation mark (a short stroke) is a legitimate ink result
 * — a comma, period, enumeration mark — even though han.tsv has no row for
 * it. One punctuation glyph only: never whitespace, never a Latin sidecar
 * label, never a multi-clause fragment. Merged with Han glyphs. */
function isInkPunctuation(text: string): boolean {
  const chars = Array.from((text || '').trim());
  if (chars.length !== 1) return false;
  const ch: string = chars[0];
  const marks: string = '\uFF0C\u3002\u3001\uFF1B\uFF1A\uFF1F\uFF01\u00B7\u2026\u2014\u300C\u300D\u300E\u300F\uFF08\uFF09\u300A\u300B\u3008\u3009\u201C\u201D\u2018\u2019,.!?;:';
  return marks.includes(ch);
}
/** Accept Han or single-punctuation ink candidates. */
function isInkCandidate(text: string): boolean {
  return isHanInkCandidate(text) || isInkPunctuation(text);
}
/** De-duplicated merge preserving first-seen order; caps the strip at 16. */
function mergeInkCandidates(lists: string[][], limit: number = 16): string[] {
  const out: string[] = [];
  const seen: string[] = [];
  for (const list of lists) {
    for (const item of list) {
      if (!item || out.length >= limit) continue;
      if (!isInkCandidate(item)) continue;
      if (seen.includes(item)) continue;
      seen.push(item);
      out.push(item);
    }
    if (out.length >= limit) break;
  }
  return out;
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
interface AssistantReply { ok: boolean; text?: string; value?: string; error?: string; }
export interface PolishPackOption { id: string; name: string; active: boolean; revision: string; }
export interface PolishPackCatalog { packs: PolishPackOption[]; truncated: boolean; }
interface PolishPackRow extends PolishPackOption { enabled?: boolean; }
interface PolishPackValue { packs: PolishPackRow[]; truncated?: boolean; }
// Only expose known notices, never raw native/asset errors.
export function assistantPackIssue(error: Error): string {
  const message = error?.message || '';
  if (message.includes('请先打开') || message.includes('尚未同步')) return '请打开主应用同步';
  if (message === '润色授权已变化' || message === '润色资源包不可用') return '请重新聚焦输入框';
  if (message === '润色服务未就绪' || message === '语音配置正在更新，请重试') return '润色服务未就绪';
  return '风格读取失败';
}
interface PolishPackReply { ok: boolean; value?: PolishPackValue; }
class AssistantFrameCommand { command: string = ''; ticket: string = ''; }
class AssistantFrame { version: number = 1; request: string = ''; command: AssistantFrameCommand = new AssistantFrameCommand(); }
/** One-shot native actor handle used only by the no-live translation fallback.
 * It walks the same ticket protocol as ImeLiveController.queueTranslation
 * (enter_editor -> refresh_context(composition=source) -> configure_pro ->
 * plan_translation -> claim_translation) on a throwaway handle, so the
 * fifteen_gate / pro.translation / translation_cloud permission checks in
 * the core are never bypassed, and the handle is always destroyed. The
 * editor state sent is the session's own observed selection/document;
 * composition is the translation source itself (never the host document
 * beyond the observed selection/cursor context). */
interface AssistantScope { session: string; generation: string; revision: string; }
interface AssistantWireEvent { event: string; ticket?: string; scope?: AssistantScope; snapshot?: object; }
interface AssistantWireResponse { version?: number; request?: string; events?: AssistantWireEvent[]; }
interface AssistantOuter { ok: boolean; handle?: string; response?: string; error?: string; }
// ArkTS (arkts-no-untyped-obj-literals) rejects every object literal that is
// not typed by a declared class/interface, so the one-shot translation chain
// declares its wire bodies explicitly instead of anonymous `object`s.
class AssistantSpan { start: number = 0; end: number = 0; }
class AssistantNativeState {
  editor: string = '';
  document_revision: string = '';
  selection: AssistantSpan = new AssistantSpan();
  field: string = 'normal';
  verified: boolean = true;
  composing_region: boolean = false;
  document: string = '';
}
class AssistantCreateBody { dataset: string = '11'; replica: string = 'auto'; asset_dir?: string; }
class AssistantDispatchFrame { version: number = 1; request: string = ''; command: object = new AssistantCreateBody(); }
class AssistantEnterEditorBody {
  command: string = 'enter_editor';
  editor: string = '';
  field: string = 'normal';
  allow_learning: boolean = false;
  target: string = 'verified';
}
class AssistantRefreshBody {
  command: string = 'refresh_context';
  document_revision: string = '';
  selection: AssistantSpan = new AssistantSpan();
  composition: string = '';
  before: string = '';
  after: string = '';
}
class AssistantConfigureProBody { command: string = 'configure_pro'; config: LiveProConfig = {}; }
class AssistantPlanTranslationBody {
  command: string = 'plan_translation';
  scope: AssistantScope = { session: '0', generation: '0', revision: '0' };
  source: string = '';
  target: string = '';
}
class AssistantPublishTranslationBody {
  command: string = 'publish_translation';
  ticket: string = '';
  text: string = '';
}

class InputPanelState {
  actorEnabled: boolean = false;
  speechDraftEnabled: boolean = false;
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
  keyboardResetRevision: number = 0;
  status: string = '等待输入框';
  enterLabel: string = '换行';
  chinese: boolean = true;
  preedit: string = '';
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
  medicalPriority: boolean = false;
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
  voiceFromHold: boolean = false;
  voiceCancelArmed: boolean = false;
  englishWord: string = '';
  englishCandidates: string[] = [];
  voiceText: string = '';
  voiceLevel: number = 0;
  voiceAudioReady: boolean = false;
  voiceWave: number[] = new Array<number>(11).fill(0);
  voiceSystemListening: boolean = false;
  voiceCaptureEnded: boolean = false;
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
  private englishWord: string = '';
  private englishCandidates: string[] = [];
  private voiceWriteConsumed: boolean = false;
  private voiceGrant: RestrictedEditGrant | null = null;
  private voiceCaret: number = -1;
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
    imeStorage.setOrCreate('actorActive',false);imeStorage.setOrCreate('actorRows',[] as LiveRow[]);imeStorage.setOrCreate('actorStudio',{raw:'',source:'zh',target:'en',preview:'',status:'',ink:[]} as LiveStudio);if(wasLive){imeStorage.setOrCreate('preedit','');imeStorage.setOrCreate('candidates',[] as string[]);}
    imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);
  }
  // The panel window can outlive both keyboardHide and a client replacement.
  // Never publish this from keyboardShow, layout refresh or candidate updates.
  private resetKeyboardUi(): void {
    this.endComputerInput();
    this.endCardInput();
    imeStorage.setOrCreate('keyboardResetRevision', (imeStorage.get<number>('keyboardResetRevision') || 0) + 1);
  }
  suspendActor():void{
    this.resetKeyboardUi();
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
  privacyChanged():void{imeStorage.setOrCreate('privacyRestricted',this.privacyRestricted());if(this.privacyRestricted()){this.endComputerInput();this.stopLive();this.cancelVoice();}else this.maybeStartLive();}
  private voiceAllowed():boolean{return !this.privacyRestricted()&&imeStorage.get<boolean>('editorVerified')===true&&!imeStorage.get<boolean>('password')&&!this.liveQuarantined;}
  private polishCatalogAllowed(): boolean {
    return !this.live && this.fullAccess() && !this.privacyRestricted() && !this.liveQuarantined &&
      this.actorProConfig().ai_panel !== false && imeStorage.get<boolean>('editorVerified') === true &&
      !imeStorage.get<boolean>('password') && imeStorage.get<string>('voicePhase') === 'idle';
  }
  async polishPackOptions(forGeneration: boolean = false): Promise<PolishPackCatalog> {
    const context = this.context;
    const grant = this.restrictedGrant();
    const allowed = (): boolean => !!grant && this.grantValid(grant) && context === this.context &&
      this.polishCatalogAllowed();
    if (!context || !allowed()) throw new Error('润色资源包不可用');
    const init: AssistantReply = JSON.parse(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless'));
    if (!init.ok || !allowed()) throw new Error('润色服务未就绪');
    await restoreVoiceConfiguration(!forGeneration);
    if (!allowed()) throw new Error('润色授权已变化');
    const reply: PolishPackReply = JSON.parse(await nativeHost.invokeAsync('ime_list_style_packs', '{}'));
    if (!allowed()) throw new Error('润色授权已变化');
    if (!reply.ok || !reply.value || !Array.isArray(reply.value.packs) ||
        (reply.value.truncated !== undefined && typeof reply.value.truncated !== 'boolean')) throw new Error('资源包读取失败');
    const options: PolishPackOption[] = [];
    for (const row of reply.value.packs) {
      if (!row || typeof row.id !== 'string' || typeof row.name !== 'string') continue;
      if (row.enabled !== false && typeof row.revision === 'string' && row.revision.trim() &&
          row.id.trim() && row.name.trim() && !options.some((opt: PolishPackOption) => opt.id === row.id)) {
        options.push({ id: row.id, name: row.name, active: row.active === true, revision: row.revision });
      }
    }
    return { packs: options, truncated: reply.value.truncated === true };
  }
  actorAiGenerate(operation: string, send: boolean = false, style: string = '', styleRevision: string = ''): void {
    if (this.live) {
      if (this.liveQuarantined || this.privacyRestricted() || this.actorProConfig().ai_panel === false) return;
      if (operation !== 'polish') this.live.generateAi(operation, send);
      return;
    }
    if (operation !== 'polish' || this.assistantBusy) return;
    if (!this.polishCatalogAllowed()) {
      this.publishStudio('', '润色不可用，请检查权限并重新聚焦输入框', false, '', '', '', ''); return;
    }
    if (!style || !styleRevision) { this.publishStudio('', '请重新选择风格', false, '', '', '', ''); return; }
    if (this.pendingEdits > 0 || !this.canWriteInk() || imeStorage.get<boolean>('writeInFlight')) {
      this.publishStudio('', '请先完成当前输入', false, '', '', '', ''); return;
    }
    const revision = ++this.polishRevision;
    this.translationRevision++;
    const source = this.assistantSourceText();
    if (!source.trim() || (!this.cardInput && !this.assistantSelection) || Array.from(source).length > 1024) {
      this.publishStudio('', '请选中文字或输入草稿（最多1024字）', false, '', '', '', ''); return;
    }
    this.assistantSource = source;
    const generation = this.generation;
    const mode = this.modeEpoch;
    const owner = this.client;
    const begin = this.selectionBegin;
    const end = this.selectionEnd;
    const context = this.context;
    const epoch = this.queueEpoch;
    const current = (): boolean => revision === this.polishRevision && generation === this.generation &&
      owner === this.client && context === this.context && mode === this.modeEpoch && !this.live && this.polishCatalogAllowed() &&
      this.assistantTargetCurrent(epoch, begin, end, source);
    let expired = false;
    let failure = '润色失败，原文保留';
    const finish = (text: string): void => {
      if (revision !== this.polishRevision || generation !== this.generation) return;
      this.assistantBusy = false;
      if (!current()) {
        this.publishStudio('', '输入位置已变化，请重新发送', false, '', '', '', ''); return;
      }
      if (!text.trim()) { this.publishStudio('', expired ? '润色超时，原文保留' : failure, false, '', '', '', ''); return; }
      this.publishStudio(text, '', false, '', '', '', '');
      if (send) this.actorAiApply(this.assistantSelection, () => {});
    };
    // Bind dispatch to the selected catalog revision, not just its reusable ID.
    this.assistantBusy = true;
    this.publishStudio('', '润色中…', true, '', '', '', '');
    // Bound preparation too: late configuration must not dispatch a timed-out draft.
    let timer: number = -1;
    const deadline = new Promise<string>((resolve) => {
      timer = setTimeout(() => { expired = true; resolve(''); }, 15000);
    });
    const request = this.polishPackOptions(true).catch((error: Error): PolishPackCatalog => {
      failure = assistantPackIssue(error);
      throw error;
    }).then(async (catalog: PolishPackCatalog): Promise<string> => {
      if (expired || !current()) return '';
      if (!catalog.packs.some((row: PolishPackOption) => row.id === style && row.revision === styleRevision)) {
        failure = '风格已变化，请重新选择';
        return '';
      }
      failure = '请打开主应用检查模型配置';
      await restoreHarmonyCredentials();
      failure = '请先完成当前输入';
      if (expired || !current() || !this.canWriteInk() || this.pendingEdits > 0 || imeStorage.get<boolean>('writeInFlight')) return '';
      failure = '润色失败，原文保留';
      const wire = await nativeHost.invokeAsync('ime_repolish', JSON.stringify({ rawText: source, stylePackId: style, styleRevision: styleRevision }));
      if (expired) return '';
      const reply = JSON.parse(wire) as AssistantReply;
      return reply.ok && typeof reply.value === 'string' ? reply.value : '';
    });
    Promise.race([request, deadline]).then(finish, () => finish('')).finally(() => clearTimeout(timer));
  }
  private assistantTargetCurrent(epoch: number, begin: number, end: number, source: string): boolean {
    if (epoch !== this.queueEpoch || begin !== this.selectionBegin || end !== this.selectionEnd) return false;
    if (this.cardInput) return this.cardText === source && begin === end;
    return this.assistantSelection && begin >= 0 && end > begin && this.observedText?.slice(begin, end) === source;
  }
  actorAiApply(replace: boolean, close: () => void): void {
    if (this.liveQuarantined || this.privacyRestricted()) return;
    if (this.live) { this.live.applyAi(replace); close(); return; }
    const preview = imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || '';
    if (!preview) return;
    if (replace && !this.assistantSelection) return;
    this.applyAssistantText(preview, replace, true, close);
  }
  actorAiCancel(): void {
    this.polishRevision++;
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
    if (this.computerTarget) return;
    if (this.cardInput) return;
    imeStorage.setOrCreate('privacyRestricted',this.privacyRestricted());
    if(!this.cloudSettings||this.actorSettingsPending||this.actorSuspended||this.privacyRestricted()||this.live||this.liveQuarantined||!this.client||!this.context||this.encoding||!imeStorage.get<boolean>('actorEnabled')||!imeStorage.get<boolean>('editorVerified')||imeStorage.get<boolean>('password')||this.compatibilityEditor||imeStorage.get<string>('voicePhase')!=='idle'||(imeStorage.get<boolean>('pendingCommit')||imeStorage.get<boolean>('writeInFlight')))return;
    if(!this.liveCapable){if(this.liveChecking)return;this.liveChecking=true;const generation=this.generation;
      try{nativeHost.imeActorLiveCall('capabilities','','').then((text:string)=>{const reply=JSON.parse(text) as LiveCapability;if(generation===this.generation){this.liveCapable=reply.ok&&reply.protocol===1;this.liveChecking=!this.liveCapable;if(this.liveCapable)this.maybeStartLive();}}).catch(()=>{if(generation===this.generation){this.liveChecking=true;imeStorage.setOrCreate('status','当前原生后端不可用，保持旧键盘路径');}});}catch(_){this.liveChecking=true;imeStorage.setOrCreate('status','当前原生后端未升级，保持旧键盘路径');}return;
    }
    const predecessor=this.queue;const generation=this.generation;const client=this.client;const context=this.context;
    predecessor.then(async ()=>{
      const assetDir = await prepareNativeLexicon(await imeGroupDir(context), context.resourceManager);
      if(this.computerTarget||this.actorSettingsPending||this.actorSuspended||this.liveQuarantined||this.privacyRestricted()||this.queue!==predecessor||generation!==this.generation||client!==this.client||this.live||this.encoding||!imeStorage.get<boolean>('actorEnabled')||imeStorage.get<string>('voicePhase')!=='idle')return;
      const contactsLease=HarmonyContactNames.lease(context);
      const port=new HarmonyImeLivePort(client,String(generation),()=>this.client===client&&this.generation===generation&&contactsLease.valid(),()=>imeStorage.get<boolean>('editorVerified')===true&&!imeStorage.get<boolean>('password')&&!this.privacyRestricted(),()=>({begin:this.selectionBegin,end:this.selectionEnd,text:this.observedText}));
      // API 23 strings cannot prove absence of entities/spans/composing. No semantic
      // evidence provider is installed; refuse transaction replacement, not fabricated proof.
      try{if(!port.readNow()){imeStorage.setOrCreate('status','编辑器未提供富文本/组合区证明，事务替换不可用');return;}}catch(_){return;}
      this.cloudEpoch++;clearTimeout(this.cloudTimer);this.cloudChoices=[];this.queueEpoch++;
      const decoder=new HarmonyImeLiveDecoder(context,imeStorage.get<boolean>('chinese')===true,this.actorProConfig().scheme||'full',assetDir);
      const controller=new ImeLiveController((op:string,h:string,p:string)=>nativeHost.imeActorLiveCall(op,h,p),port,(raw:string, segments?: Map<string, string>)=>decoder.decode(raw, segments),
        (raw:string,rows:LiveRow[],hint:string)=>{
          if(this.live!==controller||generation!==this.generation)return;
          if(!contactsLease.valid()){this.liveQuarantined=true;this.stopLive();imeStorage.setOrCreate('status','联系人来源或授权已变更，请重新聚焦');return;}
          this.liveQuarantined=this.liveQuarantined||controller.blocked;
          imeStorage.setOrCreate('draftCursor',controller.draftCursor);
          // Revoke old click authority immediately; build presentation only once
          // for the latest payload at the next native frame.
          this.liveRows=[];
          this.segmentHandles.clear();
          this.actorPresentation.offer(() => {
            if (this.live !== controller || generation !== this.generation || this.actorSuspended) return;
            const stable = this.liveRaw === raw && rows.length > 0 && this.exposedLiveRows.length > 0 && rows[0].revision === this.exposedLiveRows[0].revision &&
              !rows[0].id.startsWith('segment:rail:') && !this.exposedLiveRows[0].id.startsWith('segment:rail:');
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
            this.segmentHandles.clear();
            this.liveRows=exposed.filter((old: LiveRow) => {
              const identity = actorSlotKey(old.id, old.text);
              const next = current.get(identity);
              if (duplicates.has(identity) || !next || next.text !== old.text || next.revision !== old.revision) return false;
              // The controller keys segment ownership by object identity. The
              // presentation copy must never be substituted for that handle.
              if (next.id.startsWith('segment:')) this.segmentHandles.set(old, next);
              return true;
            });
            this.exposedLiveRows=exposed;this.liveRaw=raw;
            imeStorage.setOrCreate('actorBlocked',this.liveQuarantined);
            const visible = imeStorage.get<LiveRow[]>('actorRows') || [];
            if (visible.length !== exposed.length || visible.some((row: LiveRow, index: number) => row !== exposed[index])) imeStorage.setOrCreate('actorRows',exposed);
            if (imeStorage.get<string>('preedit') !== raw) imeStorage.setOrCreate('preedit',raw);
            if ((imeStorage.get<string[]>('candidates') || []).length > 0) imeStorage.setOrCreate('candidates',[] as string[]);
            if (imeStorage.get<string>('status') !== hint) imeStorage.setOrCreate('status',hint);
          });
        },()=>{if(this.live===controller){this.stopLive();this.resetCandidates();}},imeStorage.get<boolean>('actorLearning')===true&&HarmonyContactNames.names(context).length===0,imeStorage.get<boolean>('actorCalibration')===true,imeStorage.get<boolean>('chinese')!==true,this.actorProConfig(),(state:LiveStudio)=>{if(this.live===controller)imeStorage.setOrCreate('actorStudio',state);},(handle:string,frame:string):Promise<string>=>{const context=this.context;if(!context)return Promise.reject(new Error('IME context unavailable'));return nativeHost.invokeAsync('ime_translate',JSON.stringify({handle,frame,dataDir:context.filesDir+'/openless',cacheDir:context.cacheDir+'/openless'}));},(before:string):Promise<string[]>=>{const local=this.localLane();return local?local.predict(before,(prefix:string)=>decoder.predict(prefix)):decoder.predict(before);},(handle:string,frame:string):Promise<string>=>nativeHost.invokeAsync('ime_ai',JSON.stringify({handle,frame,dataDir:context.filesDir+'/openless',cacheDir:context.cacheDir+'/openless'})),():LiveHistory[]=>{const now=Date.now();return (this.clipboard?.list()||[]).filter((r:ClipboardEntry)=>r.usedAt>0&&r.usedAt<=now).slice(0,20).map((r:ClipboardEntry):LiveHistory=>({text:r.text,age_ms:now-r.usedAt,pinned:r.pinned}));},()=>{this.writerOwner.quarantine();imeStorage.setOrCreate('actorBlocked',true);},(strokes:LivePoint[][]):Promise<string[]>=>this.inkReader(strokes));
      controller.pinyinComplete = pinyinComplete;
      controller.setExternalPackTerm((raw: string): string => {
        if (this.live !== controller || this.generation !== generation || this.privacyRestricted() ||
          imeStorage.get<boolean>('password') || imeStorage.get<boolean>('editorVerified') !== true ||
          this.compatibilityEditor || this.encoding !== raw || this.candidateBase !== 0) return '';
        const dir = this.vocabularyDir();
        if (!dir) return '';
        return optionalPackHit(dir, raw);
      });
      controller.segmentDecoder = (raw: string): Promise<Map<string, string>> => decoder.decodeSegmentRows(raw);
      this.live=controller;this.livePort=port;this.liveDecoder=decoder;imeStorage.setOrCreate('actorActive',true);
      controller.doubleSpaceEnabled=imeStorage.get<boolean>('doubleSpace')===true;
      controller.autoSpaceLetters=imeStorage.get<boolean>('autoSpaceLetters')===true;
      controller.autoSpaceDigits=imeStorage.get<boolean>('autoSpaceDigits')===true;
      controller.start(JSON.stringify({dataset:'11',replica:'auto',asset_dir:assetDir}));
    }).catch(()=>{});
  }
  selectActorCandidate(row:LiveRow):void{if(this.liveQuarantined||!this.live||!this.liveRows.includes(row)||
    row.consumeStart!==-1||row.consumeEnd!==-1||!row.source||
    row.contentKey!==candidateContentKey(row.source,row.id,row.text,-1,-1))return;
    if (row.id.startsWith('segment:')) {
      const handle = this.segmentHandles.get(row);
      if (!handle || handle.id !== row.id || handle.text !== row.text || handle.revision !== row.revision) return;
      this.playKeySound('selection');
      this.live.choose(handle);
      return;
    }
    this.playKeySound('selection');if(row.id==='clear_recall'){this.live.clearField(true);return;}if(row.id==='delete_recall'){this.live.deleteGesture(0,true,true);return;}if(row.id.startsWith('t9:')){this.live.selectT9(row);return;}if(row.id.startsWith('clip')){this.live.clipboardAction(row);return;}if(row.id.startsWith('suggestion:')){this.live.chooseSuggestion(row);return;}if(row.id.startsWith('page:')){this.exposedLiveRows=[];this.liveRows=[];this.segmentHandles.clear();this.live.showPage(Number(row.id.split(':')[1]));return;}if(row.id==='glide')this.live.adopt(row);else if(row.id==='prediction')this.live.adopt(row,true);else this.live.choose(row);}
  // ---- Assistant (polish / translation) fallback ----
  // The live controller only exists when the experimental actor engine started,
  // which needs actorEnabled + a semantic-evidence provider API 23 cannot give.
  // On ordinary fields it stays undefined and every tap used to die silently.
  // These helpers run the same native work (ime_ai / ime_translate, or the
  // local phrase table) over the editor selection / current draft directly,
  // and write only on an explicit Apply/Insert tap.
  private polishRevision: number = 0;
  private assistantBusy: boolean = false;
  private assistantSource: string = '';
  private assistantSelection: boolean = false;
  private assistantHadSelection: boolean = false;
  private assistantDraft: string = '';
  private computerEpoch: number = 0;
  private computerQueue: Promise<void> = Promise.resolve();
  private computerPending: number = 0;
  private computerSendBarrier: number = 0;
  private computerUnconfirmed: boolean = false;
  private computerTarget: string = '';
  private computerFingerprint: string = '';
  private computerDraftText: string = '';
  private computerDraftRevision: number = 0;
  private get computerDraft(): string { return this.computerDraftText; }
  private set computerDraft(text: string) {
    if (text === this.computerDraftText) return;
    this.computerDraftText = text;
    this.computerStart = text.length; this.computerEnd = text.length;
    this.computerDraftRevision++;
  }
  private computerStart: number = 0;
  private computerEnd: number = 0;
  private computerEditable(epoch: number, revision: number): boolean {
    return this.computerExitCurrent(epoch) && revision === this.computerDraftRevision && this.computerAllowed() &&
      !this.computerPaused && !this.computerRealtime && !this.computerPending && !this.computerState?.input && !this.computerVoicePhase;
  }
  computerSelection(epoch: number, revision: number, begin: number, end: number): void {
    if (!this.computerEditable(epoch, revision) || !Number.isInteger(begin) || !Number.isInteger(end) ||
      begin < 0 || end < begin || end > this.computerDraft.length) return;
    const text = this.computerDraft;
    if ([begin, end].some((at: number) => at > 0 && at < text.length &&
      text.charCodeAt(at) >= 0xdc00 && text.charCodeAt(at) <= 0xdfff)) return;
    this.computerStart = begin; this.computerEnd = end;
  }
  computerEdit(epoch: number, revision: number, text: string): boolean {
    if (!this.computerEditable(epoch, revision) || !validComputerDraft(text)) return false;
    this.computerDraft = text;
    this.paintComputer('编辑后发送');
    return true;
  }
  computerMode(epoch: number, realtime: boolean): void {
    if (!this.computerExitCurrent(epoch) || !this.computerAllowed() || this.computerPaused || this.computerVoicePhase ||
      realtime === this.computerRealtime) return;
    if (this.computerPending) { this.paintComputer('请等当前输入完成'); return; }
    if (this.computerState?.input) { this.paintComputer('请先选词或清除拼音'); return; }
    if (this.computerDraft) { this.paintComputer('请先发送或清空草稿'); return; }
    this.computerRealtime = realtime;
    this.computerDraftRevision++;
    imeStorage.setOrCreate('computerRealtime', realtime);
    this.paintComputer(realtime ? '实时发送' : '编辑后发送');
  }
  async computerSwitchDevice(epoch: number, target: string): Promise<void> {
    if (!target || !this.computerExitCurrent(epoch) || !this.computerAllowed() || this.computerPaused ||
      this.computerVoicePhase || target === this.computerTarget) return;
    if (this.computerExitPrompt() || this.computerDigits) { this.paintComputer('请先完成输入再切换电脑'); return; }
    const generation = this.generation;
    const current = (): boolean => this.computerExitCurrent(epoch) && generation === this.generation && this.computerAllowed();
    this.computerPaused = true;
    imeStorage.setOrCreate('computerPaused', true);
    this.paintComputer('正在连接…');
    try {
      const pairing = await savedPairing(target);
      if (!current()) return;
      const fingerprint = pairing.cert_sha256 || '';
      if (!fingerprint) throw new Error('changed_device');
      await connectComputer(pairing);
      if (!current()) return;
      if (!await computerConnected(target, fingerprint)) throw new Error('connection_failed');
      if (!current()) return;
      this.computerEpoch++;
      this.computerTarget = target;
      this.computerFingerprint = fingerprint;
      this.computerPaused = false;
      imeStorage.setOrCreate('computerPaused', false);
      imeStorage.setOrCreate('computerTarget', target);
      this.paintComputer(this.computerRealtime ? '实时发送' : '编辑后发送');
    } catch (_) {
      if (current()) this.paintComputer('连接失败，请退出后重连');
    } finally {
      if (this.computerExitCurrent(epoch) && !current()) this.endComputerInput();
    }
  }
  private computerVoicePhase: string = '';
  private computerDictation?: ComputerDictation;
  private computerTiles: number[][] = [];
  private computerOptions: RecordingStyle[] = [];
  private computerRects: number[][] = [];
  private computerViewport: number[] = [];
  private computerRow: number = -1;
  private computerReturn: number = -1;
  private resetComputerPicker(kind: string): void {
    this.computerOptions = []; this.computerRects = []; this.computerViewport = [];
    this.computerRow = -1; this.computerReturn = -1;
    imeStorage.setOrCreate('computerVoicePicker', kind);
  }
  private resetComputerHold(holding: boolean): void {
    this.computerTiles = [];
    this.resetComputerPicker('');
    imeStorage.setOrCreate('computerVoiceHolding', holding);
    imeStorage.setOrCreate('computerVoiceCancelArmed', false);
    imeStorage.setOrCreate('computerVoiceCaptureEnded', false);
    imeStorage.setOrCreate('computerVoiceSystem', false);
    for (const suffix of ['Slide', 'StyleId', 'StyleRevision', 'StyleName', 'LangId', 'LangName']) {
      imeStorage.setOrCreate('computerVoice' + suffix, '');
    }
  }
  async computerRecordingStyles(): Promise<RecordingStyle[]> {
    const take = this.computerDictation;
    if (!take || this.computerVoicePhase !== 'recording') return [];
    const styles = await take.recordingStyles();
    return take === this.computerDictation ? styles : [];
  }
  changeComputerPicker(epoch: number, kind: string): void {
    if (!this.computerExitCurrent(epoch) || !this.computerDictation || this.computerVoicePhase !== 'recording' ||
      imeStorage.get<boolean>('computerVoiceHolding') || !['', 'polish', 'translate'].includes(kind)) return;
    this.resetComputerPicker(kind);
  }
  chooseComputerOption(kind: string, opt: RecordingStyle): void {
    if (!this.computerDictation || this.computerVoicePhase !== 'recording' || !this.computerAllowed() || !this.voiceAllowed() ||
      !['polish', 'translate'].includes(kind) || imeStorage.get<string>('computerVoicePicker') !== kind) return;
    const key = kind === 'polish' ? 'computerVoiceStyle' : 'computerVoiceLang';
    const holding = imeStorage.get<boolean>('computerVoiceHolding');
    const clear = !holding && imeStorage.get<string>(key + 'Id') === opt.id;
    const language = kind === 'translate' ? opt.id : imeStorage.get<string>('computerVoiceLangId') || '';
    const limited = kind === 'polish' || imeStorage.get<string>('computerVoiceStyleId') || imeStorage.get<boolean>('computerVoiceSystem');
    if (!clear && language && this.voiceTranslationIssue(limited ? language : '')) return;
    imeStorage.setOrCreate(key + 'Id', clear ? '' : opt.id);
    imeStorage.setOrCreate(key + 'Name', clear ? '' : opt.name);
    if (kind === 'polish') imeStorage.setOrCreate('computerVoiceStyleRevision', clear ? '' : opt.revision || '');
    if (!holding) this.resetComputerPicker('');
  }
  setComputerTile(index: number, x: number, y: number, w: number, h: number): void {
    if (imeStorage.get<boolean>('computerVoiceHolding')) this.computerTiles[index] = [x, y, x + w, y + h];
  }
  setComputerOptionViewport(kind: string, x: number, y: number, w: number, h: number): void {
    if (imeStorage.get<string>('computerVoicePicker') === kind) this.computerViewport = [x, y, x + w, y + h];
  }
  setComputerOptionRect(kind: string, index: number, opt: RecordingStyle, x: number, y: number, w: number, h: number): void {
    if (imeStorage.get<string>('computerVoicePicker') !== kind) return;
    this.computerOptions[index] = opt;
    this.computerRects[index] = [x, y, x + w, y + h];
  }
  moveComputerHold(epoch: number, dy: number, x: number, y: number): void {
    if (!this.computerExitCurrent(epoch) || !this.computerDictation || !imeStorage.get<boolean>('computerVoiceHolding')) return;
    const inside = (r: number[]): boolean => !!r && x >= r[0] && y >= r[1] && x < r[2] && y < r[3];
    const actions = ['cancel', 'polish', 'translate', 'hold'];
    // Before layout only, preserve the old upward escape. Once mounted use the actual tiles.
    let target = !this.computerTiles.length && dy <= -44 ? 'cancel' : '';
    for (let i = 0; i < this.computerTiles.length; i++) if (inside(this.computerTiles[i])) target = actions[i];
    const picker = imeStorage.get<string>('computerVoicePicker') || '';
    this.computerReturn = -1;
    if (target) this.computerRow = -1;
    if ((target === 'polish' || target === 'translate') && target !== picker) {
      this.resetComputerPicker(target);
    } else if (!target && picker && inside(this.computerViewport)) {
      for (let i = 0; i < this.computerRects.length; i++) {
        const rect = this.computerRects[i];
        if (!inside(rect)) continue;
        // Only replace a lower choice on the way back if the finger actually lifts here.
        if (rect[3] <= this.computerRow) this.computerReturn = i;
        else { this.computerRow = rect[1]; this.chooseComputerOption(picker, this.computerOptions[i]); }
        break;
      }
    }
    imeStorage.setOrCreate('computerVoiceSlide', target);
    imeStorage.setOrCreate('computerVoiceCancelArmed', target === 'cancel');
  }
  releaseComputerHold(epoch: number): void {
    if (!this.computerExitCurrent(epoch) || !this.computerDictation || !imeStorage.get<boolean>('computerVoiceHolding')) return;
    if (imeStorage.get<boolean>('computerVoiceCancelArmed')) { this.cancelComputerVoice(epoch); return; }
    const picker = imeStorage.get<string>('computerVoicePicker') || '';
    if (this.computerReturn >= 0) this.chooseComputerOption(picker, this.computerOptions[this.computerReturn]);
    const slide = imeStorage.get<string>('computerVoiceSlide');
    imeStorage.setOrCreate('computerVoiceHolding', false);
    imeStorage.setOrCreate('computerVoiceSlide', '');
    const selected = !!imeStorage.get<string>('computerVoiceStyleId');
    const needsChoice = picker === 'translate' && !imeStorage.get<string>('computerVoiceLangId');
    if (slide === 'hold' || (picker && (!selected || needsChoice))) {
      if (slide === 'hold' || !slide) this.resetComputerPicker('');
      return;
    }
    this.computerVoice(epoch);
  }
  cancelComputerVoice(epoch: number): void {
    if (!this.computerExitCurrent(epoch)) return;
    const take = this.computerDictation;
    this.computerDictation = undefined;
    this.resetComputerHold(false);
    this.computerVoicePhase = '';
    imeStorage.setOrCreate('computerVoicePhase', '');
    imeStorage.setOrCreate('computerVoiceWave', [0, 0, 0]);
    take?.cancel();
    if (take) this.paintComputer('已取消听写');
  }
  computerVoice(epoch: number): void {
    const context = this.context;
    if (!context || !this.computerExitCurrent(epoch) || this.computerPaused || !this.computerAllowed()) return;
    if (this.computerDictation) {
      const activeTake = this.computerDictation;
      const style = imeStorage.get<string>('computerVoiceStyleId') || '';
      const language = imeStorage.get<string>('computerVoiceLangId') || '';
      const revision = imeStorage.get<string>('computerVoiceStyleRevision') || '';
      if (language && this.voiceTranslationIssue(style || imeStorage.get<boolean>('computerVoiceSystem') ? language : '')) {
        this.cancelComputerVoice(epoch); this.paintComputer('翻译不可用，未发送'); return;
      }
      activeTake.stop(style, language, revision, (source: string, target: string): Promise<string> => {
        const current = (): boolean => this.computerDictation === activeTake && this.computerExitCurrent(epoch) &&
          this.computerVoicePhase === 'processing' && this.computerAllowed() && this.voiceAllowed() && !this.computerPaused;
        const langs = InputSession.ASSISTANT_LANGS;
        const to = langs.indexOf(target);
        if (!current() || to < 0 || this.actorProConfig().translation === false || Array.from(source).length > 1024) return Promise.resolve('');
        const from = this.translationSourceLanguage(source, 'zh');
        if (from === target) return Promise.resolve('');
        const local = this.localTranslateText(source, langs.indexOf(from), to);
        if (local) return Promise.resolve(local);
        const allowed = (): boolean => current() && !this.voiceTranslationIssue(target) &&
          this.actorProConfig().translation_cloud === true;
        return allowed() ? this.translateViaTicket(source, from, target, allowed) : Promise.resolve('');
      });
      return;
    }
    if (this.computerPending || this.computerState?.input || this.computerDigits || this.computerUnconfirmed ||
      !this.voiceAllowed() || imeStorage.get<string>('voicePhase') !== 'idle') { this.paintComputer('请先完成当前输入'); return; }
    const take = new ComputerDictation();
    const revision = this.computerDraftRevision;
    const generation = this.generation;
    const fingerprint = this.computerFingerprint;
    const target = this.computerTarget;
    this.computerDictation = take;
    this.resetComputerHold(true);
    const allowed = (): boolean => {
      if (this.computerDictation !== take) return false;
      const valid = this.computerExitCurrent(epoch) &&
        this.computerAllowed() && this.voiceAllowed() && !this.computerPaused && generation === this.generation &&
        revision === this.computerDraftRevision && this.context === context && this.computerTarget === target &&
        this.computerFingerprint === fingerprint;
      if (!valid) this.cancelComputerVoice(epoch);
      return valid;
    };
    take.start(context, allowed, (phase: string, text: string): void => {
      if (!allowed()) return;
      if (phase !== 'recording') imeStorage.setOrCreate('computerVoiceWave', [0, 0, 0]);
      if (phase === 'processing' || phase === 'done' || phase === 'error') this.resetComputerHold(false);
      if (phase === 'done' || phase === 'error') {
        this.computerDictation = undefined;
        this.computerVoicePhase = '';
        imeStorage.setOrCreate('computerVoicePhase', '');
        if (phase === 'error') { this.paintComputer(text); return; }
        const line = text.replace(/[\r\n\u2028\u2029]+/g, ' ').trim();
        if (!line || !validComputerText(line)) { this.paintComputer('听写内容无效或过长，未发送'); return; }
        this.computerKey('dictation:' + line, revision);
        return;
      }
      this.computerVoicePhase = phase;
      imeStorage.setOrCreate('computerVoicePhase', phase);
      this.paintComputer(phase === 'processing' ? '正在识别…' : phase === 'starting' ? '正在启动…' : '正在听写…');
    }, (wave: number[]): void => {
      if (this.computerDictation === take && this.computerVoicePhase === 'recording') {
        imeStorage.setOrCreate('computerVoiceWave', wave);
      }
    }, (ended: boolean): void => {
      if (!allowed()) return;
      imeStorage.setOrCreate('computerVoiceSystem', true);
      imeStorage.setOrCreate('computerVoiceCaptureEnded', ended);
    });
  }
  private computerRealtime: boolean = false;
  private computerPaused: boolean = false;
  private computerState?: RimeState;
  private computerDigits: string = '';
  private computerQueries: string[] = [];
  private computerChinese: boolean = true;

  private computerAllowed(): boolean {
    return !!this.client && !!this.context && this.fullAccess() && !this.privacyRestricted() &&
      imeStorage.get<boolean>('editorVerified') === true && imeStorage.get<boolean>('password') === false;
  }

  beginComputerInput(target: string, fingerprint: string, realtime: boolean): boolean {
    if (!target || !fingerprint || this.computerTarget || !this.computerAllowed() || this.liveQuarantined ||
      this.pendingEdits || this.encoding || this.cardInput || this.live?.hasDraft() || (this.live && !this.live.canHandoff()) ||
      imeStorage.get<string>('preedit') || imeStorage.get<boolean>('pendingCommit') ||
      imeStorage.get<boolean>('writeInFlight') || imeStorage.get<string>('voicePhase') !== 'idle') return false;
    this.computerEpoch++;
    this.computerTarget = target;
    this.computerChinese = imeStorage.get<boolean>('chinese') !== false;
    if (this.live) this.stopLive();
    this.computerFingerprint = fingerprint;
    this.computerRealtime = realtime;
    this.computerPaused = false;
    imeStorage.setOrCreate('computerRealtime', realtime);
    imeStorage.setOrCreate('computerPaused', false);
    this.paintComputer(realtime ? '实时发送' : '编辑后发送');
    imeStorage.setOrCreate('computerTarget', target);
    return true;
  }

  private paintComputer(status: string): void {
    imeStorage.setOrCreate('computerDraft', this.computerDraft);
    imeStorage.setOrCreate('computerCaret', this.computerEnd);
    imeStorage.setOrCreate('computerDraftRevision', this.computerDraftRevision);
    if (!this.computerState?.candidates?.length || this.computerPaused) imeStorage.setOrCreate('computerExpanded', false);
    imeStorage.setOrCreate('computerStatus', status);
    imeStorage.setOrCreate('computerComposing', !!this.computerState?.input);
    imeStorage.setOrCreate('computerRaw', this.computerState?.preedit || '');
    imeStorage.setOrCreate('computerChoices', this.computerState?.candidates || new Array<string>());
    imeStorage.setOrCreate('computerHasMore', this.computerState?.candidateHasNext === true);
    imeStorage.setOrCreate('computerChoiceRevision', this.computerState?.revision ?? -1);
    imeStorage.setOrCreate('computerChoiceEpoch', this.computerEpoch);
    imeStorage.setOrCreate('computerQueries', this.computerQueries);
  }

  endComputerInput(): void {
    if (!this.computerTarget) return;
    this.cancelComputerVoice(this.computerEpoch);
    this.computerEpoch++;
    this.computerQueue = Promise.resolve();
    this.computerPending = 0;
    this.computerUnconfirmed = false;
    const state = this.computerState;
    this.computerState = undefined;
    this.computerTarget = '';
    this.computerFingerprint = '';
    this.computerDigits = '';
    this.computerQueries = [];
    imeStorage.setOrCreate('chinese', this.computerChinese);
    this.computerDraft = '';
    imeStorage.setOrCreate('computerTarget', '');
    this.paintComputer('');
    if (state) rimeRequest('destroy', state.session).catch(() => {});
    disconnectComputer().catch(() => {});
  }

  computerExitCurrent(epoch: number): boolean {
    return !!this.computerTarget && epoch === this.computerEpoch;
  }

  computerExitPrompt(): string {
    if (this.computerUnconfirmed) return '请核对电脑是否收到，仍退出？';
    if (this.computerPending > 0) return '输入处理中，仍退出？';
    return this.computerDraft || this.computerState?.input ? '放弃未发送内容？' : '';
  }

  // Bind the displayed row, not whatever occupies its index when a delayed tap arrives.
  computerChoiceAction(epoch: number, revision: number, index: number, word: string): () => void {
    return (): void => {
      const state = this.computerState;
      if (epoch !== this.computerEpoch || !state || revision !== state.revision ||
        state.candidates[index] !== word || state.commit) return;
      this.computerKey(`pick:${index}`);
    };
  }

  // A delayed UI click must never send a newer draft, even with identical text.
  computerSendAction(epoch: number, draftRevision: number): () => void {
    return (): void => {
      if (epoch === this.computerEpoch && !this.computerRealtime) this.computerKey('send', draftRevision);
    };
  }

  computerMoreAction(epoch: number, revision: number, offset: number): () => void {
    return (): void => {
      if (epoch === this.computerEpoch) this.computerKey(`more:${offset}@${revision}`);
    };
  }

  computerKey(key: string, draftRevision?: number, held?: () => boolean): void {
    if (!this.computerTarget) return;
    if (key === 'exit' || !this.computerAllowed()) {
      this.endComputerInput();
      if (key === 'exit') this.maybeStartLive();
      return;
    }
    if (this.computerPaused || this.computerVoicePhase) return;
    if (key === 'backspace' && this.computerRealtime && !this.computerState?.input) {
      if (this.computerPending || this.computerDigits || this.computerUnconfirmed) return;
      key = 'remoteBackspace';
    }
    const epoch = this.computerEpoch;
    const binding = this.generation;
    const revision = this.computerState?.revision;
    const sendBarrier = this.computerSendBarrier;
    const current = (): boolean => epoch === this.computerEpoch && binding === this.generation &&
      !this.computerPaused && this.computerAllowed();
    this.computerPending++;
    this.computerQueue = this.computerQueue.then(async (): Promise<void> => {
      if (!current() || (held && !held())) return;
      if (key === 'send' && sendBarrier !== this.computerSendBarrier) return;
      if (draftRevision !== undefined && draftRevision !== this.computerDraftRevision) {
        if (this.computerDraft) this.paintComputer('草稿已更新，请重新确认发送');
        return;
      }
      await this.processComputerKey(key, revision, current, held);
    }).catch((error: Error) => {
      if (epoch !== this.computerEpoch) return;
      if (error.message === 'computer_rejected' && this.computerUnconfirmed) {
        // Definitive refusal: never prepend refused realtime text to the next key.
        // An explicit draft stays editable, but already queued send taps must not replay it.
        this.computerUnconfirmed = false;
        if (this.computerRealtime) this.computerDraft = '';
        else this.computerSendBarrier++;
        if (held && held === this.computerDeleteCurrent) this.endDeletePress();
        this.paintComputer('');
        return;
      }
      this.computerPaused = true;
      imeStorage.setOrCreate('computerPaused', true);
      if (error.message === 'changed_device' || error.message === 'invalid_text') {
        this.computerUnconfirmed = false;
      }
      if (key === 'remoteBackspace' && this.computerUnconfirmed) this.paintComputer('退格结果未知，请核对电脑，勿重复删除');
      else if (this.computerUnconfirmed) this.paintComputer('未确认上屏，请先核对电脑，勿重复发送');
      else if (error.message === 'connection_failed' || error.message === 'changed_device') {
        this.paintComputer('未发送，连接已变化，请重新连接电脑');
      } else this.paintComputer('未发送，请检查输入状态');
    }).finally(() => {
      if (epoch === this.computerEpoch) this.computerPending--;
    });
  }

  private async processComputerKey(key: string, revision: number | undefined, current: () => boolean,
    held?: () => boolean): Promise<void> {
    const context = this.context;
    if (!context) return;
    let text = '';
    let state = this.computerState;
    if (key.startsWith('more:')) {
      if (!state || !state.input || state.commit || !state.candidateHasNext || state.revision !== revision) return;
      const offset = state.candidates.length;
      if (key !== `more:${offset}@${state.revision}`) return;
      try {
        const page = await rimeRequest('candidates', state.session, `${offset}@${state.revision}`);
        if (!current() || this.computerState !== state || page.session !== state.session || page.input !== state.input ||
          page.revision !== state.revision || page.candidateOffset !== offset || page.commit) return;
        state.candidates = state.candidates.concat(page.candidates);
        state.candidateHasNext = page.candidates.length > 0 && page.candidateHasNext === true;
        this.paintComputer('');
      } catch (_) {
        if (current()) this.paintComputer('候选加载失败，请重试');
      }
      return;
    }
    if (key === 'language') {
      if (state?.input) { this.paintComputer('请先选词或清除拼音'); return; }
      imeStorage.setOrCreate('chinese', !imeStorage.get<boolean>('chinese'));
      this.paintComputer('');
      return;
    }
    if (key === 'clear') {
      if (!state || revision !== state.revision || !state.input) return;
      const cleared = await rimeRequest('clear', state.session);
      if (!current()) return;
      this.computerState = cleared;
      this.computerDigits = '';
      this.computerQueries = [];
      this.paintComputer('');
      return;
    }
    if (key === 'enter') { this.paintComputer('电脑输入仅支持单行，回车不发送'); return; }
    if (key.startsWith('type:')) {
      const letter = key.slice(5);
      key = imeStorage.get<boolean>('chinese') && (/^[a-z]$/i.test(letter) || (letter === "'" && state?.input)) ?
        letter.toLowerCase() : 'literal:' + letter;
    }
    if (key === 'remoteBackspace') {
      if (this.computerRealtime && !state?.input && !this.computerDigits && !this.computerDraft) {
        await this.dispatchComputer(current, undefined, held);
      }
      return;
    }
    if (key.startsWith('dictation:')) {
      if (state?.input || this.computerDigits) return;
      text = key.slice(10);
    } else if (key === 'send') {
      if (state?.input) { this.paintComputer('请先选词'); return; }
      if (!this.computerDraft || this.computerRealtime) return;
    } else if (key === 'backspace' && !state?.input) {
      if (this.computerRealtime) return;
      let start = this.computerStart;
      if (start === this.computerEnd && start > 0) {
        const chars = Array.from(this.computerDraft.slice(0, start));
        start -= chars[chars.length - 1].length;
      }
      this.computerDraft = this.computerDraft.slice(0, start) + this.computerDraft.slice(this.computerEnd);
      this.computerStart = start; this.computerEnd = start;
      this.paintComputer('编辑后发送'); return;
    } else if (key.startsWith('literal:') || (key === 'space' && !state?.input)) {
      if (state?.input) { this.paintComputer('请先选词'); return; }
      text = key === 'space' ? ' ' : key.slice(8);
      if (Array.from(text).length !== 1) { this.paintComputer('仅支持单个字符'); return; }
    } else {
      const pick = /^pick:[0-9]+$/.test(key);
      const reading = key.startsWith('reading:');
      const nine = /^[2-9]$/.test(key) || reading || (key === 'backspace' && !!this.computerDigits);
      if ((pick || reading) && (!state || revision !== state.revision)) return;
      if (!nine && !pick && key !== 'space' && key !== 'backspace' && !/^[a-z']$/.test(key)) return;
      if (nine && (!imeStorage.get<boolean>('chinese') || (state?.input && !this.computerDigits))) return;
      if (!state) {
        const dir = await prepareNativeLexicon(context.filesDir, context.resourceManager);
        if (!current()) return;
        state = await createNativePinyin(dir, false);
        if (!current()) { await rimeRequest('destroy', state.session); return; }
        this.computerState = state;
      }
      let next: RimeState;
      if (nine) {
        const digits = reading ? this.computerDigits : key === 'backspace' ? this.computerDigits.slice(0, -1) : this.computerDigits + key;
        if (digits.length > 32 || (reading && !digits)) return;
        const queries: string[] = digits ? rankT9Queries(await this.t9QueriesFor(digits)) : [];
        if (!current()) return;
        const query = reading ? key.slice(8) : queries[0] || '';
        if (digits && (!query || !queries.includes(query))) { this.paintComputer('请选择有效读音'); return; }
        next = await rimeRequest('t9_encoding', state.session, query);
        if (!current()) return;
        this.computerDigits = digits;
        this.computerQueries = queries;
      } else {
        const code = key === 'backspace' ? 65288 : key === 'space' ? 32 : key.charCodeAt(0);
        next = await rimeRequest(pick ? 'select_absolute' : 'key', state.session,
          pick ? key.slice(5) + '@' + state.revision : String(code));
        if (!current()) return;
        this.computerDigits = '';
        this.computerQueries = [];
      }
      text = next.commit;
      this.computerState = next;
      if (!text) { this.paintComputer(''); return; }
    }
    const editing = !this.computerRealtime && key !== 'send';
    const caret = this.computerStart + text.length;
    const draft = editing ? this.computerDraft.slice(0, this.computerStart) + text +
      this.computerDraft.slice(this.computerEnd) : this.computerDraft + text;
    if (editing ? !validComputerDraft(draft) : !validComputerText(draft)) {
      if (key === 'send') { this.paintComputer('请添加正文后再发送'); return; }
      if (this.computerState?.commit) {
        const cleared = await rimeRequest('clear', this.computerState.session);
        if (!current()) return;
        this.computerState = cleared;
      }
      this.paintComputer('未加入草稿：仅支持单行，最多4096字节');
      return;
    }
    this.computerDraft = draft;
    if (editing) { this.computerStart = caret; this.computerEnd = caret; }
    if (this.computerState?.commit) {
      const next = await rimeRequest('ack', this.computerState.session);
      if (!current()) return;
      this.computerState = next;
    }
    if (editing) { this.paintComputer('编辑后发送'); return; }
    await this.dispatchComputer(current, draft);
  }

  private async dispatchComputer(current: () => boolean, draft?: string, held?: () => boolean): Promise<void> {
    this.paintComputer('');
    const target = this.computerTarget;
    const fingerprint = this.computerFingerprint;
    if (!await computerConnected(target, fingerprint)) throw new Error('connection_failed');
    if (!current()) return;
    // Drop an unsent repeat on release. Once sent, always settle its ACK even after Up.
    if (held && !held()) { this.paintComputer(''); return; }
    this.computerUnconfirmed = true;
    if (draft === undefined) await sendComputerBackspace(target, fingerprint);
    else await sendComputerText(draft, target, fingerprint);
    if (!current()) return;
    this.computerUnconfirmed = false;
    this.computerDraft = '';
    this.paintComputer(draft === undefined ? '电脑已确认退格' : '');
  }

  private cardInput: boolean = false;
  private cardText: string = '';
  beginCardInput(): void {
    if (this.computerTarget) return;
    if (this.cardInput || this.live || this.liveQuarantined || !this.client ||
      !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password') ||
      !imeStorage.get<boolean>('fullAccess') || imeStorage.get<boolean>('pendingCommit')) return;
    this.cardInput = true;
    this.assistantDraft = '';
    this.assistantSelection = false;
    this.assistantHadSelection = false;
    this.setCardText('');
    imeStorage.setOrCreate('cardEditing', true);
  }
  private cardRevision: number = 0;
  private cardStart: number = 0;
  private cardEnd: number = 0;
  private cardEditable(revision: number): boolean {
    return this.cardInput && revision === this.cardRevision && !!this.client && !this.liveQuarantined &&
      imeStorage.get<boolean>('editorVerified') === true && imeStorage.get<boolean>('fullAccess') === true &&
      !imeStorage.get<boolean>('password') && !imeStorage.get<boolean>('pendingCommit');
  }
  cardSelection(revision: number, start: number, end: number): void {
    if (!this.cardEditable(revision) || !Number.isInteger(start) || !Number.isInteger(end) ||
      start < 0 || start > end || end > this.cardText.length) return;
    if ([start, end].some((i: number) => i > 0 && i < this.cardText.length &&
      this.cardText.charCodeAt(i) >= 0xdc00 && this.cardText.charCodeAt(i) <= 0xdfff)) return;
    this.cardStart = start; this.cardEnd = end;
  }
  cardEdit(revision: number, value: string): boolean {
    if (!this.cardEditable(revision) || this.pendingEdits || this.encoding) return false;
    const suffix = this.cardText.slice(this.cardEnd);
    this.setCardText(value, value.endsWith(suffix) ? value.length - suffix.length : value.length);
    return true;
  }
  private replaceCardSelection(value: string): void {
    this.setCardText(this.cardText.slice(0, this.cardStart) + value + this.cardText.slice(this.cardEnd),
      this.cardStart + value.length);
  }
  private setCardText(text: string, caret: number = text.length): void {
    this.cardStart = caret; this.cardEnd = caret;
    this.cardRevision++;
    this.polishRevision++;
    this.assistantBusy = false;
    this.translationRevision++;
    this.cardText = text;
    imeStorage.setOrCreate('cardText', text);
    imeStorage.setOrCreate('cardCaret', caret);
    imeStorage.setOrCreate('cardRevision', this.cardRevision);
    this.publishStudio('', '', false, '', '', '', '');
  }
  endCardInput(): void {
    if (!this.cardInput) return;
    this.cardInput = false;
    this.queueEpoch++;
    this.setCardText('');
    imeStorage.setOrCreate('cardEditing', false);
    this.clearEnglishWord();
    this.resetCandidates();
    if (this.client && this.rimeSession) this.rimeOperation('clear', '');
  }
  private assistantLanguageIdx: number = 0;
  private translationRevision: number = 0;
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
    const next: LiveStudio = { aiSource: cur.aiSource, aiPreview: aiPreview, aiStatus: aiStatus, aiSelection: !!aiPreview && this.assistantSelection, aiBusy: aiBusy, raw: cur.raw, source: source !== '' ? source : cur.source, target: target !== '' ? target : cur.target, preview: preview, status: status, ink: cur.ink };
    imeStorage.setOrCreate('actorStudio', next);
    imeStorage.setOrCreate('status', next.aiStatus || next.status || '');
  }
  private assistantSourceText(): string {
    this.assistantSelection = false;
    if (this.cardInput) return this.cardText;
    const begin = this.selectionBegin;
    const end = this.selectionEnd;
    if (!this.client || begin < 0 || begin >= end || !this.observedText || end > this.observedText.length) return '';
    this.assistantSelection = true;
    return this.observedText.slice(begin, end);
  }
  // The card exposes only a target. Prefer the script of the current draft
  // over the source left by an earlier language pair.
  private translationSourceLanguage(text: string, fallback: string): string {
    if (/[ぁ-ゖァ-ヺｦ-ﾝ]/.test(text)) return 'ja';
    if (/[가-힣ㄱ-ㅣ]/.test(text)) return 'ko';
    if (/[㐀-鿿]/.test(text)) return 'zh';
    if (/[a-zA-Z]/.test(text)) return 'en';
    return fallback;
  }
  private localTranslateText(source: string, fromIdx: number, toIdx: number): string {
    const clean = source.trim().replace(/[。！!.．?？]+$/, '').toLowerCase();
    for (const row of InputSession.ASSISTANT_LOCAL) {
      if (row[fromIdx].toLowerCase() === clean) return row[toIdx];
    }
    return '';
  }
  /**
   * Enabling local assistant UI must not switch the editor transport. Live mode
   * does not support the ordinary style catalog and can invalidate the draft.
   */
  enableAssistantFeature(flag: string): void {
    if (flag !== 'ai_panel' && flag !== 'translation') return;
    if (this.privacyRestricted()) {
      imeStorage.setOrCreate('status', '请先开启完全访问后启用');
      return;
    }
    const config = this.actorProConfig();
    if (flag === 'ai_panel') config.ai_panel = true; else config.translation = true;
    const value = JSON.stringify(config);
    const accepted = this.writeSetting('actorPro', value, () => {
      imeStorage.setOrCreate('actorPro', value);
      imeStorage.setOrCreate('status', '已启用');
    }, (success: boolean) => {
      if (!success) imeStorage.setOrCreate('status', '启用失败，请重试');
    }, () => !this.privacyRestricted());
    if (!accepted) imeStorage.setOrCreate('status', '设置尚未就绪或正在保存，请稍后重试');
  }

  actorTranslationLanguage(source: boolean): void {
    if (this.live) { this.live.cycleTranslationLanguage(source); return; }
    const langs = InputSession.ASSISTANT_LANGS;
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    let from = studio?.source || 'zh';
    let to = studio?.target || 'en';
    this.assistantLanguageIdx = (langs.indexOf(source ? from : to) + 1) % langs.length;
    if (source) from = langs[this.assistantLanguageIdx];
    else to = langs[this.assistantLanguageIdx];
    this.resetTranslationPair(from, to);
  }
  private resetTranslationPair(from: string, to: string): void {
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    if (studio?.source === from && studio.target === to) return;
    this.translationRevision++;
    this.publishStudio(studio?.aiPreview || '', studio?.aiStatus || '', this.assistantBusy, '', '', from, to);
  }
  setTranslationLanguage(code: string): void {
    if (!InputSession.ASSISTANT_LANGS.includes(code)) return;
    if (this.live) { this.live.setTranslationLanguage(code); return; }
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    this.resetTranslationPair(studio?.source || 'zh', code);
  }
  actorTranslationSource(send: boolean = false): void {
    if (this.live) { this.live.adoptTranslationSource(send); return; }
    const notice = (message: string): void => {
      this.publishStudio('', '', false, '', message, '', '');
    };
    if (this.liveQuarantined || this.computerTarget) { notice('请重新聚焦手机输入框'); return; }
    if (this.privacyRestricted() || !this.fullAccess()) { notice('请允许输入法完全访问后重试'); return; }
    if (this.pendingEdits > 0 || imeStorage.get<boolean>('writeInFlight')) { notice('请先完成当前输入'); return; }
    if (this.actorProConfig().translation === false) { notice('请在键盘设置中开启「翻译输入」'); return; }
    this.polishRevision++;
    this.assistantBusy = false;
    this.publishStudio('', '', false, '', '', '', '');
    const revision = ++this.translationRevision;
    const generation = this.generation;
    const source = this.assistantSourceText();
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    const from = this.translationSourceLanguage(source, studio?.source || 'zh');
    const to = studio?.target || 'en';
    if (!source.trim() || (!this.cardInput && !this.assistantSelection)) { this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiBusy || false), '', '请选中文字或输入草稿', '', ''); return; }
    const langs = InputSession.ASSISTANT_LANGS;
    const fromIdx = langs.indexOf(from);
    const targetIdx = langs.indexOf(to);
    if (fromIdx < 0 || targetIdx < 0) { notice('请选择支持的翻译语言'); return; }
    if (from === to) { this.publishStudio('', '', false, '', '原文与目标语言相同，请选择其他目标语言', from, to); return; }
    if (Array.from(source).length > 1024) { notice('翻译原文不能超过1024个字符'); return; }
    if (/[\x00-\x08\x0b-\x1f\x7f-\x9f]/.test(source)) { notice('翻译原文含不支持的控制字符'); return; }
    this.assistantSource = source;
    this.publishStudio('', '', true, '', '翻译中…', from, to);
    const local = this.localTranslateText(source, fromIdx, targetIdx);
    const begin = this.selectionBegin;
    const end = this.selectionEnd;
    const deliver = (text: string): void => {
      if (begin !== this.selectionBegin || end !== this.selectionEnd) {
        this.publishStudio('', '', false, '', '输入位置已变化，请重新发送', '', ''); return;
      }
      this.publishStudio('', '', false, text, '', '', '');
      if (send) this.actorTranslationCommit();
    };
    if (local) { deliver(local); return; }
    // HM-Translate-A: name the exact gate that stopped the request instead of
    // one catch-all string, so a permissions/flag problem is not mistaken for
    // a vocabulary miss.
    const pro = this.actorProConfig();

    if (this.privacyRestricted()) { notice('需要完全访问权限：请在系统设置中允许本输入法完全访问后重试'); return; }
    if (!this.context) { notice('输入法会话未就绪，请重新聚焦输入框后重试'); return; }
    if (pro.translation === false) { notice('请在键盘设置中开启「翻译输入」'); return; }
    if (pro.translation_cloud !== true) { notice('本地词表无此词，请在键盘设置中开启「使用大模型翻译」'); return; }
    const context = this.context;
    const owner = this.client;
    const mode = this.modeEpoch;
    const epoch = this.queueEpoch;
    const current = (): boolean => revision === this.translationRevision && generation === this.generation &&
      owner === this.client && context === this.context && mode === this.modeEpoch &&
      !this.live && !this.liveQuarantined && !this.privacyRestricted() &&
      this.assistantTargetCurrent(epoch, begin, end, source) && this.actorProConfig().translation !== false &&
      this.actorProConfig().translation_cloud === true;
    const validResult = (): boolean => {
      if (current()) return true;
      if (revision === this.translationRevision && generation === this.generation && owner === this.client && !this.live) {
        notice('输入位置或设置已变化，请重新发送');
      }
      return false;
    };
    // HM-Translate-A: the old fallback sent handle='' + ticket='' to
    // ime_translate, which the native host always rejects (handle('') is
    // None, and claim_translation requires a plan_translation ticket).
    // Walk the real ticket protocol on a one-shot handle instead; every
    // permission gate (fifteen_gate, pro.translation, translation_cloud)
    // stays enforced by the core. Only an explicit send requests a verified write.
    let stage: string = '会话初始化';
    let expired = false;
    let timer: number = -1;
    const deadline = new Promise<string>((resolve) => {
      timer = setTimeout(() => { expired = true; resolve(''); }, 15000);
    });
    const request = this.translateViaTicket(source, from, to, () => !expired && current(),
      (step: string): void => { stage = step; });
    Promise.race([request, deadline]).then((text: string) => {
      if (!validResult()) return;
      if (expired) notice('翻译超时，原文保留');
      else if (VoiceClient.validTranslation(source, to, text)) deliver(text);
      else if (text.trim()) notice('未获得有效译文，原文保留');
      else notice(stage + '失败，原文保留');
    }).catch(() => {
      if (validResult()) notice('翻译失败，原文保留');
    }).finally(() => clearTimeout(timer));
  }
  /** One-shot ticketed translation on a throwaway native handle. Resolves
   * with the translated text or '' (denied/unavailable); never rejects for
   * ordinary denials so the caller keeps its existing status copy. Always
   * destroys the handle. `current()` aborts between steps so a stale
   * editor/revision/classification change cannot publish a preview. */
  private async translateViaTicket(source: string, from: string, to: string, current: () => boolean, progress?: (step: string) => void): Promise<string> {
    const context = this.context;
    if (!context || !current()) return '';
    const pro = this.actorProConfig();
    if (pro.translation === false || pro.translation_cloud !== true) return '';
    // The keyboard settings default translation to on, but cloud use is opt-in.
    pro.translation = true;
    const call = async (op: string, handle: string, payload: string): Promise<AssistantOuter> => {
      const wire: string = await nativeHost.imeActorLiveCall(op, handle, payload);
      return JSON.parse(wire) as AssistantOuter;
    };
    const dispatch = async (handle: string, request: string, body: object): Promise<AssistantWireResponse> => {
      const dispatchFrame: AssistantDispatchFrame = new AssistantDispatchFrame();
      dispatchFrame.request = request;
      dispatchFrame.command = body;
      const frame: string = JSON.stringify(dispatchFrame);
      const outer: AssistantOuter = await call('dispatch', handle, frame);
      if (!outer.ok || !outer.response) throw new Error('dispatch_failed');
      return JSON.parse(outer.response) as AssistantWireResponse;
    };
    let handle: string = '';
    try {
      // No asset_dir: an empty override would replace the default lexicon dir.
      const createBody: AssistantCreateBody = new AssistantCreateBody();
      const created: AssistantOuter = await call('create', '', JSON.stringify(createBody));
      if (!created.ok || !created.handle) return '';
      handle = created.handle;
      if (!current()) return '';
      // Editor state from the session's own observation only: the observed
      // selection (or collapsed cursor) and the observed document text.
      // Never fabricate verified evidence the host did not give us.
      const doc: string = this.observedText || '';
      const begin: number = this.selectionBegin >= 0 ? this.selectionBegin : doc.length;
      const end: number = this.selectionEnd >= begin ? this.selectionEnd : begin;
      // Any stable non-zero editor id: EnterEditor rejects 0 and the whole chain
      // reuses this one id, so core identity checks stay consistent.
      const editorId: string = String(this.generation > 0 ? this.generation : 1);
      const state: AssistantNativeState = new AssistantNativeState();
      state.editor = editorId;
      state.document_revision = '1';
      state.selection = new AssistantSpan();
      state.selection.start = Array.from(doc.slice(0, begin)).length;
      state.selection.end = Array.from(doc.slice(0, end)).length;
      state.document = doc;
      if (progress) progress('编辑器校验');
      const stateReply: AssistantOuter = await call('state', handle, JSON.stringify(state));
      if (!stateReply.ok || !current()) return '';
      let request: number = 0;
      const nextRequest = (): string => String(++request);
      const enterBody: AssistantEnterEditorBody = new AssistantEnterEditorBody();
      enterBody.editor = editorId;
      if (progress) progress('进入编辑器');
      const entered: AssistantWireResponse = await dispatch(handle, nextRequest(), enterBody);
      if (entered.events?.some((e: AssistantWireEvent) => e.event === 'rejected') || !current()) return '';
      const before: string = Array.from(doc.slice(0, begin)).slice(-128).join('');
      const after: string = Array.from(doc.slice(end)).slice(0, 128).join('');
      const refreshBody: AssistantRefreshBody = new AssistantRefreshBody();
      refreshBody.document_revision = '1';
      refreshBody.selection = state.selection;
      // configure_pro requires a verified snapshot with no active composition.
      refreshBody.composition = '';
      refreshBody.before = before;
      refreshBody.after = after;
      if (progress) progress('更新上下文');
      const refreshed: AssistantWireResponse = await dispatch(handle, nextRequest(), refreshBody);
      if (refreshed.events?.some((e: AssistantWireEvent) => e.event === 'rejected') || !current()) return '';
      const configureBody: AssistantConfigureProBody = new AssistantConfigureProBody();
      configureBody.config = pro;
      if (progress) progress('读取翻译配置');
      const configured: AssistantWireResponse = await dispatch(handle, nextRequest(), configureBody);
      if (configured.events?.some((e: AssistantWireEvent) => e.event === 'rejected') || !current()) return '';
      if (progress) progress('准备翻译原文');
      refreshBody.composition = source;
      const composed: AssistantWireResponse = await dispatch(handle, nextRequest(), refreshBody);
      if (composed.events?.some((e: AssistantWireEvent) => e.event === 'rejected') || !current()) return '';
      const lastScope = (response: AssistantWireResponse): AssistantScope | undefined => {
        const events: AssistantWireEvent[] = response.events ? response.events : [];
        for (let i = events.length - 1; i >= 0; i--) {
          const candidate: AssistantWireEvent = events[i];
          if (candidate.event === 'state' && candidate.scope) return candidate.scope;
        }
        return undefined;
      };
      if (progress) progress('获取会话状态');
      const scope: AssistantScope | undefined = lastScope(composed);
      if (!scope) return '';
      const planBody: AssistantPlanTranslationBody = new AssistantPlanTranslationBody();
      planBody.scope = scope;
      planBody.source = from;
      planBody.target = to;
      if (progress) progress('申请翻译票据');
      const planned: AssistantWireResponse = await dispatch(handle, nextRequest(), planBody);
      const ticket: string | undefined = planned.events?.find((e: AssistantWireEvent) => e.event === 'translation_queued')?.ticket;
      if (!ticket || planned.events?.some((e: AssistantWireEvent) => e.event === 'rejected') || !current()) return '';
      // Core enforces the 350ms debounce inside claim_translation (Busy
      // before that); wait it out instead of failing the first claim.
      await new Promise<void>((resolve) => { setTimeout(resolve, 380); });
      if (!current()) return '';
      if (progress) progress('加载模型配置');
      const init: AssistantReply = JSON.parse(nativeHost.initBackend(context.filesDir + '/openless', context.cacheDir + '/openless')) as AssistantReply;
      if (!init.ok || !current()) return '';
      await restoreVoiceConfiguration();
      if (!current()) return '';
      await restoreHarmonyCredentials();
      if (!current()) return '';
      const latest = this.actorProConfig();
      if (latest.translation === false || latest.translation_cloud !== true) return '';
      const claimCmd = new AssistantFrameCommand(); claimCmd.command = 'claim_translation'; claimCmd.ticket = ticket;
      const claimFrame = new AssistantFrame(); claimFrame.request = nextRequest(); claimFrame.command = claimCmd;
      const frame: string = JSON.stringify(claimFrame);
      if (progress) progress('调用翻译模型');
      const wire: string = await nativeHost.invokeAsync('ime_translate',
        JSON.stringify({ handle, frame, dataDir: context.filesDir + '/openless', cacheDir: context.cacheDir + '/openless' }));
      let text: string = '';
      const reply: AssistantReply = JSON.parse(wire) as AssistantReply;
      if (reply.ok) text = reply.value || reply.text || '';
      else if (progress) {
        if (reply.error === 'translation_denied') progress('验证翻译票据');
        else if (reply.error === 'IME translation failed') progress('模型请求');
        else if (reply.error?.startsWith('translation_')) progress('解析翻译请求');
        else progress('启动翻译服务');
      }
      if (!text || !current()) return '';
      // Publish through the ticket so commit_translation stays valid if a
      // future live path reuses it; failure here only drops the preview.
      try {
        const stateReply2: AssistantOuter = await call('state', handle, JSON.stringify(state));
        if (stateReply2.ok && current()) {
          const publishBody: AssistantPublishTranslationBody = new AssistantPublishTranslationBody();
          publishBody.ticket = ticket;
          publishBody.text = text;
          await dispatch(handle, nextRequest(), publishBody);
        }
      } catch (_) {}
      return text;
    } catch (_) {
      return '';
    } finally {
      if (handle) { try { await call('destroy', handle, ''); } catch (_) {} }
    }
  }
  actorTranslationCancel(silent: boolean = false): void {
    this.translationRevision++;
    if (this.live) { this.live.cancelTranslation(); return; }
    // HM-R3: 无输入未操作（无进行中翻译、无预览）时静默清理，绝不落
    // 「已取消，原文保留」——该文案只在真有翻译在飞/已生成预览时出现。
    const studio = imeStorage.get<LiveStudio>('actorStudio');
    const hadWork = this.assistantBusy || !!(studio?.preview) || studio?.status === '翻译中' || studio?.status === '等待翻译（350ms防抖）';
    this.publishStudio((imeStorage.get<LiveStudio>('actorStudio')?.aiPreview || ''), (imeStorage.get<LiveStudio>('actorStudio')?.aiStatus || ''), false, '', !silent && hadWork ? '已取消，原文保留' : '', '', '');
  }
  actorTranslationCommit(): void {
    if (this.live) { this.live.commitTranslation(); return; }
    const preview = imeStorage.get<LiveStudio>('actorStudio')?.preview || '';
    if (!preview) return;
    this.applyAssistantText(preview, this.assistantSelection, false, () => {});
  }
  private applyAssistantText(text: string, replace: boolean, polish: boolean, close: () => void): void {
    const notice = (message: string): void => {
      // The draft is still editable. Do not display a failed result over it.
      this.publishStudio('', polish ? message : '', false, '', polish ? '' : message, '', '');
    };
    const grant = this.restrictedGrant();
    if (!grant || !text || this.pendingEdits > 0 || !this.canWriteInk() || this.privacyRestricted() || !this.reserveEdit()) {
      notice(!grant || this.privacyRestricted() ? '未写入，请检查权限并重新聚焦输入框' : '未写入，请先完成输入');
      return;
    }
    const revision = this.translationRevision;
    const polishRevision = this.polishRevision;
    const begin = this.selectionBegin;
    const end = this.selectionEnd;
    const source = this.assistantSource;
    const current = (): boolean => {
      const studio = imeStorage.get<LiveStudio>('actorStudio');
      return !this.live && this.grantValid(grant) && revision === this.translationRevision && (!polish || polishRevision === this.polishRevision) &&
        !this.privacyRestricted() && (polish ? studio?.aiPreview : studio?.preview) === text;
    };
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!current()) return;
      const pro = this.actorProConfig();
      if (polish ? pro.ai_panel === false : pro.translation === false) {
        notice(polish ? '润色已关闭，未写入' : '翻译已关闭，未写入'); return;
      }
      // Only replace the original verified selection, in one editor operation.
      const selected = begin >= 0 && end > begin;
      if (!this.canWriteInk() || begin > end || begin !== this.selectionBegin || end !== this.selectionEnd || selected !== replace ||
        (replace && (!source || this.observedText?.slice(begin, end) !== source))) {
        notice('未写入，请检查选区'); return;
      }
      let timer: number = -1;
      let ok = false;
      let uncertain = false;
      try {
        const deadline = new Promise<boolean>((resolve) => {
          timer = setTimeout(() => { uncertain = true; resolve(false); }, 800);
        });
        ok = await Promise.race([grant.client.insertText(text), deadline]);
      } catch (_) { uncertain = true; } finally { clearTimeout(timer); }
      if (!current()) return;
      if (ok !== true) { notice(uncertain ? '未确认，请核对输入框' : '未写入，输入框拒绝'); return; }
      if (this.cardInput) this.setCardText('');
      this.assistantDraft = '';
      this.assistantSource = '';
      this.assistantSelection = false;
      this.assistantHadSelection = false;
      this.publishStudio('', '', false, '', '', '', '');
      if (polish) close();
    }).catch(() => {}).finally(() => { this.pendingEdits--; });
  }
  private inkAnchor?: InkAnchor;
  private async nativeInkRows(strokes: LivePoint[][]): Promise<string[]> {
    const request: InkRequest = { strokes: strokes };
    try {
      const native: string[] = JSON.parse(await nativeHost.imeActorLiveCall('ink_candidates', '', JSON.stringify(request))) as string[];
      return Array.isArray(native) ? native : [];
    } catch (_) { return []; }
  }

  // Start both readers before waiting; merge by priority, not completion time.
  private async inkReader(strokes: LivePoint[][], deferred?: string[]): Promise<string[]> {
    const pendingNative = this.nativeInkRows(strokes);
    let localRows: string[] = [];
    try {
      const local = this.localLane();
      if (local) localRows = await local.handwriting(strokes, deferred ? 16 : 8);
    } catch (_) { localRows = []; }
    const nativeRows = await pendingNative;
    const primary = mergeInkCandidates([localRows.slice(0, 8), nativeRows], 8);
    // Templates have at most four strokes; grouped matching allows two extra.
    const templateRows: string[] = strokes.length <= 2 || (primary.length < 8 && strokes.length <= 6)
      ? templateInkCandidates(strokes) : [];
    const marks: string[] = templateRows.filter((row: string): boolean => isInkPunctuation(row));
    // No fixed punctuation fallback: if no recogniser confidently matches
    // the drawn ink, return [] so the caller writes nothing instead of
    // auto-committing a comma the user never drew.
    // Only fill vacant slots. In the non-actor path keep weak alternatives
    // out of context reranking so they cannot displace an engine result.
    const rows = mergeInkCandidates([marks, primary], 8);
    if (deferred && rows.length > 0) {
      // Preserve the original first eight and their reranking budget. Only the
      // scrollable tail may use additional engine results or template matches.
      for (const text of templateRows) deferred.push(text);
      for (const text of localRows.slice(8)) deferred.push(text);
      for (const text of nativeRows) deferred.push(text);
      return rows;
    }
    return mergeInkCandidates([rows, templateRows], 8);
  }
  private canWriteInk(): boolean {
    if (this.computerTarget) return false;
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
    const generation = this.generation;
    const deferred: string[] = [];
    const rows: string[] = await this.inkReader(request.strokes, deferred);
    if (generation !== this.generation) return [];
    const local = this.localInference;
    const combined = mergeInkCandidates([rows, deferred], 16);
    if (!local || rows.length < 2 || isInkPunctuation(rows[0])) return combined;
    const before = Array.from(this.observedText || '').slice(-8).join('');
    if (before.length === 0) return combined;
    try {
      const reranked: string[] = mergeInkCandidates([await local.rerank(before, rows)]);
      return mergeInkCandidates([reranked, combined], 16);
    } catch (_) { return combined; }
  }

  /** HM-W3: drop every stale pinyin / T9 / English composition slot when the
   * Chinese handwriting surface opens, and cancel queued Rime/actor publishes
   * that could resurrect an old draft ("ga"/"ja") into preedit/candidates
   * after the canvas mounted. The live actor draft is cleared unconditionally
   * (not gated on liveRaw matching preedit), and the legacy Rime encoding is
   * reset even when the normal revision-bound clearPreedit gate would refuse. */
  enterHandwriting(): boolean {
    if (this.computerTarget) return false;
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

  replaceInk(text: string, confirmed: () => void): void {
    if (!this.canWriteInk()) return;
    if (this.live) { this.live.replaceInk(text, confirmed); return; }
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
      confirmed();
      return true;
    });
  }

  actorLiteral(text: string): void {
    if (this.computerTarget) { this.computerKey('literal:' + text); return; }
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
  actorHandwriting(ink:LivePoint[][], active:()=>boolean):void{
    // A delayed overlay stroke must not discard a newer spelling or host write.
    if (this.liveQuarantined || this.encoding || this.liveRaw || this.compositionDigits ||
      imeStorage.get<string>('preedit') || this.live?.hasDraft() || !active()) return;
    if (!this.enterHandwriting()) return;
    // Both paths must commit the recognized choice. Preview alone never writes
    // to the editor; commitInk guards focus and routes to the live actor when present.
    this.commitInk(ink, active, (choices:string[]):void=>{
      if(active() && choices.length)imeStorage.setOrCreate('inkCandidates',choices.slice());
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
  canActOnCandidate(row: LiveRow): boolean {
    return !this.liveQuarantined && this.liveRows.includes(row) && this.live?.canActOnCandidate(row) === true;
  }
  actorCandidateAction(row:LiveRow,action:string):void{if(this.canActOnCandidate(row))this.live?.candidateAction(row,action);}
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
  private draftSwipeTarget(steps: number): string | undefined {
    if (!Number.isInteger(steps) || steps < 1 || steps > 128 || this.live || this.liveQuarantined ||
      !this.rimeSession?.startsWith('native:') || this.pendingEdits || this.t9Digits || this.compositionDigits ||
      !imeStorage.get<boolean>('chinese') || !imeStorage.get<boolean>('editorVerified') || this.privacyRestricted()) return undefined;
    const raw = this.encoding;
    const cursor = this.preeditCursor();
    if (!raw || (cursor !== -1 && cursor !== raw.length)) return undefined;
    const shown = imeStorage.get<string>('preedit') || '';
    if (!/^[a-z]+([ '][a-z]+)*$/.test(shown) || shown.replace(/ /g, '') !== raw) return undefined;
    const parts = shown.split(/[ ']/);
    if (steps > parts.length) return undefined;
    const keep = parts.slice(0, parts.length - steps).join('').length;
    let end = 0;
    for (let letters = 0; letters < keep; end++) {
      if (raw[end] !== "'") letters++;
    }
    return raw.slice(0, end);
  }

  draftSwipeRevision(): number {
    return this.draftSwipeTarget(1) === undefined ? -1 : this.candidateRevision;
  }
  swipeDraft(revision: number, steps: number, finish: boolean): boolean {
    if (this.computerTarget) return false;
    if (revision < 0 || revision !== this.candidateRevision) return false;
    const target = this.draftSwipeTarget(steps);
    if (target === undefined) return false;
    if (finish) this.rebuildEncoding(target, target.length, undefined, revision);
    return true;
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
    if (this.computerTarget) return;
    if (this.liveQuarantined || this.live || !text || !/^[a-z']$/i.test(text)) return;
    const cursor = this.preeditCursor();
    const source = this.encoding;
    if (cursor < 0 || cursor >= source.length || !source) {
      this.rimeOperation('key', text.toLowerCase().charCodeAt(0).toString());
      return;
    }
    const target = source.slice(0, cursor) + text.toLowerCase() + source.slice(cursor);
    this.rebuildEncoding(target, cursor + 1, text.toLowerCase());
  }
  private middleTail?: Promise<void>;
  private middleTarget: string = '';
  private middleCursor: number = -1;
  private rebuildEncoding(target: string, cursor: number, edit?: string, swipeRevision?: number): void {
    const swipeSession = this.rimeSession;
    if (!this.client || !this.rimeSession || !this.reserveEdit()) return;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const expected = imeStorage.get<string>('preedit') || '';
    const chained = edit !== undefined && this.middleTail === this.queue;
    const source = chained ? this.middleTarget : this.encoding;
    const at = chained ? this.middleCursor : this.rimeCursorFor;
    if (chained && edit !== undefined) {
      if (!edit && at === 0) { this.pendingEdits--; return; }
      cursor = edit ? at + 1 : at - 1;
      target = source.slice(0, edit ? at : at - 1) + edit + source.slice(at);
    }
    const operation: Promise<void> = this.queue.then(async (): Promise<void> => {
      if (generation !== this.generation || epoch !== this.queueEpoch || this.encoding !== source ||
        (edit !== undefined && this.rimeCursorFor !== at) || (!chained && (imeStorage.get<string>('preedit') || '') !== expected)) return;
      const session = this.rimeSession;
      if (!session) return;
      if (swipeRevision !== undefined && (session !== swipeSession || this.candidateRevision !== swipeRevision ||
        this.rimeCursorFor !== at || this.live || this.liveQuarantined || this.privacyRestricted() ||
        !imeStorage.get<boolean>('editorVerified') || !imeStorage.get<boolean>('chinese') || this.t9Digits || this.compositionDigits)) return;
      let state: RimeState;
      if (session.startsWith('native:')) {
        // Resolve the final spelling once; never clear the live draft before a fallible lookup.
        state = await rimeRequest('replace_encoding', session, String(this.candidateRevision) + '@' + target);
      } else {
        state = await rimeRequest('clear', session);
        for (let i = 0; i < target.length; i++) {
          if (state.commit || generation !== this.generation || epoch !== this.queueEpoch || session !== this.rimeSession) break;
          state = await rimeRequest('key', session, String(target.charCodeAt(i)));
        }
      }
      if (generation !== this.generation || epoch !== this.queueEpoch || session !== this.rimeSession) return;
      if (state.commit) {
        imeStorage.setOrCreate('status', '编码已变化，请重新选择候选词');
        return;
      }
      const rebuiltPrefetch: boolean = !!state.input && !state.commit;
      const rebuilt = rebuiltPrefetch ? await this.prefetchCandidates(state) : state.candidates;
      if (generation !== this.generation || epoch !== this.queueEpoch || session !== this.rimeSession) return;
      this.finishPublish(state, rebuilt, 0, rebuiltPrefetch && this.prefetchedHasMore, state.input === target ? cursor : -1);
    }).catch(() => {
      if (generation === this.generation && epoch === this.queueEpoch && swipeSession === this.rimeSession) imeStorage.setOrCreate('status', '拼音编辑失败，请重试');
    }).finally(() => {
      this.pendingEdits--;
      if (this.middleTail === operation) {
        this.middleTail = undefined;
        this.middleTarget = '';
        this.middleCursor = -1;
      }
    });
    this.queue = operation;
    if (edit !== undefined) {
      this.middleTail = operation;
      this.middleTarget = target;
      this.middleCursor = cursor;
    }
  }
  /**
   * Expanded-candidate left rail (Android ImeExpandedCandidates.filter):
   * lock a leading syllable boundary. Live drafts filter through the actor
   * decoder's exact-spelling probe; the legacy path inserts the delimiter
   * so Rime itself locks the segment, then re-filters by Han text length.
   */
  nativeRail(): boolean {
    return !this.live && !this.liveQuarantined && this.rimeSession.startsWith('native:') && !this.t9Digits && !this.compositionDigits;
  }
  private nativeRailRevision: number = -1;
  private nativeRailRequest: number = 0;
  private failedRailPrefix: string = '';
  canRetryRail(prefix: string): boolean {
    return this.nativeRail() && !!prefix && this.failedRailPrefix === prefix;
  }
  private filterNativeRail(source: string, prefix: string, single: boolean = false): void {
    const session = this.rimeSession;
    const raw = this.encoding;
    // Keep the manual rail path intact. A single-character menu consumes only
    // its first unit; switching back replays the complete path, not the probe.
    let query = prefix;
    if (single) {
      query = prefix ? prefix.split("'")[0] : source.split(/[ '’]/)[0];
      if (!prefix && !pinyinComplete(query)) query = /^(zh|ch|sh)/.test(raw) ? raw.slice(0, 2) : raw.slice(0, 1);
      if (!query || pinyinRemainder(raw, query, true) === null) return;
    }
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const sameContext = (): boolean => this.nativeRail() && session === this.rimeSession && generation === this.generation &&
      epoch === this.queueEpoch && raw === this.encoding;
    if (!raw || source !== imeStorage.get<string>('preedit')) return;
    if (prefix && pinyinRemainder(raw, prefix, true) === null) {
      // Match the rail's verified display boundaries without changing raw ACK offsets.
      if (source.replace(/ /g, '') !== raw || pinyinRemainder(source.replace(/ /g, "'"), prefix, true) === null) return;
    }
    // A pending (unacknowledged) commit owns the composition: never lock a
    // syllable prefix or clear the rows that the confirmation UI may replay.
    if (imeStorage.get<boolean>('pendingCommit')) return;
    const request = ++this.nativeRailRequest;
    this.failedRailPrefix = '';
    let sentRevision: number = -1;
    this.nativeRailRevision = -1;
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[]);
    this.queue = this.queue.then(async (): Promise<void> => {
      if (!sameContext() || imeStorage.get<boolean>('pendingCommit') || request !== this.nativeRailRequest ||
        imeStorage.get<string>('expandedFilterPrefix') !== prefix) return;
      sentRevision = this.candidateRevision;
      const state = await rimeRequest('filter_spelling', session, `${sentRevision}@${query}`);
      if (!sameContext()) return;
      // Shared no-draw path: pendingCommit landed mid-flight or this menu is
      // obsolete (superseded/prefix changed, or candidateRevision already
      // advanced by a newer state). Adopt the reply revision only when no
      // newer revision landed, so a stale reply can never roll it back.
      if (imeStorage.get<boolean>('pendingCommit') || request !== this.nativeRailRequest ||
        imeStorage.get<string>('expandedFilterPrefix') !== prefix || this.candidateRevision !== sentRevision) {
        if (this.candidateRevision === sentRevision && state.revision > this.candidateRevision) {
          this.candidateRevision = state.revision;
          this.candidateLease++;
          this.exposedCandidates = [];
        }
        return;
      }
      this.nativeRailRevision = query ? state.revision : -1;
      this.finishPublish(state, state.candidates, 0, state.hasNext);
      if (imeStorage.get<string>('expandedFilterPrefix') === prefix)
        imeStorage.setOrCreate('expandedFilterCandidates', prefix ? state.candidates : [] as string[]);
    }).catch(() => {
      if (request !== this.nativeRailRequest || !sameContext() || sentRevision < 0 ||
        this.candidateRevision !== sentRevision || imeStorage.get<boolean>('pendingCommit') ||
        imeStorage.get<string>('expandedFilterPrefix') !== prefix) return;
      if (!single) this.failedRailPrefix = prefix;
      imeStorage.setOrCreate('status', '音节筛选失败，请重新选择');
    });
  }
  expandedFilter(source: string, prefix: string | null): void {
    // Native path only: while a commit is pending, a syllable tap must
    // change nothing; null (clear) always proceeds.
    if (prefix !== null && this.nativeRail() && imeStorage.get<boolean>('pendingCommit')) return;
    if (this.nativeRail() && (prefix || imeStorage.get<string>('expandedFilterPrefix') || imeStorage.get<boolean>('expandedSingleOnly'))) {
      // A new manual lock or a collapse replaces any outstanding single probe.
      imeStorage.setOrCreate('expandedSingleOnly', false);
      this.filterNativeRail(source, prefix || '');
    }
    if (prefix === null) {
      if (this.live && !this.liveQuarantined) this.live.filterSpelling(source, null, pinyinRemainder);
      imeStorage.setOrCreate('expandedFilterPrefix', '');
      imeStorage.setOrCreate('expandedFilterCandidates', [] as string[]);
      imeStorage.setOrCreate('expandedSingleOnly', false);
      return;
    }
    imeStorage.setOrCreate('expandedFilterPrefix', prefix);
    if (this.live && !this.liveQuarantined) {
      if (this.live.filterSpelling(source, prefix, pinyinRemainder)) return;
      const decoder = this.liveDecoder;
      if (!decoder || source !== this.liveRaw) return;
      decoder.decode(prefix).then((rows: string[]) => {
        if (this.liveQuarantined || source !== this.liveRaw || imeStorage.get<string>('expandedFilterPrefix') !== prefix) return;
        imeStorage.setOrCreate('expandedFilterCandidates', rows);
      }).catch(() => {});
      return;
    }
    if (this.nativeRail() || !this.encoding || source !== this.encoding || prefix.indexOf("'") >= 0) return;
    const boundary = prefix.endsWith("'") ? prefix : prefix + "'";
    if (!source.startsWith(boundary) && boundary !== source) return;
    const cursor = this.preeditCursor();
    const target = source.startsWith(boundary) ? source : boundary + source;
    if (target !== source) this.rebuildEncoding(target, cursor < 0 ? target.length : cursor + boundary.length);
    imeStorage.setOrCreate('expandedFilterPrefix', target);
  }
  expandedToggleMode(): void {
    const single = !imeStorage.get<boolean>('expandedSingleOnly');
    if (this.nativeRail()) {
      if (imeStorage.get<boolean>('pendingCommit')) return;
      this.filterNativeRail(imeStorage.get<string>('preedit') || '', imeStorage.get<string>('expandedFilterPrefix') || '', single);
    }
    imeStorage.setOrCreate('expandedSingleOnly', single);
  }
  insertKaomoji(value:string):void {
    if (this.computerTarget) return;
    if(this.liveQuarantined){imeStorage.setOrCreate('status','请先启用事务输入并确认草稿');return;}
    if(this.live){if(this.live.hasDraft()){imeStorage.setOrCreate('status','请先启用事务输入并确认草稿');return;}this.live.insertLiteral(value);}
    else this.insert(value);
    // HM-Q7: newest pick pinned first, deduped, cap widened 24 -> 48 so the
    // recent grid stays full (panel tops up with defaults regardless).
    const recent=[value].concat(imeStorage.get<string[]>('kaomojiRecent')||[]).filter((s:string,index:number,rows:string[])=>rows.indexOf(s)===index).slice(0,48);
    this.writeSetting('kaomojiRecent', recent.join('\n'), () => imeStorage.setOrCreate('kaomojiRecent', recent));
  }
  toggleUx(option:string):void {
    if(!['inkWidth','inkColor','inkFade','numberRowEnabled','secondaryPreview','holdDelay','swipeDistance','keyPopup','doubleSpace','shiftLock','autoSpaceLetters','autoSpaceDigits','candidateSize'].includes(option))return;
    if(['inkWidth','inkColor','holdDelay','swipeDistance'].includes(option)) {
      const values:number[]=option==='inkWidth'?[1,3,5,8]:option==='inkColor'?[0,1,2]:option==='holdDelay'?[250,350,500,650,800]:[18,26,36,48,64];
      const current=imeStorage.get<number>(option)??(option==='inkWidth'?3:option==='inkColor'?0:option==='holdDelay'?350:26);
      const next=values[(values.indexOf(current)+1)%values.length];
      this.writeSetting(option, next, () => {
        imeStorage.setOrCreate(option, next);
        if (option === 'holdDelay') imeStorage.setOrCreate('voiceHoldDelay', next);
      });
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
    this.setLetterGestureMode(modes[(modes.indexOf(current) + 1) % modes.length]);
  }
  toggleKeyboardInk(): void {
    const enabled = imeStorage.get<string>('letterGestureMode') === 'OverlayHandwriting';
    this.setLetterGestureMode(enabled ? 'NormalTap' : 'OverlayHandwriting');
  }
  private setLetterGestureMode(next: string): void {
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
  actorSymbolInput(channel:string,symbol:string,done:(symbols:string[])=>void):void{if(this.computerTarget){this.insertSymbol(symbol);return;}const owner=this.live;if(!this.liveQuarantined&&owner){owner.symbolInput(channel,symbol);owner.symbolLayout(channel,(symbols:string[])=>{if(this.live===owner&&!this.liveQuarantined)done(symbols);});}}
  actorClearField():void{if(!this.liveQuarantined)this.live?.clearField();}
  actorDeleteGesture(steps:number,finished:boolean,recall:boolean):boolean{if(!this.live)return false;if(!this.liveQuarantined)this.live.deleteGesture(steps,finished,recall);return true;}
  reportActorTouch(key:string,point:LivePoint):void{this.live?.touch(key.toLowerCase(),point);}
  submitActorGlide(points:LivePoint[]):void{if(!this.liveQuarantined&&imeStorage.get<string>('letterGestureMode')==='Glide')this.live?.glide(points);}
  toggleActorOption(key:string):void{
    if(key==='actorGlide'){this.cycleLetterGestureMode();return;}
    if(!['actorEnabled','actorLearning','actorCalibration','speechDraftEnabled'].includes(key))return;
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
  openComputerPairing(endpoint: string): void {
    if (!this.context) return;
    this.context.startAbility({ bundleName: 'openless.hm.com', abilityName: 'EntryAbility',
      parameters: { route: 'remote-computer/' + endpoint } })
      .catch(() => this.setKeyboardNotice('请在输入法设置中打开“输入到电脑”'));
  }
  remoteSelectionText(): string {
    if (!this.client || !this.fullAccess() || this.privacyRestricted() ||
      imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password') !== false ||
      !this.observedText || this.selectionBegin < 0 || this.selectionEnd <= this.selectionBegin ||
      this.selectionEnd > this.observedText.length) return '';
    return this.observedText.slice(this.selectionBegin, this.selectionEnd);
  }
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
    if(surface==='pinyin9')config.t9=true;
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
    const session = this.rimeSession;
    if(!this.fuzzyGroupsLoaded||!this.context||!session||session.startsWith('native:'))return;
    const context=this.context;
    const groups=this.activeFuzzyGroups.slice();
    const revision=++this.fuzzyAppliedRevision;
    const current = (): boolean => generation === this.generation && queueEpoch === this.queueEpoch &&
      revision === this.fuzzyAppliedRevision && session === this.rimeSession;
    this.queue=this.queue.then(async():Promise<void>=>{
      if (!current()) return;
      await initializeRime(context.filesDir,context.resourceManager,'rime-user',context.cacheDir);
      if (!current()) return;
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
  private deleteLayer: number = 0;
  private computerDeleteCurrent?: () => boolean;
  beginDeletePress(): number {
    this.deleteLayer = this.beginClearScope();
    this.deletePress++;
    this.deleteHeld = true;
    this.computerDeleteCurrent = undefined;
    if (this.computerTarget) {
      // A held key cannot outlive its original device, editor, mode or composition layer.
      const epoch = this.computerEpoch;
      const binding = this.generation;
      const realtime = this.computerRealtime;
      const composing = !!this.computerState?.input;
      const press = this.deletePress;
      this.computerDeleteCurrent = (): boolean => this.ownsDeletePress(press) && this.computerExitCurrent(epoch) &&
        binding === this.generation && realtime === this.computerRealtime && composing === !!this.computerState?.input &&
        !this.computerVoicePhase && !this.computerPaused && !this.computerUnconfirmed;
    }
    this.swipeAnchor = undefined;
    if (this.deleteLayer === 3 && !this.live && !this.pendingEdits && this.observedText !== undefined &&
      this.selectionBegin >= 0 && this.selectionBegin === this.selectionEnd) {
      const text = this.observedText;
      const caret = this.selectionBegin;
      const mode = this.modeEpoch;
      const epoch = this.queueEpoch;
      this.swipeAnchor = (): boolean => mode === this.modeEpoch && epoch === this.queueEpoch &&
        text === this.observedText && caret === this.selectionBegin && caret === this.selectionEnd;
    }
    return this.deletePress;
  }
  ownsDeletePress(press: number): boolean { return this.deleteHeld && press === this.deletePress; }
  endDeletePress(keepSwipe: boolean = false): void {
    this.deletePress++; this.deleteHeld = false;
    this.computerDeleteCurrent = undefined;
    if (!keepSwipe) this.swipeAnchor = undefined;
  }
  private reserveEdit(): boolean {
    if (this.computerTarget) return false;
    if (this.pendingEdits >= 32) { imeStorage.setOrCreate('status', '输入队列已满，本次输入未接收，请稍后重试'); return false; }
    this.pendingEdits++; return true;
  }
  private clipboardPreviewLease: number = 0;
  private clipboardPreview?: RestrictedEditGrant;
  private clipboardPreviewId: string = '';
  private clipboardPreviewText: string = '';
  private generation: number = 0;
  // Monotonic editor-focus identity for validated async callbacks: bumped
  // on every attach/detach so a callback captured under a previous editor
  // can never present into the new one. Paired with generation (version)
  // and the exact encoding (input) as the three-part async gate.
  private focusId: number = 0;
  private idiomRefreshSeq: number = 0;
  private medicalRefreshSeq: number = 0;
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
    if (this.computerTarget) {
      if (/^[2-9]$/.test(digit)) this.computerKey(digit);
      else if (digit === '1') this.computerKey('literal:，');
      return;
    }
    if (this.liveQuarantined) return;
    if (digit === '1') { this.insert('，'); return; }
    if (!/^[2-9]$/.test(digit)) return;
    if (this.live) { this.insert(digit); return; }
    this.playKeySound();
    this.rimeOperation('t9', digit);
  }
  t9Query(query: string): void {
    if (this.computerTarget) { this.computerKey('reading:' + query); return; }
    if (this.liveQuarantined) return;
    if (this.live) { this.insert(query); return; }
    if (this.t9Digits && query) this.rimeOperation('t9Query', query);
  }
  // HM-R1: pure-TS T9 expansion (same digit->letter map and at-most-8
  // suffix paths as the Rust core `t9`). Used only when the native
  // `t9_queries` op is unavailable (stale host lib) or returns nothing
  // usable, so a missing/broken native op can never again make the whole
  // nine-key surface output nothing.
  private static t9DigitOf(ch: string): string {
    if ('abc'.indexOf(ch) >= 0) return '2';
    if ('def'.indexOf(ch) >= 0) return '3';
    if ('ghi'.indexOf(ch) >= 0) return '4';
    if ('jkl'.indexOf(ch) >= 0) return '5';
    if ('mno'.indexOf(ch) >= 0) return '6';
    if ('pqrs'.indexOf(ch) >= 0) return '7';
    if ('tuv'.indexOf(ch) >= 0) return '8';
    return '9';
  }
  private localT9Queries(digits: string): string[] {
    if (!digits || digits.length > 32 || !/^[2-9]+$/.test(digits)) return [];
    const terms = pinyinSyllables();
    const codes: string[] = terms.map((s: string): string => {
      let code = '';
      for (const ch of Array.from(s)) code += InputSession.t9DigitOf(ch);
      return code;
    });
    const suffix: string[][] = [];
    for (let i = 0; i <= digits.length; i++) suffix.push([]);
    suffix[digits.length] = [''];
    for (let pos = digits.length - 1; pos >= 0; pos--) {
      const remaining = digits.slice(pos);
      let rows: string[] = [];
      const partial: string[] = [];
      for (let t = 0; t < terms.length; t++) {
        const code = codes[t];
        if (remaining.startsWith(code)) {
          for (const tail of suffix[pos + code.length]) {
            rows.push(tail ? terms[t] + "'" + tail : terms[t]);
          }
        } else if (code.startsWith(remaining)) {
          partial.push(terms[t]);
        }
      }
      if (rows.length === 0) rows = partial;
      rows.sort((a: string, b: string): number => {
        const ca = a.split("'").length - 1;
        const cb = b.split("'").length - 1;
        return ca !== cb ? ca - cb : (a < b ? -1 : a > b ? 1 : 0);
      });
      const dedup: string[] = [];
      for (const r of rows) if (!dedup.includes(r)) dedup.push(r);
      suffix[pos] = dedup.slice(0, 8);
    }
    return suffix[0];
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
  private candidateLease: number = 0;
  private liveRows: LiveRow[] = [];
  private segmentHandles: Map<LiveRow, LiveRow> = new Map<LiveRow, LiveRow>();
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
    this.segmentHandles.clear();
    this.exposedLiveRows = [];
    this.exposedCandidates = [];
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
  private vocabularyDirPending: number = -1;

  private async resolveVocabularyDir(context: InputMethodExtensionContext, generation: number): Promise<void> {
    const client = this.client;
    try {
      initIdiomCache(context.resourceManager);
      initMedicalCache(context.resourceManager);
      const dir = await imeVocabularyDir(context);
      if (!dir || !client || this.client !== client || this.context !== context || this.generation !== generation ||
        this.compatibilityEditor || this.privacyRestricted() || imeStorage.get<boolean>('password') ||
        imeStorage.get<boolean>('editorVerified') !== true) return;
      ImeVocabulary.migrateLegacy(dir, context.filesDir);
      this.vocabularyDirCache = dir;
    } catch (_) {
      // A transient directory failure must not block the editor or disable later retries.
    } finally {
      // A late completion must not release the next editor’s single-flight guard.
      if (this.vocabularyDirPending === generation) this.vocabularyDirPending = -1;
    }
  }

  private vocabularyDir(): string {
    if (!this.context || this.compatibilityEditor || this.privacyRestricted()) return '';
    if (imeStorage.get<boolean>('password') || imeStorage.get<boolean>('editorVerified') !== true) return '';
    if (!this.vocabularyDirCache && this.vocabularyDirPending !== this.generation) {
      this.vocabularyDirPending = this.generation;
      this.resolveVocabularyDir(this.context, this.generation);
    }
    return this.vocabularyDirCache;
  }

  // Shard keys omit apostrophes. Require a possible syllable path up to
  // each explicit break, including the initial immediately after it.
  private matchesBreaks(raw: string, full: string, initials: string): boolean {
    const parts = raw.split("'");
    const query = parts.join('');
    if (parts.length < 2 || initials.startsWith(query)) return true;
    if (!full.startsWith(query)) return false;
    let counts: number[] = [0];
    for (let i = 0; i < parts.length - 1; i++) {
      const part = parts[i];
      if (!part) continue;
      const paths: number[][] = [counts];
      for (let end = 1; end <= part.length; end++) {
        const next: number[] = [];
        for (let start = Math.max(0, end - 6); start < end; start++) {
          if (!paths[start].length || !pinyinComplete(part.slice(start, end))) continue;
          for (const n of paths[start]) {
            if (initials[n] === part[start] && !next.includes(n + 1)) next.push(n + 1);
          }
        }
        paths.push(next);
      }
      counts = paths[part.length];
      if (!counts.length) return false;
    }
    const tail = parts[parts.length - 1];
    return !tail || counts.some((n: number): boolean => initials[n] === tail[0]);
  }

  private localWords(medicalOnly?: Set<string>, idiomPrefixes?: Set<string>): string[] {
    const dir = this.vocabularyDir();
    if (!dir || this.candidateBase !== 0) return [];
    const words = this.vocabulary.matches(dir, this.encoding);
    const packHit = optionalPackHit(dir, this.encoding);
    const withPack = packHit && !words.includes(packHit) ? words.concat([packHit]) : words;
    // Independent THUOCL idiom pack (rawfile/ime-idiom-thuocl/, ImeIdiomThuocl.ets):
    // sync hot path over already-cached shards only; never blocks, and a cold
    // shard only triggers the validated async refresh below. Manual weighting
    // lives in the core (ImeIdiomThuocl.ts IDIOM_MANUAL_BOOST) and only adds
    // score; it never filters or monopolises candidates here.
    const idioms: string[] = [];
    for (const hit of idiomHitsSync(this.encoding).slice(0, 8)) {
      if (this.encoding.includes("'") && !this.matchesBreaks(this.encoding, hit.fullPinyin, hit.initialCode)) continue;
      if (idiomPrefixes && hit.kind === 'prefix') idiomPrefixes.add(hit.word);
      idioms.push(hit.word);
    }
    // A vocabulary hit keeps its own rank even if also a partial idiom match.
    if (idiomPrefixes) withPack.forEach((word: string) => { idiomPrefixes.delete(word); });
    if (idioms.length === 0 && !idiomShardCachedForQuery(this.encoding)) this.refreshIdiomsAfterColdMiss(this.encoding);
    const withIdiom = withPack.concat(idioms.filter((w: string): boolean => !withPack.includes(w)));
    // THUOCL medical pack (rawfile/ime-medical-thuocl/, ImeMedicalThuocl.ets):
    // default-on recall (no switch gates it; a manual flag, if ever passed,
    // is a score weight only). Appended after ordinary/pack/idiom rows so
    // nothing ordinary is truncated; overall first place for a qualifying
    // exact-unique code is applied in presentCandidates() below.
    const medicals: string[] = [];
    for (const hit of medicalHitsSync(this.encoding).slice(0, 8)) {
      if (this.encoding.includes("'") && !this.matchesBreaks(this.encoding, hit.fullPinyin, hit.initialCode)) continue;
      medicals.push(hit.word);
    }
    if (medicals.length === 0 && !medicalShardCachedForQuery(this.encoding)) this.refreshMedicalAfterColdMiss(this.encoding);
    const extra = medicals.filter((w: string): boolean => !withIdiom.includes(w));
    if (medicalOnly) extra.forEach((word: string) => { medicalOnly.add(word); });
    return withIdiom.concat(extra);
  }

  // Confirm an exact syllable path matching the native leader before treating
  // longer medical-only additions as completions. Initial codes retain their ranking.
  private wholeSpellingLength(leader: string): number {
    const raw = this.encoding;
    if (!leader || !/^[a-z']{2,32}$/.test(raw) || !/^[\u3400-\u9fff]+$/.test(leader)) return 0;
    const parts = raw.split("'");
    const letters = raw.length - parts.length + 1;
    if (leader.length >= letters || letters > leader.length * 6) return 0;
    // A manual separator is a hard boundary, not an extra syllable or an initial.
    let count = 0;
    for (const part of parts) {
      if (!part) return 0;
      count += this.minimumSyllables(part);
      if (count > leader.length) return 0;
    }
    return count === leader.length ? count : 0;
  }

  private minimumSyllables(raw: string): number {
    const cost: number[] = [0];
    for (let end = 1; end <= raw.length; end++) {
      let best = 99;
      for (let start = Math.max(0, end - 6); start < end; start++) {
        if (cost[start] + 1 < best && pinyinComplete(raw.slice(start, end))) best = cost[start] + 1;
      }
      cost.push(best);
    }
    return cost[raw.length];
  }

  // Cold-first-input refresh: when the sync path above missed because the
  // shard was not cached yet, load it async and re-present exactly once
  // for the SAME input — so abbd/abbs show their idiom on the first
  // keystroke sequence without needing a second press. The callback is
  // triple-gated (version=generation, input=encoding, focus=focusId) and
  // re-checked again inside the core token and before presenting; any
  // mismatch discards it silently and never pollutes newer candidates.
  // Native actor permission logic is untouched: this only re-runs the
  // existing presentCandidates -> localWords path (same password/editor-
  // verified/vocabularyDir gates, same lease check in presentCandidates).
  private refreshIdiomsAfterColdMiss(input: string): void {
    if (!input || input.length < 2) return;
    const seq = ++this.idiomRefreshSeq;
    const generation = this.generation;
    const focusId = this.focusId;
    const client = this.client;
    idiomFocusChanged(String(focusId));
    const token = captureIdiomToken(input);
    idiomWordsAsyncValidated(input, token).then((result): void => {
      // Busy-loop guard: re-enter presentCandidates ONLY for a validated,
      // non-stale, non-empty result whose shard is now cached. Invalid
      // codes, empty hits, stale/expired tokens and uncached shards must
      // never re-enter (present -> localWords -> cold miss would spin).
      if (!result || result.stale || !result.hits || result.hits.length === 0) return;
      if (seq !== this.idiomRefreshSeq) return;
      if (generation !== this.generation || focusId !== this.focusId || client !== this.client) return;
      if (this.encoding !== input || !idiomTokenCurrent(token)) return;
      if (!idiomShardCachedForQuery(input)) return;
      if (this.live || this.liveQuarantined || this.actorSuspended || this.candidateBase !== 0) return;
      this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
    }).catch((): void => {});
  }

  // Cold-first-input refresh for the medical pack, mirroring the idiom
  // path: triple-gated (generation, focus, encoding + core token) and
  // re-presented through the same presentCandidates -> localWords path.
  private refreshMedicalAfterColdMiss(input: string): void {
    // Android-consistency gate: medical codes shorter than 4 initials
    // never load a shard, never recall, and never re-enter presentation.
    if (!input || input.length < 4) return;
    const seq = ++this.medicalRefreshSeq;
    const generation = this.generation;
    const focusId = this.focusId;
    const client = this.client;
    medicalFocusChanged(String(focusId));
    const token = captureMedicalToken(input);
    medicalWordsAsyncValidated(input, token).then((result): void => {
      // Busy-loop guard (symmetric with the idiom path): re-enter
      // presentCandidates ONLY for a validated, non-stale, non-empty
      // result whose shard is now cached. Invalid codes, empty hits,
      // stale/expired tokens and uncached shards must never re-enter
      // (present -> localWords -> cold miss would spin).
      if (!result || result.stale || !result.hits || result.hits.length === 0) return;
      if (seq !== this.medicalRefreshSeq) return;
      if (generation !== this.generation || focusId !== this.focusId || client !== this.client) return;
      if (this.encoding !== input || !medicalTokenCurrent(token)) return;
      if (!medicalShardCachedForQuery(input)) return;
      if (this.live || this.liveQuarantined || this.actorSuspended || this.candidateBase !== 0) return;
      this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
    }).catch((): void => {});
  }

  private externalValid(handle: CandidateHandle): boolean {
    if (handle.source === 'vocabulary') {
      const dir = this.vocabularyDir();
      if (!dir) return false;
      const packHit = optionalPackHit(dir, this.encoding);
      // review294 minimal-fix F3: pre-existing B behaviour gates every
      // vocabulary handle on the single optional-pack hit. A THUOCL idiom
      // word is in localWords() but is not that pack hit, so it was
      // PRESENTED yet never selectable (externalValid=false at tap).
      // Accept idiom-sourced words (cached-shard sync hits for the current
      // encoding) alongside the pack hit; localWords() membership (which
      // itself enforces dir/candidateBase gates) remains required.
      const isIdiomWord = idiomWordsSync(this.encoding).includes(handle.text);
      // Medical words are presented via localWords() like idioms, so they
      // must be selectable through the same normal tap path (never
      // auto-committed without a selection).
      const isMedicalWord = medicalWordsSync(this.encoding).includes(handle.text);
      return this.localWords().includes(handle.text) &&
        (!packHit || packHit === handle.text || isIdiomWord || isMedicalWord ||
          // A different optional-pack hit must not veto a current local match.
          this.vocabulary.matches(dir, this.encoding).includes(handle.text));
    }
    return this.cloudChoices.includes(handle.text);
  }

  private presentCandidates(rows: string[]): void {
    const lease = this.candidateLease;
    this.presentation.offer(() => {
      if (lease !== this.candidateLease) return;
      if (!this.exposedCandidates.length) this.exposedHandles = [];
      const medicalOnly = new Set<string>();
      const idiomPrefixes = new Set<string>();
      const words: string[] = this.nativeRail() && this.nativeRailRevision === this.candidateRevision ? [] : this.localWords(medicalOnly, idiomPrefixes).filter((word: string): boolean =>
        !this.rimeSession.startsWith('native:') || this.encoding.length !== 1 || Array.from(word).length === 1);
      const incoming: CandidateHandle[] = rows.concat(words.filter((word: string) => !rows.includes(word))).map((text: string, index: number): CandidateHandle => {
        const external = index >= this.localCandidates.length;
        const source = index >= rows.length ? 'vocabulary' : external ? 'cloud' : 'rime';
        const token = external ? text : String(this.candidateBase + index);
        const contentKey = candidateContentKey(source, token, text, -1, -1);
        return { session: this.rimeSession, generation: this.generation, lease, revision: this.candidateRevision,
          token, text, external, source, contentKey,
          presentationId: this.generation + ':' + lease + ':' + contentKey, consumeStart: -1, consumeEnd: -1 };
      });
      // Keep the default Rime selection first and preserve native tokens.
      // Exception (THUOCL medical): a qualifying medical first-place word
      // (exact unique code len>=5, or exact unique 'amxl') outranks the
      // default Rime token and goes overall first. This only reorders
      // the already-presented handles; no row is dropped or truncated,
      // and the pick still goes through selectCandidateHandle().
      const medicalFirst = medicalFirstWordSync(this.encoding);
      const wholeLength = medicalOnly.size && rows.length ? this.wholeSpellingLength(rows[0]) : 0;
      const ranks = new Map<string, number>();
      words.forEach((word: string, index: number) => {
        if (idiomPrefixes.has(word) && rows.includes(word)) return;
        const deferred = idiomPrefixes.has(word) ||
          (wholeLength > 0 && medicalOnly.has(word) && Array.from(word).length > wholeLength);
        ranks.set(word, deferred ? words.length + 2 + index : index + 1);
      });
      const rank = (h: CandidateHandle): number => {
        // Warm and cold shards must both pass medicalPromotable below.
        if (!h.external && h.token === '0') return 0;
        return ranks.get(h.text) ?? (words.length + 1);
      };
      if (words.length) incoming.sort((a: CandidateHandle, b: CandidateHandle): number => rank(a) - rank(b));
      // Never rebind an exposed cloud slot to a later same-text local token.
      // A withdrawn slot remains visible but the authority gate below revokes it.
      // Cold-refresh exception (generic, no word literals): the first
      // presentation for a lease was already exposed before the medical
      // shard was cached, so the qualifying medical handle is appended
      // above. Promote that EXISTING handle (same object/token/contentKey)
      // to the front only when every pre-interaction gate still holds:
      // still the first medical hit, first page (candidateBase 0), no
      // appended page, no paging/filter interaction, not forced-syllable
      // locked (nativeRailRevision / expandedFilterPrefix), no pending
      // commit. Word membership comes from medicalWordsSync/localWords,
      // never a literal. All other handles keep their relative order, so
      // learned ordering is preserved; re-running is idempotent.
      const forcedSyllableLocked = (this.nativeRailRevision !== undefined && this.nativeRailRevision >= 0 && this.nativeRailRevision === this.candidateRevision) ||
        (imeStorage.get<string>('expandedFilterPrefix') || '') !== '';
      const medicalPromotable = !!medicalFirst &&
        !forcedSyllableLocked &&
        this.candidateBase === 0 &&
        !this.candidatesAppended &&
        !(imeStorage.get<boolean>('pendingCommit') === true) &&
        (imeStorage.get<number>('page') || 0) === 0 &&
        !(imeStorage.get<boolean>('candidatesLoading') === true);
      const exposedTokens = new Set<string>(this.exposedHandles.map((old: CandidateHandle) => JSON.stringify([old.source, old.token])));
      for (const handle of incoming) {
        const identity = JSON.stringify([handle.source, handle.token]);
        if (exposedTokens.has(identity)) continue;
        exposedTokens.add(identity);
        this.exposedHandles.push(handle);
      }
      if (medicalPromotable && this.exposedHandles.length > 1 && this.exposedHandles[0].text !== medicalFirst) {
        const at = this.exposedHandles.findIndex((h: CandidateHandle): boolean => h.text === medicalFirst);
        if (at > 0) {
          const hit = this.exposedHandles.splice(at, 1)[0];
          this.exposedHandles.unshift(hit);
        }
      }
      // Medical-priority display boost (default off, Preferences
      // 'medicalPriority'): when enabled, non-leading medical rows move
      // immediately behind the leader; the leader, relative order of all
      // other rows, handles/tokens and lock/security logic are unchanged.
      // Membership is the same medicalWordsSync recall the rows came from.
      // Guarded by the same lock/page/privacy conditions as the existing
      // medical first-place promotion above (forcedSyllableLocked,
      // candidateBase 0, no appended page, no pendingCommit/page>0/
      // candidatesLoading, password/editor-verified) so a locked
      // (forced-syllable / expanded-filter) segment or an unverified
      // editor never reorders; handles move whole, so selectCandidate
      // by index still resolves the displayed handle/token exactly.
      if (imeStorage.get<boolean>('medicalPriority') === true && this.exposedHandles.length > 1 &&
        !forcedSyllableLocked && this.candidateBase === 0 &&
        !this.candidatesAppended &&
        !(imeStorage.get<boolean>('pendingCommit') === true) &&
        (imeStorage.get<number>('page') || 0) === 0 &&
        !(imeStorage.get<boolean>('candidatesLoading') === true) &&
        imeStorage.get<boolean>('password') !== true &&
        imeStorage.get<boolean>('editorVerified') === true &&
        !this.privacyRestricted()) {
        const medicalWords = medicalWordsSync(this.encoding);
        this.exposedHandles = reorderCandidatesMedicalPriorityArkTs(this.exposedHandles,
          (h: CandidateHandle): string => h.text, this.encoding, true,
          (word: string): boolean => medicalWords.includes(word));
      }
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
    if (this.computerTarget) return;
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
      this.clearClipboardSuggestions();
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
    // Even a repeated mode notification invalidates in-flight assistant replies.
    if (!this.live && (this.assistantBusy || imeStorage.get<LiveStudio>('actorStudio')?.aiBusy)) {
      this.polishRevision++;
      this.translationRevision++;
      this.assistantBusy = false;
      this.publishStudio('', '', false, '', '', '', '');
    }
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
    if (this.computerTarget) return null;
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
    if (this.computerTarget) return false;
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
    if (this.clipboardPollTimer >= 0 || !this.clipboardAutoReadEnabled()) return;
    this.clipboardPollTimer = setInterval(() => {
      if (!this.clipboardPanelVisible || !this.fullAccess()) return;
      this.refreshClipboard();
    }, 1500);
  }

  /** FULL -> BASIC: stop every live restricted action without touching user prefs. */
  private applyRestrictedMode(): void {
    this.endComputerInput();
    clearTimeout(this.cloudTimer);
    this.cloudEpoch++;
    this.cloudChoices = [];
    imeStorage.setOrCreate('candidates', this.localCandidates);
    this.stopClipboardWatch();
    this.releaseKeySound();
    // Cancelling releases recorder/ASR resources; it must never start capture.
    this.cancelVoice();
    imeStorage.setOrCreate('clipboardStatus', '基础模式：系统剪贴板不可用');
  }

  async refreshVisibleUxSettings(): Promise<void> {
    const context = this.context;
    const client = this.client;
    const generation = this.generation;
    if (!context || !client) return;
    try {
      await this.settingsWrites;
      const settings = await openImePreferences(context, 'ime_cloud_candidates');
      const medicalPriority = await settings.get('medicalPriority', false);
      const doubleSpace = await settings.get('doubleSpace', false);
      const autoSpaceLetters = await settings.get('autoSpaceLetters', false);
      const autoSpaceDigits = await settings.get('autoSpaceDigits', false);
      const font = Number(await settings.get('key_font_size', 22));
      if (generation !== this.generation || this.context !== context || this.client !== client) return;
      imeStorage.setOrCreate('medicalPriority', medicalPriority === true);
      imeStorage.setOrCreate('doubleSpace', doubleSpace === true);
      imeStorage.setOrCreate('autoSpaceLetters', autoSpaceLetters === true);
      imeStorage.setOrCreate('autoSpaceDigits', autoSpaceDigits === true);
      imeStorage.setOrCreate('keyFontSize', [20, 22, 24, 26].includes(font) ? font : 22);
      this.live?.configureUx(doubleSpace === true,
        autoSpaceLetters === true, autoSpaceDigits === true);
    } catch (_) {
      if (generation === this.generation && this.client === client) {
        imeStorage.setOrCreate('settingsStatus', '输入设置刷新失败，请重新聚焦后重试');
      }
    }
  }

  attach(context: InputMethodExtensionContext, keyboard: inputMethodEngine.KeyboardController,
    client: inputMethodEngine.InputClient): void {
    if (this.client) this.detach();
    this.generation++;
    this.focusId++;
    this.idiomRefreshSeq++;
    idiomFocusChanged(String(this.focusId));
    this.medicalRefreshSeq++;
    medicalFocusChanged(String(this.focusId));
    this.liveQuarantined=false;this.liveCapable=false;this.liveChecking=false;
    imeStorage.setOrCreate('actorBlocked',false);
    const generation = this.generation;
    this.context = context;
    const storedMode = imeStorage.get<number>('securityMode');
    this.securityMode = storedMode === undefined ? IME_SECURITY_UNKNOWN : ImeSecurityPolicy.normalize(storedMode);
    imeStorage.setOrCreate('securityMode', this.securityMode);
    imeStorage.setOrCreate('fullAccess', this.fullAccess());
    imeStorage.setOrCreate('securityStatus', ImeSecurityPolicy.status(this.securityMode));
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
      let voiceHoldDelay = 250;
      for (const key of numbers.keys()) {
        const fallback = numbers.get(key) ?? 0;
        const value = await settings.get(key, key === 'holdDelay' ? -1 : fallback);
        if (key === 'holdDelay') {
          // Only an unset preference gets a faster voice shortcut.
          if (typeof value !== 'number' || ![250, 350, 500, 650, 800].includes(value)) continue;
          voiceHoldDelay = value;
        }
        numbers.set(key, typeof value === 'number' ? value : fallback);
      }
      const flags = new Map<string, boolean>();
      for(const option of ['inkFade','numberRowEnabled','secondaryPreview','keyPopup','doubleSpace','shiftLock','autoSpaceLetters','autoSpaceDigits']) {
        const value=await settings.get(option,['inkFade','numberRowEnabled','secondaryPreview','keyPopup'].includes(option));
        flags.set(option, value === true);
      }
      const size=Number(await settings.get('candidateSize',1));
      const recent=String(await settings.get('kaomojiRecent',''));
      const actorEnabled = await settings.get('actorEnabled', false);
      const speechDraftEnabled = await settings.get('speechDraftEnabled', false);
      const actorLearning = await settings.get('actorLearning', false);
      const medicalPriority = await settings.get('medicalPriority', false);
      const actorPro = await settings.get('actorPro', '{}');
      // An explicit empty selection must not restore the legacy mask.
      const fuzzyGroupsRaw = await settings.has('pinyin_fuzzy_groups')
        ? await settings.get('pinyin_fuzzy_groups', '') : undefined;
      const fuzzyEnabled = await settings.get('pinyin_fuzzy_enabled', true);
      const actorCalibration = await settings.get('actorCalibration', false);
      const actorGlide = await settings.get('actorGlide', false);
      // Personal history is intentionally absent from cold-start settings I/O.
      if (generation === this.generation && this.client === client && this.context === context && !this.cloudSettings) {
        this.cloudSettings = settings;
        imeStorage.setOrCreate('actorLeftHand', leftHand === true);
        imeStorage.setOrCreate('keyboardSurface', keyboardSurfaceRaw === 'pinyin9' || keyboardSurfaceRaw === 'stroke' ? keyboardSurfaceRaw as string : 'pinyin26');
        imeStorage.setOrCreate('mainInputMode', mainInputMode === 'voice' ? 'voice' : 'text');
        numbers.forEach((value: number, key: string) => imeStorage.setOrCreate(key, value));
        imeStorage.setOrCreate('voiceHoldDelay', voiceHoldDelay);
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
              item === 'voice' || item === 'hidden' ? 'clipboard' : item);
          // Recognise the legacy default before retiring the old mode slot.
          const actions = legacy.join(',') === 'modes,kaomoji,clipboard,settings'
            ? IME_TOOLBAR_DEFAULT.slice() : this.toolbarSlots(legacy);
          imeStorage.setOrCreate('toolbarActions', actions);
        }
        if (typeof toolOrder === 'string' && toolOrder.length > 0) {
          // Keep only known tools; unknown ids from an older build are dropped
          // instead of being rendered as an empty tile.
          const stored = toolOrder.split(',').filter((id: string) => imeToolKnown(id));
          if (stored.length > 0) imeStorage.setOrCreate('imeTools', stored);
        }
        imeStorage.setOrCreate('actorEnabled',actorEnabled===true);
        imeStorage.setOrCreate('speechDraftEnabled',speechDraftEnabled===true);
        imeStorage.setOrCreate('actorLearning',actorLearning===true);
        imeStorage.setOrCreate('medicalPriority',medicalPriority===true);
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
          this.activeFuzzyGroups = fuzzyEnabled !== true ? [] : typeof fuzzyGroupsRaw === 'string'
            ? stored : (legacyMask !== undefined ? fuzzyGroupsFromMask(legacyMask) : []);
          this.fuzzyGroupsLoaded = fuzzyEnabled === true;
          if (this.rimeSession && !this.rimeSession.startsWith('native:')) this.applyFuzzyOnQueue(generation, this.queueEpoch);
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
    this.resetKeyboardUi();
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
      // Resolve the shared directory alongside native startup, before the first lookup.
      if (!password) this.vocabularyDir();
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
      imeStorage.setOrCreate('password', false);
      imeStorage.setOrCreate('chinese', true);
      imeStorage.setOrCreate('status', '未能确认输入框属性，已暂停中文联想');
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
      const dir = await prepareNativeLexicon(context.filesDir, context.resourceManager);
      if (generation !== this.generation || epoch !== this.queueEpoch) return;
      const state = await createNativePinyin(dir, learning && this.fullAccess() && !this.privacyRestricted(),
        (raw: string): string[] => generation === this.generation && this.fuzzyGroupsLoaded
          ? nativeFuzzySyllables(raw, this.activeFuzzyGroups, pinyinComplete) : []);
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
    this.closeInlineCamera();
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
    this.polishRevision++;
    this.translationRevision++;
    this.assistantBusy = false;
    this.assistantSource = '';
    this.assistantSelection = false;
    this.assistantDraft = '';
    this.vocabulary.clearChain();
    this.generation++;
    this.focusId++;
    this.idiomRefreshSeq++;
    idiomFocusChanged(String(this.focusId));
    this.medicalRefreshSeq++;
    medicalFocusChanged(String(this.focusId));
    this.client = undefined;
    this.keyboard = undefined;
    this.context = undefined;
    const session = this.rimeSession;
    this.rimeSession = '';
    this.nativeRailRevision = -1;
    this.failedRailPrefix = '';
    this.queueEpoch++;
    this.writeId++;
    this.queue = Promise.resolve();
    imeStorage.setOrCreate('writeInFlight', false);
    if (session) rimeRequest('destroy', session).catch(() => {});
    this.resetCandidates();
    imeStorage.setOrCreate('connected', false);
    this.resetKeyboardUi();
    imeStorage.setOrCreate('editorVerified', false);
    imeStorage.setOrCreate('status', '等待输入框');
  }

  private perform(kind: string,
    operation: (client: inputMethodEngine.InputClient) => Promise<boolean>,
    grant?: RestrictedEditGrant, stillAllowed?: () => boolean): void {
    if (this.computerTarget) return;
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
      if (stillAllowed && !stillAllowed()) return;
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
    if (this.computerTarget) return;
    const allowed = (): boolean => imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password') &&
      !imeStorage.get<boolean>('pendingCommit') && !imeStorage.get<boolean>('commitNeedsConfirmation') &&
      !imeStorage.get<boolean>('writeInFlight') && !imeStorage.get<boolean>('voiceHolding') && imeStorage.get<string>('voicePhase') === 'idle';
    if (!this.client) return;
    if (imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation')) {
      imeStorage.setOrCreate('status', '请先确认待写入的候选词');
      return;
    }
    if (!allowed() || (requiresFull && !this.requireFullAccess(kind))) return;
    const grant = requiresFull ? this.restrictedGrant() : null;
    if (requiresFull && !grant) return;
    this.perform(kind, async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      await operation(client);
      return true;
    }, grant ?? undefined, allowed);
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
    this.swipeAnchor = undefined;
    this.dropSwipeUndo();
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
    if (this.selectionBegin !== Math.min(begin,end) || this.selectionEnd !== Math.max(begin,end)) this.invalidateVoiceTarget();
    // A bridge may repeat the old collapsed position before confirming deletion.
    if (this.swipeUndo && (begin !== end || (begin !== this.selectionBegin && begin !== this.swipeUndoCaret))) this.dropSwipeUndo();
    this.selectionBegin = Math.min(begin, end);
    this.selectionEnd = Math.max(begin, end);
    if (this.prediction?.key && (begin !== this.prediction.caret || end !== begin)) this.clearNextWords();
    if (!imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    // Selection may lead the text callback when inserting @. Only reject a known mismatch.
    if (imeStorage.get<boolean>('imeMailHint') && (begin <= 0 || begin !== end ||
      (this.observedText !== undefined && begin <= this.observedText.length &&
        this.observedText.charAt(begin - 1) !== '@' && this.observedText.includes('@')))) {
      imeStorage.setOrCreate('imeMailHint', false);
    }
    if(this.livePort?.observeMetadata(this.selectionBegin,this.selectionEnd))this.live?.observe();
    this.observeLive();this.maybeStartLive();
    if (!imeStorage.get<boolean>('chinese') && !this.live) this.resyncEnglishWord();
  }

  observeText(text: string): void {
    if (!this.client || !imeStorage.get<boolean>('editorVerified') || imeStorage.get<boolean>('password')) return;
    if (this.expectedText !== undefined && text === this.expectedText) this.confirmWrite?.();
    if (this.observedText !== text) this.invalidateVoiceTarget();
    if (!text.length && imeStorage.get<boolean>('imeMailHint')) imeStorage.setOrCreate('imeMailHint', false);
    if (this.swipeUndo && text !== this.observedText && text !== this.swipeUndoText) this.dropSwipeUndo();
    this.observedText = text.length <= 4096 ? text : undefined;
    if (this.prediction?.key && text.slice(this.prediction.caret - this.prediction.key.length, this.prediction.caret) !== this.prediction.key) this.clearNextWords();
    if(this.livePort?.observeMetadata(this.selectionBegin,this.selectionEnd,this.observedText))this.live?.observe();
    this.observeLive();this.maybeStartLive();
    if (!imeStorage.get<boolean>('chinese') && !this.live) this.resyncEnglishWord();
  }
  private observeLive():void{const port=this.livePort;if(!port||port.writing)return;try{const old=JSON.stringify(port.last?.state);const next=JSON.stringify(port.readNow()?.state);if(old!==next)this.live?.observe();}catch(_){this.live?.observe();}}

  private async writeText(client: inputMethodEngine.InputClient, text: string,
    grant?: RestrictedEditGrant): Promise<boolean> {
    if (this.computerTarget) return false;
    if (grant && !this.grantValid(grant)) return false;
    if (this.cardInput) {
      if (client !== this.client || !imeStorage.get<boolean>('fullAccess') || imeStorage.get<boolean>('password')) return false;
      this.replaceCardSelection(text);
      return true;
    }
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
    if (this.computerTarget) return false;
    if (this.cardInput) {
      if (!valid() || client !== this.client) return false;
      if (this.cardStart === this.cardEnd && this.cardStart > 0) {
        const chars = Array.from(this.cardText.slice(0, this.cardStart));
        this.cardStart -= chars[chars.length - 1].length;
      }
      this.replaceCardSelection('');
      return true;
    }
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
    if (this.computerTarget) return false;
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
    if (this.computerTarget) { this.computerKey('literal:.'); return; }
    if (this.liveQuarantined) return;
    if (!this.live) { this.insert('.'); return; }
    this.playKeySound();
    this.live.input('.', true);
  }

  insert(text: string): void {
    if (this.computerTarget) { this.computerKey('type:' + text); return; }
    this.playKeySound();
    if(this.liveQuarantined)return;
    if(this.live){this.live.input(text);return;}
    this.maybeStartLive();
    this.clearNextWords();
    if (text !== '@' && imeStorage.get<boolean>('imeMailHint')) imeStorage.setOrCreate('imeMailHint', false);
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
        const predicted = englishPredictions(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      } else if (text === "'") {
        // An apostrophe joins the word (don't → dont's tail): keep it tracked
        // so candidates stay in sync instead of pointing at a stale prefix.
        this.englishWord += text;
        const predicted = englishPredictions(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      } else {
        this.clearEnglishWord();
      }
      this.perform('insert', (client: inputMethodEngine.InputClient) => this.writeText(client, text));
    }
  }

  private prediction: PredictionState = new PredictionState();

  clearNextWords(): void {
    this.prediction.clear();
    if (imeStorage.get<string[]>('nextWords')?.length) imeStorage.setOrCreate('nextWords', [] as string[]);
  }

  private nextAllowed(): boolean {
    return !!this.client && !this.live && !this.liveQuarantined && !this.computerTarget && !this.cardInput &&
      !this.encoding && imeStorage.get<boolean>('chinese') === true && imeStorage.get<boolean>('editorVerified') === true &&
      !imeStorage.get<boolean>('password') && !imeStorage.get<boolean>('pendingCommit') && !this.privacyRestricted();
  }

  private nextMatches(key: string, caret: number): boolean {
    const client = this.client;
    if (!client || !this.nextAllowed() || !key || caret < key.length) return false;
    try {
      return client.getTextIndexAtCursorSync() === caret && client.getForwardSync(key.length) === key;
    } catch (_) { return false; }
  }

  private offerNextWords(text: string): void {
    this.clearNextWords();
    const client = this.client;
    const key = Array.from(text).slice(-8).join('');
    if (!client || !/^[\u3400-\u9fff]+$/.test(key) || !this.nextAllowed() || this.pendingEdits > 1) return;
    const lease = this.prediction.lease;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const context = this.context;
    if (!context) return;
    initializeRime(context.filesDir, context.resourceManager, 'rime-user', context.cacheDir).then(async (): Promise<string[]> => {
      if (lease !== this.prediction.lease || client !== this.client || !this.nextAllowed()) return [];
      return (await rimeRequest('predict', '', key)).candidates;
    }).catch((): string[] => []).then((predicted: string[]) => {
      if (lease !== this.prediction.lease || client !== this.client || generation !== this.generation ||
        epoch !== this.queueEpoch || !this.nextAllowed()) return;
      const caret = client.getTextIndexAtCursorSync();
      if (!this.nextMatches(key, caret)) return;
      const words = predictionRows(predicted, this.actorProConfig().emoji !== false ? expressionSuggestions(key) : []);
      if (!words.length) return;
      this.prediction.key = key;
      this.prediction.caret = caret;
      imeStorage.setOrCreate('nextWords', words);
    }).catch(() => {});
  }

  chooseNextWord(index: number, expected: string): void {
    if (!expected || imeStorage.get<string[]>('nextWords')?.[index] !== expected) return;
    const key = this.prediction.key;
    const caret = this.prediction.caret;
    this.clearNextWords();
    if (!this.nextMatches(key, caret) || this.pendingEdits > 0) return;
    const lease = this.prediction.lease;
    this.perform('next word', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (lease !== this.prediction.lease || this.selectionBegin !== caret || this.selectionEnd !== caret ||
        !this.nextMatches(key, caret)) return false;
      const wrote = await this.writeText(client, expected);
      if (wrote && lease === this.prediction.lease && client === this.client) this.offerNextWords(key + expected);
      return wrote;
    });
  }

  private clearEnglishWord(): void {
    this.clearNextWords();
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
      const predicted = tail ? englishPredictions(tail) : [];
      this.englishCandidates = predicted;
      imeStorage.setOrCreate('englishCandidates', predicted);
    } catch (_) { if (this.englishWord) this.clearEnglishWord(); }
  }

  private englishWordSyncing: boolean = false;

  englishCandidate(index: number, expectedText: string = ''): void {
    if (this.computerTarget) return;
    const raw = expectedText || this.englishCandidates[index];
    const word = this.englishWord;
    if (!word || !raw || !this.englishCandidates.includes(raw) || !/^[a-z]+$/.test(raw)) return;
    const candidate = englishCompletion(word, raw);
    if (imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('password') ||
      !imeStorage.get<boolean>('editorVerified') || this.live || this.liveQuarantined || !this.client || this.cardInput) return;
    this.perform('english candidate', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (imeStorage.get<boolean>('chinese') || imeStorage.get<boolean>('password') ||
        !imeStorage.get<boolean>('editorVerified') || this.cardInput) return false;
      const caret = client.getTextIndexAtCursorSync();
      if (caret < word.length || this.selectionBegin !== this.selectionEnd || this.selectionEnd !== caret ||
        client.getForwardSync(word.length) !== word) return false;
      this.englishWordSyncing = true;
      try {
        // Prefix completions need no selection or deletion. Never replay a failed edit.
        if (candidate.startsWith(word)) return await this.writeText(client, candidate.slice(word.length) + ' ');
        client.selectByRangeSync({ start: caret - word.length, end: caret });
        client.insertTextSync(candidate + ' ');
        return true;
      } finally { this.englishWordSyncing = false; }
    });
    this.clearEnglishWord();
    this.playKeySound('selection');
  }

  bindingVersion(): number { return this.generation; }
  // A hold is bound to its original layer. Never fall through from a drained draft to the host.
  beginClearScope(): number {
    if (this.computerTarget || !this.client || this.liveQuarantined || imeStorage.get<boolean>('editorVerified') !== true ||
      imeStorage.get<boolean>('password') !== false || imeStorage.get<string>('voicePhase') !== 'idle' ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation')) return 0;
    if (this.encoding || this.compositionDigits || this.live?.hasDraft() || imeStorage.get<string>('preedit')) return 1;
    if (this.cardInput) return 2;
    return this.fullAccess() ? 3 : 0;
  }
  // One short-lived, in-memory receipt; never infer undo from the current selection.
  private swipeUndo?: (client: inputMethodEngine.InputClient, text: string, cursor: number) => boolean;
  private swipeUndoTimer: number = -1;
  private swipeAnchor?: () => boolean;
  private swipeUndoText: string = '';
  private swipeUndoCaret: number = -1;

  private dropSwipeUndo(): void {
    clearTimeout(this.swipeUndoTimer);
    this.swipeUndo = undefined;
    this.swipeUndoText = '';
    this.swipeUndoCaret = -1;
  }

  hasSwipeUndo(): boolean { return this.swipeUndo !== undefined; }

  private swipeFieldReady(): boolean {
    return !this.live && !this.liveQuarantined && !this.computerTarget && !this.t9Digits &&
      this.beginClearScope() === 3 && !this.privacyRestricted() && !imeStorage.get<boolean>('writeInFlight') &&
      this.selectionBegin >= 0 && this.selectionBegin === this.selectionEnd;
  }

  releaseSwipeDelete(steps: number, recall: boolean, owner: number): void {
    const anchor = this.swipeAnchor;
    this.swipeAnchor = undefined;
    const press = this.deletePress;
    const grant = this.restrictedGrant();
    // Right swipe may start before the delete callbacks. Bind it to the specific receipt,
    // not to the transient pre-delete metadata captured at Down.
    const receipt = this.swipeUndo;
    const matches = (): boolean => recall ? !!receipt && receipt === this.swipeUndo : !!anchor && anchor();
    if (!grant || owner !== this.generation || !Number.isInteger(steps) || steps < 1 || steps > 128 ||
      this.pendingEdits || this.deleteLayer !== 3 || !matches() || !this.swipeFieldReady()) return;
    const current = (): boolean => press === this.deletePress && !this.deleteHeld && this.grantValid(grant) &&
      matches() && this.swipeFieldReady();
    this.perform('swipe delete', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (!current()) return false;
      const safeField = (): boolean => {
        if (!current()) return false;
        const pattern = client.getEditorAttributeSync().inputPattern;
        return ![inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
          inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD].includes(pattern);
      };
      if (recall) {
        // Only retry reads; never replay a delete or insert. Delayed callbacks may
        // arrive in either order, even after the second gesture has ended.
        if (!receipt) return false;
        for (let attempt = 0; attempt < 7; attempt++) {
          if (attempt > 0) await new Promise<void>((resolve) => { setTimeout(() => resolve(), 40); });
          if (!safeField()) return false;
          const caret = this.swipeUndoCaret;
          const value = this.swipeUndoText;
          if (client.getTextIndexAtCursorSync() !== caret || client.getForwardSync(4097) !== value.slice(0, caret) ||
            client.getBackwardSync(4097 - caret) !== value.slice(caret)) continue;
          if (!current()) return false;
          this.dropSwipeUndo();
          if (!receipt(client, value, caret)) return false;
          this.clearEnglishWord();
          return true;
        }
        this.dropSwipeUndo();
        return false;
      } else {
        if (!safeField()) return false;
        const cursor = client.getTextIndexAtCursorSync();
        if (cursor !== this.selectionBegin || cursor > 4096) return false;
        const left = client.getForwardSync(4097);
        const right = client.getBackwardSync(4097 - cursor);
        const text = left + right;
        if (left.length !== cursor || text.length > 4096 || text !== this.observedText || !current()) return false;
        this.dropSwipeUndo();
        if (!cursor) return false;
        // Count code points, then convert to the UTF-16 length required by InputClient.
        if (/^[\uDC00-\uDFFF]/.test(right)) return false;
        let start = cursor;
        for (let i = 0; i < steps && start > 0; i++) {
          start--;
          if (start > 0 && /[\uDC00-\uDFFF]/.test(left.charAt(start))) start--;
        }
        const removed = left.slice(start);
        const expected = left.slice(0, start) + right;
        // Stage before dispatch: Sync acknowledges dispatch, not necessarily the new field value.
        const expires = Date.now() + 10000;
        this.swipeUndo = (target: inputMethodEngine.InputClient, value: string, caret: number): boolean => {
          if (Date.now() >= expires || !this.grantValid(grant) || target !== client || value !== expected || caret !== start) return false;
          target.insertTextSync(removed);
          return true;
        };
        this.swipeUndoText = expected;
        this.swipeUndoCaret = start;
        this.swipeUndoTimer = setTimeout(() => { this.dropSwipeUndo(); }, 10000);
        try { client.deleteForwardSync(removed.length); }
        catch (_) { this.dropSwipeUndo(); return false; }
      }
      this.clearEnglishWord();
      return true;
    }, grant, current);
  }

  releaseClearScope(scope: number, owner: number): void {
    if (!scope || owner !== this.generation || scope !== this.beginClearScope()) return;
    const press = this.deletePress;
    const epoch = this.queueEpoch;
    const mode = this.modeEpoch;
    const current = (): boolean => owner === this.generation && epoch === this.queueEpoch && mode === this.modeEpoch &&
      press === this.deletePress && !this.deleteHeld && scope === this.beginClearScope() && !imeStorage.get<boolean>('writeInFlight');
    if (!current()) return;
    if (scope === 1) {
      if (this.compositionDigits) { this.compositionDigits = ''; imeStorage.setOrCreate('draftCursor', -1); }
      this.clearPreedit(imeStorage.get<string>('preedit') || '');
      return;
    }
    if (scope === 2) { this.setCardText(''); return; }
    if (this.privacyRestricted()) return;
    if (this.live) { this.actorClearField(); return; }
    const grant = this.restrictedGrant();
    if (!grant) return;
    this.perform('clear held field', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (!current() || this.privacyRestricted()) return false;
      const attr = client.getEditorAttributeSync();
      if ([inputMethodEngine.PATTERN_PASSWORD, inputMethodEngine.PATTERN_PASSWORD_NUMBER,
        inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK, inputMethodEngine.PATTERN_NEW_PASSWORD].includes(attr.inputPattern)) return false;
      const cursor = client.getTextIndexAtCursorSync();
      if (cursor < 0 || cursor > 4096) return false;
      const left = client.getForwardSync(4097);
      if (left.length !== cursor) return false;
      const right = client.getBackwardSync(4097 - cursor);
      const text = left + right;
      if (text.length > 4096 || (this.observedText !== undefined && this.observedText !== text)) return false;
      if (!text) return true;
      if (!current() || !this.grantValid(grant)) return false;
      // Harmony TextArea ignores an empty insert. Collapse to the verified end,
      // then issue exactly one deletion; never retry an uncertain write.
      if (right.length || this.selectionBegin !== this.selectionEnd) {
        client.selectByRangeSync({ start: text.length, end: text.length });
        if (client.getTextIndexAtCursorSync() !== text.length || client.getForwardSync(4097) !== text ||
          client.getBackwardSync(1).length !== 0) return false;
      }
      if (!current() || !this.grantValid(grant)) return false;
      client.deleteForwardSync(text.length);
      this.clearEnglishWord();
      return true;
    }, grant, current);
  }
  frontendAvailability(): string {
    const path = this.live ? '本地事务实验路径' : imeStorage.get<boolean>('rimeReady') ? 'OpenLess 原生拼音' : '引擎准备中';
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
    imeStorage.setOrCreate('draftCursor', -1);
    imeStorage.setOrCreate('status', '已保留数字「' + this.compositionDigits + '」，请选择候选');
  }
  insertSymbol(text: string): void {
    if (this.computerTarget) { this.computerKey('literal:' + text); return; }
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
    this.clearNextWords();
    if (this.computerTarget) {
      if (!repeat) { this.computerKey('backspace'); return; }
      // Drop ticks during an in-flight edit instead of accumulating deletes behind its ACK.
      const held = this.computerDeleteCurrent;
      if (held && held() && !this.computerPending) this.computerKey('backspace', undefined, held);
      return;
    }
    if (repeat && this.deleteLayer !== this.beginClearScope()) return;
    // Mid-encoding caret (legacy Rime): delete the letter before the caret by
    // rebuilding the encoding without it. Handles held-key repeats too — the
    // caret follows each deletion. Must run before the repeat guard, which
    // exists for the ordinary Rime backspace path below.
    if (this.liveQuarantined) return;
    if (!handwriting && imeStorage.get<string>('letterGestureMode') === 'OverlayHandwriting' &&
      imeStorage.get<string[]>('inkCandidates')?.length) {
      this.inkAnchor = undefined;
      imeStorage.setOrCreate('inkCandidates', [] as string[]);
    }
    if (!this.live && imeStorage.get<boolean>('chinese') && this.compositionDigits) {
      if (repeat && (!this.deleteHeld || this.repeatPending)) return;
      this.playKeySound('function');
      this.compositionDigits = this.compositionDigits.slice(0, -1);
      const shown = imeStorage.get<string>('preedit') || '';
      imeStorage.setOrCreate('preedit', shown.length > 0 ? shown.slice(0, -1) : shown);
      imeStorage.setOrCreate('draftCursor', -1);
      return;
    }
    if (!this.live && imeStorage.get<boolean>('chinese')) {
      const cursor = this.preeditCursor();
      if (cursor === 0 && this.encoding.length > 0) return;
      if (cursor > 0 && cursor < this.encoding.length) {
        if (repeat && (!this.deleteHeld || this.repeatPending)) return;
        this.playKeySound('function');
        const points = Array.from(this.encoding);
        const target = points.slice(0, cursor - 1).concat(points.slice(cursor)).join('');
        this.rebuildEncoding(target, cursor - 1, '');
        return;
      }
    }
    if (!repeat && !imeStorage.get<boolean>('chinese') && !this.live) {
      // English word tracking follows the last letters behind the caret.
      if (this.englishWord.length <= 1) this.clearEnglishWord();
      else {
        this.englishWord = this.englishWord.slice(0, -1);
        const predicted = englishPredictions(this.englishWord);
        this.englishCandidates = predicted;
        imeStorage.setOrCreate('englishCandidates', predicted);
      }
    }
    if (repeat && (!this.deleteHeld || this.repeatPending)) return;
    this.playKeySound('function');
    if(this.liveQuarantined)return;
    const press = this.deletePress;
    const valid = (): boolean => !repeat || (this.ownsDeletePress(press) && this.deleteLayer === this.beginClearScope());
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
    // Collapse/new-field reset for the expanded pinyin panel: the 单字 toggle
    // returns to 全部 so it never leaks into the next composition. The
    // aboutToDisappear path in ImeExpandedCandidates already does this on
    // collapse; this covers teardown/re-focus without the panel mounted.
    imeStorage.setOrCreate('expandedFilterPrefix', '');
    imeStorage.setOrCreate('expandedFilterCandidates', [] as string[]);
    imeStorage.setOrCreate('expandedSingleOnly', false);
    imeStorage.setOrCreate('preedit', '');
    imeStorage.setOrCreate('candidates', [] as string[]);
    imeStorage.setOrCreate('pendingCommit', false);
    imeStorage.setOrCreate('commitNeedsConfirmation', false);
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
  private finishPublish(state: RimeState, candidates: string[], page: number, hasNext: boolean, editCursor?: number): void {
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
    // Page refreshes keep the caret; a different encoding (e.g. a partial
    // candidate pick) cannot inherit an offset from the previous draft.
    const changed = this.encoding !== state.input;
    if (editCursor !== undefined || changed || !state.input) {
      this.rimeCursorFor = editCursor !== undefined && editCursor >= 0 && editCursor < state.input.length ? editCursor : -1;
    }
    this.encoding = state.input;
    if (!state.input) this.compositionDigits = '';
    if (!state.input && this.t9Digits) this.resetT9();
    const preeditBase = state.preedit || state.input || '';
    const shown = preeditBase + (state.input ? this.compositionDigits : '');
    const remap = changed || editCursor !== undefined || !state.input || imeStorage.get<string>('preedit') !== shown;
    imeStorage.setOrCreate('preedit', shown);
    if (remap) imeStorage.setOrCreate('draftCursor', this.rawFromEncodingCursor(this.rimeCursorFor));
    this.presentCandidates(candidates);
    this.prefetchedRevision = hasNext ? -1 : state.revision;
    imeStorage.setOrCreate('page', page);
    imeStorage.setOrCreate('hasNext', hasNext);
    imeStorage.setOrCreate('pendingCommit', !!state.commit);
    imeStorage.setOrCreate('commitNeedsConfirmation', false);
    imeStorage.setOrCreate('status', 'OpenLess 原生拼音');
    if (!this.nativeRail() || this.nativeRailRevision !== state.revision) this.scheduleCloud();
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
    const modeEpoch = this.modeEpoch;
    const eligible = (): boolean => this.context === context && this.encoding === input &&
      epoch === this.cloudEpoch && generation === this.generation && modeEpoch === this.modeEpoch &&
      this.fullAccess() && this.candidateBase === 0 && !imeStorage.get<boolean>('pendingCommit') &&
      imeStorage.get<boolean>('chinese') === true && imeStorage.get<boolean>('cloudEnabled') === true &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
    if (context && /^[a-z']{2,64}$/.test(input) && eligible()) {
      this.cloudTimer = setTimeout(() => {
        if (this.cloudInFlight || !eligible()) return;
        this.cloudInFlight = true;
        cloudCandidates(context.filesDir, context.cacheDir, input).then((rows: string[]) => {
          console.info('[OpenLess IME] cloud response candidates=' + rows.length);
          if (!eligible()) return;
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
    return action !== 'modes' && action !== 'system' && imeToolbarActionKnown(action);
  }

  private toolbarSlots(slots: string[]): string[] {
    const result: string[] = [];
    for (let i = 0; i < IME_TOOLBAR_SLOTS; i++) {
      const id = slots[i] || '';
      result.push(this.toolbarActionAllowed(id) && !result.includes(id) ? id : '');
    }
    return result;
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
   * as the saved tail); empty positions remain in the serialized slot list.
   */
  confirmToolbarEditor(slots: string[], tools: string[]): void {
    const cleanSlots = this.toolbarSlots(slots)
    const cleanTools: string[] = tools.filter((id: string) => imeToolKnown(id))
    if (!cleanTools.includes('customize')) cleanTools.push('customize')
    if (cleanTools.length === 0) return
    this.saveImeTools(cleanTools)
    this.saveToolbarActions(cleanSlots)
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
      } else imeStorage.setOrCreate('status', '剪贴板中没有文字');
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
    // Manual PasteButton reads use their own grant, not a background listener.
    if (!this.clipboardAutoReadEnabled()) return;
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
    if (imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<boolean>('writeInFlight')) {
      imeStorage.setOrCreate('clipboardStatus', '请先完成当前输入，再点粘贴读取');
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
      this.clearClipboardSuggestions();
      imeStorage.setOrCreate('clipboardStatus', '敏感剪贴板内容不读取、不保存');
      return;
    }
    let text = '';
    try {
      const raw = data.getPrimaryText();
      text = typeof raw === 'string' ? raw : '';
    } catch (_) { text = ''; }
    if (!text) {
      this.clearClipboardSuggestions();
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
    this.clearClipboardSuggestions();
    this.clipboardObservedChange = change;
    this.clipboardObservedText = change > 0 || containsOtp(text) ? '' : text;
    if (!manual && this.clipboardSuppressNextText) {
      this.clipboardSuppressNextText = false;
      return;
    }
    // 验证码只进候选栏首位一键条（内存、最长120秒），绝不落历史。
    this.offerOtpChip(text);
    if (containsOtp(text) || text.length > 16384) return;
    if (this.clipboardPanelVisible && this.restrictedGrant()) this.offerClipboardSuggestions(text);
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
    } else if (code === 27787277 || code === 12900003) {
      // Another copy/paste operation is in progress; retry shortly.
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
      try { has = await board.hasData(); } catch (_) { has = true; }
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
      // inside the click turn (no await before it).
      data = await board.getData();
    } catch (error) {
      this.handleClipboardReadFailure(error as BusinessError, generation, modeEpoch, read);
      return;
    }
    if (!data || this.clipboardReadStale(generation, modeEpoch, read)) return;
    this.applyClipboardText(data, change, manual);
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
    this.clearClipboardSuggestions();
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
    this.clearClipboardSuggestions();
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
    if (this.computerTarget) {
      if (expectedPreedit && expectedPreedit === this.computerState?.preedit) this.computerKey('clear');
      return;
    }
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
    if (this.computerTarget) return;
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
    if(this.computerTarget||this.live||this.liveQuarantined){finished();return;}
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
        const queries: string[] = digits ? rankT9Queries(await this.t9QueriesFor(digits)) : [];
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
        let decoded: RimeState;
        if (session.startsWith('native:')) {
          // An explicit spelling is a lock. Only automatic selection may expand other
          // readings, and only those covering the same entered digits (including a partial tail).
          const lanes: string[] = [query];
          if (digits && operation !== 't9Query') {
            for (const reading of queries) {
              if (lanes.length >= 4) break;
              if (lanes.includes(reading) || !/^[a-z']{1,128}$/.test(reading)) continue;
              const code = reading.replace(/'/g, '').split('').map((ch: string): string => InputSession.t9DigitOf(ch)).join('');
              if (code.startsWith(digits)) lanes.push(reading);
            }
          }
          decoded = await rimeRequest('t9_encoding', session, lanes.join('|'));
        } else {
          decoded = await rimeRequest('clear', session);
          for (let i = 0; i < query.length && current() && !decoded.commit; i++) {
            decoded = await rimeRequest('key', session, String(query.charCodeAt(i)));
          }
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
      if (operation === 'space' && this.nativeRail() && imeStorage.get<string>('expandedFilterPrefix') &&
        (this.nativeRailRevision !== this.candidateRevision || !(imeStorage.get<string[]>('expandedFilterCandidates') || []).length)) return;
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
        const chainScope = `${generation}:${epoch}:${this.rimeSession}:`;
        const before = chainScope + this.candidateRevision + ':' + typedCode;
        const composedDigits = this.compositionDigits;
        this.compositionDigits = '';
        this.publish(state);
        const wrote = await this.writeText(client, state.commit + composedDigits, grant);
        // A revoked grant only prevents a not-yet-dispatched write. Once the
        // host write was issued, its result is authoritative: a late true must
        // still settle the commit (ack is bookkeeping, not a new edit).
        if (!wrote) {
          this.vocabulary.clearChain();
          if (grant && !this.grantValid(grant)) {
            this.preserveRevokedTypedCommit(state, client, generation, epoch);
            return;
          }
          throw new Error('文字写入未确认，请重试或取消待提交');
        }
        if (this.client !== client || this.generation !== generation || epoch !== this.queueEpoch) return;
        const confirmedText = state.commit;
        state = await rimeRequest('ack', this.rimeSession);
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch) return;
        this.publish(state);
        const recalled = operation === 'external' && expectedCandidate?.source === 'vocabulary' &&
          expectedCandidate.text === confirmedText && !state.input;
        if (!grant && !composedDigits && !state.input && !state.commit &&
          (operation === 'space' || operation === 'select_absolute' || recalled)) this.offerNextWords(confirmedText);
        if (!grant && !composedDigits && !this.privacyRestricted() && (operation === 'space' || operation === 'select_absolute' || recalled)) {
          const dir = this.vocabularyDir();
          const consumed = this.rimeSession.startsWith('native:') ? confirmedPinyinPrefix(typedCode, state.input) :
            typedCode.slice(0, typedCode.length - state.input.length).replace(/'+$/, '');
          if (dir && consumed) this.vocabulary.remember(dir, confirmedText, consumed, recalled);
          if (dir && consumed && !recalled && this.rimeSession.startsWith('native:')) {
            const after = state.input ? chainScope + state.revision + ':' + state.input : '';
            this.vocabulary.confirmedSegment(dir, confirmedText, consumed, before, after);
          } else this.vocabulary.clearChain();
        } else this.vocabulary.clearChain();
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
    if (this.computerTarget) return;
    if(this.live||this.liveQuarantined)return;
    // English predictions live outside Rime candidates; route them first so a
    // tap always replaces the typed word instead of hitting a stale handle.
    const english = imeStorage.get<string[]>('englishCandidates') || [];
    if (!imeStorage.get<boolean>('chinese') && (expectedText ? english.includes(expectedText) : !!english[index])) {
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

  loadMoreCandidates(): void {
    if(this.live||this.liveQuarantined)return;
    // A settled last page must not reissue requests on scroll bounce.
    if (this.prefetchedRevision === this.candidateRevision && this.candidateRevision >= 0 && this.localCandidates.length > 0) return;
    if (!this.client || !this.rimeSession || !this.encoding || !imeStorage.get<boolean>('hasNext') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('candidatesLoading')) return;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    const revision = this.candidateRevision;
    const input = this.encoding;
    const session = this.rimeSession;
    const lease = this.candidateLease;
    if (!this.reserveEdit()) return;
    imeStorage.setOrCreate('candidatesLoading', true);
    this.queue = this.queue.then(async (): Promise<void> => {
      if (generation !== this.generation || epoch !== this.queueEpoch || revision !== this.candidateRevision ||
        lease !== this.candidateLease || session !== this.rimeSession || input !== this.encoding) return;
      const offset = this.candidateBase + this.localCandidates.length;
      const state = await rimeRequest('candidates', session, offset.toString() + '@' + revision.toString());
      if (generation !== this.generation || epoch !== this.queueEpoch || session !== this.rimeSession ||
        lease !== this.candidateLease || revision !== this.candidateRevision || input !== this.encoding ||
        offset !== this.candidateBase + this.localCandidates.length) return;
      if (session.startsWith('native:') && (state.session !== session || state.input !== input || state.commit)) return;
      if (state.input !== input || state.commit) {
        this.publish(state);
        return;
      }
      if (state.revision !== revision || state.candidateOffset !== offset) throw new Error('候选版本已变化');
      this.localCandidates = this.localCandidates.concat(state.candidates);
      if (this.nativeRail() && this.nativeRailRevision === revision && imeStorage.get<string>('expandedFilterPrefix')) {
        imeStorage.setOrCreate('expandedFilterCandidates', this.localCandidates.slice());
      }
      this.candidatesAppended = true;
      this.cloudChoices = this.cloudChoices.filter((text: string) => !this.localCandidates.includes(text));
      this.presentCandidates(this.localCandidates.concat(this.cloudChoices));
      imeStorage.setOrCreate('hasNext', state.candidateHasNext === true && state.candidates.length > 0);
    }).catch(() => {
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('status', '候选加载失败，可再次滑动重试');
    }).finally(() => {
      this.pendingEdits--;
      if (generation === this.generation && epoch === this.queueEpoch) imeStorage.setOrCreate('candidatesLoading', false);
    });
  }
  space(): void {
    this.clearNextWords();
    if (this.computerTarget) { this.computerKey('space'); return; }
    this.playKeySound(); if(this.liveQuarantined)return;if(this.live){this.live.space();return;}if(!imeStorage.get<boolean>('chinese'))this.clearEnglishWord();this.rimeOperation('space', '');
  }
  page(next: boolean): void { this.rimeOperation('key', next ? '65366' : '65365'); }
  toggleLanguage(): void {
    if (this.computerTarget) { this.computerKey('language'); return; }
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
    if (this.computerTarget) { this.computerKey('enter'); return; }
    if (this.cardInput) { this.insert('\n'); return; }
    this.playKeySound('function');
    if(this.liveQuarantined)return;
    if (this.live) {
      const controller = this.live;
      if (!controller.canHandoff()) {
        if (controller.hasDraft()) controller.commitRawForLanguageSwitch().catch(() => {});
        else imeStorage.setOrCreate('status', '事务输入准备中，请稍后');
        return;
      }
      controller.handoff().then((ok: boolean) => {
        if (ok && this.live === controller) { this.stopLive(); this.enter(); }
      }).catch(() => {});
      return;
    }
    const action = this.action;
    const generation = this.generation;
    const epoch = this.queueEpoch;
    this.perform('enter', async (client: inputMethodEngine.InputClient): Promise<boolean> => {
      if (this.encoding && this.rimeSession) {
        // Resolve after preceding letters, but finish this write before later keystrokes.
        const revision = this.preeditActionRevision(imeStorage.get<string>('preedit') || '');
        const raw = this.encoding + this.compositionDigits;
        if (revision < 0 || raw.length > 512) return false;
        const session = this.rimeSession;
        const state = await rimeRequest('external', session, revision.toString() + '@' + raw);
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch || session !== this.rimeSession) return false;
        if (state.commit !== raw) return false;
        this.compositionDigits = '';
        this.publish(state);
        if (!await this.writeText(client, raw)) return false;
        if (generation !== this.generation || client !== this.client || epoch !== this.queueEpoch || session !== this.rimeSession) return false;
        const acknowledged = await rimeRequest('ack', session);
        if (generation === this.generation && client === this.client && epoch === this.queueEpoch && session === this.rimeSession) this.publish(acknowledged);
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

  private voiceError(message: string): void {
    this.cancelVoice();
    const hint = message.toLowerCase().includes('empty or oversized external transcript')
      ? '未识别到有效语音，请重试或分段说话' : message;
    imeStorage.setOrCreate('status', hint);
    imeStorage.setOrCreate('voicePhase', 'error');
  }

  beginVoiceHold(): number {
    // Admission increments the generation before the first await. A rejected
    // press must never inherit an already active recording's generation.
    const expected = this.voiceGeneration + 1;
    this.startVoice(true);
    return this.ownsVoiceHold(expected) ? expected : -1;
  }

  ownsVoiceHold(token: number): boolean {
    return token >= 0 && token === this.voiceGeneration && imeStorage.get<boolean>('voiceHolding') === true;
  }

  private voiceEntryBlocked(): boolean {
    if (this.computerTarget) return true;
    return !this.context || !this.client || imeStorage.get<boolean>('connected') !== true ||
      imeStorage.get<string>('voicePhase') !== 'idle' || !!imeStorage.get<boolean>('voiceHolding') ||
      !!imeStorage.get<boolean>('commitNeedsConfirmation') || !!imeStorage.get<boolean>('writeInFlight');
  }

  canOpenFloatingVoice(): boolean {
    return !this.voiceEntryBlocked() && this.voiceAllowed() && this.fullAccess() &&
      !imeStorage.get<boolean>('pendingCommit') && !this.encoding && !imeStorage.get<string>('preedit') &&
      (!this.live || this.live.canHandoff());
  }

  private checkVoiceStartup(): boolean {
    if (imeStorage.get<string>('voicePhase') !== 'starting') return false;
    if (this.voiceAllowed() && this.fullAccess() && imeStorage.get<boolean>('connected') === true &&
      !this.encoding && !imeStorage.get<string>('preedit') && !imeStorage.get<boolean>('pendingCommit') &&
      !imeStorage.get<boolean>('commitNeedsConfirmation') && !imeStorage.get<boolean>('writeInFlight')) {
      // Check after each await, before clearing or publishing the native session.
      if (!this.voiceReleaseRequested) return true;
      this.voiceError('麦克风尚未就绪，请按住至开始录音');
      return false;
    }
    this.voiceError('输入状态已变化，请确认后重新开始语音');
    return false;
  }

  async startVoice(holdToTalk: boolean = false): Promise<void> {
    const context = this.context;
    const client = this.client;
    if (!context || !client || this.voiceEntryBlocked()) return;
    if (!this.voiceAllowed()) { this.voiceError('当前输入框不支持语音，请检查输入框及安全模式'); return; }
    this.voiceWriteConsumed = false;
    this.voiceIntent = '';
    if (imeStorage.get<boolean>('pendingCommit')) { this.voiceError('请先重新确认待写入的候选词'); return; }
    if (this.encoding || imeStorage.get<string>('preedit')) {
      this.voiceError('请先确认当前拼音编码，再开始语音');
      return;
    }
    if (!this.requireFullAccess('语音输入')) { this.voiceError('语音输入需要完整访问权限'); return; }
    const generation = this.generation;
    const queueEpoch = this.queueEpoch;
    const voiceGeneration = ++this.voiceGeneration;
    this.voiceStreaming = imeStorage.get<boolean>('actorEnabled') === true && imeStorage.get<boolean>('speechDraftEnabled') === true;
    this.voiceReleaseRequested = false;
    // A standby selection belongs only to the next floating tap in this editor.
    const standby = this.standbyVoiceGrant;
    if (holdToTalk || imeStorage.get<string>('keyboardLayout') !== 'voice' || !standby || !this.grantValid(standby)) {
      this.resetTakeOptions();
    }
    this.standbyVoiceGrant = null;
    imeStorage.setOrCreate('voiceSlide', '');
    imeStorage.setOrCreate('voicePicker', '');
    imeStorage.setOrCreate('voiceFromHold', holdToTalk);
    imeStorage.setOrCreate('voiceWave', new Array<number>(11).fill(0));
    imeStorage.setOrCreate('voiceAudioReady', false);
    imeStorage.setOrCreate('voiceHolding', holdToTalk);
    imeStorage.setOrCreate('voicePhase', 'starting');
    imeStorage.setOrCreate('voiceText', '');
    imeStorage.setOrCreate('voicePartial', '');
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
      if (!this.checkVoiceStartup()) return;
      const session = this.rimeSession;
      if (session) {
        const cleared = await rimeRequest('clear', session);
        // Validate before publishing: a late native clear must not erase a new
        // editor's preedit/status after detach, cancellation or mode revocation.
        if (generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
          client !== this.client || queueEpoch !== this.queueEpoch || session !== this.rimeSession) return;
        if (!this.checkVoiceStartup()) return;
        this.publish(cleared);
      }
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
        client !== this.client || queueEpoch !== this.queueEpoch || session !== this.rimeSession) return;
      if (!this.checkVoiceStartup()) return;
      // Publishing a cleared draft or completing a queued edit can replace the startup hint.
      imeStorage.setOrCreate('status', '正在准备麦克风');
      this.voiceGrant = this.restrictedGrant();
      this.voiceCaret = this.selectionBegin;
      let lastWave = -1;
      let peak = 0;
      let wave = new Array<number>(11).fill(0);
      // Read-only partials never become the text selected for insertion or translation.
      const floatingPreview = !holdToTalk && !this.voiceStreaming && imeStorage.get<string>('keyboardLayout') === 'voice';
      const showPartial = (text: string): void => {
        if (!floatingPreview || generation !== this.generation || voiceGeneration !== this.voiceGeneration ||
          !this.voiceAllowed() || !this.fullAccess() || !this.voiceGrant || !this.grantValid(this.voiceGrant) ||
          imeStorage.get<string>('keyboardLayout') !== 'voice' ||
          !['starting', 'recording'].includes(imeStorage.get<string>('voicePhase') || '')) return;
        imeStorage.setOrCreate('voicePartial', text.slice(-256));
      };
      await this.voice.start(context, (level: number) => {
        if (generation !== this.generation || voiceGeneration !== this.voiceGeneration) return;
        const phase = imeStorage.get<string>('voicePhase');
        if ((phase !== 'starting' && phase !== 'recording') || imeStorage.get<boolean>('voiceCaptureEnded')) return;
        if (!imeStorage.get<boolean>('voiceAudioReady')) imeStorage.setOrCreate('voiceAudioReady', true);
        imeStorage.setOrCreate('voiceLevel', level);
        // Equal samples (especially silence) do not trigger a scalar ArkUI watcher.
        // Hands-free and hold gestures share the same peak history.
        const now = Date.now();
        peak = Math.max(peak, Number.isFinite(level) ? Math.min(1, level) : 0);
        if (lastWave < 0 || now - lastWave >= 55 || now < lastWave) {
          wave = [Math.sqrt(peak), ...wave.slice(0, 10)];
          imeStorage.setOrCreate('voiceWave', wave);
          lastWave = now; peak = 0;
        }
      }, (message: string) => {
        if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
          this.voiceError('语音提示：' + message);
        }
      }, this.voiceStreaming ? (frame: SpeechFrame): void => {
        const phase = imeStorage.get<string>('voicePhase') || 'idle';
        if (generation !== this.generation || voiceGeneration !== this.voiceGeneration || frame.revoked ||
          (phase === 'review' && !!this.voiceIntent) ||
          !['starting', 'recording', 'processing', 'review'].includes(phase)) return;
        imeStorage.setOrCreate('voiceText',frame.text);
        if (phase === 'review' && !this.canInsertVoice(frame.text)) this.previewVoice();
        imeStorage.setOrCreate('speechSuggestion',frame.suggestion || '');
        imeStorage.setOrCreate('speechWords',frame.revoked?[]:(frame.words||[]));
        imeStorage.setOrCreate('speechWordRevision',frame.revision);
      } : undefined, generation, ():boolean => this.voiceAllowed()&&generation===this.generation&&voiceGeneration===this.voiceGeneration,
        (text: string, ended: boolean): void => {
          if (generation !== this.generation || voiceGeneration !== this.voiceGeneration || !this.voiceAllowed() ||
            !['starting', 'recording'].includes(imeStorage.get<string>('voicePhase') || '')) return;
          imeStorage.setOrCreate('voiceSystemListening', true);
          imeStorage.setOrCreate('voiceCaptureEnded', ended === true);
          if (ended && !holdToTalk && imeStorage.get<string>('keyboardLayout') === 'voice' &&
            imeStorage.get<string>('voicePhase') === 'recording') {
            this.stopVoice('default').catch(() => {});
            return;
          }
          if (!this.voiceStreaming) { showPartial(text); return; }
          if (imeStorage.get<boolean>('actorEnabled') !== true || imeStorage.get<boolean>('speechDraftEnabled') !== true) {
            this.voiceStreaming = false;
            imeStorage.setOrCreate('voiceText', '');
            return;
          }
          imeStorage.setOrCreate('voiceText', text);
        }, floatingPreview ? showPartial : undefined);
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration) return;
      // Released while the microphone was still starting: stop exactly once
      // now that the run exists (releaseVoiceHold deferred to this point).
      if (this.voiceReleaseRequested) {
        if (imeStorage.get<string>('voicePhase') === 'starting') await this.stopVoice(this.voiceIntent);
        return;
      }
      if (imeStorage.get<string>('voicePhase') !== 'starting') return;
      imeStorage.setOrCreate('voicePhase', 'recording');
      if (!holdToTalk && imeStorage.get<string>('keyboardLayout') === 'voice' && imeStorage.get<boolean>('voiceCaptureEnded')) {
        await this.stopVoice('default');
        return;
      }
      imeStorage.setOrCreate('status', holdToTalk ? '正在录音，松开空格识别并输入' : '正在录音，点结束识别并输入');
    } catch (error) {
      if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
        const phase = imeStorage.get<string>('voicePhase');
        if (phase === 'starting' || phase === 'recording') {
          this.voiceError('语音提示：' + (error as Error).message);
        }
      }
    }
  }

  private holdRects: number[][] = [];
  private holdOptions: RecordingStyle[] = [];
  private optionRects: number[][] = [];
  private optionViewport: number[] = [];
  private chosenRowTop: number = -1;
  private returnOption: number = -1;
  setOptionViewport(kind: string, x: number, y: number, w: number, h: number): void {
    if (imeStorage.get<string>('voicePicker') !== kind || !imeStorage.get<boolean>('voiceHolding')) return;
    this.optionViewport = [x, y, x + w, y + h];
  }
  private standbyVoiceGrant: RestrictedEditGrant | null = null;
  private standbyVoiceAllowed(): boolean {
    return imeStorage.get<string>('keyboardLayout') === 'voice' && this.canOpenFloatingVoice();
  }
  private resetTakeOptions(): void {
    this.standbyVoiceGrant = null;
    this.holdRects = [];
    this.chosenRowTop = -1; this.returnOption = -1;
    this.holdOptions = [];
    this.optionRects = [];
    this.optionViewport = [];
    for (const k of ['voiceStyleId','voiceStyleRevision','voiceStyleName','voiceLangId','voiceLangName']) imeStorage.setOrCreate(k, '');
  }
  setOptionRect(kind: string, index: number, opt: RecordingStyle, x: number, y: number, w: number, h: number): void {
    if (imeStorage.get<string>('voicePicker') !== kind || !imeStorage.get<boolean>('voiceHolding')) return;
    this.holdOptions[index] = opt;
    this.optionRects[index] = [x,y,x+w,y+h];
  }
  voiceTranslationIssue(language: string): string {
    if (language && !['en', 'ja', 'ko'].includes(language)) return '组合翻译仅支持英语、日语和韩语，请先更换翻译语言';
    return this.actorProConfig().translation === false ? '请先在键盘设置开启翻译输入' : '';
  }
  clearTakeOption(kind: string, expectedId: string): void {
    if (!expectedId || (kind !== 'polish' && kind !== 'translate') || imeStorage.get<boolean>('voiceHolding')) return;
    const key = kind === 'polish' ? 'voiceStyleId' : 'voiceLangId';
    if (imeStorage.get<string>(key) !== expectedId) return;
    this.chooseTakeOption(kind, { id: expectedId, name: '' });
  }
  chooseTakeOption(kind: string, opt: RecordingStyle): void {
    if ((kind !== 'polish' && kind !== 'translate') || imeStorage.get<string>('voicePicker') !== kind) return;
    const phase = imeStorage.get<string>('voicePhase');
    if (phase === 'idle') {
      if (!this.standbyVoiceAllowed() || !this.standbyVoiceGrant || !this.grantValid(this.standbyVoiceGrant)) return;
    } else if (phase !== 'recording' || !this.voiceAllowed() || !this.fullAccess()) return;
    const key = kind === 'polish' ? 'voiceStyle' : 'voiceLang';
    const clear = !imeStorage.get<boolean>('voiceHolding') && imeStorage.get<string>(key+'Id') === opt.id;
    if (!clear) {
      const language = kind === 'translate' ? opt.id : imeStorage.get<string>('voiceLangId') || '';
      const limited = kind === 'polish' || imeStorage.get<string>('voiceStyleId') || imeStorage.get<boolean>('voiceSystemListening');
      if (language && this.voiceTranslationIssue(limited ? language : '')) return;
    }
    imeStorage.setOrCreate(key+'Id', clear ? '' : opt.id);
    imeStorage.setOrCreate(key+'Name', clear ? '' : opt.name);
    if (kind === 'polish') imeStorage.setOrCreate('voiceStyleRevision', clear ? '' : opt.revision || '');
    if (!imeStorage.get<boolean>('voiceHolding')) this.changeVoicePicker('');
  }
  setHoldRect(index: number, x: number, y: number, width: number, height: number): void {
    if (imeStorage.get<boolean>('voiceHolding')) this.holdRects[index] = [x, y, x + width, y + height];
  }
  moveVoiceHold(dy: number, x?: number, y?: number): void {
    if (!imeStorage.get<boolean>('voiceHolding')) return;
    const armed = imeStorage.get<boolean>('voiceCancelArmed') === true;
    let target = x === undefined && y === undefined && dy <= (armed ? -30 : -44) ? 'cancel' : '';
    if (x !== undefined && y !== undefined && x >= 0 && y >= 0) {
      const actions = ['cancel', 'polish', 'translate', 'hold'];
      for (let i = 0; i < this.holdRects.length; i++) {
        const r = this.holdRects[i];
        if (r && x >= r[0] && y >= r[1] && x < r[2] && y < r[3]) target = actions[i];
      }
    }
    const picker = imeStorage.get<string>('voicePicker') || '';
    const view = this.optionViewport;
    this.returnOption = -1;
    if (target) this.chosenRowTop = -1;
    if ((target === 'polish' || target === 'translate') && picker !== target) {
      this.optionRects = []; this.holdOptions = []; this.optionViewport = [];
      imeStorage.setOrCreate('voicePicker', target);
    } else if (!target && picker && view.length === 4 && x !== undefined && y !== undefined &&
        x >= view[0] && y >= view[1] && x < view[2] && y < view[3]) {
      for (let i = 0; i < this.optionRects.length; i++) {
        const r = this.optionRects[i];
        if (r && x >= r[0] && y >= r[1] && x < r[2] && y < r[3]) {
          // Returning to the toolbar crosses earlier rows. Only a lift on
          // one of those rows should replace the choice from below.
          if (r[3] <= this.chosenRowTop) this.returnOption = i;
          else {
            this.chosenRowTop = r[1];
            this.chooseTakeOption(picker, this.holdOptions[i]);
          }
          break;
        }
      }
    }
    if (imeStorage.get<string>('voiceSlide') !== target) imeStorage.setOrCreate('voiceSlide', target);
    const next = target === 'cancel';
    if (armed !== next) imeStorage.setOrCreate('voiceCancelArmed', next);
  }

  releaseVoiceHold(intent: string = ''): void {
    if (!imeStorage.get<boolean>('voiceHolding')) return;
    if (intent === 'cancel' || imeStorage.get<boolean>('voiceCancelArmed')) { this.cancelVoice(); return; }
    if (!intent && this.returnOption >= 0 && this.holdOptions[this.returnOption]) {
      this.chooseTakeOption(imeStorage.get<string>('voicePicker') || '', this.holdOptions[this.returnOption]);
    }
    imeStorage.setOrCreate('voiceHolding', false);
    const slide = imeStorage.get<string>('voiceSlide') || '';
    imeStorage.setOrCreate('voiceSlide', '');
    const picker = imeStorage.get<string>('voicePicker') || '';
    const selectedStyle = !!imeStorage.get<string>('voiceStyleId');
    const needsChoice = picker === 'translate' && !imeStorage.get<string>('voiceLangId');
    if (!intent && (slide === 'hold' || (picker && (!selectedStyle || needsChoice)))) {
      if (slide === 'hold' || !slide) imeStorage.setOrCreate('voicePicker', '');
      return;
    }
    this.voiceIntent = intent || 'default';
    this.voiceReleaseRequested = true;
    this.voice.endInput();
    // During startup the sole stop owner is startVoice, once a run exists.
    if (imeStorage.get<string>('voicePhase') === 'recording') this.stopVoice(this.voiceIntent);
  }

  cancelVoiceHold(): void {
    if (imeStorage.get<boolean>('voiceHolding')) this.cancelVoice();
  }

  changeVoicePicker(intent: string): void {
    if (!['', 'polish', 'translate'].includes(intent) || imeStorage.get<boolean>('voiceHolding')) return;
    const phase = imeStorage.get<string>('voicePhase');
    if (phase === 'idle') {
      if (intent) {
        if (!this.standbyVoiceAllowed()) return;
        if (!this.standbyVoiceGrant || !this.grantValid(this.standbyVoiceGrant)) this.resetTakeOptions();
        this.standbyVoiceGrant = this.restrictedGrant();
        if (!this.standbyVoiceGrant) return;
      }
    } else if (phase !== 'recording' || !this.voiceAllowed() || !this.fullAccess()) return;
    imeStorage.setOrCreate('voicePicker', intent);
  }

  async recordingStyles(): Promise<RecordingStyle[]> {
    if (imeStorage.get<string>('voicePhase') !== 'idle') return this.voice.recordingStyles();
    const grant = this.standbyVoiceGrant;
    const current = (): boolean => !!grant && grant === this.standbyVoiceGrant && this.grantValid(grant) &&
      this.standbyVoiceAllowed() && imeStorage.get<string>('voicePicker') === 'polish';
    if (!current()) return [];
    const catalog = await this.polishPackOptions();
    if (!current()) return [];
    return catalog.packs.filter((row: PolishPackOption) => row.id !== 'builtin.raw')
      .map((row: PolishPackOption): RecordingStyle => ({ id: row.id, name: row.name, revision: row.revision }));
  }

  async stopVoice(intent: string = '', choice: string = '', revision: string = ''): Promise<void> {
    if(!this.voiceAllowed()){this.cancelVoice();return;}
    const phaseNow = imeStorage.get<string>('voicePhase');
    if (phaseNow !== 'recording' && !(phaseNow === 'starting' && this.voiceReleaseRequested)) return;
    const generation = this.generation;
    const voiceGeneration = this.voiceGeneration;
    imeStorage.setOrCreate('voicePicker', '');
    imeStorage.setOrCreate('voicePartial', '');
    imeStorage.setOrCreate('voicePhase', 'processing');
    imeStorage.setOrCreate('voiceWave', new Array<number>(11).fill(0));
    imeStorage.setOrCreate('voiceAudioReady', false);
    imeStorage.setOrCreate('voiceLevel', 0);
    imeStorage.setOrCreate('voiceCaptureEnded', false);
    imeStorage.setOrCreate('voiceSystemListening', false);
    imeStorage.setOrCreate('status', '正在识别');
    try {
      if (intent === 'default' || intent === 'polish' || intent === 'translate') this.voiceIntent = intent;
      const current = (): boolean => generation === this.generation && voiceGeneration === this.voiceGeneration &&
        imeStorage.get<string>('voicePhase') === 'processing' && !this.live && this.voiceAllowed() && this.fullAccess();
      const style = imeStorage.get<string>('voiceStyleId') || '';
      const lang = imeStorage.get<string>('voiceLangId') || '';
      if (style || lang) { this.voiceIntent = style ? 'polish' : 'translate'; choice = style || lang; }
      const result = await this.voice.stop(this.voiceIntent, choice, (source: string, target: string): Promise<string> => {
        const langs = InputSession.ASSISTANT_LANGS;
        const to = langs.indexOf(target);
        if (!current() || to < 0 || this.actorProConfig().translation === false || Array.from(source).length > 1024) return Promise.resolve('');
        const from = this.translationSourceLanguage(source, 'zh');
        if (from === target) return Promise.resolve('');
        const local = this.localTranslateText(source, langs.indexOf(from), to);
        if (local) return Promise.resolve(local);
        const allowed = (): boolean => current() && !this.voiceTranslationIssue(target) &&
          this.actorProConfig().translation_cloud === true;
        return allowed() ? this.translateViaTicket(source, from, target, allowed) : Promise.resolve('');
      }, style ? lang : '', style ? imeStorage.get<string>('voiceStyleRevision') || '' : revision);
      if (generation !== this.generation || voiceGeneration !== this.voiceGeneration) return;
      if (!this.requireFullAccess('语音输入')) {
        this.voiceError('语音输入需要完整访问权限');
        return;
      }
      if(!this.voiceAllowed()){this.cancelVoice();return;}
      if (this.voiceIntent) {
        this.voice.revokeDraft();
        imeStorage.setOrCreate('speechWords', []);
        imeStorage.setOrCreate('speechWordRevision', '');
      }
      const target = this.voiceIntent === 'translate' ? choice : lang;
      const invalidTranslation = !!target && !VoiceClient.validTranslation(result.rawText, target, result.polishedText);
      const fallback = result.tooLong ? '听写内容过长' : invalidTranslation ? '未获得有效译文' :
        result.choiceFailed ? '处理失败' : result.reviewRaw ? '处理超时' : '';
      const text = !fallback && result.polishedText?.trim() ? result.polishedText : result.rawText;
      if (!text?.trim()) { this.voiceError('未识别到文字，请重新录音'); return; }
      imeStorage.setOrCreate('voiceText', text);
      if (!this.canInsertVoice(text)) {
        this.previewVoice();
        if (fallback) imeStorage.setOrCreate('status', fallback + '，仅预览原文，可复制全文');
        return;
      }
      if (!fallback) {
        this.insertVoiceResult('processing');
      } else {
        imeStorage.setOrCreate('voicePhase', 'review');
        imeStorage.setOrCreate('status', fallback + '，请确认原文');
      }
    } catch (error) {
      if (generation === this.generation && voiceGeneration === this.voiceGeneration) {
        this.voiceError('语音提示：' + (error as Error).message);
      }
    }
  }

  private invalidateVoiceTarget(): void {
    this.voice.revokeDraft();
    this.voiceGrant = null;
    if (imeStorage.get<string>('voicePhase') === 'review') this.previewVoice();
  }

  // Plain keyboard insertion only. Never grants selection replacement, undo or
  // semantic evidence to HarmonyImeLivePort. Ordinary editors (already
  // verified, non-password, no live composition) may insert without caret
  // readback, but a known selection must remain preview-only to avoid
  // replacing existing text, even when the recording began without a caret.
  private canInsertVoice(text: string): boolean {
    const grant = this.voiceGrant;
    if (!grant || !this.grantValid(grant) || !this.voiceAllowed() || this.live || this.compatibilityEditor ||
      !text || text.length > 4096 || this.encoding || imeStorage.get<string>('preedit') ||
      imeStorage.get<boolean>('connected') !== true || imeStorage.get<boolean>('commitNeedsConfirmation') ||
      imeStorage.get<boolean>('pendingCommit') || imeStorage.get<boolean>('writeInFlight')) return false;
    if (this.selectionBegin !== this.selectionEnd) return false;
    try {
      const attr = grant.client.getEditorAttributeSync();
      if (attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD ||
        attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD_NUMBER ||
        attr.inputPattern === inputMethodEngine.PATTERN_PASSWORD_SCREEN_LOCK ||
        attr.inputPattern === inputMethodEngine.PATTERN_NEW_PASSWORD) return false;
      if (this.plainBundle && (attr.inputPattern !== inputMethodEngine.PATTERN_TEXT ||
        attr.bundleName !== this.plainBundle)) return false;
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
    this.insertVoiceResult('review');
  }

  private insertVoiceResult(expectedPhase: string): void {
    if (this.voiceWriteConsumed || imeStorage.get<string>('voicePhase') !== expectedPhase) return;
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
      let timer: number = -1;
      try {
        // Both API variants perform a write. Consume before the only dispatch;
        // an exception or negative acknowledgement is not permission to retry.
        this.voiceWriteConsumed = true;
        const deadline = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), 800); });
        ok = await Promise.race([grant.client.insertText(text), deadline]);
      } catch (_) { ok = false; } finally { clearTimeout(timer); }
      if (id !== this.voiceGeneration || grant.generation !== this.generation) return;
      if (ok === true) {
        this.resetVoiceSession(true);
        return;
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
    this.resetVoiceSession(false);
  }

  private resetVoiceSession(inserted: boolean): void {
    const phase = imeStorage.get<string>('voicePhase');
    imeStorage.setOrCreate('voiceCancelArmed', false);
    this.resetTakeOptions();
    imeStorage.setOrCreate('voiceSlide', '');
    imeStorage.setOrCreate('voicePicker', '');
    this.voiceGeneration++;
    this.voiceGrant = null;
    this.voiceCaret = -1;
    this.voiceIntent = '';
    this.voiceStreaming = false;
    this.voiceReleaseRequested = false;
    this.voice.cancel().catch(() => {});
    imeStorage.setOrCreate('voiceHolding', false);
    imeStorage.setOrCreate('voiceFromHold', false);
    imeStorage.setOrCreate('voiceText', '');
    imeStorage.setOrCreate('voicePartial', '');
    imeStorage.setOrCreate('speechSuggestion', '');
    imeStorage.setOrCreate('speechWords', []);
    imeStorage.setOrCreate('speechWordRevision', '');
    imeStorage.setOrCreate('voiceCaptureEnded', false);
    imeStorage.setOrCreate('voiceWave', new Array<number>(11).fill(0));
    imeStorage.setOrCreate('voiceAudioReady', false);
    imeStorage.setOrCreate('voiceSystemListening', false);
    imeStorage.setOrCreate('voiceLevel', 0);
    if (phase !== 'idle') imeStorage.setOrCreate('status', inserted ? '可输入' : '录音已取消');
    // Publish idle last: the floating controls must not see a stale picker or result.
    imeStorage.setOrCreate('voicePhase', 'idle');
  }

  /**
   * Photo input (Android ImeCameraOcrOverlay parity). The IME extension has
   * no UIAbility, so the system camera is launched from ImePhotoCaptureAbility
   * (main-app process); the JPEG lands in the shared data-group sandbox and
   * this session OCRs it with the system CoreVisionKit text recognition
   * service. Result blocks stay editable here; nothing reaches the host
   * editor until the user taps 直接上屏 / 润色后上屏.
   *
   * Task-16 check: the extension cannot present the viewfinder itself
   * (cameraPicker.pick requires a UIAbility), and an implicit system-camera
   * want would still land us in another app task with no in-app result
   * routing back to the host editor. So this startAbility hop stays, but
   * the helper singleton now retreats to background instead of terminating,
   * letting the panel re-appear under the original editor (watchPhotoCapture).
   */
  private photoSequence: number = 0;
  private photoConsumed: boolean = false;
  private photoBlocksData: ImeOcrBlock[] = [];

  private cameraAllowed(): boolean {
    const token = this.context?.applicationInfo.accessTokenId;
    if (!token || !this.client || !this.fullAccess() || !imeStorage.get<boolean>('editorVerified') ||
      imeStorage.get<boolean>('password')) return false;
    try {
      return abilityAccessCtrl.createAtManager().checkAccessTokenSync(token, 'ohos.permission.CAMERA') ===
        abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
    } catch (_) { return false; }
  }

  private discardInlinePhoto?: () => void;

  async acceptInlinePhoto(path: string, discard: () => void): Promise<void> {
    if (this.discardInlinePhoto || imeStorage.get<string>('photoPhase') !== 'preview' || !this.cameraAllowed()) {
      discard();
      return;
    }
    this.discardInlinePhoto = discard;
    try {
      await this.refreshPhotoResult(path);
    } finally {
      const retry = imeStorage.get<string>('photoPhase') === 'blocked' && this.cameraAllowed();
      if (this.discardInlinePhoto === discard && (imeStorage.get<string>('photoPhase') !== 'result' || !this.cameraAllowed())) {
        this.closeInlineCamera();
        if (retry) imeStorage.setOrCreate('photoPhase', 'retake');
      }
    }
  }

  private pendingPhotoDirectory: number = -1;

  closeInlineCamera(): void {
    if (this.pendingPhotoDirectory === this.photoSequence) {
      this.pendingPhotoDirectory = -1;
      this.photoSequence++;
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoPhase', 'idle');
      imeStorage.setOrCreate('photoStatus', '已取消拍照');
    }
    const discard = this.discardInlinePhoto;
    if (!discard && imeStorage.get<string>('photoPhase') !== 'preview') return;
    this.discardInlinePhoto = undefined;
    this.photoSequence++;
    imeStorage.setOrCreate('photoBusy', false);
    this.clearPhotoResult();
    if (discard) discard();
    imeStorage.setOrCreate('photoPhase', 'idle');
  }

  private pendingPhotoPanel: number = -1;

  photoPanelMounted(): void {
    const requested = this.pendingPhotoPanel === this.generation;
    this.pendingPhotoPanel = -1;
    if (requested) this.openPhotoCapture();
    else this.refreshPhotoResult();
  }

  async openPhotoCapture(systemCamera: boolean = false, awaitPanel: boolean = false): Promise<void> {
    if (this.computerTarget) return;
    if (awaitPanel) {
      this.pendingPhotoPanel = this.generation;
      return;
    }
    const context = this.context;
    if (!context) { imeStorage.setOrCreate('photoStatus', '输入法会话未就绪，请重新聚焦输入框'); return; }
    if (!this.requireFullAccess('拍照输入')) return;
    // HM-Q8: never launch a second camera while one is already pending.
    if (imeStorage.get<boolean>('photoBusy') || imeStorage.get<string>('photoPhase') === 'capturing') return;
    this.closeInlineCamera();
    if (!systemCamera && this.cameraAllowed()) {
      this.photoSequence++;
      imeStorage.setOrCreate('photoPath', '');
      imeStorage.setOrCreate('photoBlocks', [] as string[]);
      imeStorage.setOrCreate('photoRegions', []);
      imeStorage.setOrCreate('photoImageSize', []);
      imeStorage.setOrCreate('photoSelected', [] as number[]);
      imeStorage.setOrCreate('photoPolished', '');
      this.photoBlocksData = [];
      imeStorage.setOrCreate('photoPhase', 'preview');
      return;
    }
    const launchGrant = this.restrictedGrant();
    const sequence: number = ++this.photoSequence;
    imeStorage.setOrCreate('photoPhase', 'capturing');
    imeStorage.setOrCreate('photoBusy', true);
    imeStorage.setOrCreate('photoStatus', '正在打开系统相机…');
    this.pendingPhotoDirectory = sequence;
    let dir: string = '';
    try {
      dir = await imeGroupDir(context);
    } catch (error) {
      if (sequence !== this.photoSequence) return;
      const detail: string = photoErrorDetail(error);
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '无法定位拍照共享目录：' + detail);
      return;
    } finally {
      if (this.pendingPhotoDirectory === sequence) this.pendingPhotoDirectory = -1;
    }
    if (sequence !== this.photoSequence) return;
    if (!launchGrant || !this.grantValid(launchGrant) || context !== this.context ||
      imeStorage.get<boolean>('editorVerified') !== true || imeStorage.get<boolean>('password')) {
      imeStorage.setOrCreate('photoPhase', 'idle');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '输入框或权限已变化，请重新确认后拍照');
      return;
    }
    // Clear the previous result and drop the capture marker BEFORE launching
    // the ability (HM-Q8): the ability deletes the marker as soon as its
    // pick resolves, so creating it after startAbility raced that deletion
    // and could make a completed capture look forever pending. Clearing
    // photoPath/photoBlocks here also stops refreshPhotoResult from
    // resurrecting the previous shot if this launch fails or is cancelled.
    imeStorage.setOrCreate('photoPath', '');
    imeStorage.setOrCreate('photoBlocks', [] as string[]);
    imeStorage.setOrCreate('photoRegions', []);
    imeStorage.setOrCreate('photoImageSize', []);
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
    this.photoConsumed = false;
    imeStorage.setOrCreate('photoBusy', false);
    imeStorage.setOrCreate('photoStatus', '拍照中…拍完返回输入框后将自动识别');
    this.watchPhotoCapture(dir);
  }

  /** Called when the photo panel (re)appears: ingest a fresh capture. */
  async refreshPhotoResult(inlinePath: string = ''): Promise<void> {
    if (!inlinePath && this.photoConsumed) return;
    const preview = imeStorage.get<string>('photoPhase') === 'preview';
    if (preview !== !!inlinePath || (preview && !this.cameraAllowed())) return;
    const context = this.context;
    if (!context) return;
    const generation = this.generation;
    const mode = this.modeEpoch;
    const client = this.client;
    const current = (): boolean => generation === this.generation && mode === this.modeEpoch &&
      context === this.context && !!client && client === this.client && this.fullAccess() &&
      imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password');
    if (imeStorage.get<boolean>('photoBusy') || !current()) return;
    if (inlinePath) {
      await this.recognizeCapture(inlinePath, ++this.photoSequence, () => current() && this.cameraAllowed());
      return;
    }
    const observed = this.photoSequence;
    let dir: string = '';
    try {
      dir = await imeGroupDir(context);
    } catch (error) {
      if (observed !== this.photoSequence || !current()) return;
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoBusy', false);
      imeStorage.setOrCreate('photoStatus', '无法定位拍照共享目录：' + photoErrorDetail(error));
      return;
    }
    if (observed !== this.photoSequence || !current()) return;
    // Panel appearance can race the launch or watcher. A pending marker also
    // protects the zero-byte placeholder, not just a partly written JPEG.
    try { fileIo.statSync(photoMarkerPath(dir)); return; } catch (_) {}
    const statusPath: string = photoStatusPath(dir);
    let sharedStatus: string = '';
    try { sharedStatus = (fileIo.readTextSync(statusPath) || '').trim(); } catch (_) { sharedStatus = ''; }
    const path: string = (dir.endsWith('/') ? dir : dir + '/') + 'ime-photo.jpg';
    const sequence: number = ++this.photoSequence;
    let size: number = 0;
    try { size = fileIo.statSync(path).size; } catch (error) {
      if ((error as BusinessError).code === 13900002) size = -1;
    }
    const known: string = imeStorage.get<string>('photoPath') || '';
    if (sharedStatus) {
      // A failed cleanup may leave an old or partial JPEG. Keep the failure
      // marker across retries until the next capture clears both artifacts.
      if (size === -1) { try { fileIo.unlinkSync(statusPath); } catch (_) {} }
      const cancelled: boolean = sharedStatus.indexOf('取消') >= 0;
      imeStorage.setOrCreate('photoPhase', cancelled ? 'idle' : 'blocked');
      imeStorage.setOrCreate('photoStatus', sharedStatus);
      return;
    }
    if (size <= 0) {
      if (imeStorage.get<string>('photoPhase') === 'capturing') {
        imeStorage.setOrCreate('photoPhase', 'idle');
        imeStorage.setOrCreate('photoStatus', '尚未拍照：点击“拍照”打开系统相机');
      }
      return;
    }
    if (known === path && (imeStorage.get<string[]>('photoBlocks') || []).length > 0) return;
    await this.recognizeCapture(path, sequence, current);
  }

  private clearPhotoResult(): void {
    imeStorage.setOrCreate('photoPath', '');
    imeStorage.setOrCreate('photoBlocks', [] as string[]);
    imeStorage.setOrCreate('photoRegions', []);
    imeStorage.setOrCreate('photoImageSize', []);
    imeStorage.setOrCreate('photoSelected', [] as number[]);
    imeStorage.setOrCreate('photoPolished', '');
    this.photoBlocksData = [];
  }

  private async recognizeCapture(path: string, sequence: number, current: () => boolean): Promise<void> {
    this.clearPhotoResult();
    imeStorage.setOrCreate('photoBusy', true);
    imeStorage.setOrCreate('photoPhase', 'recognizing');
    imeStorage.setOrCreate('photoStatus', '正在识别照片文字…');
    imeStorage.setOrCreate('photoPath', path);
    try {
      const readiness = await imeOcrReadiness();
      if (sequence !== this.photoSequence || !current()) return;
      if (!readiness.ready) {
        imeStorage.setOrCreate('photoPhase', 'blocked');
        imeStorage.setOrCreate('photoStatus', readiness.message);
        return;
      }
      const ocr = await recognizePhotoFileDetailed(path);
      if (sequence !== this.photoSequence || !current()) return;
      const blocks: ImeOcrBlock[] = ocr.blocks;
      this.photoBlocksData = blocks;
      imeStorage.setOrCreate('photoResultId', sequence);
      imeStorage.setOrCreate('photoBlocks', blocks.map((block: ImeOcrBlock) => block.text));
      // cam53: publish normalized 0..1 bounds (same aspect as the file) so
      // PhotoInputPanel can draw tap-to-toggle boxes over the photo preview.
      imeStorage.setOrCreate('photoRegions', ocr.regions);
      imeStorage.setOrCreate('photoImageSize', [ocr.width, ocr.height]);
      imeStorage.setOrCreate('photoSelected', blocks.map((_block: ImeOcrBlock, index: number): number => index));
      imeStorage.setOrCreate('photoPolished', '');
      imeStorage.setOrCreate('photoPhase', blocks.length > 0 ? 'result' : 'blocked');
      imeStorage.setOrCreate('photoStatus', blocks.length > 0 ?
        `识别到 ${blocks.length} 行文字，拖框多选，点文字可选取或取消` : '照片里没有识别到文字，可重拍或更换角度');
    } catch (error) {
      if (sequence !== this.photoSequence || !current()) return;
      const detail: string = error instanceof Error ? error.message : String(error);
      imeStorage.setOrCreate('photoPhase', 'blocked');
      imeStorage.setOrCreate('photoStatus', '识别失败：' + detail);
    } finally {
      if (sequence === this.photoSequence) {
        if (!current()) {
          this.clearPhotoResult();
          imeStorage.setOrCreate('photoPhase', 'idle');
          imeStorage.setOrCreate('photoStatus', '输入框已切换或失效，文字未写入；请重新聚焦输入框后重新拍照输入');
        }
        imeStorage.setOrCreate('photoBusy', false);
      }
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
      // The camera can finish before the IME reattaches. Do not consume the
      // only watcher tick while refreshPhotoResult would immediately return.
      if (!pending && this.context && this.client && this.fullAccess() &&
        imeStorage.get<boolean>('editorVerified') === true && !imeStorage.get<boolean>('password') &&
        !imeStorage.get<boolean>('photoBusy')) {
        void this.refreshPhotoResult();
        return;
      }
      if (ticks >= 180) {
        imeStorage.setOrCreate('photoPhase', 'idle');
        imeStorage.setOrCreate('photoStatus', '等待拍照超时（输入框可能已切换）；请重新聚焦输入框后重新拍照');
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

  photoToggleBlock(index: number, resultId: number): void {
    this.photoAddBlocks([index], resultId);
  }

  photoAddBlocks(indices: number[], resultId: number): void {
    if (resultId !== this.photoSequence || imeStorage.get<boolean>('photoBusy')) return;
    const selected = togglePhotoHits(imeStorage.get<number[]>('photoSelected') || [], indices, this.photoBlockTexts().length);
    if (!selected) return;
    imeStorage.setOrCreate('photoSelected', selected);
    imeStorage.setOrCreate('photoPolished', '');
  }

  photoSelectAll(resultId: number): void {
    if (resultId !== this.photoSequence || imeStorage.get<boolean>('photoBusy')) return;
    this.photoAddBlocks(this.photoBlockTexts().map((_text: string, index: number): number => index), resultId);
  }

  photoSelectedText(): string {
    return selectedPhotoText(this.photoBlockTexts(), imeStorage.get<number[]>('photoSelected') || []);
  }

  /** Polish the selected OCR text locally (same lane as the AI panel). */
  photoPolish(): void {
    if (imeStorage.get<boolean>('photoBusy')) return;
    const source: string = this.photoSelectedText();
    if (!source) { imeStorage.setOrCreate('photoStatus', '请先勾选要润色的行'); return; }
    const polished: string = this.localPolishText(source);
    imeStorage.setOrCreate('photoPolished', polished || source);
    imeStorage.setOrCreate('photoStatus', polished ? '已润色（本地），点“润色后上屏”写入' : '原文已规整，点“润色后上屏”写入');
  }

  private photoWritable(): boolean {
    return this.voiceAllowed() && this.canWriteInk() && !imeStorage.get<string>('preedit') &&
      !imeStorage.get<boolean>('writeInFlight') &&
      imeStorage.get<string>('photoPhase') === 'result';
  }

  photoCommit(polished: boolean, current: () => boolean, close: () => void, resultId: number): void {
    if (resultId !== this.photoSequence || !current() || imeStorage.get<boolean>('photoBusy')) return;
    const text: string = polished ?
      (imeStorage.get<string>('photoPolished') || this.photoSelectedText()) : this.photoSelectedText();
    if (!text) { imeStorage.setOrCreate('photoStatus', '没有可上屏的文字，请先勾选行'); return; }
    const grant = this.restrictedGrant();
    if (!grant || !this.photoWritable() || this.pendingEdits > 0 || !this.reserveEdit()) {
      imeStorage.setOrCreate('photoStatus', '请确认普通输入框、完全访问权限，并先完成当前输入');
      return;
    }
    const sequence = this.photoSequence;
    imeStorage.setOrCreate('photoBusy', true);
    imeStorage.setOrCreate('photoStatus', '正在上屏…');
    // OCR is an insertion, never a replacement of a separate assistant draft.
    this.queue = this.queue.then(async (): Promise<void> => {
      if (sequence !== this.photoSequence) return;
      if (!current() || !this.grantValid(grant) || !this.photoWritable()) {
        imeStorage.setOrCreate('photoStatus', '输入状态已变化，未写入');
        return;
      }
      let timer: number = -1;
      let ok = false;
      try {
        const deadline = new Promise<boolean>((resolve) => { timer = setTimeout(() => resolve(false), 800); });
        ok = await Promise.race([grant.client.insertText(text), deadline]);
      } catch (_) { ok = false; } finally { clearTimeout(timer); }
      if (sequence !== this.photoSequence) return;
      if (ok !== true || !this.grantValid(grant)) {
        imeStorage.setOrCreate('photoStatus', '未确认上屏，请核对原输入框，不会自动重试');
        return;
      }
      this.photoConsumed = true;
      this.clearPhotoResult();
      imeStorage.setOrCreate('photoStatus', '已上屏');
      imeStorage.setOrCreate('photoPhase', 'idle');
      if (current()) close();
    }).catch(() => {
      if (sequence === this.photoSequence) imeStorage.setOrCreate('photoStatus', '未确认上屏，请核对输入框');
    }).finally(() => {
      this.pendingEdits--;
      if (sequence === this.photoSequence) imeStorage.setOrCreate('photoBusy', false);
    });
  }

  /** One-tap 润色后上屏: polish the current selection (if not polished yet)
   *  and commit in the same tap, so the button never needs a second tap
   *  just to reveal the polished text first. */
  photoPolishCommit(current: () => boolean, close: () => void, resultId: number): void {
    if (resultId !== this.photoSequence || !current() || imeStorage.get<boolean>('photoBusy')) return;
    if (!(imeStorage.get<string>('photoPolished') || '')) this.photoPolish();
    this.photoCommit(true, current, close, resultId);
  }

  hide(): void {
    this.cancelFrontend();
    this.cancelVoice();
    this.keyboard?.hide().catch(() => {});
  }

  settings(voice: boolean = false): void {
    this.cancelVoice();
    if (!this.requireFullAccess('应用设置')) return;
    this.context?.startAbility({ bundleName: 'openless.hm.com', abilityName: 'EntryAbility',
      parameters: { route: voice ? 'settings-models' : 'settings-keyboard' } })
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

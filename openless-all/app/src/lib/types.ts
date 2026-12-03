// TypeScript mirror of openless-core/src/shared_types.rs (camelCase except lowercase PolishMode).

import type {
  AndroidAccessibilityStatus,
  AndroidInsertStrategy,
  AndroidOverlayActivationMode,
  AndroidOverlayCancelSwipeDirection,
  AndroidOverlayGestureAction,
  AndroidOverlayGestureActions,
  AndroidOverlayLeftSwipeAction,
  AndroidOverlayStatus,
  AndroidOverlayTrigger,
} from '../../../android/frontend/lib/androidTypes';

export type {
  AndroidAccessibilityStatus,
  AndroidInsertStrategy,
  AndroidOverlayActivationMode,
  AndroidOverlayCancelSwipeDirection,
  AndroidOverlayGestureAction,
  AndroidOverlayGestureActions,
  AndroidOverlayLeftSwipeAction,
  AndroidOverlayStatus,
  AndroidOverlayTrigger,
};

export type PolishMode = 'raw' | 'light' | 'structured' | 'formal';

/** Recognition pipeline mode: two-stage ASR+LLM, single-step multimodal, or deepseek. */
export type PipelineMode = 'traditional' | 'multimodal' | 'deepseek';

export type InsertStatus = 'inserted' | 'pasteSent' | 'copiedFallback' | 'failed' | 'notRequested';

export type HistorySource =
  'voice' | 'qa' | 'quick_note' | 'selection_polish' | 'selection_voice_edit' | 'voice_edit';

export interface ActivityDay {
  date: string;
  count: number;
  chars?: number;
  durationMs?: number;
}

export type HistoryReferenceKind = 'text' | 'link' | 'image' | 'file' | 'directory';

export interface HistoryReference {
  sequence: number;
  kind: HistoryReferenceKind;
  imageIndex?: number | null;
  name?: string | null;
  text?: string | null;
  url?: string | null;
  /** Safe single-segment archived filename inside OpenLess when still stored locally. */
  storedFile?: string | null;
  /** Token embedded in `finalText` (e.g. `file:///.../copy1.png`) so UI renders numbered image labels. */
  renderedToken?: string | null;
  sizeBytes?: number | null;
}

export interface DictationSession {
  id: string;
  createdAt: string;
  source?: HistorySource;
  rawTranscript: string;
  /** Pre-correction ASR transcript; null when identical to rawTranscript. */
  asrTranscript: string | null;
  finalText: string;
  mode: PolishMode;
  stylePackId: string | null;
  translationActive: boolean;
  polishSource: string | null;
  appBundleId: string | null;
  appName: string | null;
  insertStatus: InsertStatus;
  errorCode: string | null;
  durationMs: number | null;
  dictionaryEntryCount: number | null;
  hasAudioRecording: boolean | null;
  asrProvider: string | null;
  asrModel: string | null;
  llmProvider: string | null;
  llmModel: string | null;
  pipelineMode?: string | null;
  asrMs: number | null;
  polishMs: number | null;
  references?: HistoryReference[];
}

export interface DictionaryEntry {
  id: string;
  phrase: string;
  note: string | null;
  enabled: boolean;
  hits: number;
  createdAt: string;
}

export type RuleSource = 'manual' | 'learned';

export interface CorrectionRule {
  id: string;
  pattern: string;
  replacement: string;
  enabled: boolean;
  createdAt: string;
  source: RuleSource;
}

/** Result of a cursor-context read probe. */
export interface HostDocumentReadResult {
  status: 'ok' | 'blocked' | 'unsupported' | 'unavailable' | 'timeout';
  reason: string | null;
  window: { text: string; cursor: number } | null;
  appName: string | null;
  bundleId: string | null;
  elapsedMs: number;
}

export interface PendingCorrection {
  observationId?: number;
  expiresAtMs: number;
  id: string;
  pattern: string;
  replacement: string;
}

export type InsertFallbackReason = 'partialStream' | 'insertFailed';

/** Content of the insert-failure fallback card. `text` is always the full text, even if only part landed on screen. */
export interface InsertFallbackCardPayload {
  text: string;
  reason: InsertFallbackReason;
  /** Presentation generation; size reports must carry it verbatim so the backend can drop stale IPC from older cards. */
  presentationId: number;
}

export interface VocabPreset {
  id: string;
  name: string;
  phrases: string[];
}

export interface VocabPresetStore {
  custom: VocabPreset[];
  overrides: VocabPreset[];
  disabledBuiltinPresetIds: string[];
}

export type HotkeyTrigger =
  | 'rightOption'
  | 'leftOption'
  | 'rightControl'
  | 'leftControl'
  | 'rightCommand'
  | 'leftCommand'
  | 'leftShift'
  | 'rightShift'
  | 'fn'
  | 'rightAlt'
  | 'mediaPlayPause'
  | 'custom';

export type HotkeyMode = 'toggle' | 'hold' | 'doubleClick' | 'auto';

export interface HotkeyKey {
  code: string;
}

export interface HotkeyBinding {
  trigger: HotkeyTrigger;
  mode: HotkeyMode;
  keys?: HotkeyKey[] | null;
}

export type HotkeyAdapterKind = 'macEventTap' | 'windowsLowLevel' | 'fcitx5' | 'unavailable';

export interface HotkeyCapability {
  adapter: HotkeyAdapterKind;
  availableTriggers: HotkeyTrigger[];
  requiresAccessibilityPermission: boolean;
  supportsModifierOnlyTrigger: boolean;
  supportsSideSpecificModifiers: boolean;
  explicitFallbackAvailable: boolean;
  statusHint: string | null;
}

export interface HotkeyInstallError {
  code: string;
  message: string;
}

export type HotkeyStatusState = 'starting' | 'installed' | 'failed';

export interface HotkeyStatus {
  adapter: HotkeyAdapterKind;
  state: HotkeyStatusState;
  message: string | null;
  lastError: HotkeyInstallError | null;
}

export interface ShortcutBinding {
  primary: string;
  modifiers: string[];
}

export interface StylePackHotkey {
  packId: string;
  binding: ShortcutBinding;
}

export type QaHotkeyBinding = ShortcutBinding;

export type ComboBinding = ShortcutBinding;

export type CodingAgentProviderId = 'claude-code-cli' | 'opencode-cli' | 'codex-cli' | 'dsh-cli';
export type CodingAgentPermissionMode = 'plan' | 'default' | 'acceptEdits' | 'bypassPermissions';

/** Shortcut used for simulated paste on Windows/Linux. */
export type PasteShortcut = 'ctrlV' | 'ctrlShiftV' | 'shiftInsert';

export type WindowsInsertionMode = 'tsf' | 'sendInput' | 'paste';

export type WindowsSendInputNewlineMode = 'enter' | 'shiftEnter' | 'crlf';

export type MacosNewlineMode = 'auto' | 'shiftReturn' | 'lineFeed' | 'return';

export type WindowsImeInstallState =
  'installed' | 'notInstalled' | 'registrationBroken' | 'notWindows';

export interface WindowsImeStatus {
  state: WindowsImeInstallState;
  usingTsfBackend: boolean;
  message: string;
  dllPath: string | null;
}

export type UpdateChannel = 'stable' | 'beta';

export type ThemeMode = 'system' | 'light' | 'dark';

export type SelectionPolishOutputMode = 'directReplace' | 'previewConfirm';

export type SelectionVoiceIntentMode = 'prompt' | 'auto' | 'manual' | 'heuristic';
export type SelectionVoiceManualIntent = 'question' | 'edit' | 'compose';
/** Preferred EditPlan serialization when parsing selection-voice model output. */
export type EditPlanFormat = 'xml' | 'json';

export interface CustomStylePrompts {
  raw: string;
  light: string;
  structured: string;
  formal: string;
}

export interface StyleSystemPrompts {
  raw: string;
  light: string;
  structured: string;
  formal: string;
}

export type StylePackKind = 'builtin' | 'imported';

export interface StylePackExample {
  title?: string | null;
  input: string;
  output: string;
}

export type AppCategory = string;

export interface CatalogCategory {
  id: AppCategory;
  name: string;
  labels?: Record<string, string>;
  promptGuidance?: string;
}

export interface CatalogClient {
  id: string;
  name: string;
  role: string;
  category: AppCategory;
  platforms: string[];
  canonicalClientId?: string | null;
  promptGuidance?: string;
  identifiers: {
    macosBundleIds: string[];
    macosBundlePrefixes?: string[];
    windowsExecutableStems: string[];
    installedWebAppNames: string[];
  };
}

export interface InputAppCatalog {
  schemaVersion: number;
  reviewedAt: string;
  categories: CatalogCategory[];
  clients: CatalogClient[];
}

export interface AppStyleEntry {
  app: { id: string; name: string };
  memberId: string;
  category: AppCategory | null;
  seen: boolean;
  stylePackId: string | null;
}

export interface AppStyleRouting {
  catalog: InputAppCatalog;
  memberships: Record<string, AppCategory | null>;
  categories: Partial<Record<AppCategory, string>>;
  apps: AppStyleEntry[];
}

export type AppStyleAssignment =
  | { target: 'category'; category: AppCategory; stylePackId: string | null }
  | { target: 'app'; appId: string; stylePackId: string | null }
  | { target: 'membership'; memberId: string; category: AppCategory | null };

export interface StylePack {
  id: string;
  name: string;
  description: string;
  author?: string | null;
  version: string;
  kind: StylePackKind;
  baseMode: PolishMode;
  selectionPrompt: string;
  voiceEditPrompt: string;
  prompt: string;
  examples: StylePackExample[];
  tags: string[];
  iconPath?: string | null;
  createdAt?: string | null;
  updatedAt?: string | null;
  enabled: boolean;
  active: boolean;
  recommendedModel?: string | null;
  compatibleAppVersion?: string | null;
  originPackId?: string | null;
  originAuthorLogin?: string | null;
}

export interface StylePackRuntimeDiagnostics {
  packId: string;
  packName: string;
  packPrompt: string;
  packPromptChars: number;
  contextPremise: string;
  contextPremiseChars: number;
  hotwordBlock: string;
  hotwordBlockChars: number;
  historyInstruction: string;
  historyInstructionChars: number;
  singleTurnPrompt: string;
  singleTurnPromptChars: number;
  multiTurnPrompt: string;
  multiTurnPromptChars: number;
  workingLanguages: string[];
  hotwords: string[];
  contextWindowMinutes: number;
  includesContextPremise: boolean;
  includesHotwordBlock: boolean;
  includesHistoryInstruction: boolean;
  previewOmitsFrontApp: boolean;
}

export type AudioDspStage =
  | 'acousticEchoCancellation'
  | 'noiseReduction'
  | 'dereverb'
  | 'equalizer'
  | 'amplifier'
  | 'agc'
  | 'vad';
export interface AudioDspConfig {
  aecMode: 'off' | 'light' | 'model';
  androidAecEnabled?: boolean;
  androidNoiseSuppressionEnabled?: boolean;
  androidAgcEnabled?: boolean;
  noiseReduction: 'off' | 'rnnoise' | 'purevox' | 'spectral';
  noiseStrength: number;
  gainDb: number;
  agcEnabled: boolean;
  agcTarget: number;
  agcAttack: number;
  agcDecay: number;
  vadEnabled: boolean;
  vadThresholdDb: number;
  dereverbLevel: number;
  equalizerEnabled: boolean;
  equalizerPreampDb: number;
  equalizerBandsDb: number[];
  processingOrder: AudioDspStage[];
}

export interface UserPreferences {
  hotkey: HotkeyBinding;
  dictationHotkey: ShortcutBinding;
  defaultMode: PolishMode;
  enabledModes: PolishMode[];
  activeStylePackId: string;
  styleSystemPrompts: StyleSystemPrompts;
  customStylePrompts: CustomStylePrompts;
  launchAtLogin: boolean;
  showCapsule: boolean;
  capsuleStyle: CapsuleStyle;
  capsuleDisplayMode: 'cursorScreen' | 'primaryScreen' | 'foregroundWindowScreen' | 'allScreens';
  capsuleDisplayModeV2?: UserPreferences['capsuleDisplayMode'];
  capsuleTranscriptEnabled: boolean;
  capsuleTranscriptFontSize: number;
  muteDuringRecording: boolean;
  stableTranscriptionEnabled: boolean;
  lowLatencyDictationEnabled: boolean;
  audioEnhancementEnabled: boolean;
  echoCancellationEnabled: boolean;
  audioDsp?: AudioDspConfig;
  voiceActivationEnabled: boolean;
  voiceActivationHotkeyLinked: boolean;
  voiceActivationWakeEnabled: boolean;
  voiceActivationFinishEnabled: boolean;
  voiceActivationWakePhrase: string;
  voiceActivationFinishPhrase: string;
  voiceActivationTimeoutEnabled: boolean;
  voiceActivationTimeoutSeconds: number;
  audioCueOnRecord: boolean;
  silenceAutoStopEnabled: boolean;
  silenceAutoStopSeconds: number;
  microphoneDeviceName: string;
  activeAsrProvider: string;
  activeLlmProvider: string;
  pipelineMode: PipelineMode;
  multimodalPipelineEnabled: boolean;
  activeOmniProvider: string;
  llmThinkingEnabled: boolean;
  useSystemProxy: boolean;
  restoreClipboardAfterPaste: boolean;
  pasteShortcut: PasteShortcut;
  allowNonTsfInsertionFallback: boolean;
  windowsInsertionMode: WindowsInsertionMode;
  windowsSendInputNewlineMode: WindowsSendInputNewlineMode;
  macosNewlineMode: MacosNewlineMode;
  windowsSendInputInsertionOnly: boolean;
  windowsShowOpenlessInKeyboardList: boolean;
  workingLanguages: string[];
  translationTargetLanguage: string;
  /** Absent means untouched/default 1; an explicit 1 must remain persisted and synced. */
  translationShiftTapCount?: number;
  chineseScriptPreference: 'auto' | 'simplified' | 'traditional';
  outputLanguagePreference: 'auto' | 'zhCn' | 'zhTw' | 'en' | 'ja' | 'ko';
  qaHotkey: QaHotkeyBinding | null;
  qaCompanionKey: string;
  dictationReferencesEnabled?: boolean;
  qaShortcutBehavior?: QaShortcutBehavior;
  quickNoteHotkey: ShortcutBinding | null;
  selectionPolishHotkey: ShortcutBinding | null;
  selectionPolishStylePackId: string;
  selectionPolishOutputMode: SelectionPolishOutputMode;
  selectionVoiceEnabled: boolean;
  voiceEditEnabled: boolean;
  selectionVoiceIntentMode: SelectionVoiceIntentMode;
  selectionVoiceManualIntent: SelectionVoiceManualIntent;
  selectionVoiceEditKeywords: string[];
  selectionVoiceEditPlanFormat: EditPlanFormat;
  selectionVoiceEditSystemPrompt: string;
  qaSaveHistory: boolean;
  customComboHotkey: ComboBinding | null;
  translationHotkey: ShortcutBinding;
  skipAutoStyleHotkey: ShortcutBinding;
  skipAutoStylePickerEnabled: boolean;
  switchStyleHotkey: ShortcutBinding | null;
  openAppHotkey: ShortcutBinding | null;
  stylePackHotkeys: StylePackHotkey[];
  testingFeaturesEnabled: boolean;
  codingAgentEnabled: boolean;
  codingAgentProvider: CodingAgentProviderId;
  /** Agent model override (format varies by CLI backend; null uses backend default). */
  codingAgentModel: string | null;
  codingAgentPermissionMode: CodingAgentPermissionMode;
  codingAgentWorkdir: string | null;
  codingAgentExe: string | null;
  codingAgentVoiceHotkey: ShortcutBinding | null;
  codingAgentPanelHotkey: ShortcutBinding | null;
  codingAgentQuickHotkey: ShortcutBinding | null;
  localAsrActiveModel: string;
  localWhisperActiveModel: string;
  localAsrMirror: string;
  /** Local ASR engine keep-loaded TTL in seconds (0 = unload immediately, 86400 = keep loaded). */
  localAsrKeepLoadedSecs: number;
  foundryLocalAsrModel: string;
  foundryLocalRuntimeSource: string;
  foundryLocalAsrLanguageHint: string;
  foundryLocalAsrKeepLoadedSecs: number;
  sherpaOnnxModel: string;
  sherpaOnnxLanguageHint: string;
  sherpaOnnxKeepLoadedSecs: number;
  localAsrFallbackEnabled: boolean;
  /** History retention days. 0 = no time-based cleanup (the 200-entry cap still applies). Default 7. */
  historyRetentionDays: number;
  /** Conversation-aware polish context window (minutes). 0 = off. Default 5. See PR-A. */
  polishContextWindowMinutes: number;
  polishSkipMaxChars: number;
  polishStrategyEnabled: boolean;
  /** Rhai source evaluated by Core after corrected ASR and before polish. */
  polishStrategyScript: string;
  startMinimized: boolean;
  themeMode: ThemeMode;
  updateChannel: UpdateChannel;
  updateChannelExplicit?: boolean;
  streamingInsert: boolean;
  streamingInsertDefaultMigrated: boolean;
  streamingInsertSaveClipboard: boolean;
  windowsCompositionInput: boolean;
  macosCompositionInput: boolean;
  /** Send cursor-local document text as LLM polish context (hard-blocked in sensitive fields). */
  cursorContextEnabled: boolean;
  vocabularyLearningEnabled: boolean;
  expressionLearningEnabled: boolean;
  vocabularyLearningSettings: {
    observationSeconds: number;
    suggestionSeconds: number;
    maxPhraseChars: number;
    suggestionPosition: 'nearInput' | 'bottomRight';
  };
  showOverviewActivityHeatmap: boolean;
  stackedRowLayout: boolean;
  conservativeLayout: boolean;
  autoUpdateCheck: boolean;
  historyMaxEntries: number | null;
  recordAudioForDebug: boolean;
  debugArchiveProcessed: boolean;
  debugArchiveRaw: boolean;
  audioRecordingMaxEntries: number | null;
  quickNoteExportDirectory: string;
  marketplaceBaseUrl: string;
  marketplaceDevLogin: string;
  remoteInputEnabled: boolean;
  remoteInputPort: number;
  remoteInputPin: string;
  remoteInputDefaultMode: 'toggle' | 'hold';
  androidInsertStrategy: AndroidInsertStrategy;
  androidOverlayTrigger: AndroidOverlayTrigger;
  androidOverlayActivationMode: AndroidOverlayActivationMode;
  androidOverlayLeftSwipeAction: AndroidOverlayLeftSwipeAction;
  androidOverlayCancelSwipeDirection: AndroidOverlayCancelSwipeDirection;
  androidOverlayGestureActions: AndroidOverlayGestureActions;
  androidOverlaySizeDp: number;
  splashSeenVersion?: string;
  /** Self-hosted encrypted-sync server origin, overriding the built-in default. Empty/undefined = use the default. */
  syncCustomServerOrigin?: string | null;
}

export interface MarketplaceListItem {
  id: string;
  slug: string;
  name: string;
  description: string;
  authorLogin: string;
  version: string;
  baseMode: PolishMode;
  tags: string[];
  likeCount: number;
  downloadCount: number;
  publishedAt: string;
  updatedAt: string;
  /** Derivation: null = original; non-null = derived from originPackId, UI shows "derived from @originAuthorLogin". */
  originPackId?: string | null;
  originAuthorLogin?: string | null;
}

export interface MarketplaceDetail extends MarketplaceListItem {
  prompt: string;
  state: 'pending' | 'approved' | 'rejected';
}

export interface MarketplaceMyPackItem extends MarketplaceListItem {
  state: 'pending' | 'approved' | 'rejected' | 'withdrawn' | 'superseded' | string;
}

export interface MicrophoneDevice {
  name: string;
  isDefault: boolean;
}

/** Payload delivered by Rust via the `qa:state` event. */
export type QaStateKind =
  | 'activity'
  | 'idle'
  | 'recording'
  | 'loading'
  | 'thinking'
  | 'answer_delta'
  | 'answer'
  | 'awaiting_approval'
  | 'cancelled'
  | 'error';

export interface QaChatMessage {
  role: 'user' | 'assistant';
  content: string;
  selectionText?: string;
}

export interface QaActivity {
  kind: 'thinking' | 'searching_web' | 'reading_web' | 'using_tool';
  toolName?: string;
}

export type QaShortcutBehavior = 'record' | 'open' | 'draft';

export interface QaStatePayload {
  panelOpen?: boolean;
  activity?: QaActivity;
  kind: QaStateKind;
  /** Backend session token; the frontend uses it to drop stale late-turn events after close/reopen. */
  sessionId?: string;
  /** Backend-authoritative multi-turn history so far (alternating user → assistant). answer events carry the full version. */
  messages?: QaChatMessage[];
  selectionPreview?: string | null;
  error?: string;
  /** Increment string of the current frame attached to answer_delta events. */
  chunk?: string;
  editApplyAvailable?: boolean;
  editRevertAvailable?: boolean;
  editInstructionMode?: boolean;
  approvalToken?: string;
}

/** Less Computer voice agent overlay events (`less-computer:event`), discriminated by `kind`. */
export type LessComputerEvent =
  (
    | {
        kind: 'voice_state';
        sessionId: string;
        phase: 'starting' | 'recording' | 'transcribing' | 'idle';
        level: number;
        elapsedMs: number;
        mode?: LessComputerVoiceMode;
        transcript?: string;
        outcome?: LessComputerVoiceOutcome;
      }
    /** One user bubble (voice command transcript). fresh=true means a new session (history cleared); otherwise appended as a follow-up turn. */
    | { kind: 'user'; text: string; fresh?: boolean }
    /** Agent started, entering the running state. */
    | { kind: 'started' }
    /** Streaming reply delta (from CodingAgentEvent::Delta). */
    | { kind: 'delta'; text: string }
    /** Tool call hint (from CodingAgentEvent::ToolUse, e.g. "Bash"). */
    | { kind: 'tool'; name: string }
    /** Session context compacted (from CodingAgentEvent::Compaction); an inline hint is embedded at the matching point in the output stream. */
    | { kind: 'compaction' }
    /** Inline approval card: a high-risk action was blocked by the guardrail, waiting for Approve / Deny. */
    | { kind: 'approval'; token: string; command: string; reason: string }
    /** Run completed: final result + cost (USD). */
    | { kind: 'completed'; text: string; costUsd?: number | null }
    /** User cancelled the running agent from the capsule. */
    | { kind: 'cancelled' }
    /** Run failed with an error. */
    | { kind: 'error'; message: string }
  ) & {
    seq?: number;
  };

export type LessComputerVoiceEvent = Extract<LessComputerEvent, { kind: 'voice_state' }>;

export type LessComputerVoiceMode = 'submit' | 'dictate';

export type LessComputerVoiceOutcome = 'submitted' | 'committed' | 'empty' | 'failed' | 'cancelled';

/** Replay result from `less_computer_sync`; when `truncated` is true, callers must reset derived state before applying `events`. */
export interface LessComputerSyncResult {
  events: LessComputerEvent[];
  oldestSequence?: number;
  latestSequence: number;
  truncated: boolean;
  /** Latest Core voice display projection, recoverable even when phase events of long transcripts were evicted by the bounded replay. */
  voiceState?: LessComputerVoiceEvent;
}

export { SUPPORTED_LANGUAGES } from './languageCatalog';

export type CapsuleState =
  'idle' | 'recording' | 'transcribing' | 'polishing' | 'done' | 'cancelled' | 'error';

export type CapsuleStyle = 'siri' | 'classic' | 'typeless';

export interface CapsuleStyleMenuRequest {
  sessionId: string;
  requestId: string;
}

export interface CapsuleStyleMenuIdentity {
  sessionId: string;
  menuId: string;
}

export interface CapsuleStyleMenuOwner extends CapsuleStyleMenuIdentity {
  windowLabel: string;
  keyboardAvailable: boolean;
}

export interface CapsuleStyleMenuKey extends CapsuleStyleMenuIdentity {
  key: 'ArrowUp' | 'ArrowDown' | 'Enter' | 'Escape';
  repeat: boolean;
}

export interface CapsulePayload {
  qa?: boolean;
  sessionId?: string | null;
  referenceCount?: number;
  referenceNotice?: 'tooLarge' | 'captureFailed' | null;
  state: CapsuleState;
  level: number;
  elapsedMs: number;
  message: string | null;
  insertedChars: number | null;
  translation: boolean;
  skipAutoStyle?: boolean;
  stylePackId?: string | null;
  stylePackName?: string | null;
  operating?: boolean;
  /** True while the capsule is shown optimistically before the mic delivers its first PCM frame. */
  warming?: boolean;
  capsuleStyle?: CapsuleStyle;
  selectionPolish?: boolean;
}

/** Flattened revisioned replay snapshot for the standalone Windows transcript rail. */
export interface CapsuleSnapshot extends CapsulePayload {
  transcript: string;
  sessionId: string | null;
  /** Backend event watermark for rejecting delayed events from an old session. */
  sequence: number;
  /** Monotonic native snapshot revision; currently aligned with the event watermark. */
  revision: number;
  /** Revision at which the flattened payload was committed. Torn frames are rejected. */
  payloadRevision: number;
}

export interface CredentialsStatus {
  activeAsrProvider: string;
  activeLlmProvider: string;
  pipelineMode: PipelineMode;
  asrConfigured: boolean;
  llmConfigured: boolean;
  omniConfigured: boolean;
  volcengineConfigured: boolean;
  arkConfigured: boolean;
}

export interface TodayMetrics {
  charsToday: number;
  segmentsToday: number;
  avgLatencyMs: number;
  totalDurationMs: number;
}

export type PermissionStatus =
  'granted' | 'denied' | 'notDetermined' | 'restricted' | 'notApplicable' | 'noDevice';

export type PlatformKind = 'desktop' | 'android' | 'harmony' | 'mobile';

export interface PlatformCapabilities {
  platform: PlatformKind;
  supportsDesktopHotkey: boolean;
  supportsTray: boolean;
  supportsOverlay: boolean;
  supportsImeInput: boolean;
  supportsLocalAsr: boolean;
  supportsLocalQwen3Mlx: boolean;
  supportsInAppDictation: boolean;
  supportsAutoUpdate: boolean;
  supportsVoiceEdit: boolean;
}

export type DictationStyleSelection =
  { mode: 'automatic' } | { mode: 'skipAuto' } | { mode: 'stylePack'; stylePackId: string };

export interface DictationStyleTarget {
  sessionId: string;
  selection: DictationStyleSelection;
  skipAutoStyle: boolean;
  stylePackId: string | null;
  stylePackName: string | null;
  polishStylePackId: string | null;
  availableStyles: StylePack[];
  mutable: boolean;
}

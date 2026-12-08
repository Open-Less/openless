// Re-exports public IPC symbols from the domain modules.

export type { UpdateChannel, PlatformCapabilities } from '../types';

export { isAndroid, isDesktop, isMobile } from './platform-exports';
export {
  getAndroidOverlayStatus,
  requestAndroidOverlayPermission,
  showAndroidOverlay,
  hideAndroidOverlay,
  getAndroidAccessibilityStatus,
  requestAndroidAccessibilityPermission,
} from './platform-exports';

export { isTauri, invokeOrMock, getPlatformCapabilities } from './shared';

export { openAndroidLocalMigration } from './local-migration';

export type { StartupSnapshot } from './settings';
export {
  BACKEND_CONTRACT_VERSION,
  getStartupSnapshot,
  getSettings,
  getSettingsSnapshot,
  updateSettingFields,
  getDefaultStyleSystemPrompts,
  setSettings,
} from './settings';

export type { ProviderCheckResult, ProviderModelsResult } from './asr-credentials';
export {
  getCredentials,
  setCredential,
  setActiveAsrProvider,
  setActiveLlmProvider,
  setActiveOmniProvider,
  readCredential,
  validateProviderCredentials,
  listProviderModels,
} from './asr-credentials';

export type { AuthRequirement, ProviderDescriptor, ProviderKind } from './providers';
export { listProviderDescriptors } from './providers';
export * from './siwc';

export type { Channel, ChannelKind, ChannelTestResult } from './channels';
export {
  listChannels,
  createChannel,
  setChannelProviderType,
  deleteChannelIfBlank,
  renameChannel,
  deleteChannel,
  setChannelEnabled,
  reorderChannels,
  recordChannelTest,
} from './channels';

export { listHistory, getActivityStats } from './history';
export {
  deleteHistoryEntry,
  clearHistory,
  readAudioRecording,
  retranscribeRecording,
  applyQuickNoteRepolish,
} from '../../api/history';

export {
  listVocab,
  addVocab,
  removeVocab,
  setVocabEnabled,
  updateVocab,
  listCorrectionRules,
  addCorrectionRule,
  acceptPendingCorrection,
  rejectPendingCorrection,
  dismissVocabSuggestions,
  copyTextToClipboard,
  dismissInsertFallbackCard,
  reportInsertFallbackCardHeight,
  removeCorrectionRule,
  setCorrectionRuleEnabled,
  listVocabPresets,
  saveVocabPresets,
} from './vocab';

export {
  startDictation,
  stopDictation,
  cancelDictation,
  getCapsuleSnapshot,
  setCapsuleTranscriptVisible,
  handleWindowHotkeyEvent,
  getDictationStyleTarget,
  getCapsuleStyleMenuRequest,
  updateDictationStyle,
  setCapsuleStyleMenu,
} from './dictation';

export {
  repolish,
  setDefaultPolishMode,
  setStyleEnabled,
  listStylePacks,
  saveStylePack,
  setStylePackIcon,
  readStylePackIcon,
  createStylePackFromTemplate,
  previewStylePackRuntime,
  setActiveStylePack,
  setStylePackEnabled,
  resetBuiltinStylePack,
  deleteStylePack,
  importStylePackFromZip,
  exportStylePackToZip,
} from './style-packs';

export {
  checkAccessibilityPermission,
  requestAccessibilityPermission,
  checkMicrophonePermission,
  requestMicrophonePermission,
  openSystemSettings,
  triggerMicrophonePrompt,
  restartApp,
  resetAccessibilityPermissionAndRestartApp,
} from './permissions';

export {
  getHotkeyStatus,
  getHotkeyCapability,
  getWindowsImeStatus,
  getImeBackendStatus,
  validateComboHotkey,
  setComboHotkey,
  validateShortcutBinding,
  setDictationHotkey,
  setSelectionPolishHotkey,
  setTranslationHotkey,
  setSkipAutoStyleHotkey,
  setSwitchStyleHotkey,
  setOpenAppHotkey,
  setQuickNoteHotkey,
  setStylePackHotkeys,
  setShortcutRecordingActive,
} from './hotkeys';
export type { ImeBackendStatus } from './hotkeys';

export type { NetworkCheckResult } from './devices';
export {
  checkNetwork,
  listMicrophoneDevices,
  startMicrophoneLevelMonitor,
  stopMicrophoneLevelMonitor,
  isWaylandCliMode,
} from './devices';

export {
  getSelectionVoiceIntentPrompt,
  confirmSelectionVoiceIntentPrompt,
  cancelSelectionVoiceIntentPrompt,
  getSelectionVoicePreview,
  confirmSelectionVoicePreview,
  revertSelectionVoicePreview,
} from './selection-voice-preview';

export {
  startVoiceEditSession,
  openVoiceEditWindow,
  closeVoiceEditWindow,
  finalizeVoiceEditDictation,
  startVoiceEditInstruction,
  finalizeVoiceEditInstruction,
  commitVoiceEditSession,
  cancelVoiceEditSession,
  getVoiceEditState,
} from './voice-edit-session';
export type { VoiceEditSnapshot } from './voice-edit-session';

export { chatPanelFocusKeyboard } from './chat-panel';

export type { LatestBetaRelease, AppUpdateMetadata } from './updater';
export {
  getUpdateChannel,
  setUpdateChannel,
  fetchLatestBetaRelease,
  appCheckUpdateWithChannel,
  appDownloadAndInstallAndroidUpdate,
  appUpdateGithubFallback,
} from './updater';

export type { RemoteInputStatus } from './remote-server';
export {
  getRemoteInputStatus,
  listLocalIps,
  regenerateRemotePin,
  setRemoteLocale,
} from './remote-server';

export {
  listMarketplace,
  fetchMarketplaceDetail,
  installMarketplacePack,
  downloadMarketplacePack,
  uploadMarketplacePack,
  likeMarketplacePack,
  marketplaceMyLikes,
  marketplaceMyPacks,
  marketplaceDelete,
} from './marketplace';

export type {
  GithubDeviceStartResponse,
  GithubDevicePollResult,
  MarketplaceAuthStatus,
} from './github-oauth';
export {
  githubDeviceFlowStart,
  githubDeviceFlowPoll,
  githubDeviceFlowCancel,
  githubPollIntervalMs,
  githubSlowDownIntervalMs,
  githubFlowExpiresAt,
  marketplaceAuthStatus,
  marketplaceLogout,
} from './github-oauth';

export {
  readMarketplaceListCache,
  writeMarketplaceListCache,
  readMarketplaceDetailCache,
  writeMarketplaceDetailCache,
} from './marketplace-cache';

export { takeSplashPlayback, SPLASH_MAJOR } from './splash';

export { openExternal, exportErrorLog, logClientError, debugReadCursorContext } from './utils';

export { cloudSyncStatus, cloudSyncUpload, cloudSyncRestore, cloudSyncDelete } from './cloud-sync';
export type { CloudSyncStatus, CloudSyncUiPreferences, CloudSyncRestoreResult } from './cloud-sync';

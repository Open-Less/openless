import { UPSTREAM_VOCAB_CATALOG } from './BuiltinPresets';
import { common } from '@kit.AbilityKit';
import { pasteboard } from '@kit.BasicServicesKit';
import nativeHost from 'libopenless_harmony.so';
import { HarmonyApi } from '../HarmonyApi';
import { StyleEditing } from './StyleEditing';
import { Labels } from '../common/Labels';
import { usesSystemDictation } from '../common/DictationRoute';
import {
  ActivityDay,
  Channel,
  CloudSyncStatus,
  CorrectionRule,
  DictionaryEntry,
  HistoryEntry,
  MarketplacePack,
  MarketplaceDetail,
  MarketplaceLikeResult,
  NativeReply,
  PlatformCapabilities,
  ProviderDescriptor,
  SettingsSnapshot,
  UserPreferences,
  TranslationConfig,
  StartupSnapshot,
  StylePack,
  VoiceResult
} from './Types';

/**
 * Typed façade over the shared Rust core.
 *
 * Everything goes through `HarmonyApi.invokeAsync`, which owns the ArkTS-side
 * capabilities (audio capture, microphones, file pickers, credentials, clipboard)
 * and forwards the rest to `libopenless_harmony.so`. The JSON shapes are the
 * camelCase contract from `openless-core::shared_types`, so the native UI and the
 * web UI read exactly the same data.
 */
export class Api {
  private static bridge: HarmonyApi = new HarmonyApi();

  static bridgeOf(): HarmonyApi {
    return Api.bridge;
  }

  static async raw(command: string, argsJson: string): Promise<string> {
    return await Api.bridge.invokeAsync(command, argsJson);
  }

  private static async value(command: string, argsJson: string): Promise<string> {
    const wire = await Api.bridge.invokeAsync(command, argsJson);
    const reply = JSON.parse(wire) as NativeReply;
    if (!reply.ok) {
      const message = reply.error;
      throw new Error(message === undefined || message === null || message.length === 0 ? '后端调用失败' : message);
    }
    if (reply.value === undefined || reply.value === null) return 'null';
    return JSON.stringify(reply.value);
  }

  // ── Startup ────────────────────────────────────────────────────────────────
  static async startupSnapshot(): Promise<StartupSnapshot> {
    return JSON.parse(await Api.value('get_startup_snapshot', '{}')) as StartupSnapshot;
  }

  static async platformCapabilities(): Promise<PlatformCapabilities> {
    return JSON.parse(await Api.value('get_platform_capabilities', '{}')) as PlatformCapabilities;
  }

  static async network(): Promise<NetworkState> {
    const reply = JSON.parse(await Api.raw('check_network', '{}')) as NativeReply;
    if (!reply.ok) return { online: false, latencyMs: null };
    return JSON.parse(JSON.stringify(reply.value)) as NetworkState;
  }

  // ── History ────────────────────────────────────────────────────────────────
  static async history(): Promise<HistoryEntry[]> {
    return JSON.parse(await Api.value('list_history', '{}')) as HistoryEntry[];
  }

  static async deleteHistoryEntry(id: string): Promise<HistoryDeletion> {
    return JSON.parse(await Api.value('delete_history_entry', '{"id":' + JSON.stringify(id) + '}')) as HistoryDeletion;
  }

  static async clearHistory(): Promise<HistoryDeletion> {
    return JSON.parse(await Api.value('clear_history', '{}')) as HistoryDeletion;
  }

  static async retranscribe(sessionId: string): Promise<RetranscribeResult> {
    return JSON.parse(await Api.value('retranscribe_recording',
      '{"sessionId":' + JSON.stringify(sessionId) + '}')) as RetranscribeResult;
  }

  static async activity(): Promise<ActivityDay[]> {
    return JSON.parse(await Api.value('get_activity_stats', '{}')) as ActivityDay[];
  }

  // ── Settings ───────────────────────────────────────────────────────────────
  static async settings(): Promise<SettingsSnapshot> {
    const snapshot = JSON.parse(await Api.value('get_settings_snapshot', '{}')) as SettingsSnapshot;
    // `preferences` can be absent before the core has a persisted document; the
    // pages read fields off it directly, so never hand back undefined.
    if (snapshot.preferences === undefined || snapshot.preferences === null) {
      snapshot.preferences = {};
    }
    return snapshot;
  }

  /**
   * Writes one preference through `update_setting_fields`, which takes JSON
   * pointers (`/llmThinkingEnabled`). ArkTS forbids building a `Record` with a
   * dynamic key, so the pointer and the already-serialized value are spliced into
   * the args document here; every caller passes a literal pointer.
   */
  static async writeSetting(pointer: string, jsonValue: string, expectedRevision: number = -1): Promise<SettingsSnapshot> {
    const revision: number = expectedRevision >= 0 ? expectedRevision : (await Api.settings()).revision;
    const args = '{"expectedRevision":' + revision.toString() + ',"edits":{' + JSON.stringify(pointer) + ':' + jsonValue + '}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  static async saveAudioLeveler(enabled: boolean, target: number, revision: number): Promise<SettingsSnapshot> {
    const args = '{"expectedRevision":' + revision.toString() + ',"edits":{"/audioDsp/agcEnabled":' + enabled.toString() + ',"/audioDsp/agcTarget":' + target.toString() + '}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  static async resetAudioEnhancement(revision: number): Promise<SettingsSnapshot> {
    const args = '{"expectedRevision":' + revision.toString() + ',"edits":{"/audioDsp":{},"/audioEnhancementEnabled":false}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  static async translationConfig(): Promise<TranslationConfig> {
    return JSON.parse(await Api.value('get_native_translation_config', '{}')) as TranslationConfig;
  }

  static async saveTranslationTarget(target: string, revision: number): Promise<SettingsSnapshot> {
    const args = '{"expectedRevision":' + revision.toString() +
      ',"edits":{"/translationTargetLanguage":' + JSON.stringify(target) + '}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  /** The explicit flag must be committed atomically or prerelease builds ignore the user's choice. */
  static async saveUpdateChannel(channel: string, revision: number): Promise<SettingsSnapshot> {
    const args: string = '{"expectedRevision":' + revision.toString() +
      ',"edits":{"/updateChannel":' + JSON.stringify(channel) + ',"/updateChannelExplicit":true}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  static async writeBool(pointer: string, value: boolean, expectedRevision: number = -1): Promise<SettingsSnapshot> {
    return await Api.writeSetting(pointer, value ? 'true' : 'false', expectedRevision);
  }

  static async writeString(pointer: string, value: string, expectedRevision: number = -1): Promise<SettingsSnapshot> {
    return await Api.writeSetting(pointer, JSON.stringify(value), expectedRevision);
  }

  static async writeNumber(pointer: string, value: number, expectedRevision: number = -1): Promise<SettingsSnapshot> {
    return await Api.writeSetting(pointer, value.toString(), expectedRevision);
  }

  // The native settings bridge forces system speech off in multimodal mode.
  static async selectSpeechSource(system: boolean, multimodal: boolean, revision: number): Promise<SettingsSnapshot> {
    const mode = !system && multimodal ? 'multimodal' : 'traditional';
    const edits: Record<string, string | boolean> = {
      '/pipelineMode': mode, '/multimodalPipelineEnabled': mode === 'multimodal',
      '/harmonySystemSpeechEnabled': system
    };
    const args = JSON.stringify({ expectedRevision: revision, edits: edits });
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  /** Switches traditional/multimodal pipeline atomically so effective_pipeline_mode stays aligned. */
  static async writePipelineMode(mode: string): Promise<SettingsSnapshot> {
    const revision: number = (await Api.settings()).revision;
    const multimodal: boolean = mode === 'multimodal';
    const args = '{"expectedRevision":' + revision.toString() + ',"edits":{"/pipelineMode":' + JSON.stringify(mode) +
      ',"/multimodalPipelineEnabled":' + (multimodal ? 'true' : 'false') +
      (multimodal ? ',"/harmonySystemSpeechEnabled":false' : '') + '}}';
    return JSON.parse(await Api.value('update_setting_fields', args)) as SettingsSnapshot;
  }

  // ── Vocabulary ─────────────────────────────────────────────────────────────
  static async vocabulary(): Promise<DictionaryEntry[]> {
    return JSON.parse(await Api.value('list_vocab', '{}')) as DictionaryEntry[];
  }

  static async addVocabulary(phrase: string, note: string = ''): Promise<DictionaryEntry> {
    return JSON.parse(await Api.value('add_vocab', JSON.stringify({ phrase: phrase, note: note }))) as DictionaryEntry;
  }

  static async removeVocabulary(id: string): Promise<void> {
    await Api.value('remove_vocab', '{"id":' + JSON.stringify(id) + '}');
  }

  static async setVocabularyEnabled(id: string, enabled: boolean): Promise<void> {
    await Api.value('set_vocab_enabled',
      '{"id":' + JSON.stringify(id) + ',"enabled":' + (enabled ? 'true' : 'false') + '}');
  }

  static async updateVocabulary(id: string, phrase: string): Promise<void> {
    await Api.value('update_vocab',
      '{"id":' + JSON.stringify(id) + ',"phrase":' + JSON.stringify(phrase) + '}');
  }

  // ── Correction rules ───────────────────────────────────────────────────────
  static async correctionRules(): Promise<CorrectionRule[]> {
    return JSON.parse(await Api.value('list_correction_rules', '{}')) as CorrectionRule[];
  }

  static async addCorrectionRule(pattern: string, replacement: string): Promise<CorrectionRule> {
    return JSON.parse(await Api.value('add_correction_rule',
      '{"pattern":' + JSON.stringify(pattern) + ',"replacement":' + JSON.stringify(replacement) + '}')) as CorrectionRule;
  }

  static async removeCorrectionRule(id: string): Promise<void> {
    await Api.value('remove_correction_rule', '{"id":' + JSON.stringify(id) + '}');
  }

  static async setCorrectionRuleEnabled(id: string, enabled: boolean): Promise<void> {
    await Api.value('set_correction_rule_enabled',
      '{"id":' + JSON.stringify(id) + ',"enabled":' + (enabled ? 'true' : 'false') + '}');
  }

  // ── Style packs ────────────────────────────────────────────────────────────
  static async stylePacks(): Promise<StylePack[]> {
    return JSON.parse(await Api.value('list_style_packs', '{}')) as StylePack[];
  }

  static async activateStylePack(id: string): Promise<SettingsSnapshot> {
    return JSON.parse(await Api.value('set_active_style_pack', '{"id":' + JSON.stringify(id) + '}')) as SettingsSnapshot;
  }

  static async setStylePackEnabled(id: string, enabled: boolean): Promise<void> {
    await Api.value('set_style_pack_enabled',
      '{"id":' + JSON.stringify(id) + ',"enabled":' + (enabled ? 'true' : 'false') + '}');
  }

  // ── Providers and channels ─────────────────────────────────────────────────
  static async providerDescriptors(kind: string): Promise<ProviderDescriptor[]> {
    return JSON.parse(await Api.value('list_provider_descriptors', '{"kind":' + JSON.stringify(kind) + '}')) as ProviderDescriptor[];
  }

  static async channels(kind: string): Promise<Channel[]> {
    return JSON.parse(await Api.value('list_channels', '{"kind":' + JSON.stringify(kind) + '}')) as Channel[];
  }

  static async activeDictation(): Promise<DictationRouting> {
    const status: CredentialStatus = await Api.credentialStatus();
    const preferences: UserPreferences = (await Api.settings()).preferences;
    if (usesSystemDictation(preferences.harmonySystemSpeechEnabled, status.pipelineMode)) {
      return { pipelineMode: 'traditional', speech: '本机语音输入' };
    }
    if (status.pipelineMode === 'multimodal') {
      return { pipelineMode: 'multimodal', speech: await Api.channelLabel('omni', status.activeOmniProvider) };
    }
    if (status.pipelineMode === 'deepseek') {
      return { pipelineMode: 'deepseek', speech: 'DeepSeek' };
    }
    return { pipelineMode: 'traditional', speech: await Api.channelLabel('asr', status.activeAsrProvider) };
  }

  private static async channelLabel(kind: string, id: string | undefined): Promise<string> {
    if (id === undefined || id.length === 0) return '未选用';
    const channels: Channel[] = await Api.channels(kind);
    const channel: Channel | undefined = channels.find((entry: Channel) => entry.id === id);
    if (channel !== undefined && channel.name.trim().length > 0) return channel.name;
    return Labels.provider(channel?.providerType ?? id);
  }

  static async activateAsrProvider(provider: string): Promise<void> {
    await Api.value('set_active_asr_provider', '{"provider":' + JSON.stringify(provider) + '}');
  }

  static async activateLlmProvider(provider: string): Promise<void> {
    await Api.value('set_active_llm_provider', '{"provider":' + JSON.stringify(provider) + '}');
  }

  static async activateOmniProvider(provider: string): Promise<void> {
    await Api.value('set_active_omni_provider', '{"provider":' + JSON.stringify(provider) + '}');
  }

  // ── Credentials and channels ───────────────────────────────────────────────
  /**
   * Keys, endpoints and model ids live in the system keystore, keyed by
   * (account, provider-channel). `asrConfigured`/`llmConfigured` in the status
   * tell whether the active channel can actually run.
   */
  static async credentialStatus(): Promise<CredentialStatus> {
    return JSON.parse(await Api.value('get_credentials', '{}')) as CredentialStatus;
  }

  /** The editor only calls this for non-secret fields. */
  static async readCredential(account: string, provider: string): Promise<string | null> {
    return JSON.parse(await Api.value('read_credential',
      '{"account":' + JSON.stringify(account) + ',"provider":' + JSON.stringify(provider) + '}')) as string | null;
  }

  static async hasCredential(account: string, provider: string): Promise<boolean> {
    return JSON.parse(await Api.value('read_credential',
      '{"account":' + JSON.stringify(account) + ',"provider":' + JSON.stringify(provider) +
        ',"presenceOnly":true}')) as boolean;
  }

  static async setCredential(account: string, value: string, provider: string): Promise<void> {
    await Api.value('set_credential',
      '{"account":' + JSON.stringify(account) + ',"value":' + JSON.stringify(value) +
        ',"provider":' + JSON.stringify(provider) + '}');
  }

  static async createChannel(kind: string, providerType: string, name: string): Promise<Channel> {
    const wire: string = await Api.value('create_channel',
      '{"kind":' + JSON.stringify(kind) + ',"providerType":' + JSON.stringify(providerType) +
        ',"name":' + JSON.stringify(name) + '}');
    if (wire.startsWith('"')) {
      const id: string = JSON.parse(wire) as string;
      // A failed optional list refresh must not lose the committed identity.
      const channels: Channel[] = await Api.channels(kind).catch((): Channel[] => []);
      for (let index = 0; index < channels.length; index++) {
        if (channels[index].id === id) return channels[index];
      }
      return { id: id, name: name, providerType: providerType, enabled: true, order: channels.length };
    }
    return JSON.parse(wire) as Channel;
  }

  static async renameChannel(kind: string, id: string, name: string): Promise<void> {
    await Api.value('rename_channel',
      '{"kind":' + JSON.stringify(kind) + ',"id":' + JSON.stringify(id) +
        ',"name":' + JSON.stringify(name) + '}');
  }

  static async deleteChannel(kind: string, id: string): Promise<void> {
    await Api.value('delete_channel',
      '{"kind":' + JSON.stringify(kind) + ',"id":' + JSON.stringify(id) + '}');
  }

  static async setChannelEnabled(kind: string, id: string, enabled: boolean): Promise<void> {
    await Api.value('set_channel_enabled',
      '{"kind":' + JSON.stringify(kind) + ',"id":' + JSON.stringify(id) +
        ',"enabled":' + (enabled ? 'true' : 'false') + '}');
  }

  static async validateChannel(kind: string, channelId: string): Promise<boolean> {
    const wire = await Api.value('validate_provider_credentials',
      '{"kind":' + JSON.stringify(kind) + ',"channelId":' + JSON.stringify(channelId) + '}');
    return (JSON.parse(wire) as ChannelValidation).ok === true;
  }

  static async listModels(kind: string, channelId: string): Promise<string[]> {
    const wire = await Api.value('list_provider_models',
      '{"kind":' + JSON.stringify(kind) + ',"channelId":' + JSON.stringify(channelId) + '}');
    const parsed = JSON.parse(wire) as ModelList;
    return parsed.models ?? [];
  }

  static async recordChannelTest(kind: string, id: string, ok: boolean, latencyMs: number,
    error: string): Promise<void> {
    const payload = '{"kind":' + JSON.stringify(kind) + ',"id":' + JSON.stringify(id) +
      ',"ok":' + (ok ? 'true' : 'false') + ',"latencyMs":' + latencyMs.toString() +
      ',"error":' + (error.length > 0 ? JSON.stringify(error) : 'null') + '}';
    await Api.value('record_channel_test', payload);
  }

  // ── Style packs (write side) ───────────────────────────────────────────────
  static async deleteStylePack(id: string): Promise<void> {
    await Api.value('delete_style_pack', '{"id":' + JSON.stringify(id) + '}');
  }

  static async resetBuiltinStylePack(id: string): Promise<StylePack[]> {
    return JSON.parse(await Api.value('reset_builtin_style_pack', '{"id":' + JSON.stringify(id) + '}')) as StylePack[];
  }

  static async likePack(packId: string): Promise<MarketplaceLikeResult> {
    return JSON.parse(await Api.value('marketplace_like',
      '{"packId":' + JSON.stringify(packId) + '}')) as MarketplaceLikeResult;
  }

  /**
   * Style pack archives.
   *
   * Export opens the system save dialog (`DocumentSaveOptions`) with a sensible
   * file name, so the user can drop it into 下载/文档; third-party apps cannot
   * write the public Downloads directory directly - that needs
   * `ohos.permission.READ_WRITE_DOWNLOAD_DIRECTORY`, which only system apps get.
   * Import opens the document picker filtered to `.zip`.
   */
  static async exportStylePack(id: string, name: string): Promise<string> {
    const safeName: string = (name.length > 0 ? name : 'style-pack').replace(/[\\/:*?"<>|]/g, '-');
    const target: string | null = JSON.parse(await Api.value('pick_style_pack_zip_target',
      '{"fileName":' + JSON.stringify('OpenLess-' + safeName + '.zip') + '}')) as string | null;
    const uri: string = target === null ? '' : target;
    if (uri.length === 0) return '已取消';
    const wire = await Api.bridge.invokeAsync('export_style_pack_to_zip',
      '{"id":' + JSON.stringify(id) + ',"targetPath":' + JSON.stringify(uri) + '}');
    const reply = JSON.parse(wire) as NativeReply;
    if (!reply.ok) throw new Error(reply.error ?? '导出失败');
    return '已导出到所选目录';
  }

  static async importStylePack(): Promise<string> {
    const picked: string | null = JSON.parse(await Api.value('pick_style_pack_zip', '{}')) as string | null;
    const uri: string = picked === null ? '' : picked;
    if (uri.length === 0) return '已取消';
    const wire = await Api.bridge.invokeAsync('import_style_pack_from_zip',
      '{"zipPath":' + JSON.stringify(uri) + '}');
    const reply = JSON.parse(wire) as NativeReply;
    if (!reply.ok) throw new Error(reply.error ?? '导入失败');
    return '已导入风格包';
  }

  // ── Re-polish / recordings ─────────────────────────────────────────────────
  static async repolish(rawText: string, stylePackId: string): Promise<string> {
    const payload = '{"rawText":' + JSON.stringify(rawText) +
      ',"stylePackId":' + (stylePackId.length > 0 ? JSON.stringify(stylePackId) : 'null') + '}';
    return JSON.parse(await Api.value('repolish', payload)) as string;
  }

  static async readRecording(sessionId: string): Promise<RecordingPayload> {
    return JSON.parse(await Api.value('read_audio_recording',
      '{"sessionId":' + JSON.stringify(sessionId) + '}')) as RecordingPayload;
  }

  static async saveStylePack(pack: StylePack): Promise<StylePack> {
    return JSON.parse(await Api.value('save_style_pack',
      '{"stylePack":' + JSON.stringify(pack) + '}')) as StylePack;
  }

  static async createStylePack(name: string, prompt: string): Promise<StylePack> {
    const template: StylePack = StyleEditing.create(name, prompt);
    return JSON.parse(await Api.value('create_style_pack_from_template',
      '{"template":' + JSON.stringify(template) + '}')) as StylePack;
  }

  static async updateStylePrompt(id: string, prompt: string): Promise<StylePack> {
    // Fetch the complete current pack, not the filtered/possibly stale UI selection.
    const packs: StylePack[] = await Api.stylePacks();
    const original: StylePack | undefined = packs.find((pack: StylePack) => pack.id === id);
    if (original === undefined) throw new Error('风格已不存在，请刷新列表');
    return await Api.saveStylePack(StyleEditing.withPrompt(original, prompt));
  }

  static async openExternalUrl(url: string): Promise<void> {
    await Api.value('open_external_url', '{"url":' + JSON.stringify(url) + '}');
  }

  // ── Microphone test, diagnostics, GitHub ───────────────────────────────────
  static async startMicrophoneMonitor(deviceName: string): Promise<void> {
    await Api.value('start_microphone_level_monitor', '{"deviceName":' + JSON.stringify(deviceName) + '}');
  }

  static async stopMicrophoneMonitor(): Promise<void> {
    await Api.value('stop_microphone_level_monitor', '{}');
  }

  static async exportErrorLog(fileName: string): Promise<string> {
    const wire = await Api.value('export_harmony_error_log',
      '{"fileName":' + JSON.stringify(fileName) + '}');
    return JSON.parse(wire) as string;
  }

  static async githubDeviceFlowResume(): Promise<GithubDeviceFlow | null> {
    return JSON.parse(await Api.value('github_device_flow_resume', '{}')) as GithubDeviceFlow | null;
  }

  static async githubDeviceFlowStart(): Promise<GithubDeviceFlow> {
    return JSON.parse(await Api.value('github_device_flow_start', '{}')) as GithubDeviceFlow;
  }

  static async githubDeviceFlowCancel(flowId: string): Promise<void> {
    await Api.value('github_device_flow_cancel', flowId.length > 0 ? '{"flowId":' + JSON.stringify(flowId) + '}' : '{}');
  }

  static async githubDeviceFlowPoll(flowId: string): Promise<GithubDeviceFlowPoll> {
    return JSON.parse(await Api.value('github_device_flow_poll',
      '{"flowId":' + JSON.stringify(flowId) + '}')) as GithubDeviceFlowPoll;
  }

  /** Read Core's ephemeral queue directly; errors must not become an empty list. */
  static async pendingCorrections(): Promise<PendingCorrection[]> {
    return JSON.parse(await Api.value('pending_corrections', '{}')) as PendingCorrection[];
  }

  static async acceptCorrection(id: string): Promise<void> {
    await Api.value('accept_pending_correction', '{"id":' + JSON.stringify(id) + '}');
  }

  static async rejectCorrection(id: string): Promise<void> {
    await Api.value('reject_pending_correction', '{"id":' + JSON.stringify(id) + '}');
  }

  static async dismissSuggestions(): Promise<void> {
    await Api.value('dismiss_vocab_suggestions', '{}');
  }

  /**
   * Vocabulary presets come from the encrypted document store (they are part of the
   * cloud-sync document, with an `origin` per record). The Harmony UI shows them
   * read-only for now: writing them back needs the whole store contract, and a
   * partial round-trip could drop fields the core expects.
   */
  static async vocabularyPresets(): Promise<VocabPreset[]> {
    const wire = await Api.value('list_vocab_presets', '{}');
    return mergeVocabPresetStore(JSON.parse(wire) as VocabPresetStore);
  }

  static async takeSplashPlayback(): Promise<void> {
    try {
      await Api.value('take_splash_playback', '{}');
    } catch (error) {
      console.info('[OpenLess Splash] skipped');
    }
  }

  /** Mirrors the mode chips into the pipeline so dictation picks it up at once. */
  static async setDefaultPolishMode(mode: string): Promise<SettingsSnapshot> {
    await Api.value('set_default_polish_mode', '{"mode":' + JSON.stringify(mode) + '}');
    return await Api.settings();
  }

  static async marketplaceLogout(): Promise<void> {
    await Api.value('marketplace_logout', '{}');
  }

  static async marketplaceAuthStatus(): Promise<MarketplaceAuth> {
    return JSON.parse(await Api.value('marketplace_auth_status', '{}')) as MarketplaceAuth;
  }

  // ── Cloud sync / marketplace ───────────────────────────────────────────────
  static async cloudSyncStatus(): Promise<CloudSyncStatus> {
    return JSON.parse(await Api.value('cloud_sync_status', '{}')) as CloudSyncStatus;
  }

  /** Uploads the encrypted snapshot built from the current preferences. */
  static async cloudSyncUpload(baseRevision: number, uiPreferencesJson: string): Promise<void> {
    await Api.value('cloud_sync_upload',
      '{"baseRevision":' + baseRevision.toString() + ',"uiPreferences":' + uiPreferencesJson + '}');
  }

  static async cloudSyncRestore(): Promise<void> {
    await Api.value('cloud_sync_restore', '{}');
  }

  static async cloudSyncDelete(baseRevision: number): Promise<void> {
    await Api.value('cloud_sync_delete', '{"baseRevision":' + baseRevision.toString() + '}');
  }

  static async marketplace(query: string, sort: string, limit: number = 50): Promise<MarketplacePack[]> {
    const bounded: number = Number.isFinite(limit) ? Math.max(1, Math.min(500, Math.floor(limit))) : 50;
    return JSON.parse(await Api.value('marketplace_list', JSON.stringify({ query: query, sort: sort, limit: bounded }))) as MarketplacePack[];
  }

  static async marketplaceDetail(packId: string): Promise<MarketplaceDetail> {
    return JSON.parse(await Api.value('marketplace_detail', JSON.stringify({ packId: packId }))) as MarketplaceDetail;
  }

  static async installMarketplacePack(packId: string): Promise<void> {
    await Api.value('marketplace_install', '{"packId":' + JSON.stringify(packId) + '}');
  }

  /**
   * Download the marketplace pack ZIP through the system save picker without
   * installing it. Returns a user-facing status line ('已取消' stays silent).
   */
  static async downloadMarketplacePack(packId: string, name: string): Promise<string> {
    const safeName: string = (name.length > 0 ? name : 'style-pack').replace(/[\\/:*?"<>|]/g, '-');
    const target: string | null = JSON.parse(await Api.value('pick_style_pack_zip_target',
      '{"fileName":' + JSON.stringify('OpenLess-' + safeName + '.zip') + '}')) as string | null;
    if (target === null || target.length === 0) return '已取消';
    await Api.value('marketplace_download',
      '{"packId":' + JSON.stringify(packId) + ',"targetPath":' + JSON.stringify(target) + '}');
    return '已下载到本地';
  }

  // ── Dictation (ArkTS audio capture + shared pipeline) ──────────────────────
  static async startDictation(owner: string = 'pc'): Promise<void> {
    await Api.value('start_dictation', JSON.stringify({ owner: owner }));
  }

  static async takeDictationCompletion(owner: string): Promise<VoiceResult> {
    return JSON.parse(await Api.value('take_dictation_completion', JSON.stringify({ owner: owner }))) as VoiceResult;
  }

  static async stopDictation(owner: string = 'pc'): Promise<VoiceResult> {
    return JSON.parse(await Api.value('stop_dictation', JSON.stringify({ owner: owner }))) as VoiceResult;
  }

  static async cancelDictation(owner: string = 'pc'): Promise<void> {
    await Api.value('cancel_dictation', JSON.stringify({ owner: owner }));
  }

  static async copyText(text: string): Promise<void> {
    const data = pasteboard.createData(pasteboard.MIMETYPE_TEXT_PLAIN, text);
    await pasteboard.getSystemPasteboard().setData(data);
  }

  static async microphoneDevices(): Promise<string[]> {
    const wire = JSON.parse(await Api.raw('list_microphone_devices', '{}')) as NativeReply;
    if (!wire.ok) return [];
    const items = JSON.parse(JSON.stringify(wire.value)) as DeviceName[];
    return items.map((item: DeviceName) => item.name);
  }

  static async requestMicrophone(): Promise<string> {
    const result = JSON.parse(await Api.value('request_microphone_permission', '{}')) as string;
    if (result !== 'granted' && result !== 'denied') throw new Error('麦克风权限结果无效');
    return result;
  }

  static async openSystemMicrophoneSettings(): Promise<void> {
    await Api.value('open_system_settings', '{}');
  }

  // ── Updates ────────────────────────────────────────────────────────────────
  static async getUpdateChannel(): Promise<string> {
    return JSON.parse(await Api.value('get_update_channel', '{}')) as string;
  }

  static async setUpdateChannel(channel: string): Promise<string> {
    return JSON.parse(await Api.value('set_update_channel',
      '{"channel":' + JSON.stringify(channel) + '}')) as string;
  }

  static async checkUpdate(currentVersion: string, channel: string): Promise<UpdateCheckResult> {
    const payload = '{"currentVersion":' + JSON.stringify(currentVersion) +
      ',"channel":' + JSON.stringify(channel) + '}';
    return JSON.parse(await Api.value('app_check_update_with_channel', payload)) as UpdateCheckResult;
  }
}

export interface UpdateCheckResult {
  currentVersion: string;
  latestVersion: string;
  tagName: string;
  channel: string;
  hasUpdate: boolean;
  publishedAt: string;
  releaseUrl: string;
}

interface DeviceName {
  name: string;
  isDefault: boolean;
}

export interface VocabPreset {
  id: string;
  origin?: string;
  name?: string | null;
  phrases?: string[];
  enabled?: boolean;
  order?: number;
  /** Builtin catalog metadata (upstream download-on-demand packs). */
  description?: string;
  sourceProject?: string;
  url?: string;
  format?: string;
}

export interface VocabPresetStore {
  custom?: VocabPreset[];
  overrides?: VocabPreset[];
  disabledBuiltinPresetIds?: string[];
  presets?: VocabPreset[];
}

/** Merge the native VocabPresetStore payload with the builtin metadata catalog. */
export function mergeVocabPresetStore(store: VocabPresetStore): VocabPreset[] {
  if (!store || typeof store !== 'object') return [];
  const disabled = store.disabledBuiltinPresetIds ?? [];
  const overrides = store.overrides ?? [];
  // Builtin catalog ships metadata only (no phrases); words are downloaded
  // on demand via UpstreamVocabFetcher when the user adds a pack. A synced
  // override with real phrases still wins so older documents keep working.
  const builtins: VocabPreset[] = UPSTREAM_VOCAB_CATALOG
    .filter((entry) => !disabled.includes(entry.id))
    .map((entry): VocabPreset => {
      const override = overrides.find((item: VocabPreset) => item.id === entry.id);
      if (override && override.phrases && override.phrases.length > 0) return override;
      return {
        id: entry.id,
        name: entry.name,
        description: entry.description,
        sourceProject: entry.sourceProject,
        url: entry.url,
        format: entry.format,
        phrases: []
      };
    });
  return builtins.concat(store.custom ?? store.presets ?? []);
}

export interface PendingCorrection {
  id: string;
  pattern: string;
  replacement: string;
  source?: string;
  at?: string;
}

export interface MarketplaceAuth {
  signedIn: boolean;
}

export interface GithubDeviceFlow {
  flowId: string;
  userCode: string;
  verificationUri: string;
  intervalSecs?: number;
  expiresInSecs?: number;
  interval?: number;
  expiresIn?: number;
}

export interface RetranscribeResult {
  text: string;
  updatedEntry?: HistoryEntry | null;
}

export interface GithubDeviceFlowPoll {
  avatarUrl?: string;
  avatar_url?: string;
  kind: string;
  login?: string;
  message?: string;
}

export interface ModelList {
  models?: string[];
}

export interface ChannelValidation {
  ok: boolean;
}

export interface DictationRouting {
  pipelineMode: string;
  speech: string;
}

export interface CredentialStatus {
  pipelineMode?: string;
  activeAsrProvider?: string;
  activeLlmProvider?: string;
  activeOmniProvider?: string;
  asrConfigured?: boolean;
  llmConfigured?: boolean;
  omniConfigured?: boolean;
}

export interface RecordingPayload {
  path: string;
  size: number;
}

export interface HistoryDeletion {
  cleanupFailed: boolean;
  remaining?: HistoryEntry[] | null;
}

export interface NetworkState {
  online: boolean;
  latencyMs: number | null;
}

/** Convenience wrapper: the app context is needed by the capability layer only. */
export class Runtime {
  private static startup?: Promise<void>;
  private static filesDir: string = '';
  private static cacheDir: string = '';

  static attach(context: common.UIAbilityContext): void {
    Api.bridgeOf().configure(context);
    Runtime.filesDir = context.filesDir;
    Runtime.cacheDir = context.cacheDir;
  }

  // UIAbility background execution can precede creation of the Index page.
  static async ensureBackend(): Promise<void> {
    if (!Runtime.startup) Runtime.startup = Runtime.startBackend();
    const startup = Runtime.startup;
    try {
      await startup;
    } catch (error) {
      if (Runtime.startup === startup) Runtime.startup = undefined;
      if (error instanceof Error) throw error;
      throw new Error('后端启动失败');
    }
  }

  private static async startBackend(): Promise<void> {
    if (!Runtime.filesDir || !Runtime.cacheDir) throw new Error('应用目录尚未就绪');
    const wire = nativeHost.initBackend(Runtime.filesDir + '/openless', Runtime.cacheDir + '/openless');
    const reply = JSON.parse(wire) as NativeReply;
    if (!reply.ok) throw new Error(reply.error || '后端启动失败');
    // Rust starts journal recovery only after the vault signals __credentials_ready.
    await Api.bridgeOf().restoreCredentials();
  }
}

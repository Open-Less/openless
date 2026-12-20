import { LengthMetrics } from '@kit.ArkUI';
import { I18n } from '../common/I18n';
import { ModelConfiguration } from '../data/ModelConfiguration';
import { Nav } from '../components/Nav';
import { ModelFormField } from '../components/models/ModelFormField';
import { SettingsActionSheet, SettingsSheetHeader } from '../components/settings/SettingsOverlays';
import { Labels } from '../common/Labels';
import { SettingsSection } from '../components/settings/SettingsSection';
import { Store } from '../common/Store';
import { Layout, Leading, Motion, Palette, Radius, Space, Type } from '../common/Theme';
import {
  EmptyHint, ErrorNote, Group, IconButton, PageScaffold,
  RowItem, SectionTitle, Segmented, SettingSwitch, Tag, TextButton, TonalButton, notify
} from '../components/Kit';
import { Api, CredentialStatus } from '../data/Api';
import { Channel, ChannelTest, EndpointPreset, ProviderDescriptor, SettingsSnapshot, UserPreferences } from '../data/Types';

const BAILIAN_PROTOCOLS: string[] = ['auto', 'dashscope-realtime', 'qwen-realtime', 'multimodal', 'qwen-multimodal', 'async-transcription'];

const UNSUPPORTED_PROVIDERS: string[] = [
  'apple-speech', 'apple-whisper', 'local-whisper', 'foundry-local-whisper', 'sherpa-onnx-local',
  'local-qwen3', 'local-qwen3-mlx', 'local-qwen3-c', 'experimental-textstream',
  'experimental-sensevoice', 'experimental-embedding-gemma'
];

interface ChannelSummary {
  kind: string;
  id: string;
  model: string;
  hasKey: boolean;
  configured: boolean;
}

interface RealtimeAuthSelection {
  authMode?: string;
}

interface FieldSpec {
  label: string;
  account: string;
  secret: boolean;
  placeholder: string;
}

interface FieldEdit {
  account: string;
  value: string;
  secret: boolean;
}

/** The seed comes from saved non-secret settings or a preset, never a saved secret. */
@Component
struct CredentialInput {
  @Prop label: string;
  @Prop hint: string = '';
  @Prop placeholder: string = '';
  @Prop secret: boolean = true;
  @Prop outlined: boolean = false;
  @Prop @Watch('onSeed') seed: string = '';
  onInput: (value: string) => void = (value: string) => {};
  @State private draft: string = '';

  aboutToAppear(): void {
    this.onSeed();
  }

  private onSeed(): void {
    this.draft = this.seed;
  }

  build() {
    ModelFormField({ outlined: this.outlined, label: this.label, hint: this.hint, placeholder: this.placeholder, value: this.draft, secret: this.secret,
      onInput: (value: string) => {
        this.draft = value;
        this.onInput(value);
      } })
  }
}

@Component
export struct CredentialsPage {
  onPreferencesChanged: () => void = () => {};
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @State private draftRevision: number = 0;
  @StorageLink('route') route: string = 'credentials';
  @StorageLink('settingsRefreshRequest') @Watch('refreshFromHeader') settingsRefreshRequest: number = 0;
  @StorageLink('bp') bp: string = 'md';
  @State private prefs: UserPreferences = {};
  @State private status: CredentialStatus = {};
  @State private asrChannels: Channel[] = [];
  @State private llmChannels: Channel[] = [];
  @State private omniChannels: Channel[] = [];
  @State private asrDescriptors: ProviderDescriptor[] = [];
  @State private llmDescriptors: ProviderDescriptor[] = [];
  @State private omniDescriptors: ProviderDescriptor[] = [];
  @State private summaries: ChannelSummary[] = [];
  @State private error: string = '';
  @State private loading: boolean = false;
  @State private pageBusy: boolean = false;
  @State private pendingPipeline: string = '';
  @State private previewOmni: boolean = false;

  @StorageLink('overlayOpen') overlayFlag: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  @State private testingKeys: string[] = [];
  @State private editorOpen: boolean = false;
  @State private editorStep: string = 'pick';
  @State private editorKind: string = 'asr';
  @State private editorChannelId: string = '';
  @State private editorProviderType: string = '';
  @State private editorName: string = '';
  @State private editorEnabled: boolean = true;
  @State private editorSaving: boolean = false;
  @State private editorTesting: boolean = false;
  @State private editorLoadingFields: boolean = false;
  @State private editorFieldsReady: boolean = false;
  @State private editorTest: string = 'idle';
  @State private editorTestNote: string = '';
  @State private editorModels: string[] = [];
  @State private editorLoadingModels: boolean = false;
  @State private editorEndpointSeed: string = '';
  @State private editorModelSeed: string = '';
  @State private editorService: string = '';
  @State private editorAuthMode: string = '';
  @State private editorConfirmDelete: boolean = false;
  @State private providerPickerOpen: boolean = false;
  @State private editorError: string = '';

  private editorOriginalName: string = '';
  private drafts: Map<string, string> = new Map<string, string>();
  private savedFields: Map<string, string> = new Map<string, string>();
  private savedSecrets: Set<string> = new Set<string>();
  private pageActive: boolean = false;
  private editorGeneration: number = 0;
  private loadGeneration: number = 0;

  aboutToAppear(): void {
    this.pageActive = true;
    this.reload();
  }

  aboutToDisappear(): void {
    this.pageActive = false;
    this.loadGeneration++;
    this.loading = false;
    this.finishClose();
  }

  private refreshFromHeader(): void {
    if (this.route === 'settings-advanced' && this.pageActive && !this.pageBusy && !this.loading && !this.editorOpen) {
      this.reload();
    }
  }

  /** Older hosts or new local-model kinds may not know every channel kind yet.
   * Treat only that explicit rejection as an empty section instead of failing
   * the whole developer-mode page with "unknown kind".
   */
  private unsupportedKind(error: Object): boolean {
    const message: string = (error as Error)?.message ?? '';
    return /invalid provider kind|unknown[\w\s-]*kind/i.test(message) || message.indexOf('unknown kind') >= 0;
  }

  private async loadChannels(kind: string): Promise<Channel[]> {
    try {
      return await Api.channels(kind);
    } catch (error) {
      if (this.unsupportedKind(error as Object)) return [];
      throw error as Error;
    }
  }

  private async loadDescriptors(kind: string): Promise<ProviderDescriptor[]> {
    try {
      return await Api.providerDescriptors(kind);
    } catch (error) {
      if (this.unsupportedKind(error as Object)) return [];
      throw error as Error;
    }
  }

  private async loadSnapshot(): Promise<SettingsSnapshot> {
    try {
      return await Api.settings();
    } catch (error) {
      if (this.unsupportedKind(error as Object)) return { preferences: {}, revision: 0 };
      throw error as Error;
    }
  }

  private platformDisabled(error: Object): boolean {
    return /HarmonyOS\s+[\d.]+\s*\([^)]*\)\s+is disabled\b/i.test((error as Error).message ?? '');
  }

  private async loadCredentialStatus(preferences: UserPreferences): Promise<CredentialStatus> {
    try {
      return await Api.credentialStatus();
    } catch (error) {
      if (this.unsupportedKind(error as Object) || this.platformDisabled(error as Object)) {
        return { pipelineMode: preferences.pipelineMode ?? (preferences.multimodalPipelineEnabled ? 'multimodal' : 'traditional') };
      }
      throw error as Error;
    }
  }

  private async reload(): Promise<void> {
    const generation: number = ++this.loadGeneration;
    this.loading = true;
    try {
      const snapshot: SettingsSnapshot = await this.loadSnapshot();
      const status: CredentialStatus = await this.loadCredentialStatus(snapshot.preferences);
      const asr: Channel[] = await this.loadChannels('asr');
      const llm: Channel[] = await this.loadChannels('llm');
      const omni: Channel[] = await this.loadChannels('omni');
      const asrDescriptors: ProviderDescriptor[] = await this.loadDescriptors('asr');
      const llmDescriptors: ProviderDescriptor[] = await this.loadDescriptors('llm');
      const omniDescriptors: ProviderDescriptor[] = await this.loadDescriptors('omni');
      const summaries: ChannelSummary[] = [];
      for (const kind of ['asr', 'llm', 'omni']) {
        const channels: Channel[] = kind === 'asr' ? asr : (kind === 'llm' ? llm : omni);
        const descriptors: ProviderDescriptor[] = kind === 'asr' ? asrDescriptors : (kind === 'llm' ? llmDescriptors : omniDescriptors);
        for (const channel of channels) {
          const descriptor: ProviderDescriptor | undefined = descriptors.find((item: ProviderDescriptor) => item.providerType === channel.providerType);
          const model: string = (await Api.readCredential(this.modelAccountOf(kind), channel.id))?.trim() || descriptor?.defaultModel || '';
          const account: string = channel.providerType === 'volcengine' ? 'volcengine.access_key' :
            channel.providerType === 'iflytek' ? 'xfyun.api_key' : channel.providerType === 'tencent-cloud' ? 'tencent_cloud.secret_key' :
              kind === 'llm' ? 'ark.api_key' : kind + '.api_key';
          const hasKey: boolean = await Api.hasCredential(account, channel.id) ||
            (channel.providerType === 'volcengine' && await Api.hasCredential('volcengine.api_key', channel.id));
          const endpoint: string = (await Api.readCredential(this.endpointAccountOf(kind), channel.id))?.trim() || descriptor?.defaultEndpoint || '';
          // Core seeds provider metadata even on a fresh install. Metadata is not configuration.
          let configured: boolean = descriptor !== undefined && endpoint.length > 0 &&
            ModelConfiguration.validEndpoint(endpoint, kind === 'omni' ? 'asr' : kind) && model.length > 0 &&
            (!ModelConfiguration.keyRequired(descriptor, endpoint) || hasKey);
          const auth: string = descriptor?.authRequirement || '';
          if (kind === 'asr' && auth === 'volcengine') {
            const service: string = (await Api.readCredential('volcengine.service', channel.id)) || '';
            const mode: string = (await Api.readCredential('volcengine.auth_mode', channel.id)) || '';
            configured = service === 'agent_plan' || mode === 'api_key'
              ? await Api.hasCredential('volcengine.api_key', channel.id)
              : await Api.hasCredential('volcengine.app_key', channel.id) && await Api.hasCredential('volcengine.access_key', channel.id);
          } else if (kind === 'asr' && auth === 'xfyun') {
            configured = hasKey && await Api.hasCredential('xfyun.app_id', channel.id);
          } else if (kind === 'asr' && auth === 'tencent_cloud') {
            configured = hasKey && await Api.hasCredential('tencent_cloud.app_id', channel.id) &&
              await Api.hasCredential('tencent_cloud.secret_id', channel.id);
          } else if (kind === 'omni' && !hasKey) {
            const options: string = (await Api.readCredential('omni.realtime_options', channel.id)) || '{}';
            let headersAuth: boolean = false;
            try { headersAuth = (JSON.parse(options) as RealtimeAuthSelection).authMode === 'headers'; } catch (_) {}
            configured = configured && headersAuth && await Api.hasCredential('omni.extra_headers', channel.id);
          }
          summaries.push({ kind: kind, id: channel.id, model: model, hasKey: hasKey, configured: configured });
        }
      }
      if (!this.pageActive || generation !== this.loadGeneration) return;
      this.prefs = snapshot.preferences;
      this.status = status;
      if (status.pipelineMode === 'multimodal') this.previewOmni = false;
      this.asrChannels = asr;
      this.llmChannels = llm;
      this.omniChannels = omni;
      this.asrDescriptors = asrDescriptors;
      this.llmDescriptors = llmDescriptors;
      this.omniDescriptors = omniDescriptors;
      this.summaries = summaries;
      this.error = '';
    } catch (error) {
      if (generation === this.loadGeneration) this.error = (error as Error)?.message || this.t('加载失败');
    } finally {
      if (generation === this.loadGeneration) this.loading = false;
    }
  }

  private isMultimodal(): boolean {
    return this.previewOmni || this.status.pipelineMode === 'multimodal';
  }

  private async switchPipeline(multimodal: boolean): Promise<void> {
    const mode: string = multimodal ? 'multimodal' : 'traditional';
    if (this.pageBusy || this.loading || this.editorOpen) return;
    this.previewOmni = false;
    if (this.status.pipelineMode === mode) return;
    this.pageBusy = true;
    try {
      this.pendingPipeline = mode;
      const snapshot: SettingsSnapshot = await Api.writePipelineMode(mode);
      this.onPreferencesChanged();
      this.prefs = snapshot.preferences;
      const updated = await this.loadCredentialStatus(snapshot.preferences);
      if (this.reduceMotion) {
        this.status = updated;
      } else {
        this.getUIContext().animateTo({ duration: 240, curve: Curve.EaseOut }, () => {
          this.status = updated;
        });
      }
      this.error = '';
    } catch (error) {
      // A rejected activation must not prevent configuring the first omni channel.
      this.previewOmni = multimodal && this.platformDisabled(error as Object);
      this.error = this.previewOmni ? '' : (error as Error).message;
    } finally {
      this.pendingPipeline = '';
      this.pageBusy = false;
    }
  }

  private autoPolish(): boolean {
    return this.prefs.activeStylePackId !== 'builtin.raw' && this.prefs.defaultMode !== 'raw';
  }

  private async toggleAutoPolish(enabled: boolean): Promise<void> {
    if (this.pageBusy || this.loading || this.editorOpen || this.status.pipelineMode !== 'traditional' ||
      this.autoPolish() === enabled) return;
    this.pageBusy = true;
    try {
      // Raw bypasses the polisher; light is the built-in default when re-enabling.
      const snapshot: SettingsSnapshot = await Api.setDefaultPolishMode(enabled ? 'light' : 'raw');
      this.onPreferencesChanged();
      this.prefs = snapshot.preferences;
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.pageBusy = false;
    }
  }

  private activeOf(kind: string): string {
    if (kind === 'asr') return this.status.activeAsrProvider ?? '';
    if (kind === 'omni') return this.status.activeOmniProvider ?? '';
    return this.status.activeLlmProvider ?? '';
  }

  private channelsOf(kind: string): Channel[] {
    if (kind === 'asr') return this.asrChannels;
    if (kind === 'omni') return this.omniChannels;
    return this.llmChannels;
  }

  private descriptorsOf(kind: string): ProviderDescriptor[] {
    if (kind === 'asr') return this.asrDescriptors;
    if (kind === 'omni') return this.omniDescriptors;
    return this.llmDescriptors;
  }

  private kindLabel(kind: string): string {
    if (kind === 'asr') return this.t('语音识别');
    if (kind === 'omni') return this.t('多模态模型');
    return this.t('文字处理');
  }

  private channelSubtitle(channel: Channel, kind: string): string {
    const status: string = channel.lastTest ? '' : ' · ' + this.t('未测试');
    const summary: ChannelSummary | undefined = this.summaries.find((item: ChannelSummary) => item.kind === kind && item.id === channel.id);
    const model: string = summary?.model || this.t(Labels.provider(channel.providerType));
    return model + (summary?.hasKey ? ' · ' + this.t('已配置 Key') : '') + status +
      (channel.enabled ? '' : ' · ' + this.t('已停用'));
  }

  private providerOptions(kind: string): ProviderDescriptor[] {
    return this.descriptorsOf(kind).filter((descriptor: ProviderDescriptor) => {
      const auth: string = descriptor.authRequirement;
      return !UNSUPPORTED_PROVIDERS.includes(descriptor.providerType) && auth !== 'none' &&
        auth !== 'oauth' && (kind !== 'llm' || auth !== 'o_auth') && auth !== 'siwc' && (kind !== 'omni' ||
        !this.omniChannels.some((entry: Channel) => entry.providerType === descriptor.providerType));
    });
  }

  private fieldSpecs(kind: string, providerType: string): FieldSpec[] {
    const endpoint: FieldSpec = { label: '接口地址（Base URL）', account: this.endpointAccountOf(kind), secret: false,
      placeholder: '可选，留空使用服务商默认接入点' };
    const model: FieldSpec = { label: '模型名称', account: this.modelAccountOf(kind), secret: false,
      placeholder: '可选，留空使用服务商默认模型' };
    const keyHint: string = '保存到系统密钥库';
    if (kind === 'asr' && providerType === 'volcengine') {
      return [
        { label: '服务', account: 'volcengine.service', secret: false, placeholder: 'standard' },
        { label: '认证方式', account: 'volcengine.auth_mode', secret: false, placeholder: 'app_id_token' },
        { label: 'App ID（双凭据）', account: 'volcengine.app_key', secret: false, placeholder: '语音控制台 App ID' },
        { label: 'Access Token（双凭据）', account: 'volcengine.access_key', secret: true, placeholder: keyHint },
        { label: 'API Key（单密钥）', account: 'volcengine.api_key', secret: true, placeholder: keyHint },
        { label: 'Resource ID', account: 'volcengine.resource_id', secret: false,
          placeholder: '可选，留空使用服务默认资源' },
        model, endpoint
      ];
    }
    if (kind === 'asr' && (providerType === 'iflytek' || providerType === 'xfyun')) {
      return [
        { label: 'App ID', account: 'xfyun.app_id', secret: false, placeholder: '讯飞开放平台 App ID' },
        { label: 'API Key', account: 'xfyun.api_key', secret: true, placeholder: keyHint }, model, endpoint
      ];
    }
    if (kind === 'asr' && (providerType === 'tencent-cloud' || providerType === 'tencent')) {
      return [
        { label: 'App ID', account: 'tencent_cloud.app_id', secret: false, placeholder: '腾讯云 AppID' },
        { label: 'SecretId', account: 'tencent_cloud.secret_id', secret: false, placeholder: '腾讯云 API SecretId' },
        { label: 'SecretKey', account: 'tencent_cloud.secret_key', secret: true, placeholder: keyHint }, model, endpoint
      ];
    }
    const fields: FieldSpec[] = [
      { label: 'API Key', account: kind === 'llm' ? 'ark.api_key' : kind + '.api_key', secret: true, placeholder: keyHint },
      model, endpoint
    ];
    if (kind === 'asr' && providerType === 'bailian') {
      fields.push({ label: '识别协议', account: 'asr.advanced_config', secret: false, placeholder: '' });
      fields.push({ label: '热词表 ID', account: 'asr.vocabulary_id', secret: false, placeholder: 'vocab-…' });
    }
    if (kind === 'llm' && this.descriptorsOf(kind).find((item: ProviderDescriptor) => item.providerType === providerType)?.defaultRequestFormat) {
      fields.push({ label: '请求格式', account: 'ark.request_format', secret: false, placeholder: '' },
        { label: '思考模式', account: 'ark.messages_thinking', secret: false, placeholder: '' },
        { label: '最大输出 Token', account: 'ark.max_tokens', secret: false, placeholder: '8192' },
        { label: '思考预算', account: 'ark.thinking_budget', secret: false, placeholder: '1024' });
      if (['ark', 'openai'].includes(providerType)) {
        fields.push({ label: '快速模式', account: 'ark.service_tier', secret: false, placeholder: '' });
      }
      if (['custom', 'custom_responses', 'custom_messages'].includes(providerType)) {
        fields.push({ label: '采样温度', account: 'ark.temperature', secret: false, placeholder: '0 – 2' });
      }
    }
    return fields;
  }

  private editorBusy(): boolean {
    return this.editorSaving || this.editorTesting || this.editorLoadingModels || this.editorLoadingFields;
  }

  private currentEditor(generation: number): boolean {
    return this.pageActive && this.editorOpen && this.editorGeneration === generation;
  }

  private resetEditor(): void {
    this.editorChannelId = '';
    this.editorProviderType = '';
    this.editorName = '';
    this.editorOriginalName = '';
    this.editorEnabled = true;
    this.editorSaving = false;
    this.editorTesting = false;
    this.editorLoadingFields = false;
    this.editorFieldsReady = false;
    this.editorTest = 'idle';
    this.editorTestNote = '';
    this.editorModels = [];
    this.editorLoadingModels = false;
    this.editorEndpointSeed = '';
    this.editorModelSeed = '';
    this.editorService = '';
    this.editorAuthMode = '';
    this.editorConfirmDelete = false;
    this.providerPickerOpen = false;
    this.editorError = '';
    this.drafts.clear();
    this.savedFields.clear();
    this.savedSecrets.clear();
  }

  private beginEditor(kind: string): boolean {
    if (this.editorOpen || Nav.blocked() || this.pageBusy || this.loading) return false;
    this.editorGeneration++;
    this.resetEditor();
    this.editorKind = kind;
    this.editorOpen = true;
    Nav.acquireOverlay('credentials-editor');
    return true;
  }

  private openLocalProvider(): void {
    const existing = this.llmChannels.find((channel: Channel) => channel.providerType === 'lmstudio');
    if (existing) {
      this.openEdit('llm', existing);
    } else if (!this.llmDescriptors.some((item: ProviderDescriptor) => item.providerType === 'lmstudio')) {
      notify(this.t('当前服务未提供 LM Studio'));
    } else if (this.beginEditor('llm')) {
      this.chooseProvider('lmstudio');
    }
  }

  private openCreate(kind: string): void {
    if (kind === 'omni' ? !this.isMultimodal() :
      (this.status.pipelineMode !== 'traditional' || (kind !== 'asr' && kind !== 'llm'))) return;
    if (this.beginEditor(kind)) {
      this.editorStep = 'pick';
      const options: ProviderDescriptor[] = this.providerOptions(kind);
      if (options.length > 0) this.chooseProvider(options[0].providerType);
    }
  }

  private async openEdit(kind: string, channel: Channel): Promise<void> {
    if (!this.beginEditor(kind)) return;
    this.editorStep = 'edit';
    this.editorChannelId = channel.id;
    this.editorProviderType = channel.providerType;
    this.editorName = channel.name;
    this.editorOriginalName = channel.name;
    this.editorEnabled = channel.enabled !== false;
    this.editorTest = channel.lastTest ? (channel.lastTest.ok ? 'ok' : 'fail') : 'idle';
    this.editorTestNote = this.testNote(channel.lastTest);
    await this.loadEditorFields();
  }

  private async loadEditorFields(): Promise<void> {
    const generation: number = this.editorGeneration;
    const id: string = this.editorChannelId;
    const kind: string = this.editorKind;
    if (id.length === 0 || this.editorBusy()) return;
    this.editorLoadingFields = true;
    this.editorError = '';
    try {
      for (const spec of this.fieldSpecs(kind, this.editorProviderType)) {
        if (spec.secret) {
          const saved: boolean = await Api.hasCredential(spec.account, id);
          if (!this.currentEditor(generation)) return;
          if (saved) this.savedSecrets.add(spec.account);
        } else {
          const value: string = (await Api.readCredential(spec.account, id)) ?? '';
          if (!this.currentEditor(generation)) return;
          this.savedFields.set(spec.account, value);
        }
      }
      this.editorEndpointSeed = this.savedFields.get(this.endpointAccountOf(kind)) ?? '';
      this.editorModelSeed = this.savedFields.get(this.modelAccountOf(kind)) ?? '';
      this.editorService = this.savedFields.get('volcengine.service') ?? '';
      this.editorAuthMode = this.savedFields.get('volcengine.auth_mode') ?? '';
      this.editorFieldsReady = true;
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorLoadingFields = false;
    }
  }

  private onOverlayBack(): void {
    if (this.editorOpen) this.closeEditor();
  }

  private closeEditor(): void {
    if (this.editorSaving || this.editorTesting) return;
    if (this.providerPickerOpen) { this.providerPickerOpen = false; return; }
    if (this.editorConfirmDelete) { this.editorConfirmDelete = false; return; }
    const savedChannel: boolean = this.editorChannelId.length > 0;
    this.finishClose();
    if (savedChannel && this.pageActive) this.reload();
  }

  private finishClose(): void {
    this.editorGeneration++;
    this.editorOpen = false;
    // Invalidate requests now; keep the visible snapshot throughout native exit.
  }

  private editorDisappeared(): void {
    if (this.editorOpen) return;
    this.resetEditor();
    Nav.releaseOverlay('credentials-editor');
  }

  // Picking only updates the local form. A new channel has no ID until Save.
  private chooseProvider(providerType: string): void {
    if (!this.editorOpen || this.editorChannelId.length > 0 || this.editorBusy()) return;
    this.providerPickerOpen = false;
    if (this.editorProviderType !== providerType) {
      this.drafts.clear();
      this.editorService = '';
      this.editorAuthMode = '';
      this.editorModels = [];
      this.editorEndpointSeed = '';
      this.editorModelSeed = '';
    }
    this.editorProviderType = providerType;
    const descriptor: ProviderDescriptor | undefined = this.providerOptions(this.editorKind)
      .find((item: ProviderDescriptor) => item.providerType === providerType);
    if (descriptor !== undefined) {
      this.updateDraft(this.endpointAccountOf(this.editorKind), descriptor.defaultEndpoint ?? '');
      this.updateDraft(this.modelAccountOf(this.editorKind), descriptor.defaultModel ?? '');
    }
    this.editorName = Labels.provider(providerType);
    this.editorFieldsReady = true;
    this.editorStep = 'edit';
  }

  private fieldEdits(): FieldEdit[] {
    const edits: FieldEdit[] = [];
    for (const spec of this.visibleFields()) {
      const value: string | undefined = this.drafts.get(spec.account)?.trim();
      if (value === undefined) continue;
      if (spec.secret ? value.length > 0 : value !== (this.savedFields.get(spec.account) ?? '')) {
        edits.push({ account: spec.account, value: value, secret: spec.secret });
      }
    }
    return edits;
  }

  private async writeFields(id: string, edits: FieldEdit[], generation: number): Promise<void> {
    for (const edit of edits) {
      if (!this.currentEditor(generation)) return;
      await Api.setCredential(edit.account, edit.value, id);
      if (!this.currentEditor(generation)) return;
      // Keep saved secret *presence*, not the value, in the editor's seed cache.
      if (edit.secret) {
        this.savedSecrets.add(edit.account);
      } else {
        this.savedFields.set(edit.account, edit.value);
      }
      this.drafts.delete(edit.account);
    }
  }

  private async saveEditor(): Promise<void> {
    if (!this.editorOpen || !this.editorFieldsReady || this.editorBusy()) return;
    const generation: number = this.editorGeneration;
    const kind: string = this.editorKind;
    const provider: string = this.editorProviderType;
    const name: string = this.editorName.trim() || Labels.provider(provider);
    const validation: string = this.validationMessage();
    if (validation.length > 0) { this.editorError = validation; return; }
    const edits: FieldEdit[] = this.fieldEdits();
    let id: string = this.editorChannelId;
    this.editorSaving = true;
    this.editorError = '';
    try {
      if (id.length === 0) {
        const channel: Channel = await Api.createChannel(kind, provider, name);
        if (!this.currentEditor(generation)) return;
        id = channel.id;
        // If a credential write fails, retry Save against this id, not a second channel.
        this.editorChannelId = id;
        this.editorOriginalName = channel.name;
      } else if (name !== this.editorOriginalName) {
        await Api.renameChannel(kind, id, name);
        if (!this.currentEditor(generation)) return;
        this.editorOriginalName = name;
      }
      await this.writeFields(id, edits, generation);
      if (!this.currentEditor(generation)) return;
      this.finishClose();
      notify(this.t('已保存渠道配置'));
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorSaving = false;
    }
  }

  private canUseSavedChannel(): boolean {
    return this.editorOpen && this.editorFieldsReady && this.editorChannelId.length > 0 && !this.editorBusy();
  }

  /** Tests the saved channel, applying any changed connection fields first. */
  private async runTest(): Promise<void> {
    if (!this.canUseSavedChannel()) return;
    const validation: string = this.validationMessage();
    if (validation.length > 0) { this.editorError = validation; return; }
    const generation: number = this.editorGeneration;
    const kind: string = this.editorKind;
    const id: string = this.editorChannelId;
    this.editorTesting = true;
    this.editorTest = 'testing';
    this.editorTestNote = '';
    this.editorError = '';
    try {
      await this.writeFields(id, this.fieldEdits(), generation);
      if (!this.currentEditor(generation)) return;
      const started: number = Date.now();
      let ok: boolean = false;
      let detail: string = '';
      try {
        ok = await Api.validateChannel(kind, id);
      } catch (error) {
        detail = (error as Error).message;
      }
      if (!this.currentEditor(generation)) return;
      const latency: number = Date.now() - started;
      await Api.recordChannelTest(kind, id, ok, latency, ok ? '' : '校验未通过');
      if (!this.currentEditor(generation)) return;
      this.editorTest = ok ? 'ok' : 'fail';
      this.editorTestNote = ok ? this.t('连接通过') + ' · ' + latency.toString() + ' ms'
        : (detail.length > 0 ? detail : this.t('连接失败：请检查密钥、接入点与模型名'));
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) {
        this.editorTest = 'fail';
        this.editorTestNote = (error as Error).message;
      }
    } finally {
      if (this.currentEditor(generation)) this.editorTesting = false;
    }
  }

  private async activateChannel(kind: string, channel: Channel): Promise<void> {
    if (this.pageBusy || this.loading || this.editorOpen || !channel.enabled ||
      (channel.id === this.activeOf(kind) && (kind !== 'asr' || this.prefs.harmonySystemSpeechEnabled === false))) return;
    this.pageBusy = true;
    try {
      if (kind === 'asr') {
        await Api.activateAsrProvider(channel.id);
        this.prefs = (await Api.writeBool('/harmonySystemSpeechEnabled', false)).preferences;
      }
      else if (kind === 'omni') await Api.activateOmniProvider(channel.id);
      else await Api.activateLlmProvider(channel.id);
      this.onPreferencesChanged();
      notify(this.t('已设为当前使用'));
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.pageBusy = false;
    }
  }

  private currentDescriptor(): ProviderDescriptor | undefined {
    return this.descriptorsOf(this.editorKind).find((d: ProviderDescriptor) => d.providerType === this.editorProviderType);
  }

  private presetEndpoints(): EndpointPreset[] {
    return this.currentDescriptor()?.endpointPresets ?? [];
  }

  private availableModels(): string[] {
    const descriptor: ProviderDescriptor | undefined = this.currentDescriptor();
    const models: string[] = this.editorModels.concat(descriptor?.staticModels ?? [], [descriptor?.defaultModel ?? '']);
    const unique: string[] = [];
    for (const model of models) {
      const value: string = model.trim();
      if (value.length > 0 && !unique.includes(value)) unique.push(value);
    }
    return unique;
  }

  private modelOptions(): SelectOption[] {
    return this.availableModels().map((model: string): SelectOption => ({ value: model }));
  }

  private selectedModelIndex(): number {
    return this.availableModels().indexOf(this.editorModelSeed.trim());
  }

  private selectModel(index: number): void {
    const models: string[] = this.availableModels();
    if (index < 0 || index >= models.length || this.editorBusy()) return;
    this.updateDraft(this.modelAccountOf(this.editorKind), models[index]);
  }

  private updateDraft(account: string, value: string): void {
    this.drafts.set(account, value);
    this.draftRevision++;
    this.editorError = '';
    this.editorTest = 'idle';
    this.editorTestNote = '';
    if (account === this.modelAccountOf(this.editorKind)) this.editorModelSeed = value;
    if (account === this.endpointAccountOf(this.editorKind)) this.editorEndpointSeed = value;
    if (account === 'volcengine.service') this.editorService = value;
    if (account === 'volcengine.auth_mode') this.editorAuthMode = value;
  }

  private endpointAccountOf(kind: string): string {
    return kind === 'llm' ? 'ark.endpoint' : kind + '.endpoint';
  }

  private modelAccountOf(kind: string): string {
    return kind === 'llm' ? 'ark.model_id' : kind + '.model';
  }

  private fieldSeed(spec: FieldSpec): string {
    if (this.drafts.has(spec.account)) return this.drafts.get(spec.account) ?? '';
    if (spec.secret) return '';
    if (spec.account === this.endpointAccountOf(this.editorKind)) return this.editorEndpointSeed;
    if (spec.account === this.modelAccountOf(this.editorKind)) return this.editorModelSeed;
    return this.savedFields.get(spec.account) ?? '';
  }

  private async fetchModels(): Promise<void> {
    if (!this.canUseSavedChannel()) return;
    const validation: string = this.validationMessage(true);
    if (validation.length > 0) { this.editorError = validation; return; }
    const generation: number = this.editorGeneration;
    const kind: string = this.editorKind;
    const id: string = this.editorChannelId;
    const edits: FieldEdit[] = this.fieldEdits();
    if (edits.length > 0) {
      // Model discovery writes connection settings but does not validate them.
      this.editorTest = 'idle';
      this.editorTestNote = '';
    }
    this.editorLoadingModels = true;
    this.editorError = '';
    try {
      await this.writeFields(id, edits, generation);
      if (!this.currentEditor(generation)) return;
      const models: string[] = await Api.listModels(kind, id);
      if (!this.currentEditor(generation)) return;
      this.editorModels = models;
      notify(models.length > 0 ? this.t('已拉取模型') + ' · ' + models.length.toString() : this.t('该服务商未返回可选模型'));
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorLoadingModels = false;
    }
  }

  private async toggleChannelEnabled(kind: string, channel: Channel): Promise<void> {
    if (this.pageBusy || this.loading || this.editorOpen || this.testingKeys.length > 0) return;
    this.pageBusy = true;
    try {
      await Api.setChannelEnabled(kind, channel.id, !channel.enabled);
      if (!this.pageActive) return;
      await this.reload();
    } catch (error) {
      if (this.pageActive) this.error = (error as Error).message;
    } finally {
      this.pageBusy = false;
    }
  }

  private async toggleEditorEnabled(enabled: boolean): Promise<void> {
    if (!this.canUseSavedChannel()) return;
    const generation: number = this.editorGeneration;
    this.editorSaving = true;
    this.editorError = '';
    try {
      await Api.setChannelEnabled(this.editorKind, this.editorChannelId, enabled);
      if (!this.currentEditor(generation)) return;
      this.editorEnabled = enabled;
      notify(this.t(enabled ? '已启用该渠道' : '已停用该渠道'));
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorSaving = false;
    }
  }

  private async deleteEditorChannel(): Promise<void> {
    if (!this.canUseSavedChannel()) return;
    const generation: number = this.editorGeneration;
    this.editorSaving = true;
    this.editorError = '';
    try {
      const kind: string = this.editorKind;
      const id: string = this.editorChannelId;
      await Api.deleteChannel(kind, id);
      if (!this.currentEditor(generation)) return;
      // Animate only after Core + the system vault acknowledge the fixed deletion target.
      this.getUIContext().animateTo({ duration: this.reduceMotion ? 0 : Motion.quick, curve: Curve.EaseOut }, () => {
        if (kind === 'asr') this.asrChannels = this.asrChannels.filter((channel: Channel) => channel.id !== id);
        else if (kind === 'omni') this.omniChannels = this.omniChannels.filter((channel: Channel) => channel.id !== id);
        else this.llmChannels = this.llmChannels.filter((channel: Channel) => channel.id !== id);
      });
      this.finishClose();
      notify(this.t('已删除渠道'));
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorSaving = false;
    }
  }

  private t(text: string): string { return I18n.t(text, this.uiLanguage); }

  private displayName(channel: Channel): string {
    const provider: string = Labels.provider(channel.providerType);
    return !channel.name || channel.name === provider ? this.t(provider) : channel.name;
  }

  private effectiveField(account: string): string {
    if (this.draftRevision < 0) return '';
    return (this.drafts.get(account) ?? this.savedFields.get(account) ?? '').trim();
  }

  private hasField(account: string): boolean {
    return this.effectiveField(account).length > 0 || this.savedSecrets.has(account);
  }

  private validationMessage(discovery: boolean = false): string {
    // Reading the revision makes Map-backed drafts reactive in ArkUI.
    if (this.draftRevision < 0) return '';
    const descriptor: ProviderDescriptor | undefined = this.currentDescriptor();
    if (descriptor === undefined) return this.t('请选择提供商');
    const endpoint: string = this.effectiveField(this.endpointAccountOf(this.editorKind)) || descriptor.defaultEndpoint || '';
    const model: string = this.effectiveField(this.modelAccountOf(this.editorKind)) || descriptor.defaultModel || '';
    const auth: string = descriptor.authRequirement;
    // Native ASR adapters derive their protocol/model internally; endpoint/model overrides are optional.
    const nativeAsr: boolean = this.editorKind === 'asr' && ['volcengine', 'xfyun', 'tencent_cloud'].includes(auth);
    if ((!nativeAsr && endpoint.length === 0) ||
      (endpoint.length > 0 && !ModelConfiguration.validEndpoint(endpoint, this.editorKind))) {
      return this.t('请输入有效的接口地址');
    }
    if (!nativeAsr && !discovery && model.length === 0) return this.t('模型名称不能为空');
    if (this.editorKind === 'llm') {
      const temp: string = this.effectiveField('ark.temperature');
      if (temp && (!/^\d+(\.\d+)?$/.test(temp) || Number(temp) > 2)) return this.t('采样温度应在 0 到 2 之间');
      if (this.requestFormat() === 'messages') {
        const max: string = this.effectiveField('ark.max_tokens') || '8192';
        const budget: string = this.effectiveField('ark.thinking_budget') || '1024';
        if (!/^\d+$/.test(max) || Number(max) < 1 || Number(max) > 4294967295) return this.t('请输入有效的最大输出 Token');
        if (this.effectiveField('ark.messages_thinking') === 'budget' &&
          (!/^\d+$/.test(budget) || Number(budget) < 1024 || Number(budget) >= Number(max))) {
          return this.t('思考预算须至少为 1024 且小于最大输出 Token');
        }
      }
    }
    if (auth === 'volcengine') {
      const single: boolean = this.editorService === 'agent_plan' || this.editorAuthMode === 'api_key';
      if (single ? !this.hasField('volcengine.api_key') :
        (!this.hasField('volcengine.app_key') || !this.hasField('volcengine.access_key'))) return this.t('请填写所需凭据');
    } else if (auth === 'xfyun') {
      if (!this.hasField('xfyun.app_id') || !this.hasField('xfyun.api_key')) return this.t('请填写所需凭据');
    } else if (auth === 'tencent_cloud') {
      if (!this.hasField('tencent_cloud.app_id') || !this.hasField('tencent_cloud.secret_id') ||
        !this.hasField('tencent_cloud.secret_key')) return this.t('请填写所需凭据');
    } else if (ModelConfiguration.keyRequired(descriptor, endpoint) &&
      !this.hasField(this.editorKind === 'llm' ? 'ark.api_key' : this.editorKind + '.api_key')) {
      return this.t('请填写 API Key');
    }
    return '';
  }

  private bailianConfig(): Record<string, Object> | undefined {
    try {
      const config = JSON.parse(this.effectiveField('asr.advanced_config') || '{}') as Record<string, Object>;
      if (!config || typeof config !== 'object' || Array.isArray(config)) return undefined;
      if (config.bailianProtocol !== undefined && !BAILIAN_PROTOCOLS.includes(config.bailianProtocol as string)) return undefined;
      return config;
    } catch { return undefined; }
  }

  private bailianProtocol(): string {
    return (this.bailianConfig()?.bailianProtocol as string) ?? 'auto';
  }

  private setBailianProtocol(index: number): void {
    const config = this.bailianConfig();
    if (!config || index < 0 || index >= BAILIAN_PROTOCOLS.length) return;
    const next: Record<string, Object> = {};
    for (const key of Object.keys(config)) {
      if (key !== 'bailianProtocol') next[key] = config[key];
    }
    if (index !== 0) next.bailianProtocol = BAILIAN_PROTOCOLS[index];
    this.updateDraft('asr.advanced_config', JSON.stringify(next));
  }

  private requestFormat(): string {
    return this.effectiveField('ark.request_format') || this.currentDescriptor()?.defaultRequestFormat || 'chat_completions';
  }

  private visibleFields(): FieldSpec[] {
    if (this.draftRevision < 0) return [];
    return this.fieldSpecs(this.editorKind, this.editorProviderType).filter((spec: FieldSpec) => {
      const single: boolean = this.editorService === 'agent_plan' || this.editorAuthMode === 'api_key';
      if (spec.account === 'asr.vocabulary_id') {
        const protocol: string = this.bailianProtocol();
        if (protocol !== 'auto') return protocol === 'dashscope-realtime';
        const model: string = this.editorModelSeed.trim() || this.currentDescriptor()?.defaultModel || '';
        return !model || model === 'qwen-audio-3.0-asr-flash-streaming' || model.startsWith('fun-asr-realtime') ||
          model.startsWith('paraformer-realtime') || model.startsWith('sensevoice-realtime');
      }
      if (spec.account === 'ark.service_tier') return this.editorProviderType === 'ark' || this.requestFormat() !== 'messages';
      if (spec.account === 'ark.messages_thinking' || spec.account === 'ark.max_tokens') return this.requestFormat() === 'messages';
      if (spec.account === 'ark.thinking_budget') return this.requestFormat() === 'messages' && this.effectiveField('ark.messages_thinking') === 'budget';
      if (spec.account === 'volcengine.auth_mode') return this.editorService !== 'agent_plan';
      if (spec.account === 'volcengine.api_key') return single;
      if (spec.account === 'volcengine.app_key' || spec.account === 'volcengine.access_key') return !single;
      return true;
    });
  }

  private configuredChannel(kind: string, channel: Channel): boolean {
    return this.summaries.some((summary: ChannelSummary) => summary.kind === kind && summary.id === channel.id && summary.configured);
  }

  /** Probe the saved channel through N-API/Core without changing the active provider or credentials. */
  private testNote(test?: ChannelTest | null): string {
    if (!test) return '';
    const status: string = this.t(test.ok ? '连接测试通过' : '连接测试失败');
    const latency: string = typeof test.latencyMs === 'number' ? ' · ' + test.latencyMs + ' ms' : '';
    const time: string = test.at ? ' · ' + new Date(test.at * 1000).toLocaleString() : '';
    return status + latency + time + (test.ok ? '' : '\n' + this.t('连接失败：请检查密钥、接入点与模型名'));
  }

  private async testChannel(kind: string, channel: Channel): Promise<void> {
    const key: string = kind + ':' + channel.id;
    if (this.testingKeys.includes(key) || this.pageBusy || this.loading || this.editorOpen) return;
    this.testingKeys = this.testingKeys.concat([key]);
    const started: number = Date.now();
    try {
      let ok: boolean = false;
      try {
        ok = await Api.validateChannel(kind, channel.id);
      } catch (_) {
        // Transport/authentication failures are persisted like negative probe results.
      }
      const latency: number = Date.now() - started;
      const result: ChannelTest = { ok, latencyMs: latency, at: Math.floor(Date.now() / 1000) };
      try {
        await Api.recordChannelTest(kind, channel.id, ok, latency, ok ? '' : 'validation_failed');
      } catch (_) {
        // Preserve the local result even when storage is unavailable.
      }
      const channels: Channel[] = this.channelsOf(kind).slice();
      const current: Channel | undefined = channels.find((item: Channel) => item.id === channel.id);
      if (!current) return;
      current.lastTest = result;
      if (kind === 'asr') this.asrChannels = channels;
      else if (kind === 'omni') this.omniChannels = channels;
      else this.llmChannels = channels;
    } finally {
      this.testingKeys = this.testingKeys.filter((item: string) => item !== key);
    }
  }

  private cloudChannels(kind: string): Channel[] {
    return this.channelsOf(kind).filter((channel: Channel) => !UNSUPPORTED_PROVIDERS.includes(channel.providerType) &&
      this.configuredChannel(kind, channel));
  }

  private openDelete(kind: string, channel: Channel): void {
    if (!this.beginEditor(kind)) return;
    this.editorChannelId = channel.id;
    this.editorKind = kind;
    this.editorName = channel.name;
    this.editorFieldsReady = true;
    this.editorStep = 'delete';
  }

  // ── Page ───────────────────────────────────────────────────────────────────

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        PageScaffold({ title: this.t('大模型配置'), showHeader: this.route !== 'settings-advanced',
          subtitle: '', gap: Space.md, actionLabel: this.t('刷新'),
          actionSymbol: 'refresh', onAction: () => {
            if (!this.pageBusy && !this.loading && !this.editorOpen) this.reload();
          } }) {
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => { this.reload(); } })
          }
          this.statusCard()
          SettingsSection({ title: this.t('本地模型供应商') }) {
            RowItem({ title: 'LM Studio', subtitle: this.t('接口地址（Base URL）') + ' · ' + this.t('模型名称'),
              showDivider: false, onTap: () => this.openLocalProvider() })
              .enabled(!this.loading && !this.pageBusy)
          }
          if (this.isMultimodal()) {
            Column({ space: Space.md }) {
              this.audioSummary()
              this.channelGroup('omni')
            }.width('100%').transition(this.pipelineTransition(12))
          } else if (this.status.pipelineMode === 'traditional') {
            Column({ space: Space.md }) {
              this.channelGroup('asr')
              this.channelGroup('llm')
            }.width('100%').transition(this.pipelineTransition(-12))
          }
        }
      }
      .width('100%')
      .height('100%')
      .constraintSize({ maxWidth: Layout.contentMax(this.bp) })
      .enabled(!this.editorOpen)

    }
    .width('100%')
    .height('100%')
    .bindSheet($$this.editorOpen, this.editorCard, {
      preferType: Layout.isWide(this.bp) ? SheetType.CENTER : SheetType.BOTTOM,
      width: Layout.isWide(this.bp) ? 560 : '100%',
      height: this.editorStep === 'delete' ? SheetSize.FIT_CONTENT : '90%',
      backgroundColor: this.editorStep === 'delete' ? Color.Transparent : Palette.bgElevated(),
      maskColor: Palette.scrim(),
      radius: LengthMetrics.vp(this.editorStep === 'delete' ? 0 : Radius.settingsSheet), dragBar: false, showClose: false,
      enableOutsideInteractive: false,
      onWillDismiss: () => this.closeEditor(),
      onDisappear: () => this.editorDisappeared()
    })

  }

  private pipelineSelected(multimodal: boolean): boolean {
    return (this.pendingPipeline ? this.pendingPipeline === 'multimodal' : this.isMultimodal()) === multimodal;
  }

  @Builder
  pipelineChoice(multimodal: boolean) {
    Button(this.t(multimodal ? '多模态模型' : '传统模式'), { type: ButtonType.Normal })
      .layoutWeight(1).height(36).borderRadius(18).backgroundColor(Color.Transparent)
      .fontSize(Type.caption).fontColor(this.pipelineSelected(multimodal) ? Palette.text1() : Palette.text2())
      .accessibilitySelected(this.pipelineSelected(multimodal))
      .onClick(() => this.switchPipeline(multimodal))
  }

  @Builder
  statusCard() {
    SettingsSection({ title: this.t('处理管线') }) {
      Column({ space: 14 }) {
        if (this.status.pipelineMode === 'deepseek') {
          Text(this.t('当前为 DeepSeek 管线，请先选择传统模式或多模态模型以切换。'))
            .fontSize(Type.caption).fontColor(Palette.text2())
        }
        if (this.isMultimodal() || this.status.pipelineMode === 'traditional') {
          Stack({ alignContent: Alignment.Start }) {
            Column().width('50%').height(36).borderRadius(18).backgroundColor(Palette.controlSelected())
              .translate({ x: this.pipelineSelected(true) ? '100%' : '0%' })
              .animation({ duration: this.reduceMotion ? 0 : 220, curve: Curve.EaseOut })
            Row() {
              this.pipelineChoice(false)
              this.pipelineChoice(true)
            }.width('100%')
          }.width('100%').padding(3).borderRadius(21).backgroundColor(Palette.control())
            .enabled(!this.pageBusy && !this.loading)
            .id('credentials-pipeline-mode')
        } else if (this.loading) {
          LoadingProgress().width(24).height(24)
        } else if (this.error.length === 0) {
          Row({ space: 12 }) {
            Button(this.t('传统模式')).onClick(() => this.switchPipeline(false))
            Button(this.t('多模态模型')).onClick(() => this.switchPipeline(true))
          }.enabled(!this.pageBusy)
        }
        if (this.previewOmni && this.status.pipelineMode !== 'multimodal') {
          Button(this.t('多模态尚未启用，配置后重试')).onClick(() => this.switchPipeline(true))
        }
        if (!this.previewOmni && this.status.pipelineMode === 'traditional') {
          Divider().color(Palette.line()).strokeWidth(0.5).opacity(0.55)
          Row({ space: 12 }) {
            Column({ space: 3 }) {
              Text(this.t('自动润色')).fontSize(16).fontWeight(500).fontColor(Palette.text1())
              Text(this.t('语音转写后自动优化表达')).fontSize(Type.caption).fontColor(Palette.text3())
            }.alignItems(HorizontalAlign.Start).layoutWeight(1)
            Button({ type: ButtonType.Capsule }) {
              Stack({ alignContent: Alignment.Start }) {
                Column().width(27).height(27).borderRadius(14).backgroundColor(Color.White)
                  .shadow({ radius: 5, offsetY: 2, color: '#33000000' })
                  .translate({ x: this.autoPolish() ? 20 : 0 })
                  .animation({ duration: this.reduceMotion ? 0 : 200, curve: Curve.EaseOut })
              }.width(51).height(31).padding(2)
            }.width(51).height(31).padding(0).borderRadius(16).clip(true)
              .backgroundColor(this.autoPolish() ? Palette.accent() : $r('app.color.c_settings_switch_off'))
              .accessibilityText(this.t('自动润色')).accessibilityChecked(this.autoPolish())
              .onClick(() => this.toggleAutoPolish(!this.autoPolish()))
          }.width('100%').enabled(!this.pageBusy && !this.loading)
        }
      }
      .width('100%').padding(16)
    }
  }

  private pipelineTransition(offset: number): TransitionEffect {
    return this.reduceMotion ? TransitionEffect.IDENTITY :
      TransitionEffect.OPACITY.combine(TransitionEffect.translate({ x: offset }));
  }

  @Builder
  audioSummary() {
      SettingsSection({ title: this.t('多模态音频直出') }) {
        Column({ space: 6 }) {
          Text(this.t('端到端音频理解与润色')).fontSize(Type.label).fontWeight(600).fontColor(Palette.text1())
            .width('100%')
          Text(this.t('音频直接输入下方多模态模型完成转写与风格润色，无需独立语音识别阶段。'))
            .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
        }.padding(16).width('100%')
      }
  }

  @Builder
  channelGroup(kind: string) {
    SettingsSection({ title: this.kindLabel(kind) }) {
      Column() {
        if (this.cloudChannels(kind).length === 0 && kind !== 'asr') {
          RowItem({ title: this.loading ? this.t('读取中…') : this.t('还没有提供商'),
            subtitle: this.t('添加一个服务商并保存配置。'), showDivider: true })
        }
        ForEach(this.cloudChannels(kind), (channel: Channel, index: number) => {
          Column() {
            Row() {
              Column() {
                RowItem({ localize: false,
                  title: this.displayName(channel),
                  subtitle: this.channelSubtitle(channel, kind),
                  value: channel.id === this.activeOf(kind) && channel.enabled &&
                    (kind !== 'asr' || this.prefs.harmonySystemSpeechEnabled === false) ? '✓' : '', valueAccent: true,
                  showChevron: false, showDivider: false,
                  onTap: () => { if (channel.enabled && !this.pageBusy && !this.loading) this.activateChannel(kind, channel); } })
              }
              .layoutWeight(1)
              TextButton({ label: this.t(this.testingKeys.includes(kind + ':' + channel.id) ? '测试中' : '测试渠道'),
                onTap: () => this.testChannel(kind, channel) })
                .enabled(!this.testingKeys.includes(kind + ':' + channel.id) && !this.pageBusy && !this.loading)
                .id('credentials-test-' + kind + '-' + channel.id)
              TextButton({ label: this.t(channel.enabled ? '停用渠道' : '启用渠道'),
                onTap: () => this.toggleChannelEnabled(kind, channel) })
                .enabled(this.testingKeys.length === 0 && !this.pageBusy && !this.loading)
                .id('credentials-toggle-' + kind + '-' + channel.id)
              IconButton({ symbol: 'edit', onTap: () => this.openEdit(kind, channel) })
                .enabled(!this.testingKeys.includes(kind + ':' + channel.id) && !this.pageBusy && !this.loading)
                .accessibilityText(this.t('配置提供商') + ': ' + channel.name)
                .id('credentials-edit-' + kind + '-' + channel.id)
              IconButton({ symbol: 'close', onTap: () => this.openDelete(kind, channel) })
                .enabled(!this.testingKeys.includes(kind + ':' + channel.id) && !this.pageBusy && !this.loading)
                .accessibilityText(this.t('删除提供商') + ': ' + channel.name)
            }
            .width('100%')
            .padding({ right: Space.sm })
            if (channel.lastTest && !this.testingKeys.includes(kind + ':' + channel.id)) {
              Text(this.testNote(channel.lastTest)).width('100%').fontSize(Type.caption)
                .fontColor(channel.lastTest.ok ? Palette.text2() : Palette.danger())
                .padding({ left: Space.md, right: Space.md, bottom: Space.sm })
                .id('credentials-channel-test-result-' + kind + '-' + channel.id)
            }
            if (index < this.cloudChannels(kind).length) {
              Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md, right: Space.md })
            }
          }
          .width('100%')
          .transition(TransitionEffect.OPACITY)
        }, (channel: Channel) => kind + '-' + channel.id + ':' + JSON.stringify(channel.lastTest))
        Button({ type: ButtonType.Normal }) {
          Row() {
            Text(kind === 'omni' ? this.t('添加多模态提供商') : this.t('+ 添加提供商')).fontSize(Type.formValue).fontWeight(500).fontColor(Palette.accent()).layoutWeight(1)
            Text('›').fontSize(Type.cardTitle).fontColor(Palette.text3())
          }.width('100%').padding({ left: 16, right: 16, top: 14, bottom: 14 })
        }.width('100%').backgroundColor(Color.Transparent).borderRadius(0)
          .id('credentials-add-' + kind).enabled(!this.pageBusy && !this.loading)
          .onClick(() => this.openCreate(kind))
      }
      .width('100%')
    }
  }

  @Builder
  editorCard() {
    if (this.editorStep === 'delete') {
      SettingsActionSheet({ title: this.t('删除提供商？'), message: this.editorName + '\n' + this.t('将删除这个渠道及其本机凭据，此操作不可撤销。'),
        label: this.t('删除'), busy: this.editorBusy(), onConfirm: () => this.deleteEditorChannel(),
        onCancel: () => this.closeEditor() })
      if (this.editorError.length > 0) {
        Text(this.editorError).fontSize(Type.caption).fontColor(Palette.danger()).padding(16)
      }
    } else {
    Column() {
      SettingsSheetHeader({ outlined: true, title: this.editorChannelId.length > 0 ? this.t('配置提供商') :
        this.t(this.editorKind === 'omni' ? '添加多模态提供商' :
          (this.editorKind === 'asr' ? '添加语音识别提供商' : '添加文字处理提供商')),
        confirm: this.editorStep === 'edit', usable: !this.editorBusy(),
        confirmUsable: this.editorFieldsReady && this.validationMessage().length === 0,
        onClose: () => this.closeEditor(), onConfirm: () => this.saveEditor() })

      Scroll() {
        Column({ space: Space.md }) {
          if (this.editorStep === 'pick') {
            this.pickStep()
          } else if (this.editorLoadingFields) {
            Text(this.t('正在读取渠道配置…')).fontSize(Type.label).fontColor(Palette.text2())
          } else if (this.editorFieldsReady) {
            this.editStep()
          } else {
            ErrorNote({ message: this.editorError, onRetry: () => this.loadEditorFields() })
          }
        }
        .width('100%')
        .padding({ top: Space.md, bottom: Space.md })
        .alignItems(HorizontalAlign.Start)
      }
      .width('100%')
      .layoutWeight(1)
      .enabled(!this.editorBusy())
      .align(Alignment.Top)
      .scrollBar(BarState.Auto)

      if (this.editorFieldsReady && this.editorError.length > 0) {
        Text(this.editorError).fontSize(Type.label).lineHeight(Leading.label).fontColor(Palette.danger()).width('100%')
      }
      // Confirmation stays in the symmetric × / ✓ header, as in devAddProvider.
    }
    .id('credentials-editor')
    .width('100%')
    .height('100%')
    .padding({ left: 16, right: 16, top: 8, bottom: 24 })
    .backgroundColor(Palette.bgElevated())
    .alignItems(HorizontalAlign.Start)
    }
  }

  @Builder
  deleteSheet() {
    SettingsActionSheet({ title: this.t('删除提供商？'), message: this.t('将删除这个渠道及其本机凭据，此操作不可撤销。'),
      label: this.editorSaving ? this.t('正在删除…') : this.t('删除'), busy: this.editorBusy(),
      onConfirm: () => this.deleteEditorChannel(), onCancel: () => { this.editorConfirmDelete = false; } })
  }

  @Builder
  providerPicker() {
    Column() {
      SettingsSheetHeader({ outlined: true, title: this.t('选择提供商'), onClose: () => { this.providerPickerOpen = false; } })
      Scroll() {
        Column() {
          ForEach(this.providerOptions(this.editorKind), (descriptor: ProviderDescriptor) => {
            RowItem({ title: this.t(Labels.provider(descriptor.providerType)),
              subtitle: (descriptor.defaultModel ?? '') + ' · ' + (descriptor.defaultEndpoint ?? ''),
              value: descriptor.providerType === this.editorProviderType ? '✓' : '', valueAccent: true,
              showDivider: false, onTap: () => this.chooseProvider(descriptor.providerType) })
          }, (descriptor: ProviderDescriptor) => descriptor.providerType)
        }.width('100%').border({ width: 0.75, color: Palette.line(), radius: 16 })
          .clip(true)
      }.width('100%').constraintSize({ maxHeight: 360 }).scrollBar(BarState.Auto)
    }.width('100%').padding(8)
  }

  @Builder
  pickStep() {
    SectionTitle({ title: this.t('选择服务商'), hint: this.t(this.editorKind === 'omni'
      ? '每个服务商可配置一个全模态渠道。'
      : '选好服务商后填写名称、接入点和密钥。') })
    if (this.providerOptions(this.editorKind).length === 0) {
      EmptyHint({ symbol: 'list', title: this.t('没有可添加的服务商'), hint: this.t('可以返回编辑已有渠道，或刷新服务商列表。') })
    } else {
      Group() {
        Column() {
          ForEach(this.providerOptions(this.editorKind), (descriptor: ProviderDescriptor, index: number) => {
            RowItem({ title: this.t(Labels.provider(descriptor.providerType)), subtitle: descriptor.defaultModel ?? '',
              showChevron: true, showDivider: index < this.providerOptions(this.editorKind).length - 1,
              onTap: () => this.chooseProvider(descriptor.providerType) })
          }, (descriptor: ProviderDescriptor) => this.editorKind + '-pick-' + descriptor.providerType)
        }
        .width('100%')
      }
    }
  }

  @Builder
  modelPicker() {
    Column({ space: Space.xs }) {
      SectionTitle({ title: this.t('可用模型'), hint: this.t(this.editorChannelId.length === 0 ? '保存渠道后可拉取模型。'
        : '拉取会保存已修改的连接字段；选择模型后可继续编辑模型 ID。') })
      Row({ space: Space.sm }) {
        TextButton({ label: this.editorLoadingModels ? this.t('拉取中…') : this.t('拉取模型'), symbol: 'refresh',
          usable: this.canUseSavedChannel(), onTap: () => this.fetchModels() })
          .id('credentials-model-fetch')
        Select(this.modelOptions())
          .id('credentials-model-select')
          .selected(this.selectedModelIndex())
          .value(this.editorModelSeed.length > 0 ? this.editorModelSeed : this.t('选择模型'))
          .font({ size: Type.label })
          .fontColor(Palette.text1())
          .backgroundColor(Palette.bgElevated())
          .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
          .layoutWeight(1)
          .enabled(!this.editorBusy() && this.availableModels().length > 0)
          .onSelect((index: number) => this.selectModel(index))
      }
      .width('100%')
    }
    .width('100%')
  }

  @Builder
  editStep() {
    Column({ space: 12 }) {
      Column({ space: 6 }) {
        Text(this.t('提供商')).fontSize(Type.actionMessage).fontWeight(600).fontColor(Palette.text2()).width('100%').padding({ left: 4 })
        Button({ type: ButtonType.Normal }) {
          Row({ space: 8 }) {
            Column({ space: 3 }) {
              Text(this.t(Labels.provider(this.editorProviderType))).fontSize(Type.formValue).fontWeight(600).fontColor(Palette.text1())
              Text(this.currentDescriptor()?.defaultModel ?? '').fontSize(Type.caption2).fontFamily('monospace').fontColor(Palette.text3())
            }.alignItems(HorizontalAlign.Start).layoutWeight(1)
            Text(this.editorChannelId.length > 0 ? this.t('已配置') : this.t('选择 ﹀')).fontSize(Type.formHint).fontColor(Palette.accent())
          }.width('100%').constraintSize({ minHeight: 50 }).padding({ left: 14, right: 14, top: 10, bottom: 10 })
        }.width('100%').borderRadius(Radius.smallCard).clip(true).backgroundColor(Palette.cardAlt())
          .border({ width: 0.75, color: Palette.line(), radius: 16 })
          .enabled(this.editorChannelId.length === 0 && !this.editorBusy())
          .onClick(() => { this.providerPickerOpen = true; })
          .bindSheet($$this.providerPickerOpen, this.providerPicker, {
            preferType: Layout.isWide(this.bp) ? SheetType.CENTER : SheetType.BOTTOM,
            width: Layout.isWide(this.bp) ? 480 : '100%', height: '50%',
            backgroundColor: Palette.bgElevated(), radius: LengthMetrics.vp(Radius.settingsSheet),
            dragBar: false, showClose: false, enableOutsideInteractive: false,
            onWillDismiss: () => { this.providerPickerOpen = false; }
          })
      }.width('100%')
      ForEach(this.visibleFields(), (spec: FieldSpec) => {
        if (spec.account === 'asr.advanced_config') {
          SectionTitle({ title: this.t(spec.label) })
          Select(BAILIAN_PROTOCOLS.map((item: string): SelectOption => ({ value: item })))
            .selected(BAILIAN_PROTOCOLS.indexOf(this.bailianProtocol())).enabled(this.bailianConfig() !== undefined)
            .width('100%').height(46).backgroundColor(Palette.cardAlt()).fontColor(Palette.text1())
            .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
            .onSelect((index: number) => this.setBailianProtocol(index))
        } else if (spec.account === 'ark.request_format') {
          SectionTitle({ title: this.t(spec.label) })
          Select([{ value: 'Chat Completions' }, { value: 'Responses' }, { value: 'Messages' }])
            .selected(['chat_completions', 'responses', 'messages'].indexOf(this.requestFormat()))
            .width('100%').height(46).backgroundColor(Palette.cardAlt()).fontColor(Palette.text1())
            .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
            .onSelect((index: number) => this.updateDraft(spec.account, ['chat_completions', 'responses', 'messages'][index]))
        } else if (spec.account === 'ark.messages_thinking') {
          SectionTitle({ title: this.t(spec.label) })
          Segmented({ items: [this.t('自适应'), this.t('指定预算')], selected: this.effectiveField(spec.account) === 'budget' ? 1 : 0,
            onSelect: (index: number) => this.updateDraft(spec.account, index === 1 ? 'budget' : 'adaptive') })
            .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
        } else if (spec.account === 'ark.service_tier') {
          SettingSwitch({ label: this.t(spec.label), checked: this.effectiveField(spec.account) === 'fast', showDivider: false,
            onToggle: (value: boolean) => this.updateDraft(spec.account, value ? 'fast' : '') })
            .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
        } else if (spec.account === 'volcengine.service') {
          SectionTitle({ title: this.t(spec.label), hint: this.t('Agent Plan 仅使用 API Key。') })
          Segmented({ items: [this.t('标准服务'), 'Agent Plan'], selected: this.editorService === 'agent_plan' ? 1 : 0,
            onSelect: (index: number) => this.updateDraft(spec.account, index === 1 ? 'agent_plan' : 'standard') })
            .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
        } else if (spec.account === 'volcengine.auth_mode') {
          if (this.editorService !== 'agent_plan') {
            SectionTitle({ title: this.t(spec.label) })
            Segmented({ items: ['App ID + Token', 'API Key'], selected: this.editorAuthMode === 'api_key' ? 1 : 0,
              onSelect: (index: number) => this.updateDraft(spec.account, index === 1 ? 'api_key' : 'app_id_token') })
              .border({ width: 0.75, color: Palette.line(), radius: 14 }).clip(true)
          }
        } else {
          CredentialInput({ outlined: true, label: this.t(spec.label),
            hint: spec.secret ? this.t(this.editorProviderType === 'lmstudio' ? '本地部署可留空' : '保存到系统密钥库') : '',
            placeholder: this.t(spec.secret && this.savedSecrets.has(spec.account) ? '已保存，留空保留' : spec.placeholder),
            secret: spec.secret, seed: this.fieldSeed(spec),
            onInput: (value: string) => this.updateDraft(spec.account, value) })
        }
      }, (spec: FieldSpec) => this.editorProviderType + ':' + spec.account)

      if (this.presetEndpoints().length > 0) {
        SectionTitle({ title: this.t('常用接入点') })
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(this.presetEndpoints(), (preset: EndpointPreset) => {
            TextButton({ label: preset.name, tone: 'quiet',
              onTap: () => this.updateDraft(this.endpointAccountOf(this.editorKind), preset.endpoint) })
          }, (preset: EndpointPreset) => preset.name + ':' + preset.endpoint)
        }
        .width('100%')
      }
      this.modelPicker()
      if (this.validationMessage().length > 0) {
        Text(this.validationMessage()).fontSize(Type.actionMessage).fontColor(Palette.danger()).width('100%')
      }

      if (this.editorProviderType === 'lmstudio') {
        Text(this.t('连接运行 LM Studio 的电脑；手机上的 localhost 指向手机自身。'))
          .fontSize(Type.actionMessage).fontColor(Palette.text3()).width('100%')
      }
      if (this.editorChannelId.length > 0) {
        Divider().strokeWidth(0.5).color(Palette.line())
        ModelFormField({ outlined: true, label: this.t('名称'), placeholder: this.t('给这个渠道起个名字'), value: this.editorName,
          onInput: (value: string) => { this.editorName = value; } })
        SettingSwitch({ label: this.t('启用该渠道'), hint: this.t('停用后保留凭据，不用于听写。'), checked: this.editorEnabled,
          showDivider: false, onToggle: (value: boolean) => this.toggleEditorEnabled(value) })
        Row({ space: Space.sm }) {
          TonalButton({ label: this.editorTesting ? this.t('检测中…') : this.t('测试连接'), symbol: 'play',
            usable: this.canUseSavedChannel(), onTap: () => this.runTest() })
            .id('credentials-test')
          Tag({ text: this.t(this.editorTesting ? '测试中' : (this.editorTest === 'ok' ? '通过' :
            (this.editorTest === 'fail' ? '失败' : '未测试'))),
            tone: this.editorTest === 'ok' ? 'success' : (this.editorTest === 'fail' ? 'danger' : 'neutral') })
        }
        .width('100%')
        if (this.editorTestNote.length > 0) {
          Text(this.editorTestNote).fontSize(Type.label).lineHeight(Leading.label)
            .fontColor(this.editorTest === 'fail' ? Palette.danger() : Palette.text2()).width('100%')
        }
        Text(this.t('测试使用当前连接字段，并保存已修改的字段。'))
          .fontSize(Type.caption).lineHeight(Leading.caption).fontColor(Palette.text3())
        TextButton({ label: this.t('删除这个渠道'), symbol: 'trash', tone: 'danger',
          onTap: () => { this.editorConfirmDelete = true; } })
          .bindSheet($$this.editorConfirmDelete, this.deleteSheet, {
            preferType: Layout.isWide(this.bp) ? SheetType.CENTER : SheetType.BOTTOM,
            width: Layout.isWide(this.bp) ? 420 : '100%', height: SheetSize.FIT_CONTENT,
            backgroundColor: Color.Transparent, maskColor: Palette.scrim(),
            radius: LengthMetrics.vp(0), dragBar: false, showClose: false,
            onWillDismiss: () => { if (!this.editorBusy()) this.editorConfirmDelete = false; }
          })
      }
    }
    .width('100%')
    .alignItems(HorizontalAlign.Start)
  }
}

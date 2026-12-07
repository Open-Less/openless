import { LengthMetrics } from '@kit.ArkUI';
import { AppearanceSegment } from '../components/settings/AppearanceSegment';
import { SettingsActionSheet, SettingsSheetHeader } from '../components/settings/SettingsOverlays';
import { Labels } from '../common/Labels';
import { SettingsSection } from '../components/settings/SettingsSection';
import { Store } from '../common/Store';
import { Layout, Leading, Palette, Radius, Space, Type } from '../common/Theme';
import {
  EmptyHint, ErrorNote, Group, IconButton, InputField, PageScaffold, PrimaryButton,
  RowItem, SectionTitle, Segmented, SettingSwitch, Tag, TextButton, TonalButton, notify
} from '../components/Kit';
import { Api, CredentialStatus } from '../data/Api';
import { Channel, ChannelTest, EndpointPreset, ProviderDescriptor, SettingsSnapshot, UserPreferences } from '../data/Types';

const UNSUPPORTED_PROVIDERS: string[] = [
  'apple-speech', 'apple-whisper', 'local-whisper', 'foundry-local-whisper', 'sherpa-onnx-local',
  'local-qwen3', 'local-qwen3-mlx', 'local-qwen3-c', 'experimental-textstream',
  'experimental-sensevoice', 'experimental-embedding-gemma'
];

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
  @Prop placeholder: string = '';
  @Prop secret: boolean = true;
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
    InputField({ label: this.label, placeholder: this.placeholder, value: this.draft, password: this.secret,
      onInput: (value: string) => {
        this.draft = value;
        this.onInput(value);
      } })
  }
}

@Component
export struct CredentialsPage {
  @StorageLink('route') route: string = 'credentials';
  @StorageLink('bp') bp: string = 'md';
  @State private prefs: UserPreferences = {};
  @State private status: CredentialStatus = {};
  @State private asrChannels: Channel[] = [];
  @State private llmChannels: Channel[] = [];
  @State private omniChannels: Channel[] = [];
  @State private asrDescriptors: ProviderDescriptor[] = [];
  @State private llmDescriptors: ProviderDescriptor[] = [];
  @State private omniDescriptors: ProviderDescriptor[] = [];
  @State private error: string = '';
  @State private loading: boolean = false;
  @State private pageBusy: boolean = false;

  @StorageLink('overlayOpen') overlayFlag: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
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

  private async reload(): Promise<void> {
    const generation: number = ++this.loadGeneration;
    this.loading = true;
    try {
      const snapshot: SettingsSnapshot = await Api.settings();
      const status: CredentialStatus = await Api.credentialStatus();
      const asr: Channel[] = await Api.channels('asr');
      const llm: Channel[] = await Api.channels('llm');
      const omni: Channel[] = await Api.channels('omni');
      const asrDescriptors: ProviderDescriptor[] = await Api.providerDescriptors('asr');
      const llmDescriptors: ProviderDescriptor[] = await Api.providerDescriptors('llm');
      const omniDescriptors: ProviderDescriptor[] = await Api.providerDescriptors('omni');
      if (!this.pageActive || generation !== this.loadGeneration) return;
      this.prefs = snapshot.preferences;
      this.status = status;
      this.asrChannels = asr;
      this.llmChannels = llm;
      this.omniChannels = omni;
      this.asrDescriptors = asrDescriptors;
      this.llmDescriptors = llmDescriptors;
      this.omniDescriptors = omniDescriptors;
      this.error = '';
    } catch (error) {
      if (generation === this.loadGeneration) this.error = (error as Error).message;
    } finally {
      if (generation === this.loadGeneration) this.loading = false;
    }
  }

  private isMultimodal(): boolean {
    return this.status.pipelineMode === 'multimodal';
  }

  private async switchPipeline(multimodal: boolean): Promise<void> {
    const mode: string = multimodal ? 'multimodal' : 'traditional';
    if (this.pageBusy || this.loading || this.editorOpen || this.status.pipelineMode === mode) return;
    this.pageBusy = true;
    try {
      const snapshot: SettingsSnapshot = await Api.writePipelineMode(mode);
      this.prefs = snapshot.preferences;
      this.status = await Api.credentialStatus();
      this.error = '';
      notify(multimodal ? '已切换为全模态管线' : '已切换为两段式管线');
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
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
    if (kind === 'asr') return '语音识别 (ASR)';
    if (kind === 'omni') return '全模态模型 (Omni)';
    return '润色模型 (LLM)';
  }

  private channelSubtitle(channel: Channel): string {
    const test: ChannelTest | null | undefined = channel.lastTest;
    const status: string = test ? (test.ok ? '连接测试通过' : '连接测试失败') : '未测试';
    return Labels.provider(channel.providerType) + ' · ' + status + (channel.enabled ? '' : ' · 已停用');
  }

  private providerOptions(kind: string): ProviderDescriptor[] {
    return this.descriptorsOf(kind).filter((descriptor: ProviderDescriptor) => {
      const auth: string = descriptor.authRequirement;
      return !UNSUPPORTED_PROVIDERS.includes(descriptor.providerType) && auth !== 'none' &&
        auth !== 'oauth' && auth !== 'siwc' && (kind !== 'omni' ||
        !this.omniChannels.some((entry: Channel) => entry.providerType === descriptor.providerType));
    });
  }

  private fieldSpecs(kind: string, providerType: string): FieldSpec[] {
    const endpoint: FieldSpec = { label: '接入点', account: this.endpointAccountOf(kind), secret: false,
      placeholder: '可选，留空使用服务商默认接入点' };
    const model: FieldSpec = { label: '模型 ID', account: this.modelAccountOf(kind), secret: false,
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
        endpoint, model
      ];
    }
    if (kind === 'asr' && (providerType === 'iflytek' || providerType === 'xfyun')) {
      return [
        { label: 'App ID', account: 'xfyun.app_id', secret: false, placeholder: '讯飞开放平台 App ID' },
        { label: 'API Key', account: 'xfyun.api_key', secret: true, placeholder: keyHint }, endpoint, model
      ];
    }
    if (kind === 'asr' && (providerType === 'tencent-cloud' || providerType === 'tencent')) {
      return [
        { label: 'App ID', account: 'tencent_cloud.app_id', secret: false, placeholder: '腾讯云 AppID' },
        { label: 'SecretId', account: 'tencent_cloud.secret_id', secret: false, placeholder: '腾讯云 API SecretId' },
        { label: 'SecretKey', account: 'tencent_cloud.secret_key', secret: true, placeholder: keyHint }, endpoint, model
      ];
    }
    return [
      { label: 'API Key', account: kind === 'llm' ? 'ark.api_key' : kind + '.api_key', secret: true, placeholder: keyHint },
      endpoint, model
    ];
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
    if (this.editorOpen || this.pageBusy || this.loading) return false;
    this.editorGeneration++;
    this.resetEditor();
    this.editorKind = kind;
    this.editorOpen = true;
    Store.put<boolean>('overlayOpen', true);
    return true;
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
    Store.put<boolean>('overlayOpen', false);
    this.resetEditor();
  }

  // Picking only updates the local form. A new channel has no ID until Save.
  private chooseProvider(providerType: string): void {
    if (!this.editorOpen || this.editorChannelId.length > 0 || this.editorBusy()) return;
    this.providerPickerOpen = false;
    if (this.editorProviderType !== providerType) {
      this.drafts.clear();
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
    for (const spec of this.fieldSpecs(this.editorKind, this.editorProviderType)) {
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
      notify('已保存渠道配置');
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
      this.editorTestNote = ok ? '连接通过 · ' + latency.toString() + ' ms'
        : (detail.length > 0 ? detail : '连接失败：请检查密钥、接入点与模型名');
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
    if (this.pageBusy || this.loading || this.editorOpen || !channel.enabled || channel.id === this.activeOf(kind)) return;
    this.pageBusy = true;
    try {
      if (kind === 'asr') await Api.activateAsrProvider(channel.id);
      else if (kind === 'omni') await Api.activateOmniProvider(channel.id);
      else await Api.activateLlmProvider(channel.id);
      notify('已设为当前使用');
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
    if (spec.secret) return '';
    if (spec.account === this.endpointAccountOf(this.editorKind)) return this.editorEndpointSeed;
    if (spec.account === this.modelAccountOf(this.editorKind)) return this.editorModelSeed;
    return this.savedFields.get(spec.account) ?? '';
  }

  private async fetchModels(): Promise<void> {
    if (!this.canUseSavedChannel()) return;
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
      notify(models.length > 0 ? '已拉取 ' + models.length.toString() + ' 个模型' : '该服务商未返回可选模型');
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorLoadingModels = false;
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
      notify(enabled ? '已启用该渠道' : '已停用该渠道');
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
      await Api.deleteChannel(this.editorKind, this.editorChannelId);
      if (!this.currentEditor(generation)) return;
      this.finishClose();
      notify('已删除渠道');
      await this.reload();
    } catch (error) {
      if (this.currentEditor(generation)) this.editorError = (error as Error).message;
    } finally {
      if (this.currentEditor(generation)) this.editorSaving = false;
    }
  }

  // ── Page ───────────────────────────────────────────────────────────────────

  build() {
    Stack({ alignContent: Alignment.Center }) {
      Column() {
        PageScaffold({ title: '模型与供应商', showHeader: this.route !== 'settings-advanced',
          subtitle: '密钥保存在系统密钥库', actionLabel: '刷新',
          actionSymbol: 'refresh', onAction: () => {
            if (!this.pageBusy && !this.loading && !this.editorOpen) this.reload();
          } }) {
          if (this.error.length > 0) {
            ErrorNote({ message: this.error, onRetry: () => { this.reload(); } })
          }
          this.statusCard()
          if (this.isMultimodal()) {
            this.channelGroup('omni')
          } else if (this.status.pipelineMode === 'traditional') {
            this.channelGroup('asr')
            this.channelGroup('llm')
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
      width: Layout.isWide(this.bp) ? 560 : '100%', height: '90%',
      radius: LengthMetrics.vp(Radius.settingsSheet), dragBar: false, showClose: false,
      enableOutsideInteractive: false,
      onWillDismiss: () => this.closeEditor()
    })

  }

  @Builder
  statusCard() {
    SettingsSection({ title: '处理管线' }) {
      Column({ space: 14 }) {
        if (this.status.pipelineMode === 'deepseek') {
          Text('当前为 DeepSeek 管线，请先选择传统模式或多模态模型以切换。')
            .fontSize(Type.caption).fontColor(Palette.text2())
        }
        AppearanceSegment({ items: ['传统模式', '多模态模型'], selected: this.isMultimodal() ? 1 :
          (this.status.pipelineMode === 'traditional' ? 0 : -1), onSelect: (index: number) => this.switchPipeline(index === 1) })
          .enabled(!this.pageBusy && !this.loading)
          .id('credentials-pipeline-mode')
        if (this.status.pipelineMode === 'traditional') {
          SettingSwitch({ label: '自动润色', hint: '语音转写后自动优化表达',
            checked: this.autoPolish(), showDivider: false, onToggle: (value: boolean) => this.toggleAutoPolish(value) })
            .enabled(!this.pageBusy && !this.loading)
        }
      }
      .width('100%').padding(16)
    }
    if (this.isMultimodal()) {
      SettingsSection({ title: '多模态音频直出' }) {
        Column({ space: 6 }) {
          Text('端到端音频理解与润色').fontSize(Type.label).fontWeight(600).fontColor(Palette.text1())
            .width('100%')
          Text('音频直接输入下方多模态模型完成转写与风格润色，无需独立语音识别阶段。')
            .fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
        }.padding(16).width('100%')
      }
    }
  }

  @Builder
  channelGroup(kind: string) {
    SettingsSection({ title: this.kindLabel(kind) }) {
      Column() {
        Row({ space: Space.sm }) {
          Column() {
            SectionTitle({ title: this.kindLabel(kind), hint: this.channelsOf(kind).length.toString() + ' 个渠道' })
          }
          .layoutWeight(1)
          TextButton({ label: '添加渠道', symbol: 'add', usable: !this.loading && !this.pageBusy,
            onTap: () => this.openCreate(kind) })
            .id('credentials-add-' + kind)
        }
        .width('100%')
        .padding({ left: Space.md, right: Space.md, top: Space.sm, bottom: Space.xxs })

        if (this.channelsOf(kind).length === 0) {
          EmptyHint({ symbol: 'add', title: this.loading ? '读取中…' : '还没有渠道', hint: '添加一个服务商并保存配置。' })
        }
        ForEach(this.channelsOf(kind), (channel: Channel, index: number) => {
          Column() {
            Row() {
              Column() {
                RowItem({ symbol: kind === 'asr' ? 'localasr' : (kind === 'omni' ? 'sparkles' : 'style'),
                  title: channel.name.length > 0 ? channel.name : Labels.provider(channel.providerType),
                  subtitle: this.channelSubtitle(channel),
                  value: channel.id === this.activeOf(kind) && channel.enabled ? '✓' : '', valueAccent: true,
                  showChevron: false, showDivider: false,
                  onTap: () => { if (channel.enabled && !this.pageBusy && !this.loading) this.activateChannel(kind, channel); } })
              }
              .layoutWeight(1)
              IconButton({ symbol: 'edit', onTap: () => this.openEdit(kind, channel) })
                .enabled(!this.pageBusy && !this.loading)
                .accessibilityText('配置' + channel.name)
                .id('credentials-edit-' + kind + '-' + channel.id)
            }
            .width('100%')
            .padding({ right: Space.sm })
            if (index < this.channelsOf(kind).length - 1) {
              Divider().color(Palette.line()).strokeWidth(0.5).margin({ left: Space.md, right: Space.md })
            }
          }
          .width('100%')
        }, (channel: Channel, index: number) => kind + '-' + index.toString() + '-' + JSON.stringify(channel))
      }
      .width('100%')
    }
  }

  @Builder
  editorCard() {
    Column() {
      SettingsSheetHeader({ title: this.editorChannelId.length > 0 ? '配置提供商' :
        (this.editorKind === 'asr' ? '添加语音识别提供商' : '添加文字处理提供商'),
        confirm: this.editorStep === 'edit', usable: !this.editorBusy(), confirmUsable: this.editorFieldsReady,
        onClose: () => this.closeEditor(), onConfirm: () => this.saveEditor() })

      Scroll() {
        Column({ space: Space.md }) {
          if (this.editorStep === 'pick') {
            this.pickStep()
          } else if (this.editorLoadingFields) {
            Text('正在读取渠道配置…').fontSize(Type.label).fontColor(Palette.text2())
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

  @Builder
  deleteSheet() {
    SettingsActionSheet({ title: '删除提供商？', message: '将删除这个渠道及其本机凭据，此操作不可撤销。',
      label: this.editorSaving ? '正在删除…' : '删除', busy: this.editorBusy(),
      onConfirm: () => this.deleteEditorChannel(), onCancel: () => { this.editorConfirmDelete = false; } })
  }

  @Builder
  providerPicker() {
    Column() {
      Text('选择' + this.kindLabel(this.editorKind) + '提供商')
        .fontSize(Type.actionMessage).fontWeight(600).fontColor(Palette.text2())
        .width('100%').padding({ left: 10, top: 4, bottom: 8 })
      Scroll() {
        Column() {
          ForEach(this.providerOptions(this.editorKind), (descriptor: ProviderDescriptor) => {
            RowItem({ title: Labels.provider(descriptor.providerType),
              subtitle: (descriptor.defaultModel ?? '') + ' · ' + (descriptor.defaultEndpoint ?? ''),
              value: descriptor.providerType === this.editorProviderType ? '✓' : '', valueAccent: true,
              showDivider: false, onTap: () => this.chooseProvider(descriptor.providerType) })
          }, (descriptor: ProviderDescriptor) => descriptor.providerType)
        }.width('100%')
      }.width('100%').constraintSize({ maxHeight: 360 }).scrollBar(BarState.Auto)
    }.width('100%').padding(8)
  }

  @Builder
  pickStep() {
    SectionTitle({ title: '选择服务商', hint: this.editorKind === 'omni'
      ? '每个服务商可配置一个全模态渠道。'
      : '选好服务商后填写名称、接入点和密钥。' })
    if (this.providerOptions(this.editorKind).length === 0) {
      EmptyHint({ symbol: 'list', title: '没有可添加的服务商', hint: '可以返回编辑已有渠道，或刷新服务商列表。' })
    } else {
      Group() {
        Column() {
          ForEach(this.providerOptions(this.editorKind), (descriptor: ProviderDescriptor, index: number) => {
            RowItem({ title: Labels.provider(descriptor.providerType), subtitle: descriptor.defaultModel ?? '',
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
      SectionTitle({ title: '可用模型', hint: this.editorChannelId.length === 0 ? '保存渠道后可拉取模型。'
        : '拉取会保存已修改的连接字段；选择模型后可继续编辑模型 ID。' })
      Row({ space: Space.sm }) {
        TextButton({ label: this.editorLoadingModels ? '拉取中…' : '拉取模型', symbol: 'refresh',
          usable: this.canUseSavedChannel(), onTap: () => this.fetchModels() })
          .id('credentials-model-fetch')
        Select(this.modelOptions())
          .id('credentials-model-select')
          .selected(this.selectedModelIndex())
          .value(this.editorModelSeed.length > 0 ? this.editorModelSeed : '选择模型')
          .font({ size: Type.label })
          .fontColor(Palette.text1())
          .backgroundColor(Palette.bgElevated())
          .borderRadius(Radius.control)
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
    Column({ space: Space.md }) {
      Column({ space: 6 }) {
        Text('提供商').fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
        Button({ type: ButtonType.Normal }) {
          Row({ space: 8 }) {
            Text(Labels.provider(this.editorProviderType)).fontSize(Type.formValue).fontWeight(600)
              .fontColor(Palette.text1()).layoutWeight(1)
            Text(this.editorChannelId.length > 0 ? '已配置' : '选择 ﹀').fontSize(Type.formHint).fontColor(Palette.accent())
          }.width('100%').padding(14)
        }.width('100%').borderRadius(14).backgroundColor(Palette.bgElevated())
          .enabled(this.editorChannelId.length === 0 && !this.editorBusy())
          .onClick(() => { this.providerPickerOpen = true; })
          .bindPopup(this.providerPickerOpen, {
            builder: this.providerPicker, placement: Placement.Bottom, width: 320,
            popupColor: Palette.bgElevated(), radius: 18, enableArrow: false,
            onStateChange: (event: PopupStateChangeParam) => { this.providerPickerOpen = event.isVisible; }
          })
      }.width('100%')
      InputField({ label: '名称', placeholder: '给这个渠道起个名字', value: this.editorName,
        onInput: (value: string) => { this.editorName = value; } })
      if (this.editorChannelId.length > 0) {
        SettingSwitch({ label: '启用该渠道', hint: '停用后保留凭据，不用于听写。', checked: this.editorEnabled,
          showDivider: false, onToggle: (value: boolean) => this.toggleEditorEnabled(value) })
      }

      SectionTitle({ title: '凭据与接入点', hint: '密钥仅保存在本机，已保存的密钥不会回显。' })
      ForEach(this.fieldSpecs(this.editorKind, this.editorProviderType), (spec: FieldSpec) => {
        if (spec.account === 'volcengine.service') {
          SectionTitle({ title: spec.label, hint: 'Agent Plan 仅使用 API Key。' })
          Segmented({ items: ['标准服务', 'Agent Plan'], selected: this.editorService === 'agent_plan' ? 1 : 0,
            onSelect: (index: number) => this.updateDraft(spec.account, index === 1 ? 'agent_plan' : 'standard') })
        } else if (spec.account === 'volcengine.auth_mode') {
          if (this.editorService !== 'agent_plan') {
            SectionTitle({ title: spec.label })
            Segmented({ items: ['App ID + Token', 'API Key'], selected: this.editorAuthMode === 'api_key' ? 1 : 0,
              onSelect: (index: number) => this.updateDraft(spec.account, index === 1 ? 'api_key' : 'app_id_token') })
          }
        } else {
          CredentialInput({ label: spec.label,
            placeholder: spec.secret && this.savedSecrets.has(spec.account) ? '已保存，留空保留' : spec.placeholder,
            secret: spec.secret, seed: this.fieldSeed(spec),
            onInput: (value: string) => this.updateDraft(spec.account, value) })
        }
      }, (spec: FieldSpec) => spec.account)

      if (this.presetEndpoints().length > 0) {
        SectionTitle({ title: '常用接入点' })
        Flex({ wrap: FlexWrap.Wrap }) {
          ForEach(this.presetEndpoints(), (preset: EndpointPreset) => {
            TextButton({ label: preset.name, tone: 'quiet',
              onTap: () => this.updateDraft(this.endpointAccountOf(this.editorKind), preset.endpoint) })
          }, (preset: EndpointPreset) => preset.name + ':' + preset.endpoint)
        }
        .width('100%')
      }
      this.modelPicker()

      if (this.editorChannelId.length > 0) {
        Row({ space: Space.sm }) {
          TonalButton({ label: this.editorTesting ? '检测中…' : '测试连接', symbol: 'play',
            usable: this.canUseSavedChannel(), onTap: () => this.runTest() })
            .id('credentials-test')
          Tag({ text: this.editorTesting ? '测试中' : (this.editorTest === 'ok' ? '通过' :
            (this.editorTest === 'fail' ? '失败' : '未测试')),
            tone: this.editorTest === 'ok' ? 'success' : (this.editorTest === 'fail' ? 'danger' : 'neutral') })
        }
        .width('100%')
        if (this.editorTestNote.length > 0) {
          Text(this.editorTestNote).fontSize(Type.label).lineHeight(Leading.label)
            .fontColor(this.editorTest === 'fail' ? Palette.danger() : Palette.text2()).width('100%')
        }
        Text('测试使用当前连接字段，并保存已修改的字段。')
          .fontSize(Type.caption).lineHeight(Leading.caption).fontColor(Palette.text3())
        TextButton({ label: '删除这个渠道', symbol: 'trash', tone: 'danger',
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

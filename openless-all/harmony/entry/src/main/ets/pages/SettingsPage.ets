import { SystemSpeech } from '../common/SystemSpeech';
import { checkLocalVoice } from '../common/NativeLocalInference';
import { curves, LengthMetrics } from '@kit.ArkUI';
import { CredentialsPage } from './CredentialsPage';
import { usesSystemDictation } from '../common/DictationRoute';
import { ImeSettings } from '../components/settings/ImeSettings';
import { SettingsTypingTest } from '../components/settings/SettingsTypingTest';
import { SettingsInfo } from '../components/settings/SettingsInfo';
import { HELP_SECTIONS, PRIVACY_SECTIONS, RELEASE_SECTIONS, SupportDocument, TERMS_SECTIONS } from
  '../components/settings/SupportDocument';
import { symbolOf } from '../components/Icons';
import { EncryptedSync, EncryptedStatus, SyncPreview, SyncConflict, SyncChoice, SYNC_CONSENT } from '../data/EncryptedSync';
import { LoginSession, LoginSnapshot } from '../data/LoginSession';
import { SettingsActionSheet, SettingsSheetHeader } from '../components/settings/SettingsOverlays';
import { SettingsChoiceRow, SettingsNavRow } from '../components/settings/SettingsControls';
import { SettingsSection } from '../components/settings/SettingsSection';
import { SettingsPress, rowScale } from '../components/settings/SettingsPress';
import { SettingsEntryRow } from '../components/settings/SettingsEntryRow';
import { AccountHero, AccountSection, AccountSettingRow, SettingsAccountEntry } from '../components/settings/AccountPresentation';
import {
  SettingsActionRow,
  SettingsDangerRow
} from '../components/settings/SettingsRows';
import { common } from '@kit.AbilityKit';
import { Appearance, ACCENT_COLORS, ACCENT_NAMES } from '../common/Appearance';
import { AppearanceSegment } from '../components/settings/AppearanceSegment';
import { Labels } from '../common/Labels';
import { I18n } from '../common/I18n';
import { PcShortcuts, ShortcutPreferences } from '../common/PcShortcuts';
import { Layout, Leading, Palette, Radius, Size, Space, Type, cardShadow } from '../common/Theme';
import {
  ErrorNote,
  Group,
  IconButton,
  CheckMark,
  PageScaffold,
  PrimaryButton,
  RowItem,
  SettingSwitch,
  TextButton,
  PressFeedback,
  notify
} from '../components/Kit';
import { Nav, SettingsDestination } from '../components/Nav';
import { Api, DictationRouting, UpdateCheckResult } from '../data/Api';
import {
  CloudSyncStatus,
  HistoryEntry,
  NativeReply,
  PlatformCapabilities,
  SettingsSnapshot,
  StartupSnapshot,
  UserPreferences
} from '../data/Types';

const THEME_IDS: string[] = ['system', 'light', 'dark'];
const THEME_LABELS: string[] = ['跟随系统', '浅色', '深色'];
const UPDATE_CHANNELS: string[] = ['stable', 'beta'];
const UPDATE_CHANNEL_LABELS: string[] = ['正式版', 'Beta'];

/**
 * One inset-grouped section, in iOS reading order.
 *
 * `keywords` mirror the iOS `matches("…")` strings: the pinned search bar filters
 * whole sections by matching the group title and every row title inside it, which
 * is exactly what `SettingsView.matches` does with its keyword blobs.
 */
interface SettingsGroupSpec {
  id: string;
  title: string;
  symbol: string;
  keywords: string;
}

const GROUP_SPECS: SettingsGroupSpec[] = [
  {
    id: 'models',
    title: '语音设置',
    symbol: 'mic',
    keywords: '模型与语音 模型与供应商 听写管线 语音 语音增强 音频处理 识别 转写 润色 全模态 凭据 密钥 渠道 引擎 ' +
      '当前听写管线 系统语音试用 端侧模型 麦克风电平 输入设备 测试 model speech credentials key channel engine microphone device level'
  },
  {
    id: 'account',
    title: '账户与同步',
    symbol: 'person',
    keywords: '账户与云备份 账户 账号 登录 云备份 云端 同步 上传 恢复 删除 快照 网络 ' +
      'account profile cloud sync backup login github e2ee'
  },
  {
    id: 'keyboard',
    title: '键盘与输入',
    symbol: 'square_grid_2x2',
    keywords: '键盘与输入 键盘 键盘扩展 输入 输入法 输入法接入 剪贴板 布局 外观 九键 双拼 五笔 模糊音 数字行 字号 候选 声音 震动 手势 长按 自动空格 反馈 翻译输出语言 词库学习 自动学习 纠错 typing translation vocabulary keyboard input ime clipboard'
  },
  { id: 'typing', title: '输入习惯', symbol: 'edit',
    keywords: '输入习惯 打字设置 打字 翻译输出语言 词库学习 自动学习 纠错 模糊拼音 模糊音 typing translation vocabulary fuzzy' },
  { id: 'audio', title: '语音增强', symbol: 'mic',
    keywords: '语音增强 音频处理 提示音 静音 audio enhancement mute cue' },
  { id: 'licenses', title: '开源许可', symbol: 'list', keywords: '开源 许可 协议 署名 license' },
  {
    id: 'shortcuts', title: '快捷键配置', symbol: 'square_grid_2x2',
    keywords: '快捷键配置 听写 开始 停止 切换 导航 标签页 ctrl meta keyboard shortcuts hotkey'
  },
  {
    id: 'appearance',
    title: '外观与语言',
    symbol: 'style',
    keywords: '外观与语言 外观 颜色模式 颜色 模式 主题 深色 浅色 跟随系统 语言 界面语言 ' +
      '减少动效 动画 appearance theme color language motion'
  },
  {
    id: 'privacy',
    title: '权限与数据',
    symbol: 'settings',
    keywords: '权限与数据 权限 数据 隐私 麦克风权限 历史 历史记录 清空 清空本机历史 录音 保留录音 ' +
      'permission privacy data history clear'
  },
  {
    id: 'help', title: '帮助中心', symbol: 'help', keywords: '帮助 使用指南 故障排查 反馈 help support troubleshooting'
  },
  {
    id: 'release', title: '版本说明', symbol: 'list', keywords: '关于 版本号 更新 检查更新 渠道 Beta 正式版 version update channel release'
  },
  {
    id: 'policy', title: '隐私协议', symbol: 'shield', keywords: '权限 录音 剪贴板 删除 数据保留 端到端加密 privacy policy data'
  },
  {
    id: 'terms', title: '服务条款', symbol: 'doc', keywords: '使用规则 第三方服务 开源许可 条款 terms agreement license'
  },
  {
    id: 'diagnostics', title: '诊断与平台信息', symbol: 'list',
    keywords: '诊断 日志 导出诊断日志 平台 契约 离线听写 diagnostics log platform contract offline'
  }
];

/** Native settings L1 index and route-owned L2 pages (mobile P06 / P13–P16).
 * Keep one controller across L1/L2 and window reflow, while rendering only the
 * selected category's controls. All changes still use the typed Core Api façade.
 */
@Component
export struct SettingsPage {
  @State private localPreview: boolean = false;
  @State private modelStatus: string = '待检查';
  @State private checkingModel: boolean = false;
  private modelCheckId: number = 0;
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('route') @Watch('onSettingsRoute') route: string = 'settings';
  @StorageLink('backendRevision') @Watch('onBackendRevision') revision: number = 0;
  @StorageLink('voiceMirrorPending') voiceMirrorPending: boolean = false;
  private settingsGeneration: number = 0;
  private advancedOpen: boolean = false;
  @State private deferredSettingsLoad: boolean = false;
  @State private audioPointer: string = '';
  @State private audioPreview: number = 0;
  private readonly frequencies: string[] = ['31.25 Hz', '62.5 Hz', '125 Hz', '250 Hz', '500 Hz', '1 kHz', '2 kHz', '4 kHz', '8 kHz', '16 kHz'];
  @State private audioReset: number = 0;
  @StorageLink('micLevel') micLevel: number = 0;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('pcShortcutSettings') shortcuts: ShortcutPreferences = PcShortcuts.defaults();
  @State private shortcutsSaving: boolean = false;

  @State private prefs: UserPreferences = {};
  @State private settingsRevision: number = -1;
  @State private dictation: DictationRouting = { pipelineMode: '', speech: '读取中…' };
  @State private themeMode: string = 'system';
  private themeGeneration: number = 0;
  private themeChanging: boolean = false;
  private themePersisting: boolean = false;
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private appearanceSaving: boolean = false;
  @StorageLink('reduceMotion') private reduceMotion: boolean = false;
  @State private motionSaving: boolean = false;
  @StorageLink('settingsSyncEnabled') private cachedSyncEnabled: boolean = false;
  @State private micPress: PressFeedback = new PressFeedback();
  @State private localPress: PressFeedback = new PressFeedback();
  @State private systemPress: PressFeedback = new PressFeedback();
  @State private apiPress: PressFeedback = new PressFeedback();
  @State private accentPress: PressFeedback = new PressFeedback();
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @State @Watch('onSettingsOverlay') private languageOpen: boolean = false;
  @State private languageSaving: boolean = false;
  @StorageLink('canvasStyle') canvasStyle: string = 'sky';
  @State private microphones: string[] = [];
  @State @Watch('rememberSyncEnabled') private encrypted: EncryptedStatus | null = null;
  @State @Watch('onSettingsOverlay') private serverOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private passwordOpen: boolean = false;
  @State private serverDraft: string = '';
  @State private serverToken: string = '';
  @State private syncPassword: string = '';
  @State private syncConfirmation: string = '';
  @State private syncCurrentPassword: string = '';
  @State private passwordStep: string = 'create';
  @State private syncPreview: SyncPreview | null = null;
  @State private conflictSide: number = 0;
  @State private sheetError: string = '';
  @State private syncStatus: string = '未登录';
  @StorageLink('settingsAccountName') private syncAccount: string = '';
  @StorageLink('settingsSignedIn') private syncLoggedIn: boolean = false;
  @State private syncHasSnapshot: boolean = false;
  @State private syncCountsText: string = '';
  @State private syncLast: string = '';
  @State private syncNote: string = '';
  @State private syncRevision: number = 0;
  @State private syncStatusReady: boolean = false;
  @State private syncDeleteRevision: number = 0;
  @State private deleteVault: string = '';
  @State private deleteRevision: string = '';
  @State private loginBusy: boolean = false;
  @State private loginCode: string = '';
  @State private loginState: string = '';
  @State private loginVerificationUri: string = '';
  @State private loginRemainingSecs: number = 0;
  @State private capabilities: PlatformCapabilities = { platform: 'harmony' };
  @State private contract: string = '';
  @State private historyCount: number = 0;
  @State private error: string = '';
  @State private busy: boolean = false;
  /** Root search and scroll survive L1/L2 push/pop; category filtering remains scoped. */
  @State private query: string = '';
  @State private settingsSearchOpen: boolean = false;
  @StorageLink('settingsRefreshRequest') @Watch('onAccountRefreshRequest') settingsRefreshRequest: number = 0;
  @StorageLink('settingsAccountBusy') settingsAccountBusy: boolean = false;
  @State private detailQuery: string = '';
  /** Fades the floating search capsule's edge in only once the list slides under it. */
  @State private rootScrolled: boolean = false;
  private rootScroller: Scroller = new Scroller();
  private detailScroller: Scroller = new Scroller();
  @State overlayFlag: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  @State @Watch('onSettingsOverlay') private micOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private clearOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private syncDeleteOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private logoutOpen: boolean = false;
  @State private logoutCustomSync: boolean = false;
  @State @Watch('onSettingsOverlay') private restoreOpen: boolean = false;
  @State private updateChannel: string = 'stable';
  @State private updateChecking: boolean = false;
  @State private updateNote: string = '';
  @State private updateReleaseUrl: string = '';
  @State private updateAvailable: boolean = false;
  @State private micTesting: boolean = false;
  @State private micChanging: boolean = false;
  @State private micPermission: string = 'unknown';
  @State private logPath: string = '';
  @State private syncing: boolean = false;
  @State private clearing: boolean = false;
  private viewActive: boolean = false;
  private micGeneration: number = 0;
  @StorageLink('githubLogin') @Watch('onLoginSnapshot') loginSnapshot: LoginSnapshot = new LoginSnapshot();

  private onLoginSnapshot(): void {
    this.loginBusy = this.loginSnapshot.busy;
    this.loginCode = this.loginSnapshot.code;
    this.loginVerificationUri = this.loginSnapshot.uri;
    this.loginRemainingSecs = this.loginSnapshot.remaining;
    this.loginState = this.loginSnapshot.message;
    if (this.loginSnapshot.login.length > 0) {
      const newlySignedIn = !this.syncLoggedIn || this.syncAccount !== this.loginSnapshot.login;
      this.syncLoggedIn = true;
      this.syncAccount = this.loginSnapshot.login;
      if (newlySignedIn && this.viewActive) this.loadSyncStatus();
    }
  }

  aboutToAppear(): void {
    this.viewActive = true;
    this.advancedOpen = this.route === 'settings-advanced';
    // Direct entry from Translation needs only CredentialsPage's data, not history, devices or sync.
    this.deferredSettingsLoad = this.advancedOpen;
    if (this.deferredSettingsLoad) return;
    this.onLoginSnapshot();
    LoginSession.resume();
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.settingsGeneration++;
    this.themeGeneration++;
    if (this.themeChanging || this.themePersisting) {
      this.reconcileTheme(this.getUIContext().getHostContext() as common.UIAbilityContext);
    }
    this.themeChanging = false;
    AppStorage.setOrCreate<number>('appearanceOpacity', 1);
    this.onOverlayBack();
    this.clearSyncSecrets();
    this.serverToken = '';
    this.micGeneration++;
    // Page teardown is not an explicit OAuth cancellation.
    this.stopMicTest();
  }

  private onAccountRefreshRequest(): void {
    if (this.route === 'settings-account') this.refreshAccount();
  }

  private async refreshAccount(): Promise<void> {
    if (this.settingsAccountBusy || this.syncing || this.loginBusy) return;
    this.settingsAccountBusy = true;
    try {
      await this.loadSyncStatus();
    } finally {
      this.settingsAccountBusy = false;
    }
  }

  private toggleSettingsSearch(): void {
    this.settingsSearchOpen = !this.settingsSearchOpen;
    if (!this.settingsSearchOpen) {
      this.getUIContext().getFocusController().clearFocus();
      this.query = '';
    } else {
      setTimeout(() => {
        if (this.settingsSearchOpen) this.getUIContext().getFocusController().requestFocus('settings-search-input');
      }, 32);
    }
  }

  private onSettingsOverlay(): void {
    this.overlayFlag = this.languageOpen || this.micOpen || this.clearOpen || this.syncDeleteOpen || this.logoutOpen || this.restoreOpen || this.serverOpen || this.passwordOpen;
    if (this.languageOpen) Nav.acquireOverlay('settings-language');
    if (this.micOpen) Nav.acquireOverlay('settings-mic');
    if (this.clearOpen) Nav.acquireOverlay('settings-clear');
    if (this.syncDeleteOpen) Nav.acquireOverlay('settings-syncDelete');
    if (this.logoutOpen) Nav.acquireOverlay('settings-logout');
    if (this.restoreOpen) Nav.acquireOverlay('settings-restore');
    if (this.serverOpen) Nav.acquireOverlay('settings-server');
    if (this.passwordOpen) Nav.acquireOverlay('settings-password');
  }

  private onOverlayBack(): void {
    if (this.viewActive && (this.syncing || this.clearing || this.loginBusy || this.languageSaving)) return;
    this.languageOpen = false;
    this.micOpen = false;
    this.clearOpen = false;
    this.syncDeleteOpen = false;
    this.logoutOpen = false;
    this.restoreOpen = false;
    this.serverOpen = false;
    this.passwordOpen = false;
    this.clearSyncSecrets();
    this.serverToken = '';
  }

  private onSettingsRoute(): void {
    const leavingModels = this.advancedOpen && this.route !== 'settings-advanced';
    this.advancedOpen = this.route === 'settings-advanced';
    this.audioPointer = '';
    if (leavingModels && Nav.isSettings(this.route)) {
      if (this.deferredSettingsLoad) {
        this.deferredSettingsLoad = false;
        if (this.route !== 'settings-account') {
          this.onLoginSnapshot();
          LoginSession.resume();
        }
        this.reload();
      } else {
        this.onModelChange();
      }
    }
    this.themeGeneration++;
    if (this.themeChanging || this.themePersisting) {
      this.reconcileTheme(this.getUIContext().getHostContext() as common.UIAbilityContext);
    }
    this.themeChanging = false;
    AppStorage.setOrCreate<number>('appearanceOpacity', 1);
    // Category changes do not remount this component. Release only page-local
    // microphone resources; OAuth belongs to the process-wide durable owner.
    this.detailQuery = '';
    this.micOpen = false;
    this.clearOpen = false;
    this.syncDeleteOpen = false;
    this.logoutOpen = false;
    this.restoreOpen = false;
    this.serverOpen = false;
    this.passwordOpen = false;
    this.clearSyncSecrets();
    this.serverToken = '';
    if (this.route !== 'settings-models') {
      this.micGeneration++;
      this.stopMicTest();
    }
    if (this.route === 'settings-account') {
      this.onLoginSnapshot();
      LoginSession.resume();
    }
    this.detailScroller.scrollTo({ xOffset: 0, yOffset: 0 });
  }

  /** Leaving the page must not leave the level monitor holding the microphone. */
  private async stopMicTest(): Promise<void> {
    if (!this.micTesting) return;
    try {
      await Api.stopMicrophoneMonitor();
    } catch (error) {
      console.warn('[OpenLess Settings] microphone monitor not stopped');
    }
    this.micTesting = false;
  }

  // ── Data ────────────────────────────────────────────────────────────────────

  private onBackendRevision(): void {
    if (this.viewActive && !this.busy) this.refreshPreferences();
  }

  private onModelChange(): void {
    if (!this.viewActive) return;
    this.settingsRevision = -1;
    this.dictation = { pipelineMode: '', speech: '读取中…' };
    this.refreshPreferences();
  }

  private acceptSnapshot(snapshot: SettingsSnapshot): void {
    if (snapshot.revision < this.settingsRevision) return;
    this.settingsGeneration++;
    this.prefs = snapshot.preferences;
    this.settingsRevision = snapshot.revision;
    this.updateChannel = this.prefs.updateChannel === 'beta' ? 'beta' : 'stable';
    if (!this.themeChanging && !this.themePersisting) this.themeMode = this.readThemeMode(snapshot);
  }

  private async refreshRouting(): Promise<void> {
    const generation = this.settingsGeneration;
    try {
      const routing = await Api.activeDictation();
      if (generation === this.settingsGeneration) this.dictation = routing;
    } catch (_) {
      if (generation === this.settingsGeneration) this.dictation = { pipelineMode: '', speech: '路由读取失败' };
    }
  }

  private async refreshPreferences(): Promise<void> {
    const generation = ++this.settingsGeneration;
    try {
      const snapshot = await Api.settings();
      if (generation !== this.settingsGeneration || snapshot.revision < this.settingsRevision) return;
      this.acceptSnapshot(snapshot);
      await this.refreshRouting();
    } catch (_) {
      if (generation !== this.settingsGeneration) return;
      this.settingsRevision = -1;
      this.error = '设置读取失败，请重新加载';
    }
  }

  private async reconcileFailure(message: string): Promise<void> {
    this.audioPointer = '';
    this.audioReset++;
    this.error = message || '保存失败，请核对当前设置';
    notify(this.error);
    await this.refreshPreferences();
  }

  private async reload(): Promise<void> {
    try {
      await this.refreshPreferences();
      if (this.settingsRevision < 0) return;
      const startup: StartupSnapshot = await Api.startupSnapshot();
      this.contract = startup.contractVersion ?? '';
      this.capabilities = await Api.platformCapabilities();
      this.microphones = await Api.microphoneDevices();
      const history: HistoryEntry[] = await Api.history();
      this.historyCount = history.length;
      await this.loadSyncStatus();
      await this.loadMicPermission();
      await this.loadUpdateChannel();
      // Keep the window in step with the stored preference (the shell also applies
      // it on boot; re-applying here is idempotent and self-heals a stale window).
      this.applyCurrentAppearance();
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    }
  }

  private async loadUpdateChannel(): Promise<void> {
    const generation = this.settingsGeneration;
    try {
      const channel: string = await Api.getUpdateChannel();
      if (generation === this.settingsGeneration) this.updateChannel = channel === 'beta' ? 'beta' : 'stable';
    } catch (_) { /* Keep the last confirmed snapshot. */ }
  }

  private updateChannelIndex(): number {
    return this.updateChannel === 'beta' ? 1 : 0;
  }

  private async switchUpdateChannel(index: number): Promise<void> {
    if (index < 0 || index >= UPDATE_CHANNELS.length || this.updateChecking || this.busy || this.settingsRevision < 0) return;
    const next: string = UPDATE_CHANNELS[index];
    if (next === this.updateChannel) return;
    this.busy = true;
    try {
      const saved: SettingsSnapshot = await Api.saveUpdateChannel(next, this.settingsRevision);
      this.acceptSnapshot(saved);
      this.updateNote = '';
      this.updateReleaseUrl = '';
      this.updateAvailable = false;
      notify('更新渠道已切换为' + (this.updateChannel === 'beta' ? ' Beta' : '正式版'));
    } catch (error) {
      await this.reconcileFailure((error as Error).message || '切换更新渠道失败');
    } finally {
      this.busy = false;
    }
  }

  private currentAppVersion(): string {
    return AppStorage.get<string>('appVersion') ?? '';
  }

  private async checkForUpdates(): Promise<void> {
    if (this.updateChecking) return;
    this.updateChecking = true;
    this.updateNote = '正在检查更新…';
    try {
      const result: UpdateCheckResult = await Api.checkUpdate(this.currentAppVersion(), this.updateChannel);
      this.updateAvailable = result.hasUpdate === true;
      this.updateReleaseUrl = result.releaseUrl ?? '';
      if (this.updateAvailable) {
        this.updateNote = '发现新版本 ' + (result.tagName.length > 0 ? result.tagName : result.latestVersion) + '（点按前往下载）';
        notify('发现新版本 ' + result.latestVersion);
      } else {
        this.updateNote = '当前已是最新（' + (result.latestVersion.length > 0 ? result.latestVersion : this.currentAppVersion()) + '）';
        notify('当前已是最新版本');
      }
    } catch (error) {
      this.updateAvailable = false;
      this.updateNote = '检查失败：' + (error as Error).message;
    } finally {
      this.updateChecking = false;
    }
  }

  private async openUpdateDownload(): Promise<void> {
    const url: string = this.updateReleaseUrl.length > 0
      ? this.updateReleaseUrl
      : 'https://github.com/Open-Less/openless/releases';
    try {
      await Api.openExternalUrl(url);
    } catch (error) {
      notify('无法打开浏览器');
    }
  }

  private rememberSyncEnabled(): void {
    if (this.viewActive && this.encrypted !== null) this.cachedSyncEnabled = this.encrypted.enabled === true;
  }

  private async loadSyncStatus(): Promise<void> {
    this.syncStatusReady = false;
    try {
      this.encrypted = await EncryptedSync.status();
    } catch (error) {
      this.encrypted = null;
      this.syncNote = '加密同步状态读取失败，可点击刷新重试';
    }
    try {
      const auth = await Api.marketplaceAuthStatus();
      if (!this.viewActive) return;
      const wasSignedIn = this.syncLoggedIn;
      this.syncLoggedIn = auth.signedIn === true;
      if (!this.syncLoggedIn) {
        if (wasSignedIn) LoginSession.signedOut();
        this.syncAccount = '';
        this.syncStatus = '未登录市场 GitHub';
        this.syncHasSnapshot = false;
        this.syncCountsText = '';
        this.syncLast = '';
        this.syncRevision = 0;
        return;
      }
      this.syncAccount = this.loginSnapshot.login || this.prefs.marketplaceDevLogin || this.syncAccount;
      const sync: CloudSyncStatus = await Api.cloudSyncStatus();
      this.syncRevision = sync.revision ?? 0;
      this.syncHasSnapshot = sync.hasSnapshot === true;
      this.syncLast = sync.updatedAt !== undefined && sync.updatedAt !== null ? sync.updatedAt : '';
      if (this.syncHasSnapshot && sync.counts !== undefined) {
        const dict: number = sync.counts.dictionary ?? 0;
        const rules: number = sync.counts.corrections ?? 0;
        const packs: number = sync.counts.stylePacks ?? 0;
        this.syncCountsText = '词典 ' + dict.toString() + ' · 纠错 ' + rules.toString() + ' · 风格 ' + packs.toString();
      } else {
        this.syncCountsText = '';
      }
      this.syncStatus = this.syncHasSnapshot ? '云端快照可用' : '已登录，尚无云端快照';
      this.syncStatusReady = true;
    } catch (error) {
      this.syncHasSnapshot = false;
      this.syncCountsText = '';
      this.syncLast = '';
      this.syncRevision = 0;
      this.syncStatus = this.syncLoggedIn ? '云端状态暂不可用' : '未登录';
    }
  }

  private readThemeMode(snapshot: SettingsSnapshot): string {
    const mode: string = snapshot.preferences.themeMode ?? 'system';
    return THEME_IDS.indexOf(mode) >= 0 ? mode : 'system';
  }

  private async loadMicPermission(): Promise<void> {
    try {
      const raw: string = await Api.raw('check_microphone_permission', '{}');
      const reply: NativeReply = JSON.parse(raw) as NativeReply;
      if (!reply.ok || reply.value === undefined || reply.value === null) {
        this.micPermission = 'unknown';
        return;
      }
      const serialized: string = JSON.stringify(reply.value);
      this.micPermission = serialized.split('"').join('');
    } catch (error) {
      this.micPermission = 'unknown';
    }
  }

  /** Writes one boolean preference; the snapshot comes back so the UI never guesses. */
  private async writeBool(pointer: string, value: boolean): Promise<boolean> {
    if (this.busy || this.settingsRevision < 0) return false;
    if (pointer === '/harmonySystemSpeechEnabled' && this.dictation.pipelineMode !== 'traditional') return false;
    this.busy = true;
    try {
      const snapshot: SettingsSnapshot = await Api.writeBool(pointer, value, this.settingsRevision);
      this.acceptSnapshot(snapshot);
      if (pointer === '/harmonySystemSpeechEnabled') await this.refreshRouting();
      this.error = '';
      return true;
    } catch (error) {
      await this.reconcileFailure((error as Error).message);
      return false;
    } finally {
      this.busy = false;
    }
  }

  private async writeString(pointer: string, value: string): Promise<boolean> {
    if (this.busy || this.settingsRevision < 0) return false;
    this.busy = true;
    try {
      const snapshot: SettingsSnapshot = await Api.writeString(pointer, value, this.settingsRevision);
      this.acceptSnapshot(snapshot);
      this.error = '';
      return true;
    } catch (error) {
      await this.reconcileFailure((error as Error).message);
      return false;
    } finally {
      this.busy = false;
    }
  }

  private async saveShortcut(action: string, index: number): Promise<void> {
    if (this.shortcutsSaving || index < 0) return;
    const next: ShortcutPreferences = {
      dictation: action === 'dictation' ? index : this.shortcuts.dictation,
      tabs: action === 'tabs' ? index : this.shortcuts.tabs
    };
    this.shortcutsSaving = true;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      await PcShortcuts.save(context, next);
    } catch (error) {
      notify('无法保存快捷键');
    } finally {
      this.shortcutsSaving = false;
    }
  }

  // ── Appearance ──────────────────────────────────────────────────────────────

  /**
   * Appearance is a real preference: persist `/themeMode`, then push it into the
   * application context so light/dark follows the user instead of the system.
   */
  private async applyTheme(theme: string): Promise<void> {
    if (!this.viewActive || this.themeChanging || this.themePersisting || this.themeMode === theme) return;
    this.themeChanging = true;
    const generation: number = ++this.themeGeneration;
    const previous = this.themeMode;
    this.themeMode = theme;
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    this.themePersisting = true;
    const saved: boolean = await this.writeString('/themeMode', theme);
    this.themePersisting = false;
    // Persistence is not an animation: even a departed page must commit it.
    if (saved && context !== undefined) Appearance.apply(context, theme);
    if (!this.viewActive || generation !== this.themeGeneration) {
      this.themeChanging = false;
      this.reconcileTheme(context);
      return;
    }
    if (!saved) {
      this.themeChanging = false;
      this.themeMode = previous;
      notify('外观切换失败');
      return;
    }
    const reduced: boolean = AppStorage.get<boolean>('reduceMotion') === true;
    this.getUIContext().animateTo({ duration: reduced ? 0 : 120, curve: Curve.EaseOut, onFinish: () => {
      if (!this.viewActive || generation !== this.themeGeneration) return;
      this.getUIContext().animateTo({ duration: reduced ? 0 : 240, curve: Curve.EaseInOut,
        onFinish: () => {
          if (!this.viewActive || generation !== this.themeGeneration) return;
          this.themeChanging = false;
        } }, () => {
        if (this.viewActive && generation === this.themeGeneration) AppStorage.setOrCreate<number>('appearanceOpacity', 1);
      });
    } }, () => {
      if (this.viewActive && generation === this.themeGeneration) AppStorage.setOrCreate<number>('appearanceOpacity', reduced ? 1 : 0.45);
    });
    if (this.getUIContext().getHostContext() !== undefined) {
      notify('外观已切换为' + this.themeLabel(theme));
    } else {
      notify('外观已保存，重启后生效');
    }
  }

  /** Cancellation reconciles from persisted preferences, never optimistic UI. */
  private reconcileTheme(context: common.UIAbilityContext | undefined): void {
    const mode = this.prefs.themeMode ?? 'system';
    if (context !== undefined) Appearance.apply(context as common.UIAbilityContext, mode);
    this.themeMode = mode;
  }

  /** Pushes the saved 跟随系统/浅色/深色 preference into the ability context. */
  private applyCurrentAppearance(): boolean {
    const context = this.getUIContext().getHostContext();
    if (context === undefined) return false;
    Appearance.apply(context as common.UIAbilityContext, this.themeMode);
    return true;
  }

  private async saveAppearance(accent: number, canvas: string): Promise<void> {
    if (this.appearanceSaving) return;
    this.appearanceSaving = true;
    const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
    try {
      await Appearance.save(context, accent, canvas);
      this.getUIContext().animateTo({ duration: AppStorage.get<boolean>('reduceMotion') === true ? 0 : 260, curve: Curve.EaseInOut }, () => {
        AppStorage.setOrCreate<number>('accentIndex', accent);
        AppStorage.setOrCreate<string>('canvasStyle', canvas);
      });
    } catch (error) { notify('外观保存失败，请重试'); }
    finally { this.appearanceSaving = false; }
  }

  private applyThemeIndex(index: number): void {
    if (index < 0 || index >= THEME_IDS.length) return;
    this.applyTheme(THEME_IDS[index]);
  }

  // ── Microphone and permissions ──────────────────────────────────────────────

  private async toggleMicTest(): Promise<void> {
    if (!this.viewActive || this.route !== 'settings-models' || this.micChanging) return;
    const generation: number = this.micGeneration;
    this.micChanging = true;
    try {
      if (this.micTesting) {
        await Api.stopMicrophoneMonitor();
        this.micTesting = false;
        notify('已停止电平检测');
      } else {
        await Api.startMicrophoneMonitor(this.prefs.microphoneDeviceName ?? '');
        this.micTesting = true;
        if (!this.viewActive || generation !== this.micGeneration || this.route !== 'settings-models') {
          await this.stopMicTest();
        }
      }
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
      this.micTesting = false;
    } finally {
      this.micChanging = false;
    }
  }

  private async refreshMicrophones(): Promise<void> {
    try {
      this.microphones = await Api.microphoneDevices();
      notify('已重新检测输入设备');
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    }
  }

  private async pickMicrophone(name: string): Promise<void> {
    this.micOpen = false;
    const saved: boolean = await this.writeString('/microphoneDeviceName', name);
    notify(saved ? (name.length === 0 ? '已改用系统默认麦克风' : '已切换麦克风：' + name) : '切换麦克风失败');
  }

  private pickMicrophoneByIndex(index: number): void {
    if (index <= 0) {
      this.pickMicrophone('');
      return;
    }
    if (index - 1 < this.microphones.length) {
      this.pickMicrophone(this.microphones[index - 1]);
    }
  }

  private async requestMic(): Promise<void> {
    if (this.micPermission === 'denied') {
      await this.openMicSettings();
      return;
    }
    try {
      const result: string = await Api.requestMicrophone();
      this.micPermission = result;
      notify(result === 'granted' ? '麦克风权限已开启' : '未获得授权；可到系统设置里手动开启');
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
      notify('请求麦克风权限失败');
    }
  }

  private async openMicSettings(): Promise<void> {
    try {
      await Api.openSystemMicrophoneSettings();
      notify('已打开系统的麦克风权限页');
    } catch (error) {
      this.error = (error as Error).message;
    }
  }

  // ── Data ────────────────────────────────────────────────────────────────────

  private async clearAllHistory(): Promise<void> {
    if (this.clearing) return;
    this.clearing = true;
    try {
      const result = await Api.clearHistory();
      this.clearOpen = false;
      if (result.remaining) this.historyCount = result.remaining.length;
      notify(result.cleanupFailed ? '记录已删除，但部分录音文件未能清理' : '本机识别历史已清空');
      this.error = '';
      await this.reload();
    } catch (error) {
      this.error = (error as Error).message;
      notify('清空历史失败');
    } finally {
      this.clearing = false;
    }
  }

  private async exportLog(): Promise<void> {
    try {
      this.logPath = await Api.exportErrorLog('');
      notify('诊断日志已导出');
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
      notify('导出诊断日志失败');
    }
  }

  // ── Cloud sync & GitHub account ──────────────────────────────────────────────

  private clearSyncSecrets(): void {
    this.syncPassword = '';
    this.syncConfirmation = '';
    this.syncCurrentPassword = '';
    this.syncPreview = null;
  }

  private async saveSyncServer(): Promise<void> {
    if (this.syncing) return;
    this.syncing = true;
    this.sheetError = '';
    try {
      const origin = this.serverDraft.trim();
      const isDefault = origin.length === 0 || origin === 'https://apic.openless.top:9443';
      this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_configure_server', JSON.stringify({
        origin: isDefault ? null : origin, token: isDefault ? '' : this.serverToken
      }));
      if (!isDefault) this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_sign_in_with_token');
      this.serverOpen = false;
      this.serverToken = '';
      notify('同步服务器已保存');
    } catch (error) { this.sheetError = (error as Error).message; }
    finally { this.syncing = false; }
  }

  private async toggleEncrypted(enabled: boolean): Promise<void> {
    if (this.syncing) return;
    if (enabled) { await this.preparePassword(false); return; }
    this.syncing = true;
    try { this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_set_enabled', '{"enabled":false}'); }
    catch (error) { notify((error as Error).message); }
    finally { this.syncing = false; }
  }

  private async reviewEncryptedBackup(): Promise<void> {
    if (this.syncing || this.loginBusy) return;
    this.syncing = true;
    this.clearSyncSecrets();
    this.sheetError = '';
    this.conflictSide = 0;
    try {
      const status = await EncryptedSync.status('cloud_sync_e2ee_refresh_backup_metadata');
      if (!this.viewActive || this.route !== 'settings-account') return;
      this.encrypted = status;
      if (!status.hasCloudSnapshot || !status.remoteRevision) {
        notify('暂无云端加密备份');
        return;
      }
      const preview = await EncryptedSync.preview(status.remoteRevision);
      if (!this.viewActive || this.route !== 'settings-account') return;
      this.syncPreview = preview;
      this.passwordStep = 'review';
      this.passwordOpen = true;
    } catch (error) {
      if (this.viewActive) notify((error as Error).message || '读取云端备份失败');
    } finally {
      this.syncing = false;
    }
  }

  private async preparePassword(change: boolean): Promise<void> {
    if (this.syncing) return;
    this.syncing = true;
    this.sheetError = '';
    this.clearSyncSecrets();
    this.passwordStep = 'recover';
    this.conflictSide = 0;
    this.passwordOpen = true;
    try {
      this.encrypted = await EncryptedSync.status();
      const preparation = await EncryptedSync.prepare(this.encrypted);
      this.encrypted = preparation.status;
      this.passwordStep = change && this.encrypted.hasCloudSnapshot === true ? 'change' :
        preparation.nextStep === 'create' ? 'create' : 'unlock';
      // Always require password entry on enable, even if a remembered key exists.
      this.passwordOpen = true;
    } catch (error) {
      this.sheetError = (error as Error).message;
      // Preparation runs durable recovery first. Do not offer a new cloud
      // password as a way to decrypt a local wrapping-key/journal failure.
      try { this.encrypted = await EncryptedSync.status(); } catch (_) {}
    }
    finally { this.syncing = false; }
  }

  private async saveSyncPassword(): Promise<void> {
    if (this.syncing || this.encrypted === null) return;
    if (this.passwordStep === 'recover') { await this.preparePassword(false); return; }
    const restoring: boolean = this.passwordStep === 'review';
    this.syncing = true;
    this.sheetError = '';
    try {
      if (this.passwordStep !== 'review' && this.passwordStep !== 'change') {
        const preparation = await EncryptedSync.prepare(this.encrypted);
        this.encrypted = preparation.status;
        this.passwordStep = preparation.nextStep === 'create' ? 'create' : 'unlock';
      }
      if (this.passwordStep === 'review') {
        if (this.syncPreview !== null) {
          this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_apply_restore', JSON.stringify({
            previewId: this.syncPreview.previewId, mode: 'merge',
            conflictChoices: this.syncPreview.conflicts.map((item: SyncConflict): SyncChoice => ({ id: item.id, side: this.conflictSide === 0 ? 'local' : 'cloud' }))
          }));
          // The preview is single-use. If enabling fails, retry only enable,
          // never apply the already committed restore or unlock with an empty password.
          this.syncPreview = null;
        }
      } else if (this.passwordStep === 'create') {
        this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_create', JSON.stringify({
          password: this.syncPassword, passwordConfirmation: this.syncConfirmation, rememberKey: true,
          consentVersion: SYNC_CONSENT, observedRevision: this.encrypted.remoteRevision ?? '0'
        }));
      } else {
        if (this.passwordStep === 'change') {
          this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_change_password', JSON.stringify({
            currentPassword: this.syncCurrentPassword, newPassword: this.syncPassword,
            confirmation: this.syncConfirmation, rememberKey: true
          }));
        } else {
          this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_unlock', JSON.stringify({ password: this.syncPassword, rememberKey: true }));
        }
        const preparation = await EncryptedSync.prepare(this.encrypted);
        this.encrypted = preparation.status;
        if (preparation.nextStep === 'restore_review') {
          this.syncPreview = await EncryptedSync.preview(this.encrypted.remoteRevision ?? '0');
          this.syncPassword = ''; this.syncConfirmation = ''; this.syncCurrentPassword = '';
          this.passwordStep = 'review';
          return;
        }
      }
      this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_set_enabled', '{"enabled":true}');
      this.passwordOpen = false;
      this.clearSyncSecrets();
      notify('已开启端到端加密云同步');
      // A backend revision notification alone does not reload this page's
      // settings snapshot. Do not leave stale preferences/CAS revision visible.
      if (restoring) await this.reload();
    } catch (error) { this.sheetError = (error as Error).message; }
    finally { this.syncing = false; }
  }

  private async syncEncryptedNow(): Promise<void> {
    if (this.syncing) return;
    // Retrying prepare runs Core's durable local recovery before requesting a
    // cloud password/review. A cloud password cannot decrypt the local journal.
    if (this.encrypted?.recoveryRequired === true || this.encrypted?.keyState === 'locked' ||
      this.encrypted?.syncState === 'recovery_required' || this.encrypted?.syncState === 'conflict' ||
      this.encrypted?.syncState === 'unlock_required') {
      await this.preparePassword(false);
      return;
    }
    this.syncing = true;
    try { this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_sync_now'); notify('加密同步完成'); }
    catch (error) { notify((error as Error).message); }
    finally { this.syncing = false; }
  }

  private cancelLogin(): void {
    LoginSession.cancel().catch(() => notify('取消登录失败，请重试'));
  }

  private async startLogin(): Promise<void> {
    if (this.loginBusy || this.syncing || !this.viewActive) return;
    await LoginSession.start();
  }

  private async changeSyncSession(signOut: boolean): Promise<void> {
    if (this.syncing || this.loginBusy || !this.encrypted?.account) return;
    this.syncing = true;
    try {
      const result = await EncryptedSync.status(signOut ? 'cloud_sync_e2ee_sign_out' : 'cloud_sync_e2ee_lock');
      if (!this.viewActive) return;
      this.encrypted = result;
      this.clearSyncSecrets();
      if (signOut) this.logoutOpen = false;
      notify(signOut ? '已退出自建同步账户' : '已锁定加密同步');
    } catch (error) {
      if (this.viewActive) {
        notify((error as Error).message || '同步账户操作失败');
        try { this.encrypted = await EncryptedSync.status(); } catch (_) {}
      }
    } finally {
      this.syncing = false;
    }
  }

  private async logoutAccount(): Promise<void> {
    if (this.loginBusy || this.syncing) return;
    this.loginBusy = true;
    try {
      await Api.marketplaceLogout();
      LoginSession.signedOut();
      if (!this.viewActive) return;
      this.syncLoggedIn = false;
      this.syncAccount = '';
      this.syncHasSnapshot = false;
      this.syncCountsText = '';
      this.syncLast = '';
      this.syncRevision = 0;
      this.syncStatusReady = false;
      this.syncStatus = '未登录';
      this.syncNote = '已退出账户，本机词典、历史与设置已保留';
      this.logoutOpen = false;
      await this.loadSyncStatus();
      notify('已退出 GitHub');
    } catch (error) {
      if (this.viewActive) {
        this.syncNote = '退出失败：' + (error as Error).message;
        notify('退出失败');
      }
    } finally {
      this.loginBusy = false;
    }
  }

  private async openLoginPage(): Promise<void> {
    if (this.loginVerificationUri.length === 0) return;
    try {
      await Api.openExternalUrl(this.loginVerificationUri);
    } catch (error) {
      notify('无法打开 GitHub 授权网页');
    }
  }

  private async copyLoginCode(): Promise<void> {
    if (this.loginCode.length === 0) return;
    try {
      await Api.copyText(this.loginCode);
      notify('已复制登录代码');
    } catch (error) {
      notify('复制失败');
    }
  }

  private async syncUpload(): Promise<void> {
    if (!this.syncLoggedIn || !this.syncStatusReady || this.syncing) return;
    this.syncing = true;
    this.syncNote = '正在上传…';
    try {
      // CloudSyncUiPreferences uses deny_unknown_fields (only optional locale / fontScale).
      await Api.cloudSyncUpload(this.syncRevision, '{}');
      await this.reload();
      this.syncNote = '已上传，等待其他设备合并';
      notify('偏好已上传');
    } catch (error) {
      this.syncNote = '上传失败：' + (error as Error).message;
    } finally {
      this.syncing = false;
    }
  }

  private async syncRestore(): Promise<void> {
    if (!this.syncLoggedIn || !this.syncStatusReady || !this.syncHasSnapshot || this.syncing) return;
    this.syncing = true;
    this.syncNote = '正在恢复…';
    try {
      await Api.cloudSyncRestore();
      await this.reload();
      this.applyCurrentAppearance();
      this.syncNote = '已从云端恢复偏好';
      this.restoreOpen = false;
      notify('已从云端恢复偏好');
    } catch (error) {
      this.syncNote = '恢复失败：' + (error as Error).message;
    } finally {
      this.syncing = false;
    }
  }

  private async deleteEncryptedBackup(): Promise<void> {
    if (this.syncing || !this.deleteVault || !this.deleteRevision) return;
    this.syncing = true;
    try {
      this.encrypted = await EncryptedSync.status('cloud_sync_e2ee_delete_remote', JSON.stringify({
        expectedVaultId: this.deleteVault, observedRevision: this.deleteRevision, confirmed: true
      }));
      this.syncNote = '云端加密备份已删除';
    } catch (error) {
      this.syncNote = '删除失败：' + (error as Error).message;
    } finally {
      this.syncing = false;
      this.syncDeleteOpen = false;
    }
  }

  private async syncDelete(): Promise<void> {
    if (!this.syncLoggedIn || !this.syncStatusReady || !this.syncHasSnapshot || this.syncing) return;
    this.syncing = true;
    this.syncNote = '正在删除…';
    try {
      await Api.cloudSyncDelete(this.syncDeleteRevision);
      await this.reload();
      this.syncNote = '云端快照已删除';
      notify('云端快照已删除');
    } catch (error) {
      this.syncNote = '删除失败：' + (error as Error).message;
    } finally {
      this.syncing = false;
      this.syncDeleteOpen = false;
    }
  }

  // ── Derived labels ──────────────────────────────────────────────────────────

  private isWide(): boolean {
    return Layout.isWide(this.bp);
  }

  /** iOS prints `"OpenLess " + CFBundleShortVersionString`; same shape here. */
  private versionLabel(): string {
    const raw: string | undefined = AppStorage.get<string>('appVersion');
    if (raw === undefined || raw.length === 0) return 'OpenLess';
    return 'OpenLess ' + raw;
  }

  private themeLabel(theme: string): string {
    if (theme === 'light') return '浅色';
    if (theme === 'dark') return '深色';
    return '跟随系统';
  }

  private themeIndex(): number {
    for (let index = 0; index < THEME_IDS.length; index++) {
      if (THEME_IDS[index] === this.themeMode) return index;
    }
    return 0;
  }

  private micOptions(): string[] {
    const options: string[] = ['系统默认'];
    for (let index = 0; index < this.microphones.length; index++) {
      options.push(this.microphones[index]);
    }
    return options;
  }

  private micIndex(): number {
    const name: string = this.prefs.microphoneDeviceName ?? '';
    if (name.length === 0) return 0;
    for (let index = 0; index < this.microphones.length; index++) {
      if (this.microphones[index] === name) return index + 1;
    }
    return 0;
  }

  /** `AccountProfileHeader` equivalent: the login name, or the sign-in prompt. */
  private profileAvatar(): string {
    if (!this.syncLoggedIn) return '';
    const login = this.syncAccount.trim();
    const url = this.loginSnapshot.login === login ? this.loginSnapshot.avatarUrl : '';
    if (url && /^https:\/\/avatars\.githubusercontent\.com\//i.test(url)) return url;
    // The current native poll returns only login. Preferences restore it on restart.
    return login !== 'GitHub' && /^[a-z0-9-]{1,39}$/i.test(login) ? 'https://avatars.githubusercontent.com/' + login + '?s=192' : '';
  }

  private profileTitle(): string {
    if (this.syncLoggedIn) {
      return this.syncAccount.length > 0 ? this.syncAccount : 'GitHub 账户';
    }
    return '登录 GitHub 账户';
  }

  private lastSyncValue(): string {
    return this.syncLast.length > 0 ? this.syncLast : '—';
  }

  private syncFooter(): string {
    return '云端修订 ' + this.syncRevision.toString() +
      ' · 手动上传与恢复快照，不表示后台同步或端到端加密已开启。密钥留在系统密钥库，不上传；删除只移除云端快照，本机偏好与历史保留。';
  }

  // ── Search and grouping (local only) ────────────────────────────────────────

  private isRoot(): boolean {
    return this.route === Nav.SETTINGS;
  }

  private pageTitle(): string {
    return this.isRoot() ? '设置' : Nav.label(this.route);
  }

  private keyboardKeywords(id: string): string {
    switch (id) {
      case 'settings-ime-schemes': return '九键 双拼 五笔 全拼 输入法 联系人 常用语 vocabulary';
      case 'settings-ime-layout': return '键盘外观 数字行 候选 手写 字号 字体 layout';
      case 'settings-ime-feedback': return '按键音 震动 振动 气泡 长按 滑动 触感 feedback';
      case 'settings-ime-assist': return '翻译输出语言 词库学习 自动学习 纠错 模糊音 自动空格 双击空格 剪贴板 typing translation fuzzy clipboard';
      case 'settings-ime-experimental': return '隐私与安全 清除缓存 拍照 语音草稿 输入到电脑 配对 远程麦克风 remote';
      default: return '';
    }
  }

  private matchesDestination(entry: SettingsDestination, needle: string): boolean {
    if (needle.length === 0 || (entry.title + ' ' + entry.summary).toLowerCase().indexOf(needle) >= 0) return true;
    // The five IME pages share one renderer, not one search index.
    if (entry.id.startsWith('settings-ime-')) {
      return ('键盘 输入法 keyboard input ime ' + this.keyboardKeywords(entry.id)).includes(needle);
    }
    for (let index: number = 0; index < GROUP_SPECS.length; index++) {
      const spec: SettingsGroupSpec = GROUP_SPECS[index];
      if (entry.groups.indexOf(spec.id) >= 0 &&
        (spec.title + ' ' + spec.keywords).toLowerCase().indexOf(needle) >= 0) return true;
    }
    return false;
  }

  /** L1 search returns category entry points, never inline setting controls. */
  private navEntries(): SettingsDestination[] {
    const entries: SettingsDestination[] = Nav.settingsItems().filter((item: SettingsDestination) =>
      item.id !== 'settings-installation');
    const needle: string = this.query.trim().toLowerCase();
    return entries.filter((entry: SettingsDestination) => (entry.section.length > 0 ||
      (needle.length > 0 && entry.id === 'settings-diagnostics')) &&
      Nav.available(entry.id, this.isWide()) && this.matchesDestination(entry, needle));
  }

  /** L2 search is strictly scoped to its route; it cannot leak other groups. */
  private visibleIds(): string[] {
    const selected: SettingsDestination | undefined = Nav.settingsPage(this.route);
    if (selected === undefined || !Nav.canDisplay(this.route, this.isWide())) return [];
    const needle: string = this.detailQuery.trim().toLowerCase();
    if (needle.length === 0 || selected.title.toLowerCase().indexOf(needle) >= 0) return selected.groups;
    if (selected.id.startsWith('settings-ime-')) {
      if (!this.matchesDestination(selected, needle)) return [];
      if (selected.groups.includes('typing') && '翻译输出语言 translation'.includes(needle)) return ['typing'];
      return selected.groups;
    }
    const out: string[] = [];
    for (let index: number = 0; index < GROUP_SPECS.length; index++) {
      const spec: SettingsGroupSpec = GROUP_SPECS[index];
      if (selected.groups.indexOf(spec.id) >= 0 &&
        (spec.title + ' ' + spec.keywords).toLowerCase().indexOf(needle) >= 0) out.push(spec.id);
    }
    return out;
  }

  private shows(id: string): boolean {
    return this.visibleIds().indexOf(id) >= 0;
  }

  private rootVersionVisible(): boolean {
    const needle: string = this.query.trim().toLowerCase();
    return needle.length === 0;
  }

  private rootNothingMatched(): boolean {
    return this.navEntries().length === 0 && !this.rootVersionVisible();
  }

  private versionVisible(): boolean {
    if (this.route !== 'settings-about') return false;
    const needle: string = this.detailQuery.trim().toLowerCase();
    return needle.length === 0 || '版本 版本号 openless version'.indexOf(needle) >= 0;
  }

  private nothingMatched(): boolean {
    return this.isRoot() ? this.rootNothingMatched() : this.visibleIds().length === 0 && !this.versionVisible();
  }

  private sectionEntries(section: string): SettingsDestination[] {
    return this.navEntries().filter((entry: SettingsDestination) => entry.section === section ||
      (section === '帮助与关于' && entry.id === 'settings-diagnostics'));
  }

  private entryValue(id: string): string {
    if (id === 'settings-account') return this.syncLoggedIn ? '已登录' : '未登录';
    if (id === 'settings-models') return this.dictation.speech;
    if (id === 'settings-general') return this.themeLabel(this.themeMode);
    if (id === 'settings-keyboard') return this.capabilities.supportsImeInput === true ? '已内置' : '未接入';
    return '';
  }

  private async saveRetention(index: number): Promise<void> {
    const days: number[] = [0, 7, 30, 90];
    if (this.busy || this.settingsRevision < 0 || index < 0 || index >= days.length) return;
    this.busy = true;
    try {
      const saved: SettingsSnapshot = await Api.writeNumber('/historyRetentionDays', days[index], this.settingsRevision);
      this.acceptSnapshot(saved);
      this.error = '';
    } catch (error) {
      await this.reconcileFailure((error as Error).message);
    } finally {
      this.busy = false;
    }
  }

  private retentionIndex(): number {
    const index: number = [0, 7, 30, 90].indexOf(this.prefs.historyRetentionDays ?? 0);
    return index;
  }

  // ── View ────────────────────────────────────────────────────────────────────

  @Builder
  private micPermissionRow() {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 6 }) {
        Text(I18n.t('麦克风权限', this.uiLanguage))
          .fontSize(Type.body).lineHeight(Leading.body).fontColor(Palette.text1()).layoutWeight(1)
        Text(I18n.t(this.micPermission === 'granted' ? '已开启' : '前往授权', this.uiLanguage))
          .fontSize(Type.body).lineHeight(Leading.body)
          .fontColor(this.micPermission === 'granted' ? Palette.success() : Palette.danger())
        // iosChevR: scale the prototype's 24-unit viewBox to 15 vp.
        Polyline({ width: 15, height: 15 })
          .points([[9.5 * 15 / 24, 6.5 * 15 / 24], [15 * 15 / 24, 7.5], [9.5 * 15 / 24, 17.5 * 15 / 24]])
          .fill(Color.Transparent).stroke(Palette.text3()).strokeWidth(2.3 * 15 / 24)
          .strokeLineCap(LineCapStyle.Round).strokeLineJoin(LineJoinStyle.Round).accessibilityLevel('no')
      }
      .width('100%').constraintSize({ minHeight: Size.touch })
      .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.xs })
      .scale(rowScale(this.micPress))
    }
    .width('100%').padding(0).borderRadius(0).attributeModifier(new SettingsPress(this.micPress, this.getUIContext()))
    .onClick(() => { if (this.micPermission === 'granted') this.openMicSettings(); else this.requestMic(); })
  }

  build() {
    PageScaffold({
      title: this.pageTitle(),
      showHeader: false,
      scrollable: false,
      gap: Space.sm
    }) {
      Stack({ alignContent: Alignment.TopStart }) {
      Column({ space: Space.sm }) {
        if (this.error.length > 0) {
          ErrorNote({
            message: this.error,
            onRetry: () => {
              this.reload();
            }
          })
        }

        Row({ space: this.isWide() ? Space.lg : 0 }) {
          if (this.isWide()) {
            this.settingsIndex()
          }
          Column() {
            // Visibility keeps L1 mounted: popping L2 restores its query and
            // scroll without reconstruction. Reflow never changes the route.
            Column({ space: Space.sm }) {
              if (!this.deferredSettingsLoad) {
                this.rootBody()
              }
            }
            .width('100%').layoutWeight(1)
            .visibility(this.isRoot() ? Visibility.Visible : Visibility.None)

            Column({ space: Space.sm }) {
              if (this.route === 'settings-advanced') {
                CredentialsPage({ onPreferencesChanged: () => this.onModelChange() })
              } else {
                this.detailBody()
              }
            }
            .width('100%').layoutWeight(1)
            .visibility(this.isRoot() ? Visibility.None : Visibility.Visible)
          }
          .layoutWeight(1).height('100%')
        }
        .width('100%').layoutWeight(1).alignItems(VerticalAlign.Top)

        // Sheet anchors must not consume a Column gap per sheet below the list.
        Stack() {
          this.sheets()
        }.width(0).height(0).position({ x: 0, y: 0 })
      }
      .width('100%')
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)
      // Truly floating: no surrounding plate, rect, backdrop or hit-area. The
      // capsule and its trailing button float over the scrolling list on the
      // root canvas, so list content passes continuously underneath.
      if (this.isRoot()) {
        this.rootToolbar()
      }
      }
      .width('100%')
      .layoutWeight(1)
    }
  }

  /** HTML renderNav2SettingsRootBody: one trailing search button; input replaces the top toolbar. */
  @Builder
  rootToolbar() {
    Row({ space: 8 }) {
      Column() { this.searchBar() }.layoutWeight(1).height(44)
        .opacity(this.settingsSearchOpen ? 1 : 0)
        .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
        .scale({ x: this.settingsSearchOpen ? 1 : 0.12, y: 1, centerX: '100%' })
        .animation({ duration: this.reduceMotion ? 0 : 340, curve: curves.cubicBezierCurve(0.32, 0.72, 0, 1) })
        .hitTestBehavior(this.settingsSearchOpen ? HitTestMode.Default : HitTestMode.None)
        .accessibilityLevel(this.settingsSearchOpen ? 'auto' : 'no-hide-descendants')
      Stack() {
        IconButton({ symbol: 'search', onTap: () => this.toggleSettingsSearch() })
          .accessibilityText('搜索设置').id('settings-search-open')
          .opacity(this.settingsSearchOpen ? 0 : 1)
          .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
          .hitTestBehavior(this.settingsSearchOpen ? HitTestMode.None : HitTestMode.Default)
          .accessibilityLevel(this.settingsSearchOpen ? 'no-hide-descendants' : 'auto')
        IconButton({ symbol: 'close', onTap: () => this.toggleSettingsSearch() })
          .accessibilityText('关闭搜索').id('settings-search-close')
          .opacity(this.settingsSearchOpen ? 1 : 0)
          .scale({ x: this.settingsSearchOpen ? 1 : 0.55, y: this.settingsSearchOpen ? 1 : 0.55 })
          .animation({ duration: this.reduceMotion ? 0 : 220, curve: Curve.EaseOut })
          .hitTestBehavior(this.settingsSearchOpen ? HitTestMode.Default : HitTestMode.None)
          .accessibilityLevel(this.settingsSearchOpen ? 'auto' : 'no-hide-descendants')
      }.width(44).height(44)
    }.width('100%').height(44).flexShrink(0).alignItems(VerticalAlign.Center)
      .id('settings-root-toolbar')
      .zIndex(10)
      .hitTestBehavior(HitTestMode.Transparent)
  }

  /** L1 search filters stable entry points without starting services or writing preferences. */
  @Builder
  searchBar() {
    Row() {
      Image($r('app.media.market_search')).width(18).height(18).flexShrink(0)
        .objectFit(ImageFit.Contain).margin({ right: 8 })
        .fillColor($r('app.color.subpage_secondary'))
      TextInput({ text: $$this.query, placeholder: I18n.t('搜索设置项…', this.uiLanguage) })
        .id('settings-search-input').focusable(this.settingsSearchOpen).layoutWeight(1).height(42).padding({ left: 2, right: 2 }).fontSize(16)
        .borderRadius(0).caretStyle({ width: 1.5, color: Palette.accent() }).cancelButton({ style: CancelButtonStyle.INVISIBLE })
        .fontColor(Palette.text1()).placeholderColor($r('app.color.subpage_secondary'))
        .backgroundColor(Color.Transparent).enterKeyType(EnterKeyType.Search)
        .onSubmit(() => this.getUIContext().getFocusController().clearFocus())
      if (this.query.length > 0) {
        Button({ type: ButtonType.Circle }) {
          Image($r('app.media.subpage_close')).width(12).height(12)
        }.width(24).height(24).margin({ left: 8 }).backgroundColor($r('app.color.subpage_clear'))
          .accessibilityText('清除').onClick(() => {
            this.query = '';
            this.getUIContext().getFocusController().requestFocus('settings-search-input');
          })
      }
    }.width('100%').height(44).borderRadius(22).padding({ left: 14, right: 14 })
      .backgroundColor(Color.Transparent)
      .backgroundEffect({ radius: 22, saturation: 1.6, brightness: 1, color: $r('app.color.subpage_glass') })
      .linearGradient({ angle: 180, colors: [['#18FFFFFF', 0], ['#00FFFFFF', 0.48]] })
      .borderWidth(0.75)
      .borderColor(this.rootScrolled ? $r('app.color.subpage_edge') : Color.Transparent)
      .shadow(cardShadow())
      .onClick(() => this.getUIContext().getFocusController().requestFocus('settings-search-input'))
  }

  /** Same L1 tree on phone, tablet and PC; never render editable controls here. */
  @Builder
  rootBody() {
    Scroll(this.rootScroller) {
      Column({ space: Space.lg }) {
        Text(I18n.t('设置', this.uiLanguage)).fontSize(Type.pageTitle).fontWeight(FontWeight.Bold).fontColor(Palette.text1()).width('100%')
          .opacity(this.settingsSearchOpen ? 0 : 1)
          .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
          .accessibilityLevel(this.settingsSearchOpen ? 'no' : 'yes')
        if (this.sectionEntries('账户').length > 0) {
          SettingsAccountEntry({ avatarUrl: this.profileAvatar(), loggedIn: this.syncLoggedIn, name: this.profileTitle(),
            syncLabel: this.syncing && this.encrypted?.enabled === true ? '正在加密云同步' :
              this.cachedSyncEnabled ? '已开启加密同步' : '未开启加密同步', onTap: () => Nav.go('settings-account') })
            .id('settings-entry-settings-account')
        }
        ForEach(['输入与语音', '通用', '帮助与关于'], (section: string) => {
          if (this.sectionEntries(section).length > 0) {
            SettingsSection({ title: section === '账户' ? '' : I18n.t(section, this.uiLanguage) }) {
              ForEach(this.sectionEntries(section), (entry: SettingsDestination, index: number) => {
                SettingsEntryRow({
                  destination: entry.id, symbol: entry.symbol, color: entry.color,
                  title: entry.title,
                  value: this.entryValue(entry.id),
                  showDivider: index < this.sectionEntries(section).length - 1,
                  onTap: () => Nav.go(entry.id)
                })
                .id('settings-entry-' + entry.id)
              }, (entry: SettingsDestination) => 'settings-category-' + entry.id)
            }
          }
        }, (section: string) => section)
        if (this.rootVersionVisible()) {
          this.versionGroup()
        }
        if (this.rootNothingMatched()) {
          this.emptySearch()
        }
      }
      .width('100%')
      // 44 toolbar + Space.sm(12) = 56: keeps the title's resting position
      // unchanged, now as scrollable headroom under the floating toolbar.
      .padding({ top: 56, bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      .alignItems(HorizontalAlign.Start)
    }
    .id('settings-root-list')
    .width('100%').layoutWeight(1).align(Alignment.Top)
    .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
    .onDidScroll(() => { this.rootScrolled = this.rootScroller.currentOffset().yOffset > 0; })
  }

  @Builder
  detailBody() {
    Scroll(this.detailScroller) {
      Column({ space: this.route === 'settings-account' ? 20 : Space.lg }) {
        if (this.route === 'settings-help' || this.route === 'settings-about' || this.route === 'settings-privacy') {
          SettingsInfo({ route: this.route })
        } else {
          this.groups()
        }
      }
      .width('100%')
      .padding({ top: this.route === 'settings-account' ? 4 : 0, bottom: Space.lg })
      .alignItems(HorizontalAlign.Start)
    }
    .id('settings-detail-list')
    .width('100%').layoutWeight(1).align(Alignment.Top)
    .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
  }

  /** Wide L1 index stays visible alongside the independent L2 content pane. */
  @Builder
  settingsIndex() {
    Scroll() {
      Column({ space: Space.sm }) {
        Group() {
          SettingsNavRow({ title: '设置总览', symbol: 'settings', selected: this.isRoot(),
            showDivider: false, onTap: () => Nav.go(Nav.SETTINGS) })
        }
        Group() {
          ForEach(this.navEntries(), (entry: SettingsDestination, index: number) => {
            SettingsNavRow({ title: entry.title, symbol: entry.symbol, selected: this.route === entry.id,
              showDivider: index < this.navEntries().length - 1,
              onTap: () => Nav.go(entry.id) })
          }, (entry: SettingsDestination) => 'settings-index-' + entry.id)
        }
      }
      .width('100%')
      .padding({ bottom: Space.lg })
      .alignItems(HorizontalAlign.Start)
    }
    .id('settings-category-index')
    .width(this.bp === Layout.XL ? 240 : 208).height('100%')
    .align(Alignment.Top).scrollBar(BarState.Off)
  }

  @Builder
  emptySearch() {
    Column({ space: 10 }) {
      Stack({ alignContent: Alignment.TopStart }) {
        Row().width(52).height(32).borderRadius(10).backgroundColor(Palette.bgElevated())
          .border({ width: 1, color: Palette.line() }).shadow({ radius: 3, offsetY: 2, color: '#0F000000' })
          .position({ x: 14, y: 14 })
        Row().width(11.5).height(11.5).borderRadius(6).border({ width: 1.5, color: '#7A869D' })
          .position({ x: 21.25, y: 24.25 })
        Row().width(6.45).height(1.5).borderRadius(1).backgroundColor('#7A869D')
          .rotate({ angle: 45 }).position({ x: 29.5, y: 35 })
        Row().width(20).height(4).borderRadius(2).backgroundColor('#857A869D').position({ x: 38, y: 24 })
        Row().width(14).height(4).borderRadius(2).backgroundColor('#247A869D').position({ x: 38, y: 32 })
      }.width(80).height(60).accessibilityLevel('no')
      Text('未找到「' + this.query.trim() + '」相关设置')
        .fontSize(Type.body).fontWeight(FontWeight.Medium).fontColor(Palette.text1()).textAlign(TextAlign.Center)
      Text('换个关键词试试，或清空后浏览全部设置。').fontSize(Type.label).fontColor(Palette.text2())
        .textAlign(TextAlign.Center)
      Button('清空搜索', { type: ButtonType.Capsule }).height(38).padding({ left: 18, right: 18 })
        .backgroundColor(Palette.bgElevated()).fontColor(Palette.text1()).fontSize(Type.label)
        .border({ width: 0.5, color: Palette.lineStrong() }).onClick(() => { this.query = ''; })
    }.width('100%').padding({ top: 56, bottom: 56 })
  }

  /** Selected L2 groups only; filtering never expands into another category. */
  @Builder
  groups() {
    if (this.shows('models')) {
      this.modelsGroup()
    }
    if (this.shows('account')) {
      this.accountGroup()
    }
    if (this.shows('keyboard')) {
      this.keyboardGroup()
    }
    if (this.shows('typing')) {
      this.typingGroup()
    }
    if (this.shows('audio')) {
      this.audioGroup()
    }
    if (this.shows('licenses')) {
      this.licensesGroup()
    }
    if (this.shows('shortcuts')) {
      this.shortcutsGroup()
    }
    if (this.shows('appearance')) {
      this.appearanceGroup()
    }
    if (this.shows('privacy')) {
      this.privacyGroup()
    }
    if (this.shows('help')) {
      this.helpGroup()
    }
    if (this.shows('release')) {
      this.releaseGroup()
    }
    if (this.shows('policy')) {
      SupportDocument({ sections: PRIVACY_SECTIONS })
      SettingsSection({ title: '管理数据' }) {
        RowItem({ title: '隐私与数据', symbol: 'shield', showChevron: true,
          onTap: () => Nav.go('settings-privacy') })
        RowItem({ title: '账户与云同步', symbol: 'cloud', showChevron: true, showDivider: false,
          onTap: () => Nav.go('settings-account') })
      }
    }
    if (this.shows('terms')) {
      SupportDocument({ sections: TERMS_SECTIONS })
      SettingsSection({ title: '相关文档' }) {
        RowItem({ title: '开源许可', symbol: 'doc', showChevron: true,
          onTap: () => Nav.go('settings-license') })
        RowItem({ title: '隐私协议', symbol: 'shield', showChevron: true,
          onTap: () => Nav.go('settings-privacy-policy') })
        RowItem({ title: '帮助中心', symbol: 'help', showChevron: true, showDivider: false,
          onTap: () => Nav.go('settings-help') })
      }
    }
    if (this.shows('diagnostics')) {
      this.diagnosticsGroup()
    }
    if (!this.isRoot() && this.versionVisible()) {
      this.versionGroup()
    }
    if (!this.isRoot() && this.nothingMatched()) {
      this.emptySearch()
    }
  }

  /** HTML renderAccountScreen: hero → GitHub → conditional E2EE → separate danger group. */
  @Builder
  accountGroup() {
    AccountHero({ avatarUrl: this.profileAvatar(), loggedIn: this.syncLoggedIn, name: this.profileTitle() })
    AccountSection({ title: 'GitHub', footer: this.syncNote }) {
      if (this.syncLoggedIn) {
        AccountSettingRow({ title: '已登录 · ' + this.profileTitle(), value: '已验证',
          icon: $r('app.media.account_verified'), showDivider: false })
      } else {
        AccountSettingRow({ title: '未登录', icon: $r('app.media.account_user') })
        AccountSettingRow({ title: '使用 GitHub 登录', accent: true, interactive: !this.loginBusy && !this.syncing,
          showDivider: this.loginCode.length > 0, onTap: () => this.startLogin() })
        if (this.loginCode.length > 0) {
          this.accountAuthorization()
        }
      }
    }
    if (this.syncLoggedIn || this.encrypted?.account ||
      (this.encrypted !== null && this.encrypted.serviceOrigin !== 'https://apic.openless.top:9443')) {
      AccountSection({ title: '端到端加密云同步 (E2EE)' }) {
        AccountSettingRow({ title: '加密云同步',
          value: this.encrypted?.keyState === 'locked' ? '已锁定（需输入密码）' : (this.encrypted?.enabled ? '已解锁 · 自动同步' : '未开启'),
          icon: $r('app.media.account_cloud'), dot: this.encrypted?.keyState === 'locked' ? '#FF9500' :
            this.encrypted?.enabled ? '#34C759' : '#8E8E93' })
        SettingSwitch({ label: '自动加密同步', checked: this.encrypted?.enabled === true, requestOnly: true,
          onToggle: (enabled: boolean) => this.toggleEncrypted(enabled) })
        if (this.encrypted?.recoveryRequired === true || this.encrypted?.syncState === 'recovery_required') {
          AccountSettingRow({ title: '重试恢复本机同步状态', value: '保留本机数据与恢复日志', accent: true,
            interactive: !this.syncing, onTap: () => this.preparePassword(false) })
        } else if (this.encrypted?.keyState === 'locked') {
          AccountSettingRow({ title: '输入密码解锁云同步', icon: $r('app.media.account_sync_lock'),
            accent: true, interactive: !this.syncing, onTap: () => this.preparePassword(false) })
        } else if (this.encrypted?.enabled || this.encrypted?.syncState === 'conflict') {
          AccountSettingRow({ title: '立即同步', value: this.encrypted?.lastSuccessfulSyncAt ?? '尚未同步',
            icon: $r('app.media.account_refresh'), interactive: !this.syncing, onTap: () => this.syncEncryptedNow() })
          AccountSettingRow({ title: '恢复与冲突合并', icon: $r('app.media.settings_privacy'), chevron: true,
            interactive: !this.syncing && !this.loginBusy, onTap: () => this.reviewEncryptedBackup() })
          AccountSettingRow({ title: '锁定同步密钥', icon: $r('app.media.account_sync_lock'), chevron: true,
            interactive: !this.syncing && !this.loginBusy, onTap: () => this.changeSyncSession(false) })
          AccountSettingRow({ title: '修改同步密码', icon: $r('app.media.account_change'), chevron: true,
            interactive: !this.syncing, onTap: () => this.preparePassword(true) })
        } else {
          AccountSettingRow({ title: '设置同步密码并开启', icon: $r('app.media.account_key'), accent: true,
            interactive: !this.syncing, onTap: () => this.preparePassword(false) })
        }
        if (this.encrypted?.lastError) {
          AccountSettingRow({ title: '同步状态', value: EncryptedSync.failure(this.encrypted?.lastError?.code ?? '').message })
        }
        AccountSettingRow({ title: '同步服务器', value: this.encrypted?.serviceOrigin?.replace('https://', '') ?? '读取失败，请刷新',
          icon: $r('app.media.account_server'), chevron: true, showDivider: false, interactive: !this.syncing,
          onTap: () => { this.serverDraft = this.encrypted?.serviceOrigin ?? ''; this.sheetError = ''; this.serverOpen = true; } })
      }
      AccountSection() {
        if (this.encrypted?.hasCloudSnapshot && (this.encrypted?.enabled || this.encrypted?.keyState === 'locked')) {
          SettingsDangerRow({ label: '删除云端加密备份', showDivider: true,
            usable: !!this.encrypted?.vaultId && !!this.encrypted?.remoteRevision && !this.syncing && !this.loginBusy,
            onTap: () => {
              this.deleteVault = this.encrypted?.vaultId ?? '';
              this.deleteRevision = this.encrypted?.remoteRevision ?? '';
              this.syncDeleteOpen = true;
            } })
        }
        if (this.encrypted?.account && this.encrypted.serviceOrigin !== 'https://apic.openless.top:9443') {
          SettingsDangerRow({ label: '退出自建同步账户', usable: !this.syncing && !this.loginBusy,
            onTap: () => { this.logoutCustomSync = true; this.logoutOpen = true; } })
        }
        if (this.syncLoggedIn) {
          SettingsDangerRow({ label: '退出账户', usable: !this.syncing && !this.loginBusy,
            showDivider: false, onTap: () => { this.logoutCustomSync = false; this.logoutOpen = true; } })
        }
      }
    }
  }

  @Builder
  accountAuthorization() {
    Column({ space: 8 }) {
      Row() {
        Text(this.loginCode).fontSize(Type.section).fontWeight(700).fontFamily('monospace')
          .letterSpacing(1.2).fontColor(Palette.text1()).layoutWeight(1)
        TextButton({ label: '复制授权码', symbol: 'copy', onTap: () => this.copyLoginCode() }).accessibilityText('复制授权码')
      }.width('100%')
      Text('请在 GitHub 输入此代码 · ' + this.loginRemainingSecs.toString() + ' 秒后过期')
        .fontSize(Type.caption2).fontColor(Palette.text2()).width('100%')
      Row() {
        TextButton({ label: '打开 GitHub 授权网页', onTap: () => this.openLoginPage() })
        Blank()
        TextButton({ label: '取消登录', tone: 'quiet', onTap: () => this.cancelLogin() })
      }.width('100%')
    }.width('100%').padding({ left: 16, right: 16, top: 14, bottom: 14 }).backgroundColor(Palette.cardAlt())
  }

  /** Legacy snapshot controls are not E2EE; keep them out of the prototype account stack. */
  @Builder
  legacySnapshotGroup() {
    if (this.syncLoggedIn) {
      SettingsSection({ title: '兼容云端快照', footer: this.syncFooter() }) {
        RowItem({ title: '上次同步', value: this.lastSyncValue(), subtitle: this.syncNote })
        SettingsActionRow({ label: this.syncing ? '处理中…' : '上传本机偏好',
          usable: this.syncStatusReady && !this.syncing && !this.loginBusy, onTap: () => this.syncUpload() })
        SettingsActionRow({ label: '从云端恢复', usable: this.syncStatusReady && !this.syncing && !this.loginBusy && this.syncHasSnapshot,
          onTap: () => { this.restoreOpen = true; } })
        SettingsDangerRow({ label: '删除云端快照', usable: this.syncStatusReady && !this.syncing && !this.loginBusy && this.syncHasSnapshot,
          showDivider: false, onTap: () => {
            this.deleteVault = '';
            this.syncDeleteRevision = this.syncRevision;
            this.syncDeleteOpen = true;
          } })
      }
    }
  }

  private source(): string {
    if (this.localPreview) return 'local';
    return usesSystemDictation(this.prefs.harmonySystemSpeechEnabled, this.dictation.pipelineMode) ? 'system' : 'api';
  }

  private async selectSource(source: string): Promise<void> {
    if (this.busy || source === this.source()) return;
    this.modelCheckId++;
    this.checkingModel = false;
    this.modelStatus = '待检查';
    this.localPreview = source === 'local';
    if (this.localPreview || source === this.source()) return;
    this.busy = true;
    try {
      const system = source === 'system';
      PersistentStorage.persistProp('customSpeechMultimodal', false);
      const multi = system ? this.dictation.pipelineMode === 'multimodal' :
        AppStorage.get<boolean>('customSpeechMultimodal') === true;
      const snapshot = await Api.selectSpeechSource(system, multi, this.settingsRevision);
      if (system) AppStorage.set('customSpeechMultimodal', multi);
      this.acceptSnapshot(snapshot);
      await this.refreshRouting();
      this.error = '';
    } catch (error) {
      await this.reconcileFailure((error as Error).message);
    } finally {
      this.busy = false;
    }
  }

  private async checkModel(): Promise<void> {
    const id = ++this.modelCheckId;
    const source = this.source();
    this.checkingModel = true;
    let result = '检查失败，请重试';
    try {
      if (source === 'local') {
        const context = this.getUIContext().getHostContext();
        result = context ? await checkLocalVoice(context) : '无法访问模型目录';
      } else if (source === 'system') {
        result = await SystemSpeech.checkReady() ? '已就绪' : '未就绪，设备不支持或缺少系统语音资源';
      } else {
        const status = await Api.credentialStatus();
        const multi = status.pipelineMode === 'multimodal';
        result = (multi ? '多模态模式' : '传统模式') +
          ((multi ? status.omniConfigured : status.asrConfigured) ? ' · 配置已就绪' : ' · 请在开发者模式完善配置');
      }
    } catch (_) {
      result = '检查失败，请重试';
    } finally {
      if (id === this.modelCheckId) {
        this.modelStatus = source === this.source() ? result : '待检查';
        this.checkingModel = false;
      }
    }
  }

  private enginePress(source: string): PressFeedback {
    return source === 'local' ? this.localPress : source === 'system' ? this.systemPress : this.apiPress;
  }

  @Builder
  engineRow(source: string, title: string, hint: string) {
    Button({ type: ButtonType.Normal }) {
      Row({ space: 12 }) {
        Column({ space: 2 }) {
          Text(title).fontSize(16).fontWeight(500).fontColor(Palette.text1())
          Text(hint).fontSize(13).fontColor(Palette.text2())
        }.layoutWeight(1).alignItems(HorizontalAlign.Start)
        CheckMark({ ink: Palette.accent() })
          .opacity(this.source() === source ? 1 : 0)
          .scale({ x: this.source() === source ? 1 : 0.65, y: this.source() === source ? 1 : 0.65 })
          .animation({ duration: this.reduceMotion ? 0 : 180, curve: Curve.EaseOut })
      }.width('100%').scale(rowScale(this.enginePress(source)))
    }.width('100%').padding({ left: 16, right: 16, top: 12, bottom: 12 }).borderRadius(0)
      .attributeModifier(new SettingsPress(this.enginePress(source), this.getUIContext()))
      .accessibilitySelected(this.source() === source).accessibilityText(title + '，' + hint)
      .enabled(!this.busy && (source === 'local' || (this.settingsRevision >= 0 && this.dictation.pipelineMode !== '')))
      .onClick(() => this.selectSource(source))
  }

  @Builder
  modelsGroup() {
    if (this.micPermission !== 'granted') {
      SettingsSection({ footer: '仅在主动录音或测试时使用麦克风，不进行后台常驻监听。' }) {
        RowItem({ symbol: 'mic', title: '未开启麦克风权限，无法进行语音转写',
          value: '前往授权', valueAccent: true, showChevron: true, showDivider: false,
          onTap: () => this.requestMic() })
      }
    }
    SettingsSection({ title: '识别来源' }) {
      this.engineRow('local', '本地运行模型', '检查本机引擎与模型文件，不改变当前识别方式')
      Divider().strokeWidth(0.5).color(Palette.line()).margin({ left: 16 })
      this.engineRow('system', '鸿蒙系统语音', '使用系统自带的中文语音识别')
      Divider().strokeWidth(0.5).color(Palette.line()).margin({ left: 16 })
      this.engineRow('api', '自定义语音 API', '使用开发者模式配置的传统模式或多模态模式')
    }
    SettingsSection({ title: '模型与资源' }) {
      Row({ space: 10 }) {
        Column({ space: 2 }) {
          Text(this.source() === 'local' ? '本地识别模型是否已就绪' :
            this.source() === 'system' ? '鸿蒙系统语音是否已就绪' : '自定义语音 API 是否已就绪')
            .fontSize(16).fontWeight(500).fontColor(Palette.text1())
          Text(this.localPreview && this.modelStatus === '待检查' ? '点击检查模型，查看设备支持情况' : this.modelStatus)
            .fontSize(13).fontColor(Palette.text2())
        }.layoutWeight(1).alignItems(HorizontalAlign.Start)
        Button({ type: ButtonType.Capsule }) {
          Row({ space: 5 }) {
            if (this.checkingModel) {
              LoadingProgress().width(14).height(14).color(Palette.accent())
            }
            Text(this.checkingModel ? '检查中…' : '检查模型').fontSize(13).fontColor(Palette.accent())
          }
        }.height(34).padding({ left: 12, right: 12 }).backgroundColor(Palette.accentSoft())
          .enabled(!this.busy && !this.checkingModel).onClick(() => this.checkModel())
      }.width('100%').padding({ left: 16, right: 16, top: 12, bottom: 12 })
    }
    SettingsSection({ title: '采集与权限', footer: '仅在主动录音或测试时使用麦克风，不进行后台常驻监听。' }) {
      this.micPermissionRow()
    }
    SettingsSection({ title: '音频处理' }) {
      RowItem({ title: '语音增强', subtitle: 'RNNoise 降噪 · AGC · 去混响 · 10 段均衡器', showChevron: true,
        showDivider: false, onTap: () => Nav.go('settings-audio') })
    }
  }

  /** HarmonyOS ships its own native InputMethodExtensionAbility (`OpenLessInputMethod`). */
  @Builder
  keyboardGroup() {
    if (this.route === 'settings-installation') {
      SettingsSection({ title: '添加键盘' }) {
        RowItem({ title: '1. 启用 OpenLess 输入法', subtitle: '打开系统设置 → 系统和更新 → 语言和输入法，启用 OpenLess 输入法。' })
        RowItem({ title: '2. 切换键盘', subtitle: '点击任意文本框，在系统输入法切换菜单中选择 OpenLess 输入法。', showDivider: false })
      }
    } else if (this.route === 'settings-keyboard') {
      SettingsSection({ title: '键盘状态' }) {
        RowItem({
          symbol: 'square_grid_2x2',
          title: 'OpenLess 输入法',
          value: this.capabilities.supportsImeInput === true ? '已内置' : '未接入',
          subtitle: '已内置于应用；在任意文本框聚焦时唤起使用',
          showDivider: false
        }).id('settings-keyboard-enabled-status')
      }
      SettingsSection({ title: '试打' }) {
        RowItem({
          symbol: 'edit',
          title: '空白试打',
          value: '不保存',
          subtitle: '本地空白框：退出清空、不保存、不发送、不联网',
          showChevron: true,
          showDivider: false,
          onTap: () => Nav.go('settings-keyboard-typing-test')
        }).id('settings-keyboard-typing-test-entry')
      }
      SettingsSection({ title: '键盘与输入' }) {
        ForEach(Nav.settingsItems().filter((entry: SettingsDestination) => entry.id.startsWith('settings-ime-')),
          (entry: SettingsDestination, index: number) => {
            SettingsEntryRow({ title: entry.title, subtitle: entry.summary, symbol: entry.symbol, color: entry.color,
              showDivider: entry.id !== 'settings-ime-experimental', onTap: () => Nav.go(entry.id) })
          }, (entry: SettingsDestination) => entry.id)
      }
    } else if (this.route === 'settings-keyboard-typing-test') {
      SettingsSection({ title: '空白试打', footer: '本地空白框：退出清空、不保存、不发送、不联网。用于确认键盘能否唤起，与顶部设置搜索框相互独立。' }) {
        SettingsTypingTest()
      }
    } else if (this.route === 'settings-keyboard-fuzzy') {
      ImeSettings({ group: 'fuzzy' })
    } else {
      ImeSettings({ group: this.route.substring('settings-ime-'.length) })
    }
    if (this.route === 'settings-ime-experimental') {
    SettingsSection({
      title: '键盘与输入',
      footer: '在「系统设置 → 系统和更新 → 语言和输入法」中启用 OpenLess 输入法；键盘布局、按键音与字号可在输入法工具栏内随时调整。'
    }) {
      RowItem({
        symbol: 'square_grid_2x2',
        title: 'OpenLess 鸿蒙输入法',
        value: this.capabilities.supportsImeInput === true ? '已内置' : '未接入',
        subtitle: '内置 Rime 中文拼音与语音输入；普通文本框可在已确认的光标处插入，选区或位置不明时仅预览',
        showDivider: true
      })
      RowItem({
        symbol: 'mic',
        title: '跨沙箱语音配置',
        value: this.voiceMirrorPending ? '待同步 · 点击重试' : '自动同步',
        subtitle: this.voiceMirrorPending ? '主应用已保存，输入法配置同步失败，请检查模型配置后重试' :
          '主应用内保存的大模型密钥、润色模式与翻译目标会自动同步给输入法扩展使用',
        onTap: () => { Api.bridgeOf().retryVoiceMirror(); },
        showDivider: true
      })
      RowItem({
        symbol: 'copy',
        title: '剪贴板',
        value: '按需粘贴',
        subtitle: '不默认申请后台读取剪贴板；主应用只写不读，输入法内可通过系统粘贴控件主动粘贴',
        showDivider: true
      })
      RowItem({ title: '布局与按键反馈', value: '共用本机配置',
        subtitle: '本页与输入法工具栏共用偏好；保存后在下一次聚焦时加载，不改写当前编辑器。键盘高度仍可在键盘内调整。',
        showDivider: false })
    }
    }
  }

  @Builder
  typingGroup() {
    SettingsSection({ title: '翻译输出' }) {
      RowItem({ title: '翻译输出语言', subtitle: '使用完整语言目录选择默认翻译目标',
        value: this.prefs.translationTargetLanguage || '关闭翻译', showChevron: true, showDivider: false,
        onTap: () => Nav.go(Nav.TRANSLATION) })
    }
    SettingsSection({ title: '词库与纠错', footer: this.busy ? '正在保存…' : '输入法在本机持续自动学习选词；语音词库学习由 Core 确认。' }) {
      RowItem({ title: '自动学习词库', subtitle: '始终开启 · 在「自动记忆」中逐条编辑、停用或删除', showDivider: true, onTap: () => Nav.go(Nav.VOCAB) })
      RowItem({ title: '纠错规则', subtitle: '管理转写结果的自定义替换规则',
        showChevron: true, showDivider: false, onTap: () => Nav.go(Nav.CORRECTIONS) })
    }
  }

  private async writeAudioNumber(pointer: string, value: number): Promise<void> {
    if (this.busy || this.settingsRevision < 0) return;
    this.busy = true;
    try {
      const prefix = '/audioDsp/equalizerBandsDb/';
      if (pointer.startsWith(prefix)) {
        const bands = this.frequencies.map((_: string, index: number) => this.prefs.audioDsp?.equalizerBandsDb?.[index] ?? 0);
        bands[Number(pointer.substring(prefix.length))] = value;
        this.acceptSnapshot(await Api.writeSetting('/audioDsp/equalizerBandsDb', JSON.stringify(bands), this.settingsRevision));
      } else {
        this.acceptSnapshot(await Api.writeNumber(pointer, value, this.settingsRevision));
      }
      this.error = '';
    } catch (error) { await this.reconcileFailure((error as Error).message); }
    finally { this.audioPointer = ''; this.busy = false; }
  }

  private audioLevelerLabel(): string {
    if (this.prefs.audioDsp?.agcEnabled === false) return '关闭';
    const target = this.prefs.audioDsp?.agcTarget ?? 35;
    return target <= 20 ? '轻度' : target <= 35 ? '中等' : '强';
  }

  private async selectAudioLeveler(index: number): Promise<void> {
    if (this.busy || this.settingsRevision < 0) return;
    this.busy = true;
    try {
      this.acceptSnapshot(await Api.saveAudioLeveler(index > 0, index === 1 ? 20 : index === 2 ? 35 : 50, this.settingsRevision));
      this.error = '';
    } catch (error) { await this.reconcileFailure((error as Error).message); }
    finally { this.busy = false; }
  }

  private async resetAudio(): Promise<void> {
    if (this.busy || this.settingsRevision < 0) return;
    this.busy = true;
    try {
      this.acceptSnapshot(await Api.resetAudioEnhancement(this.settingsRevision));
      this.error = '';
    } catch (error) { await this.reconcileFailure((error as Error).message); }
    finally { this.busy = false; }
  }

  @Builder
  audioSlider(title: string, pointer: string, value: number, minimum: number, maximum: number, unit: string = ' dB') {
    Column({ space: Space.xs }) {
      Row({ space: 12 }) {
        Text(title).fontSize(16).fontWeight(500).fontColor(Palette.text1()).layoutWeight(1)
        Text((this.audioPointer === pointer ? this.audioPreview : value).toString() + unit)
          .fontSize(13).fontColor(Palette.text2())
      }.width('100%')
      ForEach([this.audioReset], (reset: number) => {
        Slider({ value: this.audioPointer === pointer ? this.audioPreview : value, min: minimum, max: maximum, step: 1 })
        .showTips(true).width('100%').selectedColor(Palette.accent())
        .accessibilityText(title + '，' + minimum.toString() + ' 至 ' + maximum.toString() + unit)
        .onChange((next: number, mode: SliderChangeMode) => {
          if (this.busy || this.settingsRevision < 0 || reset !== this.audioReset) return;
          this.audioPointer = pointer;
          this.audioPreview = Math.round(Math.max(minimum, Math.min(maximum, next)));
          if (mode === SliderChangeMode.End || mode === SliderChangeMode.Click) {
            this.writeAudioNumber(pointer, this.audioPreview);
          }
        })
      }, (reset: number) => pointer + ':' + value.toString() + ':' + reset.toString())
    }.width('100%').padding({ left: 16, right: 16, top: 12, bottom: 6 }).enabled(!this.busy && this.settingsRevision >= 0)
  }

  @Builder
  audioGroup() {
    SettingsSection({ footer: '修改后自动保存，下一次 Core 音频采集生效。系统语音由系统管理音频处理。' }) {
      SettingSwitch({ label: '语音增强', checked: this.prefs.audioEnhancementEnabled === true,
        onToggle: (value: boolean) => { this.writeBool('/audioEnhancementEnabled', value); } }).enabled(!this.busy && this.settingsRevision >= 0)
    }
    SettingsSection({ title: '降噪与音量' }) {
      SettingSwitch({ label: '背景降噪', hint: 'RNNoise', checked: (this.prefs.audioDsp?.noiseReduction ?? 'rnnoise') !== 'off',
        onToggle: (value: boolean) => { this.writeString('/audioDsp/noiseReduction', value ? 'rnnoise' : 'off'); } }).enabled(!this.busy && this.settingsRevision >= 0)
      if (this.prefs.audioDsp?.noiseReduction !== 'off') {
        this.audioSlider('降噪强度', '/audioDsp/noiseStrength', this.prefs.audioDsp?.noiseStrength ?? 80, 0, 100, '%')
      }
      SettingsChoiceRow({ title: '音量均衡', items: ['关闭', '轻度', '中等', '强'],
        selected: ['关闭', '轻度', '中等', '强'].indexOf(this.audioLevelerLabel()),
        onSelect: (index: number) => this.selectAudioLeveler(index) }).enabled(!this.busy && this.settingsRevision >= 0)
      SettingsChoiceRow({ title: '去混响', items: ['关闭', '轻度'],
        selected: (this.prefs.audioDsp?.dereverbLevel ?? 0) > 0 ? 1 : 0,
        onSelect: (index: number) => this.writeAudioNumber('/audioDsp/dereverbLevel', index === 1 ? 30 : 0) })
        .enabled(!this.busy && this.settingsRevision >= 0)
      this.audioSlider('增益', '/audioDsp/gainDb', this.prefs.audioDsp?.gainDb ?? 0, -50, 50)
    }
    SettingsSection({ title: '均衡器' }) {
      SettingSwitch({ label: '10 段均衡器', checked: this.prefs.audioDsp?.equalizerEnabled === true,
        onToggle: (value: boolean) => { this.writeBool('/audioDsp/equalizerEnabled', value); } })
        .enabled(!this.busy && this.settingsRevision >= 0)
      if (this.prefs.audioDsp?.equalizerEnabled === true) {
        this.audioSlider('前级增益', '/audioDsp/equalizerPreampDb', this.prefs.audioDsp?.equalizerPreampDb ?? 0, -20, 20)
        ForEach(this.frequencies, (frequency: string, index: number) => {
          this.audioSlider(frequency, '/audioDsp/equalizerBandsDb/' + index.toString(),
            this.prefs.audioDsp?.equalizerBandsDb?.[index] ?? 0, -15, 15)
        }, (frequency: string) => frequency)
      }
    }
    SettingsSection({ title: '语音检测' }) {
      SettingSwitch({ label: '语音活动检测（VAD）', hint: '抑制非语音的低电平片段', checked: this.prefs.audioDsp?.vadEnabled === true,
        onToggle: (value: boolean) => { this.writeBool('/audioDsp/vadEnabled', value); } }).enabled(!this.busy && this.settingsRevision >= 0)
      this.audioSlider('VAD 阈值', '/audioDsp/vadThresholdDb', this.prefs.audioDsp?.vadThresholdDb ?? -50, -100, 0)
    }
    SettingsSection() {
      SettingsActionRow({ label: '恢复默认', usable: !this.busy && this.settingsRevision >= 0, showDivider: false, onTap: () => this.resetAudio() })
    }
  }

  @Builder
  licensesGroup() {
    // renderLicenseScreen: plain rows, separate acknowledgements/components.
    // Only shipped/used dependencies are attributed; the HTML sample is iOS-specific.
    SettingsSection({ title: '特别鸣谢' }) {
      RowItem({ title: 'Rare UI 参考设计', subtitle: 'MIT + Commons Clause + Attribution', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://github.com/swamimalode07/rare-ui/blob/main/LICENSE') })
    }
    SettingsSection({ title: '语音与文字处理', footer: '默认构建随包提供 Zipformer 中文流式模型。模型许可仅适用于模型资源，不代表随包分发同名推理引擎。' }) {
      RowItem({ title: 'Zipformer 中文 14M', value: 'Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://huggingface.co/csukuangfj/sherpa-onnx-streaming-zipformer-zh-14M-2023-02-23') })
      RowItem({ title: 'MicYou DSP', subtitle: 'GPLv3 及附加例外，详见许可原文', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/Open-Less/openless/blob/main/openless-all/app/crates/micyou-dsp/LICENSE') })
      RowItem({ title: 'ferrous-opencc', value: 'Apache-2.0', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://github.com/apoint123/ferrous-opencc') })
    }
    SettingsSection({ title: '输入法词库来源', footer: '中文词条来自雾凇拼音及其上游贡献者。英文词频取自 OpenSubtitles2018，经筛选、排序并转为 TSV，衍生数据沿用 CC BY-SA 4.0。' }) {
      RowItem({ title: 'Rime Ice · 雾凇拼音', value: 'GPL-3.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/iDvel/rime-ice/tree/88bf44d41b4f33ed2578b896e9d9606b572f7592') })
      RowItem({ title: 'FrequencyWords', subtitle: 'Hermit Dave · CC BY-SA 4.0', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://github.com/hermitdave/FrequencyWords/tree/525f9b560de45753a5ea01069454e72e9aa541c6') })
    }
    SettingsSection({ title: '鸿蒙宿主与 Rust 核心', footer: 'ArkTS 入口仅依赖本地 libopenless_harmony.so 接口，无第三方 OHPM 运行时依赖。以上为主要 Rust 依赖，并非完整传递依赖清单。OR 表示任选其一，AND 表示同时适用。' }) {
      RowItem({ title: 'futures-util', value: 'MIT OR Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://crates.io/crates/futures-util') })
      RowItem({ title: 'base64', value: 'MIT OR Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://crates.io/crates/base64') })
      RowItem({ title: 'log', value: 'MIT OR Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://crates.io/crates/log') })
      RowItem({ title: 'Serde / serde_json', value: 'MIT OR Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/serde-rs/serde') })
      RowItem({ title: 'Tokio', value: 'MIT', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/tokio-rs/tokio/blob/master/LICENSE') })
      RowItem({ title: 'Reqwest', value: 'MIT OR Apache-2.0', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/seanmonstar/reqwest') })
      RowItem({ title: 'Rustls', value: 'Apache-2.0 OR ISC OR MIT', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/rustls/rustls') })
      RowItem({ title: 'ring', value: 'Apache-2.0 AND ISC', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/briansmith/ring') })
      RowItem({ title: 'rusqlite', value: 'MIT', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/rusqlite/rusqlite') })
      RowItem({ title: 'SQLite', value: 'Public Domain', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://www.sqlite.org/copyright.html') })
    }
    SettingsSection({ title: '源代码', footer: '许可原文在浏览器打开，返回后仍停留在本页。完整依赖与许可请以项目源代码为准。' }) {
      RowItem({ title: 'OpenLess / openless-core', value: 'AGPL-3.0-only', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://github.com/Open-Less/openless') })
    }
  }

  private openLicenseSource(url: string): void {
    Api.openExternalUrl(url).catch(() => notify('无法打开浏览器'));
  }

  @Builder
  shortcutsGroup() {
    SettingsSection({ title: '快捷键配置', footer: '仅在 OpenLess 主窗口获得焦点时生效，不注册全局快捷键。' }) {
      SettingsChoiceRow({ title: '开始／停止听写', hint: 'Ctrl 或 Meta + 所选功能键',
        items: PcShortcuts.DICTATION_LABELS, selected: this.shortcuts.dictation,
        onSelect: (index: number) => this.saveShortcut('dictation', index) }).enabled(!this.shortcutsSaving)
      SettingsChoiceRow({ title: '标签页导航 · 1–5', hint: '概览、历史、词典、风格、设置', items: PcShortcuts.TAB_LABELS,
        selected: this.shortcuts.tabs, showDivider: false,
        onSelect: (index: number) => this.saveShortcut('tabs', index) }).enabled(!this.shortcutsSaving)
    }
  }

  private async selectLanguage(code: string): Promise<void> {
    if (this.languageSaving) return;
    this.languageSaving = true;
    try {
      await I18n.save(this.getUIContext().getHostContext() as common.UIAbilityContext, code);
      this.languageOpen = false;
    } catch (_) { notify('语言保存失败，请重试'); }
    finally { this.languageSaving = false; }
  }

  @Builder
  languageSheet() {
    Column({ space: 12 }) {
      SettingsSheetHeader({ title: I18n.t('界面语言', this.uiLanguage), usable: !this.languageSaving,
        onClose: () => { this.languageOpen = false; } })
      ForEach(['zh-CN', 'en', 'ja'], (code: string) => {
        RowItem({ title: I18n.languageName(code), value: code === this.uiLanguage ? '✓' : '',
          onTap: () => { this.selectLanguage(code); } }).enabled(!this.languageSaving)
      }, (code: string) => code)
    }.padding(18).width('100%').backgroundColor(Palette.bgElevated())
  }

  private async saveReduceMotion(enabled: boolean): Promise<void> {
    if (this.motionSaving) return;
    this.motionSaving = true;
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      await Appearance.saveMotion(context, enabled);
    } catch (_) { notify('减少动效设置保存失败，请重试'); }
    finally { this.motionSaving = false; }
  }

  /** iOS 风格与翻译的第二行 (界面语言与外观), as HarmonyOS can actually offer it. */
  @Builder
  appearanceGroup() {
    SettingsSection({ title: '外观模式' }) {
      Column() {
        AppearanceSegment({ items: THEME_LABELS, selected: this.themeIndex(),
          onSelect: (index: number) => this.applyThemeIndex(index) }).enabled(!this.busy)
      }.width('100%').padding(16)
    }
    SettingsSection({ title: '动效' }) {
      SettingSwitch({ label: '减少动效', hint: '减少主应用的位移、缩放和过渡；保留系统焦点与状态反馈。',
        checked: this.reduceMotion, requestOnly: true, showDivider: false,
        onToggle: (enabled: boolean) => this.saveReduceMotion(enabled) }).enabled(!this.motionSaving)
    }
    SettingsSection({ title: '主题颜色' }) {
      Column({ space: 12 }) {
        Row() {
          Text(I18n.t('强调色', this.uiLanguage)).fontSize(Type.label).fontWeight(500).fontColor(Palette.text1()).textAlign(TextAlign.Start)
          Blank()
          Text(I18n.t(ACCENT_NAMES[this.accentIndex], this.uiLanguage)).fontSize(Type.caption).fontColor(Palette.text2())
            .textAlign(TextAlign.End).constraintSize({ maxWidth: '55%' })
        }.width('100%')
        Row() {
          ForEach(ACCENT_COLORS, (color: string, index: number) => {
            Button({ type: ButtonType.Circle }) {
              if (this.accentIndex === index) {
                CheckMark()
              }
            }.width(36).height(36).padding(0).backgroundColor(color)
              .stateEffect(false)
              .scale({ x: this.reduceMotion ? 1 : (this.accentIndex === index ? 1.1 : 1) * this.accentPress.value(color),
                y: this.reduceMotion ? 1 : (this.accentIndex === index ? 1.1 : 1) * this.accentPress.value(color) })
              .onTouch((event: TouchEvent) => this.accentPress.touch(this.getUIContext(), event, color, 0.92))
              .accessibilityText(ACCENT_NAMES[index]).accessibilitySelected(this.accentIndex === index)
              .onClick(() => this.saveAppearance(index, this.canvasStyle))
          }, (color: string) => color)
        }.width('100%').justifyContent(FlexAlign.SpaceBetween)
      }.padding(16).width('100%')
    }
    SettingsSection() {
      Column({ space: 10 }) {
        Text(I18n.t('浅色背景底布', this.uiLanguage)).fontSize(Type.label).fontWeight(500).fontColor(Palette.text1()).width('100%')
        AppearanceSegment({ items: ['天蓝渐变', '纯净灰白'], selected: this.canvasStyle === 'plain' ? 1 : 0,
          onSelect: (index: number) => this.saveAppearance(this.accentIndex, index === 1 ? 'plain' : 'sky') })
      }.padding(16).width('100%')
    }
    SettingsSection({ title: '语言' }) {
      RowItem({ title: '界面语言', value: I18n.languageName(this.uiLanguage), showChevron: true, showDivider: false,
        onTap: () => { this.languageOpen = true; } })
    }
    Column() {}.bindSheet($$this.languageOpen, this.languageSheet(), {
      preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM, width: this.isWide() ? 480 : '100%',
      height: 340, showClose: false, dragBar: false,
      onWillDismiss: (action: DismissSheetAction) => { if (!this.languageSaving) action.dismiss(); },
      radius: LengthMetrics.vp(Radius.settingsSheet), backgroundColor: Palette.bgElevated(), maskColor: Palette.scrim(),
      onDisappear: () => { this.languageOpen = false; Nav.releaseOverlay('settings-language'); }
    })
  }

  @Builder
  privacyGroup() {
    SettingsSection() {
      RowItem({ title: '隐私协议', symbol: 'shield', subtitle: '查看权限、数据处理和删除说明',
        showChevron: true, onTap: () => Nav.go('settings-privacy-policy') })
      RowItem({ title: '服务条款', symbol: 'doc', showChevron: true, showDivider: false,
        onTap: () => Nav.go('settings-terms') })
    }
    SettingsSection({
      title: '本机数据',
      footer: this.busy ? '正在保存…' : I18n.t('历史文本按所选同步范围端到端加密同步；录音文件仅保存在本机。清空仅删除本机数据，不影响云端快照，且不可撤销。', this.uiLanguage)
    }) {
      SettingsChoiceRow({ title: '历史保留期限', items: ['永久保留', '7 天', '30 天', '90 天'],
        selected: this.retentionIndex(), onSelect: (index: number) => { this.saveRetention(index); } }).enabled(!this.busy)
      SettingSwitch({
        label: '保留录音以便重新转写',
        hint: '开启后历史条目可以从设备上的录音重新识别',
        checked: this.prefs.recordAudioForDebug === true,
        showDivider: true,
        onToggle: (value: boolean) => {
          this.writeBool('/recordAudioForDebug', value);
        }
      })
      RowItem({
        symbol: 'history',
        title: '历史记录',
        value: this.historyCount.toString() + ' 条',
        showChevron: true,
        showDivider: true,
        onTap: () => {
          Nav.go(Nav.HISTORY);
        }
      })
      SettingsDangerRow({
        label: '清空本机历史',
        showDivider: false,
        onTap: () => {
          this.clearOpen = true;
        }
      })
    }
  }

  @Builder
  helpGroup() {
    SupportDocument({ sections: HELP_SECTIONS, wide: this.isWide() })
    SettingsSection({ title: '诊断与反馈' }) {
      RowItem({ title: '语音设置', symbol: 'mic', showChevron: true, onTap: () => Nav.go('settings-models') })
      RowItem({ title: '选取助手', symbol: 'sparkles', showChevron: true, onTap: () => Nav.go(Nav.SELECTION) })
      RowItem({ title: '诊断与平台信息', symbol: 'list', showChevron: true,
        onTap: () => Nav.go('settings-diagnostics') })
      RowItem({ title: '项目反馈（GitHub）', symbol: 'help', showChevron: true, showDivider: false,
        onTap: () => this.openLicenseSource('https://github.com/Open-Less/openless/issues') })
    }
  }

  @Builder
  releaseGroup() {
    SettingsSection({ title: '本机安装版本' }) {
      RowItem({ title: this.versionLabel(), symbol: 'doc', subtitle: 'OpenLess 鸿蒙原生版', showDivider: false })
    }
    SupportDocument({ sections: RELEASE_SECTIONS })
    SettingsSection({ title: '检查与下载更新' }) {
      SettingsChoiceRow({
        title: '更新渠道',
        hint: '正式版更稳定；Beta 渠道可抢先体验新功能',
        items: UPDATE_CHANNEL_LABELS,
        selected: this.updateChannelIndex(),
        showDivider: true,
        onSelect: (index: number) => {
          this.switchUpdateChannel(index);
        }
      })
      RowItem({
        symbol: 'refresh',
        title: '检查更新',
        value: this.updateChecking ? '检查中…' : (this.updateAvailable ? '有新版本' : '检查'),
        valueAccent: this.updateAvailable,
        subtitle: this.updateNote.length > 0 ? this.updateNote : '检查 GitHub Releases 最新版本',
        showChevron: true,
        showDivider: true,
        onTap: () => {
          if (this.updateAvailable && this.updateReleaseUrl.length > 0) {
            this.openUpdateDownload();
          } else {
            this.checkForUpdates();
          }
        }
      })
      RowItem({ title: '发布记录（GitHub）', symbol: 'doc', showChevron: true,
        onTap: () => this.openLicenseSource('https://github.com/Open-Less/openless/releases') })
      RowItem({
        symbol: 'list',
        title: '开源许可与组件署名',
        subtitle: 'AGPL-3.0-only · Rime · Rust 组件 · 字体与设计致谢',
        showChevron: true,
        showDivider: true,
        onTap: () => {
          Nav.go('settings-license');
        }
      })
    }
  }

  @Builder
  diagnosticsGroup() {
    this.legacySnapshotGroup()
    SettingsSection({ title: '诊断与平台信息', footer: '诊断日志只写入本机，不会自动上传。' }) {
      RowItem({
        symbol: 'list',
        title: '导出诊断日志',
        value: this.logPath.length > 0 ? '已导出' : '',
        subtitle: this.logPath.length > 0 ? this.logPath : '把最近的错误记录写成日志文件，便于反馈问题',
        showChevron: this.logPath.length === 0,
        showDivider: true,
        onTap: () => {
          this.exportLog();
        }
      })
      RowItem({
        symbol: 'sparkles',
        title: '应用',
        value: 'OpenLess 鸿蒙原生版',
        showDivider: true
      })
      RowItem({
        symbol: 'settings',
        title: '平台',
        value: this.capabilities.platform,
        showDivider: true
      })
      RowItem({
        symbol: 'localasr',
        title: '离线听写',
        value: this.capabilities.supportsLocalAsr === true ? '支持' : '端侧试用（主引擎需联网）',
        showDivider: true
      })
      RowItem({
        symbol: 'list',
        title: '后端契约',
        value: this.contract.length > 0 ? this.contract : '—',
        showDivider: false
      })
    }
  }

  /** iOS trailing version Section: one card, one centred footnote. */
  @Builder
  versionGroup() {
    Text(this.versionLabel())
      .fontSize(Type.caption).fontColor(Palette.text3()).textAlign(TextAlign.Center)
      .width('100%').padding({ top: 6, bottom: 12 })
  }

  // ── Sheets ──────────────────────────────────────────────────────────────────

  /** Hidden anchors for the three sheets; sheets stay inside the page tree. */
  @Builder
  sheets() {
    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.micOpen, this.micSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 480 : '100%',
        height: this.isWide() ? SheetSize.LARGE : SheetSize.MEDIUM,
        dragBar: false,
        radius: LengthMetrics.vp(Radius.settingsSheet),
        showClose: false,
        onDisappear: () => {
          this.micOpen = false;
          Nav.releaseOverlay('settings-mic');
        }
      })

    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.clearOpen, this.clearSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 420 : '100%',
        height: SheetSize.FIT_CONTENT,
        dragBar: false,
        backgroundColor: Color.Transparent,
        maskColor: Palette.scrim(),
        radius: LengthMetrics.vp(0),
        showClose: false,
        onWillDismiss: () => { if (!this.clearing) this.clearOpen = false; },
        onDisappear: () => {
          this.clearOpen = false;
          Nav.releaseOverlay('settings-clear');
        }
      })

    Row()
      .width(0)
      .height(0)
      .bindSheet($$this.syncDeleteOpen, this.syncDeleteSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 420 : '100%',
        height: SheetSize.FIT_CONTENT,
        dragBar: false,
        backgroundColor: Color.Transparent,
        maskColor: Palette.scrim(),
        radius: LengthMetrics.vp(0),
        showClose: false,
        onWillDismiss: () => { if (!this.syncing) this.syncDeleteOpen = false; },
        onDisappear: () => {
          this.syncDeleteOpen = false;
          Nav.releaseOverlay('settings-syncDelete');
        }
      })

    Row().width(0).height(0)
      .bindSheet($$this.serverOpen, this.serverSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM, width: this.isWide() ? 480 : '100%',
        height: SheetSize.FIT_CONTENT, showClose: false,
        radius: LengthMetrics.vp(Radius.settingsSheet),
        onWillDismiss: () => { if (!this.syncing) this.serverOpen = false; },
        onDisappear: () => { this.serverToken = ''; this.serverOpen = false; Nav.releaseOverlay('settings-server'); }
      })
    Row().width(0).height(0)
      .bindSheet($$this.passwordOpen, this.passwordSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM, width: this.isWide() ? 480 : '100%',
        height: SheetSize.FIT_CONTENT, showClose: false,
        radius: LengthMetrics.vp(Radius.settingsSheet),
        onWillDismiss: () => { if (!this.syncing) this.passwordOpen = false; },
        onDisappear: () => { this.clearSyncSecrets(); this.passwordOpen = false; Nav.releaseOverlay('settings-password'); }
      })
    Row().width(0).height(0)
      .bindSheet($$this.logoutOpen, this.logoutSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 420 : '100%', height: SheetSize.FIT_CONTENT,
        dragBar: false, showClose: false, backgroundColor: Color.Transparent,
        maskColor: Palette.scrim(), radius: LengthMetrics.vp(0),
        onWillDismiss: () => { if (!this.loginBusy && !this.syncing) this.logoutOpen = false; },
        onDisappear: () => { this.logoutOpen = false; Nav.releaseOverlay('settings-logout'); }
      })
    Row().width(0).height(0)
      .bindSheet($$this.restoreOpen, this.restoreSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 480 : '100%', height: SheetSize.FIT_CONTENT,
        dragBar: false, showClose: false, radius: LengthMetrics.vp(Radius.settingsSheet),
        onWillDismiss: () => { if (!this.syncing) this.restoreOpen = false; },
        onDisappear: () => { this.restoreOpen = false; Nav.releaseOverlay('settings-restore'); }
      })
  }

  @Builder
  serverSheet() {
    Column({ space: 16 }) {
      SettingsSheetHeader({ title: '同步服务器', confirm: true, usable: !this.syncing,
        onConfirm: () => this.saveSyncServer(), onClose: () => { this.serverOpen = false; } })
      TextInput({ text: this.serverDraft, placeholder: 'https://sync.example.com' })
        .onChange((value: string) => { this.serverDraft = value; })
      Text('默认服务器使用 GitHub 登录。自建服务器需同时填写访问令牌；留空地址可恢复默认服务器。')
        .fontSize(Type.caption).fontColor(Palette.text2())
      TextInput({ text: this.serverToken, placeholder: '自建服务器访问令牌' }).type(InputType.Password)
        .onChange((value: string) => { this.serverToken = value; })
      if (this.sheetError.length > 0) { ErrorNote({ message: this.sheetError }) }
    }.width('100%').padding(24).backgroundColor(Palette.card())
  }

  @Builder
  passwordSheet() {
    Column({ space: 16 }) {
      SettingsSheetHeader({ title: this.passwordStep === 'review' ? '恢复与冲突合并' : this.passwordStep === 'recover' ? '恢复本机同步状态' : this.passwordStep === 'change' ? '修改同步密码' : this.passwordStep === 'create' ? '设置同步密码' : '输入同步密码',
        confirm: true, usable: !this.syncing, onConfirm: () => this.saveSyncPassword(), onClose: () => { this.passwordOpen = false; } })
      Text('确认后同意将词典、风格与设置的端到端加密快照同步到当前服务器。密码至少 12 位，丢失后无法找回。')
        .fontSize(Type.caption).fontColor(Palette.text2())
      if (this.passwordStep === 'recover') {
        Text('先恢复未完成的本机同步事务，再解锁并审阅云端数据。请勿清除应用数据；云端同步密码不能替代系统保存的本机密钥。')
          .fontSize(Type.label).fontColor(Palette.text1())
      } else if (this.passwordStep === 'review') {
        Text('合并云端与本机数据，冲突项 ' + (this.syncPreview?.conflicts.length ?? 0).toString() + ' 条。确认后再开启同步。')
          .fontSize(Type.label).fontColor(Palette.text1())
        SettingsChoiceRow({ title: '冲突时保留', items: ['本机版本', '云端版本'], selected: this.conflictSide,
          onSelect: (index: number) => { this.conflictSide = index; } })
      } else {
      if (this.passwordStep === 'change') {
        TextInput({ text: this.syncCurrentPassword, placeholder: '当前同步密码' }).type(InputType.Password)
          .onChange((value: string) => { this.syncCurrentPassword = value; })
      }
      TextInput({ text: this.syncPassword, placeholder: this.passwordStep === 'unlock' ? '同步密码' : '新同步密码（至少 12 位）' }).type(InputType.Password)
        .onChange((value: string) => { this.syncPassword = value; })
      if (this.passwordStep !== 'unlock') {
        TextInput({ text: this.syncConfirmation, placeholder: '再次输入同步密码' }).type(InputType.Password)
          .onChange((value: string) => { this.syncConfirmation = value; })
      }
      }
      if (this.sheetError.length > 0) { ErrorNote({ message: this.sheetError }) }
      PrimaryButton({ label: this.syncing ? '正在校验并保存…' : this.passwordStep === 'recover' ? '重试恢复' : '确认并开启加密同步', usable: !this.syncing,
        onTap: () => this.saveSyncPassword() })
    }.width('100%').padding(24).backgroundColor(Palette.card())
  }

  @Builder
  logoutSheet() {
    SettingsActionSheet({ title: this.logoutCustomSync ? '退出自建同步账户？' : '退出 GitHub 账户？',
      message: this.logoutCustomSync ? '将断开自建服务器，不删除本机数据，也不退出 GitHub。' :
        '将退出 GitHub；不会删除本机数据。',
      label: this.loginBusy || this.syncing ? '正在退出…' : '退出账户', busy: this.loginBusy || this.syncing,
      onConfirm: () => { if (this.logoutCustomSync) this.changeSyncSession(true); else this.logoutAccount(); },
      onCancel: () => { this.logoutOpen = false; } })
  }

  @Builder
  restoreSheet() {
    Column({ space: 14 }) {
      SettingsSheetHeader({ title: '恢复与冲突合并', usable: !this.syncing,
        onClose: () => { this.restoreOpen = false; } })
      Text(this.syncCountsText.length > 0 ? this.syncCountsText : '云端快照已就绪')
        .fontSize(Type.label).fontColor(Palette.text2()).width('100%')
      Text('将恢复云端快照中的偏好。当前版本暂不支持冲突预览与合并，请确认后继续。')
        .fontSize(Type.caption).fontColor(Palette.text3()).width('100%')
      if (this.syncNote.length > 0) {
        Text(this.syncNote).fontSize(Type.caption).fontColor(Palette.text2()).width('100%')
      }
      PrimaryButton({ label: this.syncing ? '正在恢复…' : '恢复云端快照',
        usable: this.syncStatusReady && this.syncHasSnapshot && !this.syncing,
        onTap: () => this.syncRestore() })
    }.width('100%').padding({ left: 16, right: 16, top: 8, bottom: 24 })
  }

  @Builder
  micSheet() {
    Column({ space: Space.sm }) {
      SettingsSheetHeader({ title: '选择输入设备', onClose: () => { this.micOpen = false; } })
      Scroll() {
        Column({ space: Space.sm }) {
          ForEach(this.micOptions(), (name: string, index: number) => {
            SettingsNavRow({ title: name, selected: index === this.micIndex(),
              showDivider: index < this.micOptions().length - 1,
              onTap: () => { if (!this.busy) this.pickMicrophoneByIndex(index); } }).enabled(!this.busy)
          }, (name: string, index: number) => index.toString() + '-' + name)
          if (this.microphones.length === 0) {
            Text('没有检测到独立的输入设备，系统默认即可')
              .fontSize(Type.caption)
              .lineHeight(Leading.caption)
              .fontColor(Palette.text3())
              .width('100%')
          }
          Row() {
            TextButton({
              label: '重新检测设备',
              symbol: 'refresh',
              onTap: () => {
                this.refreshMicrophones();
              }
            })
          }
          .width('100%')
        }
        .width('100%')
        .alignItems(HorizontalAlign.Start)
      }
      .layoutWeight(1)
      .width('100%')
      .align(Alignment.Top)
      .scrollBar(BarState.Off)
    }
    .width('100%')
    .height('100%')
    .alignItems(HorizontalAlign.Start)
    .padding({ left: Space.md, right: Space.md, top: Space.xs, bottom: Space.lg })
  }

  /** Destructive confirmation: clearing history is a separate, explicit step. */
  @Builder
  clearSheet() {
    SettingsActionSheet({ title: '清空本机历史',
      message: '将删除本机识别记录及其录音，保留速记、词典和活动统计。此操作不可撤销，云端快照不受影响。',
      label: this.clearing ? '正在清空…' : '确认清空', busy: this.clearing,
      onConfirm: () => this.clearAllHistory(), onCancel: () => { this.clearOpen = false; } })
  }

  /** Destructive confirmation pins the cloud revision captured when opened. */
  @Builder
  syncDeleteSheet() {
    SettingsActionSheet({ title: this.deleteVault ? '删除云端加密备份' : '删除云端快照',
      message: this.deleteVault ? '确认删除云端加密备份（修订号 ' + this.deleteRevision + '）？删除后无法从云端恢复，此操作不可撤销。' :
        '待删除的云端修订号 ' + this.syncDeleteRevision.toString() + '。删除后其他设备无法再从云端恢复偏好；本机偏好与历史不受影响。这个操作不可撤销。',
      label: this.syncing ? '正在删除…' : '确认删除', busy: this.syncing,
      onConfirm: () => { if (this.deleteVault) this.deleteEncryptedBackup(); else this.syncDelete(); }, onCancel: () => { this.syncDeleteOpen = false; } })
  }
}

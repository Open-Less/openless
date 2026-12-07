import { LengthMetrics } from '@kit.ArkUI';
import { SettingsActionSheet, SettingsSheetHeader } from '../components/settings/SettingsOverlays';
import { SettingsChoiceRow, SettingsNavRow } from '../components/settings/SettingsControls';
import { SettingsSection } from '../components/settings/SettingsSection';
import { SettingsEntryRow } from '../components/settings/SettingsEntryRow';
import { AccountHero, AccountSection, AccountSettingRow, SettingsAccountEntry } from '../components/settings/AccountPresentation';
import {
  SettingsActionRow,
  SettingsDangerRow,
  SettingsMeterRow
} from '../components/settings/SettingsRows';
import { common } from '@kit.AbilityKit';
import { Appearance } from '../common/Appearance';
import { Labels } from '../common/Labels';
import { PcShortcuts, ShortcutPreferences } from '../common/PcShortcuts';
import { Layout, Leading, Palette, Radius, Space, Type } from '../common/Theme';
import {
  EmptyHint,
  ErrorNote,
  Group,
  IconButton,
  PageScaffold,
  PrimaryButton,
  RowItem,
  Segmented,
  PinnedSearchBar,
  SettingSwitch,
  TextButton,
  notify
} from '../components/Kit';
import { Nav, SettingsDestination } from '../components/Nav';
import { Api, DictationRouting, NetworkState, UpdateCheckResult } from '../data/Api';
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
    keywords: '键盘与输入 键盘 键盘扩展 输入 输入法 输入法接入 剪贴板 布局 反馈 keyboard input ime clipboard'
  },
  { id: 'typing', title: '打字设置', symbol: 'edit',
    keywords: '打字 翻译输出语言 词库学习 自动学习 纠错 typing translation vocabulary' },
  { id: 'audio', title: '语音增强', symbol: 'mic',
    keywords: '语音增强 音频处理 提示音 静音 audio enhancement mute cue' },
  { id: 'guide', title: '帮助中心', symbol: 'help', keywords: '帮助 文档 授权 输入法 模型 help guide' },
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
      'appearance theme color language'
  },
  {
    id: 'privacy',
    title: '权限与数据',
    symbol: 'settings',
    keywords: '权限与数据 权限 数据 隐私 麦克风权限 历史 历史记录 清空 清空本机历史 录音 保留录音 ' +
      'permission privacy data history clear'
  },
  {
    id: 'help',
    title: '帮助与关于',
    symbol: 'list',
    keywords: '帮助与关于 帮助 帮助中心 关于 版本 版本号 更新 检查更新 渠道 Beta 正式版 许可 开源 ' +
      'help about version update channel release license attribution'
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
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('route') @Watch('onSettingsRoute') route: string = 'settings';
  @StorageLink('backendRevision') revision: number = 0;
  @StorageLink('micLevel') micLevel: number = 0;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('pcShortcutSettings') shortcuts: ShortcutPreferences = PcShortcuts.defaults();
  @State private shortcutsSaving: boolean = false;

  @State private prefs: UserPreferences = {};
  @State private settingsRevision: number = -1;
  @State private dictation: DictationRouting = { pipelineMode: '', speech: '读取中…' };
  @State private themeMode: string = 'system';
  @State private microphones: string[] = [];
  @State private network: string = '检测中…';
  @State private syncStatus: string = '未登录';
  @State private syncAccount: string = '';
  @State private syncLoggedIn: boolean = false;
  @State private syncHasSnapshot: boolean = false;
  @State private syncCountsText: string = '';
  @State private syncLast: string = '';
  @State private syncNote: string = '';
  @State private syncRevision: number = 0;
  @State private syncStatusReady: boolean = false;
  @State private syncDeleteRevision: number = 0;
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
  private rootScroller: Scroller = new Scroller();
  private detailScroller: Scroller = new Scroller();
  @StorageLink('overlayOpen') overlayFlag: boolean = false;
  @StorageLink('overlayBackRequest') @Watch('onOverlayBack') overlayBackRequest: number = 0;
  @State @Watch('onSettingsOverlay') private micOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private captureOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private clearOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private syncDeleteOpen: boolean = false;
  @State @Watch('onSettingsOverlay') private logoutOpen: boolean = false;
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
  private loginGeneration: number = 0;
  private loginFlowId: string = '';
  private loginTimer: number = -1;
  private loginWake?: () => void;

  aboutToAppear(): void {
    this.viewActive = true;
    this.reload();
  }

  aboutToDisappear(): void {
    this.viewActive = false;
    this.overlayFlag = false;
    this.micGeneration++;
    this.cancelLogin();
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
    if (!this.settingsSearchOpen) this.query = '';
  }

  private onSettingsOverlay(): void {
    this.overlayFlag = this.micOpen || this.captureOpen || this.clearOpen || this.syncDeleteOpen || this.logoutOpen || this.restoreOpen;
  }

  private onOverlayBack(): void {
    if (this.syncing || this.clearing || this.loginBusy) return;
    this.micOpen = false;
    this.captureOpen = false;
    this.clearOpen = false;
    this.syncDeleteOpen = false;
    this.logoutOpen = false;
    this.restoreOpen = false;
  }

  private onSettingsRoute(): void {
    // Category changes do not remount this component. Release active services
    // explicitly; resizing alone must not cancel login or reset navigation.
    this.detailQuery = '';
    this.captureOpen = false;
    this.micOpen = false;
    this.clearOpen = false;
    this.syncDeleteOpen = false;
    this.logoutOpen = false;
    this.restoreOpen = false;
    if (this.route !== 'settings-models') {
      this.micGeneration++;
      this.stopMicTest();
    }
    if (this.route !== 'settings-account') this.cancelLogin();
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

  private async reload(): Promise<void> {
    try {
      const snapshot: SettingsSnapshot = await Api.settings();
      this.prefs = snapshot.preferences;
      this.settingsRevision = snapshot.revision;
      this.themeMode = this.readThemeMode(snapshot);
      const startup: StartupSnapshot = await Api.startupSnapshot();
      this.contract = startup.contractVersion ?? '';
      this.capabilities = await Api.platformCapabilities();
      const network: NetworkState = await Api.network();
      this.network = network.online ? '已连接' : '未连接';
      this.microphones = await Api.microphoneDevices();
      this.dictation = await Api.activeDictation();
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
    try {
      const channel: string = await Api.getUpdateChannel();
      this.updateChannel = channel === 'beta' ? 'beta' : 'stable';
    } catch (error) {
      this.updateChannel = 'stable';
    }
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
      this.prefs = saved.preferences;
      this.settingsRevision = saved.revision;
      this.updateChannel = this.prefs.updateChannel === 'beta' ? 'beta' : 'stable';
      this.updateNote = '';
      this.updateReleaseUrl = '';
      this.updateAvailable = false;
      notify('更新渠道已切换为' + (this.updateChannel === 'beta' ? ' Beta' : '正式版'));
    } catch (error) {
      this.error = (error as Error).message;
      notify('切换更新渠道失败');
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

  private async loadSyncStatus(): Promise<void> {
    this.syncStatusReady = false;
    try {
      const auth = await Api.marketplaceAuthStatus();
      this.syncLoggedIn = auth.signedIn === true;
      if (!this.syncLoggedIn) {
        this.syncAccount = '';
        this.syncStatus = '未登录';
        this.syncHasSnapshot = false;
        this.syncCountsText = '';
        this.syncLast = '';
        this.syncRevision = 0;
        return;
      }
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
    this.busy = true;
    try {
      const snapshot: SettingsSnapshot = await Api.writeBool(pointer, value, this.settingsRevision);
      this.prefs = snapshot.preferences;
      this.settingsRevision = snapshot.revision;
      this.error = '';
      return true;
    } catch (error) {
      this.error = (error as Error).message;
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
      this.prefs = snapshot.preferences;
      this.settingsRevision = snapshot.revision;
      this.error = '';
      return true;
    } catch (error) {
      this.error = (error as Error).message;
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
    if (this.themeMode === theme) return;
    const saved: boolean = await this.writeString('/themeMode', theme);
    if (!saved) {
      notify('外观切换失败');
      return;
    }
    this.themeMode = theme;
    if (this.applyCurrentAppearance()) {
      notify('外观已切换为' + this.themeLabel(theme));
    } else {
      notify('外观已保存，重启后生效');
    }
  }

  /** Pushes the saved 跟随系统/浅色/深色 preference into the ability context. */
  private applyCurrentAppearance(): boolean {
    const context = this.getUIContext().getHostContext();
    if (context === undefined) return false;
    Appearance.apply(context as common.UIAbilityContext, this.themeMode);
    return true;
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
      notify(result === 'granted' ? '麦克风权限已授权' : '未获得授权；可到系统设置里手动开启');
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

  private micPermissionLabel(): string {
    if (this.micPermission === 'granted') return '已授权';
    if (this.micPermission === 'denied') return '已拒绝';
    if (this.micPermission === 'indeterminate') return '未授权';
    return '未知';
  }

  private micPermissionHint(): string {
    if (this.micPermission === 'granted') return '已授权：听写、电平测试与输入法语音都可以直接使用。';
    if (this.micPermission === 'denied') return '已被拒绝：系统不会再弹授权框，只能到系统设置里手动开启。';
    return '首次听写时会弹系统授权框；也可以在这里主动请求，或直接跳系统设置。';
  }

  // ── Data ────────────────────────────────────────────────────────────────────

  private async clearAllHistory(): Promise<void> {
    if (this.clearing) return;
    this.clearing = true;
    try {
      await Api.clearHistory();
      this.clearOpen = false;
      this.historyCount = 0;
      notify('本机历史已清空');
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

  private waitLogin(ms: number): Promise<void> {
    return new Promise<void>((resolve) => {
      this.loginWake = resolve;
      this.loginTimer = setTimeout(() => {
        this.loginTimer = -1;
        this.loginWake = undefined;
        resolve();
      }, ms);
    });
  }

  private cancelLogin(): void {
    this.loginGeneration++;
    if (this.loginTimer >= 0) clearTimeout(this.loginTimer);
    this.loginTimer = -1;
    const wake = this.loginWake;
    this.loginWake = undefined;
    if (wake !== undefined) wake();
    const flowId: string = this.loginFlowId;
    this.loginFlowId = '';
    this.loginBusy = false;
    this.loginCode = '';
    this.loginState = '';
    this.loginVerificationUri = '';
    this.loginRemainingSecs = 0;
    if (flowId.length > 0) Api.githubDeviceFlowCancel(flowId).catch(() => {});
  }

  private async startLogin(): Promise<void> {
    if (this.loginBusy || this.syncing || !this.viewActive) return;
    const generation: number = ++this.loginGeneration;
    this.loginBusy = true;
    this.loginState = '正在准备 GitHub 登录…';
    try {
      const flow = await Api.githubDeviceFlowStart();
      if (!this.viewActive || generation !== this.loginGeneration) {
        Api.githubDeviceFlowCancel(flow.flowId).catch(() => {});
        return;
      }
      this.loginFlowId = flow.flowId;
      this.loginCode = flow.userCode;
      this.loginVerificationUri = flow.verificationUri;
      const expiresSecs: number = flow.expiresInSecs ?? flow.expiresIn ?? 900;
      const expiresAt: number = Date.now() + Math.max(1, expiresSecs) * 1000;
      this.loginRemainingSecs = Math.max(1, expiresSecs);
      this.loginState = '等待浏览器确认授权…';
      try { await Api.copyText(flow.userCode); } catch (error) { notify('请手动复制配对码'); }
      if (!this.viewActive || generation !== this.loginGeneration) return;
      await Api.openExternalUrl(flow.verificationUri);
      if (!this.viewActive || generation !== this.loginGeneration) return;
      const intervalSecs: number = flow.intervalSecs ?? flow.interval ?? 5;
      let intervalMs: number = Math.max(2, intervalSecs) * 1000;
      while (Date.now() < expiresAt) {
        this.loginRemainingSecs = Math.max(0, Math.ceil((expiresAt - Date.now()) / 1000));
        await this.waitLogin(Math.min(intervalMs, Math.max(1, expiresAt - Date.now())));
        if (!this.viewActive || generation !== this.loginGeneration) return;
        this.loginRemainingSecs = Math.max(0, Math.ceil((expiresAt - Date.now()) / 1000));
        if (Date.now() >= expiresAt) break;
        const poll = await Api.githubDeviceFlowPoll(flow.flowId);
        if (!this.viewActive || generation !== this.loginGeneration) return;
        if (poll.kind === 'authorized') {
          this.syncLoggedIn = true;
          this.syncAccount = poll.login ?? 'GitHub';
          this.loginCode = '';
          this.loginState = '';
          this.loginFlowId = '';
          this.loginBusy = false;
          notify('已登录 GitHub');
          await this.loadSyncStatus();
          return;
        }
        if (poll.kind === 'slowDown') intervalMs += 5000;
        if (poll.kind === 'error') throw new Error(poll.message ?? '授权未完成，请重试');
      }
      throw new Error('登录已过期，请重试');
    } catch (error) {
      if (this.viewActive && generation === this.loginGeneration) {
        this.loginCode = '';
        this.loginState = '';
        this.syncNote = '登录失败：' + (error as Error).message;
        notify('登录失败：' + (error as Error).message);
      }
    } finally {
      if (generation === this.loginGeneration) {
        const flowId: string = this.loginFlowId;
        this.loginFlowId = '';
        this.loginBusy = false;
        this.loginVerificationUri = '';
        this.loginRemainingSecs = 0;
        if (flowId.length > 0) Api.githubDeviceFlowCancel(flowId).catch(() => {});
      }
    }
  }

  private async logoutAccount(): Promise<void> {
    if (this.loginBusy || this.syncing) return;
    this.loginBusy = true;
    try {
      await Api.marketplaceLogout();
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

  private microphoneValue(): string {
    const name: string | undefined = this.prefs.microphoneDeviceName;
    if (name === undefined || name.length === 0) return '系统默认';
    return name;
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
  private profileTitle(): string {
    if (this.syncLoggedIn) {
      return this.syncAccount.length > 0 ? this.syncAccount : 'GitHub 账户';
    }
    return '登录 GitHub 账户';
  }

  private profileStatus(): string {
    if (this.loginState.length > 0) return this.loginState;
    if (this.syncLoggedIn) {
      const base: string = this.syncStatus + ' · ' + this.network;
      return this.syncCountsText.length > 0 ? base + ' · ' + this.syncCountsText : base;
    }
    return '未登录 · 登录后可同步词典、纠错规则与风格包';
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

  private matchesDestination(entry: SettingsDestination, needle: string): boolean {
    if (needle.length === 0 || (entry.title + ' ' + entry.summary).toLowerCase().indexOf(needle) >= 0) return true;
    for (let index: number = 0; index < GROUP_SPECS.length; index++) {
      const spec: SettingsGroupSpec = GROUP_SPECS[index];
      if (entry.groups.indexOf(spec.id) >= 0 &&
        (spec.title + ' ' + spec.keywords).toLowerCase().indexOf(needle) >= 0) return true;
    }
    return false;
  }

  /** L1 search returns category entry points, never inline setting controls. */
  private navEntries(): SettingsDestination[] {
    const entries: SettingsDestination[] = Nav.settingsItems();
    const needle: string = this.query.trim().toLowerCase();
    return entries.filter((entry: SettingsDestination) => entry.section.length > 0 && this.matchesDestination(entry, needle));
  }

  /** L2 search is strictly scoped to its route; it cannot leak other groups. */
  private visibleIds(): string[] {
    const selected: SettingsDestination | undefined = Nav.settingsPage(this.route);
    if (selected === undefined) return [];
    const needle: string = this.detailQuery.trim().toLowerCase();
    if (needle.length === 0 || selected.title.toLowerCase().indexOf(needle) >= 0) return selected.groups;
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
    return this.navEntries().filter((entry: SettingsDestination) => entry.section === section);
  }

  private entryIcon(id: string): Resource | undefined {
    if (id === 'settings-general') return $r('app.media.settings_appearance');
    if (id === 'settings-account') return $r('app.media.settings_account');
    if (id === 'settings-models') return $r('app.media.settings_voice');
    if (id === 'settings-keyboard') return $r('app.media.settings_keyboard');
    if (id === 'settings-typing') return $r('app.media.settings_typing');
    if (id === 'settings-help') return $r('app.media.settings_help');
    if (id === 'settings-about') return $r('app.media.settings_about');
    if (id === 'settings-privacy') return $r('app.media.settings_privacy');
    if (id === 'settings-license') return $r('app.media.settings_license');
    if (id === 'settings-advanced') return $r('app.media.settings_advanced');
    return undefined;
  }

  private entryValue(id: string): string {
    if (id === 'settings-account') return this.syncLoggedIn ? '已登录' : '未登录';
    if (id === 'settings-models') return this.dictation.speech;
    if (id === 'settings-general') return this.themeLabel(this.themeMode);
    if (id === 'settings-keyboard') return this.capabilities.supportsImeInput === true ? '已内置' : '未接入';
    if (id === 'settings-typing') return this.prefs.translationTargetLanguage || '关闭翻译';
    return '';
  }

  private async saveRetention(index: number): Promise<void> {
    const days: number[] = [0, 7, 30, 90];
    if (this.busy || this.settingsRevision < 0 || index < 0 || index >= days.length) return;
    this.busy = true;
    try {
      const saved: SettingsSnapshot = await Api.writeNumber('/historyRetentionDays', days[index], this.settingsRevision);
      this.prefs = saved.preferences;
      this.settingsRevision = saved.revision;
      this.error = '';
    } catch (error) {
      this.error = (error as Error).message;
    } finally {
      this.busy = false;
    }
  }

  private retentionIndex(): number {
    const index: number = [0, 7, 30, 90].indexOf(this.prefs.historyRetentionDays ?? 0);
    return index;
  }

  // ── View ────────────────────────────────────────────────────────────────────

  build() {
    PageScaffold({
      title: this.pageTitle(),
      showHeader: false,
      scrollable: false,
      gap: Space.sm
    }) {
      Column({ space: Space.sm }) {
        if (this.isRoot()) {
          this.rootToolbar()
        }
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
              this.rootBody()
            }
            .width('100%').layoutWeight(1)
            .visibility(this.isRoot() ? Visibility.Visible : Visibility.None)

            Column({ space: Space.sm }) {
              this.detailBody()
            }
            .width('100%').layoutWeight(1)
            .visibility(this.isRoot() ? Visibility.None : Visibility.Visible)
          }
          .layoutWeight(1).height('100%')
        }
        .width('100%').layoutWeight(1).alignItems(VerticalAlign.Top)

        this.sheets()
      }
      .width('100%')
      .layoutWeight(1)
      .alignItems(HorizontalAlign.Start)
    }
  }

  /** HTML renderNav2SettingsRootBody: one trailing search button; input replaces the top toolbar. */
  @Builder
  rootToolbar() {
    Row({ space: Space.sm }) {
      if (this.settingsSearchOpen) {
        Column() { this.searchBar() }.layoutWeight(1)
        IconButton({ symbol: 'close', onTap: () => this.toggleSettingsSearch() })
          .accessibilityText('关闭搜索').id('settings-search-close')
      } else {
        Blank().width(44)
        Text('设置').fontSize(Type.navTitle).fontWeight(600).fontColor(Palette.text1())
          .textAlign(TextAlign.Center).layoutWeight(1)
        IconButton({ symbol: 'search', onTap: () => this.toggleSettingsSearch() })
          .accessibilityText('搜索设置').id('settings-search-open')
      }
    }.width('100%').height(44).alignItems(VerticalAlign.Center)
      .id('settings-root-toolbar')
  }

  /** L1 search filters stable entry points without starting services or writing preferences. */
  @Builder
  searchBar() {
    PinnedSearchBar({
      placeholder: '搜索设置项…',
      value: this.query,
      inset: false,
      onInput: (value: string) => {
        this.query = value;
      }
    })
  }

  /** Same L1 tree on phone, tablet and PC; never render editable controls here. */
  @Builder
  rootBody() {
    Scroll(this.rootScroller) {
      Column({ space: 14 }) {
        if (!this.settingsSearchOpen) {
          Text('设置').fontSize(Type.pageTitle).fontWeight(FontWeight.Bold).fontColor(Palette.text1()).width('100%')
        }
        if (this.sectionEntries('账户').length > 0) {
          SettingsAccountEntry({ loggedIn: this.syncLoggedIn, name: this.profileTitle(),
            syncLabel: '未开启', onTap: () => Nav.go('settings-account') })
            .id('settings-entry-settings-account')
        }
        ForEach(['输入与语音', '通用', '帮助与关于'], (section: string) => {
          if (this.sectionEntries(section).length > 0) {
            SettingsSection({ title: section === '账户' ? '' : section, radius: section === '账户' ? 24 : 16 }) {
              ForEach(this.sectionEntries(section), (entry: SettingsDestination, index: number) => {
                SettingsEntryRow({
                  symbol: entry.symbol, color: entry.color, icon: this.entryIcon(entry.id),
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
      .padding({ bottom: Layout.dockClearance(this.navBarBottomVp, this.bp) })
      .alignItems(HorizontalAlign.Start)
    }
    .id('settings-root-list')
    .width('100%').layoutWeight(1).align(Alignment.Top)
    .scrollBar(BarState.Off).edgeEffect(EdgeEffect.Spring)
  }

  @Builder
  detailBody() {
    Scroll(this.detailScroller) {
      Column({ space: this.route === 'settings-account' ? 20 : Space.lg }) {
        this.groups()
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
              showDivider: index < Nav.settingsItems().length - 1,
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
    Group() {
      EmptyHint({ symbol: 'search', title: '未找到「' + this.query.trim() + '」相关设置',
        hint: '试试搜索「历史」「语音」「震动」或「同步」。' })
      TextButton({ label: '清空搜索', onTap: () => { this.query = ''; } })
    }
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
    if (this.shows('guide')) {
      this.guideGroup()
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
    AccountHero({ loggedIn: this.syncLoggedIn, name: this.profileTitle() })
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
    if (this.syncLoggedIn) {
      // The current Harmony bridge exposes snapshots, not E2EE. Preserve the
      // prototype's OFF-state order, but never present working encryption controls.
      AccountSection({ title: '端到端加密云同步 (E2EE)', footer: '当前鸿蒙版本暂未接入端到端加密云同步。' }) {
        AccountSettingRow({ title: '加密云同步', value: '未开启', icon: $r('app.media.account_cloud') })
        SettingSwitch({ label: '自动加密同步', checked: false }).enabled(false)
        AccountSettingRow({ title: '设置同步密码并开启', accent: true, chevron: true,
          icon: $r('app.media.account_key') }).enabled(false)
        AccountSettingRow({ title: '同步服务器', icon: $r('app.media.account_server'),
          chevron: true, showDivider: false }).enabled(false)
      }
      AccountSection() {
        SettingsDangerRow({ label: '退出账户', usable: !this.syncing && !this.loginBusy,
          showDivider: false, onTap: () => { this.logoutOpen = true; } })
      }
    }
  }

  @Builder
  accountAuthorization() {
    Column({ space: 8 }) {
      Row() {
        Text(this.loginCode).fontSize(Type.section).fontWeight(700).fontFamily('monospace')
          .letterSpacing(1.2).fontColor(Palette.text1()).layoutWeight(1)
        TextButton({ label: '', symbol: 'copy', onTap: () => this.copyLoginCode() }).accessibilityText('复制授权码')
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
            this.syncDeleteRevision = this.syncRevision;
            this.syncDeleteOpen = true;
          } })
      }
    }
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
    SettingsSection({ title: '语音识别引擎' }) {
      RowItem({ title: '自定义语音 API', value: this.dictation.speech,
        subtitle: '使用已配置的语音服务商；在模型与供应商中切换',
        showChevron: true, onTap: () => Nav.go(Nav.CREDENTIALS) })
      RowItem({ title: '鸿蒙系统语音', value: '独立试用',
        subtitle: '系统资源由设备提供，不替换当前主听写引擎', showDivider: false,
        showChevron: true, onTap: () => Nav.go(Nav.LOCALASR) })
    }
    SettingsSection({ title: '模型与资源', footer: '配置保存在本机；密钥存入系统密钥库，不参与云备份。' }) {
      RowItem({ title: '模型与供应商', value: Labels.pipeline(this.dictation.pipelineMode),
        subtitle: '识别、润色与全模态渠道，支持连接测试与模型选择',
        showChevron: true, onTap: () => Nav.go(Nav.CREDENTIALS) })
      RowItem({ title: '系统语音资源', value: this.capabilities.supportsLocalAsr === true ? '可试用' : '设备决定',
        subtitle: '进入系统语音试用页检查设备离线识别能力',
        showChevron: true, showDivider: false, onTap: () => Nav.go(Nav.LOCALASR) })
    }
    SettingsSection({ title: '采集与权限', footer: '鸿蒙当前仅支持按需开启；不提供键盘保活与常驻监听。' }) {
      RowItem({ title: '语音采集方式', value: '按需开启 ﹀', valueAccent: true,
        onTap: () => { this.captureOpen = true; } })
        .bindPopup(this.captureOpen, {
          builder: this.captureMenu, placement: Placement.BottomRight, width: 280,
          popupColor: Palette.bgElevated(), radius: 18, enableArrow: false,
          onStateChange: (event: PopupStateChangeParam) => { this.captureOpen = event.isVisible; }
        })
      RowItem({ title: '麦克风权限', value: this.micPermissionLabel(), valueAccent: true,
        subtitle: this.micPermissionHint(), showChevron: true,
        onTap: () => { if (this.micPermission === 'granted') this.openMicSettings(); else this.requestMic(); } })
      RowItem({ title: '输入设备', value: this.microphoneValue(), valueAccent: true,
        showChevron: true, onTap: () => { this.micOpen = true; } })
      SettingsMeterRow({ title: '麦克风电平',
        hint: this.micTesting ? '正在采集，说一句话看条形' : '仅测试期间采集，离开页面自动停止',
        label: this.micChanging ? '处理中…' : (this.micTesting ? '停止' : '测试'),
        level: this.micLevel, testing: this.micTesting, showDivider: false,
        onTap: () => this.toggleMicTest() })
    }
    SettingsSection({ title: '音频处理' }) {
      RowItem({ title: '语音增强', subtitle: '音频处理、录音提示音与静音', showChevron: true,
        showDivider: false, onTap: () => Nav.go('settings-audio') })
    }
  }

  @Builder
  captureMenu() {
    Column() {
      RowItem({ title: '按需开启', subtitle: '说话时启动采集', value: '✓', valueAccent: true,
        showDivider: false, onTap: () => { this.captureOpen = false; } })
      RowItem({ title: '键盘保活', subtitle: '键盘展开时待命 · 鸿蒙暂不支持', showDivider: false }).enabled(false)
      RowItem({ title: '常驻监听', subtitle: '持续就绪零延迟 · 鸿蒙暂不支持', showDivider: false }).enabled(false)
    }.width('100%').padding(8)
  }

  /** HarmonyOS ships its own native InputMethodExtensionAbility (`OpenLessInputMethod`). */
  @Builder
  keyboardGroup() {
    SettingsSection({
      title: '键盘与输入',
      footer: '在「系统设置 → 系统和更新 → 语言和输入法」中启用 OpenLess 输入法；键盘布局、按键音与字号可在输入法工具栏内随时调整。'
    }) {
      RowItem({
        symbol: 'square_grid_2x2',
        title: 'OpenLess 鸿蒙输入法',
        value: this.capabilities.supportsImeInput === true ? '已内置' : '未接入',
        subtitle: '内置 Rime 中文拼音与语音输入，长按空格或点麦克风即可在其他应用内直接落字',
        showDivider: true
      })
      RowItem({
        symbol: 'mic',
        title: '跨沙箱语音配置',
        value: '自动同步',
        subtitle: '主应用内保存的大模型密钥、润色模式与翻译目标会自动同步给输入法扩展使用',
        showDivider: true
      })
      RowItem({
        symbol: 'copy',
        title: '剪贴板',
        value: '按需粘贴',
        subtitle: '不默认申请后台读取剪贴板；主应用只写不读，输入法内可通过系统粘贴控件主动粘贴',
        showDivider: true
      })
      RowItem({ title: '布局与按键反馈', value: '键盘内调整',
        subtitle: '在输入法工具栏的设置中调整布局、键盘高度、字号、按键音与震动。这里不重复保存另一套配置。',
        showDivider: false })
    }
  }

  @Builder
  typingGroup() {
    SettingsSection({ title: '翻译输出' }) {
      RowItem({ title: '翻译输出语言', subtitle: '使用完整语言目录选择默认翻译目标',
        value: this.prefs.translationTargetLanguage || '关闭翻译', showChevron: true, showDivider: false,
        onTap: () => Nav.go(Nav.TRANSLATION) })
    }
    SettingsSection({ title: '词库与纠错', footer: this.busy ? '正在保存…' : '仅显示 Core 确认的结果；输入法中的 Rime 布局与学习选项在键盘内管理。' }) {
      SettingSwitch({ label: '自动学习词库', hint: '从已确认的语音结果中学习词语',
        checked: this.prefs.vocabularyLearning?.enabled === true,
        onToggle: (value: boolean) => { this.writeBool('/vocabularyLearning/enabled', value); } }).enabled(!this.busy)
      RowItem({ title: '纠错规则', subtitle: '管理转写结果的自定义替换规则',
        showChevron: true, showDivider: false, onTap: () => Nav.go(Nav.CORRECTIONS) })
    }
  }

  @Builder
  audioGroup() {
    SettingsSection({ title: '音频处理', footer: '与 Android 一致，未接入宿主的处理选项不提供可保存的假开关；这里不会修改其他平台的音频偏好。' }) {
      RowItem({ title: '语音增强', value: '暂未接入',
        subtitle: '当前鸿蒙宿主尚未开放独立降噪、自动增益、去混响与均衡器配置。', showDivider: false })
    }
    SettingsSection({ title: '录音行为' }) {
      RowItem({ title: '录音提示音与媒体静音', value: '系统管理',
        subtitle: '当前采集链路使用系统音频策略，不提供尚未在鸿蒙生效的偏好开关。', showDivider: false })
    }
  }

  @Builder
  guideGroup() {
    SettingsSection({ title: '快速开始' }) {
      RowItem({ title: '1. 开启输入法', subtitle: '在系统设置的语言和输入法中启用 OpenLess；键盘布局与反馈在输入法工具栏内调整。' })
      RowItem({ title: '2. 配置语音与模型', subtitle: '选择识别、润色或全模态渠道，保存并测试连接后设为当前使用。',
        showChevron: true, onTap: () => Nav.go(Nav.CREDENTIALS) })
      RowItem({ title: '3. 授权麦克风', subtitle: '仅在主动录音时采集；权限被拒绝时可到系统设置修改。',
        showChevron: true, onTap: () => this.requestMic() })
      RowItem({ title: '4. 账户与云同步', subtitle: '登录后可手动上传和恢复云端快照；密钥不上传。',
        showChevron: true, showDivider: false, onTap: () => Nav.go('settings-account') })
    }
    SettingsSection({ title: '文档与反馈' }) {
      RowItem({ title: '使用文档', value: 'openless.top', showChevron: true,
        onTap: () => { Api.openExternalUrl('https://openless.top/zh/docs/').catch(() => notify('无法打开浏览器')); } })
      RowItem({ title: '问题反馈', value: 'GitHub', showChevron: true, showDivider: false,
        onTap: () => { Api.openExternalUrl('https://github.com/Open-Less/openless/issues').catch(() => notify('无法打开浏览器')); } })
    }
  }

  @Builder
  licensesGroup() {
    SettingsSection({ title: '开源许可与组件署名', footer: '完整许可证与源代码见项目仓库。' }) {
      RowItem({ title: 'OpenLess 2.0', value: 'AGPL-3.0-only', subtitle: '原生界面与 Core 源代码' })
      RowItem({ title: 'Rime 输入法引擎', value: 'BSD-3-Clause' })
      RowItem({ title: 'Open Runde 字体', value: 'OFL-1.1' })
      RowItem({ title: 'Rare UI 参考设计', subtitle: 'MIT + Commons Clause + Attribution', showDivider: false })
    }
    SettingsSection() {
      RowItem({ title: '查看源代码与完整许可', value: 'GitHub', showChevron: true, showDivider: false,
        onTap: () => { Api.openExternalUrl('https://github.com/Open-Less/openless').catch(() => notify('无法打开浏览器')); } })
    }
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

  /** iOS 风格与翻译的第二行 (界面语言与外观), as HarmonyOS can actually offer it. */
  @Builder
  appearanceGroup() {
    SettingsSection({
      title: '外观模式',
      footer: '跟随系统时随浅色/深色模式自动切换；界面文案暂为中文。'
    }) {
      Column() {
        Segmented({ items: THEME_LABELS, selected: this.themeIndex(),
          onSelect: (index: number) => { this.applyThemeIndex(index); } }).enabled(!this.busy)
      }.width('100%').padding(16)
      SettingsChoiceRow({ title: '界面语言', hint: '当前鸿蒙版本仅提供简体中文',
        items: ['简体中文'], selected: 0, showDivider: false })
    }
  }

  /** iOS 隐私与数据 + 系统录音: permissions first, then the local data controls. */
  @Builder
  privacyGroup() {
    SettingsSection({
      title: '隐私与数据',
      footer: this.busy ? '正在保存…' : '历史与录音只留在本机；清空后不可恢复。'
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

  /** iOS 帮助与关于, including update checks, usage help and open-source attributions. */
  @Builder
  helpGroup() {
    SettingsSection({
      title: '帮助与关于',
      footer: 'OpenLess 2.0 依据 AGPL-3.0-only 开源。'
    }) {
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
      RowItem({
        symbol: 'list',
        title: '帮助中心',
        subtitle: '快速上手录音授权、鸿蒙输入法与云端/全模态配置',
        showChevron: true,
        showDivider: true,
        onTap: () => {
          Nav.go('settings-help');
        }
      })
      RowItem({
        symbol: 'list',
        title: '开源许可与组件署名',
        subtitle: 'AGPL-3.0-only · Rime · Open Runde · Rare UI',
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
        dragBar: true,
        radius: LengthMetrics.vp(Radius.settingsSheet),
        showClose: false,
        onDisappear: () => {
          this.micOpen = false;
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
        }
      })

    Row().width(0).height(0)
      .bindSheet($$this.logoutOpen, this.logoutSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 420 : '100%', height: SheetSize.FIT_CONTENT,
        dragBar: false, showClose: false, backgroundColor: Color.Transparent,
        maskColor: Palette.scrim(), radius: LengthMetrics.vp(0),
        onWillDismiss: () => { if (!this.loginBusy) this.logoutOpen = false; },
        onDisappear: () => { this.logoutOpen = false; }
      })
    Row().width(0).height(0)
      .bindSheet($$this.restoreOpen, this.restoreSheet, {
        preferType: this.isWide() ? SheetType.CENTER : SheetType.BOTTOM,
        width: this.isWide() ? 480 : '100%', height: SheetSize.FIT_CONTENT,
        dragBar: true, showClose: false, radius: LengthMetrics.vp(Radius.settingsSheet),
        onWillDismiss: () => { if (!this.syncing) this.restoreOpen = false; },
        onDisappear: () => { this.restoreOpen = false; }
      })
  }

  @Builder
  logoutSheet() {
    SettingsActionSheet({ title: '退出 GitHub 账户？', message: '退出后将停止跨设备云同步，可随时重新登录。',
      label: this.loginBusy ? '正在退出…' : '退出账户', busy: this.loginBusy,
      onConfirm: () => this.logoutAccount(), onCancel: () => { this.logoutOpen = false; } })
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
      message: '将删除全部 ' + this.historyCount.toString() + ' 条记录、对应录音与统计。这个操作不可撤销，云端快照不受影响。',
      label: this.clearing ? '正在清空…' : '确认清空', busy: this.clearing,
      onConfirm: () => this.clearAllHistory(), onCancel: () => { this.clearOpen = false; } })
  }

  /** Destructive confirmation pins the cloud revision captured when opened. */
  @Builder
  syncDeleteSheet() {
    SettingsActionSheet({ title: '删除云端快照',
      message: '待删除的云端修订号 ' + this.syncDeleteRevision.toString() + '。删除后其他设备无法再从云端恢复偏好；本机偏好与历史不受影响。这个操作不可撤销。',
      label: this.syncing ? '正在删除…' : '确认删除', busy: this.syncing,
      onConfirm: () => this.syncDelete(), onCancel: () => { this.syncDeleteOpen = false; } })
  }
}

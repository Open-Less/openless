import { Store } from '../common/Store';
import { Layout } from '../common/Theme';

export interface NavItem {
  id: string;
  label: string;
  group: string;
}

export interface SettingsDestination {
  id: string;
  title: string;
  symbol: string;
  summary: string;
  groups: string[];
  section: string;
  color: string;
}

/** Product destinations mirror iOS; presentation (dock/rail) is window-driven. */
export class Nav {
  static readonly OVERVIEW: string = 'overview';
  static readonly HISTORY: string = 'history';
  static readonly VOCAB: string = 'vocab';
  static readonly STYLE: string = 'style';
  static readonly MARKET: string = 'market';
  static readonly SETTINGS: string = 'settings';
  static readonly SELECTION: string = 'selection';
  static readonly TRANSLATION: string = 'translation';
  static readonly CORRECTIONS: string = 'corrections';
  static readonly QA: string = 'qa';
  static readonly CREDENTIALS: string = 'credentials';
  static readonly LOCALASR: string = 'localasr';

  /** Stable PC keyboard order; compact navigation follows the final mobile 4+1 design. */
  static readonly PRIMARY: string[] = [
    Nav.OVERVIEW, Nav.HISTORY, Nav.VOCAB, Nav.STYLE, Nav.SETTINGS
  ];
  static readonly DOCK_MAIN: string[] = [Nav.OVERVIEW, Nav.VOCAB, Nav.STYLE, Nav.SETTINGS];

  static items(): NavItem[] {
    return [
      { id: Nav.OVERVIEW, label: '概览', group: '主要' },
      { id: Nav.HISTORY, label: '历史', group: '主要' },
      { id: Nav.VOCAB, label: '词典', group: '主要' },
      { id: Nav.STYLE, label: '风格', group: '主要' },
      { id: Nav.SETTINGS, label: '设置', group: '主要' }
    ];
  }

  static tools(): NavItem[] {
    return [
      { id: Nav.MARKET, label: '风格市场', group: '风格' },
      { id: Nav.SELECTION, label: '选取助手', group: '内容与工具' },
      { id: Nav.TRANSLATION, label: '翻译', group: '风格' },
      { id: Nav.CORRECTIONS, label: '纠错规则', group: '词典' },
      { id: Nav.QA, label: '问答', group: '内容与工具' },
      { id: Nav.CREDENTIALS, label: '模型与供应商', group: '模型与语音' },
      { id: Nav.LOCALASR, label: '系统语音试用', group: '模型与语音' }
    ];
  }

  /** One registry shared by compact L1, wide settings index and route ownership. */
  static settingsItems(): SettingsDestination[] {
    return [
      { id: 'settings-account', title: '账户与云同步', symbol: 'person', section: '账户', color: '#007AFF',
        summary: 'GitHub 登录与手动云备份', groups: ['account'] },
      { id: 'settings-models', title: '语音设置', symbol: 'mic', section: '输入与语音', color: '#007AFF',
        summary: '识别引擎、模型资源与采集权限', groups: ['models'] },
      { id: 'settings-keyboard', title: '键盘设置', symbol: 'keyboard', section: '', color: '#FF9500',
        summary: '输入方案、外观布局、反馈与手势', groups: ['keyboard'] },
      { id: 'settings-ime-schemes', title: '输入方案与词库', symbol: 'edit', section: '输入与语音', color: '#34C759',
        summary: '输入方案、常用语与联系人', groups: ['keyboard'] },
      { id: 'settings-ime-layout', title: '键盘布局与形态', symbol: 'square_grid_2x2', section: '输入与语音', color: '#FF9500',
        summary: '高度、字号、数字行、分体与悬浮键盘', groups: ['keyboard'] },
      { id: 'settings-ime-feedback', title: '按键反馈与手势', symbol: 'settings', section: '输入与语音', color: '#FF9500',
        summary: '按键声音、气泡、长按与滑动', groups: ['keyboard'] },
      { id: 'settings-keyboard-typing-test', title: '空白试打', symbol: 'edit', section: '', color: '#34C759',
        summary: '本地空白框，不保存、不发送', groups: ['keyboard'] },
      { id: 'settings-keyboard-fuzzy', title: '模糊拼音', symbol: 'sparkles', section: '', color: '#FF9500',
        summary: '总开关与各音组分项', groups: ['keyboard'] },
      { id: 'settings-ime-assist', title: '输入习惯', symbol: 'sparkles', section: '输入与语音', color: '#34C759',
        summary: '润色、翻译、排版与模糊拼音', groups: ['keyboard', 'typing'] },
      { id: 'settings-ime-experimental', title: '跨端与实验能力', symbol: 'mic', section: '输入与语音', color: '#007AFF',
        summary: '实验语音、安全与远程麦克风', groups: ['keyboard'] },
      { id: 'settings-installation', title: '添加 OpenLess 键盘', symbol: 'keyboard', section: '通用', color: '#2B5EED',
        summary: '启用输入法并切换键盘', groups: ['keyboard'] },
      { id: 'settings-general', title: '界面语言与外观', symbol: 'style', section: '通用', color: '#5856D6',
        summary: '跟随系统、浅色或深色', groups: ['appearance'] },
      { id: 'settings-desktop', title: '平板与 PC', symbol: 'square_grid_2x2', section: '通用', color: '#5856D6',
        summary: '主窗口听写与导航快捷键', groups: ['shortcuts'] },
      { id: 'settings-help', title: '帮助中心', symbol: 'help', section: '帮助与关于', color: '#30B0C7',
        summary: '开启键盘、风格与翻译、历史与词典', groups: ['help'] },
      { id: 'settings-about', title: '版本说明', symbol: 'list', section: '帮助与关于', color: '#FF9500',
        summary: '离线语音、全拼键盘、风格与同步', groups: ['release'] },
      { id: 'settings-privacy-policy', title: '隐私协议', symbol: 'shield', section: '', color: '#34C759',
        summary: '权限、数据处理、同步与删除', groups: ['policy'] },
      { id: 'settings-terms', title: '服务条款', symbol: 'doc', section: '', color: '#8E8E93',
        summary: '使用规则、第三方服务与开源许可', groups: ['terms'] },
      { id: 'settings-privacy', title: '隐私与数据', symbol: 'settings', section: '帮助与关于', color: '#34C759',
        summary: '录音、剪贴板与日常打字内容', groups: ['privacy'] },
      { id: 'settings-license', title: '开源许可', symbol: 'list', section: '帮助与关于', color: '#8E8E93',
        summary: '协议与组件署名', groups: ['licenses'] },
      { id: 'settings-advanced', title: '开发者模式', symbol: 'settings', section: '帮助与关于', color: '#5856D6',
        summary: '处理管线与提供商', groups: [] },
      { id: 'settings-diagnostics', title: '诊断与平台信息', symbol: 'list', section: '', color: '#8E8E93',
        summary: '本机诊断日志与平台能力', groups: ['diagnostics'] },
      { id: 'settings-audio', title: '语音增强', symbol: 'mic', section: '', color: '#007AFF',
        summary: '音频处理与录音行为', groups: ['audio'] }
    ];
  }

  static available(id: string, wide: boolean): boolean {
    return !wide || id !== 'settings-installation';
  }

  // Allow explicit setup links even when installation is hidden on wide windows.
  private static linkedKeyboard: boolean = false;

  static canDisplay(id: string, wide: boolean): boolean {
    return Nav.available(id, wide) ||
      (Nav.linkedKeyboard && Nav.settingsPage(id)?.groups.includes('keyboard') === true);
  }

  private static wideLayout(): boolean {
    const bp: string | undefined = AppStorage.get<string>('bp');
    return typeof bp === 'string' && Layout.isWide(bp);
  }

  private static layoutTarget(id: string): string {
    return Nav.available(id, Nav.wideLayout()) ? id : Nav.SETTINGS;
  }

  /** Resize can happen while a sheet owns navigation. Do not bypass its lease. */
  static reconcileLayout(): void {
    const wide: boolean = Nav.wideLayout();
    if (!wide) return;
    Nav.settingsTrail = Nav.settingsTrail.filter((id: string) => Nav.available(id, wide));
    const current: string = AppStorage.get<string>('route') ?? Nav.OVERVIEW;
    if (!Nav.canDisplay(current, wide) && !Nav.blocked()) Nav.go(Nav.SETTINGS);
  }

  static settingsPage(id: string): SettingsDestination | undefined {
    const items: SettingsDestination[] = Nav.settingsItems();
    for (let index: number = 0; index < items.length; index++) {
      if (items[index].id === id) return items[index];
    }
    return undefined;
  }

  static isSettings(id: string): boolean {
    return id === Nav.SETTINGS || Nav.settingsPage(id) !== undefined;
  }

  static label(id: string): string {
    if (id === 'settings-help') return '帮助';
    if (id === 'settings-privacy') return '隐私';
    const settings: SettingsDestination | undefined = Nav.settingsPage(id);
    if (settings !== undefined) return settings.title;
    const items: NavItem[] = Nav.items().concat(Nav.tools());
    for (let index = 0; index < items.length; index++) {
      if (items[index].id === id) return items[index].label;
    }
    return '概览';
  }

  static ownerOf(id: string): string {
    if (Nav.settingsPage(id) !== undefined) return Nav.SETTINGS;
    if (id === Nav.CORRECTIONS) return Nav.VOCAB;
    if (id === Nav.HISTORY) return Nav.OVERVIEW;
    if (id === Nav.MARKET || id === Nav.TRANSLATION) return Nav.STYLE;
    if (id === Nav.SELECTION || id === Nav.CREDENTIALS || id === Nav.LOCALASR || id === Nav.QA) {
      return Nav.SETTINGS;
    }
    return id;
  }

  static rootOf(id: string): string {
    let current: string = id;
    for (let guard = 0; guard < 8; guard++) {
      const owner: string = Nav.ownerOf(current);
      if (owner === current) return current;
      current = owner;
    }
    return Nav.OVERVIEW;
  }

  static known(id: string): boolean {
    if (Nav.settingsPage(id) !== undefined) return true;
    const items: NavItem[] = Nav.items().concat(Nav.tools());
    for (let index = 0; index < items.length; index++) {
      if (items[index].id === id) return true;
    }
    return false;
  }

  static isSecondary(id: string): boolean {
    return Nav.ownerOf(id) !== id ||
      (id === AppStorage.get<string>('route') && Nav.settingsTrail.length > 0);
  }

  private static overlayOwners: string[] = [];
  private static overlaySerial: number = 0;

  static newOverlayOwner(prefix: string): string {
    return prefix + '-' + (++Nav.overlaySerial).toString();
  }

  /** Each native surface retains its lease until its actual disappearance. */
  static ownsOverlay(owner: string): boolean {
    return Nav.overlayOwners.indexOf(owner) >= 0;
  }

  static acquireOverlay(owner: string): void {
    if (Nav.overlayOwners.indexOf(owner) < 0) Nav.overlayOwners.push(owner);
    Store.put<boolean>('overlayOpen', Nav.overlayOwners.length > 0);
  }

  static releaseOverlay(owner: string): void {
    Nav.overlayOwners = Nav.overlayOwners.filter((value: string) => value !== owner);
    Store.put<boolean>('overlayOpen', Nav.overlayOwners.length > 0);
    if (Nav.overlayOwners.length === 0) Nav.reconcileLayout();
  }

  /** A custom modal blocks every navigation entry, including deep links. */
  static blocked(): boolean {
    return AppStorage.get<boolean>('overlayOpen') === true || AppStorage.get<boolean>('vocabBatchBusy') === true;
  }

  /** Back asks the owner to dismiss; busy editors keep the modal flag intact. */
  static dismissOverlay(): boolean {
    if (!Nav.blocked()) return false;
    Store.put<number>('overlayBackRequest', (AppStorage.get<number>('overlayBackRequest') ?? 0) + 1);
    return true;
  }

  // A settings task can visit another L2 or even a primary library page. Keep
  // actual callers, not a guessed owner, and never push a return as a new visit.
  private static settingsTrail: string[] = [];

  static backTarget(id: string): string {
    if (id === AppStorage.get<string>('route') && Nav.settingsTrail.length > 0) {
      return Nav.layoutTarget(Nav.settingsTrail[Nav.settingsTrail.length - 1]);
    }
    if (id === Nav.CREDENTIALS) {
      const origin: string = AppStorage.get<string>('credentialsReturn') ?? Nav.SETTINGS;
      return Nav.known(origin) && origin !== Nav.CREDENTIALS ? Nav.layoutTarget(origin) : Nav.SETTINGS;
    }
    if (id === Nav.LOCALASR) {
      const origin: string = AppStorage.get<string>('settingsSpeechReturn') ?? Nav.SETTINGS;
      return Nav.isSettings(origin) ? Nav.layoutTarget(origin) : Nav.SETTINGS;
    }
    if (id === Nav.HISTORY || id === Nav.MARKET || id === Nav.TRANSLATION) {
      const origin: string = AppStorage.get<string>('mobileReturn-' + id) ?? Nav.ownerOf(id);
      if (id === Nav.TRANSLATION && Nav.isSettings(origin)) return Nav.layoutTarget(origin);
      return Nav.DOCK_MAIN.indexOf(origin) >= 0 ? origin : Nav.ownerOf(id);
    }
    if (id.startsWith('settings-ime-') ||
      id === 'settings-keyboard-typing-test' || id === 'settings-keyboard-fuzzy')
      return Nav.layoutTarget('settings-keyboard');
    if (id === 'settings-audio') return 'settings-models';
    return Nav.ownerOf(id);
  }

  /** Preserve each destination's selected detail when changing tabs or layout. */
  static dockSwitchRoute: string = '';
  static returningRoute: string = '';

  static go(id: string, returning: boolean = false, userTabSwitch: boolean = false): void {
    if (Nav.blocked() || !Nav.known(id) || !Nav.canDisplay(id, Nav.wideLayout())) return;
    if (Nav.available(id, true)) Nav.linkedKeyboard = false;
    const current: string = AppStorage.get<string>('route') ?? Nav.OVERVIEW;
    if (id === current) return;
    if (!returning) {
      if (id === Nav.SETTINGS) {
        Nav.settingsTrail = [];
      } else if (Nav.isSettings(current) || Nav.settingsTrail.length > 0 ||
        (current === Nav.TRANSLATION && id === 'settings-advanced')) {
        Nav.settingsTrail.push(current);
      }
    }
    if (id === Nav.CREDENTIALS) Store.put<string>('credentialsReturn', current);
    if (id === Nav.LOCALASR) Store.put<string>('settingsSpeechReturn', Nav.isSettings(current) ? current : Nav.SETTINGS);
    // Popping model settings must preserve the original caller of Translation.
    if (!returning && (id === Nav.HISTORY || id === Nav.MARKET || id === Nav.TRANSLATION)) {
      Store.put<string>('mobileReturn-' + id,
        id === Nav.TRANSLATION && Nav.isSettings(current) ? current :
          (Nav.DOCK_MAIN.indexOf(current) >= 0 ? current : Nav.rootOf(current)));
    }
    Nav.initializeDestination(id);
    Store.put<string>('navDetail-' + current, AppStorage.get<string>('detailId') ?? '');
    // Credentials is a transient setup flow, not a sticky Settings tab path.
    if (current !== Nav.CREDENTIALS && !(current === 'settings-advanced' && id === Nav.TRANSLATION)) {
      Store.put<string>('navPath-' + Nav.rootOf(current), current);
    }
    Store.put<string>('detailId', AppStorage.get<string>('navDetail-' + id) ?? '');
    Nav.returningRoute = returning && !userTabSwitch ? id : '';
    Nav.dockSwitchRoute = userTabSwitch ? id : '';
    Store.put<string>('route', id);
    // Translation borrows the developer screen without changing the Settings tab's saved path.
    if (id !== Nav.CREDENTIALS && !(current === Nav.TRANSLATION && id === 'settings-advanced')) {
      Store.put<string>('navPath-' + Nav.rootOf(id), id);
    }
    if (id === Nav.STYLE || id === Nav.TRANSLATION) Store.put<string>('navStyleDestination', id);
  }

  private static initializeDestination(id: string): void {
    if (id === Nav.MARKET) {
      Store.put<string>('marketView', 'list');
      Store.put<number>('styleSection', 1);
    }
    if (id === Nav.STYLE) Store.put<number>('styleSection', 0);
  }

  private static deepLinkTarget(route: string): string {
    const id = route.trim();
    return Nav.known(id) ? Nav.layoutTarget(id) : Nav.OVERVIEW;
  }

  /** A modal is a temporary deferral, not a rejection of the Want. */
  static openDeepLink(route: string): boolean {
    if (Nav.blocked()) return false;
    const requested = route.trim();
    Nav.linkedKeyboard = Nav.settingsPage(requested)?.groups.includes('keyboard') === true;
    const id = Nav.linkedKeyboard ? requested : Nav.deepLinkTarget(requested);
    Nav.go(id);
    return AppStorage.get<string>('route') === id;
  }

  static start(route: string): void {
    Nav.linkedKeyboard = false;
    const id = Nav.deepLinkTarget(route);
    Nav.initializeDestination(id);
    Nav.returningRoute = '';
    Nav.dockSwitchRoute = '';
    Store.put<string>('detailId', '');
    Store.put<string>('route', id);
  }

  static openPrimary(id: string): void {
    if (Nav.blocked()) return;
    Nav.settingsTrail = [];
    if (id === Nav.OVERVIEW || id === Nav.STYLE) {
      Nav.go(id, true, true);
      return;
    }
    const saved: string = AppStorage.get<string>('navPath-' + id) ?? id;
    Nav.go(saved !== Nav.CREDENTIALS && Nav.rootOf(saved) === id ? Nav.layoutTarget(saved) : id, true, true);
  }

  /** System back and the page back affordance agree on the owning destination. */
  static back(): boolean {
    if (AppStorage.get<boolean>('vocabBatchBusy') === true) return true;
    if (Nav.dismissOverlay()) return true;
    if (AppStorage.get<string>('route') === Nav.VOCAB && AppStorage.get<boolean>('vocabSelecting') === true) {
      Store.put<boolean>('vocabSelecting', false);
      return true;
    }
    if (AppStorage.get<string>('route') === Nav.MARKET) {
      const view: string = AppStorage.get<string>('marketView') ?? 'list';
      if (view === 'content' || view === 'detail') {
        Store.put<string>('marketView', view === 'content' ? 'detail' : 'list');
        return true;
      }
    }
    const detail: string = AppStorage.get<string>('detailId') ?? '';
    if (detail.length > 0) {
      Store.put<string>('detailId', '');
      return true;
    }
    const current: string = AppStorage.get<string>('route') ?? Nav.OVERVIEW;
    if (Nav.settingsTrail.length > 0) {
      const caller: string = Nav.settingsTrail.pop() ?? Nav.SETTINGS;
      Nav.go(Nav.layoutTarget(caller), true);
      return true;
    }
    if (Nav.isSecondary(current)) {
      Nav.go(Nav.backTarget(current), true);
      return true;
    }
    if (current !== Nav.OVERVIEW) {
      Nav.openPrimary(Nav.OVERVIEW);
      return true;
    }
    return false;
  }
}

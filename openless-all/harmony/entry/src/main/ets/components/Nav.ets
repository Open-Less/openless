import { Store } from '../common/Store';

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
      { id: Nav.CREDENTIALS, label: '模型与服务配置', group: '模型与语音' },
      { id: Nav.LOCALASR, label: '系统语音试用', group: '模型与语音' }
    ];
  }

  /** One registry shared by compact L1, wide settings index and route ownership. */
  static settingsItems(): SettingsDestination[] {
    return [
      { id: 'settings-models', title: '模型与语音', symbol: 'sparkles',
        summary: '模型与服务、输入设备、麦克风测试', groups: ['models'] },
      { id: 'settings-keyboard', title: '键盘与输入', symbol: 'square_grid_2x2',
        summary: '输入法接入、剪贴板与翻译输出', groups: ['keyboard'] },
      { id: 'settings-general', title: '外观与通用', symbol: 'style',
        summary: '颜色模式、界面语言、更新与帮助', groups: ['appearance', 'help'] },
      { id: 'settings-account', title: '账户与同步', symbol: 'person',
        summary: 'GitHub 登录、云备份与恢复', groups: ['account'] },
      { id: 'settings-desktop', title: '平板与 PC', symbol: 'mic',
        summary: '主窗口听写与键盘导航快捷键', groups: ['shortcuts'] },
      { id: 'settings-advanced', title: '高级设置', symbol: 'settings',
        summary: '权限与数据、诊断日志、平台信息', groups: ['privacy', 'diagnostics'] }
    ];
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
    return Nav.ownerOf(id) !== id;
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

  static backTarget(id: string): string {
    if (id === Nav.CREDENTIALS) {
      const origin: string = AppStorage.get<string>('credentialsReturn') ?? Nav.SETTINGS;
      return Nav.known(origin) && origin !== Nav.CREDENTIALS ? origin : Nav.SETTINGS;
    }
    if (id === Nav.LOCALASR) {
      const origin: string = AppStorage.get<string>('settingsSpeechReturn') ?? Nav.SETTINGS;
      return Nav.isSettings(origin) ? origin : Nav.SETTINGS;
    }
    if (id === Nav.HISTORY || id === Nav.MARKET || id === Nav.TRANSLATION) {
      const origin: string = AppStorage.get<string>('mobileReturn-' + id) ?? Nav.ownerOf(id);
      return Nav.DOCK_MAIN.indexOf(origin) >= 0 ? origin : Nav.ownerOf(id);
    }
    return Nav.ownerOf(id);
  }

  /** Preserve each destination's selected detail when changing tabs or layout. */
  static go(id: string): void {
    if (Nav.blocked() || !Nav.known(id)) return;
    const current: string = AppStorage.get<string>('route') ?? Nav.OVERVIEW;
    if (id === current) return;
    if (id === Nav.CREDENTIALS) Store.put<string>('credentialsReturn', current);
    if (id === Nav.LOCALASR) Store.put<string>('settingsSpeechReturn', Nav.isSettings(current) ? current : Nav.SETTINGS);
    if (id === Nav.HISTORY || id === Nav.MARKET || id === Nav.TRANSLATION) {
      Store.put<string>('mobileReturn-' + id, Nav.DOCK_MAIN.indexOf(current) >= 0 ? current : Nav.rootOf(current));
    }
    if (id === Nav.MARKET) {
      Store.put<string>('marketView', 'list');
      Store.put<number>('styleSection', 1);
    }
    if (id === Nav.STYLE) Store.put<number>('styleSection', 0);
    Store.put<string>('navDetail-' + current, AppStorage.get<string>('detailId') ?? '');
    // Credentials is a transient setup flow, not a sticky Settings tab path.
    if (current !== Nav.CREDENTIALS) Store.put<string>('navPath-' + Nav.rootOf(current), current);
    Store.put<string>('detailId', AppStorage.get<string>('navDetail-' + id) ?? '');
    Store.put<string>('route', id);
    if (id !== Nav.CREDENTIALS) Store.put<string>('navPath-' + Nav.rootOf(id), id);
    if (id === Nav.STYLE || id === Nav.TRANSLATION) Store.put<string>('navStyleDestination', id);
  }

  static openPrimary(id: string): void {
    if (Nav.blocked()) return;
    if (id === Nav.OVERVIEW || id === Nav.STYLE) {
      Nav.go(id);
      return;
    }
    const saved: string = AppStorage.get<string>('navPath-' + id) ?? id;
    Nav.go(saved !== Nav.CREDENTIALS && Nav.rootOf(saved) === id ? saved : id);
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
    if (Nav.isSecondary(current)) {
      Nav.go(Nav.backTarget(current));
      return true;
    }
    if (current !== Nav.OVERVIEW) {
      Nav.openPrimary(Nav.OVERVIEW);
      return true;
    }
    return false;
  }
}

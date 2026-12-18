import { Configuration, UIAbility, Want, abilityAccessCtrl } from '@kit.AbilityKit';
import { ColorMetrics, window } from '@kit.ArkUI';
import { Boot } from '../common/Boot';
import { BundledOfflineModelState, prepareSharedOfflineModel } from '../common/BundledOfflineModel';
import { Store } from '../common/Store';
import { Runtime } from '../data/Api';

export default class EntryAbility extends UIAbility {
  private clipboardRequested: boolean = false;
  private pageLoaded: boolean = false;
  private navWindow?: window.Window;
  private navListener?: (options: window.AvoidAreaOptions) => void;

  /**
   * `aa start --ps route settings` (or any future notification/deep link) opens
   * the app on that destination. The value is only a hint: `Index` falls back to
   * the overview when the route is unknown.
   */
  private static routeOf(want?: Want): string {
    const value = want?.parameters?.route;
    return typeof value === 'string' ? value : '';
  }

  private queueRoute(want?: Want): void {
    const route = EntryAbility.routeOf(want).trim();
    if (route.length === 0) return;
    if (!Boot.mainWindow) Boot.pendingRoute = route;
    Store.put<string>('deepLinkRoute', route);
  }

  onCreate(want?: Want): void {
    Runtime.attach(this.context);
    this.clipboardRequested = want?.parameters?.requestClipboardPermission === true;
    this.queueRoute(want);
    prepareSharedOfflineModel(this.context)
      .then((state: BundledOfflineModelState): void => { Store.put<string>('bundledOfflineModelState', state); });
  }

  onNewWant(want?: Want): void {
    this.clipboardRequested = want?.parameters?.requestClipboardPermission === true;
    this.queueRoute(want);
    if (this.clipboardRequested && this.pageLoaded && AppStorage.get<boolean>('appForeground')) this.requestClipboard();
  }

  onWindowStageDestroy(): void {
    this.stopNavigationWatch();
    Boot.mainWindow = undefined;
    if (this.pageLoaded) Store.put<boolean>('appForeground', false);
    this.pageLoaded = false;
  }

  onForeground(): void {
    if (this.navWindow !== undefined) {
      this.readNavigationInset(this.navWindow);
      if (this.pageLoaded) this.applyWindowBackground(this.navWindow);
    }
    if (this.pageLoaded) Store.put<boolean>('appForeground', true);
    if (this.clipboardRequested) this.requestClipboard();
  }

  onConfigurationUpdate(_config: Configuration): void {
    if (this.pageLoaded && this.navWindow !== undefined) this.applyWindowBackground(this.navWindow);
  }

  private applyWindowBackground(mainWindow: window.Window): void {
    try {
      // Transparent bars also expose the window backing surface during transitions.
      // Resolve against the ability so forced light/dark follows page resources.
      const color: number = this.context.resourceManager.getColorByNameSync('c_bg');
      mainWindow.setWindowBackgroundColor(ColorMetrics.numeric(color));
    } catch (error) {
      console.warn('[OpenLess Window] theme backing color unavailable');
    }
    this.applySystemBarTheme(mainWindow);
  }

  private async applySystemBarTheme(mainWindow: window.Window): Promise<void> {
    try {
      const foreground: number = this.context.resourceManager.getColorByNameSync('c_text_1');
      await mainWindow.setWindowSystemBarProperties({
        statusBarColor: '#00000000', navigationBarColor: '#00000000',
        statusBarContentColor: '#' + (foreground & 0xffffff).toString(16).padStart(6, '0'),
        enableStatusBarAnimation: false, enableNavigationBarAnimation: false
      });
    } catch (error) {
      console.warn('[OpenLess Window] immersive bars unavailable on this window');
    }
  }

  onBackground(): void {
    if (this.pageLoaded) Store.put<boolean>('appForeground', false);
  }

  private requestClipboard(): void {
    this.clipboardRequested = false;
    if (!this.context.resourceManager.getBooleanByName('ime_clipboard_auto_read')) return;
    abilityAccessCtrl.createAtManager().requestPermissionsFromUser(this.context, ['ohos.permission.READ_PASTEBOARD'])
      .then((result) => {
        // 回写给输入法会话同一份 AppStorage 状态：IME 扩展的 watchClipboard
        // 靠 clipboardGranted() 的同步查询拿结果，主应用不回写则永远要用户
        // 「再返回输入框」才碰巧刷新，且旧状态还停在「请先授权」。
        const granted = result.authResults.length > 0 &&
          result.authResults[0] === abilityAccessCtrl.GrantStatus.PERMISSION_GRANTED;
        console.info('[OpenLess] clipboard permission result granted=' + granted);
        Store.put<boolean>('clipboardPermissionGranted', granted);
        Store.put<string>('clipboardStatus', granted ? '' : '暂时无法读取系统剪贴板，可用下方「读取」');
      })
      .catch(() => { console.warn('[OpenLess] clipboard permission request unavailable'); });
  }

  /** Fullscreen background owns the physical window. Content insets are
   * published separately and consumed exactly once by Index, not by the Dock.
   */
  private writeNavigationInset(mainWindow: window.Window, heightPx: number): void {
    try {
      const heightVp: number = mainWindow.getUIContext().px2vp(heightPx);
      Store.put<number>('navBarBottomVp', Number.isFinite(heightVp) ? Math.max(0, heightVp) : 0);
    } catch (error) {
      // UIContext may not exist until loadContent has completed; read again then.
    }
  }

  private readNavigationInset(mainWindow: window.Window): void {
    try {
      const system: window.AvoidArea = mainWindow.getWindowAvoidArea(window.AvoidAreaType.TYPE_SYSTEM);
      const ui = mainWindow.getUIContext();
      Store.put<number>('systemTopVp', Math.max(0, ui.px2vp(system.topRect.height)));
      Store.put<number>('systemBottomVp', Math.max(0, ui.px2vp(system.bottomRect.height)));
    } catch (error) {
      // Some window modes have no system bar; navigation indicator is read below.
    }
    try {
      const area: window.AvoidArea = mainWindow.getWindowAvoidArea(window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR);
      this.writeNavigationInset(mainWindow, area.bottomRect.height);
    } catch (error) {
      console.warn('[OpenLess Window] navigation avoid area unavailable');
    }
  }

  private watchNavigation(mainWindow: window.Window): void {
    this.stopNavigationWatch();
    this.navWindow = mainWindow;
    const listener = (options: window.AvoidAreaOptions): void => {
      if (this.navWindow !== mainWindow || this.navListener !== listener) return;
      if (options.type === window.AvoidAreaType.TYPE_NAVIGATION_INDICATOR) {
        this.writeNavigationInset(mainWindow, options.area.bottomRect.height);
      } else if (options.type === window.AvoidAreaType.TYPE_SYSTEM) {
        this.readNavigationInset(mainWindow);
      }
    };
    try {
      mainWindow.on('avoidAreaChange', listener);
      this.navListener = listener;
    } catch (error) {
      console.warn('[OpenLess Window] navigation avoid-area listener unavailable');
    }
    this.readNavigationInset(mainWindow);
  }

  private stopNavigationWatch(): void {
    const mainWindow = this.navWindow;
    const listener = this.navListener;
    this.navWindow = undefined;
    this.navListener = undefined;
    if (mainWindow !== undefined && listener !== undefined) {
      try { mainWindow.off('avoidAreaChange', listener); } catch (error) {
        console.warn('[OpenLess Window] navigation avoid-area listener detach failed');
      }
    }
    Store.put<number>('navBarBottomVp', 0);
    Store.put<number>('systemTopVp', 0);
    Store.put<number>('systemBottomVp', 0);
    Store.put<boolean>('immersiveLayout', false);
  }

  /** API 9 promise signatures, verified in the local API 23-compatible SDK.
   * Stale/destroyed windows may not publish insets into a replacement stage.
   */
  private async configureImmersion(mainWindow: window.Window): Promise<void> {
    try {
      await mainWindow.setWindowLayoutFullScreen(true);
      if (this.navWindow !== mainWindow) return;
      Store.put<boolean>('immersiveLayout', true);
    } catch (error) {
      console.warn('[OpenLess Window] fullscreen layout unavailable on this window');
    }
    if (this.navWindow !== mainWindow) return;
    await this.applySystemBarTheme(mainWindow);
    if (this.navWindow === mainWindow) this.readNavigationInset(mainWindow);
  }

  onWindowStageCreate(windowStage: window.WindowStage): void {
    // Bind before loadContent so Index observes the owning main window, never
    // an overlay returned by getLastWindow. Huawei rotation animation guide:
    // https://developer.huawei.com/consumer/cn/doc/doccenter-capabilities/arkts-rotation-transition-animation
    let mainWindow: window.Window;
    try {
      mainWindow = windowStage.getMainWindowSync();
    } catch (error) {
      Boot.mainWindow = undefined;
      console.error('[OpenLess Window] main window unavailable: ' + JSON.stringify(error));
      this.loadPage(windowStage);
      return;
    }
    Boot.mainWindow = mainWindow;
    this.watchNavigation(mainWindow);
    // Deliver the first layout with fullscreen and bar policy already applied.
    this.configureImmersion(mainWindow).then(() => {
      if (this.navWindow === mainWindow) this.loadPage(windowStage, mainWindow);
    });
  }

  private loadPage(windowStage: window.WindowStage, mainWindow?: window.Window): void {
    windowStage.loadContent('pages/Index', (error) => {
      if (this.navWindow !== mainWindow || (error && error.code !== 0)) return;
      if (mainWindow !== undefined) {
        // The window API only supports setting its backing color after loadContent.
        this.applyWindowBackground(mainWindow);
        this.readNavigationInset(mainWindow);
      }
      this.pageLoaded = true;
      if (this.clipboardRequested) this.requestClipboard();
    });
  }
}

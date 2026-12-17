import { bundleManager, common } from '@kit.AbilityKit';
import { KeyboardAvoidMode, window } from '@kit.ArkUI';
import { Appearance } from '../common/Appearance';
import { WindowWatcher } from '../common/Breakpoint';
import { Boot } from '../common/Boot';
import { PcShortcuts } from '../common/PcShortcuts';
import { Store } from '../common/Store';
import { Layout, Palette, Radius, Space, Type, Leading } from '../common/Theme';
import { AppShell } from '../components/AppShell';
import { symbolOf } from '../components/Icons';
import { Nav } from '../components/Nav';
import { Api, Runtime } from '../data/Api';
import { LoginSession } from '../data/LoginSession';
import { SettingsSnapshot, UserPreferences } from '../data/Types';

interface NativeError {
  message: string;
}

/**
 * Native entry point v2.
 *
 * Owns the window size class, boots the Rust core, applies the saved appearance
 * and hosts the route table inside the adaptive shell. The ability publishes
 * the live navigation indicator inset; the compact dock reserves that space.
 */
@Entry
@Component
struct Index {
  private watcher: WindowWatcher = new WindowWatcher();
  private keyboardWindow?: window.Window;
  private keyboardListener?: (height: number) => void;
  @StorageLink('route') route: string = Nav.OVERVIEW;
  @StorageLink('detailId') detailId: string = '';
  @StorageLink('bp') bp: string = 'md';
  @StorageLink('systemTopVp') systemTopVp: number = 0;
  @StorageLink('systemBottomVp') systemBottomVp: number = 0;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('immersiveLayout') immersiveLayout: boolean = false;
  @StorageLink('keyboardVisible') keyboardVisible: boolean = false;
  @StorageLink('accentIndex') accentIndex: number = 0;
  @State private canvasWidth: number = 360;
  @State private canvasHeight: number = 800;
  @State private dockMoreOpen: boolean = false;
  @State private ready: boolean = false;
  @State private startupError: string = '';
  @State private detailsOpen: boolean = false;
  /** A new Want while the app is running arrives here, not in aboutToAppear. */
  @StorageLink('deepLinkRoute') @Watch('onDeepLink') deepLinkRoute: string = '';
  @StorageLink('overlayOpen') @Watch('onDeepLink') private deepLinkOverlayOpen: boolean = false;
  @StorageLink('vocabBatchBusy') @Watch('onDeepLink') private deepLinkBatchBusy: boolean = false;
  private deepLinkActive: boolean = false;

  onPageShow(): void {
    Store.put<boolean>('appForeground', true);
    // The window may have been resized (split, fold, free-form) while backgrounded.
    this.watchWindow();
    this.onDeepLink();
  }

  onPageHide(): void {
    Store.put<boolean>('appForeground', false);
  }

  aboutToAppear(): void {
    Store.put<boolean>('appForeground', true);
    Nav.start('');
    AppStorage.setOrCreate<string>('bp', Layout.SM);
    AppStorage.setOrCreate<string>('dictPhase', 'idle');
    AppStorage.setOrCreate<number>('dictLevel', 0);
    AppStorage.setOrCreate<string>('dictError', '');
    AppStorage.setOrCreate<string>('dictTranscript', '');
    if (AppStorage.get<number>('navBarBottomVp') === undefined) Store.put<number>('navBarBottomVp', 0);
    AppStorage.setOrCreate<number>('backendRevision', 0);
    AppStorage.setOrCreate<number>('micLevel', 0);
    AppStorage.setOrCreate<boolean>('reduceMotion', false);
    this.watchWindow();
    if (!this.deepLinkRoute && Boot.pendingRoute) this.deepLinkRoute = Boot.pendingRoute;
    Boot.pendingRoute = '';
    this.deepLinkActive = true;
    this.onDeepLink();
    this.boot();
  }

  aboutToDisappear(): void {
    this.deepLinkActive = false;
    Store.put<boolean>('appForeground', false);
    this.watcher.stop();
    this.stopKeyboardWatch();
    Api.bridgeOf().release();
  }

  private onDeepLink(): void {
    const route: string = this.deepLinkRoute;
    if (!this.deepLinkActive || this.deepLinkOverlayOpen || this.deepLinkBatchBusy || route.length === 0) return;
    if (Nav.openDeepLink(route) && AppStorage.get<string>('deepLinkRoute') === route) {
      Store.put<string>('deepLinkRoute', '');
    }
  }

  /** Same owning-page policy for system back and the visible back affordance. */
  onBackPress(): boolean {
    if (this.dockMoreOpen && !Nav.blocked() && !Nav.isSecondary(this.route) &&
      !Layout.isWide(this.bp) && !this.keyboardVisible &&
      !(this.route === Nav.VOCAB && AppStorage.get<boolean>('vocabSelecting') === true)) {
      this.dockMoreOpen = false;
      return true;
    }
    // Nav requests dismissal from the modal owner; it never clears busy state.
    return Nav.back();
  }

  /** Main-window changes are synchronous with the platform's rotation animation.
   * Do not add a delayed whole-page fade/spring or remount AppShell on resize.
   * https://developer.huawei.com/consumer/cn/doc/doccenter-capabilities/arkts-rotation-transition-animation
   */
  private watchWindow(): void {
    const mainWindow = Boot.mainWindow;
    if (mainWindow === undefined) return;
    // Floating input/toolbars need native viewport compression, not OFFSET's
    // whole-page pan, which can carry their close controls out of the viewport.
    // https://developer.huawei.com/consumer/cn/doc/doccenter-dev-faq/faqs-arkui-1073
    try {
      mainWindow.getUIContext().setKeyboardAvoidMode(KeyboardAvoidMode.RESIZE);
    } catch (error) {
      console.warn('[OpenLess Window] keyboard resize avoidance unavailable');
    }
    this.watchKeyboard(mainWindow);
    this.watcher.start(mainWindow, (next: string, shortWindow: boolean, portrait: boolean) => {
      const layout = portrait ? Layout.SM : next;
      Store.put<string>('bp', layout);
      Nav.reconcileLayout();
      Store.put<boolean>('shortWindow', shortWindow);
      Store.put<boolean>('portrait', portrait);
      Store.put<boolean>('phoneLayout', portrait);
      Nav.reconcileLayout();
      console.info('[OpenLess Window] layout=' + layout + ', portrait=' + portrait + ', short=' + shortWindow);
    });
  }

  /** Observe the owning main window; never guess keyboard state from focus/resize.
   * https://developer.huawei.com/consumer/cn/doc/doccenter-dev-faq/faqs-arkui-1073
   * Leave native avoidance enabled: this only removes the dock's hit targets.
   */
  private watchKeyboard(target: window.Window): void {
    if (this.keyboardWindow === target) return;
    this.stopKeyboardWatch();
    const listener = (height: number): void => {
      if (this.keyboardWindow !== target || this.keyboardListener !== listener) return;
      Store.put<boolean>('keyboardVisible', height > 0);
    };
    try {
      this.keyboardWindow = target;
      this.keyboardListener = listener;
      target.on('keyboardHeightChange', listener);
    } catch (error) {
      this.keyboardWindow = undefined;
      this.keyboardListener = undefined;
      console.warn('[OpenLess Window] keyboard listener unavailable');
    }
  }

  private stopKeyboardWatch(): void {
    const target = this.keyboardWindow;
    const listener = this.keyboardListener;
    this.keyboardWindow = undefined;
    this.keyboardListener = undefined;
    if (target !== undefined && listener !== undefined) {
      try {
        target.off('keyboardHeightChange', listener);
      } catch (error) {
        console.warn('[OpenLess Window] keyboard listener detach failed');
      }
    }
    Store.put<boolean>('keyboardVisible', false);
  }

  private async boot(): Promise<void> {
    try {
      const context = this.getUIContext().getHostContext() as common.UIAbilityContext;
      Runtime.attach(context);
      await Runtime.ensureBackend();
      try {
        const info = bundleManager.getBundleInfoForSelfSync(
          bundleManager.BundleFlag.GET_BUNDLE_INFO_DEFAULT);
        Store.put<string>('appVersion', info.versionName);
      } catch (error) {
        console.warn('[OpenLess Boot] version unavailable');
      }
      // Hydration must precede pending-flow restoration; do not block first paint.
      LoginSession.resume();
      try { await PcShortcuts.load(context); } catch (error) {
        console.warn('[OpenLess Boot] shortcut preferences unavailable');
      }
      try { await Appearance.loadMotion(context); } catch (_) {
        console.warn('[OpenLess Boot] motion preference unavailable');
      }
      await this.applySavedAppearance(context);
      this.ready = true;
      Api.bridgeOf().retryVoiceMirror();
      console.info('[OpenLess Native] core ready');
    } catch (error) {
      this.startupError = (error as NativeError)?.message || (typeof error === 'string' ? error : '') || '后端启动失败';
      console.error('[OpenLess Native] startup failed: ' + this.startupError);
    }
  }

  /** The theme preference is applied before the first frame of the shell. */
  private async applySavedAppearance(context: common.UIAbilityContext): Promise<void> {
    try {
      const snapshot: SettingsSnapshot = await Api.settings();
      const prefs: UserPreferences = snapshot.preferences;
      await Appearance.load(context);
      Appearance.apply(context, prefs.themeMode ?? 'system');
    } catch (error) {
      console.warn('[OpenLess Boot] appearance preference unavailable');
    }
  }

  build() {
    Stack() {
      // The canvas lays out into the system edges; expandSafeArea on the root
      // alone only expands drawing, not the bounds of the canvas.
      Stack() {
        // CSS ellipse 132% 44% at 50% -3%. Stretch only the paint layer.
        Stack() {}
          .width('100%').height('100%')
          .radialGradient({ center: ['50%', '-3%'], radius: this.canvasHeight * 0.44,
            colors: [[Palette.canvasAccent(this.accentIndex), 0], [$r('app.color.c_canvas_mid'), 0.42],
              [Palette.bg(), 0.74]] })
          .scale({ x: Math.max(1, 3 * this.canvasWidth / this.canvasHeight), y: 1 })
      }
        .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
          this.canvasWidth = Number(size.width);
          this.canvasHeight = Math.max(1, Number(size.height));
        })
        .clip(true)
        .width(LayoutPolicy.matchParent).height(LayoutPolicy.matchParent)
        .ignoreLayoutSafeArea([LayoutSafeAreaType.SYSTEM], [LayoutSafeAreaEdge.TOP, LayoutSafeAreaEdge.BOTTOM])
        .backgroundColor(Palette.bg())
        .hitTestBehavior(HitTestMode.None)
      Column() {
        if (this.startupError.length > 0) {
          this.failure()
        } else if (!this.ready) {
          this.loading()
        } else {
          AppShell({ dockMoreOpen: $dockMoreOpen, bottomInset: this.immersiveLayout && !this.keyboardVisible ?
            Math.max(this.systemBottomVp, this.navBarBottomVp) : 0 })
        }
      }
      .width('100%')
      .height('100%')
      // AppShell insets floating controls independently of the scrolling viewport.
      .padding({ top: this.immersiveLayout ? this.systemTopVp : 0 })
    }
    .width('100%').height('100%')
    .backgroundColor(Palette.bg())
    .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
  }

  @Builder
  loading() {
    Column({ space: Space.sm }) {
      LoadingProgress()
        .width(40)
        .height(40)
        .color(Palette.accent())
      Text('正在启动本地服务…')
        .fontSize(Type.label)
        .lineHeight(Leading.label)
        .fontColor(Palette.text3())
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
  }

  @Builder
  failure() {
    Column({ space: Space.sm }) {
      SymbolGlyph(symbolOf('close'))
        .fontSize(28)
        .fontColor([Palette.danger()])
      Text('无法启动 OpenLess 服务')
        .fontSize(Type.section)
        .lineHeight(Leading.section)
        .fontWeight(FontWeight.Medium)
        .fontColor(Palette.text1())
      Text('初始化本地服务时遇到问题，你的本地数据未丢失。')
        .fontSize(Type.label)
        .fontColor(Palette.text2())
        .textAlign(TextAlign.Center)
      Button(this.detailsOpen ? '收起详情' : '查看详情')
        .type(ButtonType.Normal)
        .backgroundColor(Color.Transparent)
        .fontColor(Palette.text2())
        .onClick(() => { this.detailsOpen = !this.detailsOpen; })
      if (this.detailsOpen) {
        Text(this.startupError)
          .fontSize(Type.label)
          .lineHeight(Leading.label)
          .fontColor(Palette.text2())
          .padding(Space.sm)
          .backgroundColor(Palette.dangerSoft())
          .borderRadius(Radius.card)
          .textAlign(TextAlign.Center)
      }
      Button('重试', { type: ButtonType.Capsule })
        .height(44)
        .fontSize(Type.body)
        .backgroundColor(Palette.accent())
        .fontColor(Palette.onAccent())
        .onClick(() => {
          this.detailsOpen = false;
          this.startupError = '';
          this.boot();
        })
    }
    .width('100%')
    .height('100%')
    .justifyContent(FlexAlign.Center)
    .padding(Space.xl)
  }
}

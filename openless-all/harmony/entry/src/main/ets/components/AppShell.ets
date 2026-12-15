import { curves } from '@kit.ArkUI';
import { I18n } from '../common/I18n';
import { PcActions } from '../common/PcActions';
import { LoginSession } from '../data/LoginSession';
import { PcShortcuts } from '../common/PcShortcuts';
import { Layout, Palette, Size, Space, Type } from '../common/Theme';
import { IconButton, PageBackBar, notify } from './Kit';
import { Nav } from './Nav';
import { DockMoreMenu, ProductDock, ProductRail } from './ProductNavigation';
import { CredentialsPage } from '../pages/CredentialsPage';
import { HistoryPage } from '../pages/HistoryPage';
import { CorrectionsPage, StylePage, VocabPage } from '../pages/LibraryPages';
import { OverviewPage } from '../pages/OverviewPage';
import { SelectionPage } from '../pages/SelectionPage';
import { SettingsPage } from '../pages/SettingsPage';
import { QaPage, TranslationPage } from '../pages/ToolPages';

import { LocalAsrPage } from '../pages/ModelsPage';

/**
 * Routing and window chrome only. ProductNavigation owns the persistent dock;
 * pages own data; AdaptiveLayout owns reusable content reflow. Breakpoints refer
 * to windows, not device names (Huawei multi-device breakpoint practice).
 */
@Component
export struct AppShell {
  @Prop bottomInset: number = 0;
  @Link dockMoreOpen: boolean;
  @StorageLink('reduceMotion') reduceMotion: boolean = false;
  @StorageLink('uiLanguage') uiLanguage: string = 'zh-CN';
  @StorageLink('appearanceOpacity') appearanceOpacity: number = 1;
  @StorageLink('bp') bp: string = 'sm';
  @StorageLink('route') @Watch('enterTool') route: string = 'overview';
  @State private toolOffset: number = 0;

  private enterTool(): void {
    this.dockMoreOpen = false;
    if (this.reduceMotion || (this.route !== Nav.MARKET && this.route !== Nav.TRANSLATION &&
      this.route !== Nav.HISTORY && this.route !== Nav.SELECTION)) {
      this.toolOffset = 0;
      return;
    }
    this.toolOffset = 100;
    this.getUIContext().animateTo({ duration: 360, curve: curves.cubicBezierCurve(0.2, 0.8, 0.2, 1) }, () => {
      this.toolOffset = 0;
    });
  }
  @StorageLink('detailId') detailId: string = '';
  @StorageLink('phoneLayout') historyPhoneLayout: boolean = true;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('overlayOpen') overlayOpen: boolean = false;
  @StorageLink('settingsRefreshRequest') settingsRefreshRequest: number = 0;
  @StorageLink('settingsAccountBusy') settingsAccountBusy: boolean = false;
  @StorageLink('keyboardVisible') keyboardVisible: boolean = false;
  @StorageLink('vocabSelecting') vocabSelecting: boolean = false;
  @StorageLink('appForeground') @Watch('onForegroundChange') appForeground: boolean = true;
  private heldKeys: Set<number> = new Set<number>();

  private onForegroundChange(): void {
    if (!this.appForeground) this.heldKeys.clear();
    else LoginSession.resume();
  }

  private usesRail(): boolean {
    return Layout.isWide(this.bp);
  }

  private dockHidden(): boolean {
    return this.usesRail() || this.overlayOpen || this.keyboardVisible || Nav.isSecondary(this.route) ||
      (this.route === Nav.VOCAB && this.vocabSelecting);
  }

  private historyDocumentOpen(): boolean {
    return this.route === Nav.HISTORY && this.detailId.length > 0 &&
      (this.historyPhoneLayout || (this.bp !== Layout.LG && this.bp !== Layout.XL));
  }

  private bodyMax(): Length {
    if (this.historyPhoneLayout) return '100%';
    // The credential page owns a full-window scrim; only its form is bounded.
    if (this.route === Nav.CREDENTIALS) return 10000;
    return Layout.bodyMax(this.bp, this.route);
  }

  /** Same native back affordance and safe-area owner as every secondary page.
   * Nav.back already pops the retained document ID before leaving History. */
  private backLabel(): string {
    if (this.route === Nav.HISTORY && this.detailId.length > 0) return Nav.label(Nav.HISTORY);
    return Nav.label(Nav.backTarget(this.route));
  }

  build() {
    Row() {
      if (this.usesRail()) {
        ProductRail({ route: this.route }).enabled(!this.overlayOpen)
      }
      // The dock is a persistent sibling, not a rebuilt native TabBar builder.
      // A delayed TabBar update must never dismiss a newly opened + menu.
      Stack({ alignContent: Alignment.Bottom }) {
          Column() {
            if (Nav.isSecondary(this.route) && this.route !== Nav.MARKET) {
              Stack({ alignContent: Alignment.Center }) {
                if (Nav.isSettings(this.route)) {
                  Text(I18n.t(Nav.label(this.route), this.uiLanguage)).fontSize(Type.navTitle).fontWeight(600)
                    .fontColor(Palette.text1()).maxLines(1)
                    .constraintSize({ maxWidth: '65%' })
                } else if (this.historyDocumentOpen()) {
                  Text(I18n.t('记录详情', this.uiLanguage)).fontSize(Type.navTitle).fontWeight(600)
                    .fontColor(Palette.text1()).maxLines(1)
                    .constraintSize({ maxWidth: '55%' }).hitTestBehavior(HitTestMode.None)
                }
                Row() {
                  PageBackBar({ label: this.backLabel(), onTap: () => Nav.back(), circular: true })
                  Blank()
                  if (this.route === 'settings-account') {
                    IconButton({ symbol: 'refresh', onTap: () => { this.settingsRefreshRequest++; } })
                      .accessibilityText('刷新账户状态').enabled(!this.settingsAccountBusy)
                      .id('settings-account-refresh')
                  }
                }.width('100%').alignItems(VerticalAlign.Center)
              }
              .height(Size.touch)
              .width('100%')
              .constraintSize({ maxWidth: this.bodyMax() })
              .enabled(!this.overlayOpen)
              .padding({ left: Layout.gutter(this.bp), right: Layout.gutter(this.bp) })
            }
            Row() {
              Column() {
                this.content()
              }
              .width('100%')
              .height('100%')
              .constraintSize({ maxWidth: this.bodyMax() })
            }
            .width('100%')
            .layoutWeight(1)
            .justifyContent(FlexAlign.Center)
          }
          .width('100%')
          .height('100%')
          .padding({ bottom: this.dockHidden() ? this.bottomInset : 0 })
          .id('shell-content-viewport')
          .translate({ x: `${this.toolOffset}%` })
        if (this.dockMoreOpen && !this.dockHidden()) {
          Stack() {}
            .width('100%').height('100%')
            .ignoreLayoutSafeArea([LayoutSafeAreaType.SYSTEM], [LayoutSafeAreaEdge.TOP, LayoutSafeAreaEdge.BOTTOM])
            .backdropBlur(14).backgroundColor($r('app.color.c_dock_scrim'))
            .transition(TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 240 }))
            .accessibilityText('收起更多操作')
            .onClick(() => { this.dockMoreOpen = false; })
        }
        this.floatingDock()
        if (this.dockMoreOpen && !this.dockHidden()) {
          Row() {
            DockMoreMenu({ moreOpen: $dockMoreOpen })
          }.width('100%').constraintSize({ maxWidth: Layout.DOCK_MAX }).justifyContent(FlexAlign.End)
            .padding({ right: Space.md, left: Space.md })
            .margin({ bottom: this.bottomInset + Layout.DOCK_HEIGHT + Space.md + Space.xs })
            .hitTestBehavior(HitTestMode.Transparent)
            .transition(TransitionEffect.asymmetric(
              TransitionEffect.OPACITY.combine(TransitionEffect.translate({ y: 36 }))
                .combine(TransitionEffect.scale({ x: 0.84, y: 0.84, centerX: '90%', centerY: '100%' }))
                .animation({ duration: this.reduceMotion ? 0 : 380, curve: curves.springMotion(0.34, 0.82) }),
              TransitionEffect.OPACITY.animation({ duration: this.reduceMotion ? 0 : 150 })))
        }
      }
      // The scrolling viewport extends behind the floating controls.
      .clip(false)
      .layoutWeight(1)
      .height('100%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(Color.Transparent)
    .opacity(this.appearanceOpacity)
    .focusable(true)
    .defaultFocus(true)
    .onKeyEvent((event: KeyEvent) => this.handleKey(event))
  }

  @Builder
  floatingDock() {
    Row() {
      // Retain the same platter, menu button and shadows across routes/resizes.
      ProductDock({ route: this.route, navBarBottomVp: this.navBarBottomVp, moreOpen: $dockMoreOpen })
    }
    .width('100%')
    .justifyContent(FlexAlign.Center)
    .margin({ bottom: Space.md + this.bottomInset })
    .id('shell-floating-dock')
    .visibility(this.dockHidden() ? Visibility.Hidden : Visibility.Visible)
    .hitTestBehavior(this.dockHidden() ? HitTestMode.None : HitTestMode.Default)
    .enabled(!this.dockHidden())
  }

  /** App-local key handling. A held key cannot start and then stop dictation by repeat. */
  private handleKey(event: KeyEvent): void {
    if (event.type === KeyType.Up) {
      this.heldKeys.delete(event.keyCode);
      return;
    }
    if (event.type !== KeyType.Down || Nav.blocked()) return;
    const action: number = PcShortcuts.match(event, PcShortcuts.current());
    if (action < 0) return;
    event.stopPropagation();
    if (this.heldKeys.has(event.keyCode)) return;
    this.heldKeys.add(event.keyCode);
    if (action < Nav.PRIMARY.length) {
      Nav.openPrimary(Nav.PRIMARY[action]);
    } else if (action === 5) {
      PcActions.toggleDictation().catch((error: Error) => notify(error.message));
    }
  }

  @Builder
  content() {
    if (this.route === Nav.HISTORY) {
      HistoryPage()
    } else if (this.route === Nav.STYLE || this.route === Nav.MARKET) {
      StylePage()
    } else if (Nav.isSettings(this.route)) {
      // One instance across Settings L1/L2: keep root search and scroll state.
      SettingsPage()
    } else if (this.route === Nav.SELECTION) {
      SelectionPage()
    } else if (this.route === Nav.TRANSLATION) {
      TranslationPage()
    } else if (this.route === Nav.VOCAB) {
      VocabPage()
    } else if (this.route === Nav.CORRECTIONS) {
      CorrectionsPage()
    } else if (this.route === Nav.QA) {
      QaPage()
    } else if (this.route === Nav.CREDENTIALS) {
      CredentialsPage()
    } else if (this.route === Nav.LOCALASR) {
      LocalAsrPage()
    } else {
      OverviewPage()
    }
  }
}

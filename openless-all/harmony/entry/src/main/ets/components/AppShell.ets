import { FloatingCapsule } from '../common/FloatingCapsule';
import { PcActions } from '../common/PcActions';
import { PcShortcuts } from '../common/PcShortcuts';
import { Layout, Palette } from '../common/Theme';
import { PageBackBar, notify } from './Kit';
import { Nav } from './Nav';
import { ProductDock, ProductRail } from './ProductNavigation';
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
  @StorageLink('bp') @Watch('onBreakpointChange') bp: string = 'sm';
  @StorageLink('route') route: string = 'overview';
  @StorageLink('navBarBottomVp') @Watch('onNavigationInset') navBarBottomVp: number = 0;
  @StorageLink('overlayOpen') @Watch('syncCapsule') overlayOpen: boolean = false;
  @StorageLink('keyboardVisible') @Watch('syncCapsule') keyboardVisible: boolean = false;
  @StorageLink('appForeground') @Watch('onForegroundChange') appForeground: boolean = true;
  @StorageLink('showCapsule') @Watch('syncCapsule') showCapsule: boolean = false;
  private heldKeys: Set<number> = new Set<number>();

  aboutToAppear(): void {
    this.syncCapsule();
  }

  aboutToDisappear(): void {
    FloatingCapsule.shared.setVisible(false);
  }

  private onForegroundChange(): void {
    if (!this.appForeground) this.heldKeys.clear();
    this.syncCapsule();
  }

  private onBreakpointChange(): void {
    this.syncCapsule();
    // A 2-in-1 can keep the capsule visible while the dock replaces the rail.
    FloatingCapsule.shared.reposition();
  }

  private onNavigationInset(): void {
    FloatingCapsule.shared.reposition();
  }

  private syncCapsule(): void {
    FloatingCapsule.shared.setVisible(this.appForeground && this.showCapsule && !this.overlayOpen &&
      !this.keyboardVisible && FloatingCapsule.supportedLayout(this.bp));
  }

  private usesRail(): boolean {
    return Layout.isWide(this.bp);
  }

  private dockHidden(): boolean {
    return this.usesRail() || this.overlayOpen || this.keyboardVisible || Nav.isSecondary(this.route);
  }

  private bodyMax(): number {
    // The credential page owns a full-window scrim; only its form is bounded.
    if (this.route === Nav.CREDENTIALS) return 10000;
    return Layout.bodyMax(this.bp, this.route);
  }

  build() {
    Row() {
      if (this.usesRail()) {
        ProductRail({ route: this.route }).enabled(!this.overlayOpen)
      }
      // Keep one Tabs host when resizing. Compact windows need a real TabBar
      // for material; wide windows collapse that bar without remounting content.
      Tabs({ barPosition: BarPosition.End }) {
        TabContent() {
          Column() {
            if (Nav.isSecondary(this.route)) {
              Row() {
                PageBackBar({ label: Nav.label(Nav.backTarget(this.route)), onTap: () => Nav.back() })
              }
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
          .id('shell-content-viewport')
        }
        .tabBar(this.floatingDock)
      }
      .barOverlap(true)
      .barHeight(this.dockHidden() ? 0 : Layout.dockBarHeight(this.navBarBottomVp))
      .barWidth('100%')
      .barMode(BarMode.Fixed)
      .barBackgroundColor(Color.Transparent)
      .barBackgroundBlurStyle(BlurStyle.NONE)
      .scrollable(false)
      .animationDuration(0)
      .layoutWeight(1)
      .height('100%')
    }
    .width('100%')
    .height('100%')
    .backgroundColor(Palette.bg())
    .focusable(true)
    .defaultFocus(true)
    .onKeyEvent((event: KeyEvent) => this.handleKey(event))
  }

  @Builder
  floatingDock() {
    Row() {
      if (!this.usesRail()) {
        ProductDock({ route: this.route, navBarBottomVp: this.navBarBottomVp })
      }
    }
    .width('100%')
    .justifyContent(FlexAlign.Center)
    .id('shell-floating-dock')
    .visibility(this.dockHidden() ? Visibility.Hidden : Visibility.Visible)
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
    } else if (action === 6) {
      if (FloatingCapsule.supportedLayout(this.bp)) {
        PcActions.toggleCapsule().catch(() => notify('无法更改听写悬浮窗设置'));
      } else {
        notify('请在宽窗口或 2-in-1 设备上使用听写悬浮窗');
      }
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

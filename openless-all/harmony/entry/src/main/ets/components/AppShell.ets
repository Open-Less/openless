import { curves } from '@kit.ArkUI';
import { image } from '@kit.ImageKit';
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
  @StorageLink('route') @Watch('changePage') route: string = 'overview';
  private previousRoute: string = Nav.OVERVIEW;
  private generation: number = 0;
  // Sky canvas: owned here, never by a page, so route changes, the snapshot
  // transition and dock slides can never unmount or cover it.
  @StorageLink('accentIndex') accentIndex: number = 0;
  @StorageLink('systemTopVp') systemTopVp: number = 0;
  @StorageLink('immersiveLayout') immersiveLayout: boolean = false;
  @State private canvasWidth: number = 360;
  @State private canvasHeight: number = 800;
  @State private pageX: string | number = 0;
  // Real-time dock swipe: while the finger is down the live page follows it;
  // the route only commits on release (threshold / flick) or snaps back.
  @State private dragX: number = 0;
  @State private dragging: boolean = false;
  @State private snapping: boolean = false;
  private dragStartX: number = 0;
  private dragStartY: number = 0;
  private dragStartTime: number = 0;
  private dragMoved: boolean = false;
  private dragCommitted: boolean = false;
  // Dual-page drag preview: outgoing page snapshot (captured once at lock)
  // plus the live adjacent page, both positioned from dragX in the same frame.
  private dragSnapshot: image.PixelMap | undefined = undefined;
  private dragNeighborRoute: string = '';
  private dragAnimToken: number = 0;
  private dockSwipeEnabled(): boolean {
    return Nav.DOCK_MAIN.indexOf(this.route) >= 0 && !this.dockHidden() && !this.overlayOpen &&
      !this.dockMoreOpen && !this.usesRail();
  }
  /** Status bar inset for page content; the sky canvas itself stays full-window. */
  private topInset(): number {
    return this.immersiveLayout ? Math.max(0, this.systemTopVp) : 0;
  }
  private dockFollowing(): boolean {
    return (this.dragging && this.dragMoved) || this.snapping;
  }
  /** Same live fractional progress as Swiper.onGestureSwipe: tab index + drag delta. */
  private dockFollowIndex(): number {
    const index: number = Nav.DOCK_MAIN.indexOf(this.route);
    if (index < 0) return 0;
    const max: number = Math.max(0, Nav.DOCK_MAIN.length - 1);
    return Math.max(0, Math.min(max, index - this.dragX / this.dragWidth()));
  }
  private dragWidth(): number { return Math.max(1, this.canvasWidth); }
  private dragOffset(event: GestureEvent): number {
    const index = Nav.DOCK_MAIN.indexOf(this.route);
    if (index < 0) return 0;
    const width = this.dragWidth();
    let dx = event.offsetX;
    // Past either edge the page resists (rubber-band) instead of following 1:1.
    const towardNext = dx < 0 && index >= Nav.DOCK_MAIN.length - 1;
    const towardPrev = dx > 0 && index <= 0;
    if (towardNext || towardPrev) dx *= 0.32;
    if (dx > width) dx = width;
    if (dx < -width) dx = -width;
    return dx;
  }
  private previewActive(): boolean {
    return (this.dragging && this.dragMoved) || this.snapping || this.dragCommitted;
  }
  private neighborRouteFor(dx: number): string {
    const index = Nav.DOCK_MAIN.indexOf(this.route);
    if (index < 0 || dx === 0) return '';
    const next = dx < 0 ? index + 1 : index - 1;
    return next >= 0 && next < Nav.DOCK_MAIN.length ? Nav.DOCK_MAIN[next] : '';
  }
  private neighborX(): number {
    const width = this.dragWidth();
    return this.dragX < 0 ? this.dragX + width : this.dragX - width;
  }
  private onPanStart(event: GestureEvent): void {
    this.dragStartX = event.offsetX;
    this.dragStartY = event.offsetY;
    this.dragStartTime = Date.now();
    this.dragMoved = false;
    this.dragCommitted = false;
    this.snapping = false;
    this.dragging = true;
    this.dragX = 0;
    this.dragAnimToken++;
    this.dragSnapshot = undefined;
    this.dragNeighborRoute = '';
  }
  private onPanUpdate(event: GestureEvent): void {
    if (!this.dockSwipeEnabled() || this.dragCommitted) return;
    const dx = event.offsetX;
    const dy = event.offsetY;
    if (!this.dragMoved) {
      // Lock onto the horizontal axis once the finger has clearly chosen it;
      // a vertical-dominant drag stays a scroll and never moves the page.
      if (Math.abs(dx) < 10 || Math.abs(dx) < Math.abs(dy) * 1.35) return;
      this.dragMoved = true;
      this.getUIContext().getFocusController().clearFocus();
      // Capture the outgoing page once, at rest, before dragX moves it: the
      // same-frame preview then pairs this static frame with the live
      // neighbour instead of re-snapshotting on every pan update.
      try {
        this.dragSnapshot = this.getUIContext().getComponentSnapshot().getSync('shell-content-viewport');
      } catch {
        this.dragSnapshot = undefined;
      }
      this.dragNeighborRoute = this.neighborRouteFor(dx);
    }
    this.dragX = Math.round(this.dragOffset(event));
    if (this.dragMoved) {
      const neighbor = this.neighborRouteFor(this.dragX);
      if (neighbor !== this.dragNeighborRoute) this.dragNeighborRoute = neighbor;
    }
  }
  private onPanEnd(event: GestureEvent): void {
    const wasDragging = this.dragging;
    this.dragging = false;
    if (!wasDragging || !this.dragMoved || this.dragCommitted) {
      if (!this.snapping) this.dragX = 0;
      return;
    }
    this.dragMoved = false;
    const index = Nav.DOCK_MAIN.indexOf(this.route);
    const dx = event.offsetX;
    const dy = event.offsetY;
    const width = this.dragWidth();
    const committed = index >= 0 && Math.abs(dx) >= Math.abs(dy) * 1.3 &&
      (Math.abs(dx) > width * 0.24 || (this.isFlick(event) && Math.abs(dx) > 48));
    const next = committed ? index + (dx < 0 ? 1 : -1) : -1;
    if (next >= 0 && next < Nav.DOCK_MAIN.length) {
      // Hand the live offset to changePage so the committed page continues
      // from the finger position instead of replaying a full-width slide.
      this.dragCommitted = true;
      this.pageX = this.dragX;
      Nav.openPrimary(Nav.DOCK_MAIN[next]);
    } else {
      this.snapBack();
    }
  }
  private onPanCancel(): void {
    // System cancellation carries no commit decision: never switch pages,
    // settle the preview back from the finger position only.
    const wasDragging = this.dragging;
    const moved = this.dragMoved;
    this.dragging = false;
    this.dragMoved = false;
    this.dragCommitted = false;
    if (wasDragging && moved) this.snapBack();
    else {
      this.dragX = 0;
      this.dragSnapshot = undefined;
      this.dragNeighborRoute = '';
    }
  }
  private isFlick(event: GestureEvent): boolean {
    // GestureEvent carries no velocity in this API level; derive it from the
    // cumulative offset over the gesture's own elapsed time. offsetX here is
    // already cumulative from the gesture start, so dragStartX is ~0.
    const elapsed = Math.max(1, Date.now() - this.dragStartTime);
    const velocity = Math.abs(event.offsetX) * 1000 / elapsed;
    return velocity > 500;
  }
  private snapBack(): void {
    if (this.reduceMotion) {
      this.dragX = 0;
      this.snapping = false;
      this.dragSnapshot = undefined;
      this.dragNeighborRoute = '';
      return;
    }
    // Animate only the return leg actually left (|dragX| of a full width);
    // the forward leg already tracked the finger under the same progress.
    const token = ++this.dragAnimToken;
    const remain = Math.min(1, Math.abs(this.dragX) / this.dragWidth());
    const duration = Math.max(70, Math.round(220 * remain));
    this.snapping = true;
    this.getUIContext().animateTo({
      duration, curve: curves.cubicBezierCurve(0.22, 1, 0.36, 1),
      onFinish: () => {
        if (this.dragAnimToken === token) {
          this.snapping = false;
          this.dragSnapshot = undefined;
          this.dragNeighborRoute = '';
        }
      }
    }, () => { this.dragX = 0; });
  }
  @State private pageLight: number = 1;
  @State private previousPage: image.PixelMap | undefined = undefined;
  @State private previousX: number = 0;
  @State private previousOpacity: number = 1;
  @State private previousLight: number = 1;
  @State private popping: boolean = false;

  aboutToAppear(): void { this.previousRoute = this.route; }

  private changePage(): void {
    this.dockMoreOpen = false;
    const from = Nav.DOCK_MAIN.indexOf(this.previousRoute);
    const to = Nav.DOCK_MAIN.indexOf(this.route);
    this.previousRoute = this.route;
    const token = ++this.generation;
    const ui = this.getUIContext();
    this.previousPage = undefined;
    this.snapping = false;
    // Keep a committed drag's live offset (see onDragEnd); otherwise rest at 0.
    if (!this.dragCommitted) this.pageX = 0;
    this.pageLight = 1;
    if (this.reduceMotion || this.usesRail()) {
      this.dragCommitted = false;
      this.dragX = 0;
      this.dragSnapshot = undefined;
      this.dragNeighborRoute = '';
      return;
    }
    const dockSlide = from >= 0 && to >= 0;
    // Capture the outgoing viewport before ArkUI reconciles the new route. Never
    // mount a second settings page or run its subscriptions during a transition.
    const dragCommit = dockSlide && this.dragCommitted && this.dragSnapshot !== undefined;
    if (dragCommit) {
      // Reuse the drag snapshot: it is the outgoing page at the finger
      // offset, so the settle below continues from there with no jump.
      this.previousPage = this.dragSnapshot;
    } else {
      try {
        this.previousPage = ui.getComponentSnapshot().getSync('shell-content-viewport');
      } catch {
        this.previousPage = undefined;
      }
    }
    this.dragSnapshot = undefined;
    this.dragNeighborRoute = '';
    const back = !dockSlide && (Nav.returningRoute === this.route || to >= 0);
    const direction: number = to > from ? 1 : -1;
    this.popping = back;
    this.previousX = 0;
    // Forward push (translation/history sliding in from the right): the
    // outgoing snapshot fades 1→0 in lockstep with the incoming slide, so
    // no opaque remnant of the old page lingers at the left edge.
    this.previousOpacity = 1;
    this.previousLight = 1;
    if (dockSlide && this.dragCommitted) {
      // A live drag already positioned the page under the finger; settle the
      // remaining distance instead of restarting from the screen edge.
      const live = Number(this.pageX);
      this.pageX = Number.isFinite(live) ? live : 0;
      if (dragCommit) this.previousX = this.pageX * 100 / this.dragWidth();
    } else {
      this.pageX = dockSlide ? `${direction * 100}%` : (back ? '-22%' : '100%');
    }
    this.pageLight = back ? 0.94 : 1;
    // A committed drag settles only the distance the finger did not cover
    // (|pageX| of a full width); a tap still gets the full dock slide.
    const settleDuration: number = dragCommit ?
      Math.max(70, Math.min(300, Math.round(300 * Math.abs(Number(this.pageX)) / this.dragWidth()))) :
      (dockSlide ? 300 : (back ? 320 : 380));
    ui.animateTo({ duration: settleDuration,
      curve: back ? curves.cubicBezierCurve(0.28, 0.08, 0.22, 1) : curves.cubicBezierCurve(0.22, 1, 0.36, 1),
      onFinish: () => { if (this.generation === token) { this.previousPage = undefined; if (!this.dragging) this.dragNeighborRoute = ''; } }
    }, () => {
      this.pageX = '0%';
      this.dragCommitted = false;
      this.dragX = 0;
      this.pageLight = 1;
      this.previousX = dockSlide ? direction * -100 : (back ? 100 : -22);
      this.previousOpacity = dockSlide || back ? 1 : 0;
      this.previousLight = dockSlide || back ? 1 : 0.94;
    });
  }
  @StorageLink('detailId') detailId: string = '';
  @StorageLink('phoneLayout') historyPhoneLayout: boolean = true;
  @StorageLink('navBarBottomVp') navBarBottomVp: number = 0;
  @StorageLink('overlayOpen') overlayOpen: boolean = false;
  @Builder
  accountButton(refresh: boolean) {
    IconButton({ symbol: refresh ? 'refresh' : 'chevron_left', onTap: () => {
      if (refresh) this.settingsRefreshRequest++; else Nav.back();
    } })
      .accessibilityText(refresh ? '刷新账户状态' : '返回设置').enabled(!refresh || !this.settingsAccountBusy)
      .id(refresh ? 'settings-account-refresh' : 'settings-account-back')
  }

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
    // The native vocabulary bindSheet already owns the modal layer, including
    // keyboard avoidance. Keep the dock underneath through its dismissal.
    if (this.route === Nav.VOCAB && !this.vocabSelecting && Nav.ownsOverlay('library-sheet')) return this.usesRail();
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
    Stack({ alignContent: Alignment.TopStart }) {
      // ── Root sky canvas (was Index): painted for every route and every
      // transition frame. Nothing above may mount or unmount it, and the
      // incoming viewport stays transparent so it can never cover it.
      Stack() {
        // CSS ellipse 132% 44% at 50% -3%. Stretch only the paint layer.
        Stack() {}
          .width('100%').height('100%')
          .radialGradient({ center: ['50%', '-3%'], radius: this.canvasHeight * 0.44,
            colors: [[Palette.canvasAccent(this.accentIndex), 0], [$r('app.color.c_canvas_mid'), 0.42],
              [Palette.bg(), 0.74]] })
          .scale({ x: Math.max(1, 3 * this.canvasWidth / this.canvasHeight), y: 1 })
          // Paint layer expands its own drawing into the status-bar/nav-bar
          // safe areas; the sky only reaches the status bar when every layer
          // in this chain expands (Index applies no root inset any more).
          .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
      }
        .onSizeChange((_old: SizeOptions, size: SizeOptions) => {
          this.canvasWidth = Number(size.width) || 360;
          this.canvasHeight = Math.max(1, Number(size.height) || 800);
        })
        .width('100%').height('100%')
        .ignoreLayoutSafeArea([LayoutSafeAreaType.SYSTEM], [LayoutSafeAreaEdge.TOP, LayoutSafeAreaEdge.BOTTOM])
        .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
        .backgroundColor(Palette.bg())
        .hitTestBehavior(HitTestMode.None)
        .zIndex(-2)
    Row() {
      if (this.usesRail()) {
        ProductRail({ route: this.route }).enabled(!this.overlayOpen)
      }
      // The dock is a persistent sibling, not a rebuilt native TabBar builder.
      // A delayed TabBar update must never dismiss a newly opened + menu.
      Stack({ alignContent: Alignment.Bottom }) {
        if (this.previousPage) {
          Image(this.previousPage).width('100%').height('100%').objectFit(ImageFit.Fill)
            .backgroundColor(Color.Transparent).brightness(this.previousLight)
            .translate({ x: `${this.previousX}%` }).zIndex(this.popping ? 2 : -1)
            // Forward pushes fade the snapshot out with the slide (see
            // changePage); a live dock drag keeps it opaque beside the
            // neighbour so both pages read as one continuous track.
            .opacity(this.dragging && this.dragMoved ? 1 : this.previousOpacity)
            .hitTestBehavior(HitTestMode.None).accessibilityLevel('no')
        }
        if (this.previewActive() && this.dragSnapshot !== undefined && this.dragNeighborRoute !== this.route &&
          this.dragNeighborRoute.length > 0) {
          // Same-frame preview: the captured outgoing page rides beside the
          // live neighbour under one translation, so old and new pages are
          // composited together while the finger is down.
          Image(this.dragSnapshot).width('100%').height('100%').objectFit(ImageFit.Fill)
            .backgroundColor(Color.Transparent)
            .translate({ x: this.dragX }).zIndex(-1)
            .hitTestBehavior(HitTestMode.None).accessibilityLevel('no')
          Column() {
            this.contentAt(this.dragNeighborRoute)
          }
          .width('100%').height('100%')
          .backgroundColor(Color.Transparent)
          .translate({ x: this.neighborX() }).zIndex(-1)
          .hitTestBehavior(HitTestMode.None).accessibilityLevel('no')
        }
          Column() {
            if (Nav.isSecondary(this.route) && this.route !== Nav.MARKET && this.route !== Nav.TRANSLATION &&
              (this.route !== Nav.HISTORY || this.historyDocumentOpen())) {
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
                  if (this.route === 'settings-account') {
                    this.accountButton(false)
                  } else {
                    PageBackBar({ label: this.backLabel(), onTap: () => Nav.back() })
                  }
                  Blank()
                  if (this.route === 'settings-account') {
                    this.accountButton(true)
                  } else if (this.route === 'settings-advanced') {
                    IconButton({ symbol: 'refresh', onTap: () => { this.settingsRefreshRequest++; } })
                      .accessibilityText('刷新模型配置').id('settings-advanced-refresh')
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
          .padding({ top: this.topInset(), bottom: this.dockHidden() ? this.bottomInset : 0 })
          .id('shell-content-viewport')
          // Transparent even mid-transition: the outgoing snapshot and the root
          // sky behind it stay visible; no opaque rect may cover the sky.
          .backgroundColor(Color.Transparent)
          .translate({ x: this.dragging || this.snapping ? this.dragX : this.pageX }).brightness(this.pageLight)
          .gesture(PanGesture({ direction: this.dockSwipeEnabled() ?
            PanDirection.Horizontal : PanDirection.None, distance: 10 })
            .onActionStart((event: GestureEvent) => this.onPanStart(event))
            .onActionUpdate((event: GestureEvent) => this.onPanUpdate(event))
            .onActionCancel(() => this.onPanCancel())
            .onActionEnd((event: GestureEvent) => this.onPanEnd(event)))
        if (this.dockMoreOpen && !this.dockHidden()) {
          Stack() {}
            .width('100%').height('100%')
            .ignoreLayoutSafeArea([LayoutSafeAreaType.SYSTEM], [LayoutSafeAreaEdge.TOP, LayoutSafeAreaEdge.BOTTOM])
            .backdropBlur(8).backgroundColor($r('app.color.c_dock_scrim'))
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
    // Appearance crossfade covers the content Row only; the root sky sibling
    // is never dimmed by a theme handoff.
    .opacity(this.appearanceOpacity)
    }
    .width('100%')
    .height('100%')
    .expandSafeArea([SafeAreaType.SYSTEM], [SafeAreaEdge.TOP, SafeAreaEdge.BOTTOM])
    .backgroundColor(Color.Transparent)
    .focusable(true)
    .defaultFocus(true)
    .onKeyEvent((event: KeyEvent) => this.handleKey(event))
  }

  @Builder
  floatingDock() {
    Row() {
      // Retain the same platter, menu button and shadows across routes/resizes.
      ProductDock({ route: this.route, navBarBottomVp: this.navBarBottomVp, moreOpen: $dockMoreOpen,
        dockFollowing: this.dockFollowing(), dockFollowIndex: this.dockFollowIndex() })
    }
    .width('100%')
    .justifyContent(FlexAlign.Center)
    .margin({ bottom: Space.md + this.bottomInset })
    .id('shell-floating-dock')
    .visibility(this.dockHidden() ? Visibility.Hidden : Visibility.Visible)
    .hitTestBehavior(this.dockHidden() || this.overlayOpen ? HitTestMode.None : HitTestMode.Default)
    .enabled(!this.dockHidden() && !this.overlayOpen)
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
  contentAt(route: string) {
    if (route === Nav.HISTORY) {
      HistoryPage()
    } else if (route === Nav.STYLE || route === Nav.MARKET) {
      StylePage()
    } else if (Nav.isSettings(route)) {
      SettingsPage()
    } else if (route === Nav.SELECTION) {
      SelectionPage()
    } else if (route === Nav.TRANSLATION) {
      TranslationPage()
    } else if (route === Nav.VOCAB) {
      VocabPage()
    } else if (route === Nav.CORRECTIONS) {
      CorrectionsPage()
    } else if (route === Nav.QA) {
      QaPage()
    } else if (route === Nav.CREDENTIALS) {
      CredentialsPage()
    } else if (route === Nav.LOCALASR) {
      LocalAsrPage()
    } else {
      OverviewPage()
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

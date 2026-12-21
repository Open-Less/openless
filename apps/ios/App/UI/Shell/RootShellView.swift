import Combine
import OpenLessShared
import SwiftUI
import UIKit

// MARK: - Tabs, Routes & FAB Actions

enum PrimaryTab: Int, CaseIterable, Identifiable {
  case home = 0
  case vocab = 1
  case styles = 2
  case settings = 3

  var id: Int { rawValue }

  var title: String {
    switch self {
    case .home: "概览"
    case .vocab: "词典"
    case .styles: "风格"
    case .settings: "设置"
    }
  }

  var kubaiIcon: KubaiLineName {
    switch self {
    case .home: .chart
    case .vocab: .book
    case .styles: .sparkles
    case .settings: .sliders
    }
  }

  var accessibilityIdentifier: String {
    switch self {
    case .home: "tab.home"
    case .vocab: "tab.vocab"
    case .styles: "tab.styles"
    case .settings: "tab.settings"
    }
  }

  /// SF Symbol used by the system tab bar on iPhone Duo vertical rail.
  var systemImageName: String {
    switch self {
    case .home: "chart.bar"
    case .vocab: "book"
    case .styles: "sparkles"
    case .settings: "slider.horizontal.3"
    }
  }
}

enum FABAction: String, Identifiable {
  case market
  case translation
  case history
  case addWord
  case importStyle

  var id: String { rawValue }

  var title: String {
    switch self {
    case .market: "风格市场"
    case .translation: "翻译"
    case .history: "历史"
    case .addWord: "添加新词"
    case .importStyle: "导入风格包"
    }
  }

  var kubaiIcon: KubaiLineName {
    switch self {
    case .market: .grid
    case .translation: .translate
    case .history: .clock
    case .addWord: .plus
    case .importStyle: .cloudUpload
    }
  }

  var systemImageName: String {
    switch self {
    case .market: "square.grid.2x2"
    case .translation: "character.bubble"
    case .history: "clock.arrow.circlepath"
    case .addWord: "plus.circle"
    case .importStyle: "square.and.arrow.down"
    }
  }
}

enum AppRoute: Hashable {
  case history
  case historyDetail(CoreHistoryEntry)
  case styleMarket
  case styleMarketDetail(MarketStyle)
  case styleDetail(InstalledStyle)
  case translation
  case account
  case speechSettings
  case audioEnhancement
  case keyboardSettings
  case keyboardTrial
  case keyboardInstallation
  case typingSettings
  case interfacePreferences
  case developerMode
  case help
  case releaseNotes
  case privacy
  case licenses
}

/// Optional centered long-press preview context rendered in L5 + L6 at root shell level.
struct CenterLiftPresentation: Identifiable {
  let id = UUID()
  let sourceID: String?
  let sourceFrame: CGRect?
  let cardContent: AnyView
  let actions: [CenterLiftMenuAction]

  init(
    sourceID: String? = nil,
    sourceFrame: CGRect? = nil,
    cardContent: AnyView,
    actions: [CenterLiftMenuAction]
  ) {
    self.sourceID = sourceID
    self.sourceFrame = sourceFrame
    self.cardContent = cardContent
    self.actions = actions
  }
}

struct CenterLiftMenuAction: Identifiable {
  let id = UUID()
  let title: String
  let icon: KubaiLineName
  let isDestructive: Bool
  let handler: @MainActor () -> Void

  init(
    title: String,
    icon: KubaiLineName,
    isDestructive: Bool = false,
    handler: @escaping @MainActor () -> Void
  ) {
    self.title = title
    self.icon = icon
    self.isDestructive = isDestructive
    self.handler = handler
  }
}

@MainActor
final class SettingsSearchFilterStore: ObservableObject {
  @Published var query = ""
  @Published var hideInlineTitle = false
}

@MainActor
final class SettingsSearchStore: ObservableObject {
  @Published var isOpen = false {
    didSet { syncInlineTitleVisibility() }
  }
  let filter = SettingsSearchFilterStore()
  var titleCollapsed = false {
    didSet { syncInlineTitleVisibility() }
  }

  private func syncInlineTitleVisibility() {
    let shouldHide = isOpen && titleCollapsed
    if filter.hideInlineTitle != shouldHide {
      filter.hideInlineTitle = shouldHide
    }
  }

  func close() {
    if isOpen { isOpen = false }
    if !filter.query.isEmpty { filter.query = "" }
  }
}

@MainActor
final class KeyboardVisibilityStore: ObservableObject {
  @Published var isVisible = false
}

@MainActor
final class AppRouter: ObservableObject {
  @Published var selectedTab: PrimaryTab = .home
  @Published var paths: [PrimaryTab: [AppRoute]] = [:]

  init() {
    #if DEBUG
    let args = ProcessInfo.processInfo.arguments
    if args.contains("-OLStartSettings") {
      selectedTab = .settings
    } else if args.contains("-OLStartVocab") {
      selectedTab = .vocab
    } else if args.contains("-OLStartStyles") {
      selectedTab = .styles
    }
    if args.contains("-OLStartKeyboard") {
      selectedTab = .settings
      paths[.settings] = [.keyboardSettings]
    }
    if args.contains("-OLStartSpeech") {
      selectedTab = .settings
      paths[.settings] = [.speechSettings]
    }
    #endif
  }
  @Published var fabOpen = false
  @Published var vocabSelectionMode = false
  @Published var vocabSelectedCount = 0
  @Published var stylesSelectionMode = false
  @Published var stylesSelectedCount = 0
  @Published var pendingAddWordTrigger = UUID()
  @Published var pendingImportStyleTrigger = UUID()
  @Published var centerLift: CenterLiftPresentation?
  @Published var scrollToTopTick: [PrimaryTab: Int] = [:]
  var onVocabBatchDelete: (() -> Void)?
  var onVocabBatchSync: (() -> Void)?
  var onStylesBatchDelete: (() -> Void)?
  /// Non-published route-to-zoom-source mapping so setting/clearing a zoom ID never triggers extra redraws.
  private var zoomSources: [AppRoute: String] = [:]

  var path: [AppRoute] {
    get { paths[selectedTab, default: []] }
    set { paths[selectedTab] = newValue }
  }

  func pathBinding(for tab: PrimaryTab) -> Binding<[AppRoute]> {
    Binding(
      get: { self.paths[tab, default: []] },
      set: { self.paths[tab] = $0 }
    )
  }

  func zoomSourceID(for route: AppRoute) -> String? {
    zoomSources[route]
  }

  func push(_ route: AppRoute, zoomSourceID: String? = nil) {
    fabOpen = false
    centerLift = nil
    if let zoomSourceID {
      zoomSources[route] = zoomSourceID
    } else {
      zoomSources.removeValue(forKey: route)
    }
    var current = paths[selectedTab, default: []]
    current.append(route)
    paths[selectedTab] = current
  }

  func pop() {
    var current = paths[selectedTab, default: []]
    if !current.isEmpty {
      current.removeLast()
      paths[selectedTab] = current
    }
  }

  func popToRoot() {
    paths[selectedTab] = []
  }

  func handleActiveTabRetap(_ tab: PrimaryTab) {
    if !paths[tab, default: []].isEmpty {
      paths[tab] = []
    } else {
      scrollToTopTick[tab, default: 0] &+= 1
    }
  }

  func dismissOverlays() {
    fabOpen = false
    centerLift = nil
  }
}


/// Menu content shared by the native Duo toolbar `+` and the portrait-inner bottom `+`.
private func duoPlusMenuItems(for selectedTab: PrimaryTab) -> [FABAction] {
  // Native iOS menus lay out items from the anchor upward; reverse the visual order
  // so contextual action sits at the top, then 风格市场 / 翻译 / 历史.
  var items: [FABAction] = [.history, .translation, .market]
  switch selectedTab {
  case .vocab: items.append(.addWord)
  case .styles: items.append(.importStyle)
  case .home, .settings: break
  }
  return items
}

/// Native `NavigationStack.toolbar` `+` menu for the Duo vertical rail. The system
/// owns rail placement, glass material, anchoring and menu expansion.
struct DuoRootPlusMenu: View {
  let selectedTab: PrimaryTab
  let onAction: (FABAction) -> Void

  var body: some View {
    Menu {
      ForEach(duoPlusMenuItems(for: selectedTab)) { item in
        Button {
          AppHaptics.selection()
          onAction(item)
        } label: {
          Label {
            Text(item.title)
          } icon: {
            Image(uiImage: KubaiIconRasterizer.image(for: item.kubaiIcon, size: 21, strokeWidth: 1.85))
              .renderingMode(.template)
          }
        }
        .accessibilityIdentifier("fabMenu.\(item.rawValue)")
      }
    } label: {
      Image(uiImage: KubaiIconRasterizer.image(for: .plus, size: 22, strokeWidth: 1.9))
        .renderingMode(.template)
        .accessibilityLabel("快捷入口")
        .accessibilityIdentifier("dockFAB")
    }
    .tint(AppDesign.ink)
  }
}

/// Custom glass `+` button placed next to the native bottom tab bar on Duo portrait inner.
struct DuoRailPlusButton: View {
  let selectedTab: PrimaryTab
  let onAction: (FABAction) -> Void
  let fabSize: CGFloat

  private var menuItems: [FABAction] {
    duoPlusMenuItems(for: selectedTab)
  }

  var body: some View {
    Menu {
      ForEach(menuItems) { item in
        Button {
          AppHaptics.selection()
          onAction(item)
        } label: {
          Label {
            Text(item.title)
          } icon: {
            Image(uiImage: KubaiIconRasterizer.image(for: item.kubaiIcon, size: 21, strokeWidth: 1.85))
              .renderingMode(.template)
          }
        }
        .accessibilityIdentifier("fabMenu.\(item.rawValue)")
      }
    } label: {
      KubaiLineIcon(.plus, size: 22, strokeWidth: 1.9)
        .foregroundStyle(AppDesign.ink)
        .frame(width: fabSize, height: fabSize)
        .contentShape(Circle())
        .liquidGlassCircle(interactive: true)
    }
    .accessibilityLabel("快捷入口")
    .accessibilityIdentifier("dockFAB")
  }
}

/// Scoped host observing `SettingsSearchStore` and its `filter` so opening search,
/// typing, or scrolling in Settings never re-evaluates `RootShellView` or the other 3 tabs.
private struct SettingsTopSearchOverlayHost: View {
  @ObservedObject var search: SettingsSearchStore
  @ObservedObject var filter: SettingsSearchFilterStore

  init(search: SettingsSearchStore) {
    self.search = search
    self._filter = ObservedObject(wrappedValue: search.filter)
  }

  var body: some View {
    VStack(spacing: 0) {
      SettingsTopMorphSearchBar(
        searchOpen: $search.isOpen,
        searchQuery: $filter.query
      )
      .padding(.horizontal, AppDesign.Space.page)
      Spacer(minLength: 0)
    }
  }
}

/// Scoped host observing `KeyboardVisibilityStore` so software keyboard show/hide
/// only fades the bottom dock & contextual selection bars without re-evaluating
/// `RootShellView` or the 4 `NavigationStack` tabs.
private struct RootBottomChromeHost: View {
  @ObservedObject var router: AppRouter
  @ObservedObject var keyboard: KeyboardVisibilityStore
  let indicatorNS: Namespace.ID
  let splitDetailActive: Bool
  let onFABAction: (FABAction) -> Void

  @State private var measuredFABMenuSize: CGSize = .zero
  @State private var fabOverlayMounted = false
  @State private var fabUnmountTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var isRootVisible: Bool {
    router.path.isEmpty || splitDetailActive
  }

  private var dockMounted: Bool {
    !(router.selectedTab == .vocab && router.vocabSelectionMode)
      && !(router.selectedTab == .styles && router.stylesSelectionMode)
  }

  private var fabMenuActive: Bool {
    router.fabOpen && !keyboard.isVisible
  }

  private var fabMorphAnimation: Animation {
    AppDesign.Motion.resolve(
      AppDesign.Motion.continuity(duration: fabMenuActive ? 0.40 : 0.34),
      reduceMotion: reduceMotion
    )
  }

  private var expectedFABMenuSize: CGSize {
    let hasContextual = router.selectedTab == .vocab || router.selectedTab == .styles
    let fallbackHeight: CGFloat = hasContextual ? 223 : 164
    let width = measuredFABMenuSize.width > 100 ? measuredFABMenuSize.width : 204
    let height = measuredFABMenuSize.height > 100 ? measuredFABMenuSize.height : fallbackHeight
    return CGSize(width: width, height: height)
  }

  private var vocabSelectionBarVisible: Bool {
    !keyboard.isVisible && router.selectedTab == .vocab && router.vocabSelectionMode
  }

  private var stylesSelectionBarVisible: Bool {
    !keyboard.isVisible && router.selectedTab == .styles && router.stylesSelectionMode
  }

  var body: some View {
    ZStack {
      if isRootVisible {
        rootChrome.transition(.identity)
      }
    }
    // Route changes belong to the navigation transition. A separate dock exit
    // animation can outlive a quick interactive return and leave floating chrome behind.
    .animation(nil, value: isRootVisible)
  }

  private var rootChrome: some View {
    ZStack {
      if dockMounted && !adaptiveWindow.usesNativeTabBar {
        let dockMetrics = adaptiveWindow.bottomDockMetrics()
        let fabSize: CGFloat = dockMetrics.buttonSize
        let fabGap: CGFloat = 12
        let fabBottomInset: CGFloat = 6
        let fabTrailingInset: CGFloat = dockMetrics.left
        let metaballPad: CGFloat = 28

        ZStack(alignment: .bottomTrailing) {
          Color.clear
            .allowsHitTesting(false)

          if fabOverlayMounted && !reduceMotion {
            LiquidFABMetaballLayer(
              progress: fabMenuActive ? 1 : 0,
              menuSize: expectedFABMenuSize,
              fabSize: fabSize,
              gap: fabGap,
              fillColor: colorScheme == .dark
                ? Color(red: 36 / 255, green: 36 / 255, blue: 40 / 255).opacity(0.92)
                : Color.white.opacity(0.88),
              rimColor: colorScheme == .dark
                ? Color.white.opacity(0.18)
                : Color(red: 15 / 255, green: 23 / 255, blue: 42 / 255).opacity(0.13)
            )
            .offset(x: metaballPad - fabTrailingInset, y: metaballPad - fabBottomInset)
            .animation(fabMorphAnimation, value: fabMenuActive)
          }

          OfficialLiquidDockRow(
            selectedTab: $router.selectedTab,
            fabOpen: $router.fabOpen,
            indicatorNS: indicatorNS,
            tabWidth: dockMetrics.tabWidth,
            fabSize: fabSize,
            onActiveTabRetap: { tab in
              router.handleActiveTabRetap(tab)
            }
          )
          .padding(.horizontal, fabTrailingInset)
          .padding(.bottom, fabBottomInset)
          .opacity(keyboard.isVisible ? 0 : 1)
          .offset(y: keyboard.isVisible ? 24 : 0)
          .allowsHitTesting(!keyboard.isVisible)
          .accessibilityHidden(keyboard.isVisible)
          .animation(
            AppDesign.Motion.resolve(.easeOut(duration: 0.18), reduceMotion: reduceMotion),
            value: keyboard.isVisible
          )

          if fabOverlayMounted {
            FABFlyoutMenuCard(
              selectedTab: router.selectedTab,
              isOpen: fabMenuActive,
              onAction: { action in
                withAnimation(
                  AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)
                ) {
                  router.fabOpen = false
                }
                onFABAction(action)
              }
            )
            .background {
              GeometryReader { proxy in
                Color.clear.preference(key: FABMenuSizePreferenceKey.self, value: proxy.size)
              }
            }
            .onPreferenceChange(FABMenuSizePreferenceKey.self) { size in
              if size.width > 0, size.height > 0 {
                measuredFABMenuSize = size
              }
            }
            .modifier(
              LiquidFABCardTransitionModifier(
                progress: fabMenuActive ? 1 : 0,
                reduceMotion: reduceMotion
              )
            )
            .animation(fabMorphAnimation, value: fabMenuActive)
            .padding(.trailing, fabTrailingInset)
            .padding(.bottom, fabBottomInset + fabSize + fabGap)
            .allowsHitTesting(fabMenuActive)
            .accessibilityHidden(!fabMenuActive)
          }
        }
        .ignoresSafeArea(.keyboard, edges: .bottom)
        .transition(
          reduceMotion
            ? .opacity
            : .scale(scale: 0.96, anchor: .bottom).combined(with: .opacity)
        )
        .zIndex(60)
      }

      if vocabSelectionBarVisible {
        VStack {
          Spacer()
          SelectionActionDockBar(
            selectedCount: router.vocabSelectedCount,
            emptyTitle: "选择词条",
            morphNamespace: indicatorNS,
            morphID: "rootBottomCapsule",
            onSync: { router.onVocabBatchSync?() },
            onDelete: { router.onVocabBatchDelete?() }
          )
        }
        .transition(.opacity)
        .zIndex(62)
      }

      if stylesSelectionBarVisible {
        VStack {
          Spacer()
          SelectionActionDockBar(
            selectedCount: router.stylesSelectedCount,
            emptyTitle: "选择风格",
            morphNamespace: indicatorNS,
            morphID: "rootBottomCapsule",
            onSync: nil,
            onDelete: { router.onStylesBatchDelete?() }
          )
        }
        .transition(.opacity)
        .zIndex(62)
      }
    }
    .onChange(of: fabMenuActive) { active in
      fabUnmountTask?.cancel()
      fabUnmountTask = nil
      if active {
        fabOverlayMounted = true
      } else if fabOverlayMounted {
        let delayMs: UInt64 = reduceMotion ? 160 : 350
        fabUnmountTask = Task { @MainActor in
          try? await Task.sleep(for: .milliseconds(delayMs))
          guard !Task.isCancelled, !fabMenuActive else { return }
          fabOverlayMounted = false
        }
      }
    }
    .onDisappear {
      fabUnmountTask?.cancel()
      fabUnmountTask = nil
      fabOverlayMounted = false
    }
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.40), reduceMotion: reduceMotion),
      value: dockMounted
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.40), reduceMotion: reduceMotion),
      value: vocabSelectionBarVisible
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.40), reduceMotion: reduceMotion),
      value: stylesSelectionBarVisible
    )
  }
}

// MARK: - Root 8-Layer Spatial Shell (L1 -> L7)

struct RootShellView: View {
  @ObservedObject var controller: AppController
  let dialogAPI: DialogAPI
  @StateObject private var router = AppRouter()
  @StateObject private var settingsSearch = SettingsSearchStore()
  @StateObject private var keyboardVisibility = KeyboardVisibilityStore()

  @State private var rootSafeAreaTop: CGFloat = 0
  @StateObject private var adaptiveModel = AdaptiveWindowModel()
  @State private var nativeTabBarFrame: CGRect?
  @State private var wordSheetRecessionProgress: CGFloat = 0
  @State private var wordSheetRecessionInteractive = false
  @State private var centerLiftRecessionProgress: CGFloat = 0
  @State private var centerLiftRecessionInteractive = false
  @State private var tabTransitionDirection: CGFloat = 1
  @State private var lastSelectedTab: PrimaryTab = .home
  @Namespace private var dockIndicatorNS
  @Namespace private var zoomNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  private var isRootVisible: Bool {
    router.path.isEmpty || settingsSplitActive
  }

  private var settingsSplitActive: Bool {
    guard router.selectedTab == .settings, let route = router.paths[.settings]?.last,
          route.isSettingsDetailRoute else { return false }
    return adaptiveModel.geometry.settingsSplitRects(detailMinimumWidth: route.settingsSplitMinimumDetailWidth) != nil
  }

  /// On a vertically divided window a settings detail that cannot sit beside the catalog
  /// falls back to a single page inside the larger continuous pane instead of crossing the seam.
  private var settingsPaneDetailActive: Bool {
    guard router.selectedTab == .settings, let route = router.paths[.settings]?.last,
          route.isSettingsDetailRoute else { return false }
    return settingsSplitActive || adaptiveModel.geometry.verticalPanes != nil
  }

  private var settingsSearchOverlayVisible: Bool {
    isRootVisible && router.selectedTab == .settings && !adaptiveWindow.prefersInlineTitleHeader
  }

  private var dockMounted: Bool {
    isRootVisible
      && !(router.selectedTab == .vocab && router.vocabSelectionMode)
      && !(router.selectedTab == .styles && router.stylesSelectionMode)
  }

  private var fabScrimActive: Bool {
    router.fabOpen && dockMounted
  }

  private var rootScrimActive: Bool {
    fabScrimActive || router.centerLift != nil
  }

  var body: some View {
    ZStack {
      // L1: Persistent shared root canvas covering full viewport + safe areas (54pt top / 34pt bottom)
      PersistentAppBackground()

      // L2 + L3: 4 Independent Per-Tab NavigationStacks (native iOS 26 large-title collapse + preserved scroll)
      rootPagesContainer
        .environment(\.rootSafeAreaTop, rootSafeAreaTop)
        .backgroundRecession(
          progress: max(wordSheetRecessionProgress, centerLiftRecessionProgress),
          interactive: wordSheetRecessionInteractive || centerLiftRecessionInteractive
        )

      // L4: Settings Top-Bar Leftward-Expanding Liquid Glass Search Overlay
      // Mounted above `NavigationStack`'s `UINavigationBar` so touches are never intercepted,
      // aligned 1:1 with the 44pt nav bar row, with smooth push/pop entry & exit transitions.
      ZStack {
        if settingsSearchOverlayVisible {
          SettingsTopSearchOverlayHost(search: settingsSearch)
            .transition(
              reduceMotion
                ? .opacity
                : .opacity.combined(with: .scale(scale: 0.90, anchor: .topTrailing))
            )
        }
      }
      .animation(
        AppDesign.Motion.resolve(.easeOut(duration: 0.20), reduceMotion: reduceMotion),
        value: settingsSearchOverlayVisible
      )
      .zIndex(40)

      // L5: Conditional backdrop scrim covering top status bar & bottom safe area.
      // When `centerLift` is active, `.backgroundRecession` already provides scale(0.95) + blur(4pt),
      // so we use a clean dim scrim without stacking a second full-viewport `.ultraThinMaterial` blur pass.
      if rootScrimActive {
        ZStack {
          if router.centerLift == nil {
            Rectangle()
              .fill(.ultraThinMaterial)
              .opacity(colorScheme == .dark ? 0.68 : 0.78)
          }
          Color.black.opacity(
            router.centerLift != nil
              ? Double(centerLiftRecessionProgress) * (colorScheme == .dark ? 0.52 : 0.30)
              : (colorScheme == .dark ? 0.24 : 0.06)
          )
          .animation(
            centerLiftRecessionInteractive
              ? nil
              : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion),
            value: centerLiftRecessionProgress
          )
        }
        .ignoresSafeArea(.all)
        .allowsHitTesting(false)
        .accessibilityHidden(true)
        .transition(.opacity)
        .zIndex(50)

        Color.clear
          .ignoresSafeArea(.all)
          .contentShape(Rectangle())
          .onTapGesture {
            if router.centerLift != nil {
              NotificationCenter.default.post(name: .openLessDismissCenterLift, object: nil)
            } else {
              withAnimation(
                AppDesign.Motion.resolve(AppDesign.Motion.fabMetaballClose, reduceMotion: reduceMotion)
              ) {
                router.dismissOverlays()
              }
            }
          }
          .zIndex(51)
      }

      // L4 + L6: Scoped Bottom Chrome Host (4-Tab Liquid Dock + `+` FAB Menu + Vocab/Styles Selection Bars)
      RootBottomChromeHost(
        router: router,
        keyboard: keyboardVisibility,
        indicatorNS: dockIndicatorNS,
        splitDetailActive: settingsSplitActive,
        onFABAction: { action in
          handleFABAction(action)
        }
      )
      .zIndex(60)


      // L6: Centered Long-Press Card Lift Presentation (Styles — lifts from real source CGRect + drag dismiss)
      if let presentation = router.centerLift {
        RootCenterLiftView(
          presentation: presentation,
          onRecessionChanged: { progress, interactive in
            centerLiftRecessionInteractive = interactive
            centerLiftRecessionProgress = progress
          }
        ) {
          centerLiftRecessionInteractive = false
          centerLiftRecessionProgress = 0
          withAnimation(AppDesign.Motion.resolveExit(reduceMotion: reduceMotion)) {
            router.centerLift = nil
          }
        }
        .id(presentation.id)
        .zIndex(65)
      }
    }
    .modifier(HingePresenceModifier {
      adaptiveModel.markFoldableDevice()
    })
    .overlay {
      GeometryReader { proxy in
        let geometry = adaptiveModel.geometry
        let windowSize = proxy.size
        let fabSize: CGFloat = usesSystemVerticalBar ? 54 : 60
        ZStack(alignment: .topLeading) {
          Color.clear
            .allowsHitTesting(false)
          if usesNativeTabBar, !usesSystemVerticalBar, dockMounted, !keyboardVisibility.isVisible {
            let center: CGPoint = {
              if usesSystemVerticalBar {
                if let bar = nativeTabBarFrame, bar.width < bar.height, bar.height < windowSize.height - 40 {
                  return CGPoint(x: bar.midX, y: bar.minY - 8 - fabSize / 2)
                }
                let edge = geometry.sideRailEdge
                let railWidth = max(edge == .leading ? geometry.safeAreaInsets.leading : geometry.safeAreaInsets.trailing, 1)
                let x = edge == .leading ? railWidth / 2 : windowSize.width - railWidth / 2
                let y = windowSize.height - max(geometry.safeAreaInsets.bottom, 34) - 216 - 8 - fabSize / 2
                return CGPoint(x: x, y: y)
              }
              if let bar = nativeTabBarFrame {
                let x = min(bar.maxX + 8 + fabSize / 2, windowSize.width - geometry.pageMargin - fabSize / 2)
                return CGPoint(x: max(geometry.pageMargin + fabSize / 2, x), y: bar.midY)
              }
              let x = windowSize.width - geometry.pageMargin - fabSize / 2
              let y = windowSize.height - max(geometry.safeAreaInsets.bottom, 16) - 16 - fabSize / 2
              return CGPoint(x: x, y: y)
            }()
            DuoRailPlusButton(
              selectedTab: router.selectedTab,
              onAction: { action in handleFABAction(action) },
              fabSize: fabSize
            )
            .position(x: center.x, y: center.y)
          }
        }
        .frame(width: proxy.size.width, height: proxy.size.height, alignment: .topLeading)
      }
      .ignoresSafeArea()
    }
    .environment(\.rootSafeAreaTop, rootSafeAreaTop)
    .environment(\.adaptiveWindow, adaptiveModel.geometry)
    .background {
      AdaptiveTraitObserver(
        onChange: { traits in
          adaptiveModel.updateTraits(edge: traits.edge, safeAreaInsets: traits.safeAreaInsets)
        },
        onFoldable: {
          adaptiveModel.markFoldableDevice()
        }
      )
      .allowsHitTesting(false)
      .accessibilityHidden(true)
      .background {
        TabBarFrameObserver { frame in
          guard frame != nativeTabBarFrame else { return }
          nativeTabBarFrame = frame
          adaptiveLogger.notice("nativeTabBar frame=\(String(describing: frame), privacy: .public)")
        }
        .allowsHitTesting(false)
        .accessibilityHidden(true)
      }
    }
    .dialogAPIHost(dialogAPI)
    .onReceive(dialogAPI.$wordSheetRecessionProgress.removeDuplicates()) { progress in
      wordSheetRecessionProgress = progress
      wordSheetRecessionInteractive = dialogAPI.wordSheetRecessionInteractive
    }
    .onChange(of: router.centerLift?.id) { id in
      centerLiftRecessionInteractive = false
      centerLiftRecessionProgress = id != nil ? 1.0 : 0.0
    }
    .background {
      GeometryReader { proxy in
        let snapshot = proxy.adaptiveSnapshot()
        Color.clear
          .onAppear { applyAdaptiveSnapshot(snapshot) }
          .onChange(of: snapshot) { next in applyAdaptiveSnapshot(next) }
      }
      .ignoresSafeArea()
    }
    .onChange(of: router.selectedTab) { nextTab in
      let dir: CGFloat = nextTab.rawValue >= lastSelectedTab.rawValue ? 1 : -1
      lastSelectedTab = nextTab
      tabTransitionDirection = dir
      if router.fabOpen {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.fabMetaballClose, reduceMotion: reduceMotion)) {
          router.fabOpen = false
        }
      }
      if router.selectedTab != .vocab {
        router.vocabSelectionMode = false
        router.vocabSelectedCount = 0
      }
      if router.selectedTab != .styles {
        router.stylesSelectionMode = false
        router.stylesSelectedCount = 0
      }
      if router.selectedTab != .settings && settingsSearch.isOpen {
        withAnimation(AppDesign.Motion.resolveExit(reduceMotion: reduceMotion)) {
          settingsSearch.close()
        }
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
      if !keyboardVisibility.isVisible {
        keyboardVisibility.isVisible = true
      }
      if router.fabOpen {
        router.fabOpen = false
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
      if keyboardVisibility.isVisible {
        keyboardVisibility.isVisible = false
      }
    }
    .task {
      await controller.bootstrap()
    }
  }

  private func applyAdaptiveSnapshot(_ snapshot: AdaptiveGeometrySnapshot) {
    rootSafeAreaTop = snapshot.safeAreaInsets.top
    adaptiveModel.updateSnapshot(snapshot)
  }

  private var adaptiveWindow: AdaptiveWindowGeometry {
    adaptiveModel.geometry
  }

  private var usesSystemVerticalBar: Bool {
    adaptiveModel.geometry.usesSideRail
  }

  private var usesNativeTabBar: Bool {
    adaptiveModel.geometry.usesNativeTabBar
  }

  // MARK: - L2 Native TabView Hosting 4 Independent NavigationStacks
  // Native `TabView` isolates status-bar `scrollsToTop`, VoiceOver focus, and lazy lifecycle
  // while `.toolbar(.hidden, for: .tabBar)` keeps our custom Liquid Glass 4-tab + `+` FAB dock.

  private var rootPagesContainer: some View {
    TabView(selection: $router.selectedTab) {
      tabNavigationStack(for: .home) {
        HomeScreen(
          controller: controller,
          router: router,
          scrollToTopTick: router.scrollToTopTick[.home] ?? 0,
          zoomNS: zoomNS
        )
        .modifier(TabContentEntranceModifier(isActive: router.selectedTab == .home, direction: tabTransitionDirection))
      }

      tabNavigationStack(for: .vocab) {
        VocabularyScreen(
          content: controller.content,
          router: router,
          dialogAPI: dialogAPI
        )
        .modifier(TabContentEntranceModifier(isActive: router.selectedTab == .vocab, direction: tabTransitionDirection))
      }

      tabNavigationStack(for: .styles) {
        StylesScreen(
          content: controller.content,
          providers: controller.providers,
          router: router,
          dialogAPI: dialogAPI,
          zoomNS: zoomNS
        )
        .modifier(TabContentEntranceModifier(isActive: router.selectedTab == .styles, direction: tabTransitionDirection))
      }

      tabNavigationStack(for: .settings) {
        SettingsScreen(
          controller: controller,
          voice: controller.voice,
          providers: controller.providers,
          account: controller.account,
          router: router,
          scrollToTopTick: router.scrollToTopTick[.settings] ?? 0,
          zoomNS: zoomNS,
          search: settingsSearch,
          dialogAPI: dialogAPI
        )
        .modifier(TabContentEntranceModifier(isActive: router.selectedTab == .settings, direction: tabTransitionDirection))
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func navigationPathBinding(for tab: PrimaryTab) -> Binding<[AppRoute]> {
    Binding(
      get: {
        if tab == .settings, settingsPaneDetailActive {
          return []
        }
        return router.paths[tab, default: []]
      },
      set: { router.paths[tab] = $0 }
    )
  }

  @ViewBuilder
  private func tabNavigationStack<Root: View>(
    for tab: PrimaryTab,
    @ViewBuilder root: () -> Root
  ) -> some View {
    NavigationStack(path: navigationPathBinding(for: tab)) {
      root()
        .navigationDestination(for: AppRoute.self) { route in
          destinationView(for: route)
        }
        .toolbar {
          if usesSystemVerticalBar, router.path.isEmpty {
            ToolbarItem(placement: .bottomBar) {
              DuoRootPlusMenu(selectedTab: router.selectedTab) { action in
                handleFABAction(action)
              }
            }
          }
        }
        .toolbar(usesNativeTabBar ? .visible : .hidden, for: .tabBar)
    }
    .tint(AppDesign.accentColor(for: appAccentColor))
    .toolbar(usesNativeTabBar ? .visible : .hidden, for: .tabBar)
    .tabItem {
      Label {
        Text(tab.title)
      } icon: {
        Image(uiImage: KubaiIconRasterizer.image(for: tab.kubaiIcon, size: 24, strokeWidth: 1.85))
          .renderingMode(.template)
      }
    }
    .tag(tab)
  }

  // MARK: - Route Destinations

  @ViewBuilder
  private func destinationView(for route: AppRoute) -> some View {
    AppRouteView(
      route: route,
      controller: controller,
      router: router,
      dialogAPI: dialogAPI,
      zoomNS: zoomNS
    )
  }

  private func handleFABAction(_ action: FABAction) {
    switch action {
    case .market:
      router.push(.styleMarket)
    case .translation:
      router.push(.translation)
    case .history:
      router.push(.history)
    case .addWord:
      router.pendingAddWordTrigger = UUID()
    case .importStyle:
      router.pendingImportStyleTrigger = UUID()
    }
  }
}

// MARK: - L4 Official iOS 26 Floating Liquid Glass Dock Row: Interactive Sliding 4-Tab Bar + Independent `+` / `×`

private struct OfficialLiquidDockRow: View {
  @Binding var selectedTab: PrimaryTab
  @Binding var fabOpen: Bool
  let indicatorNS: Namespace.ID
  let tabWidth: CGFloat
  let fabSize: CGFloat
  let onActiveTabRetap: (PrimaryTab) -> Void

  @State private var tabPulse: [PrimaryTab: Int] = [:]
  @State private var isScrubbing = false
  @State private var scrubCenterX: CGFloat = 0
  @State private var scrubStretchX: CGFloat = 0
  @State private var leadingEdgeIndex: CGFloat = 0
  @State private var trailingEdgeIndex: CGFloat = 0
  @State private var lastDragX: CGFloat? = nil
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor

  private let dockHeight: CGFloat = 62
  private let innerPadding: CGFloat = 4

  var body: some View {
    // Keep the 4-tab capsule and the circular `+` button in separate glass scopes (no horizontal fusion),
    // while `+` retains its dedicated vertical sticky metaball pull-up with `FABFlyoutMenuCard`.
    HStack(spacing: 8) {
      slidingTabCapsule

      // Right Same-Row Independent Circular `+` / `×` Liquid Glass Button (60×60pt)
      Button {
        AppHaptics.impact(.light)
        withAnimation(
          AppDesign.Motion.resolve(
            AppDesign.Motion.continuity(duration: fabOpen ? 0.34 : 0.40),
            reduceMotion: reduceMotion
          )
        ) {
          fabOpen.toggle()
        }
      } label: {
        KubaiLineIcon(.plus, size: 22, strokeWidth: 1.9)
          .foregroundStyle(AppDesign.ink)
          .rotationEffect(.degrees(fabOpen ? 45 : 0))
          .animation(
            AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion),
            value: fabOpen
          )
          .frame(width: fabSize, height: fabSize)
          .contentShape(Circle())
          .liquidGlassCircle(interactive: true)
      }
      .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.93))
      .accessibilityLabel(fabOpen ? "关闭快捷菜单" : "快捷入口")
      .accessibilityIdentifier("dockFAB")
    }
  }

  /// Official iOS 26 floating 4-tab Liquid Glass bar (`62pt` height) with continuous finger-drag
  /// sliding Liquid Glass magnifying lens and per-tab haptics + Kubai SVG vector animations.
  private var slidingTabCapsule: some View {
    let tabCount = PrimaryTab.allCases.count
    let accent = AppDesign.accentColor(for: appAccentColor)

    return GeometryReader { proxy in
      let trackWidth = max(1, proxy.size.width - innerPadding * 2)
      let slotWidth = trackWidth / CGFloat(tabCount)
      let baseLensHeight = dockHeight - innerPadding * 2

      ZStack(alignment: .leading) {
        // Shared Morphing Active Pill: leading edge moves first, trailing edge follows,
        // stretching mid-flight with ~15% vertical compression and restoring on settle.
        MorphingDockLensView(
          leadingIndex: leadingEdgeIndex,
          trailingIndex: trailingEdgeIndex,
          slotWidth: slotWidth,
          innerPadding: innerPadding,
          dockHeight: dockHeight,
          baseHeight: baseLensHeight,
          isScrubbing: isScrubbing,
          scrubCenterX: scrubCenterX,
          scrubStretchX: scrubStretchX,
          colorScheme: colorScheme,
          reduceMotion: reduceMotion
        )
        .animation(
          isScrubbing
            ? .interactiveSpring(response: 0.14, dampingFraction: 0.86)
            : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.28), reduceMotion: reduceMotion),
          value: isScrubbing
        )
        .allowsHitTesting(false)

        HStack(spacing: 0) {
          ForEach(PrimaryTab.allCases) { tab in
            let isSelected = selectedTab == tab
            Button {
              selectTab(tab)
            } label: {
              VStack(spacing: 2.5) {
                KubaiLineIcon(
                  tab.kubaiIcon,
                  size: 22,
                  strokeWidth: isSelected ? 2.05 : 1.85,
                  pulseTrigger: tabPulse[tab] ?? 0,
                  isActive: isSelected,
                  twoToneAccent: isSelected && tab == .home
                )
                .foregroundStyle(isSelected ? accent : AppDesign.ink)
                StableWeightLabel(
                  tab.title,
                  font: .system(size: 10.5, weight: .medium),
                  activeFont: .system(size: 10.5, weight: .semibold),
                  isActive: isSelected
                )
                .foregroundStyle(isSelected ? accent : AppDesign.ink)
              }
              .frame(maxWidth: .infinity)
              .frame(height: baseLensHeight)
              .scaleEffect(isScrubbing && isSelected && !reduceMotion ? 1.05 : 1.0)
              .animation(
                AppDesign.Motion.resolve(.spring(response: 0.22, dampingFraction: 0.78), reduceMotion: reduceMotion),
                value: isScrubbing && isSelected
              )
              .contentShape(Capsule())
            }
            .buttonStyle(.plain)
            .accessibilityLabel(tab.title)
            .accessibilityAddTraits(isSelected ? [.isSelected] : [])
            .accessibilityIdentifier(tab.accessibilityIdentifier)
          }
        }
        .padding(innerPadding)
      }
      .coordinateSpace(name: "officialDockTrack")
      .simultaneousGesture(
        DragGesture(minimumDistance: 6, coordinateSpace: .named("officialDockTrack"))
          .onChanged { value in
            let minCenter = innerPadding + slotWidth * 0.5
            let maxCenter = proxy.size.width - innerPadding - slotWidth * 0.5
            let rawX = value.location.x
            // Soft rubber-band resistance beyond left/right pill boundaries (native iOS 26 feel)
            let clampedCenter: CGFloat
            if rawX < minCenter {
              clampedCenter = minCenter - (minCenter - rawX) * 0.14
            } else if rawX > maxCenter {
              clampedCenter = maxCenter + (rawX - maxCenter) * 0.14
            } else {
              clampedCenter = rawX
            }

            if !isScrubbing {
              isScrubbing = true
              if fabOpen {
                withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.fabMetaballClose, reduceMotion: reduceMotion)) {
                  fabOpen = false
                }
              }
            }
            let delta = abs(rawX - (lastDragX ?? rawX))
            lastDragX = rawX
            scrubStretchX = min(0.08, delta * 0.0045)
            scrubCenterX = clampedCenter

            let relativeX = max(0, min(trackWidth - 0.01, rawX - innerPadding))
            let hoveredIndex = max(0, min(tabCount - 1, Int(floor(relativeX / slotWidth))))
            if let hoveredTab = PrimaryTab(rawValue: hoveredIndex), hoveredTab != selectedTab {
              selectTab(hoveredTab)
            }
          }
          .onEnded { _ in
            lastDragX = nil
            scrubStretchX = 0
            let target = CGFloat(selectedTab.rawValue)
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion)) {
              leadingEdgeIndex = target
              trailingEdgeIndex = target
              isScrubbing = false
            }
          }
      )
    }
    .frame(width: tabWidth, height: dockHeight)
    .liquidGlassCapsule(interactive: false)
    .matchedGeometryIfMotion(id: "rootBottomCapsule", in: indicatorNS, reduceMotion: reduceMotion)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("primaryDockCapsule")
    .onAppear {
      let current = CGFloat(selectedTab.rawValue)
      leadingEdgeIndex = current
      trailingEdgeIndex = current
    }
    .onChange(of: selectedTab) { next in
      let target = CGFloat(next.rawValue)
      if abs(leadingEdgeIndex - target) > 0.001 || abs(trailingEdgeIndex - target) > 0.001 {
        animateCapsuleEdges(to: target)
      }
    }
  }

  private func animateCapsuleEdges(to target: CGFloat) {
    if reduceMotion || isScrubbing {
      let anim: Animation = reduceMotion
        ? AppDesign.Motion.reduceMotionFade
        : .interactiveSpring(response: 0.16, dampingFraction: 0.86)
      withAnimation(anim) {
        leadingEdgeIndex = target
        trailingEdgeIndex = target
      }
      return
    }
    let currentMid = (leadingEdgeIndex + trailingEdgeIndex) * 0.5
    let movingRight = target >= currentMid
    if movingRight {
      withAnimation(AppDesign.Motion.tabCapsuleLead) {
        trailingEdgeIndex = target
      }
      withAnimation(AppDesign.Motion.tabCapsuleTrail) {
        leadingEdgeIndex = target
      }
    } else {
      withAnimation(AppDesign.Motion.tabCapsuleLead) {
        leadingEdgeIndex = target
      }
      withAnimation(AppDesign.Motion.tabCapsuleTrail) {
        trailingEdgeIndex = target
      }
    }
  }

  private func selectTab(_ tab: PrimaryTab) {
    if selectedTab == tab {
      if fabOpen {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
          fabOpen = false
        }
      }
      onActiveTabRetap(tab)
      return
    }
    tabPulse[tab, default: 0] += 1
    AppHaptics.selection()
    let target = CGFloat(tab.rawValue)
    animateCapsuleEdges(to: target)
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.tabCapsuleTrail, reduceMotion: reduceMotion)) {
      fabOpen = false
      selectedTab = tab
    }
  }
}

/// Animatable shared tab-bar capsule that interpolates leading & trailing edges independently,
/// stretching mid-flight with ~15% height compression and zero sibling layout reflow.
private struct MorphingDockLensView: View, Animatable {
  nonisolated var leadingIndex: CGFloat
  nonisolated var trailingIndex: CGFloat
  let slotWidth: CGFloat
  let innerPadding: CGFloat
  let dockHeight: CGFloat
  let baseHeight: CGFloat
  let isScrubbing: Bool
  let scrubCenterX: CGFloat
  let scrubStretchX: CGFloat
  let colorScheme: ColorScheme
  let reduceMotion: Bool

  nonisolated var animatableData: AnimatablePair<CGFloat, CGFloat> {
    get { AnimatablePair(leadingIndex, trailingIndex) }
    set {
      leadingIndex = newValue.first
      trailingIndex = newValue.second
    }
  }

  var body: some View {
    let lifted = isScrubbing && !reduceMotion
    let minIdx = min(leadingIndex, trailingIndex)
    let maxIdx = max(leadingIndex, trailingIndex)
    let span = max(0, maxIdx - minIdx)
    let stretchRatio = (reduceMotion || lifted) ? 0 : min(1.0, span / 0.85)

    let morphLeft = innerPadding + minIdx * slotWidth
    let morphRight = innerPadding + (maxIdx + 1) * slotWidth
    let capsuleWidth = lifted
      ? slotWidth * (1.07 + scrubStretchX)
      : max(slotWidth, morphRight - morphLeft)
    let capsuleHeight = lifted
      ? baseHeight * 1.09
      : baseHeight * (1.0 - 0.15 * stretchRatio)
    let centerX = lifted ? scrubCenterX : (morphLeft + morphRight) * 0.5

    let restingFill = colorScheme == .dark
      ? Color.white.opacity(0.16)
      : Color(red: 120 / 255, green: 120 / 255, blue: 128 / 255).opacity(0.14)

    Group {
      if #available(iOS 26.0, *), lifted {
        Capsule()
          .fill(colorScheme == .dark ? Color.white.opacity(0.12) : Color.white.opacity(0.30))
          .glassEffect(.regular.interactive(), in: Capsule())
      } else {
        Capsule()
          .fill(lifted ? (colorScheme == .dark ? Color.white.opacity(0.22) : Color.white.opacity(0.68)) : restingFill)
          .overlay {
            if lifted {
              Capsule()
                .strokeBorder(
                  LinearGradient(
                    colors: colorScheme == .dark
                      ? [Color.white.opacity(0.32), Color.white.opacity(0.08)]
                      : [Color.white.opacity(0.95), Color.white.opacity(0.35)],
                    startPoint: .top,
                    endPoint: .bottom
                  ),
                  lineWidth: 0.85
                )
            }
          }
      }
    }
    .frame(width: capsuleWidth, height: capsuleHeight)
    .position(x: centerX, y: dockHeight * 0.5)
    .shadow(
      color: lifted
        ? (colorScheme == .dark ? Color.black.opacity(0.36) : Color.black.opacity(0.12))
        : .clear,
      radius: lifted ? 10 : 0,
      x: 0,
      y: lifted ? 3 : 0
    )
  }
}

// MARK: - L6 Physical Metal GPU Liquid Metaball Sticky Pull-Up Layer (`FAB-01`)

private struct FABMenuSizePreferenceKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGSize = .zero
  nonisolated static func reduce(value: inout CGSize, nextValue: () -> CGSize) {
    let next = nextValue()
    if next.width > 0, next.height > 0 {
      value = next
    }
  }
}

/// Real GPU metaball bridge matching `mobile-ui-wireframe.html` (`feGaussianBlur` + `feColorMatrix`):
/// a 56×56 droplet begins inside `+`, stretches a physical liquid neck as it pulls upward, snaps cleanly,
/// and dissolves seamlessly as the crisp native `.liquidGlassFloatingPanel` takes over.
private struct LiquidFABMetaballLayer: View, Animatable {
  nonisolated var progress: CGFloat
  let menuSize: CGSize
  let fabSize: CGFloat
  let gap: CGFloat
  let fillColor: Color
  let rimColor: Color

  nonisolated var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  private let pad: CGFloat = 28

  var body: some View {
    let clamped = min(max(progress, 0), 1)
    let overshoot = max(0, progress - 1)
    let canvasWidth = menuSize.width + pad * 2
    let canvasHeight = menuSize.height + gap + fabSize + pad * 2

    // Full visibility through pull-up, sticky neck stretch & snap-off; dissolves cleanly once glass card settles.
    let opacity: Double = {
      if clamped <= 0.015 { return 0 }
      if clamped < 0.08 { return Double((clamped - 0.015) / 0.065) }
      if clamped <= 0.64 { return 1.0 }
      if clamped < 0.88 { return Double(1.0 - (clamped - 0.64) / 0.24) }
      return 0
    }()

    Canvas { context, size in
      guard opacity > 0.001 else { return }

      // Bottom-right 56×56 anchor circle aligned 1:1 with the `+` button
      let anchorX = size.width - pad - fabSize
      let anchorY = size.height - pad - fabSize
      let anchorRect = CGRect(x: anchorX, y: anchorY, width: fabSize, height: fabSize)

      // Rising flyer droplet: exits `+` smoothly so liquid neck stretches between t=0.15..0.55 and snaps cleanly.
      let riseT = 1.0 - pow(1.0 - clamped, 3.2)
      let expandT = min(1.0, max(0.0, (clamped - 0.05) / 0.78))
      let smoothExpand = expandT * expandT * (3.0 - 2.0 * expandT)

      let flyerW = fabSize + (menuSize.width - fabSize) * smoothExpand
      let flyerH = fabSize + (menuSize.height - fabSize) * smoothExpand
      let totalRise = fabSize + gap
      let flyerBottom = anchorRect.maxY - totalRise * riseT - overshoot * 8
      let flyerX = anchorRect.maxX - flyerW
      let flyerY = flyerBottom - flyerH
      let flyerRect = CGRect(x: flyerX, y: flyerY, width: flyerW, height: flyerH)

      let anchorPath = Path(roundedRect: anchorRect, cornerRadius: fabSize * 0.5, style: .continuous)
      let flyerPath = Path(roundedRect: flyerRect, cornerRadius: 28, style: .continuous)

      // Continuous hairline rim contour around the coalesced metaball silhouette
      var rimContext = context
      rimContext.addFilter(.alphaThreshold(min: 0.46, color: rimColor))
      rimContext.addFilter(.blur(radius: 10))
      rimContext.drawLayer { ctx in
        ctx.fill(anchorPath, with: .color(.white))
        ctx.fill(flyerPath, with: .color(.white))
      }

      // Primary liquid body (`alphaThreshold` + `blur` Metal filter stack)
      var bodyContext = context
      bodyContext.addFilter(.alphaThreshold(min: 0.52, color: fillColor))
      bodyContext.addFilter(.blur(radius: 10))
      bodyContext.drawLayer { ctx in
        ctx.fill(anchorPath, with: .color(.white))
        ctx.fill(flyerPath, with: .color(.white))
      }
    }
    .frame(width: canvasWidth, height: canvasHeight)
    .opacity(opacity)
    .allowsHitTesting(false)
    .accessibilityHidden(true)
  }
}

/// Synchronizes the opaque flyout menu card unfolding from the `+` button's bottom-trailing corner
/// so panel geometry expands cleanly without overshoot or mid-flight double-border flicker.
private struct LiquidFABCardTransitionModifier: ViewModifier, Animatable {
  nonisolated var progress: CGFloat
  let reduceMotion: Bool

  nonisolated var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    let clamped = min(max(progress, 0), 1)

    if reduceMotion {
      content
        .opacity(Double(clamped))
    } else {
      let glassRaw = min(1.0, max(0.0, (clamped - 0.14) / 0.34))
      let glassOpacity = glassRaw * glassRaw * (3.0 - 2.0 * glassRaw)
      let scaleX = 0.36 + 0.64 * clamped
      let scaleY = 0.28 + 0.72 * clamped
      let yOffset = (1.0 - clamped) * 18

      content
        .scaleEffect(x: scaleX, y: scaleY, anchor: .bottomTrailing)
        .offset(y: yOffset)
        .opacity(Double(glassOpacity))
    }
  }
}

// MARK: - L6 Right-Aligned Opaque Flyout Menu Directly Above `+` / `×` (25ms Stagger + Slide Highlight)

private struct FABFlyoutMenuCard: View {
  let selectedTab: PrimaryTab
  let isOpen: Bool
  let onAction: (FABAction) -> Void

  @State private var displayTab: PrimaryTab = .home
  @State private var rowsVisible = false
  @State private var itemPulses: [FABAction: Int] = [:]
  @State private var hoveredIndex: Int? = nil
  @State private var waveTask: Task<Void, Never>?
  @State private var tabSyncTask: Task<Void, Never>?
  @Namespace private var highlightNS
  @AccessibilityFocusState private var focusedMenuIndex: Int?
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor

  private var contextualAction: FABAction? {
    switch displayTab {
    case .vocab: .addWord
    case .styles: .importStyle
    case .home, .settings: nil
    }
  }

  private var menuItems: [FABAction] {
    var items: [FABAction] = []
    if let ctx = contextualAction { items.append(ctx) }
    items.append(contentsOf: [.market, .translation, .history])
    return items
  }

  var body: some View {
    let accent = AppDesign.accentColor(for: appAccentColor)
    VStack(alignment: .leading, spacing: 2) {
      ForEach(Array(menuItems.enumerated()), id: \.element.id) { index, item in
        let isContextual = index == 0 && contextualAction != nil
        let isHovered = hoveredIndex == index
        if index == 1 && contextualAction != nil {
          Rectangle()
            .fill(AppDesign.separator.opacity(0.65))
            .frame(height: 0.5)
            .padding(.horizontal, 12)
            .padding(.vertical, 3)
        }
        Button {
          AppHaptics.selection()
          onAction(item)
        } label: {
          HStack(spacing: 12) {
            KubaiLineIcon(
              item.kubaiIcon,
              size: 21,
              strokeWidth: 1.85,
              pulseTrigger: itemPulses[item] ?? 0
            )
            .foregroundStyle(isContextual ? accent : AppDesign.ink)

            Text(item.title)
              .font(.system(size: 16, weight: isContextual ? .semibold : .medium))
              .foregroundStyle(isContextual ? accent : AppDesign.ink)
              .lineLimit(1)

            Spacer(minLength: 4)
          }
          .padding(.horizontal, 14)
          .frame(minHeight: 48)
          .background {
            if isHovered {
              RoundedRectangle(cornerRadius: 18, style: .continuous)
                .fill(
                  isContextual
                    ? accent.opacity(colorScheme == .dark ? 0.22 : 0.12)
                    : (colorScheme == .dark ? Color.white.opacity(0.14) : Color.black.opacity(0.07))
                )
                .matchedGeometryIfMotion(id: "fabMenuHighlight", in: highlightNS, reduceMotion: reduceMotion)
            }
          }
          .contentShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.96, highlightCornerRadius: 20))
        .accessibilityFocused($focusedMenuIndex, equals: index)
        .opacity(rowsVisible || reduceMotion ? 1 : 0)
        .offset(y: rowsVisible || reduceMotion ? 0 : 6)
        .animation(
          reduceMotion
            ? AppDesign.Motion.reduceMotionFade
            : (rowsVisible
              ? .easeOut(duration: 0.18).delay(0.18 + Double(index) * AppDesign.Motion.menuStaggerStep)
              : .easeOut(duration: 0.10)),
          value: rowsVisible
        )
        .accessibilityIdentifier("fabMenu.\(item.rawValue)")
      }
    }
    .padding(8)
    .frame(width: 204)
    // Strictly opaque panel surface so underlying text never bleeds through during or after expansion.
    .background(
      RoundedRectangle(cornerRadius: 28, style: .continuous)
        .fill(AppDesign.surface)
    )
    .overlay(
      RoundedRectangle(cornerRadius: 28, style: .continuous)
        .strokeBorder(AppDesign.cardBorder, lineWidth: 0.75)
    )
    .shadow(
      color: Color.black.opacity(colorScheme == .dark ? 0.42 : 0.14),
      radius: 20,
      x: 0,
      y: 8
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
      value: hoveredIndex
    )
    .simultaneousGesture(
      DragGesture(minimumDistance: 4)
        .onChanged { value in
          guard isOpen else { return }
          let rowPitch: CGFloat = 50.0
          let localY = value.location.y - 8
          let idx = Int(floor(localY / rowPitch))
          let validIdx: Int? = (idx >= 0 && idx < menuItems.count && value.location.x >= 0 && value.location.x <= 204) ? idx : nil
          if validIdx != hoveredIndex {
            if validIdx != nil { AppHaptics.selection() }
            hoveredIndex = validIdx
          }
        }
        .onEnded { _ in
          if let chosen = hoveredIndex, chosen < menuItems.count {
            let item = menuItems[chosen]
            hoveredIndex = nil
            AppHaptics.selection()
            onAction(item)
          } else {
            hoveredIndex = nil
          }
        }
    )
    .onChange(of: isOpen) { opened in
      tabSyncTask?.cancel()
      tabSyncTask = nil
      if opened {
        displayTab = selectedTab
        focusedMenuIndex = 0
      } else {
        hoveredIndex = nil
        let targetTab = selectedTab
        tabSyncTask = Task { @MainActor in
          try? await Task.sleep(for: .milliseconds(reduceMotion ? 0 : 320))
          guard !Task.isCancelled, !isOpen else { return }
          displayTab = targetTab
        }
      }
      handleOpenStateChange(opened)
    }
    .onChange(of: selectedTab) { nextTab in
      if !isOpen && tabSyncTask == nil {
        displayTab = nextTab
      }
    }
    .onAppear {
      displayTab = selectedTab
      if isOpen {
        handleOpenStateChange(true)
        focusedMenuIndex = 0
      }
    }
    .onDisappear {
      waveTask?.cancel()
      tabSyncTask?.cancel()
      hoveredIndex = nil
    }
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("fabFlyoutMenu")
  }

  private func handleOpenStateChange(_ opened: Bool) {
    waveTask?.cancel()
    guard opened else {
      rowsVisible = false
      return
    }
    rowsVisible = true
    guard !reduceMotion else { return }
    let snapshot = menuItems
    waveTask = Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(95))
      for (index, item) in snapshot.enumerated() {
        if index > 0 {
          try? await Task.sleep(for: .milliseconds(45))
        }
        guard !Task.isCancelled else { return }
        itemPulses[item, default: 0] += 1
      }
    }
  }
}

// MARK: - Lightweight Per-Tab Content Entrance (Zero Full-TabView Offscreen Compositing)

private struct TabContentEntranceModifier: ViewModifier {
  let isActive: Bool
  let direction: CGFloat

  @State private var offsetX: CGFloat = 0
  @State private var contentOpacity: Double = 1
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  func body(content: Content) -> some View {
    content
      .offset(x: reduceMotion ? 0 : offsetX)
      .opacity(contentOpacity)
      .onChange(of: isActive) { active in
        guard active else { return }
        if reduceMotion {
          offsetX = 0
          contentOpacity = 0.0
          withAnimation(AppDesign.Motion.reduceMotionFade) {
            contentOpacity = 1
          }
        } else {
          offsetX = direction * 24
          contentOpacity = 0.0
          withAnimation(AppDesign.Motion.continuity(duration: 0.42)) {
            offsetX = 0
          }
          withAnimation(.easeOut(duration: 0.22).delay(0.08)) {
            contentOpacity = 1
          }
        }
      }
  }
}

private extension Notification.Name {
  static let openLessDismissCenterLift = Notification.Name("openLessDismissCenterLift")
}

// MARK: - L6 Centered Long-Press Card Lift View (Source-Frame Morph + 1:1 Drag Dismiss + 25ms Stagger & Slide Highlight)

private struct RootCenterLiftView: View {
  let presentation: CenterLiftPresentation
  let onRecessionChanged: (CGFloat, Bool) -> Void
  let onDismiss: () -> Void

  @State private var lifted = false
  @State private var menuVisible = false
  @State private var dismissing = false
  @State private var dragOffset: CGSize = .zero
  @State private var isDraggingCard = false
  @State private var hoveredActionIndex: Int? = nil
  @State private var dismissTask: Task<Void, Never>?
  @State private var dismissGeneration = 0
  @Namespace private var menuHighlightNS
  @AccessibilityFocusState private var focusedActionIndex: Int?
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var dragDistance: CGFloat {
    hypot(dragOffset.width, dragOffset.height)
  }

  private var dragDismissProgress: CGFloat {
    min(1.0, dragDistance / 200.0)
  }

  var body: some View {
    GeometryReader { proxy in
      let globalFrame = proxy.frame(in: .global)
      let targetCenterY = globalFrame.midY - 64
      let sourceOffsetY: CGFloat = {
        guard !reduceMotion, let src = presentation.sourceFrame else { return 0 }
        let clampedSourceY = min(max(src.midY, globalFrame.minY + 90), globalFrame.maxY - 90)
        return clampedSourceY - targetCenterY
      }()
      let hasSource = !reduceMotion && presentation.sourceFrame != nil
      let cardScale: CGFloat = {
        if reduceMotion { return 1.0 }
        if !lifted { return hasSource ? 1.0 : 0.86 }
        return 1.02 - 0.20 * dragDismissProgress // smoothly scales toward 0.82 during drag
      }()
      let cardOffsetX: CGFloat = (!lifted || reduceMotion) ? 0 : dragOffset.width
      let cardOffsetY: CGFloat = {
        if reduceMotion { return 0 }
        if !lifted { return sourceOffsetY }
        return dragOffset.height
      }()
      let menuDragFade = max(0.0, 1.0 - Double(dragDismissProgress) * 3.0)

      VStack(spacing: 16) {
        presentation.cardContent
          .shadow(
            color: Color.black.opacity(lifted ? 0.24 * (1 - Double(dragDismissProgress) * 0.6) : 0.04),
            radius: lifted ? 24 : 6,
            x: 0,
            y: lifted ? 10 : 2
          )
          .scaleEffect(cardScale)
          .offset(x: cardOffsetX, y: cardOffsetY)
          .opacity(hasSource ? 1.0 : (lifted ? 1 : 0))
          .animation(
            isDraggingCard
              ? nil
              : (lifted
                ? AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.46), reduceMotion: reduceMotion)
                : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion)),
            value: lifted
          )
          .animation(
            isDraggingCard
              ? nil
              : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.32), reduceMotion: reduceMotion),
            value: dragOffset
          )
          .gesture(
            DragGesture(minimumDistance: 6)
              .onChanged { value in
                // Interrupt in-flight dismiss immediately from current frame.
                if dismissing || !lifted {
                  dismissGeneration += 1
                  dismissTask?.cancel()
                  dismissTask = nil
                  dismissing = false
                  lifted = true
                  menuVisible = true
                }
                isDraggingCard = true
                dragOffset = value.translation
                onRecessionChanged(max(0, 1.0 - dragDismissProgress), true)
              }
              .onEnded { value in
                isDraggingCard = false
                let dist = hypot(value.translation.width, value.translation.height)
                let predictedDist = hypot(value.predictedEndTranslation.width, value.predictedEndTranslation.height)
                if dist > 72 || predictedDist > 140 {
                  dismissCleanly()
                } else {
                  withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.32), reduceMotion: reduceMotion)) {
                    dragOffset = .zero
                  }
                  onRecessionChanged(1.0, false)
                }
              }
          )

        VStack(spacing: 2) {
          ForEach(Array(presentation.actions.enumerated()), id: \.element.id) { idx, action in
            let isHovered = hoveredActionIndex == idx
            if idx > 0 {
              Rectangle()
                .fill(AppDesign.separator.opacity(0.45))
                .frame(height: 0.5)
                .padding(.horizontal, 14)
            }
            Button {
              AppHaptics.selection()
              dismissCleanly(immediate: true) {
                action.handler()
              }
            } label: {
              HStack(spacing: 12) {
                Text(action.title)
                  .font(.callout.weight(.medium))
                Spacer()
                KubaiLineIcon(action.icon, size: 19, strokeWidth: 1.85)
              }
              .foregroundStyle(action.isDestructive ? AppDesign.danger : AppDesign.ink)
              .padding(.horizontal, 14)
              .frame(minHeight: 46)
              .background {
                if isHovered {
                  RoundedRectangle(cornerRadius: 18, style: .continuous)
                    .fill(
                      action.isDestructive
                        ? AppDesign.danger.opacity(colorScheme == .dark ? 0.22 : 0.12)
                        : (colorScheme == .dark ? Color.white.opacity(0.14) : Color.black.opacity(0.07))
                    )
                    .matchedGeometryIfMotion(id: "centerLiftHighlight", in: menuHighlightNS, reduceMotion: reduceMotion)
                }
              }
              .contentShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
            }
            .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.96, highlightCornerRadius: 20))
            .accessibilityFocused($focusedActionIndex, equals: idx)
            .opacity(menuVisible || reduceMotion ? 1 : 0)
            .offset(y: menuVisible || reduceMotion ? 0 : 6)
            .animation(
              menuVisible
                ? (reduceMotion
                  ? AppDesign.Motion.reduceMotionFade
                  : .easeOut(duration: 0.18).delay(0.18 + Double(idx) * AppDesign.Motion.menuStaggerStep))
                : .easeOut(duration: 0.10),
              value: menuVisible
            )
          }
        }
        .padding(8)
        .frame(width: 244)
        // Strictly opaque panel surface so underlying cards never bleed through.
        .background(
          RoundedRectangle(cornerRadius: 26, style: .continuous)
            .fill(AppDesign.surface)
        )
        .overlay(
          RoundedRectangle(cornerRadius: 26, style: .continuous)
            .strokeBorder(AppDesign.cardBorder, lineWidth: 0.75)
        )
        .shadow(
          color: Color.black.opacity(colorScheme == .dark ? 0.42 : 0.14),
          radius: 20,
          x: 0,
          y: 8
        )
        .scaleEffect(x: menuVisible || reduceMotion ? 1 : 0.90, y: menuVisible || reduceMotion ? 1 : 0.72, anchor: .top)
        .offset(y: menuVisible || reduceMotion ? 0 : -10)
        .opacity(menuVisible ? menuDragFade : 0)
        .animation(
          menuVisible
            ? AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.38), reduceMotion: reduceMotion)
            : AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.24), reduceMotion: reduceMotion),
          value: menuVisible
        )
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.inScreenReorder, reduceMotion: reduceMotion),
          value: hoveredActionIndex
        )
        .simultaneousGesture(
          DragGesture(minimumDistance: 4)
            .onChanged { value in
              let rowPitch: CGFloat = 48.5
              let localY = value.location.y - 8
              let idx = Int(floor(localY / rowPitch))
              let validIdx: Int? = (idx >= 0 && idx < presentation.actions.count && value.location.x >= 0 && value.location.x <= 244) ? idx : nil
              if validIdx != hoveredActionIndex {
                if validIdx != nil { AppHaptics.selection() }
                hoveredActionIndex = validIdx
              }
            }
            .onEnded { _ in
              if let chosen = hoveredActionIndex, chosen < presentation.actions.count {
                let action = presentation.actions[chosen]
                hoveredActionIndex = nil
                AppHaptics.selection()
                dismissCleanly(immediate: true) {
                  action.handler()
                }
              } else {
                hoveredActionIndex = nil
              }
            }
        )
      }
      .padding(.horizontal, AppDesign.Space.page)
      .position(x: proxy.size.width * 0.5, y: proxy.size.height * 0.5)
    }
    .accessibilityAddTraits(.isModal)
    .accessibilityAction(.escape) {
      dismissCleanly()
    }
    .onReceive(NotificationCenter.default.publisher(for: .openLessDismissCenterLift)) { _ in
      dismissCleanly()
    }
    .onAppear {
      lifted = true
      menuVisible = true
      onRecessionChanged(1.0, false)
      focusedActionIndex = 0
    }
    .onDisappear {
      dismissTask?.cancel()
      onRecessionChanged(0, false)
    }
  }

  private func dismissCleanly(immediate: Bool = false, after: (@MainActor () -> Void)? = nil) {
    guard !dismissing else { return }
    dismissing = true
    dismissGeneration += 1
    let gen = dismissGeneration
    dismissTask?.cancel()
    isDraggingCard = false
    hoveredActionIndex = nil
    onRecessionChanged(0, false)
    if immediate || reduceMotion || presentation.sourceFrame == nil {
      onDismiss()
      after?()
      return
    }
    menuVisible = false
    withAnimation(AppDesign.Motion.continuity(duration: 0.34)) {
      dragOffset = .zero
      lifted = false
    }
    dismissTask = Task { @MainActor in
      try? await Task.sleep(for: .milliseconds(320))
      guard !Task.isCancelled, dismissGeneration == gen else { return }
      onDismiss()
      after?()
    }
  }
}

// MARK: - Contextual 3-Part Selection Dock Bar (Preset 2e: Surface First, Buttons Lag 30ms)

struct SelectionActionDockBar: View {
  let selectedCount: Int
  var emptyTitle: String = "选择词条"
  var morphNamespace: Namespace.ID? = nil
  var morphID: String? = nil
  var onSync: (() -> Void)? = nil
  let onDelete: () -> Void

  @State private var appeared = false
  @State private var buttonsVisible = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    HStack(spacing: 10) {
      if let onSync {
        Button {
          AppHaptics.selection()
          onSync()
        } label: {
          KubaiLineIcon(.share, size: 18, strokeWidth: 1.95)
            .foregroundStyle(selectedCount > 0 ? AppDesign.ink : AppDesign.inkTertiary)
            .frame(width: 52, height: 48)
            .contentShape(Circle())
            .liquidGlassCircle(interactive: selectedCount > 0)
        }
        .buttonStyle(LiquidGlassPressButtonStyle())
        .disabled(selectedCount == 0)
        .opacity(buttonsVisible || reduceMotion ? 1 : 0)
        .offset(x: buttonsVisible || reduceMotion ? 0 : -10)
        .accessibilityLabel("同步至键盘")
      }

      centerStatusCapsule

      Button {
        AppHaptics.impact(.medium)
        onDelete()
      } label: {
        KubaiLineIcon(.trash, size: 18, strokeWidth: 1.95)
          .foregroundStyle(.white)
          .frame(width: 52, height: 48)
          .contentShape(Capsule())
          .liquidGlassProminent(
            tint: selectedCount > 0 ? AppDesign.danger : AppDesign.inkTertiary,
            shape: Capsule(),
            interactive: selectedCount > 0
          )
      }
      .buttonStyle(LiquidGlassPressButtonStyle())
      .disabled(selectedCount == 0)
      .opacity(buttonsVisible || reduceMotion ? 1 : 0)
      .offset(x: buttonsVisible || reduceMotion ? 0 : 10)
      .accessibilityLabel("删除")
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 8)
    .opacity(appeared ? 1 : 0)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion), value: appeared)
    .animation(
      reduceMotion
        ? AppDesign.Motion.reduceMotionFade
        : AppDesign.Motion.continuity(duration: 0.28).delay(0.16),
      value: buttonsVisible
    )
    .onAppear {
      appeared = true
      buttonsVisible = true
    }
  }

  @ViewBuilder
  private var centerStatusCapsule: some View {
    let base = Text(selectedCount > 0 ? "已选 \(selectedCount) 项" : emptyTitle)
      .font(.subheadline.weight(.semibold).monospacedDigit())
      .foregroundStyle(AppDesign.ink)
      .contentTransition(reduceMotion ? .identity : .numericText())
      .animation(reduceMotion ? nil : .snappy(duration: 0.22), value: selectedCount)
      .frame(maxWidth: .infinity)
      .frame(height: 48)
      .liquidGlassCapsule(interactive: false)

    if let morphNamespace, let morphID, !reduceMotion {
      base.matchedGeometryEffect(id: morphID, in: morphNamespace)
    } else {
      base
    }
  }
}

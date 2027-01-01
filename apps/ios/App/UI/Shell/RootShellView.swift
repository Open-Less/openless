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

  /// SF Symbol fallback metadata for accessibility / native chrome.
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
  var onStylesBatchDelete: (() -> Void)?
  /// Non-published route-to-zoom-source mapping so setting/clearing a zoom ID never triggers extra redraws.
  private var zoomSources: [AppRoute: String] = [:]

  var path: [AppRoute] {
    get { paths[selectedTab, default: []] }
    set { paths[selectedTab] = newValue }
  }

  /// Details displayed inside the settings pane stay behind a pushed page.
  var settingsDetailPath: [AppRoute] {
    Array(paths[.settings, default: []].prefix(while: { $0.isSettingsDetailRoute }))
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

// MARK: - L4 + L6 Independent Liquid Glass `+` Button & All-Glass Flyout Menu + Selection Bars

private struct FABMenuSizePreferenceKey: PreferenceKey {
  nonisolated(unsafe) static var defaultValue: CGSize = .zero
  nonisolated static func reduce(value: inout CGSize, nextValue: () -> CGSize) {
    let next = nextValue()
    if next.width > 0, next.height > 0 {
      value = next
    }
  }
}

/// Hosts the independent circular Liquid Glass `+` (`+ → ×` 45° rotation), its all-Liquid-Glass
/// contextual flyout menu (`GlassEffectContainer` + `.liquidGlassFloatingPanel`), and the
/// contextual Vocabulary/Styles batch selection bars. Anchors strictly from live native `UITabBar`
/// geometry: `8pt` above the vertical tab capsule on Duo rail (`.trailing` / `.leading` mirrored)
/// and `8pt` from the horizontal tab capsule on straight iPhone / Duo inner portrait.
private struct RootFloatingChromeHost: View {
  @ObservedObject var router: AppRouter
  @ObservedObject var keyboard: KeyboardVisibilityStore
  let nativeTabBar: NativeTabBarObservation
  let indicatorNS: Namespace.ID
  let splitDetailActive: Bool
  let onFABAction: (FABAction) -> Void

  @State private var measuredMenuSize: CGSize = .zero
  @Namespace private var plusGlassNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var isRootVisible: Bool {
    router.path.isEmpty || splitDetailActive
  }

  private var isKeyboardDocked: Bool {
    keyboard.isVisible || adaptiveWindow.isDockedKeyboardVisible
  }

  private var vocabSelectionBarVisible: Bool {
    isRootVisible && !isKeyboardDocked && router.selectedTab == .vocab && router.vocabSelectionMode
  }

  private var stylesSelectionBarVisible: Bool {
    isRootVisible && !isKeyboardDocked && router.selectedTab == .styles && router.stylesSelectionMode
  }

  private var isSelectionModeActive: Bool {
    (router.selectedTab == .vocab && router.vocabSelectionMode)
      || (router.selectedTab == .styles && router.stylesSelectionMode)
  }

  private var plusVisible: Bool {
    isRootVisible && !isSelectionModeActive && !isKeyboardDocked && !nativeTabBar.isHidden
  }

  private var fabMenuActive: Bool {
    plusVisible && router.fabOpen
  }

  private var usesRail: Bool {
    resolvedRailEdge != nil
  }

  private var resolvedRailEdge: AdaptiveSideRailEdge? {
    guard !isKeyboardDocked, !nativeTabBar.isHidden else { return nil }
    if let frame = nativeTabBar.frame, adaptiveWindow.windowSize.width > 0 {
      guard nativeTabBar.isVertical else { return nil }
      return frame.midX < adaptiveWindow.windowSize.width * 0.5 ? .leading : .trailing
    }
    return adaptiveWindow.activeSideRailEdge
  }

  private var fabSize: CGFloat {
    if usesRail {
      return nativeTabBar.isMinimized ? 44 : 54
    }
    if nativeTabBar.isMinimized || (adaptiveWindow.usableWidth > 0 && adaptiveWindow.usableWidth < 252) {
      return 44
    }
    return 60
  }

  var body: some View {
    ZStack {
      if plusVisible {
        GeometryReader { proxy in
          let windowSize = proxy.size
          let layout = solveLayout(windowSize: windowSize)

          LiquidGlassGroup(spacing: 12) {
            ZStack(alignment: .topLeading) {
              Color.clear
                .allowsHitTesting(false)

              if fabMenuActive {
                FABFlyoutMenuCard(
                  selectedTab: router.selectedTab,
                  isOpen: fabMenuActive,
                  maxWidth: layout.menuWidth,
                  onAction: { action in
                    withAnimation(
                      AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)
                    ) {
                      router.fabOpen = false
                    }
                    onFABAction(action)
                  }
                )
                .background {
                  GeometryReader { menuProxy in
                    Color.clear.preference(key: FABMenuSizePreferenceKey.self, value: menuProxy.size)
                  }
                }
                .onPreferenceChange(FABMenuSizePreferenceKey.self) { size in
                  if size.width > 0, size.height > 0 {
                    measuredMenuSize = size
                  }
                }
                .liquidGlassID("rootPlus.menu", in: plusGlassNS)
                .position(x: layout.menuCenter.x, y: layout.menuCenter.y)
                .transition(
                  reduceMotion
                    ? .opacity
                    : .scale(scale: 0.78, anchor: layout.scaleAnchor).combined(with: .opacity)
                )
                .zIndex(61)
              }

              plusButton
                .liquidGlassID("rootPlus.button", in: plusGlassNS)
                .position(x: layout.plusCenter.x, y: layout.plusCenter.y)
                .zIndex(62)
            }
          }
          .frame(width: windowSize.width, height: windowSize.height, alignment: .topLeading)
          .animation(
            AppDesign.Motion.resolve(
              fabMenuActive ? AppDesign.Motion.menuOpen : AppDesign.Motion.menuClose,
              reduceMotion: reduceMotion
            ),
            value: fabMenuActive
          )
          .animation(
            AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion),
            value: nativeTabBar
          )
        }
        .ignoresSafeArea()
        .onEscapeKey(isEnabled: fabMenuActive) {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
            router.fabOpen = false
          }
        }
        .transition(.opacity)
      }

      if vocabSelectionBarVisible {
        VStack {
          Spacer()
          AdaptiveBottomSearchContainer {
            SelectionActionDockBar(
              selectedCount: router.vocabSelectedCount,
              emptyTitle: "选择词条",
              morphNamespace: indicatorNS,
              morphID: "rootSelectionCapsule",
              onDelete: { router.onVocabBatchDelete?() }
            )
          }
        }
        .transition(.opacity)
        .zIndex(63)
      }

      if stylesSelectionBarVisible {
        VStack {
          Spacer()
          AdaptiveBottomSearchContainer {
            SelectionActionDockBar(
              selectedCount: router.stylesSelectedCount,
              emptyTitle: "选择风格",
              morphNamespace: indicatorNS,
              morphID: "rootSelectionCapsule",
              onDelete: { router.onStylesBatchDelete?() }
            )
          }
        }
        .transition(.opacity)
        .zIndex(63)
      }
    }
    // Route changes belong to the navigation transition so `+` never lingers on pushed pages.
    .animation(nil, value: isRootVisible)
    .animation(
      AppDesign.Motion.resolve(.easeOut(duration: 0.18), reduceMotion: reduceMotion),
      value: isKeyboardDocked
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion),
      value: vocabSelectionBarVisible
    )
    .animation(
      AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.34), reduceMotion: reduceMotion),
      value: stylesSelectionBarVisible
    )
  }

  private var plusButton: some View {
    let iconSize: CGFloat = fabSize <= 46 ? 19 : 22
    return Button {
      AppHaptics.impact(.light)
      withAnimation(
        AppDesign.Motion.resolve(
          router.fabOpen ? AppDesign.Motion.menuClose : AppDesign.Motion.menuOpen,
          reduceMotion: reduceMotion
        )
      ) {
        router.fabOpen.toggle()
      }
    } label: {
      KubaiLineIcon(.plus, size: iconSize, strokeWidth: 2.0)
        .foregroundStyle(AppDesign.ink)
        .rotationEffect(.degrees(router.fabOpen ? 45 : 0))
        .animation(
          AppDesign.Motion.resolve(AppDesign.Motion.fabGlyphRotate, reduceMotion: reduceMotion),
          value: router.fabOpen
        )
        .frame(width: fabSize, height: fabSize)
        .contentShape(Circle())
        .liquidGlassCircle(interactive: true)
    }
    .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.92))
    .accessibilityLabel(router.fabOpen ? "关闭快捷菜单" : "快捷入口")
    .accessibilityIdentifier("dockFAB")
  }

  private struct PlusLayout {
    let plusCenter: CGPoint
    let menuCenter: CGPoint
    let menuWidth: CGFloat
    let scaleAnchor: UnitPoint
  }

  private func solveLayout(windowSize: CGSize) -> PlusLayout {
    let safeTop = max(adaptiveWindow.topOcclusionClearance, adaptiveWindow.safeAreaInsets.top)
    let safeBottom = adaptiveWindow.safeAreaInsets.bottom
    let topFloor = safeTop + 56 + fabSize / 2
    let hasContextual = router.selectedTab == .vocab || router.selectedTab == .styles
    let itemCount = hasContextual ? 4 : 3
    let estimatedMenuHeight = measuredMenuSize.height > 80
      ? measuredMenuSize.height
      : CGFloat(itemCount * 50 + (hasContextual ? 7 : 0) + 16)

    if let edge = resolvedRailEdge {
      // Duo vertical rail (`.trailing` on cover/landscape/split-right, `.leading` mirrored on split-left):
      // `+` sits on the same vertical axis, bottom edge exactly 8pt above the 4-tab capsule top edge.
      let plusCenter: CGPoint = {
        if let bar = nativeTabBar.frame,
           (bar.height > bar.width || nativeTabBar.isMinimized),
           bar.height < windowSize.height - 40
        {
          let y = max(topFloor, bar.minY - 8 - fabSize / 2)
          return CGPoint(x: bar.midX, y: y)
        }
        let railWidth = max(adaptiveWindow.sideRailInsetWidth, 66)
        let x = edge == .leading ? railWidth / 2 : windowSize.width - railWidth / 2
        let estTabHeight: CGFloat = nativeTabBar.isMinimized ? 48 : 216
        let y = max(topFloor, windowSize.height - max(safeBottom, 24) - estTabHeight - 8 - fabSize / 2)
        return CGPoint(x: x, y: y)
      }()

      // Constrain expanded glass menu strictly inside the rail-adjacent continuous pane (zero crease crossing).
      let rawPane = adaptiveWindow.railAdjacentPane
      let pane: CGRect = (rawPane.width > 120 && rawPane.height > 120)
        ? rawPane
        : CGRect(x: 0, y: safeTop, width: windowSize.width, height: max(1, windowSize.height - safeTop))
      let menuWidth = min(208, max(164, pane.width - 24))
      let minMenuBottom = max(pane.minY, safeTop) + 12 + estimatedMenuHeight
      let maxMenuBottom = max(minMenuBottom, min(pane.maxY, windowSize.height - max(safeBottom, 12)) - 12)
      let desiredBottom = plusCenter.y + fabSize / 2
      let menuBottom = min(max(desiredBottom, minMenuBottom), maxMenuBottom)
      let menuY = menuBottom - estimatedMenuHeight / 2

      if edge == .leading {
        let railOuterEdge = max(plusCenter.x + fabSize / 2, pane.minX)
        let leftEdge = max(railOuterEdge + 10, pane.minX + 10)
        let clampedX = min(pane.maxX - 12 - menuWidth / 2, leftEdge + menuWidth / 2)
        return PlusLayout(
          plusCenter: plusCenter,
          menuCenter: CGPoint(x: max(pane.minX + 12 + menuWidth / 2, clampedX), y: menuY),
          menuWidth: menuWidth,
          scaleAnchor: .bottomLeading
        )
      } else {
        let railInnerEdge = min(plusCenter.x - fabSize / 2, pane.maxX)
        let rightEdge = min(railInnerEdge - 10, pane.maxX - 10)
        let clampedX = max(pane.minX + 12 + menuWidth / 2, rightEdge - menuWidth / 2)
        return PlusLayout(
          plusCenter: plusCenter,
          menuCenter: CGPoint(x: min(pane.maxX - 12 - menuWidth / 2, clampedX), y: menuY),
          menuWidth: menuWidth,
          scaleAnchor: .bottomTrailing
        )
      }
    }

    // Horizontal bottom bar (`.unspecified`: straight iPhone, Duo inner portrait, Tabletop, iPad):
    // Prefer 8pt trailing of the floating Liquid Glass tab capsule on the same horizontal midline;
    // on narrow screens where the native `UITabBar` spans full width, sit cleanly 8pt above its trailing end.
    let margin = adaptiveWindow.pageMargin
    let maxCenterX = windowSize.width - margin - fabSize / 2
    let plusCenter: CGPoint = {
      if let bar = nativeTabBar.frame, !nativeTabBar.isVertical {
        let trailingCandidateX = bar.maxX + 8 + fabSize / 2
        if trailingCandidateX <= maxCenterX + 4 {
          return CGPoint(
            x: max(margin + fabSize / 2, min(trailingCandidateX, maxCenterX)),
            y: bar.midY
          )
        }
        return CGPoint(
          x: maxCenterX,
          y: max(topFloor, bar.minY - 8 - fabSize / 2)
        )
      }
      let fallbackY = windowSize.height - max(safeBottom, 16) - 62 - 8 - fabSize / 2
      return CGPoint(x: maxCenterX, y: max(topFloor, fallbackY))
    }()

    let rawPane = adaptiveWindow.continuousPane(containing: plusCenter)
    let pane: CGRect = (rawPane.width > 120 && rawPane.height > 120)
      ? rawPane
      : CGRect(x: 0, y: safeTop, width: windowSize.width, height: max(1, windowSize.height - safeTop))
    let menuWidth = min(208, max(164, pane.width - 24))
    let desiredRight = min(plusCenter.x + fabSize / 2, pane.maxX - 12)
    let menuX = max(pane.minX + 12 + menuWidth / 2, desiredRight - menuWidth / 2)
    let minMenuY = max(pane.minY, safeTop) + 12 + estimatedMenuHeight / 2
    let desiredMenuY = plusCenter.y - fabSize / 2 - 12 - estimatedMenuHeight / 2
    let menuY = max(minMenuY, desiredMenuY)

    return PlusLayout(
      plusCenter: plusCenter,
      menuCenter: CGPoint(x: menuX, y: menuY),
      menuWidth: menuWidth,
      scaleAnchor: .bottomTrailing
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
  @State private var nativeTabBar = NativeTabBarObservation()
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

  private var settingsPanePath: [AppRoute] {
    let prefix = router.settingsDetailPath
    guard let detail = prefix.last else { return [] }
    let panes = adaptiveWindow.settingsSplitRects(detailMinimumWidth: detail.settingsSplitMinimumDetailWidth)
    return panes != nil || adaptiveWindow.verticalPanes != nil ? prefix : []
  }

  private var settingsSearchOverlayVisible: Bool {
    isRootVisible && router.selectedTab == .settings && !adaptiveWindow.prefersInlineTitleHeader
  }

  private var isSelectionModeActive: Bool {
    (router.selectedTab == .vocab && router.vocabSelectionMode)
      || (router.selectedTab == .styles && router.stylesSelectionMode)
  }

  private var shouldHideHorizontalTabBarForSelection: Bool {
    !adaptiveWindow.usesSideRail && isSelectionModeActive
  }

  private var fabScrimActive: Bool {
    router.fabOpen
      && isRootVisible
      && !isSelectionModeActive
      && !keyboardVisibility.isVisible
      && !adaptiveWindow.isDockedKeyboardVisible
  }

  private var rootScrimActive: Bool {
    fabScrimActive || router.centerLift != nil
  }

  private var tabSelectionBinding: Binding<PrimaryTab> {
    Binding(
      get: { router.selectedTab },
      set: { nextTab in
        if nextTab == router.selectedTab {
          if router.fabOpen {
            withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
              router.fabOpen = false
            }
          }
          router.handleActiveTabRetap(nextTab)
        } else {
          AppHaptics.selection()
          router.fabOpen = false
          router.selectedTab = nextTab
        }
      }
    )
  }

  var body: some View {
    ZStack {
      // L1: Persistent shared root canvas covering full viewport + safe areas + vertical rail edges
      PersistentAppBackground()

      // L2 + L3: Native 4-Tab Liquid Glass TabView Hosting 4 Independent NavigationStacks
      rootPagesContainer
        .environment(\.rootSafeAreaTop, rootSafeAreaTop)
        .backgroundRecession(
          progress: max(wordSheetRecessionProgress, centerLiftRecessionProgress),
          interactive: wordSheetRecessionInteractive || centerLiftRecessionInteractive
        )

      // L4: Settings Top-Bar Leftward-Expanding Liquid Glass Search Overlay (straight iPhone portrait)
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

      // L5: Single root-level soft dim scrim covering all panes & safe areas
      if rootScrimActive {
        ZStack {
          if router.centerLift == nil {
            Rectangle()
              .fill(.ultraThinMaterial)
              .opacity(colorScheme == .dark ? 0.56 : 0.64)
          }
          Color.black.opacity(
            router.centerLift != nil
              ? Double(centerLiftRecessionProgress) * (colorScheme == .dark ? 0.52 : 0.30)
              : (colorScheme == .dark ? 0.24 : 0.08)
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
                AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)
              ) {
                router.dismissOverlays()
              }
            }
          }
          .zIndex(51)
      }

      // L4 + L6: Independent Liquid Glass `+` (`+ → ×` 45°), All-Glass Flyout Menu & Selection Bars
      RootFloatingChromeHost(
        router: router,
        keyboard: keyboardVisibility,
        nativeTabBar: nativeTabBar,
        indicatorNS: dockIndicatorNS,
        splitDetailActive: settingsSplitActive,
        onFABAction: { action in
          handleFABAction(action)
        }
      )
      .zIndex(60)

      // L6: Centered Long-Press Card Lift Presentation (Styles — division-safe + Liquid Glass menu)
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
    .modifier(SwiftUIVerticalBarEdgeModifier { edge in
      adaptiveModel.updateSwiftUIVerticalEdge(edge)
    })
    .environment(\.rootSafeAreaTop, rootSafeAreaTop)
    .environment(\.adaptiveWindow, adaptiveModel.geometry)
    .background {
      AdaptiveTraitObserver(
        onChange: { traits in
          adaptiveModel.updateTraits(edge: traits.edge, safeAreaInsets: traits.safeAreaInsets)
        },
        onKeyboardHeightChange: { height in
          adaptiveModel.updateKeyboardHeight(height)
          let visible = height > 20
          if keyboardVisibility.isVisible != visible {
            keyboardVisibility.isVisible = visible
          }
          if visible && router.fabOpen {
            router.fabOpen = false
          }
        }
      )
      .ignoresSafeArea()
      .allowsHitTesting(false)
      .accessibilityHidden(true)
      .background {
        TabBarFrameObserver(
          tabAccessibilityIdentifiers: PrimaryTab.allCases.map(\.accessibilityIdentifier)
        ) { observation in
          guard observation != nativeTabBar else { return }
          nativeTabBar = observation
          adaptiveLogger.notice("nativeTabBar frame=\(String(describing: observation.frame), privacy: .public) vertical=\(observation.isVertical) minimized=\(observation.isMinimized) hidden=\(observation.isHidden)")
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
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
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
    .onChange(of: router.vocabSelectionMode) { active in
      if active && router.fabOpen {
        router.fabOpen = false
      }
    }
    .onChange(of: router.stylesSelectionMode) { active in
      if active && router.fabOpen {
        router.fabOpen = false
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
      if keyboardVisibility.isVisible && !adaptiveModel.geometry.isDockedKeyboardVisible {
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

  // MARK: - L2 Native Liquid Glass TabView Hosting 4 Independent NavigationStacks

  private var rootPagesContainer: some View {
    TabView(selection: tabSelectionBinding) {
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
    .modifier(NativeDuoTabBarBehaviorModifier())
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  private func navigationPathBinding(for tab: PrimaryTab) -> Binding<[AppRoute]> {
    guard tab == .settings else { return router.pathBinding(for: tab) }
    return Binding(
      get: { Array(router.paths[.settings, default: []].dropFirst(settingsPanePath.count)) },
      set: { router.paths[.settings] = settingsPanePath + $0 }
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
        .toolbar(shouldHideHorizontalTabBarForSelection ? .hidden : .visible, for: .tabBar)
    }
    .tint(AppDesign.accentColor(for: appAccentColor))
    .tabItem {
      Label {
        Text(tab.title)
      } icon: {
        Image(uiImage: KubaiIconRasterizer.image(for: tab.kubaiIcon, size: 22, strokeWidth: 1.85))
          .renderingMode(.template)
      }
      .accessibilityIdentifier(tab.accessibilityIdentifier)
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

// MARK: - L6 All-Liquid-Glass Contextual `+` Flyout Menu (Sliding Clear-Glass Highlight + 25ms Stagger)

private struct FABFlyoutMenuCard: View {
  let selectedTab: PrimaryTab
  let isOpen: Bool
  let maxWidth: CGFloat
  let onAction: (FABAction) -> Void

  @State private var displayTab: PrimaryTab = .home
  @State private var rowsVisible = false
  @State private var itemPulses: [FABAction: Int] = [:]
  @State private var hoveredIndex: Int? = nil
  @State private var waveTask: Task<Void, Never>?
  @State private var tabSyncTask: Task<Void, Never>?
  @Namespace private var highlightNS
  @AccessibilityFocusState private var focusedMenuIndex: Int?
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
    let panelWidth = min(208, max(164, maxWidth))
    VStack(alignment: .leading, spacing: 2) {
      ForEach(Array(menuItems.enumerated()), id: \.element.id) { index, item in
        let isContextual = index == 0 && contextualAction != nil
        let isHovered = hoveredIndex == index
        if index == 1 && contextualAction != nil {
          Rectangle()
            .fill(AppDesign.separator.opacity(0.55))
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
              Color.clear
                .liquidGlassSelectionPill(tint: isContextual ? accent : nil, cornerRadius: 18)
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
              ? .easeOut(duration: 0.18).delay(0.10 + Double(index) * AppDesign.Motion.menuStaggerStep)
              : .easeOut(duration: 0.10)),
          value: rowsVisible
        )
        .accessibilityIdentifier("fabMenu.\(item.rawValue)")
      }
    }
    .padding(8)
    .frame(width: panelWidth)
    .liquidGlassFloatingPanel(cornerRadius: 28, interactive: true)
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
          let validIdx: Int? = (idx >= 0 && idx < menuItems.count && value.location.x >= 0 && value.location.x <= panelWidth) ? idx : nil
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
          try? await Task.sleep(for: .milliseconds(reduceMotion ? 0 : 260))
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
      try? await Task.sleep(for: .milliseconds(85))
      for (index, item) in snapshot.enumerated() {
        if index > 0 {
          try? await Task.sleep(for: .milliseconds(40))
        }
        guard !Task.isCancelled else { return }
        itemPulses[item, default: 0] += 1
      }
    }
  }
}

// MARK: - Lightweight Per-Tab Content Entrance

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
          offsetX = direction * 20
          contentOpacity = 0.0
          withAnimation(AppDesign.Motion.continuity(duration: 0.36)) {
            offsetX = 0
          }
          withAnimation(.easeOut(duration: 0.20).delay(0.06)) {
            contentOpacity = 1
          }
        }
      }
  }
}

private extension Notification.Name {
  static let openLessDismissCenterLift = Notification.Name("openLessDismissCenterLift")
}

// MARK: - L6 Centered Long-Press Card Lift View (Single-Pane Division-Safe + Liquid Glass Menu)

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
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.adaptiveWindow) private var adaptiveWindow

  private var dragDistance: CGFloat {
    hypot(dragOffset.width, dragOffset.height)
  }

  private var dragDismissProgress: CGFloat {
    min(1.0, dragDistance / 200.0)
  }

  var body: some View {
    GeometryReader { proxy in
      let globalFrame = proxy.frame(in: .global)
      let sourceMid = presentation.sourceFrame.map { CGPoint(x: $0.midX, y: $0.midY) }
      let rawPane = adaptiveWindow.continuousPane(containing: sourceMid)
      let pane: CGRect = (rawPane.width > 120 && rawPane.height > 120)
        ? rawPane
        : CGRect(origin: .zero, size: proxy.size)
      let cardMaxWidth = min(360, max(220, pane.width - 32))
      let menuWidth = min(244, max(196, pane.width - 32))
      let targetCenterY = globalFrame.minY + pane.midY - 64
      let sourceOffsetY: CGFloat = {
        guard !reduceMotion, let src = presentation.sourceFrame else { return 0 }
        let clampedSourceY = min(max(src.midY, globalFrame.minY + pane.minY + 80), globalFrame.minY + pane.maxY - 80)
        return clampedSourceY - targetCenterY
      }()
      let hasSource = !reduceMotion && presentation.sourceFrame != nil
      let cardScale: CGFloat = {
        if reduceMotion { return 1.0 }
        if !lifted { return hasSource ? 1.0 : 0.86 }
        return 1.02 - 0.20 * dragDismissProgress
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
          .frame(maxWidth: cardMaxWidth)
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
                  Color.clear
                    .liquidGlassSelectionPill(
                      tint: action.isDestructive ? AppDesign.danger : nil,
                      cornerRadius: 18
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
                  : .easeOut(duration: 0.18).delay(0.16 + Double(idx) * AppDesign.Motion.menuStaggerStep))
                : .easeOut(duration: 0.10),
              value: menuVisible
            )
          }
        }
        .padding(8)
        .frame(width: menuWidth)
        .liquidGlassFloatingPanel(cornerRadius: 26, interactive: true)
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
              let validIdx: Int? = (idx >= 0 && idx < presentation.actions.count && value.location.x >= 0 && value.location.x <= menuWidth) ? idx : nil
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
      .padding(.horizontal, 16)
      .position(x: pane.midX, y: pane.midY)
    }
    .ignoresSafeArea()
    .accessibilityAddTraits(.isModal)
    .accessibilityAction(.escape) {
      dismissCleanly()
    }
    .onEscapeKey(isEnabled: true) {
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

// MARK: - Contextual Selection Dock Bar (Zero Manual Sync Action)

struct SelectionActionDockBar: View {
  let selectedCount: Int
  var emptyTitle: String = "选择词条"
  var morphNamespace: Namespace.ID? = nil
  var morphID: String? = nil
  let onDelete: () -> Void

  @State private var appeared = false
  @State private var buttonsVisible = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  var body: some View {
    LiquidGlassGroup(spacing: 10) {
      HStack(spacing: 10) {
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
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 10)
    .opacity(appeared ? 1 : 0)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.continuity(duration: 0.36), reduceMotion: reduceMotion), value: appeared)
    .animation(
      reduceMotion
        ? AppDesign.Motion.reduceMotionFade
        : AppDesign.Motion.continuity(duration: 0.28).delay(0.14),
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

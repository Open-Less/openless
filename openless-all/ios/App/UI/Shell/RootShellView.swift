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
  let cardContent: AnyView
  let actions: [CenterLiftMenuAction]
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
final class AppRouter: ObservableObject {
  @Published var selectedTab: PrimaryTab = .home
  @Published var paths: [PrimaryTab: [AppRoute]] = [:]
  @Published var fabOpen = false
  @Published var settingsSearchOpen = false
  @Published var settingsSearchQuery = ""
  @Published var settingsTitleCollapsed = false
  @Published var vocabSelectionMode = false
  @Published var vocabSelectedCount = 0
  @Published var pendingAddWordTrigger = UUID()
  @Published var pendingImportStyleTrigger = UUID()
  @Published var centerLift: CenterLiftPresentation?
  var onVocabBatchDelete: (() -> Void)?
  var onVocabBatchSync: (() -> Void)?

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

  func push(_ route: AppRoute) {
    fabOpen = false
    centerLift = nil
    settingsSearchOpen = false
    settingsSearchQuery = ""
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

  func dismissOverlays() {
    fabOpen = false
    centerLift = nil
  }
}

// MARK: - Root 8-Layer Spatial Shell (L1 -> L7)

struct RootShellView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI
  @StateObject private var router = AppRouter()

  @State private var keyboardVisible = false
  @State private var measuredFABMenuSize: CGSize = .zero
  @State private var rootSafeAreaTop: CGFloat = 54
  @Namespace private var dockIndicatorNS
  @Namespace private var zoomNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.appAccentColor) private var appAccentColor

  private var isRootVisible: Bool {
    router.path.isEmpty
  }

  private var settingsSearchOverlayVisible: Bool {
    isRootVisible && router.selectedTab == .settings
  }

  private var dockMounted: Bool {
    isRootVisible && !(router.selectedTab == .vocab && router.vocabSelectionMode)
  }

  private var dockVisible: Bool {
    dockMounted && !keyboardVisible
  }

  private var fabMenuActive: Bool {
    router.fabOpen && !keyboardVisible
  }

  private var fabMorphAnimation: Animation {
    AppDesign.Motion.resolve(
      fabMenuActive ? AppDesign.Motion.fabMetaballOpen : AppDesign.Motion.fabMetaballClose,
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
    isRootVisible && !keyboardVisible && router.selectedTab == .vocab && router.vocabSelectionMode
  }

  private var fabScrimActive: Bool {
    router.fabOpen && dockVisible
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

      // L4: Settings Top-Bar Leftward-Expanding Liquid Glass Search Overlay
      // Mounted above `NavigationStack`'s `UINavigationBar` so touches are never intercepted,
      // aligned 1:1 with the 44pt nav bar row, with zero `.safeAreaInset` scroll-view stutter.
      if settingsSearchOverlayVisible {
        VStack(spacing: 0) {
          SettingsTopMorphSearchBar(
            searchOpen: $router.settingsSearchOpen,
            searchQuery: $router.settingsSearchQuery
          )
          .padding(.horizontal, AppDesign.Space.page)
          .padding(.top, rootSafeAreaTop)
          Spacer(minLength: 0)
        }
        .ignoresSafeArea(.container, edges: .top)
        .zIndex(40)
      }

      // L5: Always-mounted full-viewport frosted backdrop scrim covering top status bar & bottom safe area.
      // Visual material stays mounted with `allowsHitTesting(false)` to prevent CoreAnimation teardown flicker;
      // dismiss tap catcher mounts ONLY while `rootScrimActive` is true so it can never block touches behind it.
      ZStack {
        Rectangle()
          .fill(.ultraThinMaterial)
          .opacity(colorScheme == .dark ? 0.68 : 0.78)
        Color.black.opacity(
          router.centerLift != nil
            ? (colorScheme == .dark ? 0.42 : 0.16)
            : (colorScheme == .dark ? 0.24 : 0.06)
        )
      }
      .ignoresSafeArea(.all)
      .opacity(rootScrimActive ? 1 : 0)
      .allowsHitTesting(false)
      .accessibilityHidden(true)
      .animation(
        AppDesign.Motion.resolve(.easeOut(duration: 0.22), reduceMotion: reduceMotion),
        value: rootScrimActive
      )
      .zIndex(50)

      if rootScrimActive {
        Color.clear
          .ignoresSafeArea(.all)
          .contentShape(Rectangle())
          .onTapGesture {
            withAnimation(
              AppDesign.Motion.resolve(
                router.fabOpen ? AppDesign.Motion.fabMetaballClose : AppDesign.Motion.menuClose,
                reduceMotion: reduceMotion
              )
            ) {
              router.dismissOverlays()
            }
          }
          .zIndex(51)
      }

      // L4 + L6: Official Bottom Row — Left 4-Item Liquid Glass Tab Capsule + Same-Row Right Circular `+` Button
      // Plus Physical Liquid Metaball Sticky Pull-Up Flyout Menu directly above the `+`/`×` button.
      // Kept mounted while software keyboard opens/closes to prevent view teardown stutter.
      if dockMounted {
        let fabSize: CGFloat = 60
        let fabGap: CGFloat = 12
        let fabBottomInset: CGFloat = 6
        let fabTrailingInset: CGFloat = 14
        let metaballPad: CGFloat = 28

        ZStack(alignment: .bottomTrailing) {
          Color.clear
            .allowsHitTesting(false)

          // Physical Metal GPU Metaball Sticky Pull-Up Bridge (sits behind crisp `+` glyph and crisp menu rows)
          if !reduceMotion {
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
            indicatorNS: dockIndicatorNS
          )
          .padding(.horizontal, fabTrailingInset)
          .padding(.bottom, fabBottomInset)
          .opacity(keyboardVisible ? 0 : 1)
          .offset(y: keyboardVisible ? 24 : 0)
          .allowsHitTesting(!keyboardVisible)
          .accessibilityHidden(keyboardVisible)
          .animation(
            AppDesign.Motion.resolve(.easeOut(duration: 0.18), reduceMotion: reduceMotion),
            value: keyboardVisible
          )

          // Crisp Foreground Menu Card (100% outside blurred metaball Canvas; native Liquid Glass settles cleanly)
          FABFlyoutMenuCard(
            selectedTab: router.selectedTab,
            isOpen: fabMenuActive,
            onAction: { action in
              withAnimation(
                AppDesign.Motion.resolve(AppDesign.Motion.fabMetaballClose, reduceMotion: reduceMotion)
              ) {
                router.fabOpen = false
              }
              handleFABAction(action)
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
        .ignoresSafeArea(.keyboard, edges: .bottom)
        .zIndex(60)
      }

      // L6: Vocabulary Multi-Select Contextual 3-Part Dock Bar
      if vocabSelectionBarVisible {
        VStack {
          Spacer()
          SelectionActionDockBar(
            selectedCount: router.vocabSelectedCount,
            onSync: { router.onVocabBatchSync?() },
            onDelete: { router.onVocabBatchDelete?() }
          )
        }
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .zIndex(62)
      }

      // L6: Centered Long-Press Card Lift Presentation (Styles)
      if let presentation = router.centerLift {
        RootCenterLiftView(presentation: presentation) {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
            router.centerLift = nil
          }
        }
        .transition(.scale(scale: 0.90).combined(with: .opacity))
        .zIndex(65)
      }
    }
    .dialogAPIHost(dialogAPI)
    .background {
      GeometryReader { proxy in
        Color.clear
          .onAppear {
            if proxy.safeAreaInsets.top > 0 {
              rootSafeAreaTop = proxy.safeAreaInsets.top
            }
          }
          .onChange(of: proxy.safeAreaInsets.top) { top in
            if top > 0 {
              rootSafeAreaTop = top
            }
          }
      }
    }
    .onChange(of: router.selectedTab) { _ in
      if router.fabOpen {
        withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.fabMetaballClose, reduceMotion: reduceMotion)) {
          router.fabOpen = false
        }
      }
      if router.selectedTab != .vocab {
        router.vocabSelectionMode = false
        router.vocabSelectedCount = 0
      }
      if router.selectedTab != .settings && router.settingsSearchOpen {
        router.settingsSearchOpen = false
        router.settingsSearchQuery = ""
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
      keyboardVisible = true
      if router.fabOpen {
        router.fabOpen = false
      }
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
      keyboardVisible = false
    }
    .task {
      await controller.bootstrap()
    }
  }

  // MARK: - L2 Persistent 4 Per-Tab NavigationStacks (Preserves Scroll Position, Native Large-Title Collapse & Tab State)

  private var rootPagesContainer: some View {
    ZStack {
      tabNavigationStack(for: .home) {
        HomeScreen(
          controller: controller,
          content: controller.content,
          voice: controller.voice,
          router: router,
          zoomNS: zoomNS
        )
      }

      tabNavigationStack(for: .vocab) {
        VocabularyScreen(
          content: controller.content,
          router: router,
          dialogAPI: dialogAPI
        )
      }

      tabNavigationStack(for: .styles) {
        StylesScreen(
          content: controller.content,
          providers: controller.providers,
          router: router,
          dialogAPI: dialogAPI,
          zoomNS: zoomNS
        )
      }

      tabNavigationStack(for: .settings) {
        SettingsScreen(
          controller: controller,
          voice: controller.voice,
          providers: controller.providers,
          account: controller.account,
          router: router,
          dialogAPI: dialogAPI
        )
      }
    }
    .frame(maxWidth: .infinity, maxHeight: .infinity)
  }

  @ViewBuilder
  private func tabNavigationStack<Root: View>(
    for tab: PrimaryTab,
    @ViewBuilder root: () -> Root
  ) -> some View {
    let isSelected = router.selectedTab == tab
    NavigationStack(path: router.pathBinding(for: tab)) {
      root()
        .navigationDestination(for: AppRoute.self) { route in
          destinationView(for: route)
        }
    }
    .tint(AppDesign.accentColor(for: appAccentColor))
    .opacity(isSelected ? 1 : 0)
    .allowsHitTesting(isSelected)
    .accessibilityHidden(!isSelected)
    .zIndex(isSelected ? 1 : 0)
  }

  // MARK: - Route Destinations

  @ViewBuilder
  private func destinationView(for route: AppRoute) -> some View {
    switch route {
    case .history:
      HistoryScreen(
        content: controller.content,
        providers: controller.providers,
        router: router,
        dialogAPI: dialogAPI,
        zoomNS: zoomNS
      )

    case .historyDetail(let entry):
      HistoryDetailView(
        entry: entry,
        content: controller.content,
        providers: controller.providers,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: "history-\(entry.id)", in: zoomNS)

    case .styleMarket:
      StyleMarketScreen(
        content: controller.content,
        router: router,
        dialogAPI: dialogAPI,
        zoomNS: zoomNS
      )

    case .styleMarketDetail(let style):
      StyleMarketDetailView(
        style: style,
        content: controller.content,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: "market-\(style.id)", in: zoomNS)

    case .styleDetail(let style):
      StyleDetailView(
        style: style,
        content: controller.content,
        providers: controller.providers,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: "style-\(style.id)", in: zoomNS)

    case .translation:
      TranslationScreen(
        content: controller.content,
        providers: controller.providers,
        dialogAPI: dialogAPI
      )

    case .account:
      AccountSettingsScreen(
        account: controller.account,
        dialogAPI: dialogAPI
      )

    case .speechSettings:
      VoiceSettingsScreen(
        voice: controller.voice,
        providers: controller.providers,
        router: router,
        dialogAPI: dialogAPI
      )

    case .audioEnhancement:
      AudioEnhancementScreen(
        voice: controller.voice,
        dialogAPI: dialogAPI
      )

    case .keyboardSettings:
      KeyboardSettingsScreen(
        controller: controller,
        voice: controller.voice,
        content: controller.content,
        router: router
      )

    case .keyboardTrial:
      KeyboardTrialView(
        voice: controller.voice,
        preferences: controller.interfacePreferences
      )

    case .keyboardInstallation:
      KeyboardInstallationView(controller: controller)

    case .typingSettings:
      TypingSettingsScreen(voice: controller.voice)

    case .interfacePreferences:
      InterfacePreferencesScreen(preferences: controller.interfacePreferences)

    case .developerMode:
      DeveloperSettingsScreen(
        controller: controller,
        providers: controller.providers,
        dialogAPI: dialogAPI
      )

    case .help:
      HelpAboutScreen(section: .help, router: router)

    case .releaseNotes:
      HelpAboutScreen(section: .releaseNotes, router: router)

    case .privacy:
      HelpAboutScreen(section: .privacy, router: router)

    case .licenses:
      HelpAboutScreen(section: .licenses, router: router)
    }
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

  @State private var tabPulse: [PrimaryTab: Int] = [:]
  @State private var isScrubbing = false
  @State private var scrubCenterX: CGFloat = 0
  @State private var scrubStretchX: CGFloat = 0
  @State private var lastDragX: CGFloat? = nil
  @Environment(\.colorScheme) private var colorScheme
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor

  private let dockHeight: CGFloat = 62
  private let fabSize: CGFloat = 60
  private let innerPadding: CGFloat = 4

  var body: some View {
    // Keep the 4-tab capsule and the circular `+` button in separate glass scopes (no horizontal fusion),
    // while `+` retains its dedicated vertical sticky metaball pull-up with `FABFlyoutMenuCard`.
    HStack(spacing: 12) {
      slidingTabCapsule

      // Right Same-Row Independent Circular `+` / `×` Liquid Glass Button (60×60pt)
      Button {
        AppHaptics.impact(.light)
        withAnimation(
          AppDesign.Motion.resolve(
            fabOpen ? AppDesign.Motion.fabMetaballClose : AppDesign.Motion.fabMetaballOpen,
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
            AppDesign.Motion.resolve(AppDesign.Motion.fabGlyphRotate, reduceMotion: reduceMotion),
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
      let activeIndex = CGFloat(selectedTab.rawValue)
      let restingCenterX = innerPadding + slotWidth * (activeIndex + 0.5)
      let lensCenterX = isScrubbing ? scrubCenterX : restingCenterX

      ZStack(alignment: .leading) {
        // Sliding Official iOS 26 Active Pill / Lifted Magnifying Liquid Glass Lens
        slidingLensView(width: slotWidth, height: dockHeight - innerPadding * 2)
          .position(x: lensCenterX, y: dockHeight * 0.5)
          .animation(
            isScrubbing
              ? .interactiveSpring(response: 0.14, dampingFraction: 0.86)
              : AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.80), reduceMotion: reduceMotion),
            value: lensCenterX
          )
          .animation(
            AppDesign.Motion.resolve(.spring(response: 0.26, dampingFraction: 0.76), reduceMotion: reduceMotion),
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
                Text(tab.title)
                  .font(.system(size: 10.5, weight: isSelected ? .semibold : .medium))
                  .foregroundStyle(isSelected ? accent : AppDesign.ink)
                  .lineLimit(1)
              }
              .frame(maxWidth: .infinity)
              .frame(height: dockHeight - innerPadding * 2)
              .scaleEffect(isScrubbing && isSelected && !reduceMotion ? 1.05 : 1.0)
              .animation(.spring(response: 0.22, dampingFraction: 0.78), value: isScrubbing && isSelected)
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
            withAnimation(AppDesign.Motion.resolve(.spring(response: 0.34, dampingFraction: 0.78), reduceMotion: reduceMotion)) {
              isScrubbing = false
            }
          }
      )
    }
    .frame(height: dockHeight)
    .frame(maxWidth: .infinity)
    .liquidGlassCapsule(interactive: false)
    .accessibilityElement(children: .contain)
    .accessibilityIdentifier("primaryDockCapsule")
  }

  @ViewBuilder
  private func slidingLensView(width: CGFloat, height: CGFloat) -> some View {
    let lifted = isScrubbing && !reduceMotion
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
    .frame(width: width, height: height)
    .scaleEffect(
      x: lifted ? (1.07 + scrubStretchX) : 1.0,
      y: lifted ? 1.09 : 1.0
    )
    .shadow(
      color: lifted
        ? (colorScheme == .dark ? Color.black.opacity(0.36) : Color.black.opacity(0.12))
        : .clear,
      radius: lifted ? 10 : 0,
      x: 0,
      y: lifted ? 3 : 0
    )
  }

  private func selectTab(_ tab: PrimaryTab) {
    tabPulse[tab, default: 0] += 1
    AppHaptics.selection()
    withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion)) {
      fabOpen = false
      selectedTab = tab
    }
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

/// Synchronizes the crisp foreground `.liquidGlassFloatingPanel` card with the metaball pull-up progress
/// so glass fades in cleanly as the droplet snaps off (zero double-border, zero blur on text).
private struct LiquidFABCardTransitionModifier: ViewModifier, Animatable {
  nonisolated var progress: CGFloat
  let reduceMotion: Bool

  nonisolated var animatableData: CGFloat {
    get { progress }
    set { progress = newValue }
  }

  func body(content: Content) -> some View {
    let clamped = min(max(progress, 0), 1)
    let overshoot = max(0, progress - 1)

    if reduceMotion {
      content
        .opacity(Double(clamped))
        .offset(y: (1 - clamped) * 6)
    } else {
      let glassRaw = min(1.0, max(0.0, (clamped - 0.45) / 0.33))
      let glassOpacity = glassRaw * glassRaw * (3.0 - 2.0 * glassRaw)
      let liftRaw = min(1.0, max(0.0, (clamped - 0.36) / 0.64))
      let liftEase = 1.0 - pow(1.0 - liftRaw, 2.2)
      let scale = 0.92 + 0.08 * liftEase
      let yOffset = (1.0 - liftEase) * 20 - overshoot * 8

      content
        .scaleEffect(scale, anchor: .bottomTrailing)
        .offset(y: yOffset)
        .opacity(Double(glassOpacity))
    }
  }
}

// MARK: - L6 Right-Aligned Liquid Glass Flyout Menu Directly Above `+` / `×`

private struct FABFlyoutMenuCard: View {
  let selectedTab: PrimaryTab
  let isOpen: Bool
  let onAction: (FABAction) -> Void

  @State private var rowsVisible = false
  @State private var itemPulses: [FABAction: Int] = [:]
  @State private var waveTask: Task<Void, Never>?
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.appAccentColor) private var appAccentColor

  private var contextualAction: FABAction? {
    switch selectedTab {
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
          .frame(height: 48)
          .contentShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
          .liquidGlassInteractiveMenuRow(tint: isContextual ? accent : nil)
        }
        .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.96, highlightCornerRadius: 20))
        .opacity(rowsVisible || reduceMotion ? 1 : 0)
        .offset(y: rowsVisible || reduceMotion ? 0 : 8)
        .animation(
          reduceMotion
            ? .easeOut(duration: 0.14)
            : (rowsVisible
              ? AppDesign.Motion.quickSpring.delay(0.075 + Double(index) * 0.035)
              : .easeIn(duration: 0.12)),
          value: rowsVisible
        )
        .accessibilityIdentifier("fabMenu.\(item.rawValue)")
      }
    }
    .padding(8)
    .frame(width: 204)
    .liquidGlassFloatingPanel(cornerRadius: 28, interactive: true)
    .onChange(of: isOpen) { opened in
      handleOpenStateChange(opened)
    }
    .onAppear {
      if isOpen {
        handleOpenStateChange(true)
      }
    }
    .onDisappear {
      waveTask?.cancel()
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

// MARK: - L6 Centered Long-Press Card Lift View

private struct RootCenterLiftView: View {
  let presentation: CenterLiftPresentation
  let onDismiss: () -> Void

  var body: some View {
    VStack(spacing: 16) {
      presentation.cardContent
        .shadow(color: Color.black.opacity(0.22), radius: 24, x: 0, y: 10)

      VStack(spacing: 2) {
        ForEach(Array(presentation.actions.enumerated()), id: \.element.id) { idx, action in
          if idx > 0 {
            Rectangle()
              .fill(AppDesign.separator.opacity(0.45))
              .frame(height: 0.5)
              .padding(.horizontal, 14)
          }
          Button {
            AppHaptics.selection()
            onDismiss()
            action.handler()
          } label: {
            HStack(spacing: 12) {
              Text(action.title)
                .font(.callout.weight(.medium))
              Spacer()
              KubaiLineIcon(action.icon, size: 19, strokeWidth: 1.85)
            }
            .foregroundStyle(action.isDestructive ? AppDesign.danger : AppDesign.ink)
            .padding(.horizontal, 14)
            .frame(height: 46)
            .contentShape(RoundedRectangle(cornerRadius: 20, style: .continuous))
            .liquidGlassInteractiveMenuRow(tint: action.isDestructive ? AppDesign.danger : nil)
          }
          .buttonStyle(LiquidGlassPressButtonStyle(pressedScale: 0.96, highlightCornerRadius: 20))
        }
      }
      .padding(8)
      .frame(width: 244)
      .liquidGlassFloatingPanel(cornerRadius: 26, interactive: true)
    }
    .padding(.horizontal, AppDesign.Space.page)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .center)
  }
}

// MARK: - Contextual 3-Part Selection Dock Bar

struct SelectionActionDockBar: View {
  let selectedCount: Int
  var onSync: (() -> Void)? = nil
  let onDelete: () -> Void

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
        .accessibilityLabel("同步至键盘")
      }

      Text(selectedCount > 0 ? "已选 \(selectedCount) 项" : "选择词条")
        .font(.subheadline.weight(.semibold))
        .foregroundStyle(AppDesign.ink)
        .frame(maxWidth: .infinity)
        .frame(height: 48)
        .liquidGlassCapsule(interactive: false)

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
      .accessibilityLabel("删除")
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 8)
  }
}

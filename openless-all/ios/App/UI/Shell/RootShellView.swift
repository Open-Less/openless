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
    case .importStyle: .share
    }
  }
}

enum AppRoute: Hashable {
  case history
  case historyDetail(CoreHistoryEntry)
  case styleMarket
  case styleMarketDetail(MarketStyle)
  case styleDetail(String)
  case stylePrompt(styleID: String, styleName: String, initialSegment: Int)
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

  init(title: String, icon: KubaiLineName, isDestructive: Bool = false, handler: @escaping @MainActor () -> Void) {
    self.title = title
    self.icon = icon
    self.isDestructive = isDestructive
    self.handler = handler
  }
}

@MainActor
final class AppRouter: ObservableObject {
  @Published var selectedTab: PrimaryTab = .home
  @Published var path: [AppRoute] = []
  @Published var fabOpen = false
  @Published var vocabSelectionMode = false
  @Published var vocabSelectedCount = 0
  @Published var pendingAddWordTrigger = UUID()
  @Published var pendingImportStyleTrigger = UUID()
  @Published var centerLift: CenterLiftPresentation?
  var onVocabBatchDelete: (() -> Void)?
  var onVocabBatchSync: (() -> Void)?

  func push(_ route: AppRoute) {
    fabOpen = false
    centerLift = nil
    path.append(route)
  }

  func pop() {
    if !path.isEmpty {
      path.removeLast()
    }
  }

  func popToRoot() {
    path.removeAll()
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
  @StateObject private var styleLibrary: StyleLibrary
  @StateObject private var accountSettings: AccountSettings
  @StateObject private var adapter: LiveAppUIAdapter

  @State private var keyboardVisible = false
  @Namespace private var fabNS
  @Namespace private var zoomNS
  @Environment(\.accessibilityReduceMotion) private var reduceMotion
  @Environment(\.colorScheme) private var colorScheme

  init(controller: AppController, dialogAPI: DialogAPI) {
    self.controller = controller
    self.dialogAPI = dialogAPI
    _styleLibrary = StateObject(wrappedValue: StyleLibrary(core: controller.styleLibraryCore))
    _accountSettings = StateObject(wrappedValue: AccountSettings(core: controller.styleLibraryCore))
    _adapter = StateObject(wrappedValue: LiveAppUIAdapter(controller: controller))
  }

  private var isRootVisible: Bool {
    router.path.isEmpty
  }

  private var dockVisible: Bool {
    isRootVisible && !keyboardVisible && !(router.selectedTab == .vocab && router.vocabSelectionMode)
  }

  private var vocabSelectionBarVisible: Bool {
    isRootVisible && !keyboardVisible && router.selectedTab == .vocab && router.vocabSelectionMode
  }

  private var rootScrimActive: Bool {
    (router.fabOpen && dockVisible) || router.centerLift != nil
  }

  var body: some View {
    ZStack {
      // L1: Persistent shared root canvas covering full viewport + safe areas (54pt top / 34pt bottom).
      PersistentAppBackground()

      // L2–L4: Native NavigationStack wrapping Native UITabBarController.
      // Never uses `.containerBackground(.clear)` so secondary pushes and interactive swipe-back are 100% opaque & flicker-free.
      NavigationStack(path: $router.path) {
        NativeTabBarContainer(
          selectedTab: $router.selectedTab,
          hideTabBar: !dockVisible,
          homeView: AnyView(HomeScreen(controller: controller, router: router)),
          vocabView: AnyView(VocabularyScreen(controller: controller, router: router, dialogAPI: dialogAPI)),
          stylesView: AnyView(StylesScreen(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)),
          settingsView: AnyView(SettingsScreen(controller: controller, accountSettings: accountSettings, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI))
        )
        .ignoresSafeArea(.all)
        .toolbar(.hidden, for: .navigationBar)
        .navigationDestination(for: AppRoute.self) { route in
          destinationView(for: route)
            .opaqueRouteSurface()
        }
      }

      // L4/L6 Contextual Selection Action Bar (Vocabulary Multi-Select Mode)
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
        .zIndex(45)
      }

      // L5: Full-Viewport Safe-Area Scrim & Blur (mounted at root shell OUTSIDE NavigationStack & Dock
      // so expanding `+` or center-lifting dims & blurs the ENTIRE screen including 54pt status bar & 34pt home area).
      if rootScrimActive {
        RootFullViewportScrim(isDark: colorScheme == .dark) {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
            router.dismissOverlays()
          }
        }
        .transition(.opacity)
        .zIndex(55)
      }

      // L6: Standalone 56×56pt Bottom-Right `+` Liquid Glass Button + Flyout Menu inside GlassEffectContainer
      if dockVisible {
        VStack {
          Spacer()
          HStack {
            Spacer()
            StandaloneFABControl(
              selectedTab: router.selectedTab,
              fabOpen: $router.fabOpen,
              namespace: fabNS,
              onAction: handleFABAction
            )
          }
        }
        .padding(.trailing, 14)
        .padding(.bottom, 8)
        .transition(.scale(scale: 0.85).combined(with: .opacity))
        .zIndex(65)
      }

      // L6: Centered Long-Press Card Lift Overlay (Exact Screen Center + Native-Styled Action Menu)
      if let lifted = router.centerLift {
        RootCenterLiftView(presentation: lifted) {
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
            router.centerLift = nil
          }
        }
        .transition(.scale(scale: 0.92).combined(with: .opacity))
        .zIndex(70)
      }
    }
    .environmentObject(adapter)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: dockVisible)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: vocabSelectionBarVisible)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.menuOpen, reduceMotion: reduceMotion), value: rootScrimActive)
    .onChange(of: controller.coreReady) { _ in
      syncCoreConnections()
    }
    .onChange(of: controller.restarting) { _ in
      syncCoreConnections()
    }
    .onChange(of: controller.styleLibraryActivityBusy) { busy in
      styleLibrary.setActivityBusy(busy)
      accountSettings.setActivityBusy(busy)
    }
    .onAppear {
      syncCoreConnections()
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillShowNotification)) { _ in
      keyboardVisible = true
    }
    .onReceive(NotificationCenter.default.publisher(for: UIResponder.keyboardWillHideNotification)) { _ in
      keyboardVisible = false
    }
    // L6 Action Sheets & Word Editor + L7 Non-Blocking Toast & Centered Royal-Blue Undo Capsule
    .dialogAPIHost(dialogAPI)
  }

  @ViewBuilder
  private func destinationView(for route: AppRoute) -> some View {
    switch route {
    case .history:
      HistoryScreen(controller: controller, router: router, dialogAPI: dialogAPI, zoomNamespace: zoomNS)
    case .historyDetail(let entry):
      HistoryDetailScreen(entry: entry, controller: controller, router: router, dialogAPI: dialogAPI, zoomNamespace: zoomNS)
    case .styleMarket:
      StyleMarketScreen(styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI, zoomNamespace: zoomNS)
    case .styleMarketDetail(let style):
      MarketStyleDetailScreen(style: style, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI, zoomNamespace: zoomNS)
    case .styleDetail(let styleID):
      InstalledStyleDetailScreen(styleID: styleID, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .stylePrompt(let styleID, let styleName, let initialSegment):
      StylePromptViewerScreen(
        styleID: styleID,
        styleName: styleName,
        initialSegment: initialSegment,
        styleLibrary: styleLibrary,
        dialogAPI: dialogAPI
      )
    case .translation:
      TranslationScreen(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .account:
      AccountSettingsScreen(controller: controller, accountSettings: accountSettings, dialogAPI: dialogAPI)
    case .speechSettings:
      VoiceSettingsScreen(controller: controller, router: router, dialogAPI: dialogAPI)
    case .audioEnhancement:
      AudioEnhancementScreen(controller: controller, dialogAPI: dialogAPI)
    case .keyboardSettings:
      KeyboardSettingsScreen(controller: controller, router: router, dialogAPI: dialogAPI)
    case .keyboardTrial:
      KeyboardTrialScreen()
    case .keyboardInstallation:
      KeyboardInstallationScreen(controller: controller)
    case .typingSettings:
      TypingSettingsScreen(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .interfacePreferences:
      InterfacePreferencesScreen(preferences: controller.interfacePreferences, dialogAPI: dialogAPI)
    case .developerMode:
      DeveloperSettingsScreen(controller: controller, dialogAPI: dialogAPI)
    case .help:
      HelpAboutScreen(section: .help)
    case .releaseNotes:
      HelpAboutScreen(section: .releaseNotes)
    case .privacy:
      HelpAboutScreen(section: .privacy)
    case .licenses:
      HelpAboutScreen(section: .licenses)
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

  private func syncCoreConnections() {
    let core = controller.styleLibraryCore
    styleLibrary.connect(core)
    accountSettings.connect(core)
    if core != nil {
      Task {
        await styleLibrary.load(silent: true)
      }
    }
  }
}

// MARK: - L4 Native UITabBarController (iOS 26 Native Liquid Glass TabBar + Trailing FAB Reserve)

private struct NativeTabBarContainer: UIViewControllerRepresentable {
  @Binding var selectedTab: PrimaryTab
  let hideTabBar: Bool
  let homeView: AnyView
  let vocabView: AnyView
  let stylesView: AnyView
  let settingsView: AnyView

  func makeCoordinator() -> Coordinator {
    Coordinator(selectedTab: $selectedTab)
  }

  func makeUIViewController(context: Context) -> OpenLessTabBarController {
    let tabBarController = OpenLessTabBarController()
    tabBarController.delegate = context.coordinator
    tabBarController.view.backgroundColor = .clear
    tabBarController.tabBar.accessibilityIdentifier = "primaryDock"
    configureAppearance(on: tabBarController.tabBar)

    let homeVC = hostingController(for: homeView, tab: .home)
    let vocabVC = hostingController(for: vocabView, tab: .vocab)
    let stylesVC = hostingController(for: stylesView, tab: .styles)
    let settingsVC = hostingController(for: settingsView, tab: .settings)

    tabBarController.viewControllers = [homeVC, vocabVC, stylesVC, settingsVC]
    tabBarController.selectedIndex = selectedTab.rawValue
    return tabBarController
  }

  func updateUIViewController(_ uiViewController: OpenLessTabBarController, context: Context) {
    context.coordinator.selectedTab = $selectedTab

    if uiViewController.selectedIndex != selectedTab.rawValue,
       let count = uiViewController.viewControllers?.count,
       selectedTab.rawValue < count {
      uiViewController.selectedIndex = selectedTab.rawValue
    }

    uiViewController.shouldHideTabBar = hideTabBar

    let roots = [homeView, vocabView, stylesView, settingsView]
    if let controllers = uiViewController.viewControllers {
      for (index, vc) in controllers.enumerated() where index < roots.count {
        if let hosting = vc as? UIHostingController<AnyView> {
          hosting.rootView = roots[index]
        }
      }
    }
  }

  private func hostingController(for root: AnyView, tab: PrimaryTab) -> UIHostingController<AnyView> {
    let vc = UIHostingController(rootView: root)
    vc.view.backgroundColor = .clear
    let icon = KubaiLineIcon.uiImage(tab.kubaiIcon, size: 22, strokeWidth: 1.85)
    let selectedIcon = KubaiLineIcon.uiImage(tab.kubaiIcon, size: 22, strokeWidth: 2.15)
    vc.tabBarItem = UITabBarItem(title: tab.title, image: icon, selectedImage: selectedIcon)
    vc.tabBarItem.tag = tab.rawValue
    return vc
  }

  private func configureAppearance(on tabBar: UITabBar) {
    let appearance = UITabBarAppearance()
    if #available(iOS 26.0, *) {
      appearance.configureWithDefaultBackground()
    } else {
      appearance.configureWithDefaultBackground()
      appearance.backgroundEffect = UIBlurEffect(style: .systemChromeMaterial)
      appearance.shadowColor = .clear
    }
    tabBar.standardAppearance = appearance
    tabBar.scrollEdgeAppearance = appearance
    tabBar.tintColor = UIColor(AppDesign.accent)
    tabBar.unselectedItemTintColor = UIColor(AppDesign.inkSecondary)
  }

  final class Coordinator: NSObject, UITabBarControllerDelegate {
    var selectedTab: Binding<PrimaryTab>

    init(selectedTab: Binding<PrimaryTab>) {
      self.selectedTab = selectedTab
    }

    func tabBarController(_ tabBarController: UITabBarController, didSelect viewController: UIViewController) {
      let idx = viewController.tabBarItem.tag
      if let tab = PrimaryTab(rawValue: idx), selectedTab.wrappedValue != tab {
        AppHaptics.selection()
        selectedTab.wrappedValue = tab
      }
    }
  }
}

/// Subclass of `UITabBarController` that cleanly reserves trailing horizontal space (`80pt`)
/// for the standalone `56×56pt` `+` Liquid Glass FAB button on both iOS 26 and iOS 16–25.
final class OpenLessTabBarController: UITabBarController {
  var shouldHideTabBar = false {
    didSet {
      guard oldValue != shouldHideTabBar else { return }
      tabBar.isHidden = shouldHideTabBar
      view.setNeedsLayout()
    }
  }

  override func viewDidLayoutSubviews() {
    super.viewDidLayoutSubviews()
    guard !shouldHideTabBar else {
      tabBar.isHidden = true
      return
    }
    tabBar.isHidden = false

    let safeBottom = view.safeAreaInsets.bottom
    let leadingInset: CGFloat = 14
    let trailingReserve: CGFloat = 14 + 56 + 10 // 14pt right margin + 56pt FAB + 10pt gap
    let targetWidth = max(210, view.bounds.width - leadingInset - trailingReserve)

    if #available(iOS 26.0, *) {
      // Preserve iOS 26 native Liquid Glass floating capsule geometry while aligning trailing clearance with the `+` button.
      var frame = tabBar.frame
      frame.origin.x = leadingInset
      frame.size.width = targetWidth
      tabBar.frame = frame
    } else {
      let barHeight: CGFloat = 56
      let y = view.bounds.height - safeBottom - 8 - barHeight
      tabBar.frame = CGRect(x: leadingInset, y: y, width: targetWidth, height: barHeight)
      tabBar.layer.cornerRadius = barHeight / 2
      tabBar.layer.masksToBounds = true
      tabBar.layer.borderWidth = 0.5
      tabBar.layer.borderColor = UIColor(AppDesign.cardBorder).cgColor
    }
  }
}

// MARK: - L5 Root Full-Viewport Safe-Area Scrim

private struct RootFullViewportScrim: View {
  let isDark: Bool
  let onDismiss: () -> Void

  var body: some View {
    ZStack {
      Rectangle()
        .fill(.ultraThinMaterial)
        .opacity(0.65)
      Color.black.opacity(isDark ? 0.44 : 0.16)
    }
    .ignoresSafeArea(.all)
    .contentShape(Rectangle())
    .onTapGesture(perform: onDismiss)
    .accessibilityLabel("关闭浮层")
  }
}

// MARK: - L6 Standalone 56×56pt `+` FAB & Flyout Menu

private struct StandaloneFABControl: View {
  let selectedTab: PrimaryTab
  @Binding var fabOpen: Bool
  let namespace: Namespace.ID
  let onAction: (FABAction) -> Void

  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  private var contextualAction: FABAction? {
    switch selectedTab {
    case .vocab: .addWord
    case .styles: .importStyle
    case .home, .settings: nil
    }
  }

  private var menuItems: [FABAction] {
    var list: [FABAction] = []
    if let ctx = contextualAction {
      list.append(ctx)
    }
    list.append(contentsOf: [.market, .translation, .history])
    return list
  }

  var body: some View {
    LiquidGlassGroup(spacing: 14) {
      VStack(alignment: .trailing, spacing: 12) {
        if fabOpen {
          flyoutMenu
            .liquidGlassID("fab-menu", in: namespace)
            .transition(.scale(scale: 0.35, anchor: .bottomTrailing).combined(with: .opacity))
        }

        Button {
          AppHaptics.impact(.light)
          withAnimation(AppDesign.Motion.resolve(fabOpen ? AppDesign.Motion.menuClose : AppDesign.Motion.menuOpen, reduceMotion: reduceMotion)) {
            fabOpen.toggle()
          }
        } label: {
          KubaiLineIcon(.plus, size: 22, strokeWidth: 2.2)
            .foregroundStyle(fabOpen ? AppDesign.ink : AppDesign.accent)
            .rotationEffect(.degrees(fabOpen ? 45 : 0))
            .frame(width: 56, height: 56)
            .contentShape(Circle())
        }
        .buttonStyle(.plain)
        .liquidGlassCircle(interactive: true)
        .liquidGlassID("fab-trigger", in: namespace)
        .accessibilityLabel(fabOpen ? "关闭快捷菜单" : "打开快捷菜单")
        .accessibilityIdentifier("dockFAB")
      }
    }
    .animation(
      AppDesign.Motion.resolve(fabOpen ? AppDesign.Motion.menuOpen : AppDesign.Motion.menuClose, reduceMotion: reduceMotion),
      value: fabOpen
    )
  }

  private var flyoutMenu: some View {
    VStack(spacing: 2) {
      ForEach(Array(menuItems.enumerated()), id: \.element.id) { index, item in
        if index == 1 && contextualAction != nil {
          Rectangle()
            .fill(AppDesign.separator.opacity(0.4))
            .frame(height: 0.5)
            .padding(.horizontal, 14)
            .padding(.vertical, 4)
        }
        Button {
          AppHaptics.selection()
          withAnimation(AppDesign.Motion.resolve(AppDesign.Motion.menuClose, reduceMotion: reduceMotion)) {
            fabOpen = false
          }
          onAction(item)
        } label: {
          HStack(spacing: 12) {
            KubaiLineIcon(item.kubaiIcon, size: 18, strokeWidth: 1.95)
              .foregroundStyle(index == 0 && contextualAction != nil ? AppDesign.accent : AppDesign.ink)
              .frame(width: 22)
            Text(item.title)
              .font(.callout.weight(.medium))
              .foregroundStyle(AppDesign.ink)
            Spacer(minLength: 16)
          }
          .padding(.horizontal, 16)
          .frame(height: 48)
          .contentShape(Rectangle())
        }
        .buttonStyle(.plain)
      }
    }
    .padding(.vertical, 6)
    .frame(width: 204)
    .liquidGlass(in: RoundedRectangle(cornerRadius: 26, style: .continuous), interactive: true)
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
        ForEach(Array(presentation.actions.enumerated()), id: \.element.id) { index, action in
          if index > 0 {
            Rectangle()
              .fill(AppDesign.separator.opacity(0.35))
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
              KubaiLineIcon(action.icon, size: 17, strokeWidth: 1.9)
            }
            .foregroundStyle(action.isDestructive ? AppDesign.danger : AppDesign.ink)
            .padding(.horizontal, 16)
            .frame(height: 46)
            .contentShape(Rectangle())
          }
          .buttonStyle(.plain)
        }
      }
      .padding(.vertical, 4)
      .frame(width: 248)
      .liquidGlass(in: RoundedRectangle(cornerRadius: 22, style: .continuous), interactive: true)
    }
    .padding(.horizontal, AppDesign.Space.page)
    .frame(maxWidth: .infinity, maxHeight: .infinity, alignment: .center)
  }
}

// MARK: - Contextual 3-Part Selection Dock Bar (Vocabulary Multi-Select Mode)

struct SelectionActionDockBar: View {
  let selectedCount: Int
  var onSync: (() -> Void)? = nil
  let onDelete: () -> Void

  var body: some View {
    LiquidGlassGroup(spacing: 10) {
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
          }
          .buttonStyle(.plain)
          .disabled(selectedCount == 0)
          .liquidGlassCircle(interactive: true)
          .accessibilityLabel("同步所选至键盘")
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
            .background(Capsule().fill(selectedCount > 0 ? AppDesign.danger : AppDesign.inkTertiary))
        }
        .buttonStyle(.plain)
        .disabled(selectedCount == 0)
        .accessibilityLabel("删除所选")
      }
    }
    .padding(.horizontal, AppDesign.Space.page)
    .padding(.bottom, 8)
  }
}

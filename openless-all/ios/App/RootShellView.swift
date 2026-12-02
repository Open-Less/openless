import Combine
import OpenLessShared
import SwiftUI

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

@MainActor
final class AppRouter: ObservableObject {
  @Published var selectedTab: PrimaryTab = .home
  @Published var path: [AppRoute] = []
  @Published var fabOpen = false
  @Published var vocabSelectionMode = false
  @Published var vocabSelectedCount = 0
  @Published var pendingAddWordTrigger = UUID()
  @Published var pendingImportStyleTrigger = UUID()
  var onVocabBatchDelete: (() -> Void)?

  func push(_ route: AppRoute) {
    fabOpen = false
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
}

struct RootShellView: View {
  @ObservedObject var controller: AppController
  @ObservedObject var dialogAPI: DialogAPI
  @StateObject private var router = AppRouter()
  @StateObject private var styleLibrary: StyleLibrary
  @StateObject private var accountSettings: AccountSettings

  @State private var keyboardVisible = false
  @Environment(\.accessibilityReduceMotion) private var reduceMotion

  init(controller: AppController, dialogAPI: DialogAPI) {
    self.controller = controller
    self.dialogAPI = dialogAPI
    _styleLibrary = StateObject(wrappedValue: StyleLibrary(core: controller.styleLibraryCore))
    _accountSettings = StateObject(wrappedValue: AccountSettings(core: controller.styleLibraryCore))
  }

  private var dockVisible: Bool {
    router.path.isEmpty && !keyboardVisible && !(router.selectedTab == .vocab && router.vocabSelectionMode)
  }

  private var vocabSelectionBarVisible: Bool {
    router.path.isEmpty && !keyboardVisible && router.selectedTab == .vocab && router.vocabSelectionMode
  }

  var body: some View {
    ZStack {
      // Iron Law 01: Persistent shared background decoupled from NavigationStack
      PersistentAppBackground()

      NavigationStack(path: $router.path) {
        rootTabContent
          .navigationDestination(for: AppRoute.self) { route in
            destinationView(for: route)
          }
      }
      .transparentNavigationCanvas()

      if dockVisible {
        VStack {
          Spacer()
          ProductDock(
            selectedTab: $router.selectedTab,
            fabOpen: $router.fabOpen,
            onFABAction: handleFABAction
          )
        }
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .zIndex(50)
      }

      if vocabSelectionBarVisible {
        VStack {
          Spacer()
          SelectionActionDockBar(selectedCount: router.vocabSelectedCount) {
            router.onVocabBatchDelete?()
          }
        }
        .transition(.move(edge: .bottom).combined(with: .opacity))
        .zIndex(50)
      }
    }
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: dockVisible)
    .animation(AppDesign.Motion.resolve(AppDesign.Motion.quickSpring, reduceMotion: reduceMotion), value: vocabSelectionBarVisible)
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
    .dialogAPIHost(dialogAPI)
  }

  @ViewBuilder
  private var rootTabContent: some View {
    switch router.selectedTab {
    case .home:
      HomeView(controller: controller, router: router)
    case .vocab:
      VocabularyView(controller: controller, router: router, dialogAPI: dialogAPI)
    case .styles:
      StyleLibraryView(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .settings:
      SettingsView(
        controller: controller,
        accountSettings: accountSettings,
        styleLibrary: styleLibrary,
        router: router,
        dialogAPI: dialogAPI
      )
    }
  }

  @ViewBuilder
  private func destinationView(for route: AppRoute) -> some View {
    switch route {
    case .history:
      HistoryView(controller: controller, router: router, dialogAPI: dialogAPI)
    case .historyDetail(let entry):
      HistoryDetailView(entry: entry, controller: controller, router: router, dialogAPI: dialogAPI)
    case .styleMarket:
      StyleMarketView(styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .styleMarketDetail(let style):
      MarketStyleDetailView(style: style, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .styleDetail(let styleID):
      InstalledStyleDetailView(styleID: styleID, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .stylePrompt(let styleID, let styleName, let initialSegment):
      StylePromptViewerView(
        styleID: styleID,
        styleName: styleName,
        initialSegment: initialSegment,
        styleLibrary: styleLibrary,
        dialogAPI: dialogAPI
      )
    case .translation:
      StyleTranslationSettingsView(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .account:
      AccountSettingsView(controller: controller, accountSettings: accountSettings, dialogAPI: dialogAPI)
    case .speechSettings:
      VoiceSettingsView(controller: controller, router: router, dialogAPI: dialogAPI)
    case .audioEnhancement:
      AudioEnhancementView(controller: controller, dialogAPI: dialogAPI)
    case .keyboardSettings:
      KeyboardSettingsView(controller: controller, router: router, dialogAPI: dialogAPI)
    case .keyboardTrial:
      KeyboardTrialView()
    case .keyboardInstallation:
      KeyboardInstallationView(controller: controller)
    case .typingSettings:
      TypingSettingsView(controller: controller, styleLibrary: styleLibrary, router: router, dialogAPI: dialogAPI)
    case .interfacePreferences:
      InterfacePreferencesView(preferences: controller.interfacePreferences, dialogAPI: dialogAPI)
    case .developerMode:
      DeveloperSettingsView(controller: controller, dialogAPI: dialogAPI)
    case .help:
      HelpAboutView(section: .help)
    case .releaseNotes:
      HelpAboutView(section: .releaseNotes)
    case .privacy:
      HelpAboutView(section: .privacy)
    case .licenses:
      HelpAboutView(section: .licenses)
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

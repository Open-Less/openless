import OpenLessShared
import SwiftUI

/// Shared route destination builder used by the native NavigationStack and by the
/// iPad / Duo wide catalog-detail split pane.
struct AppRouteView: View {
  let route: AppRoute
  @ObservedObject var controller: AppController
  let router: AppRouter
  let dialogAPI: DialogAPI
  let zoomNS: Namespace.ID

  var body: some View {
    switch route {
    case .history:
      HistoryScreen(
        content: controller.content,
        providers: controller.providers,
        voice: controller.voice,
        router: router,
        dialogAPI: dialogAPI,
        zoomNS: zoomNS
      )

    case .historyDetail(let entry):
      HistoryDetailView(
        entry: entry,
        content: controller.content,
        providers: controller.providers,
        audioSession: controller.audioSession,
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
      .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .account:
      AccountSettingsScreen(
        account: controller.account,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .speechSettings:
      VoiceSettingsScreen(
        voice: controller.voice,
        providers: controller.providers,
        permissions: controller.permissions,
        router: router,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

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
        permissions: controller.permissions,
        router: router
      )
      .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .keyboardTrial:
      KeyboardTrialView(
        voice: controller.voice,
        preferences: controller.interfacePreferences
      )

    case .keyboardInstallation:
      KeyboardInstallationView(permissions: controller.permissions)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .typingSettings:
      TypingSettingsScreen(voice: controller.voice)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .interfacePreferences:
      InterfacePreferencesScreen(preferences: controller.interfacePreferences)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .developerMode:
      DeveloperSettingsScreen(
        controller: controller,
        providers: controller.providers,
        dialogAPI: dialogAPI
      )
      .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .help:
      HelpAboutScreen(section: .help, router: router)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .releaseNotes:
      HelpAboutScreen(section: .releaseNotes, router: router)

    case .privacy:
      HelpAboutScreen(section: .privacy, router: router)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)

    case .licenses:
      HelpAboutScreen(section: .licenses, router: router)
        .zoomTransitionDestination(id: router.zoomSourceID(for: route), in: zoomNS)
    }
  }
}

extension AppRoute {
  /// Routes that belong to the Settings catalog and can be shown in the wide split pane.
  var isSettingsDetailRoute: Bool {
    switch self {
    case .account, .speechSettings, .audioEnhancement, .keyboardSettings, .keyboardTrial,
         .keyboardInstallation, .typingSettings, .interfacePreferences, .developerMode,
         .help, .releaseNotes, .privacy, .licenses:
      return true
    default:
      return false
    }
  }

  /// Keyboard detail can use the narrow form + thumbnail preview; other details need 408pt.
  var settingsSplitMinimumDetailWidth: CGFloat {
    switch self {
    case .keyboardSettings, .keyboardTrial, .keyboardInstallation:
      return 344
    default:
      return 408
    }
  }
}

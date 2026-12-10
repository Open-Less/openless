import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

/// Thin MainActor UI facade owning `ApplicationServices` and `AppInterfacePreferences`.
/// All business orchestration lives inside the 4 single-responsibility UseCases.
@MainActor
final class AppController: ObservableObject {
  static let shared = AppController()

  private static let developerModeKey = "ol.ios.developerMode"

  @Published private(set) var runtimeID = UUID()
  @Published private(set) var restarting = false
  @Published private(set) var developerMode: Bool
  @Published private(set) var keyboardExtensionStatus: KeyboardExtensionStatus?

  let interfacePreferences: AppInterfacePreferences
  private(set) var services: ApplicationServices

  private var memoryWarningToken: NSObjectProtocol?
  private var bootstrapped = false

  var voice: VoiceSessionUseCase { services.voice }
  var providers: ProviderConfigUseCase { services.providers }
  var content: ContentLibraryUseCase { services.content }
  var account: AccountSyncUseCase { services.account }

  init() {
    let devMode: Bool
    if let stored = UserDefaults.standard.object(forKey: Self.developerModeKey) as? Bool {
      devMode = stored
    } else {
      devMode = true
      UserDefaults.standard.set(true, forKey: Self.developerModeKey)
    }
    self.developerMode = devMode
    self.interfacePreferences = AppInterfacePreferences()
    self.services = ApplicationServices(developerMode: devMode)

    wireInterfaceSync()
    refreshKeyboardExtensionStatus()

    memoryWarningToken = NotificationCenter.default.addObserver(
      forName: UIApplication.didReceiveMemoryWarningNotification,
      object: nil,
      queue: .main
    ) { [weak self] _ in
      Task { @MainActor [weak self] in
        self?.services.handleMemoryWarning()
      }
    }
  }

  func bootstrap() async {
    guard !bootstrapped else { return }
    bootstrapped = true
    refreshKeyboardExtensionStatus()
    await services.bootstrap()
  }

  func handleScenePhaseChanged(_ phase: ScenePhase) {
    switch phase {
    case .active:
      refreshKeyboardExtensionStatus()
      services.handleSceneActiveChanged(isForeground: true)
    case .background, .inactive:
      services.handleSceneActiveChanged(isForeground: false)
    @unknown default:
      break
    }
  }

  @discardableResult
  func handleVoiceDeepLink(_ url: URL) -> Bool {
    services.handleVoiceDeepLink(url)
  }

  func setDeveloperMode(_ enabled: Bool) async {
    guard enabled != developerMode, !restarting else { return }
    developerMode = enabled
    UserDefaults.standard.set(enabled, forKey: Self.developerModeKey)
    await services.providers.refresh()
  }

  func refreshKeyboardExtensionStatus() {
    keyboardExtensionStatus = try? services.mailbox?.value(
      KeyboardExtensionStatus.self,
      for: KeyboardExtensionStatus.mailboxKey
    )
  }

  private func wireInterfaceSync() {
    let mailbox = services.mailbox
    interfacePreferences.attachSyncWriter { prefs in
      guard let mailbox else { return }
      try mailbox.writeInterfacePreferences(prefs)
      SharedContainer.post(.preferencesChanged)
    }
  }
}

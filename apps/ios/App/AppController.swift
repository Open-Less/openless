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

  let interfacePreferences: AppInterfacePreferences
  private(set) var services: ApplicationServices

  private var memoryWarningToken: NSObjectProtocol?
  private var terminateToken: NSObjectProtocol?
  private var bootstrapped = false

  var voice: VoiceSessionUseCase { services.voice }
  var providers: ProviderConfigUseCase { services.providers }
  var content: ContentLibraryUseCase { services.content }
  var account: AccountSyncUseCase { services.account }
  var permissions: IOSPermissionStore { services.permissions }
  var audioSession: AudioSessionCoordinator { services.audioSession }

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

    memoryWarningToken = NotificationCenter.default.addObserver(
      forName: UIApplication.didReceiveMemoryWarningNotification,
      object: nil,
      queue: .main
    ) { [weak self] _ in
      Task { @MainActor [weak self] in
        self?.services.handleMemoryWarning()
      }
    }

    terminateToken = NotificationCenter.default.addObserver(
      forName: UIApplication.willTerminateNotification,
      object: nil,
      queue: .main
    ) { [weak self] _ in
      guard let self else { return }
      MainActor.assumeIsolated {
        self.services.close()
        SharedContainer.closeSharedMailbox(checkpoint: true)
      }
    }
  }

  func bootstrap() async {
    guard !bootstrapped else { return }
    bootstrapped = true
    await services.bootstrap()
  }

  func handleScenePhaseChanged(_ phase: ScenePhase) {
    switch phase {
    case .active:
      services.handleSceneActiveChanged(isForeground: true, isBackground: false)
    case .inactive:
      // A system overlay can make the scene inactive without taking it to the background.
      break
    case .background:
      services.handleSceneActiveChanged(isForeground: false, isBackground: true)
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

  private func wireInterfaceSync() {
    interfacePreferences.attachSyncWriter { prefs in
      try SharedContainer.sharedMailbox().writeInterfacePreferences(prefs)
      SharedContainer.post(.preferencesChanged)
    }
  }
}

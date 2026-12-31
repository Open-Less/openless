import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

/// Thin MainActor UI facade owning `ApplicationServices` and `AppInterfacePreferences`.
/// All business orchestration lives inside the 4 single-responsibility UseCases.
@MainActor
final class AppController: ObservableObject {
  enum DeveloperModeUpdateResult: Equatable {
    case updated(Bool)
    case unchanged
    case busy
  }

  static let shared = AppController()

  private static let developerModeKey = "ol.ios.developerMode"
  private static let defaultDeveloperMode = false

  @Published private(set) var developerMode: Bool
  @Published private(set) var isUpdatingDeveloperMode = false

  let interfacePreferences: AppInterfacePreferences
  let services: ApplicationServices

  private nonisolated(unsafe) var memoryWarningToken: NSObjectProtocol?
  private nonisolated(unsafe) var terminateToken: NSObjectProtocol?

  var voice: VoiceSessionUseCase { services.voice }
  var providers: ProviderConfigUseCase { services.providers }
  var content: ContentLibraryUseCase { services.content }
  var account: AccountSyncUseCase { services.account }
  var permissions: IOSPermissionStore { services.permissions }
  var audioSession: AudioSessionCoordinator { services.audioSession }

  /// True while a dictation/auxiliary session, audio capture, local model preparation/download,
  /// provider mutation/test, or account/sync transaction is active.
  var hasActiveBusinessOperation: Bool {
    services.voice.phase.isBusy
      || services.voice.activeSessionID != nil
      || services.voice.activeAuxiliarySessionID != nil
      || services.voice.isPreparingEngine
      || services.voice.senseVoiceModelStatus.isDownloading
      || services.audioSession.activeRole == .recording
      || services.providers.isMutating
      || services.providers.isTestingChannel
      || services.account.busy
      || services.account.flow != nil
  }

  static func resolvedDeveloperMode(from defaults: any PreferenceStore = UserDefaults.standard) -> Bool {
    guard defaults.object(forKey: developerModeKey) != nil else {
      return defaultDeveloperMode
    }
    return defaults.bool(forKey: developerModeKey)
  }

  init() {
    let devMode = Self.resolvedDeveloperMode()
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

  deinit {
    if let memoryWarningToken {
      NotificationCenter.default.removeObserver(memoryWarningToken)
    }
    if let terminateToken {
      NotificationCenter.default.removeObserver(terminateToken)
    }
  }

  func bootstrap() async {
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

  @discardableResult
  func setDeveloperMode(_ enabled: Bool) async -> DeveloperModeUpdateResult {
    guard !isUpdatingDeveloperMode else { return .busy }
    guard enabled != developerMode else { return .unchanged }
    guard !hasActiveBusinessOperation else { return .busy }

    isUpdatingDeveloperMode = true
    defer { isUpdatingDeveloperMode = false }

    // Rust CoreHost opens the single unified Keychain vault (`primary_v2`) and does not gate
    // runtime commands on `developer_mode`, so switching stays in-process without rebuilding
    // `ApplicationServices`, `CoreBridge`, PiP, or audio resources.
    UserDefaults.standard.set(enabled, forKey: Self.developerModeKey)
    developerMode = enabled
    if enabled {
      await services.providers.refresh()
    }
    return .updated(enabled)
  }

  private func wireInterfaceSync() {
    interfacePreferences.attachSyncWriter { prefs in
      try SharedContainer.sharedMailbox().writeInterfacePreferences(prefs)
      SharedContainer.post(.preferencesChanged)
    }
  }
}

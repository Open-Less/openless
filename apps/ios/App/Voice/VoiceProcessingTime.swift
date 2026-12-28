import Foundation
import UIKit

/// Each recording owns its own background assertion. A late completion or
/// expiration from an earlier recording cannot release a newer one.
@MainActor
final class VoiceProcessingTime: BackgroundProcessingPort {
  private var tasks: [UUID: UIBackgroundTaskIdentifier] = [:]

  func begin(onExpiration: (@MainActor @Sendable () -> Void)? = nil) -> @MainActor () -> Void {
    let token = UUID()
    let release: @MainActor @Sendable () -> Void = { [weak self] in
      guard let id = self?.tasks.removeValue(forKey: token) else { return }
      UIApplication.shared.endBackgroundTask(id)
    }
    let id = UIApplication.shared.beginBackgroundTask(withName: "OpenLessVoiceProcessing") { [weak self] in
      guard let self, let expiredID = self.tasks.removeValue(forKey: token) else { return }
      onExpiration?()
      UIApplication.shared.endBackgroundTask(expiredID)
    }
    if id != .invalid { tasks[token] = id }
    return release
  }

  func endAll() {
    let active = tasks.values
    tasks.removeAll()
    for id in active { UIApplication.shared.endBackgroundTask(id) }
  }
}

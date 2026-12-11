import Foundation
import OpenLessShared
import UIKit

/// Safely returns the user to a known host application after a one-time PiP cold-start handoff
/// using strictly public `UIApplication.shared.open(_:)` URL schemes (`KnownHostAppSchemes`).
///
/// Never relies on private UIKit selectors or private navigation APIs,
/// and excludes state-losing hosts (such as Safari or Claude) so active user state is never wiped.
enum HostAppReturner {
  /// Resolves the allowlisted public resume URL for a host bundle ID, or `nil` when unsafe/unknown.
  static func returnURL(forHostBundleID bundleID: String?) -> URL? {
    KnownHostAppSchemes.returnURL(forHostBundleID: bundleID)
  }

  /// Attempts an immediate public URL scheme return to the given host app.
  @MainActor
  @discardableResult
  static func returnToHost(bundleID: String?) async -> Bool {
    guard let url = returnURL(forHostBundleID: bundleID) else {
      return false
    }
    return await UIApplication.shared.open(url)
  }

  /// Waits up to `maxWaitMilliseconds` for audio capture/PiP readiness using an event-driven
  /// waiter when supplied (zero 50ms polling delay), invokes `onBeforeBackground`, then attempts
  /// a safe public URL scheme return.
  @MainActor
  @discardableResult
  static func scheduleReturn(
    hostBundleID: String?,
    maxWaitMilliseconds: Int = 4_200,
    isRecordingReady: @escaping @MainActor () -> Bool,
    waitUntilReady: (@MainActor (Int) async -> Bool)? = nil,
    onBeforeBackground: @escaping @MainActor () -> Void,
    onManualReturnNeeded: @escaping @MainActor () -> Void
  ) -> Task<Void, Never> {
    Task { @MainActor in
      let ready: Bool
      if let waitUntilReady {
        ready = await waitUntilReady(maxWaitMilliseconds)
      } else {
        let stepMs = 15
        var waited = 0
        while waited < maxWaitMilliseconds && !isRecordingReady() {
          do {
            try await Task.sleep(for: .milliseconds(stepMs))
          } catch {
            return
          }
          waited += stepMs
        }
        ready = isRecordingReady()
      }
      guard !Task.isCancelled else { return }
      guard ready else {
        onManualReturnNeeded()
        return
      }
      onBeforeBackground()
      let opened = await returnToHost(bundleID: hostBundleID)
      if !opened {
        onManualReturnNeeded()
      }
    }
  }
}

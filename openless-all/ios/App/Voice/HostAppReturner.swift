import Foundation
import OpenLessShared
import UIKit

/// Returns the user to the host app after a one-time Mode A cold-start launch.
///
/// Strategy (modeled on `Dictus` & `VivaDicta`):
/// 1. Waits for actual capture/processing readiness, including one first-PCM recovery.
///    It never backgrounds a cold-started host merely because 240 ms elapsed.
/// 2. First attempts public `UIApplication.shared.open(url)` via `KnownHostAppSchemes`
///    (which excludes state-losing hosts like Safari and Claude).
/// 3. If no safe URL scheme exists, falls back to iOS's captured `OLSystemNavigationBackAction`
///    (the system top-left back-to-app action) so Safari/Claude/unknown apps still return cleanly.
/// 4. If neither succeeds, invokes `onManualReturnNeeded` so the UI displays a lightweight banner
///    while recording is already live.
@MainActor
final class HostAppReturner {
  private var pendingTask: Task<Void, Never>?
  private var capturedSystemBack: OLSystemNavigationBackAction?
  private var hasAttemptedForCurrentHandoff = false

  func captureSystemBackAction(expectedBundleID: String?) {
    capturedSystemBack = OLSystemNavigationBackAction.captureExpectedBundleID(expectedBundleID)
  }

  func scheduleReturn(
    hostBundleID: String?,
    isRecordingReady: @escaping @MainActor () -> Bool,
    onBeforeBackground: @escaping @MainActor () -> Void,
    onManualReturnNeeded: @escaping @MainActor () -> Void
  ) {
    pendingTask?.cancel()
    pendingTask = nil
    hasAttemptedForCurrentHandoff = false
    let systemBack = capturedSystemBack ?? OLSystemNavigationBackAction.captureExpectedBundleID(hostBundleID)
    capturedSystemBack = systemBack

    pendingTask = Task { @MainActor [weak self] in
      // The 1.2 s first-frame watchdog may rebuild once. Keep the host foreground
      // through that bounded recovery rather than suspending an unready audio graph.
      let ceilingMs = max(VoiceJumpPolicy.hostReturnRecordingCeilingMs, 2800)
      let stepMs = 50
      var waited = 0
      while waited < ceilingMs && !isRecordingReady() {
        do { try await Task.sleep(for: .milliseconds(stepMs)) } catch { return }
        waited += stepMs
      }
      guard let self, !Task.isCancelled, !self.hasAttemptedForCurrentHandoff else { return }
      self.hasAttemptedForCurrentHandoff = true
      guard isRecordingReady() else {
        self.capturedSystemBack = nil
        onManualReturnNeeded()
        return
      }
      onBeforeBackground()

      if let resumeURL = KnownHostAppSchemes.returnURL(forHostBundleID: hostBundleID) {
        let opened = await UIApplication.shared.open(resumeURL)
        if opened {
          self.capturedSystemBack = nil
          return
        }
      }

      if let systemBack, systemBack.performReturn() {
        self.capturedSystemBack = nil
        return
      }

      self.capturedSystemBack = nil
      onManualReturnNeeded()
    }
  }

  func cancel() {
    pendingTask?.cancel()
    pendingTask = nil
    capturedSystemBack = nil
    hasAttemptedForCurrentHandoff = false
  }
}

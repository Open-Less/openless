import Combine
import Foundation
import OpenLessShared
import UIKit

/// Projects the coordinator's versioned state onto the main actor. Only an
/// explicit foreground action can present a permission sheet.
@MainActor
final class IOSPermissionStore: ObservableObject, PermissionPort {
  @Published private(set) var snapshot: IOSPermissionSnapshot
  @Published private var activeMicrophoneRequests = 0
  @Published private var activeSpeechRequests = 0
  var isRequestingMicrophone: Bool { activeMicrophoneRequests > 0 }
  var isRequestingSpeechRecognition: Bool { activeSpeechRequests > 0 }

  var onSnapshotChanged: (@MainActor (IOSPermissionSnapshot) -> Void)?

  private let coordinator: PermissionCoordinator
  private let settingsOpener: @MainActor () -> Void
  private var observerTask: Task<Void, Never>?
  private var reportExpiry: Task<Void, Never>?
  private var isClosed = false

  init(
    coordinator: PermissionCoordinator,
    initialSnapshot: IOSPermissionSnapshot = .initial(),
    settingsOpener: @escaping @MainActor () -> Void = {
      if let url = URL(string: UIApplication.openSettingsURLString) {
        UIApplication.shared.open(url)
      }
    }
  ) {
    self.coordinator = coordinator
    self.snapshot = initialSnapshot
    self.settingsOpener = settingsOpener
    startObservingCoordinator()
  }

  static func live(speechRecognitionRequired: Bool) -> IOSPermissionStore {
    let probe = AppleSystemPermissionProbe { UIApplication.shared.applicationState == .active }
    let initialMic = probe.queryMicrophoneStatus()
    let initialSpeech: SpeechRecognitionRequirement = speechRecognitionRequired
      ? .required(probe.querySpeechRecognitionStatus())
      : .notRequired
    let initial = IOSPermissionSnapshot(
      microphone: initialMic,
      speechRecognition: initialSpeech,
      keyboardFullAccess: .unknown,
      appGroup: .containerMissing(candidates: SharedContainer.configuredCandidates()),
      updatedAt: Date()
    )
    let coordinator = PermissionCoordinator(
      probe: probe,
      speechRecognitionRequired: speechRecognitionRequired,
      initialSnapshot: initial
    )
    return IOSPermissionStore(coordinator: coordinator, initialSnapshot: initial)
  }

  deinit {
    observerTask?.cancel()
    reportExpiry?.cancel()
  }

  func close() {
    isClosed = true
    reportExpiry?.cancel()
    reportExpiry = nil
    onSnapshotChanged = nil
    observerTask?.cancel()
    observerTask = nil
  }

  // MARK: - Read-Only Refresh & Policy Updates (Never Prompt)

  @discardableResult
  func refresh() async -> IOSPermissionSnapshot {
    guard !isClosed else { return snapshot }
    let next = await coordinator.refresh()
    applySnapshot(next)
    return snapshot
  }

  @discardableResult
  func setSpeechRecognitionRequired(_ required: Bool) async -> IOSPermissionSnapshot {
    guard !isClosed else { return snapshot }
    let next = await coordinator.setSpeechRecognitionRequired(required)
    applySnapshot(next)
    return snapshot
  }

  func queryMicrophoneStatus() async -> SystemPermissionStatus {
    guard !isClosed else { return .unavailable }
    return await coordinator.queryMicrophoneStatus()
  }

  func querySpeechRecognitionStatus() async -> SystemPermissionStatus {
    guard !isClosed else { return .unavailable }
    return await coordinator.querySpeechRecognitionStatus()
  }

  func requestMicrophone() async throws -> SystemPermissionStatus {
    try Task.checkCancellation()
    guard !isClosed, UIApplication.shared.applicationState == .active else { return .unavailable }
    activeMicrophoneRequests += 1
    defer { activeMicrophoneRequests -= 1 }
    let result = try await coordinator.requestMicrophone()
    guard !isClosed else { throw CancellationError() }
    applySnapshot(await coordinator.snapshot())
    return result
  }

  func requestSpeechRecognitionIfRequired() async throws -> SpeechRecognitionRequirement {
    try Task.checkCancellation()
    guard !isClosed, UIApplication.shared.applicationState == .active else { throw CancellationError() }
    activeSpeechRequests += 1
    defer { activeSpeechRequests -= 1 }
    let result = try await coordinator.requestSpeechRecognitionIfRequired()
    guard !isClosed else { throw CancellationError() }
    applySnapshot(await coordinator.snapshot())
    return result
  }

  func openSystemSettings() {
    guard !isClosed else { return }
    settingsOpener()
  }

  private func startObservingCoordinator() {
    observerTask?.cancel()
    let coordinator = self.coordinator
    observerTask = Task { @MainActor [weak self] in
      let stream = await coordinator.snapshots()
      for await next in stream {
        guard let self, !self.isClosed, !Task.isCancelled else { return }
        self.applySnapshot(next)
      }
    }
  }

  private func applySnapshot(_ next: IOSPermissionSnapshot) {
    guard !isClosed, next.revision > snapshot.revision else { return }
    snapshot = next
    onSnapshotChanged?(next)
    reportExpiry?.cancel()
    guard let date = next.keyboardFullAccess.reportedAt else { return }
    let remaining = max(0, KeyboardFullAccessStatus.reportLifetime + date.timeIntervalSinceNow)
    reportExpiry = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(remaining)) } catch { return }
      guard let self, !self.isClosed else { return }
      await self.coordinator.expireKeyboardReport(reportedAt: date)
    }
  }
}

import Foundation

// MARK: - Core iOS Permission Domain Models

/// Authorization state for OS-managed privacy permissions (Microphone and Apple Speech Recognition).
/// Pending (`.notDetermined`), denied, restricted, and unavailable states are strictly distinct
/// from `.granted` and must never be coerced into an authorized state.
public enum SystemPermissionStatus: String, Codable, Equatable, Hashable, Sendable {
  case notDetermined
  case granted
  case denied
  case restricted
  case unavailable

  /// True strictly when the OS reports explicit user authorization.
  public var isGranted: Bool { self == .granted }

  /// True strictly when the system has not prompted the user yet.
  public var canRequest: Bool { self == .notDetermined }

  /// True when the user previously denied permission and must re-enable it in System Settings.
  public var requiresSettingsRedirect: Bool { self == .denied }

  /// True when authorization is blocked by denial, parental/MDM restriction, or unavailability.
  public var isBlocked: Bool {
    switch self {
    case .denied, .restricted, .unavailable:
      return true
    case .notDetermined, .granted:
      return false
    }
  }
}

/// Distinguishes whether Apple Speech Recognition authorization is required for the active ASR engine.
/// SenseVoice local models, cloud ASR channels, and multimodal omni providers do NOT require
/// Apple Speech authorization and remain `.notRequired`.
public enum SpeechRecognitionRequirement: Equatable, Hashable, Sendable {
  case notRequired
  case required(SystemPermissionStatus)

  public var isRequired: Bool {
    if case .required = self { return true }
    return false
  }

  /// Satisfied when Apple Speech is not required, or when required and explicitly `.granted`.
  public var isSatisfied: Bool {
    switch self {
    case .notRequired:
      return true
    case .required(let status):
      return status.isGranted
    }
  }

  public var status: SystemPermissionStatus? {
    if case .required(let status) = self { return status }
    return nil
  }

  public var canRequest: Bool {
    status?.canRequest == true
  }

  public var requiresSettingsRedirect: Bool {
    status?.requiresSettingsRedirect == true
  }
}

/// Pure policy determining whether Apple Speech Recognition authorization is required.
public enum SpeechRecognitionPolicy: Sendable {
  public static func requiresAppleSpeechPermission(for engine: LocalSpeechEngineKind) -> Bool {
    engine == .appleSpeechAnalyzer
  }

  /// Evaluates Apple Speech permission strictly from the resolved ASR channel protocol.
  /// Returns `false` in Omni mode or when no active ASR protocol is selected (e.g. all disabled).
  public static func requiresAppleSpeechPermission(
    activeASRProviderType: String?,
    usesOmni: Bool
  ) -> Bool {
    guard !usesOmni else { return false }
    guard let providerType = activeASRProviderType?.trimmingCharacters(in: .whitespacesAndNewlines),
          !providerType.isEmpty else {
      return false
    }
    return LocalSpeechEngineKind.from(providerID: providerType) == .appleSpeechAnalyzer
  }

  /// Legacy compatibility helper for callers that only have a bare provider identifier without
  /// separate protocol metadata.
  public static func requiresAppleSpeechPermission(
    activeASRProviderID: String,
    usesOmni: Bool
  ) -> Bool {
    requiresAppleSpeechPermission(activeASRProviderType: activeASRProviderID, usesOmni: usesOmni)
  }
}

/// Keyboard extension Full Access state.
///
/// iOS exposes `UIInputViewController.hasFullAccess` exclusively inside the keyboard extension
/// process. The host app must NEVER guess or fabricate this status; it may only project reports
/// written by the keyboard extension into the shared App Group Mailbox.
public enum KeyboardFullAccessStatus: Equatable, Hashable, Sendable {
  public static let heartbeatInterval: TimeInterval = 60
  public static let reportLifetime = heartbeatInterval * 2


  /// No report from the keyboard extension is available (either not yet opened or App Group unreachable).
  case unknown
  /// The keyboard extension explicitly reported `hasFullAccess == true`.
  case granted(reportedAt: Date)
  /// The keyboard extension explicitly reported `hasFullAccess == false`.
  case denied(reportedAt: Date)

  public var isGranted: Bool {
    if case .granted = self { return true }
    return false
  }

  public var isDenied: Bool {
    if case .denied = self { return true }
    return false
  }

  public var isKnown: Bool {
    self != .unknown
  }

  public var reportedAt: Date? {
    switch self {
    case .unknown:
      return nil
    case .granted(let date), .denied(let date):
      return date
    }
  }

  /// Derives host-visible Full Access status strictly from an extension-authored report
  /// and verified App Group reachability. Never synthesizes `.granted` or `.denied` without a report.
  public static func fromExtensionReport(
    _ report: KeyboardExtensionStatus?,
    appGroup: AppGroupReachability,
    now: Date
  ) -> KeyboardFullAccessStatus {
    // Revocation also removes the extension's write access. The host can only
    // report a recent observation, never infer a live grant from an old record.
    guard appGroup.isReachable, let report,
          (0..<reportLifetime).contains(now.timeIntervalSince(report.lastActiveAt)) else {
      return .unknown
    }
    return report.hasFullAccess
      ? .granted(reportedAt: report.lastActiveAt)
      : .denied(reportedAt: report.lastActiveAt)
  }
}

/// Reachability of the shared App Group container and its IPC storage.
/// Kept strictly orthogonal from `KeyboardFullAccessStatus`.
public enum AppGroupReachability: Equatable, Hashable, Sendable {
  case reachable(identifier: String)
  case containerMissing(candidates: [String])
  case storageUnavailable(identifier: String, reason: String)

  public var isReachable: Bool {
    if case .reachable = self { return true }
    return false
  }

  public var identifier: String? {
    switch self {
    case .reachable(let identifier), .storageUnavailable(let identifier, _):
      return identifier
    case .containerMissing:
      return nil
    }
  }
}

/// Unified read-only snapshot across all four native iOS permission/capability dimensions.
public struct IOSPermissionSnapshot: Equatable, Sendable {
  public var microphone: SystemPermissionStatus
  public var speechRecognition: SpeechRecognitionRequirement
  public var keyboardFullAccess: KeyboardFullAccessStatus
  public var appGroup: AppGroupReachability
  public internal(set) var revision: UInt64 = 0
  public var updatedAt: Date

  public init(
    microphone: SystemPermissionStatus,
    speechRecognition: SpeechRecognitionRequirement,
    keyboardFullAccess: KeyboardFullAccessStatus,
    appGroup: AppGroupReachability,
    updatedAt: Date = Date()
  ) {
    self.microphone = microphone
    self.speechRecognition = speechRecognition
    self.keyboardFullAccess = keyboardFullAccess
    self.appGroup = appGroup
    self.updatedAt = updatedAt
  }

  public static func initial(
    speechRecognitionRequired: Bool = false,
    updatedAt: Date = .distantPast
  ) -> IOSPermissionSnapshot {
    IOSPermissionSnapshot(
      microphone: .notDetermined,
      speechRecognition: speechRecognitionRequired ? .required(.notDetermined) : .notRequired,
      keyboardFullAccess: .unknown,
      appGroup: .containerMissing(candidates: []),
      updatedAt: updatedAt
    )
  }

  /// True strictly when microphone permission is `.granted`.
  public var isMicrophoneGranted: Bool { microphone.isGranted }

  /// True when Apple Speech is not required or is explicitly `.granted`.
  public var isSpeechRecognitionSatisfied: Bool { speechRecognition.isSatisfied }

  /// True when the shared App Group container and IPC storage are reachable.
  public var isAppGroupReachable: Bool { appGroup.isReachable }

  /// True strictly when the keyboard extension has explicitly reported `hasFullAccess == true`
  /// and the App Group is reachable.
  public var isKeyboardFullAccessConfirmed: Bool {
    appGroup.isReachable && keyboardFullAccess.isGranted
  }

  /// True when host hardware audio capture is authorized without needing an interactive prompt.
  public var isCaptureAuthorized: Bool { microphone.isGranted }

  /// True when both microphone capture and active speech engine authorization are satisfied.
  public var isRecognitionAuthorized: Bool {
    microphone.isGranted && speechRecognition.isSatisfied
  }

  /// Semantic equality across the four permission dimensions, ignoring `updatedAt`.
  public func hasSamePermissionStates(as other: IOSPermissionSnapshot) -> Bool {
    microphone == other.microphone
      && speechRecognition == other.speechRecognition
      && keyboardFullAccess == other.keyboardFullAccess
      && appGroup == other.appGroup
  }
}

// MARK: - Reconciliation & Heartbeat Policies

public enum SystemPermissionReconciler: Sendable {
  /// Reconciles the boolean callback from `AVAudioApplication.requestRecordPermission()` /
  /// `AVAudioSession.requestRecordPermission(_:)` with a fresh read-only status query.
  /// Never turns denial, restriction, unavailability, or unanswered prompts into `.granted`.
  public static func reconcileMicrophoneAfterRequest(
    callbackGranted: Bool,
    rereadStatus: SystemPermissionStatus
  ) -> SystemPermissionStatus {
    switch rereadStatus {
    case .granted:
      return .granted
    case .denied:
      return .denied
    case .restricted:
      return .restricted
    case .unavailable:
      return .unavailable
    case .notDetermined:
      // If the callback returned `true` right before the OS property settled, honor `.granted`;
      // if `false` while still `.notDetermined` (e.g. prompt interrupted), remain `.notDetermined`
      // so the next attempt can cleanly recover without forging `.granted`.
      return callbackGranted ? .granted : .notDetermined
    }
  }

  /// Reconciles a post-request permission status with a fresh read-only OS query.
  /// Any explicit denial, restriction, or unavailability reported on reread always wins
  /// over a stale `.granted` callback.
  public static func reconcileAfterRequest(
    reportedStatus: SystemPermissionStatus,
    rereadStatus: SystemPermissionStatus
  ) -> SystemPermissionStatus {
    switch rereadStatus {
    case .denied, .restricted, .unavailable:
      return rereadStatus
    case .granted:
      return .granted
    case .notDetermined:
      return reportedStatus
    }
  }

  /// Determines whether the keyboard extension should write a `KeyboardExtensionStatus` heartbeat
  /// to the App Group Mailbox. Never allows writing when `hasFullAccess == false`.
  public static func shouldWriteKeyboardExtensionHeartbeat(
    existing: KeyboardExtensionStatus?,
    hasFullAccess: Bool,
    now: Date = Date(),
    throttleSeconds: TimeInterval = KeyboardFullAccessStatus.heartbeatInterval
  ) -> Bool {
    guard hasFullAccess else { return false }
    guard let existing, existing.hasFullAccess else { return true }
    let age = now.timeIntervalSince(existing.lastActiveAt)
    return age < 0 || age >= throttleSeconds
  }
}

// MARK: - Unified Permission Probe & Coalescing Coordinator

/// Platform adapter boundary injected into `PermissionCoordinator`.
/// Query methods MUST be strictly read-only: never present prompts, never open capture hardware.
public protocol PermissionProbing: Sendable {
  func queryMicrophoneStatus() -> SystemPermissionStatus
  func requestMicrophoneAuthorization() async throws -> SystemPermissionStatus
  func querySpeechRecognitionStatus() -> SystemPermissionStatus
  func requestSpeechRecognitionAuthorization() async throws -> SystemPermissionStatus
  func queryAppGroupAndKeyboardReport() async -> (appGroup: AppGroupReachability, keyboardReport: KeyboardExtensionStatus?)
}

/// Single authoritative iOS permission coordinator providing:
/// 1. Side-effect-free read-only queries (`refresh`, `snapshot`, `query*`) that NEVER prompt or record.
/// 2. Coalesced active requests (`requestMicrophone`, `requestSpeechRecognition*`) so concurrent
///    callers share ONE underlying OS prompt.
/// 3. Cancellation-safe and failure-recoverable request execution: a cancelling caller wakes
///    immediately without aborting sibling waiters, and failures or unanswered prompts never forge
///    `.granted` and always allow clean retry.
/// 4. Reactive `AsyncStream<IOSPermissionSnapshot>` updates for lifecycle- and action-driven UI.
public actor PermissionCoordinator {
  private enum RequestKind: Hashable, Sendable {
    case microphone
    case speechRecognition
  }

  private struct InFlightRequest: Sendable {
    let id: UUID
    var task: Task<Void, Never>?
    var waiters: [UUID: CheckedContinuation<SystemPermissionStatus, Error>] = [:]
  }

  private let probe: any PermissionProbing
  private let clock: @Sendable () -> Date
  private var speechRecognitionRequired: Bool
  private var currentSnapshot: IOSPermissionSnapshot
  private var refreshRevision: UInt64 = 0
  private var requests: [RequestKind: InFlightRequest] = [:]
  private var observers: [UUID: AsyncStream<IOSPermissionSnapshot>.Continuation] = [:]

  public init(
    probe: any PermissionProbing,
    speechRecognitionRequired: Bool = false,
    initialSnapshot: IOSPermissionSnapshot? = nil,
    clock: @escaping @Sendable () -> Date = { Date() }
  ) {
    self.probe = probe
    self.clock = clock
    self.speechRecognitionRequired = speechRecognitionRequired
    self.currentSnapshot = initialSnapshot ?? .initial(speechRecognitionRequired: speechRecognitionRequired)
  }

  deinit {
    for request in requests.values {
      request.task?.cancel()
      for continuation in request.waiters.values {
        continuation.resume(throwing: CancellationError())
      }
    }
    for continuation in observers.values {
      continuation.finish()
    }
  }

  // MARK: - Read-Only Observation & Queries (Never Prompt)

  public func snapshot() -> IOSPermissionSnapshot {
    currentSnapshot
  }

  /// Reactive stream emitting the current snapshot immediately followed by every permission change.
  public func snapshots() -> AsyncStream<IOSPermissionSnapshot> {
    let id = UUID()
    return AsyncStream(bufferingPolicy: .bufferingNewest(1)) { continuation in
      observers[id] = continuation
      continuation.yield(currentSnapshot)
      continuation.onTermination = { [weak self] _ in
        Task { [weak self] in
          await self?.removeObserver(id: id)
        }
      }
    }
  }

  /// Read-only query of current microphone authorization. Never prompts or touches audio hardware.
  @discardableResult
  public func queryMicrophoneStatus() -> SystemPermissionStatus {
    let status = probe.queryMicrophoneStatus()
    applyStatus(status, for: .microphone)
    return status
  }

  /// Read-only query of Apple Speech Recognition authorization. Never prompts.
  /// Updates the published snapshot only when Apple Speech is currently required.
  @discardableResult
  public func querySpeechRecognitionStatus() -> SystemPermissionStatus {
    let status = probe.querySpeechRecognitionStatus()
    if speechRecognitionRequired {
      applyStatus(status, for: .speechRecognition)
    }
    return status
  }

  /// Updates whether the active ASR engine requires Apple Speech authorization and refreshes
  /// the speech dimension without prompting.
  @discardableResult
  public func setSpeechRecognitionRequired(_ required: Bool) -> IOSPermissionSnapshot {
    speechRecognitionRequired = required
    var next = currentSnapshot
    next.speechRecognition = required ? .required(probe.querySpeechRecognitionStatus()) : .notRequired
    next.updatedAt = clock()
    publishIfChanged(next)
    return currentSnapshot
  }

  /// Performs a full side-effect-free refresh across microphone, speech recognition (only if required),
  /// App Group reachability, and keyboard-extension-reported Full Access.
  @discardableResult
  public func refresh() async -> IOSPermissionSnapshot {
    guard !Task.isCancelled else { return currentSnapshot }
    refreshRevision &+= 1
    let revision = refreshRevision
    let (appGroup, keyboardReport) = await probe.queryAppGroupAndKeyboardReport()
    guard revision == refreshRevision, !Task.isCancelled else { return currentSnapshot }
    let mic = probe.queryMicrophoneStatus()
    let speech: SpeechRecognitionRequirement = speechRecognitionRequired
      ? .required(probe.querySpeechRecognitionStatus()) : .notRequired
    let now = clock()
    let keyboard = KeyboardFullAccessStatus.fromExtensionReport(keyboardReport, appGroup: appGroup, now: now)
    let next = IOSPermissionSnapshot(
      microphone: mic,
      speechRecognition: speech,
      keyboardFullAccess: keyboard,
      appGroup: appGroup,
      updatedAt: now
    )
    publishIfChanged(next)
    return currentSnapshot
  }

  // MARK: - Active Requests (Coalesced, Cancellation-Safe & Failure-Recoverable)

  /// Actively requests microphone authorization if `.notDetermined`.
  /// - Concurrent callers share a single OS prompt.
  /// - Already granted, denied, restricted, or unavailable states return immediately without prompting.
  /// - Cancelling a caller's Task immediately throws `CancellationError` without aborting sibling waiters.
  /// - Transient failures never forge `.granted` and leave the coordinator ready for immediate retry.
  public func expireKeyboardReport(reportedAt date: Date) {
    guard currentSnapshot.keyboardFullAccess.reportedAt == date else { return }
    var next = currentSnapshot
    next.keyboardFullAccess = .unknown
    next.updatedAt = clock()
    publishIfChanged(next)
  }

  public func requestMicrophone() async throws -> SystemPermissionStatus {
    try await performCoalescedRequest(.microphone)
  }

  /// Requests Apple Speech Recognition authorization ONLY when the active engine requires it.
  /// When not required (SenseVoice, Cloud ASR, Omni), returns `.notRequired` with zero OS prompts.
  public func requestSpeechRecognitionIfRequired() async throws -> SpeechRecognitionRequirement {
    try Task.checkCancellation()
    guard speechRecognitionRequired else {
      var next = currentSnapshot
      next.speechRecognition = .notRequired
      next.updatedAt = clock()
      publishIfChanged(next)
      return .notRequired
    }
    let status = try await performCoalescedRequest(.speechRecognition)
    return speechRecognitionRequired ? .required(status) : .notRequired
  }

  private func performCoalescedRequest(_ kind: RequestKind) async throws -> SystemPermissionStatus {
    try Task.checkCancellation()
    if requests[kind] == nil {
      let current = queryStatusSync(for: kind)
      applyStatus(current, for: kind)
      guard current == .notDetermined else { return current }
    }
    let waiter = UUID()
    let id = requests[kind]?.id ?? UUID()
    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        guard !Task.isCancelled else {
          continuation.resume(throwing: CancellationError())
          return
        }
        if requests[kind] != nil {
          requests[kind]?.waiters[waiter] = continuation
          return
        }
        var request = InFlightRequest(id: id)
        request.waiters[waiter] = continuation
        request.task = Task { [weak self, probe] in
          let outcome: Result<SystemPermissionStatus, Error>
          do {
            try Task.checkCancellation()
            switch kind {
            case .microphone:
              outcome = .success(try await probe.requestMicrophoneAuthorization())
            case .speechRecognition:
              outcome = .success(try await probe.requestSpeechRecognitionAuthorization())
            }
          } catch {
            outcome = .failure(error)
          }
          await self?.completeInFlight(requestID: id, kind: kind, outcome: outcome)
        }
        requests[kind] = request
      }
    } onCancel: {
      Task { await self.cancelWaiter(waiter, requestID: id, kind: kind) }
    }
  }

  private func completeInFlight(
    requestID: UUID,
    kind: RequestKind,
    outcome: Result<SystemPermissionStatus, Error>
  ) {
    guard let request = requests[kind], request.id == requestID else { return }

    let finalizedOutcome: Result<SystemPermissionStatus, Error>
    switch outcome {
    case .success(let reported):
      let reread = queryStatusSync(for: kind)
      let reconciled = SystemPermissionReconciler.reconcileAfterRequest(
        reportedStatus: reported,
        rereadStatus: reread
      )
      applyStatus(reconciled, for: kind)
      finalizedOutcome = .success(reconciled)
    case .failure(let error):
      let reread = queryStatusSync(for: kind)
      applyStatus(reread, for: kind)
      finalizedOutcome = .failure(error)
    }

    requests[kind] = nil
    for continuation in request.waiters.values {
      continuation.resume(with: finalizedOutcome)
    }
  }

  private func cancelWaiter(_ waiterID: UUID, requestID: UUID, kind: RequestKind) {
    guard var request = requests[kind], request.id == requestID else { return }
    guard let continuation = request.waiters.removeValue(forKey: waiterID) else { return }
    if request.waiters.isEmpty { request.task?.cancel() }
    requests[kind] = request
    continuation.resume(throwing: CancellationError())
  }

  private func queryStatusSync(for kind: RequestKind) -> SystemPermissionStatus {
    switch kind {
    case .microphone:
      return probe.queryMicrophoneStatus()
    case .speechRecognition:
      return probe.querySpeechRecognitionStatus()
    }
  }

  private func applyStatus(_ status: SystemPermissionStatus, for kind: RequestKind) {
    var next = currentSnapshot
    switch kind {
    case .microphone:
      next.microphone = status
    case .speechRecognition:
      if speechRecognitionRequired {
        next.speechRecognition = .required(status)
      }
    }
    next.updatedAt = clock()
    publishIfChanged(next)
  }

  private func publishIfChanged(_ next: IOSPermissionSnapshot) {
    guard !currentSnapshot.hasSamePermissionStates(as: next) else { return }
    var next = next
    next.revision = currentSnapshot.revision &+ 1
    currentSnapshot = next
    for continuation in observers.values {
      continuation.yield(next)
    }
  }

  private func removeObserver(id: UUID) {
    observers.removeValue(forKey: id)
  }
}

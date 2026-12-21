import Foundation
import OpenLessShared
@testable import OpenLess

@MainActor
final class MockCoreControlPort: CoreControlPort {
  struct RecordedCall {
    let action: String
    let payload: [String: Any]
  }

  struct RecordedReply {
    let requestID: String
    let ok: Bool
    let value: [String: Any]?
    let error: String?
  }

  var calls: [RecordedCall] = []
  var replies: [RecordedReply] = []
  var fedPCM: [(session: String, data: Data)] = []
  var handlers: [String: @MainActor ([String: Any]) async throws -> Data] = [:]
  var onReply: (@MainActor (RecordedReply) -> Void)?

  func control(_ payload: [String: Any]) async throws -> Data {
    let action = payload["action"] as? String ?? ""
    calls.append(RecordedCall(action: action, payload: payload))
    if let handler = handlers[action] {
      return try await handler(payload)
    }
    return Data("{}".utf8)
  }

  func reply(requestID: String, ok: Bool, value: [String: Any]?, error: String?) {
    let recorded = RecordedReply(requestID: requestID, ok: ok, value: value, error: error)
    replies.append(recorded)
    onReply?(recorded)
  }

  func feedPCM(session: String, data: Data) {
    fedPCM.append((session: session, data: data))
  }
}

@MainActor
final class MockVoiceMailboxPort: VoiceMailboxPort, ContentMailboxPort {
  var capabilitiesHistory: [KeyboardVoiceCapabilities] = []
  var runtimeSummaries: [ProviderRuntimeSummary] = []
  var hostStatuses: [VoiceHostStatus] = []
  var storedInsertions: [InsertionRequest] = []
  var pendingCommand: VoiceIPCCommand?
  var preferences = KeyboardPreferences()
  var publishedVocabSnapshots: [VocabularySnapshot] = []

  func currentCapabilities() throws -> KeyboardVoiceCapabilities? {
    capabilitiesHistory.last
  }

  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
    capabilitiesHistory.append(capabilities)
  }

  func publishProviderRuntime(_ runtime: ProviderRuntimeSummary) throws {
    runtimeSummaries.append(runtime)
  }

  func publishHostStatus(_ status: VoiceHostStatus) throws {
    hostStatuses.append(status)
  }

  func storeInsertion(_ insertion: InsertionRequest) throws {
    storedInsertions.append(insertion)
  }

  func consumeCommand(id: UUID?) throws -> VoiceIPCCommand? {
    defer { pendingCommand = nil }
    return pendingCommand
  }

  func loadPreferences() throws -> KeyboardPreferences {
    preferences
  }

  func savePreferences(_ preferences: KeyboardPreferences) throws {
    self.preferences = preferences
  }

  func publishVocabulary(_ snapshot: VocabularySnapshot) throws {
    publishedVocabSnapshots.append(snapshot)
  }
}

@MainActor
final class MockHostLivenessPort: HostLivenessPort {
  struct Beat: Equatable {
    let foreground: Bool
    let pipActive: Bool
    let captureReady: Bool
    let activeSessionID: UUID?
  }

  var beats: [Beat] = []
  var inactiveCount = 0

  func publishHeartbeat(
    foreground: Bool,
    pipActive: Bool,
    captureReady: Bool,
    activeSessionID: UUID?
  ) {
    beats.append(Beat(foreground: foreground, pipActive: pipActive, captureReady: captureReady, activeSessionID: activeSessionID))
  }

  func markInactive() {
    inactiveCount += 1
  }
}

@MainActor
final class MockAudioRuntimePort: AudioRuntimePort {
  var isAvailable = true
  var isPiPSupported = true
  var isPiPActive = false
  var pipStatusTitle: String { isPiPActive ? "已就绪" : "未开启" }

  var startCount = 0
  var stopCount = 0
  var cancelCount = 0
  var displayedPhases: [VoicePhase] = []
  var capturedOnPCM: (@Sendable (Data) -> Void)?
  var capturedOnLevel: (@Sendable (Float) -> Void)?
  var shouldFailStart: Error?
  var onStartCapture: (@MainActor () async -> Void)?

  func activatePiP() { isPiPActive = true }
  func deactivatePiP() { isPiPActive = false }

  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void
  ) async throws {
    startCount += 1
    await onStartCapture?()
    if let shouldFailStart { throw shouldFailStart }
    capturedOnPCM = onPCM
    capturedOnLevel = onLevel
    onElapsed(0.1)
  }

  func stopCaptureAndDrain() async { stopCount += 1 }
  func cancelCapture() async { cancelCount += 1 }
  func updatePiPVisual(phase: VoicePhase) { displayedPhases.append(phase) }
}

@MainActor
final class MockNativeSpeechPort: NativeSpeechPort {
  var nextAvailability: SpeechEngineAvailabilityState = .ready
  var nextTranscript = "测试转写文本"
  var senseVoiceInstallStatusValue: SenseVoiceModelInstallStatus = .notInstalled(expectedBytes: 239_913_642)
  var prepareCount = 0
  var invalidateCount = 0
  var memoryWarningCount = 0
  var downloadCount = 0
  var deleteCount = 0
  var prewarmCount = 0
  var cancelPrewarmCount = 0
  var closeCount = 0
  var backgroundSuspendedHistory: [Bool] = []
  var startedSessions: [(id: UUID, engine: LocalSpeechEngineKind, locale: Locale)] = []
  var lastHotwords: [String] = []
  var cancelledSessions: [UUID] = []
  var prepareHandler: (@MainActor (LocalSpeechEngineKind, Locale, Bool) async throws -> Void)?
  var startHandler: (@MainActor (UUID, LocalSpeechEngineKind, Locale, [String]) async throws -> Void)?
  var deleteHandler: (@MainActor () async throws -> Void)?
  var finishHandler: (@MainActor (UUID) async throws -> String)?
  var cancelHandler: (@MainActor (UUID) async -> Void)?

  func availability(for engine: LocalSpeechEngineKind, locale: Locale) async -> SpeechEngineAvailabilityState {
    nextAvailability
  }

  func prepareEngine(
    _ engine: LocalSpeechEngineKind,
    locale: Locale,
    allowDownload: Bool,
    onProgress: (@MainActor @Sendable (Double) -> Void)?
  ) async throws {
    prepareCount += 1
    if let prepareHandler {
      try await prepareHandler(engine, locale, allowDownload)
    }
    onProgress?(1.0)
    nextAvailability = .ready
  }

  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus {
    senseVoiceInstallStatusValue
  }

  func prewarmSenseVoiceIfInstalled() async {
    prewarmCount += 1
  }

  func cancelSenseVoicePrewarm() {
    cancelPrewarmCount += 1
  }

  func setBackgroundSuspended(_ suspended: Bool) {
    backgroundSuspendedHistory.append(suspended)
  }

  func startSession(
    id: UUID,
    engine: LocalSpeechEngineKind,
    locale: Locale,
    hotwords: [String],
    onPartial: @escaping @Sendable (String) -> Void
  ) async throws {
    startedSessions.append((id, engine, locale))
    lastHotwords = hotwords
    if let startHandler {
      try await startHandler(id, engine, locale, hotwords)
    }
    onPartial("部分")
  }

  func downloadSenseVoiceModel(
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws {
    downloadCount += 1
  }

  func deleteSenseVoiceModel() async throws {
    deleteCount += 1
    if let deleteHandler {
      try await deleteHandler()
    }
  }

  func finishSession(id: UUID) async throws -> String {
    if let finishHandler {
      return try await finishHandler(id)
    }
    return nextTranscript
  }

  func cancelSession(id: UUID) async {
    cancelledSessions.append(id)
    if let cancelHandler {
      await cancelHandler(id)
    }
  }

  func invalidatePreparation() async {
    invalidateCount += 1
  }

  func handleMemoryWarning() async {
    memoryWarningCount += 1
  }

  func close() async {
    closeCount += 1
  }
}

@MainActor
final class MockStagedAudioPort: StagedAudioPort {
  var files: [String: URL] = [:]
  var removedURLs: [URL] = []
  var didRemove: (() -> Void)?

  func resolveStagedAudioURL(filename: String) -> URL? {
    files[filename]
  }

  func removeStagedAudio(at url: URL) {
    removedURLs.append(url)
    didRemove?()
  }
}

@MainActor
final class MockAccountIdentityCachePort: AccountIdentityCachePort {
  var cached: AccountStatus?
  var clearCount = 0

  func load() -> AccountStatus? { cached }
  func save(_ status: AccountStatus) { cached = status }
  func clear() {
    cached = nil
    clearCount += 1
  }
}

@MainActor
final class MockPermissionPort: PermissionPort {
  var snapshot: IOSPermissionSnapshot
  var isRequestingMicrophone = false
  var isRequestingSpeechRecognition = false

  var refreshCount = 0
  var microphoneRequestCount = 0
  var speechQueryCount = 0
  var speechRequestCount = 0
  var openSettingsCount = 0

  var nextMicrophoneRequestResult: Result<SystemPermissionStatus, Error>?
  var nextSpeechRequestResult: Result<SystemPermissionStatus, Error>?

  init(
    microphone: SystemPermissionStatus = .granted,
    speechRecognition: SpeechRecognitionRequirement = .required(.granted),
    keyboardFullAccess: KeyboardFullAccessStatus = .unknown,
    appGroup: AppGroupReachability = .reachable(identifier: "group.test.openless")
  ) {
    self.snapshot = IOSPermissionSnapshot(
      microphone: microphone,
      speechRecognition: speechRecognition,
      keyboardFullAccess: keyboardFullAccess,
      appGroup: appGroup
    )
  }

  @discardableResult
  func refresh() async -> IOSPermissionSnapshot {
    refreshCount += 1
    return snapshot
  }

  @discardableResult
  func setSpeechRecognitionRequired(_ required: Bool) async -> IOSPermissionSnapshot {
    if required {
      let current = snapshot.speechRecognition.status ?? .notDetermined
      snapshot.speechRecognition = .required(current)
    } else {
      snapshot.speechRecognition = .notRequired
    }
    return snapshot
  }

  func queryMicrophoneStatus() async -> SystemPermissionStatus {
    snapshot.microphone
  }

  func querySpeechRecognitionStatus() async -> SystemPermissionStatus {
    speechQueryCount += 1
    return snapshot.speechRecognition.status ?? .notDetermined
  }

  func requestMicrophone() async throws -> SystemPermissionStatus {
    microphoneRequestCount += 1
    if let next = nextMicrophoneRequestResult {
      let status = try next.get()
      snapshot.microphone = status
      return status
    }
    return snapshot.microphone
  }

  func requestSpeechRecognitionIfRequired() async throws -> SpeechRecognitionRequirement {
    guard snapshot.speechRecognition.isRequired else { return .notRequired }
    let status = try await requestSpeechRecognition()
    return .required(status)
  }

  func requestSpeechRecognition() async throws -> SystemPermissionStatus {
    speechRequestCount += 1
    if let next = nextSpeechRequestResult {
      let status = try next.get()
      if snapshot.speechRecognition.isRequired {
        snapshot.speechRecognition = .required(status)
      }
      return status
    }
    return snapshot.speechRecognition.status ?? .notDetermined
  }

  func openSystemSettings() {
    openSettingsCount += 1
  }
}

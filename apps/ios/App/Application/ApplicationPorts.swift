import Foundation
import OpenLessShared

// MARK: - CoreHost Control Port

@MainActor
protocol CoreControlPort: AnyObject, Sendable {
  func control(_ payload: [String: Any]) async throws -> Data
  func send(action: String, payload: [String: Any]) async throws -> Data
  func reply(requestID: String, ok: Bool, value: [String: Any]?, error: String?)
  func feedPCM(session: String, data: Data)
  func makePCMFeeder() -> CorePCMFeeder?
}

extension CoreControlPort {
  func makePCMFeeder() -> CorePCMFeeder? { nil }

  func send(action: String, payload: [String: Any] = [:]) async throws -> Data {
    var body = payload
    body["action"] = action
    return try await control(body)
  }
}

extension CoreBridge: CoreControlPort {}

// MARK: - App Group Mailbox & Darwin IPC Ports

@MainActor
protocol VoiceMailboxPort: AnyObject, Sendable {
  func currentCapabilities() throws -> KeyboardVoiceCapabilities?
  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws
  func publishProviderRuntime(_ runtime: ProviderRuntimeSummary) throws
  func publishHostStatus(_ status: VoiceHostStatus) throws
  func storeInsertion(_ insertion: InsertionRequest) throws
  func consumeCommand(id: UUID?) throws -> VoiceIPCCommand?
  func loadPreferences() throws -> KeyboardPreferences
  func savePreferences(_ preferences: KeyboardPreferences) throws
  func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord]
}

extension VoiceMailboxPort {
  func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord] { [] }
}

@MainActor
protocol ContentMailboxPort: AnyObject, Sendable {
  func currentVocabularyGeneration() throws -> UInt64
  func publishVocabulary(_ snapshot: VocabularySnapshot) throws
  func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws
  func currentKeyboardSelectionOverride() throws -> KeyboardSelectionOverride?
  func clearKeyboardSelectionOverride(matchingID: UUID) throws
}

extension ContentMailboxPort {
  func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {}
  func currentVocabularyGeneration() throws -> UInt64 { 0 }
  func currentKeyboardSelectionOverride() throws -> KeyboardSelectionOverride? { nil }
  func clearKeyboardSelectionOverride(matchingID: UUID) throws {}
}

@MainActor
protocol HostLivenessPort: AnyObject, Sendable {
  func publishHeartbeat(
    foreground: Bool,
    pipActive: Bool,
    captureReady: Bool,
    activeSessionID: UUID?
  )
  func markInactive()
}

// MARK: - Unified Native iOS Permission Port

@MainActor
protocol PermissionPort: AnyObject, Sendable {
  var snapshot: IOSPermissionSnapshot { get }
  var isRequestingMicrophone: Bool { get }
  var isRequestingSpeechRecognition: Bool { get }

  @discardableResult
  func refresh() async -> IOSPermissionSnapshot
  @discardableResult
  func setSpeechRecognitionRequired(_ required: Bool) async -> IOSPermissionSnapshot
  func queryMicrophoneStatus() async -> SystemPermissionStatus
  func querySpeechRecognitionStatus() async -> SystemPermissionStatus
  func requestMicrophone() async throws -> SystemPermissionStatus
  func requestSpeechRecognitionIfRequired() async throws -> SpeechRecognitionRequirement
  func openSystemSettings()
}

extension SystemPermissionStatus {
  func requireMicrophone() throws {
    switch self {
    case .granted: return
    case .notDetermined: throw VoiceFailure.authorizationPending
    case .denied: throw VoiceFailure.microphonePermissionDenied
    case .restricted, .unavailable: throw VoiceFailure.microphonePermissionRestricted
    }
  }

  func requireSpeechRecognition() throws {
    switch self {
    case .granted: return
    case .notDetermined: throw VoiceFailure.authorizationPending
    case .denied: throw VoiceFailure.speechPermissionDenied
    case .restricted, .unavailable: throw VoiceFailure.speechPermissionRestricted
    }
  }
}

// MARK: - Hardware Audio, PiP, Staged Audio & Local Speech Ports

nonisolated enum SpeechEngineAvailabilityState: Equatable, Sendable {
  case ready
  case needsDownload
  case needsPermission(SystemPermissionStatus)
  case unavailable(String)

  var isReady: Bool { self == .ready }
}

nonisolated enum SenseVoiceModelInstallStatus: Equatable, Sendable {
  case notInstalled(expectedBytes: Int64)
  case downloading(bytesDownloaded: Int64, totalBytes: Int64)
  case installed(sizeBytes: Int64)

  var isInstalled: Bool {
    if case .installed = self { return true }
    return false
  }

  var isDownloading: Bool {
    if case .downloading = self { return true }
    return false
  }
}

@MainActor
protocol NativeSpeechPort: AnyObject, Sendable {
  func availability(for engine: LocalSpeechEngineKind, locale: Locale) async -> SpeechEngineAvailabilityState
  func prepareEngine(
    _ engine: LocalSpeechEngineKind,
    locale: Locale,
    allowDownload: Bool,
    onProgress: (@MainActor @Sendable (Double) -> Void)?
  ) async throws
  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus
  func downloadSenseVoiceModel(
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws
  func cancelSenseVoiceDownload() async
  func deleteSenseVoiceModel() async throws
  func prewarmSenseVoiceIfInstalled() async
  func startSession(
    id: UUID,
    engine: LocalSpeechEngineKind,
    locale: Locale,
    hotwords: [String],
    onPartial: @escaping @Sendable (String) -> Void
  ) async throws
  func feedPCM(sessionID: UUID, data: Data)
  func finishSession(id: UUID) async throws -> String
  func cancelSession(id: UUID) async
  func invalidatePreparation() async
  func setChineseScriptPreference(_ preference: ChineseScriptPreference)
}

extension NativeSpeechPort {
  func prepareEngine(_ engine: LocalSpeechEngineKind, locale: Locale, allowDownload: Bool) async throws {
    try await prepareEngine(engine, locale: locale, allowDownload: allowDownload, onProgress: nil)
  }
  func setChineseScriptPreference(_ preference: ChineseScriptPreference) {}
  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus {
    .notInstalled(expectedBytes: 239_913_642)
  }
  func downloadSenseVoiceModel(
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws {}
  func cancelSenseVoiceDownload() async {}
  func deleteSenseVoiceModel() async throws {}
  func prewarmSenseVoiceIfInstalled() async {}

  func startSession(
    id: UUID,
    engine: LocalSpeechEngineKind,
    locale: Locale,
    onPartial: @escaping @Sendable (String) -> Void
  ) async throws {
    try await startSession(id: id, engine: engine, locale: locale, hotwords: [], onPartial: onPartial)
  }
}

@MainActor
protocol AudioRuntimePort: AnyObject, Sendable {
  var isAvailable: Bool { get }
  var isPiPSupported: Bool { get }
  var isPiPActive: Bool { get }
  var pipStatusTitle: String { get }
  func activatePiP()
  func deactivatePiP()
  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void
  ) async throws
  func stopCaptureAndDrain() async
  func cancelCapture() async
  func updatePiPVisual(phase: VoicePhase)
  func setNoiseReductionEnabled(_ enabled: Bool)
}

extension AudioRuntimePort {
  func setNoiseReductionEnabled(_ enabled: Bool) {}
}

@MainActor
protocol StagedAudioPort: AnyObject, Sendable {
  func resolveStagedAudioURL(filename: String) -> URL?
  func removeStagedAudio(at url: URL)
}

// MARK: - Account Identity Cache Port

@MainActor
protocol AccountIdentityCachePort: AnyObject, Sendable {
  func load() -> AccountStatus?
  func save(_ status: AccountStatus)
  func clear()
}

@MainActor
final class VerifiedAccountCacheAdapter: AccountIdentityCachePort {
  private let senderID = UUID()
  func load() -> AccountStatus? { AccountProfileCache.load() }
  func save(_ status: AccountStatus) { AccountProfileCache.save(status, senderID: senderID) }
  func clear() { AccountProfileCache.clearAll() }
}

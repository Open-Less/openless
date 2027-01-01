import Foundation
import OpenLessShared

/// Fixed-capacity FIFO deduplicating ring used to track recently cancelled session keys
/// without unbounded memory growth over long-lived app sessions.
nonisolated struct BoundedKeyRing<Element: Hashable & Sendable>: Sendable {
  private let capacity: Int
  private var order: [Element] = []
  private var members: Set<Element> = []

  init(capacity: Int) {
    precondition(capacity > 0)
    self.capacity = capacity
  }

  func contains(_ element: Element) -> Bool {
    members.contains(element)
  }

  mutating func insert(_ element: Element) {
    guard members.insert(element).inserted else { return }
    order.append(element)
    if order.count > capacity {
      let evicted = order.removeFirst()
      members.remove(evicted)
    }
  }
}

// MARK: - CoreHost Control Port

@MainActor
protocol CoreControlPort: AnyObject, Sendable {
  func control(_ payload: [String: Any]) async throws -> Data
  func send(action: String, payload: [String: Any]) async throws -> Data
  func reply(requestID: String, ok: Bool, value: [String: Any]?, error: String?)
  func feedPCM(session: String, data: Data)
  func makePCMFeeder() -> PCMFeed?
}

extension CoreControlPort {
  func makePCMFeeder() -> PCMFeed? { nil }

  func send(action: String, payload: [String: Any] = [:]) async throws -> Data {
    var body = payload
    body["action"] = action
    return try await control(body)
  }
}

/// The bridge owns the FFI handle, its lifetime and synchronization.
typealias PCMFeed = @Sendable (_ session: String, _ pcm: Data) -> Void

// MARK: - App Group Mailbox & Darwin IPC Ports

@MainActor
protocol VoiceMailboxPort: AnyObject, Sendable {
  func currentCapabilities() throws -> KeyboardVoiceCapabilities?
  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws
  func publishProviderRuntime(_ runtime: ProviderRuntimeSummary) throws
  func publishHostStatus(_ status: VoiceHostStatus) throws
  func storeInsertion(_ insertion: InsertionRequest, replacing draftID: UUID?) throws
  func polishDraft(_ id: UUID) throws -> InsertionRequest?
  func revokePendingInsertions(forSessionID sessionID: UUID) throws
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
  func cancelSenseVoicePrewarm()
  func setBackgroundSuspended(_ suspended: Bool)
  func startSession(
    id: UUID,
    engine: LocalSpeechEngineKind,
    locale: Locale,
    hotwords: [String],
    onPartial: @escaping @Sendable (String) -> Void
  ) async throws
  func finishSession(id: UUID) async throws -> String
  func cancelSession(id: UUID) async
  func invalidatePreparation() async
  func handleMemoryWarning() async
  func close() async
  func setChineseScriptPreference(_ preference: ChineseScriptPreference)
}

extension NativeSpeechPort {
  func handleMemoryWarning() async { await invalidatePreparation() }
  func close() async { await invalidatePreparation() }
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
  func cancelSenseVoicePrewarm() {}
  func setBackgroundSuspended(_ suspended: Bool) {}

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

/// Minimal durable record for unarchived staged audio stored in App Group Mailbox KV.
/// Excludes absolute paths, error messages, credentials, input targets, and transcripts.
nonisolated struct PersistedStagedAudioRecord: Codable, Equatable, Sendable {
  static let mailboxKey = "voice.recoverableStagedAudios.v1"

  let sessionID: UUID
  let filename: String
  let mode: VoiceIntentMode
  let stylePackID: String?
  let targetLanguage: String?
  let recordedAt: Date

  init(
    sessionID: UUID,
    filename: String,
    mode: VoiceIntentMode,
    stylePackID: String? = nil,
    targetLanguage: String? = nil,
    recordedAt: Date = Date()
  ) {
    self.sessionID = sessionID
    self.filename = filename
    self.mode = mode
    self.stylePackID = Self.sanitized(stylePackID, maxUTF8Bytes: 128)
    self.targetLanguage = Self.sanitized(targetLanguage, maxUTF8Bytes: 64)
    self.recordedAt = recordedAt
  }

  init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    sessionID = try container.decode(UUID.self, forKey: .sessionID)
    filename = try container.decode(String.self, forKey: .filename)
    mode = try container.decode(VoiceIntentMode.self, forKey: .mode)
    stylePackID = Self.sanitized(
      try container.decodeIfPresent(String.self, forKey: .stylePackID),
      maxUTF8Bytes: 128
    )
    targetLanguage = Self.sanitized(
      try container.decodeIfPresent(String.self, forKey: .targetLanguage),
      maxUTF8Bytes: 64
    )
    recordedAt = try container.decode(Date.self, forKey: .recordedAt)
  }

  static func sanitized(_ value: String?, maxUTF8Bytes: Int) -> String? {
    guard let raw = value?.trimmingCharacters(in: .whitespacesAndNewlines),
          !raw.isEmpty,
          raw.utf8.count <= maxUTF8Bytes,
          !raw.contains("\0"),
          !raw.contains(where: \.isNewline)
    else {
      return nil
    }
    return raw
  }
}

@MainActor
protocol StagedAudioPort: AnyObject, Sendable {
  func resolveStagedAudioURL(filename: String) -> URL?
  func removeStagedAudio(at url: URL)
  func loadRecoverableStagedAudios() throws -> [PersistedStagedAudioRecord]
  func saveRecoverableStagedAudios(_ records: [PersistedStagedAudioRecord]) throws
}

// MARK: - Account Identity Cache Port

@MainActor
protocol AccountIdentityCachePort: AnyObject, Sendable {
  func load() -> AccountStatus?
  func save(_ status: AccountStatus)
  func clear()
}

/// Each call returns a release action for exactly this processing request.
@MainActor
protocol BackgroundProcessingPort: AnyObject {
  func begin(onExpiration: (@MainActor @Sendable () -> Void)?) -> @MainActor () -> Void
  func endAll()
}

extension BackgroundProcessingPort {
  func begin() -> @MainActor () -> Void {
    begin(onExpiration: nil)
  }
}

enum SpeechAssetActivity {
  case progress(detail: String, fraction: Double, cancel: (@MainActor () -> Void)? = nil)
  case completed(detail: String)
  case failed(reason: String)
  case dismissed
}

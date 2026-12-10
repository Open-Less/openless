import Foundation

public struct KeyboardVoiceIntent: Codable, Equatable, Sendable {
    public var stylePackID: String
    public var targetLanguage: TargetLanguage?

    public init(stylePackID: String, targetLanguage: TargetLanguage?) {
        self.stylePackID = stylePackID
        self.targetLanguage = targetLanguage
    }
}

public struct InputTarget: Codable, Equatable, Sendable {
    public let documentID: String
    public let before: String?
    public let after: String?

    public init(documentID: String, before: String?, after: String?) {
        self.documentID = documentID
        self.before = before
        self.after = after
    }
}

public struct InsertionRequest: Codable, Equatable, Sendable {
    public let sessionID: String
    public let target: InputTarget
    public let text: String
    public let originalText: String?
    public let styleTitle: String?
    public let secondsSaved: Int

    public init(
        sessionID: String,
        target: InputTarget,
        text: String,
        originalText: String? = nil,
        styleTitle: String? = nil,
        secondsSaved: Int = 0
    ) {
        self.sessionID = sessionID
        self.target = target
        self.text = text
        self.originalText = originalText
        self.styleTitle = styleTitle
        self.secondsSaved = secondsSaved
    }
}

/// Snapshot of active voice capabilities published by the Main App into the App Group Mailbox.
/// Sensitive API keys never appear here — they remain in Keychain.
public struct KeyboardVoiceCapabilities: Codable, Equatable, Sendable {
    public var engine: VoiceEngine
    public var pipeline: ProviderKind
    public var hasActiveASR: Bool
    public var hasActiveLLM: Bool
    public var hasActiveOmni: Bool
    public var activeASRName: String?
    public var activeLLMName: String?
    public var activeOmniName: String?
    public var pipKeepAliveActive: Bool
    public var automaticPolish: Bool
    public var updatedAt: Double

    public init(
        engine: VoiceEngine = .senseVoice,
        pipeline: ProviderKind = .asr,
        hasActiveASR: Bool = false,
        hasActiveLLM: Bool = false,
        hasActiveOmni: Bool = false,
        activeASRName: String? = nil,
        activeLLMName: String? = nil,
        activeOmniName: String? = nil,
        pipKeepAliveActive: Bool = false,
        automaticPolish: Bool = false,
        updatedAt: Double = 0
    ) {
        self.engine = engine
        self.pipeline = pipeline
        self.hasActiveASR = hasActiveASR
        self.hasActiveLLM = hasActiveLLM
        self.hasActiveOmni = hasActiveOmni
        self.activeASRName = activeASRName
        self.activeLLMName = activeLLMName
        self.activeOmniName = activeOmniName
        self.pipKeepAliveActive = pipKeepAliveActive
        self.automaticPolish = automaticPolish
        self.updatedAt = updatedAt
    }

    public var canPolishOrTranslate: Bool {
        hasActiveLLM || hasActiveOmni
    }
}

/// Cross-process command sent between Keyboard Extension and Main App via App Group Mailbox.
public enum VoiceIPCCommandKind: String, Codable, Sendable {
    case startRecording
    case stopRecording
    case cancelRecording
    case acknowledgeInsertion
}

public struct VoiceIPCCommand: Codable, Equatable, Sendable {
    public var id: String
    public var sessionID: String
    public var kind: VoiceIPCCommandKind
    public var intent: KeyboardVoiceIntent?
    public var target: InputTarget?
    public var timestamp: Double

    public init(
        id: String = UUID().uuidString,
        sessionID: String,
        kind: VoiceIPCCommandKind,
        intent: KeyboardVoiceIntent? = nil,
        target: InputTarget? = nil,
        timestamp: Double = Date().timeIntervalSince1970
    ) {
        self.id = id
        self.sessionID = sessionID
        self.kind = kind
        self.intent = intent
        self.target = target
        self.timestamp = timestamp
    }
}

public struct VoiceIPCStatus: Codable, Equatable, Sendable {
    public enum Phase: String, Codable, Sendable {
        case idle, recording, processing, ready, failed, cancelled
    }

    public var sessionID: String
    public var phase: Phase
    public var level: Float
    public var elapsed: Double
    public var insertion: InsertionRequest?
    public var errorMessage: String?
    public var updatedAt: Double

    public init(
        sessionID: String,
        phase: Phase,
        level: Float = 0,
        elapsed: Double = 0,
        insertion: InsertionRequest? = nil,
        errorMessage: String? = nil,
        updatedAt: Double = Date().timeIntervalSince1970
    ) {
        self.sessionID = sessionID
        self.phase = phase
        self.level = level
        self.elapsed = elapsed
        self.insertion = insertion
        self.errorMessage = errorMessage
        self.updatedAt = updatedAt
    }
}

public enum AudioCaptureError: Error, Equatable, Sendable {
    case unavailable
    case permissionDenied
    case invalidAudioFormat
    case firstFrameTimeout
    case alreadyRecording
    case notRecording
    case engineFailed(String)
}

/// Outbound audio capture port. All implementations emit canonical 16 kHz / 16-bit / Mono PCM.
@MainActor public protocol AudioCapturePort: AnyObject {
    var isAvailable: Bool { get }
    func start(
        sessionID: String,
        onPCM: @escaping @Sendable (Data) -> Void,
        onLevel: @escaping @Sendable (Float) -> Void,
        onElapsed: @escaping @Sendable (TimeInterval) -> Void,
        onFailure: @escaping @Sendable (AudioCaptureError) -> Void
    ) throws
    func stopAndDrain() async throws -> Data
    func cancel()
}

public struct VoiceProcessingResult: Equatable, Sendable {
    public let rawTranscript: String
    public let finalText: String
    public let styleTitle: String
    public let secondsSaved: Int

    public init(rawTranscript: String, finalText: String, styleTitle: String, secondsSaved: Int) {
        self.rawTranscript = rawTranscript
        self.finalText = finalText
        self.styleTitle = styleTitle
        self.secondsSaved = secondsSaved
    }
}

public enum VoicePipelineError: Error, Equatable, Sendable {
    case emptyAudio
    case missingProvider(ProviderKind)
    case missingCredential(String)
    case network(String)
    case invalidResponse(String)
    case localEngineUnavailable(String)
}

/// Executes Audio -> ASR -> (LLM Polish / Translate) or Audio -> Omni.
public protocol VoicePipelinePort: Sendable {
    func process(
        pcm16kMono: Data,
        durationSeconds: TimeInterval,
        intent: KeyboardVoiceIntent,
        snapshot: AppSnapshot
    ) async throws -> VoiceProcessingResult
}

public protocol ProviderCredentialStore: Sendable {
    func apiKey(for providerID: String) -> String?
    func setAPIKey(_ key: String?, for providerID: String) throws
}

@MainActor public protocol TextInputPort: AnyObject {
    var inputTarget: InputTarget? { get }
    var contextBefore: String? { get }
    func insert(_ text: String)
    func deleteBackward()
    func moveCursor(by offset: Int)
}

@MainActor public protocol KeyboardVoicePort {
    func start(sessionID: String, intent: KeyboardVoiceIntent, target: InputTarget, level: @escaping (Float) -> Void) throws
    func finish(sessionID: String) async throws -> InsertionRequest
    func claim(_ insertion: InsertionRequest) throws -> Bool
    func acknowledge(sessionID: String)
    func cancel(sessionID: String)
    func releaseResourcesForMemoryPressure()
}

public extension KeyboardVoicePort {
    func claim(_ insertion: InsertionRequest) throws -> Bool { true }
    func releaseResourcesForMemoryPressure() {}
}

@MainActor public protocol ClipboardHistoryPort {
    func entries() -> [String]
    func collect(_ text: String) -> [String]
    func remove(_ text: String) -> [String]
    func clear() -> [String]
}

@MainActor public protocol PredictionPort {
    func candidates(for prefix: String, language: TypingLanguage) -> [String]
    func englishCandidates(before context: String, prefix: String) -> [String]
}

public extension PredictionPort {
    func englishCandidates(before context: String, prefix: String) -> [String] {
        candidates(for: prefix, language: .english)
    }
}

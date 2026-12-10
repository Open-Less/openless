public struct KeyboardVoiceIntent: Equatable, Sendable {
    public var stylePackID: String
    public var targetLanguage: TargetLanguage?

    public init(stylePackID: String, targetLanguage: TargetLanguage?) {
        self.stylePackID = stylePackID
        self.targetLanguage = targetLanguage
    }
}

public struct InputTarget: Equatable, Sendable {
    public let documentID: String
    public let before: String?
    public let after: String?

    public init(documentID: String, before: String?, after: String?) {
        self.documentID = documentID
        self.before = before
        self.after = after
    }
}

public struct InsertionRequest: Equatable, Sendable {
    public let sessionID: String
    public let target: InputTarget
    public let text: String

    public init(sessionID: String, target: InputTarget, text: String) {
        self.sessionID = sessionID
        self.target = target
        self.text = text
    }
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
    func acknowledge(sessionID: String)
    func cancel(sessionID: String)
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

public enum VoicePlacement: String, Codable, CaseIterable, Sendable { case toolbar, bottom, space }
public enum KeyboardHeight: Int, Codable, CaseIterable, Sendable { case compact = 90, standard = 100, tall = 110, tallest = 120 }
public enum Theme: String, Codable, CaseIterable, Sendable { case system, light, dark }
public enum Accent: String, Codable, CaseIterable, Sendable { case blue, purple, teal, orange, pink, sky, cyan, emerald }
public enum InterfaceLanguage: String, Codable, CaseIterable, Sendable { case system, chinese, english }
public enum TypingLanguage: String, Codable, CaseIterable, Sendable { case english, pinyin }
public enum ProviderKind: String, Codable, CaseIterable, Sendable { case asr, llm, omni }
public enum VoiceEngine: String, Codable, CaseIterable, Sendable { case senseVoice, apple, custom }
public enum VoiceEnhancement: String, Codable, CaseIterable, Sendable { case automatic, noiseReduction, off }

public struct KeyboardPreferences: Codable, Equatable, Sendable {
    public var height: KeyboardHeight = .standard
    public var voicePlacement: VoicePlacement = .toolbar
    public var language: TypingLanguage = .english
    public var haptics = 0
    public var clicks = true
    public var keyPopups = true
    public var automaticCapitalization = true
    public var predictions = true
    public var automaticCorrection = true
    public var learnWords = true

    public init() {}
}

public struct Provider: Codable, Identifiable, Equatable, Sendable {
    public var id: String
    public var kind: ProviderKind
    public var name: String
    public var endpoint: String
    public var model: String

    public init(id: String, kind: ProviderKind, name: String, endpoint: String, model: String) {
        self.id = id
        self.kind = kind
        self.name = name
        self.endpoint = endpoint
        self.model = model
    }
}

public struct Preferences: Codable, Equatable, Sendable {
    public var keyboard = KeyboardPreferences()
    public var language: InterfaceLanguage = .system
    public var theme: Theme = .system
    public var accent: Accent = .blue
    public var plainCanvas: Bool?
    public var engine: VoiceEngine = .senseVoice
    public var enhancement: VoiceEnhancement = .automatic
    public var pipEnabled = true
    public var pipeline: ProviderKind = .asr
    public var providers: [Provider] = []
    public var activeProviders: [ProviderKind: String] = [:]
    public var automaticPolish = false

    public init() {}
}

public struct AppSnapshot: Codable, Equatable, Sendable {
    public var library = Library()
    public var preferences = Preferences()

    public init() {}
}

@MainActor public protocol AppRepository {
    func load() -> AppSnapshot?
    func save(_ snapshot: AppSnapshot) throws
}

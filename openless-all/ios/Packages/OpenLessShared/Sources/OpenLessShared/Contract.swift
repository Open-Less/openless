import Foundation

public enum KeyboardAppearance: String, Codable, CaseIterable, Sendable {
  case voiceFirst, typingFirst
  public var title: String { self == .voiceFirst ? "语音优先" : "打字优先" }
}
public enum KeyboardExperience: String, Codable, CaseIterable, Sendable {
  case voiceFocused, singleKeyboard
  public var title: String { self == .voiceFocused ? "语音优先" : "单一键盘" }
}
public enum KeyboardLanguage: String, Codable, CaseIterable, Sendable {
  case chinese, english
  public var locale: String { self == .chinese ? "zh-CN" : "en-US" }
  public var title: String { self == .chinese ? "中文全拼" : "English" }
}
public enum SpeechRecognitionDefaults {
  public static let automaticMixedLanguage = "auto"
  public static let appleLocale = "zh-CN"
}
public enum SpaceHoldAction: String, Codable, CaseIterable, Sendable {
  case cursor, recording
  public var title: String { self == .cursor ? "移动光标" : "按住录音" }
}
public enum VoiceButtonPlacement: String, Codable, CaseIterable, Sendable {
  case toolbar, bottomRight
  public var title: String {
    switch self {
    case .toolbar: "顶栏"
    case .bottomRight: "键盘右下角"
    }
  }
}
public enum VoiceCaptureStrategy: String, Codable, CaseIterable, Sendable {
  case automatic
}

/// Compatibility for the original settings UI and voice deep links.
public enum VoiceCaptureMode: String, Codable, CaseIterable, Sendable {
  case webViewOnDemand, pipOnDemand
  public var title: String {
    switch self {
    case .webViewOnDemand: "网页按需采集"
    case .pipOnDemand: "画中画保活录音"
    }
  }
}
public struct KeyboardPreferences: Codable, Equatable, Sendable {
  public var version = 1
  public var appearance: KeyboardAppearance = .voiceFirst
  public var language: KeyboardLanguage = .chinese
  public var spaceHold: SpaceHoldAction = .cursor
  public var haptics = true
  public var keySound = true
  public var keyboardScale = 1.0
  public var experience: KeyboardExperience = .singleKeyboard
  public var voiceButtonPlacement: VoiceButtonPlacement = .toolbar
  public var voiceCaptureStrategy: VoiceCaptureStrategy = .automatic
  /// Legacy selection used by callers that have yet to adopt the automatic policy.
  public var voiceCaptureMode: VoiceCaptureMode = .webViewOnDemand
  public var pipDefaultHidden = true
  public var translationOutputLanguage: String?
  public var usesSpaceRecording: Bool { spaceHold == .recording }
  public var opensVoicePage: Bool { false }

  /// A removed or unavailable choice never falls back to a different language.
  public func translationOutput(in capabilities: KeyboardVoiceCapabilities?) -> KeyboardVoiceOption? {
    guard let capabilities, capabilities.isValid, capabilities.canTranslate,
      let translationOutputLanguage else { return nil }
    return capabilities.translationTargets.first { $0.id == translationOutputLanguage }
  }
  public init() {}
  public init(from decoder: Decoder) throws {
    let values = try decoder.container(keyedBy: CodingKeys.self)
    version = try values.decodeIfPresent(Int.self, forKey: .version) ?? 1
    appearance = try values.decodeIfPresent(KeyboardAppearance.self, forKey: .appearance) ?? .voiceFirst
    language = try values.decodeIfPresent(KeyboardLanguage.self, forKey: .language) ?? .chinese
    spaceHold = try values.decodeIfPresent(SpaceHoldAction.self, forKey: .spaceHold) ?? .cursor
    haptics = try values.decodeIfPresent(Bool.self, forKey: .haptics) ?? true
    keySound = try values.decodeIfPresent(Bool.self, forKey: .keySound) ?? true
    keyboardScale = KeyboardSizing.validScale(try values.decodeIfPresent(Double.self, forKey: .keyboardScale) ?? 1)
    experience = try values.decodeIfPresent(KeyboardExperience.self, forKey: .experience) ?? .singleKeyboard
    voiceButtonPlacement = try values.decodeIfPresent(VoiceButtonPlacement.self, forKey: .voiceButtonPlacement) ?? .toolbar
    voiceCaptureStrategy = try values.decodeIfPresent(VoiceCaptureStrategy.self, forKey: .voiceCaptureStrategy) ?? .automatic
    voiceCaptureMode = try values.decodeIfPresent(VoiceCaptureMode.self, forKey: .voiceCaptureMode) ?? .webViewOnDemand
    pipDefaultHidden = try values.decodeIfPresent(Bool.self, forKey: .pipDefaultHidden) ?? true
    translationOutputLanguage = try values.decodeIfPresent(String.self, forKey: .translationOutputLanguage)
  }
}

public enum VoicePhase: String, Codable, Sendable {
  case inactive, ready, starting, recording, processing, awaitingInsertion, done, cancelled, error
  public var isBusy: Bool {
    [.starting, .recording, .processing, .awaitingInsertion].contains(self)
  }
}
public struct InputTarget: Codable, Equatable, Sendable {
  public let keyboardID: UUID
  public let documentID: UUID
  public let revision: UInt64
  public init(keyboardID: UUID, documentID: UUID, revision: UInt64) {
    self.keyboardID = keyboardID
    self.documentID = documentID
    self.revision = revision
  }
}
public enum InsertionState: String, Codable, Sendable {
  case pending, attempting, submitted, uncertain, targetChanged
}
public struct InsertionRequest: Codable, Equatable, Sendable {
  public let id: UUID
  public let sessionID: UUID
  public let target: InputTarget
  public let text: String
  public let createdAt: Date
  public var state: InsertionState
  public init(sessionID: UUID, target: InputTarget, text: String, now: Date = Date(), id: UUID = UUID()) {
    self.id = id
    self.sessionID = sessionID
    self.target = target
    self.text = text
    createdAt = now
    state = .pending
  }
}
public enum SharedContract {
  public static let maxPayloadBytes = 256 * 1024
  public static let maxTextBytes = 128 * 1024
  public static let maxRecordingSeconds = 30 * 60
  public static let preferencesKey = "keyboard.preferences.v1"
  public static func encode<T: Encodable>(_ value: T) throws -> Data {
    let data = try JSONEncoder().encode(value)
    guard data.count <= maxPayloadBytes else { throw ContractError.tooLarge }
    return data
  }
  public static func decode<T: Decodable>(_ type: T.Type, from data: Data) throws -> T {
    guard data.count <= maxPayloadBytes else { throw ContractError.tooLarge }
    return try JSONDecoder().decode(type, from: data)
  }
}
public enum ContractError: Error, LocalizedError, Equatable {
  case tooLarge, unavailable, invalidTransition
  case database(String)
  public var errorDescription: String? {
    switch self {
    case .tooLarge: "内容超过安全上限"
    case .unavailable: "共享容器不可用，请启用键盘完整访问"
    case .invalidTransition: "操作已失效，请重试"
    case .database(let message): "共享存储不可用（\(message)）"
    }
  }
}

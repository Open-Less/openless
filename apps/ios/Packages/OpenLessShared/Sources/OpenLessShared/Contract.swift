import Foundation
import OpenLessNativeBridge

// MARK: - Core Voice & Engine Policies

public enum VoiceCaptureStrategy: String, Codable, CaseIterable, Sendable {
  case automatic
  case webViewOnly
  case pipHostOnly

  public static let defaultStrategy: Self = .pipHostOnly

  public init(from decoder: Decoder) throws {
    let raw = try? decoder.singleValueContainer().decode(String.self)
    self = raw.flatMap(Self.init(rawValue:)) ?? Self.defaultStrategy
  }
}

public enum LocalSpeechEngineKind: String, Codable, CaseIterable, Sendable {
  case appleSpeechAnalyzer = "apple-speech"
  case senseVoice = "ios-sensevoice"

  public var providerID: String { rawValue }

  public static func from(providerID: String) -> LocalSpeechEngineKind? {
    switch providerID {
    case "apple-speech":
      return .appleSpeechAnalyzer
    case "sherpa-onnx-local", "ios-sensevoice", "sensevoice":
      return .senseVoice
    default:
      return nil
    }
  }
}

public enum VoicePhase: Equatable, Hashable, Sendable {
  case idle
  case preparing
  case recording
  case processing
  case inserting
  case polishFailed(InsertionRequest)
  case failed(String)

  public static func missingInputTargetMessage(savedToHistory: Bool) -> String {
    savedToHistory ? "无法定位当前输入框，结果已保存至历史" : "无法定位当前输入框，未插入语音文本"
  }

  public var isBusy: Bool {
    switch self {
    case .preparing, .recording, .processing, .inserting:
      return true
    case .idle, .polishFailed, .failed:
      return false
    }
  }

  public var errorMessage: String? {
    if case .failed(let message) = self { return message }
    return nil
  }

  public var kindRawValue: String {
    switch self {
    case .idle: return "idle"
    case .preparing: return "preparing"
    case .recording: return "recording"
    case .processing: return "processing"
    case .inserting: return "inserting"
    case .polishFailed: return "polishFailed"
    case .failed: return "failed"
    }
  }
}

extension VoicePhase: Codable {
  private enum CodingKeys: String, CodingKey {
    case kind
    case draft
    case message
  }

  public func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(kindRawValue, forKey: .kind)
    if case .failed(let message) = self {
      try container.encode(message, forKey: .message)
    } else if case .polishFailed(let draft) = self {
      try container.encode(draft, forKey: .draft)
    }
  }

  public init(from decoder: Decoder) throws {
    if let single = try? decoder.singleValueContainer(),
       let raw = try? single.decode(String.self)
    {
      switch raw {
      case "idle", "inactive", "ready", "done", "cancelled":
        self = .idle
      case "preparing", "starting":
        self = .preparing
      case "recording":
        self = .recording
      case "processing":
        self = .processing
      case "inserting", "awaitingInsertion":
        self = .inserting
      default:
        self = .failed(raw)
      }
      return
    }

    let container = try decoder.container(keyedBy: CodingKeys.self)
    let kind = try container.decode(String.self, forKey: .kind)
    switch kind {
    case "idle":
      self = .idle
    case "preparing":
      self = .preparing
    case "recording":
      self = .recording
    case "processing":
      self = .processing
    case "inserting":
      self = .inserting
    case "polishFailed":
      self = .polishFailed(try container.decode(InsertionRequest.self, forKey: .draft))
    case "failed":
      self = .failed(try container.decodeIfPresent(String.self, forKey: .message) ?? "")
    default:
      self = .idle
    }
  }
}

public enum VoiceIntentMode: String, Codable, CaseIterable, Sendable {
  case dictation
  case translation
}

// MARK: - Keyboard Settings & Preferences

public enum KeyboardLanguage: String, Codable, CaseIterable, Sendable {
  case chinese
  case english

  public var localeIdentifier: String {
    self == .chinese ? "zh-Hans" : "en-US"
  }

  public var title: String {
    self == .chinese ? "中文全拼" : "English"
  }
}

public enum VoiceButtonPlacement: String, Codable, CaseIterable, Sendable {
  case toolbar
  case bottomRow
  case spaceLongPress

  public init(from decoder: Decoder) throws {
    let raw = (try? decoder.singleValueContainer().decode(String.self)) ?? Self.toolbar.rawValue
    switch raw {
    case "toolbar":
      self = .toolbar
    case "bottomRow", "bottomRight":
      self = .bottomRow
    case "spaceLongPress":
      self = .spaceLongPress
    default:
      self = .toolbar
    }
  }
}

public enum KeyboardHeightScale: String, Codable, CaseIterable, Sendable {
  case compact
  case standard
  case tall
  case extraTall

  public var factor: Double {
    switch self {
    case .compact: return 0.90
    case .standard: return 1.00
    case .tall: return 1.10
    case .extraTall: return 1.20
    }
  }

  public static func closest(to scale: Double) -> KeyboardHeightScale {
    let clamped = KeyboardSizing.validScale(scale)
    return allCases.min(by: { abs($0.factor - clamped) < abs($1.factor - clamped) }) ?? .standard
  }
}

public enum HapticFeedbackStrength: String, Codable, CaseIterable, Sendable {
  case off
  case light
  case medium
  case heavy

  public init(from decoder: Decoder) throws {
    let raw = (try? decoder.singleValueContainer().decode(String.self)) ?? Self.medium.rawValue
    self = HapticFeedbackStrength(rawValue: raw) ?? .medium
  }
}

/// Preferred Chinese output script across local SenseVoice, Apple Speech, cloud ASR, and LLM polish.
/// Defaults strictly to `.simplified` even on Traditional Chinese iOS devices unless explicitly set to `.traditional`.
public enum ChineseScriptPreference: String, Codable, CaseIterable, Sendable {
  case simplified
  case traditional

  public init(from decoder: Decoder) throws {
    let raw = (try? decoder.singleValueContainer().decode(String.self)) ?? Self.simplified.rawValue
    self = ChineseScriptPreference(rawValue: raw.lowercased()) ?? .simplified
  }
}

/// Deterministic offline Simplified <-> Traditional Chinese converter powered by Apple ICU transforms.
/// Leaves English, digits, punctuation, and non-Chinese languages (such as Japanese Kanji when
/// explicitly recognizing or translating into Japanese) completely untouched.
public enum ChineseScriptConverter: Sendable {
  private static let t2sTransform = StringTransform("Traditional-Simplified")
  private static let s2tTransform = StringTransform("Simplified-Traditional")

  public static func convert(_ text: String, to preference: ChineseScriptPreference) -> String {
    guard !text.isEmpty else { return text }
    let transform = preference == .simplified ? t2sTransform : s2tTransform
    return text.applyingTransform(transform, reverse: false) ?? text
  }

  /// Applies the user's Chinese script preference while respecting explicit translation targets
  /// (e.g. translating into Japanese or explicitly Traditional Chinese) and non-Chinese ASR locales.
  public static func apply(
    to text: String,
    preference: ChineseScriptPreference,
    mode: VoiceIntentMode = .dictation,
    targetLanguage: String? = nil,
    recognizedLocale: String? = nil
  ) -> String {
    guard !text.isEmpty else { return text }

    if mode == .translation, let target = targetLanguage?.trimmingCharacters(in: .whitespacesAndNewlines), !target.isEmpty {
      let lower = target.lowercased()
      let tradMarker = "\u{7E41}" // Traditional Chinese marker character
      let simpMarkerA = "\u{7B80}" // Simplified Chinese marker character
      let simpMarkerB = "\u{7C21}" // Traditional form of Simplified marker character
      let chineseName = "\u{4E2D}\u{6587}" // Generic Chinese name
      if lower.contains(tradMarker) || lower.contains("traditional") || lower == "zh-tw" || lower == "zh-hk" || lower == "zh-hant" {
        return convert(text, to: .traditional)
      }
      if lower.contains(simpMarkerA) || lower.contains(simpMarkerB) || lower.contains("simplified") || lower == "zh-cn" || lower == "zh-hans" {
        return convert(text, to: .simplified)
      }
      // Do not alter Japanese Kanji or other non-Chinese translation targets.
      let isGenericChinese = lower.contains(chineseName) || lower.contains("chinese") || lower == "zh"
      if !isGenericChinese {
        return text
      }
    }

    if mode == .dictation, let locale = recognizedLocale?.trimmingCharacters(in: .whitespacesAndNewlines).lowercased() {
      // Preserve Japanese Kanji and Korean Hanja when user explicitly chose Japanese or Korean dictation.
      if locale.hasPrefix("ja") || locale.hasPrefix("ko") {
        return text
      }
    }

    return convert(text, to: preference)
  }
}

public struct KeyboardPreferences: Codable, Equatable, Sendable {
  public static let mailboxKey = "keyboard.preferences.v2"

  public var version: Int
  public var language: KeyboardLanguage
  public var heightScale: KeyboardHeightScale
  public var voiceButtonPlacement: VoiceButtonPlacement
  public var longPressSpaceRecords: Bool
  public var hapticFeedback: Bool {
    didSet {
      if !hapticFeedback && hapticStrength != .off {
        hapticStrength = .off
      } else if hapticFeedback && hapticStrength == .off {
        hapticStrength = .medium
      }
    }
  }
  public var hapticStrength: HapticFeedbackStrength {
    didSet {
      let enabled = hapticStrength != .off
      if hapticFeedback != enabled {
        hapticFeedback = enabled
      }
    }
  }
  public var keyClickSound: Bool
  public var autoCapitalization: Bool
  public var smartPunctuation: Bool
  public var englishPredictions: Bool
  public var fuzzyPinyin: Bool
  public var captureStrategy: VoiceCaptureStrategy
  public var preferredLocalEngine: LocalSpeechEngineKind
  public var preferredSpeechLocale: String
  public var chineseScriptPreference: ChineseScriptPreference
  public var pipAutoKeepAlive: Bool
  public var noiseReductionEnabled: Bool

  public init(
    version: Int = 2,
    language: KeyboardLanguage = .chinese,
    heightScale: KeyboardHeightScale = .standard,
    voiceButtonPlacement: VoiceButtonPlacement = .toolbar,
    longPressSpaceRecords: Bool = false,
    hapticFeedback: Bool = true,
    hapticStrength: HapticFeedbackStrength? = nil,
    keyClickSound: Bool = true,
    autoCapitalization: Bool = true,
    smartPunctuation: Bool = true,
    englishPredictions: Bool = true,
    fuzzyPinyin: Bool = false,
    captureStrategy: VoiceCaptureStrategy = .defaultStrategy,
    preferredLocalEngine: LocalSpeechEngineKind = .appleSpeechAnalyzer,
    preferredSpeechLocale: String = "auto",
    chineseScriptPreference: ChineseScriptPreference = .simplified,
    pipAutoKeepAlive: Bool = true,
    noiseReductionEnabled: Bool = true
  ) {
    self.version = version
    self.language = language
    self.heightScale = heightScale
    self.voiceButtonPlacement = voiceButtonPlacement
    self.longPressSpaceRecords = longPressSpaceRecords
    let resolvedStrength = hapticStrength ?? (hapticFeedback ? .medium : .off)
    self.hapticStrength = resolvedStrength
    self.hapticFeedback = resolvedStrength != .off
    self.keyClickSound = keyClickSound
    self.autoCapitalization = autoCapitalization
    self.smartPunctuation = smartPunctuation
    self.englishPredictions = englishPredictions
    self.fuzzyPinyin = fuzzyPinyin
    self.captureStrategy = captureStrategy
    self.preferredLocalEngine = preferredLocalEngine
    self.preferredSpeechLocale = preferredSpeechLocale
    self.chineseScriptPreference = chineseScriptPreference
    self.pipAutoKeepAlive = pipAutoKeepAlive
    self.noiseReductionEnabled = noiseReductionEnabled
  }

  private enum CodingKeys: String, CodingKey {
    case version, language, heightScale, voiceButtonPlacement, longPressSpaceRecords
    case hapticFeedback, hapticStrength, keyClickSound, autoCapitalization, smartPunctuation
    case englishPredictions, fuzzyPinyin, captureStrategy, preferredLocalEngine
    case preferredSpeechLocale, chineseScriptPreference, pipAutoKeepAlive, noiseReductionEnabled
  }

  public init(from decoder: Decoder) throws {
    let c = try decoder.container(keyedBy: CodingKeys.self)
    version = try c.decodeIfPresent(Int.self, forKey: .version) ?? 2
    language = try c.decodeIfPresent(KeyboardLanguage.self, forKey: .language) ?? .chinese
    heightScale = try c.decodeIfPresent(KeyboardHeightScale.self, forKey: .heightScale) ?? .standard
    voiceButtonPlacement = try c.decodeIfPresent(VoiceButtonPlacement.self, forKey: .voiceButtonPlacement) ?? .toolbar
    longPressSpaceRecords = try c.decodeIfPresent(Bool.self, forKey: .longPressSpaceRecords) ?? false
    let decodedToggle = try c.decodeIfPresent(Bool.self, forKey: .hapticFeedback) ?? true
    let decodedStrength = try c.decodeIfPresent(HapticFeedbackStrength.self, forKey: .hapticStrength)
      ?? (decodedToggle ? .medium : .off)
    hapticStrength = decodedStrength
    hapticFeedback = decodedStrength != .off
    keyClickSound = try c.decodeIfPresent(Bool.self, forKey: .keyClickSound) ?? true
    autoCapitalization = try c.decodeIfPresent(Bool.self, forKey: .autoCapitalization) ?? true
    smartPunctuation = try c.decodeIfPresent(Bool.self, forKey: .smartPunctuation) ?? true
    englishPredictions = try c.decodeIfPresent(Bool.self, forKey: .englishPredictions) ?? true
    fuzzyPinyin = try c.decodeIfPresent(Bool.self, forKey: .fuzzyPinyin) ?? false
    captureStrategy = try c.decodeIfPresent(VoiceCaptureStrategy.self, forKey: .captureStrategy) ?? .defaultStrategy
    preferredLocalEngine = try c.decodeIfPresent(LocalSpeechEngineKind.self, forKey: .preferredLocalEngine) ?? .appleSpeechAnalyzer
    preferredSpeechLocale = try c.decodeIfPresent(String.self, forKey: .preferredSpeechLocale) ?? "auto"
    chineseScriptPreference = try c.decodeIfPresent(ChineseScriptPreference.self, forKey: .chineseScriptPreference) ?? .simplified
    pipAutoKeepAlive = try c.decodeIfPresent(Bool.self, forKey: .pipAutoKeepAlive) ?? true
    noiseReductionEnabled = try c.decodeIfPresent(Bool.self, forKey: .noiseReductionEnabled) ?? true
  }
}

// MARK: - Transactional Input Target & Insertion Contract

public struct InputTarget: Codable, Equatable, Hashable, Sendable {
  public let documentIdentifier: String
  public let beforeHash: String
  public let afterHash: String
  public let selectionHash: String?
  public let hostBundleHint: String?

  public init(
    documentIdentifier: String,
    beforeHash: String = "",
    afterHash: String = "",
    selectionHash: String? = nil,
    hostBundleHint: String? = nil
  ) {
    self.documentIdentifier = documentIdentifier
    self.beforeHash = beforeHash
    self.afterHash = afterHash
    self.selectionHash = selectionHash
    self.hostBundleHint = hostBundleHint
  }

  /// Deterministic 64-bit FNV-1a context hash so plaintext user input never leaves the field.
  public static func contextHash(_ text: String?) -> String {
    guard let text, !text.isEmpty else { return "" }
    let suffix = text.suffix(64)
    var hash: UInt64 = 0xcbf29ce484222325
    for byte in suffix.utf8 {
      hash ^= UInt64(byte)
      hash &*= 0x100000001b3
    }
    return String(format: "%016llx", hash)
  }

  public static func followingContextHash(_ text: String?) -> String {
    contextHash(text.map { String($0.prefix(64)) })
  }

  private var hasDocumentIdentity: Bool {
    !documentIdentifier.isEmpty && documentIdentifier != "detached" && !documentIdentifier.hasPrefix("host:")
  }

  private var hasContextAnchor: Bool {
    !beforeHash.isEmpty || !afterHash.isEmpty || selectionHash?.isEmpty == false
  }

  private var effectiveHostHint: String? {
    if let host = hostBundleHint, !host.isEmpty { return host }
    if documentIdentifier.hasPrefix("host:") {
      let suffix = String(documentIdentifier.dropFirst(5))
      return suffix.isEmpty ? nil : suffix
    }
    return nil
  }

  /// True when the target carries a real document ID or a non-detached context anchor
  /// that `acceptsDelivery(to:allowReturn:active:)` can validate.
  /// Returns false for empty in-app/history targets, `"detached"`, and host-only empty fields.
  public var hasDeliverableTarget: Bool {
    guard documentIdentifier != "detached" else { return false }
    if hasDocumentIdentity { return true }
    return hasContextAnchor
  }

  /// A host hint may bridge a missing identifier when neither side carries a real document ID,
  /// never two different documents or two different hosts. Mixed document identity (one side has a
  /// real document ID, the other does not) requires an active same-session proof, never `allowReturn`.
  /// Cursor movement and edits invalidate even a stable document identifier.
  public func acceptsDelivery(to other: InputTarget, allowReturn: Bool, active: Bool) -> Bool {
    guard beforeHash == other.beforeHash, afterHash == other.afterHash,
          selectionHash == other.selectionHash else { return false }
    let host = effectiveHostHint
    let destination = other.effectiveHostHint
    if let host, let destination, host != destination { return false }
    if hasDocumentIdentity && other.hasDocumentIdentity { return matchesDocument(other) }
    guard documentIdentifier != "detached", other.documentIdentifier != "detached",
          hasContextAnchor, host == destination else { return false }
    if hasDocumentIdentity != other.hasDocumentIdentity {
      // A known document may temporarily stop exposing its identifier. A
      // previously anonymous field cannot vouch for a newly identified one.
      return active && (host != nil || hasDocumentIdentity)
    }
    return active || (allowReturn && host != nil)
  }

  public func matchesDocument(_ other: InputTarget) -> Bool {
    hasDocumentIdentity && other.hasDocumentIdentity && documentIdentifier == other.documentIdentifier
  }
}

public enum InsertionState: String, Codable, Equatable, Sendable {
  case pending
  case attempting
  case submitted
  case uncertain
  case targetChanged
}

public struct InsertionRequest: Codable, Hashable, Identifiable, Sendable {
  public let id: UUID
  public let sessionID: UUID
  public let text: String
  public let rawText: String
  public let target: InputTarget
  public let createdAt: Date
  public var claimedAt: Date?
  public var ackedAt: Date?
  public var state: InsertionState
  /// The same row holds the recovery draft until the keyboard makes a choice.
  /// Older rows have no retry metadata and follow the normal insertion path.
  public let retryIntent: KeyboardVoiceIntent?
  public let historyID: String?

  public init(
    id: UUID = UUID(),
    sessionID: UUID,
    text: String,
    rawText: String? = nil,
    target: InputTarget,
    createdAt: Date = Date(),
    claimedAt: Date? = nil,
    ackedAt: Date? = nil,
    state: InsertionState = .pending,
    retryIntent: KeyboardVoiceIntent? = nil,
    historyID: String? = nil
  ) {
    self.id = id
    self.sessionID = sessionID
    self.text = text
    self.rawText = rawText ?? text
    self.target = target
    self.createdAt = createdAt
    self.claimedAt = claimedAt
    self.ackedAt = ackedAt
    self.state = state
    self.retryIntent = retryIntent
    self.historyID = historyID
  }
}

// MARK: - Shared Serialization Limits & Errors

public enum SharedContract {
  public static let maxPayloadBytes = 256 * 1024
  public static let maxTextBytes = 128 * 1024
  public static let maxRecordingSeconds = 30 * 60
  public static let preferencesKey = KeyboardPreferences.mailboxKey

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

public enum ContractError: Error, LocalizedError, Equatable, Sendable {
  case tooLarge
  case unavailable
  case invalidTransition
  case database(String)

  public var errorDescription: String? {
    switch self {
    case .tooLarge:
      return "内容超过安全上限"
    case .unavailable:
      return "共享存储不可用，请重试"
    case .invalidTransition:
      return "操作已失效，请重试"
    case .database(let message):
      return "共享存储不可用（\(message)）"
    }
  }
}

// MARK: - Safe Native Bridging Utilities

public enum DocumentIdentity {
  /// Call on the main thread when reading a `UITextDocumentProxy`.
  /// Nil indicates a detached proxy, never permission to synthesize a random UUID.
  public static func read(from proxy: AnyObject?) -> UUID? {
    OLReadDocumentIdentifier(proxy)
  }
}

public enum CallbackBridge {
  /// Explicitly Sendable across legacy ObjC completion boundaries.
  public static func value<T: Sendable>(
    register: @Sendable (@escaping @Sendable (T) -> Void) -> Void
  ) async -> T {
    await withCheckedContinuation { continuation in
      let completion: @Sendable (T) -> Void = { value in
        continuation.resume(returning: value)
      }
      register(completion)
    }
  }
}

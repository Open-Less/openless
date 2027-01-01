import Foundation

/// Outbound port for in-extension on-device transcription of staged 16 kHz Int16 mono PCM files.
/// Implementations run out-of-process on Apple speech daemons (iOS 26+ `SpeechAnalyzer` ANE or
/// `SFSpeechRecognizer` fallback) strictly AFTER `WebViewAudioCapture` has been torn down.
public protocol KeyboardSpeechTranscribing: Sendable {
  func isAvailable(localeIdentifier: String) async -> Bool
  func transcribeStagedPCM(at pcmURL: URL, localeIdentifier: String) async throws -> String
  func isAvailable(
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async -> Bool
  func transcribeStagedPCM(
    at pcmURL: URL,
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference,
    noiseReductionEnabled: Bool
  ) async throws -> String
}

public extension KeyboardSpeechTranscribing {
  func isAvailable(
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async -> Bool {
    await isAvailable(localeIdentifier: localeIdentifier)
  }

  func transcribeStagedPCM(
    at pcmURL: URL,
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference,
    noiseReductionEnabled: Bool
  ) async throws -> String {
    let text = try await transcribeStagedPCM(at: pcmURL, localeIdentifier: localeIdentifier)
    return ChineseScriptConverter.apply(
      to: text,
      preference: scriptPreference,
      mode: .dictation,
      recognizedLocale: localeIdentifier
    )
  }
}

/// Deterministic user correction rules mirrored from `CoreHost` into the App Group Mailbox
/// so cold zero-jump keyboard dictations apply literal phrase replacements offline.
/// Regex (`isRegex == true`) and `{num}` wildcard rules are preserved verbatim without
/// introducing a second regex engine in Swift and are skipped during offline literal execution.
public struct CorrectionRuleSnapshot: Codable, Equatable, Sendable {
  public static let mailboxKey = "keyboard.corrections.v1"

  public struct Rule: Codable, Equatable, Sendable {
    public let pattern: String
    public let replacement: String
    public let isRegex: Bool

    public init(pattern: String, replacement: String, isRegex: Bool = false) {
      self.pattern = pattern
      self.replacement = replacement
      self.isRegex = isRegex
    }

    private enum CodingKeys: String, CodingKey {
      case pattern
      case replacement
      case isRegex
    }

    public init(from decoder: Decoder) throws {
      let container = try decoder.container(keyedBy: CodingKeys.self)
      pattern = try container.decode(String.self, forKey: .pattern)
      replacement = try container.decode(String.self, forKey: .replacement)
      isRegex = try container.decodeIfPresent(Bool.self, forKey: .isRegex) ?? false
    }

    public func encode(to encoder: Encoder) throws {
      var container = encoder.container(keyedBy: CodingKeys.self)
      try container.encode(pattern, forKey: .pattern)
      try container.encode(replacement, forKey: .replacement)
      // Omit `isRegex` when false to match Core's JSON format and keep legacy snapshots unchanged.
      if isRegex {
        try container.encode(true, forKey: .isRegex)
      }
    }
  }

  public let rules: [Rule]
  public let updatedAt: Date

  public init(rules: [Rule], updatedAt: Date = Date()) {
    self.rules = rules
    self.updatedAt = updatedAt
  }

  /// Deterministically applies literal rules (longer patterns first; case-insensitive
  /// for pure ASCII Latin patterns, exact match for CJK or mixed patterns) and trims whitespace.
  /// Regex and `{num}` wildcard rules are intentionally skipped so they are never treated as literals.
  public func apply(to text: String) -> String {
    let trimmedInput = text.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmedInput.isEmpty else { return "" }

    let activeRules = rules
      .enumerated()
      .filter { !$0.element.pattern.isEmpty && !$0.element.isRegex && !$0.element.pattern.contains("{num}") }
      .sorted { lhs, rhs in
        if lhs.element.pattern.count != rhs.element.pattern.count {
          return lhs.element.pattern.count > rhs.element.pattern.count
        }
        return lhs.offset < rhs.offset
      }
      .map(\.element)

    guard !activeRules.isEmpty else { return trimmedInput }

    var result = trimmedInput
    for rule in activeRules {
      let options: String.CompareOptions = Self.isASCIILatinPattern(rule.pattern) ? [.caseInsensitive] : []
      result = result.replacingOccurrences(of: rule.pattern, with: rule.replacement, options: options)
    }
    return result.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  private static func isASCIILatinPattern(_ pattern: String) -> Bool {
    var hasASCIILetter = false
    for scalar in pattern.unicodeScalars {
      guard scalar.isASCII else { return false }
      let v = scalar.value
      if (v >= 65 && v <= 90) || (v >= 97 && v <= 122) {
        hasASCIILetter = true
      }
    }
    return hasASCIILetter
  }
}

/// Completed in-keyboard cold zero-jump dictation record queued in the App Group Mailbox
/// for deferred ingestion into `CoreHost` SQLite history & activity stats when the Main App wakes.
public struct PendingColdVoiceRecord: Codable, Equatable, Identifiable, Sendable {
  public static let mailboxKey = "keyboard.coldVoiceHistory.v1"

  public let id: UUID
  public let sessionID: UUID
  public let rawText: String
  public let finalText: String
  public let durationMs: UInt64
  public let mode: VoiceIntentMode
  public let createdAt: Date

  public init(
    id: UUID = UUID(),
    sessionID: UUID,
    rawText: String,
    finalText: String,
    durationMs: UInt64,
    mode: VoiceIntentMode = .dictation,
    createdAt: Date = Date()
  ) {
    self.id = id
    self.sessionID = sessionID
    self.rawText = rawText
    self.finalText = finalText
    self.durationMs = durationMs
    self.mode = mode
    self.createdAt = createdAt
  }
}

import Foundation

/// Source classification provided by CoreHost (`all` | `learned` | `manual` | `unknown`).
nonisolated enum VocabularySource: String, CaseIterable, Identifiable, Codable, Sendable {
  case all
  case learned
  case manual
  case unknown

  var id: String { rawValue }
  static let filters: [Self] = [.all, .learned, .manual]

  var title: String {
    switch self {
    case .all: "所有"
    case .learned: "自动添加"
    case .manual: "手动添加"
    case .unknown: "来源未知"
    }
  }

  var symbol: String {
    switch self {
    case .all: "tray"
    case .learned: "sparkles"
    case .manual: "pencil.tip"
    case .unknown: "questionmark.circle"
    }
  }
}

nonisolated struct CoreVocabularyEntry: Codable, Identifiable, Equatable, Hashable, Sendable {
  let id: String
  let phrase: String
  let note: String?
  let enabled: Bool
  let hits: UInt64
  let createdAt: String
  private let source: String?

  /// Matches `openless-core`'s `shared_types::LEARNED_VOCAB_NOTE`.
  static let learnedNote = "从手改中自动收集"

  init(
    id: String,
    phrase: String,
    note: String? = nil,
    enabled: Bool = true,
    hits: UInt64 = 0,
    createdAt: String = "",
    source: String? = nil
  ) {
    self.id = id
    self.phrase = phrase
    self.note = note
    self.enabled = enabled
    self.hits = hits
    self.createdAt = createdAt
    self.source = source
  }

  var classifiedSource: VocabularySource {
    if let source {
      return [VocabularySource.learned, .manual].first { $0.rawValue == source } ?? .unknown
    }
    return note == Self.learnedNote ? .learned : .manual
  }

  func replacing(phrase: String? = nil, enabled: Bool? = nil) -> CoreVocabularyEntry {
    CoreVocabularyEntry(
      id: id,
      phrase: phrase ?? self.phrase,
      note: note,
      enabled: enabled ?? self.enabled,
      hits: hits,
      createdAt: createdAt,
      source: source
    )
  }
}

nonisolated struct VocabularySelection: Equatable, Sendable {
  var query = ""
  var source: VocabularySource = .all

  func request(offset: Int, limit: Int = 200) -> [String: Any] {
    var payload: [String: Any] = [
      "action": "listVocabulary",
      "offset": offset,
      "limit": limit,
    ]
    if !query.isEmpty { payload["query"] = query }
    if source != .all { payload["source"] = source.rawValue }
    return payload
  }
}

nonisolated enum VocabularyInput {
  static let maxCharacters = 64
  static let maxUTF8Bytes = 512

  static func normalized(_ phrase: String) -> String {
    phrase.trimmingCharacters(in: .whitespacesAndNewlines)
  }

  static func validationMessage(_ phrase: String) -> String? {
    let clean = normalized(phrase)
    if clean.isEmpty { return "请输入单词。" }
    if clean.contains(where: { $0.isNewline }) { return "词条不能包含换行。" }
    if clean.utf8.count > maxUTF8Bytes { return "词条不能超过 512 字节，请缩短后再试。" }
    return nil
  }

  static func isDuplicate(
    _ phrase: String,
    in existing: [CoreVocabularyEntry],
    excludingID: String? = nil
  ) -> Bool {
    let target = normalized(phrase).lowercased()
    guard !target.isEmpty else { return false }
    return existing.contains { entry in
      if let excludingID, entry.id == excludingID { return false }
      return normalized(entry.phrase).lowercased() == target
    }
  }

  static func saveRequest(_ phrase: String, entryID: String?, source: VocabularySource = .manual) -> [String: Any] {
    var request: [String: Any] = [
      "action": "saveVocabulary",
      "phrase": normalized(phrase),
      "source": source.rawValue,
    ]
    if let entryID { request["id"] = entryID }
    return request
  }
}

nonisolated struct CoreVocabularyGroup: Codable, Identifiable, Equatable, Hashable, Sendable {
  let id: String
  let name: String
  let phrases: [String]
}

nonisolated struct CoreVocabularyGroupsSnapshot: Codable, Equatable, Sendable {
  let activeGroupId: String?
  let groups: [CoreVocabularyGroup]
  let builtinPresets: [CoreVocabularyGroup]
}

nonisolated struct CoreCorrectionEntry: Codable, Identifiable, Equatable, Sendable {
  let id: String
  let pattern: String
  let replacement: String
  let enabled: Bool
  let createdAt: String?
  let source: String?
  let isRegex: Bool

  var fromText: String { pattern }
  var toText: String { replacement }

  init(
    id: String,
    pattern: String,
    replacement: String,
    enabled: Bool = true,
    createdAt: String? = nil,
    source: String? = nil,
    isRegex: Bool = false
  ) {
    self.id = id
    self.pattern = pattern
    self.replacement = replacement
    self.enabled = enabled
    self.createdAt = createdAt
    self.source = source
    self.isRegex = isRegex
  }

  init(
    id: String,
    fromText: String,
    toText: String,
    enabled: Bool = true,
    createdAt: String? = nil,
    source: String? = nil,
    isRegex: Bool = false
  ) {
    self.init(
      id: id,
      pattern: fromText,
      replacement: toText,
      enabled: enabled,
      createdAt: createdAt,
      source: source,
      isRegex: isRegex
    )
  }

  private enum CodingKeys: String, CodingKey {
    case id
    case pattern
    case replacement
    case fromText
    case toText
    case from
    case to
    case enabled
    case createdAt
    case source
    case isRegex
  }

  init(from decoder: Decoder) throws {
    let container = try decoder.container(keyedBy: CodingKeys.self)
    id = try container.decode(String.self, forKey: .id)
    pattern = try container.decodeIfPresent(String.self, forKey: .pattern)
      ?? container.decodeIfPresent(String.self, forKey: .fromText)
      ?? container.decodeIfPresent(String.self, forKey: .from)
      ?? ""
    replacement = try container.decodeIfPresent(String.self, forKey: .replacement)
      ?? container.decodeIfPresent(String.self, forKey: .toText)
      ?? container.decodeIfPresent(String.self, forKey: .to)
      ?? ""
    enabled = try container.decodeIfPresent(Bool.self, forKey: .enabled) ?? true
    createdAt = try container.decodeIfPresent(String.self, forKey: .createdAt)
    source = try container.decodeIfPresent(String.self, forKey: .source)
    isRegex = try container.decodeIfPresent(Bool.self, forKey: .isRegex) ?? false
  }

  func encode(to encoder: Encoder) throws {
    var container = encoder.container(keyedBy: CodingKeys.self)
    try container.encode(id, forKey: .id)
    try container.encode(pattern, forKey: .pattern)
    try container.encode(replacement, forKey: .replacement)
    try container.encode(enabled, forKey: .enabled)
    try container.encodeIfPresent(createdAt, forKey: .createdAt)
    try container.encodeIfPresent(source, forKey: .source)
    if isRegex {
      try container.encode(true, forKey: .isRegex)
    }
  }
}

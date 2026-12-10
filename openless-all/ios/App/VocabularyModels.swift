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
  static let maxCharacters = 20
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
  let fromText: String
  let toText: String
  let enabled: Bool
  let createdAt: String?
}

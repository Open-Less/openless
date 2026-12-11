import Foundation
import SQLite3
#if canImport(OpenLessShared)
import OpenLessShared
#else
/// Standalone fallback used only when compiling KeyboardPredictionEngine outside OpenLessShared.
private enum EnglishPredictionPolicy {
  nonisolated private static let normalizations = [
    "im": "I'm", "dont": "don't", "cant": "can't", "wont": "won't",
    "didnt": "didn't", "isnt": "isn't", "arent": "aren't", "wasnt": "wasn't",
    "werent": "weren't", "hasnt": "hasn't", "havent": "haven't", "couldnt": "couldn't",
    "wouldnt": "wouldn't", "shouldnt": "shouldn't", "ive": "I've", "id": "I'd",
    "ill": "I'll", "youre": "you're", "youve": "you've", "youll": "you'll",
    "theyre": "they're", "theyve": "they've", "weve": "we've", "thats": "that's",
    "whats": "what's", "hes": "he's", "shes": "she's", "lets": "let's",
    "teh": "the", "recieve": "receive", "seperate": "separate",
  ]
  nonisolated private static let ambiguousContractions: Set<String> = ["cant", "wont", "id", "ill", "lets"]
  nonisolated static func normalizationSuggestion(for key: String) -> String? { normalizations[key] }
  nonisolated static func normalized(_ word: String) -> String {
    word.replacingOccurrences(of: "’", with: "'")
      .folding(options: [.caseInsensitive, .diacriticInsensitive], locale: Locale(identifier: "en_US"))
  }
  nonisolated static func isWordCharacter(_ character: Character) -> Bool {
    character == "'" || character == "’" || character.isLetter && character.unicodeScalars.allSatisfy {
      $0.isASCII || (0x00c0...0x024f).contains($0.value) || (0x0300...0x036f).contains($0.value)
    }
  }
  nonisolated static func autoCorrection(
    for word: String,
    corrections: [String],
    containsPersonalWord: Bool,
    containsDictionaryWord: Bool
  ) -> String? {
    let key = normalized(word)
    guard (2...32).contains(key.count), word != word.uppercased(),
      key == word.lowercased(), !ambiguousContractions.contains(key),
      !containsPersonalWord, !containsDictionaryWord else { return nil }
    return normalizations[key] ?? corrections.prefix(4).first {
      !$0.isEmpty && $0.utf8.count <= 64 && $0.allSatisfy(isWordCharacter) && normalized($0) != key
    }
  }
  nonisolated static func matchCase(of prefix: String, startsSentence: Bool, word: String) -> String {
    if prefix.count > 1 && prefix == prefix.uppercased() { return word.uppercased() }
    if startsSentence || prefix.first?.isUppercase == true {
      return word.prefix(1).uppercased() + word.dropFirst()
    }
    return word == "i" ? "I" : word
  }
}
#endif

/// Read-only, bounded-memory offline prediction engine backed by `lexicon.sqlite3`.
/// Supports SymSpell English word completion, bigram next-word prediction,
/// contraction normalization, Chinese continuations, and in-memory supplementary lexicon entries.
/// Zero network access; releases SQLite page caches immediately on memory warnings.
nonisolated final class KeyboardPredictionEngine {
  struct SupplementaryEntry: Sendable, Equatable {
    let input: String
    let text: String
    var reading: String? = nil
  }

  struct EnglishInput: Equatable, Sendable {
    let prefix: String
    let previousWord: String
    let startsSentence: Bool

    static func parse(_ context: String) -> Self {
      let context = String(context.suffix(160))
      let prefix = String(context.reversed().prefix(while: isWordCharacter).reversed())
      let preceding = String(context.dropLast(prefix.count))
      let trimmed = preceding.trimmingCharacters(in: .whitespaces)
      let previous = KeyboardPredictionEngine.normalized(
        String(trimmed.reversed().prefix(while: isWordCharacter).reversed())
      )
      let startsSentence = trimmed.isEmpty || trimmed.last.map { ".!?\n".contains($0) } == true
      return Self(prefix: prefix, previousWord: startsSentence ? "" : previous, startsSentence: startsSentence)
    }

    static func isWordCharacter(_ character: Character) -> Bool {
      EnglishPredictionPolicy.isWordCharacter(character)
    }
  }

  private var database: OpaquePointer?
  private var statementCache: [String: OpaquePointer] = [:]
  private let transient = unsafeBitCast(-1, to: sqlite3_destructor_type.self)
  private var supplementary: [SupplementaryEntry] = []
  private var supplementaryByInputFirst: [Character: [SupplementaryEntry]] = [:]
  private var supplementaryByReadingFirst: [Character: [SupplementaryEntry]] = [:]

  private static func normalized(_ text: String) -> String {
    EnglishPredictionPolicy.normalized(text)
  }

  init(url: URL?) {
    guard let url else { return }
    if sqlite3_open_v2(url.path, &database, SQLITE_OPEN_READONLY | SQLITE_OPEN_NOMUTEX, nil) != SQLITE_OK {
      sqlite3_close(database)
      database = nil
      return
    }
    // Bound page cache to 512 KiB and disable mmap to stay strictly within iOS keyboard JetSam budget.
    sqlite3_exec(database, "PRAGMA query_only=ON; PRAGMA cache_size=-512; PRAGMA mmap_size=0;", nil, nil, nil)
  }

  deinit {
    for stmt in statementCache.values {
      sqlite3_finalize(stmt)
    }
    statementCache.removeAll()
    sqlite3_close(database)
  }

  /// Releases SQLite page caches immediately when the keyboard extension receives a memory warning.
  func clearMemoryCaches() {
    for stmt in statementCache.values {
      sqlite3_finalize(stmt)
    }
    statementCache.removeAll()
    if let database {
      sqlite3_db_release_memory(database)
    }
  }

  /// Supplementary words stay purely in memory (max 2048) and are never persisted to disk.
  func setSupplementaryEntries(_ entries: [SupplementaryEntry]) {
    let cleaned = entries.prefix(2048).filter {
      !$0.input.isEmpty && !$0.text.isEmpty && $0.input.utf8.count <= 128 && $0.text.utf8.count <= 512
        && !$0.text.unicodeScalars.contains(where: { CharacterSet.controlCharacters.contains($0) })
    }.map { SupplementaryEntry(input: Self.normalized($0.input), text: $0.text, reading: $0.reading) }
    supplementary = cleaned

    var inputBuckets: [Character: [SupplementaryEntry]] = [:]
    var readingBuckets: [Character: [SupplementaryEntry]] = [:]
    for entry in cleaned {
      if let ch = entry.input.first {
        inputBuckets[ch, default: []].append(entry)
      }
      if let reading = entry.reading, let ch = reading.first {
        readingBuckets[ch, default: []].append(entry)
      }
    }
    supplementaryByInputFirst = inputBuckets
    supplementaryByReadingFirst = readingBuckets
  }

  static func reading(for phrase: String) -> String? {
    guard !phrase.isEmpty, phrase.count <= 32,
      phrase.unicodeScalars.allSatisfy({ (0x3400...0x9fff).contains($0.value) }),
      let latin = phrase.applyingTransform(.toLatin, reverse: false),
      let plain = latin.decomposedStringWithCanonicalMapping
        .replacingOccurrences(of: "u\u{0308}", with: "v", options: .literal)
        .applyingTransform(.stripCombiningMarks, reverse: false) else { return nil }
    let reading = plain.replacingOccurrences(of: " ", with: "").lowercased()
    return reading.utf8.allSatisfy { (97...122).contains($0) } ? reading : nil
  }

  func supplementaryCandidates(for prefix: String, chinese: Bool = false, limit: Int = 3) -> [String] {
    var key = Self.normalized(prefix.replacingOccurrences(of: " ", with: ""))
    if chinese { key = key.replacingOccurrences(of: "'", with: "") }
    guard let firstChar = key.first, key.count <= 64, limit > 0 else { return [] }
    var exact: [String] = []
    var partial: [String] = []
    let candidates: [SupplementaryEntry]
    if chinese {
      candidates = (supplementaryByInputFirst[firstChar] ?? []) + (supplementaryByReadingFirst[firstChar] ?? [])
    } else {
      candidates = supplementaryByInputFirst[firstChar] ?? []
    }
    for entry in candidates {
      let input = entry.input
      let reading = chinese ? entry.reading : nil
      if input == key || reading == key {
        exact.append(entry.text)
      } else if key.count >= 2 && (input.hasPrefix(key) || reading?.hasPrefix(key) == true) {
        // Require 2+ characters for fuzzy prefix match so a single letter does not flood suggestions.
        partial.append(entry.text)
      }
    }
    var seen = Set<String>()
    return (exact + partial).filter { seen.insert($0).inserted }.prefix(limit).map { $0 }
  }

  func englishCandidates(
    for input: EnglishInput,
    corrections: [String] = [],
    completions: [String] = [],
    limit: Int = 24
  ) -> [String] {
    let prefix = Self.normalized(input.prefix)
    guard limit > 0, prefix.count <= 32 else { return [] }
    var words: [String] = []
    if !prefix.isEmpty { words.append(input.prefix) }
    let personal = supplementaryCandidates(for: input.prefix)
    words += personal
    if let normalized = EnglishPredictionPolicy.normalizationSuggestion(for: prefix) {
      words.append(normalized)
    }
    words += corrections.prefix(2)
    // Explicit next-word predictions disappear at sentence boundaries so empty editors keep the mode toolbar.
    if !input.previousWord.isEmpty {
      words += query(
        "SELECT word FROM bigram WHERE context=? AND word>=? AND word<? ORDER BY frequency DESC LIMIT 8",
        [input.previousWord, prefix, prefix + "{"]
      )
    }
    if !prefix.isEmpty {
      words += query(
        "SELECT word FROM english WHERE word>=? AND word<? ORDER BY frequency DESC LIMIT 20",
        [prefix, prefix + "{"]
      )
      words += completions
    }
    var seen = Set<String>()
    return words.compactMap { word -> String? in
      let personalCaseChange = personal.contains(word) && word != input.prefix
        && word.lowercased() == input.prefix.lowercased()
      guard personalCaseChange || seen.insert(word.lowercased()).inserted else { return nil }
      if word == input.prefix { return word }
      if personal.contains(word) { return word }
      return EnglishPredictionPolicy.matchCase(of: input.prefix, startsSentence: input.startsSentence, word: word)
    }.prefix(max(0, limit)).map { $0 }
  }

  /// Corrections supplied by UIKit should be guesses for a word it flagged as misspelled.
  func autoCorrectionCandidate(for input: EnglishInput, corrections: [String]) -> String? {
    let prefix = Self.normalized(input.prefix)
    guard (2...32).contains(prefix.count) else { return nil }
    let personal = supplementary.contains { $0.input == prefix || Self.normalized($0.text) == prefix }
    let dictionary = !query("SELECT word FROM english WHERE word=? LIMIT 1", [prefix]).isEmpty
    guard let candidate = EnglishPredictionPolicy.autoCorrection(
      for: input.prefix,
      corrections: corrections,
      containsPersonalWord: personal,
      containsDictionaryWord: dictionary
    ) else { return nil }
    return EnglishPredictionPolicy.matchCase(of: input.prefix, startsSentence: input.startsSentence, word: candidate)
  }

  /// Returns only the untyped suffix, never duplicating already-typed characters.
  /// Prefers the longest matching Han context (up to 4 chars) and backs off to shorter suffixes.
  func chineseCandidates(before context: String, limit: Int = 24) -> [String] {
    guard limit > 0 else { return [] }
    let tail = String(context.reversed().prefix(while: { character in
      character.unicodeScalars.count == 1 &&
        character.unicodeScalars.allSatisfy { (0x3400...0x9fff).contains($0.value) }
    }).prefix(4).reversed())
    guard !tail.isEmpty else { return [] }
    var seen = Set<String>()
    var result: [String] = []
    for length in stride(from: tail.count, through: 1, by: -1) {
      let words = query(
        "SELECT word FROM chinese WHERE context=? ORDER BY frequency DESC LIMIT 8",
        [String(tail.suffix(length))]
      )
      for word in words where seen.insert(word).inserted {
        result.append(word)
        if result.count >= limit { return result }
      }
    }
    return result
  }

  private func query(_ sql: String, _ arguments: [String]) -> [String] {
    guard let database else { return [] }
    let statement: OpaquePointer
    if let cached = statementCache[sql] {
      sqlite3_reset(cached)
      sqlite3_clear_bindings(cached)
      statement = cached
    } else {
      var prepared: OpaquePointer?
      guard sqlite3_prepare_v2(database, sql, -1, &prepared, nil) == SQLITE_OK, let prepared else { return [] }
      statementCache[sql] = prepared
      statement = prepared
    }
    for (index, argument) in arguments.enumerated() {
      sqlite3_bind_text(statement, Int32(index + 1), argument, -1, transient)
    }
    var result: [String] = []
    while sqlite3_step(statement) == SQLITE_ROW {
      if let word = sqlite3_column_text(statement, 0) {
        result.append(String(cString: word))
      }
    }
    sqlite3_reset(statement)
    return result
  }
}

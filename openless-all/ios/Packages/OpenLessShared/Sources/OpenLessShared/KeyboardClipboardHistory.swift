import Foundation

public struct KeyboardClipboardEntry: Codable, Equatable, Identifiable, Sendable {
  public let id: UUID
  public let text: String
  public let savedAt: Date
}

public struct KeyboardClipboardHistory: Codable, Equatable, Sendable {
  public static let maximumEntries = 50
  public static let maximumEntryBytes = 16 * 1024
  public static let maximumTotalBytes = 128 * 1024
  public private(set) var entries: [KeyboardClipboardEntry] = []

  public init() {}

  public func matching(_ query: String) -> [KeyboardClipboardEntry] {
    let query = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !query.isEmpty else { return entries }
    return entries.filter { $0.text.localizedStandardContains(query) }
  }

  @discardableResult
  public mutating func save(_ text: String, at date: Date = .now) -> Bool {
    guard text.utf8.count <= Self.maximumEntryBytes,
          !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else { return false }
    let id = entries.first { $0.text == text }?.id ?? UUID()
    entries.removeAll { $0.id == id }
    entries.insert(KeyboardClipboardEntry(id: id, text: text, savedAt: date), at: 0)

    var remainingBytes = Self.maximumTotalBytes
    var remainingPayload = SharedContract.maxPayloadBytes - 32
    let encoder = JSONEncoder()
    entries = Array(entries.prefix(Self.maximumEntries).prefix { entry in
      guard let size = try? encoder.encode(entry).count else { return false }
      remainingBytes -= entry.text.utf8.count
      remainingPayload -= size + 1
      return remainingBytes >= 0 && remainingPayload >= 0
    })
    return true
  }

  public mutating func remove(_ id: UUID) { entries.removeAll { $0.id == id } }
  public mutating func clear() { entries = [] }
}

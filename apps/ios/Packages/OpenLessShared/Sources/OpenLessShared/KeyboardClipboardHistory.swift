import Foundation

public struct KeyboardClipboardItem: Codable, Equatable, Hashable, Identifiable, Sendable {
  public let id: UUID
  public let text: String
  public var isPinned: Bool
  public let createdAt: Date
  public var updatedAt: Date

  public init(
    id: UUID = UUID(),
    text: String,
    isPinned: Bool = false,
    createdAt: Date = Date(),
    updatedAt: Date? = nil
  ) {
    self.id = id
    self.text = text
    self.isPinned = isPinned
    self.createdAt = createdAt
    self.updatedAt = updatedAt ?? createdAt
  }
}

/// Local App Group clipboard history (up to 100 items, never uploaded to cloud sync).
/// Supports deduplicated saving, pinning, keyword search, single deletion, and clear.
public struct KeyboardClipboardHistory: Codable, Equatable, Sendable {
  public static let maxItems = 100
  public static let maxItemBytes = 16 * 1024
  public static let maxTotalBytes = 200 * 1024

  public private(set) var items: [KeyboardClipboardItem]

  public init(items: [KeyboardClipboardItem] = []) {
    self.items = items
  }

  public func search(_ query: String) -> [KeyboardClipboardItem] {
    let trimmed = query.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !trimmed.isEmpty else { return orderedItems() }
    return orderedItems().filter { $0.text.localizedStandardContains(trimmed) }
  }

  public func orderedItems() -> [KeyboardClipboardItem] {
    let pinned = items.filter(\.isPinned).sorted { $0.updatedAt > $1.updatedAt }
    let unpinned = items.filter { !$0.isPinned }.sorted { $0.updatedAt > $1.updatedAt }
    return pinned + unpinned
  }

  @discardableResult
  public mutating func save(_ text: String, at date: Date = Date()) -> Bool {
    guard text.utf8.count <= Self.maxItemBytes,
          !text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty
    else {
      return false
    }

    if let existingIndex = items.firstIndex(where: { $0.text == text }) {
      let existing = items.remove(at: existingIndex)
      let refreshed = KeyboardClipboardItem(
        id: existing.id,
        text: text,
        isPinned: existing.isPinned,
        createdAt: existing.createdAt,
        updatedAt: date
      )
      items.insert(refreshed, at: 0)
    } else {
      items.insert(
        KeyboardClipboardItem(text: text, isPinned: false, createdAt: date, updatedAt: date),
        at: 0
      )
    }

    enforceLimits()
    return true
  }

  @discardableResult
  public mutating func togglePin(_ id: UUID, at date: Date = Date()) -> Bool {
    guard let index = items.firstIndex(where: { $0.id == id }) else { return false }
    items[index].isPinned.toggle()
    items[index].updatedAt = date
    enforceLimits()
    return items[index].isPinned
  }

  public mutating func setPinned(_ id: UUID, pinned: Bool, at date: Date = Date()) {
    guard let index = items.firstIndex(where: { $0.id == id }) else { return }
    items[index].isPinned = pinned
    items[index].updatedAt = date
    enforceLimits()
  }

  public mutating func remove(_ id: UUID) {
    items.removeAll { $0.id == id }
  }

  public mutating func clear(keepPinned: Bool = false) {
    if keepPinned {
      items.removeAll { !$0.isPinned }
    } else {
      items.removeAll()
    }
  }

  private mutating func enforceLimits() {
    let sorted = orderedItems()
    var kept: [KeyboardClipboardItem] = []
    var usedTextBytes = 0
    var usedPayloadBytes = 0
    let maxPayload = SharedContract.maxPayloadBytes - 256
    let encoder = JSONEncoder()

    for item in sorted {
      guard kept.count < Self.maxItems else { break }
      let textBytes = item.text.utf8.count
      guard let encodedSize = try? encoder.encode(item).count else { continue }
      if usedTextBytes + textBytes > Self.maxTotalBytes || usedPayloadBytes + encodedSize + 2 > maxPayload {
        continue
      }
      kept.append(item)
      usedTextBytes += textBytes
      usedPayloadBytes += encodedSize + 2
    }
    items = kept
  }
}

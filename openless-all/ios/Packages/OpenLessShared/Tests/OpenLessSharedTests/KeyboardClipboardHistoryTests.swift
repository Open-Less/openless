import Foundation
import Testing

@testable import OpenLessShared

struct KeyboardClipboardHistoryTests {
  @Test func duplicateTextMovesToFrontAndKeepsIdentityAndWhitespace() throws {
    var history = KeyboardClipboardHistory()
    let initial = history.save(" 你好\nCafé  ")
    #expect(initial)
    let entry = try #require(history.entries.first)
    let separate = history.save("something else")
    #expect(separate)
    let later = Date(timeIntervalSince1970: 800)
    let duplicate = history.save(entry.text, at: later)
    #expect(duplicate)
    #expect(history.entries.count == 2)
    #expect(history.entries.first?.id == entry.id)
    #expect(history.entries.first?.savedAt == later)
    #expect(history.matching(" 你好 ").map(\.text) == [entry.text])
    #expect(history.matching("CAFE").map(\.text) == [entry.text])
    #expect(history.matching("missing").isEmpty)
  }

  @Test func limitsCountAndBytesAndRejectsBlankAndOversizedEntries() {
    var history = KeyboardClipboardHistory()
    let blank = history.save("\t\n  ")
    let oversized = history.save(String(repeating: "字", count: KeyboardClipboardHistory.maximumEntryBytes))
    #expect(!blank)
    #expect(!oversized)
    for index in 0...KeyboardClipboardHistory.maximumEntries { history.save("Item \(index)") }
    #expect(history.entries.count == KeyboardClipboardHistory.maximumEntries)
    #expect(history.entries.last?.text == "Item 1")

    let long = String(repeating: "a", count: KeyboardClipboardHistory.maximumEntryBytes - 2)
    for index in 10..<40 { history.save("\(index)" + long) }
    #expect(history.entries.reduce(0) { $0 + $1.text.utf8.count } <= KeyboardClipboardHistory.maximumTotalBytes)
    #expect(history.entries.first?.text.hasPrefix("39") == true)
  }

  @Test func persistingMutationsAcrossMailboxInstancesPreservesOtherRecords() throws {
    let directory = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: directory) }
    let url = directory.appendingPathComponent("clipboard.sqlite")
    let first = try Mailbox(url: url)
    let second = try Mailbox(url: url)
    #expect(try second.keyboardClipboardHistory().entries.isEmpty)
    let added = try first.updateKeyboardClipboardHistory { $0.save("one") }
    let id = try #require(added.entries.first?.id)
    _ = try second.updateKeyboardClipboardHistory { $0.save("two") }
    _ = try first.updateKeyboardClipboardHistory { $0.remove(id) }
    #expect(try second.keyboardClipboardHistory().entries.map(\.text) == ["two"])
    _ = try second.updateKeyboardClipboardHistory { $0.clear() }
    first.close()
    #expect(try first.keyboardClipboardHistory().entries.isEmpty)
  }

  @Test func escapingDensePayloadFitsMailboxEncodingLimit() throws {
    var history = KeyboardClipboardHistory()
    let escaped = String(repeating: "\u{1}", count: KeyboardClipboardHistory.maximumEntryBytes - 2)
    for index in 10..<25 { history.save("\(index)" + escaped) }
    #expect(history.entries.count >= 2)
    #expect(try SharedContract.encode(history).count <= SharedContract.maxPayloadBytes)
  }
}

import Foundation
import Testing
@testable import OpenLessShared

@Suite("Keyboard Speech Contract & Cold Zero-Jump Mailbox")
struct KeyboardSpeechContractTests {
  @Test("SenseVoice accepts the host protocol and legacy identifiers")
  func senseVoiceProviderProtocol() {
    for name in ["sherpa-onnx-local", "ios-sensevoice", "sensevoice"] {
      #expect(LocalSpeechEngineKind.from(providerID: name) == .senseVoice)
    }
    #expect(LocalSpeechEngineKind.from(providerID: "openai") == nil)
  }

  private func makeTempMailbox() throws -> (Mailbox, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-cold-\(UUID().uuidString)")
    let url = dir.appendingPathComponent("mailbox.sqlite3")
    return (try Mailbox(url: url), dir)
  }

  @Test("CorrectionRuleSnapshot applies longer patterns first, ASCII case-insensitively, CJK/mixed exactly, and trims")
  func correctionRuleApplication() {
    let snapshot = CorrectionRuleSnapshot(rules: [
      .init(pattern: "", replacement: "ignored"),
      .init(pattern: "open less", replacement: "OpenLess"),
      .init(pattern: "open less ios", replacement: "OpenLess iOS"),
      .init(pattern: "微 信", replacement: "微信"),
      .init(pattern: "iOS系统", replacement: "iOS 系统"),
    ])

    // Longer ASCII pattern wins over shorter prefix; case-insensitive matching for ASCII Latin
    let result1 = snapshot.apply(to: "  欢迎使用 OPEN LESS IOS 和 Open Less 的 微 信 插件  ")
    #expect(result1 == "欢迎使用 OpenLess iOS 和 OpenLess 的 微信 插件")

    // Exact match for mixed CJK/Latin pattern (case-sensitive)
    let result2 = snapshot.apply(to: "  ios系统 与 iOS系统  ")
    #expect(result2 == "ios系统 与 iOS 系统")

    // Empty / whitespace-only input returns empty string
    #expect(snapshot.apply(to: "   \n\t  ") == "")
  }

  @Test("CorrectionRuleSnapshot preserves isRegex JSON compatibility and skips regex and {num} rules offline")
  func correctionRuleRegexCompatibility() throws {
    let legacyJSON = Data(#"{"rules":[{"pattern":"open less","replacement":"OpenLess"}],"updatedAt":1750000000}"#.utf8)
    let legacy = try JSONDecoder().decode(CorrectionRuleSnapshot.self, from: legacyJSON)
    #expect(legacy.rules == [.init(pattern: "open less", replacement: "OpenLess", isRegex: false)])

    let encodedLegacy = try JSONEncoder().encode(legacy.rules[0])
    let legacyObject = try #require(try JSONSerialization.jsonObject(with: encodedLegacy) as? [String: Any])
    #expect(legacyObject["isRegex"] == nil)

    let regexRule = CorrectionRuleSnapshot.Rule(pattern: #"(\d+)\s*粒"#, replacement: "$1例", isRegex: true)
    let encodedRegex = try JSONEncoder().encode(regexRule)
    let regexObject = try #require(try JSONSerialization.jsonObject(with: encodedRegex) as? [String: Any])
    #expect(regexObject["isRegex"] as? Bool == true)

    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let snapshot = CorrectionRuleSnapshot(
      rules: [
        regexRule,
        .init(pattern: "{num}粒", replacement: "{num}例"),
        .init(pattern: "regex:(a)", replacement: "$1"),
        .init(pattern: "open less", replacement: "OpenLess"),
      ],
      updatedAt: Date(timeIntervalSince1970: 1_750_000_000)
    )
    try mailbox.writeCorrectionRules(snapshot)
    mailbox.close(checkpoint: true)

    let loaded = try #require(try mailbox.correctionRules())
    #expect(loaded == snapshot)
    #expect(loaded.rules[0].isRegex == true)
    #expect(loaded.rules[1].isRegex == false)
    #expect(loaded.rules[2].isRegex == false)
    // Regex and {num} rules must not be executed as literals in Swift; literal rules still apply.
    let output = loaded.apply(to: #"open less (\d+)\s*粒 2粒 {num}粒 regex:(a)"#)
    #expect(output == #"OpenLess (\d+)\s*粒 2粒 {num}粒 $1"#)
  }

  @Test("Mailbox persists CorrectionRuleSnapshot across checkpoint close and lazy reopen")
  func mailboxCorrectionRulesPersistence() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    #expect(try mailbox.correctionRules() == nil)

    let snapshot = CorrectionRuleSnapshot(
      rules: [
        .init(pattern: "sense voice", replacement: "SenseVoice"),
        .init(pattern: "语音输入法", replacement: "OpenLess"),
      ],
      updatedAt: Date(timeIntervalSince1970: 1_750_000_000)
    )
    try mailbox.writeCorrectionRules(snapshot)
    mailbox.close(checkpoint: true)

    let loaded = try mailbox.correctionRules()
    #expect(loaded == snapshot)
    #expect(loaded?.apply(to: "Sense Voice 语音输入法") == "SenseVoice OpenLess")
  }

  @Test("Mailbox atomically appends, bounds to 50, and drains PendingColdVoiceRecord queue")
  func mailboxColdVoiceHistoryQueue() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    #expect(try mailbox.drainPendingColdVoiceRecords().isEmpty)

    let t0 = Date(timeIntervalSince1970: 1_750_000_000)
    for idx in 1...60 {
      let record = PendingColdVoiceRecord(
        sessionID: UUID(),
        rawText: "raw-\(idx)",
        finalText: "final-\(idx)",
        durationMs: UInt64(idx * 100),
        mode: idx % 5 == 0 ? .translation : .dictation,
        createdAt: t0.addingTimeInterval(Double(idx))
      )
      try mailbox.appendPendingColdVoiceRecord(record)
    }

    // Reopen cleanly before draining
    mailbox.close(checkpoint: true)

    let drained = try mailbox.drainPendingColdVoiceRecords()
    #expect(drained.count == Mailbox.maxPendingColdVoiceRecords)
    #expect(drained.first?.rawText == "raw-11")
    #expect(drained.last?.rawText == "raw-60")
    #expect(drained.last?.finalText == "final-60")
    #expect(drained.last?.durationMs == 6_000)
    #expect(drained.last?.mode == .translation)

    // Atomic clear: second drain returns empty
    let secondDrain = try mailbox.drainPendingColdVoiceRecords()
    #expect(secondDrain.isEmpty)
  }
}

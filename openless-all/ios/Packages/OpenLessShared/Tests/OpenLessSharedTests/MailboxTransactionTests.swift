import Foundation
import Testing
@testable import OpenLessShared

@Suite("Mailbox SQLite WAL Transactions")
struct MailboxTransactionTests {
  private func makeTempMailbox() throws -> (Mailbox, URL) {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-mailbox-\(UUID().uuidString)")
    let url = dir.appendingPathComponent("mailbox.sqlite3")
    return (try Mailbox(url: url), dir)
  }

  @Test("Command consume-once, HostStatus, Capabilities, Preferences, and lazy reopen after close")
  func stateAndCommandTransactions() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let target = InputTarget(documentIdentifier: "doc-1", beforeHash: "aa", afterHash: "bb")
    let intent = KeyboardVoiceIntent(mode: .translation, stylePackID: nil, targetLanguage: "English", inputTarget: target)
    let cmd = VoiceIPCCommand(action: .processStagedAudio, intent: intent, stagedAudioFilename: "abc.pcm")
    try mailbox.writeCommand(cmd)

    // Close and lazily reopen (verifies 0xDEAD10CC checkpoint-close safety)
    mailbox.close(checkpoint: true)

    let consumed = try mailbox.consumeCommand(id: cmd.id)
    #expect(consumed == cmd)
    // Second consume returns nil (at-most-once guarantee)
    #expect(try mailbox.consumeCommand(id: cmd.id) == nil)

    let status = VoiceHostStatus(
      sessionID: intent.sessionID,
      phase: .recording,
      level: 0.42,
      elapsedSeconds: 3.5,
      partialText: "你好"
    )
    try mailbox.writeHostStatus(status)
    #expect(try mailbox.hostStatus() == status)

    let caps = KeyboardVoiceCapabilities.defaultLocal
    try mailbox.writeCapabilities(caps)
    #expect(try mailbox.capabilities() == caps)

    var prefs = KeyboardPreferences()
    prefs.heightScale = .tall
    prefs.voiceButtonPlacement = .bottomRow
    prefs.preferredLocalEngine = .appleSpeechAnalyzer
    try mailbox.writePreferences(prefs)
    #expect(try mailbox.preferences() == prefs)
  }

  @Test("Insertion claim-and-ack prevents double insertion and wrong-field insertion")
  func insertionClaimAndAckLifecycle() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let docA = InputTarget(documentIdentifier: "field-A", beforeHash: "11")
    let docB = InputTarget(documentIdentifier: "field-B", beforeHash: "22")
    let now = Date()

    // 1. Happy path: store -> claim -> double-claim denied -> ack -> submitted
    let req1 = InsertionRequest(sessionID: UUID(), text: "润色后的文本", rawText: "原始文本", target: docA, createdAt: now)
    try mailbox.storeInsertion(req1)

    let claimed = try mailbox.claimInsertion(req1.id, target: docA, now: now.addingTimeInterval(2))
    #expect(claimed?.state == .attempting)
    #expect(claimed?.claimedAt != nil)
    #expect(claimed?.text == "润色后的文本")
    #expect(claimed?.rawText == "原始文本")

    // Second claim must fail
    let doubleClaim = try mailbox.claimInsertion(req1.id, target: docA, now: now.addingTimeInterval(3))
    #expect(doubleClaim == nil)

    try mailbox.acknowledgeInsertion(req1.id, now: now.addingTimeInterval(4))
    let acked = try mailbox.insertion(req1.id)
    #expect(acked?.state == .submitted)
    #expect(acked?.ackedAt != nil)

    // 2. Wrong-field protection: claiming docA request from docB transitions to targetChanged
    let req2 = InsertionRequest(sessionID: UUID(), text: "Hello", target: docA, createdAt: now)
    try mailbox.storeInsertion(req2)
    let wrongField = try mailbox.claimInsertion(req2.id, target: docB, now: now.addingTimeInterval(1))
    #expect(wrongField == nil)
    #expect(try mailbox.insertion(req2.id)?.state == .targetChanged)

    // 3. Revocation of attempting write marks uncertain rather than discarding evidence
    let req3 = InsertionRequest(sessionID: UUID(), text: "Crash recovery", target: docA, createdAt: now)
    try mailbox.storeInsertion(req3)
    _ = try mailbox.claimLatestPendingInsertion(for: docA, sessionID: req3.sessionID, now: now)
    try mailbox.revokeInsertion(req3.id)
    #expect(try mailbox.insertion(req3.id)?.state == .uncertain)

    // 4. Expired request (> 300s) cannot be claimed
    let req4 = InsertionRequest(sessionID: UUID(), text: "Too old", target: docA, createdAt: now)
    try mailbox.storeInsertion(req4)
    let expiredClaim = try mailbox.claimInsertion(req4.id, target: docA, now: now.addingTimeInterval(305))
    #expect(expiredClaim == nil)
    #expect(try mailbox.insertion(req4.id)?.state == .targetChanged)
  }

  @Test("Cold-return same-host insertion survives documentIdentifier regeneration and ignores intermediate host")
  func coldReturnSameHostInsertionDelivery() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let now = Date()
    let wechatBefore = InputTarget(
      documentIdentifier: "wechat-doc-1",
      beforeHash: "",
      afterHash: "",
      hostBundleHint: "com.tencent.xin"
    )
    let openlessIntermediate = InputTarget(
      documentIdentifier: "openless-doc-9",
      beforeHash: "",
      afterHash: "",
      hostBundleHint: "app.openless.ios"
    )
    let wechatAfterReturn = InputTarget(
      documentIdentifier: "wechat-doc-2",
      beforeHash: "",
      afterHash: "",
      hostBundleHint: "com.tencent.xin"
    )

    let sessionID = UUID()
    let req = InsertionRequest(
      sessionID: sessionID,
      text: "润色后的微信消息",
      rawText: "微信消息",
      target: wechatBefore,
      createdAt: now
    )
    try mailbox.storeInsertion(req)

    // Mounting keyboard briefly inside OpenLess must NOT claim or destroy the WeChat insertion
    let skipped = try mailbox.claimLatestPendingInsertion(
      for: openlessIntermediate,
      sessionID: nil,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(3)
    )
    #expect(skipped == nil)
    #expect(try mailbox.insertion(req.id)?.state == .pending)

    // Returning to WeChat (even with a regenerated documentIdentifier) claims and delivers it cleanly
    let delivered = try mailbox.claimLatestPendingInsertion(
      for: wechatAfterReturn,
      sessionID: nil,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(5)
    )
    #expect(delivered?.id == req.id)
    #expect(delivered?.text == "润色后的微信消息")

    // VoiceStartDeepLink preserves documentIdentifier round-trip
    let link = VoiceStartDeepLink(
      sessionID: sessionID,
      hostBundleID: "com.tencent.xin",
      documentIdentifier: "wechat-doc-1",
      mode: .dictation,
      stylePackID: "builtin.polish",
      stagedAudioFilename: "sample.pcm"
    )
    let url = try #require(link.makeURL())
    let parsed = try #require(VoiceStartDeepLink.parse(url))
    #expect(parsed == link)
  }

  @Test("Clipboard history supports 100-item cap, deduplication, pinning, search, and clear")
  func clipboardHistoryTransactions() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let t0 = Date(timeIntervalSince1970: 1_700_000_000)
    try mailbox.updateClipboardHistory { history in
      for idx in 1...105 {
        history.save("Clipboard snippet #\(idx)", at: t0.addingTimeInterval(Double(idx)))
      }
    }

    var loaded = try mailbox.clipboardHistory()
    #expect(loaded.items.count == KeyboardClipboardHistory.maxItems)
    #expect(loaded.items.first?.text == "Clipboard snippet #105")

    let targetID = try #require(loaded.items.last?.id)
    loaded = try mailbox.updateClipboardHistory { history in
      history.togglePin(targetID, at: t0.addingTimeInterval(200))
    }
    #expect(loaded.orderedItems().first?.id == targetID)
    #expect(loaded.search("#105").count == 1)

    loaded = try mailbox.updateClipboardHistory { history in
      history.clear(keepPinned: true)
    }
    #expect(loaded.items.count == 1)
    #expect(loaded.items.first?.id == targetID)
  }
}

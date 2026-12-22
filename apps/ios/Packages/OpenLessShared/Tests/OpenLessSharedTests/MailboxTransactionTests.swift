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
    #expect(try mailbox.preferences().captureStrategy == .pipHostOnly)
    let olderPreferences = try JSONDecoder().decode(KeyboardPreferences.self, from: Data("{}".utf8))
    #expect(olderPreferences.captureStrategy == .pipHostOnly)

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
    prefs.captureStrategy = .automatic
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
    _ = try mailbox.resolveAndClaimPendingInsertion(for: docA, sessionID: req3.sessionID, now: now)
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
    let skipped = try mailbox.resolveAndClaimPendingInsertion(
      for: openlessIntermediate,
      sessionID: nil,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(3)
    )
    #expect(skipped == .waitingForOtherHost)
    #expect(try mailbox.insertion(req.id)?.state == .pending)

    // Returning to WeChat (even with a regenerated documentIdentifier) claims and delivers it cleanly
    let delivered = try mailbox.resolveAndClaimPendingInsertion(
      for: wechatAfterReturn,
      sessionID: nil,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(5)
    )
    guard case .claimed(let received) = delivered else {
      Issue.record("Expected a pending result on return to the originating app")
      return
    }
    #expect(received.id == req.id)
    #expect(received.text == "润色后的微信消息")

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

  @Test("InputTarget rejects 'detached' sentinel and nil-host fallback requires matching context hashes")
  func detachedSentinelAndNilHostHashGuard() throws {
    let detachedA = InputTarget(documentIdentifier: "detached", beforeHash: "h1", afterHash: "h2")
    let detachedB = InputTarget(documentIdentifier: "detached", beforeHash: "h1", afterHash: "h2")
    #expect(!detachedA.matchesDocument(detachedB))

    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let now = Date(timeIntervalSince1970: 1_700_000_000)
    let sessionID = UUID()
    let origin = InputTarget(
      documentIdentifier: "doc-origin",
      beforeHash: InputTarget.contextHash("Hello "),
      afterHash: InputTarget.contextHash(""),
      hostBundleHint: nil
    )
    let differentApp = InputTarget(
      documentIdentifier: "doc-other-app",
      beforeHash: InputTarget.contextHash("Different app field"),
      afterHash: InputTarget.contextHash(""),
      hostBundleHint: nil
    )
    let sameContextField = InputTarget(
      documentIdentifier: "doc-regenerated",
      beforeHash: InputTarget.contextHash("Hello "),
      afterHash: InputTarget.contextHash(""),
      hostBundleHint: nil
    )

    let req = InsertionRequest(
      sessionID: sessionID,
      text: "world",
      target: origin,
      createdAt: now
    )
    try mailbox.storeInsertion(req)

    // With nil hostBundleHint, a different field with different hashes must reject and mark `.targetChanged`.
    let rejected = try mailbox.resolveAndClaimPendingInsertion(
      for: differentApp,
      sessionID: sessionID,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(2)
    )
    guard case .targetChanged = rejected else {
      Issue.record("A different field must not receive stale dictation")
      return
    }
    #expect(try mailbox.insertion(req.id)?.state == .targetChanged)

    // With matching beforeHash/afterHash, the active session may claim cleanly.
    let session2 = UUID()
    let req2 = InsertionRequest(
      sessionID: session2,
      text: "world",
      target: origin,
      createdAt: now.addingTimeInterval(3)
    )
    try mailbox.storeInsertion(req2)
    let claimed = try mailbox.resolveAndClaimPendingInsertion(
      for: sameContextField,
      sessionID: session2,
      allowSameHostFallback: true,
      now: now.addingTimeInterval(4)
    )
    guard case .claimed(let recovered) = claimed else {
      Issue.record("Context should survive recreation of the text view")
      return
    }
    #expect(recovered.id == req2.id)
    #expect(recovered.text == "world")
  }

  @Test("KeyboardSelectionOverride clears atomically only when matchingID matches")
  func keyboardSelectionOverrideAtomicConsume() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let first = KeyboardSelectionOverride(
      mode: .translation,
      stylePackID: "custom.doubao",
      targetLanguage: "English"
    )
    try mailbox.writeKeyboardSelectionOverride(first)
    #expect(try mailbox.keyboardSelectionOverride()?.id == first.id)

    // A newer override arrives before the app clears the older one: clear(matchingID: first.id) MUST NOT erase `second`.
    let second = KeyboardSelectionOverride(
      mode: .dictation,
      stylePackID: "builtin.structured",
      targetLanguage: nil
    )
    try mailbox.writeKeyboardSelectionOverride(second)
    try mailbox.clearKeyboardSelectionOverride(matchingID: first.id)
    #expect(try mailbox.keyboardSelectionOverride()?.id == second.id)
    #expect(try mailbox.keyboardSelectionOverride()?.stylePackID == "builtin.structured")

    // Clearing with matching ID removes the override so cold launch cannot replay it.
    try mailbox.clearKeyboardSelectionOverride(matchingID: second.id)
    #expect(try mailbox.keyboardSelectionOverride() == nil)
  }

  @Test("FIFO command queue preserves start+stop and coalesces unconsumed start+cancel")
  func fifoCommandQueueAndCoalescing() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }

    let sid1 = UUID()
    let intent1 = KeyboardVoiceIntent(sessionID: sid1, mode: .dictation, stylePackID: "builtin.raw")
    try mailbox.writeCommand(VoiceIPCCommand(action: .startPiP, intent: intent1))
    try mailbox.writeCommand(VoiceIPCCommand(action: .stopPiP, intent: intent1))

    let first = try #require(try mailbox.consumeCommand(id: nil))
    let second = try #require(try mailbox.consumeCommand(id: nil))
    #expect(first.action == .startPiP && first.sessionID == sid1)
    #expect(second.action == .stopPiP && second.sessionID == sid1)
    #expect(try mailbox.consumeCommand(id: nil) == nil)

    // Unconsumed `.startPiP` + `.cancel` for same session coalesces cleanly to empty!
    let sid2 = UUID()
    let intent2 = KeyboardVoiceIntent(sessionID: sid2, mode: .dictation, stylePackID: "builtin.raw")
    try mailbox.writeCommand(VoiceIPCCommand(action: .startPiP, intent: intent2))
    try mailbox.writeCommand(VoiceIPCCommand(action: .cancel, intent: intent2))
    #expect(try mailbox.consumeCommand(id: nil) == nil)
  }

  @Test("Expired commands cannot be replayed through FIFO, ID lookup or the legacy mirror")
  func expiredCommands() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let intent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let stale = VoiceIPCCommand(action: .startPiP, intent: intent, createdAt: Date().addingTimeInterval(-60))
    let fresh = VoiceIPCCommand(action: .stopPiP, intent: intent)
    try mailbox.set(stale, for: VoiceIPCCommand.mailboxKey)
    #expect(try mailbox.latestCommand() == nil)
    #expect(try mailbox.consumeCommand(id: stale.id) == nil)
    #expect(try mailbox.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey) == nil)

    for id in [stale.id, nil] {
      try mailbox.set([stale, fresh], for: "voice.command.queue.v1")
      try mailbox.set(stale, for: VoiceIPCCommand.mailboxKey)
      if let id {
        #expect(try mailbox.consumeCommand(id: id) == nil)
        #expect(try mailbox.latestCommand() == fresh)
      }
      #expect(try mailbox.consumeCommand() == fresh)
      #expect(try mailbox.consumeCommand() == nil)
    }
  }

  @Test("Clearing an old session keeps newer commands and the legacy mirror consistent")
  func clearOnlyMatchingSession() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let old = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let new = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let start = VoiceIPCCommand(action: .startPiP, intent: new)
    try mailbox.set(VoiceIPCCommand(action: .startPiP, intent: old), for: VoiceIPCCommand.mailboxKey)
    try mailbox.writeCommand(start)
    try mailbox.writeCommand(VoiceIPCCommand(action: .stopPiP, intent: old))
    try mailbox.clearCommands(forSessionID: old.sessionID)
    #expect(try mailbox.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey) == start)
    #expect(try mailbox.consumeCommand() == start)
    #expect(try mailbox.latestCommand() == nil)
  }

  @Test("Notification drain leaves both cold launch actions for the matching URL exactly once",
        arguments: [VoiceIPCCommand.Action.startPiP, .processStagedAudio])
  func coldLaunchSurvivesNotificationDrain(action: VoiceIPCCommand.Action) throws {
    let (keyboard, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let coldIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let hotIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let cold = VoiceIPCCommand(action: action, intent: coldIntent, stagedAudioFilename: "sample.wav")
    let hot = VoiceIPCCommand(action: .startPiP, intent: hotIntent)
    try keyboard.reserveColdLaunchCommand(cold)
    try keyboard.writeCommand(hot)
    keyboard.close(checkpoint: false)

    #expect(try host.latestCommand() == hot)
    #expect(try host.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey) == hot)
    #expect(try host.consumeCommand(id: cold.id) == nil)
    #expect(try host.consumeColdLaunchCommand(sessionID: hot.sessionID) == nil)
    #expect(try host.consumeCommand() == hot)
    #expect(try host.consumeCommand() == nil)
    #expect(try host.latestCommand() == nil)
    #expect(try host.consumeColdLaunchCommand(sessionID: cold.sessionID) == cold)
    #expect(try host.consumeColdLaunchCommand(sessionID: cold.sessionID) == nil)
  }

  @Test("Simultaneous URL handlers cannot both consume a reservation")
  func concurrentColdLaunchConsumption() async throws {
    let (first, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let second = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let intent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let command = VoiceIPCCommand(action: .startPiP, intent: intent)
    try first.reserveColdLaunchCommand(command)
    async let firstResult = first.consumeColdLaunchCommand(sessionID: command.sessionID)
    async let secondResult = second.consumeColdLaunchCommand(sessionID: command.sessionID)
    let results = try await [firstResult, secondResult]
    #expect(results.compactMap { $0 } == [command])
  }

  @Test("Legacy mailbox rows still deliver via FIFO and cannot authorize URLs")
  func legacyCommandsRemainNotificationOnly() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let intent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let command = VoiceIPCCommand(action: .startPiP, intent: intent)
    for queueExists in [false, true] {
      if queueExists {
        try mailbox.set([command], for: "voice.command.queue.v1")
      }
      try mailbox.set(command, for: VoiceIPCCommand.mailboxKey)
      #expect(try mailbox.consumeColdLaunchCommand(sessionID: command.sessionID) == nil)
      #expect(try mailbox.consumeCommand() == command)
    }
  }

  @Test("Expiry, cancellation, and session cleanup revoke only the matching reservations")
  func invalidateColdLaunchReservations() throws {
    let (mailbox, dir) = try makeTempMailbox()
    defer { try? FileManager.default.removeItem(at: dir) }
    let first = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let second = KeyboardVoiceIntent(mode: .dictation, stylePackID: "builtin.raw")
    let stale = VoiceIPCCommand(action: .startPiP, intent: first, createdAt: Date().addingTimeInterval(-60))
    let cold = VoiceIPCCommand(action: .startPiP, intent: first)
    let other = VoiceIPCCommand(action: .startPiP, intent: second)
    #expect(throws: ContractError.invalidTransition) { try mailbox.reserveColdLaunchCommand(stale) }
    let cancel = VoiceIPCCommand(action: .cancel, intent: first)
    #expect(throws: ContractError.invalidTransition) { try mailbox.reserveColdLaunchCommand(cancel) }
    // Simulate an on-disk reservation that expired while waiting for the URL.
    try mailbox.set([stale, other], for: "voice.command.cold-launch.v1")
    #expect(try mailbox.consumeColdLaunchCommand(sessionID: stale.sessionID) == nil)

    try mailbox.reserveColdLaunchCommand(cold)
    try mailbox.writeCommand(cancel)
    #expect(try mailbox.consumeColdLaunchCommand(sessionID: cold.sessionID) == nil)
    #expect(try mailbox.consumeCommand() == nil)

    try mailbox.reserveColdLaunchCommand(cold)
    try mailbox.clearCommands(forSessionID: cold.sessionID)
    #expect(try mailbox.consumeColdLaunchCommand(sessionID: cold.sessionID) == nil)
    #expect(try mailbox.consumeColdLaunchCommand(sessionID: other.sessionID) == other)

    // Once consumed, cancellation must still reach the host via ordinary IPC.
    try mailbox.reserveColdLaunchCommand(cold)
    #expect(try mailbox.consumeColdLaunchCommand(sessionID: cold.sessionID) == cold)
    try mailbox.writeCommand(cancel)
    #expect(try mailbox.consumeCommand() == cancel)
  }

  @Test("Concurrent telemetry reads never combine different status writes")
  func concurrentTelemetry() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let url = dir.appendingPathComponent(SharedMemoryVoiceChannel.defaultFilename)
    let first = VoiceHostStatus(sessionID: UUID(), phase: .recording, partialText: String(repeating: "中", count: 800))
    let second = VoiceHostStatus(sessionID: UUID(), phase: .processing, partialText: String(repeating: "y", count: 2500))
    DispatchQueue.concurrentPerform(iterations: 4) { worker in
      guard let channel = SharedMemoryVoiceChannel(url: url) else {
        Issue.record("Concurrent first open failed")
        return
      }
      for index in 0..<500 {
        if worker < 2 {
          channel.writeHostStatus(index.isMultiple(of: 2) ? first : second)
        } else if let status = channel.readHostStatus(), status != first && status != second {
          Issue.record("Torn telemetry snapshot")
          return
        }
      }
    }
    let reopened = try #require(SharedMemoryVoiceChannel(url: url))
    #expect(reopened.readHostStatus() == second)
  }

  @Test("SharedMemoryVoiceChannel round-trips heartbeat and host status lock-free across handles")
  func sharedMemoryVoiceChannelRoundTrip() throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent("ol-shm-\(UUID().uuidString)")
    defer { try? FileManager.default.removeItem(at: dir) }
    let url = dir.appendingPathComponent(SharedMemoryVoiceChannel.defaultFilename)

    let writer = try #require(SharedMemoryVoiceChannel(url: url))
    let reader = try #require(SharedMemoryVoiceChannel(url: url))

    let sid = UUID()
    let hb = HostHeartbeat(pid: 4242, isAlive: true, foreground: false, pipActive: true, captureReady: true, activeSessionID: sid)
    writer.writeHeartbeat(hb)
    let readHB = try #require(reader.readHeartbeat())
    #expect(readHB.pid == 4242)
    #expect(readHB.pipActive == true)
    #expect(readHB.captureReady == true)
    #expect(readHB.activeSessionID == sid)

    let status = VoiceHostStatus(
      sessionID: sid,
      phase: .recording,
      level: 0.72,
      elapsedSeconds: 3.5,
      partialText: "你好世界 OpenLess 语音测试",
      errorMessage: nil
    )
    writer.writeHostStatus(status)
    let readStatus = try #require(reader.readHostStatus())
    #expect(readStatus.sessionID == sid)
    #expect(readStatus.phase == .recording)
    #expect(abs(readStatus.level - 0.72) < 0.001)
    #expect(abs(readStatus.elapsedSeconds - 3.5) < 0.001)
    #expect(readStatus.partialText == "你好世界 OpenLess 语音测试")

    // Verify mmap telemetry is orders of magnitude faster than SQLite WAL JSON writes/reads.
    let mailbox = try Mailbox(url: dir.appendingPathComponent("bench.sqlite3"))
    let t0 = ProcessInfo.processInfo.systemUptime
    for _ in 0..<100 { try mailbox.writeHostStatus(status) }
    let sqliteWriteUs = (ProcessInfo.processInfo.systemUptime - t0) * 1_000_000.0 / 100.0

    let t1 = ProcessInfo.processInfo.systemUptime
    for _ in 0..<5000 { writer.writeHostStatus(status) }
    let shmWriteUs = (ProcessInfo.processInfo.systemUptime - t1) * 1_000_000.0 / 5000.0

    let t2 = ProcessInfo.processInfo.systemUptime
    for _ in 0..<200 { _ = try mailbox.hostStatus() }
    let sqliteReadUs = (ProcessInfo.processInfo.systemUptime - t2) * 1_000_000.0 / 200.0

    let t3 = ProcessInfo.processInfo.systemUptime
    for _ in 0..<5000 { _ = reader.readHostStatus() }
    let shmReadUs = (ProcessInfo.processInfo.systemUptime - t3) * 1_000_000.0 / 5000.0

    print(String(format: "[IPC BENCH] SQLite write=%.2f us vs mmap write=%.2f us (%.1fx faster)", sqliteWriteUs, shmWriteUs, sqliteWriteUs / max(0.01, shmWriteUs)))
    print(String(format: "[IPC BENCH] SQLite read =%.2f us vs mmap read =%.2f us (%.1fx faster)", sqliteReadUs, shmReadUs, sqliteReadUs / max(0.01, shmReadUs)))
    #expect(shmWriteUs < sqliteWriteUs)
    #expect(shmReadUs < sqliteReadUs)
  }
}

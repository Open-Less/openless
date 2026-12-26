import Foundation
import OpenLessShared
import Testing
@testable import OpenLess

@Suite(.serialized, .timeLimit(.minutes(1)))
nonisolated struct VoiceSessionUseCaseTests {
  @Test @MainActor
  func polishFailureAllowsRetryOrUndoAndDoesNotBlockTheNextRecording() async throws {
    let suite = "openless-ipc-" + UUID().uuidString
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(trackContext: true)
    let liveness = ToggleableMockLiveness()
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard }, livenessProvider: { liveness },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }

    let core = MockCoreControlPort()
    let staged = MockStagedAudioPort()
    let audio = MockAudioRuntimePort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MailboxApplicationAdapter(mailbox: host), liveness: MockHostLivenessPort(),
      audio: audio, speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    let target = context.currentInputTarget()
    func dictate(_ json: String) async {
      let intent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
      let name = StreamingStagedAudio.filename(for: intent.sessionID)
      staged.files[name] = dir.appendingPathComponent(name)
      core.handlers["processStagedAudio"] = { _ in Data(json.utf8) }
      await voice.handleIPCCommand(VoiceIPCCommand(
        action: .processStagedAudio, intent: intent, stagedAudioFilename: name
      ))
      #expect(!voice.phase.isBusy)
      #expect(voice.activeSessionID == nil)
      #expect(coordinator.tryDeliverPendingInsertions())
      #expect(!coordinator.phase.isBusy)
    }

    let failure = #"{"rawText":"git status","polishApplied":false,"polishFailed":true,"historyId":"history"}"#
    await dictate(failure)
    guard case .polishFailed(let draft) = coordinator.phase else {
      Issue.record("Missing polish recovery actions")
      return
    }
    #expect(context.insertedTexts.isEmpty)
    #expect(try host.polishDraft(draft.id)?.historyID == "history")
    liveness.isHot = false
    await coordinator.retryPolish()
    #expect(coordinator.phase == .polishFailed(draft))
    #expect(try host.consumeCommand() == nil)
    liveness.isHot = true
    core.handlers["polishText"] = { _ in throw ContractError.unavailable }
    await coordinator.retryPolish()
    let retry = try #require(try host.consumeCommand())
    #expect(retry.retryInsertionID == draft.id)
    await voice.handleIPCCommand(retry)
    voice.publishIdleStatusIfNotBusy()
    #expect(try host.hostStatus()?.sessionID == retry.sessionID)
    coordinator.pollHostStatusNow()
    #expect(coordinator.phase == .polishFailed(draft))

    core.handlers["polishText"] = { payload in
      #expect(payload["text"] as? String == "git status")
      #expect(payload["recordHistory"] as? Bool == false)
      return Data(#"{"finalText":"Run git status.","polishApplied":true}"#.utf8)
    }
    await coordinator.retryPolish()
    let again = try #require(try host.consumeCommand())
    await voice.handleIPCCommand(again)
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(context.insertedTexts == ["Run git status."])
    #expect(!coordinator.tryDeliverPendingInsertions())
    #expect(try !host.hasPendingInsertion())

    await dictate(failure)
    coordinator.insertOriginal()
    #expect(context.insertedTexts.last == "git status")
    #expect(coordinator.performUndo())
    #expect(context.deletedCount == "git status".count)
    await dictate(failure)
    coordinator.dismissRecovery()
    for round in 1...5 {
      await dictate(#"{"rawText":"code \#(round)","polishApplied":false}"#)
    }
    #expect(context.insertedTexts.suffix(5) == (1...5).map { "code \($0)" }[...])
    #expect(try !host.hasPendingInsertion())
  }

  @Test @MainActor
  func testVoiceSessionPiPDictationAndStagedAudioDelivery() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let liveness = MockHostLivenessPort()
    let audio = MockAudioRuntimePort()
    let speech = MockNativeSpeechPort()
    let staged = MockStagedAudioPort()

    var historyRefreshCount = 0
    let (historyUpdates, historyUpdated) = AsyncStream<Int>.makeStream()
    defer { historyUpdated.finish() }
    var historyIterator = historyUpdates.makeAsyncIterator()

    core.handlers["finishDictation"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "rawText": "hello world",
        "finalText": "Hello, world!",
        "polishApplied": true,
        "historyId": "hist-1",
      ])
    }
    core.handlers["processStagedAudio"] = { _ in
      try JSONSerialization.data(withJSONObject: [
        "rawText": "测试语音",
        "finalText": "测试语音。",
        "polishApplied": true,
        "historyId": "hist-2",
      ])
    }

    let useCase = VoiceSessionUseCase(
      core: core,
      mailbox: mailbox,
      liveness: liveness,
      audio: audio,
      speech: speech,
      stagedAudio: staged
    )
    useCase.onHistoryUpdated = {
      historyRefreshCount += 1
      historyUpdated.yield(historyRefreshCount)
    }
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .consumed },
      feedPCM: { _, _ in },
      voice: useCase,
      core: core
    )

    useCase.handleSceneActiveChanged(isForeground: true)
    #expect(audio.isPiPActive, "Opening the host must restore enabled keep-alive")
    useCase.updatePreferences { $0.pipAutoKeepAlive = false }
    useCase.handleSceneActiveChanged(isForeground: false)
    #expect(!audio.isPiPActive)
    useCase.updatePreferences { $0.pipAutoKeepAlive = true }
    #expect(audio.isPiPActive)

    // 1. Live PiP dictation flow
    let sessionID = UUID()
    let target = InputTarget(documentIdentifier: "doc-1", beforeHash: "aa", afterHash: "bb")
    let intent = KeyboardVoiceIntent(sessionID: sessionID, mode: .dictation, stylePackID: "builtin.light", inputTarget: target)
    await useCase.handleIPCCommand(VoiceIPCCommand(action: .startPiP, intent: intent))

    #expect(useCase.phase == .recording)
    #expect(audio.startCount == 1)

    // Partial transcript writeback to Mailbox
    let partialJSON = try JSONSerialization.data(withJSONObject: [
      "session": sessionID.uuidString.lowercased(),
      "text": "hello",
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "partialTranscript", payloadData: partialJSON))
    await dispatcher.waitUntilIdle()
    #expect(useCase.partialText == "hello")
    #expect(mailbox.hostStatuses.last?.partialText == "hello")

    // Finish session -> transactional InsertionRequest written & history refreshed asynchronously
    await useCase.handleIPCCommand(VoiceIPCCommand(action: .stopPiP, intent: intent))
    #expect(useCase.phase == .idle)
    #expect(mailbox.storedInsertions.count == 1)
    #expect(mailbox.storedInsertions.first?.text == "Hello, world!")
    #expect(mailbox.storedInsertions.first?.target == target)
    let firstRefresh = await historyIterator.next()
    #expect(firstRefresh == 1)
    #expect(historyRefreshCount == 1)

    // 2. Staged audio processing cleans up staged file and delivers insertion
    let stagedID = UUID()
    let stagedURL = URL(fileURLWithPath: "/tmp/\(stagedID.uuidString.lowercased()).pcm")
    staged.files["\(stagedID.uuidString.lowercased()).pcm"] = stagedURL
    let stagedIntent = KeyboardVoiceIntent(sessionID: stagedID, mode: .translation, targetLanguage: "en", inputTarget: target)
    await useCase.handleIPCCommand(
      VoiceIPCCommand(
        action: .processStagedAudio,
        intent: stagedIntent,
        stagedAudioFilename: "\(stagedID.uuidString.lowercased()).pcm"
      )
    )
    #expect(staged.removedURLs == [stagedURL])
    #expect(mailbox.storedInsertions.count == 2)
    #expect(mailbox.storedInsertions.last?.text == "测试语音。")
    let secondRefresh = await historyIterator.next()
    #expect(secondRefresh == 2)
    #expect(historyRefreshCount == 2)

    // 3. Engine & locale switching invalidates preparation and persists preferences
    await useCase.selectLocalEngine(.appleSpeechAnalyzer)
    await useCase.selectSpeechLocale("ja-JP")
    #expect(useCase.preferences.preferredLocalEngine == .appleSpeechAnalyzer)
    #expect(useCase.preferences.preferredSpeechLocale == "ja-JP")
    #expect(speech.invalidateCount == 1)
  }

  @Test @MainActor
  func testAuxiliaryNativeTranscriptionAllowedWhenIdleAndUnownedLiveRejected() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let liveness = MockHostLivenessPort()
    let audio = MockAudioRuntimePort()
    let speech = MockNativeSpeechPort()
    speech.nextTranscript = "重转写成功"
    let staged = MockStagedAudioPort()
    let useCase = VoiceSessionUseCase(
      core: core,
      mailbox: mailbox,
      liveness: liveness,
      audio: audio,
      speech: speech,
      stagedAudio: staged
    )
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .consumed },
      feedPCM: { _, _ in },
      voice: useCase,
      core: core
    )

    // Non-auxiliary session with no matching activeSessionID must still be rejected.
    let liveID = UUID()
    let rejectedStart = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-live-unowned",
      "session": liveID.uuidString.lowercased(),
      "provider": "apple-speech",
      "language": "zh-CN",
      "auxiliary": false,
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeStart", payloadData: rejectedStart))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-live-unowned")
    #expect(core.replies.last?.ok == false)
    #expect(speech.startedSessions.isEmpty)

    // Auxiliary history retranscription session is accepted when idle.
    let auxID = UUID()
    let auxStart = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-aux-start",
      "session": auxID.uuidString.lowercased(),
      "provider": "apple-speech",
      "language": "zh-CN",
      "auxiliary": true,
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeStart", payloadData: auxStart))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-aux-start")
    #expect(core.replies.last?.ok == true)
    #expect(speech.startedSessions.map(\.id) == [auxID])

    let auxFinish = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-aux-finish",
      "session": auxID.uuidString.lowercased(),
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeFinish", payloadData: auxFinish))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-aux-finish")
    #expect(core.replies.last?.ok == true)
    #expect(core.replies.last?.value?["text"] as? String == "重转写成功")
  }

  @Test @MainActor
  func testMemoryWarningDefersWhileBusyAndReleasesAfterFinishOrCancel() async throws {
    let core = MockCoreControlPort()
    core.handlers["finishDictation"] = { _ in Data(#"{"text":"完成"}"#.utf8) }
    let speech = MockNativeSpeechPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: speech, stagedAudio: MockStagedAudioPort()
    )

    await voice.handleMemoryWarning()
    #expect(speech.memoryWarningCount == 1)

    await voice.startSession(intent: KeyboardVoiceIntent(mode: .dictation))
    await voice.handleMemoryWarning()
    #expect(speech.memoryWarningCount == 1)
    await voice.finishSession()
    #expect(speech.memoryWarningCount == 2)

    await voice.startSession(intent: KeyboardVoiceIntent(mode: .dictation))
    await voice.handleMemoryWarning()
    #expect(speech.memoryWarningCount == 2)
    await voice.cancelSession()
    #expect(speech.memoryWarningCount == 3)
  }

  @Test @MainActor
  func testDeleteModelGuardsBusyAndConcurrentDownloadAndCloseRevokesAuxiliarySession() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let (deleteEntered, enterDelete) = AsyncStream<Void>.makeStream()
    let (deleteGate, releaseDelete) = AsyncStream<Void>.makeStream()
    speech.deleteHandler = {
      enterDelete.yield(())
      for await _ in deleteGate { break }
    }
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: speech, stagedAudio: MockStagedAudioPort()
    )
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .consumed },
      feedPCM: { _, _ in },
      voice: voice,
      core: core
    )

    let liveID = UUID()
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: liveID, mode: .dictation))
    do {
      try await voice.deleteSenseVoiceModel()
      Issue.record("Delete must not abort an active dictation")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    #expect(speech.deleteCount == 0)
    await voice.cancelSession()
    #expect(speech.cancelledSessions == [liveID])

    let deleteTask = Task { try await voice.deleteSenseVoiceModel() }
    for await _ in deleteEntered { break }
    let downloadedDuringDelete = await voice.downloadSenseVoiceModel()
    #expect(!downloadedDuringDelete)
    #expect(speech.downloadCount == 0)
    do {
      try await voice.deleteSenseVoiceModel()
      Issue.record("Concurrent delete must be rejected")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    releaseDelete.finish()
    try await deleteTask.value
    #expect(speech.deleteCount == 1)

    let auxID = UUID()
    let auxStart = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-aux-close",
      "session": auxID.uuidString.lowercased(),
      "provider": "ios-sensevoice",
      "auxiliary": true,
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeStart", payloadData: auxStart))
    await dispatcher.waitUntilIdle()
    let auxStartReply = try #require(core.replies.first(where: { $0.requestID == "req-aux-close" }))
    #expect(auxStartReply.ok)
    await voice.close().value
    await voice.close().value
    #expect(speech.cancelledSessions == [liveID, auxID])
    #expect(speech.closeCount == 1)

    let lateFinish = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-aux-after-close",
      "session": auxID.uuidString.lowercased(),
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeFinish", payloadData: lateFinish))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-aux-after-close")
    #expect(core.replies.last?.ok == false)
  }

  @Test @MainActor
  func testNativeTranscribeFinishRejectsMalformedAndSupersededSessionResult() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let (finishEntered, enterFinish) = AsyncStream<Void>.makeStream()
    let (finishGate, releaseFinish) = AsyncStream<Void>.makeStream()
    speech.finishHandler = { _ in
      enterFinish.yield(())
      for await _ in finishGate { break }
      return "stale-A"
    }
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: speech, stagedAudio: MockStagedAudioPort()
    )
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .consumed },
      feedPCM: { _, _ in },
      voice: voice,
      core: core
    )

    let sessionA = UUID()
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: sessionA, mode: .dictation))
    let malformed = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-bad-id",
      "session": "not-a-uuid",
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeFinish", payloadData: malformed))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-bad-id")
    #expect(core.replies.last?.ok == false)

    let startA = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-start-a",
      "session": sessionA.uuidString.lowercased(),
      "provider": "apple-speech",
      "language": "zh-CN",
      "auxiliary": false,
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeStart", payloadData: startA))
    await dispatcher.waitUntilIdle()
    let startReplyA = try #require(core.replies.first(where: { $0.requestID == "req-start-a" }))
    #expect(startReplyA.ok)
    #expect(speech.startedSessions.map(\.id) == [sessionA])

    let finishA = try JSONSerialization.data(withJSONObject: [
      "requestId": "req-finish-a",
      "session": sessionA.uuidString.lowercased(),
    ])
    dispatcher.enqueueEvent(CoreHostEvent(name: "nativeTranscribeFinish", payloadData: finishA))
    for await _ in finishEntered { break }

    let sessionB = UUID()
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: sessionB, mode: .dictation))
    releaseFinish.finish()
    await dispatcher.waitUntilIdle()

    let replyA = try #require(core.replies.first(where: { $0.requestID == "req-finish-a" }))
    #expect(replyA.ok == false)
    #expect(replyA.value == nil)
    #expect(voice.activeSessionID == sessionB)
    #expect(voice.phase == .recording)
  }

  @Test @MainActor
  func testDeleteSenseVoiceModelRejectsWhilePreparingEngine() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    mailbox.preferences.preferredLocalEngine = .senseVoice
    let speech = MockNativeSpeechPort()
    speech.senseVoiceInstallStatusValue = .installed(sizeBytes: 229_000_000)

    let (prepareEntered, enterPrepare) = AsyncStream<Void>.makeStream()
    let (prepareGate, releasePrepare) = AsyncStream<Void>.makeStream()
    speech.prepareHandler = { _, _, _ in
      enterPrepare.yield(())
      for await _ in prepareGate { break }
    }

    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: speech, stagedAudio: MockStagedAudioPort()
    )

    let prepareTask = Task {
      await voice.prepareSelectedEngine(allowDownload: false)
    }
    for await _ in prepareEntered { break }
    #expect(voice.isPreparingEngine)

    do {
      try await voice.deleteSenseVoiceModel()
      Issue.record("Delete must reject while prepareSelectedEngine is active")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    #expect(speech.deleteCount == 0)

    releasePrepare.finish()
    await prepareTask.value
    #expect(!voice.isPreparingEngine)
    try await voice.deleteSenseVoiceModel()
    #expect(speech.deleteCount == 1)
  }

  @Test @MainActor
  func keyboardCancelPreemptsHardwareAndStagedProcessing() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let audio = MockAudioRuntimePort()
    let staged = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: audio, speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    let (started, signalStart) = AsyncStream<Void>.makeStream()
    let (hold, release) = AsyncStream<Void>.makeStream()
    audio.onStartCapture = {
      signalStart.finish()
      for await _ in hold {}
    }
    let live = KeyboardVoiceIntent(mode: .dictation)
    mailbox.pendingCommand = VoiceIPCCommand(action: .startPiP, intent: live)
    await voice.processPendingIPCCommand()
    for await _ in started {}
    mailbox.pendingCommand = VoiceIPCCommand(action: .cancel, intent: live)
    await voice.processPendingIPCCommand()
    #expect(audio.cancelCount == 1)
    #expect(voice.phase == .idle)
    release.finish()

    let clip = KeyboardVoiceIntent(mode: .dictation, inputTarget: InputTarget(
      documentIdentifier: "doc"
    ))
    let name = StreamingStagedAudio.filename(for: clip.sessionID)
    staged.files[name] = URL(fileURLWithPath: "/tmp/\(name)")
    let (processing, signalProcessing) = AsyncStream<Void>.makeStream()
    let (wait, resume) = AsyncStream<Void>.makeStream()
    core.handlers["processStagedAudio"] = { _ in
      signalProcessing.finish()
      for await _ in wait {}
      return Data(#"{"rawText":"late","finalText":"late","polishApplied":false}"#.utf8)
    }
    mailbox.pendingCommand = VoiceIPCCommand(action: .processStagedAudio, intent: clip, stagedAudioFilename: name)
    await voice.processPendingIPCCommand()
    for await _ in processing {}
    mailbox.pendingCommand = VoiceIPCCommand(action: .cancel, intent: clip)
    await voice.processPendingIPCCommand()
    #expect(voice.phase == .idle)
    #expect(staged.removedURLs.count == 1)
    resume.finish()
    await Task.yield()
    #expect(staged.removedURLs.count == 1)
    #expect(voice.recoverableStagedAudios.isEmpty)
    #expect(mailbox.storedInsertions.isEmpty)
  }

  @Test @MainActor
  func cancelBeforeStagedAudioStartCleansFileAndNeverCallsCoreOrBlocksNextSession() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let staged = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    let target = InputTarget(documentIdentifier: "doc-early-cancel")
    let early = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
    let earlyName = StreamingStagedAudio.filename(for: early.sessionID)
    let earlyURL = URL(fileURLWithPath: "/tmp/\(earlyName)")
    staged.files[earlyName] = earlyURL

    // Cancel arrives BEFORE processStagedAudio for the same session.
    await voice.handleIPCCommand(VoiceIPCCommand(action: .cancel, intent: early))
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: early, stagedAudioFilename: earlyName
    ))

    #expect(core.calls.filter { $0.action == "processStagedAudio" }.isEmpty)
    #expect(staged.removedURLs == [earlyURL])
    #expect(voice.recoverableStagedAudios.isEmpty)
    #expect(voice.phase == .idle)

    // Subsequent session succeeds cleanly.
    let next = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
    let nextName = StreamingStagedAudio.filename(for: next.sessionID)
    let nextURL = URL(fileURLWithPath: "/tmp/\(nextName)")
    staged.files[nextName] = nextURL
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"next round","finalText":"Next round.","polishApplied":true,"historyId":"h-next"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: next, stagedAudioFilename: nextName
    ))
    #expect(mailbox.storedInsertions.map(\.text) == ["Next round."])
    #expect(staged.removedURLs == [earlyURL, nextURL])
  }

  @Test @MainActor
  func retryPolishCancelAndPreemptionForwardSessionCancelAndPreserveRecoveryDraft() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let staged = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    let target = InputTarget(documentIdentifier: "doc-retry")
    let originalIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let draft = InsertionRequest(
      sessionID: originalIntent.sessionID,
      text: "git status",
      rawText: "git status",
      target: target,
      retryIntent: originalIntent,
      historyID: "hist-draft-1"
    )
    try mailbox.storeInsertion(draft, replacing: nil)

    // 1. Cancel an in-flight retryPolish: must forward session-scoped cancelDictation and keep recovery draft.
    let (polishEntered, signalPolishEntered) = AsyncStream<Void>.makeStream()
    let (polishHold, releasePolish) = AsyncStream<Void>.makeStream()
    var receivedSession: String?
    core.handlers["polishText"] = { payload in
      receivedSession = payload["session"] as? String
      signalPolishEntered.finish()
      for await _ in polishHold {}
      return Data(#"{"finalText":"Late stale polish","polishApplied":true}"#.utf8)
    }

    let retry1 = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    mailbox.pendingCommand = VoiceIPCCommand(
      action: .retryPolish, intent: retry1, retryInsertionID: draft.id
    )
    await voice.processPendingIPCCommand()
    for await _ in polishEntered {}
    #expect(receivedSession == retry1.sessionID.uuidString.lowercased())

    mailbox.pendingCommand = VoiceIPCCommand(action: .cancel, intent: retry1)
    await voice.processPendingIPCCommand()
    #expect(voice.phase == .idle)
    releasePolish.finish()
    await Task.yield()

    let cancelSessions1 = core.calls
      .filter { $0.action == "cancelDictation" }
      .compactMap { $0.payload["session"] as? String }
    #expect(cancelSessions1.contains(retry1.sessionID.uuidString.lowercased()))
    #expect(try mailbox.polishDraft(draft.id)?.rawText == "git status")
    #expect(mailbox.storedInsertions.count == 1)

    // 2. Preempt an in-flight retryPolish with a newer recording: late retry result must not touch new session or draft.
    let (polish2Entered, signalPolish2Entered) = AsyncStream<Void>.makeStream()
    let (polish2Hold, releasePolish2) = AsyncStream<Void>.makeStream()
    core.handlers["polishText"] = { _ in
      signalPolish2Entered.finish()
      for await _ in polish2Hold {}
      return Data(#"{"finalText":"Wrong late retry","polishApplied":true}"#.utf8)
    }
    let retry2 = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target, createdAt: Date()
    )
    mailbox.pendingCommand = VoiceIPCCommand(
      action: .retryPolish, intent: retry2, retryInsertionID: draft.id
    )
    await voice.processPendingIPCCommand()
    for await _ in polish2Entered {}

    let newer = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target,
      createdAt: retry2.createdAt.addingTimeInterval(1)
    )
    let newerName = StreamingStagedAudio.filename(for: newer.sessionID)
    staged.files[newerName] = URL(fileURLWithPath: "/tmp/\(newerName)")
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"fresh clip","finalText":"Fresh clip.","polishApplied":true,"historyId":"h-fresh"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: newer, stagedAudioFilename: newerName
    ))
    releasePolish2.finish()
    await Task.yield()

    #expect(mailbox.storedInsertions.map(\.text).contains("Fresh clip."))
    #expect(!mailbox.storedInsertions.map(\.text).contains("Wrong late retry"))
    #expect(try mailbox.polishDraft(draft.id)?.rawText == "git status")
  }

  @Test @MainActor
  func stagedAudioPreFailureIsRecoverableAndOnlyArchivedOrExplicitCancelDeletesFile() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let staged = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    var historyUpdates = 0
    voice.onHistoryUpdated = { historyUpdates += 1 }
    let target = InputTarget(documentIdentifier: "doc-recover")

    // 1. Pre-archive failure preserves file and records recoverable entry.
    let intent1 = KeyboardVoiceIntent(mode: .translation, targetLanguage: "English", inputTarget: target)
    let name1 = StreamingStagedAudio.filename(for: intent1.sessionID)
    let url1 = URL(fileURLWithPath: "/tmp/\(name1)")
    staged.files[name1] = url1
    core.handlers["processStagedAudio"] = { _ in throw ApplicationFailure.coreUnavailable }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: intent1, stagedAudioFilename: name1
    ))

    #expect(staged.removedURLs.isEmpty, "pre-archive failure must never delete the user's staged audio")
    #expect(voice.recoverableStagedAudios.map(\.sessionID) == [intent1.sessionID])

    // Retrying recoverable staged audio succeeds and cleans up the file once delivered.
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"recovered speech","finalText":"Recovered speech.","polishApplied":true,"historyId":"h-rec"}"#.utf8)
    }
    let recovered = await voice.retryRecoverableStagedAudio(sessionID: intent1.sessionID)
    #expect(recovered)
    #expect(voice.recoverableStagedAudios.isEmpty)
    #expect(staged.removedURLs == [url1])
    #expect(mailbox.storedInsertions.isEmpty, "History recovery must not deliver into the previous app")
    #expect(voice.lastOutcome?.historyId == "h-rec")

    // 2. Failure where Core confirms `audio_archived` deletes the redundant staged file and refreshes history.
    let intent2 = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
    let name2 = StreamingStagedAudio.filename(for: intent2.sessionID)
    let url2 = URL(fileURLWithPath: "/tmp/\(name2)")
    staged.files[name2] = url2
    core.handlers["processStagedAudio"] = { _ in
      throw CoreBridgeError(code: "audio_archived", message: "网络连接失败，请检查网络后重试")
    }
    let beforeHistoryUpdates = historyUpdates
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: intent2, stagedAudioFilename: name2
    ))
    await Task.yield()
    #expect(staged.removedURLs == [url1, url2])
    #expect(voice.recoverableStagedAudios.isEmpty)
    #expect(historyUpdates > beforeHistoryUpdates)

    // 3. Preempted unarchived staged audio stays recoverable until explicitly discarded.
    let intent3 = KeyboardVoiceIntent(mode: .dictation, inputTarget: target, createdAt: Date())
    let name3 = StreamingStagedAudio.filename(for: intent3.sessionID)
    let url3 = URL(fileURLWithPath: "/tmp/\(name3)")
    staged.files[name3] = url3
    let (entered3, signalEntered3) = AsyncStream<Void>.makeStream()
    let (hold3, release3) = AsyncStream<Void>.makeStream()
    core.handlers["processStagedAudio"] = { _ in
      signalEntered3.finish()
      for await _ in hold3 {}
      return Data(#"{"rawText":"late3","finalText":"late3","polishApplied":false}"#.utf8)
    }
    mailbox.pendingCommand = VoiceIPCCommand(
      action: .processStagedAudio, intent: intent3, stagedAudioFilename: name3
    )
    await voice.processPendingIPCCommand()
    for await _ in entered3 {}

    let intent4 = KeyboardVoiceIntent(
      mode: .dictation, inputTarget: target, createdAt: intent3.createdAt.addingTimeInterval(1)
    )
    let name4 = StreamingStagedAudio.filename(for: intent4.sessionID)
    let url4 = URL(fileURLWithPath: "/tmp/\(name4)")
    staged.files[name4] = url4
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"fourth","finalText":"Fourth.","polishApplied":true,"historyId":"h-4"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: intent4, stagedAudioFilename: name4
    ))
    release3.finish()
    await Task.yield()

    #expect(!staged.removedURLs.contains(url3), "preempted unarchived audio must remain recoverable")
    #expect(staged.removedURLs.contains(url4))
    #expect(voice.recoverableStagedAudios.map(\.sessionID) == [intent3.sessionID])

    voice.discardRecoverableStagedAudio(sessionID: intent3.sessionID)
    #expect(staged.removedURLs.contains(url3))
    #expect(voice.recoverableStagedAudios.isEmpty)

    // 4. Bounded retention cap and TTL prevent unbounded disk accumulation.
    core.handlers["processStagedAudio"] = { _ in throw ApplicationFailure.coreUnavailable }
    var createdURLs: [URL] = []
    for _ in 0..<(StagedAudioRecovery.capacity + 2) {
      let intent = KeyboardVoiceIntent(mode: .dictation, inputTarget: target)
      let name = StreamingStagedAudio.filename(for: intent.sessionID)
      let url = URL(fileURLWithPath: "/tmp/\(name)")
      staged.files[name] = url
      createdURLs.append(url)
      await voice.handleIPCCommand(VoiceIPCCommand(
        action: .processStagedAudio, intent: intent, stagedAudioFilename: name
      ))
    }
    #expect(voice.recoverableStagedAudios.count == StagedAudioRecovery.capacity)
    #expect(staged.removedURLs.contains(createdURLs[0]))
    #expect(staged.removedURLs.contains(createdURLs[1]))
    #expect(!staged.removedURLs.contains(createdURLs.last!))

    voice.pruneRecoverableStagedAudios(
      now: Date().addingTimeInterval(StreamingStagedAudio.retention + 10)
    )
    #expect(voice.recoverableStagedAudios.isEmpty)
    for url in createdURLs {
      #expect(staged.removedURLs.contains(url))
    }
  }

  @Test @MainActor
  func recoverableStagedAudioPersistsAcrossInstancesAndProtectsBackgroundExpiration() async throws {
    let fm = FileManager.default
    let containerDir = fm.temporaryDirectory.appendingPathComponent("openless-staged-\(UUID().uuidString)", isDirectory: true)
    let outsideDir = fm.temporaryDirectory.appendingPathComponent("openless-outside-\(UUID().uuidString)", isDirectory: true)
    try fm.createDirectory(at: containerDir, withIntermediateDirectories: true)
    try fm.createDirectory(at: outsideDir, withIntermediateDirectories: true)
    defer {
      try? fm.removeItem(at: containerDir)
      try? fm.removeItem(at: outsideDir)
    }

    let mailboxURL = containerDir.appendingPathComponent("ipc/mailbox.sqlite3")
    let mailbox1 = try Mailbox(url: mailboxURL)
    let staged1 = SharedStagedAudioAdapter(containerURL: containerDir, mailbox: mailbox1)

    func writePCM(sessionID: UUID) throws -> StagedAudioDescriptor {
      let writer = try StreamingStagedAudio.makeWriter(in: containerDir, sessionID: sessionID)
      try writer.append(Data(repeating: 0x11, count: StreamingStagedAudio.minimumBytes))
      return try writer.finish()
    }

    func writeWAV(sessionID: UUID) throws -> StagedAudioDescriptor {
      let writer = try StreamingStagedAudio.makeWAVWriter(in: containerDir, sessionID: sessionID)
      try writer.append(Data(repeating: 0x22, count: StreamingStagedAudio.minimumBytes))
      return try writer.finish()
    }

    // A newer or unreadable index must survive an attempted write. Once
    // readable, reconciliation merges in-memory failures and persists them.
    let index = PersistedStagedAudioRecord.mailboxKey
    try mailbox1.set("unreadable index", for: index)
    var recovery = StagedAudioRecovery(storage: staged1)
    let interrupted = KeyboardVoiceIntent(mode: .dictation, inputTarget: InputTarget(documentIdentifier: ""))
    let clip = try writePCM(sessionID: interrupted.sessionID)
    recovery.start(StagedAudioClip(
      intent: interrupted, filename: clip.filename,
      audioURL: clip.fileURL.resolvingSymlinksInPath().standardizedFileURL, recordedAt: Date()
    ))
    recovery.interrupt(sessionID: interrupted.sessionID)
    #expect(try mailbox1.value(String.self, for: index) == "unreadable index")
    try mailbox1.remove(for: index)
    recovery.reconcile()
    #expect(try staged1.loadRecoverableStagedAudios().map(\.filename) == [clip.filename])
    recovery.discard(sessionID: interrupted.sessionID)

    let target1 = InputTarget(
      documentIdentifier: "secret-doc-1",
      beforeHash: "aa11",
      afterHash: "bb22",
      hostBundleHint: "com.apple.mobilenotes"
    )
    let target3 = InputTarget(
      documentIdentifier: "secret-doc-3",
      beforeHash: "cc33",
      afterHash: "dd44",
      hostBundleHint: "com.tencent.xin"
    )

    let intent1 = KeyboardVoiceIntent(
      mode: .translation,
      stylePackID: "coding",
      targetLanguage: "English",
      inputTarget: target1
    )
    let desc1 = try writePCM(sessionID: intent1.sessionID)

    let intent2 = KeyboardVoiceIntent(
      mode: .dictation,
      stylePackID: "builtin.raw",
      inputTarget: target1,
      createdAt: intent1.createdAt.addingTimeInterval(1)
    )
    let desc2 = try writePCM(sessionID: intent2.sessionID)

    let intent3 = KeyboardVoiceIntent(
      mode: .dictation,
      stylePackID: "builtin.light",
      inputTarget: target3,
      createdAt: intent2.createdAt.addingTimeInterval(1)
    )
    let desc3 = try writeWAV(sessionID: intent3.sessionID)

    // Untracked file in voice-audio and symlink escaping voice-audio must never be imported or touched.
    let audioDir = StreamingStagedAudio.directoryURL(in: containerDir)
    let untrackedURL = audioDir.appendingPathComponent("untracked-stranger.pcm")
    try Data(repeating: 0x33, count: 64).write(to: untrackedURL)

    let outsideURL = outsideDir.appendingPathComponent("outside-secret.pcm")
    try Data(repeating: 0x44, count: 64).write(to: outsideURL)
    let symlinkName = "symlink-escape.pcm"
    let symlinkURL = audioDir.appendingPathComponent(symlinkName)
    try fm.createSymbolicLink(at: symlinkURL, withDestinationURL: outsideURL)

    let staleExpiredSessionID = UUID()
    let staleDesc = try writePCM(sessionID: staleExpiredSessionID)

    // 1. Instance 1: background assertion expiration protects unarchived audio,
    //    releases this session, and does not disturb the next round.
    let core1 = MockCoreControlPort()
    let speech1 = MockNativeSpeechPort()
    let background1 = MockBackgroundProcessingPort()
    let voice1 = VoiceSessionUseCase(
      core: core1,
      mailbox: MailboxApplicationAdapter(mailbox: mailbox1),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech1,
      stagedAudio: staged1,
      background: background1
    )

    let (entered1, signalEntered1) = AsyncStream<Void>.makeStream()
    let (hold1, release1) = AsyncStream<Void>.makeStream()
    core1.handlers["processStagedAudio"] = { _ in
      signalEntered1.finish()
      for await _ in hold1 {}
      return Data(#"{"rawText":"late1","finalText":"late1","polishApplied":false,"historyId":"late-1"}"#.utf8)
    }

    try mailbox1.writeCommand(VoiceIPCCommand(
      action: .processStagedAudio,
      intent: intent1,
      stagedAudioFilename: desc1.filename
    ))
    await voice1.processPendingIPCCommand()
    for await _ in entered1 {}

    #expect(voice1.phase == .processing)
    #expect(background1.activeCount == 1)
    let inFlightPersisted = try mailbox1.value(
      [PersistedStagedAudioRecord].self,
      for: PersistedStagedAudioRecord.mailboxKey
    )
    #expect(inFlightPersisted?.map(\.filename) == [desc1.filename])

    // OS expires round 1's background assertion synchronously.
    background1.expireOldest()
    #expect(background1.activeCount == 0)
    #expect(background1.endCount == 1)
    #expect(!voice1.phase.isBusy)
    #expect(voice1.activeSessionID == nil)
    #expect(voice1.recoverableStagedAudios.map(\.sessionID) == [intent1.sessionID])
    #expect(fm.fileExists(atPath: desc1.fileURL.path))

    // Round 2 immediately succeeds without being blocked or broken by Round 1's expiration.
    core1.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"round two","finalText":"Round two.","polishApplied":true,"historyId":"h-2"}"#.utf8)
    }
    await voice1.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio,
      intent: intent2,
      stagedAudioFilename: desc2.filename
    ))
    release1.finish()
    await Task.yield()

    #expect(!fm.fileExists(atPath: desc2.fileURL.path))
    #expect(fm.fileExists(atPath: desc1.fileURL.path))
    #expect(background1.activeCount == 0)
    #expect(background1.beginCount == 2)
    #expect(background1.endCount == 2)
    #expect(speech1.cancelledSessions.contains(intent1.sessionID))
    #expect(core1.calls.contains {
      $0.action == "cancelDictation" && ($0.payload["session"] as? String) == intent1.sessionID.uuidString.lowercased()
    })

    // 2. Round 3 (.wav) is in-flight when the process is killed (close without explicit cancel).
    let (entered3, signalEntered3) = AsyncStream<Void>.makeStream()
    let (hold3, release3) = AsyncStream<Void>.makeStream()
    core1.handlers["processStagedAudio"] = { _ in
      signalEntered3.finish()
      for await _ in hold3 {}
      return Data(#"{"rawText":"never","finalText":"never","polishApplied":false}"#.utf8)
    }
    try mailbox1.writeCommand(VoiceIPCCommand(
      action: .processStagedAudio,
      intent: intent3,
      stagedAudioFilename: desc3.filename
    ))
    await voice1.processPendingIPCCommand()
    for await _ in entered3 {}
    #expect(voice1.phase == .processing)

    await voice1.close().value
    release3.finish()
    mailbox1.close(checkpoint: true)

    // Verify persisted Mailbox KV contains only safe minimal metadata (no paths, targets, errors, transcripts).
    let mailbox2 = try Mailbox(url: mailboxURL)
    let savedBeforeRestore = try #require(try mailbox2.value(
      [PersistedStagedAudioRecord].self,
      for: PersistedStagedAudioRecord.mailboxKey
    ))
    #expect(savedBeforeRestore.map(\.filename) == [desc1.filename, desc3.filename])
    let encodedJSON = String(decoding: try SharedContract.encode(savedBeforeRestore), as: UTF8.self)
    #expect(!encodedJSON.contains(containerDir.path))
    #expect(!encodedJSON.contains("secret-doc"))
    #expect(!encodedJSON.contains("com.apple.mobilenotes"))
    #expect(!encodedJSON.contains("com.tencent.xin"))
    #expect(!encodedJSON.contains("后台处理"))
    #expect(!encodedJSON.contains("Round two"))

    // Inject traversal, symlink, missing, and expired entries into KV before Instance 2 boots.
    let corruptedRecords = savedBeforeRestore + [
      PersistedStagedAudioRecord(sessionID: UUID(), filename: "../outside-secret.pcm", mode: .dictation),
      PersistedStagedAudioRecord(sessionID: UUID(), filename: symlinkName, mode: .dictation),
      PersistedStagedAudioRecord(sessionID: UUID(), filename: "missing-audio.pcm", mode: .dictation),
      PersistedStagedAudioRecord(
        sessionID: staleExpiredSessionID,
        filename: staleDesc.filename,
        mode: .dictation,
        recordedAt: Date().addingTimeInterval(-(StreamingStagedAudio.retention + 60))
      ),
    ]
    try mailbox2.set(corruptedRecords, for: PersistedStagedAudioRecord.mailboxKey)
    try mailbox2.revokePendingInsertions(forSessionID: intent2.sessionID)

    // 3. Instance 2 restores valid in-flight & failed entries across restart,
    //    rejects unsafe/unknown/expired files, retries into history only, and cleans up on archive.
    let core2 = MockCoreControlPort()
    let staged2 = SharedStagedAudioAdapter(containerURL: containerDir, mailbox: mailbox2)
    let voice2 = VoiceSessionUseCase(
      core: core2,
      mailbox: MailboxApplicationAdapter(mailbox: mailbox2),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: MockNativeSpeechPort(),
      stagedAudio: staged2
    )
    var historyRefreshCount = 0
    voice2.onHistoryUpdated = { historyRefreshCount += 1 }

    #expect(voice2.recoverableStagedAudios.map(\.filename) == [desc1.filename, desc3.filename])
    let restored1 = try #require(voice2.recoverableStagedAudios.first { $0.filename == desc1.filename })
    #expect(restored1.intent.mode == .translation)
    #expect(restored1.intent.stylePackID == "coding")
    #expect(restored1.intent.targetLanguage == "English")
    #expect(restored1.intent.inputTarget.documentIdentifier.isEmpty)
    #expect(restored1.intent.inputTarget.hostBundleHint == nil)

    let restored3 = try #require(voice2.recoverableStagedAudios.first { $0.filename == desc3.filename })
    #expect(restored3.intent.mode == .dictation)
    #expect(restored3.intent.stylePackID == "builtin.light")
    #expect(restored3.intent.inputTarget.documentIdentifier.isEmpty)

    #expect(!fm.fileExists(atPath: staleDesc.fileURL.path), "Expired tracked staged audio must be pruned")
    #expect(fm.fileExists(atPath: untrackedURL.path), "Untracked files in voice-audio must never be scanned or deleted")
    #expect(fm.fileExists(atPath: outsideURL.path), "Symlink target outside App Group must remain untouched")
    #expect(
      try mailbox2.value([PersistedStagedAudioRecord].self, for: PersistedStagedAudioRecord.mailboxKey)?.map(\.filename)
        == [desc1.filename, desc3.filename]
    )

    // Retry recovered .pcm: writes to history only (zero pending keyboard insertion) and removes file + KV entry.
    core2.handlers["processStagedAudio"] = { payload in
      #expect(payload["mode"] as? String == "translation")
      #expect(payload["stylePackId"] as? String == "coding")
      #expect(payload["targetLanguage"] as? String == "English")
      #expect((payload["audioPath"] as? String)?.hasSuffix("/\(desc1.filename)") == true)
      return Data(#"{"rawText":"恢复成功","finalText":"Recovered.","polishApplied":true,"historyId":"hist-restored-1"}"#.utf8)
    }
    let retried1 = await voice2.retryRecoverableStagedAudio(sessionID: restored1.sessionID)
    await Task.yield()
    #expect(retried1)
    #expect(!fm.fileExists(atPath: desc1.fileURL.path))
    #expect(try !mailbox2.hasPendingInsertion(), "History retry must never deliver into the old input field")
    #expect(historyRefreshCount >= 1)
    #expect(voice2.recoverableStagedAudios.map(\.filename) == [desc3.filename])
    #expect(
      try mailbox2.value([PersistedStagedAudioRecord].self, for: PersistedStagedAudioRecord.mailboxKey)?.map(\.filename)
        == [desc3.filename]
    )

    // Retry recovered .wav where Core confirms audio_archived: removes file + clears KV completely.
    core2.handlers["processStagedAudio"] = { payload in
      #expect(payload["mode"] as? String == "dictation")
      #expect(payload["stylePackId"] as? String == "builtin.light")
      #expect((payload["audioPath"] as? String)?.hasSuffix("/\(desc3.filename)") == true)
      throw CoreBridgeError(code: "audio_archived", message: "识别失败但音频已归档")
    }
    let beforeArchiveHistory = historyRefreshCount
    let retried3 = await voice2.retryRecoverableStagedAudio(sessionID: restored3.sessionID)
    await Task.yield()
    #expect(retried3)
    #expect(!fm.fileExists(atPath: desc3.fileURL.path))
    #expect(voice2.recoverableStagedAudios.isEmpty)
    #expect(historyRefreshCount > beforeArchiveHistory)
    #expect(try mailbox2.value([PersistedStagedAudioRecord].self, for: PersistedStagedAudioRecord.mailboxKey) == nil)
    mailbox2.close(checkpoint: true)

    // Instance 3 starts clean with empty recoverable queue while untracked/outside files remain intact.
    let mailbox3 = try Mailbox(url: mailboxURL)
    let voice3 = VoiceSessionUseCase(
      core: MockCoreControlPort(),
      mailbox: MailboxApplicationAdapter(mailbox: mailbox3),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: MockNativeSpeechPort(),
      stagedAudio: SharedStagedAudioAdapter(containerURL: containerDir, mailbox: mailbox3)
    )
    #expect(voice3.recoverableStagedAudios.isEmpty)
    #expect(fm.fileExists(atPath: untrackedURL.path))
    #expect(fm.fileExists(atPath: outsideURL.path))
    mailbox3.close(checkpoint: true)
  }

  @Test @MainActor
  func testSyncLocalEngineUsesProtocolAndUnknownTranscribeProviderNeverResurrectsApple() async {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let speech = MockNativeSpeechPort()
    let useCase = VoiceSessionUseCase(
      core: core,
      mailbox: mailbox,
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech,
      stagedAudio: MockStagedAudioPort()
    )

    mailbox.preferences.preferredLocalEngine = .senseVoice
    useCase.reloadPreferences()

    // ID collides with "apple-speech", but protocol is cloud "volcengine" -> must NOT switch to Apple.
    let cloudAlias = DeveloperConfiguration(
      developerMode: false,
      preferences: .init(pipelineMode: "traditional", multimodalPipelineEnabled: false),
      polishEnabled: false,
      channels: .init(
        asr: [DeveloperChannel(id: "apple-speech", kind: .asr, providerType: "volcengine", isLocal: false, enabled: true)],
        llm: []
      ),
      active: .init(asr: "apple-speech", llm: "", omni: ""),
      providerDescriptors: [],
      omniConfigurations: [],
      credentialsStatus: .init(asrConfigured: true, llmConfigured: false, omniConfigured: false)
    )
    useCase.syncLocalEngineFromCore(cloudAlias)
    #expect(useCase.preferences.preferredLocalEngine == .senseVoice)

    // Custom ID backed by "apple-speech" protocol -> MUST switch to Apple.
    let appleAlias = DeveloperConfiguration(
      developerMode: false,
      preferences: .init(pipelineMode: "traditional", multimodalPipelineEnabled: false),
      polishEnabled: false,
      channels: .init(
        asr: [DeveloperChannel(id: "custom-apple", kind: .asr, providerType: "apple-speech", isLocal: true, enabled: true)],
        llm: []
      ),
      active: .init(asr: "custom-apple", llm: "", omni: ""),
      providerDescriptors: [],
      omniConfigurations: [],
      credentialsStatus: .init(asrConfigured: true, llmConfigured: false, omniConfigured: false)
    )
    useCase.syncLocalEngineFromCore(appleAlias)
    #expect(useCase.preferences.preferredLocalEngine == .appleSpeechAnalyzer)

    // Unknown or blank nativeTranscribeStart provider must fail instead of falling back to preferredLocalEngine.
    let auxID = UUID()
    #expect(useCase.beginNativeTranscribeStart(sessionID: auxID, auxiliary: true))
    let accepted = await useCase.startReservedTranscription(
      requestID: "req-unknown",
      sessionID: auxID,
      provider: "",
      language: "auto",
      hotwords: [],
      auxiliary: true
    )
    #expect(!accepted)
    #expect(core.replies.last?.requestID == "req-unknown")
    #expect(core.replies.last?.ok == false)
    #expect(speech.startedSessions.isEmpty)
  }

  @Test @MainActor
  func providerFailureReasonPropagatesOnPolishFallbackAndRetry() async throws {
    let core = MockCoreControlPort()
    let mailbox = MockVoiceMailboxPort()
    let staged = MockStagedAudioPort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: mailbox, liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged
    )
    let target = InputTarget(documentIdentifier: "doc-failure-reason")

    let firstIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let firstName = StreamingStagedAudio.filename(for: firstIntent.sessionID)
    staged.files[firstName] = URL(fileURLWithPath: "/tmp/\(firstName)")
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"hello","finalText":"hello","polishApplied":false,"polishFailed":true,"providerFailure":"reasoning_no_text","historyId":"h-1"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: firstIntent, stagedAudioFilename: firstName
    ))
    #expect(voice.lastOutcome?.polishFailed == true)
    #expect(voice.lastOutcome?.providerFailure == "reasoning_no_text")
    #expect(voice.lastOutcome?.bestText == "hello")
    #expect(voice.errorMessage == ProviderFailureMessage.localized(for: "reasoning_no_text"))
    let draft = try #require(mailbox.storedInsertions.last)
    #expect(draft.retryIntent == firstIntent)

    let retryIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    core.handlers["polishText"] = { _ in
      throw CoreBridgeError(code: "quota_exhausted", message: "quota exceeded")
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .retryPolish, intent: retryIntent, retryInsertionID: draft.id
    ))
    #expect(voice.errorMessage == ProviderFailureMessage.localized(for: "quota_exhausted"))
    #expect(mailbox.hostStatuses.last?.errorMessage == ProviderFailureMessage.localized(for: "quota_exhausted"))
    #expect(try mailbox.polishDraft(draft.id)?.rawText == "hello")

    let unknownIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let unknownName = StreamingStagedAudio.filename(for: unknownIntent.sessionID)
    staged.files[unknownName] = URL(fileURLWithPath: "/tmp/\(unknownName)")
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"fallback","finalText":"fallback","polishApplied":false,"polishFailed":true,"providerFailure":"future_unknown"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: unknownIntent, stagedAudioFilename: unknownName
    ))
    #expect(voice.errorMessage == ProviderFailureMessage.generic)
  }

  @Test @MainActor
  func aSuspendedRecordingCannotAuthorizeAnonymousTextInAnotherField() async throws {
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
    defer { try? FileManager.default.removeItem(at: dir) }
    let defaults = try #require(UserDefaults(suiteName: dir.lastPathComponent))
    defer { defaults.removePersistentDomain(forName: dir.lastPathComponent) }
    let mailbox = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let context = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: nil)
    let liveness = ToggleableMockLiveness()
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { mailbox }, livenessProvider: { liveness },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }
    await coordinator.startVoice()
    let start = try #require(try mailbox.consumeCommand())
    try mailbox.writeHostStatus(VoiceHostStatus(sessionID: start.sessionID, phase: .processing))
    coordinator.pollHostStatusNow()
    #expect(coordinator.phase == .processing)
    coordinator.prepareForExtensionSuspension()
    try mailbox.storeInsertion(InsertionRequest(
      sessionID: start.sessionID, text: "private", target: start.intent.inputTarget
    ))
    // Both fields expose the same surrounding hashes and no host or document ID.
    let other = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: nil)
    coordinator.contextProvider = other
    coordinator.activate()
    #expect(other.insertedTexts.isEmpty)
    #expect(!coordinator.tryDeliverPendingInsertions())
    #expect(context.insertedTexts.isEmpty)
    #expect(coordinator.phase == .failed("输入框已切换，未插入语音文本"))
  }

  @Test @MainActor
  func polishFailureRecoversAcrossProcessRestartPreemptsStuckProcessingAndSupportsContextOnlyTargets() async throws {
    let suite = "openless-restart-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let dbURL = dir.appendingPathComponent("mailbox.sqlite3")

    // Process 1: dictation finishes with polishFailed on a document target.
    let host1 = try Mailbox(url: dbURL)
    let context1 = RecordingMockKeyboardContext(trackContext: true)
    context1.beforeHashOverride = InputTarget.contextHash("Draft: ")
    let target = context1.currentInputTarget(includeHostBundle: true)

    let core1 = MockCoreControlPort()
    let staged1 = MockStagedAudioPort()
    let voice1 = VoiceSessionUseCase(
      core: core1, mailbox: MailboxApplicationAdapter(mailbox: host1), liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged1
    )
    let firstIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let firstName = StreamingStagedAudio.filename(for: firstIntent.sessionID)
    staged1.files[firstName] = dir.appendingPathComponent(firstName)
    core1.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"git diff --stat","polishApplied":false,"polishFailed":true,"historyId":"hist-restart"}"#.utf8)
    }
    await voice1.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: firstIntent, stagedAudioFilename: firstName
    ))
    await voice1.close().value
    host1.close(checkpoint: true)

    // Process 2 (fresh Host + fresh Keyboard after restart): Keyboard restores polishFailed draft.
    let host2 = try Mailbox(url: dbURL)
    let keyboard2 = try Mailbox(url: dbURL)
    let liveness2 = ToggleableMockLiveness()
    let coordinator2 = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard2 }, livenessProvider: { liveness2 },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator2.contextProvider = context1
    coordinator2.activate()
    defer { coordinator2.deactivate() }

    guard case .polishFailed(let restoredDraft) = coordinator2.phase else {
      Issue.record("Restarted keyboard must restore pending polishFailed draft on matching target")
      return
    }
    #expect(restoredDraft.rawText == "git diff --stat")

    // Simulate a stuck older `.processing` session on Host 2 when retryPolish arrives.
    let core2 = MockCoreControlPort()
    let staged2 = MockStagedAudioPort()
    let voice2 = VoiceSessionUseCase(
      core: core2, mailbox: MailboxApplicationAdapter(mailbox: host2), liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(), speech: MockNativeSpeechPort(), stagedAudio: staged2
    )
    let (stuckEntered, signalStuckEntered) = AsyncStream<Void>.makeStream()
    let (stuckHold, releaseStuck) = AsyncStream<Void>.makeStream()
    let stuckIntent = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target,
      createdAt: Date().addingTimeInterval(-1)
    )
    let stuckName = StreamingStagedAudio.filename(for: stuckIntent.sessionID)
    staged2.files[stuckName] = dir.appendingPathComponent(stuckName)
    core2.handlers["processStagedAudio"] = { _ in
      signalStuckEntered.finish()
      for await _ in stuckHold {}
      return Data(#"{"rawText":"stale","finalText":"stale","polishApplied":false}"#.utf8)
    }
    try host2.writeCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: stuckIntent, stagedAudioFilename: stuckName
    ))
    await voice2.processPendingIPCCommand()
    for await _ in stuckEntered {}
    #expect(voice2.phase == .processing)

    // retryPolish preempts the stuck `.processing` session and delivers polished text via `.idle` status poll.
    core2.handlers["polishText"] = { payload in
      #expect(payload["text"] as? String == "git diff --stat")
      return Data(#"{"finalText":"Run `git diff --stat`.","polishApplied":true}"#.utf8)
    }
    await coordinator2.retryPolish()
    let retryCmd = try #require(try host2.consumeCommand())
    await voice2.handleIPCCommand(retryCmd)
    releaseStuck.finish()
    await Task.yield()

    coordinator2.pollHostStatusNow()
    #expect(context1.insertedTexts == ["Run `git diff --stat`."])
    #expect(coordinator2.phase == .idle)
    #expect(try !host2.hasPendingInsertion())

    // Context-hash-only target (empty documentIdentifier, nil hostBundleHint):
    // works ONLY within the same unbroken foreground keyboard session, never gains fake active after restart.
    let contextOnly = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: nil, trackContext: true)
    contextOnly.beforeHashOverride = InputTarget.contextHash("Existing line: ")
    contextOnly.afterHashOverride = ""
    let ctxTarget = contextOnly.currentInputTarget(includeHostBundle: true)
    #expect(ctxTarget.hasDeliverableTarget)

    let coordinator3 = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard2 }, livenessProvider: { liveness2 },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator3.contextProvider = contextOnly
    coordinator3.activate()

    await coordinator3.startVoice()
    let startCtxCmd = try #require(try host2.consumeCommand())
    let ctxIntent = startCtxCmd.intent
    let ctxName = StreamingStagedAudio.filename(for: ctxIntent.sessionID)
    staged2.files[ctxName] = dir.appendingPathComponent(ctxName)
    core2.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"raw fallback","polishApplied":false,"polishFailed":true,"historyId":"hist-ctx"}"#.utf8)
    }
    await voice2.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: ctxIntent, stagedAudioFilename: ctxName
    ))
    #expect(coordinator3.tryDeliverPendingInsertions())
    guard case .polishFailed(let ctxDraft) = coordinator3.phase else {
      Issue.record("Live foreground session must present context-only polishFailed draft")
      return
    }
    // Benign textDidChange in the same unbroken session keeps recovery alive.
    #expect(coordinator3.tryDeliverPendingInsertions())
    #expect(coordinator3.phase == .polishFailed(ctxDraft))
    // After deactivation/restart, the same context-only draft MUST NOT gain fake active on a new coordinator.
    coordinator3.deactivate()
    let coordinator4 = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard2 }, livenessProvider: { liveness2 },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator4.contextProvider = contextOnly
    coordinator4.activate()
    defer { coordinator4.deactivate() }
    #expect(coordinator4.phase == .idle)
    #expect(try keyboard2.claimInsertion(ctxDraft.id, target: ctxTarget, sessionID: nil) == nil)
    // Cleanup via provable original sessionID succeeds.
    let claimedOriginal = try keyboard2.claimInsertion(ctxDraft.id, target: ctxTarget, sessionID: ctxIntent.sessionID)
    #expect(claimedOriginal?.rawText == "raw fallback")
    try keyboard2.acknowledgeInsertion(ctxDraft.id)
    #expect(try !host2.hasPendingInsertion())

    // Host-only empty keyboard target (no doc ID, no context hashes):
    // must NOT enqueue an undeliverable zombie row or hang the keyboard for 45s;
    // must retain history/outcome and fail promptly on Host & Keyboard.
    let emptyHostContext = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: "com.tencent.xin")
    emptyHostContext.beforeHashOverride = ""
    emptyHostContext.afterHashOverride = ""
    let hostOnlyEmpty = emptyHostContext.currentInputTarget(includeHostBundle: true)
    #expect(!hostOnlyEmpty.hasDeliverableTarget)

    let coordinatorEmpty = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard2 }, livenessProvider: { liveness2 },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinatorEmpty.contextProvider = emptyHostContext
    coordinatorEmpty.activate()
    defer { coordinatorEmpty.deactivate() }

    await coordinatorEmpty.startVoice()
    let emptyStartCmd = try #require(try host2.consumeCommand())
    try host2.writeHostStatus(VoiceHostStatus(sessionID: emptyStartCmd.sessionID, phase: .recording))
    coordinatorEmpty.pollHostStatusNow()
    await coordinatorEmpty.finishVoice()
    #expect(coordinatorEmpty.phase == .processing)

    let emptyName = StreamingStagedAudio.filename(for: emptyStartCmd.sessionID)
    staged2.files[emptyName] = dir.appendingPathComponent(emptyName)
    core2.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"empty host field","finalText":"Empty host field.","polishApplied":true,"historyId":"hist-empty"}"#.utf8)
    }
    await voice2.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: emptyStartCmd.intent, stagedAudioFilename: emptyName
    ))
    #expect(voice2.lastOutcome?.finalText == "Empty host field.")
    #expect(voice2.lastOutcome?.historyId == "hist-empty")
    #expect(try !host2.hasPendingInsertion())
    #expect(try host2.hostStatus()?.sessionID == emptyStartCmd.sessionID)
    #expect(try host2.hostStatus()?.phase == .failed("无法定位当前输入框，结果已保存至历史"))

    coordinatorEmpty.pollHostStatusNow()
    #expect(coordinatorEmpty.phase == .failed("无法定位当前输入框，结果已保存至历史"))
    #expect(emptyHostContext.insertedTexts.isEmpty)

    // Legitimate in-app non-keyboard session (empty target, not admitted via keyboard IPC)
    // still completes cleanly in `.idle` with zero mailbox insertion.
    core2.handlers["startDictation"] = { _ in Data("{}".utf8) }
    core2.handlers["finishDictation"] = { _ in
      Data(#"{"rawText":"in app trial","finalText":"In-app trial.","polishApplied":true,"historyId":"hist-trial"}"#.utf8)
    }
    await voice2.startSession(intent: KeyboardVoiceIntent(mode: .dictation))
    await voice2.finishSession()
    #expect(voice2.phase == .idle)
    #expect(voice2.errorMessage == nil)
    #expect(voice2.lastOutcome?.finalText == "In-app trial.")
    #expect(try !host2.hasPendingInsertion())
  }

  @Test @MainActor
  func polishRecoverySurvivesValidationFailureQuickHoldCancelAndRetryClaimInterleaving() async throws {
    let suite = "openless-hold-cancel-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(documentIdentifier: "doc-hold-1", trackContext: true)
    let liveness = ToggleableMockLiveness()
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard }, livenessProvider: { liveness },
      appGroupIdentifierProvider: { nil }, defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }

    let core = MockCoreControlPort()
    let staged = MockStagedAudioPort()
    let audio = MockAudioRuntimePort()
    let voice = VoiceSessionUseCase(
      core: core, mailbox: MailboxApplicationAdapter(mailbox: host), liveness: MockHostLivenessPort(),
      audio: audio, speech: MockNativeSpeechPort(), stagedAudio: staged
    )

    let target = context.currentInputTarget(includeHostBundle: true)
    let firstIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let firstName = StreamingStagedAudio.filename(for: firstIntent.sessionID)
    staged.files[firstName] = dir.appendingPathComponent(firstName)
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"preserve me","polishApplied":false,"polishFailed":true,"historyId":"h-hold"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: firstIntent, stagedAudioFilename: firstName
    ))
    #expect(coordinator.tryDeliverPendingInsertions())
    guard case .polishFailed(let draft) = coordinator.phase else {
      Issue.record("Expected polishFailed recovery draft")
      return
    }

    // 1. Validation failure (no full access) + subsequent hold-end cancel must preserve draft.
    context.hasFullAccess = false
    await coordinator.startVoice()
    #expect(coordinator.phase == .polishFailed(draft))
    await coordinator.cancelVoice()
    #expect(coordinator.phase == .polishFailed(draft))
    #expect(try host.polishDraft(draft.id)?.rawText == "preserve me")
    context.hasFullAccess = true

    // 2. Quick hold start (entering `.preparing` -> `.recording`) followed by cancel restores draft without deleting it.
    await coordinator.startVoice()
    #expect(coordinator.phase == .preparing)
    let startCmd = try #require(try host.consumeCommand())
    try host.writeHostStatus(VoiceHostStatus(sessionID: startCmd.sessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    #expect(coordinator.phase == .recording)

    await coordinator.cancelVoice()
    #expect(coordinator.phase == .polishFailed(draft))
    #expect(try host.polishDraft(draft.id)?.rawText == "preserve me")
    _ = try? host.consumeCommand()

    // 2b. `.polishFailed` -> `.failed` transition when retrying on a switched document must NOT delete the draft;
    //     returning to the original document restores `.polishFailed(draft)`.
    context.documentIdentifier = "doc-other-field"
    await coordinator.retryPolish()
    #expect(coordinator.phase == .failed("输入框已切换，未插入语音文本"))
    #expect(try host.polishDraft(draft.id)?.rawText == "preserve me")
    context.documentIdentifier = "doc-hold-1"
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(coordinator.phase == .polishFailed(draft))

    // 3. Stale retryPolish (older than active recording) must NEVER preempt the active recording or clobber hostStatus.
    let activeStartIntent = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target,
      createdAt: Date()
    )
    core.handlers["startDictation"] = { _ in Data("{}".utf8) }
    await voice.handleIPCCommand(VoiceIPCCommand(action: .startPiP, intent: activeStartIntent))
    #expect(voice.phase == .recording)
    #expect(audio.startCount == 1)
    #expect(audio.cancelCount == 0)

    let staleRetryIntent = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target,
      createdAt: activeStartIntent.createdAt.addingTimeInterval(-5)
    )
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .retryPolish, intent: staleRetryIntent, retryInsertionID: draft.id
    ))
    #expect(voice.phase == .recording)
    #expect(voice.activeSessionID == activeStartIntent.sessionID)
    #expect(audio.cancelCount == 0)
    #expect(try host.hostStatus()?.sessionID == activeStartIntent.sessionID)
    #expect(try host.hostStatus()?.phase == .recording)

    // 4. Newer retryPolish preempts the active recording: releases audio capture cleanly (without restarting mic)
    //    and delivers polished text; if insertOriginal() races right after replacement, it delivers the retry result.
    let newerRetryIntent = KeyboardVoiceIntent(
      mode: .dictation, stylePackID: "coding", inputTarget: target,
      createdAt: activeStartIntent.createdAt.addingTimeInterval(2)
    )
    core.handlers["polishText"] = { _ in
      Data(#"{"finalText":"Preserved and polished.","polishApplied":true}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .retryPolish, intent: newerRetryIntent, retryInsertionID: draft.id
    ))
    #expect(audio.cancelCount == 1)
    #expect(audio.startCount == 1)
    #expect(voice.phase == .idle)

    // Keyboard still displays `.polishFailed(draft)` right as user taps insertOriginal() after retry replaced draft:
    coordinator.insertOriginal()
    #expect(context.insertedTexts == ["Preserved and polished."])
    #expect(coordinator.phase == .idle)
    #expect(try !host.hasPendingInsertion())

    // 5. Reverse interleaving: insertOriginal() claims draft while retryPolish is in-flight ->
    //    original text is inserted and host finishes cleanly (`.idle`, no error) without double-inserting.
    let secondIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let secondName = StreamingStagedAudio.filename(for: secondIntent.sessionID)
    staged.files[secondName] = dir.appendingPathComponent(secondName)
    core.handlers["processStagedAudio"] = { _ in
      Data(#"{"rawText":"original wins","polishApplied":false,"polishFailed":true,"historyId":"h-race"}"#.utf8)
    }
    await voice.handleIPCCommand(VoiceIPCCommand(
      action: .processStagedAudio, intent: secondIntent, stagedAudioFilename: secondName
    ))
    #expect(coordinator.tryDeliverPendingInsertions())
    guard case .polishFailed(let draft2) = coordinator.phase else {
      Issue.record("Expected second polishFailed draft")
      return
    }
    let (retryEntered, signalRetryEntered) = AsyncStream<Void>.makeStream()
    let (retryHold, releaseRetry) = AsyncStream<Void>.makeStream()
    core.handlers["polishText"] = { _ in
      signalRetryEntered.finish()
      for await _ in retryHold {}
      return Data(#"{"finalText":"Should not double-insert.","polishApplied":true}"#.utf8)
    }
    let inFlightRetry = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    try host.writeCommand(VoiceIPCCommand(
      action: .retryPolish, intent: inFlightRetry, retryInsertionID: draft2.id
    ))
    await voice.processPendingIPCCommand()
    for await _ in retryEntered {}

    coordinator.insertOriginal()
    #expect(context.insertedTexts.last == "original wins")
    releaseRetry.finish()
    try await Task.sleep(for: .milliseconds(30))
    #expect(voice.phase == .idle)
    #expect(voice.errorMessage == nil)
    #expect(try !host.hasPendingInsertion())
  }

  @MainActor
  private final class TestWebCapture: AudioCapturePort {
    let cancelledStream: AsyncStream<UUID>
    private let cancelledContinuation: AsyncStream<UUID>.Continuation
    var nextURL: URL?
    var lastStartedSessionID: UUID?

    init() {
      let (stream, continuation) = AsyncStream<UUID>.makeStream()
      self.cancelledStream = stream
      self.cancelledContinuation = continuation
    }

    var isAvailable: Bool { get async { true } }
    func start(
      sessionID: UUID,
      onPCM: @escaping @Sendable (Data) -> Void,
      onLevel: @escaping @Sendable (Float) -> Void,
      onElapsed: @escaping @Sendable (TimeInterval) -> Void,
      onFailure: @escaping @Sendable (String) -> Void
    ) async throws {
      lastStartedSessionID = sessionID
    }
    func stopAndDrain() async -> URL? { nextURL }
    func cancel() async {}
    func cancel(sessionID: UUID) async {
      cancelledContinuation.yield(sessionID)
    }
  }

  @Test @MainActor
  func postFinishFailuresRecoverSameTargetDraftAndUnrelatedDraftsAvoidPerKeystrokeSQLite() async throws {
    let suite = "openless-postfinish-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(documentIdentifier: "doc-post-1", trackContext: true)
    let liveness = ToggleableMockLiveness()
    var mailboxReads = 0
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: {
        mailboxReads += 1
        return keyboard
      },
      livenessProvider: { liveness },
      capturePort: TestWebCapture(),
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }

    let target = context.currentInputTarget(includeHostBundle: true)
    let draftIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let draft = InsertionRequest(
      sessionID: draftIntent.sessionID,
      text: "prior raw",
      rawText: "prior raw",
      target: target,
      retryIntent: draftIntent
    )
    try host.storeInsertion(draft)
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(coordinator.phase == .polishFailed(draft))

    // 1. Post-finish empty/no PCM (`stopAndDrain() == nil` via WebView capture):
    //    must recover prior same-target draft AND preserve the error banner.
    var prefs = KeyboardPreferences()
    prefs.captureStrategy = .webViewOnly
    try host.writePreferences(prefs)
    coordinator.refreshSharedState()

    await coordinator.startVoice()
    #expect(coordinator.phase == .recording)
    await coordinator.finishVoice()
    #expect(coordinator.phase == .polishFailed(draft))
    #expect(coordinator.statusBanner == "未检测到有效语音，请重试")

    // 2. Post-finish host processing failure: recovers prior draft AND keeps failure banner.
    prefs.captureStrategy = .pipHostOnly
    try host.writePreferences(prefs)
    coordinator.refreshSharedState()

    await coordinator.startVoice()
    let startCmd = try #require(try host.consumeCommand())
    #expect(startCmd.action == .startPiP)
    try host.writeHostStatus(VoiceHostStatus(sessionID: startCmd.sessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    await coordinator.finishVoice()
    #expect(try host.consumeCommand()?.action == .stopPiP)
    #expect(coordinator.phase == .processing)

    try host.writeHostStatus(VoiceHostStatus(
      sessionID: startCmd.sessionID,
      phase: .failed("网络超时"),
      errorMessage: "网络超时"
    ))
    coordinator.pollHostStatusNow()
    #expect(coordinator.phase == .polishFailed(draft))
    #expect(coordinator.statusBanner == "网络超时")

    // 3. Subsequent successful delivery releases `suspendedRecoveryDraft` (a later failure does not resurrect it).
    await coordinator.startVoice()
    let okCmd = try #require(try host.consumeCommand())
    #expect(okCmd.action == .startPiP)
    try host.writeHostStatus(VoiceHostStatus(sessionID: okCmd.sessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    await coordinator.finishVoice()
    #expect(try host.consumeCommand()?.action == .stopPiP)
    try host.storeInsertion(InsertionRequest(
      sessionID: okCmd.sessionID,
      text: "Fresh text.",
      rawText: "fresh text",
      target: target
    ))
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(context.insertedTexts == ["Fresh text."])
    #expect(coordinator.phase == .idle)

    // Verify suspendedRecoveryDraft was released on success: a later recording failure shows `.failed`, not `draft`.
    await coordinator.startVoice()
    let afterOkCmd = try #require(try host.consumeCommand())
    #expect(afterOkCmd.action == .startPiP)
    try host.writeHostStatus(VoiceHostStatus(
      sessionID: afterOkCmd.sessionID,
      phase: .failed("普通错误"),
      errorMessage: "普通错误"
    ))
    coordinator.pollHostStatusNow()
    #expect(coordinator.phase == .failed("普通错误"))

    // 4. Inactive unrelated draft still pending in SQLite must NOT trigger per-keystroke SQLite reads.
    context.documentIdentifier = "doc-unrelated-typing"
    coordinator.activate()
    #expect(coordinator.phase == .failed("普通错误"))
    // Clear transient failure and confirm idle typing in an unrelated document does zero SQLite reads.
    await coordinator.startVoice()
    let unrelatedCmd = try #require(try host.consumeCommand())
    try host.writeHostStatus(VoiceHostStatus(sessionID: unrelatedCmd.sessionID, phase: .recording))
    coordinator.pollHostStatusNow()
    await coordinator.cancelVoice()
    coordinator.activate()
    #expect(coordinator.phase == .idle)
    #expect(try host.hasPendingInsertion())
    let readsBeforeTyping = mailboxReads
    for _ in 0..<20 {
      #expect(!coordinator.tryDeliverPendingInsertionsIfNeeded())
    }
    #expect(mailboxReads == readsBeforeTyping)
  }

  @Test @MainActor
  func webViewMemoryWarningRestoresOnlyTheLiveDraftAndReleasesCapture() async throws {
    let suite = "openless-memwarn-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: nil, trackContext: true)
    context.beforeHashOverride = InputTarget.contextHash("Live note: ")
    context.afterHashOverride = ""

    let liveness = ToggleableMockLiveness()
    let capture = TestWebCapture()

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard },
      livenessProvider: { liveness },
      capturePort: capture,
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }

    var prefs = KeyboardPreferences()
    func beginWithDraft(_ original: String) async throws -> InsertionRequest {
      prefs.captureStrategy = .pipHostOnly
      try host.writePreferences(prefs)
      coordinator.refreshSharedState()
      await coordinator.startVoice()
      let command = try #require(try host.consumeCommand())
      let draft = InsertionRequest(
        sessionID: command.sessionID, text: original, rawText: original,
        target: command.intent.inputTarget, retryIntent: command.intent
      )
      try host.storeInsertion(draft)
      #expect(coordinator.tryDeliverPendingInsertions())
      #expect(coordinator.phase == .polishFailed(draft))
      prefs.captureStrategy = .webViewOnly
      try host.writePreferences(prefs)
      coordinator.refreshSharedState()
      return draft
    }

    func interruptCapture(_ interrupt: () -> Void) async throws {
      await coordinator.startVoice()
      try #require(coordinator.phase == .recording)
      let session = try #require(capture.lastStartedSessionID)
      var cancelledIter = capture.cancelledStream.makeAsyncIterator()
      interrupt()
      let cancelled = await cancelledIter.next()
      #expect(cancelled == session)
    }

    let first = try await beginWithDraft("ctx original")
    try await interruptCapture { coordinator.handleMemoryWarning() }
    #expect(coordinator.phase == .polishFailed(first))
    #expect(coordinator.statusBanner == "系统内存不足，录音已中止")

    try await interruptCapture {
      context.beforeHashOverride = InputTarget.contextHash("Edited elsewhere: ")
      coordinator.handleMemoryWarning()
    }
    #expect(coordinator.phase == .failed("系统内存不足，录音已中止"))
    #expect(try host.polishDraft(first.id)?.rawText == "ctx original")

    context.beforeHashOverride = InputTarget.contextHash("Live note: ")
    let second = try await beginWithDraft("ctx still live")
    try await interruptCapture { coordinator.handleMemoryWarning() }
    #expect(coordinator.phase == .polishFailed(second))
    coordinator.insertOriginal()
    #expect(context.insertedTexts == ["ctx still live"])
    #expect(coordinator.phase == .idle)

    _ = try await beginWithDraft("no resurrect")
    try await interruptCapture { coordinator.prepareForExtensionSuspension() }
    coordinator.handleMemoryWarning()
    #expect(coordinator.phase == .idle)
    coordinator.activate()
    #expect(coordinator.phase == .idle)
  }

  @Test @MainActor
  func localZeroJumpClassifiesUndeliverableVsSwitchedTargetsConsistently() async throws {
    @MainActor
    final class StubLocalTranscriber: KeyboardSpeechTranscribing {
      var result: String
      var onTranscribe: (@MainActor () -> Void)?
      init(result: String) { self.result = result }
      func isAvailable(localeIdentifier: String) async -> Bool { true }
      func transcribeStagedPCM(at pcmURL: URL, localeIdentifier: String) async throws -> String {
        onTranscribe?()
        return result
      }
    }

    let suite = "openless-zerojump-target-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    var prefs = KeyboardPreferences()
    prefs.captureStrategy = .webViewOnly
    try host.writePreferences(prefs)

    let liveness = ToggleableMockLiveness()
    liveness.isHot = false
    let capture = TestWebCapture()
    let transcriber = StubLocalTranscriber(result: "本地转写结果")

    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard },
      livenessProvider: { liveness },
      capturePort: capture,
      localTranscriber: transcriber,
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )

    let emptyHostContext = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: "com.tencent.xin")
    emptyHostContext.beforeHashOverride = ""
    emptyHostContext.afterHashOverride = ""
    coordinator.contextProvider = emptyHostContext
    coordinator.activate()
    defer { coordinator.deactivate() }

    let pcm1 = dir.appendingPathComponent("local-1.pcm")
    try Data(repeating: 1, count: 640).write(to: pcm1)
    capture.nextURL = pcm1

    await coordinator.startVoice()
    #expect(coordinator.phase == .recording)
    await coordinator.finishVoice()
    #expect(coordinator.phase == .failed("无法定位当前输入框，结果已保存至历史"))
    #expect(coordinator.statusBanner == "无法定位当前输入框，结果已保存至历史")
    #expect(emptyHostContext.insertedTexts.isEmpty)
    let savedRecords = try host.drainPendingColdVoiceRecords()
    #expect(savedRecords.map(\.finalText) == ["本地转写结果"])

    let switchedContext = RecordingMockKeyboardContext(documentIdentifier: "doc-origin", hostBundleHint: "com.apple.mobilenotes")
    coordinator.contextProvider = switchedContext
    transcriber.onTranscribe = {
      switchedContext.documentIdentifier = "doc-switched"
    }
    let pcm2 = dir.appendingPathComponent("local-2.pcm")
    try Data(repeating: 2, count: 640).write(to: pcm2)
    capture.nextURL = pcm2

    await coordinator.startVoice()
    #expect(coordinator.phase == .recording)
    await coordinator.finishVoice()
    #expect(coordinator.phase == .failed("输入框已切换，未插入语音文本"))
    #expect(coordinator.statusBanner == "输入框已切换，未插入语音文本")
    #expect(switchedContext.insertedTexts.isEmpty)
    #expect(try host.drainPendingColdVoiceRecords().map(\.finalText) == ["本地转写结果"])
  }

  @Test @MainActor
  func suspensionCancelsOnlyUnissuedPolishRetries() async throws {
    @MainActor
    final class SuspendingURLOpener: KeyboardVoiceURLOpening {
      var openedURLs: [URL] = []
      var onOpen: (@MainActor () -> Void)?
      func openVoiceURL(_ url: URL) async -> Bool {
        openedURLs.append(url)
        onOpen?()
        return true
      }
    }

    let suite = "openless-retry-probe-\(UUID().uuidString)"
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(
      documentIdentifier: "doc-probe-1",
      hostBundleHint: "com.tencent.xin",
      trackContext: true
    )
    let liveness = ToggleableMockLiveness()
    let opener = SuspendingURLOpener()
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard },
      livenessProvider: { liveness },
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.urlOpener = opener
    coordinator.activate()
    defer { coordinator.deactivate() }

    let target = context.currentInputTarget(includeHostBundle: true)
    let draftIntent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let draft = InsertionRequest(
      sessionID: draftIntent.sessionID,
      text: "raw probe draft",
      rawText: "raw probe draft",
      target: target,
      retryIntent: draftIntent
    )
    try host.storeInsertion(draft)
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(coordinator.phase == .polishFailed(draft))

    // Start a new recording before the old retry probe returns.
    liveness.onProbe = { [weak coordinator, weak liveness] in
      liveness?.onProbe = nil
      await MainActor.run {
        #expect(coordinator?.phase == .processing)
        coordinator?.prepareForExtensionSuspension()
        #expect(coordinator?.phase == .idle)
        coordinator?.activate()
        #expect(coordinator?.phase == .polishFailed(draft))
      }
      await coordinator?.startVoice()
    }
    await coordinator.retryPolish()
    let start = try #require(try host.consumeCommand())
    #expect(start.action == .startPiP)
    #expect(try host.consumeCommand() == nil)
    #expect(coordinator.phase == .preparing)
    #expect(coordinator.activeChannel == .pipHost)
    await coordinator.cancelVoice()
    #expect(try host.consumeCommand()?.action == .cancel)
    #expect(coordinator.phase == .polishFailed(draft))

    liveness.onProbe = { [weak coordinator] in await coordinator?.deactivate() }
    await coordinator.retryPolish()
    #expect(coordinator.phase == .idle)
    #expect(coordinator.activeChannel == .none)
    #expect(try host.consumeCommand() == nil)
    liveness.onProbe = nil
    coordinator.activate()
    #expect(coordinator.phase == .polishFailed(draft))

    await coordinator.retryPolish()
    #expect(coordinator.phase == .processing)
    #expect(coordinator.activeChannel == .pipHost)
    let issuedHotCmd = try #require(try host.consumeCommand())
    #expect(issuedHotCmd.action == .retryPolish)

    coordinator.prepareForExtensionSuspension()
    coordinator.deactivate()
    #expect(coordinator.phase == .processing)
    #expect(coordinator.activeChannel == .pipHost)

    try host.storeInsertion(
      InsertionRequest(
        sessionID: issuedHotCmd.sessionID,
        text: "Polished hot resume.",
        rawText: draft.rawText,
        target: draft.target
      ),
      replacing: draft.id
    )
    coordinator.activate()
    #expect(context.insertedTexts == ["Polished hot resume."])
    #expect(coordinator.phase == .idle)

    // Cold-launch retry command remains intact when `openVoiceURL` triggers suspension/deactivation.
    let draft2Intent = KeyboardVoiceIntent(mode: .dictation, stylePackID: "coding", inputTarget: target)
    let draft2 = InsertionRequest(
      sessionID: draft2Intent.sessionID,
      text: "raw cold draft",
      rawText: "raw cold draft",
      target: target,
      retryIntent: draft2Intent
    )
    try host.storeInsertion(draft2)
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(coordinator.phase == .polishFailed(draft2))

    liveness.isHot = false
    opener.onOpen = { [weak coordinator] in
      coordinator?.prepareForExtensionSuspension()
      coordinator?.deactivate()
    }
    await coordinator.retryPolish()
    #expect(coordinator.phase == .processing)
    #expect(coordinator.activeChannel == .coldHostLaunch)
    let openedURL = try #require(opener.openedURLs.last)
    let deepLink = try #require(VoiceStartDeepLink.parse(openedURL))
    let issuedColdCmd = try #require(try host.consumeColdLaunchCommand(sessionID: deepLink.sessionID))
    #expect(issuedColdCmd.action == .retryPolish)

    try host.storeInsertion(
      InsertionRequest(
        sessionID: issuedColdCmd.sessionID,
        text: "Polished cold resume.",
        rawText: draft2.rawText,
        target: draft2.target
      ),
      replacing: draft2.id
    )
    coordinator.activate()
    #expect(context.insertedTexts.last == "Polished cold resume.")
    #expect(coordinator.phase == .idle)
  }

  @Test @MainActor
  func suspendedRetryLosesAnonymousContextProof() async throws {
    let suite = "openless-retry-context-" + UUID().uuidString
    let dir = FileManager.default.temporaryDirectory.appendingPathComponent(suite)
    let defaults = try #require(UserDefaults(suiteName: suite))
    defer {
      defaults.removePersistentDomain(forName: suite)
      try? FileManager.default.removeItem(at: dir)
    }
    let host = try Mailbox(url: dir.appendingPathComponent("mailbox.sqlite3"))
    let keyboard = try Mailbox(url: host.databaseURL)
    let context = RecordingMockKeyboardContext(documentIdentifier: "", hostBundleHint: nil, trackContext: true)
    context.beforeHashOverride = InputTarget.contextHash("Context only: ")
    context.afterHashOverride = ""
    let liveness = ToggleableMockLiveness()
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard },
      livenessProvider: { liveness },
      appGroupIdentifierProvider: { nil },
      defaults: defaults
    )
    coordinator.contextProvider = context
    coordinator.activate()
    defer { coordinator.deactivate() }

    await coordinator.startVoice()
    let start = try #require(try host.consumeCommand())
    let draft = InsertionRequest(
      sessionID: start.sessionID,
      text: "ctx draft",
      rawText: "ctx draft",
      target: start.intent.inputTarget,
      retryIntent: start.intent
    )
    try host.storeInsertion(draft)
    #expect(coordinator.tryDeliverPendingInsertions())
    #expect(coordinator.phase == .polishFailed(draft))

    liveness.onProbe = { [weak coordinator] in
      await MainActor.run {
        coordinator?.prepareForExtensionSuspension()
        coordinator?.activate()
      }
    }
    await coordinator.retryPolish()
    #expect(try host.consumeCommand() == nil)
    #expect(coordinator.phase == .idle)
    try host.storeInsertion(InsertionRequest(
      sessionID: UUID(),
      text: "must not deliver",
      target: draft.target
    ))
    #expect(!coordinator.tryDeliverPendingInsertions())
    #expect(context.insertedTexts.isEmpty)
  }
}

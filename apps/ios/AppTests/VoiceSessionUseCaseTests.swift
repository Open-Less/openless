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
    let coordinator = KeyboardVoiceCoordinator(
      mailboxProvider: { keyboard }, livenessProvider: { ToggleableMockLiveness() },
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
    core.handlers["polishText"] = { _ in throw ContractError.unavailable }
    await coordinator.retryPolish()
    let retry = try #require(try host.consumeCommand())
    #expect(retry.retryInsertionID == draft.id)
    await voice.handleIPCCommand(retry)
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
    let (removed, didRemove) = AsyncStream<Void>.makeStream()
    staged.didRemove = { didRemove.finish() }
    resume.finish()
    for await _ in removed {}
    #expect(staged.removedURLs.count == 1)
    #expect(mailbox.storedInsertions.isEmpty)
  }
}

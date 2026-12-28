import Foundation
import LocalSpeech
import OpenLessShared
import Testing
@testable import OpenLess

private nonisolated final class TestAsyncGate: @unchecked Sendable {
  private let lock = NSLock()
  private var isOpen = false
  private var waiters: [CheckedContinuation<Void, Never>] = []

  func open() {
    lock.lock()
    isOpen = true
    let pending = waiters
    waiters.removeAll(keepingCapacity: false)
    lock.unlock()
    for waiter in pending {
      waiter.resume()
    }
  }

  func wait() async {
    await withCheckedContinuation { continuation in
      lock.lock()
      if isOpen {
        lock.unlock()
        continuation.resume()
        return
      }
      waiters.append(continuation)
      lock.unlock()
    }
  }
}

private actor FakeSenseVoiceRuntime: SenseVoiceRuntimeClient {
  nonisolated struct StreamCall: Equatable, Sendable {
    let sessionID: UUID
    let byteCount: Int
    let isFinal: Bool
    let language: String
  }

  var modelAvailable = true
  var coreMLAvailable = true
  var isLoaded = false
  var prewarmCount = 0
  var ensureLoadedCount = 0
  var releaseNowCount = 0
  var releaseAndWaitCount = 0
  var cancelledStreamIDs: [UUID] = []
  var streamCalls: [StreamCall] = []
  var trace: [String] = []

  var prewarmHandler: (@Sendable () async -> Void)?
  var ensureLoadedHandler: (@Sendable (String) async throws -> Void)?
  var releaseNowHandler: (@Sendable () async -> Void)?
  var cancelStreamHandler: (@Sendable (UUID) async -> Void)?
  var streamHandler: (@Sendable (UUID, Data, Bool, String) async throws -> String)?
  var batchHandler: (@Sendable (Data, String, LocalSpeechCancellation) async throws -> String)?

  var isModelAvailable: Bool { modelAvailable }
  var isCoreMLANEAvailable: Bool { coreMLAvailable }

  func configure(
    modelAvailable: Bool = true,
    coreMLAvailable: Bool = true,
    prewarmHandler: (@Sendable () async -> Void)? = nil,
    ensureLoadedHandler: (@Sendable (String) async throws -> Void)? = nil,
    releaseNowHandler: (@Sendable () async -> Void)? = nil,
    cancelStreamHandler: (@Sendable (UUID) async -> Void)? = nil,
    streamHandler: (@Sendable (UUID, Data, Bool, String) async throws -> String)? = nil,
    batchHandler: (@Sendable (Data, String, LocalSpeechCancellation) async throws -> String)? = nil
  ) {
    self.modelAvailable = modelAvailable
    self.coreMLAvailable = coreMLAvailable
    self.prewarmHandler = prewarmHandler
    self.ensureLoadedHandler = ensureLoadedHandler
    self.releaseNowHandler = releaseNowHandler
    self.cancelStreamHandler = cancelStreamHandler
    self.streamHandler = streamHandler
    self.batchHandler = batchHandler
  }

  func prewarmInBackground() async {
    prewarmCount += 1
    trace.append("prewarm:enter")
    if let prewarmHandler {
      await prewarmHandler()
    }
    isLoaded = true
    trace.append("prewarm:exit")
  }

  func ensureLoaded(language: String) async throws {
    ensureLoadedCount += 1
    trace.append("ensureLoaded:enter")
    if let ensureLoadedHandler {
      try await ensureLoadedHandler(language)
    }
    isLoaded = true
    trace.append("ensureLoaded:exit")
  }

  func releaseNow() async {
    releaseNowCount += 1
    isLoaded = false
    trace.append("releaseNow")
    if let releaseNowHandler {
      await releaseNowHandler()
    }
  }

  func releaseAndWait() async {
    releaseAndWaitCount += 1
    isLoaded = false
    trace.append("releaseAndWait")
  }

  func transcribePCM16(
    _ pcmData: Data,
    language: String,
    cancellation: LocalSpeechCancellation
  ) async throws -> String {
    try cancellation.check()
    if let batchHandler {
      return try await batchHandler(pcmData, language, cancellation)
    }
    return "batch-\(pcmData.count)"
  }

  func transcribeChunkedStream(
    sessionID: UUID,
    appendPCM: Data,
    isFinal: Bool,
    language: String
  ) async throws -> String {
    streamCalls.append(
      StreamCall(sessionID: sessionID, byteCount: appendPCM.count, isFinal: isFinal, language: language)
    )
    if let streamHandler {
      return try await streamHandler(sessionID, appendPCM, isFinal, language)
    }
    return isFinal ? "stream-final" : "stream-partial"
  }

  func cancelChunkedStream(sessionID: UUID) async {
    cancelledStreamIDs.append(sessionID)
    trace.append("cancelStream:\(sessionID.uuidString.lowercased())")
    if let cancelStreamHandler {
      await cancelStreamHandler(sessionID)
    }
  }
}

private actor FakeSenseVoiceModelManager: SenseVoiceModelManaging {
  var isDownloading = false
  var isInstalled = true
  var downloadCount = 0
  var cancelDownloadCount = 0
  var deleteCount = 0
  var onDownload: (@Sendable (@escaping @Sendable (SenseVoiceModelProgress) -> Void) async throws -> Void)?
  var onCancelDownload: (@Sendable () async -> Void)?
  var onDelete: (@Sendable () async throws -> Void)?

  func configure(
    onDownload: (@Sendable (@escaping @Sendable (SenseVoiceModelProgress) -> Void) async throws -> Void)? = nil,
    onCancelDownload: (@Sendable () async -> Void)? = nil,
    onDelete: (@Sendable () async throws -> Void)? = nil
  ) {
    self.onDownload = onDownload
    self.onCancelDownload = onCancelDownload
    self.onDelete = onDelete
  }

  func setOnDelete(_ handler: (@Sendable () async throws -> Void)?) {
    onDelete = handler
  }

  func installedSizeBytes() async -> Int64 { 239_913_642 }

  func downloadModel(
    locale: Locale,
    onProgress: @escaping @Sendable (SenseVoiceModelProgress) -> Void
  ) async throws {
    downloadCount += 1
    isDownloading = true
    defer { isDownloading = false }
    if let onDownload {
      try await onDownload(onProgress)
    }
    isInstalled = true
  }

  func cancelDownload() async {
    cancelDownloadCount += 1
    if let onCancelDownload {
      await onCancelDownload()
    }
  }

  func deleteModel() async throws {
    deleteCount += 1
    if let onDelete {
      try await onDelete()
    }
    isInstalled = false
  }
}

@Suite(.serialized, .timeLimit(.minutes(1)))
nonisolated struct NativeSpeechAndEventDispatchTests {
  // MARK: - Prewarm / Prepare / Delete / MemoryWarning / Background Isolation

  @Test @MainActor
  func testPrewarmCoalescesAndDrainsCompletelyBeforeReleaseAndWaitAndDelete() async throws {
    let runtime = FakeSenseVoiceRuntime()
    let manager = FakeSenseVoiceModelManager()
    let prewarmEntered = TestAsyncGate()
    let prewarmRelease = TestAsyncGate()
    let releaseNowEntered = TestAsyncGate()
    await runtime.configure(
      prewarmHandler: {
        prewarmEntered.open()
        await prewarmRelease.wait()
      },
      releaseNowHandler: {
        releaseNowEntered.open()
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: manager,
      permissions: MockPermissionPort(speechRecognition: .notRequired)
    )

    let prewarm1 = Task { await service.prewarmSenseVoiceIfInstalled() }
    let prewarm2 = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarmEntered.wait()
    let initialPrewarmCount = await runtime.prewarmCount
    #expect(initialPrewarmCount == 1, "Concurrent prewarm calls must coalesce")

    let deleteTask = Task { try await service.deleteSenseVoiceModel() }
    await releaseNowEntered.wait()
    let releaseAndWaitWhilePrewarming = await runtime.releaseAndWaitCount
    let deleteCountWhilePrewarming = await manager.deleteCount
    #expect(releaseAndWaitWhilePrewarming == 0, "releaseAndWait must wait until in-flight prewarm drains")
    #expect(deleteCountWhilePrewarming == 0, "deleteModel must not start before prewarm drains")

    prewarmRelease.open()
    await prewarm1.value
    await prewarm2.value
    try await deleteTask.value

    let finalTrace = await runtime.trace
    let prewarmExitIdx = try #require(finalTrace.firstIndex(of: "prewarm:exit"))
    let releaseAndWaitIdx = try #require(finalTrace.firstIndex(of: "releaseAndWait"))
    #expect(prewarmExitIdx < releaseAndWaitIdx, "prewarm hop must drain before releaseAndWait")
    let loadedAfterDelete = await runtime.isLoaded
    let deleteCount = await manager.deleteCount
    #expect(!loadedAfterDelete)
    #expect(deleteCount == 1)
  }

  @Test @MainActor
  func testPrepareIsolatesDeleteAndMemoryWarningReleasesLateEnsureLoadedArrival() async throws {
    let runtime = FakeSenseVoiceRuntime()
    let manager = FakeSenseVoiceModelManager()
    let ensureEntered = TestAsyncGate()
    let ensureRelease = TestAsyncGate()
    let releaseNowEntered = TestAsyncGate()
    await runtime.configure(
      ensureLoadedHandler: { _ in
        ensureEntered.open()
        await ensureRelease.wait()
      },
      releaseNowHandler: {
        releaseNowEntered.open()
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: manager,
      permissions: MockPermissionPort(speechRecognition: .notRequired)
    )

    let prepareTask = Task {
      try await service.prepareEngine(.senseVoice, locale: "auto", allowDownload: false)
    }
    await ensureEntered.wait()

    // Deleting while an active SenseVoice prepare is running must be rejected.
    do {
      try await service.deleteSenseVoiceModel()
      Issue.record("Expected busy error while SenseVoice prepareEngine is active")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    let deletesDuringPrepare = await manager.deleteCount
    #expect(deletesDuringPrepare == 0)

    // Memory warning during prepare cancels it and ensures a late ensureLoaded completion is released.
    let warningTask = Task { await service.handleMemoryWarning() }
    await releaseNowEntered.wait()
    ensureRelease.open()

    do {
      try await prepareTask.value
      Issue.record("prepareEngine must fail as cancelled after memory warning")
    } catch is CancellationError {
      // Expected cancellation after memory warning.
    }
    await warningTask.value

    let loadedAfterWarning = await runtime.isLoaded
    #expect(!loadedAfterWarning, "Late ensureLoaded arrival must be released after memory warning")

    // Once drained, delete succeeds cleanly.
    try await service.deleteSenseVoiceModel()
    let finalDeleteCount = await manager.deleteCount
    #expect(finalDeleteCount == 1)
  }

  @Test @MainActor
  func testBackgroundSuspensionPreventsPrewarmAndReleasesLatePrewarmHop() async throws {
    let runtime = FakeSenseVoiceRuntime()
    let prewarmEntered = TestAsyncGate()
    let prewarmRelease = TestAsyncGate()
    let releaseNowEntered = TestAsyncGate()
    await runtime.configure(
      prewarmHandler: {
        prewarmEntered.open()
        await prewarmRelease.wait()
      },
      releaseNowHandler: {
        releaseNowEntered.open()
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: nil,
      permissions: MockPermissionPort(speechRecognition: .notRequired)
    )

    let prewarmTask = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarmEntered.wait()

    service.setBackgroundSuspended(true)
    let warningTask = Task { await service.handleMemoryWarning() }
    await releaseNowEntered.wait()
    prewarmRelease.open()
    await prewarmTask.value
    await warningTask.value

    let loadedAfterBackground = await runtime.isLoaded
    #expect(!loadedAfterBackground, "Late prewarm arrival in background must be released immediately")

    // Further prewarm/prepare calls while background-suspended must not restart loading.
    let countBefore = await runtime.prewarmCount
    await service.prewarmSenseVoiceIfInstalled()
    let countAfter = await runtime.prewarmCount
    #expect(countAfter == countBefore)

    do {
      try await service.prepareEngine(.senseVoice, locale: "auto", allowDownload: false)
      Issue.record("prepareEngine(.senseVoice) must not run while background-suspended")
    } catch is CancellationError {
      // Expected
    }
  }

  @Test @MainActor
  func testDownloadDrainsBeforeInstallExcludesSenseVoiceAllowsAppleAndStopsOnCancelOrClose() async throws {
    let runtime = FakeSenseVoiceRuntime()
    let manager = FakeSenseVoiceModelManager()
    let prewarmEntered = TestAsyncGate()
    let prewarmRelease = TestAsyncGate()
    let releaseNowEntered = TestAsyncGate()
    let downloadEntered = TestAsyncGate()
    let downloadRelease = TestAsyncGate()

    await runtime.configure(
      prewarmHandler: {
        prewarmEntered.open()
        await prewarmRelease.wait()
      },
      releaseNowHandler: {
        releaseNowEntered.open()
      }
    )
    let cancelDownloadEntered = TestAsyncGate()
    await manager.configure(
      onDownload: { onProgress in
        downloadEntered.open()
        await downloadRelease.wait()
        // Simulate late completion returning normally despite cancellation.
        onProgress(SenseVoiceModelProgress(bytesDownloaded: 100, totalBytes: 100, currentFileIndex: 1, totalFiles: 1))
      },
      onCancelDownload: {
        cancelDownloadEntered.open()
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: manager,
      permissions: MockPermissionPort(speechRecognition: .required(.denied))
    )

    let prewarmTask = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarmEntered.wait()

    var progressEvents: [Int64] = []
    let downloadTask = Task {
      try await service.downloadSenseVoiceModel { downloaded, _ in
        progressEvents.append(downloaded)
      }
    }

    await releaseNowEntered.wait()
    let downloadsBeforeDrain = await manager.downloadCount
    let releaseAndWaitBeforeDrain = await runtime.releaseAndWaitCount
    #expect(downloadsBeforeDrain == 0)
    #expect(releaseAndWaitBeforeDrain == 0)

    prewarmRelease.open()
    await prewarmTask.value
    await downloadEntered.wait()

    let traceAtDownloadStart = await runtime.trace
    let prewarmExitIdx = try #require(traceAtDownloadStart.firstIndex(of: "prewarm:exit"))
    let releaseAndWaitIdx = try #require(traceAtDownloadStart.firstIndex(of: "releaseAndWait"))
    #expect(prewarmExitIdx < releaseAndWaitIdx)

    // Active download excludes SenseVoice mutations, prewarm, prepare, and session start.
    let prewarmCountBefore = await runtime.prewarmCount
    await service.prewarmSenseVoiceIfInstalled()
    let prewarmCountAfter = await runtime.prewarmCount
    #expect(prewarmCountAfter == prewarmCountBefore)

    do {
      try await service.deleteSenseVoiceModel()
      Issue.record("Expected deleteSenseVoiceModel to fail busy while downloading")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    do {
      try await service.downloadSenseVoiceModel { _, _ in }
      Issue.record("Expected concurrent downloadSenseVoiceModel to fail busy")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    do {
      try await service.prepareEngine(.senseVoice, locale: "auto", allowDownload: false)
      Issue.record("Expected prepareEngine(.senseVoice) to fail busy while downloading")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }
    do {
      try await service.startSession(id: "sv-during-dl", provider: "ios-sensevoice", onPartial: { _ in })
      Issue.record("Expected SenseVoice startSession to fail busy while downloading")
    } catch let failure as ApplicationFailure {
      #expect(failure == .busy)
    }

    // Apple Speech must NOT be blocked by SenseVoice download.
    let appleAvailability = await service.engineAvailability(for: .appleSpeechAnalyzer)
    #expect(appleAvailability == .needsPermission(.denied))
    do {
      try await service.startSession(id: "apple-during-dl", provider: "apple-speech", onPartial: { _ in })
      Issue.record("Expected denied permission error, not busy")
    } catch let failure as VoiceFailure {
      if case .speechPermissionDenied = failure {
        // Expected
      } else {
        Issue.record("Expected VoiceFailure.speechPermissionDenied, got: \(failure)")
      }
    }

    // Cancel stops download even if underlying downloadModel resolves late.
    let cancelTask = Task { await service.cancelSenseVoiceDownload() }
    await cancelDownloadEntered.wait()
    downloadRelease.open()
    await cancelTask.value

    do {
      try await downloadTask.value
      Issue.record("Cancelled download must not succeed on late completion")
    } catch SenseVoiceModelDownloadError.cancelled {
      // Expected
    }
    await Task.yield()
    let cancelCount = await manager.cancelDownloadCount
    #expect(cancelCount >= 1)
    #expect(progressEvents.isEmpty)

    // close() stops a download queued behind prewarm drain so downloadModel never starts.
    let prewarm2Entered = TestAsyncGate()
    let prewarm2Release = TestAsyncGate()
    let releaseNow2Entered = TestAsyncGate()
    let closeCancelEntered = TestAsyncGate()
    await runtime.configure(
      prewarmHandler: {
        prewarm2Entered.open()
        await prewarm2Release.wait()
      },
      releaseNowHandler: {
        releaseNow2Entered.open()
      }
    )
    await manager.configure(
      onCancelDownload: {
        closeCancelEntered.open()
      }
    )
    let downloadCountBeforeClose = await manager.downloadCount
    let prewarm2Task = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarm2Entered.wait()
    let pendingDownloadTask = Task { try await service.downloadSenseVoiceModel { _, _ in } }
    await releaseNow2Entered.wait()

    let closeTask = Task { await service.close() }
    await closeCancelEntered.wait()
    prewarm2Release.open()
    await prewarm2Task.value
    await closeTask.value
    do {
      try await pendingDownloadTask.value
      Issue.record("Download cancelled by close() must not succeed")
    } catch VoiceFailure.cancelled {
      // Expected
    }
    let downloadCountAfterClose = await manager.downloadCount
    #expect(downloadCountAfterClose == downloadCountBeforeClose)
  }

  @Test @MainActor
  func testCancelledPrewarmDoesNotReleaseNewerValidPrewarmAndPCMBufferUsesDomainErrors() async throws {
    let buffer = NativePCMBuffer(capacity: 4)
    try buffer.begin(id: "s1")
    do {
      try buffer.begin(id: "s2")
      Issue.record("Expected ContractError.invalidTransition")
    } catch let error as ContractError {
      #expect(error == .invalidTransition)
    }
    do {
      _ = try buffer.finish(id: "other")
      Issue.record("Expected VoiceFailure.cancelled")
    } catch VoiceFailure.cancelled {
      // Expected
    }
    #expect(buffer.append(Data(count: 8), id: "s1") == .overflow)
    do {
      _ = try buffer.finish(id: "s1")
      Issue.record("Expected VoiceFailure.bufferOverflow")
    } catch VoiceFailure.bufferOverflow {
      // Expected
    }

    let runtime = FakeSenseVoiceRuntime()
    let prewarm1Entered = TestAsyncGate()
    let prewarm1Release = TestAsyncGate()
    let prewarm2Finished = TestAsyncGate()
    let callCounter = LockedCounter()
    await runtime.configure(
      prewarmHandler: {
        let call = callCounter.increment()
        if call == 1 {
          prewarm1Entered.open()
          await prewarm1Release.wait()
        } else {
          prewarm2Finished.open()
        }
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: nil,
      permissions: MockPermissionPort(speechRecognition: .notRequired)
    )

    let prewarm1 = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarm1Entered.wait()
    service.cancelSenseVoicePrewarm()

    let prewarm2 = Task { await service.prewarmSenseVoiceIfInstalled() }
    await prewarm2Finished.wait()
    await prewarm2.value

    // Unblock stale prewarm 1; its acquireEpoch is older than prewarm 2 so it must NOT releaseNow().
    prewarm1Release.open()
    await prewarm1.value

    let releaseCount = await runtime.releaseNowCount
    let isLoaded = await runtime.isLoaded
    #expect(releaseCount == 0)
    #expect(isLoaded)
  }

  // MARK: - LiveSenseVoiceStream Error Propagation, Bounded Queue & Cleanup

  @Test @MainActor
  func testLiveSenseVoiceStreamWorkerErrorStopsEnqueueingCleansUpAndFinishThrowsFirstError() async throws {
    let runtime = FakeSenseVoiceRuntime()
    let partialReceived = TestAsyncGate()
    let streamCancelled = TestAsyncGate()
    let callBox = LockedCounter()
    await runtime.configure(
      modelAvailable: true,
      coreMLAvailable: true,
      cancelStreamHandler: { _ in
        streamCancelled.open()
      },
      streamHandler: { _, _, _, _ in
        let n = callBox.increment()
        if n == 1 {
          return "第一段"
        }
        throw LocalSpeechError.resultTooLarge
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: nil,
      permissions: MockPermissionPort(speechRecognition: .notRequired),
      streamMaxBytes: 32_000,
      streamBatchThresholdBytes: 4_000
    )

    var partials: [String] = []
    let sessionID = UUID().uuidString.lowercased()
    try await service.startSession(
      id: sessionID,
      provider: "ios-sensevoice",
      locale: "auto",
      onPartial: { text in
        partials.append(text)
        partialReceived.open()
      }
    )

    #expect(service.consumeFromCore(Data(repeating: 1, count: 4_000), id: sessionID) == .consumed)
    await partialReceived.wait()
    #expect(partials == ["第一段"])

    // Batch 2 throws LocalSpeechError.resultTooLarge; worker must stop, cancel runtime stream, and drop further PCM.
    #expect(service.consumeFromCore(Data(repeating: 2, count: 4_000), id: sessionID) == .consumed)
    await streamCancelled.wait()

    // Subsequent audio after the first error must NOT open a fresh runtime stream session.
    #expect(service.consumeFromCore(Data(repeating: 3, count: 8_000), id: sessionID) == .consumed)
    await Task.yield()

    do {
      _ = try await service.finishSession(id: sessionID)
      Issue.record("finishSession must explicitly throw the first worker error instead of returning truncated text")
    } catch let error as LocalSpeechError {
      #expect(error == .resultTooLarge)
    }

    let calls = await runtime.streamCalls
    #expect(calls.count == 2, "Must not enqueue new batches or call isFinal after first worker error")
    #expect(calls.allSatisfy { !$0.isFinal })
    let cancelled = await runtime.cancelledStreamIDs
    #expect(!cancelled.isEmpty)
  }

  @Test @MainActor
  func testLiveSenseVoiceStreamEnforcesRecordingLimitAndThrowsBufferOverflowOnFinish() async throws {
    #expect(
      LiveSenseVoiceStream.defaultMaxBytes
        == AudioPCM.bytesPerSecond * SharedContract.maxRecordingSeconds
    )

    let runtime = FakeSenseVoiceRuntime()
    let batch1Entered = TestAsyncGate()
    let batch1Release = TestAsyncGate()
    await runtime.configure(
      modelAvailable: true,
      coreMLAvailable: true,
      streamHandler: { _, _, _, _ in
        batch1Entered.open()
        await batch1Release.wait()
        try Task.checkCancellation()
        return "部分"
      }
    )

    let service = NativeSpeechService(
      senseVoice: runtime,
      modelManager: nil,
      permissions: MockPermissionPort(speechRecognition: .notRequired),
      streamMaxBytes: 12_000,
      streamBatchThresholdBytes: 4_000
    )

    let sessionID = UUID().uuidString.lowercased()
    try await service.startSession(
      id: sessionID,
      provider: "ios-sensevoice",
      locale: "auto",
      onPartial: { _ in }
    )

    // 4,000 B starts worker on batch 1 (stalled on gate), next 8,000 B fills up to the 12,000 B cap.
    #expect(service.consumeFromCore(Data(repeating: 1, count: 4_000), id: sessionID) == .consumed)
    await batch1Entered.wait()
    #expect(service.consumeFromCore(Data(repeating: 2, count: 4_000), id: sessionID) == .consumed)
    #expect(service.consumeFromCore(Data(repeating: 3, count: 4_000), id: sessionID) == .consumed)

    // Exceeding the ceiling must return .overflow and stop further enqueueing.
    #expect(service.consumeFromCore(Data(repeating: 4, count: 2_000), id: sessionID) == .overflow)
    #expect(service.consumeFromCore(Data(repeating: 5, count: 4_000), id: sessionID) == .consumed)

    batch1Release.open()

    do {
      _ = try await service.finishSession(id: sessionID)
      Issue.record("finishSession must throw VoiceFailure.bufferOverflow when stream exceeded recording ceiling")
    } catch let error as VoiceFailure {
      if case .bufferOverflow = error {
        // Expected
      } else {
        Issue.record("Expected VoiceFailure.bufferOverflow, got: \(error)")
      }
    }

    let calls = await runtime.streamCalls
    #expect(calls.count == 1, "Overflow must stop subsequent batches and skip isFinal decode")
    let cancelled = await runtime.cancelledStreamIDs
    #expect(!cancelled.isEmpty)
  }

  // MARK: - CoreHostEventDispatcher Preemption, Per-Session Order & Bounded Tasks

  @Test @MainActor
  func testCoreEventDispatcherCancelPreemptsSlowAuxiliaryStartAndFinishWithoutCrossSessionPollution() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let voice = VoiceSessionUseCase(
      core: core,
      mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech,
      stagedAudio: MockStagedAudioPort()
    )
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .consumed },
      feedPCM: { _, _ in },
      voice: voice,
      core: core
    )

    // 1. Slow auxiliary start + queued finish -> cancel must preempt immediately while start is still blocked.
    let auxA = UUID()
    let startAEntered = TestAsyncGate()
    let startARelease = TestAsyncGate()
    let cancelADone = TestAsyncGate()
    speech.startHandler = { id, _, _, _ in
      if id == auxA {
        startAEntered.open()
        await startARelease.wait()
      }
    }
    speech.cancelHandler = { id in
      if id == auxA {
        cancelADone.open()
      }
    }

    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "req-start-a", sessionID: auxA, auxiliary: true))
    await startAEntered.wait()
    dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "req-finish-a", sessionID: auxA))
    dispatcher.enqueueEvent(try Self.makeTranscribeCancelEvent(sessionID: auxA))

    // Queued finish must fail immediately and speech.cancelSession(auxA) must execute BEFORE startA unblocks!
    let immediateFinishReplyA = try #require(core.replies.first(where: { $0.requestID == "req-finish-a" }))
    #expect(!immediateFinishReplyA.ok)
    await cancelADone.wait()
    #expect(speech.cancelledSessions.contains(auxA), "Cancel must not wait for blocked auxiliary start")

    startARelease.open()
    await dispatcher.waitUntilIdle()
    let lateStartReplyA = try #require(core.replies.first(where: { $0.requestID == "req-start-a" }))
    #expect(!lateStartReplyA.ok, "Late completion of cancelled auxiliary start must be suppressed")

    // 2. Slow auxiliary finish -> cancel preempts immediately, new auxiliary session D succeeds,
    //    and late result from C is suppressed without polluting D.
    let auxC = UUID()
    let auxD = UUID()
    let finishCEntered = TestAsyncGate()
    let finishCRelease = TestAsyncGate()
    let cancelCDone = TestAsyncGate()
    let finishDReplied = TestAsyncGate()
    speech.startHandler = nil
    speech.cancelHandler = { id in
      if id == auxC {
        cancelCDone.open()
      }
    }
    speech.finishHandler = { id in
      if id == auxC {
        finishCEntered.open()
        await finishCRelease.wait()
        return "stale-aux-C"
      }
      return "fresh-aux-D"
    }
    core.onReply = { reply in
      if reply.requestID == "req-finish-d" {
        finishDReplied.open()
      }
    }

    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "req-start-c", sessionID: auxC, auxiliary: true))
    await dispatcher.waitUntilIdle()
    #expect(core.replies.last?.requestID == "req-start-c")
    #expect(core.replies.last?.ok == true)

    dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "req-finish-c", sessionID: auxC))
    await finishCEntered.wait()

    // Preempt slow finishC with cancel while finishC is still blocked!
    dispatcher.enqueueEvent(try Self.makeTranscribeCancelEvent(sessionID: auxC))
    await cancelCDone.wait()
    #expect(speech.cancelledSessions.contains(auxC), "Cancel must preempt slow auxiliary finish immediately")

    // Start & finish brand-new auxiliary session D while C's blocked finish has NOT even returned yet.
    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "req-start-d", sessionID: auxD, auxiliary: true))
    dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "req-finish-d", sessionID: auxD))
    await finishDReplied.wait()
    let finishReplyD = try #require(core.replies.first(where: { $0.requestID == "req-finish-d" }))
    #expect(finishReplyD.ok)
    #expect(finishReplyD.value?["text"] as? String == "fresh-aux-D")

    // Unblock C's stale finish: must be suppressed and must never interfere with D.
    finishCRelease.open()
    await dispatcher.waitUntilIdle()
    let lateFinishReplyC = try #require(core.replies.first(where: { $0.requestID == "req-finish-c" }))
    #expect(!lateFinishReplyC.ok)
    #expect(lateFinishReplyC.value == nil)
    #expect(!speech.cancelledSessions.contains(auxD))
  }

  @Test @MainActor
  func testCoreEventDispatcherPreservesStartPCMDrainFinishOrderAndBoundsTasks() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let voice = VoiceSessionUseCase(
      core: core,
      mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech,
      stagedAudio: MockStagedAudioPort()
    )

    var eventOrder: [String] = []
    var receivedBytes = Data()
    let startEntered = TestAsyncGate()
    let startRelease = TestAsyncGate()
    speech.startHandler = { _, _, _, _ in
      eventOrder.append("start:begin")
      startEntered.open()
      await startRelease.wait()
      eventOrder.append("start:end")
    }
    speech.finishHandler = { _ in
      eventOrder.append("finish")
      return "ordered-result"
    }

    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .forwardToMain },
      feedPCM: { _, data in
        eventOrder.append("pcm:\(data.count)")
        receivedBytes.append(data)
      },
      voice: voice,
      core: core,
      coalescerThresholdBytes: 2_048
    )

    let sessionID = UUID()
    let sessionKey = sessionID.uuidString.lowercased()
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: sessionID, mode: .dictation))

    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "req-s", sessionID: sessionID, auxiliary: false))
    await startEntered.wait()

    // Feed 10 chunks of 512 B + 500 B tail while start is in flight, then enqueue finish.
    var expectedBytes = Data()
    for i in 0..<10 {
      let chunk = Data(repeating: UInt8(i + 1), count: 512)
      expectedBytes.append(chunk)
      dispatcher.handleCorePCM(sessionID: sessionKey, pcm: chunk)
    }
    let tail = Data(repeating: 99, count: 500)
    expectedBytes.append(tail)
    dispatcher.handleCorePCM(sessionID: sessionKey, pcm: tail)

    dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "req-f", sessionID: sessionID))
    startRelease.open()
    await dispatcher.waitUntilIdle()

    #expect(receivedBytes == expectedBytes, "All coalesced + drained PCM bytes must arrive in exact FIFO order")
    let startEndIdx = try #require(eventOrder.firstIndex(of: "start:end"))
    let finishIdx = try #require(eventOrder.firstIndex(of: "finish"))
    let pcmIndices = eventOrder.enumerated().compactMap { $0.element.hasPrefix("pcm:") ? $0.offset : nil }
    #expect(!pcmIndices.isEmpty)
    #expect(pcmIndices.allSatisfy { $0 > startEndIdx && $0 < finishIdx })
    #expect(dispatcher.scheduledFlushTaskCount <= 2, "Must coalesce PCM into bounded flush tasks")

    let replyF = try #require(core.replies.first(where: { $0.requestID == "req-f" }))
    #expect(replyF.ok)
    #expect(replyF.value?["text"] as? String == "ordered-result")

    // Unowned / malformed finish spam must reject synchronously without spawning lane tasks.
    let lanesBeforeSpam = dispatcher.spawnedLaneTaskCount
    for i in 0..<20 {
      dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "spam-\(i)", sessionID: UUID()))
    }
    #expect(dispatcher.spawnedLaneTaskCount == lanesBeforeSpam)
    for i in 0..<20 {
      let reply = try #require(core.replies.first(where: { $0.requestID == "spam-\(i)" }))
      #expect(!reply.ok)
    }
  }

  @Test @MainActor
  func testCoreEventDispatcherCancelDiscardsBufferedPCMAndIsolatesNextSession() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let voice = VoiceSessionUseCase(
      core: core,
      mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech,
      stagedAudio: MockStagedAudioPort()
    )

    var fedBySession: [String: Data] = [:]
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .forwardToMain },
      feedPCM: { sessionID, data in
        fedBySession[sessionID, default: Data()].append(data)
      },
      voice: voice,
      core: core,
      coalescerThresholdBytes: 2_048
    )

    let s1 = UUID()
    let s1Key = s1.uuidString.lowercased()
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: s1, mode: .dictation))
    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "s1-start", sessionID: s1, auxiliary: false))
    await dispatcher.waitUntilIdle()

    // Buffer sub-threshold audio for S1, then cancel S1 and feed late S1 chunks.
    dispatcher.handleCorePCM(sessionID: s1Key, pcm: Data(repeating: 0xAA, count: 1_000))
    dispatcher.enqueueEvent(try Self.makeTranscribeCancelEvent(sessionID: s1))
    dispatcher.handleCorePCM(sessionID: s1Key, pcm: Data(repeating: 0xBB, count: 4_000))
    await dispatcher.waitUntilIdle()
    #expect(fedBySession[s1Key] == nil, "Cancelled session must discard buffered and late PCM")

    // Next session S2 must receive only its own PCM cleanly.
    let s2 = UUID()
    let s2Key = s2.uuidString.lowercased()
    let expectedS2 = Data(repeating: 0xCC, count: 1_024)
    await voice.startSession(intent: KeyboardVoiceIntent(sessionID: s2, mode: .dictation))
    dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "s2-start", sessionID: s2, auxiliary: false))
    await dispatcher.waitUntilIdle()
    dispatcher.handleCorePCM(sessionID: s2Key, pcm: expectedS2)
    dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "s2-finish", sessionID: s2))
    await dispatcher.waitUntilIdle()

    #expect(fedBySession[s2Key] == expectedS2)
    #expect(fedBySession[s1Key] == nil)
    let replyS2 = try #require(core.replies.first(where: { $0.requestID == "s2-finish" }))
    #expect(replyS2.ok)
  }

  // MARK: - Helpers

  @Test @MainActor
  func rejectedPCMAndOverflowCannotProduceTruncatedSuccess() async throws {
    for overflow in [false, true] {
      let core = MockCoreControlPort()
      let speech = MockNativeSpeechPort()
      let voice = VoiceSessionUseCase(
        core: core, mailbox: MockVoiceMailboxPort(), liveness: MockHostLivenessPort(),
        audio: MockAudioRuntimePort(), speech: speech, stagedAudio: MockStagedAudioPort()
      )
      speech.finishHandler = { _ in
        Issue.record("Finishing a failed input would return a partial transcript")
        return "partial"
      }
      let dispatcher = CoreHostEventDispatcher(
        consumePCM: { _, _ in .forwardToMain },
        feedPCM: { _, _ in throw VoiceFailure.format },
        voice: voice, core: core, coalescerThresholdBytes: 32, coalescerMaxTotalBytes: 64
      )
      let id = UUID()
      dispatcher.enqueueEvent(try Self.makeTranscribeStartEvent(requestID: "start", sessionID: id, auxiliary: true))
      await dispatcher.waitUntilIdle()
      dispatcher.handleCorePCM(sessionID: id.uuidString, pcm: Data(count: overflow ? 66 : 12))
      dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "finish", sessionID: id))
      dispatcher.enqueueEvent(try Self.makeTranscribeFinishEvent(requestID: "duplicate", sessionID: id))
      await dispatcher.waitUntilIdle()
      for request in ["finish", "duplicate"] {
        let replies = core.replies.filter { $0.requestID == request }
        #expect(replies.count == 1)
        #expect(replies.first?.ok == false)
        #expect(replies.first?.value == nil)
      }
      let expected = overflow ? VoiceFailure.bufferOverflow : VoiceFailure.format
      #expect(core.replies.first(where: { $0.requestID == "finish" })?.error == expected.localizedDescription)
      #expect(speech.cancelledSessions == [id])
      #expect(!voice.ownsNativeTranscribeSession(id))
    }
  }

  @Test
  func inactiveAndCompletedSessionsCannotEvictAnActiveBuffer() throws {
    let buffer = OffMainPCMCoalescer(thresholdBytes: 128, maxTotalBytes: 256)
    let owner = UUID()
    buffer.begin(owner)
    let tail = Data(repeating: 7, count: 80)
    #expect(!buffer.append(sessionID: owner.uuidString, pcm: tail))
    for _ in 0..<100 {
      #expect(!buffer.append(sessionID: UUID().uuidString, pcm: Data(count: 128)))
    }
    #expect(try buffer.drain(owner) == tail)
    #expect(!buffer.append(sessionID: owner.uuidString, pcm: Data(count: 128)))
    #expect(buffer.takeReady(excluding: []) == nil)
  }

  private static func makeTranscribeStartEvent(
    requestID: String,
    sessionID: UUID,
    auxiliary: Bool
  ) throws -> CoreHostEvent {
    let data = try JSONSerialization.data(withJSONObject: [
      "requestId": requestID,
      "session": sessionID.uuidString.lowercased(),
      "provider": "apple-speech",
      "language": "zh-CN",
      "auxiliary": auxiliary,
    ])
    return CoreHostEvent(name: "nativeTranscribeStart", payloadData: data)
  }

  private static func makeTranscribeFinishEvent(
    requestID: String,
    sessionID: UUID
  ) throws -> CoreHostEvent {
    let data = try JSONSerialization.data(withJSONObject: [
      "requestId": requestID,
      "session": sessionID.uuidString.lowercased(),
    ])
    return CoreHostEvent(name: "nativeTranscribeFinish", payloadData: data)
  }

  private static func makeTranscribeCancelEvent(sessionID: UUID) throws -> CoreHostEvent {
    let data = try JSONSerialization.data(withJSONObject: [
      "session": sessionID.uuidString.lowercased(),
    ])
    return CoreHostEvent(name: "nativeTranscribeCancel", payloadData: data)
  }

  @Test @MainActor
  func testSyncStateAndConflictEvents() async throws {
    let core = MockCoreControlPort()
    let speech = MockNativeSpeechPort()
    let voice = VoiceSessionUseCase(
      core: core,
      mailbox: MockVoiceMailboxPort(),
      liveness: MockHostLivenessPort(),
      audio: MockAudioRuntimePort(),
      speech: speech,
      stagedAudio: MockStagedAudioPort(),
      permissions: MockPermissionPort(),
      background: MockBackgroundProcessingPort(),
      presentAsset: { _, _ in }
    )
    var fired = 0
    let dispatcher = CoreHostEventDispatcher(
      consumePCM: { _, _ in .forwardToMain },
      feedPCM: { _, _ in },
      voice: voice,
      core: core,
      onSyncConflictsChanged: { fired += $0 },
      onSyncStateChanged: { state in if state == SyncStatus() { fired += 1 } }
    )
    dispatcher.enqueueEvent(CoreHostEvent(name: "sync_state_changed", payloadData: try JSONEncoder().encode(SyncStatus())))
    dispatcher.enqueueEvent(CoreHostEvent(name: "sync_conflicts_changed", payloadData: Data("2".utf8)))
    #expect(fired == 3)
    dispatcher.close()
  }
}

private nonisolated final class LockedCounter: @unchecked Sendable {
  private let lock = NSLock()
  private var value = 0

  func increment() -> Int {
    lock.lock()
    defer { lock.unlock() }
    value += 1
    return value
  }
}

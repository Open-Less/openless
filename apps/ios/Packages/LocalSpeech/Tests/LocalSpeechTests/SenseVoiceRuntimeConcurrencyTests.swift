import Foundation
import Testing
@testable import LocalSpeech

@Test("Late subscribers observe the original load result after the actor has installed or discarded the handle")
func modelLoadPreservesTerminalStatus() async throws {
  let success = ModelLoad(generation: 1)
  success.complete(.success(()))
  for _ in 0..<2 {
    guard case .completed(.success) = await success.wait(timeout: nil) else {
      Issue.record("A completed load was lost")
      return
    }
  }

  let failure = ModelLoad(generation: 2)
  failure.complete(.failure(LocalSpeechError.initializationFailed))
  guard case .completed(.failure(let error)) = await failure.wait(timeout: nil) else {
    Issue.record("A real initialization error was lost")
    return
  }
  #expect((error as? LocalSpeechError) == .initializationFailed)
}

@Test("Large, irregular and one-shot PCM batches split identically without losing bytes")
func streamAndBatchShareSampleBoundaries() {
  let utterance = makeSpeechThenSilence(speechSamples: 30_000, silenceSamples: 8_000)
  var audio = Data()
  for _ in 0..<12 { audio.append(utterance) }
  audio.append(makePCM16(sampleCount: 16_000 * 36, amplitude: 4_000))
  let ranges = SenseVoiceChunker.splitForBatchDecode(audio)
  #expect(ranges.count >= 15)
  #expect(ranges.allSatisfy { !$0.isEmpty && $0.count <= SenseVoiceChunker.maxChunkBytes && $0.count.isMultiple(of: 2) })
  #expect(ranges.reduce(into: Data()) { $0.append(audio.subdata(in: $1)) } == audio)

  for strideBytes in [842, 33_002, 473_106, audio.count] {
    var splitter = SenseVoiceChunker()
    var pending = Data()
    var streamed: [Data] = []
    for start in stride(from: 0, to: audio.count, by: strideBytes) {
      pending.append(audio.subdata(in: start..<min(start + strideBytes, audio.count)))
      let complete = splitter.completedRanges(in: pending)
      for range in complete { streamed.append(pending.subdata(in: range)) }
      pending = Data(pending.dropFirst(complete.last?.upperBound ?? 0))
      #expect(pending.count < SenseVoiceChunker.maxChunkBytes)
    }
    if !pending.isEmpty { streamed.append(pending) }
    #expect(streamed == ranges.map { audio.subdata(in: $0) })
  }
}

@Test("Quiet speech survives a long silent tail while residual dither is ignored")
func quietSpeechIsNotAveragedIntoSilence() {
  var silence = makePCM16(sampleCount: 16_000 * 8, amplitude: 8)
  #expect(!SenseVoiceChunker.hasSignal(in: silence))
  silence.append(makePCM16(sampleCount: 2_000, amplitude: 90))
  silence.append(Data(count: 16_000 * 4))
  #expect(SenseVoiceChunker.hasSignal(in: silence))
}

// MARK: - CoreML + Fallback Concurrency Suite (iOS 17+ / macOS 14+)

#if canImport(CoreML)
@Suite("SenseVoice runtime concurrency (CoreML + fallback)", .enabled(if: supportsCoreMLTests))
struct SenseVoiceRuntimeCoreMLConcurrencyTests {
  @Test("Slow CoreML prewarm hits real 1.5s bounded timeout, falls back to ONNX without cancelling prewarm, then promotes CoreML")
  func slowCoreMLLoadRealTimeoutFallsBackToONNXWithoutCancellingPrewarm() async throws {
    let coreMLDir = try makeDummyCoreMLDirectory()
    let onnxDir = try makeDummyONNXDirectory()
    defer {
      try? FileManager.default.removeItem(at: coreMLDir)
      try? FileManager.default.removeItem(at: onnxDir)
    }

    let coreMLEntered = AsyncSignal()
    let coreMLGate = BlockingGate()
    let coreMLFinished = LockedBox(false)
    let coreMLFactoryCount = LockedBox(0)
    let coreMLBox = WeakBox<StubCoreMLBackend>()
    let onnxFactoryCount = LockedBox(0)
    let onnxBox = WeakBox<StubONNXBackend>()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: coreMLDir,
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        coreMLFactoryCount.next()
        coreMLEntered.signal()
        coreMLGate.wait()
        let backend = StubCoreMLBackend { _, lang, _ in "coreml:\(lang)" }
        coreMLBox.set(backend)
        coreMLFinished.value = true
        return backend
      },
      onnxBackendFactory: { lang in
        onnxFactoryCount.next()
        let backend = StubONNXBackend(language: lang) { _, _ in "onnx:\(lang)" }
        onnxBox.set(backend)
        return backend
      }
    )

    await runtime.prewarmInBackground()
    await coreMLEntered.wait()

    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    let clock = ContinuousClock()
    let startedAt = clock.now
    let first = try await runtime.transcribePCM16(pcm, language: "zh")
    let elapsed = startedAt.duration(to: clock.now)

    #expect(first == "onnx:zh")
    #expect(!coreMLFinished.value)
    #expect(elapsed >= .milliseconds(1_200))
    #expect(elapsed < .seconds(5))
    #expect(onnxBox.isAlive)

    // Subsequent utterance reuses warm ONNX without another 1.5s stall.
    let secondStart = clock.now
    let second = try await runtime.transcribePCM16(pcm, language: "zh")
    #expect(second == "onnx:zh")
    #expect(secondStart.duration(to: clock.now) < .milliseconds(500))
    #expect(!coreMLFinished.value)

    // Completing CoreML promotes it once and drops ONNX.
    coreMLGate.open()
    let promoted = await waitUntil {
      coreMLFinished.value && coreMLBox.isAlive && !onnxBox.isAlive
    }
    #expect(promoted)
    #expect(coreMLFactoryCount.value == 1)
    #expect(onnxFactoryCount.value == 1)

    #expect(try await runtime.transcribePCM16(pcm, language: "en") == "coreml:en")

    await runtime.releaseAndWait()
    #expect(await !runtime.isLoaded)
    #expect(!coreMLBox.isAlive)
  }

  @Test("Background CoreML completion does not interrupt an active multi-chunk ONNX decode and promotes afterward")
  func backgroundCoreMLInstallDoesNotInterruptActiveMultiChunkONNXDecode() async throws {
    let coreMLDir = try makeDummyCoreMLDirectory()
    let onnxDir = try makeDummyONNXDirectory()
    defer {
      try? FileManager.default.removeItem(at: coreMLDir)
      try? FileManager.default.removeItem(at: onnxDir)
    }

    let coreMLGate = BlockingGate()
    let coreMLFactoryExited = AsyncSignal()
    let coreMLBox = WeakBox<StubCoreMLBackend>()
    let coreMLDecodes = LockedBox(0)
    let onnxBox = WeakBox<StubONNXBackend>()
    let onnxChunk1Entered = AsyncSignal()
    let onnxChunk1Gate = BlockingGate()
    let onnxDecodes = LockedBox(0)

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: coreMLDir,
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 120,
      coreMLFallbackTimeout: .milliseconds(80),
      coreMLBackendFactory: {
        coreMLGate.wait()
        let backend = StubCoreMLBackend { _, _, _ in "coreml-\(coreMLDecodes.next())" }
        coreMLBox.set(backend)
        coreMLFactoryExited.signal()
        return backend
      },
      onnxBackendFactory: { lang in
        let backend = StubONNXBackend(language: lang) { _, cancellation in
          let idx = onnxDecodes.next()
          if idx == 1 {
            onnxChunk1Entered.signal()
            onnxChunk1Gate.wait()
          }
          try cancellation.check()
          return "onnx-\(idx)"
        }
        onnxBox.set(backend)
        return backend
      }
    )

    let longPCM = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let decodeTask = Task { try await runtime.transcribePCM16(longPCM, language: "zh") }

    await onnxChunk1Entered.wait()
    coreMLGate.open()
    await coreMLFactoryExited.wait()
    // Let finishLoad park the CoreML backend in pendingCoreMLBackend while chunk 1 is still gated.
    try await Task.sleep(for: .milliseconds(50))
    _ = await runtime.isLoaded

    #expect(onnxBox.isAlive)
    #expect(coreMLDecodes.value == 0)

    onnxChunk1Gate.open()
    #expect(try await decodeTask.value == "onnx-1 onnx-2")
    #expect(coreMLDecodes.value == 0)

    #expect(await waitUntil { coreMLBox.isAlive && !onnxBox.isAlive })

    let shortPCM = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    #expect(try await runtime.transcribePCM16(shortPCM, language: "en") == "coreml-1")
    #expect(coreMLDecodes.value == 1)

    await runtime.releaseAndWait()
    #expect(await !runtime.isLoaded)
    #expect(!coreMLBox.isAlive)
  }

  @Test("Background CoreML load failure after timeout clears in-flight state and permits retry")
  func coreMLLoadFailureAfterTimeoutClearsStateAndAllowsRetry() async throws {
    let coreMLDir = try makeDummyCoreMLDirectory()
    let onnxDir = try makeDummyONNXDirectory()
    defer {
      try? FileManager.default.removeItem(at: coreMLDir)
      try? FileManager.default.removeItem(at: onnxDir)
    }

    let attempts = LockedBox(0)
    let attempt1Gate = BlockingGate()
    let attempt1Failed = AsyncSignal()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: coreMLDir,
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 120,
      coreMLFallbackTimeout: .milliseconds(80),
      coreMLBackendFactory: {
        if attempts.next() == 1 {
          attempt1Gate.wait()
          attempt1Failed.signal()
          throw LocalSpeechError.initializationFailed
        }
        return StubCoreMLBackend { _, _, _ in "coreml-recovered" }
      },
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang) { _, _ in "onnx-fallback" }
      }
    )

    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    #expect(try await runtime.transcribePCM16(pcm, language: "zh") == "onnx-fallback")

    attempt1Gate.open()
    await attempt1Failed.wait()
    let promoted = await waitUntil {
      await runtime.prewarmInBackground()
      return (try? await runtime.transcribePCM16(pcm, language: "zh")) == "coreml-recovered"
    }
    try #require(promoted)
    #expect(attempts.value == 2)

    await runtime.releaseAndWait()
  }

  @Test("Same-session concurrent transcribeChunkedStream calls serialize in FIFO order without duplicate decode, dropped audio, or range crash")
  func sameSessionConcurrentStreamCallsSerializeInOrder() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let decodeTracker = ConcurrencyTracker()
    let decodeCounter = LockedBox(0)
    let decodedSizes = LockedBox<[Int]>([])
    let firstEntered = AsyncSignal()
    let firstGate = BlockingGate()
    let specEntered = AsyncSignal()
    let specGate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        StubCoreMLBackend { pcm, _, cancellation in
          decodeTracker.enter()
          defer { decodeTracker.leave() }
          let idx = decodeCounter.next()
          decodedSizes.withLock { $0.append(pcm.count) }
          if idx == 1 {
            firstEntered.signal()
            firstGate.wait()
          } else if idx == 4 {
            specEntered.signal()
            specGate.wait()
          }
          try cancellation.check()
          return "seg-\(idx)"
        }
      }
    )

    try await runtime.ensureLoaded(language: "zh")

    // Part A: concurrent non-final + non-final + final serialize FIFO on one sessionID.
    let sessionID = UUID()
    let chunkA = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5)
    let chunkB = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5)
    let tailC = makePCM16(sampleCount: 16_000, amplitude: 4_000)

    let task1 = Task {
      try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: chunkA, isFinal: false, language: "zh")
    }
    await firstEntered.wait()

    let task2 = Task {
      try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: chunkB, isFinal: false, language: "zh")
    }
    try await Task.sleep(for: .milliseconds(40))
    _ = await runtime.isLoaded
    #expect(decodeCounter.value == 1)

    let task3 = Task {
      try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: tailC, isFinal: true, language: "zh")
    }
    try await Task.sleep(for: .milliseconds(40))
    _ = await runtime.isLoaded
    #expect(decodeCounter.value == 1)

    firstGate.open()
    #expect(try await task1.value == "seg-1")
    #expect(try await task2.value == "seg-1 seg-2")
    #expect(try await task3.value == "seg-1 seg-2 seg-3")
    #expect(decodeTracker.maxConcurrent == 1)
    #expect(decodedSizes.value == [chunkA.count, chunkB.count, tailC.count])

    // Part B: speculative tail decode concurrent with audible append invalidates preview safely.
    let session2 = UUID()
    let shortWithSilence = makeSpeechThenSilence(speechSamples: 16_000 * 3 / 5, silenceSamples: 16_000 / 5)
    let specTask = Task {
      try await runtime.transcribeChunkedStream(sessionID: session2, appendPCM: shortWithSilence, isFinal: false, language: "zh")
    }
    await specEntered.wait()

    let followUpTask = Task {
      try await runtime.transcribeChunkedStream(sessionID: session2, appendPCM: chunkB, isFinal: false, language: "zh")
    }
    try await Task.sleep(for: .milliseconds(40))
    _ = await runtime.isLoaded
    #expect(decodeCounter.value == 4)

    specGate.open()
    #expect(try await specTask.value == "seg-4")
    #expect(try await followUpTask.value == "seg-5")
    #expect(try await runtime.transcribeChunkedStream(sessionID: session2, appendPCM: Data(), isFinal: true, language: "zh") == "seg-5")
    #expect(decodeTracker.maxConcurrent == 1)

    await runtime.releaseAndWait()
  }

  @Test("Final preemption rejects trailing appends, supports mid-final cancellation, never returns empty after cancel, and enforces byte limits")
  func finalPreemptionCancellationAndByteLimits() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let decodeCounter = LockedBox(0)
    let finalChunk1Entered = AsyncSignal()
    let finalChunk1Gate = BlockingGate()
    let ignoreCancelEntered = AsyncSignal()
    let ignoreCancelGate = BlockingGate()
    let oversizedMode = LockedBox(false)

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        StubCoreMLBackend { _, lang, cancellation in
          if oversizedMode.value {
            decodeCounter.next()
            return String(repeating: "x", count: SenseVoiceRuntime.maxResultBytes + 16)
          }
          if lang == "en" {
            ignoreCancelEntered.signal()
            ignoreCancelGate.wait()
            // Intentionally ignore cancellation.check() to verify runtime still throws .cancelled.
            return "late-result"
          }
          let idx = decodeCounter.next()
          if idx == 1 {
            finalChunk1Entered.signal()
            finalChunk1Gate.wait()
          }
          try cancellation.check()
          return "tail-\(idx)"
        }
      }
    )

    try await runtime.ensureLoaded(language: "zh")

    // 1. Multi-chunk isFinal rejects trailing appends and cancels cleanly mid-final.
    let sessionA = UUID()
    let longTail = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let finalTask = Task {
      try await runtime.transcribeChunkedStream(sessionID: sessionA, appendPCM: longTail, isFinal: true, language: "zh")
    }
    await finalChunk1Entered.wait()

    do {
      _ = try await runtime.transcribeChunkedStream(
        sessionID: sessionA,
        appendPCM: makePCM16(sampleCount: 4_000, amplitude: 4_000),
        isFinal: false,
        language: "zh"
      )
      Issue.record("Trailing call after queued/active isFinal must fail with cancelled")
    } catch LocalSpeechError.cancelled {}

    await runtime.cancelChunkedStream(sessionID: sessionA)
    finalChunk1Gate.open()

    do {
      _ = try await finalTask.value
      Issue.record("Cancelled multi-chunk isFinal must throw LocalSpeechError.cancelled")
    } catch LocalSpeechError.cancelled {}
    #expect(decodeCounter.value == 1)

    // 2. Non-final stream cancelled during decode must throw .cancelled (never return "").
    let sessionB = UUID()
    let splitChunk = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5)
    let lateTask = Task {
      try await runtime.transcribeChunkedStream(sessionID: sessionB, appendPCM: splitChunk, isFinal: false, language: "en")
    }
    await ignoreCancelEntered.wait()
    await runtime.cancelChunkedStream(sessionID: sessionB)
    ignoreCancelGate.open()

    do {
      _ = try await lateTask.value
      Issue.record("Cancelled stream decode must throw .cancelled")
    } catch LocalSpeechError.cancelled {}

    // 3. Odd PCM byte count and audio byte ceiling throw .invalidAudio.
    do {
      _ = try await runtime.transcribeChunkedStream(sessionID: UUID(), appendPCM: Data([0, 1, 2]), isFinal: false, language: "zh")
      Issue.record("Odd PCM byte count must fail with invalidAudio")
    } catch LocalSpeechError.invalidAudio {}

    do {
      _ = try await runtime.transcribeChunkedStream(
        sessionID: UUID(),
        appendPCM: Data(count: SenseVoiceRuntime.maxAudioBytes + 2),
        isFinal: false,
        language: "zh"
      )
      Issue.record("Audio exceeding maxAudioBytes must fail with invalidAudio")
    } catch LocalSpeechError.invalidAudio {}

    // 4. Result exceeding maxResultBytes aborts after chunk 1.
    oversizedMode.value = true
    let beforeOversized = decodeCounter.value
    do {
      _ = try await runtime.transcribeChunkedStream(sessionID: UUID(), appendPCM: longTail, isFinal: true, language: "zh")
      Issue.record("Oversized final transcript must fail with resultTooLarge")
    } catch LocalSpeechError.resultTooLarge {}
    #expect(decodeCounter.value == beforeOversized + 1)

    await runtime.releaseAndWait()
  }

  @Test("Re-entry during deferred release waits for draining backend, reloads cleanly, and old decode exit never unloads new round")
  func reentryDuringDeferredReleaseDoesNotUnloadNewRound() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let factoryCalls = LockedBox(0)
    let backend1Box = WeakBox<StubCoreMLBackend>()
    let backend2Box = WeakBox<StubCoreMLBackend>()
    let b1Chunks = LockedBox(0)
    let b2Chunks = LockedBox(0)
    let round1Entered = AsyncSignal()
    let round1Gate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        if factoryCalls.next() == 1 {
          let backend = StubCoreMLBackend { _, _, cancellation in
            let idx = b1Chunks.next()
            if idx == 1 {
              round1Entered.signal()
              round1Gate.wait()
            }
            try cancellation.check()
            return "b1-\(idx)"
          }
          backend1Box.set(backend)
          return backend
        }
        let backend = StubCoreMLBackend { _, _, cancellation in
          try cancellation.check()
          return "b2-\(b2Chunks.next())"
        }
        backend2Box.set(backend)
        return backend
      }
    )

    try await runtime.ensureLoaded(language: "zh")
    #expect(backend1Box.isAlive)

    let longPCM = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let round1Task = Task { try await runtime.transcribePCM16(longPCM, language: "zh") }

    await round1Entered.wait()
    await runtime.releaseNow()
    #expect(await runtime.isLoaded)
    #expect(backend1Box.isAlive)

    let shortPCM = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    let round2Task = Task { try await runtime.transcribePCM16(shortPCM, language: "en") }

    try await Task.sleep(for: .milliseconds(50))
    _ = await runtime.isLoaded
    #expect(factoryCalls.value == 1)

    round1Gate.open()
    #expect(try await round1Task.value == "b1-1 b1-2")
    #expect(try await round2Task.value == "b2-1")
    #expect(factoryCalls.value == 2)
    #expect(!backend1Box.isAlive)
    #expect(backend2Box.isAlive)
    #expect(await runtime.isLoaded)

    await runtime.releaseAndWait()
    #expect(await !runtime.isLoaded)
    #expect(!backend2Box.isAlive)
  }

  @Test("releaseAndWait cancels active batch decodes and drains both decode and in-flight load queues before returning")
  func releaseAndWaitCancelsAndDrainsBeforeReturning() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    // Active multi-chunk batch decode.
    do {
      let backendBox = WeakBox<StubCoreMLBackend>()
      let decodeProbes = WeakProbeBox()
      let chunkCount = LockedBox(0)
      let entered = AsyncSignal()
      let gate = BlockingGate()
      let releaseCompleted = LockedBox(false)

      let runtime = SenseVoiceRuntime(
        bundleCoreMLDirectory: dir,
        idleTimeoutSeconds: 120,
        coreMLBackendFactory: {
          let backend = StubCoreMLBackend { _, _, cancellation in
            decodeProbes.emitAutoreleased()
            let idx = chunkCount.next()
            if idx == 1 {
              entered.signal()
              gate.wait()
            }
            try cancellation.check()
            return "chunk-\(idx)"
          }
          backendBox.set(backend)
          return backend
        }
      )

      try await runtime.ensureLoaded(language: "zh")
      let longPCM = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
      let decodeTask = Task { try await runtime.transcribePCM16(longPCM, language: "zh") }

      await entered.wait()
      let releaseTask = Task {
        await runtime.releaseAndWait()
        releaseCompleted.value = true
      }

      try await Task.sleep(for: .milliseconds(50))
      #expect(!releaseCompleted.value)

      gate.open()
      await releaseTask.value

      #expect(releaseCompleted.value)
      #expect(await !runtime.isLoaded)
      #expect(!backendBox.isAlive)
      #expect(decodeProbes.allReleased)
      #expect(chunkCount.value == 1)

      do {
        _ = try await decodeTask.value
        Issue.record("Batch decode should have been cancelled by releaseAndWait")
      } catch LocalSpeechError.cancelled {}
    }

    // In-flight CoreML load.
    do {
      let backendBox = WeakBox<StubCoreMLBackend>()
      let factoryProbes = WeakProbeBox()
      let loadEntered = AsyncSignal()
      let loadGate = BlockingGate()
      let releaseCompleted = LockedBox(false)

      let runtime = SenseVoiceRuntime(
        bundleCoreMLDirectory: dir,
        idleTimeoutSeconds: 120,
        coreMLBackendFactory: {
          factoryProbes.emitAutoreleased()
          loadEntered.signal()
          loadGate.wait()
          let backend = StubCoreMLBackend { _, _, _ in "ok" }
          backendBox.set(backend)
          return backend
        }
      )

      await runtime.prewarmInBackground()
      await loadEntered.wait()

      let releaseTask = Task {
        await runtime.releaseAndWait()
        releaseCompleted.value = true
      }

      try await Task.sleep(for: .milliseconds(50))
      #expect(!releaseCompleted.value)

      loadGate.open()
      await releaseTask.value

      #expect(releaseCompleted.value)
      #expect(await !runtime.isLoaded)
      #expect(!backendBox.isAlive)
      #expect(factoryProbes.allReleased)
    }
  }

  @Test("Idle TTL never interrupts an in-flight CoreML prewarm after fallback timeout, and evicts cleanly after promotion")
  func idleTTLNeverInterruptsInFlightPrewarmOrLoad() async throws {
    let coreMLDir = try makeDummyCoreMLDirectory()
    let onnxDir = try makeDummyONNXDirectory()
    defer {
      try? FileManager.default.removeItem(at: coreMLDir)
      try? FileManager.default.removeItem(at: onnxDir)
    }

    let coreMLGate = BlockingGate()
    let coreMLBox = WeakBox<StubCoreMLBackend>()
    let onnxBox = WeakBox<StubONNXBackend>()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: coreMLDir,
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 0.2,
      enforceMinimumIdleTimeout: false,
      coreMLFallbackTimeout: .milliseconds(60),
      coreMLBackendFactory: {
        coreMLGate.wait()
        let backend = StubCoreMLBackend { _, _, _ in "coreml" }
        coreMLBox.set(backend)
        return backend
      },
      onnxBackendFactory: { lang in
        let backend = StubONNXBackend(language: lang) { _, _ in "onnx" }
        onnxBox.set(backend)
        return backend
      }
    )

    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    #expect(try await runtime.transcribePCM16(pcm, language: "zh") == "onnx")
    #expect(onnxBox.isAlive)

    // Exceed 2x TTL while CoreML prewarm is still running: idle eviction must not cancel prewarm or evict ONNX.
    try await Task.sleep(for: .milliseconds(450))
    #expect(await runtime.isLoaded)
    #expect(onnxBox.isAlive)

    coreMLGate.open()
    #expect(await waitUntil { coreMLBox.isAlive && !onnxBox.isAlive })

    // Timed-out waiter released its claim so promoted CoreML still evicts cleanly once idle.
    #expect(await waitUntil(timeout: .seconds(1)) { await !runtime.isLoaded && !coreMLBox.isAlive })
  }

  @Test("Caller cancellation unblocks slow CoreML load immediately without cancelling background prewarm")
  func callerCancellationUnblocksSlowLoadWithoutCancellingPrewarm() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let loadEntered = AsyncSignal()
    let loadGate = BlockingGate()
    let factoryCount = LockedBox(0)
    let backendBox = WeakBox<StubCoreMLBackend>()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        factoryCount.next()
        loadEntered.signal()
        loadGate.wait()
        let backend = StubCoreMLBackend { _, lang, _ in "warm:\(lang)" }
        backendBox.set(backend)
        return backend
      }
    )

    let token = LocalSpeechCancellation()
    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    let cancelledTask = Task {
      try await runtime.transcribePCM16(pcm, language: "zh", cancellation: token)
    }

    await loadEntered.wait()
    token.cancel()

    do {
      _ = try await cancelledTask.value
      Issue.record("Cancelled transcribePCM16 should throw LocalSpeechError.cancelled")
    } catch LocalSpeechError.cancelled {}

    loadGate.open()
    #expect(await waitUntil { await runtime.isLoaded && backendBox.isAlive })
    #expect(factoryCount.value == 1)
    #expect(try await runtime.transcribePCM16(pcm, language: "en") == "warm:en")

    await runtime.releaseAndWait()
    #expect(await !runtime.isLoaded)
    #expect(!backendBox.isAlive)
  }
}
#endif

// MARK: - ONNX Concurrency Suite (iOS 16+ / macOS 14+)

@Suite("SenseVoice runtime ONNX concurrency")
struct SenseVoiceRuntimeONNXConcurrencyTests {
  @Test("ONNX language switch waits for active decode, destroys old handle before creating new one, and coalesces concurrent loads")
  func onnxLanguageSwitchWaitsForDecodeAndNeverOverlapsHandles() async throws {
    let onnxDir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: onnxDir) }

    let liveTracker = ConcurrencyTracker()
    let factoryLanguages = LockedBox<[String]>([])
    let autoBox = WeakBox<StubONNXBackend>()
    let zhBox = WeakBox<StubONNXBackend>()
    let autoChunkCount = LockedBox(0)
    let chunk1Entered = AsyncSignal()
    let chunk1Gate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        factoryLanguages.withLock { $0.append(lang) }
        let backend = StubONNXBackend(language: lang, tracker: liveTracker) { _, cancellation in
          if lang == "auto" {
            let idx = autoChunkCount.next()
            if idx == 1 {
              chunk1Entered.signal()
              chunk1Gate.wait()
            }
            try cancellation.check()
            return "auto-\(idx)"
          }
          try cancellation.check()
          return "zh-ok"
        }
        if lang == "auto" { autoBox.set(backend) }
        if lang == "zh" { zhBox.set(backend) }
        return backend
      }
    )

    try await runtime.ensureLoaded(language: "auto")
    #expect(liveTracker.liveCount == 1)
    #expect(liveTracker.maxConcurrent == 1)

    let longPCM = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let decodeTask = Task { try await runtime.transcribePCM16(longPCM, language: "auto") }
    await chunk1Entered.wait()

    let switch1 = Task { try await runtime.ensureLoaded(language: "zh") }
    let switch2 = Task { try await runtime.ensureLoaded(language: "zh") }
    try await Task.sleep(for: .milliseconds(50))
    _ = await runtime.isLoaded
    #expect(factoryLanguages.value == ["auto"])

    chunk1Gate.open()
    #expect(try await decodeTask.value == "auto-1 auto-2")
    try await switch1.value
    try await switch2.value

    #expect(factoryLanguages.value == ["auto", "zh"])
    #expect(liveTracker.maxConcurrent == 1)
    #expect(liveTracker.liveCount == 1)
    #expect(!autoBox.isAlive)
    #expect(zhBox.isAlive)

    await runtime.releaseAndWait()
    #expect(liveTracker.liveCount == 0)
    #expect(!zhBox.isAlive)
  }

  @Test("Pure ONNX cold-start runs off-actor and protects claimed zh/en loads without ping-pong livelock")
  func onnxColdStartConcurrentDifferentLanguageContentionHasBoundedLoads() async throws {
    struct LoadCapExceeded: Error {}

    let onnxDir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: onnxDir) }

    let liveTracker = ConcurrencyTracker()
    let factoryLanguages = LockedBox<[String]>([])
    let loadCount = LockedBox(0)
    let zhLoadEntered = AsyncSignal()
    let zhLoadGate = BlockingGate()
    let zhDecodeEntered = AsyncSignal()
    let zhDecodeGate = BlockingGate()
    let zhDecodeCount = LockedBox(0)
    let enDecodeCount = LockedBox(0)

    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: onnxDir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        guard loadCount.next() <= 2 else { throw LoadCapExceeded() }
        factoryLanguages.withLock { $0.append(lang) }
        if lang == "zh" {
          zhLoadEntered.signal()
          zhLoadGate.wait()
        }
        return StubONNXBackend(language: lang, tracker: liveTracker) { _, cancellation in
          if lang == "zh" {
            if zhDecodeCount.next() == 1 {
              zhDecodeEntered.signal()
              zhDecodeGate.wait()
            }
          } else if lang == "en" {
            enDecodeCount.next()
          }
          try cancellation.check()
          return "onnx:\(lang)"
        }
      }
    )

    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    let zh1 = Task { try await runtime.transcribePCM16(pcm, language: "zh") }
    await zhLoadEntered.wait()

    // Actor queries stay responsive while ONNX creation runs off-actor.
    #expect(await !runtime.isLoaded)
    #expect(await runtime.isModelAvailable)

    let zh2 = Task { try await runtime.transcribePCM16(pcm, language: "zh") }
    let en1 = Task { try await runtime.transcribePCM16(pcm, language: "en") }
    let en2 = Task { try await runtime.transcribePCM16(pcm, language: "en") }

    try await Task.sleep(for: .milliseconds(50))
    _ = await runtime.isLoaded
    #expect(loadCount.value == 1)
    #expect(factoryLanguages.value == ["zh"])

    // Finishing zh load must still hold en waiters until both zh claims and decodes complete.
    zhLoadGate.open()
    await zhDecodeEntered.wait()
    try await Task.sleep(for: .milliseconds(30))
    _ = await runtime.isLoaded
    #expect(loadCount.value == 1)
    #expect(factoryLanguages.value == ["zh"])

    zhDecodeGate.open()
    #expect(try await zh1.value == "onnx:zh")
    #expect(try await zh2.value == "onnx:zh")
    #expect(try await en1.value == "onnx:en")
    #expect(try await en2.value == "onnx:en")
    #expect(zhDecodeCount.value == 2)
    #expect(enDecodeCount.value == 2)
    #expect(loadCount.value == 2)
    #expect(factoryLanguages.value == ["zh", "en"])
    #expect(liveTracker.maxConcurrent == 1)

    await runtime.releaseAndWait()
    #expect(liveTracker.liveCount == 0)
  }

  @Test("Pure ONNX load claims release cleanly on cancellation and releaseNow without blocking switch or idle eviction")
  func onnxLoadClaimsReleaseOnCancelAndReleaseNow() async throws {
    let onnxDir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: onnxDir) }

    // Cancelling the zh waiter while en is parked must allow en to switch once zh load finishes.
    do {
      let liveTracker = ConcurrencyTracker()
      let factoryLanguages = LockedBox<[String]>([])
      let zhLoadEntered = AsyncSignal()
      let zhLoadGate = BlockingGate()

      let runtime = SenseVoiceRuntime(
        bundleModelDirectory: onnxDir,
        idleTimeoutSeconds: 120,
        onnxBackendFactory: { lang in
          factoryLanguages.withLock { $0.append(lang) }
          if lang == "zh" {
            zhLoadEntered.signal()
            zhLoadGate.wait()
          }
          return StubONNXBackend(language: lang, tracker: liveTracker) { _, cancellation in
            try cancellation.check()
            return "ok:\(lang)"
          }
        }
      )

      let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
      let zhCancel = LocalSpeechCancellation()
      let zhTask = Task { try await runtime.transcribePCM16(pcm, language: "zh", cancellation: zhCancel) }
      await zhLoadEntered.wait()

      let enTask = Task { try await runtime.transcribePCM16(pcm, language: "en") }
      try await Task.sleep(for: .milliseconds(40))
      _ = await runtime.isLoaded

      zhCancel.cancel()
      do {
        _ = try await zhTask.value
        Issue.record("Cancelled zh task must throw LocalSpeechError.cancelled")
      } catch LocalSpeechError.cancelled {}

      zhLoadGate.open()
      #expect(try await enTask.value == "ok:en")
      #expect(factoryLanguages.value == ["zh", "en"])
      #expect(liveTracker.maxConcurrent == 1)

      await runtime.releaseAndWait()
      #expect(liveTracker.liveCount == 0)
    }

    // releaseNow during contention must not leak claims that block subsequent loads or idle eviction.
    do {
      let liveTracker = ConcurrencyTracker()
      let loadCounter = LockedBox(0)
      let load1Entered = AsyncSignal()
      let load1Gate = BlockingGate()

      let runtime = SenseVoiceRuntime(
        bundleModelDirectory: onnxDir,
        idleTimeoutSeconds: 0.2,
        enforceMinimumIdleTimeout: false,
        onnxBackendFactory: { lang in
          if loadCounter.next() == 1 {
            load1Entered.signal()
            load1Gate.wait()
          }
          return StubONNXBackend(language: lang, tracker: liveTracker) { _, cancellation in
            try cancellation.check()
            return "fresh:\(lang)"
          }
        }
      )

      let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
      let zhTask = Task { try await runtime.transcribePCM16(pcm, language: "zh") }
      await load1Entered.wait()
      let enTask = Task { try await runtime.transcribePCM16(pcm, language: "en") }
      try await Task.sleep(for: .milliseconds(40))
      _ = await runtime.isLoaded

      await runtime.releaseNow()
      do {
        _ = try await zhTask.value
        Issue.record("zh task must fail with cancelled after releaseNow")
      } catch LocalSpeechError.cancelled {}
      do {
        _ = try await enTask.value
        Issue.record("en task must fail with cancelled after releaseNow")
      } catch LocalSpeechError.cancelled {}

      load1Gate.open()
      await runtime.releaseAndWait()
      #expect(liveTracker.liveCount == 0)

      #expect(try await runtime.transcribePCM16(pcm, language: "en") == "fresh:en")
      #expect(liveTracker.maxConcurrent == 1)
      #expect(await waitUntil(timeout: .seconds(1)) { await !runtime.isLoaded && liveTracker.liveCount == 0 })
    }
  }
}

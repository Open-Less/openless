#if canImport(CoreML)
import Foundation
import Testing
@testable import LocalSpeech

@Suite("SenseVoice runtime lifecycle", .enabled(if: supportsCoreMLTests))
struct SenseVoiceRuntimeLifecycleTests {
  @Test("releaseNow defers unloading until multi-chunk decode completes and drains autoreleased objects")
  func deferredReleaseWaitsForActiveDecodeAndDrainsAutoreleasedObjects() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let backendBox = WeakBox<StubCoreMLBackend>()
    let factoryProbes = WeakProbeBox()
    let decodeProbes = WeakProbeBox()
    let chunkCounter = LockedBox(0)
    let chunk1Entered = AsyncSignal()
    let chunk1Gate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        factoryProbes.emitAutoreleased()
        let backend = StubCoreMLBackend { _, _, cancellation in
          decodeProbes.emitAutoreleased()
          let idx = chunkCounter.next()
          if idx == 1 {
            chunk1Entered.signal()
            chunk1Gate.wait()
          }
          try cancellation.check()
          return "chunk-\(idx)"
        }
        backendBox.set(backend)
        return backend
      }
    )

    try await runtime.ensureLoaded(language: "auto")
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)
    #expect(factoryProbes.count == 1)
    #expect(factoryProbes.allReleased)

    // 16 s of audible PCM exceeds maxChunkBytes (14 s) and splits into 2 chunks.
    let pcm = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let decodeTask = Task {
      try await runtime.transcribePCM16(pcm, language: "zh")
    }

    await chunk1Entered.wait()
    await runtime.releaseNow()
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)

    chunk1Gate.open()
    let transcript = try await decodeTask.value
    #expect(transcript == "chunk-1 chunk-2")
    #expect(await !runtime.isLoaded)
    #expect(!backendBox.isAlive)
    #expect(decodeProbes.count == 2)
    #expect(decodeProbes.allReleased)
  }

  @Test("releaseNow during streaming pre-decode cancels the stream and defers unload until the chunk exits")
  func releaseNowDuringStreamPreDecodeCancelsSessionAndDefersUnload() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let backendBox = WeakBox<StubCoreMLBackend>()
    let entered = AsyncSignal()
    let gate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        let backend = StubCoreMLBackend { _, _, cancellation in
          entered.signal()
          gate.wait()
          try cancellation.check()
          return "segment"
        }
        backendBox.set(backend)
        return backend
      }
    )

    try await runtime.ensureLoaded(language: "zh")
    let chunk = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5)
    let streamTask = Task {
      try await runtime.transcribeChunkedStream(
        sessionID: UUID(),
        appendPCM: chunk,
        isFinal: false,
        language: "zh"
      )
    }

    await entered.wait()
    await runtime.releaseNow()
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)

    gate.open()
    do {
      _ = try await streamTask.value
      Issue.record("Stream pre-decode should have been cancelled by releaseNow")
    } catch LocalSpeechError.cancelled {}

    #expect(await !runtime.isLoaded)
    #expect(!backendBox.isAlive)
  }

  @Test("releaseNow during an in-flight CoreML load cancels the waiter and drops the stale backend")
  func releaseNowDuringInFlightCoreMLLoadDiscardsBackend() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let backendBox = WeakBox<StubCoreMLBackend>()
    let factoryProbes = WeakProbeBox()
    let loadEntered = AsyncSignal()
    let loadGate = BlockingGate()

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

    let loadTask = Task { try await runtime.ensureLoaded(language: "auto") }

    await loadEntered.wait()
    await runtime.releaseNow()

    do {
      try await loadTask.value
      Issue.record("ensureLoaded should have been cancelled by releaseNow")
    } catch LocalSpeechError.cancelled {}

    loadGate.open()
    await runtime.releaseAndWait()

    #expect(await !runtime.isLoaded)
    #expect(!backendBox.isAlive)
    #expect(factoryProbes.count == 1)
    #expect(factoryProbes.allReleased)
  }

  @Test("CoreML initialization failure clears load state and allows a later load retry")
  func coreMLLoadFailureClearsStateAndAllowsRetry() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let attempts = LockedBox(0)
    let backendBox = WeakBox<StubCoreMLBackend>()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        if attempts.next() == 1 {
          throw LocalSpeechError.initializationFailed
        }
        let backend = StubCoreMLBackend { _, _, _ in "recovered" }
        backendBox.set(backend)
        return backend
      }
    )

    do {
      try await runtime.ensureLoaded(language: "auto")
      Issue.record("First CoreML load attempt should fail")
    } catch LocalSpeechError.initializationFailed {}

    #expect(await !runtime.isLoaded)

    try await runtime.ensureLoaded(language: "auto")
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)
    #expect(attempts.value == 2)

    await runtime.releaseNow()
    #expect(await !runtime.isLoaded)
    #expect(!backendBox.isAlive)
  }

  @Test("Idle timeout waits for an active decode, then evicts the backend once idle past the TTL")
  func idleTimeoutWaitsForActiveDecodeThenEvicts() async throws {
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let backendBox = WeakBox<StubCoreMLBackend>()
    let entered = AsyncSignal()
    let gate = BlockingGate()

    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 0.2,
      enforceMinimumIdleTimeout: false,
      coreMLBackendFactory: {
        let backend = StubCoreMLBackend { _, _, _ in
          entered.signal()
          gate.wait()
          return "still-alive"
        }
        backendBox.set(backend)
        return backend
      }
    )

    let pcm = makePCM16(sampleCount: 16_000, amplitude: 4_000)
    let decodeTask = Task {
      try await runtime.transcribePCM16(pcm, language: "zh")
    }

    await entered.wait()
    // Advance past the 0.2 s TTL while decode is still active.
    try await Task.sleep(for: .milliseconds(350))
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)

    gate.open()
    let output = try await decodeTask.value
    #expect(output == "still-alive")
    #expect(await runtime.isLoaded)
    #expect(backendBox.isAlive)

    let evicted = await waitUntil(timeout: .seconds(1)) {
      await !runtime.isLoaded && !backendBox.isAlive
    }
    #expect(evicted)
  }
}
#endif

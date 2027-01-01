import Foundation
import Testing
@testable import LocalSpeech

private struct TransientDecodeError: Error, Equatable {}

/// Builds a 44-byte RIFF/WAVE header filled with high-amplitude non-zero bytes followed by `pcm`.
private func wrapInLoudWAVHeader(_ pcm: Data) -> Data {
  var wav = Data(repeating: 0x7F, count: 44)
  wav.replaceSubrange(0..<4, with: Data("RIFF".utf8))
  wav.replaceSubrange(8..<16, with: Data("WAVEfmt ".utf8))
  wav.replaceSubrange(36..<40, with: Data("data".utf8))
  wav.append(pcm)
  return wav
}

// MARK: - Stream Partial-Commit Recovery & Language Switch Tests

@Suite("SenseVoice stream recovery")
struct SenseVoiceStreamRecoveryTests {
  @Test("Non-final partial-commit failure trims committed prefix and recovers exact audio on immediate isFinal")
  func nonFinalPartialCommitFailureRecoversOnImmediateFinalize() async throws {
    let dir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let seg1 = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5, amplitude: 3_000)
    let seg2 = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5, amplitude: 5_000)
    let tail3 = makePCM16(sampleCount: 16_000, amplitude: 7_000)
    var fullAudio = Data()
    fullAudio.append(seg1)
    fullAudio.append(seg2)
    fullAudio.append(tail3)

    let state = LockedBox<(attempts: Int, decodedChunks: [Data])>((0, []))
    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: dir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang) { pcm, cancellation in
          try cancellation.check()
          let committedIndex = state.withLock { box -> Int? in
            box.attempts += 1
            if box.attempts == 2 { return nil }
            box.decodedChunks.append(pcm)
            return box.decodedChunks.count
          }
          guard let committedIndex else { throw TransientDecodeError() }
          return "seg-\(committedIndex)"
        }
      }
    )

    let sessionID = UUID()
    do {
      _ = try await runtime.transcribeChunkedStream(
        sessionID: sessionID,
        appendPCM: fullAudio,
        isFinal: false,
        language: "zh"
      )
      Issue.record("Second completed segment should have thrown TransientDecodeError")
    } catch is TransientDecodeError {}

    #expect(state.value.decodedChunks == [seg1])

    let finalTranscript = try await runtime.transcribeChunkedStream(
      sessionID: sessionID,
      appendPCM: Data(),
      isFinal: true,
      language: "zh"
    )
    #expect(finalTranscript == "seg-1 seg-2 seg-3")
    let allDecoded = state.value.decodedChunks
    #expect(allDecoded == [seg1, seg2, tail3])
    #expect(allDecoded.reduce(into: Data()) { $0.append($1) } == fullAudio)

    await runtime.releaseAndWait()
  }

  @Test("Non-final failure on the first segment preserves prior splitter state so retry decodes the exact segment")
  func nonFinalFirstSegmentFailurePreservesSplitterState() async throws {
    let dir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    // Turn 1 advances splitter.scanned (1.5 s speech, below 1.8 s minChunkBytes).
    let part1 = makePCM16(sampleCount: 16_000 * 3 / 2, amplitude: 3_500)
    // Turn 2 completes segment 1 (0.3 s speech + 0.2 s silence).
    let part2 = makeSpeechThenSilence(speechSamples: 16_000 * 3 / 10, silenceSamples: 16_000 / 5, amplitude: 4_500)
    let expectedSeg1 = part1 + part2
    let tail = makePCM16(sampleCount: 16_000, amplitude: 6_000)

    let state = LockedBox<(attempts: Int, decodedChunks: [Data])>((0, []))
    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: dir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang) { pcm, cancellation in
          try cancellation.check()
          let committedIndex = state.withLock { box -> Int? in
            box.attempts += 1
            if box.attempts == 1 { return nil }
            box.decodedChunks.append(pcm)
            return box.decodedChunks.count
          }
          guard let committedIndex else { throw TransientDecodeError() }
          return "ok-\(committedIndex)"
        }
      }
    )

    let sessionID = UUID()
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: part1, isFinal: false, language: "zh") == "")

    do {
      _ = try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: part2, isFinal: false, language: "zh")
      Issue.record("First segment attempt should throw TransientDecodeError")
    } catch is TransientDecodeError {}
    #expect(state.value.decodedChunks.isEmpty)

    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: Data(), isFinal: false, language: "zh") == "ok-1")
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: tail, isFinal: true, language: "zh") == "ok-1 ok-2")
    #expect(state.value.decodedChunks == [expectedSeg1, tail])

    await runtime.releaseAndWait()
  }

  @Test("Hard maxChunkBytes split partial-commit failure recovers all bytes on retry and finalize")
  func hardSplitPartialFailureRecoversExactBytes() async throws {
    let dir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    var continuous = Data(capacity: 16_000 * 30 * 2)
    for sec in 0..<30 {
      continuous.append(makePCM16(sampleCount: 16_000, amplitude: Int16(2_000 + sec * 100)))
    }
    let expectedRanges = SenseVoiceChunker.splitForBatchDecode(continuous)
    #expect(expectedRanges.count >= 3)

    let state = LockedBox<(attempts: Int, decodedChunks: [Data])>((0, []))
    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: dir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang) { pcm, cancellation in
          try cancellation.check()
          let committedIndex = state.withLock { box -> Int? in
            box.attempts += 1
            if box.attempts == 2 { return nil }
            box.decodedChunks.append(pcm)
            return box.decodedChunks.count
          }
          guard let committedIndex else { throw TransientDecodeError() }
          return "hard-\(committedIndex)"
        }
      }
    )

    let sessionID = UUID()
    do {
      _ = try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: continuous, isFinal: false, language: "zh")
      Issue.record("Second hard-split chunk should have failed transiently")
    } catch is TransientDecodeError {}
    #expect(state.value.decodedChunks.count == 1)

    _ = try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: Data(), isFinal: false, language: "zh")
    let finalOut = try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: Data(), isFinal: true, language: "zh")

    let decodedChunks = state.value.decodedChunks
    #expect(decodedChunks.reduce(into: Data()) { $0.append($1) } == continuous)
    #expect(decodedChunks.count == expectedRanges.count)
    #expect(finalOut == (1...expectedRanges.count).map { "hard-\($0)" }.joined(separator: " "))

    await runtime.releaseAndWait()
  }

  #if canImport(CoreML)
  @Test("Switching stream language invalidates stale speculative preview on both non-final and final turns")
  func languageSwitchClearsSpeculativePreview() async throws {
    guard supportsCoreMLTests else { return }
    let dir = try makeDummyCoreMLDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let decodeCalls = LockedBox<[(lang: String, bytes: Int)]>([])
    let runtime = SenseVoiceRuntime(
      bundleCoreMLDirectory: dir,
      idleTimeoutSeconds: 120,
      coreMLBackendFactory: {
        StubCoreMLBackend { pcm, lang, cancellation in
          try cancellation.check()
          decodeCalls.withLock { $0.append((lang, pcm.count)) }
          return "\(lang):\(pcm.count)"
        }
      }
    )

    try await runtime.ensureLoaded(language: "zh")

    let utterance = makeSpeechThenSilence(speechSamples: 16_000 * 3 / 5, silenceSamples: 16_000 / 5, amplitude: 4_000)

    // Language switch clears stale speculative preview on both non-final and final turns.
    let sessionA = UUID()
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionA, appendPCM: utterance, isFinal: false, language: "zh") == "zh:\(utterance.count)")
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionA, appendPCM: Data(), isFinal: false, language: "en") == "en:\(utterance.count)")
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionA, appendPCM: Data(), isFinal: true, language: "ja") == "ja:\(utterance.count)")

    // Equivalent normalized language tags ("zh-CN" -> "zh") reuse speculative preview without re-decoding.
    let sessionB = UUID()
    let beforeB = decodeCalls.value.count
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionB, appendPCM: utterance, isFinal: false, language: "zh-CN") == "zh:\(utterance.count)")
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionB, appendPCM: Data(), isFinal: true, language: "zh") == "zh:\(utterance.count)")
    #expect(decodeCalls.value.count == beforeB + 1)

    await runtime.releaseAndWait()
  }
  #endif
}

// MARK: - Non-Zero Data Slice StartIndex (WAV.dropFirst(44)) & PCM Energy Tests

@Suite("SenseVoice Data slice and PCM energy")
struct SenseVoiceDataSliceAndPCMTests {
  @Test("WAV.dropFirst(44) works through batch transcribe, non-overlapping auto-to-zh fallback, and streaming")
  func wavDropFirst44BatchAndStreamDecodeExactPayload() async throws {
    let dir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let batchPayload = makePCM16(sampleCount: 16_000 * 16, amplitude: 4_000)
    let batchSlice = wrapInLoudWAVHeader(batchPayload).dropFirst(44)
    #expect(batchSlice.startIndex == 44)
    #expect(batchSlice.count == batchPayload.count)

    let liveTracker = ConcurrencyTracker()
    let recorded = LockedBox<[String: [Data]]>([:])
    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: dir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang, tracker: liveTracker) { pcm, cancellation in
          try cancellation.check()
          let index = recorded.withLock { box -> Int in
            box[lang, default: []].append(pcm)
            return box[lang, default: []].count
          }
          // Empty result on audible "auto" exercises non-overlapping auto->zh fallback on the slice.
          return lang == "auto" ? "" : "\(lang)-\(index)"
        }
      }
    )

    #expect(try await runtime.transcribePCM16(batchSlice, language: "auto") == "zh-1 zh-2")
    let autoChunks = recorded.value["auto"] ?? []
    let zhChunks = recorded.value["zh"] ?? []
    #expect(autoChunks.count == 2)
    #expect(zhChunks.count == 2)
    #expect(autoChunks.reduce(into: Data()) { $0.append($1) } == batchPayload)
    #expect(zhChunks.reduce(into: Data()) { $0.append($1) } == batchPayload)
    #expect(liveTracker.maxConcurrent == 1)
    #expect(liveTracker.liveCount == 1)

    let streamSeg1 = makeSpeechThenSilence(speechSamples: 16_000 * 9 / 5, silenceSamples: 16_000 / 5, amplitude: 3_200)
    let streamTail = makePCM16(sampleCount: 16_000, amplitude: 5_200)
    let streamSlice1 = wrapInLoudWAVHeader(streamSeg1).dropFirst(44)
    let streamSlice2 = wrapInLoudWAVHeader(streamTail).dropFirst(44)
    let sessionID = UUID()
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: streamSlice1, isFinal: false, language: "en") == "en-1")
    #expect(try await runtime.transcribeChunkedStream(sessionID: sessionID, appendPCM: streamSlice2, isFinal: true, language: "en") == "en-1 en-2")
    #expect(recorded.value["en"] == [streamSeg1, streamTail])
    #expect(liveTracker.maxConcurrent == 1)

    await runtime.releaseAndWait()
    #expect(liveTracker.liveCount == 0)
  }

  @Test("Silent WAV.dropFirst(44) payload never reads the loud 44-byte WAV header")
  func silentWavDropFirst44DoesNotReadHeaderBytes() async throws {
    let dir = try makeDummyONNXDirectory()
    defer { try? FileManager.default.removeItem(at: dir) }

    let silentSlice = wrapInLoudWAVHeader(Data(count: 16_000 * 2 * 2)).dropFirst(44)
    #expect(silentSlice.startIndex == 44)
    #expect(SenseVoiceChunker.rmsEnergy(of: silentSlice, range: 0..<silentSlice.count) == 0)
    #expect(!SenseVoiceChunker.hasSignal(in: silentSlice))
    #expect(SenseVoiceChunker.hasTrailingSilence(in: silentSlice))
    #expect(!SenseVoiceRuntime.shouldRetryAutoWithChineseFallback(transcript: "", pcmData: silentSlice))
    #expect(SenseVoiceChunker.slice(silentSlice, in: 0..<64) == Data(count: 64))

    let decodeCount = LockedBox(0)
    let runtime = SenseVoiceRuntime(
      bundleModelDirectory: dir,
      idleTimeoutSeconds: 120,
      onnxBackendFactory: { lang in
        StubONNXBackend(language: lang) { _, _ in
          decodeCount.next()
          return "should-not-decode-silence"
        }
      }
    )

    #expect(try await runtime.transcribePCM16(silentSlice, language: "zh") == "")
    #expect(decodeCount.value == 0)

    await runtime.releaseAndWait()
  }

  @Test("Unaligned odd-startIndex Data slice matches aligned PCM energy, splitting, slicing, and preprocessing")
  func oddStartIndexSliceMatchesAlignedPCM() {
    var payload = makeSpeechThenSilence(speechSamples: 16_000 * 2, silenceSamples: 16_000 / 2, amplitude: 3_456)
    payload.append(makePCM16(sampleCount: 16_000, amplitude: -2_345))

    var padded = Data(repeating: 0x7F, count: 45)
    padded.append(payload)
    let oddSlice = padded.dropFirst(45)
    #expect(oddSlice.startIndex == 45)
    #expect(oddSlice.count == payload.count)

    #expect(
      SenseVoiceChunker.rmsEnergy(of: oddSlice, range: 0..<oddSlice.count)
        == SenseVoiceChunker.rmsEnergy(of: payload, range: 0..<payload.count)
    )
    #expect(SenseVoiceChunker.hasSignal(in: oddSlice) == SenseVoiceChunker.hasSignal(in: payload))
    #expect(SenseVoiceChunker.hasTrailingSilence(in: oddSlice) == SenseVoiceChunker.hasTrailingSilence(in: payload))

    let sliceRanges = SenseVoiceChunker.splitForBatchDecode(oddSlice)
    #expect(sliceRanges == SenseVoiceChunker.splitForBatchDecode(payload))
    for range in sliceRanges {
      #expect(SenseVoiceChunker.slice(oddSlice, in: range) == SenseVoiceChunker.slice(payload, in: range))
    }

    #expect(SenseVoiceRuntime.preprocessPCM16ToFloatSamples(oddSlice) == SenseVoiceRuntime.preprocessPCM16ToFloatSamples(payload))
  }

  @Test("rmsEnergy and hasSignal handle extremes, boundaries, unaligned offsets, and full 30-minute multi-block PCM")
  func rmsEnergyAndHasSignalBoundaryAndMultiBlockValues() {
    // Empty, 1-byte, and non-positive trailing frame counts.
    #expect(SenseVoiceChunker.rmsEnergy(of: Data(), range: 0..<0) == 0)
    #expect(SenseVoiceChunker.rmsEnergy(of: Data([0x7F]), range: 0..<1) == 0)
    #expect(!SenseVoiceChunker.hasSignal(in: Data()))
    #expect(!SenseVoiceChunker.hasSignal(in: Data([0x7F])))
    #expect(!SenseVoiceChunker.hasTrailingSilence(in: Data(count: 6_400), frames: 0))
    #expect(!SenseVoiceChunker.hasTrailingSilence(in: Data(count: 6_400), frames: -1))

    // Int16.min (-32768) squares without signed overflow; Int16.max (32767) stays exact.
    let minPCM = makePCM16(sampleCount: 1_600, amplitude: Int16.min)
    #expect(SenseVoiceChunker.rmsEnergy(of: minPCM, range: 0..<minPCM.count) == 1.0)
    #expect(SenseVoiceChunker.hasSignal(in: minPCM))
    let maxPCM = makePCM16(sampleCount: 1_600, amplitude: Int16.max)
    #expect(abs(SenseVoiceChunker.rmsEnergy(of: maxPCM, range: 0..<maxPCM.count) - Float(32_767.0 / 32_768.0)) < 1e-6)

    // Clamped out-of-bounds range, trailing odd byte, and unaligned offset.
    var oddLength = makePCM16(sampleCount: 100, amplitude: 4_000)
    oddLength.append(0x7F)
    #expect(abs(SenseVoiceChunker.rmsEnergy(of: oddLength, range: (-10)..<(oddLength.count + 50)) - Float(4_000.0 / 32_768.0)) < 1e-6)
    #expect(SenseVoiceChunker.rmsEnergy(of: oddLength, range: oddLength.count..<(oddLength.count + 10)) == 0)
    var unaligned = Data([0x55])
    unaligned.append(makePCM16(sampleCount: 64, amplitude: 8_192))
    #expect(abs(SenseVoiceChunker.rmsEnergy(of: unaligned, range: 1..<(1 + 128)) - Float(8_192.0 / 32_768.0)) < 1e-6)

    // Silence threshold boundaries.
    #expect(!SenseVoiceChunker.hasSignal(in: makePCM16(sampleCount: 1_600, amplitude: 8)))
    #expect(SenseVoiceChunker.hasSignal(in: makePCM16(sampleCount: 320, amplitude: 90)))

    // 30-minute maxAudioBytes buffer exercises multi-block accumulation without overflow.
    // Byte pattern 0x80 repeated => every little-endian Int16 sample is -32,640.
    let thirtyMinLoud = Data(repeating: 0x80, count: SenseVoiceRuntime.maxAudioBytes)
    #expect(abs(SenseVoiceChunker.rmsEnergy(of: thirtyMinLoud, range: 0..<thirtyMinLoud.count) - Float(32_640.0 / 32_768.0)) < 1e-5)
    #expect(SenseVoiceChunker.hasSignal(in: thirtyMinLoud))
  }
}

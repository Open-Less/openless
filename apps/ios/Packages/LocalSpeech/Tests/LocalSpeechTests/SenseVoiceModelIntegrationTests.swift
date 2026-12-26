#if os(macOS)
import Foundation
import Testing

@testable import LocalSpeech
#if canImport(SherpaOnnxC)
import SherpaOnnxC
#endif

#if canImport(CoreML)

/// Opt in with the verified model and synthetic speech produced by
/// scripts/test-local-speech.sh. This test never accesses a microphone.
@Test(
  "Real SenseVoice Core ML decodes long speech, releases and reloads",
  .enabled(if: ProcessInfo.processInfo.environment["OPENLESS_SPEECH_FIXTURE"] != nil)
)
func senseVoiceModelIntegration() async throws {
  let path = try #require(ProcessInfo.processInfo.environment["OPENLESS_SPEECH_FIXTURE"])
  let directory = URL(fileURLWithPath: path)
  let runtime = SenseVoiceRuntime(
    bundleCoreMLDirectory: directory.appendingPathComponent("SenseVoiceCoreML"),
    idleTimeoutSeconds: 5
  )
  let english = try Data(contentsOf: directory.appendingPathComponent("english.pcm"))
  let chinese = try Data(contentsOf: directory.appendingPathComponent("chinese.pcm"))
  try #require(!english.isEmpty && !chinese.isEmpty)
  try #require(await runtime.isCoreMLANEAvailable)
  var phrase = english
  phrase.append(Data(repeating: 0, count: 16_000))
  var long = Data()
  while long.count < SenseVoiceChunker.bytesPerSecond * 30 { long.append(phrase) }
  let transcript = try await runtime.transcribePCM16(long, language: "en")
  let expected = Array(
    repeating: "Please review this code before saving the file.",
    count: long.count / phrase.count
  ).joined(separator: " ")
  #expect(transcript == expected)
  // A stalled producer can deliver the full backlog in a single callback.
  let queued = UUID()
  let preview = try await runtime.transcribeChunkedStream(
    sessionID: queued, appendPCM: long, isFinal: false, language: "en"
  )
  let completed = try await runtime.transcribeChunkedStream(
    sessionID: queued, appendPCM: Data(), isFinal: true, language: "en"
  )
  #expect(preview == expected)
  #expect(completed == expected)
  await runtime.releaseNow()
  #expect(await !runtime.isLoaded)

  let session = UUID()
  var utterance = chinese
  utterance.append(Data(repeating: 0, count: SenseVoiceChunker.bytesPerSecond / 2))
  try await runtime.ensureLoaded(language: "zh")
  let intermediate = try await runtime.transcribeChunkedStream(
    sessionID: session, appendPCM: utterance, isFinal: false, language: "zh"
  )
  let final = try await runtime.transcribeChunkedStream(
    sessionID: session, appendPCM: Data(), isFinal: true, language: "zh"
  )
  let normalized = final.replacing("代碼", with: "代码")
  #expect(normalized.components(separatedBy: "代码").count == 2)
  #expect(normalized.contains("保存"))
  #expect(!intermediate.isEmpty)
  #expect(final.hasPrefix(intermediate))
  #expect(await runtime.isLoaded)
  try await Task.sleep(for: .seconds(6))
  #expect(await !runtime.isLoaded)
  let next = try await runtime.transcribePCM16(english, language: "en")
  #expect(next.lowercased().contains("code"))
  await runtime.releaseNow()
  #expect(await !runtime.isLoaded)
}
#endif

#if canImport(SherpaOnnxC)
@Test(
  "Real SenseVoice ONNX switches languages, decodes 30s stream, releases and reloads",
  .enabled(if: ProcessInfo.processInfo.environment["OPENLESS_SPEECH_REQUIRE_ONNX"] == "1")
)
func senseVoiceModelIntegrationONNX() async throws {
  let path = try #require(ProcessInfo.processInfo.environment["OPENLESS_SPEECH_FIXTURE"])
  let directory = URL(fileURLWithPath: path)
  let runtime = SenseVoiceRuntime(
    bundleModelDirectory: directory.appendingPathComponent("SenseVoiceONNX"),
    idleTimeoutSeconds: 5
  )
  try #require(await runtime.isModelAvailable)
  try #require(await !runtime.isCoreMLANEAvailable)
  let english = try Data(contentsOf: directory.appendingPathComponent("english.pcm"))
  let chinese = try Data(contentsOf: directory.appendingPathComponent("chinese.pcm"))
  try #require(!english.isEmpty && !chinese.isEmpty)

  let first = try await runtime.transcribePCM16(english, language: "en")
  #expect(first.lowercased().contains("code"))
  let second = try await runtime.transcribePCM16(chinese, language: "zh")
  #expect(second.contains("代码") || second.contains("代碼"))

  let silenceBytes = max(16_000, SenseVoiceChunker.bytesPerSecond * 3 - english.count)
  let alignedSilence = silenceBytes + (silenceBytes % 2)
  var phrase = english
  phrase.append(Data(repeating: 0, count: alignedSilence))
  let repetitions = 10
  let stream = UUID()
  var preview = ""
  for _ in 0..<repetitions {
    preview = try await runtime.transcribeChunkedStream(
      sessionID: stream, appendPCM: phrase, isFinal: false, language: "en"
    )
  }
  let result = try await runtime.transcribeChunkedStream(
    sessionID: stream, appendPCM: Data(), isFinal: true, language: "en"
  )
  #expect(repetitions * phrase.count >= SenseVoiceChunker.bytesPerSecond * 30)
  #expect(!preview.isEmpty)
  #expect(result.hasPrefix(preview))
  let codeCount = result.lowercased().components(separatedBy: "code").count - 1
  #expect(codeCount == repetitions)

  await runtime.releaseAndWait()
  #expect(await !runtime.isLoaded)
  let next = try await runtime.transcribePCM16(chinese, language: "auto")
  #expect(next.contains("代码") || next.contains("代碼"))
  await runtime.releaseAndWait()
  #expect(await !runtime.isLoaded)
}
#else
@Test(
  "Real SenseVoice ONNX requires SherpaOnnxC when enabled",
  .enabled(if: ProcessInfo.processInfo.environment["OPENLESS_SPEECH_REQUIRE_ONNX"] == "1")
)
func senseVoiceModelIntegrationONNX() throws {
  Issue.record("The ONNX integration test requires the SherpaOnnxC module")
}
#endif
#endif

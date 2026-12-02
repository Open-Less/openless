import AVFoundation
import Foundation
import OpenLessShared
import Speech

/// In-keyboard speech recognizer consuming 16 kHz mono Int16 PCM chunks from Mode B
/// (`WebViewAudioCapture`) with zero main-app jump.
@MainActor
protocol KeyboardAudioRecognizer: AnyObject {
  func start(
    localeIdentifier: String,
    onPartial: @escaping @MainActor (String) -> Void,
    onFailure: @escaping @MainActor (String) -> Void
  ) async throws
  func appendPCM(_ data: Data)
  func finish() async throws -> String
  func cancel() async
}

enum KeyboardSpeechError: Error, LocalizedError {
  case permissionDenied
  case unavailable
  case cancelled
  case recognition(String)

  var errorDescription: String? {
    switch self {
    case .permissionDenied: "请先在 OpenLess 中授予语音识别权限。"
    case .unavailable: "系统语音识别暂不可用，请稍后重试。"
    case .cancelled: "录音已取消。"
    case .recognition(let message): message
    }
  }
}

@MainActor
enum KeyboardSpeechRecognizerFactory {
  static func make() -> any KeyboardAudioRecognizer {
    if #available(iOS 26.0, *) {
      return ModernKeyboardSpeechRecognizer()
    }
    return LegacyKeyboardSpeechRecognizer()
  }
}

/// iOS 16–25 keyboard recognizer using `SFSpeechAudioBufferRecognitionRequest`.
@MainActor
final class LegacyKeyboardSpeechRecognizer: KeyboardAudioRecognizer {
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private var pcmFormat = AVAudioFormat(
    commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true
  )
  private var latestTranscript = ""
  private var lastError: String?
  private var finalReceived = false
  private var finishing = false
  private var failureReported = false
  private var completion: CheckedContinuation<Void, Error>?
  private var deadlineTask: Task<Void, Never>?
  private var active = false

  func start(
    localeIdentifier: String,
    onPartial: @escaping @MainActor (String) -> Void,
    onFailure: @escaping @MainActor (String) -> Void
  ) async throws {
    await cancel()

    let status = SFSpeechRecognizer.authorizationStatus()
    if status != .authorized {
      throw KeyboardSpeechError.permissionDenied
    }

    let resolvedLocale = Locale(identifier: localeIdentifier)
    guard let recognizer = SFSpeechRecognizer(locale: resolvedLocale)
      ?? SFSpeechRecognizer(locale: Locale(identifier: SpeechRecognitionDefaults.appleLocale)),
      recognizer.isAvailable
    else {
      throw KeyboardSpeechError.unavailable
    }

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    request.taskHint = .dictation
    if recognizer.supportsOnDeviceRecognition {
      request.requiresOnDeviceRecognition = true
    }

    self.recognizer = recognizer
    self.request = request
    latestTranscript = ""
    lastError = nil
    finalReceived = false
    finishing = false
    failureReported = false
    active = true

    task = recognizer.recognitionTask(with: request) { @Sendable [weak self] result, error in
      let text = result?.bestTranscription.formattedString
      let isFinal = result?.isFinal == true
      let errorText = error?.localizedDescription
      Task { @MainActor [weak self] in
        guard let self, self.active else { return }
        if let text, !text.isEmpty {
          self.latestTranscript = text
          onPartial(text)
        }
        if isFinal {
          self.finalReceived = true
          self.resolveWaiter()
        } else if let errorText {
          // If we already captured partial text and the user is finishing, prefer the transcript.
          if self.finishing && !self.latestTranscript.isEmpty {
            self.finalReceived = true
            self.resolveWaiter()
            return
          }
          self.lastError = errorText
          self.resolveWaiter(error: KeyboardSpeechError.recognition(errorText))
          if !self.finishing && !self.failureReported {
            self.failureReported = true
            onFailure(errorText)
          }
        }
      }
    }
  }

  func appendPCM(_ data: Data) {
    guard active, !finishing, !finalReceived, let request, let format = pcmFormat,
      !data.isEmpty, data.count % 2 == 0
    else { return }
    let frameCount = AVAudioFrameCount(data.count / 2)
    guard let buffer = AVAudioPCMBuffer(pcmFormat: format, frameCapacity: frameCount),
      let destination = buffer.int16ChannelData?[0]
    else { return }
    buffer.frameLength = frameCount
    data.copyBytes(to: UnsafeMutableRawBufferPointer(start: destination, count: data.count))
    request.append(buffer)
  }

  func finish() async throws -> String {
    guard active else { throw KeyboardSpeechError.cancelled }
    if let lastError, latestTranscript.isEmpty {
      await cancel()
      throw KeyboardSpeechError.recognition(lastError)
    }
    finishing = true
    request?.endAudio()

    if !finalReceived {
      do {
        try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<Void, Error>) in
          completion = continuation
          deadlineTask = Task { @MainActor [weak self] in
            do { try await Task.sleep(for: .seconds(6)) } catch { return }
            guard let self, self.active else { return }
            self.resolveWaiter()
          }
        }
      } catch {
        if latestTranscript.isEmpty {
          await cancel()
          throw error
        }
      }
    }

    let text = latestTranscript.trimmingCharacters(in: .whitespacesAndNewlines)
    await cancel()
    return text
  }

  func cancel() async {
    active = false
    finishing = false
    failureReported = false
    finalReceived = false
    resolveWaiter(error: KeyboardSpeechError.cancelled)
    task?.cancel()
    task = nil
    request = nil
    recognizer = nil
    latestTranscript = ""
    lastError = nil
  }

  private func resolveWaiter(error: Error? = nil) {
    deadlineTask?.cancel()
    deadlineTask = nil
    let waiter = completion
    completion = nil
    if let error { waiter?.resume(throwing: error) } else { waiter?.resume() }
  }
}

/// iOS 26+ keyboard recognizer using `SpeechAnalyzer` + `SpeechTranscriber`, with automatic
/// fallback to `LegacyKeyboardSpeechRecognizer` if modern assets are not yet installed.
@available(iOS 26.0, *)
@MainActor
final class ModernKeyboardSpeechRecognizer: KeyboardAudioRecognizer {
  private var legacyFallback: LegacyKeyboardSpeechRecognizer?
  private var analyzer: SpeechAnalyzer?
  private var inputContinuation: AsyncStream<AnalyzerInput>.Continuation?
  private var resultsTask: Task<Void, Never>?
  private var analyzerTask: Task<Void, Error>?
  private var targetFormat: AVAudioFormat?
  private var pcmFormat = AVAudioFormat(
    commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true
  )
  private var converter: AVAudioConverter?
  private var accumulator = TranscriptAccumulator()
  private var active = false
  private var finishing = false
  private var failureReported = false

  func start(
    localeIdentifier: String,
    onPartial: @escaping @MainActor (String) -> Void,
    onFailure: @escaping @MainActor (String) -> Void
  ) async throws {
    await cancel()
    let desired = Locale(identifier: localeIdentifier)
    let matchedDesired = await SpeechTranscriber.supportedLocale(equivalentTo: desired)
    let fallbackLocale: Locale?
    if let matchedDesired {
      fallbackLocale = matchedDesired
    } else {
      fallbackLocale = await SpeechTranscriber.supportedLocale(
        equivalentTo: Locale(identifier: SpeechRecognitionDefaults.appleLocale)
      )
    }
    guard let supported = fallbackLocale else {
      try await startLegacy(localeIdentifier: localeIdentifier, onPartial: onPartial, onFailure: onFailure)
      return
    }

    let installed = await SpeechTranscriber.installedLocales
    guard installed.contains(where: { $0.identifier(.bcp47) == supported.identifier(.bcp47) }) else {
      try await startLegacy(localeIdentifier: localeIdentifier, onPartial: onPartial, onFailure: onFailure)
      return
    }

    let transcriber = SpeechTranscriber(
      locale: supported,
      transcriptionOptions: [],
      reportingOptions: [.volatileResults],
      attributeOptions: [.audioTimeRange]
    )
    guard let bestFormat = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [transcriber]) else {
      try await startLegacy(localeIdentifier: localeIdentifier, onPartial: onPartial, onFailure: onFailure)
      return
    }

    targetFormat = bestFormat
    if let pcmFormat {
      converter = AVAudioConverter(from: pcmFormat, to: bestFormat)
    }
    accumulator = TranscriptAccumulator()
    active = true
    finishing = false
    failureReported = false

    var capturedContinuation: AsyncStream<AnalyzerInput>.Continuation?
    let stream = AsyncStream<AnalyzerInput>(bufferingPolicy: .bufferingNewest(32)) { continuation in
      capturedContinuation = continuation
    }
    inputContinuation = capturedContinuation

    let analyzer = SpeechAnalyzer(modules: [transcriber])
    try await analyzer.prepareToAnalyze(in: bestFormat)
    self.analyzer = analyzer

    resultsTask = Task { @MainActor [weak self] in
      do {
        for try await result in transcriber.results {
          guard let self, self.active else { return }
          let range = result.range
          let start = CMTimeGetSeconds(range.start)
          let duration = CMTimeGetSeconds(range.duration)
          let end = start + max(0, duration)
          self.accumulator.apply(
            TranscriptAccumulator.Segment(
              start: start.isFinite ? start : 0,
              end: end.isFinite ? end : 0,
              text: String(result.text.characters),
              final: result.isFinal
            )
          )
          let current = self.accumulator.text
          if !current.isEmpty { onPartial(current) }
        }
      } catch {
        guard let self, self.active, !self.finishing, !self.failureReported else { return }
        self.failureReported = true
        onFailure(error.localizedDescription)
      }
    }

    analyzerTask = Task { [weak self] in
      do {
        try await analyzer.start(inputSequence: stream)
      } catch {
        await MainActor.run { [weak self] in
          guard let self, self.active, !self.finishing, !self.failureReported else { return }
          self.failureReported = true
          onFailure(error.localizedDescription)
        }
        throw error
      }
    }
  }

  private func startLegacy(
    localeIdentifier: String,
    onPartial: @escaping @MainActor (String) -> Void,
    onFailure: @escaping @MainActor (String) -> Void
  ) async throws {
    let fallback = LegacyKeyboardSpeechRecognizer()
    legacyFallback = fallback
    try await fallback.start(localeIdentifier: localeIdentifier, onPartial: onPartial, onFailure: onFailure)
  }

  func appendPCM(_ data: Data) {
    if let legacyFallback {
      legacyFallback.appendPCM(data)
      return
    }
    guard active, let continuation = inputContinuation, let pcmFormat, let targetFormat,
      !data.isEmpty, data.count % 2 == 0
    else { return }
    let frames = AVAudioFrameCount(data.count / 2)
    guard let inputBuffer = AVAudioPCMBuffer(pcmFormat: pcmFormat, frameCapacity: frames),
      let dest = inputBuffer.int16ChannelData?[0]
    else { return }
    inputBuffer.frameLength = frames
    data.copyBytes(to: UnsafeMutableRawBufferPointer(start: dest, count: data.count))

    if pcmFormat == targetFormat {
      continuation.yield(AnalyzerInput(buffer: inputBuffer))
      return
    }
    guard let converter else { return }
    let ratio = targetFormat.sampleRate / pcmFormat.sampleRate
    let outCapacity = AVAudioFrameCount(ceil(Double(frames) * ratio) + 32)
    guard let outBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: outCapacity) else { return }
    var provided = false
    var error: NSError?
    let status = converter.convert(to: outBuffer, error: &error) { _, flag in
      if provided {
        flag.pointee = .noDataNow
        return nil
      }
      provided = true
      flag.pointee = .haveData
      return inputBuffer
    }
    if error == nil, status != .error, outBuffer.frameLength > 0 {
      continuation.yield(AnalyzerInput(buffer: outBuffer))
    }
  }

  func finish() async throws -> String {
    if let legacyFallback {
      let text = try await legacyFallback.finish()
      self.legacyFallback = nil
      return text
    }
    guard active else { throw KeyboardSpeechError.cancelled }
    finishing = true
    if let converter, let targetFormat, let continuation = inputContinuation {
      let outCapacity = AVAudioFrameCount(max(512, Int(targetFormat.sampleRate * 0.1)))
      if let outBuffer = AVAudioPCMBuffer(pcmFormat: targetFormat, frameCapacity: outCapacity) {
        var error: NSError?
        let status = converter.convert(to: outBuffer, error: &error) { _, flag in
          flag.pointee = .endOfStream
          return nil
        }
        if error == nil, status != .error, outBuffer.frameLength > 0 {
          continuation.yield(AnalyzerInput(buffer: outBuffer))
        }
      }
    }
    inputContinuation?.finish()
    inputContinuation = nil
    var finishError: Error?
    do {
      try await analyzer?.finalizeAndFinishThroughEndOfInput()
    } catch {
      finishError = error
    }
    do {
      _ = try await analyzerTask?.value
    } catch {
      if finishError == nil { finishError = error }
    }
    await resultsTask?.value
    let text = accumulator.text.trimmingCharacters(in: .whitespacesAndNewlines)
    await cancel()
    if text.isEmpty, let finishError {
      throw KeyboardSpeechError.recognition(finishError.localizedDescription)
    }
    return text
  }

  func cancel() async {
    if let legacyFallback {
      await legacyFallback.cancel()
      self.legacyFallback = nil
    }
    active = false
    finishing = false
    failureReported = false
    inputContinuation?.finish()
    inputContinuation = nil
    resultsTask?.cancel()
    resultsTask = nil
    analyzerTask?.cancel()
    analyzerTask = nil
    if let analyzer {
      await analyzer.cancelAndFinishNow()
    }
    analyzer = nil
    converter = nil
    targetFormat = nil
    accumulator = TranscriptAccumulator()
  }
}

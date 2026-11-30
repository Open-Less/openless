// Legacy SFSpeechRecognizer fallback adapted from stephancill/ios-keyboard-dictation (MIT License).
import AVFoundation
import Foundation
import OpenLessShared
import Speech

@MainActor protocol KeyboardPCMRecognizer: AnyObject {
  var onPartial: ((String) -> Void)? { get set }
  var onFailure: ((String) -> Void)? { get set }
  func start(language: KeyboardLanguage) async throws
  func consume(_ pcm: Data) throws
  func finish() async throws -> String
  func cancel() async
}

nonisolated enum KeyboardPCMError: Error, LocalizedError, Equatable, Sendable {
  case unavailable, invalidAudio, overflow, relayWrite

  var errorDescription: String? {
    switch self {
    case .unavailable: "On-device speech resources are unavailable"
    case .invalidAudio: "Invalid PCM audio format"
    case .overflow: "Audio processing buffer is full"
    case .relayWrite: "Unable to finish the audio relay"
    }
  }
}

@available(iOS 26.0, *)
@MainActor final class KeyboardModernSpeechRecognizer: KeyboardPCMRecognizer {
  var onPartial: ((String) -> Void)?
  var onFailure: ((String) -> Void)?
  private var session: UUID?
  private var analyzer: SpeechAnalyzer?
  private var input: AsyncStream<AnalyzerInput>.Continuation?
  private var analysisTask: Task<Void, Error>?
  private var resultsTask: Task<Void, Error>?
  private var converter: AVAudioConverter?
  private var transcript = TranscriptAccumulator()

  private static func installedModule(localeIdentifier: String) async -> (any SpeechModule)? {
    let requested = Locale(identifier: localeIdentifier)
    if SpeechTranscriber.isAvailable,
      let locale = await SpeechTranscriber.supportedLocale(equivalentTo: requested) {
      let module = SpeechTranscriber(locale: locale, preset: .timeIndexedProgressiveTranscription)
      if await AssetInventory.status(forModules: [module]) == .installed { return module }
    }
    if let locale = await DictationTranscriber.supportedLocale(equivalentTo: requested) {
      let module = DictationTranscriber(locale: locale, preset: .progressiveLongDictation)
      if await AssetInventory.status(forModules: [module]) == .installed { return module }
    }
    return nil
  }

  static func checkAvailability(localeIdentifier: String) async -> Bool {
    await installedModule(localeIdentifier: localeIdentifier) != nil
  }

  func start(language: KeyboardLanguage) async throws {
    guard session == nil else { throw ContractError.invalidTransition }
    let id = UUID()
    session = id
    do {
      guard let module = await Self.installedModule(localeIdentifier: language.locale),
        let format = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module]),
        let source = AVAudioFormat(commonFormat: .pcmFormatInt16, sampleRate: 16_000, channels: 1, interleaved: true),
        let converter = AVAudioConverter(from: source, to: format) else { throw KeyboardPCMError.unavailable }
      try Task.checkCancellation()
      guard session == id else { throw CancellationError() }
      let analyzer = SpeechAnalyzer(modules: [module])
      try await analyzer.prepareToAnalyze(in: format)
      guard session == id, !Task.isCancelled else {
        await analyzer.cancelAndFinishNow()
        throw CancellationError()
      }
      self.analyzer = analyzer
      self.converter = converter
      transcript = TranscriptAccumulator()
      let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream(bufferingPolicy: .bufferingOldest(32))
      input = continuation
      resultsTask = Task { [weak self] in
        do {
          if let transcriber = module as? SpeechTranscriber {
            for try await result in transcriber.results {
              guard self?.session == id, !Task.isCancelled else { return }
              self?.apply(text: String(result.text.characters), range: result.range, final: result.isFinal)
            }
          } else if let transcriber = module as? DictationTranscriber {
            for try await result in transcriber.results {
              guard self?.session == id, !Task.isCancelled else { return }
              self?.apply(text: String(result.text.characters), range: result.range, final: result.isFinal)
            }
          }
        } catch {
          self?.report(error, for: id)
          throw error
        }
      }
      analysisTask = Task { [weak self] in
        do { try await analyzer.start(inputSequence: stream) }
        catch { self?.report(error, for: id); throw error }
      }
    } catch {
      if session == id { await cancel() }
      throw error
    }
  }

  private func apply(text: String, range: CMTimeRange, final: Bool) {
    transcript.apply(.init(start: range.start.seconds, end: CMTimeRangeGetEnd(range).seconds, text: text, final: final))
    onPartial?(transcript.text)
  }

  private func report(_ error: Error, for id: UUID) {
    if session == id, !Task.isCancelled { onFailure?(error.localizedDescription) }
  }

  func consume(_ pcm: Data) throws {
    guard let converter, let input else { throw CancellationError() }
    guard !pcm.isEmpty, pcm.count.isMultiple(of: 2), pcm.count <= ExternalAudioBridge.maxChunkBytes,
      let source = AVAudioPCMBuffer(pcmFormat: converter.inputFormat, frameCapacity: AVAudioFrameCount(pcm.count / 2)),
      let pointer = source.int16ChannelData?[0] else { throw KeyboardPCMError.invalidAudio }
    source.frameLength = source.frameCapacity
    pcm.copyBytes(to: UnsafeMutableRawBufferPointer(start: pointer, count: pcm.count))
    let frames = AVAudioFrameCount(ceil(Double(source.frameLength) * converter.outputFormat.sampleRate / 16_000) + 32)
    guard let output = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: frames) else {
      throw KeyboardPCMError.invalidAudio
    }
    var supplied = false
    var error: NSError?
    let status = converter.convert(to: output, error: &error) { _, flag in
      if supplied { flag.pointee = .noDataNow; return nil }
      supplied = true
      flag.pointee = .haveData
      return source
    }
    if let error { throw error }
    guard status != .error else { throw KeyboardPCMError.invalidAudio }
    try Self.yield(output, into: input)
  }

  private static func yield(_ buffer: AVAudioPCMBuffer, into input: AsyncStream<AnalyzerInput>.Continuation) throws {
    guard buffer.frameLength > 0 else { return }
    switch input.yield(AnalyzerInput(buffer: buffer)) {
    case .enqueued: break
    case .dropped: throw KeyboardPCMError.overflow
    case .terminated: throw CancellationError()
    @unknown default: throw KeyboardPCMError.unavailable
    }
  }

  func finish() async throws -> String {
    guard let id = session, let analyzer, let converter, let input else { throw CancellationError() }
    for _ in 0..<8 {
      guard let output = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: 2048) else {
        throw KeyboardPCMError.invalidAudio
      }
      var error: NSError?
      let status = converter.convert(to: output, error: &error) { _, flag in
        flag.pointee = .endOfStream
        return nil
      }
      if let error { throw error }
      guard status != .error else { throw KeyboardPCMError.invalidAudio }
      try Self.yield(output, into: input)
      if status == .endOfStream || output.frameLength == 0 { break }
    }
    input.finish()
    self.input = nil
    try await analysisTask?.value
    try await analyzer.finalizeAndFinishThroughEndOfInput()
    try await resultsTask?.value
    guard session == id, !Task.isCancelled else { throw CancellationError() }
    let text = transcript.text
    clear()
    return text
  }

  func cancel() async {
    let analyzer = self.analyzer
    input?.finish()
    analysisTask?.cancel()
    resultsTask?.cancel()
    clear()
    await analyzer?.cancelAndFinishNow()
  }

  private func clear() {
    session = nil
    analyzer = nil
    input = nil
    converter = nil
    analysisTask = nil
    resultsTask = nil
    transcript = TranscriptAccumulator()
  }
}

/// Fallback on-device SFSpeechRecognizer pipeline modeled on stephancill/ios-keyboard-dictation.
/// Used when iOS 26 SpeechAnalyzer modules are not downloaded on the device.
@MainActor final class KeyboardBufferSpeechRecognizer: KeyboardPCMRecognizer {
  var onPartial: ((String) -> Void)?
  var onFailure: ((String) -> Void)?

  private var session: UUID?
  private var recognizer: SFSpeechRecognizer?
  private var request: SFSpeechAudioBufferRecognitionRequest?
  private var task: SFSpeechRecognitionTask?
  private let audioFormat = AVAudioFormat(
    commonFormat: .pcmFormatInt16,
    sampleRate: KeyboardWebViewAudioCapture.sampleRate,
    channels: 1,
    interleaved: true
  )!
  private var latestTranscript = ""
  private var finished = false
  private var finishingContinuation: CheckedContinuation<String, Error>?

  static func isAvailable(localeIdentifier: String) -> Bool {
    guard SFSpeechRecognizer.authorizationStatus() == .authorized else { return false }
    guard let recognizer = SFSpeechRecognizer(locale: Locale(identifier: localeIdentifier)) else { return false }
    return recognizer.isAvailable && recognizer.supportsOnDeviceRecognition
  }

  func start(language: KeyboardLanguage) async throws {
    guard session == nil else { throw ContractError.invalidTransition }
    guard SFSpeechRecognizer.authorizationStatus() == .authorized,
      let recognizer = SFSpeechRecognizer(locale: Locale(identifier: language.locale)),
      recognizer.isAvailable, recognizer.supportsOnDeviceRecognition else {
      throw KeyboardPCMError.unavailable
    }
    let id = UUID()
    session = id
    self.recognizer = recognizer
    latestTranscript = ""
    finished = false

    let request = SFSpeechAudioBufferRecognitionRequest()
    request.shouldReportPartialResults = true
    request.addsPunctuation = true
    request.requiresOnDeviceRecognition = true
    self.request = request

    task = recognizer.recognitionTask(with: request) { [weak self] result, error in
      let text = result?.bestTranscription.formattedString
      let isFinal = result?.isFinal ?? false
      let errorMessage = error?.localizedDescription
      Task { @MainActor [weak self] in
        self?.handleCallback(id: id, text: text, isFinal: isFinal, errorMessage: errorMessage)
      }
    }
  }

  private func handleCallback(id: UUID, text: String?, isFinal: Bool, errorMessage: String?) {
    guard session == id else { return }
    if let text {
      latestTranscript = text
      onPartial?(text)
      if isFinal {
        finished = true
        if let continuation = finishingContinuation {
          finishingContinuation = nil
          clear()
          continuation.resume(returning: text)
        }
      }
    } else if let errorMessage {
      finished = true
      if let continuation = finishingContinuation {
        finishingContinuation = nil
        let fallback = latestTranscript
        clear()
        if !fallback.isEmpty {
          continuation.resume(returning: fallback)
        } else {
          continuation.resume(throwing: NSError(domain: "KeyboardBufferSpeechRecognizer", code: -1, userInfo: [NSLocalizedDescriptionKey: errorMessage]))
        }
      } else {
        onFailure?(errorMessage)
      }
    }
  }

  func consume(_ pcm: Data) throws {
    guard let request else { throw CancellationError() }
    guard !pcm.isEmpty, pcm.count.isMultiple(of: 2), pcm.count <= ExternalAudioBridge.maxChunkBytes else {
      throw KeyboardPCMError.invalidAudio
    }
    let frames = AVAudioFrameCount(pcm.count / 2)
    guard let buffer = AVAudioPCMBuffer(pcmFormat: audioFormat, frameCapacity: frames),
      let pointer = buffer.int16ChannelData?[0] else {
      throw KeyboardPCMError.invalidAudio
    }
    buffer.frameLength = frames
    pcm.copyBytes(to: UnsafeMutableRawBufferPointer(start: pointer, count: pcm.count))
    request.append(buffer)
  }

  func finish() async throws -> String {
    guard let id = session, let request else { throw CancellationError() }
    request.endAudio()
    if finished {
      let text = latestTranscript
      clear()
      return text
    }
    return try await withCheckedThrowingContinuation { continuation in
      finishingContinuation = continuation
      Task { @MainActor [weak self] in
        try? await Task.sleep(for: .seconds(4))
        guard let self, self.session == id, let pending = self.finishingContinuation else { return }
        self.finishingContinuation = nil
        let text = self.latestTranscript
        self.clear()
        pending.resume(returning: text)
      }
    }
  }

  func cancel() async {
    let pending = finishingContinuation
    finishingContinuation = nil
    request?.endAudio()
    task?.cancel()
    clear()
    pending?.resume(throwing: CancellationError())
  }

  private func clear() {
    session = nil
    task = nil
    request = nil
    recognizer = nil
    latestTranscript = ""
    finished = false
  }
}

@MainActor final class KeyboardHostPCMRelayRecognizer: KeyboardPCMRecognizer {
  var onPartial: ((String) -> Void)?
  var onFailure: ((String) -> Void)?
  private let writer: ExternalAudioStreamWriter

  init(baseDirectory: URL, streamID: UUID) throws {
    writer = try ExternalAudioStreamWriter(baseDirectory: baseDirectory, streamID: streamID)
  }

  func start(language: KeyboardLanguage) async throws { try Task.checkCancellation() }

  func consume(_ pcm: Data) throws {
    guard try writer.writeChunk(pcm) else { throw KeyboardPCMError.overflow }
    SharedContainer.post(ExternalAudioBridge.notificationName(for: SharedContainer.identifier))
  }

  func finish() async throws -> String {
    guard writer.finish() else { throw KeyboardPCMError.relayWrite }
    SharedContainer.post(ExternalAudioBridge.notificationName(for: SharedContainer.identifier))
    return ""
  }

  func cancel() async { writer.cleanup() }
}

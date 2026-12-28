import AVFoundation
import CoreMedia
import Foundation
import OpenLessShared
import OSLog
import Speech

/// Dynamic locale candidate resolver supporting Simplified Chinese, Traditional Chinese,
/// English, Japanese, and Korean without hardcoding a single locale.
nonisolated enum SpeechLocaleResolver: Sendable {
  static func candidateLocales(
    preferred: String?,
    scriptPreference: ChineseScriptPreference = .simplified,
    systemLanguages: [String] = Locale.preferredLanguages
  ) -> [Locale] {
    var orderedIdentifiers: [String] = []

    func appendUnique(_ raw: String) {
      let canonical = normalizeIdentifier(raw)
      guard !canonical.isEmpty, !orderedIdentifiers.contains(canonical) else { return }
      orderedIdentifiers.append(canonical)
    }

    var isExplicit = false
    if let preferred {
      let trimmed = preferred.trimmingCharacters(in: .whitespacesAndNewlines)
      if !trimmed.isEmpty && trimmed.lowercased() != "auto" {
        isExplicit = true
        appendUnique(trimmed)
      }
    }

    if !isExplicit {
      // Prioritize user's Chinese output script preference (Simplified by default) over iOS
      // system Traditional Chinese locale so auto-mode recognition matches user intent.
      if scriptPreference == .simplified {
        appendUnique("zh-Hans-CN")
        for sys in systemLanguages {
          let canonical = normalizeIdentifier(sys)
          if canonical.hasPrefix("zh-Hant") { continue }
          appendUnique(canonical)
        }
      } else {
        for sys in systemLanguages {
          let canonical = normalizeIdentifier(sys)
          if canonical.hasPrefix("zh-Hant") {
            appendUnique(canonical)
          }
        }
        appendUnique("zh-Hant-TW")
        for sys in systemLanguages {
          appendUnique(sys)
        }
      }
    } else {
      for sys in systemLanguages {
        let canonical = normalizeIdentifier(sys)
        if scriptPreference == .simplified && canonical.hasPrefix("zh-Hant") { continue }
        appendUnique(canonical)
      }
    }

    let fallbacks = scriptPreference == .simplified
      ? ["zh-Hans-CN", "en-US", "zh-Hant-TW", "ja-JP", "ko-KR"]
      : ["zh-Hant-TW", "zh-Hant-HK", "zh-Hans-CN", "en-US", "ja-JP", "ko-KR"]
    for fallback in fallbacks {
      appendUnique(fallback)
    }

    return orderedIdentifiers.map { Locale(identifier: $0) }
  }

  private static func normalizeIdentifier(_ raw: String) -> String {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    let lower = trimmed.lowercased().replacingOccurrences(of: "_", with: "-")
    switch lower {
    case "", "auto":
      return ""
    case "zh", "zh-cn", "zh-hans", "zh-hans-cn":
      return "zh-Hans-CN"
    case "zh-tw", "zh-hant", "zh-hant-tw":
      return "zh-Hant-TW"
    case "zh-hk", "zh-hant-hk", "yue":
      return "zh-Hant-HK"
    case "en", "en-us":
      return "en-US"
    case "en-gb":
      return "en-GB"
    case "ja", "ja-jp":
      return "ja-JP"
    case "ko", "ko-kr":
      return "ko-KR"
    default:
      return trimmed
    }
  }
}

enum AppleSpeechAssetStatus: Equatable, Sendable {
  case installed
  case downloadable
  case downloading
  case unsupported
}

/// iOS 26+ Apple Neural Engine streaming recognizer powered by `SpeechAnalyzer` +
/// `SpeechTranscriber(preset: .timeIndexedProgressiveTranscription)` (with fallback to `DictationTranscriber`).
///
/// Key fixes over the legacy implementation:
/// - Dynamic multi-locale resolution (`zh-Hans`, `zh-Hant`, `en`, `ja`, `ko`) via `SpeechLocaleResolver`.
/// - Coalesces small PCM slices (~100 ms) into a generous `.bufferingOldest(256)` backpressure queue,
///   avoiding premature `bufferOverflow` aborts during momentary ANE scheduling spikes.
/// - Emits live volatile partial transcripts (`onPartial`) via `TranscriptAccumulator`.
/// - Exposes `AssetInventory` status inspection and one-tap asset download/installation.
@available(iOS 26, *)
final class ModernAppleSpeechService: AppleSpeechBackend {
  private static let logger = Logger(subsystem: "app.openless.ios", category: "modern-apple-speech")
  private static let coalesceMinimumBytes = 3_200 // 100 ms at 16 kHz Int16 Mono
  private static let inputQueueCapacity = 256 // ~25.6 s headroom

  private var analyzer: SpeechAnalyzer?
  private var inputContinuation: AsyncStream<AnalyzerInput>.Continuation?
  private var analysisTask: Task<Void, Error>?
  private var resultsTask: Task<Void, Error>?
  private var transcript = TranscriptAccumulator()
  private var converter: AVAudioConverter?
  private var sourceFormat: AVAudioFormat?
  private var speechFormat: AVAudioFormat?
  private var pendingPCM = Data()
  private var receivedBytes: UInt64 = 0
  private var droppedBufferCount = 0
  private var finishing = false
  private var failureReported = false
  private(set) var sessionID: String?

  // Cache locale and format only: iOS may evict speech assets between sessions.
  private static var cachedModuleSelection: (key: String, useSpeechTranscriber: Bool, localeID: String, format: AVAudioFormat)?

  private static func resolveModuleDetail(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) async throws -> (module: any SpeechModule, useSpeechTranscriber: Bool, localeID: String) {
    let candidates = SpeechLocaleResolver.candidateLocales(
      preferred: localeIdentifier,
      scriptPreference: scriptPreference
    )
    if SpeechTranscriber.isAvailable {
      for requested in candidates {
        if let supported = await SpeechTranscriber.supportedLocale(equivalentTo: requested) {
          return (
            SpeechTranscriber(locale: supported, preset: .timeIndexedProgressiveTranscription),
            true,
            supported.identifier
          )
        }
      }
    }
    for requested in candidates {
      if let supported = await DictationTranscriber.supportedLocale(equivalentTo: requested) {
        return (
          DictationTranscriber(locale: supported, preset: .progressiveLongDictation),
          false,
          supported.identifier
        )
      }
    }
    throw VoiceFailure.unsupportedLanguage
  }

  private static func resolveModule(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) async throws -> any SpeechModule {
    try await resolveModuleDetail(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    ).module
  }

  private static func resolveModuleAndFormatFast(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference,
    sourceFormat: AVAudioFormat
  ) async throws -> (module: any SpeechModule, speechFormat: AVAudioFormat) {
    let key = "\(localeIdentifier ?? "auto")|\(scriptPreference.rawValue)"
    if let cached = cachedModuleSelection, cached.key == key {
      let module: any SpeechModule = cached.useSpeechTranscriber
        ? SpeechTranscriber(locale: Locale(identifier: cached.localeID), preset: .timeIndexedProgressiveTranscription)
        : DictationTranscriber(locale: Locale(identifier: cached.localeID), preset: .progressiveLongDictation)
      if await AssetInventory.status(forModules: [module]) == .installed {
        return (module, cached.format)
      }
      cachedModuleSelection = nil
    }

    let resolved = try await resolveModuleDetail(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    )
    let module = resolved.module
    guard await AssetInventory.status(forModules: [module]) == .installed else {
      throw VoiceFailure.assetsMissing
    }
    let resolvedSpeechFormat: AVAudioFormat?
    if let natural = await SpeechAnalyzer.bestAvailableAudioFormat(
      compatibleWith: [module],
      considering: sourceFormat
    ) {
      resolvedSpeechFormat = natural
    } else {
      resolvedSpeechFormat = await SpeechAnalyzer.bestAvailableAudioFormat(compatibleWith: [module])
    }
    guard let speechFormat = resolvedSpeechFormat else {
      throw VoiceFailure.format
    }
    cachedModuleSelection = (key, resolved.useSpeechTranscriber, resolved.localeID, speechFormat)
    return (module, speechFormat)
  }

  static func assetStatus(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified
  ) async -> AppleSpeechAssetStatus {
    guard let module = try? await resolveModule(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    ) else {
      return .unsupported
    }
    switch await AssetInventory.status(forModules: [module]) {
    case .installed:
      return .installed
    case .downloading:
      return .downloading
    case .supported:
      return .downloadable
    case .unsupported:
      return .unsupported
    @unknown default:
      return .unsupported
    }
  }

  static func prepareAssets(
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified,
    allowDownload: Bool,
    onProgress: (@MainActor @Sendable (Double) -> Void)? = nil
  ) async throws {
    let module = try await resolveModule(
      localeIdentifier: localeIdentifier,
      scriptPreference: scriptPreference
    )
    let status = await AssetInventory.status(forModules: [module])
    if status == .installed {
      onProgress?(1.0)
      return
    }
    guard status != .unsupported else { throw VoiceFailure.unsupportedLanguage }
    guard allowDownload else { throw VoiceFailure.assetsMissing }

    if let request = try await AssetInventory.assetInstallationRequest(supporting: [module]) {
      let progressObserver = request.progress.observe(\.fractionCompleted, options: [.new]) { progress, _ in
        let fraction = progress.fractionCompleted
        Task { @MainActor in
          onProgress?(fraction)
        }
      }
      defer { progressObserver.invalidate() }
      try await request.downloadAndInstall()
    }
    guard await AssetInventory.status(forModules: [module]) == .installed else {
      throw VoiceFailure.assetsMissing
    }
    cachedModuleSelection = nil
    onProgress?(1.0)
  }

  func start(
    id: String,
    localeIdentifier: String?,
    scriptPreference: ChineseScriptPreference = .simplified,
    hotwords: [String] = [],
    onPartial: @escaping @MainActor @Sendable (String) -> Void,
    onFailure: @escaping @MainActor @Sendable (String) -> Void
  ) async throws {
    guard sessionID == nil else { throw ContractError.invalidTransition }
    sessionID = id
    do {
      guard let sourceFormat = AudioPCM.makeTargetFormat() else {
        throw VoiceFailure.format
      }
      let (module, speechFormat) = try await Self.resolveModuleAndFormatFast(
        localeIdentifier: localeIdentifier,
        scriptPreference: scriptPreference,
        sourceFormat: sourceFormat
      )
      guard sessionID == id, !Task.isCancelled else { throw VoiceFailure.cancelled }
      guard let converter = AVAudioConverter(from: sourceFormat, to: speechFormat) else {
        throw VoiceFailure.format
      }

      self.sourceFormat = sourceFormat
      self.speechFormat = speechFormat
      self.converter = converter

      let analyzer = SpeechAnalyzer(modules: [module])
      try await analyzer.prepareToAnalyze(in: speechFormat)
      guard sessionID == id, !Task.isCancelled else {
        await analyzer.cancelAndFinishNow()
        throw VoiceFailure.cancelled
      }

      self.analyzer = analyzer
      pendingPCM.removeAll(keepingCapacity: true)
      receivedBytes = 0
      droppedBufferCount = 0
      finishing = false
      failureReported = false
      transcript = TranscriptAccumulator()

      let (stream, continuation) = AsyncStream<AnalyzerInput>.makeStream(
        bufferingPolicy: .bufferingOldest(Self.inputQueueCapacity)
      )
      self.inputContinuation = continuation

      if let transcriber = module as? SpeechTranscriber {
        resultsTask = Task {
          do {
            for try await result in transcriber.results {
              guard self.sessionID == id, !Task.isCancelled else { return }
              self.applyResult(
                text: String(result.text.characters),
                range: result.range,
                isFinal: result.isFinal,
                onPartial: onPartial
              )
            }
          } catch {
            self.reportFailureOnce(id: id, error: error, onFailure: onFailure)
            throw error
          }
        }
      } else if let transcriber = module as? DictationTranscriber {
        resultsTask = Task {
          do {
            for try await result in transcriber.results {
              guard self.sessionID == id, !Task.isCancelled else { return }
              self.applyResult(
                text: String(result.text.characters),
                range: result.range,
                isFinal: result.isFinal,
                onPartial: onPartial
              )
            }
          } catch {
            self.reportFailureOnce(id: id, error: error, onFailure: onFailure)
            throw error
          }
        }
      }

      analysisTask = Task {
        do {
          try await analyzer.start(inputSequence: stream)
        } catch {
          self.reportFailureOnce(id: id, error: error, onFailure: onFailure)
          throw error
        }
      }
    } catch {
      if sessionID == id {
        await cancel(id: id)
      }
      throw error
    }
  }

  func consume(_ data: Data, id: String) throws {
    guard sessionID == id, !finishing else { return }
    guard !data.isEmpty else { return }
    guard data.count % 2 == 0 else { throw VoiceFailure.format }

    pendingPCM.append(data)
    receivedBytes += UInt64(data.count)

    // Coalesce tiny frames to ~100ms chunks before crossing into SpeechAnalyzer
    if pendingPCM.count >= Self.coalesceMinimumBytes {
      let batch = pendingPCM
      pendingPCM.removeAll(keepingCapacity: true)
      try yieldPCMChunk(batch)
    }
  }

  func finish(id: String) async throws -> (text: String, duration: UInt64) {
    guard sessionID == id, let analyzer else { throw VoiceFailure.cancelled }
    finishing = true

    if !pendingPCM.isEmpty {
      let remainder = pendingPCM
      pendingPCM.removeAll(keepingCapacity: false)
      try yieldPCMChunk(remainder)
    }

    if let converter, let continuation = inputContinuation {
      for _ in 0..<8 {
        guard let output = AVAudioPCMBuffer(pcmFormat: converter.outputFormat, frameCapacity: 2048) else {
          throw VoiceFailure.format
        }
        var error: NSError?
        let status = converter.convert(to: output, error: &error) { _, flag in
          flag.pointee = .endOfStream
          return nil
        }
        if let error { throw error }
        guard status != .error else { throw VoiceFailure.format }
        if output.frameLength > 0 {
          enqueueBufferGracefully(output, to: continuation)
        }
        if status == .endOfStream || output.frameLength == 0 {
          break
        }
      }
    }

    inputContinuation?.finish()
    inputContinuation = nil

    try await analysisTask?.value
    try await analyzer.finalizeAndFinishThroughEndOfInput()
    try await resultsTask?.value

    guard sessionID == id else { throw VoiceFailure.cancelled }
    let output = (text: transcript.text, duration: receivedBytes * 1000 / UInt64(AudioPCM.bytesPerSecond))
    clearSessionState()
    return output
  }

  func cancel(id: String? = nil) async {
    if let id, id != sessionID { return }
    let previousAnalyzer = analyzer
    inputContinuation?.finish()
    resultsTask?.cancel()
    analysisTask?.cancel()
    clearSessionState()
    await previousAnalyzer?.cancelAndFinishNow()
    if sessionID == nil {
      await SpeechModels.endRetention()
    }
  }

  // MARK: - Internal Helpers

  private func yieldPCMChunk(_ data: Data) throws {
    guard let continuation = inputContinuation,
          let sourceFormat,
          let speechFormat,
          let converter
    else {
      return
    }
    let source = try AudioPCM.makeBuffer(from: data, format: sourceFormat)
    let frames = AVAudioFrameCount(
      ceil(Double(source.frameLength) * speechFormat.sampleRate / AudioPCM.targetSampleRate) + 32
    )
    guard let output = AVAudioPCMBuffer(pcmFormat: speechFormat, frameCapacity: frames) else {
      throw VoiceFailure.format
    }
    var supplied = false
    var error: NSError?
    let status = converter.convert(to: output, error: &error) { _, flag in
      if supplied {
        flag.pointee = .noDataNow
        return nil
      }
      supplied = true
      flag.pointee = .haveData
      return source
    }
    if let error { throw error }
    guard status != .error else { throw VoiceFailure.format }
    if output.frameLength > 0 {
      enqueueBufferGracefully(output, to: continuation)
    }
  }

  private func enqueueBufferGracefully(
    _ buffer: AVAudioPCMBuffer,
    to continuation: AsyncStream<AnalyzerInput>.Continuation
  ) {
    // Graceful degradation under extreme backpressure: log and continue instead of aborting dictation.
    if case .dropped = continuation.yield(AnalyzerInput(buffer: buffer)) {
      droppedBufferCount += 1
      if droppedBufferCount == 1 || droppedBufferCount % 10 == 0 {
        Self.logger.warning("SpeechAnalyzer backpressure dropped frame count=\(self.droppedBufferCount)")
      }
    }
  }

  private func applyResult(
    text: String,
    range: CMTimeRange,
    isFinal: Bool,
    onPartial: @MainActor (String) -> Void
  ) {
    transcript.apply(
      .init(
        start: range.start.seconds,
        end: CMTimeRangeGetEnd(range).seconds,
        text: text,
        isFinal: isFinal
      )
    )
    onPartial(transcript.text)
  }

  private func reportFailureOnce(
    id: String,
    error: Error,
    onFailure: @MainActor (String) -> Void
  ) {
    guard sessionID == id, !Task.isCancelled, !finishing, !failureReported else { return }
    failureReported = true
    onFailure(error.localizedDescription)
  }

  private func clearSessionState() {
    sessionID = nil
    finishing = false
    failureReported = false
    inputContinuation = nil
    analyzer = nil
    resultsTask = nil
    analysisTask = nil
    converter = nil
    sourceFormat = nil
    speechFormat = nil
    pendingPCM.removeAll(keepingCapacity: false)
  }
}

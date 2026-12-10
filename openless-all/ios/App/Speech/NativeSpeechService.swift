import Foundation
import LocalSpeech
import OpenLessShared
import Speech

enum SpeechEngineAvailability: Equatable, Sendable {
  case ready
  case needsPermission
  case needsAssetDownload
  case downloading
  case modelMissing
  case unsupported(String)
}

private nonisolated final class LiveSenseVoiceStream: @unchecked Sendable {
  let id: String
  let streamUUID: UUID
  let language: String
  let onPartial: @MainActor @Sendable (String) -> Void
  private let lock = NSLock()
  private var pendingBatch = Data()
  private var totalFedBytes: UInt64 = 0
  private var didStartChunked = false
  private var chainTask: Task<Void, Never>?
  private var cancelled = false

  init(
    id: String,
    streamUUID: UUID,
    language: String,
    onPartial: @escaping @MainActor @Sendable (String) -> Void
  ) {
    self.id = id
    self.streamUUID = streamUUID
    self.language = language
    self.onPartial = onPartial
  }

  func cancel() {
    lock.lock()
    cancelled = true
    let task = chainTask
    chainTask = nil
    pendingBatch.removeAll(keepingCapacity: false)
    lock.unlock()
    task?.cancel()
  }

  func append(_ pcm: Data, runtime: SenseVoiceRuntime) {
    var flushData: Data?
    lock.lock()
    if !cancelled {
      pendingBatch.append(pcm)
      totalFedBytes += UInt64(pcm.count)
      if pendingBatch.count >= 16_000 {
        flushData = pendingBatch
        pendingBatch = Data()
        didStartChunked = true
      }
    }
    let previousTask = flushData != nil ? chainTask : nil
    if let batch = flushData {
      let streamUUID = self.streamUUID
      let language = self.language
      let onPartial = self.onPartial
      let nextTask = Task(priority: .userInitiated) {
        await previousTask?.value
        guard !Task.isCancelled else { return }
        if let partial = try? await runtime.transcribeChunkedStream(
          sessionID: streamUUID,
          appendPCM: batch,
          isFinal: false,
          language: language
        ), !partial.isEmpty {
          await MainActor.run {
            onPartial(partial)
          }
        }
      }
      chainTask = nextTask
    }
    lock.unlock()
  }

  func drainForFinish() -> (usedChunked: Bool, remaining: Data, totalFedBytes: UInt64, chain: Task<Void, Never>?) {
    lock.lock()
    let result = (didStartChunked, pendingBatch, totalFedBytes, chainTask)
    pendingBatch = Data()
    chainTask = nil
    lock.unlock()
    return result
  }
}

/// Unified coordinator over dual on-device speech engines:
/// 1. Apple Speech (`SpeechAnalyzer` ANE on iOS 26+ / offline `SFSpeechRecognizer` on iOS 16–25)
/// 2. SenseVoice-Small int8 CoreML ANE / ONNX (~225 MiB, dual bundle + Documents directory lookup, 600s idle eviction)
@MainActor
final class NativeSpeechService {
  private final class ActiveSession {
    let id: String
    let streamUUID: UUID
    let engine: LocalSpeechEngineKind
    let locale: String
    let cancellation = LocalSpeechCancellation()
    let onPartial: @MainActor @Sendable (String) -> Void
    var chunkedBytesFed: UInt64 = 0
    var usesChunkedSenseVoice = false
    var chunkPredecodeTask: Task<Void, Never>?

    init(
      id: String,
      engine: LocalSpeechEngineKind,
      locale: String,
      onPartial: @escaping @MainActor @Sendable (String) -> Void
    ) {
      self.id = id
      self.streamUUID = UUID(uuidString: id) ?? UUID()
      self.engine = engine
      self.locale = locale
      self.onPartial = onPartial
    }
  }

  private let apple = AppleSpeechService()
  private let senseVoice: SenseVoiceRuntime
  private nonisolated let pcmBuffer = NativePCMBuffer()
  private nonisolated let liveStreamLock = NSLock()
  private nonisolated(unsafe) var liveSenseVoiceStream: LiveSenseVoiceStream?
  private var activeSession: ActiveSession?

  init(
    bundleCoreMLDirectory: URL? = Bundle.main.resourceURL?.appendingPathComponent("SenseVoiceCoreML", isDirectory: true),
    bundleModelDirectory: URL? = Bundle.main.resourceURL?.appendingPathComponent("SenseVoice", isDirectory: true),
    downloadedModelDirectory: URL? = NativeSpeechService.defaultDownloadedModelDirectory()
  ) {
    self.senseVoice = SenseVoiceRuntime(
      bundleCoreMLDirectory: bundleCoreMLDirectory,
      bundleModelDirectory: bundleModelDirectory,
      downloadedModelDirectory: downloadedModelDirectory
    )
  }

  func prewarmSenseVoiceInBackground() {
    Task { [senseVoice] in
      await senseVoice.prewarmInBackground()
    }
  }

  static func defaultDownloadedModelDirectory() -> URL? {
    FileManager.default
      .urls(for: .documentDirectory, in: .userDomainMask)
      .first?
      .appendingPathComponent("Models/SenseVoice", isDirectory: true)
  }

  // MARK: - Availability & Warmup

  func engineAvailability(
    for engine: LocalSpeechEngineKind,
    locale: String? = nil
  ) async -> SpeechEngineAvailability {
    switch engine {
    case .senseVoice:
      return await senseVoice.isModelAvailable ? .ready : .modelMissing
    case .appleSpeechAnalyzer:
      let auth = AppleSpeechService.authorizationStatus()
      if auth == .denied || auth == .restricted {
        return .needsPermission
      }
      let status = await AppleSpeechService.assetStatus(localeIdentifier: locale)
      switch status {
      case .installed:
        return auth == .authorized ? .ready : .needsPermission
      case .downloadable:
        return .needsAssetDownload
      case .downloading:
        return .downloading
      case .unsupported:
        return .unsupported("这台设备尚不支持中英混合自动识别。")
      }
    }
  }

  func prepareEngine(
    _ engine: LocalSpeechEngineKind,
    locale: String? = nil,
    allowDownload: Bool = false,
    onDownloadProgress: (@MainActor @Sendable (Double) -> Void)? = nil
  ) async throws {
    switch engine {
    case .appleSpeechAnalyzer:
      guard await AppleSpeechService.requestSpeechAuthorization() == .authorized else {
        throw VoiceFailure.permission
      }
      try await AppleSpeechService.prepareAssets(
        localeIdentifier: locale,
        allowDownload: allowDownload,
        onProgress: onDownloadProgress
      )
    case .senseVoice:
      try await senseVoice.ensureLoaded(language: locale ?? "auto")
    }
  }

  // MARK: - Session Lifecycle

  func startSession(
    id: String,
    provider: String,
    locale: String? = nil,
    hotwords: [String] = [],
    onPartial: @escaping @MainActor @Sendable (String) -> Void,
    onFailure: (@MainActor @Sendable (String) -> Void)? = nil
  ) async throws {
    guard activeSession == nil else { throw ContractError.invalidTransition }
    guard let requestedEngine = LocalSpeechEngineKind.from(providerID: provider) else {
      throw VoiceFailure.unsupportedLanguage
    }

    // On iOS 16 (where CoreML ANE SenseVoice requires iOS 17+) or if model files are absent,
    // transparently fall back to Apple Speech so local dictation continues to work seamlessly.
    let engine: LocalSpeechEngineKind
    if requestedEngine == .senseVoice, await !senseVoice.isModelAvailable {
      engine = .appleSpeechAnalyzer
    } else {
      engine = requestedEngine
    }

    let resolvedLocale = (locale?.isEmpty == false ? locale! : "auto")
    let session = ActiveSession(id: id, engine: engine, locale: resolvedLocale, onPartial: onPartial)
    activeSession = session

    do {
      try pcmBuffer.begin(id: id, forwardsToMain: engine == .appleSpeechAnalyzer)
      switch engine {
      case .appleSpeechAnalyzer:
        setLiveSenseVoiceStream(nil)
        try await apple.start(
          id: id,
          localeIdentifier: resolvedLocale,
          hotwords: hotwords,
          onPartial: onPartial,
          onFailure: { message in onFailure?(message) }
        )
      case .senseVoice:
        // Never block microphone startup waiting for model compilation/load:
        // kick off background CoreML ANE pre-warm immediately so recording starts in <20ms
        // while the model warms in parallel as the user speaks.
        guard await senseVoice.isModelAvailable else {
          throw LocalSpeechError.modelMissing
        }
        await senseVoice.prewarmInBackground()
        // When CoreML ANE is available, enable off-MainActor pause-triggered streaming pre-decode
        // so long utterances decode completed clauses on ANE in ~12ms bursts while speaking.
        if await senseVoice.isCoreMLANEAvailable {
          setLiveSenseVoiceStream(
            LiveSenseVoiceStream(
              id: id,
              streamUUID: session.streamUUID,
              language: resolvedLocale,
              onPartial: onPartial
            )
          )
        } else {
          setLiveSenseVoiceStream(nil)
        }
      }
      guard activeSession === session, !Task.isCancelled else {
        throw VoiceFailure.cancelled
      }
    } catch {
      setLiveSenseVoiceStream(nil)
      pcmBuffer.cancel(id: id)
      if activeSession === session { activeSession = nil }
      throw error
    }
  }

  private nonisolated func setLiveSenseVoiceStream(_ stream: LiveSenseVoiceStream?) {
    liveStreamLock.lock()
    let previous = liveSenseVoiceStream
    liveSenseVoiceStream = stream
    liveStreamLock.unlock()
    previous?.cancel()
  }

  private nonisolated func takeLiveSenseVoiceStream(matching id: String) -> LiveSenseVoiceStream? {
    liveStreamLock.lock()
    let match = (liveSenseVoiceStream?.id == id) ? liveSenseVoiceStream : nil
    if match != nil { liveSenseVoiceStream = nil }
    liveStreamLock.unlock()
    return match
  }

  /// Nonisolated entry point for CoreHost C audio callbacks: buffers SenseVoice PCM synchronously
  /// off-main without main-runloop hops (and triggers pause-boundary ANE pre-decoding every ~0.5s),
  /// or signals `.forwardToMain` for Apple Speech streaming.
  nonisolated func consumeFromCore(_ pcm: Data, id: String) -> NativeAudioDisposition {
    let disposition = pcmBuffer.append(pcm, id: id)
    guard disposition == .consumed, !pcm.isEmpty else { return disposition }

    liveStreamLock.lock()
    let stream = liveSenseVoiceStream
    liveStreamLock.unlock()

    guard let stream, stream.id == id else { return disposition }
    stream.append(pcm, runtime: senseVoice)
    return disposition
  }

  /// Main-actor streaming feed (supports live Apple SpeechAnalyzer AND pause-chunked SenseVoice pre-decode).
  func feedPCM(sessionID: String, data: Data) throws {
    guard let session = activeSession, session.id == sessionID else {
      throw VoiceFailure.cancelled
    }
    guard !data.isEmpty else { return }

    switch session.engine {
    case .appleSpeechAnalyzer:
      try apple.consume(data, id: sessionID)
    case .senseVoice:
      session.usesChunkedSenseVoice = true
      session.chunkedBytesFed += UInt64(data.count)
      let runtime = senseVoice
      let streamUUID = session.streamUUID
      let language = session.locale
      let onPartial = session.onPartial
      let previous = session.chunkPredecodeTask
      session.chunkPredecodeTask = Task {
        await previous?.value
        guard !Task.isCancelled else { return }
        if let partial = try? await runtime.transcribeChunkedStream(
          sessionID: streamUUID,
          appendPCM: data,
          isFinal: false,
          language: language
        ), !partial.isEmpty {
          await MainActor.run {
            onPartial(partial)
          }
        }
      }
    }
  }

  func finishSession(id: String) async throws -> String {
    try await finishSessionWithDuration(id: id).text
  }

  func finishSessionWithDuration(id: String) async throws -> (text: String, durationMs: UInt64) {
    guard let session = activeSession, session.id == id else {
      throw VoiceFailure.cancelled
    }
    do {
      let bufferedPCM = try pcmBuffer.finish(id: id)
      switch session.engine {
      case .appleSpeechAnalyzer:
        let result = try await apple.finish(id: id)
        guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
        activeSession = nil
        return (result.text, result.duration)

      case .senseVoice:
        if let liveStream = takeLiveSenseVoiceStream(matching: id) {
          let drained = liveStream.drainForFinish()
          if drained.usedChunked {
            await drained.chain?.value
            let text = try await senseVoice.transcribeChunkedStream(
              sessionID: liveStream.streamUUID,
              appendPCM: drained.remaining,
              isFinal: true,
              language: liveStream.language
            )
            guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
            let durationMs = drained.totalFedBytes * 1000 / UInt64(AudioPCM.bytesPerSecond)
            activeSession = nil
            return (text, durationMs)
          }
        }

        if session.usesChunkedSenseVoice {
          await session.chunkPredecodeTask?.value
          let text = try await senseVoice.transcribeChunkedStream(
            sessionID: session.streamUUID,
            appendPCM: Data(),
            isFinal: true,
            language: session.locale
          )
          guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
          let durationMs = session.chunkedBytesFed * 1000 / UInt64(AudioPCM.bytesPerSecond)
          activeSession = nil
          return (text, durationMs)
        } else {
          let text = try await senseVoice.transcribePCM16(
            bufferedPCM,
            language: session.locale,
            cancellation: session.cancellation
          )
          guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
          let durationMs = UInt64(bufferedPCM.count) * 1000 / UInt64(AudioPCM.bytesPerSecond)
          activeSession = nil
          return (text, durationMs)
        }
      }
    } catch {
      setLiveSenseVoiceStream(nil)
      pcmBuffer.cancel(id: id)
      session.chunkPredecodeTask?.cancel()
      await senseVoice.cancelChunkedStream(sessionID: session.streamUUID)
      if activeSession === session { activeSession = nil }
      throw error
    }
  }

  func cancelSession(id: String? = nil) async {
    if let id, id != activeSession?.id { return }
    let previous = activeSession
    activeSession = nil
    setLiveSenseVoiceStream(nil)
    pcmBuffer.cancel(id: id)
    previous?.cancellation.cancel()
    previous?.chunkPredecodeTask?.cancel()
    if let streamUUID = previous?.streamUUID {
      await senseVoice.cancelChunkedStream(sessionID: streamUUID)
    }
    await apple.cancel(id: id)
  }

  /// Releases the ~228 MiB SenseVoice ONNX runtime and Apple Speech retention immediately
  /// upon `UIApplication.didReceiveMemoryWarningNotification`.
  func handleMemoryWarning() async {
    await cancelSession()
    await senseVoice.releaseNow()
  }
}

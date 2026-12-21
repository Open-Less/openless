import Foundation
import LocalSpeech
import OpenLessShared
import Speech

enum SpeechEngineAvailability: Equatable, Sendable {
  case ready
  case needsPermission(SystemPermissionStatus)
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
  private var worker: Task<Void, Never>?
  private var finishing = false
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
    let task = worker
    worker = nil
    pendingBatch.removeAll(keepingCapacity: false)
    lock.unlock()
    task?.cancel()
  }

  func append(_ pcm: Data, runtime: SenseVoiceRuntime) {
    lock.lock()
    defer { lock.unlock() }
    guard !cancelled, !finishing else { return }
    pendingBatch.append(pcm)
    totalFedBytes += UInt64(pcm.count)
    // Coalesce incoming PCM while the single decoder is busy, preserving sample order.
    guard worker == nil, pendingBatch.count >= 8_000 else { return }
    worker = Task(priority: .userInitiated) { [weak self] in
      while let self, !Task.isCancelled, let batch = self.nextBatch() {
        if let partial = try? await runtime.transcribeChunkedStream(
          sessionID: self.streamUUID,
          appendPCM: batch,
          isFinal: false,
          language: self.language
        ), !partial.isEmpty, !Task.isCancelled {
          await MainActor.run {
            if !Task.isCancelled { self.onPartial(partial) }
          }
        }
      }
    }
  }

  private func nextBatch() -> Data? {
    lock.lock()
    defer { lock.unlock() }
    guard !cancelled, !finishing, pendingBatch.count >= 8_000 else {
      worker = nil
      return nil
    }
    didStartChunked = true
    let batch = pendingBatch
    pendingBatch = Data()
    return batch
  }

  func drainForFinish() -> (usedChunked: Bool, remaining: Data, totalFedBytes: UInt64, worker: Task<Void, Never>?) {
    lock.lock()
    defer { lock.unlock() }
    finishing = true
    let result = (didStartChunked, pendingBatch, totalFedBytes, worker)
    pendingBatch = Data()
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
    var stream: LiveSenseVoiceStream?

    init(
      id: String,
      engine: LocalSpeechEngineKind,
      locale: String
    ) {
      self.id = id
      self.streamUUID = UUID(uuidString: id) ?? UUID()
      self.engine = engine
      self.locale = locale
    }
  }

  private let apple = AppleSpeechService()
  private let senseVoice: SenseVoiceRuntime
  private let modelManager: SenseVoiceModelManager?
  private let permissions: any PermissionPort
  private nonisolated let pcmBuffer = NativePCMBuffer()
  private nonisolated let liveStreamLock = NSLock()
  private nonisolated(unsafe) var liveSenseVoiceStream: LiveSenseVoiceStream?
  private var activeSession: ActiveSession?
  var chineseScriptPreference: ChineseScriptPreference = .simplified

  init(
    bundleCoreMLDirectory: URL? = nil,
    bundleModelDirectory: URL? = nil,
    downloadedModelDirectory: URL? = NativeSpeechService.defaultDownloadedModelDirectory(),
    permissions: any PermissionPort
  ) {
    self.permissions = permissions
    self.senseVoice = SenseVoiceRuntime(
      bundleCoreMLDirectory: bundleCoreMLDirectory,
      bundleModelDirectory: bundleModelDirectory,
      downloadedModelDirectory: downloadedModelDirectory
    )
    if let downloadedModelDirectory {
      self.modelManager = SenseVoiceModelManager(installDirectory: downloadedModelDirectory)
    } else {
      self.modelManager = nil
    }
  }

  /// Lazily pre-warms SenseVoice ONLY when explicitly called for a user who both downloaded
  /// and activated the standalone SenseVoice model. Never called on default Apple Speech startups.
  func prewarmSenseVoiceIfInstalled() async {
    guard await senseVoice.isModelAvailable else { return }
    await senseVoice.prewarmInBackground()
  }

  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus {
    let expected = SenseVoiceModelFormat.preferredForCurrentDevice.totalExpectedBytes
    if let modelManager {
      if await modelManager.isDownloading {
        return .downloading(bytesDownloaded: 0, totalBytes: expected)
      }
      if await modelManager.isInstalled {
        let bytes = await modelManager.installedSizeBytes()
        return .installed(sizeBytes: bytes > 0 ? bytes : expected)
      }
    }
    if await senseVoice.isModelAvailable {
      return .installed(sizeBytes: expected)
    }
    return .notInstalled(expectedBytes: expected)
  }

  func downloadSenseVoiceModel(
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws {
    guard let modelManager else {
      throw SenseVoiceModelDownloadError.storageUnavailable
    }
    try await modelManager.downloadModel { progress in
      Task { @MainActor in
        onProgress(progress.bytesDownloaded, progress.totalBytes)
      }
    }
  }

  func cancelSenseVoiceDownload() async {
    await modelManager?.cancelDownload()
  }

  func deleteSenseVoiceModel() async throws {
    await senseVoice.releaseNow()
    try await modelManager?.deleteModel()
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
      if let modelManager, await modelManager.isDownloading {
        return .downloading
      }
      return await senseVoice.isModelAvailable ? .ready : .modelMissing
    case .appleSpeechAnalyzer:
      let auth = await permissions.querySpeechRecognitionStatus()
      if auth.isBlocked {
        return .needsPermission(auth)
      }
      let status = await AppleSpeechService.assetStatus(
        localeIdentifier: locale,
        scriptPreference: chineseScriptPreference
      )
      switch status {
      case .installed:
        return auth.isGranted ? .ready : .needsPermission(auth)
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
      guard case .required(let auth) = try await permissions.requestSpeechRecognitionIfRequired() else {
        throw VoiceFailure.cancelled
      }
      try auth.requireSpeechRecognition()
      try await AppleSpeechService.prepareAssets(
        localeIdentifier: locale,
        scriptPreference: chineseScriptPreference,
        allowDownload: allowDownload,
        onProgress: onDownloadProgress
      )
    case .senseVoice:
      if await !senseVoice.isModelAvailable {
        guard allowDownload else {
          throw LocalSpeechError.modelMissing
        }
        try await downloadSenseVoiceModel { downloaded, total in
          guard total > 0 else { return }
          onDownloadProgress?(Double(downloaded) / Double(total))
        }
      }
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

    // Keep the offline fallback only when it is already authorized. Model
    // availability must not change the selected provider or summon a sheet.
    let engine: LocalSpeechEngineKind
    if requestedEngine == .senseVoice, await !senseVoice.isModelAvailable {
      guard await permissions.querySpeechRecognitionStatus().isGranted else {
        throw LocalSpeechError.modelMissing
      }
      engine = .appleSpeechAnalyzer
    } else {
      engine = requestedEngine
    }

    let resolvedLocale: String
    if let locale, !locale.isEmpty {
      resolvedLocale = locale
    } else {
      resolvedLocale = "auto"
    }
    let scriptPref = chineseScriptPreference
    let normalizedPartial: @MainActor @Sendable (String) -> Void = { raw in
      let converted = ChineseScriptConverter.apply(
        to: raw,
        preference: scriptPref,
        mode: .dictation,
        recognizedLocale: resolvedLocale
      )
      onPartial(converted)
    }
    guard activeSession == nil, !Task.isCancelled else { throw VoiceFailure.cancelled }
    let session = ActiveSession(id: id, engine: engine, locale: resolvedLocale)
    activeSession = session

    do {
      switch engine {
      case .appleSpeechAnalyzer:
        // A pending nativeTranscribeCancel must not wait for TCC to resolve.
        let auth = await permissions.querySpeechRecognitionStatus()
        try auth.requireSpeechRecognition()
        guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
        setLiveSenseVoiceStream(nil)
        try pcmBuffer.begin(id: id, forwardsToMain: true)
        try await apple.start(
          id: id,
          localeIdentifier: resolvedLocale,
          scriptPreference: scriptPref,
          hotwords: hotwords,
          onPartial: normalizedPartial,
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
        let available = await senseVoice.isCoreMLANEAvailable
        guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
        if available {
          let stream = LiveSenseVoiceStream(
            id: id, streamUUID: session.streamUUID, language: resolvedLocale, onPartial: normalizedPartial
          )
          session.stream = stream
          setLiveSenseVoiceStream(stream)
        } else {
          try pcmBuffer.begin(id: id)
        }
      }
      guard activeSession === session, !Task.isCancelled else {
        throw VoiceFailure.cancelled
      }
    } catch {
      if activeSession === session { setLiveSenseVoiceStream(nil) }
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

  /// Nonisolated entry point for CoreHost C audio callbacks: when `LiveSenseVoiceStream` is
  /// active, routes PCM directly into the streaming ANE decoder (zero duplicate full-recording copy
  /// in `pcmBuffer`!), otherwise buffers in `pcmBuffer` or signals `.forwardToMain` for Apple Speech.
  nonisolated func consumeFromCore(_ pcm: Data, id: String) -> NativeAudioDisposition {
    liveStreamLock.lock()
    defer { liveStreamLock.unlock() }
    if let stream = liveSenseVoiceStream, stream.id == id {
      if !pcm.isEmpty {
        stream.append(pcm, runtime: senseVoice)
      }
      return .consumed
    }
    return pcmBuffer.append(pcm, id: id)
  }

  /// Main-actor feed for coalesced Apple Speech PCM and callers without an FFI callback.
  func feedPCM(sessionID: String, data: Data) throws {
    guard let session = activeSession, session.id == sessionID else {
      throw VoiceFailure.cancelled
    }
    guard !data.isEmpty else { return }

    switch session.engine {
    case .appleSpeechAnalyzer:
      try apple.consume(data, id: sessionID)
    case .senseVoice:
      _ = consumeFromCore(data, id: sessionID)
    }
  }

  func finishSession(id: String) async throws -> String {
    try await finishSessionWithDuration(id: id).text
  }

  func finishSessionWithDuration(id: String) async throws -> (text: String, durationMs: UInt64) {
    guard let session = activeSession, session.id == id else {
      throw VoiceFailure.cancelled
    }
    let scriptPref = chineseScriptPreference
    let applyScript: (String) -> String = { raw in
      ChineseScriptConverter.apply(
        to: raw,
        preference: scriptPref,
        mode: .dictation,
        recognizedLocale: session.locale
      )
    }
    do {
      switch session.engine {
      case .appleSpeechAnalyzer:
        _ = try pcmBuffer.finish(id: id)
        let result = try await apple.finish(id: id)
        guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
        activeSession = nil
        return (applyScript(result.text), result.duration)

      case .senseVoice:
        if let liveStream = takeLiveSenseVoiceStream(matching: id) {
          let drained = liveStream.drainForFinish()
          await drained.worker?.value
          guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
          if drained.usedChunked {
            let text = try await senseVoice.transcribeChunkedStream(
              sessionID: liveStream.streamUUID,
              appendPCM: drained.remaining,
              isFinal: true,
              language: liveStream.language
            )
            guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
            let durationMs = drained.totalFedBytes * 1000 / UInt64(AudioPCM.bytesPerSecond)
            activeSession = nil
            return (applyScript(text), durationMs)
          } else {
            // Very short utterance (<250ms) never flushed to chunked stream; decode remaining directly!
            let audioBytes = drained.remaining
            let text = try await senseVoice.transcribePCM16(
              audioBytes,
              language: liveStream.language,
              cancellation: session.cancellation
            )
            guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
            let durationMs = UInt64(audioBytes.count) * 1000 / UInt64(AudioPCM.bytesPerSecond)
            activeSession = nil
            return (applyScript(text), durationMs)
          }
        }

        let bufferedPCM = try pcmBuffer.finish(id: id)
        let text = try await senseVoice.transcribePCM16(
          bufferedPCM,
          language: session.locale,
          cancellation: session.cancellation
        )
        guard activeSession === session, !Task.isCancelled else { throw VoiceFailure.cancelled }
        let durationMs = UInt64(bufferedPCM.count) * 1000 / UInt64(AudioPCM.bytesPerSecond)
        activeSession = nil
        return (applyScript(text), durationMs)
      }
    } catch {
      if activeSession === session { setLiveSenseVoiceStream(nil) }
      pcmBuffer.cancel(id: id)
      session.stream?.cancel()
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
    previous?.stream?.cancel()
    if let streamUUID = previous?.streamUUID {
      await senseVoice.cancelChunkedStream(sessionID: streamUUID)
    }
    await apple.cancel(id: id)
  }

  /// Releases idle cached model state when provider configuration changes without aborting
  /// an active recording session.
  func invalidatePreparation() async {
    guard activeSession == nil else { return }
    await senseVoice.releaseNow()
  }

  /// Releases the ~228 MiB SenseVoice runtime upon `UIApplication.didReceiveMemoryWarningNotification`.
  /// If a transcription is currently active, `SenseVoiceRuntime.releaseNow()` defers unloading
  /// until the active decode completes so the user's dictation is never silently aborted.
  func handleMemoryWarning() async {
    await senseVoice.releaseNow()
    if activeSession == nil {
      await apple.cancel(id: nil)
    }
  }
}

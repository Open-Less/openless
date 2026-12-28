import Foundation
#if canImport(SherpaOnnxC)
import SherpaOnnxC
#endif

protocol SenseVoiceONNXHandle: AnyObject, Sendable {
  var language: String { get }
  func decode(
    pcmData: Data,
    cancellation: LocalSpeechCancellation
  ) throws -> String
}

#if canImport(SherpaOnnxC)
private final class SherpaONNXRecognizerHandle: SenseVoiceONNXHandle, @unchecked Sendable {
  let language: String
  private let pointer: OpaquePointer

  init(pointer: OpaquePointer, language: String) {
    self.pointer = pointer
    self.language = language
  }

  deinit {
    SherpaOnnxDestroyOfflineRecognizer(pointer)
  }

  func decode(
    pcmData: Data,
    cancellation: LocalSpeechCancellation
  ) throws -> String {
    try withExtendedLifetime(self) {
      try cancellation.check()
      let samples = SenseVoiceRuntime.preprocessPCM16ToFloatSamples(pcmData)
      guard !samples.isEmpty else {
        return ""
      }

      guard let stream = SherpaOnnxCreateOfflineStream(pointer) else {
        throw LocalSpeechError.initializationFailed
      }
      defer { SherpaOnnxDestroyOfflineStream(stream) }

      samples.withUnsafeBufferPointer { buffer in
        SherpaOnnxAcceptWaveformOffline(
          stream,
          Int32(SenseVoiceChunker.sampleRate),
          buffer.baseAddress,
          Int32(buffer.count)
        )
      }
      try cancellation.check()
      SherpaOnnxDecodeOfflineStream(pointer, stream)
      try cancellation.check()

      var output = ""
      if let streamResult = SherpaOnnxGetOfflineStreamResult(stream) {
        defer { SherpaOnnxDestroyOfflineRecognizerResult(streamResult) }
        if let cText = streamResult.pointee.text {
          output = String(cString: cText).trimmingCharacters(in: .whitespacesAndNewlines)
        }
      }
      return output
    }
  }
}
#endif

private final class OneShotBox<Value: Sendable>: @unchecked Sendable {
  private var value: Value?

  init(_ value: Value) {
    self.value = value
  }

  func take() -> Value? {
    let current = value
    value = nil
    return current
  }
}

/// Owns the lifetime of local speech models, decode leases and streaming sessions.
/// Core ML can load in parallel with a fallback ONNX decode. A switch waits for
/// the last active decode. Each stream processes input turns in arrival order.
public actor SenseVoiceRuntime {
  public static let modelFilename = "model.int8.onnx"
  public static let tokensFilename = "tokens.txt"
  public static let defaultIdleTimeoutSeconds: TimeInterval = 120
  static let defaultCoreMLFallbackTimeout: Duration = .milliseconds(1_500)
  public static let maxAudioBytes = 16_000 * 2 * 30 * 60 // 30 minutes
  public static let maxResultBytes = 128 * 1024

  private struct ONNXModelFiles: Sendable {
    let directory: URL
    let model: URL
    let tokens: URL
  }

  private enum LoadedEngine: Sendable {
    #if canImport(CoreML)
    case coreML(any SenseVoiceCoreMLHandle)
    #endif
    case onnx(any SenseVoiceONNXHandle)

    var isCoreML: Bool {
      #if canImport(CoreML)
      if case .coreML = self { return true }
      #endif
      return false
    }

    func supports(language: String) -> Bool {
      switch self {
      #if canImport(CoreML)
      case .coreML:
        return true
      #endif
      case .onnx(let handle):
        return handle.language == language
      }
    }
  }

  private struct LoadedBackend: Sendable {
    let id: UUID
    let generation: UInt64
    let engine: LoadedEngine
  }

  private struct ActiveDecode {
    let backendID: UUID
    let cancellation: LocalSpeechCancellation
  }

  private struct DecodeLease {
    let id: UUID
    let backend: LoadedBackend
    let cancellation: LocalSpeechCancellation
    let unlink: @Sendable () -> Void
  }

  private final class StreamSession {
    struct TurnWaiter {
      let id: UUID
      let isFinal: Bool
      let continuation: CheckedContinuation<Bool, Never>
    }

    let id: UUID
    let sessionGeneration: UInt64
    let cancellation = LocalSpeechCancellation()

    var language: String
    var pendingPCM = Data()
    var splitter = SenseVoiceChunker()
    var committedSegments: [String] = []
    var totalBytes = 0
    var speculativeText: String?

    var isRunningTurn = false
    var hasQueuedFinal = false
    var isTerminated = false
    var turnWaiters: [TurnWaiter] = []

    init(id: UUID, sessionGeneration: UInt64, language: String) {
      self.id = id
      self.sessionGeneration = sessionGeneration
      self.language = language
    }
  }

  private let bundleCoreMLDirectory: URL?
  private let bundleModelDirectory: URL?
  private let downloadedModelDirectory: URL?
  private let idleTimeoutSeconds: TimeInterval
  private let clock = ContinuousClock()

  private let decodeQueue = DispatchQueue(
    label: "app.openless.ios.sensevoice.decode",
    qos: .userInitiated,
    autoreleaseFrequency: .workItem
  )
  #if canImport(CoreML)
  private let coreMLInitQueue = DispatchQueue(
    label: "app.openless.ios.sensevoice.init.coreml",
    qos: .userInitiated,
    autoreleaseFrequency: .workItem
  )
  private let coreMLFallbackTimeout: Duration
  private let coreMLBackendFactory: (@Sendable () throws -> any SenseVoiceCoreMLHandle)?
  private var coreMLLoadOp: ModelLoad?
  private var pendingCoreMLBackend: (id: UUID, generation: UInt64, backend: any SenseVoiceCoreMLHandle)?
  #endif
  private let onnxInitQueue = DispatchQueue(
    label: "app.openless.ios.sensevoice.init.onnx",
    qos: .userInitiated,
    autoreleaseFrequency: .workItem
  )
  private let onnxBackendFactory: (@Sendable (String) throws -> any SenseVoiceONNXHandle)?
  private var onnxLoadOp: (language: String, op: ModelLoad)?

  private var loadGeneration: UInt64 = 0
  private var streamSessionGeneration: UInt64 = 0
  private var loadedBackend: LoadedBackend?
  private var drainingBackends: [UUID: LoadedBackend] = [:]
  private var activeDecodes: [UUID: ActiveDecode] = [:]
  private var loadClaims: [UUID: Int] = [:]
  private var stateWaiters: [UUID: CheckedContinuation<Bool, Never>] = [:]
  private var activeLoads: [UUID: ModelLoad] = [:]
  private var lastActivityInstant: ContinuousClock.Instant = ContinuousClock().now
  private var idleTimerToken: UInt64 = 0
  private var idleEvictionTask: Task<Void, Never>?
  private var streamSessions: [UUID: StreamSession] = [:]

  public init(
    bundleCoreMLDirectory: URL? = nil,
    bundleModelDirectory: URL? = nil,
    downloadedModelDirectory: URL? = nil,
    idleTimeoutSeconds: TimeInterval = SenseVoiceRuntime.defaultIdleTimeoutSeconds
  ) {
    self.bundleCoreMLDirectory = bundleCoreMLDirectory
    self.bundleModelDirectory = bundleModelDirectory
    self.downloadedModelDirectory = downloadedModelDirectory
    self.idleTimeoutSeconds = Self.clampedIdleTimeout(idleTimeoutSeconds, enforceMinimum: true)
    #if canImport(CoreML)
    self.coreMLFallbackTimeout = Self.defaultCoreMLFallbackTimeout
    self.coreMLBackendFactory = nil
    #endif
    self.onnxBackendFactory = nil
  }

  #if canImport(CoreML)
  @available(iOS 17.0, macOS 14.0, *)
  init(
    bundleCoreMLDirectory: URL? = nil,
    bundleModelDirectory: URL? = nil,
    downloadedModelDirectory: URL? = nil,
    idleTimeoutSeconds: TimeInterval = SenseVoiceRuntime.defaultIdleTimeoutSeconds,
    enforceMinimumIdleTimeout: Bool = true,
    coreMLFallbackTimeout: Duration = SenseVoiceRuntime.defaultCoreMLFallbackTimeout,
    coreMLBackendFactory: @escaping @Sendable () throws -> any SenseVoiceCoreMLHandle,
    onnxBackendFactory: (@Sendable (String) throws -> any SenseVoiceONNXHandle)? = nil
  ) {
    self.bundleCoreMLDirectory = bundleCoreMLDirectory
    self.bundleModelDirectory = bundleModelDirectory
    self.downloadedModelDirectory = downloadedModelDirectory
    self.idleTimeoutSeconds = Self.clampedIdleTimeout(idleTimeoutSeconds, enforceMinimum: enforceMinimumIdleTimeout)
    self.coreMLFallbackTimeout = coreMLFallbackTimeout
    self.coreMLBackendFactory = coreMLBackendFactory
    self.onnxBackendFactory = onnxBackendFactory
  }
  #endif

  init(
    bundleCoreMLDirectory: URL? = nil,
    bundleModelDirectory: URL? = nil,
    downloadedModelDirectory: URL? = nil,
    idleTimeoutSeconds: TimeInterval = SenseVoiceRuntime.defaultIdleTimeoutSeconds,
    enforceMinimumIdleTimeout: Bool = true,
    onnxBackendFactory: @escaping @Sendable (String) throws -> any SenseVoiceONNXHandle
  ) {
    self.bundleCoreMLDirectory = bundleCoreMLDirectory
    self.bundleModelDirectory = bundleModelDirectory
    self.downloadedModelDirectory = downloadedModelDirectory
    self.idleTimeoutSeconds = Self.clampedIdleTimeout(idleTimeoutSeconds, enforceMinimum: enforceMinimumIdleTimeout)
    #if canImport(CoreML)
    self.coreMLFallbackTimeout = Self.defaultCoreMLFallbackTimeout
    self.coreMLBackendFactory = nil
    #endif
    self.onnxBackendFactory = onnxBackendFactory
  }

  deinit {
    idleEvictionTask?.cancel()
    for load in activeLoads.values { load.cancel() }
  }

  private static func clampedIdleTimeout(_ raw: TimeInterval, enforceMinimum: Bool) -> TimeInterval {
    let safe = raw.isFinite ? raw : defaultIdleTimeoutSeconds
    let floor: TimeInterval = enforceMinimum ? 5 : 0.05
    return min(max(floor, safe), 86_400 * 365)
  }

  // MARK: - Availability & Status

  public var resolvedModelDirectory: URL? {
    if let coreML = resolveCoreMLDirectory() {
      return coreML
    }
    return resolveONNXModelFiles()?.directory
  }

  public var isCoreMLANEAvailable: Bool {
    resolveCoreMLDirectory() != nil
  }

  public var isModelAvailable: Bool {
    resolveCoreMLDirectory() != nil || resolveONNXModelFiles() != nil
  }

  public var isLoaded: Bool {
    loadedBackend != nil || !drainingBackends.isEmpty || hasPendingCoreML
  }

  private var hasInFlightLoad: Bool {
    if onnxLoadOp != nil { return true }
    #if canImport(CoreML)
    if coreMLLoadOp != nil { return true }
    #endif
    return false
  }

  private var hasPendingCoreML: Bool {
    #if canImport(CoreML)
    return pendingCoreMLBackend != nil
    #else
    return false
    #endif
  }

  // MARK: - Lifecycle & Prewarm

  /// Non-blocking background pre-warm for CoreML ANE so first-time ANE graph compilation
  /// happens silently during app startup rather than when the user taps Speak.
  public func prewarmInBackground() {
    #if canImport(CoreML)
    guard #available(iOS 17.0, macOS 14.0, *) else { return }
    guard loadedBackend?.engine.isCoreML != true,
          pendingCoreMLBackend == nil,
          coreMLLoadOp == nil,
          drainingBackends.isEmpty
    else { return }
    guard let paths = resolveCoreMLPaths() else { return }
    _ = startOrReuseCoreMLLoad(paths: paths)
    #endif
  }

  public func ensureLoaded() async throws {
    try await ensureLoaded(language: "auto")
  }

  public func ensureLoaded(language: String) async throws {
    let normalizedLang = Self.normalizeLanguage(language)
    _ = try await prepareBackend(language: normalizedLang)
  }

  /// Immediately releases loaded CoreML / ONNX models and pending stream buffers.
  /// Active streaming sessions and in-flight loads are cancelled immediately;
  /// active batch decodes (`transcribePCM16`) finish on their pinned backend and
  /// release it as soon as they exit without interfering with any new load round.
  public func releaseNow() {
    loadGeneration &+= 1
    cancelIdleEviction()

    let sessions = Array(streamSessions.values)
    for session in sessions {
      terminateStreamSession(session)
    }
    streamSessions.removeAll()

    #if canImport(CoreML)
    coreMLLoadOp = nil
    pendingCoreMLBackend = nil
    #endif
    onnxLoadOp = nil
    loadClaims.removeAll(keepingCapacity: false)
    for load in activeLoads.values { load.cancel() }

    if let current = loadedBackend {
      loadedBackend = nil
      if activeDecodes.values.contains(where: { $0.backendID == current.id }) {
        drainingBackends[current.id] = current
      }
    }

    notifyStateWaiters()
  }

  /// Cancels all active decodes (including batch decodes), streaming sessions, and in-flight
  /// model loads, then waits until every background worker has exited and dropped its handles.
  /// Call before deleting on-disk model files.
  public func releaseAndWait() async {
    for entry in activeDecodes.values {
      entry.cancellation.cancel()
    }
    let targetLoadIDs = Set(activeLoads.keys)
    releaseNow()
    let targetDrainingIDs = Set(drainingBackends.keys)

    while !targetDrainingIDs.isDisjoint(with: drainingBackends.keys)
      || !targetLoadIDs.isDisjoint(with: activeLoads.keys)
    {
      await waitForStateChangeUnconditionally()
    }
  }

  // MARK: - Batch Transcription

  public func transcribePCM16(
    _ pcmData: Data,
    language: String = "auto"
  ) async throws -> String {
    try await transcribePCM16(pcmData, language: language, cancellation: LocalSpeechCancellation())
  }

  public func transcribePCM16(
    _ pcmData: Data,
    language: String = "auto",
    cancellation: LocalSpeechCancellation
  ) async throws -> String {
    try cancellation.check()
    guard pcmData.count % 2 == 0, pcmData.count <= Self.maxAudioBytes else {
      throw LocalSpeechError.invalidAudio
    }
    if pcmData.isEmpty { return "" }

    let normalizedLang = Self.normalizeLanguage(language)
    let ranges = SenseVoiceChunker.splitForBatchDecode(pcmData)
    let primary = try await decodeBatchRanges(
      pcmData: pcmData,
      ranges: ranges,
      language: normalizedLang,
      cancellation: cancellation
    )

    // Guard against SenseVoice-Small int8 auto-LID misclassifying quiet/short CN+EN utterances
    // as Korean/Japanese or returning empty on non-empty speech.
    // (CoreML backend already performs the fast 12ms zh retry internally per chunk!)
    // Because `decodeBatchRanges` already released its `"auto"` lease, switching ONNX to `"zh"`
    // here waits cleanly for any other decodes and never overlaps two C handles.
    if loadGeneration == primary.leaseGeneration,
       !primary.usedCoreML,
       normalizedLang == "auto",
       Self.shouldRetryAutoWithChineseFallback(transcript: primary.text, pcmData: pcmData)
    {
      try cancellation.check()
      do {
        let fallback = try await decodeBatchRanges(
          pcmData: pcmData,
          ranges: ranges,
          language: "zh",
          cancellation: cancellation
        )
        if !fallback.text.isEmpty, fallback.text.utf8.count <= Self.maxResultBytes {
          return fallback.text
        }
      } catch LocalSpeechError.resultTooLarge {
        // Keep the valid primary transcript when Chinese fallback exceeds the ceiling.
      }
    }

    return primary.text
  }

  private func decodeBatchRanges(
    pcmData: Data,
    ranges: [Range<Int>],
    language normalizedLang: String,
    cancellation: LocalSpeechCancellation
  ) async throws -> (text: String, usedCoreML: Bool, leaseGeneration: UInt64) {
    var activeLease: DecodeLease? = try await acquireDecodeLease(
      language: normalizedLang,
      cancellation: cancellation
    )
    defer { releaseLease(&activeLease) }

    guard let usedCoreML = activeLease?.backend.engine.isCoreML,
          let leaseGeneration = activeLease?.backend.generation
    else {
      throw LocalSpeechError.cancelled
    }

    var segments: [String] = []
    segments.reserveCapacity(ranges.count)
    for range in ranges {
      guard let lease = activeLease else {
        throw LocalSpeechError.cancelled
      }
      try lease.cancellation.check()
      let slice = SenseVoiceChunker.slice(pcmData, in: range)
      let segment = try await decodeSingleChunk(
        slice,
        language: normalizedLang,
        backend: lease.backend,
        cancellation: lease.cancellation
      )
      try lease.cancellation.check()
      if !segment.isEmpty {
        segments.append(segment)
        let joined = SenseVoiceChunker.joinSegments(segments)
        guard joined.utf8.count <= Self.maxResultBytes else {
          throw LocalSpeechError.resultTooLarge
        }
      }
    }

    return (
      text: SenseVoiceChunker.joinSegments(segments),
      usedCoreML: usedCoreML,
      leaseGeneration: leaseGeneration
    )
  }

  // MARK: - Streaming Transcription

  /// VAD-assisted streaming pre-decoder: detects speech pauses during long utterances,
  /// pre-decodes completed segments incrementally off-actor in strict per-session FIFO order,
  /// and drains the tail on `isFinal == true`.
  public func transcribeChunkedStream(
    sessionID: UUID,
    appendPCM: Data,
    isFinal: Bool,
    language: String = "auto"
  ) async throws -> String {
    guard appendPCM.count % 2 == 0 else {
      throw LocalSpeechError.invalidAudio
    }

    let normalizedLang = Self.normalizeLanguage(language)
    let session = try await acquireStreamTurn(
      sessionID: sessionID,
      isFinal: isFinal,
      language: normalizedLang
    )
    defer {
      releaseStreamTurn(session, finalize: isFinal)
    }

    try ensureStreamActive(session)
    if session.language != normalizedLang {
      session.language = normalizedLang
      session.speculativeText = nil
    }
    touchActivity()
    cancelIdleEviction()

    if !appendPCM.isEmpty {
      if appendPCM.count > Self.maxAudioBytes || session.totalBytes > Self.maxAudioBytes - appendPCM.count {
        terminateStreamSession(session)
        throw LocalSpeechError.invalidAudio
      }
      if session.speculativeText != nil && SenseVoiceChunker.hasSignal(in: appendPCM) {
        session.speculativeText = nil
      }
      session.pendingPCM.append(appendPCM)
      session.totalBytes += appendPCM.count
    }

    if !isFinal {
      var nextSplitter = session.splitter
      let ranges = nextSplitter.completedRanges(in: session.pendingPCM)
      if ranges.isEmpty {
        session.splitter = nextSplitter
      } else {
        var activeLease: DecodeLease? = try await acquireDecodeLease(
          language: normalizedLang,
          cancellation: session.cancellation
        )
        defer { releaseLease(&activeLease) }

        var committedBytes = 0
        var completedAll = false
        defer {
          if !session.isTerminated {
            if completedAll {
              session.pendingPCM = Data(session.pendingPCM.dropFirst(committedBytes))
              session.splitter = nextSplitter
              session.speculativeText = nil
            } else if committedBytes > 0 {
              session.pendingPCM = Data(session.pendingPCM.dropFirst(committedBytes))
              session.splitter = SenseVoiceChunker()
              session.speculativeText = nil
            }
          }
        }

        for range in ranges {
          try ensureStreamActive(session, cancellation: activeLease?.cancellation)
          guard let lease = activeLease else { throw LocalSpeechError.cancelled }
          let prefix = SenseVoiceChunker.slice(session.pendingPCM, in: range)
          let segment = try await decodeSingleChunk(
            prefix,
            language: normalizedLang,
            backend: lease.backend,
            cancellation: lease.cancellation
          )
          try ensureStreamActive(session, cancellation: lease.cancellation)

          if !segment.isEmpty {
            let joined = SenseVoiceChunker.joinSegments(session.committedSegments + [segment])
            guard joined.utf8.count <= Self.maxResultBytes else {
              terminateStreamSession(session)
              throw LocalSpeechError.resultTooLarge
            }
            session.committedSegments.append(segment)
          }
          committedBytes = range.upperBound
        }
        completedAll = true
      }

      try ensureStreamActive(session)

      // Speculative trailing-silence decode on a warm Core ML backend:
      // skipped when another turn (such as `isFinal: true` or more audio) is already queued.
      if session.turnWaiters.isEmpty,
         !session.hasQueuedFinal,
         loadedBackend?.engine.isCoreML == true,
         session.speculativeText == nil,
         session.pendingPCM.count >= SenseVoiceChunker.minSpeculativeTailBytes,
         session.pendingPCM.count <= SenseVoiceChunker.maxChunkBytes,
         SenseVoiceChunker.hasTrailingSilence(in: session.pendingPCM)
      {
        let snapshot = session.pendingPCM
        var activeLease: DecodeLease? = try await acquireDecodeLease(
          language: normalizedLang,
          cancellation: session.cancellation
        )
        defer { releaseLease(&activeLease) }

        try ensureStreamActive(session, cancellation: activeLease?.cancellation)
        if let lease = activeLease, lease.backend.engine.isCoreML {
          do {
            let specSegment = try await decodeSingleChunk(
              snapshot,
              language: normalizedLang,
              backend: lease.backend,
              cancellation: lease.cancellation
            )
            try ensureStreamActive(session, cancellation: lease.cancellation)
            if !specSegment.isEmpty {
              let preview = SenseVoiceChunker.joinSegments(session.committedSegments + [specSegment])
              guard preview.utf8.count <= Self.maxResultBytes else {
                terminateStreamSession(session)
                throw LocalSpeechError.resultTooLarge
              }
              session.speculativeText = specSegment
            }
          } catch LocalSpeechError.cancelled {
            throw LocalSpeechError.cancelled
          } catch is CancellationError {
            throw LocalSpeechError.cancelled
          } catch LocalSpeechError.resultTooLarge {
            throw LocalSpeechError.resultTooLarge
          } catch {
            // Optional speculative preview failure: ignore and let final decode retry.
          }
        }
      }

      try ensureStreamActive(session)
      var preview = session.committedSegments
      if let spec = session.speculativeText, !spec.isEmpty {
        preview.append(spec)
      }
      return SenseVoiceChunker.joinSegments(preview)
    }

    // Finalize session while keeping `session` registered in `streamSessions` until `defer`
    // so `cancelChunkedStream` and `releaseNow` can cancel it mid-decode.
    try ensureStreamActive(session)
    var segments = session.committedSegments
    if let spec = session.speculativeText {
      // Every later audible append or language change invalidates this preview before processing.
      // Its byte limit was checked when the preview was produced.
      segments.append(spec)
      return SenseVoiceChunker.joinSegments(segments)
    }

    if SenseVoiceChunker.hasSignal(in: session.pendingPCM) {
      let tailPCM = session.pendingPCM
      let tailRanges = SenseVoiceChunker.splitForBatchDecode(tailPCM)

      var activeLease: DecodeLease? = try await acquireDecodeLease(
        language: normalizedLang,
        cancellation: session.cancellation
      )
      defer { releaseLease(&activeLease) }

      for range in tailRanges {
        try ensureStreamActive(session, cancellation: activeLease?.cancellation)
        guard let lease = activeLease else { throw LocalSpeechError.cancelled }
        let slice = SenseVoiceChunker.slice(tailPCM, in: range)
        let tailText = try await decodeSingleChunk(
          slice,
          language: normalizedLang,
          backend: lease.backend,
          cancellation: lease.cancellation
        )
        try ensureStreamActive(session, cancellation: lease.cancellation)
        if !tailText.isEmpty {
          segments.append(tailText)
          let joined = SenseVoiceChunker.joinSegments(segments)
          guard joined.utf8.count <= Self.maxResultBytes else {
            throw LocalSpeechError.resultTooLarge
          }
        }
      }
    }

    try ensureStreamActive(session)
    let finalTranscript = SenseVoiceChunker.joinSegments(segments)
    guard finalTranscript.utf8.count <= Self.maxResultBytes else {
      throw LocalSpeechError.resultTooLarge
    }
    return finalTranscript
  }

  public func cancelChunkedStream(sessionID: UUID) {
    if let session = streamSessions[sessionID] {
      terminateStreamSession(session)
    }
    touchActivity()
    scheduleIdleEvictionIfIdle()
  }

  // MARK: - Stream Session Serialization

  private func acquireStreamTurn(
    sessionID: UUID,
    isFinal: Bool,
    language: String
  ) async throws -> StreamSession {
    if Task.isCancelled {
      throw LocalSpeechError.cancelled
    }

    let session: StreamSession
    if let existing = streamSessions[sessionID] {
      guard !existing.isTerminated, !existing.cancellation.isExplicitlyCancelled, !existing.hasQueuedFinal else {
        throw LocalSpeechError.cancelled
      }
      session = existing
    } else {
      streamSessionGeneration &+= 1
      let created = StreamSession(
        id: sessionID,
        sessionGeneration: streamSessionGeneration,
        language: language
      )
      streamSessions[sessionID] = created
      session = created
    }

    if isFinal {
      session.hasQueuedFinal = true
    }

    if !session.isRunningTurn {
      session.isRunningTurn = true
      return session
    }

    let waiterID = UUID()
    let sessionGeneration = session.sessionGeneration
    let acquired = await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        if Task.isCancelled || session.isTerminated || session.cancellation.isExplicitlyCancelled {
          if isFinal {
            session.hasQueuedFinal = false
          }
          continuation.resume(returning: false)
          return
        }
        session.turnWaiters.append(
          StreamSession.TurnWaiter(id: waiterID, isFinal: isFinal, continuation: continuation)
        )
      }
    } onCancel: {
      Task { [weak self] in
        await self?.cancelStreamTurnWaiter(
          sessionID: sessionID,
          sessionGeneration: sessionGeneration,
          waiterID: waiterID
        )
      }
    }

    guard acquired else {
      throw LocalSpeechError.cancelled
    }
    return session
  }

  private func cancelStreamTurnWaiter(
    sessionID: UUID,
    sessionGeneration: UInt64,
    waiterID: UUID
  ) {
    guard let session = streamSessions[sessionID],
          session.sessionGeneration == sessionGeneration,
          let index = session.turnWaiters.firstIndex(where: { $0.id == waiterID })
    else {
      return
    }
    let waiter = session.turnWaiters.remove(at: index)
    if waiter.isFinal {
      session.hasQueuedFinal = false
    }
    waiter.continuation.resume(returning: false)
  }

  private func releaseStreamTurn(_ session: StreamSession, finalize: Bool) {
    if finalize || session.isTerminated || session.cancellation.isExplicitlyCancelled {
      terminateStreamSession(session)
      touchActivity()
      scheduleIdleEvictionIfIdle()
      return
    }
    if !session.turnWaiters.isEmpty {
      let next = session.turnWaiters.removeFirst()
      // Direct FIFO handoff: keep `isRunningTurn == true` so new arrivals cannot barge ahead.
      next.continuation.resume(returning: true)
    } else {
      session.isRunningTurn = false
      touchActivity()
      scheduleIdleEvictionIfIdle()
    }
  }

  private func terminateStreamSession(_ session: StreamSession) {
    session.isTerminated = true
    session.isRunningTurn = false
    session.pendingPCM.removeAll(keepingCapacity: false)
    session.committedSegments.removeAll(keepingCapacity: false)
    session.speculativeText = nil
    session.cancellation.cancel()
    if streamSessions[session.id] === session {
      streamSessions.removeValue(forKey: session.id)
    }
    if !session.turnWaiters.isEmpty {
      let pending = session.turnWaiters
      session.turnWaiters.removeAll(keepingCapacity: false)
      for waiter in pending {
        waiter.continuation.resume(returning: false)
      }
    }
  }

  private func ensureStreamActive(
    _ session: StreamSession,
    cancellation: LocalSpeechCancellation? = nil
  ) throws {
    if Task.isCancelled || session.isTerminated || session.cancellation.isExplicitlyCancelled {
      throw LocalSpeechError.cancelled
    }
    if let cancellation, cancellation.isExplicitlyCancelled {
      throw LocalSpeechError.cancelled
    }
    guard streamSessions[session.id] === session else {
      throw LocalSpeechError.cancelled
    }
  }

  // MARK: - Unified Backend Loading & Decode Leasing

  private func prepareBackend(
    language normalizedLang: String,
    cancellation: LocalSpeechCancellation? = nil
  ) async throws -> LoadedBackend {
    let expectedGeneration = loadGeneration
    #if canImport(CoreML)
    var triedCoreMLInThisCall = false
    #endif

    while true {
      if Task.isCancelled || (cancellation?.isCancelled == true) {
        throw LocalSpeechError.cancelled
      }
      guard loadGeneration == expectedGeneration else {
        throw LocalSpeechError.cancelled
      }

      installPendingCoreMLIfReady()

      if let loaded = loadedBackend, loaded.engine.supports(language: normalizedLang) {
        touchActivity()
        scheduleIdleEvictionIfIdle()
        return loaded
      }

      // Never allocate a fresh ~225 MiB backend while an old released backend is still draining.
      if !drainingBackends.isEmpty {
        try await waitForStateChange(expectedGeneration: expectedGeneration, cancellation: cancellation)
        continue
      }

      // Never tear down or switch an ONNX backend while active decodes or pending load waiters claim it.
      // Do not bind the handle across suspension. Other waiters could otherwise
      // retain the old model while a new language is being loaded.
      if !activeDecodes.isEmpty || hasLoadedBackendClaim {
        try await waitForStateChange(expectedGeneration: expectedGeneration, cancellation: cancellation)
        continue
      }

      #if canImport(CoreML)
      if loadedBackend == nil,
         !triedCoreMLInThisCall,
         #available(iOS 17.0, macOS 14.0, *),
         let paths = resolveCoreMLPaths()
      {
        triedCoreMLInThisCall = true
        let hasONNXFallback = isONNXFallbackAvailable()
        let op = startOrReuseCoreMLLoad(paths: paths)
        let timeout: Duration? = hasONNXFallback ? coreMLFallbackTimeout : nil
        let outcome = await waitForLoad(op, timeout: timeout, cancellation: cancellation)

        guard loadGeneration == expectedGeneration else {
          throw LocalSpeechError.cancelled
        }
        switch outcome {
        case .completed(.success):
          continue
        case .completed(.failure(let error)):
          if hasONNXFallback {
            continue
          }
          throw error
        case .timedOut:
          // One-shot bounded timeout expired: fall through to ONNX WITHOUT cancelling `op`
          // so CoreML E5RT compilation finishes cleanly in the background.
          continue
        case .cancelled:
          throw LocalSpeechError.cancelled
        }
      }
      #endif

      // Different languages need separate ONNX handles. Never install one
      // over an in-flight load or over a decode that still owns its handle.
      let op: ModelLoad
      if let inFlight = onnxLoadOp {
        guard inFlight.language == normalizedLang else {
          try await waitForStateChange(expectedGeneration: expectedGeneration, cancellation: cancellation)
          continue
        }
        op = inFlight.op
      } else {
        loadedBackend = nil
        op = try startONNXLoad(language: normalizedLang)
      }
      let outcome = await waitForLoad(op, timeout: nil, cancellation: cancellation)
      guard loadGeneration == expectedGeneration else {
        throw LocalSpeechError.cancelled
      }
      switch outcome {
      case .completed(.success):
        continue
      case .completed(.failure(let error)):
        if loadedBackend?.engine.isCoreML == true { continue }
        throw error
      case .timedOut, .cancelled:
        throw LocalSpeechError.cancelled
      }
    }
  }

  private func waitForLoad(
    _ op: ModelLoad,
    timeout: Duration?,
    cancellation: LocalSpeechCancellation?
  ) async -> ModelLoad.Outcome {
    loadClaims[op.id, default: 0] += 1
    defer {
      releaseLoadClaim(for: op.id)
    }
    return await op.wait(timeout: timeout, cancellation: cancellation)
  }

  private func releaseLoadClaim(for loadID: UUID) {
    guard let remaining = loadClaims[loadID] else { return }
    if remaining <= 1 {
      loadClaims.removeValue(forKey: loadID)
      notifyStateWaiters()
      scheduleIdleEvictionIfIdle()
    } else {
      loadClaims[loadID] = remaining - 1
    }
  }

  private func hasLoadClaim(for backendID: UUID) -> Bool {
    (loadClaims[backendID] ?? 0) > 0
  }

  private var hasLoadedBackendClaim: Bool {
    guard let loadedID = loadedBackend?.id else { return false }
    return hasLoadClaim(for: loadedID)
  }

  private func acquireDecodeLease(
    language normalizedLang: String,
    cancellation: LocalSpeechCancellation
  ) async throws -> DecodeLease {
    try cancellation.check()
    let backend = try await prepareBackend(language: normalizedLang, cancellation: cancellation)
    try cancellation.check()
    guard loadedBackend?.id == backend.id else {
      throw LocalSpeechError.cancelled
    }

    let leaseID = UUID()
    let (effectiveCancellation, unlink) = Self.makeLinkedCancellation(parent: cancellation)
    if effectiveCancellation.isCancelled {
      unlink()
      throw LocalSpeechError.cancelled
    }
    activeDecodes[leaseID] = ActiveDecode(
      backendID: backend.id,
      cancellation: effectiveCancellation
    )
    cancelIdleEviction()
    touchActivity()
    return DecodeLease(
      id: leaseID,
      backend: backend,
      cancellation: effectiveCancellation,
      unlink: unlink
    )
  }

  private func releaseLease(_ lease: inout DecodeLease?) {
    guard let id = lease?.id, let backendID = lease?.backend.id, let unlink = lease?.unlink else {
      return
    }
    lease = nil
    releaseDecodeLease(id: id, backendID: backendID, unlink: unlink)
  }

  private func releaseDecodeLease(
    id: UUID,
    backendID: UUID,
    unlink: @Sendable () -> Void
  ) {
    unlink()
    activeDecodes.removeValue(forKey: id)

    if drainingBackends[backendID] != nil,
       !activeDecodes.values.contains(where: { $0.backendID == backendID })
    {
      drainingBackends.removeValue(forKey: backendID)
    }

    installPendingCoreMLIfReady()
    notifyStateWaiters()
    touchActivity()
    scheduleIdleEvictionIfIdle()
  }

  #if canImport(CoreML)
  @available(iOS 17.0, macOS 14.0, *)
  private func startOrReuseCoreMLLoad(
    paths: SenseVoiceCoreMLBackend.ModelPaths
  ) -> ModelLoad {
    if let existing = coreMLLoadOp { return existing }
    let factory = coreMLBackendFactory
    let op = startLoad(on: coreMLInitQueue) {
      if let factory { return .coreML(try factory()) }
      return .coreML(try SenseVoiceCoreMLBackend(paths: paths))
    }
    coreMLLoadOp = op
    return op
  }
  #endif

  private func installPendingCoreMLIfReady() {
    #if canImport(CoreML)
    guard let pending = pendingCoreMLBackend else { return }
    guard pending.generation == loadGeneration else {
      pendingCoreMLBackend = nil
      return
    }
    guard activeDecodes.isEmpty, drainingBackends.isEmpty, onnxLoadOp == nil else {
      return
    }
    pendingCoreMLBackend = nil
    // Release any resident ONNX C handle first so engines never overlap on switch.
    loadedBackend = nil
    loadedBackend = LoadedBackend(id: pending.id, generation: pending.generation, engine: .coreML(pending.backend))
    touchActivity()
    scheduleIdleEvictionIfIdle()
    #endif
  }

  private func startONNXLoad(language: String) throws -> ModelLoad {
    #if canImport(SherpaOnnxC)
    guard let files = resolveONNXModelFiles() else {
      throw LocalSpeechError.modelMissing
    }
    let factory = onnxBackendFactory
    let threads = Self.adaptiveThreadCount()
    #else
    guard let factory = onnxBackendFactory else {
      throw LocalSpeechError.runtimeUnavailable
    }
    guard resolveONNXModelFiles() != nil else {
      throw LocalSpeechError.modelMissing
    }
    #endif

    let op = startLoad(on: onnxInitQueue) {
      #if canImport(SherpaOnnxC)
      let handle: any SenseVoiceONNXHandle
      if let factory {
        handle = try factory(language)
      } else {
        handle = try Self.createSherpaONNXHandle(files: files, language: language, threads: threads)
      }
      #else
      let handle = try factory(language)
      #endif
      guard handle.language == language else { throw LocalSpeechError.initializationFailed }
      return .onnx(handle)
    }
    onnxLoadOp = (language, op)
    return op
  }

  /// A load always has one consumer. The queue transfers its result into a
  /// single-use box before any completion can run. Returning from releaseAndWait
  /// therefore never depends on when GCD discards the closure or a waiter resumes.
  private func startLoad(
    on queue: DispatchQueue,
    build: @escaping @Sendable () throws -> LoadedEngine
  ) -> ModelLoad {
    let op = ModelLoad(generation: loadGeneration)
    activeLoads[op.id] = op
    cancelIdleEviction()
    touchActivity()
    Task { [weak self] in
      let transfer: OneShotBox<Result<LoadedEngine, Error>> = await withCheckedContinuation { receipt in
        queue.async {
          let box: OneShotBox<Result<LoadedEngine, Error>> = autoreleasepool {
            OneShotBox(Result {
              try op.cancellation.check()
              let engine = try build()
              try op.cancellation.check()
              return engine
            })
          }
          receipt.resume(returning: box)
        }
      }
      await self?.finishLoad(op, transfer: transfer)
    }
    return op
  }

  private func finishLoad(
    _ op: ModelLoad,
    transfer: OneShotBox<Result<LoadedEngine, Error>>
  ) {
    defer {
      activeLoads.removeValue(forKey: op.id)
      notifyStateWaiters()
      scheduleIdleEvictionIfIdle()
    }
    #if canImport(CoreML)
    if coreMLLoadOp === op { coreMLLoadOp = nil }
    #endif
    if onnxLoadOp?.op === op { onnxLoadOp = nil }
    let result = transfer.take()
    guard op.generation == loadGeneration, let result else {
      op.cancel()
      return
    }
    if case .success(let engine) = result {
      switch engine {
      #if canImport(CoreML)
      case .coreML(let backend):
        pendingCoreMLBackend = (id: op.id, generation: op.generation, backend: backend)
      #endif
      case .onnx:
        if !hasPendingCoreML, loadedBackend == nil, activeDecodes.isEmpty, drainingBackends.isEmpty {
          loadedBackend = LoadedBackend(id: op.id, generation: op.generation, engine: engine)
          touchActivity()
        }
      }
    }
    installPendingCoreMLIfReady()
    op.complete(result.map { _ in () })
  }

  #if canImport(SherpaOnnxC)
  private static func createSherpaONNXHandle(
    files: ONNXModelFiles,
    language: String,
    threads: Int32
  ) throws -> SherpaONNXRecognizerHandle {
    let pointer: OpaquePointer? = files.model.path.withCString { modelPath in
      files.tokens.path.withCString { tokensPath in
        language.withCString { languageCode in
          "cpu".withCString { provider in
            "greedy_search".withCString { decoding in
              var config = SherpaOnnxOfflineRecognizerConfig()
              config.feat_config.sample_rate = Int32(SenseVoiceChunker.sampleRate)
              config.feat_config.feature_dim = 80
              config.model_config.sense_voice.model = modelPath
              config.model_config.sense_voice.language = languageCode
              config.model_config.sense_voice.use_itn = 1
              config.model_config.tokens = tokensPath
              config.model_config.num_threads = threads
              config.model_config.provider = provider
              config.decoding_method = decoding
              config.max_active_paths = 4
              config.lm_config.scale = 1.0
              return SherpaOnnxCreateOfflineRecognizer(&config)
            }
          }
        }
      }
    }
    guard let pointer else {
      throw LocalSpeechError.initializationFailed
    }
    return SherpaONNXRecognizerHandle(pointer: pointer, language: language)
  }
  #endif

  // MARK: - Actor State Waiters

  private func notifyStateWaiters() {
    guard !stateWaiters.isEmpty else { return }
    let pending = Array(stateWaiters.values)
    stateWaiters.removeAll(keepingCapacity: false)
    for continuation in pending {
      continuation.resume(returning: true)
    }
  }

  private func cancelStateWaiter(id: UUID) {
    if let continuation = stateWaiters.removeValue(forKey: id) {
      continuation.resume(returning: false)
    }
  }

  private func waitForStateChange(
    expectedGeneration: UInt64,
    cancellation: LocalSpeechCancellation? = nil
  ) async throws {
    if Task.isCancelled || loadGeneration != expectedGeneration || (cancellation?.isCancelled == true) {
      throw LocalSpeechError.cancelled
    }
    let waiterID = UUID()
    let cancelHandlerID = cancellation?.addCancelHandler { [weak self] in
      guard let runtime = self else { return }
      Task {
        await runtime.cancelStateWaiter(id: waiterID)
      }
    }
    defer {
      if let cancelHandlerID {
        cancellation?.removeCancelHandler(cancelHandlerID)
      }
    }
    let resumed = await withTaskCancellationHandler {
      await withCheckedContinuation { continuation in
        if Task.isCancelled || loadGeneration != expectedGeneration || (cancellation?.isCancelled == true) {
          continuation.resume(returning: false)
          return
        }
        stateWaiters[waiterID] = continuation
      }
    } onCancel: {
      Task { [weak self] in
        await self?.cancelStateWaiter(id: waiterID)
      }
    }
    if !resumed || Task.isCancelled || loadGeneration != expectedGeneration || (cancellation?.isCancelled == true) {
      throw LocalSpeechError.cancelled
    }
  }

  private func waitForStateChangeUnconditionally() async {
    let waiterID = UUID()
    _ = await withCheckedContinuation { continuation in
      stateWaiters[waiterID] = continuation
    }
  }

  // MARK: - Decode Execution

  private static func makeLinkedCancellation(
    parent: LocalSpeechCancellation
  ) -> (token: LocalSpeechCancellation, unlink: @Sendable () -> Void) {
    let child = LocalSpeechCancellation()
    let handlerID = parent.addCancelHandler {
      child.cancel()
    }
    let unlink: @Sendable () -> Void = {
      if let handlerID {
        parent.removeCancelHandler(handlerID)
      }
    }
    return (child, unlink)
  }

  private func decodeSingleChunk(
    _ pcm: Data,
    language: String,
    backend: LoadedBackend,
    cancellation: LocalSpeechCancellation
  ) async throws -> String {
    try cancellation.check()
    guard SenseVoiceChunker.hasSignal(in: pcm) else { return "" }
    let engineBox = OneShotBox(backend.engine)
    let queue = decodeQueue
    let (chunkCancellation, unlink) = Self.makeLinkedCancellation(parent: cancellation)
    defer { unlink() }

    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { continuation in
        queue.async {
          let result: Result<String, Error> = autoreleasepool {
            guard let engine = engineBox.take() else {
              return .failure(LocalSpeechError.cancelled)
            }
            do {
              try chunkCancellation.check()
              switch engine {
              #if canImport(CoreML)
              case .coreML(let handle):
                return .success(
                  try withExtendedLifetime(handle) {
                    try handle.decode(pcmData: pcm, language: language, cancellation: chunkCancellation)
                  }
                )
              #endif
              case .onnx(let handle):
                return .success(
                  try withExtendedLifetime(handle) {
                    try handle.decode(pcmData: pcm, cancellation: chunkCancellation)
                  }
                )
              }
            } catch {
              return .failure(error)
            }
          }
          continuation.resume(with: result)
        }
      }
    } onCancel: {
      chunkCancellation.cancel()
    }
  }

  // MARK: - Model Path Resolution & Idle Eviction

  #if canImport(CoreML)
  @available(iOS 17.0, macOS 14.0, *)
  private func resolveCoreMLPaths() -> SenseVoiceCoreMLBackend.ModelPaths? {
    var candidates: [URL] = []
    if let downloadedModelDirectory,
       SenseVoiceModelManager.isVerifiedInstall(at: downloadedModelDirectory, format: .coreMLANE) {
      candidates.append(downloadedModelDirectory)
    }
    if let bundleCoreMLDirectory {
      candidates.append(bundleCoreMLDirectory)
    }
    if let bundleModelDirectory {
      candidates.append(bundleModelDirectory)
    }
    return SenseVoiceCoreMLBackend.resolveModelPaths(in: candidates)
  }
  #endif

  private func resolveCoreMLDirectory() -> URL? {
    #if canImport(CoreML)
    if #available(iOS 17.0, macOS 14.0, *) {
      return resolveCoreMLPaths()?.directory
    }
    #endif
    return nil
  }

  private func resolveONNXModelFiles() -> ONNXModelFiles? {
    let fm = FileManager.default
    var candidates: [URL] = []
    if let downloadedModelDirectory,
       SenseVoiceModelManager.isVerifiedInstall(at: downloadedModelDirectory, format: .onnxINT8) {
      candidates.append(downloadedModelDirectory)
    }
    if let bundleModelDirectory {
      candidates.append(bundleModelDirectory)
    }

    for directory in candidates {
      let model = directory.appendingPathComponent(Self.modelFilename)
      let tokens = directory.appendingPathComponent(Self.tokensFilename)
      guard fm.fileExists(atPath: model.path),
            fm.fileExists(atPath: tokens.path),
            let modelSize = (try? fm.attributesOfItem(atPath: model.path)[.size] as? NSNumber)?.int64Value,
            modelSize > 1_000_000
      else {
        continue
      }
      return ONNXModelFiles(directory: directory, model: model, tokens: tokens)
    }
    return nil
  }

  private func isONNXFallbackAvailable() -> Bool {
    if onnxBackendFactory != nil {
      return resolveONNXModelFiles() != nil
    }
    #if canImport(SherpaOnnxC)
    return resolveONNXModelFiles() != nil
    #else
    return false
    #endif
  }

  private func touchActivity() {
    lastActivityInstant = clock.now
  }

  private func cancelIdleEviction() {
    idleTimerToken &+= 1
    idleEvictionTask?.cancel()
    idleEvictionTask = nil
  }

  private var isIdleForEviction: Bool {
    loadedBackend != nil
      && activeDecodes.isEmpty
      && !hasLoadedBackendClaim
      && drainingBackends.isEmpty
      && streamSessions.isEmpty
      && !hasInFlightLoad
      && !hasPendingCoreML
  }

  private func scheduleIdleEvictionIfIdle(after customDelay: Duration? = nil) {
    cancelIdleEviction()
    guard isIdleForEviction else {
      return
    }
    let token = idleTimerToken
    let delay = customDelay ?? Duration.seconds(idleTimeoutSeconds)
    idleEvictionTask = Task { [weak self] in
      do {
        try await Task.sleep(for: delay)
      } catch {
        return
      }
      await self?.evictIdleBackend(token: token)
    }
  }

  private func evictIdleBackend(token: UInt64) {
    guard idleTimerToken == token else { return }
    idleEvictionTask = nil
    guard isIdleForEviction else {
      return
    }
    let timeout = Duration.seconds(idleTimeoutSeconds)
    let tolerance = Duration.seconds(min(0.05, idleTimeoutSeconds * 0.05))
    let elapsed = lastActivityInstant.duration(to: clock.now)
    if elapsed + tolerance >= timeout {
      loadGeneration &+= 1
      loadedBackend = nil
      loadClaims.removeAll(keepingCapacity: false)
      notifyStateWaiters()
    } else {
      let remaining = max(Duration.milliseconds(10), timeout - elapsed)
      scheduleIdleEvictionIfIdle(after: remaining)
    }
  }

  /// Detects when SenseVoice `"auto"` LID hallucinated Korean/Japanese or returned empty on audible
  /// speech for a device whose preferred languages are Chinese/English.
  public static func shouldRetryAutoWithChineseFallback(
    transcript: String,
    pcmData: Data,
    preferredLanguages: [String] = Locale.preferredLanguages
  ) -> Bool {
    let trimmed = transcript.trimmingCharacters(in: .whitespacesAndNewlines)
    let prefersJaOrKo = preferredLanguages.prefix(2).contains { lang in
      let lower = lang.lowercased()
      return lower.hasPrefix("ja") || lower.hasPrefix("ko")
    }
    if trimmed.isEmpty {
      let rms = SenseVoiceChunker.rmsEnergy(of: pcmData, range: 0..<pcmData.count)
      return rms > 0.010
    }
    if !prefersJaOrKo {
      var nonCjkAsianCount = 0
      var letterCount = 0
      for scalar in trimmed.unicodeScalars {
        let v = scalar.value
        let isHangul = (0xAC00...0xD7AF).contains(v) || (0x1100...0x11FF).contains(v) || (0x3130...0x318F).contains(v)
        let isKana = (0x3040...0x30FF).contains(v)
        if isHangul || isKana {
          nonCjkAsianCount += 1
          letterCount += 1
        } else if CharacterSet.letters.contains(scalar) {
          letterCount += 1
        }
      }
      if letterCount > 0 && nonCjkAsianCount * 3 >= letterCount {
        return true
      }
    }
    return false
  }

  #if canImport(SherpaOnnxC)
  private static func adaptiveThreadCount() -> Int32 {
    let cores = ProcessInfo.processInfo.activeProcessorCount
    return Int32(min(4, max(2, cores / 2)))
  }
  #endif

  private static func normalizeLanguage(_ raw: String) -> String {
    let lower = raw.trimmingCharacters(in: .whitespacesAndNewlines).lowercased()
    if lower.isEmpty || lower == "auto" { return "auto" }
    if lower.hasPrefix("yue") || lower == "zh-hk" || lower == "zh-hant-hk" { return "yue" }
    if lower.hasPrefix("zh") { return "zh" }
    if lower.hasPrefix("en") { return "en" }
    if lower.hasPrefix("ja") { return "ja" }
    if lower.hasPrefix("ko") { return "ko" }
    return "auto"
  }
}

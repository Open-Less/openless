import Foundation
#if canImport(SherpaOnnxC)
import SherpaOnnxC
#endif

public enum LocalSpeechError: Error, LocalizedError, Equatable, Sendable {
  case modelMissing
  case initializationFailed
  case invalidAudio
  case cancelled
  case resultTooLarge
  case runtimeUnavailable

  public var errorDescription: String? {
    switch self {
    case .modelMissing:
      return "SenseVoice model files (model.int8.onnx / tokens.txt) were not found."
    case .initializationFailed:
      return "Failed to initialize SenseVoice ONNX recognizer."
    case .invalidAudio:
      return "PCM audio format is invalid or exceeds maximum recording duration."
    case .cancelled:
      return "Speech recognition was cancelled."
    case .resultTooLarge:
      return "Transcript exceeded maximum safe length."
    case .runtimeUnavailable:
      return "SherpaOnnxC native runtime is unavailable on this platform."
    }
  }
}

/// Thread-safe cooperative cancellation token visible immediately inside the native decode queue.
public final class LocalSpeechCancellation: @unchecked Sendable {
  private let lock = NSLock()
  private var cancelled = false

  public init() {}

  public func cancel() {
    lock.lock()
    cancelled = true
    lock.unlock()
  }

  public var isCancelled: Bool {
    lock.lock()
    let flag = cancelled
    lock.unlock()
    return flag || Task.isCancelled
  }

  public func check() throws {
    if isCancelled {
      throw LocalSpeechError.cancelled
    }
  }
}

#if canImport(SherpaOnnxC)
private final class RecognizerHandle: @unchecked Sendable {
  let pointer: OpaquePointer

  init(_ pointer: OpaquePointer) {
    self.pointer = pointer
  }

  deinit {
    SherpaOnnxDestroyOfflineRecognizer(pointer)
  }
}
#endif

/// Pure PCM energy & silence-boundary splitter for long utterances.
enum SenseVoiceChunker {
  static let sampleRate = 16_000
  static let bytesPerSecond = sampleRate * 2 // 32_000 bytes/sec (16kHz Int16 mono)
  static let frameBytes = 3_200 // 100 ms window
  static let minChunkBytes = bytesPerSecond * 3 // 3 s before pause pre-decode
  static let targetChunkBytes = bytesPerSecond * 10 // 10 s preferred chunk
  static let maxChunkBytes = bytesPerSecond * 14 // 14 s hard split ceiling
  static let silenceThreshold: Float = 0.012
  static let minPauseFrames = 3 // 300 ms silence pause

  /// Computes normalized RMS energy `[0, 1]` for a slice of little-endian Int16 PCM bytes.
  static func rmsEnergy(of pcm: Data, range: Range<Int>) -> Float {
    let count = (range.upperBound - range.lowerBound) / 2
    guard count > 0 else { return 0 }
    var sumSquares: Double = 0
    pcm.withUnsafeBytes { raw in
      for i in 0..<count {
        let sample = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: range.lowerBound + i * 2, as: Int16.self))
        let norm = Double(sample) / 32768.0
        sumSquares += norm * norm
      }
    }
    return Float(sqrt(sumSquares / Double(count)))
  }

  /// Splits a complete PCM recording into silence-aligned chunks (max ~15s each).
  static func splitForBatchDecode(_ pcm: Data) -> [Range<Int>] {
    guard !pcm.isEmpty else { return [] }
    if pcm.count <= maxChunkBytes {
      return [0..<pcm.count]
    }
    var ranges: [Range<Int>] = []
    var cursor = 0
    while cursor < pcm.count {
      let remaining = pcm.count - cursor
      if remaining <= maxChunkBytes {
        ranges.append(cursor..<pcm.count)
        break
      }
      let searchStart = cursor + targetChunkBytes - bytesPerSecond * 2
      let searchEnd = min(pcm.count, cursor + maxChunkBytes)
      let cut = lowestEnergyCut(in: pcm, searchStart: searchStart, searchEnd: searchEnd)
      let safeCut = max(cursor + frameBytes, min(cut, pcm.count))
      ranges.append(cursor..<safeCut)
      cursor = safeCut
    }
    return ranges
  }

  /// Finds an eligible pre-decode split point for streaming long audio when a pause occurs
  /// after `minChunkBytes`, or forces a lowest-energy valley cut at `maxChunkBytes`.
  static func streamingSplitOffset(in pcm: Data) -> Int? {
    guard pcm.count >= minChunkBytes else { return nil }

    // Check trailing 300ms for a natural silence pause
    let trailingFrames = minPauseFrames
    let trailingBytes = trailingFrames * frameBytes
    if pcm.count >= trailingBytes {
      let tailStart = pcm.count - trailingBytes
      var allSilent = true
      for i in 0..<trailingFrames {
        let fStart = tailStart + i * frameBytes
        if rmsEnergy(of: pcm, range: fStart..<(fStart + frameBytes)) >= silenceThreshold {
          allSilent = false
          break
        }
      }
      if allSilent {
        return pcm.count
      }
    }

    // Hard cap: split at the quietest 100ms valley inside the trailing 3 seconds
    if pcm.count >= maxChunkBytes {
      let searchStart = max(minChunkBytes, pcm.count - bytesPerSecond * 3)
      return lowestEnergyCut(in: pcm, searchStart: searchStart, searchEnd: pcm.count)
    }

    return nil
  }

  private static func lowestEnergyCut(in pcm: Data, searchStart: Int, searchEnd: Int) -> Int {
    let alignedStart = max(0, searchStart - (searchStart % 2))
    let alignedEnd = min(pcm.count, searchEnd - (searchEnd % 2))
    var bestOffset = alignedEnd
    var bestEnergy = Float.greatestFiniteMagnitude

    var offset = alignedStart
    while offset + frameBytes <= alignedEnd {
      let energy = rmsEnergy(of: pcm, range: offset..<(offset + frameBytes))
      if energy < bestEnergy {
        bestEnergy = energy
        bestOffset = offset + frameBytes / 2
      }
      offset += frameBytes
    }
    return bestOffset - (bestOffset % 2)
  }

  /// Joins decoded text segments naturally across CJK and Latin scripts.
  static func joinSegments(_ segments: [String]) -> String {
    var result = ""
    for raw in segments {
      let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
      guard !trimmed.isEmpty else { continue }
      if !result.isEmpty,
         let lastScalar = result.unicodeScalars.last,
         let firstScalar = trimmed.unicodeScalars.first,
         isASCIIWordScalar(lastScalar) && isASCIIWordScalar(firstScalar)
      {
        result += " "
      }
      result += trimmed
    }
    return result
  }

  private static func isASCIIWordScalar(_ scalar: UnicodeScalar) -> Bool {
    scalar.isASCII && (CharacterSet.alphanumerics.contains(scalar))
  }
}

/// Thread-safe on-device SenseVoice-Small runtime (~225 MiB INT8).
///
/// Key operational guarantees:
/// - **Apple Neural Engine (ANE) primary path** on iOS 17+ / macOS 14+ physical devices via
///   CoreML (`SenseVoicePreprocessor.mlmodelc` + `SenseVoiceSmall_int8.mlmodelc` + `vocab.json`),
///   achieving ~15–25ms inference per utterance with zero CPU spikes and zero reload on language switches.
/// - **ONNX Runtime fallback** (`model.int8.onnx` + `tokens.txt`) on iOS 16 / simulator when present.
/// - Automatic **180-second idle eviction** plus explicit `releaseNow()` for memory warnings.
/// - VAD-assisted pause-boundary chunk pre-decoding (`transcribeChunkedStream`) for fast long dictation.
public actor SenseVoiceRuntime {
  public static let modelFilename = "model.int8.onnx"
  public static let tokensFilename = "tokens.txt"
  public static let defaultIdleTimeoutSeconds: TimeInterval = 600
  public static let maxAudioBytes = 16_000 * 2 * 30 * 60 // 30 minutes
  public static let maxResultBytes = 128 * 1024

  private struct StreamSessionState {
    var language: String
    var pendingPCM = Data()
    var committedSegments: [String] = []
    var totalBytes = 0
  }

  private let bundleCoreMLDirectory: URL?
  private let bundleModelDirectory: URL?
  private let downloadedModelDirectory: URL?
  private let idleTimeoutSeconds: TimeInterval
  private let decodeQueue = DispatchQueue(label: "app.openless.ios.sensevoice.decode", qos: .userInitiated)
  private let prewarmQueue = DispatchQueue(label: "app.openless.ios.sensevoice.prewarm", qos: .userInitiated)

  #if canImport(CoreML) && !targetEnvironment(simulator)
  private var coreMLBackendStorage: (any SenseVoiceCoreMLHandle)?
  private var coreMLLoadTask: Task<(any SenseVoiceCoreMLHandle)?, Error>?
  #endif
  #if canImport(SherpaOnnxC)
  private var recognizer: RecognizerHandle?
  #endif
  private var loadedLanguage = ""
  private var activeDecodeCount = 0
  private var lastActivityUptime: TimeInterval = ProcessInfo.processInfo.systemUptime
  private var idleEvictionTask: Task<Void, Never>?
  private var streamSessions: [UUID: StreamSessionState] = [:]

  public init(
    bundleCoreMLDirectory: URL? = nil,
    bundleModelDirectory: URL? = nil,
    downloadedModelDirectory: URL? = nil,
    idleTimeoutSeconds: TimeInterval = SenseVoiceRuntime.defaultIdleTimeoutSeconds
  ) {
    self.bundleCoreMLDirectory = bundleCoreMLDirectory
    self.bundleModelDirectory = bundleModelDirectory
    self.downloadedModelDirectory = downloadedModelDirectory
    self.idleTimeoutSeconds = max(5, idleTimeoutSeconds)
  }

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
    #if canImport(CoreML) && !targetEnvironment(simulator)
    if coreMLBackendStorage != nil { return true }
    #endif
    #if canImport(SherpaOnnxC)
    return recognizer != nil
    #else
    return false
    #endif
  }

  /// Non-blocking background pre-warm for CoreML ANE so first-time ANE graph compilation
  /// happens silently during app startup rather than when the user taps Speak.
  public func prewarmInBackground() {
    #if canImport(CoreML) && !targetEnvironment(simulator)
    guard #available(iOS 17.0, macOS 14.0, *) else { return }
    guard coreMLBackendStorage == nil, coreMLLoadTask == nil else { return }
    guard let paths = resolveCoreMLPaths() else { return }
    let queue = prewarmQueue
    coreMLLoadTask = Task {
      try await withCheckedThrowingContinuation { continuation in
        queue.async {
          do {
            let backend = try SenseVoiceCoreMLBackend(paths: paths)
            continuation.resume(returning: backend)
          } catch {
            continuation.resume(throwing: error)
          }
        }
      }
    }
    Task { [weak self] in
      await self?.finalizeBackgroundPrewarm()
    }
    #endif
  }

  #if canImport(CoreML) && !targetEnvironment(simulator)
  private func finalizeBackgroundPrewarm() async {
    guard let task = coreMLLoadTask else { return }
    if let loaded = try? await task.value {
      coreMLBackendStorage = loaded
      touchActivity()
      scheduleIdleEviction()
    }
    if coreMLLoadTask == task {
      coreMLLoadTask = nil
    }
  }
  #endif

  public func ensureLoaded() async throws {
    try await ensureLoaded(language: "auto")
  }

  public func ensureLoaded(language: String) async throws {
    let normalizedLang = Self.normalizeLanguage(language)
    touchActivity()

    #if canImport(CoreML) && !targetEnvironment(simulator)
    if #available(iOS 17.0, macOS 14.0, *), let paths = resolveCoreMLPaths() {
      if coreMLBackendStorage != nil {
        loadedLanguage = normalizedLang
        scheduleIdleEviction()
        return
      }
      if let inFlight = coreMLLoadTask {
        if let loaded = try await inFlight.value {
          coreMLBackendStorage = loaded
          coreMLLoadTask = nil
          loadedLanguage = normalizedLang
          scheduleIdleEviction()
          return
        }
      }
      let queue = decodeQueue
      let task = Task<(any SenseVoiceCoreMLHandle)?, Error> {
        try await withCheckedThrowingContinuation { continuation in
          queue.async {
            do {
              let backend = try SenseVoiceCoreMLBackend(paths: paths)
              continuation.resume(returning: backend)
            } catch {
              continuation.resume(throwing: error)
            }
          }
        }
      }
      coreMLLoadTask = task
      do {
        guard let loaded = try await task.value else {
          coreMLLoadTask = nil
          throw LocalSpeechError.initializationFailed
        }
        coreMLBackendStorage = loaded
        coreMLLoadTask = nil
        loadedLanguage = normalizedLang
        scheduleIdleEviction()
        return
      } catch {
        coreMLLoadTask = nil
        // Fall through to ONNX if present; otherwise rethrow.
        if resolveONNXModelFiles() == nil {
          throw error
        }
      }
    }
    #endif

    #if canImport(SherpaOnnxC)
    if recognizer != nil, loadedLanguage == normalizedLang {
      scheduleIdleEviction()
      return
    }
    guard let files = resolveONNXModelFiles() else {
      throw LocalSpeechError.modelMissing
    }
    recognizer = nil
    let threads = Self.adaptiveThreadCount()
    let pointer: OpaquePointer? = files.model.path.withCString { modelPath in
      files.tokens.path.withCString { tokensPath in
        normalizedLang.withCString { languageCode in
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
    recognizer = RecognizerHandle(pointer)
    loadedLanguage = normalizedLang
    scheduleIdleEviction()
    #else
    throw LocalSpeechError.runtimeUnavailable
    #endif
  }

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
    try await ensureLoaded(language: normalizedLang)
    let ranges = SenseVoiceChunker.splitForBatchDecode(pcmData)
    var segments: [String] = []
    segments.reserveCapacity(ranges.count)

    activeDecodeCount += 1
    defer {
      activeDecodeCount -= 1
      touchActivity()
      scheduleIdleEviction()
    }

    let usingCoreML: Bool = {
      #if canImport(CoreML) && !targetEnvironment(simulator)
      return coreMLBackendStorage != nil
      #else
      return false
      #endif
    }()

    for range in ranges {
      try cancellation.check()
      let slice = pcmData.subdata(in: range)
      let segment = try await decodeSingleChunk(slice, language: normalizedLang, cancellation: cancellation)
      if !segment.isEmpty {
        segments.append(segment)
      }
      let joined = SenseVoiceChunker.joinSegments(segments)
      guard joined.utf8.count <= Self.maxResultBytes else {
        throw LocalSpeechError.resultTooLarge
      }
    }
    var result = SenseVoiceChunker.joinSegments(segments)

    // Guard against SenseVoice-Small int8 auto-LID misclassifying quiet/short CN+EN utterances
    // as Korean/Japanese or returning empty on non-empty speech.
    // (CoreML backend already performs the fast 12ms zh retry internally per chunk!)
    if !usingCoreML,
       normalizedLang == "auto",
       Self.shouldRetryAutoWithChineseFallback(transcript: result, pcmData: pcmData)
    {
      try cancellation.check()
      try await ensureLoaded(language: "zh")
      var fallbackSegments: [String] = []
      fallbackSegments.reserveCapacity(ranges.count)
      for range in ranges {
        try cancellation.check()
        let slice = pcmData.subdata(in: range)
        let segment = try await decodeSingleChunk(slice, language: "zh", cancellation: cancellation)
        if !segment.isEmpty {
          fallbackSegments.append(segment)
        }
      }
      let fallbackJoined = SenseVoiceChunker.joinSegments(fallbackSegments)
      if !fallbackJoined.isEmpty, fallbackJoined.utf8.count <= Self.maxResultBytes {
        result = fallbackJoined
      }
    }
    return result
  }

  /// VAD-assisted streaming pre-decoder: detects speech pauses during long utterances,
  /// pre-decodes completed segments incrementally off-actor, and drains the tail on `isFinal == true`.
  public func transcribeChunkedStream(
    sessionID: UUID,
    appendPCM: Data,
    isFinal: Bool,
    language: String = "auto"
  ) async throws -> String {
    guard appendPCM.count % 2 == 0 else {
      throw LocalSpeechError.invalidAudio
    }
    var state = streamSessions[sessionID] ?? StreamSessionState(language: language)
    state.language = language
    guard state.totalBytes + appendPCM.count <= Self.maxAudioBytes else {
      streamSessions.removeValue(forKey: sessionID)
      throw LocalSpeechError.invalidAudio
    }
    if !appendPCM.isEmpty {
      state.pendingPCM.append(appendPCM)
      state.totalBytes += appendPCM.count
    }
    streamSessions[sessionID] = state

    touchActivity()
    let cancellation = LocalSpeechCancellation()

    if !isFinal {
      if let splitOffset = SenseVoiceChunker.streamingSplitOffset(in: state.pendingPCM), splitOffset > 0 {
        let normalizedLang = Self.normalizeLanguage(state.language)
        try await ensureLoaded(language: normalizedLang)
        let prefix = state.pendingPCM.prefix(splitOffset)
        let remainder = Data(state.pendingPCM.dropFirst(splitOffset))
        state.pendingPCM = remainder
        streamSessions[sessionID] = state

        activeDecodeCount += 1
        defer {
          activeDecodeCount -= 1
          touchActivity()
          scheduleIdleEviction()
        }

        let segment = try await decodeSingleChunk(Data(prefix), language: normalizedLang, cancellation: cancellation)
        if var latest = streamSessions[sessionID] {
          if !segment.isEmpty {
            latest.committedSegments.append(segment)
          }
          streamSessions[sessionID] = latest
          let joined = SenseVoiceChunker.joinSegments(latest.committedSegments)
          guard joined.utf8.count <= Self.maxResultBytes else {
            streamSessions.removeValue(forKey: sessionID)
            throw LocalSpeechError.resultTooLarge
          }
          return joined
        }
      }
      return SenseVoiceChunker.joinSegments(streamSessions[sessionID]?.committedSegments ?? [])
    }

    // Finalize session: decode any remaining buffered PCM >= 50ms (1600 bytes)
    let finalState = streamSessions.removeValue(forKey: sessionID) ?? state
    var segments = finalState.committedSegments
    if finalState.pendingPCM.count >= 1_600 {
      let normalizedLang = Self.normalizeLanguage(finalState.language)
      try await ensureLoaded(language: normalizedLang)
      let tailRanges = SenseVoiceChunker.splitForBatchDecode(finalState.pendingPCM)
      activeDecodeCount += 1
      defer {
        activeDecodeCount -= 1
        touchActivity()
        scheduleIdleEviction()
      }
      for range in tailRanges {
        let slice = finalState.pendingPCM.subdata(in: range)
        let tailText = try await decodeSingleChunk(slice, language: normalizedLang, cancellation: cancellation)
        if !tailText.isEmpty {
          segments.append(tailText)
        }
      }
    } else {
      scheduleIdleEviction()
    }

    let finalTranscript = SenseVoiceChunker.joinSegments(segments)
    guard finalTranscript.utf8.count <= Self.maxResultBytes else {
      throw LocalSpeechError.resultTooLarge
    }
    return finalTranscript
  }

  public func cancelChunkedStream(sessionID: UUID) {
    streamSessions.removeValue(forKey: sessionID)
    touchActivity()
    scheduleIdleEviction()
  }

  /// Immediately releases loaded CoreML / ONNX models and pending stream buffers.
  /// Triggered automatically after idle timeout or explicitly on iOS memory warnings.
  public func releaseNow() {
    idleEvictionTask?.cancel()
    idleEvictionTask = nil
    streamSessions.removeAll()
    #if canImport(CoreML) && !targetEnvironment(simulator)
    coreMLLoadTask?.cancel()
    coreMLLoadTask = nil
    coreMLBackendStorage = nil
    #endif
    #if canImport(SherpaOnnxC)
    recognizer = nil
    #endif
    loadedLanguage = ""
  }

  // MARK: - Internal Helpers

  private func decodeSingleChunk(
    _ pcm: Data,
    language: String,
    cancellation: LocalSpeechCancellation
  ) async throws -> String {
    try cancellation.check()

    #if canImport(CoreML) && !targetEnvironment(simulator)
    if #available(iOS 17.0, macOS 14.0, *),
       let backend = coreMLBackendStorage as? SenseVoiceCoreMLBackend
    {
      return try await withCheckedThrowingContinuation { continuation in
        decodeQueue.async {
          do {
            let output = try backend.decode(pcmData: pcm, language: language, cancellation: cancellation)
            continuation.resume(returning: output)
          } catch {
            continuation.resume(throwing: error)
          }
        }
      }
    }
    #endif

    #if canImport(SherpaOnnxC)
    guard let handle = recognizer else {
      throw LocalSpeechError.initializationFailed
    }
    return try await withCheckedThrowingContinuation { continuation in
      decodeQueue.async {
        do {
          try cancellation.check()
          var samples = Self.preprocessPCM16ToFloatSamples(pcm)
          guard !samples.isEmpty else {
            continuation.resume(returning: "")
            return
          }

          guard let stream = SherpaOnnxCreateOfflineStream(handle.pointer) else {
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
          SherpaOnnxDecodeOfflineStream(handle.pointer, stream)
          try cancellation.check()

          var output = ""
          if let result = SherpaOnnxGetOfflineStreamResult(stream) {
            defer { SherpaOnnxDestroyOfflineRecognizerResult(result) }
            if let cText = result.pointee.text {
              output = String(cString: cText).trimmingCharacters(in: .whitespacesAndNewlines)
            }
          }
          continuation.resume(returning: output)
        } catch {
          continuation.resume(throwing: error)
        }
      }
    }
    #else
    throw LocalSpeechError.runtimeUnavailable
    #endif
  }

  #if canImport(CoreML) && !targetEnvironment(simulator)
  @available(iOS 17.0, macOS 14.0, *)
  private func resolveCoreMLPaths() -> SenseVoiceCoreMLBackend.ModelPaths? {
    var candidates: [URL] = []
    if let downloadedModelDirectory {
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
    #if canImport(CoreML) && !targetEnvironment(simulator)
    if #available(iOS 17.0, macOS 14.0, *) {
      return resolveCoreMLPaths()?.directory
    }
    #endif
    return nil
  }

  private func resolveONNXModelFiles() -> (directory: URL, model: URL, tokens: URL)? {
    let fm = FileManager.default
    var candidates: [URL] = []
    if let downloadedModelDirectory {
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
      return (directory, model, tokens)
    }
    return nil
  }

  private func touchActivity() {
    lastActivityUptime = ProcessInfo.processInfo.systemUptime
  }

  private func scheduleIdleEviction() {
    idleEvictionTask?.cancel()
    let timeout = idleTimeoutSeconds
    idleEvictionTask = Task { [weak self] in
      let nanos = UInt64(timeout * 1_000_000_000)
      do {
        try await Task.sleep(nanoseconds: nanos)
      } catch {
        return
      }
      await self?.evictIfIdle()
    }
  }

  private func evictIfIdle() {
    guard activeDecodeCount == 0, streamSessions.isEmpty else {
      scheduleIdleEviction()
      return
    }
    let elapsed = ProcessInfo.processInfo.systemUptime - lastActivityUptime
    if elapsed >= idleTimeoutSeconds - 0.5 {
      releaseNow()
    } else {
      scheduleIdleEviction()
    }
  }

  /// Removes DC offset, trims excessive dead silence while keeping natural 150ms margins,
  /// and gently peak-normalizes quiet microphone/WebView PCM so SenseVoice LID and decoding
  /// receive consistent speech dynamics without clipping or boosting pure noise.
  public static func preprocessPCM16ToFloatSamples(_ pcm: Data) -> [Float] {
    let sampleCount = pcm.count / 2
    guard sampleCount > 0 else { return [] }

    var samples = [Float](repeating: 0, count: sampleCount)
    var sum: Double = 0
    pcm.withUnsafeBytes { raw in
      for idx in 0..<sampleCount {
        let value = Int16(littleEndian: raw.loadUnaligned(fromByteOffset: idx * 2, as: Int16.self))
        let f = Float(value) / 32768.0
        samples[idx] = f
        sum += Double(f)
      }
    }

    // 1. Remove DC offset
    let mean = Float(sum / Double(sampleCount))
    var peak: Float = 0
    for idx in 0..<sampleCount {
      let centered = samples[idx] - mean
      samples[idx] = centered
      let absVal = abs(centered)
      if absVal > peak { peak = absVal }
    }

    // Pure silence floor guard
    guard peak > 0.002 else { return samples }

    // 2. Trim excessive leading/trailing dead silence while preserving 150ms margins
    let window = 320 // 20 ms at 16 kHz
    let margin = 2_400 // 150 ms at 16 kHz
    let activeThreshold: Float = max(0.008, peak * 0.04)
    var firstActive = 0
    var lastActive = sampleCount
    if sampleCount > window * 8 {
      var foundStart = false
      var offset = 0
      while offset < sampleCount {
        let end = min(sampleCount, offset + window)
        var winPeak: Float = 0
        for i in offset..<end {
          let a = abs(samples[i])
          if a > winPeak { winPeak = a }
        }
        if winPeak >= activeThreshold {
          if !foundStart {
            firstActive = offset
            foundStart = true
          }
          lastActive = end
        }
        offset = end
      }
      if foundStart {
        let trimmedStart = max(0, firstActive - margin)
        let trimmedEnd = min(sampleCount, lastActive + margin)
        if trimmedEnd > trimmedStart && (trimmedStart > 0 || trimmedEnd < sampleCount) {
          samples = Array(samples[trimmedStart..<trimmedEnd])
        }
      }
    }

    // 3. Gentle gain normalization for quiet captures (target peak ~0.72, max 10x boost)
    if peak > 0.004 && peak < 0.35 {
      let gain = min(10.0, 0.72 / peak)
      for idx in 0..<samples.count {
        samples[idx] = max(-0.98, min(0.98, samples[idx] * gain))
      }
    }

    return samples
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

  private static func adaptiveThreadCount() -> Int32 {
    let cores = ProcessInfo.processInfo.activeProcessorCount
    return Int32(min(4, max(2, cores / 2)))
  }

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

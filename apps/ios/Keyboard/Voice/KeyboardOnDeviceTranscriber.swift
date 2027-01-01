import AVFoundation
import Darwin
import Foundation
import OpenLessShared
import Speech

/// Out-of-process on-device speech transcriber for zero-jump cold keyboard dictation.
///
/// Memory & JetSam invariants:
/// 1. Invoked ONLY AFTER `WebViewAudioCapture.stopAndDrain()` has destroyed WebKit synchronously.
/// 2. On iOS 26+, runs `SpeechTranscriber` + `SpeechAnalyzer` out-of-process on Apple's ANE speech
///    daemon ONLY when the locale asset is already `.installed` (zero in-extension downloads).
/// 3. Falls back cleanly to `SFSpeechRecognizer` (`SFSpeechURLRecognitionRequest`) with a strict
///    15-second timeout and immediate temporary WAV cleanup.
nonisolated struct KeyboardOnDeviceTranscriber: KeyboardSpeechTranscribing, Sendable {
  enum TranscriberError: Error, LocalizedError, Sendable {
    case audioTooShort
    case unauthorized
    case unavailable
    case timedOut
    case emptyResult
    case recognitionFailed(String)

    var errorDescription: String? {
      switch self {
      case .audioTooShort:
        return "未检测到有效语音，请重试"
      case .unauthorized:
        return "请先在主应用开启语音识别权限"
      case .unavailable:
        return "系统语音识别暂不可用"
      case .timedOut:
        return "本地语音识别超时，请重试"
      case .emptyResult:
        return "未识别到有效文字，请重试"
      case .recognitionFailed(let detail):
        return detail
      }
    }
  }

  private static let sampleRate: UInt32 = 16_000
  private static let channelCount: UInt16 = 1
  private static let bitsPerSample: UInt16 = 16
  private static let wavCopyChunkSize: Int = 32 * 1024
  private static let recognitionTimeoutNanoseconds: UInt64 = 15_000_000_000
  private static let modernSpeechMinAvailableBytes: UInt64 = 10 * 1024 * 1024
  private static let legacySpeechMinAvailableBytes: UInt64 = 12 * 1024 * 1024
  private static let legacyOnDeviceMinAvailableBytes: UInt64 = 20 * 1024 * 1024
  private static let modernLocaleCache = ModernSpeechLocaleCache()

  private let speechStatusProvider: @Sendable () -> SystemPermissionStatus

  init(
    speechStatusProvider: @escaping @Sendable () -> SystemPermissionStatus = {
      AppleSystemPermissionProbe.currentSpeechRecognitionStatus()
    }
  ) {
    self.speechStatusProvider = speechStatusProvider
  }

  // MARK: - JetSam Memory Headroom

  /// Exact remaining JetSam memory headroom in bytes (`0` on Simulator where unlimited).
  private static func availableMemoryBytes() -> UInt64 {
    UInt64(os_proc_available_memory())
  }

  private static func hasMemoryHeadroom(available: UInt64, atLeast requiredBytes: UInt64) -> Bool {
    #if targetEnvironment(simulator)
    if available == 0 { return true }
    #endif
    return available >= requiredBytes
  }

  // MARK: - Locale & Streaming Temporary WAV Helpers

  func resolveLocale(
    _ identifier: String,
    scriptPreference: ChineseScriptPreference = .simplified
  ) -> Locale {
    let normalized = Self.normalizeLocaleIdentifier(identifier)
    if !normalized.isEmpty {
      return Locale(identifier: normalized)
    }
    if scriptPreference == .traditional {
      for preferred in Locale.preferredLanguages {
        let candidate = Self.normalizeLocaleIdentifier(preferred)
        if candidate.hasPrefix("zh-Hant") {
          return Locale(identifier: candidate)
        }
      }
      return Locale(identifier: "zh-Hant-TW")
    }
    for preferred in Locale.preferredLanguages {
      let candidate = Self.normalizeLocaleIdentifier(preferred)
      if candidate.hasPrefix("zh-Hant") {
        return Locale(identifier: "zh-Hans-CN")
      }
      if !candidate.isEmpty {
        return Locale(identifier: candidate)
      }
    }
    return Locale(identifier: "zh-Hans-CN")
  }

  func makeTemporaryWAV(
    fromPCMURL pcmURL: URL,
    noiseReductionEnabled: Bool = true
  ) throws -> URL {
    guard FileManager.default.fileExists(atPath: pcmURL.path) else {
      throw StagedAudioError.fileNotFound
    }
    let pcmByteCount = Self.fileByteSize(at: pcmURL)
    guard pcmByteCount >= StreamingStagedAudio.minimumBytes else {
      throw TranscriberError.audioTooShort
    }
    guard pcmByteCount % 2 == 0 else {
      throw StagedAudioError.invalidFormat
    }
    guard pcmByteCount <= StreamingStagedAudio.maximumBytes,
          pcmByteCount <= Int(UInt32.max - 36)
    else {
      throw StagedAudioError.exceedsMaxSize
    }

    // Budget for the original Int16 data, overlapping Float working buffers and
    // output, leaving enough memory for recognition. Otherwise stream the PCM.
    let enhancementBudget = Self.legacySpeechMinAvailableBytes + UInt64(pcmByteCount) * 8
    let shouldEnhance = noiseReductionEnabled
      && pcmByteCount <= 4 * 1024 * 1024
      && Self.hasMemoryHeadroom(available: Self.availableMemoryBytes(), atLeast: enhancementBudget)
    let enhancedPCM: Data? = shouldEnhance
      ? (try? autoreleasepool {
        let raw = try Data(contentsOf: pcmURL)
        return SpeechAudioEnhancer.enhancePCM16kMono(raw)
      })
      : nil
    let effectiveByteCount = enhancedPCM?.count ?? pcmByteCount

    let dataByteCount = UInt32(effectiveByteCount)
    let riffChunkSize = 36 &+ dataByteCount
    let byteRate = Self.sampleRate * UInt32(Self.channelCount) * UInt32(Self.bitsPerSample / 8)
    let blockAlign = Self.channelCount * (Self.bitsPerSample / 8)

    var header = Data()
    header.reserveCapacity(44)
    header.append(contentsOf: [0x52, 0x49, 0x46, 0x46]) // "RIFF"
    Self.appendLittleEndian(riffChunkSize, to: &header)
    header.append(contentsOf: [0x57, 0x41, 0x56, 0x45]) // "WAVE"
    header.append(contentsOf: [0x66, 0x6D, 0x74, 0x20]) // "fmt "
    Self.appendLittleEndian(UInt32(16), to: &header) // PCM subchunk size
    Self.appendLittleEndian(UInt16(1), to: &header) // AudioFormat = 1 (PCM)
    Self.appendLittleEndian(Self.channelCount, to: &header)
    Self.appendLittleEndian(Self.sampleRate, to: &header)
    Self.appendLittleEndian(byteRate, to: &header)
    Self.appendLittleEndian(blockAlign, to: &header)
    Self.appendLittleEndian(Self.bitsPerSample, to: &header)
    header.append(contentsOf: [0x64, 0x61, 0x74, 0x61]) // "data"
    Self.appendLittleEndian(dataByteCount, to: &header)

    let wavURL = FileManager.default.temporaryDirectory
      .appendingPathComponent("ol-cold-\(UUID().uuidString).wav")
    guard FileManager.default.createFile(atPath: wavURL.path, contents: nil, attributes: nil) else {
      throw StagedAudioError.ioFailure("create temporary wav")
    }

    do {
      let outputHandle = try FileHandle(forWritingTo: wavURL)
      defer { try? outputHandle.close() }

      try outputHandle.write(contentsOf: header)

      if let enhancedPCM {
        try outputHandle.write(contentsOf: enhancedPCM)
        return wavURL
      }

      let inputHandle = try FileHandle(forReadingFrom: pcmURL)
      defer { try? inputHandle.close() }

      var remaining = pcmByteCount
      while remaining > 0 {
        let nextCount = min(Self.wavCopyChunkSize, remaining)
        let bytesCopied: Int = try autoreleasepool {
          guard let chunk = try inputHandle.read(upToCount: nextCount), !chunk.isEmpty else {
            return 0
          }
          try outputHandle.write(contentsOf: chunk)
          return chunk.count
        }
        if bytesCopied == 0 {
          break
        }
        remaining -= bytesCopied
      }

      if remaining != 0 {
        throw StagedAudioError.ioFailure("unexpected EOF while streaming PCM to WAV")
      }
      return wavURL
    } catch {
      try? FileManager.default.removeItem(at: wavURL)
      throw error
    }
  }

  // MARK: - KeyboardSpeechTranscribing

  func isAvailable(localeIdentifier: String) async -> Bool {
    await isAvailable(localeIdentifier: localeIdentifier, scriptPreference: .simplified)
  }

  func isAvailable(
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async -> Bool {
    let available = Self.availableMemoryBytes()
    if #available(iOS 26.0, *) {
      if Self.hasMemoryHeadroom(available: available, atLeast: Self.modernSpeechMinAvailableBytes),
         await resolveInstalledModernModule(
           for: resolveLocale(localeIdentifier, scriptPreference: scriptPreference),
           rawIdentifier: localeIdentifier,
           scriptPreference: scriptPreference
         ) != nil
      {
        return true
      }
    }
    guard Self.hasMemoryHeadroom(available: available, atLeast: Self.legacySpeechMinAvailableBytes) else {
      return false
    }
    return speechStatusProvider().isGranted
  }

  func transcribeStagedPCM(at pcmURL: URL, localeIdentifier: String) async throws -> String {
    try await transcribeStagedPCM(
      at: pcmURL,
      localeIdentifier: localeIdentifier,
      scriptPreference: .simplified,
      noiseReductionEnabled: true
    )
  }

  func transcribeStagedPCM(
    at pcmURL: URL,
    localeIdentifier: String,
    scriptPreference: ChineseScriptPreference,
    noiseReductionEnabled: Bool
  ) async throws -> String {
    guard Self.fileByteSize(at: pcmURL) >= StreamingStagedAudio.minimumBytes else {
      throw TranscriberError.audioTooShort
    }
    let minRequiredBytes: UInt64
    if #available(iOS 26.0, *) {
      minRequiredBytes = min(Self.modernSpeechMinAvailableBytes, Self.legacySpeechMinAvailableBytes)
    } else {
      minRequiredBytes = Self.legacySpeechMinAvailableBytes
    }
    guard Self.hasMemoryHeadroom(
      available: Self.availableMemoryBytes(),
      atLeast: minRequiredBytes
    ) else {
      throw TranscriberError.unavailable
    }

    // Zero-copy fast path: when `WebViewAudioCapture` already streamed directly into a canonical
    // 16kHz Int16 mono `.wav` file (with WebKit's native `noiseSuppression` + `autoGainControl`
    // already applied during capture), pass the `.wav` URL straight to `SpeechAnalyzer` /
    // `SFSpeechRecognizer` — zero RAM copy, zero temp file write, zero double-denoise!
    let isPreFormattedWAV = pcmURL.pathExtension.lowercased() == "wav"
    let wavURL: URL
    let shouldDeleteWAV: Bool
    if isPreFormattedWAV {
      wavURL = pcmURL
      shouldDeleteWAV = false
    } else {
      wavURL = try makeTemporaryWAV(
        fromPCMURL: pcmURL,
        noiseReductionEnabled: noiseReductionEnabled
      )
      shouldDeleteWAV = true
    }
    defer {
      if shouldDeleteWAV {
        try? FileManager.default.removeItem(at: wavURL)
      }
    }

    let locale = resolveLocale(localeIdentifier, scriptPreference: scriptPreference)
    var modernError: Error?

    if #available(iOS 26.0, *),
       Self.hasMemoryHeadroom(
         available: Self.availableMemoryBytes(),
         atLeast: Self.modernSpeechMinAvailableBytes
       )
    {
      do {
        if let text = try await transcribeWithModernSpeechIfInstalled(
          wavURL: wavURL,
          locale: locale,
          rawIdentifier: localeIdentifier,
          scriptPreference: scriptPreference
        ) {
          let trimmed = ChineseScriptConverter.apply(
            to: text.trimmingCharacters(in: .whitespacesAndNewlines),
            preference: scriptPreference,
            mode: .dictation,
            recognizedLocale: localeIdentifier
          )
          if !trimmed.isEmpty {
            return trimmed
          }
        }
      } catch {
        if error is CancellationError { throw error }
        modernError = error
      }
    }

    do {
      let legacyText = try await transcribeWithLegacySpeech(
        wavURL: wavURL,
        locale: locale,
        rawIdentifier: localeIdentifier,
        scriptPreference: scriptPreference
      )
      let trimmed = ChineseScriptConverter.apply(
        to: legacyText.trimmingCharacters(in: .whitespacesAndNewlines),
        preference: scriptPreference,
        mode: .dictation,
        recognizedLocale: localeIdentifier
      )
      guard !trimmed.isEmpty else { throw TranscriberError.emptyResult }
      return trimmed
    } catch {
      if let modernError {
        throw modernError
      }
      throw error
    }
  }

  // MARK: - iOS 26+ Out-of-Process SpeechAnalyzer Path

  @available(iOS 26.0, *)
  private func resolveInstalledModernModule(
    for primary: Locale,
    rawIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async -> (any SpeechModule)? {
    guard Self.hasMemoryHeadroom(
      available: Self.availableMemoryBytes(),
      atLeast: Self.modernSpeechMinAvailableBytes
    ) else {
      return nil
    }
    let cacheKey = "\(primary.identifier)|\(rawIdentifier.lowercased())|\(scriptPreference.rawValue)"
    if let cached = Self.modernLocaleCache.lookup(key: cacheKey) {
      switch cached {
      case .speechTranscriber(let localeID):
        if SpeechTranscriber.isAvailable {
          let module = SpeechTranscriber(locale: Locale(identifier: localeID), preset: .transcription)
          if await AssetInventory.status(forModules: [module]) == .installed { return module }
        }
      case .dictationTranscriber(let localeID):
        let module = DictationTranscriber(locale: Locale(identifier: localeID), preset: .shortDictation)
        if await AssetInventory.status(forModules: [module]) == .installed { return module }
      case .unavailable:
        return nil
      }
    }

    let candidates = candidateLocales(
      primary: primary,
      rawIdentifier: rawIdentifier,
      scriptPreference: scriptPreference
    )
    if SpeechTranscriber.isAvailable {
      for candidate in candidates {
        if let supported = await SpeechTranscriber.supportedLocale(equivalentTo: candidate) {
          let transcriber = SpeechTranscriber(locale: supported, preset: .transcription)
          if await AssetInventory.status(forModules: [transcriber]) == .installed {
            Self.modernLocaleCache.store(.speechTranscriber(supported.identifier), for: cacheKey)
            return transcriber
          }
        }
      }
    }
    for candidate in candidates {
      if let supported = await DictationTranscriber.supportedLocale(equivalentTo: candidate) {
        let dictation = DictationTranscriber(locale: supported, preset: .shortDictation)
        if await AssetInventory.status(forModules: [dictation]) == .installed {
          Self.modernLocaleCache.store(.dictationTranscriber(supported.identifier), for: cacheKey)
          return dictation
        }
      }
    }
    Self.modernLocaleCache.store(.unavailable, for: cacheKey)
    return nil
  }

  @available(iOS 26.0, *)
  private func transcribeWithModernSpeechIfInstalled(
    wavURL: URL,
    locale: Locale,
    rawIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async throws -> String? {
    guard let module = await resolveInstalledModernModule(
      for: locale,
      rawIdentifier: rawIdentifier,
      scriptPreference: scriptPreference
    ) else {
      return nil
    }

    let analyzer = SpeechAnalyzer(modules: [module])
    let timeoutTask = Task { @Sendable in
      try? await Task.sleep(nanoseconds: Self.recognitionTimeoutNanoseconds)
      guard !Task.isCancelled else { return }
      await analyzer.cancelAndFinishNow()
    }

    let resultsTask = Task<String, Error> { @Sendable in
      var accumulator = TranscriptAccumulator()
      if let transcriber = module as? SpeechTranscriber {
        for try await result in transcriber.results {
          let text = String(result.text.characters)
          if result.isFinal && !text.isEmpty {
            accumulator.apply(
              .init(
                start: result.range.start.seconds,
                end: result.range.end.seconds,
                text: text,
                isFinal: true
              )
            )
          }
        }
      } else if let dictation = module as? DictationTranscriber {
        for try await result in dictation.results {
          let text = String(result.text.characters)
          if result.isFinal && !text.isEmpty {
            accumulator.apply(
              .init(
                start: result.range.start.seconds,
                end: result.range.end.seconds,
                text: text,
                isFinal: true
              )
            )
          }
        }
      }
      return accumulator.text
    }

    do {
      let text = try await withTaskCancellationHandler {
        let audioFile = try AVAudioFile(forReading: wavURL)
        if let lastSample = try await analyzer.analyzeSequence(from: audioFile) {
          try await analyzer.finalizeAndFinish(through: lastSample)
        } else {
          try await analyzer.finalizeAndFinishThroughEndOfInput()
        }
        return try await resultsTask.value
      } onCancel: { @Sendable in
        resultsTask.cancel()
        Task { @Sendable in await analyzer.cancelAndFinishNow() }
      }
      timeoutTask.cancel()
      return text
    } catch {
      timeoutTask.cancel()
      resultsTask.cancel()
      await analyzer.cancelAndFinishNow()
      throw error
    }
  }

  // MARK: - iOS 16–25 / Fallback SFSpeechRecognizer Path

  private func resolveLegacyRecognizer(
    for primary: Locale,
    rawIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) -> SFSpeechRecognizer? {
    for candidate in candidateLocales(
      primary: primary,
      rawIdentifier: rawIdentifier,
      scriptPreference: scriptPreference
    ) {
      if let recognizer = SFSpeechRecognizer(locale: candidate), recognizer.isAvailable {
        return recognizer
      }
    }
    return nil
  }

  private func transcribeWithLegacySpeech(
    wavURL: URL,
    locale: Locale,
    rawIdentifier: String,
    scriptPreference: ChineseScriptPreference
  ) async throws -> String {
    let available = Self.availableMemoryBytes()
    guard Self.hasMemoryHeadroom(available: available, atLeast: Self.legacySpeechMinAvailableBytes) else {
      throw TranscriberError.unavailable
    }
    guard speechStatusProvider().isGranted else {
      throw TranscriberError.unauthorized
    }
    guard let recognizer = resolveLegacyRecognizer(
      for: locale,
      rawIdentifier: rawIdentifier,
      scriptPreference: scriptPreference
    ) else {
      throw TranscriberError.unavailable
    }

    let allowOnDevice = Self.hasMemoryHeadroom(
      available: available,
      atLeast: Self.legacyOnDeviceMinAvailableBytes
    )
    // Strictly enforce on-device recognition in the keyboard extension: never silently upload
    // voice audio to Apple servers when memory headroom is tight.
    guard allowOnDevice, recognizer.supportsOnDeviceRecognition else {
      throw TranscriberError.unavailable
    }
    let request = SFSpeechURLRecognitionRequest(url: wavURL)
    request.requiresOnDeviceRecognition = true
    request.shouldReportPartialResults = false
    request.addsPunctuation = true
    request.taskHint = .dictation
    let hotwords: [String] = await MainActor.run {
      (try? SharedContainer.sharedMailbox().vocabularySnapshot())?.words ?? []
    }
    if !hotwords.isEmpty {
      request.contextualStrings = Array(hotwords.prefix(100))
    }

    let box = LegacyRecognitionWaiter()

    return try await withTaskCancellationHandler {
      try await withCheckedThrowingContinuation { (continuation: CheckedContinuation<String, Error>) in
        guard box.install(continuation: continuation) else { return }

        let recognitionTask = recognizer.recognitionTask(with: request) { @Sendable result, error in
          if let result, result.isFinal {
            let text = result.bestTranscription.formattedString
            box.finish(with: .success(text))
          } else if let error {
            box.finish(with: .failure(TranscriberError.recognitionFailed(error.localizedDescription)))
          }
        }
        box.attach(task: recognitionTask)

        let timeoutTask = Task { @Sendable in
          do {
            try await Task.sleep(nanoseconds: Self.recognitionTimeoutNanoseconds)
          } catch {
            return
          }
          box.finish(with: .failure(TranscriberError.timedOut))
        }
        box.attach(timeout: timeoutTask)
      }
    } onCancel: { @Sendable in
      box.finish(with: .failure(CancellationError()))
    }
  }

  // MARK: - Utilities

  private func candidateLocales(
    primary: Locale,
    rawIdentifier: String,
    scriptPreference: ChineseScriptPreference = .simplified
  ) -> [Locale] {
    var result: [Locale] = []
    var seen: Set<String> = []

    func appendUnique(_ raw: String) {
      let canonical = Self.normalizeLocaleIdentifier(raw)
      guard !canonical.isEmpty else { return }
      let key = canonical.lowercased()
      if seen.insert(key).inserted {
        result.append(Locale(identifier: canonical))
      }
    }

    appendUnique(primary.identifier)
    let trimmed = rawIdentifier.trimmingCharacters(in: .whitespacesAndNewlines)
    let isAuto = trimmed.isEmpty || trimmed.caseInsensitiveCompare("auto") == .orderedSame
    if isAuto {
      if scriptPreference == .simplified {
        appendUnique("zh-Hans-CN")
        appendUnique("en-US")
      } else {
        appendUnique("zh-Hant-TW")
        appendUnique("zh-Hant-HK")
      }
      for preferred in Locale.preferredLanguages.prefix(3) {
        let canonical = Self.normalizeLocaleIdentifier(preferred)
        if scriptPreference == .simplified && canonical.hasPrefix("zh-Hant") {
          continue
        }
        appendUnique(preferred)
      }
      let fallbacks = scriptPreference == .simplified
        ? ["zh-Hans-CN", "en-US", "zh-Hant-TW", "ja-JP", "ko-KR"]
        : ["zh-Hant-TW", "zh-Hant-HK", "zh-Hans-CN", "en-US", "ja-JP", "ko-KR"]
      for fallback in fallbacks {
        appendUnique(fallback)
      }
    }
    return result
  }

  private static func normalizeLocaleIdentifier(_ raw: String) -> String {
    let trimmed = raw.trimmingCharacters(in: .whitespacesAndNewlines)
    let lower = trimmed.lowercased().replacingOccurrences(of: "_", with: "-")
    if lower.isEmpty || lower == "auto" {
      return ""
    }
    if lower.hasPrefix("yue") || lower == "zh-hk" || lower == "zh-hant-hk" {
      return "zh-Hant-HK"
    }
    if lower.hasPrefix("zh-hant") || lower == "zh-tw" {
      return "zh-Hant-TW"
    }
    if lower.hasPrefix("zh") {
      return "zh-Hans-CN"
    }
    if lower.hasPrefix("en-gb") {
      return "en-GB"
    }
    if lower.hasPrefix("en") {
      return "en-US"
    }
    if lower.hasPrefix("ja") {
      return "ja-JP"
    }
    if lower.hasPrefix("ko") {
      return "ko-KR"
    }
    return trimmed
  }

  private static func fileByteSize(at url: URL) -> Int {
    guard let attrs = try? FileManager.default.attributesOfItem(atPath: url.path),
          let size = attrs[.size] as? NSNumber
    else {
      return 0
    }
    return size.intValue
  }

  private static func appendLittleEndian<T: FixedWidthInteger>(_ value: T, to data: inout Data) {
    var little = value.littleEndian
    withUnsafeBytes(of: &little) { bytes in
      data.append(contentsOf: bytes)
    }
  }
}

/// Thread-safe, exactly-once continuation coordinator for `SFSpeechRecognitionTask`.
private nonisolated final class LegacyRecognitionWaiter: @unchecked Sendable {
  private let lock = NSLock()
  private var continuation: CheckedContinuation<String, Error>?
  private var task: SFSpeechRecognitionTask?
  private var timeoutTask: Task<Void, Never>?
  private var pendingResult: Result<String, Error>?
  private var resolved = false

  @discardableResult
  func install(continuation: CheckedContinuation<String, Error>) -> Bool {
    lock.lock()
    if resolved {
      let result = pendingResult ?? .failure(CancellationError())
      pendingResult = nil
      lock.unlock()
      continuation.resume(with: result)
      return false
    }
    self.continuation = continuation
    lock.unlock()
    return true
  }

  func attach(task: SFSpeechRecognitionTask) {
    lock.lock()
    if resolved {
      lock.unlock()
      task.cancel()
      return
    }
    self.task = task
    lock.unlock()
  }

  func attach(timeout: Task<Void, Never>) {
    lock.lock()
    if resolved {
      lock.unlock()
      timeout.cancel()
      return
    }
    self.timeoutTask = timeout
    lock.unlock()
  }

  func finish(with result: Result<String, Error>) {
    lock.lock()
    guard !resolved else {
      lock.unlock()
      return
    }
    resolved = true
    let cont = continuation
    let runningTask = task
    let timer = timeoutTask
    continuation = nil
    task = nil
    timeoutTask = nil
    if cont == nil {
      pendingResult = result
    }
    lock.unlock()

    timer?.cancel()
    runningTask?.cancel()
    cont?.resume(with: result)
  }
}

/// Process-lifetime cache for iOS 26+ `SpeechTranscriber`/`DictationTranscriber` installed locale
/// resolution (avoids 2 serial `speechd` AssetInventory IPC probes on every cold dictation).
private nonisolated final class ModernSpeechLocaleCache: @unchecked Sendable {
  enum Entry {
    case speechTranscriber(String)
    case dictationTranscriber(String)
    case unavailable
  }

  private let lock = NSLock()
  private var entries: [String: (entry: Entry, expiresAt: TimeInterval)] = [:]

  func lookup(key: String) -> Entry? {
    let now = ProcessInfo.processInfo.systemUptime
    lock.lock()
    defer { lock.unlock() }
    guard let record = entries[key], record.expiresAt > now else {
      entries.removeValue(forKey: key)
      return nil
    }
    return record.entry
  }

  func store(_ entry: Entry, for key: String) {
    // Cache installed locales for 10 minutes; cache `.unavailable` briefly (15s) so newly
    // downloaded assets are discovered promptly.
    let ttl: TimeInterval
    switch entry {
    case .unavailable: ttl = 15
    case .speechTranscriber, .dictationTranscriber: ttl = 600
    }
    let expiresAt = ProcessInfo.processInfo.systemUptime + ttl
    lock.lock()
    entries[key] = (entry, expiresAt)
    lock.unlock()
  }
}

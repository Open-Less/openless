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

nonisolated protocol SenseVoiceRuntimeClient: Sendable {
  var isModelAvailable: Bool { get async }
  var isCoreMLANEAvailable: Bool { get async }
  func prewarmInBackground() async
  func ensureLoaded(language: String) async throws
  func releaseNow() async
  func releaseAndWait() async
  func transcribePCM16(
    _ pcmData: Data,
    language: String,
    cancellation: LocalSpeechCancellation
  ) async throws -> String
  func transcribeChunkedStream(
    sessionID: UUID,
    appendPCM: Data,
    isFinal: Bool,
    language: String
  ) async throws -> String
  func cancelChunkedStream(sessionID: UUID) async
}

extension SenseVoiceRuntime: SenseVoiceRuntimeClient {}

nonisolated protocol SenseVoiceModelManaging: Sendable {
  var isDownloading: Bool { get async }
  var isInstalled: Bool { get async }
  func installedSizeBytes() async -> Int64
  func downloadModel(
    locale: Locale,
    onProgress: @escaping @Sendable (SenseVoiceModelProgress) -> Void
  ) async throws
  func cancelDownload() async
  func deleteModel() async throws
}

extension SenseVoiceModelManager: SenseVoiceModelManaging {}

/// Coordinates Apple Speech and SenseVoice sessions, model changes and release.
@MainActor
final class NativeSpeechService {
  private final class ActiveSession {
    let id: String
    let streamUUID: UUID
    let engine: LocalSpeechEngineKind
    let locale: String
    let cancellation = LocalSpeechCancellation()
    var stream: LiveSenseVoiceStream?
    var inFlightDecodeTask: Task<String, Error>?

    init(
      id: String,
      engine: LocalSpeechEngineKind,
      locale: String
    ) {
      self.id = id
      self.streamUUID = UUID()
      self.engine = engine
      self.locale = locale
    }
  }

  private let apple = AppleSpeechService()
  private nonisolated let senseVoice: any SenseVoiceRuntimeClient
  private let modelManager: (any SenseVoiceModelManaging)?
  private let permissions: any PermissionPort
  private let streamMaxBytes: Int
  private let streamBatchThresholdBytes: Int
  private nonisolated let pcmBuffer: NativePCMBuffer
  private nonisolated let liveStreamLock = NSLock()
  private nonisolated(unsafe) var liveSenseVoiceStream: LiveSenseVoiceStream?
  private enum SenseVoiceModelMutation: Equatable {
    case downloading
    case deleting
  }

  private var activeSession: ActiveSession?
  private var senseVoiceModelMutation: SenseVoiceModelMutation?
  private var senseVoiceDownloadTask: Task<Void, Error>?
  private var senseVoiceDownloadToken: UUID?
  private var activeSenseVoiceDownloadCancelCount = 0
  private var canUseSenseVoiceModel: Bool {
    senseVoiceModelMutation == nil && activeSenseVoiceDownloadCancelCount == 0
  }
  private var activeSenseVoiceStartIDs: Set<UUID> = []
  private var pendingSenseVoiceRelease = false
  private var isBackgroundSuspended = false
  private var isClosed = false
  private var senseVoiceReleaseEpoch: UInt64 = 0
  private var senseVoiceAcquireEpoch: UInt64 = 0
  private var senseVoicePrewarmTask: Task<Void, Never>?
  private var senseVoicePrewarmToken: UUID?
  private var activeSenseVoicePrepareIDs: Set<UUID> = []
  private var senseVoicePrepareTasks: [UUID: Task<Void, Error>] = [:]
  private var inFlightSenseVoiceHops: [UUID: Task<Void, Never>] = [:]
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
    self.streamMaxBytes = LiveSenseVoiceStream.defaultMaxBytes
    self.streamBatchThresholdBytes = LiveSenseVoiceStream.defaultBatchThresholdBytes
    self.pcmBuffer = NativePCMBuffer()
  }

  init(
    senseVoice: any SenseVoiceRuntimeClient,
    modelManager: (any SenseVoiceModelManaging)?,
    permissions: any PermissionPort,
    streamMaxBytes: Int = LiveSenseVoiceStream.defaultMaxBytes,
    streamBatchThresholdBytes: Int = LiveSenseVoiceStream.defaultBatchThresholdBytes
  ) {
    self.senseVoice = senseVoice
    self.modelManager = modelManager
    self.permissions = permissions
    self.streamMaxBytes = streamMaxBytes
    self.streamBatchThresholdBytes = streamBatchThresholdBytes
    self.pcmBuffer = NativePCMBuffer(capacity: streamMaxBytes)
  }

  func setBackgroundSuspended(_ suspended: Bool) {
    isBackgroundSuspended = suspended
    guard suspended else { return }
    cancelSenseVoicePrewarm()
    // Prevent an in-flight background prepare from completing a late model load after background flush.
    if activeSession?.engine != .senseVoice, !senseVoicePrepareTasks.isEmpty {
      senseVoiceReleaseEpoch &+= 1
      let prepares = Array(senseVoicePrepareTasks.values)
      activeSenseVoicePrepareIDs.removeAll()
      for task in prepares {
        task.cancel()
      }
    }
  }

  func cancelSenseVoicePrewarm() {
    senseVoicePrewarmToken = nil
    guard let previous = senseVoicePrewarmTask else { return }
    senseVoicePrewarmTask = nil
    previous.cancel()
    trackBackgroundTask(previous)
  }

  /// Lazily pre-warms SenseVoice ONLY when explicitly called for a user who both downloaded
  /// and activated the standalone SenseVoice model. Never called on default Apple Speech startups.
  /// Coalesces concurrent calls and cancels cleanly on memory warnings, backgrounding, or delete.
  func prewarmSenseVoiceIfInstalled() async {
    guard !isClosed,
          !isBackgroundSuspended,
          canUseSenseVoiceModel,
          !pendingSenseVoiceRelease
    else { return }
    if let existing = senseVoicePrewarmTask {
      await existing.value
      return
    }
    senseVoiceAcquireEpoch &+= 1
    let acquireEpoch = senseVoiceAcquireEpoch
    let releaseEpoch = senseVoiceReleaseEpoch
    let token = UUID()
    senseVoicePrewarmToken = token
    let runtime = senseVoice
    let task = Task { @MainActor [weak self] in
      defer {
        if self?.senseVoicePrewarmToken == token {
          self?.senseVoicePrewarmToken = nil
          self?.senseVoicePrewarmTask = nil
        }
      }
      guard let self,
            !Task.isCancelled,
            self.senseVoicePrewarmToken == token,
            !self.isClosed,
            !self.isBackgroundSuspended,
            self.canUseSenseVoiceModel,
            !self.pendingSenseVoiceRelease,
            self.senseVoiceReleaseEpoch == releaseEpoch
      else { return }
      guard await runtime.isModelAvailable else { return }
      guard !Task.isCancelled,
            self.senseVoicePrewarmToken == token,
            !self.isClosed,
            !self.isBackgroundSuspended,
            self.canUseSenseVoiceModel,
            !self.pendingSenseVoiceRelease,
            self.senseVoiceReleaseEpoch == releaseEpoch
      else { return }
      await runtime.prewarmInBackground()
      // If a release, memory warning, background transition, or model mutation ran while
      // hopping to `runtime`, re-issue `releaseNow()` only when no newer acquire superseded it.
      if Task.isCancelled
        || self.senseVoicePrewarmToken != token
        || self.senseVoiceReleaseEpoch != releaseEpoch
        || self.isClosed
        || self.isBackgroundSuspended
        || self.senseVoiceModelMutation != nil
        || self.pendingSenseVoiceRelease
      {
        if self.senseVoiceAcquireEpoch == acquireEpoch
          && self.activeSession?.engine != .senseVoice
          && self.activeSenseVoicePrepareIDs.isEmpty
        {
          await runtime.releaseNow()
        }
      }
    }
    senseVoicePrewarmTask = task
    await task.value
  }

  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus {
    let expected = SenseVoiceModelFormat.preferredForCurrentDevice.totalExpectedBytes
    switch senseVoiceModelMutation {
    case .deleting:
      return .notInstalled(expectedBytes: expected)
    case .downloading:
      return .downloading(bytesDownloaded: 0, totalBytes: expected)
    case nil:
      break
    }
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
    _ = try await performSenseVoiceModelDownload(excludingPrepareID: nil, onProgress: onProgress)
  }

  private func performSenseVoiceModelDownload(
    excludingPrepareID: UUID?,
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws -> UInt64 {
    guard !isClosed else { throw VoiceFailure.cancelled }
    let hasOtherActivePrepare = activeSenseVoicePrepareIDs.contains { $0 != excludingPrepareID }
    guard canUseSenseVoiceModel,
          activeSession?.engine != .senseVoice,
          activeSenseVoiceStartIDs.isEmpty,
          !hasOtherActivePrepare
    else {
      throw ApplicationFailure.busy
    }
    guard let modelManager else {
      throw SenseVoiceModelDownloadError.storageUnavailable
    }

    senseVoiceModelMutation = .downloading
    senseVoiceReleaseEpoch &+= 1
    let expectedReleaseEpoch = senseVoiceReleaseEpoch
    let downloadToken = UUID()
    senseVoiceDownloadToken = downloadToken

    let downloadTask = Task<Void, Error> { @MainActor [self] in
      // A new mutation cannot start until this task releases the slot.
      defer {
        senseVoiceDownloadTask = nil
        senseVoiceDownloadToken = nil
        senseVoiceModelMutation = nil
      }
      @MainActor func requireActiveDownload() throws {
        guard !isClosed else { throw VoiceFailure.cancelled }
        guard !Task.isCancelled, senseVoiceDownloadToken == downloadToken else {
          throw SenseVoiceModelDownloadError.cancelled
        }
      }
      try requireActiveDownload()
      await drainAllSenseVoiceBackgroundWorkForTeardown(excludingPrepareID: excludingPrepareID)
      try requireActiveDownload()
      await senseVoice.releaseAndWait()
      pendingSenseVoiceRelease = false
      try requireActiveDownload()
      do {
        try await modelManager.downloadModel(locale: .current) { [weak self] progress in
          Task { @MainActor [weak self] in
            guard let self, !self.isClosed, self.senseVoiceDownloadToken == downloadToken,
                  self.senseVoiceDownloadTask?.isCancelled == false else { return }
            onProgress(progress.bytesDownloaded, progress.totalBytes)
          }
        }
      } catch {
        try requireActiveDownload()
        throw error
      }
      try requireActiveDownload()
    }
    senseVoiceDownloadTask = downloadTask

    try await withTaskCancellationHandler {
      try await downloadTask.value
    } onCancel: {
      downloadTask.cancel()
    }
    return expectedReleaseEpoch
  }

  private func beginCancelSenseVoiceDownload() -> Task<Void, Error>? {
    senseVoiceDownloadToken = nil
    guard let task = senseVoiceDownloadTask else { return nil }
    task.cancel()
    return task
  }

  func cancelSenseVoiceDownload() async {
    let pending = beginCancelSenseVoiceDownload()
    activeSenseVoiceDownloadCancelCount += 1
    defer { activeSenseVoiceDownloadCancelCount -= 1 }
    await modelManager?.cancelDownload()
    if let pending {
      _ = await pending.result
    }
  }

  func deleteSenseVoiceModel() async throws {
    guard !isClosed else { throw VoiceFailure.cancelled }
    guard canUseSenseVoiceModel,
          activeSession?.engine != .senseVoice,
          activeSenseVoiceStartIDs.isEmpty,
          activeSenseVoicePrepareIDs.isEmpty
    else {
      throw ApplicationFailure.busy
    }
    senseVoiceModelMutation = .deleting
    defer {
      if senseVoiceModelMutation == .deleting {
        senseVoiceModelMutation = nil
      }
    }
    senseVoiceReleaseEpoch &+= 1
    await drainAllSenseVoiceBackgroundWorkForTeardown()
    await senseVoice.releaseAndWait()
    pendingSenseVoiceRelease = false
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
      switch senseVoiceModelMutation {
      case .deleting:
        return .modelMissing
      case .downloading:
        return .downloading
      case nil:
        break
      }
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
    guard !isClosed else { throw VoiceFailure.cancelled }
    switch engine {
    case .appleSpeechAnalyzer:
      guard case .required(let auth) = try await permissions.requestSpeechRecognitionIfRequired() else {
        throw VoiceFailure.cancelled
      }
      try auth.requireSpeechRecognition()
      guard !isClosed else { throw VoiceFailure.cancelled }
      try await AppleSpeechService.prepareAssets(
        localeIdentifier: locale,
        scriptPreference: chineseScriptPreference,
        allowDownload: allowDownload,
        onProgress: onDownloadProgress
      )
    case .senseVoice:
      guard canUseSenseVoiceModel else {
        throw ApplicationFailure.busy
      }
      guard !isBackgroundSuspended else { throw CancellationError() }
      let prepareID = UUID()
      activeSenseVoicePrepareIDs.insert(prepareID)
      senseVoiceAcquireEpoch &+= 1
      let acquireEpoch = senseVoiceAcquireEpoch
      let initialReleaseEpoch = senseVoiceReleaseEpoch
      let runtime = senseVoice
      let targetLanguage = locale ?? "auto"
      let task = Task<Void, Error> { @MainActor [weak self] in
        defer {
          self?.senseVoicePrepareTasks.removeValue(forKey: prepareID)
        }
        guard let self else { throw VoiceFailure.cancelled }
        var expectedReleaseEpoch = initialReleaseEpoch
        guard !Task.isCancelled, !self.isBackgroundSuspended, self.senseVoiceReleaseEpoch == expectedReleaseEpoch else {
          throw CancellationError()
        }
        guard !self.isClosed else { throw VoiceFailure.cancelled }
        guard self.canUseSenseVoiceModel else {
          throw ApplicationFailure.busy
        }
        if await !runtime.isModelAvailable {
          guard !Task.isCancelled, !self.isBackgroundSuspended, self.senseVoiceReleaseEpoch == expectedReleaseEpoch else {
            throw CancellationError()
          }
          guard !self.isClosed else { throw VoiceFailure.cancelled }
          guard self.canUseSenseVoiceModel else {
            throw ApplicationFailure.busy
          }
          guard allowDownload else {
            throw LocalSpeechError.modelMissing
          }
          expectedReleaseEpoch = try await self.performSenseVoiceModelDownload(
            excludingPrepareID: prepareID
          ) { downloaded, total in
            guard total > 0 else { return }
            onDownloadProgress?(Double(downloaded) / Double(total))
          }
        }
        guard !Task.isCancelled, !self.isBackgroundSuspended, self.senseVoiceReleaseEpoch == expectedReleaseEpoch else {
          throw CancellationError()
        }
        guard !self.isClosed else { throw VoiceFailure.cancelled }
        guard self.canUseSenseVoiceModel else {
          throw ApplicationFailure.busy
        }
        do {
          try await runtime.ensureLoaded(language: targetLanguage)
        } catch LocalSpeechError.cancelled {
          if Task.isCancelled || self.isBackgroundSuspended || self.senseVoiceReleaseEpoch != expectedReleaseEpoch {
            throw CancellationError()
          }
          throw LocalSpeechError.cancelled
        }
        if Task.isCancelled
          || self.isClosed
          || self.isBackgroundSuspended
          || self.senseVoiceModelMutation != nil
          || self.senseVoiceReleaseEpoch != expectedReleaseEpoch
        {
          let hasOtherActivePrepare = self.activeSenseVoicePrepareIDs.contains(where: { $0 != prepareID })
          if self.senseVoiceAcquireEpoch == acquireEpoch
            && self.activeSession?.engine != .senseVoice
            && !hasOtherActivePrepare
          {
            await runtime.releaseNow()
          }
          throw self.isClosed ? VoiceFailure.cancelled : CancellationError()
        }
      }
      senseVoicePrepareTasks[prepareID] = task
      defer {
        activeSenseVoicePrepareIDs.remove(prepareID)
      }
      try await withTaskCancellationHandler {
        try await task.value
      } onCancel: {
        task.cancel()
      }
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
    guard !isClosed else { throw VoiceFailure.cancelled }
    guard activeSession == nil else { throw ContractError.invalidTransition }
    guard let requestedEngine = LocalSpeechEngineKind.from(providerID: provider) else {
      throw VoiceFailure.unsupportedLanguage
    }
    var senseVoiceStartID: UUID?
    defer {
      if let senseVoiceStartID {
        activeSenseVoiceStartIDs.remove(senseVoiceStartID)
      }
    }
    if requestedEngine == .senseVoice {
      guard canUseSenseVoiceModel else {
        throw ApplicationFailure.busy
      }
      let startID = UUID()
      activeSenseVoiceStartIDs.insert(startID)
      senseVoiceStartID = startID
    }

    // Keep the offline fallback only when it is already authorized. Model
    // availability must not change the selected provider or summon a sheet.
    let engine: LocalSpeechEngineKind
    if requestedEngine == .senseVoice {
      let modelAvailable = await senseVoice.isModelAvailable
      guard !isClosed else { throw VoiceFailure.cancelled }
      if !modelAvailable {
        if let id = senseVoiceStartID {
          activeSenseVoiceStartIDs.remove(id)
          senseVoiceStartID = nil
        }
        guard await permissions.querySpeechRecognitionStatus().isGranted else {
          throw LocalSpeechError.modelMissing
        }
        guard !isClosed else { throw VoiceFailure.cancelled }
        engine = .appleSpeechAnalyzer
      } else {
        guard canUseSenseVoiceModel else {
          throw ApplicationFailure.busy
        }
        engine = .senseVoice
      }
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
    guard !isClosed, activeSession == nil, !Task.isCancelled else { throw VoiceFailure.cancelled }
    if engine == .senseVoice {
      guard canUseSenseVoiceModel else {
        throw ApplicationFailure.busy
      }
    }
    let session = ActiveSession(id: id, engine: engine, locale: resolvedLocale)
    activeSession = session
    if let id = senseVoiceStartID {
      activeSenseVoiceStartIDs.remove(id)
      senseVoiceStartID = nil
    }
    if engine == .senseVoice {
      senseVoiceAcquireEpoch &+= 1
    }
    let normalizedPartial: @MainActor @Sendable (String) -> Void = { [weak self, weak session] raw in
      guard let self, let session, !self.isClosed, self.activeSession === session else { return }
      let converted = ChineseScriptConverter.apply(
        to: raw,
        preference: scriptPref,
        mode: .dictation,
        recognizedLocale: resolvedLocale
      )
      onPartial(converted)
    }

    var didStartApple = false
    do {
      switch engine {
      case .appleSpeechAnalyzer:
        // A pending nativeTranscribeCancel must not wait for TCC to resolve.
        let auth = await permissions.querySpeechRecognitionStatus()
        try auth.requireSpeechRecognition()
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        setLiveSenseVoiceStream(nil)
        try pcmBuffer.begin(id: id, forwardsToMain: true)
        didStartApple = true
        try await apple.start(
          id: id,
          localeIdentifier: resolvedLocale,
          scriptPreference: scriptPref,
          hotwords: hotwords,
          onPartial: normalizedPartial,
          onFailure: { [weak self, weak session] message in
            guard let self, let session, !self.isClosed, self.activeSession === session else { return }
            onFailure?(message)
          }
        )
      case .senseVoice:
        // Never block microphone startup waiting for model compilation/load:
        // kick off background CoreML ANE pre-warm immediately so recording starts in <20ms
        // while the model warms in parallel as the user speaks.
        guard await senseVoice.isModelAvailable else {
          throw LocalSpeechError.modelMissing
        }
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        await runTrackedSenseVoiceHop { runtime in
          await runtime.prewarmInBackground()
        }
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        // When CoreML ANE is available, enable off-MainActor pause-triggered streaming pre-decode
        // so long utterances decode completed clauses on ANE in ~12ms bursts while speaking.
        let available = await senseVoice.isCoreMLANEAvailable
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        if available {
          let stream = LiveSenseVoiceStream(
            id: id,
            streamUUID: session.streamUUID,
            language: resolvedLocale,
            batchThresholdBytes: streamBatchThresholdBytes,
            maxTotalBytes: streamMaxBytes,
            maxPendingBytes: streamMaxBytes,
            onPartial: normalizedPartial
          )
          session.stream = stream
          setLiveSenseVoiceStream(stream)
        } else {
          try pcmBuffer.begin(id: id)
        }
      }
      guard activeSession === session, !isClosed, !Task.isCancelled else {
        throw VoiceFailure.cancelled
      }
    } catch {
      if activeSession === session {
        clearLiveSenseVoiceStream(matching: session.stream)
        pcmBuffer.cancel(id: id)
        activeSession = nil
      }
      if didStartApple, activeSession == nil {
        await apple.cancel(id: id)
      }
      if engine == .senseVoice {
        await flushDeferredSenseVoiceReleaseIfNeeded()
      }
      throw error
    }
  }

  private func setLiveSenseVoiceStream(_ stream: LiveSenseVoiceStream?) {
    liveStreamLock.lock()
    let previous = liveSenseVoiceStream
    liveSenseVoiceStream = stream
    liveStreamLock.unlock()
    if let previous {
      let tasks = previous.cancel()
      trackDrainTasks(worker: tasks.worker, cleanup: tasks.cleanup)
    }
  }

  private func clearLiveSenseVoiceStream(matching stream: LiveSenseVoiceStream?) {
    guard let stream else { return }
    liveStreamLock.lock()
    if liveSenseVoiceStream === stream { liveSenseVoiceStream = nil }
    liveStreamLock.unlock()
    let tasks = stream.cancel()
    trackDrainTasks(worker: tasks.worker, cleanup: tasks.cleanup)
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
    let stream = (liveSenseVoiceStream?.id == id) ? liveSenseVoiceStream : nil
    liveStreamLock.unlock()
    if let stream {
      guard !pcm.isEmpty else { return .consumed }
      return stream.append(pcm, runtime: senseVoice)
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
      if consumeFromCore(data, id: sessionID) == .overflow {
        throw VoiceFailure.bufferOverflow
      }
    }
  }

  func finishSession(id: String) async throws -> String {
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
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        activeSession = nil
        return applyScript(result.text)

      case .senseVoice:
        if let liveStream = session.stream {
          guard takeLiveSenseVoiceStream(matching: id) === liveStream else {
            throw VoiceFailure.cancelled
          }
          let drained = liveStream.drainForFinish()
          if let worker = drained.worker {
            await worker.value
          }
          if let cleanup = drained.cleanup {
            await cleanup.value
          }
          guard activeSession === session, !isClosed, !liveStream.isCancelled, !Task.isCancelled else {
            throw VoiceFailure.cancelled
          }
          if let streamError = liveStream.failure {
            throw streamError
          }
          if drained.usedChunked {
            let text = try await runTrackedSenseVoiceDecode(for: session) { runtime in
              try await runtime.transcribeChunkedStream(
                sessionID: liveStream.streamUUID,
                appendPCM: drained.remaining,
                isFinal: true,
                language: liveStream.language
              )
            }
            guard activeSession === session, !isClosed, !liveStream.isCancelled, !Task.isCancelled else {
              throw VoiceFailure.cancelled
            }
            activeSession = nil
            await flushDeferredSenseVoiceReleaseIfNeeded()
            return applyScript(text)
          } else {
            // Very short utterance (<250ms) never flushed to chunked stream; decode remaining directly!
            let audioBytes = drained.remaining
            let cancellation = session.cancellation
            let text = try await runTrackedSenseVoiceDecode(for: session) { runtime in
              try await runtime.transcribePCM16(
                audioBytes,
                language: liveStream.language,
                cancellation: cancellation
              )
            }
            guard activeSession === session, !isClosed, !liveStream.isCancelled, !Task.isCancelled else {
              throw VoiceFailure.cancelled
            }
            activeSession = nil
            await flushDeferredSenseVoiceReleaseIfNeeded()
            return applyScript(text)
          }
        }

        let bufferedPCM = try pcmBuffer.finish(id: id)
        let cancellation = session.cancellation
        let text = try await runTrackedSenseVoiceDecode(for: session) { runtime in
          try await runtime.transcribePCM16(
            bufferedPCM,
            language: session.locale,
            cancellation: cancellation
          )
        }
        guard activeSession === session, !isClosed, !Task.isCancelled else { throw VoiceFailure.cancelled }
        activeSession = nil
        await flushDeferredSenseVoiceReleaseIfNeeded()
        return applyScript(text)
      }
    } catch {
      if activeSession === session {
        clearLiveSenseVoiceStream(matching: session.stream)
        pcmBuffer.cancel(id: id)
        activeSession = nil
      } else if let tasks = session.stream?.cancel() {
        trackDrainTasks(worker: tasks.worker, cleanup: tasks.cleanup)
      }
      session.inFlightDecodeTask?.cancel()
      if session.engine == .senseVoice {
        await senseVoice.cancelChunkedStream(sessionID: session.streamUUID)
        await flushDeferredSenseVoiceReleaseIfNeeded()
      }
      throw error
    }
  }

  func cancelSession(id: String? = nil) async {
    if let id, id != activeSession?.id { return }
    let previous = activeSession
    activeSession = nil
    if let previous {
      clearLiveSenseVoiceStream(matching: previous.stream)
      pcmBuffer.cancel(id: previous.id)
      previous.cancellation.cancel()
      previous.inFlightDecodeTask?.cancel()
      if previous.engine == .senseVoice {
        await senseVoice.cancelChunkedStream(sessionID: previous.streamUUID)
      }
    } else {
      setLiveSenseVoiceStream(nil)
      pcmBuffer.cancel(id: nil)
    }
    if previous?.engine == .appleSpeechAnalyzer || previous == nil {
      await apple.cancel(id: id)
    }
    await flushDeferredSenseVoiceReleaseIfNeeded()
  }

  private func trackBackgroundTask(_ task: Task<Void, Never>) {
    let hopID = UUID()
    let tracker = Task<Void, Never> { @MainActor [weak self] in
      defer { self?.inFlightSenseVoiceHops.removeValue(forKey: hopID) }
      await withTaskCancellationHandler {
        await task.value
      } onCancel: {
        task.cancel()
      }
    }
    inFlightSenseVoiceHops[hopID] = tracker
  }

  private func runTrackedSenseVoiceHop(
    _ operation: @escaping @Sendable (any SenseVoiceRuntimeClient) async -> Void
  ) async {
    let hopID = UUID()
    let runtime = senseVoice
    let task = Task<Void, Never> { @MainActor [weak self] in
      defer { self?.inFlightSenseVoiceHops.removeValue(forKey: hopID) }
      await operation(runtime)
    }
    inFlightSenseVoiceHops[hopID] = task
    await task.value
  }

  private func runTrackedSenseVoiceDecode(
    for session: ActiveSession,
    _ operation: @escaping @Sendable (any SenseVoiceRuntimeClient) async throws -> String
  ) async throws -> String {
    let hopID = UUID()
    let runtime = senseVoice
    let decodeTask = Task<String, Error> {
      try await operation(runtime)
    }
    session.inFlightDecodeTask = decodeTask
    let tracker = Task<Void, Never> { @MainActor [weak self, weak session] in
      _ = await withTaskCancellationHandler {
        await decodeTask.result
      } onCancel: {
        decodeTask.cancel()
      }
      if session?.inFlightDecodeTask == decodeTask {
        session?.inFlightDecodeTask = nil
      }
      self?.inFlightSenseVoiceHops.removeValue(forKey: hopID)
    }
    inFlightSenseVoiceHops[hopID] = tracker
    return try await withTaskCancellationHandler {
      try await decodeTask.value
    } onCancel: {
      decodeTask.cancel()
    }
  }

  private func trackDrainTasks(worker: Task<Void, Never>?, cleanup: Task<Void, Never>?) {
    guard worker != nil || cleanup != nil else { return }
    let hopID = UUID()
    let tracker = Task<Void, Never> { @MainActor [weak self] in
      defer { self?.inFlightSenseVoiceHops.removeValue(forKey: hopID) }
      await withTaskCancellationHandler {
        if let worker {
          await worker.value
        }
        if let cleanup {
          await cleanup.value
        }
      } onCancel: {
        worker?.cancel()
      }
    }
    inFlightSenseVoiceHops[hopID] = tracker
  }

  private func cancelAndDrainSnapshottedSenseVoiceTasks(
    excludingPrepareID: UUID? = nil
  ) async -> Bool {
    let prewarm = senseVoicePrewarmTask
    let prepares = senseVoicePrepareTasks.compactMap { id, task in
      id == excludingPrepareID ? nil : task
    }
    let hops = Array(inFlightSenseVoiceHops.values)
    if let excludingPrepareID, activeSenseVoicePrepareIDs.contains(excludingPrepareID) {
      activeSenseVoicePrepareIDs = [excludingPrepareID]
    } else {
      activeSenseVoicePrepareIDs.removeAll()
    }
    let hasWork = prewarm != nil || !prepares.isEmpty || !hops.isEmpty

    prewarm?.cancel()
    for task in prepares { task.cancel() }
    for task in hops { task.cancel() }

    await senseVoice.releaseNow()

    if let prewarm { await prewarm.value }
    for task in prepares { _ = await task.result }
    for task in hops { await task.value }
    return hasWork
  }

  private func drainAllSenseVoiceBackgroundWorkForTeardown(
    excludingPrepareID: UUID? = nil
  ) async {
    while senseVoicePrewarmTask != nil
      || senseVoicePrepareTasks.keys.contains(where: { $0 != excludingPrepareID })
      || !inFlightSenseVoiceHops.isEmpty
    {
      _ = await cancelAndDrainSnapshottedSenseVoiceTasks(excludingPrepareID: excludingPrepareID)
    }
  }

  private func releaseSenseVoiceIfIdleOrDefer() async {
    if activeSession?.engine == .senseVoice {
      pendingSenseVoiceRelease = true
      return
    }
    pendingSenseVoiceRelease = false
    senseVoiceReleaseEpoch &+= 1
    let acquireSnapshot = senseVoiceAcquireEpoch
    let hadDrainedWork = await cancelAndDrainSnapshottedSenseVoiceTasks()
    if hadDrainedWork,
       senseVoiceAcquireEpoch == acquireSnapshot,
       activeSession?.engine != .senseVoice
    {
      await senseVoice.releaseNow()
    }
  }

  private func flushDeferredSenseVoiceReleaseIfNeeded() async {
    guard pendingSenseVoiceRelease, activeSession?.engine != .senseVoice else { return }
    await releaseSenseVoiceIfIdleOrDefer()
  }

  /// Releases idle cached model state when provider configuration changes without aborting
  /// an active SenseVoice recording/streaming session (defers until session ends or cancels).
  func invalidatePreparation() async {
    await releaseSenseVoiceIfIdleOrDefer()
  }

  /// Releases the ~228 MiB SenseVoice runtime upon memory warning or background transition.
  /// Never calls `releaseNow()` while a SenseVoice session (including streaming) is active;
  /// defers unloading until the session finishes or is cancelled so no audio is dropped.
  func handleMemoryWarning() async {
    await releaseSenseVoiceIfIdleOrDefer()
    if activeSession == nil {
      await apple.cancel(id: nil)
    }
  }

  func close() async {
    isClosed = true
    pendingSenseVoiceRelease = false
    senseVoiceReleaseEpoch &+= 1
    let pendingDownload = beginCancelSenseVoiceDownload()
    activeSenseVoiceDownloadCancelCount += 1
    defer { activeSenseVoiceDownloadCancelCount -= 1 }
    await cancelSession(id: nil)
    await modelManager?.cancelDownload()
    await drainAllSenseVoiceBackgroundWorkForTeardown()
    if let pendingDownload {
      _ = await pendingDownload.result
    }
    await senseVoice.releaseAndWait()
  }
}

import Foundation
import OpenLessShared
import UIKit
import os

// MARK: - Production Outbound Adapters

@MainActor
final class MailboxApplicationAdapter: VoiceMailboxPort, ContentMailboxPort {
  private let mailboxProvider: () -> Mailbox?
  private let memoryProvider: () -> SharedMemoryVoiceChannel?
  private var mailbox: Mailbox? { mailboxProvider() }
  private var lastPublishedPhase: VoicePhase?
  private var lastPublishedPartial: String?

  init() {
    mailboxProvider = { try? SharedContainer.sharedMailbox() }
    memoryProvider = { SharedContainer.voiceSharedMemory }
  }

  init(mailbox: Mailbox?, sharedMemory: SharedMemoryVoiceChannel? = nil) {
    mailboxProvider = { mailbox }
    memoryProvider = { sharedMemory }
  }

  func currentCapabilities() throws -> KeyboardVoiceCapabilities? {
    guard let mailbox else { return nil }
    return try mailbox.capabilities()
  }

  func publishCapabilities(_ capabilities: KeyboardVoiceCapabilities) throws {
    guard let mailbox else { return }
    try mailbox.writeCapabilities(capabilities)
    SharedContainer.post(.capabilitiesChanged)
  }

  func publishProviderRuntime(_ runtime: ProviderRuntimeSummary) throws {
    guard let mailbox else { return }
    try mailbox.set(runtime, for: ProviderRuntimeSummary.mailboxKey)
  }

  func publishHostStatus(_ status: VoiceHostStatus) throws {
    let sharedMemory = memoryProvider()
    if let sharedMemory {
      // Write live telemetry directly to 4 KiB mmap page (~2 µs, zero SQLite WAL locks).
      sharedMemory.writeHostStatus(status)
    } else if let mailbox {
      try mailbox.writeHostStatus(status)
    }
    // Always post Darwin `.hostStatus` immediately on phase transitions or partial text changes;
    // keyboard reads level updates directly from mmap without spamming Darwin IPC at 15+ Hz.
    let phaseOrPartialChanged = (status.phase != lastPublishedPhase) || (status.partialText != lastPublishedPartial)
    lastPublishedPhase = status.phase
    lastPublishedPartial = status.partialText
    if phaseOrPartialChanged || sharedMemory == nil {
      SharedContainer.post(.hostStatus)
    }
  }

  func storeInsertion(_ insertion: InsertionRequest) throws {
    guard let mailbox else { throw ContractError.unavailable }
    try mailbox.storeInsertion(insertion)
    SharedContainer.post(.insertionReady)
  }

  func consumeCommand(id: UUID?) throws -> VoiceIPCCommand? {
    guard let mailbox else { return nil }
    return try mailbox.consumeCommand(id: id)
  }

  func loadPreferences() throws -> KeyboardPreferences {
    guard let mailbox else { return KeyboardPreferences() }
    return try mailbox.preferences()
  }

  func savePreferences(_ preferences: KeyboardPreferences) throws {
    guard let mailbox else { return }
    try mailbox.writePreferences(preferences)
    SharedContainer.post(.preferencesChanged)
  }

  func currentVocabularyGeneration() throws -> UInt64 {
    try mailbox?.vocabularySnapshot()?.generation ?? 0
  }

  func publishVocabulary(_ snapshot: VocabularySnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeVocabularySnapshot(snapshot)
    SharedContainer.post(.vocabularyChanged)
  }

  func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeCorrectionRules(snapshot)
  }

  func currentKeyboardSelectionOverride() throws -> KeyboardSelectionOverride? {
    try mailbox?.keyboardSelectionOverride()
  }

  func clearKeyboardSelectionOverride(matchingID: UUID) throws {
    try mailbox?.clearKeyboardSelectionOverride(matchingID: matchingID)
  }

  func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord] {
    guard let mailbox else { return [] }
    return try mailbox.drainPendingColdVoiceRecords()
  }
}

@MainActor
final class SharedHostLivenessAdapter: HostLivenessPort {
  private let probe: HostLivenessProbe?
  private let responsiveLock: OSAllocatedUnfairLock<Bool>
  private var pingToken: DarwinNotificationToken?

  init(probe: HostLivenessProbe?) {
    self.probe = probe
    let lock = OSAllocatedUnfairLock<Bool>(initialState: false)
    self.responsiveLock = lock
    self.pingToken = probe?.registerHostPingResponder {
      lock.withLock { $0 }
    }
  }

  deinit {
    pingToken?.cancel()
  }

  func publishHeartbeat(
    foreground: Bool,
    pipActive: Bool,
    captureReady: Bool,
    activeSessionID: UUID?
  ) {
    let heartbeat = HostHeartbeat(
      isAlive: true,
      foreground: foreground,
      pipActive: pipActive,
      captureReady: captureReady,
      activeSessionID: activeSessionID,
      updatedAt: Date()
    )
    try? probe?.writeHeartbeat(heartbeat)
    // Delivery of a Darwin ping proves execution even during a background task without PiP.
    responsiveLock.withLock { $0 = true }
  }

  func markInactive() {
    responsiveLock.withLock { $0 = false }
    try? probe?.markInactive()
  }
}

@MainActor
final class NativeSpeechAdapter: NativeSpeechPort {
  let service: NativeSpeechService

  init(service: NativeSpeechService) {
    self.service = service
  }

  func availability(for engine: LocalSpeechEngineKind, locale: Locale) async -> SpeechEngineAvailabilityState {
    let status = await service.engineAvailability(for: engine, locale: locale.identifier)
    switch status {
    case .ready:
      return .ready
    case .needsPermission(let permissionStatus):
      return .needsPermission(permissionStatus)
    case .needsAssetDownload, .downloading, .modelMissing:
      return .needsDownload
    case .unsupported(let detail):
      return .unavailable(detail)
    }
  }

  func prepareEngine(
    _ engine: LocalSpeechEngineKind,
    locale: Locale,
    allowDownload: Bool,
    onProgress: (@MainActor @Sendable (Double) -> Void)? = nil
  ) async throws {
    try await service.prepareEngine(
      engine,
      locale: locale.identifier,
      allowDownload: allowDownload,
      onDownloadProgress: onProgress
    )
  }

  func senseVoiceInstallStatus() async -> SenseVoiceModelInstallStatus {
    await service.senseVoiceInstallStatus()
  }

  func downloadSenseVoiceModel(
    onProgress: @escaping @MainActor @Sendable (Int64, Int64) -> Void
  ) async throws {
    try await service.downloadSenseVoiceModel(onProgress: onProgress)
  }

  func cancelSenseVoiceDownload() async {
    await service.cancelSenseVoiceDownload()
  }

  func deleteSenseVoiceModel() async throws {
    try await service.deleteSenseVoiceModel()
  }

  func prewarmSenseVoiceIfInstalled() async {
    await service.prewarmSenseVoiceIfInstalled()
  }

  func startSession(
    id: UUID,
    engine: LocalSpeechEngineKind,
    locale: Locale,
    hotwords: [String],
    onPartial: @escaping @Sendable (String) -> Void
  ) async throws {
    try await service.startSession(
      id: id.uuidString.lowercased(),
      provider: engine.providerID,
      locale: locale.identifier,
      hotwords: hotwords,
      onPartial: { text in
        onPartial(text)
      }
    )
  }

  func feedPCM(sessionID: UUID, data: Data) {
    try? service.feedPCM(sessionID: sessionID.uuidString.lowercased(), data: data)
  }

  func finishSession(id: UUID) async throws -> String {
    try await service.finishSession(id: id.uuidString.lowercased())
  }

  func cancelSession(id: UUID) async {
    await service.cancelSession(id: id.uuidString.lowercased())
  }

  func invalidatePreparation() async {
    await service.invalidatePreparation()
  }

  func setChineseScriptPreference(_ preference: ChineseScriptPreference) {
    service.chineseScriptPreference = preference
  }
}

@MainActor
final class HostAudioRuntimeAdapter: AudioRuntimePort {
  let audio: OnDemandAudioController
  let pip: PiPKeepAliveController
  private var elapsedTask: Task<Void, Never>?

  init(audio: OnDemandAudioController, pip: PiPKeepAliveController) {
    self.audio = audio
    self.pip = pip
  }

  var isAvailable: Bool { audio.isMicrophoneAuthorized }
  var isPiPSupported: Bool { pip.isSupported }
  var isPiPActive: Bool { pip.isReady }
  var pipStatusTitle: String { pip.statusTitle }

  func activatePiP() {
    pip.activate(defaultHidden: true)
    pip.startIfPossible()
  }

  func deactivatePiP() {
    pip.deactivate()
  }

  func startCapture(
    onPCM: @escaping @Sendable (Data) -> Void,
    onLevel: @escaping @Sendable (Float) -> Void,
    onElapsed: @escaping @Sendable (TimeInterval) -> Void
  ) async throws {
    try await audio.startCapture(onPCM: onPCM, onLevel: onLevel)
    startElapsedTicker(onElapsed: onElapsed)
  }

  func stopCaptureAndDrain() async {
    stopElapsedTicker()
    await audio.stopCapture()
  }

  func cancelCapture() async {
    stopElapsedTicker()
    await audio.cancelCapture()
  }

  func updatePiPVisual(phase: VoicePhase) {
    pip.updateVisualState(phase)
  }

  func setNoiseReductionEnabled(_ enabled: Bool) {
    audio.noiseReductionEnabled = enabled
  }

  private func startElapsedTicker(onElapsed: @escaping @Sendable (TimeInterval) -> Void) {
    elapsedTask?.cancel()
    let startedAt = Date()
    elapsedTask = Task {
      while !Task.isCancelled {
        onElapsed(Date().timeIntervalSince(startedAt))
        try? await Task.sleep(for: .milliseconds(250))
      }
    }
  }

  private func stopElapsedTicker() {
    elapsedTask?.cancel()
    elapsedTask = nil
  }
}

@MainActor
final class SharedStagedAudioAdapter: StagedAudioPort {
  func resolveStagedAudioURL(filename: String) -> URL? {
    SharedContainer.stagedAudioURL(filename: filename)
  }

  func removeStagedAudio(at url: URL) {
    try? FileManager.default.removeItem(at: url)
  }
}

@MainActor
final class UnavailableCoreControlPort: CoreControlPort {
  func control(_ payload: [String: Any]) async throws -> Data {
    throw ApplicationFailure.coreUnavailable
  }

  func reply(requestID: String, ok: Bool, value: [String: Any]?, error: String?) {}
  func feedPCM(session: String, data: Data) {}
}

// MARK: - Single Composition Root (`ApplicationServices`)

/// Assembles `CoreBridge`, `NativeSpeechService`, `AudioSessionCoordinator`,
/// `PiPKeepAliveController`, `OnDemandAudioController`, `Mailbox`, `HostLivenessProbe`,
/// Darwin command observers, and the 4 single-responsibility UseCases.
@MainActor
final class ApplicationServices {
  let voice: VoiceSessionUseCase
  let providers: ProviderConfigUseCase
  let content: ContentLibraryUseCase
  let account: AccountSyncUseCase
  let permissions: IOSPermissionStore
  let audioSession: AudioSessionCoordinator

  let coreBridge: CoreBridge?
  let speechService: NativeSpeechService
  let pipController: PiPKeepAliveController
  let audioController: OnDemandAudioController
  var mailbox: Mailbox? { try? SharedContainer.sharedMailbox() }

  private let livenessAdapter: SharedHostLivenessAdapter
  private var voiceCommandToken: DarwinNotificationToken?
  private var keyboardSelectionToken: DarwinNotificationToken?
  private var keyboardStatusToken: DarwinNotificationToken?
  private var permissionRefreshTask: Task<Void, Never>?
  private var isSyncingKeyboardOverride = false
  private var returnTask: Task<Void, Never>?
  private var voiceReadyTask: Task<Void, Never>?
  private var bootstrapTask: Task<Void, Never>?
  private var coreEventTask: Task<Void, Never>?
  private var backgroundFlushTask: Task<Void, Never>?
  private var backgroundFlushToken: UUID?
  private var backgroundFlushID: UIBackgroundTaskIdentifier = .invalid
  private var isClosed = false

  init(developerMode: Bool) {
    let dataDir = Self.resolveDataDirectory()
    let appGroupDir = SharedContainer.containerURL
    let mailboxAdapter = MailboxApplicationAdapter()
    let initialPreferences = (try? mailboxAdapter.loadPreferences()) ?? KeyboardPreferences()
    let initialSpeechRequired = SpeechRecognitionPolicy.requiresAppleSpeechPermission(
      for: initialPreferences.preferredLocalEngine
    )
    let permissionStore = IOSPermissionStore.live(speechRecognitionRequired: initialSpeechRequired)
    self.permissions = permissionStore

    let speech = NativeSpeechService(permissions: permissionStore)
    let audioSession = AudioSessionCoordinator.live()
    let pip = PiPKeepAliveController()
    let audio = OnDemandAudioController(permissions: permissionStore, audioSession: audioSession)
    self.audioSession = audioSession
    self.speechService = speech
    self.pipController = pip
    self.audioController = audio

    let bridge = try? CoreBridge(
      dataDirectory: dataDir,
      appGroupDirectory: appGroupDir,
      developerMode: developerMode
    )
    self.coreBridge = bridge
    let corePort: any CoreControlPort = bridge ?? UnavailableCoreControlPort()

    let speechAdapter = NativeSpeechAdapter(service: speech)
    let audioAdapter = HostAudioRuntimeAdapter(audio: audio, pip: pip)
    let stagedAdapter = SharedStagedAudioAdapter()
    let accountCache = VerifiedAccountCacheAdapter()

    let liveness = SharedHostLivenessAdapter(probe: SharedContainer.hostLivenessProbe)
    self.livenessAdapter = liveness

    self.providers = ProviderConfigUseCase(core: corePort, mailbox: mailboxAdapter, speech: speechAdapter)
    self.content = ContentLibraryUseCase(core: corePort, mailbox: mailboxAdapter)
    self.account = AccountSyncUseCase(core: corePort, cache: accountCache)
    self.voice = VoiceSessionUseCase(
      core: corePort,
      mailbox: mailboxAdapter,
      liveness: liveness,
      audio: audioAdapter,
      speech: speechAdapter,
      stagedAudio: stagedAdapter,
      permissions: permissionStore
    )

    wireCollaborators()
    // Zero-RAM-waste startup: never preload SenseVoice weights unconditionally at launch.
    // Apple Speech is the default engine; SenseVoice is loaded on demand only when downloaded & active.
  }

  private func wireCollaborators() {
    // 1. Forward Rust PCM chunks directly into NativeSpeechService (off-MainActor for SenseVoice).
    // For Apple Speech, coalesce 10ms chunks off-MainActor into ~64ms (2,048 B) batches to cut
    // MainActor Task hops by 6-10x while keeping live streaming partials crisp.
    if let bridge = coreBridge {
      let speechRef = speechService
      let mainCoalescer = OffMainPCMCoalescer(thresholdBytes: 2_048)
      bridge.setPCMSink { sessionID, pcm in
        let disposition = speechRef.consumeFromCore(pcm, id: sessionID)
        if disposition == .forwardToMain {
          if let batch = mainCoalescer.append(sessionID: sessionID, pcm: pcm) {
            Task { @MainActor in
              try? speechRef.feedPCM(sessionID: sessionID, data: batch)
            }
          }
        }
      }
      let (events, input) = AsyncStream<CoreHostEvent>.makeStream()
      bridge.onEvent = { event in input.yield(event) }
      coreEventTask = Task { @MainActor [weak self] in
        for await event in events {
          guard let self, !self.isClosed else { return }
          if event.name == "nativeTranscribeFinish" || event.name == "nativeTranscribeCancel",
             let remaining = mainCoalescer.drain()
          {
            try? speechRef.feedPCM(sessionID: remaining.sessionID, data: remaining.pcm)
          }
          await self.voice.handleCoreEvent(event)
        }
      }
    }

    // 2. Wire media-services reset recovery and voice/UI updates.
    audioSession.onMediaServicesReset = { [weak self] in
      self?.audioController.handleMediaServicesReset()
      self?.pipController.handleMediaServicesReset()
    }
    audioController.onActiveCaptureInterrupted = { [weak self] message in
      Task { @MainActor [weak self] in
        await self?.voice.handleCaptureInterrupted(message)
      }
    }
    pipController.onStateChanged = { [weak self] in
      self?.voice.handlePiPStateChanged()
    }

    // 3. Re-project Keyboard capabilities & keep CoreHost <-> UseCase state unified.
    content.onLibraryCapabilitiesChanged = { [weak self] styles, activeID, targets, defaultLang in
      self?.providers.updateLibraryContext(
        styles: styles,
        activeStylePackID: activeID,
        translationTargets: targets,
        defaultTranslationLanguage: defaultLang
      )
    }
    content.onActiveStyleChanged = { [weak self] in
      await self?.providers.refresh()
    }
    providers.onAutoPolishMutated = { [weak self] in
      await self?.content.loadInstalledStyles()
    }
    providers.onConfigurationRefreshed = { [weak self] config in
      guard let self else { return }
      self.voice.syncLocalEngineFromCore(config)
      let needsAppleSpeech = SpeechRecognitionPolicy.requiresAppleSpeechPermission(
        activeASRProviderID: config.active.asr,
        usesOmni: config.isOmni
      )
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        _ = await self.permissions.setSpeechRecognitionRequired(needsAppleSpeech)
        await self.voice.refreshEngineAvailability()
      }
      guard !config.isOmni,
            config.active.asr == LocalSpeechEngineKind.senseVoice.providerID
      else {
        return
      }
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        let status = await self.speechService.senseVoiceInstallStatus()
        if status.isInstalled {
          await self.speechService.prewarmSenseVoiceIfInstalled()
        }
      }
    }

    permissions.onSnapshotChanged = { [weak self] _ in
      guard let self, !self.isClosed else { return }
      self.voice.publishLiveness()
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        await self.voice.refreshEngineAvailability()
      }
    }

    // 4. Refresh History & Activity stats after every voice session completes.
    voice.onHistoryUpdated = { [weak self] in
      await self?.content.reloadHistoryPreservingFilter()
      await self?.content.loadActivityStats()
    }

    // Capture the current override before a restore can replace the referenced data.
    account.captureRestoreOverrideCleanup = { [weak self] in
      guard let mailbox = self?.mailbox,
            let pending = try? mailbox.keyboardSelectionOverride()
      else { return nil }
      return { try? mailbox.clearKeyboardSelectionOverride(matchingID: pending.id) }
    }

    // Reload synced product libraries after E2EE cloud sync commits.
    account.onSyncDataChanged = { [weak self] in
      guard let self else { return }
      await self.content.flushPendingDeletionsImmediately()
      await self.content.loadInstalledStyles()
      await self.content.loadTranslationTargets()
      await self.providers.refresh()
      await self.content.loadVocabulary()
      try? await self.content.syncVocabularyToKeyboard()
      await self.content.syncCorrectionRulesSnapshot()
      await self.voice.syncNoiseReductionFromCore()
      await self.content.reloadHistoryPreservingFilter()
      await self.content.loadActivityStats()
    }

    // 5. Observe cross-process Keyboard voice commands & style/translation selections via Darwin notifications.
    // Execute voice IPC immediately (intent already carries stylePackID/targetLanguage) without blocking on UI override sync.
    voiceCommandToken = SharedContainer.observe(.voiceCommand) { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        async let selections: Void = self.syncKeyboardSelectionOverrideFromMailbox()
        await self.voice.processPendingIPCCommand()
        await selections
      }
    }
    keyboardSelectionToken = SharedContainer.observe(.preferencesChanged) { [weak self] in
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        self.voice.reloadPreferences()
        await self.syncKeyboardSelectionOverrideFromMailbox()
      }
    }
    keyboardStatusToken = SharedContainer.observe(.keyboardStatus) { [weak self] in
      self?.schedulePermissionRefresh()
    }

    Task.detached(priority: .utility) {
      SharedContainer.cleanupExpiredStagedAudio()
    }
  }

  /// Atomically applies any pending style pack or translation language selection made from the
  /// Keyboard into CoreHost and clears the override ONLY AFTER commit succeeds — so stale overrides
  /// never revert Main App choices on cold launch and transient boot errors are safely retried.
  func syncKeyboardSelectionOverrideFromMailbox() async {
    guard !isClosed, !isSyncingKeyboardOverride, let mailbox else { return }
    isSyncingKeyboardOverride = true
    defer { isSyncingKeyboardOverride = false }

    while !isClosed, let pending = try? mailbox.keyboardSelectionOverride() {
      do {
        if Date().timeIntervalSince(pending.updatedAt) <= 12 * 3600 {
          if let styleID = pending.stylePackID, !styleID.isEmpty,
             content.installedStylesState.value?.activeStylePackId != styleID,
             content.installedStylesState.value?.packs.contains(where: { $0.id == styleID && $0.enabled }) != false
          {
            try await content.setActiveStylePack(id: styleID, clearKeyboardOverride: false)
          }
          if let target = pending.targetLanguage, !target.isEmpty,
             content.translationState.value?.targetLanguage != target,
             content.translationState.value?.orderedTargets.contains(target) != false
          {
            try await content.setTranslationDefault(language: target, clearKeyboardOverride: false)
          }
        }
        try mailbox.clearKeyboardSelectionOverride(matchingID: pending.id)
      } catch {
        // A failed command stays pending for a future retry unless the keyboard replaced it.
        guard let next = try? mailbox.keyboardSelectionOverride(), next.id != pending.id else { return }
      }
    }
  }

  /// Minimal fast readiness gate for cold voice deep links (<50ms):
  /// loads styles, translation targets, and providers in the right order (never flashing `[builtin.raw]`)
  /// and kicks off non-blocking CoreML ANE pre-warm without blocking on history/vocab/account I/O.
  func ensureVoicePipelineReady() async {
    guard !isClosed else { return }
    if let existing = voiceReadyTask {
      await existing.value
      return
    }
    let task = Task { @MainActor [weak self] in
      guard let self, !self.isClosed else { return }
      if self.voice.preferences.pipAutoKeepAlive && self.pipController.isSupported {
        self.voice.activatePiPKeepAlive()
      }
      try? self.mailbox?.recoverUncertainInsertions()
      _ = await self.permissions.refresh()
      self.voice.publishIdleStatusIfNotBusy()
      self.voice.publishLiveness()
      // Load styles, translation targets, and noise-reduction in parallel BEFORE providers.refresh()
      // so the very first Mailbox projection already carries the true active style & translation catalog.
      async let noiseSync: Void = self.voice.syncNoiseReductionFromCore()
      async let stylesLoad: Void = self.content.loadInstalledStyles()
      async let targetsLoad: Void = self.content.loadTranslationTargets()
      _ = await (noiseSync, stylesLoad, targetsLoad)
      await self.syncKeyboardSelectionOverrideFromMailbox()
      await self.providers.refresh()
    }
    voiceReadyTask = task
    await task.value
  }

  func bootstrap() async {
    guard !isClosed else { return }
    if let existing = bootstrapTask {
      await existing.value
      return
    }
    let task = Task { @MainActor [weak self] in
      guard let self, !self.isClosed else { return }
      await self.ensureVoicePipelineReady()
      await self.voice.ingestPendingColdVoiceRecords(refreshHistory: false)
      // Run independent post-boot domain loads concurrently instead of serially.
      async let historyLoad: Void = self.content.loadHistory()
      async let statsLoad: Void = self.content.loadActivityStats()
      async let vocabLoad: Void = self.content.loadVocabulary()
      async let correctionsLoad: Void = self.content.syncCorrectionRulesSnapshot()
      async let accountLoad: Void = self.account.load()
      async let engineLoad: Void = self.voice.refreshEngineAvailability()
      _ = await (historyLoad, statsLoad, vocabLoad, correctionsLoad, accountLoad, engineLoad)
      // Keep keyboard vocabulary snapshot warm right after home boot.
      try? await self.content.syncVocabularyToKeyboard()
      // Warm Style Market in the background without blocking local bootstrap completion.
      Task { @MainActor [weak self] in
        guard let self, !self.isClosed else { return }
        await self.content.preloadMarketStylesSilently()
      }
    }
    bootstrapTask = task
    await task.value
  }

  /// Handles `openless-ios://voice/start?...` one-time cold-start handoff from Keyboard Extension
  /// and schedules safe public-scheme return back to the originating host app.
  @discardableResult
  func handleVoiceDeepLink(_ url: URL) -> Bool {
    guard !isClosed,
          let deepLink = VoiceStartDeepLink.parse(url),
          let command = try? mailbox?.consumeColdLaunchCommand(sessionID: deepLink.sessionID)
    else { return false }

    switch command.action {
    case .processStagedAudio:
      guard command.stagedAudioFilename?.isEmpty == false else { return false }
    case .startPiP: break
    case .stopPiP, .cancel: return false
    }

    let hostBundleID = command.intent.inputTarget.hostBundleHint
    voice.activatePiPKeepAlive()
    prepareVoicePipelineInBackground()
    let started = ContinuousClock.now
    let processing = Task { @MainActor [weak self] in
      guard let self, !self.isClosed else { return }
      await self.voice.handleIPCCommand(command)
    }
    returnTask?.cancel()
    returnTask = Task { @MainActor [weak self] in
      await processing.value
      guard let self, !Task.isCancelled, !self.isClosed,
            let returnURL = KnownHostAppSchemes.returnURL(forHostBundleID: hostBundleID) else { return }
      if command.action == .startPiP {
        guard started.duration(to: .now) < .milliseconds(4200) else { return }
        // Give an in-flight PiP transition a bounded head start before leaving the foreground.
        let deadline = min(started + .milliseconds(4200), ContinuousClock.now + .milliseconds(350))
        while self.pipController.isRecovering && !self.pipController.isReady && ContinuousClock.now < deadline {
          do { try await Task.sleep(for: .milliseconds(15)) } catch { return }
        }
        guard self.voice.activeSessionID == command.sessionID, self.voice.phase == .recording else { return }
      } else {
        self.voice.activatePiPKeepAlive()
      }
      guard UIApplication.shared.applicationState == .active else { return }
      self.voice.publishLiveness()
      await UIApplication.shared.open(returnURL)
    }
    return true
  }

  private func prepareVoicePipelineInBackground() {
    Task { @MainActor [weak self] in
      await self?.ensureVoicePipelineReady()
    }
  }

  func handleSceneActiveChanged(isForeground: Bool, isBackground: Bool = false) {
    if isForeground { voice.reloadPreferences() }
    pipController.handleScenePhaseChanged(isForeground: isForeground)
    voice.handleSceneActiveChanged(isForeground: isForeground)
    if isForeground {
      account.handleSceneForegrounded()
      schedulePermissionRefresh()
      Task { @MainActor [weak self] in
        guard let self else { return }
        await self.ensureVoicePipelineReady()
        await self.syncKeyboardSelectionOverrideFromMailbox()
        guard !self.isClosed else { return }
        // Only the notification queue is drained here. Cold launches are
        // reserved separately for the matching onOpenURL handler.
        if !self.voice.phase.isBusy {
          await self.voice.processPendingIPCCommand()
        }
        await self.voice.ingestPendingColdVoiceRecords()
        await self.content.syncCorrectionRulesSnapshot()
      }
    } else if isBackground {
      permissionRefreshTask?.cancel()
      permissionRefreshTask = nil
      account.handleSceneBackgrounded()
      startBackgroundFlush()
    }
  }

  private func startBackgroundFlush() {
    guard backgroundFlushToken == nil else { return }
    let token = UUID()
    backgroundFlushToken = token
    backgroundFlushID = UIApplication.shared.beginBackgroundTask(withName: "OpenLessBackgroundFlush") { [weak self] in
      if self?.backgroundFlushToken == token { self?.finishBackgroundFlush() }
    }
    backgroundFlushTask = Task { @MainActor [weak self] in
      guard let self, self.backgroundFlushToken == token else { return }
      defer {
        if self.backgroundFlushToken == token { self.finishBackgroundFlush() }
      }
      await self.content.flushPendingDeletionsImmediately()
      guard !Task.isCancelled, !self.voice.phase.isBusy else { return }
      await Task.detached(priority: .utility) {
        SharedContainer.closeSharedMailbox(checkpoint: true)
      }.value
    }
  }

  private func finishBackgroundFlush() {
    backgroundFlushToken = nil
    backgroundFlushTask?.cancel()
    backgroundFlushTask = nil
    let id = backgroundFlushID
    backgroundFlushID = .invalid
    if id != .invalid {
      UIApplication.shared.endBackgroundTask(id)
    }
  }

  func schedulePermissionRefresh() {
    guard !isClosed else { return }
    permissionRefreshTask?.cancel()
    permissionRefreshTask = Task { @MainActor [weak self] in
      guard let self, !self.isClosed, !Task.isCancelled else { return }
      _ = await self.permissions.refresh()
    }
  }

  func handleMemoryWarning() {
    Task { await voice.handleMemoryWarning() }
  }

  func close() {
    guard !isClosed else { return }
    isClosed = true
    returnTask?.cancel()
    returnTask = nil
    voiceCommandToken?.cancel()
    voiceCommandToken = nil
    keyboardSelectionToken?.cancel()
    keyboardSelectionToken = nil
    keyboardStatusToken?.cancel()
    keyboardStatusToken = nil
    permissionRefreshTask?.cancel()
    permissionRefreshTask = nil
    permissions.close()
    voiceReadyTask?.cancel()
    voiceReadyTask = nil
    bootstrapTask?.cancel()
    bootstrapTask = nil
    finishBackgroundFlush()
    coreEventTask?.cancel()
    coreEventTask = nil
    coreBridge?.onEvent = nil
    account.close()
    pipController.deactivate()
    Task { [audioSession] in await audioSession.close() }
    livenessAdapter.markInactive()
    coreBridge?.close()
  }

  private static func resolveDataDirectory() -> URL {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    return base.appendingPathComponent("OpenLessCore", isDirectory: true)
  }
}

/// Thread-safe off-MainActor PCM coalescer that batches small ~10ms chunks into ~64ms frames
/// before dispatching to `@MainActor` Apple Speech, cutting MainActor Task hops by 6-10x.
private nonisolated final class OffMainPCMCoalescer: @unchecked Sendable {
  private let lock = NSLock()
  private let thresholdBytes: Int
  private var currentSessionID: String?
  private var buffer = Data()

  init(thresholdBytes: Int) {
    self.thresholdBytes = thresholdBytes
    self.buffer.reserveCapacity(thresholdBytes * 2)
  }

  func append(sessionID: String, pcm: Data) -> Data? {
    lock.lock()
    defer { lock.unlock() }
    if currentSessionID != sessionID {
      currentSessionID = sessionID
      buffer.removeAll(keepingCapacity: true)
    }
    buffer.append(pcm)
    guard buffer.count >= thresholdBytes else { return nil }
    let out = buffer
    buffer = Data()
    buffer.reserveCapacity(thresholdBytes * 2)
    return out
  }

  func drain() -> (sessionID: String, pcm: Data)? {
    lock.lock()
    defer { lock.unlock() }
    guard let sessionID = currentSessionID, !buffer.isEmpty else {
      currentSessionID = nil
      buffer.removeAll(keepingCapacity: true)
      return nil
    }
    let out = buffer
    buffer = Data()
    currentSessionID = nil
    return (sessionID, out)
  }
}

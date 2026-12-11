import Foundation
import OpenLessShared
import UIKit
import os

// MARK: - Production Outbound Adapters

@MainActor
final class MailboxApplicationAdapter: VoiceMailboxPort, ContentMailboxPort {
  private let mailbox: Mailbox?
  private let sharedMemory: SharedMemoryVoiceChannel?
  private var lastPublishedPhase: VoicePhase?
  private var lastPublishedPartial: String?

  init(mailbox: Mailbox?, sharedMemory: SharedMemoryVoiceChannel? = SharedContainer.voiceSharedMemory) {
    self.mailbox = mailbox
    self.sharedMemory = sharedMemory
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
    guard let mailbox else { return }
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

  func publishVocabulary(_ snapshot: VocabularySnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeVocabularySnapshot(snapshot)
    SharedContainer.post(.vocabularyChanged)
  }

  func publishCorrectionRules(_ snapshot: CorrectionRuleSnapshot) throws {
    guard let mailbox else { return }
    try mailbox.writeCorrectionRules(snapshot)
  }

  func clearKeyboardSelectionOverride() throws {
    guard let mailbox else { return }
    try mailbox.clearKeyboardSelectionOverride()
  }

  func drainPendingColdVoiceRecords() throws -> [PendingColdVoiceRecord] {
    guard let mailbox else { return [] }
    return try mailbox.drainPendingColdVoiceRecords()
  }
}

@MainActor
final class SharedHostLivenessAdapter: HostLivenessPort {
  private let probe: HostLivenessProbe?
  private let captureReadyLock: OSAllocatedUnfairLock<Bool>
  private var pingToken: DarwinNotificationToken?

  init(probe: HostLivenessProbe?) {
    self.probe = probe
    let lock = OSAllocatedUnfairLock<Bool>(initialState: false)
    self.captureReadyLock = lock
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
    captureReadyLock.withLock { $0 = captureReady }
    let heartbeat = HostHeartbeat(
      isAlive: true,
      foreground: foreground,
      pipActive: pipActive,
      captureReady: captureReady,
      activeSessionID: activeSessionID,
      updatedAt: Date()
    )
    try? probe?.writeHeartbeat(heartbeat)
  }

  func markInactive() {
    captureReadyLock.withLock { $0 = false }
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
    case .needsPermission:
      return .needsPermission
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

  var isAvailable: Bool { !audio.isInterrupted }
  var isPiPSupported: Bool { pip.isSupported }
  var isPiPActive: Bool { pip.isReady }
  var pipStatusTitle: String { pip.statusTitle }

  func activatePiP() {
    audio.setStandbyKeepAliveArmed(true)
    pip.activate(defaultHidden: true)
    pip.startIfPossible()
  }

  func deactivatePiP() {
    pip.deactivate()
    audio.setStandbyKeepAliveArmed(false)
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

/// Assembles `CoreBridge`, `NativeSpeechService`, `PiPKeepAliveController`, `OnDemandAudioController`,
/// `Mailbox`, `HostLivenessProbe`, Darwin command observers, and the 4 single-responsibility UseCases.
@MainActor
final class ApplicationServices {
  let voice: VoiceSessionUseCase
  let providers: ProviderConfigUseCase
  let content: ContentLibraryUseCase
  let account: AccountSyncUseCase

  let coreBridge: CoreBridge?
  let speechService: NativeSpeechService
  let pipController: PiPKeepAliveController
  let audioController: OnDemandAudioController
  let mailbox: Mailbox?

  private let livenessAdapter: SharedHostLivenessAdapter
  private var voiceCommandToken: DarwinNotificationToken?
  private var keyboardSelectionToken: DarwinNotificationToken?
  private var isSyncingKeyboardOverride = false
  private var returnTask: Task<Void, Never>?
  private var voiceReadyTask: Task<Void, Never>?
  private var bootstrapTask: Task<Void, Never>?
  private var handledDeepLinkSessions: Set<UUID> = []
  private var isClosed = false

  init(developerMode: Bool) {
    let dataDir = Self.resolveDataDirectory(developerMode: developerMode)
    let appGroupDir = SharedContainer.containerURL
    let openedMailbox = try? SharedContainer.sharedMailbox()
    self.mailbox = openedMailbox

    let speech = NativeSpeechService()
    let pip = PiPKeepAliveController()
    let audio = OnDemandAudioController()
    self.speechService = speech
    self.pipController = pip
    self.audioController = audio

    let bridge: CoreBridge?
    do {
      bridge = try CoreBridge(
        dataDirectory: dataDir,
        appGroupDirectory: appGroupDir,
        developerMode: developerMode
      )
    } catch {
      NSLog("[ApplicationServices] CoreBridge primary init failed: %@; clearing corrupt sync cache and retrying", error.localizedDescription)
      let syncDir = dataDir.appendingPathComponent("encrypted-sync", isDirectory: true)
      try? FileManager.default.removeItem(at: syncDir)
      do {
        bridge = try CoreBridge(
          dataDirectory: dataDir,
          appGroupDirectory: appGroupDir,
          developerMode: developerMode
        )
      } catch let retryError {
        NSLog("[ApplicationServices] CoreBridge retry init failed: %@", retryError.localizedDescription)
        bridge = nil
      }
    }
    self.coreBridge = bridge
    let corePort: any CoreControlPort = bridge ?? UnavailableCoreControlPort()

    let mailboxAdapter = MailboxApplicationAdapter(mailbox: openedMailbox)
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
      stagedAudio: stagedAdapter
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
      bridge.onEvent = { [weak self] event in
        Task { @MainActor [weak self] in
          if event.name == "nativeTranscribeFinish" || event.name == "nativeTranscribeCancel",
             let remaining = mainCoalescer.drain()
          {
            try? speechRef.feedPCM(sessionID: remaining.sessionID, data: remaining.pcm)
          }
          await self?.voice.handleCoreEvent(event)
        }
      }
    }

    // 2. Wire audio/PiP recovery & state heartbeat updates.
    audioController.onMediaServicesReset = { [weak self] in
      self?.pipController.handleMediaServicesReset()
      self?.voice.publishLiveness()
    }
    audioController.onActiveCaptureInterrupted = { [weak self] message in
      Task { @MainActor [weak self] in
        await self?.voice.handleCaptureInterrupted(message)
      }
    }
    audioController.onStateChanged = { [weak self] in
      self?.voice.publishLiveness()
    }
    pipController.onStateChanged = { [weak self] in
      self?.voice.publishLiveness()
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
        } else if !status.isDownloading {
          // Seamless upgrade migration: users upgrading from bundled SenseVoice automatically
          // switch to Apple system speech until they explicitly download SenseVoice on demand.
          try? await self.providers.setActiveProvider(
            kind: .asr,
            channelID: LocalSpeechEngineKind.appleSpeechAnalyzer.providerID
          )
          await self.voice.selectLocalEngine(.appleSpeechAnalyzer)
        }
      }
    }

    // 4. Refresh History & Activity stats after every voice session completes.
    voice.onHistoryUpdated = { [weak self] in
      await self?.content.reloadHistoryPreservingFilter()
      await self?.content.loadActivityStats()
    }

    // 4b. Reload all synced product libraries immediately after E2EE cloud sync commits.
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
        await self?.voice.processPendingIPCCommand()
        Task { @MainActor [weak self] in
          await self?.syncKeyboardSelectionOverrideFromMailbox()
        }
      }
    }
    keyboardSelectionToken = SharedContainer.observe(.preferencesChanged) { [weak self] in
      Task { @MainActor [weak self] in
        await self?.syncKeyboardSelectionOverrideFromMailbox()
      }
    }

    Task.detached(priority: .utility) {
      SharedContainer.cleanupExpiredStagedAudio()
    }
  }

  /// Atomically applies any pending style pack or translation language selection made from the
  /// Keyboard into CoreHost and clears the override ONLY AFTER commit succeeds — so stale overrides
  /// never revert Main App choices on cold launch and transient boot errors are safely retried.
  func syncKeyboardSelectionOverrideFromMailbox() async {
    guard !isClosed, !isSyncingKeyboardOverride,
          let mailbox,
          let override = try? mailbox.keyboardSelectionOverride()
    else {
      return
    }
    isSyncingKeyboardOverride = true
    defer { isSyncingKeyboardOverride = false }

    // Drop expired overrides older than 12 hours so ancient unconsumed records never ambush Main App.
    if Date().timeIntervalSince(override.updatedAt) > 12 * 3600 {
      try? mailbox.clearKeyboardSelectionOverride(matchingID: override.id)
      return
    }

    var allSucceeded = true
    if let styleID = override.stylePackID, !styleID.isEmpty,
       content.installedStylesState.value?.activeStylePackId != styleID
    {
      do {
        try await content.setActiveStylePack(id: styleID, clearKeyboardOverride: false)
      } catch {
        allSucceeded = false
      }
    }
    if let target = override.targetLanguage, !target.isEmpty,
       content.translationState.value?.targetLanguage != target
    {
      do {
        try await content.setTranslationDefault(language: target, clearKeyboardOverride: false)
      } catch {
        allSucceeded = false
      }
    }
    if allSucceeded {
      try? mailbox.clearKeyboardSelectionOverride(matchingID: override.id)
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
      try? self.mailbox?.recoverUncertainInsertions()
      self.voice.publishIdleStatusIfNotBusy()
      if self.voice.preferences.pipAutoKeepAlive && self.pipController.isSupported {
        self.voice.activatePiPKeepAlive()
      }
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
      // Only consume pending IPC command if a deep-link handler isn't already driving that session.
      if let latest = try? self.mailbox?.latestCommand(),
         !self.handledDeepLinkSessions.contains(latest.sessionID)
      {
        await self.voice.processPendingIPCCommand()
      }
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
    guard let deepLink = VoiceStartDeepLink.parse(url) else { return false }
    handledDeepLinkSessions.insert(deepLink.sessionID)

    let fallbackDocID: String = {
      if let doc = deepLink.documentIdentifier, !doc.isEmpty { return doc }
      if let host = deepLink.hostBundleID, !host.isEmpty { return "host:\(host)" }
      return "host:unknown"
    }()

    if let stagedFilename = deepLink.stagedAudioFilename, !stagedFilename.isEmpty {
      // Arm PiP immediately on cold wake so all subsequent sessions stay 0-jump!
      voice.activatePiPKeepAlive()

      let existingCommand: VoiceIPCCommand?
      if let latest = try? mailbox?.latestCommand(),
         latest.sessionID == deepLink.sessionID,
         latest.action == .processStagedAudio
      {
        existingCommand = try? mailbox?.consumeCommand(id: latest.id)
      } else {
        existingCommand = nil
      }

      let alreadyProcessingSameSession = (existingCommand == nil && voice.activeSessionID == deepLink.sessionID)
      let command = existingCommand ?? VoiceIPCCommand(
        sessionID: deepLink.sessionID,
        action: .processStagedAudio,
        intent: KeyboardVoiceIntent(
          sessionID: deepLink.sessionID,
          mode: deepLink.mode,
          stylePackID: deepLink.stylePackID,
          targetLanguage: deepLink.targetLanguage,
          inputTarget: InputTarget(documentIdentifier: fallbackDocID, hostBundleHint: deepLink.hostBundleID)
        ),
        stagedAudioFilename: stagedFilename
      )

      Task { @MainActor [weak self] in
        guard let self else { return }
        defer { self.handledDeepLinkSessions.remove(deepLink.sessionID) }
        // Never block cold staged audio behind UI library/provider RPCs (`ensureVoicePipelineReady`);
        // CoreBridge is already live and the deep link carries exact mode/style/targetLanguage.
        Task { @MainActor [weak self] in
          await self?.ensureVoicePipelineReady()
        }
        if alreadyProcessingSameSession {
          await self.voice.waitForSessionCompletion(sessionID: deepLink.sessionID)
        } else {
          await self.voice.handleIPCCommand(command)
        }
        // Guarantee PiP keep-alive is armed & started before returning to the host app.
        self.voice.activatePiPKeepAlive()
        self.pipController.startIfPossible()
        self.voice.publishLiveness()
        if let bundleID = deepLink.hostBundleID {
          _ = await HostAppReturner.returnToHost(bundleID: bundleID)
        }
      }
      return true
    }

    // Arm PiP keep-alive and start capture IMMEDIATELY (run UI readiness in parallel!).
    voice.activatePiPKeepAlive()
    let intent: KeyboardVoiceIntent
    if let latest = try? mailbox?.latestCommand(),
       latest.sessionID == deepLink.sessionID,
       latest.action == .startPiP,
       let consumed = try? mailbox?.consumeCommand(id: latest.id)
    {
      intent = consumed.intent
    } else {
      intent = KeyboardVoiceIntent(
        sessionID: deepLink.sessionID,
        mode: deepLink.mode,
        stylePackID: deepLink.stylePackID,
        targetLanguage: deepLink.targetLanguage,
        inputTarget: InputTarget(documentIdentifier: fallbackDocID, hostBundleHint: deepLink.hostBundleID)
      )
    }
    Task { @MainActor [weak self] in
      guard let self else { return }
      defer { self.handledDeepLinkSessions.remove(deepLink.sessionID) }
      Task { @MainActor [weak self] in
        await self?.ensureVoicePipelineReady()
      }
      await self.voice.startSession(intent: intent)
    }

    returnTask?.cancel()
    returnTask = HostAppReturner.scheduleReturn(
      hostBundleID: deepLink.hostBundleID,
      isRecordingReady: { [weak self] in
        self?.voice.activeSessionID == deepLink.sessionID && self?.voice.phase == .recording
      },
      waitUntilReady: { [weak self] maxWaitMs in
        guard let self else { return false }
        return await self.voice.waitForRecordingReady(
          sessionID: deepLink.sessionID,
          maxWaitMilliseconds: maxWaitMs
        )
      },
      onBeforeBackground: { [weak self] in
        self?.pipController.startIfPossible()
        self?.voice.publishLiveness()
      },
      onManualReturnNeeded: {}
    )
    return true
  }

  func handleSceneActiveChanged(isForeground: Bool, isBackground: Bool = false) {
    pipController.handleScenePhaseChanged(isForeground: isForeground)
    voice.handleSceneActiveChanged(isForeground: isForeground)
    if isForeground {
      account.handleSceneForegrounded()
      Task { @MainActor [weak self] in
        guard let self else { return }
        await self.ensureVoicePipelineReady()
        await self.syncKeyboardSelectionOverrideFromMailbox()
        // Brief runloop yield (20ms instead of 150ms) so `.onOpenURL` registers `handledDeepLinkSessions`
        // before foreground recovery inspects `latestCommand()`.
        try? await Task.sleep(for: .milliseconds(20))
        guard !self.isClosed else { return }
        if let latest = try? self.mailbox?.latestCommand(),
           !self.handledDeepLinkSessions.contains(latest.sessionID),
           !self.voice.phase.isBusy
        {
          await self.voice.processPendingIPCCommand()
        }
        await self.voice.ingestPendingColdVoiceRecords()
        await self.content.syncCorrectionRulesSnapshot()
      }
    } else if isBackground {
      account.handleSceneBackgrounded()
      let bgTaskID = UIApplication.shared.beginBackgroundTask(withName: "OpenLessBackgroundFlush")
      Task { @MainActor [weak self] in
        defer {
          if bgTaskID != .invalid {
            UIApplication.shared.endBackgroundTask(bgTaskID)
          }
        }
        guard let self else { return }
        await self.content.flushPendingDeletionsImmediately()
        // Always close the App Group SQLite WAL descriptor when idle on background so iOS
        // never terminates the process with 0xDEAD10CC; Mailbox lazily reopens on next IPC access.
        if !self.voice.phase.isBusy {
          await Task.detached(priority: .utility) {
            SharedContainer.closeSharedMailbox(checkpoint: true)
          }.value
        }
      }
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
    account.close()
    pipController.deactivate()
    livenessAdapter.markInactive()
    coreBridge?.close()
  }

  private static func resolveDataDirectory(developerMode _: Bool) -> URL {
    let base = FileManager.default.urls(for: .applicationSupportDirectory, in: .userDomainMask).first
      ?? FileManager.default.temporaryDirectory
    let dir = base.appendingPathComponent("OpenLessCore", isDirectory: true)
    try? FileManager.default.createDirectory(at: dir, withIntermediateDirectories: true)
    return dir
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

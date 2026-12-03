import Foundation
import OpenLessShared
import UIKit

/// Bootstrap facade. Construct once per open CoreBridge, replacing its legacy voice
/// callback owner. Views can migrate independently while their old store types compile.
@MainActor final class ApplicationServices {
  let voice: VoiceSessionUseCase
  let providers: ProviderConfigUseCase
  let content: ContentLibraryUseCase
  let account: AccountSyncUseCase
  private let mailbox: Mailbox
  private let audio: OnDemandAudioController
  private let pip: PiPKeepAliveController
  private let speech: NativeSpeechService
  private let returner = HostAppReturner()
  private var commandObserver: MailboxObserver?
  private var commandTasks: [UUID: Task<Void, Never>] = [:]
  private var backgroundTask = UIBackgroundTaskIdentifier.invalid
  private nonisolated(unsafe) var syncObserver: NSObjectProtocol?
  private var handledContentCommands: [UUID] = []
  private var isShutDown = false

  var onPiPStateChanged: (() -> Void)?
  var onVoiceCompleted: (() -> Void)?
  var isPiPSupported: Bool { pip.isSupported }
  var pipActive: Bool { pip.isActive }
  var pipStatusTitle: String { pip.statusTitle }
  var pipLastError: String? { pip.lastError }
  var isBackgroundAudioSessionActive: Bool {
    voice.snapshot.phase.isBusy || pip.isActive || audio.isStandbyKeepAliveRunning
  }
  var diagnosticSummary: String {
    [pip.diagnosticSummary, audio.diagnosticSummary].joined(separator: "\n")
  }

  func armKeepAlive(defaultHidden: Bool) {
    pip.arm(defaultHidden: defaultHidden)
    audio.setStandbyKeepAliveArmed(true)
    onPiPStateChanged?()
  }

  func activatePiPKeepAlive(defaultHidden: Bool) {
    pip.arm(defaultHidden: defaultHidden)
    audio.setStandbyKeepAliveArmed(true)
    pip.startIfPossible()
    onPiPStateChanged?()
  }

  func prepareSpeech(provider: String, allowDownload: Bool) async throws {
    try await speech.prepare(provider: provider, allowDownload: allowDownload)
  }

  init(core: CoreBridge, mailbox: Mailbox, audio: OnDemandAudioController = OnDemandAudioController(),
    pip: PiPKeepAliveController = PiPKeepAliveController(), speech: NativeSpeechService = NativeSpeechService()) throws {
    self.mailbox = mailbox; self.audio = audio; self.pip = pip; self.speech = speech
    let mailboxAdapter = ApplicationMailboxAdapter(mailbox)
    providers = ProviderConfigUseCase(core: core, mailbox: mailboxAdapter,
      speech: NativeSpeechPreparationAdapter(speech))
    let journal = FileContentDeletionJournal(url: mailbox.databaseURL.deletingLastPathComponent()
      .appendingPathComponent("pending-content-deletions.json"))
    content = try ContentLibraryUseCase(core: core, journal: journal, mailbox: mailboxAdapter)
    account = AccountSyncUseCase(core: core, cache: VerifiedAccountCacheAdapter())
    let processor = CoreVoiceProcessingAdapter(core: core, speech: speech)
    voice = VoiceSessionUseCase(audio: HostAudioRuntimeAdapter(audio: audio, pip: pip),
      processing: processor, mailbox: mailboxAdapter)
    content.onCapabilitiesChanged = { [weak providerUseCase = providers] in try await providerUseCase?.republishCapabilities() }
    voice.onCompletion = { [weak self] in
      Task { @MainActor [weak self] in
        try? await self?.content.refreshKeyboardVocabulary()
        self?.onVoiceCompleted?()
      }
    }
    pip.onStateChanged = { [weak self] in
      self?.onPiPStateChanged?()
    }
    audio.onMediaServicesReset = { [weak self] in
      self?.pip.handleMediaServicesReset()
      self?.onPiPStateChanged?()
    }
    audio.onActiveCaptureInterrupted = { [weak self] _ in
      guard let self, let id = self.voice.snapshot.sessionID else { return }
      Task { await self.voice.cancel(sessionID: id) }
    }
    commandObserver = MailboxObserver(name: SharedContainer.voiceCommandNotification) { [weak self] in
      self?.consumeVoiceCommand()
    }
    syncObserver = NotificationCenter.default.addObserver(forName: .openlessCoreSyncRestoreCommitted,
      object: nil, queue: .main) { [weak self] _ in
      Task { @MainActor [weak self] in
        guard let self, !self.isShutDown else { return }
        try? await providers.reconcileRuntime()
        try? await content.refreshKeyboardVocabulary()
      }
    }
  }
  deinit { if let syncObserver { NotificationCenter.default.removeObserver(syncObserver) } }

  func activate() async {
    guard !isShutDown else { return }
    consumeVoiceCommand()
    try? await providers.refresh()
    try? await providers.republishCapabilities()
    try? await content.refreshKeyboardVocabulary()
    await account.load()
    try? await content.flushPendingDeletions()
    consumeVoiceCommand()
  }

  /// Await before replacing/closing Core, so old tasks cannot retain hardware or publish
  /// into the next account/developer-mode connection.
  func shutdown() async {
    guard !isShutDown else { return }
    isShutDown = true
    providers.invalidateConnection()
    content.invalidateConnection()
    commandObserver = nil
    if let syncObserver { NotificationCenter.default.removeObserver(syncObserver) }
    syncObserver = nil
    for task in commandTasks.values { task.cancel() }
    if let id = voice.snapshot.sessionID { await voice.cancel(sessionID: id) }
    await audio.cancelCapture()
    audio.setStandbyKeepAliveArmed(false)
    pip.stop(); returner.cancel()
    await account.shutdown()
    try? await content.flushPendingDeletions()
    await speech.release()
    endBackgroundTask()
    mailbox.close(checkpoint: true)
  }

  func consumeVoiceCommand() {
    guard !isShutDown, let command = try? mailbox.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey),
      !command.isExpired(), commandTasks[command.id] == nil else { return }
    // A process restart must republish an already committed insertion, not run the same
    // staged recording again with a fresh insertion ID.
    if command.action != .cancel,
      let previous = try? mailbox.value(VoiceHostSnapshot.self, for: VoiceHostSnapshot.mailboxKey),
      previous.sessionID == command.sessionID, previous.phase == .done,
      let insertionID = previous.insertionID, (try? mailbox.insertion(insertionID)) != nil {
      SharedContainer.post(SharedContainer.voiceStateNotification)
      return
    }
    commandTasks[command.id] = Task { @MainActor [weak self] in
      guard let self, !self.isShutDown else { return }
      defer { commandTasks[command.id] = nil }
      do {
        if command.action == .vocabularyDecision {
          guard !handledContentCommands.contains(command.id), let decision = command.vocabularyDecision else { return }
          handledContentCommands.append(command.id)
          if handledContentCommands.count > 64 { handledContentCommands.removeFirst() }
          try await content.applyVocabularyDecision(decision)
          return
        }
        let pcm: Data?
        if let staged = command.stagedAudio {
          pcm = try readStagedAudio(staged, expectedSessionID: command.sessionID)
        } else { pcm = nil }
        await voice.handle(command, stagedPCM: pcm)
      } catch {
        guard !isShutDown else { return }
        let snapshot = VoiceHostSnapshot(phase: .error, sessionID: command.sessionID,
          hostAlive: true, errorMessage: "录音数据不可用，请重新录音。")
        try? mailbox.set(snapshot, for: VoiceHostSnapshot.mailboxKey)
        SharedContainer.post(SharedContainer.voiceStateNotification)
      }
    }
  }

  func handleVoiceDeepLink(_ url: URL) -> Bool {
    guard !isShutDown, let link = VoiceStartDeepLink.parse(url) else { return false }
    returner.captureSystemBackAction(expectedBundleID: link.hostBundleID)
    voice.armKeepAlive()
    // Staged requests are consumed as processing commands; never start a second mic.
    consumeVoiceCommand()
    returner.scheduleReturn(hostBundleID: link.hostBundleID,
      isRecordingReady: { [weak self] in
        guard let snapshot = self?.voice.snapshot else { return false }
        return snapshot.captureReady || snapshot.phase == .processing || snapshot.phase == .done
      }, onBeforeBackground: { [weak self] in self?.pip.startIfPossible() }, onManualReturnNeeded: {})
    return true
  }

  func handleScenePhaseChanged(isForeground: Bool) {
    guard !isShutDown else { return }
    pip.handleScenePhaseChanged(isForeground: isForeground)
    if isForeground {
      consumeVoiceCommand()
      Task { [content] in try? await content.flushPendingDeletions() }
      return
    }
    guard backgroundTask == .invalid else { return }
    backgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Flush content deletions") { [weak self] in
      Task { @MainActor [weak self] in self?.endBackgroundTask() }
    }
    Task { [weak self] in
      guard let self else { return }
      try? await content.flushPendingDeletions()
      endBackgroundTask()
      if !audio.isCapturing && !audio.isStandbyKeepAliveRunning { mailbox.close(checkpoint: true) }
    }
  }
  private func endBackgroundTask() {
    guard backgroundTask != .invalid else { return }
    UIApplication.shared.endBackgroundTask(backgroundTask)
    backgroundTask = .invalid
  }

  private func readStagedAudio(_ staged: VoiceStagedAudio, expectedSessionID: UUID) throws -> Data {
    guard staged.id == expectedSessionID else { throw ApplicationFailure.invalidAudio }
    let url = mailbox.databaseURL.deletingLastPathComponent()
      .appendingPathComponent(VoiceStagedAudio.directoryName, isDirectory: true)
      .appendingPathComponent(staged.fileName)
    let resource = try url.resourceValues(forKeys: [.isSymbolicLinkKey, .isRegularFileKey, .fileSizeKey])
    guard resource.isSymbolicLink != true, resource.isRegularFile == true,
      let size = resource.fileSize,
      size >= VoiceStagedAudio.minimumBytes,
      size <= VoiceStagedAudio.maximumBytes,
      size.isMultiple(of: 2)
    else { throw ApplicationFailure.invalidAudio }
    let data = try Data(contentsOf: url)
    try? FileManager.default.removeItem(at: url)
    return data
  }
}

import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

extension Notification.Name {
  static let openlessCoreConfigurationChanged = Notification.Name("app.openless.ios.coreConfigurationChanged")
}

@MainActor
final class AppController: ObservableObject {
  static let shared = AppController()
  @Published var preferences = KeyboardPreferences() {
    didSet {
      guard !suppressPreferencesSync else { return }
      if let data = try? SharedContract.encode(preferences) {
        UserDefaults.standard.set(data, forKey: SharedContract.preferencesKey)
      }
      do { try mailbox?.set(preferences, for: SharedContract.preferencesKey) } catch {
        errorMessage = error.localizedDescription
      }
      SharedContainer.post(SharedContainer.stateNotification)
      syncVoiceCaptureModeWithRuntime()
    }
  }
  @Published var voicePhase: VoicePhase = .inactive
  @Published var keyboardVoiceCapabilities: KeyboardVoiceCapabilities?
  @Published var pending: [InsertionRequest] = []
  @Published var resultText = ""
  @Published var errorMessage: String?
  @Published var coreReady = false
  @Published var groupAvailable = false
  @Published var speechPrepared = false
  @Published var preparing = false
  @Published var needsDownload = false
  @Published var diagnostics = ""
  @Published private(set) var pipActive = false
  @Published private(set) var pipStatusTitle = "未开启"
  @Published private(set) var developerMode = UserDefaults.standard.bool(forKey: "ol.ios.developerMode")
  @Published private(set) var runtimeID = UUID()
  @Published var restarting = false
  let developer = DeveloperSettings()
  let library = ProductLibrary()
  private(set) var vocabularyBridge: VocabularyBridge?
  var currentProviderType: String? {
    guard developerMode else { return "ios-sensevoice" }
    guard let configuration = developer.configuration else { return nil }
    return configuration.isOmni ? "omni" : configuration.activeASR?.providerType
  }
  var asrTitle: String {
    guard developerMode else { return "SenseVoice Small · 本机识别" }
    guard let configuration = developer.configuration else { return "正在读取提供商" }
    if configuration.isOmni {
      let model = configuration.activeOmni?.model.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
      return model.isEmpty ? "全模态 · \(configuration.active.omni)" : "全模态 · \(model)"
    }
    guard let asr = configuration.activeASR else { return "请选择 ASR 提供商" }
    let model = asr.model.trimmingCharacters(in: .whitespacesAndNewlines)
    return model.isEmpty ? asr.title : "\(asr.title) · \(model)"
  }

  private var developerObservation: AnyCancellable?
  let interfacePreferences = InterfacePreferences()
  var styleLibraryCore: CoreBridge? { coreReady && !restarting ? core : nil }
  var styleLibraryActivityBusy: Bool { voicePhase.isBusy || preparing || restarting }
  var isBackgroundAudioSessionActive: Bool {
    voicePhase.isBusy || pipKeepAlive.isActive || audioController.isStandbyKeepAliveRunning
  }
  var isPiPSupported: Bool { pipKeepAlive.isSupported }
  var pipLastError: String? { pipKeepAlive.lastError }
  var keyboardExtensionStatus: KeyboardExtensionStatus? {
    try? mailbox?.value(KeyboardExtensionStatus.self, for: KeyboardExtensionStatus.mailboxKey)
  }
  private var core: CoreBridge?
  private var mailbox: Mailbox?
  private var settingsObserver: MailboxObserver?
  private var voiceCommandObserver: MailboxObserver?
  private let speech = NativeSpeechService()
  private let pipKeepAlive = PiPKeepAliveController()
  private let audioController = OnDemandAudioController()
  private let hostReturner = HostAppReturner()
  private var notificationTokens: [NSObjectProtocol] = []
  private var startTask: Task<Void, Never>?
  private var capabilityTask: Task<Void, Never>?
  private var capabilityRevision = UUID()
  private var speechPreparationRevision = UUID()
  private var syncRestoreRefreshTask: Task<Void, Never>?
  private var suppressPreferencesSync = false

  // Active Mode A voice session state
  private var activeClientSessionID: UUID?
  private var activeCoreSessionID: String?
  private var activeInsertionID: UUID?
  private var activeTarget: InputTarget?
  private var activeIntent: KeyboardVoiceIntent?
  private var activeCaptureReady = false
  private var activePartialText = ""
  private var lastHandledCommandID: UUID?
  private var lastLevelPublishUptime: TimeInterval = 0
  private var pendingColdStartLink: VoiceStartDeepLink?
  private var vocabularyRefreshTask: Task<Void, Never>?

  init() {
    developerObservation = developer.objectWillChange.sink { [weak self] _ in
      MainActor.assumeIsolated { self?.objectWillChange.send() }
    }
    suppressPreferencesSync = true
    if let data = UserDefaults.standard.data(forKey: SharedContract.preferencesKey),
      let saved = try? SharedContract.decode(KeyboardPreferences.self, from: data),
      saved.version == 1
    {
      preferences = saved
    }
    do {
      mailbox = try SharedContainer.openMailbox()
      groupAvailable = true
      if let saved = try mailbox?.value(
        KeyboardPreferences.self, for: SharedContract.preferencesKey), saved.version == 1
      {
        preferences = saved
        if let encoded = try? SharedContract.encode(saved) {
          UserDefaults.standard.set(encoded, forKey: SharedContract.preferencesKey)
        }
      }
      try mailbox?.set(preferences, for: SharedContract.preferencesKey)
      try mailbox?.recoverUncertainInsertions()
      pending = try mailbox?.pendingInsertions() ?? []
    } catch {
      groupAvailable = false
    }
    suppressPreferencesSync = false

    wireVoiceControllers()

    interfacePreferences.connect(mailbox: mailbox) {
      SharedContainer.post(SharedContainer.stateNotification)
    }
    settingsObserver = MailboxObserver(name: SharedContainer.stateNotification) { [weak self] in
      guard let self,
        let saved = try? self.mailbox?.value(
          KeyboardPreferences.self, for: SharedContract.preferencesKey),
        saved.version == 1, saved != self.preferences
      else { return }
      self.suppressPreferencesSync = true
      self.preferences = saved
      if let encoded = try? SharedContract.encode(saved) {
        UserDefaults.standard.set(encoded, forKey: SharedContract.preferencesKey)
      }
      self.suppressPreferencesSync = false
      self.syncVoiceCaptureModeWithRuntime()
    }
    voiceCommandObserver = MailboxObserver(name: SharedContainer.voiceCommandNotification) { [weak self] in
      self?.handleIncomingVoiceCommand()
    }
    notificationTokens.append(
      NotificationCenter.default.addObserver(
        forName: Notification.Name("app.openless.ios.coreSyncRestoreCommitted"),
        object: nil,
        queue: .main
      ) { [weak self] _ in
        Task { @MainActor [weak self] in
          self?.handleCoreSyncRestoreCommitted()
        }
      }
    )

    syncVoiceCaptureModeWithRuntime()
    startTask = Task { await loadCore() }
  }

  private func wireVoiceControllers() {
    pipKeepAlive.onStateChanged = { [weak self] in
      guard let self else { return }
      self.pipActive = self.pipKeepAlive.isActive
      self.pipStatusTitle = self.pipKeepAlive.statusTitle
      self.publishVoiceHostSnapshot()
    }
    audioController.onMediaServicesReset = { [weak self] in
      self?.pipKeepAlive.handleMediaServicesReset()
      self?.publishVoiceHostSnapshot()
    }
    audioController.onActiveCaptureInterrupted = { [weak self] message in
      self?.abortActiveVoiceSession(errorMessage: message)
    }
  }

  private func syncVoiceCaptureModeWithRuntime() {
    let usesPiP = preferences.voiceCaptureMode == .pipOnDemand
    if usesPiP {
      pipKeepAlive.arm(defaultHidden: preferences.pipDefaultHidden)
      audioController.setStandbyKeepAliveArmed(true)
    } else {
      pipKeepAlive.stop()
      audioController.setStandbyKeepAliveArmed(false)
    }
    pipActive = pipKeepAlive.isActive
    pipStatusTitle = pipKeepAlive.statusTitle
    publishVoiceHostSnapshot()
  }

  func activatePiPKeepAlive() {
    guard preferences.voiceCaptureMode == .pipOnDemand else { return }
    pipKeepAlive.arm(defaultHidden: preferences.pipDefaultHidden)
    audioController.setStandbyKeepAliveArmed(true)
    pipKeepAlive.startIfPossible()
    pipActive = pipKeepAlive.isActive
    pipStatusTitle = pipKeepAlive.statusTitle
    publishVoiceHostSnapshot()
  }

  func handleScenePhaseChanged(_ phase: ScenePhase) {
    switch phase {
    case .active:
      interfacePreferences.reload()
      refreshHistory()
      pipKeepAlive.handleScenePhaseChanged(isForeground: true)
      if preferences.voiceCaptureMode == .pipOnDemand {
        audioController.setStandbyKeepAliveArmed(true)
      }
      publishVoiceHostSnapshot()
    case .background:
      pipKeepAlive.handleScenePhaseChanged(isForeground: false)
      publishVoiceHostSnapshot()
      if !isBackgroundAudioSessionActive {
        mailbox?.close(checkpoint: true)
      }
    case .inactive:
      break
    @unknown default:
      break
    }
  }

  func handleVoiceDeepLink(_ url: URL) -> Bool {
    guard let deepLink = VoiceStartDeepLink.parse(url) else { return false }
    hostReturner.captureSystemBackAction(expectedBundleID: deepLink.hostBundleID)

    if deepLink.mode == .pipOnDemand {
      pipKeepAlive.arm(defaultHidden: preferences.pipDefaultHidden)
      audioController.setStandbyKeepAliveArmed(true)
    }

    if coreReady && !restarting {
      startColdStartVoiceSession(deepLink)
    } else {
      pendingColdStartLink = deepLink
    }
    return true
  }

  private func startColdStartVoiceSession(_ deepLink: VoiceStartDeepLink) {
    pendingColdStartLink = nil

    let command = try? mailbox?.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey)
    let matchingTarget = (command?.sessionID == deepLink.sessionID) ? command?.target : nil

    startVoiceSession(
      clientSessionID: deepLink.sessionID,
      target: matchingTarget,
      intent: deepLink.intent,
      fromColdStartURL: true
    )

    hostReturner.scheduleReturn(
      hostBundleID: deepLink.hostBundleID,
      isRecordingReady: { [weak self] in
        self?.voicePhase == .recording && self?.activeCaptureReady == true
      },
      onBeforeBackground: { [weak self] in
        guard let self, self.preferences.voiceCaptureMode == .pipOnDemand || deepLink.mode == .pipOnDemand else { return }
        self.pipKeepAlive.startIfPossible()
      },
      onManualReturnNeeded: {}
    )
  }

  private func loadCore() async {
    do {
      let directory = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      ).appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      core = try await CoreBridge.open(directory: directory, developerMode: developerMode)
      core?.setAudioSink { [speech] sessionID, pcm in
        speech.consumeFromCore(pcm, id: sessionID)
      }
      core?.onAudio = { [weak self] sessionID, pcm in
        guard let self else { return }
        do {
          try self.speech.consume(pcm, id: sessionID)
        } catch {
          self.abortActiveVoiceSession(errorMessage: error.localizedDescription)
        }
      }
      core?.onAudioFailure = { [weak self] _, message in
        self?.abortActiveVoiceSession(errorMessage: message)
      }
      core?.onEvent = { [weak self] event in
        self?.handleCoreEvent(event)
      }
      core?.onConfigurationMutation = { [weak self] in
        guard let self else { return }
        self.invalidateKeyboardCapabilities()
        self.scheduleVocabularyBridgeRefresh()
        NotificationCenter.default.post(name: .openlessCoreConfigurationChanged, object: nil)
        if self.developerMode {
          Task { @MainActor [weak self] in
            await self?.developer.refresh(afterMutation: true)
          }
        }
      }
      library.connect(core)
      if let core {
        vocabularyBridge = VocabularyBridge(control: { [weak self, weak core] action in
          guard let core, self?.core === core else { throw VocabularyBridgeError.stale }
          let data = try await core.control(action)
          guard self?.core === core else { throw VocabularyBridgeError.stale }
          return data
        }, mailbox: mailbox)
        refreshVocabularyBridge()
      }
      developer.connect(core)
      developer.onConfigurationChange = { [weak self] affectsSpeech in
        if affectsSpeech { self?.invalidateSpeechPreparation() }
        NotificationCenter.default.post(name: .openlessCoreConfigurationChanged, object: nil)
        self?.refreshHistory()
      }
      if developerMode { await developer.refresh() }
      coreReady = true
      await refreshKeyboardCapabilities()
      refreshHistory()
      publishVoiceHostSnapshot()

      if let pendingColdStart = pendingColdStartLink {
        startColdStartVoiceSession(pendingColdStart)
      }
    } catch {
      errorMessage = error.localizedDescription
    }
  }

  // MARK: - Mode A Cross-Process Voice Command Handling

  private func handleIncomingVoiceCommand() {
    guard let mailbox,
      let command = try? mailbox.value(VoiceIPCCommand.self, for: VoiceIPCCommand.mailboxKey),
      command.id != lastHandledCommandID,
      !command.isExpired()
    else { return }
    lastHandledCommandID = command.id

    switch command.action {
    case .start:
      guard coreReady, !restarting else { return }
      // In background, only accept zero-jump start when PiP / standby audio session is active.
      if UIApplication.shared.applicationState != .active && !pipKeepAlive.isActive && !audioController.isStandbyKeepAliveRunning {
        return
      }
      startVoiceSession(
        clientSessionID: command.sessionID,
        target: command.target,
        intent: command.intent ?? KeyboardVoiceIntent(),
        fromColdStartURL: false
      )
    case .stop:
      stopVoiceSession(clientSessionID: command.sessionID)
    case .cancel:
      cancelVoiceSession(clientSessionID: command.sessionID)
    case .vocabularyDecision:
      guard let decision = command.vocabularyDecision, let vocabularyBridge else { return }
      Task { @MainActor [weak self] in
        try? await vocabularyBridge.apply(decision)
        SharedContainer.post(SharedContainer.stateNotification)
        self?.refreshHistory()
      }
    case .processTranscript:
      guard coreReady, !restarting,
            let rawText = command.rawText, !rawText.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty else {
        return
      }
      processKeyboardTranscript(
        clientSessionID: command.sessionID,
        rawText: rawText,
        target: command.target,
        intent: command.intent ?? KeyboardVoiceIntent()
      )
    }
  }

  private func processKeyboardTranscript(
    clientSessionID: UUID,
    rawText: String,
    target: InputTarget?,
    intent: KeyboardVoiceIntent
  ) {
    guard let core else { return }
    publishVoiceHostSnapshot(
      overrideSessionID: clientSessionID,
      overridePhase: .processing
    )
    var intentObject: [String: Any] = ["kind": intent.kind.rawValue]
    if let targetLanguage = intent.targetLanguage {
      intentObject["targetLanguage"] = targetLanguage
    }
    if let stylePackID = intent.stylePackID {
      intentObject["stylePackID"] = stylePackID
    }
    let payload: [String: Any] = [
      "action": "processTranscript",
      "rawText": rawText,
      "intent": intentObject,
    ]
    Task { @MainActor [weak self, weak core] in
      guard let self, let core, self.core === core else { return }
      struct TranscriptResult: Decodable { let text: String }
      do {
        let data = try await core.control(payload)
        let processed = try JSONDecoder().decode(TranscriptResult.self, from: data).text
        let insertionText = processed.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty ? rawText : processed
        let fallbackTarget = target ?? InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 0)
        let insertion = InsertionRequest(sessionID: clientSessionID, target: fallbackTarget, text: insertionText)
        try self.mailbox?.storeInsertion(insertion)
        self.pending = (try? self.mailbox?.pendingInsertions()) ?? self.pending
        self.publishVoiceHostSnapshot(
          overrideSessionID: clientSessionID,
          overridePhase: .done,
          insertionID: insertion.id
        )
      } catch {
        self.publishVoiceHostSnapshot(
          overrideSessionID: clientSessionID,
          overridePhase: .error,
          errorMessage: error.localizedDescription
        )
      }
    }
  }

  private func startVoiceSession(
    clientSessionID: UUID,
    target: InputTarget?,
    intent: KeyboardVoiceIntent,
    fromColdStartURL: Bool
  ) {
    guard let core, coreReady, !restarting else { return }
    if activeClientSessionID == clientSessionID {
      publishVoiceHostSnapshot()
      return
    }
    if activeClientSessionID != nil {
      abortActiveVoiceSession(errorMessage: nil)
    }

    activeClientSessionID = clientSessionID
    activeCoreSessionID = nil
    activeInsertionID = nil
    activeTarget = target
    activeIntent = intent
    activeCaptureReady = false
    activePartialText = ""
    errorMessage = nil
    voicePhase = .starting
    pipKeepAlive.updateDisplay(phase: .starting, defaultHidden: preferences.pipDefaultHidden)
    publishVoiceHostSnapshot()

    var intentDict: [String: Any] = ["kind": intent.kind.rawValue]
    if let targetLang = intent.targetLanguage { intentDict["targetLanguage"] = targetLang }
    if let style = intent.stylePackID { intentDict["stylePackID"] = style }

    let accepted = core.command([
      "operation": "start",
      "clientSessionID": clientSessionID.uuidString,
      "insert": target != nil || fromColdStartURL,
      "intent": intentDict,
    ])
    if !accepted {
      finishVoiceSessionWithError("核心录音启动失败，请重试。", clientSessionID: clientSessionID)
    }
  }

  private func stopVoiceSession(clientSessionID: UUID) {
    guard activeClientSessionID == clientSessionID, let core else { return }
    voicePhase = .processing
    pipKeepAlive.updateDisplay(phase: .processing, defaultHidden: preferences.pipDefaultHidden)
    publishVoiceHostSnapshot()
    _ = core.command([
      "operation": "stop",
      "clientSessionID": clientSessionID.uuidString,
    ])
  }

  private func cancelVoiceSession(clientSessionID: UUID) {
    guard activeClientSessionID == clientSessionID else { return }
    hostReturner.cancel()
    let session = clientSessionID
    activeClientSessionID = nil
    activeCoreSessionID = nil
    activeInsertionID = nil
    activeTarget = nil
    activeIntent = nil
    activeCaptureReady = false
    activePartialText = ""
    voicePhase = .cancelled
    pipKeepAlive.updateDisplay(phase: .inactive, defaultHidden: preferences.pipDefaultHidden)
    publishVoiceHostSnapshot(overrideSessionID: session)

    _ = core?.command([
      "operation": "cancel",
      "clientSessionID": session.uuidString,
    ])
    Task { @MainActor [weak self] in
      guard let self else { return }
      await self.audioController.cancelCapture()
      await self.speech.cancel()
      if self.activeClientSessionID == nil {
        self.voicePhase = self.pipKeepAlive.isActive ? .ready : .inactive
        self.publishVoiceHostSnapshot()
      }
    }
  }

  private func abortActiveVoiceSession(errorMessage message: String?) {
    guard let session = activeClientSessionID else { return }
    if let message {
      finishVoiceSessionWithError(message, clientSessionID: session)
    } else {
      cancelVoiceSession(clientSessionID: session)
    }
  }

  private func finishVoiceSessionWithError(_ message: String, clientSessionID: UUID) {
    hostReturner.cancel()
    errorMessage = message
    if activeClientSessionID == clientSessionID {
      activeClientSessionID = nil
      activeCoreSessionID = nil
      activeInsertionID = nil
      activeTarget = nil
      activeIntent = nil
      activeCaptureReady = false
      activePartialText = ""
    }
    voicePhase = .error
    pipKeepAlive.updateDisplay(phase: .inactive, defaultHidden: preferences.pipDefaultHidden)
    publishVoiceHostSnapshot(overrideSessionID: clientSessionID, errorMessage: message)

    _ = core?.command([
      "operation": "cancel",
      "clientSessionID": clientSessionID.uuidString,
    ])
    Task { @MainActor [weak self] in
      guard let self else { return }
      await self.audioController.cancelCapture()
      await self.speech.cancel()
      if self.activeClientSessionID == nil {
        self.voicePhase = self.pipKeepAlive.isActive ? .ready : .inactive
      }
    }
  }

  // MARK: - CoreBridge Event Dispatch

  private func handleCoreEvent(_ event: CoreEvent) {
    switch event.kind {
    case "nativeRequest":
      handleNativeRequest(event)
    case "started":
      guard let clientStr = event.clientSessionID,
        UUID(uuidString: clientStr) == activeClientSessionID
      else { return }
      activeCoreSessionID = event.sessionID
      voicePhase = .recording
      activeCaptureReady = true
      pipKeepAlive.updateDisplay(phase: .recording, defaultHidden: preferences.pipDefaultHidden)
      publishVoiceHostSnapshot()
    case "level":
      guard activeClientSessionID != nil, voicePhase == .recording else { return }
      let now = ProcessInfo.processInfo.systemUptime
      guard now - lastLevelPublishUptime >= 0.09 else { return }
      lastLevelPublishUptime = now
      publishVoiceHostSnapshot(level: event.level ?? 0, elapsedMs: event.elapsedMs ?? 0)
    case "completed":
      guard let clientStr = event.clientSessionID,
        let clientID = UUID(uuidString: clientStr),
        clientID == activeClientSessionID
      else { return }
      hostReturner.cancel()
      if let result = event.result {
        resultText = result.inserted.isEmpty ? result.polishedText : result.inserted
      }
      let finishedID = clientID
      let finishedInsertionID = activeInsertionID
      activeClientSessionID = nil
      activeCoreSessionID = nil
      activeInsertionID = nil
      activeTarget = nil
      activeIntent = nil
      activeCaptureReady = false
      activePartialText = ""
      voicePhase = .done
      pipKeepAlive.updateDisplay(phase: .inactive, defaultHidden: preferences.pipDefaultHidden)
      publishVoiceHostSnapshot(overrideSessionID: finishedID, insertionID: finishedInsertionID)
      refreshHistory()
      Task { @MainActor [weak self] in
        guard let self else { return }
        await self.audioController.stopCapture()
        if self.activeClientSessionID == nil {
          self.voicePhase = self.pipKeepAlive.isActive ? .ready : .inactive
        }
      }
    case "cancelled":
      guard let clientStr = event.clientSessionID,
        let clientID = UUID(uuidString: clientStr),
        clientID == activeClientSessionID
      else { return }
      cancelVoiceSession(clientSessionID: clientID)
    case "failed":
      guard let clientStr = event.clientSessionID,
        let clientID = UUID(uuidString: clientStr),
        clientID == activeClientSessionID
      else { return }
      finishVoiceSessionWithError(event.message ?? "语音识别失败，请重试。", clientSessionID: clientID)
    case "abortNative":
      Task { @MainActor [weak self] in
        await self?.audioController.cancelCapture()
        await self?.speech.cancel(id: event.sessionID)
      }
    default:
      break
    }
  }

  private func handleNativeRequest(_ event: CoreEvent) {
    guard let requestID = event.requestID, let operation = event.operation, let core else { return }
    let sessionID = event.sessionID ?? ""

    switch operation {
    case "captureStart":
      Task { @MainActor [weak self, weak core] in
        guard let self, let core else { return }
        do {
          try await self.audioController.startCapture { [weak core] pcm in
            _ = core?.feed(pcm, session: sessionID)
          }
          self.activeCoreSessionID = sessionID
          self.activeCaptureReady = true
          self.voicePhase = .recording
          self.pipKeepAlive.updateDisplay(phase: .recording, defaultHidden: self.preferences.pipDefaultHidden)
          self.publishVoiceHostSnapshot()
          core.reply(requestID)
        } catch {
          core.reply(requestID, error: error.localizedDescription)
        }
      }
    case "captureStop":
      Task { @MainActor [weak self] in
        guard let self else { return }
        await self.audioController.stopCapture()
        self.pipKeepAlive.updateDisplay(phase: .processing, defaultHidden: self.preferences.pipDefaultHidden)
        core.reply(requestID)
      }
    case "speechStart":
      let provider = event.payload?.provider ?? "sensevoice"
      Task { @MainActor [weak self] in
        guard let self else { return }
        do {
          try await self.speech.start(
            id: sessionID,
            provider: provider,
            preview: { [weak self] text in
              guard let self, self.activeCoreSessionID == sessionID || self.activeClientSessionID != nil else { return }
              self.activePartialText = text
              self.publishVoiceHostSnapshot()
            },
            failed: { [weak self] message in
              self?.abortActiveVoiceSession(errorMessage: message)
            }
          )
          core.reply(requestID)
        } catch {
          core.reply(requestID, error: error.localizedDescription)
        }
      }
    case "speechFinish":
      Task { @MainActor [weak self] in
        guard let self else { return }
        do {
          let finished = try await self.speech.finish(id: sessionID)
          core.reply(requestID, value: ["text": finished.text, "durationMs": finished.duration])
        } catch {
          core.reply(requestID, error: error.localizedDescription)
        }
      }
    case "speechCancel":
      Task { @MainActor [weak self] in
        await self?.speech.cancel(id: sessionID)
        core.reply(requestID)
      }
    case "insert":
      let text = event.payload?.text ?? ""
      guard !text.isEmpty else {
        core.reply(requestID, value: ["status": "verified"])
        return
      }
      if let mailbox, let clientID = activeClientSessionID {
        let fallbackTarget = activeTarget ?? InputTarget(keyboardID: UUID(), documentID: UUID(), revision: 0)
        let insertion = InsertionRequest(sessionID: clientID, target: fallbackTarget, text: text)
        do {
          try mailbox.storeInsertion(insertion)
          activeInsertionID = insertion.id
          pending = (try? mailbox.pendingInsertions()) ?? pending
          publishVoiceHostSnapshot(
            overrideSessionID: clientID,
            overridePhase: .awaitingInsertion,
            insertionID: insertion.id
          )
          core.reply(requestID, value: ["status": "submitted"])
        } catch {
          core.reply(requestID, error: error.localizedDescription)
        }
      } else {
        core.reply(requestID, value: ["status": "submitted"])
      }
    default:
      core.reply(requestID, error: "unsupported native operation")
    }
  }

  private func publishVoiceHostSnapshot(
    overrideSessionID: UUID? = nil,
    overridePhase: VoicePhase? = nil,
    level: Float = 0,
    elapsedMs: UInt64 = 0,
    errorMessage: String? = nil,
    insertionID: UUID? = nil
  ) {
    guard let mailbox else { return }
    let snapshot = VoiceHostSnapshot(
      phase: overridePhase ?? voicePhase,
      sessionID: overrideSessionID ?? activeClientSessionID,
      captureReady: activeCaptureReady,
      pipActive: pipKeepAlive.isActive,
      hostAlive: true,
      level: level,
      elapsedMs: elapsedMs,
      partialText: activePartialText,
      errorMessage: errorMessage,
      insertionID: insertionID,
      echoedIntent: activeIntent,
      heartbeatAt: Date()
    )
    try? mailbox.set(snapshot, for: VoiceHostSnapshot.mailboxKey)
    SharedContainer.post(SharedContainer.voiceStateNotification)
  }

  // MARK: - Speech Preparation, Sync & Maintenance

  func prepareSpeech(allowDownload: Bool) async {
    guard !Task.isCancelled, !voicePhase.isBusy, !preparing, !restarting else { return }
    let revision = speechPreparationRevision
    preparing = true
    needsDownload = false
    errorMessage = nil
    defer {
      preparing = false
    }
    do {
      guard let provider = currentProviderType else { throw DeveloperError.rejected("请先选择 ASR 提供商。") }
      if provider == "omni", developer.configuration?.credentialsStatus.omniConfigured != true {
        throw DeveloperError.rejected("请先配置全模态提供商和模型。")
      }
      try await speech.prepare(provider: provider, allowDownload: allowDownload)
      guard revision == speechPreparationRevision, !Task.isCancelled else { return }
      speechPrepared = true
    } catch VoiceFailure.assetsMissing {
      guard revision == speechPreparationRevision else { return }
      needsDownload = true
      speechPrepared = false
    } catch {
      guard revision == speechPreparationRevision else { return }
      errorMessage = error.localizedDescription
      speechPrepared = false
    }
  }

  private func invalidateSpeechPreparation() {
    speechPreparationRevision = UUID()
    speechPrepared = false
  }

  /// Resets ONLY the local `encrypted-sync/` journal/cache directory while preserving all
  /// native user stores (`preferences.json`, `dictionary.json`, `history.json`, `style-packs.json`,
  /// recordings) and Keychain credentials, then reloads Core cleanly.
  func resetLocalSyncStateAndReload() async {
    guard !voicePhase.isBusy, !preparing, !restarting, !developer.busy, !library.busy else {
      errorMessage = "请先结束当前录音或任务后再试。"
      return
    }
    restarting = true
    defer { restarting = false }
    startTask?.cancel()
    speechPreparationRevision = UUID()
    capabilityTask?.cancel()
    syncRestoreRefreshTask?.cancel(); syncRestoreRefreshTask = nil
    capabilityRevision = UUID()
    await audioController.cancelCapture()
    await speech.release()
    if let core {
      _ = try? await core.control(["action": "resetLocalSyncSecrets"])
      await core.close()
    }
    core = nil
    developer.connect(nil)
    library.connect(nil)
    vocabularyRefreshTask?.cancel(); vocabularyRefreshTask = nil
    vocabularyBridge?.clearPublishedState(); vocabularyBridge = nil
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false; speechPrepared = false; errorMessage = nil
    keyboardVoiceCapabilities = nil

    var resetFailed = false
    if let appSupport = try? FileManager.default.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
    ) {
      let dataDir = appSupport.appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      let syncDir = dataDir.appendingPathComponent("encrypted-sync", isDirectory: true)
      if FileManager.default.fileExists(atPath: syncDir.path) {
        do { try FileManager.default.removeItem(at: syncDir) } catch { resetFailed = true }
      }
    }
    AccountProfileCache.clearAll()
    StyleLibraryDiskCache.clearAll()

    await loadCore()
    runtimeID = UUID()
    if resetFailed || !coreReady {
      errorMessage = errorMessage ?? "共享业务核心初始化失败"
    }
  }

  func reloadDeveloperMode(_ enabled: Bool) async {
    guard !voicePhase.isBusy, !preparing, !restarting, !developer.busy, !library.busy else {
      errorMessage = "请先结束录音、识别或提供商请求。"; return
    }
    restarting = true
    defer { restarting = false }
    startTask?.cancel()
    speechPreparationRevision = UUID()
    capabilityTask?.cancel()
    syncRestoreRefreshTask?.cancel(); syncRestoreRefreshTask = nil
    capabilityRevision = UUID()
    await audioController.cancelCapture()
    await speech.release()
    if let core { await core.close() }
    core = nil
    developer.connect(nil)
    library.connect(nil)
    vocabularyBridge?.clearPublishedState(); vocabularyBridge = nil
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false; speechPrepared = false; errorMessage = nil
    keyboardVoiceCapabilities = nil
    developerMode = enabled
    UserDefaults.standard.set(enabled, forKey: "ol.ios.developerMode")
    await loadCore()
    runtimeID = UUID()
  }

  private func scheduleVocabularyBridgeRefresh() {
    vocabularyRefreshTask?.cancel()
    vocabularyRefreshTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .milliseconds(150)) } catch { return }
      self?.refreshVocabularyBridge()
    }
  }

  func refreshVocabularyBridge() {
    guard !voicePhase.isBusy, let vocabularyBridge else { return }
    Task {
      do { try await vocabularyBridge.refresh() }
      catch { errorMessage = "词典共享暂不可用，请刷新后重试。" }
      SharedContainer.post(SharedContainer.stateNotification)
    }
  }

  func syncVocabularyToKeyboard() async -> Bool {
    guard !voicePhase.isBusy, groupAvailable, let vocabularyBridge, !vocabularyBridge.isBusy else { return false }
    do {
      try await vocabularyBridge.refresh()
      SharedContainer.post(SharedContainer.stateNotification)
      return true
    } catch {
      errorMessage = "词典共享暂不可用，请刷新后重试。"
      return false
    }
  }

  func confirmVocabularyEntry(id: String, phrase: String) async -> Bool {
    guard !voicePhase.isBusy, let vocabularyBridge else { return false }
    do {
      try await vocabularyBridge.confirmEntry(id: id, phrase: phrase)
      SharedContainer.post(SharedContainer.stateNotification)
      return true
    } catch {
      errorMessage = "词条可能已保存，请刷新后确认键盘词典状态。"
      SharedContainer.post(SharedContainer.stateNotification)
      return false
    }
  }

  func refreshHistory() {
    guard coreReady, !restarting else { return }
    refreshVocabularyBridge()
    Task {
      await library.refresh()
      if keyboardVoiceCapabilities == nil, !voicePhase.isBusy { await refreshKeyboardCapabilities() }
    }
    pending = (try? mailbox?.pendingInsertions()) ?? []
  }

  private func handleCoreSyncRestoreCommitted() {
    guard coreReady, !restarting else { return }
    invalidateKeyboardCapabilities()
    vocabularyBridge?.clearPublishedState()
    SharedContainer.post(SharedContainer.stateNotification)
    refreshVocabularyBridge()
    pending = (try? mailbox?.pendingInsertions()) ?? []
    syncRestoreRefreshTask?.cancel()
    syncRestoreRefreshTask = Task { [weak self] in
      guard let self, self.coreReady, !self.restarting else { return }
      if self.developerMode {
        let previousProvider = self.currentProviderType
        await self.developer.refresh()
        guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
        if self.currentProviderType != previousProvider {
          self.invalidateSpeechPreparation()
        }
      }
      for _ in 0..<25 where self.library.loading {
        do { try await Task.sleep(for: .milliseconds(40)) } catch { return }
      }
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      await self.library.refresh()
      await self.library.reloadActiveVocabulary()
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      if !self.voicePhase.isBusy, self.keyboardVoiceCapabilities == nil {
        await self.refreshKeyboardCapabilities()
      }
      self.refreshVocabularyBridge()
      self.pending = (try? self.mailbox?.pendingInsertions()) ?? []
    }
  }

  func discardPending(_ id: UUID) {
    do {
      try mailbox?.discardInsertion(id)
      refreshHistory()
    } catch { errorMessage = error.localizedDescription }
  }

  func collectDiagnostics() {
    diagnostics = [
      "mode=\(preferences.voiceCaptureMode.rawValue)",
      "phase=\(voicePhase.rawValue)",
      "group=\(groupAvailable)",
      "coreReady=\(coreReady)",
      pipKeepAlive.diagnosticSummary,
      audioController.diagnosticSummary,
    ].joined(separator: "\n")
  }

  private func invalidateKeyboardCapabilities() {
    capabilityRevision = UUID()
    keyboardVoiceCapabilities = nil
    capabilityTask?.cancel()
    if !voicePhase.isBusy {
      capabilityTask = Task { [weak self] in await self?.refreshKeyboardCapabilities() }
    }
  }

  private func refreshKeyboardCapabilities() async {
    guard let core, coreReady, !voicePhase.isBusy else { return }
    let revision = capabilityRevision
    do {
      let data = try await core.control(["action": "capabilitySnapshot"])
      let styles = try await core.control(["action": "styleLibrary"])
      try Task.checkCancellation()
      guard self.core === core, revision == capabilityRevision, !voicePhase.isBusy else { return }
      let value = try JSONDecoder().decode(KeyboardCapabilityProjection.self, from: data)
      let library = try JSONDecoder().decode(KeyboardCapabilityProjection.Library.self, from: styles)
      let projected = value.project(styles: library, revision: revision)
      keyboardVoiceCapabilities = projected
      try? mailbox?.set(projected, for: VoiceHostSnapshot.capabilitiesMailboxKey)
      SharedContainer.post(SharedContainer.voiceStateNotification)
    } catch is CancellationError {} catch {
      if self.core === core, revision == capabilityRevision { keyboardVoiceCapabilities = nil }
    }
  }
}

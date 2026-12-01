import AVFoundation
import Foundation
import Combine
import OpenLessShared
import Speech
import SwiftUI
import UIKit

final class AppController: ObservableObject {
  static let shared = AppController()
  @Published var preferences = KeyboardPreferences() {
    didSet {
      if let data = try? SharedContract.encode(preferences) {
        UserDefaults.standard.set(data, forKey: SharedContract.preferencesKey)
      }
      do { try mailbox?.set(preferences, for: SharedContract.preferencesKey) } catch {
        errorMessage = error.localizedDescription
      }
      SharedContainer.post(SharedContainer.stateNotification)
      if oldValue.backgroundKeepAlive != preferences.backgroundKeepAlive {
        if preferences.backgroundKeepAlive {
          ensureBackgroundKeepAliveArmed()
        } else {
          keepAlive.stop()
          keyboardAudio.deactivate()
        }
        publish(force: true)
      }
      if oldValue.voiceCaptureRoute != preferences.voiceCaptureRoute { publish(force: true) }
      if oldValue.language != preferences.language { publishPingHeartbeatIfNeeded() }
    }
  }
  @Published var snapshot = VoiceSnapshot(hostEpoch: UUID())
  @Published var pending: [InsertionRequest] = []
  @Published var resultText = ""
  @Published var keyboardTestText = ""
  @Published var errorMessage: String?
  @Published var coreReady = false
  @Published var groupAvailable = false
  @Published var speechPrepared = false
  var speechAuthorizationDenied: Bool {
    MicrophoneAccess.isDenied
      || (currentProviderType == "apple-speech" && (SFSpeechRecognizer.authorizationStatus() == .denied
      || SFSpeechRecognizer.authorizationStatus() == .restricted))
  }
  @Published var preparing = false
  @Published var needsDownload = false
  @Published var diagnostics = ""
  @Published var hostActivation: HostVoiceActivation?
  @Published private(set) var developerMode = UserDefaults.standard.bool(forKey: "ol.ios.developerMode")
  @Published private(set) var runtimeID = UUID()
  @Published var restarting = false
  let developer = DeveloperSettings()
  let library = ProductLibrary()
  private(set) var vocabularyBridge: VocabularyBridge?
  private var versionTapCount = 0
  private var lastVersionTap: TimeInterval = 0
  var currentProviderType: String? {
    guard developerMode else { return "ios-sensevoice" }
    guard let configuration = developer.configuration else { return nil }
    return configuration.isOmni ? "omni" : configuration.activeASR?.providerType
  }
  var asrTitle: String {
    guard developerMode else { return "SenseVoice Small · 本机识别" }
    guard let configuration = developer.configuration else { return "正在读取提供商" }
    if configuration.isOmni { return "全模态 · " + configuration.active.omni }
    return configuration.activeASR?.title ?? "请选择 ASR 提供商"
  }
  let keepAlive = ExperimentalPiPKeepAlive()
  private let keyboardAudio = NoJumpAudioSession.shared
  var keyboardVoiceReady: Bool { backgroundVoiceReady }
  var keyboardVoiceEnabled: Bool { keyboardAudio.hasActivationIntent }
  var voiceCaptureDiagnostics: VoiceCaptureDiagnostics {
    let version = VoiceCaptureCircuitBreakerState.currentOSVersionKey()
    let saved = try? mailbox?.value(VoiceCaptureCircuitBreakerState.self, for: VoiceCaptureCircuitBreakerState.mailboxKey)
    let state = saved?.normalized(for: version) ?? VoiceCaptureCircuitBreakerState(osVersionKey: version)
    let keyboard = try? mailbox?.value(VoiceCaptureDiagnostics.self, for: VoiceCaptureDiagnostics.mailboxKey)
    return Self.projectVoiceCaptureDiagnostics(preference: preferences.voiceCaptureRoute, state: state,
      keyboard: keyboard, externalAudioActive: active?.externalAudioStreamID != nil,
      pipReady: backgroundVoiceReady || activeBackgroundAudio)
  }

  static func projectVoiceCaptureDiagnostics(preference: VoiceCaptureRoutePreference,
    state: VoiceCaptureCircuitBreakerState, keyboard: VoiceCaptureDiagnostics?,
    externalAudioActive: Bool, pipReady: Bool, now: Date = Date()) -> VoiceCaptureDiagnostics {
    let freshKeyboardCapture = keyboard?.activeMode == .wkWebView && keyboard?.preferredRoute == preference
      && keyboard.map { (-2...4).contains(now.timeIntervalSince($0.updatedAt)) } == true
    let mode: VoiceCaptureMode
    if externalAudioActive || freshKeyboardCapture { mode = .wkWebView }
    else if pipReady { mode = .pip }
    else { mode = .unavailable }
    return .init(activeMode: mode, preferredRoute: preference,
      wkWebViewCircuitBroken: state.isTripped, lastFallbackReason: state.lastFallbackReason, updatedAt: now)
  }

  func resetVoiceCaptureFallback() {
    let version = VoiceCaptureCircuitBreakerState.currentOSVersionKey()
    var state = VoiceCaptureCircuitBreakerState(osVersionKey: version)
    state.reset(osVersionKey: version)
    do { try mailbox?.set(state, for: VoiceCaptureCircuitBreakerState.mailboxKey) }
    catch { errorMessage = error.localizedDescription }
    publish(force: true)
  }

  private var developerObservation: AnyCancellable?
  private var keepAliveObservation: AnyCancellable?
  let interfacePreferences = InterfacePreferences()
  var styleLibraryCore: CoreBridge? { coreReady && !restarting ? core : nil }
  var styleLibraryActivityBusy: Bool { active != nil || snapshot.phase.isBusy || preparing || restarting }
  private var core: CoreBridge?
  private var mailbox: Mailbox?
  private var observer: MailboxObserver?
  private var settingsObserver: MailboxObserver?
  private let capture = AudioCapture()
  private let speech = NativeSpeechService()
  private var inForeground = UIApplication.shared.applicationState == .active
  private var processingBackgroundTask: UIBackgroundTaskIdentifier = .invalid
  private var activeBackgroundAudio: Bool {
    active?.externalAudioStreamID == nil && active != nil && snapshot.phase == .recording && snapshot.captureReady
  }
  private var backgroundVoiceReady: Bool {
    preferences.backgroundKeepAlive && keyboardAudio.isReady && keepAlive.isReady
  }
  private var active: ActiveSession?
  private var nativeTasks: [String: Task<Void, Never>] = [:]
  private var spaceProcessingTask: Task<Void, Never>?
  private var insertionDelivery = KeyboardInsertionDelivery()
  private var notificationTokens: [NSObjectProtocol] = []
  private var lastPublish = Date.distantPast
  private var lastPublishedSnapshot: VoiceSnapshot?
  private var lastTranscriptPublish = Date.distantPast
  private var lastPreview = ""
  private var automaticActivationID: UUID?
  private var automaticActivationTask: Task<Void, Never>?
  private var automaticReturnID: UUID?
  private var automaticReturnTarget: OLHostApplicationReturnTarget?
  private var automaticReturnTask: Task<Void, Never>?
  private var automaticReturnStarted = false
  private var silentHostActivation: HostVoiceActivation?
  private var activeHostActivation: HostVoiceActivation? { silentHostActivation ?? hostActivation }
  private var externalAudio: ExternalAudioRelay?
  private var startTask: Task<Void, Never>?
  private var deferredKeyboardCommand: VoiceCommand?
  private var deferredKeyboardTask: Task<Void, Never>?
  private var keyboardLease: KeyboardLease?
  private var silentHandoffLeaseGraceUntil: Date?
  private var leaseTask: Task<Void, Never>?
  private var startupDeadline: Task<Void, Never>?
  private var durationDeadline: Task<Void, Never>?
  private var previewExpiryTask: Task<Void, Never>?
  private var capabilityTask: Task<Void, Never>?
  private var capabilityRevision = UUID()
  private var speechPreparationRevision = UUID()
  private var keyboardPreparationPending = false
  private var keyboardPreparationTask: Task<Void, Never>?
  private var syncRestoreRefreshTask: Task<Void, Never>?

  private func clearDeadlines() {
    startupDeadline?.cancel()
    durationDeadline?.cancel()
    leaseTask?.cancel()
    startupDeadline = nil
    durationDeadline = nil
    leaseTask = nil
    keyboardLease = nil
    silentHandoffLeaseGraceUntil = nil
  }

  private struct ActiveSession {
    let client: UUID
    let target: InputTarget?
    let language: KeyboardLanguage
    var voiceStart: KeyboardVoiceStart?
    var activationID: UUID?
    var externalAudioStreamID: UUID?
    var silentHandoff = false
    var audioGeneration: UUID?
    var spaceDelivery: SpaceVoiceDeliveryState?
    var spaceTranslationTargets: Set<String> = []
    var coreFinished = false
    var generatedInsertionID: UUID?
    var coreID: String?
    var cancelled = false
    var stopping = false
    var relayStopPending = false
    var createdAt = Date()
  }

  @MainActor private final class ExternalAudioRelay {
    let reader: ExternalAudioStreamReader
    let sessionID: String
    var observer: MailboxObserver?
    var poll: Task<Void, Never>?
    var reachedEOF = false

    init(reader: ExternalAudioStreamReader, sessionID: String) {
      self.reader = reader
      self.sessionID = sessionID
    }
  }

  init() {
    developerObservation = developer.objectWillChange.sink { [weak self] _ in
      MainActor.assumeIsolated { self?.objectWillChange.send() }
    }
    keepAliveObservation = keepAlive.$shouldMountSource
      .removeDuplicates()
      .dropFirst()
      .sink { [weak self] _ in
        MainActor.assumeIsolated { self?.objectWillChange.send() }
      }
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
      }
      try mailbox?.set(preferences, for: SharedContract.preferencesKey)
      try mailbox?.recoverUncertainInsertions()
      pending = try mailbox?.pendingInsertions() ?? []
    } catch {
      groupAvailable = false
    }
    interfacePreferences.connect(mailbox: mailbox) {
      SharedContainer.post(SharedContainer.stateNotification)
    }
    observer = MailboxObserver(name: SharedContainer.commandsNotification) { [weak self] in
      self?.drainCommands()
    }
    settingsObserver = MailboxObserver(name: SharedContainer.stateNotification) { [weak self] in
      guard let self,
        let saved = try? self.mailbox?.value(
          KeyboardPreferences.self, for: SharedContract.preferencesKey),
        saved.version == 1, saved != self.preferences
      else { return }
      self.preferences = saved
    }
    keyboardAudio.isBackgroundCaptureAvailable = { [weak self] in
      self?.preferences.backgroundKeepAlive == true && self?.keepAlive.isReady == true
    }
    keyboardAudio.isKeepAliveEnabled = { [weak self] in
      self?.preferences.backgroundKeepAlive == true
    }
    keyboardAudio.onChange = { [weak self] in self?.publish(force: true) }
    keepAlive.onPrepareStart = { [weak self] in
      guard let self else { throw VoiceFailure.cancelled }
      try self.keyboardAudio.preparePiPStart()
    }
    keepAlive.onSettled = { [weak self] in
      guard let self else { return }
      self.keyboardAudio.settlePiPStart(pipActive: self.keepAlive.isActive)
    }
    keepAlive.onChange = { [weak self] in
      self?.keyboardAudio.backgroundCapabilityDidChange()
      self?.returnToKeyboardAfterCaptureStarted()
    }
    keyboardAudio.onIdleExpired = { [weak self] in
      guard let self, self.active == nil else { return }
      self.keepAlive.stop()
      self.keyboardAudio.deactivate()
      self.publish(force: true)
    }
    keyboardAudio.onInterruption = { [weak self] in
      guard let self else { return }
      self.cancelDeferredKeyboardStart()
      if self.active?.stopping == false, self.active?.cancelled == false { self.stop() }
      self.snapshot.message = "音频设备或系统会话发生变化，已停止录音，不会自动重开。"
      self.publish(force: true)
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
    startTask = Task { await loadCore() }
  }

  private func loadCore() async {
    do {
      if let directory = mailbox?.externalAudioDirectory {
        ExternalAudioStreamReader.pruneStaleStreams(in: directory)
      }
      let directory = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      ).appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      core = try await CoreBridge.open(directory: directory, developerMode: developerMode)
      let speech = self.speech
      core?.setAudioSink { id, data in speech.consumeFromCore(data, id: id) }
      core?.onAudioFailure = { [weak self] id, message in
        guard let self, self.active?.coreID == id else { return }
        self.fail(message)
      }
      core?.onEvent = { [weak self] event in self?.handle(event) }
      core?.onConfigurationMutation = { [weak self] in
        self?.invalidateKeyboardCapabilities()
        self?.vocabularyBridge?.clearPublishedState()
        SharedContainer.post(SharedContainer.stateNotification)
        self?.refreshVocabularyBridge()
      }
      core?.onTransportFailure = { [weak self] message in
        guard self?.active != nil else { return }
        self?.fail(message)
      }
      core?.onAudio = { [weak self] id, data in
        guard let self, let active = self.active, !active.cancelled, active.coreID == id else {
          return
        }
        do { try self.speech.consume(data, id: id) } catch { self.fail(error.localizedDescription) }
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
        self?.refreshHistory()
      }
      if developerMode { await developer.refresh() }
      coreReady = true
      recoverInterruptedHostActivation()
      await refreshKeyboardCapabilities()
      snapshot.message = "准备识别后即可在应用内试用"
      refreshHistory()
      drainCommands()
      presentPendingHostActivation()
      scheduleAutomaticHostActivation()
      ensureBackgroundKeepAliveArmed()
      publish(force: true)
    } catch {
      errorMessage = error.localizedDescription
      snapshot.message = error.localizedDescription
      if let request = silentHostActivation, request.id == automaticActivationID {
        automaticActivationID = nil
        automaticReturnID = request.id
        updateHostActivation(phase: .failed, message: error.localizedDescription)
      }
    }
  }

  func prepareSpeech(allowDownload: Bool, activateKeyboardSession: Bool = true) async {
    guard !Task.isCancelled, active == nil, !preparing, !restarting else { return }
    let revision = speechPreparationRevision
    preparing = true
    keyboardPreparationPending = false
    needsDownload = false
    errorMessage = nil
    publish(force: true)
    defer {
      preparing = false
      if revision != speechPreparationRevision { scheduleKeyboardPreparation() }
      scheduleAutomaticHostActivation()
      publish(force: true)
    }
    do {
      guard let provider = currentProviderType else { throw DeveloperError.rejected("请先选择 ASR 提供商。") }
      if provider == "omni", developer.configuration?.credentialsStatus.omniConfigured != true {
        throw DeveloperError.rejected("请先配置全模态提供商和模型。")
      }
      try await speech.prepare(provider: provider, allowDownload: allowDownload)
      // Provider changes may arrive while an
      // actor loads the model. Never publish the old preparation as ready.
      guard revision == speechPreparationRevision, !Task.isCancelled else { return }
      speechPrepared = true
      snapshot.phase = .ready
      snapshot.message = "语音已就绪"
      if activateKeyboardSession {
        for _ in 0..<40 {
          if inForeground && UIApplication.shared.applicationState == .active { break }
          guard !Task.isCancelled else { throw CancellationError() }
          try await Task.sleep(for: .milliseconds(50))
        }
        do {
          try await keyboardAudio.activate()
          if preferences.backgroundKeepAlive {
            keepAlive.arm()
            keepAlive.startIfPossible()
          }
        }
        catch { snapshot.message = "语音已就绪；请重新启用键盘语音。" }
      }
    } catch VoiceFailure.assetsMissing {
      guard revision == speechPreparationRevision else { return }
      needsDownload = true
      speechPrepared = false
      snapshot.message = "需要下载系统语音资源"
    } catch {
      guard revision == speechPreparationRevision else { return }
      errorMessage = error.localizedDescription
      snapshot.message = error.localizedDescription
      speechPrepared = false
    }
  }

  private func invalidateSpeechPreparation() {
    speechPreparationRevision = UUID()
    keyboardPreparationPending = speechPrepared || preparing || keyboardPreparationPending
    speechPrepared = false
    publish(force: true)
    scheduleKeyboardPreparation()
  }

  private func scheduleKeyboardPreparation() {
    guard keyboardPreparationPending, keyboardPreparationTask == nil, !speechPrepared,
      !preparing, !restarting, active == nil, coreReady, keyboardAudio.isReady else { return }
    let revision = speechPreparationRevision
    keyboardPreparationTask = Task { [weak self] in
      guard let self else { return }
      defer {
        self.keyboardPreparationTask = nil
        if revision != self.speechPreparationRevision { self.scheduleKeyboardPreparation() }
      }
      guard !Task.isCancelled, revision == self.speechPreparationRevision, !self.restarting else { return }
      // This refresh owns no capture engine and does not reactivate audio.
      // A language switch therefore keeps the already activated background
      // session usable instead of leaving canStart=false until another jump.
      await self.prepareSpeech(allowDownload: false, activateKeyboardSession: false)
    }
  }

  /// Arms local SenseVoice preparation and GlobalRefresh-PiP background keep-alive
  /// automatically in the foreground when the user has enabled background keep-alive
  /// and already granted microphone permission, without prompting unsolicited alerts.
  func ensureBackgroundKeepAliveArmed() {
    guard preferences.backgroundKeepAlive, coreReady, inForeground, !restarting, active == nil,
      activeHostActivation == nil else { return }
    let localSenseVoice = !developerMode || currentProviderType == "ios-sensevoice"
    if !speechPrepared && !preparing && localSenseVoice {
      Task { [weak self] in
        guard let self else { return }
        await self.prepareSpeech(allowDownload: false, activateKeyboardSession: MicrophoneAccess.isGranted)
      }
      return
    }
    guard MicrophoneAccess.isGranted else { return }
    if !keyboardAudio.hasActivationIntent {
      Task { [weak self] in
        guard let self, self.preferences.backgroundKeepAlive, self.inForeground, self.active == nil else { return }
        do {
          try await self.keyboardAudio.activate()
          self.keepAlive.arm()
          self.keepAlive.startIfPossible()
          self.publish(force: true)
        } catch {
          self.publish(force: true)
        }
      }
    } else if !keepAlive.isActive {
      keepAlive.arm()
      keepAlive.startIfPossible()
    }
  }

  func toggleKeyboardVoice() async {
    guard active == nil, !preparing, !restarting, inForeground else { return }
    cancelDeferredKeyboardStart()
    if keyboardAudio.hasActivationIntent {
      keepAlive.stop()
      keyboardAudio.deactivate()
      publish(force: true)
    }
    else { await prepareSpeech(allowDownload: false) }
  }

  func registerVersionTap() -> Bool {
    let now = ProcessInfo.processInfo.systemUptime
    if now - lastVersionTap > 1.5 { versionTapCount = 0 }
    lastVersionTap = now
    versionTapCount += 1
    if versionTapCount >= 3 { versionTapCount = 0; return true }
    return false
  }
  /// Resets ONLY the local `encrypted-sync/` journal/cache directory while preserving all
  /// native user stores (`preferences.json`, `dictionary.json`, `history.json`, `style-packs.json`,
  /// recordings) and Keychain credentials, then reloads Core cleanly.
  func resetLocalSyncStateAndReload() async {
    guard active == nil, !preparing, !restarting, !developer.busy, !library.busy else {
      DialogAPI.shared.showTransientNotice("请先结束当前录音或任务后再试。", isError: true)
      return
    }
    restarting = true
    cancelDeferredKeyboardStart()
    defer { restarting = false }
    startTask?.cancel()
    let previousKeyboardPreparation = keyboardPreparationTask
    previousKeyboardPreparation?.cancel(); keyboardPreparationTask = nil
    speechPreparationRevision = UUID(); keyboardPreparationPending = false
    capabilityTask?.cancel(); previewExpiryTask?.cancel()
    syncRestoreRefreshTask?.cancel(); syncRestoreRefreshTask = nil
    capabilityRevision = UUID()
    let pendingNativeTasks = Array(nativeTasks.values)
    for task in pendingNativeTasks { task.cancel() }
    for task in pendingNativeTasks { await task.value }
    nativeTasks.removeAll()
    await previousKeyboardPreparation?.value
    keepAlive.stop()
    keyboardAudio.deactivate()
    await speech.release()
    if let core { await core.close() }
    core = nil
    insertionDelivery = KeyboardInsertionDelivery()
    developer.connect(nil)
    library.connect(nil)
    vocabularyBridge?.clearPublishedState(); vocabularyBridge = nil
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false; speechPrepared = false; errorMessage = nil

    if let appSupport = try? FileManager.default.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
    ) {
      let dataDir = appSupport.appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      let syncDir = dataDir.appendingPathComponent("encrypted-sync", isDirectory: true)
      try? FileManager.default.removeItem(at: syncDir)
    }

    snapshot = VoiceSnapshot(hostEpoch: UUID())
    lastPublishedSnapshot = nil
    await loadCore()
    runtimeID = UUID()
    publish(force: true)
    DialogAPI.shared.showTransientNotice("已重置本机同步状态，本机数据已保留。")
  }

  func reloadDeveloperMode(_ enabled: Bool) async {
    guard active == nil, !preparing, !restarting, !developer.busy, !library.busy else {
      errorMessage = "请先结束录音、识别或提供商请求。"; return
    }
    restarting = true
    cancelDeferredKeyboardStart()
    defer { restarting = false }
    startTask?.cancel()
    let previousKeyboardPreparation = keyboardPreparationTask
    previousKeyboardPreparation?.cancel(); keyboardPreparationTask = nil
    speechPreparationRevision = UUID(); keyboardPreparationPending = false
    capabilityTask?.cancel(); previewExpiryTask?.cancel()
    syncRestoreRefreshTask?.cancel(); syncRestoreRefreshTask = nil
    capabilityRevision = UUID()
    let pendingNativeTasks = Array(nativeTasks.values)
    for task in pendingNativeTasks { task.cancel() }
    for task in pendingNativeTasks { await task.value }
    nativeTasks.removeAll()
    // Drain a queued preparation before releasing its recognizer or replacing
    // Core. Its cancelled continuation must not mutate the replacement runtime.
    await previousKeyboardPreparation?.value
    keepAlive.stop()
    keyboardAudio.deactivate()
    await speech.release()
    if let core { await core.close() }
    core = nil
    insertionDelivery = KeyboardInsertionDelivery()
    developer.connect(nil)
    library.connect(nil)
    vocabularyBridge?.clearPublishedState(); vocabularyBridge = nil
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false; speechPrepared = false; errorMessage = nil
    developerMode = enabled
    UserDefaults.standard.set(enabled, forKey: "ol.ios.developerMode")
    snapshot = VoiceSnapshot(hostEpoch: UUID())
    lastPublishedSnapshot = nil
    await loadCore()
    runtimeID = UUID()
    publish(force: true)
  }

  func foregroundChanged(_ foreground: Bool) {
    NSLog("OPENLESS_VOICE_HANDOFF lifecycle foreground=%d appState=%ld return=%@ %@",
      foreground, UIApplication.shared.applicationState.rawValue,
      automaticReturnID?.uuidString ?? "nil", keyboardAudio.diagnosticReport)
    inForeground = foreground
    if !foreground, let active, active.silentHandoff, let target = active.target,
      let existingGrace = silentHandoffLeaseGraceUntil {
      // Reset the lease timestamp when leaving foreground during silent handoff
      // so the source app's keyboard has time to appear and send its first .ping.
      keyboardLease = KeyboardLease(sessionID: active.client, target: target)
      silentHandoffLeaseGraceUntil = max(existingGrace, Date().addingTimeInterval(6))
    }
    keyboardAudio.foregroundChanged()
    keepAlive.foregroundChanged(foreground)
    if !foreground, UIApplication.shared.applicationState == .background {
      automaticReturnID = nil; automaticReturnTarget = nil
    }
    if foreground {
      presentPendingHostActivation()
      scheduleAutomaticHostActivation()
      if active == nil && activeHostActivation == nil {
        ensureBackgroundKeepAliveArmed()
      }
      // Re-read the provider configuration silently on return; Settings shows it without a loader.
      if developerMode, coreReady, !restarting {
        Task { [weak self] in await self?.developer.refresh() }
      }
      if let request = silentHostActivation, request.phase == .failed { scheduleReturnToSource(request.id) }
      // The first PCM callback can arrive during scene activation. Recheck on
      // activation as well, so return does not depend on another level event.
      returnToKeyboardAfterCaptureStarted()
    }
    if !foreground, active?.coreFinished == true { cancel() }
    else if !foreground, let active, active.externalAudioStreamID == nil, !activeBackgroundAudio,
      !keyboardAudio.admits(active.audioGeneration) {
      if active.stopping { beginProcessingBackgroundTime() }
      else { stop() }
    }
    publish(force: true)
  }
  func start() { begin(client: UUID(), target: nil, language: preferences.language) }

  private func begin(client: UUID, target: InputTarget?, language: KeyboardLanguage,
    command: VoiceCommand? = nil, activation: HostVoiceActivation? = nil) {
    guard active == nil, deferredKeyboardCommand == nil, coreReady, !restarting, let core else { return }
    guard (speechPrepared || command?.externalAudioStreamID != nil), !preparing else {
      if let command, preparing || keyboardPreparationPending { deferKeyboardStart(command) }
      return
    }
    guard !core.hasPendingControls else {
      if let command { deferKeyboardStart(command); return }
      snapshot.sessionID = client; snapshot.phase = .error
      snapshot.message = "配置正在更新，请稍后重试。"; publish(force: true); return
    }
    var frozenStart: KeyboardVoiceStart?
    if let command, let intent = command.intent {
      guard let capabilities = snapshot.capabilities, capabilities.isValid,
        command.capabilityRevision == capabilities.revision,
        command.sourceLanguage == capabilities.sourceLanguage,
        capabilities.allows(intent) else {
        snapshot.sessionID = client; snapshot.phase = .error
        snapshot.message = "语音配置已变更，请重新选择。"; publish(force: true); return
      }
      frozenStart = KeyboardVoiceStart(intent: intent, capabilities: capabilities, language: language)
    }
    guard inForeground || backgroundVoiceReady || command?.externalAudioStreamID != nil else {
      snapshot.phase = .inactive
      snapshot.message = "请打开 OpenLess 启用免跳转语音。"
      publish(force: true)
      return
    }
    if let activation {
      frozenStart = KeyboardVoiceStart(intent: activation.intent, capabilities: snapshot.capabilities, language: language)
    }
    let deferredSpace = command?.deferredSpaceVoice == true
    if deferredSpace {
      guard target != nil, activation == nil, frozenStart?.intent.kind == .dictation,
        snapshot.capabilities?.supportsSpaceVoice == true else { return }
    }
    active = ActiveSession(client: client, target: target, language: language, voiceStart: frozenStart,
      activationID: activation?.id, externalAudioStreamID: command?.externalAudioStreamID,
      silentHandoff: activation?.isSilentHandoff == true,
      audioGeneration: keyboardAudio.generation)
    if deferredSpace {
      active?.spaceDelivery = SpaceVoiceDeliveryState()
      if snapshot.capabilities?.canTranslate == true {
        active?.spaceTranslationTargets = Set(snapshot.capabilities?.translationTargets.map(\.id) ?? [])
      }
    }
    snapshot.activeIntent = frozenStart?.intent
    snapshot.generatedPreview = nil
    if let target {
      keyboardLease = KeyboardLease(sessionID: client, target: target)
      silentHandoffLeaseGraceUntil = activation?.isSilentHandoff == true ? Date().addingTimeInterval(8) : nil
      leaseTask?.cancel()
      leaseTask = Task { [weak self] in
        while !Task.isCancelled {
          try? await Task.sleep(for: .seconds(1))
          guard !Task.isCancelled, let self, self.active?.client == client,
            self.active?.stopping == false, self.active?.cancelled == false
          else { return }
          if let grace = self.silentHandoffLeaseGraceUntil, Date() < grace {
            continue
          }
          if self.keyboardLease?.expired() == true {
            self.stop()
            self.snapshot.message = "键盘连接已中断，录音已停止"
            self.publish(force: true)
            return
          }
        }
      }
    }
    snapshot.sessionID = client
    snapshot.phase = .starting
    snapshot.captureReady = false
    snapshot.preview = ""
    snapshot.insertion = nil
    snapshot.level = 0
    snapshot.elapsedMilliseconds = 0
    snapshot.message = "正在准备麦克风"
    resultText = ""
    lastPreview = ""
    errorMessage = nil
    publish(force: true)
    var request: [String: Any] = ["operation": "start", "clientSessionID": client.uuidString, "insert": target != nil && activation == nil && !deferredSpace]
    if let intent = frozenStart?.intent,
      let data = try? JSONEncoder().encode(intent),
      let value = try? JSONSerialization.jsonObject(with: data) { request["intent"] = value }
    if !core.command(request) {
      closeExternalAudio()
      active = nil
      clearDeadlines()
      snapshot.phase = .error
      snapshot.message = "无法开始录音"
      publish(force: true)
    }
  }
  private func deferKeyboardStart(_ command: VoiceCommand) {
    guard let client = command.sessionID, deferredKeyboardCommand == nil else { return }
    deferredKeyboardCommand = command
    keyboardLease = KeyboardLease(sessionID: client, target: command.target)
    snapshot.sessionID = client; snapshot.phase = .starting; snapshot.captureReady = false
    snapshot.message = "正在准备…"
    NSLog("OPENLESS_START_DEFERRED request=%@", command.requestID.uuidString)
    publish(force: true)
    let deadline = ProcessInfo.processInfo.systemUptime + 4
    deferredKeyboardTask = Task { [weak self] in
      while !Task.isCancelled {
        do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
        guard let self, self.deferredKeyboardCommand?.requestID == command.requestID else { return }
        guard ProcessInfo.processInfo.systemUptime < deadline,
          command.rejection(now: Date(), epoch: self.snapshot.hostEpoch) == nil,
          self.keyboardLease?.expired() == false,
          self.inForeground || self.backgroundVoiceReady || command.externalAudioStreamID != nil else {
          self.cancelDeferredKeyboardStart(failed: true); return
        }
        guard self.active == nil, self.coreReady, !self.restarting else {
          self.cancelDeferredKeyboardStart(failed: true); return
        }
        if self.preparing || self.keyboardPreparationPending { continue }
        guard self.speechPrepared || command.externalAudioStreamID != nil else {
          self.cancelDeferredKeyboardStart(failed: true); return
        }
        guard let core = self.core, !core.hasPendingControls else { continue }
        self.deferredKeyboardCommand = nil
        self.deferredKeyboardTask = nil
        self.keyboardLease = nil
        NSLog("OPENLESS_START_DEFERRED_READY request=%@", command.requestID.uuidString)
        self.begin(client: client, target: command.target, language: command.language, command: command)
        return
      }
    }
  }
  private func cancelDeferredKeyboardStart(failed: Bool = false) {
    guard let command = deferredKeyboardCommand else { return }
    if let streamID = command.externalAudioStreamID, let directory = mailbox?.externalAudioDirectory {
      ExternalAudioStreamReader(baseDirectory: directory, streamID: streamID).cleanup()
    }
    deferredKeyboardCommand = nil
    deferredKeyboardTask?.cancel(); deferredKeyboardTask = nil
    keyboardLease = nil
    snapshot.captureReady = false
    snapshot.phase = failed ? .error : .cancelled
    snapshot.message = failed ? "语音仍在处理中，请稍后再试。" : "已取消"
    publish(force: true)
  }
  func stop() {
    if deferredKeyboardCommand != nil { cancelDeferredKeyboardStart(); return }
    guard var active, !active.stopping, !active.cancelled else { return }
    if active.spaceDelivery != nil && active.spaceDelivery?.decision == nil {
      // A lease timeout or system interruption cannot invent a release choice.
      cancel(); return
    }
    if active.externalAudioStreamID != nil, snapshot.phase == .starting, !snapshot.captureReady {
      self.active?.relayStopPending = true
      return
    }
    clearDeadlines()
    if snapshot.phase == .starting && !snapshot.captureReady {
      cancel()
      return
    }
    active.stopping = true
    self.active = active
    if !inForeground { beginProcessingBackgroundTime() }
    if active.activationID != nil { updateHostActivation(phase: .processing) }
    if active.externalAudioStreamID == nil { capture.stopHardware() }
    snapshot.captureReady = false
    snapshot.level = 0
    snapshot.phase = .processing
    snapshot.message = "正在完成识别"
    publish(force: true)
    core?.command(["operation": "stop", "clientSessionID": active.client.uuidString])
  }
  func cancel() {
    spaceProcessingTask?.cancel(); spaceProcessingTask = nil
    endProcessingBackgroundTime()
    if deferredKeyboardCommand != nil { cancelDeferredKeyboardStart(); return }
    guard var active, !active.cancelled else { return }
    previewExpiryTask?.cancel(); previewExpiryTask = nil
    if active.activationID != nil { updateHostActivation(phase: .cancelled) }
    if let insertion = snapshot.insertion { try? mailbox?.revokeInsertion(insertion.id) }
    if let mailbox, let resolutions = try? insertionDelivery.detach(sessionID: active.client, mailbox: mailbox) {
      resolutions.forEach(resolveKeyboardInsertion)
    }
    snapshot.insertion = nil; snapshot.generatedPreview = nil
    if active.coreFinished {
      finishKeyboardDelivery(sessionID: active.client)
      self.active = nil; snapshot.phase = .cancelled; snapshot.message = "已取消"
      clearDeadlines(); refreshHistory(); publish(force: true); return
    }
    clearDeadlines()
    active.cancelled = true
    self.active = active
    if active.externalAudioStreamID == nil { capture.stopHardware() }
    closeExternalAudio(drain: true)
    for task in nativeTasks.values { task.cancel() }
    snapshot.captureReady = false
    snapshot.level = 0
    snapshot.phase = .cancelled
    snapshot.message = "已取消"
    publish(force: true)
    core?.command(["operation": "cancel", "clientSessionID": active.client.uuidString])
    let id = active.coreID
    Task { await speech.cancel(id: id) }
  }
  private func fail(_ message: String) {
    let failedSilentActivation = active?.activationID == silentHostActivation?.id && active?.silentHandoff == true
    errorMessage = message
    if !lastPreview.isEmpty { resultText = lastPreview }
    cancel()
    if failedSilentActivation { updateHostActivation(phase: .failed, message: message) }
    snapshot.phase = .error
    snapshot.message = message
    publish(force: true)
  }
  func refreshVocabularyBridge() {
    guard active == nil, let vocabularyBridge, !vocabularyBridge.isBusy else { return }
    Task {
      do { try await vocabularyBridge.refresh() }
      catch { errorMessage = "词典共享暂不可用，请刷新后重试。" }
      SharedContainer.post(SharedContainer.stateNotification)
    }
  }
  func confirmVocabularyEntry(id: String, phrase: String) async -> Bool {
    guard active == nil, let vocabularyBridge else { return false }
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
    scheduleKeyboardPreparation()
    refreshVocabularyBridge()
    Task {
      await library.refresh()
      if snapshot.capabilities == nil, active == nil { await refreshKeyboardCapabilities() }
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
      // Wait briefly if a prior ProductLibrary refresh is already running so
      // the post-restore refresh is never dropped by `guard !loading`.
      for _ in 0..<25 where self.library.loading {
        do { try await Task.sleep(for: .milliseconds(40)) } catch { return }
      }
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      await self.library.refresh()
      if self.library.vocabularyLoaded {
        await self.library.loadVocabulary()
      }
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      if self.active == nil, self.snapshot.capabilities == nil {
        await self.refreshKeyboardCapabilities()
      }
      self.scheduleKeyboardPreparation()
      self.refreshVocabularyBridge()
      self.pending = (try? self.mailbox?.pendingInsertions()) ?? []
      self.publish(force: true)
    }
  }
  func discardPending(_ id: UUID) {
    do {
      try mailbox?.discardInsertion(id)
      refreshHistory()
    } catch { errorMessage = error.localizedDescription }
  }
  func collectDiagnostics() { diagnostics = keyboardAudio.diagnosticReport + "\n\n" + keepAlive.collectDiagnostics() }
  func stopExperimentalSession() {
    cancelDeferredKeyboardStart()
    keepAlive.stop()
    keyboardAudio.deactivate()
    if active != nil { stop() }
    publish(force: true)
  }

  private func drainCommands() {
    guard let mailbox else { return }
    do {
      var claimedAny = false
      var stateMutated = false
      for _ in 0..<4 {
        let commands = try mailbox.claimCommands()
        if commands.isEmpty { break }
        claimedAny = true
        for command in commands {
          if let reason = command.rejection(now: Date(), epoch: snapshot.hostEpoch) {
            if active == nil, snapshot.message != reason {
              snapshot.message = reason
              stateMutated = true
            }
            continue
          }
          switch command.kind {
          case .ping:
            if keyboardLease?.observe(command) == true {
              silentHandoffLeaseGraceUntil = nil
            }
            if try detachPreviousKeyboardDelivery(for: command, mailbox: mailbox) {
              stateMutated = true
            }
            scheduleKeyboardPreparation()
            if active == nil, snapshot.capabilities == nil {
              capabilityTask?.cancel()
              capabilityTask = Task { [weak self] in await self?.refreshKeyboardCapabilities() }
            }
          case .prepare:
            stateMutated = true
            guard inForeground else {
              snapshot.message = "请在 OpenLess 内完成首次语音准备。"; continue
            }
            Task { await self.prepareSpeech(allowDownload: false) }
          case .start:
            stateMutated = true
            if let client = command.sessionID {
              begin(client: client, target: command.target, language: command.language, command: command)
            }
          case .stop:
            stateMutated = true
            if deferredKeyboardCommand?.sessionID == command.sessionID,
              deferredKeyboardCommand?.target == command.target {
              cancelDeferredKeyboardStart(); continue
            }
            if active?.client == command.sessionID,
              active?.target == command.target || active?.activationID == command.sessionID {
              if active?.spaceDelivery != nil {
                guard let choice = command.spaceVoiceFinish, choice.isValid,
                  choice.kind != .translate,
                  active?.spaceDelivery?.choose(choice) == true else { continue }
              }
              if command.spaceVoiceFinish?.kind == .chooseTranslation,
                active?.spaceTranslationTargets.isEmpty == true { cancel(); continue }
              stop()
              completeSpaceVoiceIfReady()
            }
          case .finishSpaceTranslation:
            stateMutated = true
            guard active?.client == command.sessionID, active?.target == command.target,
              let choice = command.spaceVoiceFinish, choice.kind == .translate, choice.isValid,
              let language = choice.targetLanguage,
              active?.spaceTranslationTargets.contains(language) == true,
              command.capabilityRevision == active?.voiceStart?.capabilityRevision,
              active?.spaceDelivery?.choose(choice) == true else { continue }
            completeSpaceVoiceIfReady()
          case .cancel:
            stateMutated = true
            if deferredKeyboardCommand?.sessionID == command.sessionID,
              deferredKeyboardCommand?.target == command.target {
              cancelDeferredKeyboardStart(); continue
            }
            if active?.client == command.sessionID,
              active?.target == command.target || active?.activationID == command.sessionID { cancel() }
          case .vocabularyDecision:
            stateMutated = true
            guard active == nil, let decision = command.vocabularyDecision, let vocabularyBridge else { continue }
            Task {
              do { try await vocabularyBridge.apply(decision) }
              catch { errorMessage = "纠正建议已变更或无法保存，请刷新后重试。" }
              SharedContainer.post(SharedContainer.stateNotification)
            }
          case .confirmGeneratedPreview:
            stateMutated = true
            confirmGeneratedPreview(command)
          case .insertionReceipt:
            stateMutated = true
            if let current = active, current.coreFinished,
              let id = current.generatedInsertionID, command.insertionID == id,
              command.sessionID == current.client, command.target == current.target,
              let record = try mailbox.insertion(id) {
              previewExpiryTask?.cancel(); previewExpiryTask = nil
              let submitted = record.state == .submitted && command.receipt == .submitted
              snapshot.phase = submitted ? .done : .error
              snapshot.message = submitted ? "已提交到当前输入框" : "写入结果未确认，文字保留待核对。"
              snapshot.insertion = nil; snapshot.generatedPreview = nil
              finishKeyboardDelivery(sessionID: current.client)
              active = nil; clearDeadlines(); refreshHistory()
              continue
            }
            if let resolution = try insertionDelivery.receive(command, mailbox: mailbox) {
              resolveKeyboardInsertion(resolution)
            }
          }
        }
      }
      guard claimedAny else { return }
      if stateMutated {
        publish(force: true)
      } else {
        publishPingHeartbeatIfNeeded()
      }
    } catch { errorMessage = error.localizedDescription }
  }

  private func resolveKeyboardInsertion(_ resolution: KeyboardInsertionDelivery.Resolution) {
    if resolution.submitted { core?.reply(resolution.requestID, value: ["status": "submitted"]) }
    else { core?.reply(resolution.requestID, error: "输入目标已改变，文字保留待确认") }
  }

  @discardableResult
  private func detachPreviousKeyboardDelivery(for command: VoiceCommand, mailbox: Mailbox) throws -> Bool {
    guard let current = active, current.target != nil,
      let resolutions = try insertionDelivery.observeKeyboardOwnership(command, sessionID: current.client,
        startedAt: current.createdAt, recordingHasEnded: current.stopping || current.coreFinished,
        mailbox: mailbox) else { return false }
    resolutions.forEach(resolveKeyboardInsertion)
    if current.coreFinished { cancel(); return true }
    if snapshot.insertion?.sessionID == current.client { snapshot.insertion = nil }
    pending = try mailbox.pendingInsertions()
    return true
  }

  private func finishKeyboardDelivery(sessionID: UUID?) {
    guard let sessionID, let mailbox else { return }
    try? insertionDelivery.finish(sessionID: sessionID, mailbox: mailbox)
  }

  private func handle(_ event: CoreEvent) {
    switch event.kind {
    case "preview":
      guard let id = event.sessionID, active?.coreID == id, active?.cancelled == false else { return }
      snapshot.preview = String((event.text ?? "").suffix(1024))
      if event.stage == "llm" { snapshot.message = "正在进行 LLM 后处理" }
      publish()
    case "nativeRequest":
      guard let request = event.requestID else { return }
      nativeTasks[request] = Task { [weak self] in
        guard let self else { return }
        defer { self.nativeTasks[request] = nil }
        await self.nativeRequest(event)
      }
    case "abortNative":
      if event.sessionID == active?.coreID {
        if active?.externalAudioStreamID == nil { capture.stopHardware() }
        else { closeExternalAudio() }
        if let request = event.requestID { nativeTasks[request]?.cancel() }
        let id = event.sessionID
        Task { await speech.cancel(id: id) }
      }
    case "started":
      if let active, event.clientSessionID?.lowercased() == active.client.uuidString.lowercased() {
        self.active?.coreID = event.sessionID
      }
    case "level":
      guard let active, !active.cancelled, !active.stopping, event.sessionID == active.coreID else {
        return
      }
      startupDeadline?.cancel()
      startupDeadline = nil
      snapshot.captureReady = true
      snapshot.phase = .recording
      if active.activationID != nil, activeHostActivation?.phase == .starting {
        updateHostActivation(phase: .recording)
      }
      snapshot.level = event.level ?? 0
      snapshot.elapsedMilliseconds = event.elapsedMs ?? 0
      let seconds = Int(snapshot.elapsedMilliseconds / 1000)
      snapshot.message =
        seconds >= SharedContract.maxRecordingSeconds - 30
        ? "还剩 \(SharedContract.maxRecordingSeconds - seconds) 秒，到限自动停止" : "正在录音"
      if active.relayStopPending || (active.spaceDelivery == nil && externalAudio?.reachedEOF == true)
        || seconds >= SharedContract.maxRecordingSeconds { stop() } else { publish() }
      returnToKeyboardAfterCaptureStarted()
    case "completed":
      guard event.clientSessionID?.lowercased() == active?.client.uuidString.lowercased() else {
        return
      }
      if active?.spaceDelivery != nil && active?.coreFinished == true { return }
      finishKeyboardDelivery(sessionID: active?.client)
      guard active?.cancelled == false else {
        clearDeadlines(); endProcessingBackgroundTime(); capture.stopHardware(); closeExternalAudio()
        active = nil; snapshot.phase = .cancelled; snapshot.captureReady = false; snapshot.level = 0
        snapshot.generatedPreview = nil; snapshot.insertion = nil; snapshot.message = "已取消"
        refreshHistory(); publish(force: true); return
      }
      clearDeadlines()
      endProcessingBackgroundTime()
      capture.stopHardware()
      closeExternalAudio()
      if active?.spaceDelivery != nil {
        active?.coreFinished = true
        snapshot.captureReady = false
        snapshot.level = 0
        active?.spaceDelivery?.recognized(event.result?.polishedText ?? "")
        resultText = event.result?.polishedText ?? ""
        snapshot.preview = ""
        snapshot.phase = .processing
        snapshot.message = "处理中…"
        previewExpiryTask?.cancel()
        let client = active?.client
        previewExpiryTask = Task { [weak self] in
          do { try await Task.sleep(for: .seconds(180)) } catch { return }
          guard let self, self.active?.client == client else { return }
          self.cancel()
        }
        completeSpaceVoiceIfReady()
        publish(force: true)
        return
      }
      if active?.activationID != nil {
        finishHostActivation(event)
        return
      }
      if event.outputDisposition == "preview" {
        receiveGeneratedPreview(event)
        return
      }
      if active?.voiceStart?.intent.kind == .helpWrite {
        snapshot.phase = .error; snapshot.message = "帮写未返回有效预览，未插入文字。"
        active = nil; publish(force: true); return
      }
      resultText = event.result?.polishedText ?? snapshot.preview
      snapshot.preview = resultText
      snapshot.phase = .done
      snapshot.captureReady = false
      snapshot.level = 0
      snapshot.message = active?.target == nil ? "识别完成" : "已提交到当前输入框"
      active = nil
      refreshHistory()
      publish(force: true)
    case "cancelled", "failed":
      guard event.clientSessionID?.lowercased() == active?.client.uuidString.lowercased() else {
        return
      }
      finishKeyboardDelivery(sessionID: active?.client)
      clearDeadlines()
      endProcessingBackgroundTime()
      capture.stopHardware()
      closeExternalAudio()
      let id = active?.coreID
      Task { await speech.cancel(id: id) }
      previewExpiryTask?.cancel(); previewExpiryTask = nil
      snapshot.generatedPreview = nil
      if !lastPreview.isEmpty { resultText = lastPreview }
      let wasCancelled = active?.cancelled == true
      let failedSilentActivation = active?.silentHandoff == true && silentHostActivation?.phase == .failed
      if active?.activationID != nil, !failedSilentActivation {
        updateHostActivation(phase: wasCancelled ? .cancelled : .failed, message: event.message)
      }
      active = nil
      snapshot.captureReady = false
      snapshot.level = 0
      snapshot.phase = wasCancelled && !failedSilentActivation ? .cancelled : .error
      if !failedSilentActivation {
        snapshot.message = wasCancelled ? "已取消" : (event.message ?? "识别失败，已有文字保留在预览中")
      }
      refreshHistory()
      publish(force: true)
    case "commandError": errorMessage = event.message
    default: break
    }
  }

  private func nativeRequest(_ event: CoreEvent) async {
    guard let request = event.requestID, let operation = event.operation, let id = event.sessionID
    else { return }
    do {
      if ["speechStart", "captureStart"].contains(operation) {
        guard let current = active, !current.cancelled, !Task.isCancelled else {
          throw VoiceFailure.cancelled
        }
        active?.coreID = id
        guard inForeground || current.externalAudioStreamID != nil
          || (backgroundVoiceReady && keyboardAudio.admits(current.audioGeneration)) else {
          throw VoiceFailure.cancelled
        }
        if operation == "captureStart", current.stopping { throw VoiceFailure.cancelled }
      }
      switch operation {
      case "speechStart":
        guard active != nil else { throw VoiceFailure.cancelled }
        guard let provider = event.payload?.provider else { throw ContractError.invalidTransition }
        try await speech.start(
          id: id, provider: provider, externalAudio: active?.externalAudioStreamID != nil,
          preview: { [weak self] text in
            guard let self, self.active?.coreID == id, self.active?.cancelled == false else {
              return
            }
            self.snapshot.preview = String(text.suffix(1024))
            self.lastPreview = text
            if Date().timeIntervalSince(self.lastTranscriptPublish) >= 0.1 {
              self.lastTranscriptPublish = Date()
              self.core?.command(["operation": "transcript", "sessionID": id, "text": text])
              self.publish()
            }
          }, failed: { [weak self] message in self?.fail(message) })
        guard active?.coreID == id, active?.cancelled == false, !Task.isCancelled else {
          throw VoiceFailure.cancelled
        }
        core?.reply(request)
      case "captureStart":
        guard let core, let current = active, current.coreID == id, !current.cancelled, !Task.isCancelled else {
          throw VoiceFailure.cancelled
        }
        if let streamID = current.externalAudioStreamID {
          guard let directory = mailbox?.externalAudioDirectory else { throw ContractError.unavailable }
          let reader = ExternalAudioStreamReader(baseDirectory: directory, streamID: streamID)
          startExternalAudio(reader: reader, sessionID: id)
        } else {
          let admission: NoJumpAudioSession.CaptureAdmission
          if inForeground { admission = .foreground }
          else if let generation = current.audioGeneration, keepAlive.isReady { admission = .keyboard(generation) }
          else { throw VoiceFailure.cancelled }
          try capture.start(
            sessionID: id, admission: admission,
            feed: { [weak self] data in
              if core.feed(data, session: id) < 0 {
                Task { @MainActor in
                  guard self?.active?.coreID == id else { return }
                  self?.fail("音频管线发生错误，已停止录音")
                }
              }
            },
            failed: { [weak self] message in
              guard self?.active?.coreID == id else { return }
              self?.fail(message)
            })
        }
        startupDeadline?.cancel()
        startupDeadline = Task { [weak self] in
          try? await Task.sleep(for: .seconds(5))
          guard !Task.isCancelled, let self, self.active?.coreID == id,
            !self.snapshot.captureReady
          else { return }
          self.fail("未收到麦克风音频，已停止录音。请检查输入设备后重试。")
        }
        durationDeadline?.cancel()
        durationDeadline = Task { [weak self] in
          try? await Task.sleep(for: .seconds(SharedContract.maxRecordingSeconds))
          guard !Task.isCancelled, self?.active?.coreID == id else { return }
          self?.stop()
        }
        core.reply(request)
        if current.silentHandoff { returnToKeyboardAfterCaptureStarted() }
      case "captureStop":
        if active?.coreID == id, active?.externalAudioStreamID != nil {
          try await finishExternalAudio(sessionID: id)
        } else { await capture.stopAndDrain(sessionID: id) }
        core?.reply(request)
      case "speechFinish":
        let output = try await speech.finish(id: id)
        core?.reply(request, value: ["text": output.text, "durationMs": output.duration])
      case "speechCancel":
        if active?.coreID == id, active?.externalAudioStreamID != nil { closeExternalAudio(drain: true) }
        else { await capture.stopAndDrain(sessionID: id) }
        await speech.cancel(id: id)
        core?.reply(request)
      case "insert":
        guard let active, active.spaceDelivery == nil, active.coreID == id, !active.cancelled, !Task.isCancelled, let target = active.target,
          let text = event.payload?.text, let mailbox
        else { throw VoiceFailure.cancelled }
        let insertion = InsertionRequest(sessionID: active.client, target: target, text: text)
        if let resolution = try insertionDelivery.offer(insertion, requestID: request, mailbox: mailbox) {
          resolveKeyboardInsertion(resolution)
          pending = try mailbox.pendingInsertions()
        } else {
          snapshot.insertion = insertion
          snapshot.phase = .awaitingInsertion
          snapshot.message = "正在提交文字"
        }
        publish(force: true)
      // Reply is driven by the keyboard's durable receipt, not a timer
      // pretending the target accepted the text.
      default: throw ContractError.invalidTransition
      }
    } catch {
      if ["speechStart", "captureStart", "speechFinish"].contains(operation) {
        capture.stopHardware(sessionID: id)
        NSLog("OPENLESS_AUDIO_CAPTURE_START_FAILED operation=%@ session=%@ error=%@ %@",
          operation, id, error.localizedDescription, keyboardAudio.diagnosticReport)
        if active?.coreID == id { closeExternalAudio() }
        await speech.cancel(id: id)
        if operation == "speechStart", !(error is CancellationError) {
          if case VoiceFailure.cancelled = error {} else { speechPrepared = false }
        }
      }
      core?.reply(request, error: error.localizedDescription)
    }
  }

  private func startExternalAudio(reader: ExternalAudioStreamReader, sessionID: String) {
    let relay = ExternalAudioRelay(reader: reader, sessionID: sessionID)
    externalAudio = relay
    relay.observer = MailboxObserver(name: ExternalAudioBridge.notificationName(for: SharedContainer.identifier)) { [weak self, weak relay] in
      guard let self, let relay else { return }
      self.pumpExternalAudio(relay)
    }
    relay.poll = Task { [weak self, weak relay] in
      while !Task.isCancelled {
        guard let self, let relay, self.externalAudio === relay, !relay.reachedEOF else { return }
        self.pumpExternalAudio(relay)
        do { try await Task.sleep(for: .milliseconds(250)) } catch { return }
      }
    }
  }

  private func pumpExternalAudio(_ relay: ExternalAudioRelay) {
    guard externalAudio === relay, active?.coreID == relay.sessionID, active?.cancelled == false,
      !relay.reachedEOF else { return }
    guard drainExternalAudio(relay) else { fail("音频管线发生错误，已停止录音"); return }
    if relay.reachedEOF, active?.spaceDelivery == nil, snapshot.captureReady { stop() }
  }

  private func drainExternalAudio(_ relay: ExternalAudioRelay) -> Bool {
    guard let core else { return false }
    let data = relay.reader.drainChunks()
    relay.reachedEOF = data.reachedEOF
    for chunk in data.chunks {
      guard chunk.count.isMultiple(of: 2), core.feed(chunk, session: relay.sessionID) >= 0 else { return false }
    }
    return true
  }

  private func finishExternalAudio(sessionID: String) async throws {
    var reachedEOF = true
    if let relay = externalAudio, relay.sessionID == sessionID {
      let deadline = ContinuousClock.now.advanced(by: .milliseconds(600))
      while externalAudio === relay, !relay.reachedEOF, ContinuousClock.now < deadline {
        guard drainExternalAudio(relay) else {
          closeExternalAudio()
          throw VoiceFailure.format
        }
        if !relay.reachedEOF { try await Task.sleep(for: .milliseconds(40)) }
      }
      reachedEOF = relay.reachedEOF
    }
    guard active?.coreID == sessionID else { throw VoiceFailure.cancelled }
    let drained = closeExternalAudio(drain: true)
    guard drained && reachedEOF else { throw VoiceFailure.format }
  }

  @discardableResult private func closeExternalAudio(drain: Bool = false) -> Bool {
    if let relay = externalAudio {
      externalAudio = nil
      relay.observer = nil
      relay.poll?.cancel()
      let success = !drain || drainExternalAudio(relay)
      relay.reader.cleanup()
      return success
    }
    if let streamID = active?.externalAudioStreamID, let directory = mailbox?.externalAudioDirectory {
      ExternalAudioStreamReader(baseDirectory: directory, streamID: streamID).cleanup()
    }
    return true
  }

  private func beginProcessingBackgroundTime() {
    guard processingBackgroundTask == .invalid else { return }
    processingBackgroundTask = UIApplication.shared.beginBackgroundTask(withName: "Finish requested dictation") { [weak self] in
      Task { @MainActor in
        guard let self else { return }
        self.cancel()
        self.endProcessingBackgroundTime()
        self.snapshot.message = "系统后台处理时间已结束，请在主应用继续。"
        self.publish(force: true)
      }
    }
  }
  private func endProcessingBackgroundTime() {
    let task = processingBackgroundTask
    processingBackgroundTask = .invalid
    if task != .invalid { UIApplication.shared.endBackgroundTask(task) }
  }

  private func recoverInterruptedHostActivation() {
    guard active == nil, let mailbox,
      var request = try? mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey),
      [.starting, .recording, .processing].contains(request.phase) else { return }
    request.phase = .failed
    request.message = "主应用会话已更新，录音已中断，请重新开始。"
    try? mailbox.updateHostVoice(request)
  }

  private func presentPendingHostActivation() {
    guard inForeground, active == nil, let mailbox else { return }
    do {
      guard let request = try mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey),
        request.isValid() else { hostActivation = nil; return }
      if request.isSilentHandoff {
        hostActivation = nil
        return
      }
      // The keyboard may have consumed A and created B while this App was away.
      // Reconcile with the durable request instead of retaining A's old sheet.
      if request.phase == .requested {
        hostActivation = request
      } else if hostActivation?.id == request.id,
        [.ready, .failed].contains(request.phase) || (request.phase == .starting && automaticActivationTask != nil) {
        hostActivation = request
      } else {
        hostActivation = nil
      }
    } catch {
      errorMessage = "无法读取键盘录音请求，请稍后重试。"
    }
  }
  func receiveHostActivation(_ url: URL, sourceApplication: String? = nil) {
    guard url.scheme == "openless-ios", url.host == "activate",
      let value = URLComponents(url: url, resolvingAgainstBaseURL: false)?.queryItems?.first(where: { $0.name == "request" })?.value,
      let id = UUID(uuidString: value), let mailbox,
      let request = try? mailbox.value(HostVoiceActivation.self, for: HostVoiceActivation.mailboxKey),
      request.id == id, request.isValid(), request.phase == .requested,
      automaticActivationID != id, automaticReturnID != id else { return }
    if active != nil || automaticActivationTask != nil {
      // A fresh explicit keyboard request supersedes any lingering previous session.
      closeHostActivation()
    }
    if request.isSilentHandoff {
      guard request.permitsAutomaticStart(from: url) else { return }
      silentHostActivation = request
      hostActivation = nil
    } else {
      silentHostActivation = nil
      hostActivation = request
    }
    if request.permitsAutomaticStart(from: url) {
      automaticActivationID = request.id
      automaticReturnStarted = false
      automaticReturnTask?.cancel(); automaticReturnTask = nil
      let source = request.sourceApplication ?? sourceApplication
      let ownBundle = Bundle.main.bundleIdentifier ?? "app.openless.ios"
      let destination = source.flatMap {
        $0 == ownBundle || $0.hasPrefix(ownBundle + ".") ? nil : $0
      }
      automaticReturnTarget = OLHostApplicationCaptureReturnTarget(destination)
      NSLog("OPENLESS_VOICE_HANDOFF source=%@ requested=%@ target=%@", sourceApplication ?? "nil", request.sourceApplication ?? "nil", automaticReturnTarget?.bundleIdentifier ?? "nil")
      scheduleAutomaticHostActivation()
    }
  }

  private func returnToKeyboardAfterCaptureStarted() {
    guard let id = automaticReturnID, active?.activationID == id,
      let request = activeHostActivation, request.id == id,
      !automaticReturnStarted, inForeground else { return }
    // Gate silent/automatic return strictly on real first PCM arrival so we
    // never bounce back to the host app before capture has actually started.
    guard snapshot.captureReady && snapshot.phase == .recording else { return }
    automaticReturnStarted = true
    NSLog("OPENLESS_VOICE_HANDOFF capture-ready request=%@ source=%@", id.uuidString,
      request.sourceApplication ?? "nil")
    scheduleReturnToSource(id)
  }

  private func scheduleReturnToSource(_ id: UUID) {
    guard automaticReturnTask == nil, automaticReturnID == id,
      let activation = activeHostActivation, activation.id == id, inForeground else { return }
    // Keep this request's destination through preparation, UIKit transitions,
    // and (if needed) result completion. A successful API call is not itself
    // proof that the app left the foreground.
    let destination = automaticReturnTarget?.bundleIdentifier ?? activation.sourceApplication
    automaticReturnTask = Task { [weak self] in
      guard let self else { return }
      defer { if self.activeHostActivation?.id == id { self.automaticReturnTask = nil } }
      if self.preferences.backgroundKeepAlive && self.keepAlive.isSupported && !self.keepAlive.isActive
        && self.active?.activationID == id && self.snapshot.phase == .recording {
        // Wait briefly (up to 0.5s) for the inline PiP source to attach and become
        // possible so AVKit actually transitions inline -> PiP on foreground exit.
        for _ in 0..<10 {
          if self.keepAlive.sourceView.window != nil && (self.keepAlive.isPossible || self.keepAlive.isActive) {
            break
          }
          guard !Task.isCancelled, self.automaticReturnID == id, self.inForeground else { break }
          try? await Task.sleep(for: .milliseconds(50))
        }
        NSLog("OPENLESS_VOICE_HANDOFF pip-pre-return request=%@ %@", id.uuidString, self.keepAlive.diagnosticReport)
      }
      for (attempt, delay) in [0.0, 0.35, 0.8, 1.5].enumerated() {
        if delay > 0 { try? await Task.sleep(for: .seconds(delay)) }
        guard !Task.isCancelled, self.automaticReturnID == id, let request = self.activeHostActivation,
          request.id == id, ![.cancelled, .consumed].contains(request.phase),
          request.isSilentHandoff || request.phase != .failed else { return }
        if UIApplication.shared.applicationState == .background {
          self.automaticReturnID = nil; self.automaticReturnTarget = nil
          return
        }
        guard self.inForeground, UIApplication.shared.applicationState == .active else { continue }
        let target = self.automaticReturnTarget ?? OLHostApplicationCaptureReturnTarget(destination)
        self.automaticReturnTarget = nil
        self.publish(force: true)
        let accepted = target.map { OLHostApplicationReturn($0) } ?? false
        NSLog("OPENLESS_VOICE_HANDOFF return request=%@ attempt=%ld target=%@ accepted=%d appState=%ld",
          id.uuidString, attempt + 1, target?.bundleIdentifier ?? "nil", accepted,
          UIApplication.shared.applicationState.rawValue)
      }
      if UIApplication.shared.applicationState == .background {
        self.automaticReturnID = nil
      } else {
        NSLog("OPENLESS_VOICE_HANDOFF return-not-observed request=%@ destination=%@ appState=%ld",
          id.uuidString, destination ?? "nil", UIApplication.shared.applicationState.rawValue)
        // Release the inline PiP startup audio lease if we stayed in foreground.
        self.keepAlive.cancelPendingPreparation(reason: "return_not_observed")
        // One further bounded attempt is allowed when the result becomes ready.
        self.automaticReturnTarget = OLHostApplicationCaptureReturnTarget(destination)
      }
    }
  }

  private func scheduleAutomaticHostActivation() {
    guard let id = automaticActivationID, let request = activeHostActivation, request.id == id,
      request.phase == .requested, coreReady, inForeground,
      active == nil, !preparing, !restarting,
      automaticActivationTask == nil else { return }
    automaticActivationID = nil
    automaticReturnID = id
    automaticActivationTask = Task { [weak self] in
      guard let self else { return }
      defer { self.automaticActivationTask = nil }
      await self.startHostActivation(request)
    }
  }

  func startHostActivation() async {
    guard let request = hostActivation else { return }
    await startHostActivation(request)
  }

  private func startHostActivation(_ request: HostVoiceActivation) async {
    guard request.isValid(), activeHostActivation?.id == request.id, active == nil,
      coreReady, inForeground, !preparing, !restarting,
      [.requested, .failed, .cancelled, .ready].contains(request.phase) else { return }
    updateHostActivation(phase: .starting)
    if request.intent.kind != .dictation || request.intent.stylePackID != "builtin.raw" {
      await refreshKeyboardCapabilities()
      guard !Task.isCancelled, activeHostActivation?.id == request.id, activeHostActivation?.phase == .starting else { return }
      guard snapshot.capabilities?.allows(request.intent) == true else {
        updateHostActivation(phase: .failed, message: "所选语音能力尚未配置，请先设置模型与目标语言。")
        return
      }
    }
    if !request.isSilentHandoff || !speechPrepared {
      await prepareSpeech(allowDownload: false, activateKeyboardSession: !request.isSilentHandoff)
    }
    if request.isSilentHandoff, !inForeground, UIApplication.shared.applicationState != .background {
      // The system permission alert temporarily makes the scene inactive.
      let deadline = ContinuousClock.now.advanced(by: .seconds(2))
      while !inForeground, UIApplication.shared.applicationState != .background, ContinuousClock.now < deadline {
        do { try await Task.sleep(for: .milliseconds(50)) } catch { return }
      }
    }
    guard !Task.isCancelled, activeHostActivation?.id == request.id, activeHostActivation?.phase == .starting,
      active == nil else { return }
    guard inForeground else {
      if request.isSilentHandoff { updateHostActivation(phase: .failed, message: snapshot.message) }
      return
    }
    guard speechPrepared else {
      if !request.isSilentHandoff { automaticReturnID = nil }
      updateHostActivation(phase: .failed, message: errorMessage ?? snapshot.message)
      return
    }
    if request.isSilentHandoff {
      do {
        try await keyboardAudio.activate()
        guard !Task.isCancelled, activeHostActivation?.id == request.id, inForeground else { return }
        if preferences.backgroundKeepAlive {
          keepAlive.arm()
          keepAlive.prepareAutomaticStart()
        }
      } catch {
        updateHostActivation(phase: .failed, message: error.localizedDescription)
        return
      }
    }
    begin(client: request.id, target: request.isSilentHandoff ? request.originalTarget : nil,
      language: request.language, activation: request)
    if active?.activationID == request.id { updateHostActivation(phase: .starting) }
    else { updateHostActivation(phase: .failed, message: snapshot.message) }
  }

  func closeHostActivation() {
    automaticActivationID = nil; automaticReturnID = nil; automaticReturnTarget = nil
    automaticReturnTask?.cancel(); automaticReturnTask = nil
    automaticActivationTask?.cancel(); automaticActivationTask = nil
    if active?.activationID != nil {
      cancel()
    } else if activeHostActivation?.phase == .requested || activeHostActivation?.phase == .starting {
      // Closing an unstarted request must not present it again next foreground.
      updateHostActivation(phase: .cancelled, message: "已取消")
    }
    hostActivation = nil
    silentHostActivation = nil
  }
  private func updateHostActivation(phase: HostVoiceActivation.Phase, message: String? = nil, text: String? = nil) {
    guard var request = activeHostActivation else { return }
    request.phase = phase; request.message = message
    if let text { request.text = text }
    if phase == .starting || phase == .recording { request.expiresAt = request.createdAt.addingTimeInterval(Double(SharedContract.maxRecordingSeconds + 300)) }
    if phase == .ready { request.expiresAt = min(request.createdAt.addingTimeInterval(Double(SharedContract.maxRecordingSeconds + 300)), Date().addingTimeInterval(300)) }
    if request.isSilentHandoff { silentHostActivation = request }
    else { hostActivation = request }
    do { try mailbox?.updateHostVoice(request) }
    catch { errorMessage = "无法保存返回键盘的结果，文字仍保留在主应用。" }
    SharedContainer.post(SharedContainer.stateNotification)
    if request.isSilentHandoff, phase == .failed { scheduleReturnToSource(request.id) }
  }
  private func finishHostActivation(_ event: CoreEvent) {
    guard let current = active, current.activationID == activeHostActivation?.id, !current.cancelled else { return }
    let text: String
    if current.voiceStart?.intent.kind == .helpWrite {
      guard event.outputDisposition == "preview", event.intent == current.voiceStart?.intent,
        let preview = event.preview, preview.sessionID == current.coreID, preview.promptKind == "voice_compose" else {
        updateHostActivation(phase: .failed, message: "未收到有效帮写结果。")
        active = nil; snapshot.phase = .error; publish(force: true); return
      }
      text = preview.text
    } else { text = event.result?.polishedText ?? "" }
    resultText = text
    snapshot.preview = String(text.suffix(1024)); snapshot.level = 0; snapshot.captureReady = false
    if text.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty || text.utf8.count > SharedContract.maxTextBytes {
      updateHostActivation(phase: .failed, message: "没有可返回的文字，或结果超过键盘容量。")
      snapshot.phase = .error
    } else {
      updateHostActivation(phase: .ready, message: "返回原应用后，结果会自动输入当前输入框。", text: text)
      snapshot.phase = .done
    }
    snapshot.message = "结果已就绪，将自动输入当前输入框。"
    active = nil; refreshHistory(); publish(force: true)
    if activeHostActivation?.phase == .ready, let id = automaticReturnID { scheduleReturnToSource(id) }
  }

  private func invalidateKeyboardCapabilities() {
    capabilityRevision = UUID()
    snapshot.capabilities = nil
    capabilityTask?.cancel()
    if active == nil {
      capabilityTask = Task { [weak self] in await self?.refreshKeyboardCapabilities() }
    }
  }

  private func refreshKeyboardCapabilities() async {
    guard let core, coreReady, active == nil else { return }
    let revision = capabilityRevision
    do {
      let data = try await core.control(["action": "capabilitySnapshot"])
      let styles = try await core.control(["action": "styleLibrary"])
      try Task.checkCancellation()
      guard self.core === core, revision == capabilityRevision, active == nil else { return }
      let value = try JSONDecoder().decode(KeyboardCapabilityProjection.self, from: data)
      let library = try JSONDecoder().decode(KeyboardCapabilityProjection.Library.self, from: styles)
      snapshot.capabilities = value.project(styles: library, revision: revision)
      publish(force: true)
    } catch is CancellationError {} catch {
      if self.core === core, revision == capabilityRevision { snapshot.capabilities = nil }
    }
  }

  private func receiveGeneratedPreview(_ event: CoreEvent) {
    guard let current = active, !current.cancelled, let start = current.voiceStart,
      start.intent.kind == .helpWrite, event.intent == start.intent,
      let target = current.target, let output = event.preview,
      output.sessionID == current.coreID, output.promptKind == "voice_compose" else {
      active = nil; snapshot.phase = .error; snapshot.message = "帮写预览已失效，未插入文字。"
      publish(force: true); return
    }
    let now = Date()
    let preview = KeyboardGeneratedPreview(sessionID: current.client, target: target, text: output.text,
      createdAt: now, expiresAt: now.addingTimeInterval(180))
    guard preview.isUsable(sessionID: current.client, target: target) else {
      active = nil; snapshot.phase = .error; snapshot.message = "帮写结果为空或过长，未插入文字。"
      publish(force: true); return
    }
    active?.coreFinished = true
    resultText = output.text
    snapshot.preview = ""; snapshot.insertion = nil; snapshot.generatedPreview = preview
    snapshot.captureReady = false; snapshot.level = 0; snapshot.phase = .awaitingInsertion
    snapshot.message = "请确认帮写结果后插入"
    guard (try? SharedContract.encode(snapshot)) != nil else {
      snapshot.generatedPreview = nil; active = nil; snapshot.phase = .error
      snapshot.message = "帮写结果超过共享容量，文字保留在主应用。"; publish(force: true); return
    }
    previewExpiryTask?.cancel()
    previewExpiryTask = Task { [weak self] in
      do { try await Task.sleep(for: .seconds(180)) } catch { return }
      guard let self, self.active?.client == current.client else { return }
      self.cancel()
      self.snapshot.message = "帮写预览已过期，文字保留在主应用。"
      self.publish(force: true)
    }
    refreshHistory(); publish(force: true)
  }

  private func confirmGeneratedPreview(_ command: VoiceCommand) {
    guard let current = active, current.coreFinished, !current.cancelled,
      current.generatedInsertionID == nil, let start = current.voiceStart,
      let preview = snapshot.generatedPreview, let mailbox,
      preview.acceptsConfirmation(command, start: start, epoch: snapshot.hostEpoch, sessionActive: true)
    else { return }
    let insertion = InsertionRequest(sessionID: current.client, target: preview.target, text: preview.text)
    do {
      try mailbox.storeInsertion(insertion)
      active?.generatedInsertionID = insertion.id
      snapshot.generatedPreview = nil
      snapshot.insertion = insertion
      snapshot.phase = .awaitingInsertion; snapshot.message = "正在提交帮写结果"
      publish(force: true)
    } catch {
      // End the failed confirmation explicitly so the keyboard cannot remain
      // locked on an unchanged preview. Retain the generated result in the App.
      try? mailbox.revokeInsertion(insertion.id)
      previewExpiryTask?.cancel(); previewExpiryTask = nil
      snapshot.generatedPreview = nil; snapshot.insertion = nil
      finishKeyboardDelivery(sessionID: current.client)
      active = nil; snapshot.phase = .error
      snapshot.message = "提交失败，帮写结果保留在主应用，请重新操作。"
      publish(force: true)
    }
  }

  private func completeSpaceVoiceIfReady() {
    guard let current = active, current.coreFinished, !current.cancelled,
      spaceProcessingTask == nil, let target = current.target,
      let work = active?.spaceDelivery?.takeWork(), let core else { return }
    let (choice, source) = work
    guard !source.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
      source.utf8.count <= SharedContract.maxTextBytes else {
      cancel(); snapshot.message = "没有识别到可输入的内容"; publish(force: true); return
    }
    if !inForeground { beginProcessingBackgroundTime() }
    spaceProcessingTask = Task { [weak self] in
      guard let self else { return }
      defer {
        if self.active?.client == current.client {
          self.spaceProcessingTask = nil
          self.endProcessingBackgroundTime()
        }
      }
      do {
        var output = source
        if choice.kind == .translate {
          guard let language = choice.targetLanguage,
            current.spaceTranslationTargets.contains(language) else { throw VoiceFailure.cancelled }
          // A separate, explicit supplied-text operation after ASR completion.
          // Core owns the prompt/provider work; recording's frozen intent stays unchanged.
          let data = try await core.control(["action": "rewrite", "text": source,
            "instruction": "Translate the supplied text into \(language). Return only the translated text, without commentary or quotation marks."])
          struct RewriteResult: Decodable { let text: String }
          output = try JSONDecoder().decode(RewriteResult.self, from: data).text
        }
        try Task.checkCancellation()
        guard self.active?.client == current.client, self.active?.cancelled == false,
          self.active?.target == target, self.core === core, let mailbox = self.mailbox,
          !output.trimmingCharacters(in: .whitespacesAndNewlines).isEmpty,
          output.utf8.count <= SharedContract.maxTextBytes else { throw VoiceFailure.cancelled }
        let insertion = InsertionRequest(sessionID: current.client, target: target, text: output)
        try mailbox.storeInsertion(insertion)
        self.active?.generatedInsertionID = insertion.id
        self.resultText = output
        self.snapshot.preview = ""
        self.snapshot.insertion = insertion
        self.snapshot.phase = .awaitingInsertion
        self.snapshot.message = "正在提交文字"
        self.publish(force: true)
      } catch {
        guard self.active?.client == current.client else { return }
        self.cancel()
        self.snapshot.phase = .error
        self.snapshot.message = "本次处理未完成，未输入文字；原文保留在主应用。"
        self.publish(force: true)
      }
    }
  }

  private static func snapshotRuntimeStateChanged(from previous: VoiceSnapshot, to next: VoiceSnapshot) -> Bool {
    var lhs = previous
    var rhs = next
    lhs.updatedAt = .distantPast
    rhs.updatedAt = .distantPast
    lhs.captureDiagnostics?.updatedAt = .distantPast
    rhs.captureDiagnostics?.updatedAt = .distantPast
    return lhs != rhs
  }

  private func currentSnapshot(at now: Date) -> VoiceSnapshot {
    var next = snapshot
    next.updatedAt = now
    next.backgroundReady = activeBackgroundAudio || backgroundVoiceReady
    next.backgroundRecovering = keyboardAudio.hasActivationIntent && keepAlive.isRecovering
    next.inForeground = inForeground
    next.captureDiagnostics = voiceCaptureDiagnostics
    next.canStart =
      coreReady && speechPrepared && active == nil && deferredKeyboardCommand == nil && core?.hasPendingControls == false
      && !preparing && !restarting && next.capabilities?.isValid == true
      && (inForeground || backgroundVoiceReady)
    return next
  }

  private func persistSnapshot(_ value: VoiceSnapshot, at now: Date) {
    var persisted = value
    persisted.updatedAt = now
    lastPublish = now
    lastPublishedSnapshot = persisted
    do { try mailbox?.set(persisted, for: SharedContract.snapshotKey) } catch {
      errorMessage = error.localizedDescription
    }
    SharedContainer.post(SharedContainer.stateNotification)
  }

  private func publishPingHeartbeatIfNeeded() {
    let now = Date()
    let next = currentSnapshot(at: now)
    let derivedChanged = Self.snapshotRuntimeStateChanged(from: snapshot, to: next)
    let persistedChanged = lastPublishedSnapshot.map {
      Self.snapshotRuntimeStateChanged(from: $0, to: next)
    } ?? true
    if derivedChanged || persistedChanged {
      if derivedChanged { snapshot = next }
      persistSnapshot(next, at: now)
      return
    }
    // Runtime state did not change: do not mutate `@Published var snapshot`
    // (avoids invalidating RootView + all 5 SwiftUI tabs). Refresh the mailbox
    // liveness timestamp only when the previous publish is aging toward stale.
    guard now.timeIntervalSince(lastPublish) >= 1.5 else { return }
    persistSnapshot(next, at: now)
  }

  private func publish(force: Bool = false) {
    let now = Date()
    guard force || now.timeIntervalSince(lastPublish) >= 0.1 else { return }
    let next = currentSnapshot(at: now)
    if Self.snapshotRuntimeStateChanged(from: snapshot, to: next) {
      snapshot = next
    }
    persistSnapshot(next, at: now)
  }
}

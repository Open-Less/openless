import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

extension Notification.Name {
  static let openlessCoreConfigurationChanged = Notification.Name("app.openless.ios.coreConfigurationChanged")
}

/// Thin MainActor bootstrap & UI coordination facade.
/// Owns one `CoreBridge` and one `ApplicationServices` instance at a time;
/// all cross-process voice commands, PiP keep-alive, audio capture, provider capability
/// publication, and staged PCM processing are owned exclusively by `ApplicationServices`.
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
      syncKeepAlivePreference()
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
  let interfacePreferences = InterfacePreferences()
  private(set) var services: ApplicationServices?

  var currentProviderType: String? {
    let config = services?.providers.configuration ?? developer.configuration
    guard let config else { return "ios-sensevoice" }
    return config.isOmni ? "omni" : (config.activeASR?.providerType ?? "ios-sensevoice")
  }

  var asrTitle: String {
    let config = services?.providers.configuration ?? developer.configuration
    guard let config else { return coreReady ? "SenseVoice Small · 本机识别" : "正在读取提供商" }
    if config.isOmni {
      let model = config.activeOmni?.model.trimmingCharacters(in: .whitespacesAndNewlines) ?? ""
      return model.isEmpty ? "全模态 · \(config.active.omni)" : "全模态 · \(model)"
    }
    guard let asr = config.activeASR else { return "SenseVoice Small · 本机识别" }
    let model = asr.model.trimmingCharacters(in: .whitespacesAndNewlines)
    return model.isEmpty ? asr.title : "\(asr.title) · \(model)"
  }

  var styleLibraryCore: CoreBridge? { coreReady && !restarting ? core : nil }
  var styleLibraryActivityBusy: Bool { voicePhase.isBusy || preparing || restarting }
  var isBackgroundAudioSessionActive: Bool { services?.isBackgroundAudioSessionActive ?? false }
  var isPiPSupported: Bool { services?.isPiPSupported ?? false }
  var pipLastError: String? { services?.pipLastError }
  var keyboardExtensionStatus: KeyboardExtensionStatus? {
    try? mailbox?.value(KeyboardExtensionStatus.self, for: KeyboardExtensionStatus.mailboxKey)
  }

  private var core: CoreBridge?
  private var mailbox: Mailbox?
  private var settingsObserver: MailboxObserver?
  private var developerObservation: AnyCancellable?
  private var serviceSubscriptions: Set<AnyCancellable> = []
  private var notificationTokens: [NSObjectProtocol] = []
  private var startTask: Task<Void, Never>?
  private var syncRestoreRefreshTask: Task<Void, Never>?
  private var speechPreparationRevision = UUID()
  private var suppressPreferencesSync = false
  private var pendingColdStartURL: URL?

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
      self.syncKeepAlivePreference()
    }

    notificationTokens.append(
      NotificationCenter.default.addObserver(
        forName: .openlessCoreSyncRestoreCommitted,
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

  // MARK: - PiP & Lifecycle Forwarding

  private func syncKeepAlivePreference() {
    guard let services else { return }
    if services.pipActive {
      services.armKeepAlive(defaultHidden: preferences.pipDefaultHidden)
    }
    pipActive = services.pipActive
    pipStatusTitle = services.pipStatusTitle
  }

  func activatePiPKeepAlive() {
    guard let services else { return }
    services.activatePiPKeepAlive(defaultHidden: preferences.pipDefaultHidden)
    pipActive = services.pipActive
    pipStatusTitle = services.pipStatusTitle
  }

  func handleScenePhaseChanged(_ phase: ScenePhase) {
    switch phase {
    case .active:
      interfacePreferences.reload()
      services?.handleScenePhaseChanged(isForeground: true)
      refreshHistory()
    case .background:
      services?.handleScenePhaseChanged(isForeground: false)
    case .inactive:
      break
    @unknown default:
      break
    }
  }

  func handleVoiceDeepLink(_ url: URL) -> Bool {
    guard VoiceStartDeepLink.parse(url) != nil else { return false }
    if coreReady, !restarting, let services {
      return services.handleVoiceDeepLink(url)
    }
    pendingColdStartURL = url
    return true
  }

  // MARK: - Core & ApplicationServices Bootstrap

  private func loadCore() async {
    do {
      let directory = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      ).appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)

      let openedCore = try await CoreBridge.open(directory: directory, developerMode: developerMode)
      core = openedCore

      if let mailbox {
        let facade = try ApplicationServices(core: openedCore, mailbox: mailbox)
        bindServices(facade)
        services = facade
      }

      openedCore.onConfigurationMutation = { [weak self] in
        guard let self else { return }
        self.invalidateSpeechPreparation()
        NotificationCenter.default.post(name: .openlessCoreConfigurationChanged, object: nil)
        Task { @MainActor [weak self] in
          guard let self, self.coreReady, !self.restarting else { return }
          try? await self.services?.providers.reconcileRuntime()
          try? await self.services?.content.refreshKeyboardVocabulary()
          await self.developer.refresh(afterMutation: true)
        }
      }

      library.connect(openedCore)
      developer.connect(openedCore)
      developer.onConfigurationChange = { [weak self] affectsSpeech in
        guard let self else { return }
        if affectsSpeech { self.invalidateSpeechPreparation() }
        NotificationCenter.default.post(name: .openlessCoreConfigurationChanged, object: nil)
        Task { @MainActor [weak self] in
          try? await self?.services?.providers.reconcileRuntime()
        }
        self.refreshHistory()
      }

      await developer.refresh()
      if let services {
        await services.activate()
        keyboardVoiceCapabilities = services.providers.capabilities
        pipActive = services.pipActive
        pipStatusTitle = services.pipStatusTitle
      }

      coreReady = true
      refreshHistory()

      if let pendingURL = pendingColdStartURL, let services {
        pendingColdStartURL = nil
        _ = services.handleVoiceDeepLink(pendingURL)
      }
    } catch {
      errorMessage = error.localizedDescription
    }
  }

  private func bindServices(_ facade: ApplicationServices) {
    serviceSubscriptions.removeAll()
    facade.onPiPStateChanged = { [weak self, weak facade] in
      guard let self, let facade, self.services === facade else { return }
      self.pipActive = facade.pipActive
      self.pipStatusTitle = facade.pipStatusTitle
    }
    facade.onVoiceCompleted = { [weak self, weak facade] in
      guard let self, let facade, self.services === facade else { return }
      self.refreshHistory()
    }
    facade.voice.$snapshot
      .sink { [weak self, weak facade] snapshot in
        guard let self, let facade, self.services === facade else { return }
        self.voicePhase = snapshot.phase
        self.pipActive = facade.pipActive
        self.pipStatusTitle = facade.pipStatusTitle
        if let message = snapshot.errorMessage, snapshot.phase == .error {
          self.errorMessage = message
        }
        self.pending = (try? self.mailbox?.pendingInsertions()) ?? self.pending
      }
      .store(in: &serviceSubscriptions)
    facade.providers.$capabilities
      .sink { [weak self, weak facade] caps in
        guard let self, let facade, self.services === facade else { return }
        self.keyboardVoiceCapabilities = caps
      }
      .store(in: &serviceSubscriptions)
    facade.providers.$configuration
      .sink { [weak self, weak facade] _ in
        guard let self, let facade, self.services === facade else { return }
        self.objectWillChange.send()
      }
      .store(in: &serviceSubscriptions)
  }

  private func teardownRuntime() async {
    startTask?.cancel()
    speechPreparationRevision = UUID()
    syncRestoreRefreshTask?.cancel()
    syncRestoreRefreshTask = nil
    serviceSubscriptions.removeAll()

    if let services {
      await services.shutdown()
      self.services = nil
    }
    if let core {
      await core.close()
      self.core = nil
    }

    developer.connect(nil)
    library.connect(nil)
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false
    speechPrepared = false
    errorMessage = nil
    voicePhase = .inactive
    pipActive = false
    pipStatusTitle = "未开启"
    keyboardVoiceCapabilities = nil
  }

  // MARK: - Speech Preparation, Sync & Maintenance

  func prepareSpeech(allowDownload: Bool) async {
    guard !Task.isCancelled, !voicePhase.isBusy, !preparing, !restarting, let services else { return }
    let revision = speechPreparationRevision
    preparing = true
    needsDownload = false
    errorMessage = nil
    defer { preparing = false }
    do {
      guard let provider = currentProviderType else {
        throw DeveloperError.rejected("请先选择 ASR 提供商。")
      }
      let config = services.providers.configuration ?? developer.configuration
      if provider == "omni", config?.credentialsStatus.omniConfigured != true {
        throw DeveloperError.rejected("请先配置全模态提供商和模型。")
      }
      try await services.prepareSpeech(provider: provider, allowDownload: allowDownload)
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
    if let core {
      _ = try? await core.control(["action": "resetLocalSyncSecrets"])
    }
    await teardownRuntime()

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
      errorMessage = "请先结束录音、识别或提供商请求。"
      return
    }
    restarting = true
    defer { restarting = false }
    await teardownRuntime()
    developerMode = enabled
    UserDefaults.standard.set(enabled, forKey: "ol.ios.developerMode")
    await loadCore()
    runtimeID = UUID()
  }

  func refreshVocabularyBridge() {
    guard !voicePhase.isBusy, let services else { return }
    Task { @MainActor [weak self, weak services] in
      guard let services else { return }
      do { try await services.content.refreshKeyboardVocabulary() }
      catch { self?.errorMessage = "词典共享暂不可用，请刷新后重试。" }
    }
  }

  func refreshHistory() {
    guard coreReady, !restarting else { return }
    refreshVocabularyBridge()
    Task { @MainActor [weak self] in
      guard let self else { return }
      await self.library.refresh()
      if self.keyboardVoiceCapabilities == nil, !self.voicePhase.isBusy {
        try? await self.services?.providers.republishCapabilities()
      }
    }
    pending = (try? mailbox?.pendingInsertions()) ?? []
  }

  private func handleCoreSyncRestoreCommitted() {
    guard coreReady, !restarting else { return }
    invalidateSpeechPreparation()
    pending = (try? mailbox?.pendingInsertions()) ?? []
    syncRestoreRefreshTask?.cancel()
    syncRestoreRefreshTask = Task { @MainActor [weak self] in
      guard let self, self.coreReady, !self.restarting else { return }
      await self.developer.refresh()
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      await self.library.refresh()
      await self.library.reloadActiveVocabulary()
      guard !Task.isCancelled, self.coreReady, !self.restarting else { return }
      try? await self.services?.providers.reconcileRuntime()
      try? await self.services?.content.refreshKeyboardVocabulary()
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
      "strategy=\(preferences.voiceCaptureStrategy.rawValue)",
      "phase=\(voicePhase.rawValue)",
      "group=\(groupAvailable)",
      "coreReady=\(coreReady)",
      services?.diagnosticSummary ?? "services=nil",
    ].joined(separator: "\n")
  }
}

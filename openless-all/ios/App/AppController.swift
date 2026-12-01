import Combine
import Foundation
import OpenLessShared
import SwiftUI
import UIKit

@MainActor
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
    }
  }
  @Published var voicePhase: VoicePhase = .inactive
  @Published var keyboardVoiceCapabilities: KeyboardVoiceCapabilities?
  @Published var pending: [InsertionRequest] = []
  @Published var resultText = ""
  @Published var keyboardTestText = ""
  @Published var errorMessage: String?
  @Published var coreReady = false
  @Published var groupAvailable = false
  @Published var speechPrepared = false
  @Published var preparing = false
  @Published var needsDownload = false
  @Published var diagnostics = ""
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

  private var developerObservation: AnyCancellable?
  let interfacePreferences = InterfacePreferences()
  var styleLibraryCore: CoreBridge? { coreReady && !restarting ? core : nil }
  var styleLibraryActivityBusy: Bool { voicePhase.isBusy || preparing || restarting }
  private var core: CoreBridge?
  private var mailbox: Mailbox?
  private var settingsObserver: MailboxObserver?
  private let speech = NativeSpeechService()
  private var notificationTokens: [NSObjectProtocol] = []
  private var startTask: Task<Void, Never>?
  private var capabilityTask: Task<Void, Never>?
  private var capabilityRevision = UUID()
  private var speechPreparationRevision = UUID()
  private var syncRestoreRefreshTask: Task<Void, Never>?

  init() {
    developerObservation = developer.objectWillChange.sink { [weak self] _ in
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
    settingsObserver = MailboxObserver(name: SharedContainer.stateNotification) { [weak self] in
      guard let self,
        let saved = try? self.mailbox?.value(
          KeyboardPreferences.self, for: SharedContract.preferencesKey),
        saved.version == 1, saved != self.preferences
      else { return }
      self.preferences = saved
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
      let directory = try FileManager.default.url(
        for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
      ).appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      core = try await CoreBridge.open(directory: directory, developerMode: developerMode)
      core?.onConfigurationMutation = { [weak self] in
        self?.invalidateKeyboardCapabilities()
        self?.vocabularyBridge?.clearPublishedState()
        SharedContainer.post(SharedContainer.stateNotification)
        self?.refreshVocabularyBridge()
      }
      // TODO: voice capture rewrite — wire new voice recording activation and event handling here.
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
      await refreshKeyboardCapabilities()
      refreshHistory()
    } catch {
      errorMessage = error.localizedDescription
    }
  }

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
    guard !voicePhase.isBusy, !preparing, !restarting, !developer.busy, !library.busy else {
      DialogAPI.shared.showTransientNotice("请先结束当前录音或任务后再试。", isError: true)
      return
    }
    restarting = true
    defer { restarting = false }
    startTask?.cancel()
    speechPreparationRevision = UUID()
    capabilityTask?.cancel()
    syncRestoreRefreshTask?.cancel(); syncRestoreRefreshTask = nil
    capabilityRevision = UUID()
    await speech.release()
    if let core { await core.close() }
    core = nil
    developer.connect(nil)
    library.connect(nil)
    vocabularyBridge?.clearPublishedState(); vocabularyBridge = nil
    SharedContainer.post(SharedContainer.stateNotification)
    coreReady = false; speechPrepared = false; errorMessage = nil
    keyboardVoiceCapabilities = nil

    if let appSupport = try? FileManager.default.url(
      for: .applicationSupportDirectory, in: .userDomainMask, appropriateFor: nil, create: true
    ) {
      let dataDir = appSupport.appendingPathComponent(developerMode ? "CoreDeveloper" : "Core", isDirectory: true)
      let syncDir = dataDir.appendingPathComponent("encrypted-sync", isDirectory: true)
      try? FileManager.default.removeItem(at: syncDir)
    }

    await loadCore()
    runtimeID = UUID()
    DialogAPI.shared.showTransientNotice("已重置本机同步状态，本机数据已保留。")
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

  func refreshVocabularyBridge() {
    guard !voicePhase.isBusy, let vocabularyBridge, !vocabularyBridge.isBusy else { return }
    Task {
      do { try await vocabularyBridge.refresh() }
      catch { errorMessage = "词典共享暂不可用，请刷新后重试。" }
      SharedContainer.post(SharedContainer.stateNotification)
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
      if self.library.vocabularyLoaded {
        await self.library.loadVocabulary()
      }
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
    // TODO: voice capture rewrite — populate diagnostics from the new capture implementation.
    diagnostics = ""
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
      keyboardVoiceCapabilities = value.project(styles: library, revision: revision)
    } catch is CancellationError {} catch {
      if self.core === core, revision == capabilityRevision { keyboardVoiceCapabilities = nil }
    }
  }
}

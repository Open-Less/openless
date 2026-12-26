import Combine
import Foundation
import OpenLessShared
import os

/// High-frequency live dictation telemetry isolated from `VoiceSessionUseCase` so
/// 30Hz audio meters, timers, and streaming partials only invalidate live dictation views
/// (such as `KeyboardTrialView`) instead of re-evaluating Settings or Keyboard Preview screens.
@MainActor
final class VoiceLiveTelemetry: ObservableObject {
  @Published var liveLevel: Float = 0
  @Published var elapsedSeconds: TimeInterval = 0
  @Published var partialText: String = ""
}

/// Owns live dictation, keyboard commands, and host callbacks for one voice session at a time.
@MainActor
final class VoiceSessionUseCase: ObservableObject {
  nonisolated struct DictationOutcome: Equatable, Sendable {
    let rawText: String
    let finalText: String
    let polishApplied: Bool
    let polishFailed: Bool
    let historyId: String?
    let providerFailure: String?

    init(
      rawText: String,
      finalText: String,
      polishApplied: Bool,
      polishFailed: Bool,
      historyId: String?,
      providerFailure: String? = nil
    ) {
      self.rawText = rawText
      self.finalText = finalText
      self.polishApplied = polishApplied
      self.polishFailed = polishFailed
      self.historyId = historyId
      self.providerFailure = providerFailure
    }

    var bestText: String {
      polishFailed || finalText.isEmpty ? rawText : finalText
    }
  }

  nonisolated struct SupportedSpeechLocale: Identifiable, Equatable, Hashable, Sendable {
    let code: String
    let title: String
    var id: String { code }

    var locale: Locale {
      code == "auto" ? Locale(identifier: "auto") : Locale(identifier: code)
    }

    static let catalog: [SupportedSpeechLocale] = [
      .init(code: "auto", title: "中英混合自动识别"),
      .init(code: "zh-Hans", title: "简体中文"),
      .init(code: "zh-Hant", title: "繁体中文"),
      .init(code: "en-US", title: "英语"),
      .init(code: "ja-JP", title: "日语"),
      .init(code: "ko-KR", title: "韩语"),
    ]
  }

  // MARK: - Observable State

  let liveTelemetry = VoiceLiveTelemetry()

  @Published private(set) var phase: VoicePhase = .idle
  @Published private(set) var activeSessionID: UUID?
  @Published private(set) var lastOutcome: DictationOutcome?
  @Published private(set) var errorMessage: String?
  @Published private var recovery: StagedAudioRecovery
  var recoverableStagedAudios: [StagedAudioClip] { recovery.pending }

  private(set) var liveLevel: Float {
    get { liveTelemetry.liveLevel }
    set { liveTelemetry.liveLevel = newValue }
  }

  private(set) var elapsedSeconds: TimeInterval {
    get { liveTelemetry.elapsedSeconds }
    set { liveTelemetry.elapsedSeconds = newValue }
  }

  private(set) var partialText: String {
    get { liveTelemetry.partialText }
    set { liveTelemetry.partialText = newValue }
  }

  @Published private(set) var localEngineAvailability: SpeechEngineAvailabilityState = .ready
  @Published private(set) var isPreparingEngine = false
  @Published private(set) var appleSpeechDownloadProgress: Double?
  @Published private(set) var senseVoiceModelStatus: SenseVoiceModelInstallStatus = .notInstalled(expectedBytes: 239_913_642)
  @Published private(set) var senseVoiceDownloadETA: String?
  @Published var preferences: KeyboardPreferences

  var onHistoryUpdated: (@MainActor () async -> Void)?

  private var isProcessingCommandQueue = false

  private let core: any CoreControlPort
  private let mailbox: any VoiceMailboxPort
  private let liveness: any HostLivenessPort
  private let audio: any AudioRuntimePort
  private let speech: any NativeSpeechPort
  private let permissions: (any PermissionPort)?

  private var activeIntent: KeyboardVoiceIntent?
  private var activeSessionFromKeyboard = false
  private var isForeground = true
  private var isInBackground = false
  private var lastStatusPublishAt = Date.distantPast
  private static let captureLog = Logger(subsystem: "app.openless.ios", category: "voice-startup")
  private var capturePCM: AsyncStream<Data>.Continuation?
  private var bufferedPCM: AsyncStream<Data>?
  private var pcmForwardingTask: Task<Void, Never>?
  private var captureDrainTask: Task<Void, Never>?
  private var coreStartTask: Task<Void, Error>?
  private var coreCleanupTask: Task<Void, Never>?
  private var captureOwnerID: UUID?
  private var cancellingSessionID: UUID?
  private(set) var activeAuxiliarySessionID: UUID?
  private var stopAfterPreparation = false
  private var cancelledNativeTranscribeSessions = BoundedKeyRing<UUID>(capacity: 64)
  private var explicitlyCancelledSessions = BoundedKeyRing<UUID>(capacity: 64)
  private var activeProcessingSessionID: UUID?
  private var activeProcessingTask: Task<Void, Never>?
  private var activeProcessingBackgroundRelease: (@MainActor () -> Void)?
  private var phaseTask: Task<Void, Never>?
  private let background: (any BackgroundProcessingPort)?
  private let presentAsset: @MainActor (LocalSpeechEngineKind, SpeechAssetActivity) -> Void
  private var isDeletingSenseVoiceModel = false
  private var pendingSpeechRelease = false
  private var prewarmRequest: Task<Void, Never>?
  private var isClosed = false
  private var closeTask: Task<Void, Never>?

  init(
    core: any CoreControlPort,
    mailbox: any VoiceMailboxPort,
    liveness: any HostLivenessPort,
    audio: any AudioRuntimePort,
    speech: any NativeSpeechPort,
    stagedAudio: any StagedAudioPort,
    permissions: (any PermissionPort)? = nil,
    background: (any BackgroundProcessingPort)? = nil,
    presentAsset: @escaping @MainActor (LocalSpeechEngineKind, SpeechAssetActivity) -> Void = { _, _ in }
  ) {
    self.background = background
    self.presentAsset = presentAsset
    self.core = core
    self.mailbox = mailbox
    self.liveness = liveness
    self.audio = audio
    self.speech = speech
    self.recovery = StagedAudioRecovery(storage: stagedAudio)
    self.permissions = permissions
    let loaded = (try? mailbox.loadPreferences()) ?? KeyboardPreferences()
    self.preferences = loaded
    self.speech.setChineseScriptPreference(loaded.chineseScriptPreference)
    self.audio.setNoiseReductionEnabled(loaded.noiseReductionEnabled)
  }

  // MARK: - Preferences, Local Engine & Dynamic Locale

  var selectedSpeechLocale: SupportedSpeechLocale {
    SupportedSpeechLocale.catalog.first { $0.code == preferences.preferredSpeechLocale }
      ?? SupportedSpeechLocale.catalog[0]
  }

  var isPiPActive: Bool { audio.isPiPActive }
  var isPiPSupported: Bool { audio.isPiPSupported }
  var pipStatusTitle: String { audio.pipStatusTitle }

  func reloadPreferences() {
    guard let latest = try? mailbox.loadPreferences() else { return }
    applyPreferences(latest)
  }

  func updatePreferences(_ mutation: (inout KeyboardPreferences) -> Void) {
    // Merge from Mailbox first so keyboard-side mutations (e.g. 中/En toggle) are never clobbered.
    let latestFromMailbox = (try? mailbox.loadPreferences()) ?? preferences
    var next = latestFromMailbox
    mutation(&next)
    if next != latestFromMailbox { try? mailbox.savePreferences(next) }
    applyPreferences(next)
  }

  private func applyPreferences(_ next: KeyboardPreferences) {
    guard next != preferences else { return }
    let engineChanged = next.preferredLocalEngine != preferences.preferredLocalEngine
    let localeChanged = next.preferredSpeechLocale != preferences.preferredSpeechLocale
    let scriptChanged = next.chineseScriptPreference != preferences.chineseScriptPreference
    let noiseChanged = next.noiseReductionEnabled != preferences.noiseReductionEnabled
    let autoKeepAliveChanged = next.pipAutoKeepAlive != preferences.pipAutoKeepAlive
    let captureChanged = next.captureStrategy != preferences.captureStrategy
    preferences = next
    if scriptChanged {
      speech.setChineseScriptPreference(next.chineseScriptPreference)
    }
    if noiseChanged {
      audio.setNoiseReductionEnabled(next.noiseReductionEnabled)
    }
    if autoKeepAliveChanged {
      if next.pipAutoKeepAlive { activatePiPKeepAlive() } else { deactivatePiPKeepAlive() }
    } else if captureChanged && next.pipAutoKeepAlive && !audio.isPiPActive {
      activatePiPKeepAlive()
    }

    if engineChanged || localeChanged || scriptChanged {
      Task { await refreshEngineAvailability() }
    }
  }

  /// Keeps `preferences.preferredLocalEngine` synchronized with CoreHost's authoritative active ASR
  /// channel protocol (for example after switching in Developer Settings or after E2EE cloud sync).
  func syncLocalEngineFromCore(_ config: DeveloperConfiguration) {
    guard let localKind = config.activeLocalSpeechEngine else {
      return
    }
    if preferences.preferredLocalEngine != localKind {
      updatePreferences { $0.preferredLocalEngine = localKind }
    }
  }

  func selectLocalEngine(_ engine: LocalSpeechEngineKind) async {
    updatePreferences { $0.preferredLocalEngine = engine }
    if engine != .senseVoice {
      cancelSenseVoicePrewarm()
    }
    if let permissions {
      _ = await permissions.setSpeechRecognitionRequired(
        SpeechRecognitionPolicy.requiresAppleSpeechPermission(for: engine)
      )
    }
    await speech.invalidatePreparation()
    await refreshEngineAvailability()
  }

  func selectSpeechLocale(_ code: String) async {
    updatePreferences { $0.preferredSpeechLocale = code }
    await refreshEngineAvailability()
  }

  func selectChineseScriptPreference(_ preference: ChineseScriptPreference) async {
    updatePreferences { $0.chineseScriptPreference = preference }
    do {
      _ = try await core.send(action: "updatePreferences", payload: [
        "chineseScriptPreference": preference.rawValue,
      ])
    } catch {
      errorMessage = error.localizedDescription
    }
    await refreshEngineAvailability()
  }

  /// Tuned 48 kHz RNNoise + dereverb + vocal presence EQ + speech AGC profile pushed to CoreHost
  /// whenever noise reduction is active on iOS.
  private static let enhancedCoreAudioDspPayload: [String: Any] = [
    "aecMode": "off",
    "noiseReduction": "rnnoise",
    "noiseStrength": 92,
    "gainDb": 0,
    "agcEnabled": true,
    "agcTarget": 62,
    "agcAttack": 40,
    "agcDecay": 55,
    "vadEnabled": false,
    "vadThresholdDb": -50,
    "dereverbLevel": 22,
    "equalizerEnabled": true,
    "equalizerPreampDb": 0,
    "equalizerBandsDb": [-6, -3, 0, 1, 2, 3, 2, 1, 0, -2],
  ]

  func setNoiseReductionEnabled(_ enabled: Bool) async {
    updatePreferences { $0.noiseReductionEnabled = enabled }
    audio.setNoiseReductionEnabled(enabled)
    var payload: [String: Any] = [
      "audioEnhancementEnabled": enabled,
    ]
    if enabled {
      payload["audioDsp"] = Self.enhancedCoreAudioDspPayload
    }
    _ = try? await core.send(action: "updatePreferences", payload: payload)
  }

  func syncNoiseReductionFromCore() async {
    speech.setChineseScriptPreference(preferences.chineseScriptPreference)
    audio.setNoiseReductionEnabled(preferences.noiseReductionEnabled)

    guard let data = try? await core.send(action: "getPreferences", payload: [:]),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any]
    else {
      return
    }

    var patch: [String: Any] = [:]

    // Keep CoreHost's `chineseScriptPreference` aligned with iOS's user choice (`simplified` by default;
    // Preferences are excluded from mobile E2EE sync, so never silently revert iOS's local choice back
    // to a stale CoreHost value).
    let coreScript = (object["chineseScriptPreference"] as? String)?.lowercased() ?? "auto"
    if coreScript != preferences.chineseScriptPreference.rawValue {
      patch["chineseScriptPreference"] = preferences.chineseScriptPreference.rawValue
    }

    // Ensure CoreHost activates our tuned RNNoise + vocal EQ + AGC chain whenever iOS noise reduction is enabled
    // (don't let CoreHost's legacy default `false` silently turn off iOS noise reduction!).
    let coreEnhanced = object["audioEnhancementEnabled"] as? Bool ?? false
    let coreDsp = object["audioDsp"] as? [String: Any]
    let currentStrength = coreDsp?["noiseStrength"] as? Int ?? 0
    let currentAgcTarget = coreDsp?["agcTarget"] as? Int ?? 0
    if preferences.noiseReductionEnabled {
      if !coreEnhanced || currentStrength < 90 || currentAgcTarget < 55 {
        patch["audioEnhancementEnabled"] = true
        patch["audioDsp"] = Self.enhancedCoreAudioDspPayload
      }
    } else if coreEnhanced {
      patch["audioEnhancementEnabled"] = false
    }

    if !patch.isEmpty {
      _ = try? await core.send(action: "updatePreferences", payload: patch)
    }
  }

  func refreshEngineAvailability() async {
    let locale = selectedSpeechLocale.locale
    localEngineAvailability = await speech.availability(for: preferences.preferredLocalEngine, locale: locale)
    if !senseVoiceModelStatus.isDownloading {
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
    }
  }

  /// Downloads the standalone SenseVoice offline model (~229 MiB) with live progress, ETA,
  /// and a root-level persistent progress notification card that stays visible across all tabs.
  @discardableResult
  func downloadSenseVoiceModel() async -> Bool {
    guard !isClosed, !isPreparingEngine, !isDeletingSenseVoiceModel,
          !senseVoiceModelStatus.isDownloading else { return false }
    let initialExpected: Int64
    if case .notInstalled(let bytes) = senseVoiceModelStatus {
      initialExpected = bytes
    } else {
      initialExpected = 239_913_642
    }
    errorMessage = nil
    senseVoiceDownloadETA = "正在估算…"
    senseVoiceModelStatus = .downloading(bytesDownloaded: 0, totalBytes: initialExpected)

    let startedAt = ProcessInfo.processInfo.systemUptime
    presentAsset(.senseVoice, .progress(
      detail: "0 / \(Self.formatMB(initialExpected)) · 正在估算…",
      fraction: 0,
      cancel: { [weak self] in
        Task { @MainActor [weak self] in await self?.cancelSenseVoiceDownload() }
      }
    ))

    do {
      try await speech.downloadSenseVoiceModel { [weak self] downloaded, total in
        guard let self else { return }
        self.senseVoiceModelStatus = .downloading(bytesDownloaded: downloaded, totalBytes: total)
        let elapsed = ProcessInfo.processInfo.systemUptime - startedAt
        let eta: String
        if elapsed >= 1.0 && downloaded > 65_536 && total > downloaded {
          let bytesPerSec = Double(downloaded) / elapsed
          let remainingSec = max(1, Int((Double(total - downloaded) / max(1, bytesPerSec)).rounded()))
          eta = Self.formatETA(seconds: remainingSec)
        } else {
          eta = "正在估算…"
        }
        self.senseVoiceDownloadETA = eta
        let pct = Int((Double(downloaded) / Double(max(1, total)) * 100).rounded())
        self.presentAsset(.senseVoice, .progress(
          detail: "\(pct)% · \(Self.formatMB(downloaded)) / \(Self.formatMB(total)) · \(eta)",
          fraction: Double(downloaded) / Double(max(1, total))
        ))
      }
      senseVoiceDownloadETA = nil
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
      await refreshEngineAvailability()
      if senseVoiceModelStatus.isInstalled {
        presentAsset(.senseVoice, .completed(detail: "已下载 \(Self.formatMB(initialExpected))，可随时切换使用"))
      }
      return senseVoiceModelStatus.isInstalled
    } catch is CancellationError {
      senseVoiceDownloadETA = nil
      presentAsset(.senseVoice, .dismissed)
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
      await refreshEngineAvailability()
      return false
    } catch {
      senseVoiceDownloadETA = nil
      let nsErr = error as NSError
      let isCancelMessage = error.localizedDescription.contains("已取消") || nsErr.code == NSURLErrorCancelled
      if isCancelMessage {
        presentAsset(.senseVoice, .dismissed)
      } else {
        errorMessage = error.localizedDescription
        presentAsset(.senseVoice, .failed(reason: error.localizedDescription))
      }
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
      await refreshEngineAvailability()
      return false
    }
  }

  private static func formatMB(_ bytes: Int64) -> String {
    let mb = Double(max(0, bytes)) / 1_048_576.0
    return mb >= 10 ? "\(Int(mb.rounded())) MB" : String(format: "%.1f MB", mb)
  }

  private static func formatETA(seconds: Int) -> String {
    if seconds < 60 {
      return "约剩 \(seconds) 秒"
    }
    let mins = seconds / 60
    let secs = seconds % 60
    return secs == 0 ? "约剩 \(mins) 分钟" : "约剩 \(mins) 分 \(secs) 秒"
  }

  func cancelSenseVoiceDownload() async {
    await speech.cancelSenseVoiceDownload()
    senseVoiceDownloadETA = nil
    presentAsset(.senseVoice, .dismissed)
    senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
    await refreshEngineAvailability()
  }

  // The speech service owns the model, including installation checks,
  // coalescing and teardown. This task only represents the host request.
  func scheduleSenseVoicePrewarmIfNeeded() {
    guard !isClosed, !isInBackground, !pendingSpeechRelease,
          !isDeletingSenseVoiceModel, !senseVoiceModelStatus.isDownloading,
          !isPreparingEngine, preferences.preferredLocalEngine == .senseVoice else { return }
    prewarmRequest?.cancel()
    prewarmRequest = Task { @MainActor [weak self] in
      guard let self, !Task.isCancelled else { return }
      await self.speech.prewarmSenseVoiceIfInstalled()
    }
  }

  func cancelSenseVoicePrewarm() {
    prewarmRequest?.cancel()
    prewarmRequest = nil
    speech.cancelSenseVoicePrewarm()
  }

  func deleteSenseVoiceModel() async throws {
    guard !isClosed,
          !phase.isBusy,
          activeAuxiliarySessionID == nil,
          !isPreparingEngine,
          !senseVoiceModelStatus.isDownloading,
          !isDeletingSenseVoiceModel
    else {
      throw ApplicationFailure.busy
    }
    errorMessage = nil
    isDeletingSenseVoiceModel = true
    defer { isDeletingSenseVoiceModel = false }
    cancelSenseVoicePrewarm()
    try await speech.deleteSenseVoiceModel()
    senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
    await refreshEngineAvailability()
  }

  func prepareSelectedEngine(allowDownload: Bool) async {
    guard !isClosed, !isPreparingEngine, !isDeletingSenseVoiceModel else { return }
    if preferences.preferredLocalEngine == .senseVoice && senseVoiceModelStatus.isDownloading { return }
    if preferences.preferredLocalEngine == .senseVoice && allowDownload && !senseVoiceModelStatus.isInstalled {
      _ = await downloadSenseVoiceModel()
      return
    }
    isPreparingEngine = true
    appleSpeechDownloadProgress = allowDownload ? 0 : nil
    errorMessage = nil
    let startedAt = ProcessInfo.processInfo.systemUptime
    if allowDownload {
      presentAsset(.appleSpeechAnalyzer, .progress(detail: "正在估算…", fraction: 0))
    }
    defer {
      isPreparingEngine = false
      appleSpeechDownloadProgress = nil
    }

    do {
      try await speech.prepareEngine(
        preferences.preferredLocalEngine,
        locale: selectedSpeechLocale.locale,
        allowDownload: allowDownload,
        onProgress: { [weak self] progress in
          guard let self else { return }
          self.appleSpeechDownloadProgress = progress
          guard allowDownload else { return }
          let pct = Int((min(1, max(0, progress)) * 100).rounded())
          let elapsed = ProcessInfo.processInfo.systemUptime - startedAt
          let eta: String
          if elapsed >= 1.0 && progress > 0.02 && progress < 0.99 {
            let rem = max(1, Int((elapsed * (1.0 - progress) / progress).rounded()))
            eta = Self.formatETA(seconds: rem)
          } else {
            eta = "正在估算…"
          }
          self.presentAsset(.appleSpeechAnalyzer, .progress(detail: "\(pct)% · \(eta)", fraction: progress))
        }
      )
      if allowDownload {
        presentAsset(.appleSpeechAnalyzer, .completed(detail: "可直接开始离线语音识别"))
      }
      await refreshEngineAvailability()
    } catch is CancellationError {
      if allowDownload {
        presentAsset(.appleSpeechAnalyzer, .dismissed)
      }
      await refreshEngineAvailability()
    } catch {
      if allowDownload {
        presentAsset(.appleSpeechAnalyzer, .failed(reason: error.localizedDescription))
      }
      errorMessage = error.localizedDescription
      await refreshEngineAvailability()
    }
  }

  // MARK: - PiP & Host Liveness Heartbeat (Event-Driven, Zero Idle Timer)

  func activatePiPKeepAlive() {
    guard audio.isPiPSupported else { return }
    audio.activatePiP()
    publishLiveness()
  }

  func deactivatePiPKeepAlive() {
    audio.deactivatePiP()
    publishLiveness()
  }

  func handleSceneActiveChanged(isForeground: Bool, isBackground: Bool = false) {
    self.isForeground = isForeground
    if isForeground {
      isInBackground = false
      speech.setBackgroundSuspended(false)
      pruneRecoverableStagedAudios()
    } else if isBackground {
      isInBackground = true
      cancelSenseVoicePrewarm()
      speech.setBackgroundSuspended(true)
    }
    if preferences.pipAutoKeepAlive && audio.isPiPSupported && !audio.isPiPActive {
      audio.activatePiP()
    }
    publishLiveness()
  }

  func handlePiPStateChanged() {
    objectWillChange.send()
    publishLiveness()
  }

  func handleMemoryWarning() async {
    guard !isClosed else { return }
    cancelSenseVoicePrewarm()
    if phase.isBusy || activeAuxiliarySessionID != nil {
      pendingSpeechRelease = true
    } else {
      pendingSpeechRelease = false
      await speech.handleMemoryWarning()
    }
  }

  private func flushPendingSpeechReleaseIfNeeded() async {
    guard !isClosed, pendingSpeechRelease, !phase.isBusy, activeAuxiliarySessionID == nil else { return }
    pendingSpeechRelease = false
    await speech.handleMemoryWarning()
  }

  @discardableResult
  func close() -> Task<Void, Never> {
    if let closeTask { return closeTask }
    isClosed = true
    cancelSenseVoicePrewarm()
    let sessionID = activeSessionID
    let auxID = activeAuxiliarySessionID
    let pendingDrain = captureDrainTask
    captureDrainTask = nil
    let pendingCleanup = coreCleanupTask
    coreCleanupTask = nil
    let pendingProcessing = activeProcessingTask
    activeProcessingTask = nil
    activeProcessingSessionID = nil
    activeProcessingBackgroundRelease = nil
    activeSessionID = nil
    activeIntent = nil
    activeSessionFromKeyboard = false
    activeAuxiliarySessionID = nil
    cancellingSessionID = nil
    captureOwnerID = nil
    pendingSpeechRelease = false
    cancelPhaseTask()
    clearCapturePipeline()
    pendingProcessing?.cancel()
    pendingCleanup?.cancel()
    pendingDrain?.cancel()
    background?.endAll()
    liveLevel = 0
    elapsedSeconds = 0
    phase = .idle
    let speech = self.speech
    let cleanup = Task { @MainActor in
      if let sessionID {
        await speech.cancelSession(id: sessionID)
      }
      if let auxID, auxID != sessionID {
        await speech.cancelSession(id: auxID)
      }
      await speech.close()
    }
    closeTask = cleanup
    return cleanup
  }

  func publishLiveness() {
    liveness.publishHeartbeat(
      foreground: isForeground,
      pipActive: audio.isPiPActive,
      captureReady: audio.isAvailable && (isForeground || audio.isPiPActive),
      activeSessionID: activeSessionID
    )
  }

  // MARK: - Keyboard IPC Command Handling

  func processPendingIPCCommand() async {
    guard !isProcessingCommandQueue else { return }
    isProcessingCommandQueue = true
    defer { isProcessingCommandQueue = false }
    // Reserve each session in FIFO order, but keep the mailbox available
    // while hardware, recognition or polishing is still pending.
    while !isClosed, let command = try? mailbox.consumeCommand(id: nil) {
      _ = await admit(command)
    }
  }

  /// Drains completed zero-jump cold keyboard dictations from the App Group Mailbox and persists
  /// them into `CoreHost` SQLite history & activity stats using `builtin.raw` (zero cloud LLM cost).
  @discardableResult
  func ingestPendingColdVoiceRecords(refreshHistory: Bool = true) async -> Int {
    guard let records = try? mailbox.drainPendingColdVoiceRecords(), !records.isEmpty else {
      return 0
    }
    var ingested = 0
    for record in records {
      let raw = record.rawText.trimmingCharacters(in: .whitespacesAndNewlines)
      let final = record.finalText.trimmingCharacters(in: .whitespacesAndNewlines)
      let sourceText = raw.isEmpty ? final : raw
      guard !sourceText.isEmpty else { continue }
      let payload: [String: Any] = [
        "text": sourceText,
        "finalText": final.isEmpty ? sourceText : final,
        "mode": "dictation",
        "stylePackId": "builtin.raw",
        "recordHistory": true,
        "durationMs": record.durationMs,
        "skipCorrections": true,
        "asrProvider": LocalSpeechEngineKind.appleSpeechAnalyzer.providerID,
      ]
      if (try? await core.send(action: "polishText", payload: payload)) != nil {
        ingested += 1
      }
    }
    if ingested > 0 && refreshHistory {
      await onHistoryUpdated?()
    }
    return ingested
  }

  func publishIdleStatusIfNotBusy() {
    guard phase == .idle, activeSessionID == nil else { return }
    try? mailbox.publishHostStatus(VoiceHostStatus(sessionID: nil, phase: .idle))
  }

  func handleCaptureInterrupted(_ message: String) async {
    guard let sessionID = activeSessionID else { return }
    await terminateSession(id: sessionID, error: message)
  }

  func handleIPCCommand(_ command: VoiceIPCCommand) async {
    await admit(command)?.value
  }

  private func admit(_ command: VoiceIPCCommand) async -> Task<Void, Never>? {
    guard !isClosed, !command.isExpired(), command.sessionID == command.intent.sessionID else { return nil }
    switch command.action {
    case .startPiP:
      return await beginCapture(command.intent, fromKeyboard: true)
    case .stopPiP:
      guard activeSessionID == command.sessionID else { return nil }
      if isPreparing(command.sessionID) {
        stopAfterPreparation = true
        return nil
      }
      return startFinishingSession()
    case .cancel:
      try? mailbox.revokePendingInsertions(forSessionID: command.sessionID)
      if command.preserveStagedAudio == true {
        if activeSessionID == command.sessionID {
          await terminateSession(id: command.sessionID, error: "语音处理超时，请重试")
        }
        return nil
      }
      explicitlyCancelledSessions.insert(command.sessionID)
      cancelledNativeTranscribeSessions.insert(command.sessionID)
      discardRecoverableStagedAudio(sessionID: command.sessionID)
      if let filename = command.stagedAudioFilename,
         let url = recovery.resolve(filename)
      {
        recovery.removeIfUnreferenced(url)
      }
      if activeSessionID == command.sessionID {
        await terminateSession(id: command.sessionID, error: nil, explicitCancel: true)
      } else {
        let sessionLabel = command.sessionID.uuidString.lowercased()
        let core = self.core
        Task { @MainActor in
          _ = try? await core.send(action: "cancelDictation", payload: ["session": sessionLabel])
        }
      }
      return nil
    case .retryPolish:
      return await retryPolish(command)
    case .processStagedAudio:
      return await beginStagedAudio(command, fromKeyboard: true)
    }
  }

  // MARK: - Live PiP / In-App Dictation Session

  /// Only an explicit action in the foreground can start the system prompts.
  /// Finish both decisions before arming the recording watchdog or Core IPC.
  func startVoiceTrial() async {
    guard !isClosed, !phase.isBusy, let permissions else { return }
    do {
      let microphone = try await permissions.requestMicrophone()
      try Task.checkCancellation()
      try microphone.requireMicrophone()
      let speech = try await permissions.requestSpeechRecognitionIfRequired()
      try Task.checkCancellation()
      if case .required(let status) = speech { try status.requireSpeechRecognition() }
      guard !phase.isBusy else { return }
      await startSession(intent: KeyboardVoiceIntent(mode: .dictation))
    } catch is CancellationError {
      return
    } catch {
      errorMessage = error.localizedDescription
    }
  }

  func startSession(intent: KeyboardVoiceIntent) async {
    await beginCapture(intent, fromKeyboard: false)?.value
  }

  private func reserve(
    _ intent: KeyboardVoiceIntent,
    phase next: VoicePhase,
    fromKeyboard: Bool = false
  ) async -> Bool {
    guard !isClosed, !cancelledNativeTranscribeSessions.contains(intent.sessionID) else { return false }
    if phase.isBusy {
      // A newly admitted recording takes ownership even if a previous provider
      // is still processing. Late replies must still pass the session checks.
      guard activeSessionID != intent.sessionID,
            let previous = activeIntent, intent.createdAt >= previous.createdAt else { return false }
      if let previousID = activeSessionID {
        // Preemption cancels the prior Core work without deleting unarchived
        // staged audio; only confirmed archive or explicit cancel deletes it.
        await terminateSession(id: previousID, error: nil, explicitCancel: false)
      } else {
        await cancelSession()
      }
      guard !isClosed, !phase.isBusy, !cancelledNativeTranscribeSessions.contains(intent.sessionID) else { return false }
    }
    activeSessionID = intent.sessionID
    activeIntent = intent
    activeSessionFromKeyboard = fromKeyboard
    partialText = ""
    liveLevel = 0
    elapsedSeconds = 0
    errorMessage = nil
    stopAfterPreparation = false
    transition(to: next)
    return true
  }

  private func beginCapture(
    _ intent: KeyboardVoiceIntent,
    fromKeyboard: Bool = false
  ) async -> Task<Void, Never>? {
    guard await reserve(intent, phase: .preparing, fromKeyboard: fromKeyboard) else { return nil }
    scheduleCaptureWatchdog(id: intent.sessionID, phase: .preparing, seconds: 8)
    return Task { @MainActor in
      guard isPreparing(intent.sessionID) else { return }
      await startCapture(intent)
    }
  }

  private func startCapture(_ intent: KeyboardVoiceIntent) async {
    let startedAt = ContinuousClock.now
    // Preserve the earliest audio even if the recognition engine is slow to attach.
    let (packets, continuation) = AsyncStream<Data>.makeStream(bufferingPolicy: .bufferingOldest(8_192))
    bufferedPCM = packets
    capturePCM = continuation
    let sessionString = intent.sessionID.uuidString.lowercased()
    let payload = Self.dictationPayload(intent)

    let previousCleanup = coreCleanupTask
    let startCore = Task { @MainActor [weak self] in
      await previousCleanup?.value
      guard let self, self.activeSessionID == intent.sessionID,
            self.cancellingSessionID != intent.sessionID else { throw CancellationError() }
      _ = try await self.core.send(action: "startDictation", payload: payload)
      guard self.activeSessionID == intent.sessionID,
            self.cancellingSessionID != intent.sessionID else { throw CancellationError() }
      self.forwardCapturedPCM(sessionLabel: sessionString)
      Self.captureLog.info("Core ready for \(sessionString, privacy: .public) after \(String(describing: startedAt.duration(to: .now)), privacy: .public)")
    }
    coreStartTask = startCore
    do {
      try await startHardwareCapture(id: intent.sessionID, packets: continuation)
      guard isPreparing(intent.sessionID) else { return }
      transition(to: .recording)
      if stopAfterPreparation {
        await finishSession()
        return
      }
      Self.captureLog.info("Capture ready for \(sessionString, privacy: .public) after \(String(describing: startedAt.duration(to: .now)), privacy: .public)")
      scheduleCaptureWatchdog(id: intent.sessionID, phase: .recording, seconds: SharedContract.maxRecordingSeconds)
      Task { @MainActor [weak self] in
        do { try await startCore.value } catch {
          guard let self, self.activeSessionID == intent.sessionID, self.phase == .recording else { return }
          await self.terminateSession(id: intent.sessionID, error: error.localizedDescription)
        }
      }
    } catch {
      guard activeSessionID == intent.sessionID, phase != .processing else { return }
      await terminateSession(id: intent.sessionID, error: error.localizedDescription)
    }
  }

  private func isPreparing(_ id: UUID) -> Bool {
    activeSessionID == id && cancellingSessionID != id && phase == .preparing
  }

  private func scheduleCaptureWatchdog(id: UUID, phase: VoicePhase, seconds: Int) {
    phaseTask?.cancel()
    phaseTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.activeSessionID == id, self.phase == phase else { return }
      self.phaseTask = nil
      let message = phase == .preparing ? "录音启动超时，请重试。" : "录音已达到时长上限。"
      await self.terminateSession(id: id, error: message)
    }
  }

  func finishSession() async {
    await startFinishingSession()?.value
  }

  private func startFinishingSession() -> Task<Void, Never>? {
    guard phase == .recording, let sessionID = activeSessionID,
          cancellingSessionID != sessionID, let intent = activeIntent else { return nil }
    let endProcessing = background?.begin(onExpiration: { [weak self] in
      self?.handleBackgroundProcessingExpired(
        sessionID: sessionID,
        message: "后台处理时间已到，请重试"
      )
    })
    activeProcessingBackgroundRelease = endProcessing
    transition(to: .processing)
    let task = Task { @MainActor in
      defer {
        if activeProcessingSessionID == sessionID {
          activeProcessingSessionID = nil
          activeProcessingTask = nil
          activeProcessingBackgroundRelease = nil
        }
        endProcessing?()
      }
      await finishRecording(sessionID: sessionID, intent: intent)
    }
    activeProcessingSessionID = sessionID
    activeProcessingTask = task
    return task
  }

  private func finishRecording(sessionID: UUID, intent: KeyboardVoiceIntent) async {
    guard !Task.isCancelled, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
    let startCore = coreStartTask
    await stopOrCancelCaptureIfRunning(cancel: false)

    do {
      try await startCore?.value
      guard !Task.isCancelled, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      await pcmForwardingTask?.value
      guard !Task.isCancelled, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      let sessionString = sessionID.uuidString.lowercased()
      let data = try await core.send(action: "finishDictation", payload: ["session": sessionString])
      guard !Task.isCancelled, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      let outcome = try Self.decodeOutcome(from: data)
      _ = try await deliverOutcome(outcome, for: intent)
      await flushPendingSpeechReleaseIfNeeded()
    } catch {
      guard !Task.isCancelled, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      await terminateSession(id: sessionID, error: error.localizedDescription)
    }
  }

  func cancelSession() async {
    guard let sessionID = activeSessionID else {
      resetToIdle()
      return
    }
    await terminateSession(id: sessionID, error: nil, explicitCancel: true)
  }

  private func terminateSession(id: UUID, error: String? = nil, explicitCancel: Bool = false) async {
    guard activeSessionID == id, cancellingSessionID != id else { return }
    cancellingSessionID = id
    cancelledNativeTranscribeSessions.insert(id)
    if explicitCancel {
      explicitlyCancelledSessions.insert(id)
    }
    cancelPhaseTask()
    if activeProcessingSessionID == id {
      activeProcessingTask?.cancel()
      activeProcessingTask = nil
      activeProcessingSessionID = nil
      let release = activeProcessingBackgroundRelease
      activeProcessingBackgroundRelease = nil
      release?()
    }
    recovery.interrupt(sessionID: id, discard: explicitCancel)
    let startCore = coreStartTask
    let previousCleanup = coreCleanupTask
    let cleanup = Task { @MainActor [core] in
      await previousCleanup?.value
      let payload = ["session": id.uuidString.lowercased()]
      _ = try? await core.send(action: "cancelDictation", payload: payload)
      // If cancellation beat the Rust reservation, the completed start must also be retired.
      _ = await startCore?.result
      _ = try? await core.send(action: "cancelDictation", payload: payload)
    }
    coreCleanupTask = cleanup
    await stopOrCancelCaptureIfRunning(cancel: true)
    await speech.cancelSession(id: id)
    if let error {
      failSession(error)
    } else {
      resetToIdle()
    }

    if cancellingSessionID == id { cancellingSessionID = nil }
    await flushPendingSpeechReleaseIfNeeded()
  }

  /// Synchronously protects any unarchived staged audio and releases this session's
  /// resources when the OS expires its background task, without disturbing a newer round.
  private func handleBackgroundProcessingExpired(sessionID: UUID, message: String) {
    guard !isClosed, activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
    cancelledNativeTranscribeSessions.insert(sessionID)
    cancelPhaseTask()
    if activeProcessingSessionID == sessionID {
      activeProcessingTask?.cancel()
      activeProcessingTask = nil
      activeProcessingSessionID = nil
      let release = activeProcessingBackgroundRelease
      activeProcessingBackgroundRelease = nil
      release?()
    }
    recovery.interrupt(sessionID: sessionID)
    if captureOwnerID == sessionID {
      captureOwnerID = nil
      let packets = capturePCM
      capturePCM = nil
      bufferedPCM = nil
      pcmForwardingTask?.cancel()
      pcmForwardingTask = nil
      packets?.finish()
      let previousDrain = captureDrainTask
      let audio = self.audio
      captureDrainTask = Task { @MainActor in
        await previousDrain?.value
        await audio.cancelCapture()
      }
    }
    let startCore = coreStartTask
    let previousCleanup = coreCleanupTask
    let core = self.core
    let speech = self.speech
    coreCleanupTask = Task { @MainActor [weak self] in
      await previousCleanup?.value
      let payload = ["session": sessionID.uuidString.lowercased()]
      _ = try? await core.send(action: "cancelDictation", payload: payload)
      if let startCore {
        _ = await startCore.result
        _ = try? await core.send(action: "cancelDictation", payload: payload)
      }
      await speech.cancelSession(id: sessionID)
      await self?.flushPendingSpeechReleaseIfNeeded()
    }
    failSession(message)
  }

  private static func dictationPayload(_ intent: KeyboardVoiceIntent) -> [String: Any] {
    var payload: [String: Any] = [
      "session": intent.sessionID.uuidString.lowercased(),
      "mode": intent.mode.rawValue,
    ]
    if let styleID = intent.stylePackID, !styleID.isEmpty {
      payload["stylePackId"] = styleID
    }
    if let targetLang = intent.targetLanguage, !targetLang.isEmpty {
      payload["targetLanguage"] = targetLang
    }
    return payload
  }

  /// Retry uses the single pending mailbox row. No audio session, second history
  /// entry, or copy of the transcript in a command or URL is needed.
  private func retryPolish(_ command: VoiceIPCCommand) async -> Task<Void, Never>? {
    let intent = command.intent
    guard !isClosed, !cancelledNativeTranscribeSessions.contains(intent.sessionID) else { return nil }
    guard let id = command.retryInsertionID,
          let draft = try? mailbox.polishDraft(id), let original = draft.retryIntent,
          original.mode == intent.mode, original.stylePackID == intent.stylePackID,
          original.targetLanguage == intent.targetLanguage, draft.target == intent.inputTarget else {
      if !phase.isBusy {
        reportStagedAudioFailure(command.sessionID, error: "原文已保留，请在历史中重试")
      }
      return nil
    }
    guard await reserve(intent, phase: .processing, fromKeyboard: true) else {
      if !phase.isBusy {
        reportStagedAudioFailure(command.sessionID, error: "原文已保留，请在历史中重试")
      }
      return nil
    }
    let endProcessing = background?.begin(onExpiration: { [weak self] in
      self?.handleBackgroundProcessingExpired(
        sessionID: intent.sessionID,
        message: "后台处理时间已到，原文已保留"
      )
    })
    activeProcessingBackgroundRelease = endProcessing
    let task = Task { @MainActor in
      defer {
        if activeProcessingSessionID == intent.sessionID {
          activeProcessingSessionID = nil
          activeProcessingTask = nil
          activeProcessingBackgroundRelease = nil
        }
        endProcessing?()
      }
      do {
        guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
          return
        }
        var payload = Self.dictationPayload(intent)
        payload["text"] = draft.rawText
        payload["recordHistory"] = false
        payload["skipCorrections"] = true
        payload["requirePolish"] = true
        let data = try await core.send(action: "polishText", payload: payload)
        guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
          return
        }
        let result = try Self.decodeOutcome(from: data)
        guard result.polishApplied, !result.polishFailed else {
          failSession(ProviderFailureMessage.localized(for: result.providerFailure))
          return
        }
        _ = try await deliverOutcome(DictationOutcome(
          rawText: draft.rawText, finalText: result.finalText, polishApplied: true,
          polishFailed: false, historyId: draft.historyID
        ), for: intent, replacing: id)
      } catch ContractError.invalidTransition {
        guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
          return
        }
        // Draft was already claimed/inserted as original or explicitly dismissed while retry was in flight.
        resetToIdle()
      } catch {
        guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
          return
        }
        failSession(ProviderFailureMessage.localized(for: (error as? CoreBridgeError)?.code))
      }
      await flushPendingSpeechReleaseIfNeeded()
    }
    activeProcessingSessionID = intent.sessionID
    activeProcessingTask = task
    return task
  }

  // MARK: - Recorded keyboard audio

  private func beginStagedAudio(
    _ command: VoiceIPCCommand,
    originalRecordedAt: Date? = nil,
    fromKeyboard: Bool = false
  ) async -> Task<Void, Never>? {
    pruneRecoverableStagedAudios()
    guard let filename = command.stagedAudioFilename,
          let audioURL = recovery.resolve(filename) else {
      if !explicitlyCancelledSessions.contains(command.sessionID) {
        reportStagedAudioFailure(command.sessionID, error: ApplicationFailure.invalidAudio.localizedDescription)
      }
      return nil
    }
    if explicitlyCancelledSessions.contains(command.sessionID) {
      recovery.discard(url: audioURL)
      return nil
    }
    guard !cancelledNativeTranscribeSessions.contains(command.sessionID) else { return nil }
    let active = StagedAudioClip(
      intent: command.intent, filename: filename, audioURL: audioURL, recordedAt: originalRecordedAt ?? Date()
    )
    guard await reserve(command.intent, phase: .processing, fromKeyboard: fromKeyboard) else {
      if !isClosed, activeSessionID != command.sessionID {
        if explicitlyCancelledSessions.contains(command.sessionID) {
          recovery.discard(url: audioURL)
        } else {
          recovery.retain(active)
          reportStagedAudioFailure(command.sessionID, error: ApplicationFailure.busy.localizedDescription)
        }
      }
      return nil
    }
    recovery.start(active)
    let endProcessing = background?.begin(onExpiration: { [weak self] in
      self?.handleBackgroundProcessingExpired(
        sessionID: command.sessionID,
        message: "后台处理时间已到，录音已保留，可在历史中重试"
      )
    })
    activeProcessingBackgroundRelease = endProcessing
    let previousCleanup = coreCleanupTask
    let task = Task { @MainActor in
      defer {
        if activeProcessingSessionID == command.sessionID {
          activeProcessingSessionID = nil
          activeProcessingTask = nil
          activeProcessingBackgroundRelease = nil
        }
        endProcessing?()
      }
      await previousCleanup?.value
      await transcribeStagedAudio(command, active: active)
    }
    activeProcessingSessionID = command.sessionID
    activeProcessingTask = task
    return task
  }

  private func transcribeStagedAudio(_ command: VoiceIPCCommand, active: StagedAudioClip) async {
    var payload = Self.dictationPayload(command.intent)
    payload["audioPath"] = active.audioURL.path
    var archivedInCore = false
    do {
      guard !Task.isCancelled, activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else {
        return
      }
      let data = try await core.send(action: "processStagedAudio", payload: payload)
      guard !Task.isCancelled, activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else {
        return
      }
      let outcome = try Self.decodeOutcome(from: data)
      archivedInCore = outcome.historyId != nil
      let delivered = try await deliverOutcome(outcome, for: command.intent)
      if delivered || archivedInCore {
        recovery.finish(active)
      }
      await flushPendingSpeechReleaseIfNeeded()
    } catch {
      guard !Task.isCancelled, activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else {
        return
      }
      let coreArchived = archivedInCore || Self.errorConfirmsAudioArchived(error)
      if coreArchived {
        recovery.finish(active)
        Task { @MainActor [weak self] in await self?.onHistoryUpdated?() }
      } else {
        recovery.retain(active)
      }
      failSession(error.localizedDescription)
      await flushPendingSpeechReleaseIfNeeded()
    }
  }

  /// Retries a staged audio clip whose prior attempt failed before Core could archive it.
  @discardableResult
  func retryRecoverableStagedAudio(sessionID: UUID) async -> Bool {
    pruneRecoverableStagedAudios()
    guard !isClosed, !phase.isBusy,
          let entry = recoverableStagedAudios.first(where: { $0.sessionID == sessionID })
    else { return false }
    let retryIntent = KeyboardVoiceIntent(
      sessionID: UUID(),
      mode: entry.intent.mode,
      stylePackID: entry.intent.stylePackID,
      targetLanguage: entry.intent.targetLanguage,
      // A retry from the history page must not target a previously focused field.
      inputTarget: InputTarget(documentIdentifier: "")
    )
    let command = VoiceIPCCommand(
      action: .processStagedAudio,
      intent: retryIntent,
      stagedAudioFilename: entry.filename
    )
    guard let task = await beginStagedAudio(command, originalRecordedAt: entry.recordedAt) else { return false }
    await task.value
    return !isClosed
      && !explicitlyCancelledSessions.contains(retryIntent.sessionID)
      && !recoverableStagedAudios.contains(where: { $0.audioURL == entry.audioURL })
  }

  func discardRecoverableStagedAudio(sessionID: UUID) {
    recovery.discard(sessionID: sessionID)
  }

  func pruneRecoverableStagedAudios(now: Date = Date()) {
    recovery.reconcile(now: now)
  }

  private static func errorConfirmsAudioArchived(_ error: Error) -> Bool {
    guard let coreError = error as? CoreBridgeError else { return false }
    return coreError.code == "audio_archived"
  }

  private func reportStagedAudioFailure(_ sessionID: UUID, error: String) {
    try? mailbox.publishHostStatus(VoiceHostStatus(sessionID: sessionID, phase: .failed(error), errorMessage: error))
  }

  // MARK: - CoreHost Async Event Handling (`nativeCapture*` & `nativeTranscribe*`)

  func handleNativeCaptureStartEvent(_ event: CoreHostEvent) {
    struct Payload: Decodable { let requestId: String; let session: String }
    guard let payload = try? event.decodePayload(Payload.self) else { return }
    if !isClosed,
       UUID(uuidString: payload.session) == activeSessionID,
       let id = activeSessionID, cancellingSessionID != id {
      forwardCapturedPCM(sessionLabel: payload.session)
      core.reply(requestID: payload.requestId, ok: true, value: [:], error: nil)
    } else {
      core.reply(requestID: payload.requestId, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
    }
  }

  func handlePartialTranscriptEvent(_ event: CoreHostEvent) {
    struct Payload: Decodable { let session: String; let text: String }
    if let payload = try? event.decodePayload(Payload.self),
       let uuid = UUID(uuidString: payload.session)
    {
      handlePartialTranscript(sessionID: uuid, text: payload.text)
    }
  }

  /// Synchronously validates ownership and reserves `activeAuxiliarySessionID` for an auxiliary
  /// `nativeTranscribeStart` before async dispatch so concurrent starts cannot overlap.
  func beginNativeTranscribeStart(sessionID: UUID, auxiliary: Bool) -> Bool {
    guard !isClosed, !cancelledNativeTranscribeSessions.contains(sessionID) else {
      return false
    }
    if auxiliary {
      guard activeSessionID == nil, activeAuxiliarySessionID == nil else {
        return false
      }
      activeAuxiliarySessionID = sessionID
      return true
    }
    return activeAuxiliarySessionID == nil && activeSessionID == sessionID && cancellingSessionID != sessionID
  }

  func ownsNativeTranscribeSession(_ sessionID: UUID) -> Bool {
    guard !isClosed, !cancelledNativeTranscribeSessions.contains(sessionID) else {
      return false
    }
    return activeAuxiliarySessionID == sessionID
      || (activeSessionID == sessionID && cancellingSessionID != sessionID)
  }

  /// Synchronously marks a native transcription session cancelled so any in-flight `start`/`finish`
  /// suppresses its late result immediately and auxiliary ownership is freed right away.
  func preemptNativeTranscribeCancel(sessionID: UUID) {
    cancelledNativeTranscribeSessions.insert(sessionID)
    if activeAuxiliarySessionID == sessionID {
      activeAuxiliarySessionID = nil
    }
  }

  func finishNativeTranscribeCancel(sessionID: UUID) async {
    await speech.cancelSession(id: sessionID)
    await flushPendingSpeechReleaseIfNeeded()
  }

  func startReservedTranscription(
    requestID: String,
    sessionID: UUID,
    provider: String,
    language: String?,
    hotwords: [String],
    auxiliary: Bool
  ) async -> Bool {
    guard let engine = LocalSpeechEngineKind.from(providerID: provider) else {
      if activeAuxiliarySessionID == sessionID {
        activeAuxiliarySessionID = nil
        await flushPendingSpeechReleaseIfNeeded()
      }
      core.reply(
        requestID: requestID,
        ok: false,
        value: nil,
        error: VoiceFailure.unsupportedLanguage.localizedDescription
      )
      return false
    }
    let locale = (language.flatMap { $0 == "auto" ? nil : Locale(identifier: $0) }) ?? selectedSpeechLocale.locale
    do {
      guard !Task.isCancelled, ownsNativeTranscribeSession(sessionID) else { throw VoiceFailure.cancelled }
      try await speech.startSession(id: sessionID, engine: engine, locale: locale, hotwords: hotwords) { [weak self] text in
        guard !auxiliary else { return }
        Task { @MainActor [weak self] in self?.handlePartialTranscript(sessionID: sessionID, text: text) }
      }
      guard !Task.isCancelled, ownsNativeTranscribeSession(sessionID) else {
        await speech.cancelSession(id: sessionID)
        throw VoiceFailure.cancelled
      }
      core.reply(requestID: requestID, ok: true, value: [:], error: nil)
      return true
    } catch {
      if activeAuxiliarySessionID == sessionID {
        activeAuxiliarySessionID = nil
        await flushPendingSpeechReleaseIfNeeded()
      }
      core.reply(requestID: requestID, ok: false, value: nil, error: error.localizedDescription)
      return false
    }
  }

  func stopNativeCapture(requestID: String, sessionID: UUID) async {
    guard !isClosed else {
      core.reply(requestID: requestID, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
      return
    }
    if captureOwnerID == sessionID {
      await stopOrCancelCaptureIfRunning(cancel: false)
    }
    core.reply(requestID: requestID, ok: true, value: [:], error: nil)
  }

  func finishNativeTranscription(requestID: String, sessionID: UUID) async {
    let result: Result<String, Error>
    do {
      guard ownsNativeTranscribeSession(sessionID), !Task.isCancelled else { throw VoiceFailure.cancelled }
      let text = try await speech.finishSession(id: sessionID)
      guard ownsNativeTranscribeSession(sessionID), !Task.isCancelled else { throw VoiceFailure.cancelled }
      result = .success(text)
    } catch {
      result = .failure(error)
    }
    if activeAuxiliarySessionID == sessionID {
      activeAuxiliarySessionID = nil
      await flushPendingSpeechReleaseIfNeeded()
    }
    if isClosed || Task.isCancelled || cancelledNativeTranscribeSessions.contains(sessionID) {
      core.reply(requestID: requestID, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
      return
    }
    switch result {
    case .success(let text):
      core.reply(requestID: requestID, ok: true, value: ["text": text], error: nil)
    case .failure(let error):
      core.reply(requestID: requestID, ok: false, value: nil, error: error.localizedDescription)
    }
  }

  // MARK: - Hardware Capture Helpers

  private func forwardCapturedPCM(sessionLabel: String) {
    guard let packets = bufferedPCM else { return }
    bufferedPCM = nil
    let core = self.core
    let feeder = core.makePCMFeeder()
    pcmForwardingTask = Task.detached(priority: .userInitiated) {
      for await data in packets {
        guard !Task.isCancelled else { return }
        if let feeder {
          feeder(sessionLabel, data)
        } else {
          await core.feedPCM(session: sessionLabel, data: data)
        }
      }
    }
  }

  private func startHardwareCapture(id: UUID, packets: AsyncStream<Data>.Continuation) async throws {
    if let drain = captureDrainTask {
      await drain.value
    }
    guard isPreparing(id), captureOwnerID == nil else {
      throw VoiceFailure.cancelled
    }
    captureOwnerID = id
    try await audio.startCapture(
      onPCM: { [weak self] data in
        if case .dropped = packets.yield(data) {
          packets.finish()
          Task { @MainActor [weak self] in
            await self?.terminateSession(id: id, error: VoiceFailure.bufferOverflow.localizedDescription)
          }
        }
      },
      onLevel: { [weak self] level in
        Task { @MainActor [weak self] in
          guard let self, self.captureOwnerID == id else { return }
          self.handleLevel(level)
        }
      },
      onElapsed: { [weak self] seconds in
        Task { @MainActor [weak self] in
          guard let self, self.captureOwnerID == id else { return }
          if seconds == 0 || abs(seconds - self.elapsedSeconds) >= 0.25 {
            self.elapsedSeconds = seconds
          }
        }
      }
    )
    guard captureOwnerID == id, isPreparing(id) else { throw VoiceFailure.cancelled }
  }

  private func stopOrCancelCaptureIfRunning(cancel: Bool) async {
    if cancel { pcmForwardingTask?.cancel() }
    guard captureOwnerID != nil else {
      await captureDrainTask?.value
      return
    }
    captureOwnerID = nil
    let packets = capturePCM
    if cancel {
      await audio.cancelCapture()
    } else {
      let drain = Task { @MainActor [audio] in await audio.stopCaptureAndDrain() }
      captureDrainTask = drain
      await drain.value
      captureDrainTask = nil
    }
    packets?.finish()
  }

  private func clearCapturePipeline() {
    capturePCM?.finish()
    capturePCM = nil
    bufferedPCM = nil
    pcmForwardingTask?.cancel()
    pcmForwardingTask = nil
    coreStartTask = nil
  }

  // MARK: - Private Delivery & State Publishing

  private func handlePartialTranscript(sessionID: UUID, text: String) {
    guard !isClosed, activeSessionID == sessionID, cancellingSessionID != sessionID, !text.isEmpty else { return }
    partialText = text
    publishHostStatus(force: true)
  }

  private var lastLevelPublishUptime: TimeInterval = 0

  private func handleLevel(_ level: Float) {
    let now = ProcessInfo.processInfo.systemUptime
    if level == 0 || (now - lastLevelPublishUptime >= 0.032 && abs(level - liveLevel) >= 0.015) {
      lastLevelPublishUptime = now
      liveLevel = level
    }
    publishHostStatus(force: false)
  }

  @discardableResult
  private func deliverOutcome(
    _ outcome: DictationOutcome, for intent: KeyboardVoiceIntent, replacing draftID: UUID? = nil
  ) async throws -> Bool {
    guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
      return false
    }
    defer { Task { @MainActor [weak self] in await self?.onHistoryUpdated?() } }
    let scriptPref = preferences.chineseScriptPreference
    let locale = preferences.preferredSpeechLocale
    let normalizedRaw = ChineseScriptConverter.apply(
      to: outcome.rawText.trimmingCharacters(in: .whitespacesAndNewlines),
      preference: scriptPref,
      mode: .dictation,
      recognizedLocale: locale
    )
    let normalizedFinal = ChineseScriptConverter.apply(
      to: outcome.bestText.trimmingCharacters(in: .whitespacesAndNewlines),
      preference: scriptPref,
      mode: intent.mode,
      targetLanguage: intent.targetLanguage,
      recognizedLocale: locale
    )
    let text = normalizedFinal.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else {
      throw ApplicationFailure.emptyResult
    }
    lastOutcome = DictationOutcome(
      rawText: normalizedRaw,
      finalText: text,
      polishApplied: outcome.polishApplied,
      polishFailed: outcome.polishFailed,
      historyId: outcome.historyId,
      providerFailure: outcome.providerFailure
    )
    errorMessage = outcome.polishFailed
      ? ProviderFailureMessage.localized(for: outcome.providerFailure)
      : nil

    // Write insertion to Mailbox BEFORE updating shared-memory status so the keyboard's
    // Darwin `.insertionReady` handler claims & inserts immediately in 1 single round-trip
    // (eliminating the previous 3 sequential SQLite commits + 3 Darwin broadcasts!).
    if intent.inputTarget.hasDeliverableTarget {
      let resolvedTarget: InputTarget
      if intent.inputTarget.documentIdentifier.isEmpty,
         let host = intent.inputTarget.hostBundleHint, !host.isEmpty
      {
        resolvedTarget = InputTarget(
          documentIdentifier: "host:\(host)",
          beforeHash: intent.inputTarget.beforeHash,
          afterHash: intent.inputTarget.afterHash,
          selectionHash: intent.inputTarget.selectionHash,
          hostBundleHint: host
        )
      } else {
        resolvedTarget = intent.inputTarget
      }
      let insertion = InsertionRequest(
        sessionID: intent.sessionID,
        text: text,
        rawText: normalizedRaw,
        target: resolvedTarget,
        retryIntent: outcome.polishFailed ? intent : nil,
        historyID: outcome.historyId
      )
      do {
        try mailbox.storeInsertion(insertion, replacing: draftID)
      } catch ContractError.database {
        // The other process may be finishing a WAL transaction. Reuse the row ID
        // so a successful write with an uncertain return cannot be delivered twice.
        try await Task.sleep(for: .milliseconds(120))
        guard !Task.isCancelled, activeSessionID == intent.sessionID, cancellingSessionID != intent.sessionID else {
          return false
        }
        try mailbox.storeInsertion(insertion, replacing: draftID)
      }
    } else if activeSessionFromKeyboard {
      recovery.interrupt(sessionID: intent.sessionID, discard: outcome.historyId != nil)
      failSession(outcome.historyId == nil
        ? "无法定位当前输入框，未插入语音文本"
        : "无法定位当前输入框，结果已保存至历史")
      return false
    }
    resetToIdle()
    return true
  }

  private func cancelPhaseTask() {
    phaseTask?.cancel()
    phaseTask = nil
  }

  private func transition(to next: VoicePhase) {
    cancelPhaseTask()
    phase = next
    if next == .processing, let id = activeSessionID {
      // Long recognitions have no PCM callbacks. Keep this session observable
      // without making the keyboard infer a failure from elapsed time alone.
      phaseTask = Task { @MainActor [weak self] in
        while !Task.isCancelled {
          do { try await Task.sleep(for: .seconds(2)) } catch { return }
          guard let self, self.phase == .processing, self.activeSessionID == id else { return }
          self.publishHostStatus(force: true)
          self.publishLiveness()
        }
      }
    }
    audio.updatePiPVisual(phase: next)
    publishHostStatus(force: true)
    publishLiveness()
  }

  private func failSession(_ message: String) {
    cancelPhaseTask()
    errorMessage = message
    phase = .failed(message)
    audio.updatePiPVisual(phase: .failed(message))
    publishHostStatus(force: true)
    activeSessionID = nil
    activeIntent = nil
    activeSessionFromKeyboard = false
    clearCapturePipeline()
    publishLiveness()
  }

  private func resetToIdle() {
    cancelPhaseTask()
    activeSessionID = nil
    activeIntent = nil
    activeSessionFromKeyboard = false
    clearCapturePipeline()
    liveLevel = 0
    elapsedSeconds = 0
    phase = .idle
    audio.updatePiPVisual(phase: .idle)
    publishHostStatus(force: true)
    publishLiveness()
  }

  private func publishHostStatus(force: Bool) {
    let now = Date()
    if !force && now.timeIntervalSince(lastStatusPublishAt) < 0.065 {
      return
    }
    lastStatusPublishAt = now
    let status = VoiceHostStatus(
      sessionID: activeSessionID,
      phase: phase,
      level: liveLevel,
      elapsedSeconds: elapsedSeconds,
      partialText: partialText.isEmpty ? nil : partialText,
      errorMessage: phase.errorMessage,
      updatedAt: now
    )
    try? mailbox.publishHostStatus(status)
  }

  private static func decodeOutcome(from data: Data) throws -> DictationOutcome {
    struct Minimal: Decodable {
      let rawText: String?
      let finalText: String?
      let text: String?
      let polishApplied: Bool?
      let polishFailed: Bool?
      let historyId: String?
      let providerFailure: String?
    }
    let minimal = try JSONDecoder().decode(Minimal.self, from: data)
    let raw = minimal.rawText ?? minimal.text ?? ""
    let final = minimal.finalText ?? minimal.text ?? raw
    let failure = minimal.providerFailure?
      .trimmingCharacters(in: .whitespacesAndNewlines)
    return DictationOutcome(
      rawText: raw,
      finalText: final,
      polishApplied: minimal.polishApplied ?? (final != raw),
      polishFailed: minimal.polishFailed ?? false,
      historyId: minimal.historyId,
      providerFailure: (failure?.isEmpty == false) ? failure : nil
    )
  }
}

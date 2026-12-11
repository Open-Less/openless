import Combine
import Foundation
import OpenLessShared
import UIKit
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

/// Single-responsibility UseCase orchestrating:
/// 1. Main-App PiP background keep-alive dictation (`startPiP` / `stopPiP` / `cancel`)
/// 2. WebView staged-audio recognition + polish/translation (`processStagedAudio`)
/// 3. Dual local speech engine management (`Apple SpeechAnalyzer` vs `SenseVoice-Small int8`)
///    and dynamic speech locale resolution (`auto`, `zh-Hans`, `zh-Hant`, `en-US`, `ja-JP`, `ko-KR`)
/// 4. Rust CoreHost native callback orchestration (`nativeCaptureStart`, `nativeCaptureStop`,
///    `nativeTranscribeStart`, `nativeTranscribeFinish`, `nativeTranscribeCancel`, `partialTranscript`)
/// 5. Real-time streaming partial writeback to App Group `Mailbox` & `HostLivenessProbe` heartbeats
@MainActor
final class VoiceSessionUseCase: ObservableObject {
  nonisolated struct DictationOutcome: Codable, Equatable, Sendable {
    let rawText: String
    let finalText: String
    let polishApplied: Bool
    let historyId: String?

    var bestText: String {
      finalText.isEmpty ? rawText : finalText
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

  private var phaseWaiters: [UUID: [CheckedContinuation<Void, Never>]] = [:]
  private var isProcessingCommandQueue = false

  private let core: any CoreControlPort
  private let mailbox: any VoiceMailboxPort
  private let liveness: any HostLivenessPort
  private let audio: any AudioRuntimePort
  private let speech: any NativeSpeechPort
  private let stagedAudio: any StagedAudioPort

  private var activeIntent: KeyboardVoiceIntent?
  private var isForeground = true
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
  private var captureWatchdogTask: Task<Void, Never>?
  private var processingBackgroundTaskID: UIBackgroundTaskIdentifier = .invalid
  private var processingBackgroundTaskRefCount = 0

  /// Holds a finite, reference-counted iOS background execution assertion while starting/finishing
  /// ASR + LLM polish so RunningBoard never throttles ANE inference or cloud HTTP sockets right after
  /// `AVAudioSession` deactivates behind heavy foreground apps like WeChat.
  private func beginVoiceBackgroundTask() {
    processingBackgroundTaskRefCount += 1
    guard processingBackgroundTaskID == .invalid else { return }
    var taskID: UIBackgroundTaskIdentifier = .invalid
    taskID = UIApplication.shared.beginBackgroundTask(withName: "OpenLessVoiceProcessing") { [weak self] in
      Task { @MainActor [weak self] in
        self?.forceEndVoiceBackgroundTask()
      }
    }
    processingBackgroundTaskID = taskID
  }

  private func endVoiceBackgroundTask() {
    processingBackgroundTaskRefCount = max(0, processingBackgroundTaskRefCount - 1)
    guard processingBackgroundTaskRefCount == 0 else { return }
    forceEndVoiceBackgroundTask()
  }

  private func forceEndVoiceBackgroundTask() {
    processingBackgroundTaskRefCount = 0
    guard processingBackgroundTaskID != .invalid else { return }
    let id = processingBackgroundTaskID
    processingBackgroundTaskID = .invalid
    UIApplication.shared.endBackgroundTask(id)
  }

  init(
    core: any CoreControlPort,
    mailbox: any VoiceMailboxPort,
    liveness: any HostLivenessPort,
    audio: any AudioRuntimePort,
    speech: any NativeSpeechPort,
    stagedAudio: any StagedAudioPort
  ) {
    self.core = core
    self.mailbox = mailbox
    self.liveness = liveness
    self.audio = audio
    self.speech = speech
    self.stagedAudio = stagedAudio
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
  /// channel (for example after switching in Developer Settings or after E2EE cloud sync).
  func syncLocalEngineFromCore(_ config: DeveloperConfiguration) {
    guard !config.isOmni,
          let localKind = LocalSpeechEngineKind.from(providerID: config.active.asr)
    else {
      return
    }
    if preferences.preferredLocalEngine != localKind {
      updatePreferences { $0.preferredLocalEngine = localKind }
    }
  }

  func selectLocalEngine(_ engine: LocalSpeechEngineKind) async {
    updatePreferences { $0.preferredLocalEngine = engine }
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
    guard !senseVoiceModelStatus.isDownloading else { return false }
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
    let jobID = "sensevoice-download"
    DialogAPI.shared.upsertProgress(
      id: jobID,
      icon: .waveform,
      title: "正在下载离线语音模型",
      detail: "0 / \(Self.formatMB(initialExpected)) · 正在估算…",
      fraction: 0,
      delayMs: 350,
      onCancel: { [weak self] in
        Task { @MainActor [weak self] in
          await self?.cancelSenseVoiceDownload()
        }
      }
    )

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
        DialogAPI.shared.upsertProgress(
          id: jobID,
          icon: .waveform,
          title: "正在下载离线语音模型",
          detail: "\(pct)% · \(Self.formatMB(downloaded)) / \(Self.formatMB(total)) · \(eta)",
          fraction: Double(downloaded) / Double(max(1, total))
        )
      }
      senseVoiceDownloadETA = nil
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
      await refreshEngineAvailability()
      if senseVoiceModelStatus.isInstalled {
        DialogAPI.shared.completeProgress(
          id: jobID,
          title: "离线语音模型已就绪",
          detail: "已下载 \(Self.formatMB(initialExpected))，可随时切换使用"
        )
      }
      return senseVoiceModelStatus.isInstalled
    } catch is CancellationError {
      senseVoiceDownloadETA = nil
      DialogAPI.shared.dismissProgress(id: jobID)
      senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
      await refreshEngineAvailability()
      return false
    } catch {
      senseVoiceDownloadETA = nil
      let nsErr = error as NSError
      let isCancelMessage = error.localizedDescription.contains("已取消") || nsErr.code == NSURLErrorCancelled
      if isCancelMessage {
        DialogAPI.shared.dismissProgress(id: jobID)
      } else {
        errorMessage = error.localizedDescription
        DialogAPI.shared.failProgress(
          id: jobID,
          title: "离线语音模型下载失败",
          reason: error.localizedDescription
        )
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
    DialogAPI.shared.dismissProgress(id: "sensevoice-download")
    senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
    await refreshEngineAvailability()
  }

  func deleteSenseVoiceModel() async throws {
    errorMessage = nil
    try await speech.deleteSenseVoiceModel()
    senseVoiceModelStatus = await speech.senseVoiceInstallStatus()
    await refreshEngineAvailability()
  }

  func prepareSelectedEngine(allowDownload: Bool) async {
    guard !isPreparingEngine else { return }
    if preferences.preferredLocalEngine == .senseVoice && allowDownload && !senseVoiceModelStatus.isInstalled {
      _ = await downloadSenseVoiceModel()
      return
    }
    isPreparingEngine = true
    appleSpeechDownloadProgress = allowDownload ? 0 : nil
    errorMessage = nil
    let jobID = "apple-speech-asset"
    let startedAt = ProcessInfo.processInfo.systemUptime
    if allowDownload {
      DialogAPI.shared.upsertProgress(
        id: jobID,
        icon: .cpu,
        title: "正在准备系统语音资源",
        detail: "正在估算…",
        fraction: 0,
        delayMs: 400
      )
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
          DialogAPI.shared.upsertProgress(
            id: jobID,
            icon: .cpu,
            title: "正在准备系统语音资源",
            detail: "\(pct)% · \(eta)",
            fraction: progress,
            delayMs: 400
          )
        }
      )
      if allowDownload {
        DialogAPI.shared.completeProgress(
          id: jobID,
          title: "系统语音资源已就绪",
          detail: "可直接开始离线语音识别"
        )
      }
      await refreshEngineAvailability()
    } catch {
      if allowDownload {
        DialogAPI.shared.failProgress(
          id: jobID,
          title: "系统语音准备失败",
          reason: error.localizedDescription
        )
      }
      errorMessage = error.localizedDescription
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

  func handleSceneActiveChanged(isForeground: Bool) {
    self.isForeground = isForeground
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
    if !phase.isBusy {
      await speech.invalidatePreparation()
    }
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
    // Drain FIFO command queue completely so rapid `.startPiP` -> `.stopPiP`/`.cancel`
    // sequences execute in exact order without stranding the keyboard.
    while let command = try? mailbox.consumeCommand(id: nil) {
      guard !command.isExpired() else { continue }
      if command.action == .stopPiP, command.sessionID == activeSessionID,
         command.sessionID == command.intent.sessionID {
        // Recognition can take seconds. Keep draining commands so cancel still reaches this session.
        _ = startFinishingSession()
        continue
      }
      await handleIPCCommand(command)
    }
  }

  /// Event-driven waiter woken immediately on any phase transition for `sessionID` (zero 50ms polling).
  func waitForRecordingReady(sessionID: UUID, maxWaitMilliseconds: Int = 4_200) async -> Bool {
    if activeSessionID == sessionID && phase == .recording {
      return true
    }
    let deadline = ProcessInfo.processInfo.systemUptime + Double(maxWaitMilliseconds) / 1000.0
    while activeSessionID == sessionID && phase != .recording {
      if case .failed = phase { return false }
      let remaining = deadline - ProcessInfo.processInfo.systemUptime
      if remaining <= 0 { return false }
      await waitForNextPhaseChange(sessionID: sessionID, maxSeconds: min(remaining, 0.25))
      if Task.isCancelled { return false }
    }
    return activeSessionID == sessionID && phase == .recording
  }

  /// Event-driven waiter returning the instant `sessionID` completes or transitions out.
  func waitForSessionCompletion(sessionID: UUID, maxWaitSeconds: TimeInterval = 20.0) async {
    let deadline = ProcessInfo.processInfo.systemUptime + maxWaitSeconds
    while activeSessionID == sessionID {
      let remaining = deadline - ProcessInfo.processInfo.systemUptime
      if remaining <= 0 { break }
      await waitForNextPhaseChange(sessionID: sessionID, maxSeconds: min(remaining, 0.5))
      if Task.isCancelled { break }
    }
  }

  private func waitForNextPhaseChange(sessionID: UUID, maxSeconds: TimeInterval) async {
    await withCheckedContinuation { (continuation: CheckedContinuation<Void, Never>) in
      phaseWaiters[sessionID, default: []].append(continuation)
      Task { @MainActor [weak self] in
        try? await Task.sleep(nanoseconds: UInt64(max(0.005, maxSeconds) * 1_000_000_000))
        self?.notifyPhaseWaiters(for: sessionID)
      }
    }
  }

  private func notifyPhaseWaiters(for sessionID: UUID?) {
    if let sessionID, let waiters = phaseWaiters.removeValue(forKey: sessionID) {
      for waiter in waiters { waiter.resume() }
    } else if sessionID == nil && !phaseWaiters.isEmpty {
      let all = phaseWaiters
      phaseWaiters.removeAll()
      for (_, waiters) in all {
        for waiter in waiters { waiter.resume() }
      }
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
    guard !phase.isBusy else { return }
    try? mailbox.publishHostStatus(VoiceHostStatus(sessionID: nil, phase: .idle))
  }

  func handleCaptureInterrupted(_ message: String) async {
    guard let sessionID = activeSessionID else { return }
    await terminateSession(id: sessionID, error: message)
  }

  func handleIPCCommand(_ command: VoiceIPCCommand) async {
    guard !command.isExpired(), command.sessionID == command.intent.sessionID else { return }
    switch command.action {
    case .startPiP:
      await startSession(intent: command.intent)
    case .stopPiP:
      guard activeSessionID == command.sessionID else { return }
      await finishSession()
    case .cancel:
      guard activeSessionID == nil || activeSessionID == command.sessionID else { return }
      await cancelSession()
    case .processStagedAudio:
      await processStagedAudio(command: command)
    }
  }

  // MARK: - Live PiP / In-App Dictation Session

  func startSession(intent: KeyboardVoiceIntent) async {
    if phase.isBusy {
      // If a previous keyboard session was orphaned (e.g. keyboard Jetsam-killed before sending
      // `.cancel`) and a new recording intent arrives, release the stale microphone immediately
      // instead of dropping the new request and forcing a Main App jump.
      if (phase == .recording || phase == .preparing), activeSessionID != intent.sessionID {
        await cancelSession()
        guard !phase.isBusy else { return }
      } else {
        return
      }
    }
    activeSessionID = intent.sessionID
    activeIntent = intent
    partialText = ""
    liveLevel = 0
    elapsedSeconds = 0
    errorMessage = nil
    let startedAt = ContinuousClock.now
    // Preserve the earliest audio even if the recognition engine is slow to attach.
    let (packets, continuation) = AsyncStream<Data>.makeStream(bufferingPolicy: .bufferingOldest(8_192))
    bufferedPCM = packets
    capturePCM = continuation
    transition(to: .preparing)
    scheduleCaptureWatchdog(id: intent.sessionID, phase: .preparing, seconds: 8)

    let sessionString = intent.sessionID.uuidString.lowercased()
    var payload: [String: Any] = [
      "session": sessionString,
      "mode": intent.mode.rawValue,
    ]
    if let styleID = intent.stylePackID, !styleID.isEmpty {
      payload["stylePackId"] = styleID
    }
    if let targetLang = intent.targetLanguage, !targetLang.isEmpty {
      payload["targetLanguage"] = targetLang
    }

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
    captureWatchdogTask?.cancel()
    captureWatchdogTask = Task { @MainActor [weak self] in
      do { try await Task.sleep(for: .seconds(seconds)) } catch { return }
      guard let self, self.activeSessionID == id, self.phase == phase else { return }
      self.captureWatchdogTask = nil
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
    beginVoiceBackgroundTask()
    transition(to: .processing)
    return Task { @MainActor in
      defer { endVoiceBackgroundTask() }
      await finishRecording(sessionID: sessionID, intent: intent)
    }
  }

  private func finishRecording(sessionID: UUID, intent: KeyboardVoiceIntent) async {
    guard activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
    let startCore = coreStartTask
    await stopOrCancelCaptureIfRunning(cancel: false)

    do {
      try await startCore?.value
      guard activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      await pcmForwardingTask?.value
      guard activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      let sessionString = sessionID.uuidString.lowercased()
      let data = try await core.send(action: "finishDictation", payload: ["session": sessionString])
      guard activeSessionID == sessionID, cancellingSessionID != sessionID else { return }
      let outcome = try Self.decodeOutcome(from: data)
      try await deliverOutcome(outcome, for: intent)
    } catch {
      await terminateSession(id: sessionID, error: error.localizedDescription)
    }
  }

  func cancelSession() async {
    guard let sessionID = activeSessionID else {
      resetToIdle()
      return
    }
    await terminateSession(id: sessionID)
  }

  private func terminateSession(id: UUID, error: String? = nil) async {
    guard activeSessionID == id, cancellingSessionID != id else { return }
    cancellingSessionID = id
    cancelCaptureWatchdog()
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
  }

  // MARK: - Staged Audio Pipeline (WebView Capture -> Host CoreHost -> Transactional Insertion)

  func processStagedAudio(command: VoiceIPCCommand) async {
    guard let filename = command.stagedAudioFilename,
          let audioURL = stagedAudio.resolveStagedAudioURL(filename: filename)
    else {
      reportStagedAudioFailure(command.sessionID, error: ApplicationFailure.invalidAudio.localizedDescription)
      return
    }

    defer { stagedAudio.removeStagedAudio(at: audioURL) }
    if phase.isBusy {
      if phase == .recording || phase == .preparing {
        await cancelSession()
      }
      if phase.isBusy {
        reportStagedAudioFailure(command.sessionID, error: "上一段语音仍在处理，请重试。")
        return
      }
    }
    beginVoiceBackgroundTask()
    defer { endVoiceBackgroundTask() }

    activeSessionID = command.sessionID
    activeIntent = command.intent
    partialText = ""
    errorMessage = nil
    transition(to: .processing)
    let previousCleanup = coreCleanupTask

    var payload: [String: Any] = [
      "session": command.sessionID.uuidString.lowercased(),
      "audioPath": audioURL.path,
      "mode": command.intent.mode.rawValue,
    ]
    if let styleID = command.intent.stylePackID, !styleID.isEmpty {
      payload["stylePackId"] = styleID
    }
    if let targetLang = command.intent.targetLanguage, !targetLang.isEmpty {
      payload["targetLanguage"] = targetLang
    }

    do {
      await previousCleanup?.value
      guard activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else { return }
      let data = try await core.send(action: "processStagedAudio", payload: payload)
      guard activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else { return }
      let outcome = try Self.decodeOutcome(from: data)
      try await deliverOutcome(outcome, for: command.intent)
    } catch {
      guard activeSessionID == command.sessionID, cancellingSessionID != command.sessionID else { return }
      failSession(error.localizedDescription)
    }
  }

  private func reportStagedAudioFailure(_ sessionID: UUID, error: String) {
    try? mailbox.publishHostStatus(VoiceHostStatus(sessionID: sessionID, phase: .failed(error), errorMessage: error))
  }

  // MARK: - CoreHost Async Event Handling (`nativeCapture*` & `nativeTranscribe*`)

  func handleCoreEvent(_ event: CoreHostEvent) async {
    switch event.name {
    case "nativeCaptureStart":
      struct Payload: Decodable { let requestId: String; let session: String }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      if UUID(uuidString: payload.session) == activeSessionID,
         let id = activeSessionID, cancellingSessionID != id {
        forwardCapturedPCM(sessionLabel: payload.session)
        core.reply(requestID: payload.requestId, ok: true, value: [:], error: nil)
      } else {
        core.reply(requestID: payload.requestId, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
      }

    case "nativeCaptureStop":
      struct Payload: Decodable { let requestId: String; let session: String }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      if let id = UUID(uuidString: payload.session), captureOwnerID == id {
        await stopOrCancelCaptureIfRunning(cancel: false)
      }
      core.reply(requestID: payload.requestId, ok: true, value: [:], error: nil)

    case "partialTranscript":
      struct Payload: Decodable { let session: String; let text: String }
      if let payload = try? event.decodePayload(Payload.self),
         let uuid = UUID(uuidString: payload.session)
      {
        handlePartialTranscript(sessionID: uuid, text: payload.text)
      }

    case "nativeTranscribeStart":
      struct Payload: Decodable {
        let requestId: String
        let session: String
        let provider: String
        let language: String?
        let hotwords: [String]?
      }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      guard let sessionUUID = UUID(uuidString: payload.session), sessionUUID == activeSessionID,
            cancellingSessionID != sessionUUID else {
        core.reply(requestID: payload.requestId, ok: false, value: nil, error: VoiceFailure.cancelled.localizedDescription)
        return
      }
      let engine = LocalSpeechEngineKind.from(providerID: payload.provider) ?? preferences.preferredLocalEngine
      let locale = (payload.language.flatMap { $0 == "auto" ? nil : Locale(identifier: $0) }) ?? selectedSpeechLocale.locale
      let hotwords = payload.hotwords ?? []
      do {
        try await speech.startSession(id: sessionUUID, engine: engine, locale: locale, hotwords: hotwords) { [weak self] text in
          Task { @MainActor [weak self] in
            self?.handlePartialTranscript(sessionID: sessionUUID, text: text)
          }
        }
        core.reply(requestID: payload.requestId, ok: true, value: [:], error: nil)
      } catch {
        core.reply(requestID: payload.requestId, ok: false, value: nil, error: error.localizedDescription)
      }

    case "nativeTranscribeFinish":
      struct Payload: Decodable { let requestId: String; let session: String }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      let sessionUUID = UUID(uuidString: payload.session) ?? activeSessionID ?? UUID()
      do {
        let text = try await speech.finishSession(id: sessionUUID)
        core.reply(requestID: payload.requestId, ok: true, value: ["text": text], error: nil)
      } catch {
        core.reply(requestID: payload.requestId, ok: false, value: nil, error: error.localizedDescription)
      }

    case "nativeTranscribeCancel":
      struct Payload: Decodable { let session: String }
      if let payload = try? event.decodePayload(Payload.self),
         let sessionUUID = UUID(uuidString: payload.session)
      {
        await speech.cancelSession(id: sessionUUID)
      }

    default:
      break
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
          feeder.feed(session: sessionLabel, pcm: data)
        } else {
          await core.feedPCM(session: sessionLabel, data: data)
        }
      }
    }
  }

  private func startHardwareCapture(id: UUID, packets: AsyncStream<Data>.Continuation) async throws {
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
    guard activeSessionID == sessionID, !text.isEmpty else { return }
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

  private func deliverOutcome(_ outcome: DictationOutcome, for intent: KeyboardVoiceIntent) async throws {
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
      historyId: outcome.historyId
    )

    // Write insertion to Mailbox BEFORE updating shared-memory status so the keyboard's
    // Darwin `.insertionReady` handler claims & inserts immediately in 1 single round-trip
    // (eliminating the previous 3 sequential SQLite commits + 3 Darwin broadcasts!).
    if !intent.inputTarget.documentIdentifier.isEmpty || intent.inputTarget.hostBundleHint != nil {
      let resolvedTarget: InputTarget
      if intent.inputTarget.documentIdentifier.isEmpty, let host = intent.inputTarget.hostBundleHint {
        resolvedTarget = InputTarget(
          documentIdentifier: "host:\(host)",
          beforeHash: intent.inputTarget.beforeHash,
          afterHash: intent.inputTarget.afterHash,
          hostBundleHint: host
        )
      } else {
        resolvedTarget = intent.inputTarget
      }
      let insertion = InsertionRequest(
        sessionID: intent.sessionID,
        text: text,
        rawText: normalizedRaw,
        target: resolvedTarget
      )
      try mailbox.storeInsertion(insertion)
    }

    resetToIdle()
    Task { @MainActor [weak self] in
      await self?.onHistoryUpdated?()
    }
  }

  private func cancelCaptureWatchdog() {
    captureWatchdogTask?.cancel()
    captureWatchdogTask = nil
  }

  private func transition(to next: VoicePhase) {
    cancelCaptureWatchdog()
    let currentID = activeSessionID
    phase = next
    audio.updatePiPVisual(phase: next)
    publishHostStatus(force: true)
    publishLiveness()
    notifyPhaseWaiters(for: currentID)
  }

  private func failSession(_ message: String) {
    cancelCaptureWatchdog()
    let previousID = activeSessionID
    errorMessage = message
    phase = .failed(message)
    audio.updatePiPVisual(phase: .failed(message))
    publishHostStatus(force: true)
    activeSessionID = nil
    activeIntent = nil
    clearCapturePipeline()
    publishLiveness()
    notifyPhaseWaiters(for: previousID)
  }

  private func resetToIdle() {
    cancelCaptureWatchdog()
    let previousID = activeSessionID
    activeSessionID = nil
    activeIntent = nil
    clearCapturePipeline()
    liveLevel = 0
    elapsedSeconds = 0
    phase = .idle
    audio.updatePiPVisual(phase: .idle)
    publishHostStatus(force: true)
    publishLiveness()
    notifyPhaseWaiters(for: previousID)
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
    if let direct = try? JSONDecoder().decode(DictationOutcome.self, from: data) {
      return direct
    }
    struct Minimal: Decodable {
      let rawText: String?
      let finalText: String?
      let text: String?
      let polishApplied: Bool?
      let historyId: String?
    }
    let minimal = try JSONDecoder().decode(Minimal.self, from: data)
    let raw = minimal.rawText ?? minimal.text ?? ""
    let final = minimal.finalText ?? minimal.text ?? raw
    return DictationOutcome(
      rawText: raw,
      finalText: final,
      polishApplied: minimal.polishApplied ?? (final != raw),
      historyId: minimal.historyId
    )
  }
}

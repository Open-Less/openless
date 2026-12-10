import Combine
import Foundation
import OpenLessShared
import UIKit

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

  @Published private(set) var phase: VoicePhase = .idle
  @Published private(set) var activeSessionID: UUID?
  @Published private(set) var liveLevel: Float = 0
  @Published private(set) var elapsedSeconds: TimeInterval = 0
  @Published private(set) var partialText: String = ""
  @Published private(set) var lastOutcome: DictationOutcome?
  @Published private(set) var errorMessage: String?

  @Published private(set) var localEngineAvailability: SpeechEngineAvailabilityState = .ready
  @Published private(set) var isPreparingEngine = false
  @Published var preferences: KeyboardPreferences

  var onHistoryUpdated: (@MainActor () async -> Void)?

  private let core: any CoreControlPort
  private let mailbox: any VoiceMailboxPort
  private let liveness: any HostLivenessPort
  private let audio: any AudioRuntimePort
  private let speech: any NativeSpeechPort
  private let stagedAudio: any StagedAudioPort

  private var activeIntent: KeyboardVoiceIntent?
  private var isForeground = true
  private var lastStatusPublishAt = Date.distantPast
  private var captureStartedByCoreEvent = false
  private var activeCaptureRunning = false
  private var processingBackgroundTaskID: UIBackgroundTaskIdentifier = .invalid

  /// Holds a finite iOS background execution assertion while starting/finishing ASR + LLM polish
  /// so RunningBoard never throttles ANE inference or cloud HTTP sockets right after
  /// `AVAudioSession` deactivates behind heavy foreground apps like WeChat.
  private func beginVoiceBackgroundTask() {
    guard processingBackgroundTaskID == .invalid else { return }
    var taskID: UIBackgroundTaskIdentifier = .invalid
    taskID = UIApplication.shared.beginBackgroundTask(withName: "OpenLessVoiceProcessing") { [weak self] in
      Task { @MainActor [weak self] in
        self?.endVoiceBackgroundTask()
      }
    }
    processingBackgroundTaskID = taskID
  }

  private func endVoiceBackgroundTask() {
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
    self.preferences = (try? mailbox.loadPreferences()) ?? KeyboardPreferences()
  }

  // MARK: - Preferences, Local Engine & Dynamic Locale

  var selectedSpeechLocale: SupportedSpeechLocale {
    SupportedSpeechLocale.catalog.first { $0.code == preferences.preferredSpeechLocale }
      ?? SupportedSpeechLocale.catalog[0]
  }

  var isPiPActive: Bool { audio.isPiPActive }
  var isPiPSupported: Bool { audio.isPiPSupported }
  var pipStatusTitle: String { audio.pipStatusTitle }

  func updatePreferences(_ mutation: (inout KeyboardPreferences) -> Void) {
    var next = preferences
    mutation(&next)
    guard next != preferences else { return }
    let engineChanged = next.preferredLocalEngine != preferences.preferredLocalEngine
    let localeChanged = next.preferredSpeechLocale != preferences.preferredSpeechLocale
    preferences = next
    try? mailbox.savePreferences(next)

    if engineChanged || localeChanged {
      Task { await refreshEngineAvailability() }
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

  func setNoiseReductionEnabled(_ enabled: Bool) async {
    updatePreferences { $0.noiseReductionEnabled = enabled }
    _ = try? await core.send(action: "updatePreferences", payload: [
      "audioEnhancementEnabled": enabled,
    ])
  }

  func syncNoiseReductionFromCore() async {
    guard let data = try? await core.send(action: "getPreferences", payload: [:]),
          let object = try? JSONSerialization.jsonObject(with: data) as? [String: Any],
          let enabled = object["audioEnhancementEnabled"] as? Bool
    else {
      return
    }
    if preferences.noiseReductionEnabled != enabled {
      updatePreferences { $0.noiseReductionEnabled = enabled }
    }
  }

  func refreshEngineAvailability() async {
    let locale = selectedSpeechLocale.locale
    localEngineAvailability = await speech.availability(for: preferences.preferredLocalEngine, locale: locale)
  }

  func prepareSelectedEngine(allowDownload: Bool) async {
    guard !isPreparingEngine else { return }
    isPreparingEngine = true
    errorMessage = nil
    defer { isPreparingEngine = false }

    do {
      try await speech.prepareEngine(
        preferences.preferredLocalEngine,
        locale: selectedSpeechLocale.locale,
        allowDownload: allowDownload
      )
      await refreshEngineAvailability()
    } catch {
      errorMessage = error.localizedDescription
    }
  }

  // MARK: - PiP & Host Liveness Heartbeat (Event-Driven, Zero Idle Timer)

  func activatePiPKeepAlive() {
    audio.activatePiP()
    publishLiveness()
  }

  func deactivatePiPKeepAlive() {
    audio.deactivatePiP()
    publishLiveness()
  }

  func handleSceneActiveChanged(isForeground: Bool) {
    self.isForeground = isForeground
    if !isForeground && preferences.pipAutoKeepAlive && audio.isPiPSupported && !audio.isPiPActive {
      audio.activatePiP()
    }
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
    guard let command = try? mailbox.consumeCommand(id: nil) else { return }
    guard !command.isExpired() else { return }
    await handleIPCCommand(command)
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
        "mode": "dictation",
        "stylePackId": "builtin.raw",
        "recordHistory": true,
        "durationMs": record.durationMs,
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

  func handleIPCCommand(_ command: VoiceIPCCommand) async {
    switch command.action {
    case .startPiP:
      await startSession(intent: command.intent)
    case .stopPiP:
      guard activeSessionID == command.sessionID || activeSessionID != nil else { return }
      await finishSession()
    case .cancel:
      await cancelSession()
    case .processStagedAudio:
      await processStagedAudio(command: command)
    }
  }

  // MARK: - Live PiP / In-App Dictation Session

  func startSession(intent: KeyboardVoiceIntent) async {
    guard !phase.isBusy else { return }
    activeSessionID = intent.sessionID
    activeIntent = intent
    partialText = ""
    liveLevel = 0
    elapsedSeconds = 0
    errorMessage = nil
    captureStartedByCoreEvent = false
    activeCaptureRunning = false
    transition(to: .preparing)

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

    do {
      _ = try await core.send(action: "startDictation", payload: payload)

      // Live CoreHost invokes `nativeCaptureStart` synchronously inside `startDictation`.
      // If running against an in-memory mock port that doesn't emit the event, start capture directly.
      if !captureStartedByCoreEvent && !activeCaptureRunning {
        try await startHardwareCapture(sessionLabel: sessionString)
      }

      transition(to: .recording)
    } catch {
      await stopOrCancelCaptureIfRunning(cancel: true)
      _ = try? await core.send(action: "cancelDictation", payload: ["session": sessionString])
      failSession(error.localizedDescription)
    }
  }

  func finishSession() async {
    guard let sessionID = activeSessionID, let intent = activeIntent else { return }
    beginVoiceBackgroundTask()
    defer { endVoiceBackgroundTask() }
    let sessionString = sessionID.uuidString.lowercased()
    transition(to: .processing)

    // If capture was started directly without CoreHost driving `nativeCaptureStop`, drain before finishing.
    if !captureStartedByCoreEvent && activeCaptureRunning {
      await stopOrCancelCaptureIfRunning(cancel: false)
    }

    do {
      let data = try await core.send(action: "finishDictation", payload: ["session": sessionString])
      if activeCaptureRunning {
        await stopOrCancelCaptureIfRunning(cancel: false)
      }
      let outcome = try Self.decodeOutcome(from: data)
      try await deliverOutcome(outcome, for: intent)
    } catch {
      await stopOrCancelCaptureIfRunning(cancel: true)
      failSession(error.localizedDescription)
    }
  }

  func cancelSession() async {
    let sessionID = activeSessionID
    await stopOrCancelCaptureIfRunning(cancel: true)
    if let sessionID {
      await speech.cancelSession(id: sessionID)
      _ = try? await core.send(action: "cancelDictation", payload: [
        "session": sessionID.uuidString.lowercased(),
      ])
    }
    resetToIdle()
  }

  // MARK: - Staged Audio Pipeline (WebView Capture -> Host CoreHost -> Transactional Insertion)

  func processStagedAudio(command: VoiceIPCCommand) async {
    guard let filename = command.stagedAudioFilename,
          let audioURL = stagedAudio.resolveStagedAudioURL(filename: filename)
    else {
      failSession(ApplicationFailure.invalidAudio.localizedDescription)
      return
    }

    defer { stagedAudio.removeStagedAudio(at: audioURL) }
    beginVoiceBackgroundTask()
    defer { endVoiceBackgroundTask() }

    activeSessionID = command.sessionID
    activeIntent = command.intent
    partialText = ""
    errorMessage = nil
    transition(to: .processing)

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
      let data = try await core.send(action: "processStagedAudio", payload: payload)
      let outcome = try Self.decodeOutcome(from: data)
      try await deliverOutcome(outcome, for: command.intent)
    } catch {
      failSession(error.localizedDescription)
    }
  }

  // MARK: - CoreHost Async Event Handling (`nativeCapture*` & `nativeTranscribe*`)

  func handleCoreEvent(_ event: CoreHostEvent) async {
    switch event.name {
    case "nativeCaptureStart":
      struct Payload: Decodable { let requestId: String; let session: String }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      captureStartedByCoreEvent = true
      do {
        try await startHardwareCapture(sessionLabel: payload.session)
        core.reply(requestID: payload.requestId, ok: true, value: [:], error: nil)
      } catch {
        core.reply(requestID: payload.requestId, ok: false, value: nil, error: error.localizedDescription)
      }

    case "nativeCaptureStop":
      struct Payload: Decodable { let requestId: String; let session: String }
      guard let payload = try? event.decodePayload(Payload.self) else { return }
      await stopOrCancelCaptureIfRunning(cancel: false)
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
      let sessionUUID = UUID(uuidString: payload.session) ?? activeSessionID ?? UUID()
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

    case "dictationFailed":
      struct Payload: Decodable { let error: String }
      if let payload = try? event.decodePayload(Payload.self) {
        failSession(localizedCoreErrorMessage(payload.error))
      }

    default:
      break
    }
  }

  // MARK: - Hardware Capture Helpers

  private func startHardwareCapture(sessionLabel: String) async throws {
    let corePort = self.core
    let pcmFeeder = corePort.makePCMFeeder()
    try await audio.startCapture(
      onPCM: { data in
        if let pcmFeeder {
          // Synchronous lock-free C FFI feed directly on the audio worker thread:
          // zero `@MainActor` hops, zero main-thread contention, and guaranteed
          // tail-PCM delivery before `stopCaptureAndDrain()` returns.
          pcmFeeder.feed(session: sessionLabel, pcm: data)
        } else {
          Task { @MainActor in
            corePort.feedPCM(session: sessionLabel, data: data)
          }
        }
      },
      onLevel: { [weak self] level in
        Task { @MainActor [weak self] in
          self?.handleLevel(level)
        }
      },
      onElapsed: { [weak self] seconds in
        Task { @MainActor [weak self] in
          self?.elapsedSeconds = seconds
        }
      }
    )
    activeCaptureRunning = true
  }

  private func stopOrCancelCaptureIfRunning(cancel: Bool) async {
    guard activeCaptureRunning else { return }
    activeCaptureRunning = false
    if cancel {
      await audio.cancelCapture()
    } else {
      await audio.stopCaptureAndDrain()
    }
  }

  // MARK: - Private Delivery & State Publishing

  private func handlePartialTranscript(sessionID: UUID, text: String) {
    guard activeSessionID == sessionID, !text.isEmpty else { return }
    partialText = text
    publishHostStatus(force: true)
  }

  private func handleLevel(_ level: Float) {
    liveLevel = level
    publishHostStatus(force: false)
  }

  private func deliverOutcome(_ outcome: DictationOutcome, for intent: KeyboardVoiceIntent) async throws {
    let text = outcome.bestText.trimmingCharacters(in: .whitespacesAndNewlines)
    guard !text.isEmpty else {
      throw ApplicationFailure.emptyResult
    }
    lastOutcome = outcome

    // Write insertion to Mailbox BEFORE broadcasting `.inserting` so the keyboard's
    // Darwin `.hostStatus` handler claims & inserts immediately without waiting for poll.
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
        rawText: outcome.rawText,
        target: resolvedTarget
      )
      try mailbox.storeInsertion(insertion)
    }

    transition(to: .inserting)
    try? await Task.sleep(for: .milliseconds(35))
    resetToIdle()
    Task { @MainActor [weak self] in
      await self?.onHistoryUpdated?()
    }
  }

  private func transition(to next: VoicePhase) {
    phase = next
    audio.updatePiPVisual(phase: next)
    publishHostStatus(force: true)
    publishLiveness()
  }

  private func failSession(_ message: String) {
    errorMessage = message
    phase = .failed(message)
    audio.updatePiPVisual(phase: .failed(message))
    publishHostStatus(force: true)
    activeSessionID = nil
    activeIntent = nil
    captureStartedByCoreEvent = false
    publishLiveness()
  }

  private func resetToIdle() {
    activeSessionID = nil
    activeIntent = nil
    captureStartedByCoreEvent = false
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
